use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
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
/// Maksymalna liczba wpisów w cache'ach skompilowanych sprawdzaczek `testlib.h` oraz `harness.o`.
const MAX_ARTIFACT_CACHE_ENTRIES: usize = 64;

static FILE_SEQ_COUNTER: AtomicU64 = AtomicU64::new(1);

struct BoundedArtifactCache<V> {
    map: HashMap<String, V>,
    order: VecDeque<String>,
}

impl<V: Clone> BoundedArtifactCache<V> {
    fn new() -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn get(&self, key: &str) -> Option<V> {
        self.map.get(key).cloned()
    }

    fn insert(&mut self, key: String, value: V) {
        if !self.map.contains_key(&key) {
            if self.order.len() >= MAX_ARTIFACT_CACHE_ENTRIES {
                if let Some(evicted) = self.order.pop_front() {
                    self.map.remove(&evicted);
                }
            }
            self.order.push_back(key.clone());
        }
        self.map.insert(key, value);
    }
}

pub struct CachedChecker(PathBuf);

impl CachedChecker {
    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

impl Drop for CachedChecker {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Cache skompilowanych sprawdzaczek `testlib.h`: klucz `(ścieżka, sha256)` -> ścieżka pliku wykonywalnego na dysku.
static CHECKER_BINARY_CACHE: LazyLock<Mutex<BoundedArtifactCache<Arc<CachedChecker>>>> =
    LazyLock::new(|| Mutex::new(BoundedArtifactCache::new()));
/// Synchronizacja in-flight kompilacji sprawdzaczek — wielu workerów nie kompiluje tego samego `checker.cpp` naraz.
static CHECKER_COMPILE_LOCKS: LazyLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Cache skompilowanych plików obiektowych `harness.o` dla zadań `EvalMode::CUnit`:
/// klucz `(ścieżka, sha256)` -> bajty `harness.o`.
static HARNESS_OBJECT_CACHE: LazyLock<Mutex<BoundedArtifactCache<Arc<Vec<u8>>>>> =
    LazyLock::new(|| Mutex::new(BoundedArtifactCache::new()));
static HARNESS_COMPILE_LOCKS: LazyLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> =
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

/// Zwraca prywatny katalog roboczy procesu na hoście (`/tmp/pw_judge_work_{uid}_{pid}`),
/// zabezpieczony uprawnieniami `0700` i zweryfikowany przeciw atakom symlinkowym w `/tmp`.
fn ensure_private_work_root() -> Result<PathBuf> {
    let uid = unsafe { libc::geteuid() };
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("pw_judge_work_{uid}_{pid}"));

    match std::fs::symlink_metadata(&dir) {
        Ok(meta) => {
            if !meta.file_type().is_dir() || meta.uid() != uid {
                bail!(
                    "Ścieżka robocza piaskownicy nie jest bezpiecznym katalogiem właściciela: {}",
                    dir.display()
                );
            }
            if (meta.permissions().mode() & 0o777) != 0o700 {
                std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
                    .with_context(|| format!("Nie udało się ustawić 0700 na {}", dir.display()))?;
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = std::fs::DirBuilder::new();
            builder.mode(0o700);
            if let Err(create_err) = builder.create(&dir) {
                if create_err.kind() != std::io::ErrorKind::AlreadyExists {
                    return Err(create_err).with_context(|| {
                        format!(
                            "Nie udało się utworzyć prywatnego katalogu roboczego: {}",
                            dir.display()
                        )
                    });
                }
            }
            let meta = std::fs::symlink_metadata(&dir)?;
            if !meta.file_type().is_dir() || meta.uid() != uid {
                bail!(
                    "Wykryto wyścig na katalogu roboczym piaskownicy: {}",
                    dir.display()
                );
            }
        }
        Err(err) => {
            return Err(err).with_context(|| {
                format!("Błąd weryfikacji katalogu roboczego: {}", dir.display())
            });
        }
    }

    Ok(dir)
}

/// Tworzy unikalny plik w prywatnym katalogu `0700` z flagami `O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC` i trybem `0600`.
fn create_private_temp_file(prefix: &str, id_tag: i64, ext: &str) -> Result<(PathBuf, std::fs::File)> {
    let root = ensure_private_work_root()?;
    let seq = FILE_SEQ_COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = root.join(format!("{prefix}_{id_tag}_{seq}.{ext}"));
    let file = std::fs::OpenOptions::new()
        .write(true)
        .read(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&path)
        .with_context(|| format!("Nie udało się utworzyć pliku tymczasowego: {}", path.display()))?;
    Ok((path, file))
}

fn create_submission_meta_file(submission_id: i64) -> Result<PathBuf> {
    let (path, _file) = create_private_temp_file("pw_judge_meta", submission_id, "txt")?;
    Ok(path)
}

/// Przygotowany jednokrotnie katalog uruchomieniowy zgłoszenia montowany jako read-only `/box`
/// podczas wszystkich przypadków testowych (`--dir=/box=...`).
/// Eliminuje kopiowanie wielomegabajtowej binarki przed każdym testem i gwarantuje niemodyfikowalność `/box`.
pub struct PreparedSubmission {
    app_dir: PathBuf,
    is_python: bool,
}

impl PreparedSubmission {
    pub async fn create(
        submission_id: i64,
        eval_mode: EvalMode,
        language: Language,
        compiled_binary: &[u8],
    ) -> Result<Self> {
        let root = ensure_private_work_root()?;
        let seq = FILE_SEQ_COUNTER.fetch_add(1, Ordering::Relaxed);
        let app_dir = root.join(format!("app_{submission_id}_{seq}"));

        fs::create_dir(&app_dir)
            .await
            .with_context(|| format!("Nie udało się utworzyć katalogu app: {}", app_dir.display()))?;
        // Katalog nadrzędny ma 0700 (niedostępny dla innych użytkowników hosta), natomiast sam `app_dir`
        // otrzymuje 0755, aby UID piaskownicy wewnątrz bind-mounta `/box` mógł wykonać `./main`.
        fs::set_permissions(&app_dir, std::fs::Permissions::from_mode(0o755)).await?;

        let is_python = eval_mode == EvalMode::CppIo && language == Language::Python3;
        if is_python {
            let script_path = app_dir.join("main.py");
            fs::write(&script_path, compiled_binary)
                .await
                .context("Nie udało się zapisać `main.py` w katalogu uruchomieniowym")?;
            fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o644)).await?;
        } else {
            let bin_path = app_dir.join("main");
            fs::write(&bin_path, compiled_binary)
                .await
                .context("Nie udało się zapisać binarki `main` w katalogu uruchomieniowym")?;
            fs::set_permissions(&bin_path, std::fs::Permissions::from_mode(0o755)).await?;
        }

        Ok(Self { app_dir, is_python })
    }
}

impl Drop for PreparedSubmission {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.app_dir);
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
            .args(["--cg", "--silent", &box_arg, "--cleanup"])
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output()
            .await;

        let init_out = timeout(
            Duration::from_secs(5),
            Command::new(isolate_bin)
                .args(["--cg", "--silent", &box_arg, "--init"])
                .stdin(Stdio::null())
                .kill_on_drop(true)
                .output(),
        )
        .await
        .context("Przekroczono czas oczekiwania na `isolate --init`")?
        .context("Nie udało się uruchomić `isolate --init`")?;

        if !init_out.status.success() {
            let stderr = String::from_utf8_lossy(&init_out.stderr);
            bail!("`isolate --init` (box={box_id}) zakończyło się błędem: {}", stderr.trim());
        }

        let root_str = String::from_utf8_lossy(&init_out.stdout);
        let box_dir = PathBuf::from(root_str.trim()).join("box");

        let meta_path = match create_submission_meta_file(submission_id) {
            Ok(path) => path,
            Err(err) => {
                let _ = Command::new(isolate_bin)
                    .args(["--cg", "--silent", &box_arg, "--cleanup"])
                    .stdin(Stdio::null())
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
            .args(["--cg", "--silent", &box_arg, "--cleanup"])
            .stdin(Stdio::null())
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
                .args(["--cg", "--silent", &box_arg, "--cleanup"])
                .stdin(Stdio::null())
                .status();
            self.cleaned = true;
        }
    }
}

/// Strażnik tymczasowych plików wyjścia pojedynczego uruchomienia (`stdout` + `stderr`).
struct HostIoFiles {
    out_path: PathBuf,
    err_path: PathBuf,
}

impl HostIoFiles {
    fn create(submission_id: i64) -> Result<(Self, std::fs::File, std::fs::File)> {
        let (out_path, out_file) = create_private_temp_file("run_out", submission_id, "out")?;
        let (err_path, err_file) = match create_private_temp_file("run_err", submission_id, "err") {
            Ok(pair) => pair,
            Err(err) => {
                let _ = std::fs::remove_file(&out_path);
                return Err(err);
            }
        };
        Ok((Self { out_path, err_path }, out_file, err_file))
    }
}

impl Drop for HostIoFiles {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.out_path);
        let _ = std::fs::remove_file(&self.err_path);
    }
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

fn sha256_hex(chunks: &[&[u8]]) -> String {
    let mut hasher = Sha256::new();
    for c in chunks {
        hasher.update(c);
    }
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

async fn acquire_key_lock(
    table: &Mutex<HashMap<String, Arc<Mutex<()>>>>,
    key: &str,
) -> Arc<Mutex<()>> {
    let mut map = table.lock().await;
    if map.len() > 256 {
        map.retain(|_, arc| Arc::strong_count(arc) > 1);
    }
    map.entry(key.to_string())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

/// Otwiera plik regularny z katalogu zadań z flagą `O_NOFOLLOW` (ochrona przed atakami symlinkowymi).
fn open_verified_host_regular_file_sync(path: &Path) -> Result<std::fs::File> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .with_context(|| format!("Brak dostępu do pliku regularnego: {}", path.display()))?;
    let meta = file
        .metadata()
        .with_context(|| format!("Błąd `fstat` na pliku: {}", path.display()))?;
    if !meta.file_type().is_file() {
        bail!("Ścieżka nie wskazuje na zwykły plik regularny: {}", path.display());
    }
    Ok(file)
}

pub(crate) async fn read_verified_problem_file(
    problems_dir: &Path,
    relative_path: &str,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    let full = resolve_safe_problem_path(problems_dir, relative_path)?;
    match read_sandbox_regular_file_bounded(&full, max_bytes).await? {
        BoundedFileRead::Complete(bytes) => Ok(bytes),
        BoundedFileRead::ExceededLimit(_) => {
            bail!("Plik zadania przekracza dopuszczalny limit rozmiaru: {}", full.display())
        }
        BoundedFileRead::MissingOrIrregular => {
            bail!("Plik zadania nie istnieje lub jest dowiązaniem symbolicznym: {}", full.display())
        }
    }
}

/// Bezpiecznie wczytuje maksymalnie `max_bytes` początkowych bajtów pliku regularnego (np. podgląd przykładu),
/// odrzucając dowiązania symboliczne, potoki FIFO i ścieżki spoza `problems_dir`.
pub(crate) async fn read_verified_problem_prefix(
    problems_dir: &Path,
    relative_path: &str,
    max_bytes: usize,
) -> Option<Vec<u8>> {
    let full = resolve_safe_problem_path(problems_dir, relative_path).ok()?;
    match read_sandbox_regular_file_bounded(&full, max_bytes).await.ok()? {
        BoundedFileRead::Complete(bytes) | BoundedFileRead::ExceededLimit(bytes) => Some(bytes),
        BoundedFileRead::MissingOrIrregular => None,
    }
}

/// Kompiluje (i cache'uje w pamięci) obiekt `harness.o` dla zadania w trybie `EvalMode::CUnit`.
/// Oddzielna kompilacja `harness.c -> harness.o` nie tylko przyspiesza ocenianie (brak rekompilacji
/// przy każdym zgłoszeniu studenta), ale też całkowicie ukrywa kod źródłowy `harness.c` przed
/// próbami `#include "harness.c"` w kodzie studenta.
async fn get_or_compile_c_harness(
    config: &Config,
    box_id: u32,
    submission_id: i64,
    harness_rel_path: &str,
) -> Result<Arc<Vec<u8>>> {
    let harness_bytes = read_verified_problem_file(
        &config.problems_dir,
        harness_rel_path,
        (config.compile_fsize_kb as usize) * 1024,
    )
    .await
    .with_context(|| format!("Brak pliku testów jednostkowych C: {harness_rel_path}"))?;

    let cache_key = format!("{harness_rel_path}:{}", sha256_hex(&[&harness_bytes]));
    {
        let cache = HARNESS_OBJECT_CACHE.lock().await;
        if let Some(obj) = cache.get(&cache_key) {
            return Ok(obj);
        }
    }

    let key_lock = acquire_key_lock(&HARNESS_COMPILE_LOCKS, &cache_key).await;
    let _guard = key_lock.lock().await;

    {
        let cache = HARNESS_OBJECT_CACHE.lock().await;
        if let Some(obj) = cache.get(&cache_key) {
            return Ok(obj);
        }
    }

    let mut session = IsolateSession::init(&config.isolate_bin, box_id, submission_id).await?;
    fs::write(session.box_dir.join("harness.c"), &harness_bytes)
        .await
        .context("Nie udało się zapisać harness.c w piaskownicy")?;

    let args = vec![
        "--cg".to_string(),
        "--silent".to_string(),
        format!("--box-id={box_id}"),
        format!("--processes={}", config.compile_max_processes),
        "--core=0".to_string(),
        "--dir=/dev/shm=".to_string(),
        format!("--time={:.1}", config.compile_time_limit_sec),
        format!("--wall-time={:.1}", config.compile_wall_time_limit_sec),
        format!("--cg-mem={}", config.compile_cg_mem_kb),
        format!("--fsize={}", config.compile_fsize_kb),
        "--env=PATH=/usr/bin:/bin".to_string(),
        format!("--meta={}", session.meta_path.display()),
        "--stderr=harness_compile.err".to_string(),
        "--run".to_string(),
        "--".to_string(),
        "/usr/bin/gcc".to_string(),
        "-pipe".to_string(),
        "-fmax-errors=32".to_string(),
        "-O1".to_string(),
        "-g".to_string(),
        "-std=c17".to_string(),
        "-Wall".to_string(),
        "-Wextra".to_string(),
        "-fsanitize=address,undefined".to_string(),
        "-fno-sanitize-recover=all".to_string(),
        "-fno-omit-frame-pointer".to_string(),
        "-c".to_string(),
        "harness.c".to_string(),
        "-o".to_string(),
        "harness.o".to_string(),
    ];

    timeout(
        Duration::from_secs_f64(config.compile_wall_time_limit_sec + 5.0),
        Command::new(&config.isolate_bin)
            .args(&args)
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .context("Host timeout podczas kompilacji harness.c")?
    .context("Błąd wywołania isolate podczas kompilacji harness.c")?;

    let meta = read_meta_file(&session.meta_path).await?;
    let err_txt =
        read_truncated_utf8_safe(&session.box_dir.join("harness_compile.err"), 8192).await?;

    if meta.status.is_some() || meta.exitcode != Some(0) || meta.cg_oom_killed {
        session.cleanup().await;
        bail!(
            "Nie udało się skompilować pliku `harness.c` ('{}'): {}",
            harness_rel_path,
            err_txt.trim()
        );
    }

    let max_bin_bytes = (config.compile_fsize_kb as usize) * 1024;
    let obj_bytes = match read_sandbox_regular_file_bounded(
        &session.box_dir.join("harness.o"),
        max_bin_bytes,
    )
    .await?
    {
        BoundedFileRead::Complete(bytes) => Arc::new(bytes),
        _ => {
            session.cleanup().await;
            bail!("Brak poprawnego pliku obiektowego `harness.o` po kompilacji");
        }
    };

    session.cleanup().await;

    let mut cache = HARNESS_OBJECT_CACHE.lock().await;
    cache.insert(cache_key, obj_bytes.clone());
    Ok(obj_bytes)
}

/// Kompiluje (lub sprawdza składnię w przypadku Python 3) przesłane zgłoszenie wewnątrz `isolate`:
/// - `EvalMode::CUnit`:
///   1) w odizolowanym kroku kompiluje `solution.c -> solution.o` (bez obecności `harness.c` w piaskownicy),
///   2) linkuje `solution.o` z cache'owanym `harness.o` do `main`.
/// - `EvalMode::CppIo`:
///   - `Language::Cpp20`: `g++ -pipe -fmax-errors=32 -O2 -std=c++20 main.cpp -o main`
///   - `Language::Cpp17`: `g++ -pipe -fmax-errors=32 -O2 -std=c++17 main.cpp -o main`
///   - `Language::C17`: `gcc -pipe -fmax-errors=32 -O2 -std=c17 main.c -o main -lm`
///   - `Language::Python3`: `python3 -I -B -m py_compile main.py` (`--processes=1`, bez `/tmp` i `/dev/shm`)
pub async fn compile_submission(
    config: &Config,
    box_id: u32,
    submission_id: i64,
    eval_mode: EvalMode,
    language: Language,
    harness_rel_path: Option<&str>,
    source_code: &str,
) -> Result<CompilationOutcome> {
    let cached_harness_obj = if eval_mode == EvalMode::CUnit {
        let rel = harness_rel_path
            .context("Zadanie w trybie `c_unit` wymaga ustawionego `harness_path`")?;
        Some(get_or_compile_c_harness(config, box_id, submission_id, rel).await?)
    } else {
        None
    };

    let mut compile_session =
        IsolateSession::init(&config.isolate_bin, box_id, submission_id).await?;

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
                    "-pipe".to_string(),
                    "-fmax-errors=32".to_string(),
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
                    "-pipe".to_string(),
                    "-fmax-errors=32".to_string(),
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
                    "-pipe".to_string(),
                    "-fmax-errors=32".to_string(),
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
                    "-I".to_string(),
                    "-B".to_string(),
                    "-m".to_string(),
                    "py_compile".to_string(),
                    "main.py".to_string(),
                ]);
            }
        },
        EvalMode::CUnit => {
            // Uwaga bezpieczeństwa: w `/box` zapisujemy WYŁĄCZNIE `solution.c` (bez `harness.c`),
            // dzięki czemu `#include "harness.c"` w kodzie studenta kończy się błędem braku pliku.
            fs::write(
                compile_session.box_dir.join("solution.c"),
                source_code.as_bytes(),
            )
            .await
            .context("Nie udało się zapisać solution.c w piaskownicy")?;

            compiler_cmd.extend([
                "/usr/bin/gcc".to_string(),
                "-pipe".to_string(),
                "-fmax-errors=32".to_string(),
                "-O1".to_string(),
                "-g".to_string(),
                "-std=c17".to_string(),
                "-Wall".to_string(),
                "-Wextra".to_string(),
                "-fsanitize=address,undefined".to_string(),
                "-fno-sanitize-recover=all".to_string(),
                "-fno-omit-frame-pointer".to_string(),
                "-c".to_string(),
                "solution.c".to_string(),
                "-o".to_string(),
                "solution.o".to_string(),
            ]);
        }
    }

    let max_procs = if is_interpreted {
        1
    } else {
        config.compile_max_processes
    };

    let mut compile_args = vec![
        "--cg".to_string(),
        "--silent".to_string(),
        format!("--box-id={box_id}"),
        format!("--processes={max_procs}"),
        "--core=0".to_string(),
        "--dir=/dev/shm=".to_string(),
        format!("--time={:.1}", config.compile_time_limit_sec),
        format!("--wall-time={:.1}", config.compile_wall_time_limit_sec),
        format!("--cg-mem={}", config.compile_cg_mem_kb),
        format!("--fsize={}", config.compile_fsize_kb),
        "--env=PATH=/usr/bin:/bin".to_string(),
        format!("--meta={}", compile_session.meta_path.display()),
        "--stdout=compile.out".to_string(),
        "--stderr=compile.err".to_string(),
    ];
    if is_interpreted {
        compile_args.push("--dir=/tmp=".to_string());
    }
    compile_args.push("--run".to_string());
    compile_args.push("--".to_string());
    compile_args.extend(compiler_cmd);

    let host_compile_timeout = Duration::from_secs_f64(config.compile_wall_time_limit_sec + 5.0);
    match timeout(
        host_compile_timeout,
        Command::new(&config.isolate_bin)
            .args(&compile_args)
            .stdin(Stdio::null())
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
    debug!(?compile_meta, box_id, "Zakończono kompilację zgłoszenia w isolate");

    if compile_meta.status.as_deref() == Some("XX") {
        compile_session.cleanup().await;
        bail!(
            "Błąd wewnętrzny isolate (XX) podczas kompilacji: {:?}",
            compile_meta.message
        );
    }

    let mut compiler_stderr = read_truncated_utf8_safe(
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

    // Krok 2 dla `EvalMode::CUnit`: linkowanie `solution.o` + `harness.o` -> `main`.
    if let Some(harness_obj) = cached_harness_obj {
        let _ = fs::remove_file(compile_session.box_dir.join("solution.c")).await;
        fs::write(compile_session.box_dir.join("harness.o"), harness_obj.as_slice())
            .await
            .context("Nie udało się zapisać harness.o do linkowania")?;

        let link_args = vec![
            "--cg".to_string(),
            "--silent".to_string(),
            format!("--box-id={box_id}"),
            format!("--processes={}", config.compile_max_processes),
            "--core=0".to_string(),
            "--dir=/dev/shm=".to_string(),
            format!("--time={:.1}", config.compile_time_limit_sec),
            format!("--wall-time={:.1}", config.compile_wall_time_limit_sec),
            format!("--cg-mem={}", config.compile_cg_mem_kb),
            format!("--fsize={}", config.compile_fsize_kb),
            "--env=PATH=/usr/bin:/bin".to_string(),
            format!("--meta={}", compile_session.meta_path.display()),
            "--stdout=link.out".to_string(),
            "--stderr=link.err".to_string(),
            "--run".to_string(),
            "--".to_string(),
            "/usr/bin/gcc".to_string(),
            "-pipe".to_string(),
            "-O1".to_string(),
            "-g".to_string(),
            "-fsanitize=address,undefined".to_string(),
            "-fno-sanitize-recover=all".to_string(),
            "-fno-omit-frame-pointer".to_string(),
            "solution.o".to_string(),
            "harness.o".to_string(),
            "-o".to_string(),
            "main".to_string(),
            "-lm".to_string(),
        ];

        match timeout(
            host_compile_timeout,
            Command::new(&config.isolate_bin)
                .args(&link_args)
                .stdin(Stdio::null())
                .kill_on_drop(true)
                .output(),
        )
        .await
        {
            Ok(res) => {
                res.context("Błąd wywołania `isolate` podczas linkowania CUnit")?;
            }
            Err(_) => {
                compile_session.cleanup().await;
                return Ok(CompilationOutcome::CompilationError {
                    compiler_output: "[Sandbox] Przekroczono maksymalny czas linkowania programu."
                        .to_string(),
                });
            }
        }

        let link_meta = read_meta_file(&compile_session.meta_path)
            .await
            .context("Brak pliku `--meta` po linkowaniu CUnit")?;
        if link_meta.status.as_deref() == Some("XX") {
            compile_session.cleanup().await;
            bail!(
                "Błąd wewnętrzny isolate (XX) podczas linkowania: {:?}",
                link_meta.message
            );
        }

        let link_stderr = read_truncated_utf8_safe(
            &compile_session.box_dir.join("link.err"),
            MAX_COMPILER_OUTPUT_BYTES,
        )
        .await?;
        let link_stdout = read_truncated_utf8_safe(
            &compile_session.box_dir.join("link.out"),
            MAX_COMPILER_OUTPUT_BYTES,
        )
        .await?;

        let link_succeeded =
            link_meta.status.is_none() && link_meta.exitcode == Some(0) && !link_meta.cg_oom_killed;
        if !link_succeeded {
            let combined_err = if compiler_stderr.trim().is_empty() {
                link_stderr
            } else {
                format!("{}\n{}", compiler_stderr.trim(), link_stderr.trim())
            };
            let msg = format_compilation_error_message(
                config,
                &link_meta,
                &combined_err,
                &link_stdout,
            );
            compile_session.cleanup().await;
            return Ok(CompilationOutcome::CompilationError {
                compiler_output: msg,
            });
        }

        if !link_stderr.trim().is_empty() {
            if !compiler_stderr.trim().is_empty() {
                compiler_stderr.push('\n');
            }
            compiler_stderr.push_str(link_stderr.trim());
        }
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

/// Kompiluje sprawdzaczkę `testlib.h` wewnątrz `isolate` i przechowuje gotową binarkę na dysku
/// w prywatnym katalogu cache (z synchronizacją in-flight dla wielu workerów).
pub async fn get_or_compile_checker(
    config: &Config,
    box_id: u32,
    submission_id: i64,
    checker_rel_path: &str,
) -> Result<Arc<CachedChecker>> {
    let checker_src = read_verified_problem_file(
        &config.problems_dir,
        checker_rel_path,
        (config.compile_fsize_kb as usize) * 1024,
    )
    .await
    .with_context(|| format!("Brak pliku źródłowego sprawdzaczki: {checker_rel_path}"))?;

    let testlib_path = config.include_dir.join("testlib.h");
    let testlib_bytes = fs::read(&testlib_path).await.with_context(|| {
        format!(
            "Brak nagłówka testlib.h pod ścieżką: {}",
            testlib_path.display()
        )
    })?;

    let hash_hex = sha256_hex(&[&checker_src, &testlib_bytes]);
    let cache_key = format!("{checker_rel_path}:{hash_hex}");

    {
        let cache = CHECKER_BINARY_CACHE.lock().await;
        if let Some(cached_path) = cache.get(&cache_key) {
            return Ok(cached_path);
        }
    }

    let key_lock = acquire_key_lock(&CHECKER_COMPILE_LOCKS, &cache_key).await;
    let _guard = key_lock.lock().await;

    {
        let cache = CHECKER_BINARY_CACHE.lock().await;
        if let Some(cached_path) = cache.get(&cache_key) {
            return Ok(cached_path);
        }
    }

    info!(
        checker = checker_rel_path,
        box_id,
        "Kompiluję sprawdzaczkę testlib.h wewnątrz isolate..."
    );

    let mut session = IsolateSession::init(&config.isolate_bin, box_id, submission_id).await?;
    fs::write(session.box_dir.join("testlib.h"), &testlib_bytes).await?;
    fs::write(session.box_dir.join("checker.cpp"), &checker_src).await?;

    let args = vec![
        "--cg".to_string(),
        "--silent".to_string(),
        format!("--box-id={box_id}"),
        format!("--processes={}", config.compile_max_processes),
        "--core=0".to_string(),
        "--dir=/dev/shm=".to_string(),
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
        "-pipe".to_string(),
        "-fmax-errors=32".to_string(),
        "-O2".to_string(),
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
            .stdin(Stdio::null())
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

    let (path, file) = create_private_temp_file("checker", submission_id, "bin")?;
    let arc_path = Arc::new(CachedChecker(path));
    let mut file = fs::File::from_std(file);
    use tokio::io::AsyncWriteExt;
    file.write_all(&checker_bin).await?;
    file.flush().await?;
    file.set_permissions(std::fs::Permissions::from_mode(0o755)).await?;
    drop(file);
    let mut cache = CHECKER_BINARY_CACHE.lock().await;
    cache.insert(cache_key, arc_path.clone());

    Ok(arc_path)
}

/// Wykonuje przygotowane zgłoszenie na JEDNYM przypadku testowym w świeżej sesji `isolate --cg`:
/// - `/box` jest zamontowany wyłącznie do odczytu (`--dir=/box=...`),
/// - `/tmp` i `/dev/shm` są odmontowane (`--dir=/tmp=`, `--dir=/dev/shm=`),
/// - wejście testowe `input.in` jest przekazywane zero-copy przez deskryptor `stdin`,
/// - wzorcowe wyjście `expected.out` jest wczytywane leniwie dopiero po bezbłędnym zakończeniu programu.
pub async fn run_single_test(
    config: &Config,
    box_id: u32,
    submission_id: i64,
    eval_mode: EvalMode,
    prepared: &PreparedSubmission,
    compiled_checker_path: Option<&Path>,
    limits: ProblemLimits,
    test_case: &TestCaseSpec,
) -> Result<TestRunOutcome> {
    let input_host_path = resolve_safe_problem_path(&config.problems_dir, &test_case.input_path)?;
    let expected_host_path =
        resolve_safe_problem_path(&config.problems_dir, &test_case.expected_output_path)?;

    let input_path_clone = input_host_path.clone();
    let input_file = tokio::task::spawn_blocking(move || {
        open_verified_host_regular_file_sync(&input_path_clone)
    })
    .await
    .context("Przerwano otwieranie pliku wejściowego")?
    .with_context(|| {
        format!(
            "Brak poprawnego pliku wejściowego dla testu '{}': {}",
            test_case.name,
            input_host_path.display()
        )
    })?;

    let time_limit_sec = (limits.time_limit_ms as f64) / 1000.0;
    let wall_time_limit_sec = (time_limit_sec * 2.5).max(3.0);
    let cg_mem_limit_kb = limits.memory_limit_kb as u32;

    // =========================================================================
    // KROK A: Uruchomienie kodu studenta w całkowicie niemodyfikowalnym systemie plików
    // =========================================================================
    let mut run_session = IsolateSession::init(&config.isolate_bin, box_id, submission_id).await?;
    let (io_guard, out_file, err_file) = HostIoFiles::create(submission_id)?;

    let mut run_args = vec![
        "--cg".to_string(),
        "--silent".to_string(),
        format!("--box-id={box_id}"),
        format!("--processes={}", config.run_max_processes),
        format!("--open-files={}", config.run_open_files),
        "--core=0".to_string(),
        format!("--dir=/box={}", prepared.app_dir.display()),
        "--dir=/tmp=".to_string(),
        "--dir=/dev/shm=".to_string(),
        format!("--time={time_limit_sec:.3}"),
        format!("--extra-time={:.2}", config.run_extra_time_sec),
        format!("--wall-time={wall_time_limit_sec:.2}"),
        format!("--cg-mem={cg_mem_limit_kb}"),
        format!("--fsize={}", config.run_fsize_kb),
        format!("--meta={}", run_session.meta_path.display()),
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

    if prepared.is_python {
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
            .stdin(Stdio::from(input_file))
            .stdout(Stdio::from(out_file))
            .stderr(Stdio::from(err_file))
            .kill_on_drop(true)
            .status(),
    )
    .await
    .context("Host timeout podczas wykonywania programu w `isolate`")?
    .context("Błąd wywołania procesu `isolate` podczas uruchamiania programu")?;

    let run_meta = read_meta_file(&run_session.meta_path)
        .await
        .context("Brak pliku `--meta` po wykonaniu programu")?;
    run_session.cleanup().await;
    drop(run_session);

    debug!(
        submission_id,
        box_id,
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
        bail!(
            "Błąd wewnętrzny isolate (XX) na teście '{}': {:?}",
            test_case.name,
            run_meta.message
        );
    }

    let time_ms = run_meta.time_ms();
    let memory_kb = run_meta.cg_mem_kb;

    // 1. Sprawdzenie OOM / SIGXFSZ / TLE / MLE / RE z pliku `--meta` (bez wczytywania pliku wzorcowego!)
    if run_meta.cg_oom_killed {
        return Ok(TestRunOutcome {
            status: SubmissionStatus::MemoryLimitExceeded,
            execution_time_ms: time_ms,
            memory_kb,
            diagnostic: None,
        });
    }

    if run_meta.exitsig == Some(libc::SIGXFSZ) {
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
        let diag = if test_case.is_sample {
            let stderr_txt =
                read_truncated_utf8_safe(&io_guard.err_path, MAX_SANITIZER_STDERR_BYTES).await?;
            extract_sanitizer_diagnostic(&stderr_txt).or_else(|| {
                if prepared.is_python {
                    stderr_txt
                        .lines()
                        .rev()
                        .map(str::trim)
                        .find(|line| !line.is_empty())
                        .map(|line| sanitize_for_pg_text(&truncate_chars(line, 240)))
                } else {
                    None
                }
            })
        } else {
            None
        };
        return Ok(TestRunOutcome {
            status: SubmissionStatus::RuntimeError,
            execution_time_ms: time_ms,
            memory_kb,
            diagnostic: diag,
        });
    }

    // =========================================================================
    // KROK B: Weryfikacja wyjścia — osobna piaskownica ze sprawdzaczką `testlib.h` LUB porównanie wzorca
    // =========================================================================
    if fs::metadata(&io_guard.out_path).await?.len() > MAX_USER_OUTPUT_BYTES as u64 {
        return Ok(TestRunOutcome {
            status: SubmissionStatus::WrongAnswer,
            execution_time_ms: time_ms,
            memory_kb,
            diagnostic: None,
        });
    }

    if let Some(checker_path) = compiled_checker_path {
        let status = run_testlib_checker_in_isolate(
            config,
            box_id,
            submission_id,
            checker_path,
            &input_host_path,
            &io_guard.out_path,
            &expected_host_path,
        )
        .await?;

        return Ok(TestRunOutcome {
            status,
            execution_time_ms: time_ms,
            memory_kb,
            diagnostic: None,
        });
    }

    let user_out_read =
        read_sandbox_regular_file_bounded(&io_guard.out_path, MAX_USER_OUTPUT_BYTES).await?;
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

    if actual_bytes.contains(&0) {
        return Ok(TestRunOutcome {
            status: SubmissionStatus::WrongAnswer,
            execution_time_ms: time_ms,
            memory_kb,
            diagnostic: None,
        });
    }

    let Ok(actual_output) = std::str::from_utf8(&actual_bytes) else {
        return Ok(TestRunOutcome {
            status: SubmissionStatus::WrongAnswer,
            execution_time_ms: time_ms,
            memory_kb,
            diagnostic: None,
        });
    };

    // Leniwy, bezpieczny odczyt wzorca dopiero gdy wyjście studenta przeszło walidację rozmiaru i UTF-8.
    let expected_bytes = match read_sandbox_regular_file_bounded(
        &expected_host_path,
        crate::admin::MAX_SINGLE_UNPACKED_BYTES,
    )
    .await?
    {
        BoundedFileRead::Complete(bytes) => bytes,
        _ => {
            bail!(
                "Brak poprawnego pliku wzorcowego dla testu '{}': {}",
                test_case.name,
                expected_host_path.display()
            );
        }
    };
    let expected_output = String::from_utf8_lossy(&expected_bytes);

    if outputs_match(actual_output, &expected_output) {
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

/// Przygotowuje plik wejściowy do read-only katalogu sprawdzaczki: używa szybkiego `hard_link` (0 kopiowania),
/// jeśli plik jest odczytywalny dla innych (`o+r`) i leży na tym samym systemie plików; w przeciwnym razie kopiuje z `0644`.
fn stage_readonly_file_sync(src: &Path, dst: &Path, mode: u32) -> Result<()> {
    let mut file = open_verified_host_regular_file_sync(src)?;
    let meta = file.metadata()?;
    let need_exec = (mode & 0o111) != 0;
    let world_ok = (meta.permissions().mode() & 0o004) != 0
        && (!need_exec || (meta.permissions().mode() & 0o001) != 0);

    if world_ok && std::fs::hard_link(src, dst).is_ok() {
        let linked = std::fs::symlink_metadata(dst)?;
        if linked.dev() == meta.dev() && linked.ino() == meta.ino() {
            return Ok(());
        }
        std::fs::remove_file(dst)?;
    }

    let mut output = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(dst)?;
    std::io::copy(&mut file, &mut output)
        .with_context(|| format!("Błąd kopiowania pliku do stagingu sprawdzaczki: {}", src.display()))?;
    output.set_permissions(std::fs::Permissions::from_mode(mode))?;
    Ok(())
}

struct CheckerStageDir(PathBuf);

impl Drop for CheckerStageDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Uruchamia skompilowaną sprawdzaczkę `testlib.h` w ODDZIELNEJ sesji `isolate` z read-only `/box`
/// (`./checker input.in user.out answer.ans`).
async fn run_testlib_checker_in_isolate(
    config: &Config,
    box_id: u32,
    submission_id: i64,
    checker_host_path: &Path,
    input_host_path: &Path,
    user_out_host_path: &Path,
    answer_host_path: &Path,
) -> Result<SubmissionStatus> {
    let work_root = ensure_private_work_root()?;
    let seq = FILE_SEQ_COUNTER.fetch_add(1, Ordering::Relaxed);
    let stage_path = work_root.join(format!("chk_{submission_id}_{seq}"));
    fs::create_dir(&stage_path).await?;
    fs::set_permissions(&stage_path, std::fs::Permissions::from_mode(0o755)).await?;
    let stage_guard = CheckerStageDir(stage_path.clone());

    let chk_src = checker_host_path.to_path_buf();
    let in_src = input_host_path.to_path_buf();
    let uo_src = user_out_host_path.to_path_buf();
    let ans_src = answer_host_path.to_path_buf();
    let st_clone = stage_path.clone();

    tokio::task::spawn_blocking(move || -> Result<()> {
        // `user_out` miał prawa 0600, nadajemy mu 0644 przed utworzeniem twardego dowiązania (zero-copy!).
        std::fs::set_permissions(&uo_src, std::fs::Permissions::from_mode(0o644))?;
        stage_readonly_file_sync(&chk_src, &st_clone.join("checker"), 0o755)?;
        stage_readonly_file_sync(&in_src, &st_clone.join("input.in"), 0o644)?;
        stage_readonly_file_sync(&uo_src, &st_clone.join("user.out"), 0o644)?;
        stage_readonly_file_sync(&ans_src, &st_clone.join("answer.ans"), 0o644)?;
        Ok(())
    })
    .await
    .context("Przerwano przygotowanie plików sprawdzaczki")??;

    let mut chk_session = IsolateSession::init(&config.isolate_bin, box_id, submission_id).await?;

    let args = vec![
        "--cg".to_string(),
        "--silent".to_string(),
        format!("--box-id={box_id}"),
        format!("--processes={}", config.run_max_processes),
        format!("--open-files={}", config.run_open_files),
        "--core=0".to_string(),
        format!("--dir=/box={}", stage_guard.0.display()),
        "--dir=/tmp=".to_string(),
        "--dir=/dev/shm=".to_string(),
        "--time=5.0".to_string(),
        "--wall-time=10.0".to_string(),
        "--cg-mem=262144".to_string(),
        "--fsize=4096".to_string(),
        format!("--meta={}", chk_session.meta_path.display()),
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
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status(),
    )
    .await
    .context("Host timeout podczas działania sprawdzaczki testlib.h")?
    .context("Błąd wywołania isolate dla sprawdzaczki testlib.h")?;

    let meta = read_meta_file(&chk_session.meta_path).await?;
    chk_session.cleanup().await;
    drop(stage_guard);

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

/// Bezalokacyjne porównanie wyjścia z wzorcem (`O(1)` dodatkowej pamięci RAM):
/// ignoruje białe znaki na końcu każdego wiersza oraz puste wiersze na końcu pliku,
/// przerywając natychmiast na pierwszym niezgodnym wierszu.
pub fn outputs_match(actual: &str, expected: &str) -> bool {
    actual
        .trim_end()
        .lines()
        .map(str::trim_end)
        .eq(expected.trim_end().lines().map(str::trim_end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    fn test_config() -> Config {
        Config {
            database_url: String::new(),
            redis_url: String::new(),
            redis_queue_key: String::new(),
            listen_addr: String::new(),
            isolate_bin: PathBuf::from("/usr/local/bin/isolate"),
            problems_dir: PathBuf::from("./problems"),
            include_dir: PathBuf::from("./include"),
            frontend_dist_dir: PathBuf::from("./frontend/dist"),
            worker_box_id: 550,
            worker_min_count: 1,
            worker_max_count: 2,
            worker_idle_timeout_secs: 30,
            db_max_connections: 16,
            max_active_submissions_per_user: 4,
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
        }
    }

    #[test]
    fn cached_checker_survives_eviction_until_worker_finishes() {
        let (path, file) = create_private_temp_file("cache_test", 0, "bin").unwrap();
        drop(file);
        let worker = Arc::new(CachedChecker(path.clone()));
        let mut cache = BoundedArtifactCache::new();
        cache.insert(String::from("first"), Arc::clone(&worker));
        for key in 0..MAX_ARTIFACT_CACHE_ENTRIES {
            let (other, _) = create_private_temp_file("cache_test", 0, "bin").unwrap();
            cache.insert(key.to_string(), Arc::new(CachedChecker(other)));
        }
        assert!(cache.get("first").is_none());
        assert!(path.exists());
        drop(worker);
        assert!(!path.exists());
    }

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
    fn compares_outputs_ignoring_trailing_whitespace_zero_alloc() {
        assert!(outputs_match("42", "42\n"));
        assert!(outputs_match("42   \r\n\n", "42\n"));
        assert!(outputs_match("", "   \n\t\r\n"));
        assert!(outputs_match("\n42\n\n", "   \n42   "));
        assert!(!outputs_match("\n42\n", "42\n"));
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

        assert!(open_verified_host_regular_file_sync(&fifo).is_err());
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
    fn creates_unique_submission_meta_file_with_0600_mode_inside_0700_dir() {
        let sub_id = 987_654_321_i64;
        let p1 = create_submission_meta_file(sub_id).unwrap();
        let p2 = create_submission_meta_file(sub_id).unwrap();
        assert_ne!(p1, p2);

        let parent_mode =
            std::fs::metadata(p1.parent().unwrap()).unwrap().permissions().mode() & 0o777;
        assert_eq!(parent_mode, 0o700);

        let mode = std::fs::metadata(&p1).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        std::fs::remove_file(&p1).unwrap();
        std::fs::remove_file(&p2).unwrap();
    }

    #[test]
    fn formats_compiler_timeout_and_oom_preserving_partial_stderr() {
        let cfg = test_config();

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

    #[tokio::test]
    async fn c_unit_isolates_harness_source_and_blocks_process_or_disk_abuse() {
        let cfg = test_config();
        if !cfg.isolate_bin.exists() {
            return;
        }

        // 1. Próba odczytu `harness.c` przez `#include "harness.c"` w kodzie studenta musi zakończyć się CE
        let leak_attempt = r#"#include "harness.c""#;
        let ce = compile_submission(
            &cfg,
            551,
            10001,
            EvalMode::CUnit,
            Language::C17,
            Some("4/harness.c"),
            leak_attempt,
        )
        .await
        .unwrap();
        match ce {
            CompilationOutcome::CompilationError { compiler_output } => {
                assert!(compiler_output.contains("No such file or directory"));
                assert!(!compiler_output.contains("SUITE_1_MIXED"));
            }
            CompilationOutcome::Success { .. } => {
                panic!("Oczekiwano błędu kompilacji przy próbie #include \"harness.c\"");
            }
        }

        // 2. Próba utworzenia nowego procesu (`os.fork`) lub zapisu pliku na dysk podczas wykonania musi zostać zablokowana
        let py_probe = r#"
import os, sys
# Próba zapisu w /box i /tmp musi rzucić wyjątek EROFS / ENOENT
for p in ["/box/evil", "/tmp/evil", "/dev/shm/evil"]:
    try:
        open(p, "w").write("x")
        print("WRITABLE_BUG")
        sys.exit(0)
    except OSError:
        pass
# Próba utworzenia procesu potomnego musi rzucić BlockingIOError / OSError (EAGAIN)
try:
    pid = os.fork()
    print("FORK_ALLOWED_BUG", pid)
except OSError:
    a, b = map(int, sys.stdin.read().split())
    print(a + b)
"#;
        let comp = compile_submission(
            &cfg,
            552,
            10002,
            EvalMode::CppIo,
            Language::Python3,
            None,
            py_probe,
        )
        .await
        .unwrap();
        let CompilationOutcome::Success { binary, .. } = comp else {
            panic!("Skrypt testowy Pythona powinien przejść py_compile");
        };

        let prepared = PreparedSubmission::create(10002, EvalMode::CppIo, Language::Python3, &binary)
            .await
            .unwrap();
        let tc = TestCaseSpec {
            is_sample: true,
            id: 1,
            ordinal: 1,
            name: "1".into(),
            input_path: "1/1.in".into(),
            expected_output_path: "1/1.out".into(),
            points: 25,
            group_number: 1,
        };
        let outcome = run_single_test(
            &cfg,
            552,
            10002,
            EvalMode::CppIo,
            &prepared,
            None,
            ProblemLimits {
                time_limit_ms: 1000,
                memory_limit_kb: 262_144,
            },
            &tc,
        )
        .await
        .unwrap();
        assert_eq!(outcome.status, SubmissionStatus::Ok);
    }
}
