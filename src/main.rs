mod models;
mod worker;

use std::env;
use std::net::SocketAddr;
use std::path::PathBuf;

use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use redis::AsyncCommands;
use sqlx::{postgres::PgPoolOptions, PgPool};
use tracing::{error, info};

use crate::models::{
    ErrorResponse, HealthResponse, SubmissionDetails, SubmitRequest, SubmitResponse,
};

#[derive(Clone)]
struct AppState {
    db: PgPool,
    redis: redis::Client,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let base_dir = resolve_base_dir();
    let _ = dotenvy::from_path(base_dir.join(".env"));
    dotenvy::dotenv().ok();

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "pw_judge=info,info".into()),
        )
        .init();

    let database_url = env::var("DATABASE_URL")
        .expect("DATABASE_URL must be set in environment or .env file");
    let redis_url = env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_string());

    let db = PgPoolOptions::new()
        .max_connections(10)
        .connect(&database_url)
        .await?;

    let redis = redis::Client::open(redis_url.as_str())?;
    {
        let mut conn = redis.get_multiplexed_async_connection().await?;
        let _: String = redis::cmd("PING").query_async(&mut conn).await?;
    }

    info!("Connected to PostgreSQL and Redis successfully");

    let worker_db = db.clone();
    let worker_redis = redis.clone();
    let worker_base_dir = base_dir.clone();
    tokio::spawn(async move {
        worker::run_worker_loop(worker_db, worker_redis, worker_base_dir).await;
    });

    let state = AppState { db, redis };

    let app = Router::new()
        .route("/health", get(health_handler))
        .route("/submit", post(submit_handler))
        .route("/submissions/:id", get(get_submission_handler))
        .with_state(state);

    let addr = SocketAddr::from(([0, 0, 0, 0], 8080));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    info!("Sio3 v0.1 HTTP server listening on {}", addr);

    axum::serve(listener, app).await?;
    Ok(())
}

fn resolve_base_dir() -> PathBuf {
    if let Ok(dir) = env::var("SIO3_BASE_DIR") {
        return PathBuf::from(dir);
    }
    let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if cwd.join("problems").is_dir() {
        return cwd;
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(root) = exe.parent().and_then(|p| p.parent()).and_then(|p| p.parent()) {
            if root.join("problems").is_dir() {
                return root.to_path_buf();
            }
        }
    }
    cwd
}

async fn health_handler(State(state): State<AppState>) -> (StatusCode, Json<HealthResponse>) {
    let pg_ok = sqlx::query_scalar!("SELECT 1::int4")
        .fetch_one(&state.db)
        .await
        .is_ok();

    let redis_ok = match state.redis.get_multiplexed_async_connection().await {
        Ok(mut conn) => redis::cmd("PING")
            .query_async::<String>(&mut conn)
            .await
            .is_ok(),
        Err(_) => false,
    };

    if pg_ok && redis_ok {
        (
            StatusCode::OK,
            Json(HealthResponse {
                status: "ok",
                postgres: "connected",
                redis: "connected",
            }),
        )
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(HealthResponse {
                status: "degraded",
                postgres: if pg_ok { "connected" } else { "disconnected" },
                redis: if redis_ok { "connected" } else { "disconnected" },
            }),
        )
    }
}

async fn submit_handler(
    State(state): State<AppState>,
    Json(payload): Json<SubmitRequest>,
) -> Result<Json<SubmitResponse>, (StatusCode, Json<ErrorResponse>)> {
    if payload.source_code.trim().is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ErrorResponse {
                error: "source_code must not be empty".to_string(),
            }),
        ));
    }

    let rec = sqlx::query!(
        r#"
        INSERT INTO submissions (problem_id, source_code, status)
        VALUES ($1, $2, 'QUEUED')
        RETURNING id
        "#,
        payload.problem_id,
        payload.source_code
    )
    .fetch_one(&state.db)
    .await
    .map_err(|err| {
        error!("Database error on INSERT submission: {}", err);
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ErrorResponse {
                error: "Failed to save submission".to_string(),
            }),
        )
    })?;

    let mut redis_conn = state
        .redis
        .get_multiplexed_async_connection()
        .await
        .map_err(|err| {
            error!("Redis connection error on LPUSH: {}", err);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "Failed to connect to queue".to_string(),
                }),
            )
        })?;

    let _: usize = redis_conn
        .lpush("judge_queue", rec.id)
        .await
        .map_err(|err| {
            error!("Redis LPUSH error for submission {}: {}", rec.id, err);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "Failed to enqueue submission".to_string(),
                }),
            )
        })?;

    Ok(Json(SubmitResponse {
        submission_id: rec.id,
        status: "QUEUED",
    }))
}

async fn get_submission_handler(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<i32>,
) -> Result<Json<SubmissionDetails>, (StatusCode, Json<ErrorResponse>)> {
    let sub = sqlx::query_as!(
        SubmissionDetails,
        r#"
        SELECT id, problem_id, status, time_ms, memory_kb, compiler_output
        FROM submissions
        WHERE id = $1
        "#,
        id
    )
    .fetch_optional(&state.db)
    .await
    .map_err(|err| {
        error!("Database error fetching submission {}: {}", id, err);
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ErrorResponse {
                error: "Database query failed".to_string(),
            }),
        )
    })?;

    match sub {
        Some(details) => Ok(Json(details)),
        None => Err((
            StatusCode::NOT_FOUND,
            Json(ErrorResponse {
                error: format!("Submission {} not found", id),
            }),
        )),
    }
}
