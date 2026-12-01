use std::env;
use std::path::PathBuf;

use anyhow::{Context, Result};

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
    pub worker_box_id: u32,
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
