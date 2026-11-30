use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use sqlx::PgPool;
use tracing::{error, info};

use crate::models::{
    CreateSubmissionRequest, CreateSubmissionResponse, ProblemDetailDto, ProblemSummaryDto,
    ProblemTestCaseInfoDto, SubmissionDto, SubmissionStatus, TestResultDto,
};
use crate::queue::RedisQueue;

/// Maksymalny rozmiar przesłanego kodu źródłowego (256 KiB).
const MAX_SOURCE_CODE_BYTES: usize = 256 * 1024;

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub queue: RedisQueue,
}

type ApiError = (StatusCode, Json<Value>);

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health_check))
        .route("/problems", get(list_problems))
        .route("/problems/:id", get(get_problem))
        .route("/submissions", post(create_submission))
        .route("/submissions/:id", get(get_submission))
        .with_state(state)
}

async fn health_check() -> Json<Value> {
    Json(json!({ "status": "ok", "service": "pw-judge", "stage": "v0.2" }))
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
        SELECT id, slug, title, statement, time_limit_ms, memory_limit_kb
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

    let test_cases = sqlx::query_as!(
        ProblemTestCaseInfoDto,
        r#"
        SELECT id, ordinal, name, is_sample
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

    Ok(Json(ProblemDetailDto {
        id: p.id,
        slug: p.slug,
        title: p.title,
        statement: p.statement,
        time_limit_ms: p.time_limit_ms,
        memory_limit_kb: p.memory_limit_kb,
        test_cases,
    }))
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
        error!(
            submission_id = record.id,
            error = ?err,
            "Zgłoszenie zapisane w DB, ale nie udało się dodać go do kolejki Redis"
        );
        return Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Nie udało się zakolejkować zgłoszenia do sprawdzenia",
        ));
    }

    info!(
        submission_id = record.id,
        problem_id = payload.problem_id,
        "Przyjęto i zakolejkowano nowe zgłoszenie"
    );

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
            source_code,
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
            memory_kb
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
        source_code: sub.source_code,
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
