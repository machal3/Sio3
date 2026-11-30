mod admin;
mod api;
mod config;
mod db;
mod models;
mod queue;
mod sandbox;
mod worker;

use anyhow::{Context, Result};
use sqlx::postgres::PgPoolOptions;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tracing::info;
use tracing_subscriber::EnvFilter;

use crate::api::{build_router, AppState};
use crate::config::Config;
use crate::queue::RedisQueue;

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

    let pool = PgPoolOptions::new()
        .max_connections(10)
        .connect(&config.database_url)
        .await
        .context("Nie udało się połączyć z bazą PostgreSQL")?;

    db::init_and_migrate(&pool).await?;
    worker::recover_interrupted_submissions(&pool).await?;

    let queue = RedisQueue::new(&config.redis_url, config.redis_queue_key.clone())?;

    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    let worker_handle = tokio::spawn(worker::run_worker(
        config.clone(),
        pool.clone(),
        queue.clone(),
        shutdown_rx,
    ));

    let app = build_router(AppState {
        db: pool,
        queue,
        problems_dir: config.problems_dir.clone(),
        frontend_dist_dir: config.frontend_dist_dir.clone(),
        admin_token: config.admin_token.clone(),
    });

    let listener = TcpListener::bind(&config.listen_addr)
        .await
        .with_context(|| format!("Nie udało się zbindować portu HTTP na {}", config.listen_addr))?;

    info!(
        addr = %config.listen_addr,
        static_dir = %config.frontend_dist_dir.display(),
        "Serwer HTTP pw-judge wystartował"
    );

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal(shutdown_tx))
        .await
        .context("Błąd działania serwera HTTP axum")?;

    let _ = worker_handle.await;

    info!("System pw-judge zakończył działanie");
    Ok(())
}

async fn shutdown_signal(shutdown_tx: watch::Sender<bool>) {
    if tokio::signal::ctrl_c().await.is_ok() {
        info!("Odebrano sygnał Ctrl+C — rozpoczynam bezpieczne zamykanie...");
    }
    let _ = shutdown_tx.send(true);
}
