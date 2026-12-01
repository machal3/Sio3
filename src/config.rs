use std::env;
use std::path::PathBuf;

use anyhow::{bail, Context, Result};

#[derive(Debug, Clone)]
pub struct Config {
    pub database_url: String,
    pub redis_url: String,
    pub redis_queue_key: String,
    pub listen_addr: String,
    pub isolate_bin: PathBuf,
    pub problems_dir: PathBuf,
    pub include_dir: PathBuf,
    pub frontend_dist_dir: PathBuf,
    /// Początkowy `box_id` dla puli piaskownic `isolate` (`worker_box_id .. worker_box_id + worker_max_count`).
    pub worker_box_id: u32,
    /// Minimalna liczba stale uruchomionych workerów.
    pub worker_min_count: usize,
    /// Maksymalna liczba workerów uruchamianych dynamicznie pod obciążeniem.
    pub worker_max_count: usize,
    /// Czas bezczynności (w sekundach), po którym nadmiarowy worker kończy pracę.
    pub worker_idle_timeout_secs: u64,
    /// Rozmiar puli połączeń PostgreSQL.
    pub db_max_connections: u32,
    /// Maksymalna liczba równoczesnych zgłoszeń (`PENDING` + `RUNNING`) na jednego studenta.
    pub max_active_submissions_per_user: i64,
    /// Flaga `Secure` ciasteczka sesji — włącz (`COOKIE_SECURE=true`), gdy serwer stoi za HTTPS.
    pub cookie_secure: bool,

    // Twarde limity kompilacji g++/gcc wewnątrz isolate
    pub compile_time_limit_sec: f64,
    pub compile_wall_time_limit_sec: f64,
    pub compile_cg_mem_kb: u32,
    pub compile_max_processes: u32,
    pub compile_fsize_kb: u32,

    // Stałe bezpieczeństwa dla pojedynczego uruchomienia testu
    pub run_max_processes: u32,
    pub run_open_files: u32,
    pub run_extra_time_sec: f64,
    pub run_fsize_kb: u32,
}

impl Config {
    pub fn default_max_workers() -> usize {
        std::thread::available_parallelism()
            .map(|n| n.get().clamp(2, 16))
            .unwrap_or(4)
    }

    pub fn from_env() -> Result<Self> {
        let database_url = env::var("DATABASE_URL")
            .context("Brak wymaganej zmiennej środowiskowej DATABASE_URL")?;

        let redis_url =
            env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379/".to_string());

        let redis_queue_key = env::var("REDIS_QUEUE_KEY")
            .unwrap_or_else(|_| "pw_judge:submissions_queue".to_string());

        let listen_addr =
            env::var("LISTEN_ADDR").unwrap_or_else(|_| "0.0.0.0:3000".to_string());

        let isolate_bin = PathBuf::from(
            env::var("ISOLATE_BIN").unwrap_or_else(|_| "/usr/local/bin/isolate".to_string()),
        );

        let problems_dir = PathBuf::from(
            env::var("PROBLEMS_DIR").unwrap_or_else(|_| "./problems".to_string()),
        );

        let include_dir = PathBuf::from(
            env::var("INCLUDE_DIR").unwrap_or_else(|_| "./include".to_string()),
        );

        let frontend_dist_dir = PathBuf::from(
            env::var("FRONTEND_DIST_DIR").unwrap_or_else(|_| "./frontend/dist".to_string()),
        );

        let worker_box_id = env::var("WORKER_BOX_ID")
            .unwrap_or_else(|_| "1".to_string())
            .parse::<u32>()
            .context("WORKER_BOX_ID musi być liczbą całkowitą nieujemną (np. 1)")?;

        let default_max = Self::default_max_workers();
        let worker_max_count = match env::var("WORKER_MAX_COUNT") {
            Ok(v) if !v.trim().is_empty() => v
                .trim()
                .parse::<usize>()
                .context("WORKER_MAX_COUNT musi być dodatnią liczbą całkowitą (1..=64)")?,
            _ => default_max,
        };
        if !(1..=64).contains(&worker_max_count) {
            bail!("WORKER_MAX_COUNT musi mieścić się w przedziale 1..=64");
        }

        let default_min = worker_max_count.min(2);
        let worker_min_count = match env::var("WORKER_MIN_COUNT") {
            Ok(v) if !v.trim().is_empty() => v
                .trim()
                .parse::<usize>()
                .context("WORKER_MIN_COUNT musi być dodatnią liczbą całkowitą")?,
            _ => default_min,
        };
        if worker_min_count == 0 || worker_min_count > worker_max_count {
            bail!(
                "WORKER_MIN_COUNT ({worker_min_count}) musi być w przedziale 1..=WORKER_MAX_COUNT ({worker_max_count})"
            );
        }

        if worker_box_id.checked_add(worker_max_count as u32).is_none()
            || worker_box_id + (worker_max_count as u32) > 65_535
        {
            bail!(
                "Zakres box_id ({worker_box_id}..{}) przekracza dopuszczalną pulę UID piaskownicy isolate (65535)",
                worker_box_id.saturating_add(worker_max_count as u32)
            );
        }

        let worker_idle_timeout_secs = match env::var("WORKER_IDLE_TIMEOUT_SECS") {
            Ok(v) if !v.trim().is_empty() => v
                .trim()
                .parse::<u64>()
                .context("WORKER_IDLE_TIMEOUT_SECS musi być liczbą całkowitą >= 5")?
                .max(5),
            _ => 30,
        };

        let default_db_conns = ((worker_max_count as u32) * 2 + 12).clamp(16, 64);
        let db_max_connections = match env::var("DB_MAX_CONNECTIONS") {
            Ok(v) if !v.trim().is_empty() => v
                .trim()
                .parse::<u32>()
                .context("DB_MAX_CONNECTIONS musi być dodatnią liczbą całkowitą")?
                .clamp(4, 100),
            _ => default_db_conns,
        };

        let max_active_submissions_per_user = match env::var("MAX_ACTIVE_SUBMISSIONS_PER_USER") {
            Ok(v) if !v.trim().is_empty() => v
                .trim()
                .parse::<i64>()
                .context("MAX_ACTIVE_SUBMISSIONS_PER_USER musi być dodatnią liczbą całkowitą")?
                .clamp(1, 50),
            _ => 4,
        };

        let cookie_secure = env::var("COOKIE_SECURE")
            .map(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"))
            .unwrap_or(false);

        Ok(Self {
            database_url,
            redis_url,
            redis_queue_key,
            listen_addr,
            isolate_bin,
            problems_dir,
            include_dir,
            frontend_dist_dir,
            worker_box_id,
            worker_min_count,
            worker_max_count,
            worker_idle_timeout_secs,
            db_max_connections,
            max_active_submissions_per_user,
            cookie_secure,
            compile_time_limit_sec: 10.0,
            compile_wall_time_limit_sec: 15.0,
            compile_cg_mem_kb: 524_288, // 512 MiB
            compile_max_processes: 16,
            compile_fsize_kb: 65_536, // 64 MiB
            run_max_processes: 1,
            run_open_files: 64,
            run_extra_time_sec: 0.2,
            run_fsize_kb: 65_536, // 64 MiB
        })
    }
}
