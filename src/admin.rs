use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::Component;

use anyhow::{bail, Context, Result};
use axum::extract::{DefaultBodyLimit, Multipart, Path, Request, State};
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Datelike;
use serde_json::{json, Value};
use tokio::fs;
use tracing::{error, info, warn};

use crate::api::{api_error, ApiError, AppState};
use crate::models::{
    AttachProblemRequest, CreateGroupRequest, CreateGroupTaskCategoryRequest, GroupProblemDto,
    GroupSummaryDto, GroupTaskCategoryDto, RejudgeResponse, UpdateGroupTaskRequest,
};

/// Maksymalny rozmiar przesłanego archiwum `.zip` (64 MiB).
const MAX_ZIP_UPLOAD_BYTES: usize = 64 * 1024 * 1024;
/// Maksymalna liczba wpisów wewnątrz archiwum `.zip`.
const MAX_ZIP_ENTRIES: usize = 500;
/// Maksymalny rozmiar pojedynczego rozpakowanego pliku testowego (32 MiB).
const MAX_SINGLE_UNPACKED_BYTES: usize = 32 * 1024 * 1024;
/// Maksymalny łączny rozmiar wszystkich rozpakowanych plików z jednego `.zip` (128 MiB — ochrona przed Zip-Bomb).
const MAX_TOTAL_UNPACKED_BYTES: usize = 128 * 1024 * 1024;

const DEFAULT_CPP_STARTER: &str = r#"#include <iostream>

int main() {
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);

    return 0;
}
"#;

const DEFAULT_C_STARTER: &str = r#"#include <stddef.h>
#include <stdlib.h>

/* Zaimplementuj wymaganą funkcję zgodnie z treścią zadania */
"#;

#[derive(Debug)]
struct UnpackedTestPair {
    stem: String,
    is_sample_hint: bool,
    input_bytes: Vec<u8>,
    output_bytes: Vec<u8>,
}

#[derive(Debug)]
struct UnpackedProblemPackage {
    tests: Vec<UnpackedTestPair>,
    checker_cpp: Option<Vec<u8>>,
    harness_c: Option<Vec<u8>>,
}

/// Porównuje token administratora w stałym czasie względem długości wzorca (ochrona przed timing attack).
pub fn is_valid_admin_token(expected: Option<&str>, provided: Option<&str>) -> bool {
    let (Some(exp), Some(prov)) = (expected, provided) else {
        return false;
    };
    let exp_bytes = exp.as_bytes();
    let prov_bytes = prov.as_bytes();
    if exp_bytes.is_empty() || exp_bytes.len() != prov_bytes.len() {
        return false;
    }

    let mut diff: u8 = 0;
    for (&a, &b) in exp_bytes.iter().zip(prov_bytes.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

/// Sprawdza, czy nagłówek `X-Admin-Token` w żądaniu HTTP jest poprawny.
pub fn request_has_valid_admin_token(headers: &axum::http::HeaderMap, state: &AppState) -> bool {
    let provided = headers
        .get("x-admin-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim);
    is_valid_admin_token(state.admin_token.as_deref(), provided)
}

/// Middleware `axum` chroniący wszystkie trasy `/api/admin/...`.
pub async fn require_admin_token(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Result<Response, ApiError> {
    if !request_has_valid_admin_token(req.headers(), &state) {
        return Err(api_error(
            StatusCode::UNAUTHORIZED,
            "Brak lub nieprawidłowy nagłówek X-Admin-Token",
        ));
    }
    Ok(next.run(req).await)
}

pub fn admin_routes(state: AppState) -> Router<AppState> {
    Router::new()
        .route("/session", get(verify_admin_session))
        .route("/groups", post(create_group))
        .route(
            "/groups/:group_id/problems",
            post(upload_problem_to_group).layer(DefaultBodyLimit::max(MAX_ZIP_UPLOAD_BYTES + 2 * 1024 * 1024)),
        )
        .route(
            "/groups/:group_id/attach-problem",
            post(attach_existing_problem_to_group),
        )
        .route(
            "/groups/:group_id/categories",
            post(create_group_task_category),
        )
        .route(
            "/groups/:group_id/problems/:problem_id/organization",
            post(update_group_task),
        )
        .route("/problems/:problem_id/rejudge", post(rejudge_problem))
        .fallback(|| async { StatusCode::NOT_FOUND })
        .layer(middleware::from_fn_with_state(state, require_admin_token))
}

async fn verify_admin_session() -> Json<Value> {
    Json(json!({ "authenticated": true }))
}

async fn create_group(
    State(state): State<AppState>,
    Json(payload): Json<CreateGroupRequest>,
) -> Result<(StatusCode, Json<GroupSummaryDto>), ApiError> {
    let name = payload.name.trim();
    if name.is_empty() || name.len() > 255 {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Nazwa grupy nie może być pusta (maks. 255 znaków)",
        ));
    }
    if name.contains('\0') || payload.description.contains('\0') {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Pola tekstowe nie mogą zawierać bajtów zerowych (NUL)",
        ));
    }

    let slug = if payload.slug.trim().is_empty() {
        slugify_ascii(name)
    } else {
        payload.slug.trim().to_lowercase()
    };

    if !is_valid_slug(&slug) {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Pole `slug` może zawierać wyłącznie małe litery a-z, cyfry 0-9 oraz pojedyncze myślniki (np. aisd-2026)",
        ));
    }

    let description = payload.description.trim().to_string();

    let inserted = sqlx::query!(
        r#"
        INSERT INTO groups (slug, name, description, is_public)
        VALUES ($1, $2, $3, $4)
        ON CONFLICT (slug) DO NOTHING
        RETURNING id, slug, name, description, is_public, created_at
        "#,
        slug,
        name,
        description,
        payload.is_public,
    )
    .fetch_optional(&state.db)
    .await
    .map_err(|err| {
        error!(error = %err, "Błąd zapisu nowej grupy w PostgreSQL");
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Nie udało się utworzyć grupy w bazie danych",
        )
    })?;

    let Some(g) = inserted else {
        return Err(api_error(
            StatusCode::CONFLICT,
            "Grupa o podanym identyfikatorze `slug` już istnieje",
        ));
    };

    info!(group_id = g.id, slug = %g.slug, "Utworzono nową grupę zajęciową");

    Ok((
        StatusCode::CREATED,
        Json(GroupSummaryDto {
            id: g.id,
            slug: g.slug,
            name: g.name,
            description: g.description,
            is_public: g.is_public,
            problem_count: 0,
            created_at: g.created_at,
        }),
    ))
}

async fn create_group_task_category(
    State(state): State<AppState>,
    Path(group_id): Path<i32>,
    Json(payload): Json<CreateGroupTaskCategoryRequest>,
) -> Result<(StatusCode, Json<GroupTaskCategoryDto>), ApiError> {
    let name = payload.name.trim();
    if name.is_empty() || name.chars().count() > 100 || name.contains('\0') {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Podaj nazwę kategorii (maks. 100 znaków)",
        ));
    }

    let category = sqlx::query_as::<_, GroupTaskCategoryDto>(
        "INSERT INTO group_task_categories (group_id, name) VALUES ($1, $2) RETURNING id, name",
    )
    .bind(group_id)
    .bind(name)
    .fetch_one(&state.db)
    .await
    .map_err(|err| {
        if let Some(db_err) = err.as_database_error() {
            if db_err.is_unique_violation() {
                return api_error(StatusCode::CONFLICT, "Kategoria o tej nazwie już istnieje w grupie");
            }
            if db_err.is_foreign_key_violation() {
                return api_error(StatusCode::NOT_FOUND, "Nie znaleziono grupy");
            }
        }
        error!(group_id, error = %err, "Błąd tworzenia kategorii zadań");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się utworzyć kategorii")
    })?;

    Ok((StatusCode::CREATED, Json(category)))
}

async fn update_group_task(
    State(state): State<AppState>,
    Path((group_id, problem_id)): Path<(i32, i32)>,
    Json(payload): Json<UpdateGroupTaskRequest>,
) -> Result<Json<Value>, ApiError> {
    if payload.due_date.is_some_and(|date| !(1..=9999).contains(&date.year())) {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Podaj poprawny termin zadania",
        ));
    }

    let updated = sqlx::query(
        "UPDATE group_problems SET category_id = $3, due_date = $4
         WHERE group_id = $1 AND problem_id = $2",
    )
    .bind(group_id)
    .bind(problem_id)
    .bind(payload.category_id)
    .bind(payload.due_date)
    .execute(&state.db)
    .await
    .map_err(|err| {
        if err
            .as_database_error()
            .is_some_and(|db_err| db_err.is_foreign_key_violation())
        {
            return api_error(StatusCode::BAD_REQUEST, "Wybierz kategorię z tej grupy");
        }
        error!(group_id, problem_id, error = %err, "Błąd aktualizacji zadania w grupie");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się zapisać ustawień zadania")
    })?;

    if updated.rows_affected() == 0 {
        return Err(api_error(
            StatusCode::NOT_FOUND,
            "Nie znaleziono zadania w tej grupie",
        ));
    }
    Ok(Json(json!({ "category_id": payload.category_id, "due_date": payload.due_date })))
}

async fn attach_existing_problem_to_group(
    State(state): State<AppState>,
    Path(group_id): Path<i32>,
    Json(payload): Json<AttachProblemRequest>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let group_exists = sqlx::query_scalar!(
        r#"SELECT EXISTS(SELECT 1 FROM groups WHERE id = $1) AS "exists!""#,
        group_id
    )
    .fetch_one(&state.db)
    .await
    .map_err(|err| {
        error!(error = %err, "Błąd weryfikacji istnienia grupy");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
    })?;

    if !group_exists {
        return Err(api_error(StatusCode::NOT_FOUND, "Grupa nie istnieje"));
    }

    let problem_exists = sqlx::query_scalar!(
        r#"SELECT EXISTS(SELECT 1 FROM problems WHERE id = $1) AS "exists!""#,
        payload.problem_id
    )
    .fetch_one(&state.db)
    .await
    .map_err(|err| {
        error!(error = %err, "Błąd weryfikacji istnienia zadania");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
    })?;

    if !problem_exists {
        return Err(api_error(StatusCode::NOT_FOUND, "Zadanie nie istnieje"));
    }

    let order = match payload.display_order {
        Some(o) => o,
        None => {
            sqlx::query_scalar!(
                r#"
                SELECT (COALESCE(MAX(display_order), 0) + 1)::int4 AS "next!"
                FROM group_problems
                WHERE group_id = $1
                "#,
                group_id
            )
            .fetch_one(&state.db)
            .await
            .map_err(|err| {
                error!(error = %err, "Błąd wyliczania display_order");
                api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
            })?
        }
    };

    sqlx::query!(
        r#"
        INSERT INTO group_problems (group_id, problem_id, display_order)
        VALUES ($1, $2, $3)
        ON CONFLICT (group_id, problem_id) DO UPDATE
        SET display_order = EXCLUDED.display_order
        "#,
        group_id,
        payload.problem_id,
        order,
    )
    .execute(&state.db)
    .await
    .map_err(|err| {
        error!(error = %err, "Błąd podpinania zadania do grupy");
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Nie udało się przypisać zadania do grupy",
        )
    })?;

    Ok((
        StatusCode::OK,
        Json(json!({
            "group_id": group_id,
            "problem_id": payload.problem_id,
            "display_order": order,
        })),
    ))
}

async fn upload_problem_to_group(
    State(state): State<AppState>,
    Path(group_id): Path<i32>,
    mut multipart: Multipart,
) -> Result<(StatusCode, Json<GroupProblemDto>), ApiError> {
    let group_exists = sqlx::query_scalar!(
        r#"SELECT EXISTS(SELECT 1 FROM groups WHERE id = $1) AS "exists!""#,
        group_id
    )
    .fetch_one(&state.db)
    .await
    .map_err(|err| {
        error!(error = %err, "Błąd sprawdzania grupy przy wgrywaniu zadania");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
    })?;

    if !group_exists {
        return Err(api_error(
            StatusCode::NOT_FOUND,
            "Wybrana grupa nie istnieje",
        ));
    }

    let mut title: Option<String> = None;
    let mut slug: Option<String> = None;
    let mut statement_md: Option<String> = None;
    let mut eval_mode = "cpp_io".to_string();
    let mut starter_code: Option<String> = None;
    let mut time_limit_ms: i32 = 1000;
    let mut memory_limit_kb: i32 = 262_144;
    let mut category_id: Option<i32> = None;
    let mut display_order: Option<i32> = None;
    let mut zip_bytes: Option<Vec<u8>> = None;

    while let Some(field) = multipart.next_field().await.map_err(|err| {
        warn!(error = %err, "Błąd odczytu pola multipart/form-data");
        api_error(
            StatusCode::BAD_REQUEST,
            "Nieprawidłowy format żądania multipart/form-data lub przekroczony limit 64 MiB",
        )
    })? {
        let field_name = field.name().unwrap_or("").to_string();
        let is_zip_file = matches!(field_name.as_str(), "tests_zip" | "zip" | "file")
            || field
                .file_name()
                .map(|n| n.to_ascii_lowercase().ends_with(".zip"))
                .unwrap_or(false);

        if is_zip_file {
            let data = field.bytes().await.map_err(|err| {
                warn!(error = %err, "Błąd odczytu pliku ZIP z multipart");
                api_error(
                    StatusCode::BAD_REQUEST,
                    "Nie udało się odczytać przesłanego pliku .zip",
                )
            })?;
            if data.is_empty() {
                return Err(api_error(
                    StatusCode::BAD_REQUEST,
                    "Przesłany plik .zip jest pusty",
                ));
            }
            if data.len() > MAX_ZIP_UPLOAD_BYTES {
                return Err(api_error(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "Archiwum .zip przekracza dopuszczalny rozmiar 64 MiB",
                ));
            }
            zip_bytes = Some(data.to_vec());
            continue;
        }

        let text = field.text().await.map_err(|_| {
            api_error(
                StatusCode::BAD_REQUEST,
                "Pole formularza zawiera niepoprawny tekst UTF-8",
            )
        })?;

        if text.contains('\0') {
            return Err(api_error(
                StatusCode::BAD_REQUEST,
                "Pola formularza nie mogą zawierać bajtów zerowych (NUL)",
            ));
        }

        match field_name.as_str() {
            "title" => title = Some(text),
            "slug" => slug = Some(text),
            "statement_md" | "statement" => statement_md = Some(text),
            "eval_mode" => {
                let m = text.trim();
                if !m.is_empty() {
                    eval_mode = m.to_string();
                }
            }
            "starter_code" => starter_code = Some(text),
            "time_limit_ms" => {
                if !text.trim().is_empty() {
                    time_limit_ms = text.trim().parse::<i32>().map_err(|_| {
                        api_error(
                            StatusCode::BAD_REQUEST,
                            "Pole `time_limit_ms` musi być liczbą całkowitą (100..30000)",
                        )
                    })?;
                }
            }
            "memory_limit_kb" => {
                if !text.trim().is_empty() {
                    memory_limit_kb = text.trim().parse::<i32>().map_err(|_| {
                        api_error(
                            StatusCode::BAD_REQUEST,
                            "Pole `memory_limit_kb` musi być liczbą całkowitą",
                        )
                    })?;
                }
            }
            "memory_limit_mb" => {
                if !text.trim().is_empty() {
                    let mb = text.trim().parse::<i32>().map_err(|_| {
                        api_error(
                            StatusCode::BAD_REQUEST,
                            "Pole `memory_limit_mb` musi być liczbą całkowitą (4..2048)",
                        )
                    })?;
                    memory_limit_kb = mb.saturating_mul(1024);
                }
            }
            "category_id" => {
                category_id = Some(text.trim().parse::<i32>().map_err(|_| {
                    api_error(StatusCode::BAD_REQUEST, "Wybierz poprawną kategorię zadania")
                })?);
            }
            "display_order" => {
                if !text.trim().is_empty() {
                    display_order = Some(text.trim().parse::<i32>().map_err(|_| {
                        api_error(
                            StatusCode::BAD_REQUEST,
                            "Pole `display_order` musi być liczbą całkowitą",
                        )
                    })?);
                }
            }
            _ => {}
        }
    }

    let title = title
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .ok_or_else(|| api_error(StatusCode::BAD_REQUEST, "Pole `title` jest wymagane"))?;

    let statement = statement_md
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            api_error(
                StatusCode::BAD_REQUEST,
                "Treść zadania (`statement_md`) jest wymagana",
            )
        })?;

    if !matches!(eval_mode.as_str(), "cpp_io" | "c_unit") {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Dozwolone wartości `eval_mode` to `cpp_io` lub `c_unit`",
        ));
    }

    if !(100..=30_000).contains(&time_limit_ms) {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Limit czasu musi mieścić się w przedziale 100..30000 ms",
        ));
    }

    if !(4_096..=2_097_152).contains(&memory_limit_kb) {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Limit pamięci musi mieścić się w przedziale 4 MB .. 2048 MB",
        ));
    }

    let raw_zip = zip_bytes.ok_or_else(|| {
        api_error(
            StatusCode::BAD_REQUEST,
            "Brak paczki `.zip` z testami (pole `tests_zip`)",
        )
    })?;

    let base_slug = match slug.map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()) {
        Some(s) => {
            if !is_valid_slug(&s) {
                return Err(api_error(
                    StatusCode::BAD_REQUEST,
                    "Pole `slug` może zawierać wyłącznie małe litery a-z, cyfry 0-9 i pojedyncze myślniki",
                ));
            }
            s
        }
        None => slugify_ascii(&title),
    };

    let unpacked = tokio::task::spawn_blocking(move || unpack_problem_zip(&raw_zip))
        .await
        .map_err(|_| {
            api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Przerwano zadanie rozpakowywania archiwum .zip",
            )
        })?
        .map_err(|err| api_error(StatusCode::BAD_REQUEST, &err.to_string()))?;

    if eval_mode == "c_unit" && unpacked.harness_c.is_none() {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Zadanie w trybie `c_unit` wymaga dołączenia pliku `harness.c` wewnątrz paczki `.zip`",
        ));
    }

    let starter = starter_code
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            if eval_mode == "c_unit" {
                DEFAULT_C_STARTER.to_string()
            } else {
                DEFAULT_CPP_STARTER.to_string()
            }
        });

    let mut tx = state.db.begin().await.map_err(|err| {
        error!(error = %err, "Błąd otwarcia transakcji przy dodawaniu zadania");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
    })?;

    let problem_id = sqlx::query_scalar!(
        r#"
        INSERT INTO problems (slug, title, statement, time_limit_ms, memory_limit_kb, eval_mode, starter_code)
        VALUES ($1, $2, $3, $4, $5, $6, $7)
        ON CONFLICT (slug) DO NOTHING
        RETURNING id
        "#,
        base_slug,
        title,
        statement,
        time_limit_ms,
        memory_limit_kb,
        eval_mode,
        starter,
    )
    .fetch_optional(&mut *tx)
    .await
    .map_err(|err| {
        error!(error = %err, "Błąd wstawiania nowego zadania do tabeli `problems`");
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Nie udało się zapisać zadania w bazie danych",
        )
    })?
    .ok_or_else(|| api_error(StatusCode::CONFLICT, "Zadanie o podanym slugu już istnieje"))?;

    let order = match display_order {
        Some(o) => o,
        None => {
            sqlx::query_scalar!(
                r#"
                SELECT (COALESCE(MAX(display_order), 0) + 1)::int4 AS "next!"
                FROM group_problems
                WHERE group_id = $1
                "#,
                group_id
            )
            .fetch_one(&mut *tx)
            .await
            .map_err(|err| {
                error!(error = %err, "Błąd wyliczania display_order");
                api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
            })?
        }
    };

    fs::create_dir_all(&state.problems_dir).await.map_err(|err| {
        error!(error = %err, "Błąd tworzenia katalogu zadań");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie można zapisać plików zadania")
    })?;
    let problem_dir = state.problems_dir.join(problem_id.to_string());
    if let Err(err) = fs::create_dir(&problem_dir).await {
        error!(error = %err, path = %problem_dir.display(), "Błąd tworzenia katalogu zadania");
        return Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Nie udało się utworzyć katalogu testów na dysku",
        ));
    }

    let write_files_res: Result<(Option<String>, Option<String>, i32)> = async {
        let mut checker_rel = None;
        let mut harness_rel = None;

        if let Some(chk_bytes) = &unpacked.checker_cpp {
            fs::write(problem_dir.join("checker.cpp"), chk_bytes).await?;
            checker_rel = Some(format!("{problem_id}/checker.cpp"));
        }

        if let Some(hrn_bytes) = &unpacked.harness_c {
            fs::write(problem_dir.join("harness.c"), hrn_bytes).await?;
            harness_rel = Some(format!("{problem_id}/harness.c"));
        }

        let count = unpacked.tests.len() as i32;
        let base_pts = 100 / count;
        let remainder = 100 % count;
        let mut total_pts = 0;

        for (idx, tc) in unpacked.tests.iter().enumerate() {
            let ordinal = (idx as i32) + 1;
            let extra = if (idx as i32) >= (count - remainder) {
                1
            } else {
                0
            };
            let pts = base_pts + extra;
            total_pts += pts;

            let in_rel = format!("{problem_id}/{ordinal}.in");
            let out_rel = format!("{problem_id}/{ordinal}.out");

            fs::write(problem_dir.join(format!("{ordinal}.in")), &tc.input_bytes).await?;
            fs::write(problem_dir.join(format!("{ordinal}.out")), &tc.output_bytes).await?;

            let is_sample = ordinal == 1 || tc.is_sample_hint;
            let test_name = if is_sample {
                format!("{ordinal} (przykład — {})", tc.stem)
            } else {
                format!("{ordinal} ({})", tc.stem)
            };

            sqlx::query!(
                r#"
                INSERT INTO test_cases (problem_id, ordinal, name, input_path, expected_output_path, is_sample, points)
                VALUES ($1, $2, $3, $4, $5, $6, $7)
                "#,
                problem_id,
                ordinal,
                test_name,
                in_rel,
                out_rel,
                is_sample,
                pts,
            )
            .execute(&mut *tx)
            .await?;
        }

        Ok((checker_rel, harness_rel, total_pts))
    }
    .await;

    let (checker_rel, harness_rel, max_points) = match write_files_res {
        Ok(v) => v,
        Err(err) => {
            error!(error = %err, "Błąd zapisu plików testowych nowego zadania");
            let _ = fs::remove_dir_all(&problem_dir).await;
            return Err(api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Nie udało się zapisać rozpakowanych plików testowych",
            ));
        }
    };

    if checker_rel.is_some() || harness_rel.is_some() {
        if let Err(err) = sqlx::query!(
            r#"
            UPDATE problems
            SET checker_path = $2,
                harness_path = $3
            WHERE id = $1
            "#,
            problem_id,
            checker_rel,
            harness_rel,
        )
        .execute(&mut *tx)
        .await
        {
            error!(error = %err, "Błąd aktualizacji ścieżek checker/harness");
            let _ = fs::remove_dir_all(&problem_dir).await;
            return Err(api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Błąd zapisu metadanych zadania",
            ));
        }
    }

    let category_id = match sqlx::query_scalar::<_, i32>(
        "INSERT INTO group_problems (group_id, problem_id, display_order, category_id)
         VALUES ($1, $2, $3, $4) RETURNING category_id",
    )
    .bind(group_id)
    .bind(problem_id)
    .bind(order)
    .bind(category_id)
    .fetch_one(&mut *tx)
    .await
    {
        Ok(category_id) => category_id,
        Err(err) => {
            let _ = fs::remove_dir_all(&problem_dir).await;
            if err.as_database_error().and_then(|db_err| db_err.constraint())
                == Some("group_problems_category_fkey")
            {
                return Err(api_error(StatusCode::BAD_REQUEST, "Wybierz kategorię z tej grupy"));
            }
            error!(error = %err, "Błąd przypisywania nowego zadania do grupy");
            return Err(api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Nie udało się przypisać zadania do grupy",
            ));
        }
    };

    if let Err(err) = tx.commit().await {
        error!(error = %err, "Błąd zatwierdzania transakcji dodawania zadania");
        let _ = fs::remove_dir_all(&problem_dir).await;
        return Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Nie udało się zatwierdzić zapisu zadania",
        ));
    }

    let test_count = unpacked.tests.len() as i64;
    info!(
        problem_id,
        group_id,
        slug = %base_slug,
        test_count,
        "Dodano nowe zadanie z paczki ZIP i przypisano do grupy"
    );

    Ok((
        StatusCode::CREATED,
        Json(GroupProblemDto {
            id: problem_id,
            slug: base_slug,
            title,
            eval_mode,
            has_custom_checker: checker_rel.is_some(),
            time_limit_ms,
            memory_limit_kb,
            test_count,
            max_points,
            display_order: order,
            category_id,
            due_date: None,
        }),
    ))
}

async fn rejudge_problem(
    State(state): State<AppState>,
    Path(problem_id): Path<i32>,
) -> Result<Json<RejudgeResponse>, ApiError> {
    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS(SELECT 1 FROM problems WHERE id = $1) AS "exists!""#,
        problem_id
    )
    .fetch_one(&state.db)
    .await
    .map_err(|err| {
        error!(error = %err, "Błąd sprawdzania zadania do rejudge");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
    })?;

    if !exists {
        return Err(api_error(
            StatusCode::NOT_FOUND,
            "Zadanie o podanym ID nie istnieje",
        ));
    }

    let mut tx = state.db.begin().await.map_err(|err| {
        error!(error = %err, "Błąd otwarcia transakcji rejudge");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
    })?;

    // Keep the current worker's claim until its final status update. The trigger
    // then clears partial results and returns the submission to the pending queue.
    let reset_rows = sqlx::query!(
        r#"
        UPDATE submissions
        SET rejudge_requested = (status = 'RUNNING'),
            status = CASE WHEN status = 'RUNNING' THEN status ELSE 'PENDING' END,
            execution_time_ms = NULL,
            memory_kb = NULL,
            score = NULL,
            max_score = NULL,
            compiler_output = NULL
        WHERE problem_id = $1
        RETURNING id, rejudge_requested
        "#,
        problem_id,
    )
    .fetch_all(&mut *tx)
    .await
    .map_err(|err| {
        error!(error = %err, "Błąd resetowania zgłoszeń do rejudge");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
    })?;

    let ready_ids: Vec<_> = reset_rows.iter()
        .filter(|row| !row.rejudge_requested)
        .map(|row| row.id)
        .collect();
    let mut sorted_ids: Vec<_> = reset_rows.into_iter().map(|row| row.id).collect();
    sorted_ids.sort_unstable();

    if !ready_ids.is_empty() {
        sqlx::query!(
            r#"
            DELETE FROM submission_test_results
            WHERE submission_id = ANY($1)
            "#,
            &ready_ids,
        )
        .execute(&mut *tx)
        .await
        .map_err(|err| {
            error!(error = %err, "Błąd czyszczenia starych wyników cząstkowych podczas rejudge");
            api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
        })?;
    }

    tx.commit().await.map_err(|err| {
        error!(error = %err, "Błąd zatwierdzenia transakcji rejudge");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
    })?;

    if let Err(err) = state.queue.enqueue_many(&sorted_ids).await {
        warn!(
            problem_id,
            error = %err,
            "Redis niedostępny przy rejudge — worker podejmie zgłoszenia z PostgreSQL"
        );
    }

    info!(
        problem_id,
        rejudged_count = sorted_ids.len(),
        "Zakolejkowano ponowne sprawdzenie zgłoszeń zadania (Rejudge)"
    );

    Ok(Json(RejudgeResponse {
        problem_id,
        rejudged_count: sorted_ids.len(),
    }))
}

fn unpack_problem_zip(raw_zip: &[u8]) -> Result<UnpackedProblemPackage> {
    let cursor = Cursor::new(raw_zip);
    let mut archive =
        zip::ZipArchive::new(cursor).context("Przesłany plik nie jest poprawnym archiwum .zip")?;

    if archive.len() > MAX_ZIP_ENTRIES {
        bail!(
            "Archiwum .zip zawiera zbyt wiele wpisów ({}, limit wynosi {})",
            archive.len(),
            MAX_ZIP_ENTRIES
        );
    }

    let mut total_unpacked: usize = 0;
    let mut inputs: HashMap<String, Vec<u8>> = HashMap::new();
    let mut outputs: HashMap<String, Vec<u8>> = HashMap::new();
    let mut checker_cpp: Option<Vec<u8>> = None;
    let mut harness_c: Option<Vec<u8>> = None;

    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .context("Nie udało się odczytać wpisu wewnątrz archiwum .zip")?;

        if entry.is_dir() || entry.is_symlink() {
            continue;
        }

        let raw_name = entry.name().replace('\\', "/");
        if raw_name.starts_with("__MACOSX/") {
            continue;
        }

        let rel_path = std::path::Path::new(&raw_name);
        for comp in rel_path.components() {
            if matches!(
                comp,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            ) {
                bail!("Archiwum .zip zawiera niedozwoloną ścieżkę: {raw_name}");
            }
        }

        let Some(file_name) = rel_path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };

        if file_name.starts_with('.') || file_name.eq_ignore_ascii_case("Thumbs.db") {
            continue;
        }

        let remaining_total = MAX_TOTAL_UNPACKED_BYTES.saturating_sub(total_unpacked);
        let cap = MAX_SINGLE_UNPACKED_BYTES.min(remaining_total);

        let mut buf = Vec::new();
        entry
            .take((cap as u64) + 1)
            .read_to_end(&mut buf)
            .with_context(|| format!("Błąd dekompresji pliku '{file_name}' z archiwum .zip"))?;

        if buf.len() > MAX_SINGLE_UNPACKED_BYTES {
            bail!(
                "Plik '{file_name}' wewnątrz .zip przekracza limit pojedynczego pliku (32 MiB)"
            );
        }
        total_unpacked = total_unpacked.saturating_add(buf.len());
        if total_unpacked > MAX_TOTAL_UNPACKED_BYTES {
            bail!("Łączny rozmiar rozpakowanych plików przekracza limit 128 MiB");
        }

        if file_name == "checker.cpp" {
            checker_cpp = Some(buf);
            continue;
        }
        if file_name == "harness.c" {
            harness_c = Some(buf);
            continue;
        }

        let Some((stem, ext)) = file_name.rsplit_once('.') else {
            continue;
        };
        let stem_clean = stem.trim();
        if stem_clean.is_empty() {
            continue;
        }

        match ext.to_ascii_lowercase().as_str() {
            "in" => {
                if inputs.insert(stem_clean.to_string(), buf).is_some() {
                    bail!("Zduplikowany plik wejściowy '{stem_clean}.in' w archiwum .zip");
                }
            }
            "out" | "ans" => {
                if outputs.insert(stem_clean.to_string(), buf).is_some() {
                    bail!("Zduplikowany plik wyjściowy dla testu '{stem_clean}' w archiwum .zip");
                }
            }
            _ => {}
        }
    }

    if inputs.is_empty() {
        bail!(
            "Archiwum .zip nie zawiera żadnych plików testowych `.in` (oczekiwano par np. `1.in` + `1.out`)"
        );
    }

    for stem in inputs.keys() {
        if !outputs.contains_key(stem) {
            bail!("Brak odpowiadającego pliku `{stem}.out` dla testu `{stem}.in` w archiwum .zip");
        }
    }
    for stem in outputs.keys() {
        if !inputs.contains_key(stem) {
            bail!("Brak odpowiadającego pliku `{stem}.in` dla pliku wyjściowego `{stem}.out`");
        }
    }

    let mut stems: Vec<String> = inputs.keys().cloned().collect();
    stems.sort_by(|a, b| compare_test_stems(a, b));

    let mut tests = Vec::with_capacity(stems.len());
    for stem in stems {
        let Some(in_bytes) = inputs.remove(&stem) else {
            continue;
        };
        let Some(out_bytes) = outputs.remove(&stem) else {
            continue;
        };
        let lower = stem.to_ascii_lowercase();
        let is_sample_hint = lower.contains("sample")
            || lower.contains("przyklad")
            || lower.contains("example")
            || lower == "0";

        tests.push(UnpackedTestPair {
            stem,
            is_sample_hint,
            input_bytes: in_bytes,
            output_bytes: out_bytes,
        });
    }

    Ok(UnpackedProblemPackage {
        tests,
        checker_cpp,
        harness_c,
    })
}

fn compare_test_stems(a: &str, b: &str) -> std::cmp::Ordering {
    match (a.parse::<u64>(), b.parse::<u64>()) {
        (Ok(na), Ok(nb)) => na.cmp(&nb).then_with(|| a.cmp(b)),
        (Ok(_), Err(_)) => std::cmp::Ordering::Less,
        (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
        (Err(_), Err(_)) => a.cmp(b),
    }
}

pub fn is_valid_slug(slug: &str) -> bool {
    if slug.is_empty() || slug.len() > 100 {
        return false;
    }
    if slug.starts_with('-') || slug.ends_with('-') || slug.contains("--") {
        return false;
    }
    slug.bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub fn slugify_ascii(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_dash = false;

    for ch in input.chars() {
        let mapped = match ch {
            'ą' | 'Ą' => Some('a'),
            'ć' | 'Ć' => Some('c'),
            'ę' | 'Ę' => Some('e'),
            'ł' | 'Ł' => Some('l'),
            'ń' | 'Ń' => Some('n'),
            'ó' | 'Ó' => Some('o'),
            'ś' | 'Ś' => Some('s'),
            'ź' | 'Ź' | 'ż' | 'Ż' => Some('z'),
            c if c.is_ascii_alphanumeric() => Some(c.to_ascii_lowercase()),
            _ => None,
        };

        if let Some(c) = mapped {
            out.push(c);
            prev_dash = false;
        } else if !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }

    while out.ends_with('-') {
        out.pop();
    }
    if out.len() > 80 {
        out.truncate(80);
        while out.ends_with('-') {
            out.pop();
        }
    }
    if out.is_empty() {
        "zadanie".to_string()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    #[test]
    fn validates_admin_token_in_constant_time() {
        assert!(is_valid_admin_token(Some("tajny-123"), Some("tajny-123")));
        assert!(!is_valid_admin_token(Some("tajny-123"), Some("tajny-124")));
        assert!(!is_valid_admin_token(Some("tajny-123"), Some("tajny")));
        assert!(!is_valid_admin_token(Some("tajny-123"), None));
        assert!(!is_valid_admin_token(None, Some("tajny-123")));
        assert!(!is_valid_admin_token(Some(""), Some("")));
    }

    #[test]
    fn slugifies_polish_titles_cleanly() {
        assert_eq!(slugify_ascii("AiSD 2026 — Grafy i Drzewa!"), "aisd-2026-grafy-i-drzewa");
        assert_eq!(slugify_ascii("Zażółć gęślą jaźń"), "zazolc-gesla-jazn");
        assert!(is_valid_slug("aisd-2026"));
        assert!(!is_valid_slug("-zly"));
        assert!(!is_valid_slug("zly--slug"));
        assert!(!is_valid_slug("Zly_Slug"));
    }

    #[test]
    fn unpacks_zip_sorting_tests_numerically_and_rejects_traversal() {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut buf);
            let opts = SimpleFileOptions::default();
            zw.start_file("tests/10.in", opts).unwrap();
            zw.write_all(b"10\n").unwrap();
            zw.start_file("tests/10.out", opts).unwrap();
            zw.write_all(b"100\n").unwrap();
            zw.start_file("tests/2.in", opts).unwrap();
            zw.write_all(b"2\n").unwrap();
            zw.start_file("tests/2.out", opts).unwrap();
            zw.write_all(b"4\n").unwrap();
            zw.start_file("tests/1.in", opts).unwrap();
            zw.write_all(b"1\n").unwrap();
            zw.start_file("tests/1.out", opts).unwrap();
            zw.write_all(b"1\n").unwrap();
            zw.finish().unwrap();
        }

        let pkg = unpack_problem_zip(buf.get_ref()).unwrap();
        let stems: Vec<&str> = pkg.tests.iter().map(|t| t.stem.as_str()).collect();
        assert_eq!(stems, vec!["1", "2", "10"]);

        // Test odrzucenia ścieżki `../` (Zip-Slip)
        let mut evil_buf = Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut evil_buf);
            let opts = SimpleFileOptions::default();
            zw.start_file("../evil.in", opts).unwrap();
            zw.write_all(b"x").unwrap();
            zw.start_file("../evil.out", opts).unwrap();
            zw.write_all(b"x").unwrap();
            zw.finish().unwrap();
        }
        assert!(unpack_problem_zip(evil_buf.get_ref()).is_err());
    }
}
