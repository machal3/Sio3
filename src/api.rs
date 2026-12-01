use std::path::PathBuf;
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use sqlx::PgPool;
use tokio::time::timeout;
use tower_http::services::{ServeDir, ServeFile};
use tracing::{error, info, warn};

use crate::admin::admin_routes;
use crate::auth::{auth_routes, is_admin, reject_cross_site, security_headers, CurrentUser};
use crate::models::{
    resolve_effective_languages, CreateSubmissionRequest, CreateSubmissionResponse,
    GroupDetailDto, GroupProblemDto, GroupSummaryDto, GroupTaskCategoryDto, Language,
    ListSubmissionsQuery, ProblemDetailDto, ProblemSummaryDto, ProblemTestCaseInfoDto,
    SubmissionDto, SubmissionStatus, SubmissionSummaryDto, TestGroupDto, TestResultDto,
};
use crate::queue::RedisQueue;
use crate::sandbox::read_verified_problem_prefix;
use crate::worker::WorkerMetrics;

/// Maksymalny rozmiar przesłanego kodu źródłowego (256 KiB).
const MAX_SOURCE_CODE_BYTES: usize = 256 * 1024;
/// Limit ciała żądań JSON na publicznych endpointach (512 KiB — kod źródłowy + narzut JSON).
const MAX_PUBLIC_JSON_BODY_BYTES: usize = 512 * 1024;
/// Maksymalna liczba zgłoszeń nie-admina w ciągu 60 sekund (ochrona anty-floodowa).
const MAX_SUBMISSIONS_PER_MINUTE: i64 = 20;
/// Maksymalny rozmiar pojedynczego przykładu wyświetlanego w treści zadania (8 KiB).
const MAX_SAMPLE_PREVIEW_BYTES: usize = 8 * 1024;

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub queue: RedisQueue,
    pub problems_dir: PathBuf,
    pub frontend_dist_dir: PathBuf,
    pub cookie_secure: bool,
    pub worker_metrics: WorkerMetrics,
    pub max_active_submissions_per_user: i64,
}

pub type ApiError = (StatusCode, Json<Value>);

pub fn build_router(state: AppState) -> Router {
    let index_file = state.frontend_dist_dir.join("index.html");
    let spa_service =
        ServeDir::new(&state.frontend_dist_dir).fallback(ServeFile::new(index_file));

    Router::new()
        .nest("/api", api_routes(state.clone()))
        .route("/health", get(health_check))
        .route(
            "/submit",
            post(create_submission).layer(DefaultBodyLimit::max(MAX_PUBLIC_JSON_BODY_BYTES)),
        )
        .fallback_service(spa_service)
        .layer(axum::middleware::from_fn(reject_cross_site))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            security_headers,
        ))
        .with_state(state)
}

fn api_routes(state: AppState) -> Router<AppState> {
    Router::new()
        .route("/health", get(health_check))
        .route("/groups", get(list_groups))
        .route("/groups/:slug", get(get_group_by_slug))
        .merge(crate::ranking::routes())
        .route("/problems", get(list_problems))
        .route("/problems/:id", get(get_problem))
        .route(
            "/submit",
            post(create_submission).layer(DefaultBodyLimit::max(MAX_PUBLIC_JSON_BODY_BYTES)),
        )
        .route(
            "/submissions",
            get(list_submissions)
                .post(create_submission)
                .layer(DefaultBodyLimit::max(MAX_PUBLIC_JSON_BODY_BYTES)),
        )
        .route("/submissions/:id", get(get_submission))
        .nest(
            "/auth",
            auth_routes().layer(DefaultBodyLimit::max(64 * 1024)),
        )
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
        },
        "workers": {
            "active": state.worker_metrics.active_workers(),
            "busy": state.worker_metrics.busy_workers(),
            "min": state.worker_metrics.min_workers(),
            "max": state.worker_metrics.max_workers(),
        }
    });

    (status_code, Json(body))
}

async fn list_groups(
    State(state): State<AppState>,
    user: Option<CurrentUser>,
) -> Result<Json<Vec<GroupSummaryDto>>, ApiError> {
    let include_private = is_admin(&user);

    let groups = sqlx::query_as::<_, GroupSummaryDto>(
        r#"
        SELECT
            g.id,
            g.slug,
            g.name,
            g.description,
            g.is_public,
            g.allowed_languages,
            COUNT(gp.problem_id) AS problem_count,
            g.created_at,
            g.owner_id
        FROM groups g
        LEFT JOIN group_problems gp ON gp.group_id = g.id
        WHERE ($1 OR can_view_group(g.id, $2))
        GROUP BY g.id
        ORDER BY g.id ASC
        "#,
    )
    .bind(include_private)
    .bind(user.as_ref().map(|u| u.id))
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
    user: Option<CurrentUser>,
    Path(slug): Path<String>,
) -> Result<Json<GroupDetailDto>, ApiError> {
    let include_private = is_admin(&user);

    #[derive(sqlx::FromRow)]
    struct GroupRow {
        id: i32,
        slug: String,
        name: String,
        description: String,
        is_public: bool,
        allowed_languages: Vec<String>,
        created_at: chrono::DateTime<chrono::Utc>,
        owner_id: Option<i32>,
    }

    let group = sqlx::query_as::<_, GroupRow>(
        r#"
        SELECT id, slug, name, description, is_public, allowed_languages, created_at, owner_id
        FROM groups
        WHERE slug = $1 AND ($2 OR can_view_group(id, $3))
        "#,
    )
    .bind(&slug)
    .bind(include_private)
    .bind(user.as_ref().map(|u| u.id))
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

    let viewer_id = user.as_ref().map(|u| u.id);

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
            (SELECT COALESCE(SUM(tg.points), 0)::int4 FROM test_groups tg WHERE tg.problem_id = p.id) AS max_points,
            gp.display_order,
            gp.category_id,
            gp.due_date,
            p.max_submissions_per_user,
            p.allowed_languages,
            p.is_shared,
            ($3 OR COALESCE(p.owner_id = $2, FALSE)) AS can_edit,
            COALESCE(
                (SELECT COUNT(*) FROM submissions s WHERE s.problem_id = p.id AND $2::int4 IS NOT NULL AND s.user_id = $2),
                0
            )::int8 AS user_submission_count,
            COALESCE(
                (SELECT BOOL_OR(s.status = 'OK') FROM submissions s WHERE s.problem_id = p.id AND $2::int4 IS NOT NULL AND s.user_id = $2),
                FALSE
            ) AS user_solved,
            (SELECT s.status FROM submissions s WHERE s.problem_id = p.id AND $2::int4 IS NOT NULL AND s.user_id = $2 ORDER BY s.id DESC LIMIT 1) AS user_last_status,
            best.score AS user_best_score,
            best.id AS user_best_submission_id
        FROM group_problems gp
        JOIN problems p ON p.id = gp.problem_id
        LEFT JOIN test_cases tc ON tc.problem_id = p.id
        LEFT JOIN LATERAL (
            SELECT s.id, s.score
            FROM submissions s
            WHERE s.problem_id = p.id AND s.user_id = $2 AND s.score IS NOT NULL
            ORDER BY s.score DESC, s.id DESC
            LIMIT 1
        ) best ON TRUE
        WHERE gp.group_id = $1
        GROUP BY p.id, gp.display_order, gp.category_id, gp.due_date, best.id, best.score
        ORDER BY gp.display_order ASC, p.id ASC
        "#,
    )
    .bind(g.id)
    .bind(viewer_id)
    .bind(include_private)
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
        "SELECT id, name, display_order FROM group_task_categories WHERE group_id = $1 ORDER BY display_order ASC, id ASC",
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
        allowed_languages: g.allowed_languages,
        created_at: g.created_at,
        can_manage: user
            .as_ref()
            .is_some_and(|u| u.is_admin || (u.is_instructor && g.owner_id == Some(u.id))),
        problems,
        categories,
    }))
}

async fn list_problems(
    State(state): State<AppState>,
    user: Option<CurrentUser>,
) -> Result<Json<Vec<ProblemSummaryDto>>, ApiError> {
    let include_private = is_admin(&user);
    // Ćwiczeniowiec widzi tu swoją bazę zadań: własne zadania i publiczną bazę (`is_shared`).
    let instructor = !include_private && user.as_ref().is_some_and(|u| u.is_instructor);
    let problems = sqlx::query_as::<_, ProblemSummaryDto>(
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
            (SELECT COALESCE(SUM(tg.points), 0)::int4 FROM test_groups tg WHERE tg.problem_id = p.id) AS max_points
        FROM problems p
        LEFT JOIN test_cases tc ON tc.problem_id = p.id
        WHERE CASE
            WHEN $3 THEN p.owner_id = $2 OR p.is_shared
            ELSE $1 OR p.id IN (SELECT id FROM visible_problem_ids($2))
        END
        GROUP BY p.id
        ORDER BY p.id ASC
        "#,
    )
    .bind(include_private)
    .bind(user.as_ref().map(|u| u.id))
    .bind(instructor)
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
    user: Option<CurrentUser>,
    Path(id): Path<i32>,
) -> Result<Json<ProblemDetailDto>, ApiError> {
    #[derive(sqlx::FromRow)]
    struct ProblemRow {
        id: i32,
        slug: String,
        title: String,
        statement: String,
        eval_mode: String,
        has_custom_checker: bool,
        starter_code: String,
        time_limit_ms: i32,
        memory_limit_kb: i32,
        max_submissions_per_user: Option<i32>,
        allowed_languages: Option<Vec<String>>,
        my_submissions: i64,
        owner_id: Option<i32>,
        is_shared: bool,
    }

    let problem = sqlx::query_as::<_, ProblemRow>(
        r#"
        SELECT
            id,
            slug,
            title,
            statement,
            eval_mode,
            (checker_path IS NOT NULL) AS has_custom_checker,
            starter_code,
            time_limit_ms,
            memory_limit_kb,
            max_submissions_per_user,
            allowed_languages,
            (SELECT COUNT(*) FROM submissions s WHERE s.problem_id = problems.id AND s.user_id = $3) AS my_submissions,
            owner_id,
            is_shared
        FROM problems
        WHERE id = $1 AND ($2 OR id IN (SELECT id FROM visible_problem_ids($3)))
        "#,
    )
    .bind(id)
    .bind(is_admin(&user))
    .bind(user.as_ref().map(|u| u.id))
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
        SELECT tc.id, tc.ordinal, tc.name, tg.number AS group_number, tc.is_sample,
               tc.input_path, tc.expected_output_path
        FROM test_cases tc
        JOIN test_groups tg ON tg.id = tc.group_id
        WHERE tc.problem_id = $1
        ORDER BY tc.ordinal ASC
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

    let groups = sqlx::query_as::<_, TestGroupDto>(
        r#"
        SELECT tg.id, tg.number, tg.name, tg.points,
               (SELECT COUNT(*) FROM test_cases tc WHERE tc.group_id = tg.id) AS test_count
        FROM test_groups tg
        WHERE tg.problem_id = $1
        ORDER BY tg.number ASC
        "#,
    )
    .bind(id)
    .fetch_all(&state.db)
    .await
    .map_err(|err| {
        error!(problem_id = id, error = %err, "Błąd odczytu grup testów zadania");
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Błąd odczytu grup testów zadania",
        )
    })?;
    let max_points: i32 = groups.iter().map(|g| g.points).sum();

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
            test_order: tc.ordinal,
            name: tc.name,
            group_number: tc.group_number,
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
        max_submissions_per_user: p.max_submissions_per_user,
        allowed_languages: p.allowed_languages,
        my_submissions: p.my_submissions,
        owner_id: p.owner_id,
        is_shared: p.is_shared,
        groups,
        test_cases,
    }))
}

async fn read_sample_preview(problems_dir: &std::path::Path, rel_path: &str) -> Option<String> {
    let bytes = read_verified_problem_prefix(problems_dir, rel_path, MAX_SAMPLE_PREVIEW_BYTES).await?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

async fn list_submissions(
    State(state): State<AppState>,
    user: Option<CurrentUser>,
    Query(query): Query<ListSubmissionsQuery>,
) -> Result<Json<Vec<SubmissionSummaryDto>>, ApiError> {
    let limit = query.limit.unwrap_or(50).clamp(1, 50);
    let Some(viewer) = user else {
        return Ok(Json(Vec::new()));
    };

    let items = sqlx::query_as::<_, SubmissionSummaryDto>(
        r#"
        SELECT
            s.id,
            s.problem_id,
            p.title AS problem_title,
            s.group_id,
            g.slug AS group_slug,
            g.name AS group_name,
            s.language,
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
          -- Własne zgłoszenia są zawsze widoczne, także po usunięciu z grupy lub ukryciu zadania.
          AND s.user_id = $4
        ORDER BY s.id DESC
        LIMIT $3
        "#,
    )
    .bind(query.problem_id)
    .bind(query.group_id)
    .bind(limit)
    .bind(viewer.id)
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
    user: Option<CurrentUser>,
    Json(payload): Json<CreateSubmissionRequest>,
) -> Result<(StatusCode, Json<CreateSubmissionResponse>), ApiError> {
    let Some(author) = user.clone() else {
        return Err(api_error(
            StatusCode::UNAUTHORIZED,
            "Zaloguj się, aby wysłać rozwiązanie",
        ));
    };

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

    #[derive(sqlx::FromRow)]
    struct ProblemLangRow {
        eval_mode: String,
        allowed_languages: Option<Vec<String>>,
        owner_id: Option<i32>,
    }

    let problem_row = sqlx::query_as::<_, ProblemLangRow>(
        r#"
        SELECT eval_mode, allowed_languages, owner_id
        FROM problems
        WHERE id = $1 AND ($2 OR id IN (SELECT id FROM visible_problem_ids($3)))
        "#,
    )
    .bind(payload.problem_id)
    .bind(is_admin(&user))
    .bind(author.id)
    .fetch_optional(&state.db)
    .await
    .map_err(|err| {
        error!(error = %err, "Błąd sprawdzania istnienia zadania w PostgreSQL");
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Błąd weryfikacji zadania w bazie danych",
        )
    })?;

    let Some(problem_row) = problem_row else {
        return Err(api_error(
            StatusCode::NOT_FOUND,
            "Zadanie o podanym `problem_id` nie istnieje",
        ));
    };

    let mut group_languages: Option<Vec<String>> = None;
    if let Some(gid) = payload.group_id {
        let include_private = is_admin(&user);
        let group_langs = sqlx::query_scalar::<_, Vec<String>>(
            r#"
            SELECT g.allowed_languages
            FROM groups g
            JOIN group_problems gp ON gp.group_id = g.id
            WHERE g.id = $1
              AND gp.problem_id = $2
              AND ($3 OR can_view_group(g.id, $4))
            "#,
        )
        .bind(gid)
        .bind(payload.problem_id)
        .bind(include_private)
        .bind(author.id)
        .fetch_optional(&state.db)
        .await
        .map_err(|err| {
            error!(error = %err, "Błąd weryfikacji grupy zgłoszenia");
            api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Błąd weryfikacji grupy w bazie danych",
            )
        })?;

        let Some(langs) = group_langs else {
            return Err(api_error(
                StatusCode::BAD_REQUEST,
                "Podana grupa nie istnieje lub nie zawiera wskazanego zadania",
            ));
        };
        group_languages = Some(langs);
    } else if !author.is_admin && problem_row.owner_id != Some(author.id) {
        // Ochrona przed ominięciem restrykcji języków grupy przez pominięcie `group_id` w JSON:
        // jeśli zadanie jest podpięte do grup, zbieramy sumę języków wyłącznie z grup widocznych dla autora.
        let visible_group_langs = sqlx::query_scalar::<_, Vec<String>>(
            r#"
            SELECT g.allowed_languages
            FROM groups g
            JOIN group_problems gp ON gp.group_id = g.id
            WHERE gp.problem_id = $1
              AND can_view_group(g.id, $2)
            ORDER BY g.id ASC
            "#,
        )
        .bind(payload.problem_id)
        .bind(author.id)
        .fetch_all(&state.db)
        .await
        .map_err(|err| {
            error!(error = %err, "Błąd odczytu dozwolonych języków grup zadania");
            api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Błąd weryfikacji uprawnień językowych w bazie danych",
            )
        })?;

        if !visible_group_langs.is_empty() {
            let mut merged = Vec::new();
            for list in visible_group_langs {
                for lang in list {
                    if !merged.contains(&lang) {
                        merged.push(lang);
                    }
                }
            }
            group_languages = Some(merged);
        }
    }

    let effective_languages = resolve_effective_languages(
        &problem_row.eval_mode,
        problem_row.allowed_languages.as_deref(),
        group_languages.as_deref(),
    );

    let chosen_language = match payload
        .language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => {
            let parsed = Language::from_db_str(raw)
                .map_err(|err| api_error(StatusCode::BAD_REQUEST, &err.to_string()))?;
            let key = parsed.as_str().to_string();
            if !effective_languages.contains(&key) {
                return Err(api_error(
                    StatusCode::BAD_REQUEST,
                    "Wybrany język nie jest dozwolony dla tego zadania",
                ));
            }
            key
        }
        None => effective_languages
            .first()
            .cloned()
            .unwrap_or_else(|| Language::Cpp20.as_str().to_string()),
    };

    let save_error = |err: sqlx::Error| {
        error!(error = %err, "Błąd zapisu nowego zgłoszenia w PostgreSQL");
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Nie udało się zapisać zgłoszenia w bazie danych",
        )
    };

    // Blokada doradcza na poziomie użytkownika oraz (użytkownik, zadanie) do końca transakcji:
    // równoległe kliknięcia / skrypty nie ominą limitu aktywnych zgłoszeń ani limitu zadania.
    let mut tx = state.db.begin().await.map_err(save_error)?;
    sqlx::query("SELECT pg_advisory_xact_lock(1, $1)")
        .bind(author.id)
        .execute(&mut *tx)
        .await
        .map_err(save_error)?;
    sqlx::query("SELECT pg_advisory_xact_lock($1, $2)")
        .bind(author.id)
        .bind(payload.problem_id)
        .execute(&mut *tx)
        .await
        .map_err(save_error)?;

    if !author.is_admin {
        let active_in_queue: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM submissions WHERE user_id = $1 AND status IN ('PENDING', 'RUNNING')",
        )
        .bind(author.id)
        .fetch_one(&mut *tx)
        .await
        .map_err(save_error)?;
        if active_in_queue >= state.max_active_submissions_per_user {
            return Err(api_error(
                StatusCode::TOO_MANY_REQUESTS,
                &format!(
                    "Masz już {} jednocześnie sprawdzane zgłoszenia w kolejce — poczekaj chwilę na zakończenie oceny",
                    state.max_active_submissions_per_user
                ),
            ));
        }

        let recent_minute: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM submissions WHERE user_id = $1 AND created_at > NOW() - INTERVAL '60 seconds'",
        )
        .bind(author.id)
        .fetch_one(&mut *tx)
        .await
        .map_err(save_error)?;
        if recent_minute >= MAX_SUBMISSIONS_PER_MINUTE {
            return Err(api_error(
                StatusCode::TOO_MANY_REQUESTS,
                "Przekroczono limit częstotliwości wysyłania zgłoszeń — odczekaj chwilę",
            ));
        }

        let limit: Option<i32> =
            sqlx::query_scalar("SELECT max_submissions_per_user FROM problems WHERE id = $1")
                .bind(payload.problem_id)
                .fetch_one(&mut *tx)
                .await
                .map_err(save_error)?;
        if let Some(limit) = limit {
            let used: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM submissions WHERE problem_id = $1 AND user_id = $2",
            )
            .bind(payload.problem_id)
            .bind(author.id)
            .fetch_one(&mut *tx)
            .await
            .map_err(save_error)?;
            if used >= i64::from(limit) {
                return Err(api_error(
                    StatusCode::TOO_MANY_REQUESTS,
                    &format!("Wykorzystano limit {limit} zgłoszeń do tego zadania"),
                ));
            }
        }
    }

    #[derive(sqlx::FromRow)]
    struct CreatedSubmissionRow {
        id: i64,
        status: String,
        language: String,
        group_id: Option<i32>,
    }

    let record = sqlx::query_as::<_, CreatedSubmissionRow>(
        r#"
        INSERT INTO submissions (problem_id, group_id, source_code, status, user_id, language)
        VALUES ($1, $2, $3, $4, $5, $6)
        RETURNING id, status, language, group_id
        "#,
    )
    .bind(payload.problem_id)
    .bind(payload.group_id)
    .bind(&payload.source_code)
    .bind(SubmissionStatus::Pending.as_str())
    .bind(author.id)
    .bind(&chosen_language)
    .fetch_one(&mut *tx)
    .await
    .map_err(save_error)?;
    tx.commit().await.map_err(save_error)?;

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
            language = %record.language,
            "Przyjęto i zakolejkowano nowe zgłoszenie"
        );
    }

    Ok((
        StatusCode::CREATED,
        Json(CreateSubmissionResponse {
            id: record.id,
            status: record.status,
            language: record.language,
            group_id: record.group_id,
        }),
    ))
}

async fn get_submission(
    State(state): State<AppState>,
    user: Option<CurrentUser>,
    Path(id): Path<i64>,
) -> Result<Json<SubmissionDto>, ApiError> {
    let Some(viewer) = user else {
        return Err(api_error(
            StatusCode::NOT_FOUND,
            "Nie znaleziono zgłoszenia o podanym ID",
        ));
    };

    #[derive(sqlx::FromRow)]
    struct SubmissionRow {
        id: i64,
        problem_id: i32,
        problem_title: String,
        problem_slug: String,
        problem_eval_mode: String,
        problem_time_limit_ms: i32,
        problem_memory_limit_kb: i32,
        group_id: Option<i32>,
        group_slug: Option<String>,
        group_name: Option<String>,
        language: String,
        source_code: String,
        status: String,
        execution_time_ms: Option<i32>,
        memory_kb: Option<i32>,
        score: Option<i32>,
        max_score: Option<i32>,
        compiler_output: Option<String>,
        created_at: chrono::DateTime<chrono::Utc>,
    }

    let submission = sqlx::query_as::<_, SubmissionRow>(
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
            g.slug AS group_slug,
            g.name AS group_name,
            s.language,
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
        -- Własne zgłoszenie jest zawsze widoczne, także po usunięciu z grupy lub ukryciu zadania.
        WHERE s.id = $1
          AND s.user_id = $2
        "#,
    )
    .bind(id)
    .bind(viewer.id)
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
            CASE WHEN EXISTS (
                SELECT 1 FROM test_cases tc
                WHERE tc.id = submission_test_results.test_case_id AND tc.is_sample
            ) THEN diagnostic END AS "diagnostic?",
            group_number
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
        language: sub.language,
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
