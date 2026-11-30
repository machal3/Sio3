use std::path::PathBuf;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};
use sqlx::PgPool;
use tokio::fs;
use tokio::time::timeout;
use tower_http::services::{ServeDir, ServeFile};
use tracing::{error, info, warn};

use crate::models::{
    CreateSubmissionRequest, CreateSubmissionResponse, ListSubmissionsQuery, ProblemDetailDto,
    ProblemSummaryDto, ProblemTestCaseInfoDto, SubmissionDto, SubmissionStatus,
    SubmissionSummaryDto, TestResultDto,
};
use crate::queue::RedisQueue;
use crate::sandbox::resolve_safe_problem_path;

/// Maksymalny rozmiar przesłanego kodu źródłowego (256 KiB).
const MAX_SOURCE_CODE_BYTES: usize = 256 * 1024;
/// Maksymalny rozmiar pojedynczego przykładu wyświetlanego w treści zadania (8 KiB).
const MAX_SAMPLE_PREVIEW_BYTES: usize = 8 * 1024;

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub queue: RedisQueue,
    pub problems_dir: PathBuf,
    pub frontend_dist_dir: PathBuf,
}

type ApiError = (StatusCode, Json<Value>);

pub fn build_router(state: AppState) -> Router {
    let index_file = state.frontend_dist_dir.join("index.html");
    let spa_service =
        ServeDir::new(&state.frontend_dist_dir).not_found_service(ServeFile::new(index_file));

    Router::new()
        .nest("/api", api_routes())
        .merge(api_routes())
        .fallback_service(spa_service)
        .with_state(state)
}

fn api_routes() -> Router<AppState> {
    Router::new()
        .route("/health", get(health_check))
        .route("/problems", get(list_problems))
        .route("/problems/:id", get(get_problem))
        .route(
            "/submissions",
            get(list_submissions).post(create_submission),
        )
        .route("/submissions/:id", get(get_submission))
}

async fn health_check(State(state): State<AppState>) -> (StatusCode, Json<Value>) {
    let pg_check = timeout(
        Duration::from_millis(1500),
        sqlx::query_scalar!("SELECT 1::int4 AS \"one!\"").fetch_one(&state.db),
    )
    .await;

    let pg_ok = matches!(pg_check, Ok(Ok(1)));
    let redis_ok = state.queue.ping().await.is_ok();

    let status_code = if pg_ok && redis_ok {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };

    let body = json!({
        "status": if pg_ok && redis_ok { "ok" } else { "degraded" },
        "service": "pw-judge",
        "stage": "v0.4",
        "checks": {
            "postgres": if pg_ok { "ok" } else { "down" },
            "redis": if redis_ok { "ok" } else { "down" },
        }
    });

    (status_code, Json(body))
}

async fn list_problems(
    State(state): State<AppState>,
) -> Result<Json<Vec<ProblemSummaryDto>>, ApiError> {
    let problems = sqlx::query_as!(
        ProblemSummaryDto,
        r#"
        SELECT
            p.id,
            p.slug,
            p.title,
            p.eval_mode,
            (p.checker_path IS NOT NULL) AS "has_custom_checker!",
            p.time_limit_ms,
            p.memory_limit_kb,
            COUNT(tc.id) AS "test_count!"
        FROM problems p
        LEFT JOIN test_cases tc ON tc.problem_id = p.id
        GROUP BY p.id
        ORDER BY p.id ASC
        "#
    )
    .fetch_all(&state.db)
    .await
    .map_err(|err| {
        error!(error = %err, "Błąd pobierania listy zadań");
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Nie udało się pobrać listy zadań",
        )
    })?;

    Ok(Json(problems))
}

async fn get_problem(
    State(state): State<AppState>,
    Path(id): Path<i32>,
) -> Result<Json<ProblemDetailDto>, ApiError> {
    let problem = sqlx::query!(
        r#"
        SELECT
            id,
            slug,
            title,
            statement,
            eval_mode,
            (checker_path IS NOT NULL) AS "has_custom_checker!",
            starter_code,
            time_limit_ms,
            memory_limit_kb
        FROM problems
        WHERE id = $1
        "#,
        id
    )
    .fetch_optional(&state.db)
    .await
    .map_err(|err| {
        error!(problem_id = id, error = %err, "Błąd odczytu zadania");
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Błąd odczytu zadania z bazy danych",
        )
    })?;

    let Some(p) = problem else {
        return Err(api_error(
            StatusCode::NOT_FOUND,
            "Nie znaleziono zadania o podanym ID",
        ));
    };

    let rows = sqlx::query!(
        r#"
        SELECT id, ordinal, name, is_sample, input_path, expected_output_path
        FROM test_cases
        WHERE problem_id = $1
        ORDER BY ordinal ASC
        "#,
        id
    )
    .fetch_all(&state.db)
    .await
    .map_err(|err| {
        error!(problem_id = id, error = %err, "Błąd odczytu listy testów zadania");
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Błąd odczytu przypadków testowych zadania",
        )
    })?;

    let mut test_cases = Vec::with_capacity(rows.len());
    for tc in rows {
        // Dla zadań I/O (`cpp_io`) dołączamy podgląd wejścia/wyjścia wyłącznie na testach przykładowych.
        let (sample_input, sample_output) = if tc.is_sample && p.eval_mode == "cpp_io" {
            (
                read_sample_preview(&state.problems_dir, &tc.input_path).await,
                read_sample_preview(&state.problems_dir, &tc.expected_output_path).await,
            )
        } else {
            (None, None)
        };

        test_cases.push(ProblemTestCaseInfoDto {
            id: tc.id,
            ordinal: tc.ordinal,
            name: tc.name,
            is_sample: tc.is_sample,
            sample_input,
            sample_output,
        });
    }

    Ok(Json(ProblemDetailDto {
        id: p.id,
        slug: p.slug,
        title: p.title,
        statement: p.statement,
        eval_mode: p.eval_mode,
        has_custom_checker: p.has_custom_checker,
        starter_code: p.starter_code,
        time_limit_ms: p.time_limit_ms,
        memory_limit_kb: p.memory_limit_kb,
        test_cases,
    }))
}

async fn read_sample_preview(problems_dir: &std::path::Path, rel_path: &str) -> Option<String> {
    let full = resolve_safe_problem_path(problems_dir, rel_path).ok()?;
    let bytes = fs::read(full).await.ok()?;
    let slice = if bytes.len() > MAX_SAMPLE_PREVIEW_BYTES {
        &bytes[..MAX_SAMPLE_PREVIEW_BYTES]
    } else {
        &bytes[..]
    };
    Some(String::from_utf8_lossy(slice).into_owned())
}

async fn list_submissions(
    State(state): State<AppState>,
    Query(query): Query<ListSubmissionsQuery>,
) -> Result<Json<Vec<SubmissionSummaryDto>>, ApiError> {
    let limit = query.limit.unwrap_or(20).clamp(1, 50);

    let items = sqlx::query_as!(
        SubmissionSummaryDto,
        r#"
        SELECT
            s.id,
            s.problem_id,
            p.title AS problem_title,
            s.status,
            s.execution_time_ms,
            s.memory_kb,
            s.created_at
        FROM submissions s
        JOIN problems p ON p.id = s.problem_id
        WHERE ($1::int4 IS NULL OR s.problem_id = $1)
        ORDER BY s.id DESC
        LIMIT $2
        "#,
        query.problem_id,
        limit,
    )
    .fetch_all(&state.db)
    .await
    .map_err(|err| {
        error!(error = %err, "Błąd pobierania listy ostatnich zgłoszeń");
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Nie udało się pobrać listy zgłoszeń",
        )
    })?;

    Ok(Json(items))
}

async fn create_submission(
    State(state): State<AppState>,
    Json(payload): Json<CreateSubmissionRequest>,
) -> Result<(StatusCode, Json<CreateSubmissionResponse>), ApiError> {
    if payload.problem_id <= 0 {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Pole `problem_id` musi być dodatnią liczbą całkowitą",
        ));
    }

    if payload.source_code.trim().is_empty() {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Pole `source_code` nie może być puste",
        ));
    }

    if payload.source_code.len() > MAX_SOURCE_CODE_BYTES {
        return Err(api_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "Kod źródłowy przekracza dopuszczalny limit 256 KiB",
        ));
    }

    let problem_exists = sqlx::query_scalar!(
        r#"SELECT EXISTS(SELECT 1 FROM problems WHERE id = $1) AS "exists!""#,
        payload.problem_id
    )
    .fetch_one(&state.db)
    .await
    .map_err(|err| {
        error!(error = %err, "Błąd sprawdzania istnienia zadania w PostgreSQL");
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Błąd weryfikacji zadania w bazie danych",
        )
    })?;

    if !problem_exists {
        return Err(api_error(
            StatusCode::NOT_FOUND,
            "Zadanie o podanym `problem_id` nie istnieje",
        ));
    }

    let record = sqlx::query!(
        r#"
        INSERT INTO submissions (problem_id, source_code, status)
        VALUES ($1, $2, $3)
        RETURNING id, status
        "#,
        payload.problem_id,
        payload.source_code,
        SubmissionStatus::Pending.as_str(),
    )
    .fetch_one(&state.db)
    .await
    .map_err(|err| {
        error!(error = %err, "Błąd zapisu nowego zgłoszenia w PostgreSQL");
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Nie udało się zapisać zgłoszenia w bazie danych",
        )
    })?;

    if let Err(err) = state.queue.enqueue(record.id).await {
        warn!(
            submission_id = record.id,
            error = %err,
            "Nie udało się wysłać powiadomienia LPUSH do Redisa — zgłoszenie zostanie podjęte z PostgreSQL przez fallback workera"
        );
    } else {
        info!(
            submission_id = record.id,
            problem_id = payload.problem_id,
            "Przyjęto i zakolejkowano nowe zgłoszenie"
        );
    }

    Ok((
        StatusCode::CREATED,
        Json(CreateSubmissionResponse {
            id: record.id,
            status: record.status,
        }),
    ))
}

async fn get_submission(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<SubmissionDto>, ApiError> {
    let submission = sqlx::query!(
        r#"
        SELECT
            id,
            problem_id,
            status,
            execution_time_ms,
            memory_kb,
            compiler_output,
            created_at
        FROM submissions
        WHERE id = $1
        "#,
        id
    )
    .fetch_optional(&state.db)
    .await
    .map_err(|err| {
        error!(submission_id = id, error = %err, "Błąd odczytu zgłoszenia z PostgreSQL");
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Błąd odczytu zgłoszenia z bazy danych",
        )
    })?;

    let Some(sub) = submission else {
        return Err(api_error(
            StatusCode::NOT_FOUND,
            "Nie znaleziono zgłoszenia o podanym ID",
        ));
    };

    let test_results = sqlx::query_as!(
        TestResultDto,
        r#"
        SELECT
            test_case_id,
            ordinal,
            test_name,
            status,
            execution_time_ms,
            memory_kb,
            diagnostic
        FROM submission_test_results
        WHERE submission_id = $1
        ORDER BY ordinal ASC
        "#,
        id
    )
    .fetch_all(&state.db)
    .await
    .map_err(|err| {
        error!(submission_id = id, error = %err, "Błąd odczytu wyników testów zgłoszenia");
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Błąd odczytu wyników cząstkowych zgłoszenia",
        )
    })?;

    Ok(Json(SubmissionDto {
        id: sub.id,
        problem_id: sub.problem_id,
        status: sub.status,
        execution_time_ms: sub.execution_time_ms,
        memory_kb: sub.memory_kb,
        compiler_output: sub.compiler_output,
        created_at: sub.created_at,
        test_results,
    }))
}

fn api_error(status: StatusCode, message: &str) -> ApiError {
    (status, Json(json!({ "error": message })))
}
