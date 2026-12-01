mod admin;
mod api;
mod auth;
mod config;
mod db;
mod group_members;
mod ranking;
mod models;
mod queue;
mod sandbox;
mod scoring;
mod test_admin;
mod worker;

use std::net::SocketAddr;

use anyhow::{Context, Result};
use sqlx::postgres::PgPoolOptions;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tracing::info;
use tracing_subscriber::EnvFilter;

use crate::api::{build_router, AppState};
use crate::config::Config;
use crate::queue::RedisQueue;
use crate::worker::WorkerMetrics;

#[tokio::main]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("pw_judge=info,sqlx=warn")),
        )
        .init();

    let config = Config::from_env()?;

    let local_only = ["127.0.0.1:", "localhost:", "[::1]:"]
        .iter()
        .any(|prefix| config.listen_addr.starts_with(prefix));
    if !local_only && !config.cookie_secure {
        tracing::warn!(
            addr = %config.listen_addr,
            "Serwer nasłuchuje w sieci po HTTP, a COOKIE_SECURE=false — hasła i sesje idą jawnym tekstem. \
             Wystaw aplikację przez HTTPS (reverse proxy), ustaw LISTEN_ADDR=127.0.0.1:3000 i COOKIE_SECURE=true."
        );
    }

    let pool = PgPoolOptions::new()
        .max_connections(config.db_max_connections)
        .connect(&config.database_url)
        .await
        .context("Nie udało się połączyć z bazą PostgreSQL")?;

    db::init_and_migrate(&pool).await?;

    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("create-admin") {
        let username = args
            .get(2)
            .context("Użycie: pw-judge create-admin <login>")?;
        return auth::create_admin_cli(&pool, username).await;
    }
    worker::recover_interrupted_submissions(&pool).await?;

    let queue = RedisQueue::new(&config.redis_url, config.redis_queue_key.clone())?;
    let worker_metrics = WorkerMetrics::new(config.worker_min_count, config.worker_max_count);

    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    sandbox::remove_stale_work_roots();
    // Budujemy PCH od razu, żeby pierwsze zgłoszenie C++ nie czekało na nie kilku sekund.
    tokio::spawn(async {
        sandbox::stdcpp_pch_dir("-std=c++20").await;
        sandbox::stdcpp_pch_dir("-std=c++17").await;
    });

    let worker_pool_handle = tokio::spawn(worker::run_worker_pool(
        config.clone(),
        pool.clone(),
        queue.clone(),
        worker_metrics.clone(),
        shutdown_rx,
    ));

    let app = build_router(AppState {
        db: pool,
        queue,
        problems_dir: config.problems_dir.clone(),
        frontend_dist_dir: config.frontend_dist_dir.clone(),
        cookie_secure: config.cookie_secure,
        worker_metrics,
        max_active_submissions_per_user: config.max_active_submissions_per_user,
    });

    let listener = TcpListener::bind(&config.listen_addr)
        .await
        .with_context(|| format!("Nie udało się zbindować portu HTTP na {}", config.listen_addr))?;

    info!(
        addr = %config.listen_addr,
        static_dir = %config.frontend_dist_dir.display(),
        min_workers = config.worker_min_count,
        max_workers = config.worker_max_count,
        "Serwer HTTP pw-judge wystartował"
    );

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal(shutdown_tx))
    .await
    .context("Błąd działania serwera HTTP axum")?;

    let _ = worker_pool_handle.await;

    info!("System pw-judge zakończył działanie");
    Ok(())
}

async fn shutdown_signal(shutdown_tx: watch::Sender<bool>) {
    if tokio::signal::ctrl_c().await.is_ok() {
        info!("Odebrano sygnał Ctrl+C — rozpoczynam bezpieczne zamykanie...");
    }
    let _ = shutdown_tx.send(true);
}
