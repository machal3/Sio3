use std::path::PathBuf;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use sqlx::PgPool;
use tokio::fs;
use tokio::time::timeout;
use tower_http::services::{ServeDir, ServeFile};
use tracing::{error, info, warn};

use crate::admin::{admin_routes, request_has_valid_admin_token};
use crate::models::{
    CreateSubmissionRequest, CreateSubmissionResponse, GroupDetailDto, GroupProblemDto,
    GroupSummaryDto, GroupTaskCategoryDto, ListSubmissionsQuery, ProblemDetailDto, ProblemSummaryDto,
    ProblemTestCaseInfoDto, SubmissionDto, SubmissionStatus, SubmissionSummaryDto, TestResultDto,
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
    pub admin_token: Option<String>,
}

pub type ApiError = (StatusCode, Json<Value>);

pub fn build_router(state: AppState) -> Router {
    let index_file = state.frontend_dist_dir.join("index.html");
    let spa_service =
        ServeDir::new(&state.frontend_dist_dir).fallback(ServeFile::new(index_file));

    Router::new()
        .nest("/api", api_routes(state.clone()))
        .route("/health", get(health_check))
        .route("/submit", post(create_submission))
        .fallback_service(spa_service)
        .with_state(state)
}

fn api_routes(state: AppState) -> Router<AppState> {
    Router::new()
        .route("/health", get(health_check))
        .route("/groups", get(list_groups))
        .route("/groups/:slug", get(get_group_by_slug))
        .route("/problems", get(list_problems))
        .route("/problems/:id", get(get_problem))
        .route("/submit", post(create_submission))
        .route(
            "/submissions",
            get(list_submissions).post(create_submission),
        )
        .route("/submissions/:id", get(get_submission))
        .nest("/admin", admin_routes(state))
        .fallback(|| async {
            (StatusCode::NOT_FOUND, Json(json!({"error": "Nieznana ścieżka API"})))
        })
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
        "checks": {
            "postgres": if pg_ok { "ok" } else { "down" },
            "redis": if redis_ok { "ok" } else { "down" },
        }
    });

    (status_code, Json(body))
}

async fn list_groups(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<GroupSummaryDto>>, ApiError> {
    let include_private = request_has_valid_admin_token(&headers, &state);

    let groups = sqlx::query_as!(
        GroupSummaryDto,
        r#"
        SELECT
            g.id,
            g.slug,
            g.name,
            g.description,
            g.is_public,
            COUNT(gp.problem_id) AS "problem_count!",
            g.created_at
        FROM groups g
        LEFT JOIN group_problems gp ON gp.group_id = g.id
        WHERE (g.is_public = TRUE OR $1 = TRUE)
        GROUP BY g.id
        ORDER BY g.id ASC
        "#,
        include_private,
    )
    .fetch_all(&state.db)
    .await
    .map_err(|err| {
        error!(error = %err, "Błąd pobierania listy grup");
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Nie udało się pobrać listy grup",
        )
    })?;

    Ok(Json(groups))
}

async fn get_group_by_slug(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(slug): Path<String>,
) -> Result<Json<GroupDetailDto>, ApiError> {
    let include_private = request_has_valid_admin_token(&headers, &state);

    let group = sqlx::query!(
        r#"
        SELECT id, slug, name, description, is_public, created_at
        FROM groups
        WHERE slug = $1 AND (is_public = TRUE OR $2 = TRUE)
        "#,
        slug,
        include_private,
    )
    .fetch_optional(&state.db)
    .await
    .map_err(|err| {
        error!(slug = %slug, error = %err, "Błąd odczytu grupy z bazy danych");
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Błąd odczytu grupy z bazy danych",
        )
    })?;

    let Some(g) = group else {
        return Err(api_error(
            StatusCode::NOT_FOUND,
            "Nie znaleziono grupy o podanym identyfikatorze",
        ));
    };

    let problems = sqlx::query_as::<_, GroupProblemDto>(
        r#"
        SELECT
            p.id,
            p.slug,
            p.title,
            p.eval_mode,
            (p.checker_path IS NOT NULL) AS has_custom_checker,
            p.time_limit_ms,
            p.memory_limit_kb,
            COUNT(tc.id) AS test_count,
            COALESCE(SUM(tc.points), 0)::int4 AS max_points,
            gp.display_order,
            gp.category_id,
            gp.due_date
        FROM group_problems gp
        JOIN problems p ON p.id = gp.problem_id
        LEFT JOIN test_cases tc ON tc.problem_id = p.id
        WHERE gp.group_id = $1
        GROUP BY p.id, gp.display_order, gp.category_id, gp.due_date
        ORDER BY gp.display_order ASC, p.id ASC
        "#,
    )
    .bind(g.id)
    .fetch_all(&state.db)
    .await
    .map_err(|err| {
        error!(group_id = g.id, error = %err, "Błąd pobierania zadań grupy");
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Nie udało się pobrać listy zadań w grupie",
        )
    })?;

    let categories = sqlx::query_as::<_, GroupTaskCategoryDto>(
        "SELECT id, name FROM group_task_categories WHERE group_id = $1 ORDER BY lower(name), id",
    )
    .bind(g.id)
    .fetch_all(&state.db)
    .await
    .map_err(|err| {
        error!(group_id = g.id, error = %err, "Błąd pobierania kategorii zadań");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się pobrać kategorii zadań")
    })?;

    Ok(Json(GroupDetailDto {
        id: g.id,
        slug: g.slug,
        name: g.name,
        description: g.description,
        is_public: g.is_public,
        created_at: g.created_at,
        problems,
        categories,
    }))
}

async fn list_problems(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<ProblemSummaryDto>>, ApiError> {
    let include_private = request_has_valid_admin_token(&headers, &state);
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
            COUNT(tc.id) AS "test_count!",
            COALESCE(SUM(tc.points), 0)::int4 AS "max_points!"
        FROM problems p
        LEFT JOIN test_cases tc ON tc.problem_id = p.id
        WHERE $1 OR p.id IN (SELECT id FROM public_problem_ids)
        GROUP BY p.id
        ORDER BY p.id ASC
        "#,
        include_private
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
    headers: HeaderMap,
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
        WHERE id = $1 AND ($2 OR id IN (SELECT id FROM public_problem_ids))
        "#,
        id,
        request_has_valid_admin_token(&headers, &state)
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
        SELECT id, ordinal, name, points, is_sample, input_path, expected_output_path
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

    let mut max_points: i32 = 0;
    let mut test_cases = Vec::with_capacity(rows.len());
    for tc in rows {
        max_points += tc.points;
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
            test_order: tc.ordinal,
            name: tc.name,
            points: tc.points,
            is_sample: tc.is_sample,
            sample_input,
            sample_output,
        });
    }

    let statement_md = p.statement.clone();

    Ok(Json(ProblemDetailDto {
        id: p.id,
        slug: p.slug,
        title: p.title,
        statement: p.statement,
        statement_md,
        eval_mode: p.eval_mode,
        has_custom_checker: p.has_custom_checker,
        starter_code: p.starter_code,
        time_limit_ms: p.time_limit_ms,
        memory_limit_kb: p.memory_limit_kb,
        max_points,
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
    headers: HeaderMap,
    Query(query): Query<ListSubmissionsQuery>,
) -> Result<Json<Vec<SubmissionSummaryDto>>, ApiError> {
    let limit = query.limit.unwrap_or(50).clamp(1, 50);
    let include_private = request_has_valid_admin_token(&headers, &state);

    let items = sqlx::query_as!(
        SubmissionSummaryDto,
        r#"
        SELECT
            s.id,
            s.problem_id,
            p.title AS problem_title,
            s.group_id,
            g.slug AS "group_slug?",
            g.name AS "group_name?",
            s.status,
            s.execution_time_ms,
            s.execution_time_ms AS time_ms,
            s.memory_kb,
            s.score,
            s.max_score,
            s.created_at
        FROM submissions s
        JOIN problems p ON p.id = s.problem_id
        LEFT JOIN groups g ON g.id = s.group_id
        WHERE ($1::int4 IS NULL OR s.problem_id = $1)
          AND ($2::int4 IS NULL OR s.group_id = $2)
          AND (g.id IS NULL OR g.is_public = TRUE OR $3 = TRUE)
          AND ($3 OR p.id IN (SELECT id FROM public_problem_ids))
        ORDER BY s.id DESC
        LIMIT $4
        "#,
        query.problem_id,
        query.group_id,
        include_private,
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
    headers: HeaderMap,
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

    if payload.source_code.contains('\0') {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Kod źródłowy nie może zawierać bajtów zerowych (NUL)",
        ));
    }

    let problem_exists = sqlx::query_scalar!(
        r#"SELECT EXISTS(SELECT 1 FROM problems WHERE id = $1 AND ($2 OR id IN (SELECT id FROM public_problem_ids))) AS "exists!""#,
        payload.problem_id,
        request_has_valid_admin_token(&headers, &state)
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

    if let Some(gid) = payload.group_id {
        let include_private = request_has_valid_admin_token(&headers, &state);
        let group_ok = sqlx::query_scalar!(
            r#"
            SELECT EXISTS(
                SELECT 1
                FROM groups g
                JOIN group_problems gp ON gp.group_id = g.id
                WHERE g.id = $1
                  AND gp.problem_id = $2
                  AND (g.is_public = TRUE OR $3 = TRUE)
            ) AS "exists!"
            "#,
            gid,
            payload.problem_id,
            include_private,
        )
        .fetch_one(&state.db)
        .await
        .map_err(|err| {
            error!(error = %err, "Błąd weryfikacji grupy zgłoszenia");
            api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Błąd weryfikacji grupy w bazie danych",
            )
        })?;

        if !group_ok {
            return Err(api_error(
                StatusCode::BAD_REQUEST,
                "Podana grupa nie istnieje lub nie zawiera wskazanego zadania",
            ));
        }
    }

    let record = sqlx::query!(
        r#"
        INSERT INTO submissions (problem_id, group_id, source_code, status)
        VALUES ($1, $2, $3, $4)
        RETURNING id, status, group_id
        "#,
        payload.problem_id,
        payload.group_id,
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
            group_id = ?record.group_id,
            "Przyjęto i zakolejkowano nowe zgłoszenie"
        );
    }

    Ok((
        StatusCode::CREATED,
        Json(CreateSubmissionResponse {
            id: record.id,
            status: record.status,
            group_id: record.group_id,
        }),
    ))
}

async fn get_submission(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<SubmissionDto>, ApiError> {
    let submission = sqlx::query!(
        r#"
        SELECT
            s.id,
            s.problem_id,
            p.title AS problem_title,
            p.slug AS problem_slug,
            p.eval_mode AS problem_eval_mode,
            p.time_limit_ms AS problem_time_limit_ms,
            p.memory_limit_kb AS problem_memory_limit_kb,
            s.group_id,
            g.slug AS "group_slug?",
            g.name AS "group_name?",
            s.source_code,
            s.status,
            s.execution_time_ms,
            s.memory_kb,
            s.score,
            s.max_score,
            s.compiler_output,
            s.created_at
        FROM submissions s
        JOIN problems p ON p.id = s.problem_id
        LEFT JOIN groups g ON g.id = s.group_id
        WHERE s.id = $1 AND ($2 OR ((g.id IS NULL OR g.is_public) AND p.id IN (SELECT id FROM public_problem_ids)))
        "#,
        id,
        request_has_valid_admin_token(&headers, &state)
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
            ordinal AS test_order,
            test_name,
            status,
            execution_time_ms,
            execution_time_ms AS time_ms,
            memory_kb,
            points,
            max_points,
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

    let submission_results = test_results.clone();

    Ok(Json(SubmissionDto {
        id: sub.id,
        problem_id: sub.problem_id,
        problem_title: sub.problem_title,
        problem_slug: sub.problem_slug,
        problem_eval_mode: sub.problem_eval_mode,
        problem_time_limit_ms: sub.problem_time_limit_ms,
        problem_memory_limit_kb: sub.problem_memory_limit_kb,
        group_id: sub.group_id,
        group_slug: sub.group_slug,
        group_name: sub.group_name,
        source_code: sub.source_code,
        status: sub.status,
        execution_time_ms: sub.execution_time_ms,
        time_ms: sub.execution_time_ms,
        memory_kb: sub.memory_kb,
        score: sub.score,
        max_score: sub.max_score,
        compiler_output: sub.compiler_output,
        created_at: sub.created_at,
        test_results,
        submission_results,
    }))
}

pub fn api_error(status: StatusCode, message: &str) -> ApiError {
    (status, Json(json!({ "error": message })))
}
