use std::collections::HashMap;
use std::io::Read;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::LazyLock;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use tokio::fs;
use tokio::process::Command;
use tokio::sync::Mutex;
use tokio::time::timeout;
use tracing::{debug, info, warn};

use crate::config::Config;
use crate::models::{
    CompilationOutcome, EvalMode, Language, ProblemLimits, SubmissionStatus, TestCaseSpec,
    TestRunOutcome,
};

/// Maksymalny rozmiar komunikatów kompilatora zapisywanych w bazie (16 KiB).
const MAX_COMPILER_OUTPUT_BYTES: usize = 16 * 1024;
/// Maksymalny rozmiar pliku wyjścia odczytywanego do porównania na hoście (16 MiB).
const MAX_USER_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
/// Maksymalny rozmiar `stderr` procesu odczytywanego w poszukiwaniu raportu ASan/UBSan (8 KiB).
const MAX_SANITIZER_STDERR_BYTES: usize = 8 * 1024;

static META_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Cache skompilowanych sprawdzaczek `testlib.h`: `ścieżka -> (źródło_cpp, skompilowany_ELF)`.
/// Kompilacja `testlib.h` trwa ok. 2-6 s, a samo wykonanie binarki sprawdzaczki ~2 ms.
/// Jeśli prowadzący zmieni plik `checker.cpp` na dysku, jego zawartość różni się od wpisu w cache
/// i sprawdzaczka zostanie automatycznie przekompilowana wewnątrz `isolate`.
static CHECKER_BINARY_CACHE: LazyLock<Mutex<HashMap<String, (Vec<u8>, Vec<u8>)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[derive(Debug, PartialEq, Eq)]
enum BoundedFileRead {
    Complete(Vec<u8>),
    ExceededLimit(Vec<u8>),
    MissingOrIrregular,
}

/// Sparsowana zawartość pliku `--meta` generowanego przez `isolate`.
#[derive(Debug, Default, Clone)]
pub struct IsolateMeta {
    pub status: Option<String>,
    pub exitcode: Option<i32>,
    pub exitsig: Option<i32>,
    pub time_sec: Option<f64>,
    pub wall_time_sec: Option<f64>,
    pub cg_mem_kb: Option<i32>,
    pub cg_oom_killed: bool,
    pub message: Option<String>,
}

impl IsolateMeta {
    pub fn parse(raw: &str) -> Self {
        let mut map = HashMap::new();
        for line in raw.lines() {
            if let Some((k, v)) = line.split_once(':') {
                map.insert(k.trim(), v.trim());
            }
        }

        Self {
            status: map.get("status").map(|s| (*s).to_string()),
            exitcode: map.get("exitcode").and_then(|v| v.parse().ok()),
            exitsig: map.get("exitsig").and_then(|v| v.parse().ok()),
            time_sec: map.get("time").and_then(|v| v.parse().ok()),
            wall_time_sec: map.get("time-wall").and_then(|v| v.parse().ok()),
            cg_mem_kb: map.get("cg-mem").and_then(|v| v.parse().ok()),
            cg_oom_killed: map.contains_key("cg-oom-killed"),
            message: map.get("message").map(|s| (*s).to_string()),
        }
    }

    pub fn time_ms(&self) -> Option<i32> {
        self.time_sec.map(|s| (s * 1000.0).round() as i32)
    }
}

/// Strażnik cyklu życia piaskownicy `isolate` (wzorzec RAII).
struct IsolateSession {
    isolate_bin: PathBuf,
    box_id: u32,
    box_dir: PathBuf,
    meta_path: PathBuf,
    cleaned: bool,
}

impl IsolateSession {
    async fn init(isolate_bin: &Path, box_id: u32, submission_id: i64) -> Result<Self> {
        let box_arg = format!("--box-id={box_id}");

        let _ = Command::new(isolate_bin)
            .args(["--cg", &box_arg, "--cleanup"])
            .kill_on_drop(true)
            .output()
            .await;

        let init_out = timeout(
            Duration::from_secs(5),
            Command::new(isolate_bin)
                .args(["--cg", &box_arg, "--init"])
                .kill_on_drop(true)
                .output(),
        )
        .await
        .context("Przekroczono czas oczekiwania na `isolate --init`")?
        .context("Nie udało się uruchomić `isolate --init`")?;

        if !init_out.status.success() {
            let stderr = String::from_utf8_lossy(&init_out.stderr);
            bail!("`isolate --init` zakończyło się błędem: {}", stderr.trim());
        }

        let root_str = String::from_utf8_lossy(&init_out.stdout);
        let box_dir = PathBuf::from(root_str.trim()).join("box");

        let meta_path = match create_submission_meta_file(submission_id) {
            Ok(path) => path,
            Err(err) => {
                let _ = Command::new(isolate_bin)
                    .args(["--cg", &box_arg, "--cleanup"])
                    .kill_on_drop(true)
                    .output()
                    .await;
                return Err(err);
            }
        };

        Ok(Self {
            isolate_bin: isolate_bin.to_path_buf(),
            box_id,
            box_dir,
            meta_path,
            cleaned: false,
        })
    }

    async fn cleanup(&mut self) {
        if self.cleaned {
            return;
        }

        let _ = fs::remove_file(&self.meta_path).await;

        let box_arg = format!("--box-id={}", self.box_id);
        if let Err(err) = Command::new(&self.isolate_bin)
            .args(["--cg", &box_arg, "--cleanup"])
            .kill_on_drop(true)
            .output()
            .await
        {
            warn!(box_id = self.box_id, error = %err, "Błąd podczas asynchronicznego `isolate --cleanup`");
        }

        self.cleaned = true;
    }
}

impl Drop for IsolateSession {
    fn drop(&mut self) {
        if !self.cleaned {
            let _ = std::fs::remove_file(&self.meta_path);
            let box_arg = format!("--box-id={}", self.box_id);
            let _ = std::process::Command::new(&self.isolate_bin)
                .args(["--cg", &box_arg, "--cleanup"])
                .status();
            self.cleaned = true;
        }
    }
}

/// Tworzy unikalny plik `--meta` powiązany z `submission_id` (`/tmp/pw_judge_meta_{submission_id}.txt`)
/// w sposób odporny na ataki symlinkowe (`O_CREAT | O_EXCL | O_NOFOLLOW`, prawa `0600`).
fn create_submission_meta_file(submission_id: i64) -> Result<PathBuf> {
    let temp_dir = std::env::temp_dir();
    let primary = temp_dir.join(format!("pw_judge_meta_{submission_id}.txt"));
    let _ = std::fs::remove_file(&primary);

    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&primary)
    {
        Ok(_) => return Ok(primary),
        Err(err)
            if err.kind() == std::io::ErrorKind::AlreadyExists
                || err.kind() == std::io::ErrorKind::PermissionDenied => {}
        Err(err) => {
            return Err(err).with_context(|| {
                format!(
                    "Nie udało się utworzyć pliku meta piaskownicy: {}",
                    primary.display()
                )
            });
        }
    }

    let seq = META_COUNTER.fetch_add(1, Ordering::Relaxed);
    let fallback = temp_dir.join(format!(
        "pw_judge_meta_{}_{}_{}.txt",
        submission_id,
        std::process::id(),
        seq
    ));
    let _ = std::fs::remove_file(&fallback);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&fallback)
        .with_context(|| {
            format!(
                "Nie udało się utworzyć zapasowego pliku meta piaskownicy: {}",
                fallback.display()
            )
        })?;

    Ok(fallback)
}

async fn read_meta_file(path: &Path) -> Result<IsolateMeta> {
    let raw_bytes = fs::read(path)
        .await
        .with_context(|| format!("Brak pliku `--meta`: {}", path.display()))?;
    let raw_text = String::from_utf8_lossy(&raw_bytes);
    Ok(IsolateMeta::parse(&raw_text))
}

/// Usuwa bajty zerowe (`\0`), których kolumny `TEXT` w PostgreSQL nie akceptują (SQLSTATE `22021`).
pub(crate) fn sanitize_for_pg_text(s: &str) -> String {
    if s.contains('\0') {
        s.replace('\0', "\u{FFFD}")
    } else {
        s.to_string()
    }
}

/// Kompiluje (lub sprawdza składnię w przypadku Python 3) przesłane zgłoszenie wewnątrz `isolate`:
/// - `EvalMode::CUnit`: `gcc -O1 -g -std=c17 -Wall -Wextra -fsanitize=address,undefined -fno-omit-frame-pointer solution.c harness.c -o main`
/// - `EvalMode::CppIo`:
///   - `Language::Cpp20`: `g++ -O2 -std=c++20 main.cpp -o main`
///   - `Language::Cpp17`: `g++ -O2 -std=c++17 main.cpp -o main`
///   - `Language::C17`: `gcc -O2 -std=c17 main.c -o main -lm`
///   - `Language::Python3`: `python3 -m py_compile main.py`
pub async fn compile_submission(
    config: &Config,
    submission_id: i64,
    eval_mode: EvalMode,
    language: Language,
    harness_rel_path: Option<&str>,
    source_code: &str,
) -> Result<CompilationOutcome> {
    let mut compile_session =
        IsolateSession::init(&config.isolate_bin, config.worker_box_id, submission_id).await?;

    let mut compiler_cmd: Vec<String> = Vec::new();
    let is_interpreted = eval_mode == EvalMode::CppIo && language == Language::Python3;

    match eval_mode {
        EvalMode::CppIo => match language {
            Language::Cpp20 => {
                fs::write(compile_session.box_dir.join("main.cpp"), source_code.as_bytes())
                    .await
                    .context("Nie udało się zapisać main.cpp w piaskownicy")?;

                compiler_cmd.extend([
                    "/usr/bin/g++".to_string(),
                    "-O2".to_string(),
                    "-std=c++20".to_string(),
                    "main.cpp".to_string(),
                    "-o".to_string(),
                    "main".to_string(),
                ]);
            }
            Language::Cpp17 => {
                fs::write(compile_session.box_dir.join("main.cpp"), source_code.as_bytes())
                    .await
                    .context("Nie udało się zapisać main.cpp w piaskownicy")?;

                compiler_cmd.extend([
                    "/usr/bin/g++".to_string(),
                    "-O2".to_string(),
                    "-std=c++17".to_string(),
                    "main.cpp".to_string(),
                    "-o".to_string(),
                    "main".to_string(),
                ]);
            }
            Language::C17 => {
                fs::write(compile_session.box_dir.join("main.c"), source_code.as_bytes())
                    .await
                    .context("Nie udało się zapisać main.c w piaskownicy")?;

                compiler_cmd.extend([
                    "/usr/bin/gcc".to_string(),
                    "-O2".to_string(),
                    "-std=c17".to_string(),
                    "main.c".to_string(),
                    "-o".to_string(),
                    "main".to_string(),
                    "-lm".to_string(),
                ]);
            }
            Language::Python3 => {
                fs::write(compile_session.box_dir.join("main.py"), source_code.as_bytes())
                    .await
                    .context("Nie udało się zapisać main.py w piaskownicy")?;

                compiler_cmd.extend([
                    "/usr/bin/python3".to_string(),
                    "-m".to_string(),
                    "py_compile".to_string(),
                    "main.py".to_string(),
                ]);
            }
        },
        EvalMode::CUnit => {
            let rel = harness_rel_path
                .context("Zadanie w trybie `c_unit` wymaga ustawionego `harness_path`")?;
            let host_harness = resolve_safe_problem_path(&config.problems_dir, rel)?;
            let harness_bytes = fs::read(&host_harness).await.with_context(|| {
                format!(
                    "Brak pliku testów jednostkowych C: {}",
                    host_harness.display()
                )
            })?;

            fs::write(
                compile_session.box_dir.join("solution.c"),
                source_code.as_bytes(),
            )
            .await
            .context("Nie udało się zapisać solution.c w piaskownicy")?;

            fs::write(compile_session.box_dir.join("harness.c"), &harness_bytes)
                .await
                .context("Nie udało się zapisać harness.c w piaskownicy")?;

            compiler_cmd.extend([
                "/usr/bin/gcc".to_string(),
                "-O1".to_string(),
                "-g".to_string(),
                "-std=c17".to_string(),
                "-Wall".to_string(),
                "-Wextra".to_string(),
                "-fsanitize=address,undefined".to_string(),
                "-fno-sanitize-recover=all".to_string(),
                "-fno-omit-frame-pointer".to_string(),
                "solution.c".to_string(),
                "harness.c".to_string(),
                "-o".to_string(),
                "main".to_string(),
            ]);
        }
    }

    let mut compile_args = vec![
        "--cg".to_string(),
        format!("--box-id={}", config.worker_box_id),
        format!("--processes={}", config.compile_max_processes),
        format!("--time={:.1}", config.compile_time_limit_sec),
        format!("--wall-time={:.1}", config.compile_wall_time_limit_sec),
        format!("--cg-mem={}", config.compile_cg_mem_kb),
        format!("--fsize={}", config.compile_fsize_kb),
        "--env=PATH=/usr/bin:/bin".to_string(),
        format!("--meta={}", compile_session.meta_path.display()),
        "--stdout=compile.out".to_string(),
        "--stderr=compile.err".to_string(),
        "--run".to_string(),
        "--".to_string(),
    ];
    compile_args.extend(compiler_cmd);

    let host_compile_timeout = Duration::from_secs_f64(config.compile_wall_time_limit_sec + 5.0);
    match timeout(
        host_compile_timeout,
        Command::new(&config.isolate_bin)
            .args(&compile_args)
            .kill_on_drop(true)
            .output(),
    )
    .await
    {
        Ok(res) => {
            res.context("Błąd wywołania procesu `isolate` podczas kompilacji")?;
        }
        Err(_) => {
            compile_session.cleanup().await;
            return Ok(CompilationOutcome::CompilationError {
                compiler_output: format!(
                    "[Sandbox] Przekroczono maksymalny czas kompilacji (limit CPU: {:.1} s, limit rzeczywisty: {:.1} s).",
                    config.compile_time_limit_sec, config.compile_wall_time_limit_sec
                ),
            });
        }
    }

    let compile_meta = read_meta_file(&compile_session.meta_path)
        .await
        .context("Brak pliku `--meta` po zakończeniu kompilacji")?;
    debug!(?compile_meta, "Zakończono kompilację zgłoszenia w isolate");

    if compile_meta.status.as_deref() == Some("XX") {
        compile_session.cleanup().await;
        bail!(
            "Błąd wewnętrzny isolate (XX) podczas kompilacji: {:?}",
            compile_meta.message
        );
    }

    let compiler_stderr = read_truncated_utf8_safe(
        &compile_session.box_dir.join("compile.err"),
        MAX_COMPILER_OUTPUT_BYTES,
    )
    .await?;
    let compiler_stdout = read_truncated_utf8_safe(
        &compile_session.box_dir.join("compile.out"),
        MAX_COMPILER_OUTPUT_BYTES,
    )
    .await?;

    let compilation_succeeded = compile_meta.status.is_none()
        && compile_meta.exitcode == Some(0)
        && !compile_meta.cg_oom_killed;

    if !compilation_succeeded {
        let msg = format_compilation_error_message(
            config,
            &compile_meta,
            &compiler_stderr,
            &compiler_stdout,
        );
        compile_session.cleanup().await;
        return Ok(CompilationOutcome::CompilationError {
            compiler_output: msg,
        });
    }

    let compiled_binary = if is_interpreted {
        source_code.as_bytes().to_vec()
    } else {
        let max_bin_bytes = (config.compile_fsize_kb as usize) * 1024;
        match read_sandbox_regular_file_bounded(
            &compile_session.box_dir.join("main"),
            max_bin_bytes,
        )
        .await?
        {
            BoundedFileRead::Complete(bytes) => bytes,
            BoundedFileRead::ExceededLimit(_) => {
                compile_session.cleanup().await;
                return Ok(CompilationOutcome::CompilationError {
                    compiler_output: "Plik wynikowy kompilacji przekroczył dopuszczalny rozmiar."
                        .to_string(),
                });
            }
            BoundedFileRead::MissingOrIrregular => {
                compile_session.cleanup().await;
                bail!("Kompilacja zwróciła kod 0, ale plik regularny `main` nie istnieje");
            }
        }
    };

    let compiler_output = if compiler_stderr.trim().is_empty() {
        None
    } else {
        Some(compiler_stderr)
    };

    compile_session.cleanup().await;

    Ok(CompilationOutcome::Success {
        binary: compiled_binary,
        compiler_output,
    })
}

fn format_compilation_error_message(
    config: &Config,
    meta: &IsolateMeta,
    compiler_stderr: &str,
    compiler_stdout: &str,
) -> String {
    let hit_compile_mem = meta
        .cg_mem_kb
        .map(|mem| mem as u32 >= config.compile_cg_mem_kb)
        .unwrap_or(false);

    let sandbox_banner = if meta.status.as_deref() == Some("TO") {
        Some(format!(
            "[Sandbox] Przekroczono limit czasu kompilacji (limit CPU: {:.1} s, limit rzeczywisty: {:.1} s).",
            config.compile_time_limit_sec, config.compile_wall_time_limit_sec
        ))
    } else if meta.cg_oom_killed || hit_compile_mem {
        Some(format!(
            "[Sandbox] Przekroczono limit pamięci kompilacji ({} MiB — kompilator zatrzymany przez OOM).",
            config.compile_cg_mem_kb / 1024
        ))
    } else if meta.exitsig == Some(libc::SIGXFSZ) {
        Some(format!(
            "[Sandbox] Przekroczono limit rozmiaru plików podczas kompilacji ({} MiB / SIGXFSZ).",
            config.compile_fsize_kb / 1024
        ))
    } else if let Some(sig) = meta.exitsig {
        Some(format!(
            "[Sandbox] Proces kompilatora został przerwany sygnałem {sig}."
        ))
    } else {
        None
    };

    let diag = if !compiler_stderr.trim().is_empty() {
        compiler_stderr.trim()
    } else {
        compiler_stdout.trim()
    };

    let combined = match (sandbox_banner, diag.is_empty()) {
        (Some(banner), false) => format!("{banner}\n\n{diag}"),
        (Some(banner), true) => banner,
        (None, false) => diag.to_string(),
        (None, true) => format!(
            "[Sandbox] Kompilacja zakończona błędem (status={:?}, exitcode={:?}).",
            meta.status, meta.exitcode
        ),
    };

    sanitize_for_pg_text(&truncate_chars(&combined, MAX_COMPILER_OUTPUT_BYTES))
}

/// Kompiluje sprawdzaczkę `testlib.h` wewnątrz `isolate` (z cachem w pamięci dla niezmienionego źródła).
pub async fn get_or_compile_checker(
    config: &Config,
    submission_id: i64,
    checker_rel_path: &str,
) -> Result<Vec<u8>> {
    let checker_host_path = resolve_safe_problem_path(&config.problems_dir, checker_rel_path)?;
    let checker_src = fs::read(&checker_host_path).await.with_context(|| {
        format!(
            "Brak pliku źródłowego sprawdzaczki: {}",
            checker_host_path.display()
        )
    })?;

    {
        let cache = CHECKER_BINARY_CACHE.lock().await;
        if let Some((cached_src, cached_bin)) = cache.get(checker_rel_path) {
            if cached_src == &checker_src {
                return Ok(cached_bin.clone());
            }
        }
    }

    let testlib_path = config.include_dir.join("testlib.h");
    let testlib_bytes = fs::read(&testlib_path).await.with_context(|| {
        format!(
            "Brak nagłówka testlib.h pod ścieżką: {}",
            testlib_path.display()
        )
    })?;

    info!(checker = checker_rel_path, "Kompiluję sprawdzaczkę testlib.h wewnątrz isolate...");

    let mut session =
        IsolateSession::init(&config.isolate_bin, config.worker_box_id, submission_id).await?;
    fs::write(session.box_dir.join("testlib.h"), &testlib_bytes).await?;
    fs::write(session.box_dir.join("checker.cpp"), &checker_src).await?;

    let args = vec![
        "--cg".to_string(),
        format!("--box-id={}", config.worker_box_id),
        format!("--processes={}", config.compile_max_processes),
        format!("--time={:.1}", config.compile_time_limit_sec),
        format!("--wall-time={:.1}", config.compile_wall_time_limit_sec),
        format!("--cg-mem={}", config.compile_cg_mem_kb),
        format!("--fsize={}", config.compile_fsize_kb),
        "--env=PATH=/usr/bin:/bin".to_string(),
        format!("--meta={}", session.meta_path.display()),
        "--stderr=checker_compile.err".to_string(),
        "--run".to_string(),
        "--".to_string(),
        "/usr/bin/g++".to_string(),
        "-O1".to_string(),
        "-std=c++20".to_string(),
        "-I.".to_string(),
        "checker.cpp".to_string(),
        "-o".to_string(),
        "checker".to_string(),
    ];

    timeout(
        Duration::from_secs_f64(config.compile_wall_time_limit_sec + 5.0),
        Command::new(&config.isolate_bin)
            .args(&args)
            .kill_on_drop(true)
            .output(),
    )
    .await
    .context("Host timeout podczas kompilacji sprawdzaczki testlib.h")?
    .context("Błąd wywołania isolate podczas kompilacji sprawdzaczki")?;

    let meta = read_meta_file(&session.meta_path).await?;
    let err_txt =
        read_truncated_utf8_safe(&session.box_dir.join("checker_compile.err"), 8192).await?;

    if meta.status.is_some() || meta.exitcode != Some(0) || meta.cg_oom_killed {
        session.cleanup().await;
        bail!(
            "Nie udało się skompilować sprawdzaczki '{}': {}",
            checker_rel_path,
            err_txt.trim()
        );
    }

    let max_bin_bytes = (config.compile_fsize_kb as usize) * 1024;
    let checker_bin = match read_sandbox_regular_file_bounded(
        &session.box_dir.join("checker"),
        max_bin_bytes,
    )
    .await?
    {
        BoundedFileRead::Complete(bytes) => bytes,
        _ => {
            session.cleanup().await;
            bail!("Brak poprawnej binarki `checker` po kompilacji sprawdzaczki");
        }
    };

    session.cleanup().await;

    let mut cache = CHECKER_BINARY_CACHE.lock().await;
    cache.insert(checker_rel_path.to_string(), (checker_src, checker_bin.clone()));

    Ok(checker_bin)
}

/// Wykonuje skompilowaną binarkę na JEDNYM przypadku testowym w świeżej sesji `isolate --cg`,
/// a w razie obecności `compiled_checker` weryfikuje odpowiedź w osobnej sesji `isolate`.
pub async fn run_single_test(
    config: &Config,
    submission_id: i64,
    eval_mode: EvalMode,
    language: Language,
    compiled_binary: &[u8],
    compiled_checker: Option<&[u8]>,
    limits: ProblemLimits,
    test_case: &TestCaseSpec,
) -> Result<TestRunOutcome> {
    let input_host_path = resolve_safe_problem_path(&config.problems_dir, &test_case.input_path)?;
    let expected_host_path =
        resolve_safe_problem_path(&config.problems_dir, &test_case.expected_output_path)?;

    let input_bytes = fs::read(&input_host_path).await.with_context(|| {
        format!(
            "Brak pliku wejściowego dla testu '{}': {}",
            test_case.name,
            input_host_path.display()
        )
    })?;
    let expected_bytes = fs::read(&expected_host_path).await.with_context(|| {
        format!(
            "Brak pliku wzorcowego dla testu '{}': {}",
            test_case.name,
            expected_host_path.display()
        )
    })?;

    let time_limit_sec = (limits.time_limit_ms as f64) / 1000.0;
    let wall_time_limit_sec = (time_limit_sec * 2.5).max(3.0);
    let cg_mem_limit_kb = limits.memory_limit_kb as u32;

    // =========================================================================
    // KROK A: Uruchomienie kodu studenta (BEZ pliku odpowiedzi wzorcowej i BEZ sprawdzaczki w /box!)
    // =========================================================================
    let mut run_session =
        IsolateSession::init(&config.isolate_bin, config.worker_box_id, submission_id).await?;

    let is_python = eval_mode == EvalMode::CppIo && language == Language::Python3;
    if is_python {
        fs::write(run_session.box_dir.join("main.py"), compiled_binary)
            .await
            .context("Nie udało się zapisać skryptu `main.py` w piaskownicy wykonawczej")?;
    } else {
        let bin_path = run_session.box_dir.join("main");
        fs::write(&bin_path, compiled_binary)
            .await
            .context("Nie udało się skopiować binarki `main` do piaskownicy wykonawczej")?;
        fs::set_permissions(&bin_path, std::fs::Permissions::from_mode(0o755))
            .await
            .context("Nie udało się nadać uprawnień +x binarce `main`")?;
    }

    fs::write(run_session.box_dir.join("input.in"), &input_bytes)
        .await
        .context("Nie udało się zapisać pliku `input.in` w piaskownicy")?;

    let mut run_args = vec![
        "--cg".to_string(),
        format!("--box-id={}", config.worker_box_id),
        format!("--processes={}", config.run_max_processes),
        format!("--open-files={}", config.run_open_files),
        format!("--time={time_limit_sec:.3}"),
        format!("--extra-time={:.2}", config.run_extra_time_sec),
        format!("--wall-time={wall_time_limit_sec:.2}"),
        format!("--cg-mem={cg_mem_limit_kb}"),
        format!("--fsize={}", config.run_fsize_kb),
        format!("--meta={}", run_session.meta_path.display()),
        "--stdin=input.in".to_string(),
        "--stdout=user.out".to_string(),
        "--stderr=user.err".to_string(),
    ];

    // Dlaczego przy C + ASan/UBSan ustawiamy `ASAN_OPTIONS=detect_leaks=0`?
    // GCC domyślnie uruchamia na końcu programu LeakSanitizer, który wywołuje `fork()` + `ptrace()`.
    // Wewnątrz `isolate --processes=1` (`RLIMIT_NPROC = 1`) `fork()` kończy się błędem EAGAIN,
    // co powodowałoby fałszywe RE na każdym poprawnym programie C. Wyłączenie LSan zachowuje pełną
    // detekcję błędów pamięci ASan (buffer overflow, use-after-free, double-free) przy `--processes=1`.
    if eval_mode == EvalMode::CUnit {
        run_args.push(
            "--env=ASAN_OPTIONS=detect_leaks=0:halt_on_error=1:abort_on_error=0:exitcode=101:color=never"
                .to_string(),
        );
        run_args.push(
            "--env=UBSAN_OPTIONS=halt_on_error=1:print_stacktrace=1:exitcode=102:color=never"
                .to_string(),
        );
    }

    if is_python {
        run_args.push("--env=PYTHONIOENCODING=utf-8".to_string());
        run_args.push("--env=HOME=/box".to_string());
        run_args.push("--run".to_string());
        run_args.push("--".to_string());
        run_args.push("/usr/bin/python3".to_string());
        run_args.push("-I".to_string());
        run_args.push("-B".to_string());
        run_args.push("main.py".to_string());
    } else {
        run_args.push("--run".to_string());
        run_args.push("--".to_string());
        run_args.push("./main".to_string());
    }

    let host_run_timeout =
        Duration::from_secs_f64(wall_time_limit_sec + config.run_extra_time_sec + 5.0);
    timeout(
        host_run_timeout,
        Command::new(&config.isolate_bin)
            .args(&run_args)
            .kill_on_drop(true)
            .output(),
    )
    .await
    .context("Host timeout podczas wykonywania programu w `isolate`")?
    .context("Błąd wywołania procesu `isolate` podczas uruchamiania programu")?;

    let run_meta = read_meta_file(&run_session.meta_path)
        .await
        .context("Brak pliku `--meta` po wykonaniu programu")?;
    debug!(
        submission_id,
        test_ordinal = test_case.ordinal,
        status = ?run_meta.status,
        exitcode = ?run_meta.exitcode,
        exitsig = ?run_meta.exitsig,
        time_sec = ?run_meta.time_sec,
        wall_time_sec = ?run_meta.wall_time_sec,
        cg_mem_kb = ?run_meta.cg_mem_kb,
        oom = run_meta.cg_oom_killed,
        "Zakończono uruchomienie testu w isolate"
    );

    if run_meta.status.as_deref() == Some("XX") {
        run_session.cleanup().await;
        bail!(
            "Błąd wewnętrzny isolate (XX) na teście '{}': {:?}",
            test_case.name,
            run_meta.message
        );
    }

    let time_ms = run_meta.time_ms();
    let memory_kb = run_meta.cg_mem_kb;

    // 1. Sprawdzenie OOM / SIGXFSZ / TLE / MLE / RE z pliku `--meta`
    if run_meta.cg_oom_killed {
        run_session.cleanup().await;
        return Ok(TestRunOutcome {
            status: SubmissionStatus::MemoryLimitExceeded,
            execution_time_ms: time_ms,
            memory_kb,
            diagnostic: None,
        });
    }

    if run_meta.exitsig == Some(libc::SIGXFSZ) {
        run_session.cleanup().await;
        return Ok(TestRunOutcome {
            status: SubmissionStatus::RuntimeError,
            execution_time_ms: time_ms,
            memory_kb,
            diagnostic: Some(format!(
                "Przekroczono limit rozmiaru pliku wyjściowego ({} MiB / SIGXFSZ)",
                config.run_fsize_kb / 1024
            )),
        });
    }

    if run_meta.status.as_deref() == Some("TO") {
        run_session.cleanup().await;
        return Ok(TestRunOutcome {
            status: SubmissionStatus::TimeLimitExceeded,
            execution_time_ms: time_ms,
            memory_kb,
            diagnostic: None,
        });
    }

    let hit_mem_ceiling = run_meta
        .cg_mem_kb
        .map(|mem| mem as u32 >= cg_mem_limit_kb)
        .unwrap_or(false);

    if hit_mem_ceiling && matches!(run_meta.status.as_deref(), Some("RE") | Some("SG")) {
        run_session.cleanup().await;
        return Ok(TestRunOutcome {
            status: SubmissionStatus::MemoryLimitExceeded,
            execution_time_ms: time_ms,
            memory_kb,
            diagnostic: None,
        });
    }

    if matches!(run_meta.status.as_deref(), Some("RE") | Some("SG"))
        || run_meta.exitcode != Some(0)
    {
        let stderr_txt = read_truncated_utf8_safe(
            &run_session.box_dir.join("user.err"),
            MAX_SANITIZER_STDERR_BYTES,
        )
        .await?;
        let diag = extract_sanitizer_diagnostic(&stderr_txt).or_else(|| {
            if is_python {
                stderr_txt
                    .lines()
                    .rev()
                    .map(str::trim)
                    .find(|line| !line.is_empty())
                    .map(|line| sanitize_for_pg_text(&truncate_chars(line, 240)))
            } else {
                None
            }
        });
        run_session.cleanup().await;
        return Ok(TestRunOutcome {
            status: SubmissionStatus::RuntimeError,
            execution_time_ms: time_ms,
            memory_kb,
            diagnostic: diag,
        });
    }

    let user_out_read = read_sandbox_regular_file_bounded(
        &run_session.box_dir.join("user.out"),
        MAX_USER_OUTPUT_BYTES,
    )
    .await?;

    run_session.cleanup().await;
    drop(run_session);

    let actual_bytes = match user_out_read {
        BoundedFileRead::Complete(bytes) => bytes,
        BoundedFileRead::ExceededLimit(_) | BoundedFileRead::MissingOrIrregular => {
            return Ok(TestRunOutcome {
                status: SubmissionStatus::WrongAnswer,
                execution_time_ms: time_ms,
                memory_kb,
                diagnostic: None,
            });
        }
    };

    // =========================================================================
    // KROK B: Weryfikacja wyjścia — osobna piaskownica ze sprawdzaczką `testlib.h` LUB porównanie wzorca
    // =========================================================================
    if let Some(checker_elf) = compiled_checker {
        let status = run_testlib_checker_in_isolate(
            config,
            submission_id,
            checker_elf,
            &input_bytes,
            &actual_bytes,
            &expected_bytes,
        )
        .await?;

        return Ok(TestRunOutcome {
            status,
            execution_time_ms: time_ms,
            memory_kb,
            diagnostic: None,
        });
    }

    // Bezpieczna obsługa wyjścia spoza UTF-8 bez ryzyka paniki:
    // jeśli wyjście studenta zawiera niepoprawne sekwencje UTF-8 (np. `0xff`) lub bajty NUL,
    // konwertujemy je bezstratnie dla bezpieczeństwa logów/diagnostyki (`from_utf8_lossy`),
    // a samo porównanie tekstu wzorcowego zwraca `WA`.
    let actual_is_valid_utf8 = std::str::from_utf8(&actual_bytes).is_ok();
    let actual_output = String::from_utf8_lossy(&actual_bytes);
    let expected_output = String::from_utf8_lossy(&expected_bytes);

    if actual_is_valid_utf8
        && !actual_bytes.contains(&0)
        && outputs_match(&actual_output, &expected_output)
    {
        Ok(TestRunOutcome {
            status: SubmissionStatus::Ok,
            execution_time_ms: time_ms,
            memory_kb,
            diagnostic: None,
        })
    } else {
        let diag = if eval_mode == EvalMode::CUnit && actual_output.starts_with("FAIL:") {
            Some("Asercja testu jednostkowego nie powiodła się".to_string())
        } else {
            None
        };
        Ok(TestRunOutcome {
            status: SubmissionStatus::WrongAnswer,
            execution_time_ms: time_ms,
            memory_kb,
            diagnostic: diag,
        })
    }
}

/// Uruchamia skompilowaną sprawdzaczkę `testlib.h` w ODDZIELNEJ sesji `isolate`
/// (`./checker input.in user.out answer.ans`).
///
/// Konwencja kodów wyjścia `testlib.h`:
/// - `0` (`_ok`) -> `OK`
/// - `3` (`_fail`) lub crash/timeout sprawdzaczki -> błąd wewnętrzny sędziego (`Err` -> `SE`)
/// - pozostałe kody (`1` = `_wa`, `2` = `_pe`, itd.) -> `WA`
async fn run_testlib_checker_in_isolate(
    config: &Config,
    submission_id: i64,
    checker_elf: &[u8],
    input_bytes: &[u8],
    user_out_bytes: &[u8],
    answer_bytes: &[u8],
) -> Result<SubmissionStatus> {
    let mut chk_session =
        IsolateSession::init(&config.isolate_bin, config.worker_box_id, submission_id).await?;

    let chk_path = chk_session.box_dir.join("checker");
    fs::write(&chk_path, checker_elf).await?;
    fs::set_permissions(&chk_path, std::fs::Permissions::from_mode(0o755)).await?;

    fs::write(chk_session.box_dir.join("input.in"), input_bytes).await?;
    fs::write(chk_session.box_dir.join("user.out"), user_out_bytes).await?;
    fs::write(chk_session.box_dir.join("answer.ans"), answer_bytes).await?;

    let args = vec![
        "--cg".to_string(),
        format!("--box-id={}", config.worker_box_id),
        format!("--processes={}", config.run_max_processes),
        format!("--open-files={}", config.run_open_files),
        "--time=5.0".to_string(),
        "--wall-time=10.0".to_string(),
        "--cg-mem=262144".to_string(),
        "--fsize=4096".to_string(),
        format!("--meta={}", chk_session.meta_path.display()),
        "--stdout=checker.out".to_string(),
        "--stderr=checker.err".to_string(),
        "--run".to_string(),
        "--".to_string(),
        "./checker".to_string(),
        "input.in".to_string(),
        "user.out".to_string(),
        "answer.ans".to_string(),
    ];

    timeout(
        Duration::from_secs(15),
        Command::new(&config.isolate_bin)
            .args(&args)
            .kill_on_drop(true)
            .output(),
    )
    .await
    .context("Host timeout podczas działania sprawdzaczki testlib.h")?
    .context("Błąd wywołania isolate dla sprawdzaczki testlib.h")?;

    let meta = read_meta_file(&chk_session.meta_path).await?;
    chk_session.cleanup().await;

    if meta.status.as_deref() == Some("XX")
        || meta.status.as_deref() == Some("TO")
        || meta.status.as_deref() == Some("SG")
        || meta.cg_oom_killed
        || meta.exitcode == Some(3)
    {
        bail!(
            "Sprawdzaczka testlib.h zgłosiła błąd wewnętrzny (status={:?}, exitcode={:?})",
            meta.status,
            meta.exitcode
        );
    }

    if meta.status.is_none() && meta.exitcode == Some(0) {
        Ok(SubmissionStatus::Ok)
    } else {
        Ok(SubmissionStatus::WrongAnswer)
    }
}

/// Wyciąga zwięzły, bezpieczny opis błędu ASan / UBSan z `stderr` (bez wycieku danych wejściowych).
pub fn extract_sanitizer_diagnostic(stderr: &str) -> Option<String> {
    for line in stderr.lines() {
        let trimmed = line.trim();
        if let Some(idx) = trimmed.find("ERROR: AddressSanitizer:") {
            let summary = trimmed[idx + "ERROR: ".len()..]
                .split(" on address ")
                .next()
                .unwrap_or("AddressSanitizer error")
                .trim();
            return Some(sanitize_for_pg_text(&truncate_chars(summary, 120)));
        }
        if let Some(idx) = trimmed.find("runtime error:") {
            let prefix = trimmed[..idx].trim().trim_end_matches(':');
            let reason = trimmed[idx + "runtime error:".len()..].trim();
            let combined = if prefix.starts_with("solution.c:") {
                format!("UBSan ({prefix}): {reason}")
            } else {
                format!("UBSan: {reason}")
            };
            return Some(sanitize_for_pg_text(&truncate_chars(&combined, 120)));
        }
    }
    None
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars).collect();
        out.push('…');
        out
    }
}

/// Chroni przed wyjściem poza katalog `problems_dir` (Path Traversal, np. `../../etc/passwd`).
pub(crate) fn resolve_safe_problem_path(
    problems_dir: &Path,
    relative_path: &str,
) -> Result<PathBuf> {
    let rel = Path::new(relative_path);
    if rel.as_os_str().is_empty() {
        bail!("Ścieżka pliku testowego w bazie danych jest pusta");
    }
    for comp in rel.components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                bail!(
                    "Niedozwolona ścieżka pliku testowego poza katalogiem zadań: {relative_path}"
                );
            }
        }
    }
    Ok(problems_dir.join(rel))
}

async fn read_sandbox_regular_file_bounded(
    path: &Path,
    max_bytes: usize,
) -> Result<BoundedFileRead> {
    let path_owned = path.to_path_buf();
    tokio::task::spawn_blocking(move || read_sandbox_regular_file_sync(&path_owned, max_bytes))
        .await
        .context("Zadanie odczytu pliku z piaskownicy zostało przerwane")?
}

fn read_sandbox_regular_file_sync(path: &Path, max_bytes: usize) -> Result<BoundedFileRead> {
    let file = match std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
    {
        Ok(f) => f,
        Err(err) => {
            let raw = err.raw_os_error();
            if err.kind() == std::io::ErrorKind::NotFound
                || matches!(
                    raw,
                    Some(libc::ELOOP)
                        | Some(libc::EISDIR)
                        | Some(libc::ENXIO)
                        | Some(libc::EACCES)
                )
            {
                return Ok(BoundedFileRead::MissingOrIrregular);
            }
            return Err(err)
                .with_context(|| format!("Błąd otwierania pliku piaskownicy: {}", path.display()));
        }
    };

    let meta = file
        .metadata()
        .with_context(|| format!("Błąd `fstat` na pliku piaskownicy: {}", path.display()))?;

    if !meta.file_type().is_file() {
        return Ok(BoundedFileRead::MissingOrIrregular);
    }

    let cap = meta.len().min((max_bytes + 1) as u64) as usize;
    let mut buf = Vec::with_capacity(cap);
    file.take((max_bytes as u64) + 1)
        .read_to_end(&mut buf)
        .with_context(|| format!("Błąd odczytu danych z pliku: {}", path.display()))?;

    if buf.len() > max_bytes {
        buf.truncate(max_bytes);
        Ok(BoundedFileRead::ExceededLimit(buf))
    } else {
        Ok(BoundedFileRead::Complete(buf))
    }
}

async fn read_truncated_utf8_safe(path: &Path, max_bytes: usize) -> Result<String> {
    match read_sandbox_regular_file_bounded(path, max_bytes).await? {
        BoundedFileRead::Complete(bytes) => {
            Ok(sanitize_for_pg_text(&String::from_utf8_lossy(&bytes)))
        }
        BoundedFileRead::ExceededLimit(bytes) => {
            let mut s = sanitize_for_pg_text(&String::from_utf8_lossy(&bytes));
            s.push_str("\n... [ucięto dalszą część komunikatu]");
            Ok(s)
        }
        BoundedFileRead::MissingOrIrregular => Ok(String::new()),
    }
}

pub fn outputs_match(actual: &str, expected: &str) -> bool {
    fn normalize(s: &str) -> Vec<&str> {
        let mut lines: Vec<&str> = s.lines().map(|line| line.trim_end()).collect();
        while matches!(lines.last(), Some(&"")) {
            lines.pop();
        }
        lines
    }

    normalize(actual) == normalize(expected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    #[test]
    fn parses_oom_meta_correctly() {
        let raw = "time:0.041\ntime-wall:0.050\ncg-mem:16384\ncg-oom-killed:1\nstatus:SG\nexitsig:9\n";
        let meta = IsolateMeta::parse(raw);
        assert!(meta.cg_oom_killed);
        assert_eq!(meta.status.as_deref(), Some("SG"));
        assert_eq!(meta.exitsig, Some(9));
        assert_eq!(meta.cg_mem_kb, Some(16384));
        assert_eq!(meta.time_ms(), Some(41));
    }

    #[test]
    fn compares_outputs_ignoring_trailing_whitespace() {
        assert!(outputs_match("42", "42\n"));
        assert!(outputs_match("42   \r\n\n", "42\n"));
        assert!(!outputs_match("43\n", "42\n"));
        assert!(!outputs_match("4 2\n", "42\n"));
    }

    #[test]
    fn blocks_path_traversal_in_test_paths() {
        let base = Path::new("./problems");
        assert!(resolve_safe_problem_path(base, "1/1.in").is_ok());
        assert!(resolve_safe_problem_path(base, "../etc/passwd").is_err());
        assert!(resolve_safe_problem_path(base, "/etc/passwd").is_err());
        assert!(resolve_safe_problem_path(base, "").is_err());
    }

    #[test]
    fn extracts_asan_and_ubsan_summaries_cleanly() {
        let asan = "==1==ERROR: AddressSanitizer: heap-buffer-overflow on address 0x602000000014 at pc 0x555";
        assert_eq!(
            extract_sanitizer_diagnostic(asan).as_deref(),
            Some("AddressSanitizer: heap-buffer-overflow")
        );

        let ubsan = "solution.c:12:18: runtime error: signed integer overflow: 2147483647 + 1 cannot be represented in type 'int'";
        assert!(extract_sanitizer_diagnostic(ubsan)
            .unwrap()
            .starts_with("UBSan (solution.c:12:18): signed integer overflow"));
    }

    #[test]
    fn safe_reader_enforces_limit_and_rejects_symlinks_and_fifos() {
        let dir =
            std::env::temp_dir().join(format!("pw_judge_safe_read_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let regular = dir.join("ok.out");
        std::fs::write(&regular, b"42\n").unwrap();
        assert_eq!(
            read_sandbox_regular_file_sync(&regular, 10).unwrap(),
            BoundedFileRead::Complete(b"42\n".to_vec())
        );

        let big = dir.join("big.out");
        std::fs::write(&big, b"0123456789ABCDEF").unwrap();
        assert_eq!(
            read_sandbox_regular_file_sync(&big, 5).unwrap(),
            BoundedFileRead::ExceededLimit(b"01234".to_vec())
        );

        let link = dir.join("symlink.out");
        std::os::unix::fs::symlink(&regular, &link).unwrap();
        assert_eq!(
            read_sandbox_regular_file_sync(&link, 100).unwrap(),
            BoundedFileRead::MissingOrIrregular
        );

        let fifo = dir.join("pipe.out");
        let c_fifo = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        let rc = unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) };
        assert_eq!(rc, 0);
        assert_eq!(
            read_sandbox_regular_file_sync(&fifo, 100).unwrap(),
            BoundedFileRead::MissingOrIrregular
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn handles_non_utf8_and_nul_bytes_without_panic() {
        let dir = std::env::temp_dir().join(format!(
            "pw_judge_utf8_lossy_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let bad = dir.join("evil.err");
        std::fs::write(&bad, b"blad: \xff\xfe\x00 koniec\n").unwrap();

        let safe = read_truncated_utf8_safe(&bad, 1024).await.unwrap();
        assert!(safe.starts_with("blad: "));
        assert!(safe.ends_with(" koniec\n"));
        assert!(!safe.contains('\0'));
        assert!(safe.contains('\u{FFFD}'));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn creates_unique_submission_meta_file_with_0600_mode() {
        let sub_id = 987_654_321_i64;
        let path = create_submission_meta_file(sub_id).unwrap();
        assert_eq!(
            path.file_name().and_then(|n| n.to_str()),
            Some("pw_judge_meta_987654321.txt")
        );
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn formats_compiler_timeout_and_oom_preserving_partial_stderr() {
        let cfg = Config {
            database_url: String::new(),
            redis_url: String::new(),
            redis_queue_key: String::new(),
            listen_addr: String::new(),
            isolate_bin: PathBuf::from("/usr/local/bin/isolate"),
            problems_dir: PathBuf::from("./problems"),
            include_dir: PathBuf::from("./include"),
            frontend_dist_dir: PathBuf::from("./frontend/dist"),
            worker_box_id: 1,
            cookie_secure: false,
            compile_time_limit_sec: 10.0,
            compile_wall_time_limit_sec: 15.0,
            compile_cg_mem_kb: 524_288,
            compile_max_processes: 16,
            compile_fsize_kb: 65_536,
            run_max_processes: 1,
            run_open_files: 64,
            run_extra_time_sec: 0.2,
            run_fsize_kb: 65_536,
        };

        let to_meta = IsolateMeta::parse("status:TO\ntime:10.05\ntime-wall:10.06\n");
        let msg_to = format_compilation_error_message(
            &cfg,
            &to_meta,
            "main.cpp:2:5: warning: unused variable 'x'",
            "",
        );
        assert!(msg_to.contains("Przekroczono limit czasu kompilacji"));
        assert!(msg_to.contains("warning: unused variable 'x'"));

        let oom_meta = IsolateMeta::parse("status:RE\nexitcode:1\ncg-oom-killed:1\ncg-mem:524288\n");
        let msg_oom = format_compilation_error_message(&cfg, &oom_meta, "", "");
        assert!(msg_oom.contains("Przekroczono limit pamięci kompilacji (512 MiB"));
    }
}
