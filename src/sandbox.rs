use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use tokio::fs;
use tokio::process::Command;
use tokio::time::timeout;
use tracing::{debug, warn};

use crate::config::Config;
use crate::models::{
    CompilationOutcome, ProblemLimits, SubmissionStatus, TestCaseSpec, TestRunOutcome,
};

/// Maksymalny rozmiar komunikatów kompilatora zapisywanych w bazie (16 KiB).
const MAX_COMPILER_OUTPUT_BYTES: usize = 16 * 1024;
/// Maksymalny rozmiar pliku wyjścia odczytywanego do porównania na hoście (16 MiB).
const MAX_USER_OUTPUT_BYTES: usize = 16 * 1024 * 1024;

static META_COUNTER: AtomicU64 = AtomicU64::new(1);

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
    async fn init(isolate_bin: &Path, box_id: u32) -> Result<Self> {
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

        let root_str = String::from_utf8(init_out.stdout)
            .context("Niepoprawny UTF-8 w ścieżce zwróconej przez `isolate --init`")?;
        let box_dir = PathBuf::from(root_str.trim()).join("box");

        let seq = META_COUNTER.fetch_add(1, Ordering::Relaxed);
        let meta_path = std::env::temp_dir().join(format!(
            "pw_judge_meta_box{}_{}_{}.txt",
            box_id,
            std::process::id(),
            seq
        ));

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
        self.cleaned = true;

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
    }
}

impl Drop for IsolateSession {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.meta_path);
        if !self.cleaned {
            let box_arg = format!("--box-id={}", self.box_id);
            let _ = std::process::Command::new(&self.isolate_bin)
                .args(["--cg", &box_arg, "--cleanup"])
                .status();
            self.cleaned = true;
        }
    }
}

/// Kompiluje przesłany kod C++20 JEDEN RAZ dla całego zgłoszenia wewnątrz `isolate`.
pub async fn compile_cpp(config: &Config, source_code: &str) -> Result<CompilationOutcome> {
    let mut compile_session =
        IsolateSession::init(&config.isolate_bin, config.worker_box_id).await?;

    let src_path = compile_session.box_dir.join("main.cpp");
    fs::write(&src_path, source_code.as_bytes())
        .await
        .context("Nie udało się zapisać main.cpp w piaskownicy")?;

    let compile_args = vec![
        "--cg".to_string(),
        format!("--box-id={}", config.worker_box_id),
        format!("--processes={}", config.compile_max_processes),
        format!("--time={:.2}", config.compile_time_limit_sec),
        format!("--wall-time={:.2}", config.compile_wall_time_limit_sec),
        format!("--cg-mem={}", config.compile_cg_mem_kb),
        format!("--fsize={}", config.compile_fsize_kb),
        "--env=PATH=/usr/bin:/bin".to_string(),
        format!("--meta={}", compile_session.meta_path.display()),
        "--stdout=compile.out".to_string(),
        "--stderr=compile.err".to_string(),
        "--run".to_string(),
        "--".to_string(),
        "/usr/bin/g++".to_string(),
        "-O2".to_string(),
        "-std=c++20".to_string(),
        "main.cpp".to_string(),
        "-o".to_string(),
        "main".to_string(),
    ];

    let host_compile_timeout = Duration::from_secs_f64(config.compile_wall_time_limit_sec + 5.0);
    timeout(
        host_compile_timeout,
        Command::new(&config.isolate_bin)
            .args(&compile_args)
            .kill_on_drop(true)
            .output(),
    )
    .await
    .context("Host timeout podczas wywołania `isolate` dla kompilacji")?
    .context("Błąd wywołania procesu `isolate` podczas kompilacji")?;

    let compile_meta_raw = fs::read_to_string(&compile_session.meta_path)
        .await
        .context("Brak pliku `--meta` po zakończeniu kompilacji")?;
    let compile_meta = IsolateMeta::parse(&compile_meta_raw);
    debug!(?compile_meta, "Zakończono kompilację w isolate");

    if compile_meta.status.as_deref() == Some("XX") {
        compile_session.cleanup().await;
        bail!(
            "Błąd wewnętrzny isolate (XX) podczas kompilacji: {:?}",
            compile_meta.message
        );
    }

    let compiler_stderr = read_truncated_utf8(
        &compile_session.box_dir.join("compile.err"),
        MAX_COMPILER_OUTPUT_BYTES,
    )
    .await;

    let compilation_succeeded = compile_meta.status.is_none()
        && compile_meta.exitcode == Some(0)
        && !compile_meta.cg_oom_killed;

    if !compilation_succeeded {
        let msg = if compiler_stderr.trim().is_empty() {
            format!(
                "Kompilacja przerwana przez sandbox (status={:?}, oom={}, time={:?}s).",
                compile_meta.status, compile_meta.cg_oom_killed, compile_meta.time_sec
            )
        } else {
            compiler_stderr
        };
        compile_session.cleanup().await;
        return Ok(CompilationOutcome::CompilationError {
            compiler_output: msg,
        });
    }

    let compiled_binary = fs::read(compile_session.box_dir.join("main"))
        .await
        .context("Kompilacja zwróciła kod 0, ale brak pliku wynikowego `main`")?;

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

/// Wykonuje skompilowaną binarkę na JEDNYM przypadku testowym w świeżej sesji `isolate --cg`.
///
/// Dlaczego każdy test dostaje własny `--init` oraz `--cleanup`?
/// 1. Pełna izolacja między testami: rozwiązanie nie może zostawić plików tymczasowych na kolejny test.
/// 2. Dokładny pomiar pamięci `cgroups v2` per test: `memory.peak` grupy kontrolnej startuje od zera
///    dla każdego testu osobno, więc duży test nr 1 nie zawyża `memory_kb` małego testu nr 2.
pub async fn run_single_test(
    config: &Config,
    compiled_binary: &[u8],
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
    let expected_output = fs::read_to_string(&expected_host_path)
        .await
        .with_context(|| {
            format!(
                "Brak pliku wzorcowego dla testu '{}': {}",
                test_case.name,
                expected_host_path.display()
            )
        })?;

    let time_limit_sec = (limits.time_limit_ms as f64) / 1000.0;
    let wall_time_limit_sec = (time_limit_sec * 2.5).max(3.0);
    let cg_mem_limit_kb = limits.memory_limit_kb as u32;

    let mut run_session = IsolateSession::init(&config.isolate_bin, config.worker_box_id).await?;

    let bin_path = run_session.box_dir.join("main");
    fs::write(&bin_path, compiled_binary)
        .await
        .context("Nie udało się skopiować binarki `main` do piaskownicy wykonawczej")?;
    fs::set_permissions(&bin_path, std::fs::Permissions::from_mode(0o755))
        .await
        .context("Nie udało się nadać uprawnień +x binarce `main`")?;

    let sandbox_input_path = run_session.box_dir.join("input.in");
    fs::write(&sandbox_input_path, &input_bytes)
        .await
        .context("Nie udało się zapisać pliku `input.in` w piaskownicy")?;

    let run_args = vec![
        "--cg".to_string(),
        format!("--box-id={}", config.worker_box_id),
        "--processes=1".to_string(),
        format!("--time={time_limit_sec:.3}"),
        format!("--extra-time={:.2}", config.run_extra_time_sec),
        format!("--wall-time={wall_time_limit_sec:.2}"),
        format!("--cg-mem={cg_mem_limit_kb}"),
        format!("--fsize={}", config.run_fsize_kb),
        format!("--meta={}", run_session.meta_path.display()),
        "--stdin=input.in".to_string(),
        "--stdout=user.out".to_string(),
        "--stderr=user.err".to_string(),
        "--run".to_string(),
        "--".to_string(),
        "./main".to_string(),
    ];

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

    let run_meta_raw = fs::read_to_string(&run_session.meta_path)
        .await
        .context("Brak pliku `--meta` po wykonaniu programu")?;
    let run_meta = IsolateMeta::parse(&run_meta_raw);
    debug!(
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

    let user_out_path = run_session.box_dir.join("user.out");
    let status =
        evaluate_verdict(&run_meta, cg_mem_limit_kb, &user_out_path, &expected_output).await?;

    run_session.cleanup().await;

    Ok(TestRunOutcome {
        status,
        execution_time_ms: run_meta.time_ms(),
        memory_kb: run_meta.cg_mem_kb,
    })
}

/// Chroni przed wyjściem poza katalog `problems_dir` (Path Traversal, np. `../../etc/passwd`),
/// gdyby w tabeli `test_cases` znalazła się niepoprawna ścieżka względna.
fn resolve_safe_problem_path(problems_dir: &Path, relative_path: &str) -> Result<PathBuf> {
    let rel = Path::new(relative_path);
    if rel.as_os_str().is_empty() {
        bail!("Ścieżka pliku testowego w bazie danych jest pusta");
    }
    for comp in rel.components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                bail!("Niedozwolona ścieżka pliku testowego poza katalogiem zadań: {relative_path}");
            }
        }
    }
    Ok(problems_dir.join(rel))
}

async fn evaluate_verdict(
    meta: &IsolateMeta,
    cg_mem_limit_kb: u32,
    user_out_path: &Path,
    expected_output: &str,
) -> Result<SubmissionStatus> {
    let hit_mem_ceiling = meta
        .cg_mem_kb
        .map(|mem| mem as u32 >= cg_mem_limit_kb)
        .unwrap_or(false);

    if meta.cg_oom_killed || (hit_mem_ceiling && meta.status.is_some()) {
        return Ok(SubmissionStatus::MemoryLimitExceeded);
    }

    if meta.status.as_deref() == Some("TO") {
        return Ok(SubmissionStatus::TimeLimitExceeded);
    }

    if matches!(meta.status.as_deref(), Some("RE") | Some("SG")) || meta.exitcode != Some(0) {
        return Ok(SubmissionStatus::RuntimeError);
    }

    let metadata = fs::metadata(user_out_path)
        .await
        .context("Brak pliku `user.out` po poprawnym zakończeniu programu")?;
    if metadata.len() as usize > MAX_USER_OUTPUT_BYTES {
        return Ok(SubmissionStatus::WrongAnswer);
    }

    let actual_bytes = fs::read(user_out_path)
        .await
        .context("Nie udało się odczytać `user.out`")?;

    let Ok(actual_output) = std::str::from_utf8(&actual_bytes) else {
        return Ok(SubmissionStatus::WrongAnswer);
    };

    if outputs_match(actual_output, expected_output) {
        Ok(SubmissionStatus::Ok)
    } else {
        Ok(SubmissionStatus::WrongAnswer)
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

async fn read_truncated_utf8(path: &Path, max_bytes: usize) -> String {
    let Ok(bytes) = fs::read(path).await else {
        return String::new();
    };
    if bytes.len() <= max_bytes {
        String::from_utf8_lossy(&bytes).into_owned()
    } else {
        let mut truncated = String::from_utf8_lossy(&bytes[..max_bytes]).into_owned();
        truncated.push_str("\n... [ucięto dalszą część komunikatu]");
        truncated
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
