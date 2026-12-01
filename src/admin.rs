use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::Component;

use anyhow::{bail, Context, Result};
use axum::extract::{
    DefaultBodyLimit, FromRequestParts, MatchedPath, Multipart, Path, Query, RawPathParams, Request,
    State,
};
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use chrono::{Datelike, NaiveDate};
use serde_json::{json, Value};
use tokio::fs;
use tracing::{error, info, warn};

use crate::api::{api_error, ApiError, AppState};
use crate::auth::{admin_user_routes, CurrentUser};
use crate::models::{
    default_io_languages_vec, normalize_allowed_languages, AttachProblemRequest, BankProblemDto,
    BulkGroupTasksRequest, CreateGroupRequest, CreateGroupTaskCategoryRequest,
    DeleteGroupTaskCategoryQuery, DeleteGroupTaskCategoryResponse, GroupProblemDto,
    GroupSummaryDto, GroupTaskCategoryDto, ProblemSummaryDto, RejudgeResponse,
    ReorderGroupTaskCategoriesRequest, SetProblemVisibilityRequest, UpdateGroupRequest,
    UpdateGroupTaskCategoryRequest, UpdateGroupTaskRequest, UpdateProblemRequest,
};

/// Maksymalny rozmiar przesłanego archiwum `.zip` (64 MiB).
const MAX_ZIP_UPLOAD_BYTES: usize = 64 * 1024 * 1024;
/// Maksymalna liczba wpisów wewnątrz archiwum `.zip` (zadania olimpijskie mają setki testów).
const MAX_ZIP_ENTRIES: usize = 2000;
/// Maksymalny rozmiar pojedynczego rozpakowanego pliku testowego (64 MiB).
pub(crate) const MAX_SINGLE_UNPACKED_BYTES: usize = 64 * 1024 * 1024;
/// Maksymalny łączny rozmiar wszystkich rozpakowanych plików z jednego `.zip` (256 MiB — ochrona przed Zip-Bomb).
/// shortcut: cała paczka jest rozpakowywana do pamięci; przy większych testach przejść na zapis strumieniowy na dysk.
const MAX_TOTAL_UNPACKED_BYTES: usize = 256 * 1024 * 1024;
/// Domyślna maksymalna liczba punktów nowego zadania.
const DEFAULT_MAX_SCORE: i32 = 100;
pub(crate) const MAX_PROBLEM_SCORE: i32 = 100_000;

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
    /// Numer grupy (podzadania) wykryty z nazwy pliku; 0 = przykłady.
    group: i32,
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

/// Middleware `axum` chroniący wszystkie trasy `/api/admin/...`: admin ma pełny dostęp,
/// ćwiczeniowiec tylko do własnych grup (`/groups/:group_id/...`) i zadań (`/problems/:problem_id/...`),
/// bez zarządzania kontami (`/users...`).
pub async fn require_admin(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let (mut parts, body) = req.into_parts();
    let user = CurrentUser::from_request_parts(&mut parts, &state).await?;
    if !user.is_admin {
        let forbidden = |msg| Err(api_error(StatusCode::FORBIDDEN, msg));
        if !user.is_instructor {
            return forbidden("Ta operacja wymaga uprawnień administratora");
        }
        let matched = parts
            .extensions
            .get::<MatchedPath>()
            .map(|m| m.as_str().to_owned())
            .unwrap_or_default();
        let route = matched.split_once("/admin").map_or(matched.as_str(), |(_, r)| r);
        let params = RawPathParams::from_request_parts(&mut parts, &state).await.ok();
        let param = |key: &str| {
            params.as_ref().and_then(|p| {
                p.iter()
                    .find(|(k, _)| *k == key)
                    .and_then(|(_, v)| v.parse::<i32>().ok())
            })
        };
        // `/problems/:problem_id/groups/:group_id` to grupy testów, więc o rodzaju zasobu decyduje pierwszy segment.
        let owner_check = if route.starts_with("/users") {
            return forbidden("Zarządzanie kontami jest dostępne tylko dla administratora");
        } else if route.starts_with("/groups/") {
            Some((
                "SELECT EXISTS(SELECT 1 FROM groups WHERE id = $1 AND owner_id = $2)",
                param("group_id"),
            ))
        } else if route == "/problems/:problem_id/copy" {
            Some((
                "SELECT EXISTS(SELECT 1 FROM problems WHERE id = $1 AND (owner_id = $2 OR is_shared))",
                param("problem_id"),
            ))
        } else if route.starts_with("/problems/") {
            Some((
                "SELECT EXISTS(SELECT 1 FROM problems WHERE id = $1 AND owner_id = $2)",
                param("problem_id"),
            ))
        } else {
            None
        };
        if let Some((sql, id)) = owner_check {
            let owns = sqlx::query_scalar::<_, bool>(sql)
                .bind(id.unwrap_or(0))
                .bind(user.id)
                .fetch_one(&state.db)
                .await
                .map_err(|err| {
                    error!(error = %err, "Błąd sprawdzania właściciela zasobu");
                    api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
                })?;
            if !owns {
                return forbidden("Możesz zarządzać tylko własnymi grupami i zadaniami");
            }
        }
    }
    Ok(next.run(Request::from_parts(parts, body)).await)
}

pub fn admin_routes(state: AppState) -> Router<AppState> {
    Router::new()
        .route("/session", get(verify_admin_session))
        .route("/groups", post(create_group))
        .route(
            "/groups/:group_id",
            patch(update_group).delete(delete_group),
        )
        .route(
            "/groups/:group_id/problems",
            post(upload_problem_to_group)
                .layer(DefaultBodyLimit::max(MAX_ZIP_UPLOAD_BYTES + 2 * 1024 * 1024)),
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
            "/groups/:group_id/categories/reorder",
            post(reorder_group_task_categories),
        )
        .route(
            "/groups/:group_id/categories/:category_id",
            patch(rename_group_task_category).delete(delete_group_task_category),
        )
        .route(
            "/groups/:group_id/problems/:problem_id",
            delete(detach_problem_from_group),
        )
        .route(
            "/groups/:group_id/problems/:problem_id/organization",
            post(update_group_task),
        )
        .route("/groups/:group_id/tasks/bulk", post(bulk_update_group_tasks))
        .route(
            "/problems",
            get(list_bank_problems)
                .post(create_bank_problem)
                .layer(DefaultBodyLimit::max(MAX_ZIP_UPLOAD_BYTES + 2 * 1024 * 1024)),
        )
        .route(
            "/problems/:problem_id",
            patch(update_problem).delete(delete_problem_permanently),
        )
        .route(
            "/problems/:problem_id/visibility",
            patch(set_problem_visibility),
        )
        .route(
            "/problems/:problem_id/copy",
            post(copy_problem_to_bank),
        )
        .route("/problems/:problem_id/rejudge", post(rejudge_problem))
        .merge(admin_user_routes())
        .merge(crate::test_admin::test_admin_routes())
        .merge(crate::group_members::group_member_routes())
        .fallback(|| async { StatusCode::NOT_FOUND })
        .layer(middleware::from_fn_with_state(state, require_admin))
}

async fn verify_admin_session() -> Json<Value> {
    Json(json!({ "authenticated": true }))
}

async fn create_group(
    State(state): State<AppState>,
    user: CurrentUser,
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
    let allowed_languages = match payload.allowed_languages.as_deref() {
        Some(raw) => normalize_allowed_languages(raw)
            .map_err(|err| api_error(StatusCode::BAD_REQUEST, &err.to_string()))?,
        None => default_io_languages_vec(),
    };

    #[derive(sqlx::FromRow)]
    struct CreatedGroupRow {
        id: i32,
        slug: String,
        name: String,
        description: String,
        is_public: bool,
        allowed_languages: Vec<String>,
        created_at: chrono::DateTime<chrono::Utc>,
    }

    let inserted = sqlx::query_as::<_, CreatedGroupRow>(
        r#"
        INSERT INTO groups (slug, name, description, is_public, allowed_languages, owner_id)
        VALUES ($1, $2, $3, $4, $5, $6)
        ON CONFLICT (slug) DO NOTHING
        RETURNING id, slug, name, description, is_public, allowed_languages, created_at
        "#,
    )
    .bind(&slug)
    .bind(name)
    .bind(&description)
    .bind(payload.is_public)
    .bind(&allowed_languages)
    .bind(user.id)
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
            allowed_languages: g.allowed_languages,
            problem_count: 0,
            created_at: g.created_at,
            owner_id: Some(user.id),
        }),
    ))
}

async fn update_group(
    State(state): State<AppState>,
    Path(group_id): Path<i32>,
    Json(payload): Json<UpdateGroupRequest>,
) -> Result<Json<GroupSummaryDto>, ApiError> {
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
    let description = payload.description.trim();
    let allowed_languages = match payload.allowed_languages.as_deref() {
        Some(raw) => Some(
            normalize_allowed_languages(raw)
                .map_err(|err| api_error(StatusCode::BAD_REQUEST, &err.to_string()))?,
        ),
        None => None,
    };

    #[derive(sqlx::FromRow)]
    struct UpdatedGroupRow {
        id: i32,
        slug: String,
        name: String,
        description: String,
        is_public: bool,
        allowed_languages: Vec<String>,
        problem_count: i64,
        created_at: chrono::DateTime<chrono::Utc>,
        owner_id: Option<i32>,
    }

    let updated = sqlx::query_as::<_, UpdatedGroupRow>(
        r#"
        UPDATE groups g
        SET name = $2,
            description = $3,
            is_public = $4,
            allowed_languages = COALESCE($5, g.allowed_languages)
        WHERE g.id = $1
        RETURNING
            g.id,
            g.slug,
            g.name,
            g.description,
            g.is_public,
            g.allowed_languages,
            (SELECT COUNT(*) FROM group_problems gp WHERE gp.group_id = g.id) AS problem_count,
            g.created_at,
            g.owner_id
        "#,
    )
    .bind(group_id)
    .bind(name)
    .bind(description)
    .bind(payload.is_public)
    .bind(&allowed_languages)
    .fetch_optional(&state.db)
    .await
    .map_err(|err| {
        error!(group_id, error = %err, "Błąd aktualizacji grupy");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się zapisać ustawień grupy")
    })?
    .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Nie znaleziono grupy"))?;

    Ok(Json(GroupSummaryDto {
        id: updated.id,
        slug: updated.slug,
        name: updated.name,
        description: updated.description,
        is_public: updated.is_public,
        allowed_languages: updated.allowed_languages,
        problem_count: updated.problem_count,
        created_at: updated.created_at,
        owner_id: updated.owner_id,
    }))
}

async fn delete_group(
    State(state): State<AppState>,
    Path(group_id): Path<i32>,
) -> Result<Json<Value>, ApiError> {
    let res = sqlx::query("DELETE FROM groups WHERE id = $1")
        .bind(group_id)
        .execute(&state.db)
        .await
        .map_err(|err| {
            error!(group_id, error = %err, "Błąd usuwania grupy");
            api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się usunąć grupy")
        })?;

    if res.rows_affected() == 0 {
        return Err(api_error(StatusCode::NOT_FOUND, "Nie znaleziono grupy"));
    }

    info!(group_id, "Usunięto grupę zajęciową");
    Ok(Json(json!({ "deleted": true, "id": group_id })))
}

async fn resolve_default_category_id(
    conn: &mut sqlx::PgConnection,
    group_id: i32,
) -> std::result::Result<i32, sqlx::Error> {
    if let Some(id) = sqlx::query_scalar::<_, i32>(
        r#"
        SELECT id
        FROM group_task_categories
        WHERE group_id = $1
        ORDER BY (lower(name) = lower('Ogólne')) DESC, id ASC
        LIMIT 1
        "#,
    )
    .bind(group_id)
    .fetch_optional(&mut *conn)
    .await?
    {
        return Ok(id);
    }

    sqlx::query_scalar::<_, i32>(
        "INSERT INTO group_task_categories (group_id, name) VALUES ($1, 'Ogólne') RETURNING id",
    )
    .bind(group_id)
    .fetch_one(&mut *conn)
    .await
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
        r#"
        INSERT INTO group_task_categories (group_id, name, display_order)
        VALUES (
            $1,
            $2,
            (SELECT COALESCE(MAX(display_order), 0) + 1 FROM group_task_categories WHERE group_id = $1)
        )
        RETURNING id, name, display_order
        "#,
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

async fn reorder_group_task_categories(
    State(state): State<AppState>,
    Path(group_id): Path<i32>,
    Json(payload): Json<ReorderGroupTaskCategoriesRequest>,
) -> Result<Json<Vec<GroupTaskCategoryDto>>, ApiError> {
    if !payload.ordered_category_ids.is_empty() {
        let mut tx = state.db.begin().await.map_err(|err| {
            error!(group_id, error = %err, "Błąd otwarcia transakcji zmiany kolejności kategorii");
            api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
        })?;

        sqlx::query(
            r#"
            UPDATE group_task_categories c
            SET display_order = ord.idx::int4
            FROM UNNEST($2::int4[]) WITH ORDINALITY AS ord(cid, idx)
            WHERE c.group_id = $1 AND c.id = ord.cid
            "#,
        )
        .bind(group_id)
        .bind(&payload.ordered_category_ids)
        .execute(&mut *tx)
        .await
        .map_err(|err| {
            error!(group_id, error = %err, "Błąd zmiany kolejności kategorii");
            api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Nie udało się zapisać kolejności kategorii",
            )
        })?;

        let offset = payload.ordered_category_ids.len() as i32;
        sqlx::query(
            r#"
            WITH rest AS (
                SELECT id, ROW_NUMBER() OVER (ORDER BY display_order ASC, id ASC)::int4 AS rn
                FROM group_task_categories
                WHERE group_id = $1 AND NOT (id = ANY($2))
            )
            UPDATE group_task_categories c
            SET display_order = $3 + rest.rn
            FROM rest
            WHERE c.id = rest.id
            "#,
        )
        .bind(group_id)
        .bind(&payload.ordered_category_ids)
        .bind(offset)
        .execute(&mut *tx)
        .await
        .map_err(|err| {
            error!(group_id, error = %err, "Błąd aktualizacji pozostałych kategorii");
            api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Nie udało się zapisać kolejności kategorii",
            )
        })?;

        tx.commit().await.map_err(|err| {
            error!(group_id, error = %err, "Błąd zatwierdzania kolejności kategorii");
            api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
        })?;
    }

    let categories = sqlx::query_as::<_, GroupTaskCategoryDto>(
        "SELECT id, name, display_order FROM group_task_categories WHERE group_id = $1 ORDER BY display_order ASC, id ASC",
    )
    .bind(group_id)
    .fetch_all(&state.db)
    .await
    .map_err(|err| {
        error!(group_id, error = %err, "Błąd odczytu kategorii po zmianie kolejności");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
    })?;

    Ok(Json(categories))
}

async fn rename_group_task_category(
    State(state): State<AppState>,
    Path((group_id, category_id)): Path<(i32, i32)>,
    Json(payload): Json<UpdateGroupTaskCategoryRequest>,
) -> Result<Json<GroupTaskCategoryDto>, ApiError> {
    let name = payload.name.trim();
    if name.is_empty() || name.chars().count() > 100 || name.contains('\0') {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Podaj nazwę kategorii (maks. 100 znaków)",
        ));
    }

    let updated = sqlx::query_as::<_, GroupTaskCategoryDto>(
        "UPDATE group_task_categories SET name = $3 WHERE group_id = $1 AND id = $2 RETURNING id, name, display_order",
    )
    .bind(group_id)
    .bind(category_id)
    .bind(name)
    .fetch_optional(&state.db)
    .await
    .map_err(|err| {
        if err
            .as_database_error()
            .is_some_and(|db_err| db_err.is_unique_violation())
        {
            return api_error(
                StatusCode::CONFLICT,
                "Kategoria o tej nazwie już istnieje w grupie",
            );
        }
        error!(group_id, category_id, error = %err, "Błąd zmiany nazwy kategorii");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się zmienić nazwy kategorii")
    })?
    .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Nie znaleziono kategorii w tej grupie"))?;

    Ok(Json(updated))
}

async fn delete_group_task_category(
    State(state): State<AppState>,
    Path((group_id, category_id)): Path<(i32, i32)>,
    Query(query): Query<DeleteGroupTaskCategoryQuery>,
) -> Result<Json<DeleteGroupTaskCategoryResponse>, ApiError> {
    let mut tx = state.db.begin().await.map_err(|err| {
        error!(error = %err, "Błąd otwarcia transakcji usuwania kategorii");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
    })?;

    let existing_name = sqlx::query_scalar::<_, String>(
        "SELECT name FROM group_task_categories WHERE group_id = $1 AND id = $2 FOR UPDATE",
    )
    .bind(group_id)
    .bind(category_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|err| {
        error!(group_id, category_id, error = %err, "Błąd odczytu kategorii do usunięcia");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
    })?
    .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Nie znaleziono kategorii w tej grupie"))?;

    let moved_to_category_id: Option<i32>;
    let affected_tasks: u64;

    if query.remove_tasks {
        let detached = sqlx::query(
            "DELETE FROM group_problems WHERE group_id = $1 AND category_id = $2",
        )
        .bind(group_id)
        .bind(category_id)
        .execute(&mut *tx)
        .await
        .map_err(|err| {
            error!(group_id, category_id, error = %err, "Błąd odpinania zadań usuwanej kategorii");
            api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się odpiąć zadań kategorii")
        })?;
        affected_tasks = detached.rows_affected();
        moved_to_category_id = None;

        sqlx::query("DELETE FROM group_task_categories WHERE group_id = $1 AND id = $2")
            .bind(group_id)
            .bind(category_id)
            .execute(&mut *tx)
            .await
            .map_err(|err| {
                error!(group_id, category_id, error = %err, "Błąd usuwania kategorii");
                api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się usunąć kategorii")
            })?;

        let _ = resolve_default_category_id(&mut tx, group_id)
            .await
            .map_err(|err| {
                error!(group_id, error = %err, "Błąd odtwarzania domyślnej kategorii");
                api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
            })?;
    } else {
        let dest_id = if let Some(target_id) = query.target_category_id {
            if target_id == category_id {
                return Err(api_error(
                    StatusCode::BAD_REQUEST,
                    "Kategoria docelowa musi być inna niż usuwana",
                ));
            }
            let exists = sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM group_task_categories WHERE group_id = $1 AND id = $2)",
            )
            .bind(group_id)
            .bind(target_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(|err| {
                error!(error = %err, "Błąd sprawdzania kategorii docelowej");
                api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
            })?;

            if !exists {
                return Err(api_error(
                    StatusCode::BAD_REQUEST,
                    "Wybrana kategoria docelowa nie należy do tej grupy",
                ));
            }
            target_id
        } else {
            let fallback = sqlx::query_scalar::<_, i32>(
                r#"
                SELECT id
                FROM group_task_categories
                WHERE group_id = $1 AND id <> $2
                ORDER BY (lower(name) = lower('Ogólne')) DESC, id ASC
                LIMIT 1
                "#,
            )
            .bind(group_id)
            .bind(category_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|err| {
                error!(error = %err, "Błąd wyszukiwania kategorii zastępczej");
                api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
            })?;

            match fallback {
                Some(id) => id,
                None => {
                    if existing_name.to_lowercase() == "ogólne" {
                        return Err(api_error(
                            StatusCode::BAD_REQUEST,
                            "Nie można usunąć jedynej domyślnej kategorii „Ogólne”",
                        ));
                    }
                    sqlx::query_scalar::<_, i32>(
                        "INSERT INTO group_task_categories (group_id, name) VALUES ($1, 'Ogólne') RETURNING id",
                    )
                    .bind(group_id)
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(|err| {
                        error!(error = %err, "Błąd tworzenia kategorii domyślnej Ogólne");
                        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
                    })?
                }
            }
        };

        let moved = sqlx::query(
            "UPDATE group_problems SET category_id = $3 WHERE group_id = $1 AND category_id = $2",
        )
        .bind(group_id)
        .bind(category_id)
        .bind(dest_id)
        .execute(&mut *tx)
        .await
        .map_err(|err| {
            error!(group_id, category_id, dest_id, error = %err, "Błąd przenoszenia zadań z usuwanej kategorii");
            api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się przenieść zadań")
        })?;
        affected_tasks = moved.rows_affected();
        moved_to_category_id = Some(dest_id);

        sqlx::query("DELETE FROM group_task_categories WHERE group_id = $1 AND id = $2")
            .bind(group_id)
            .bind(category_id)
            .execute(&mut *tx)
            .await
            .map_err(|err| {
                error!(group_id, category_id, error = %err, "Błąd usuwania kategorii");
                api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się usunąć kategorii")
            })?;
    }

    let categories = sqlx::query_as::<_, GroupTaskCategoryDto>(
        "SELECT id, name, display_order FROM group_task_categories WHERE group_id = $1 ORDER BY display_order ASC, id ASC",
    )
    .bind(group_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(|err| {
        error!(group_id, error = %err, "Błąd odczytu kategorii po usunięciu");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
    })?;

    tx.commit().await.map_err(|err| {
        error!(error = %err, "Błąd zatwierdzania usunięcia kategorii");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
    })?;

    Ok(Json(DeleteGroupTaskCategoryResponse {
        categories,
        moved_to_category_id,
        affected_tasks,
    }))
}

async fn detach_problem_from_group(
    State(state): State<AppState>,
    Path((group_id, problem_id)): Path<(i32, i32)>,
) -> Result<Json<Value>, ApiError> {
    let res = sqlx::query("DELETE FROM group_problems WHERE group_id = $1 AND problem_id = $2")
        .bind(group_id)
        .bind(problem_id)
        .execute(&state.db)
        .await
        .map_err(|err| {
            error!(group_id, problem_id, error = %err, "Błąd odpinania zadania z grupy");
            api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się usunąć zadania z grupy")
        })?;

    if res.rows_affected() == 0 {
        return Err(api_error(
            StatusCode::NOT_FOUND,
            "Nie znaleziono zadania w tej grupie",
        ));
    }

    Ok(Json(json!({ "detached": true, "problem_id": problem_id })))
}

async fn remove_problem_dir_safe(problems_dir: &std::path::Path, problem_id: i32) {
    if problem_id <= 0 {
        return;
    }
    let dir = problems_dir.join(problem_id.to_string());
    if let Err(err) = fs::remove_dir_all(&dir).await {
        if err.kind() != std::io::ErrorKind::NotFound {
            warn!(
                problem_id,
                path = %dir.display(),
                error = %err,
                "Nie udało się usunąć katalogu plików zadania z dysku"
            );
        }
    }
}

async fn bulk_update_group_tasks(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(group_id): Path<i32>,
    Json(payload): Json<BulkGroupTasksRequest>,
) -> Result<Json<Value>, ApiError> {
    match payload {
        BulkGroupTasksRequest::MoveCategory {
            problem_ids,
            category_id,
        } => {
            if problem_ids.is_empty() {
                return Ok(Json(json!({ "updated_count": 0 })));
            }
            let res = sqlx::query(
                "UPDATE group_problems SET category_id = $3
                 WHERE group_id = $1 AND problem_id = ANY($2)",
            )
            .bind(group_id)
            .bind(&problem_ids)
            .bind(category_id)
            .execute(&state.db)
            .await
            .map_err(|err| {
                if err
                    .as_database_error()
                    .is_some_and(|db_err| db_err.is_foreign_key_violation())
                {
                    return api_error(StatusCode::BAD_REQUEST, "Wybierz kategorię z tej grupy");
                }
                error!(group_id, error = %err, "Błąd zbiorczej zmiany kategorii zadań");
                api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się przenieść zadań")
            })?;
            Ok(Json(json!({ "updated_count": res.rows_affected() })))
        }
        BulkGroupTasksRequest::SetDueDate {
            problem_ids,
            due_date,
        } => {
            if due_date.is_some_and(|date| !(1..=9999).contains(&date.year())) {
                return Err(api_error(
                    StatusCode::BAD_REQUEST,
                    "Podaj poprawny termin zadania",
                ));
            }
            if problem_ids.is_empty() {
                return Ok(Json(json!({ "updated_count": 0 })));
            }
            let res = sqlx::query(
                "UPDATE group_problems SET due_date = $3
                 WHERE group_id = $1 AND problem_id = ANY($2)",
            )
            .bind(group_id)
            .bind(&problem_ids)
            .bind(due_date)
            .execute(&state.db)
            .await
            .map_err(|err| {
                error!(group_id, error = %err, "Błąd zbiorczego ustawiania terminu zadań");
                api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się zapisać terminów")
            })?;
            Ok(Json(json!({ "updated_count": res.rows_affected() })))
        }
        BulkGroupTasksRequest::Detach { problem_ids } => {
            if problem_ids.is_empty() {
                return Ok(Json(json!({ "detached_count": 0 })));
            }
            let res = sqlx::query(
                "DELETE FROM group_problems WHERE group_id = $1 AND problem_id = ANY($2)",
            )
            .bind(group_id)
            .bind(&problem_ids)
            .execute(&state.db)
            .await
            .map_err(|err| {
                error!(group_id, error = %err, "Błąd zbiorczego odpinania zadań");
                api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się odpiąć zadań")
            })?;
            Ok(Json(json!({ "detached_count": res.rows_affected() })))
        }
        BulkGroupTasksRequest::DeletePermanent { problem_ids } => {
            let valid_ids: Vec<i32> = problem_ids.into_iter().filter(|&id| id > 0).collect();
            if valid_ids.is_empty() {
                return Ok(Json(json!({ "deleted_ids": Vec::<i32>::new() })));
            }
            let deleted_ids = sqlx::query_scalar::<_, i32>(
                // Ćwiczeniowiec trwale usuwa tylko własne zadania; cudze są pomijane.
                "DELETE FROM problems WHERE id = ANY($1) AND ($2 OR owner_id = $3) RETURNING id",
            )
            .bind(&valid_ids)
            .bind(user.is_admin)
            .bind(user.id)
            .fetch_all(&state.db)
            .await
            .map_err(|err| {
                error!(group_id, error = %err, "Błąd trwałego usuwania zadań");
                api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się trwale usunąć zadań")
            })?;

            for pid in &deleted_ids {
                remove_problem_dir_safe(&state.problems_dir, *pid).await;
            }

            info!(group_id, ?deleted_ids, "Trwale usunięto wybrane zadania");
            Ok(Json(json!({ "deleted_ids": deleted_ids })))
        }
        BulkGroupTasksRequest::Reorder {
            ordered_problem_ids,
        } => {
            if ordered_problem_ids.is_empty() {
                return Ok(Json(json!({ "updated_count": 0 })));
            }
            let res = sqlx::query(
                r#"
                UPDATE group_problems gp
                SET display_order = ord.idx::int4
                FROM UNNEST($2::int4[]) WITH ORDINALITY AS ord(pid, idx)
                WHERE gp.group_id = $1 AND gp.problem_id = ord.pid
                "#,
            )
            .bind(group_id)
            .bind(&ordered_problem_ids)
            .execute(&state.db)
            .await
            .map_err(|err| {
                error!(group_id, error = %err, "Błąd zmiany kolejności zadań");
                api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się zapisać kolejności")
            })?;
            Ok(Json(json!({ "updated_count": res.rows_affected() })))
        }
    }
}

async fn update_problem(
    State(state): State<AppState>,
    Path(problem_id): Path<i32>,
    Json(payload): Json<UpdateProblemRequest>,
) -> Result<Json<ProblemSummaryDto>, ApiError> {
    let title = payload.title.trim();
    let statement = payload.statement_md.trim();
    if title.is_empty() || title.len() > 255 {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Podaj tytuł zadania (maks. 255 znaków)",
        ));
    }
    if statement.is_empty() {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Treść zadania nie może być pusta",
        ));
    }
    if title.contains('\0')
        || statement.contains('\0')
        || payload
            .starter_code
            .as_deref()
            .is_some_and(|s| s.contains('\0'))
    {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Pola tekstowe nie mogą zawierać bajtów zerowych (NUL)",
        ));
    }
    if !(100..=30_000).contains(&payload.time_limit_ms) {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Limit czasu musi mieścić się w przedziale 100..30000 ms",
        ));
    }
    if !(4..=2048).contains(&payload.memory_limit_mb) {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Limit pamięci musi mieścić się w przedziale 4..2048 MiB",
        ));
    }
    let memory_limit_kb = payload.memory_limit_mb.saturating_mul(1024);
    if !payload
        .max_submissions_per_user
        .map_or(true, |n| (1..=1000).contains(&n))
    {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Limit zgłoszeń musi mieścić się w przedziale 1..1000 (puste = bez limitu)",
        ));
    }
    let allowed_languages_override = match payload.allowed_languages.as_deref() {
        Some([]) | None => None,
        Some(raw) => Some(
            normalize_allowed_languages(raw)
                .map_err(|err| api_error(StatusCode::BAD_REQUEST, &err.to_string()))?,
        ),
    };

    if let Some(groups) = &payload.groups {
        let total: i64 = groups.iter().map(|g| i64::from(g.points)).sum();
        if groups.iter().any(|g| !(0..=MAX_PROBLEM_SCORE).contains(&g.points))
            || total > i64::from(MAX_PROBLEM_SCORE)
        {
            return Err(api_error(
                StatusCode::BAD_REQUEST,
                &format!("Punkty grup muszą być nieujemne, a ich suma nie większa niż {MAX_PROBLEM_SCORE}"),
            ));
        }
        if groups.iter().any(|g| g.name.chars().count() > 100 || g.name.contains('\0')) {
            return Err(api_error(
                StatusCode::BAD_REQUEST,
                "Nazwa grupy może mieć maks. 100 znaków",
            ));
        }
    }

    let db_error = |err: sqlx::Error| {
        error!(problem_id, error = %err, "Błąd aktualizacji zadania");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się zapisać zmian w zadaniu")
    };
    let mut tx = state.db.begin().await.map_err(db_error)?;

    // Wyniki zależą tylko od zapisanych werdyktów i punktów grup — nazwa, treść czy limity ich nie zmieniają.
    let old_points: HashMap<i64, i32> =
        sqlx::query_as::<_, (i64, i32)>("SELECT id, points FROM test_groups WHERE problem_id = $1")
            .bind(problem_id)
            .fetch_all(&mut *tx)
            .await
            .map_err(db_error)?
            .into_iter()
            .collect();
    let points_changed = payload
        .groups
        .iter()
        .flatten()
        .any(|g| old_points.get(&g.id) != Some(&g.points));

    for group in payload.groups.iter().flatten() {
        let updated = sqlx::query(
            "UPDATE test_groups SET name = $3, points = $4 WHERE id = $1 AND problem_id = $2",
        )
        .bind(group.id)
        .bind(problem_id)
        .bind(group.name.trim())
        .bind(group.points)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
        if updated.rows_affected() == 0 {
            return Err(api_error(
                StatusCode::BAD_REQUEST,
                "Grupa testów nie należy do tego zadania",
            ));
        }
    }

    #[derive(sqlx::FromRow)]
    struct UpdatedProblemRow {
        id: i32,
        slug: String,
        title: String,
        eval_mode: String,
        has_custom_checker: bool,
        time_limit_ms: i32,
        memory_limit_kb: i32,
        test_count: i64,
        max_points: i32,
    }

    let row = sqlx::query_as::<_, UpdatedProblemRow>(
        r#"
        UPDATE problems p
        SET title = $2,
            statement = $3,
            starter_code = COALESCE($4, p.starter_code),
            time_limit_ms = $5,
            memory_limit_kb = $6,
            max_submissions_per_user = $7,
            allowed_languages = CASE WHEN p.eval_mode = 'c_unit' THEN NULL ELSE $8 END,
            is_shared = COALESCE($9, p.is_shared)
        WHERE p.id = $1
        RETURNING
            p.id,
            p.slug,
            p.title,
            p.eval_mode,
            (p.checker_path IS NOT NULL) AS has_custom_checker,
            p.time_limit_ms,
            p.memory_limit_kb,
            (SELECT COUNT(*) FROM test_cases tc WHERE tc.problem_id = p.id) AS test_count,
            (SELECT COALESCE(SUM(tg.points), 0)::int4 FROM test_groups tg WHERE tg.problem_id = p.id) AS max_points
        "#,
    )
    .bind(problem_id)
    .bind(title)
    .bind(statement)
    .bind(payload.starter_code.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(payload.time_limit_ms)
    .bind(memory_limit_kb)
    .bind(payload.max_submissions_per_user)
    .bind(&allowed_languages_override)
    .bind(payload.is_shared)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db_error)?
    .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Nie znaleziono zadania"))?;

    // Tylko nowa punktacja grup zmienia wyniki — przeliczamy je z zapisanych werdyktów, bez ponownego uruchamiania.
    let rescored = if points_changed {
        crate::scoring::rescore_problem(&mut tx, problem_id)
            .await
            .map_err(|err| {
                error!(problem_id, error = %err, "Błąd przeliczania wyników zadania");
                api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się przeliczyć wyników zgłoszeń")
            })?
    } else {
        0
    };
    tx.commit().await.map_err(db_error)?;
    info!(problem_id, rescored, "Zapisano zadanie");

    Ok(Json(ProblemSummaryDto {
        id: row.id,
        slug: row.slug,
        title: row.title,
        eval_mode: row.eval_mode,
        has_custom_checker: row.has_custom_checker,
        time_limit_ms: row.time_limit_ms,
        memory_limit_kb: row.memory_limit_kb,
        test_count: row.test_count,
        max_points: row.max_points,
    }))
}

async fn delete_problem_permanently(
    State(state): State<AppState>,
    Path(problem_id): Path<i32>,
) -> Result<Json<Value>, ApiError> {
    let deleted = sqlx::query_scalar::<_, i32>("DELETE FROM problems WHERE id = $1 RETURNING id")
        .bind(problem_id)
        .fetch_optional(&state.db)
        .await
        .map_err(|err| {
            error!(problem_id, error = %err, "Błąd trwałego usuwania zadania");
            api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się usunąć zadania")
        })?;

    if deleted.is_none() {
        return Err(api_error(StatusCode::NOT_FOUND, "Nie znaleziono zadania"));
    }

    remove_problem_dir_safe(&state.problems_dir, problem_id).await;
    info!(problem_id, "Trwale usunięto zadanie wraz z plikami testów");

    Ok(Json(json!({ "deleted": true, "id": problem_id })))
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
    user: CurrentUser,
    Path(group_id): Path<i32>,
    Json(payload): Json<AttachProblemRequest>,
) -> Result<(StatusCode, Json<GroupProblemDto>), ApiError> {
    if payload
        .due_date
        .is_some_and(|date| !(1..=9999).contains(&date.year()))
    {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Podaj poprawny termin zadania",
        ));
    }

    let mut tx = state.db.begin().await.map_err(|err| {
        error!(error = %err, "Błąd otwarcia transakcji podpinania zadania");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
    })?;

    let group_exists = sqlx::query_scalar!(
        r#"SELECT EXISTS(SELECT 1 FROM groups WHERE id = $1) AS "exists!""#,
        group_id
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(|err| {
        error!(error = %err, "Błąd weryfikacji istnienia grupy");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
    })?;

    if !group_exists {
        return Err(api_error(StatusCode::NOT_FOUND, "Grupa nie istnieje"));
    }

    // Ćwiczeniowiec podpina tylko własne zadania albo te z publicznej bazy.
    let may_attach = sqlx::query_scalar::<_, bool>(
        "SELECT $3 OR is_shared OR COALESCE(owner_id = $2, FALSE) FROM problems WHERE id = $1",
    )
    .bind(payload.problem_id)
    .bind(user.id)
    .bind(user.is_admin)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|err| {
        error!(error = %err, "Błąd weryfikacji istnienia zadania");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
    })?;

    match may_attach {
        None => return Err(api_error(StatusCode::NOT_FOUND, "Zadanie nie istnieje")),
        Some(false) => {
            return Err(api_error(
                StatusCode::FORBIDDEN,
                "To zadanie nie jest Twoje ani nie należy do publicznej bazy",
            ))
        }
        Some(true) => {}
    }

    let category_id = match payload.category_id {
        Some(cid) => cid,
        None => resolve_default_category_id(&mut tx, group_id)
            .await
            .map_err(|err| {
                error!(error = %err, "Błąd wyznaczania kategorii domyślnej");
                api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
            })?,
    };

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
            .fetch_one(&mut *tx)
            .await
            .map_err(|err| {
                error!(error = %err, "Błąd wyliczania display_order");
                api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
            })?
        }
    };

    sqlx::query(
        r#"
        INSERT INTO group_problems (group_id, problem_id, display_order, category_id, due_date)
        VALUES ($1, $2, $3, $4, $5)
        ON CONFLICT (group_id, problem_id) DO UPDATE
        SET display_order = EXCLUDED.display_order,
            category_id = EXCLUDED.category_id,
            due_date = EXCLUDED.due_date
        "#,
    )
    .bind(group_id)
    .bind(payload.problem_id)
    .bind(order)
    .bind(category_id)
    .bind(payload.due_date)
    .execute(&mut *tx)
    .await
    .map_err(|err| {
        if err
            .as_database_error()
            .is_some_and(|db_err| db_err.is_foreign_key_violation())
        {
            return api_error(StatusCode::BAD_REQUEST, "Wybierz kategorię z tej grupy");
        }
        error!(error = %err, "Błąd podpinania zadania do grupy");
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Nie udało się przypisać zadania do grupy",
        )
    })?;

    let attached = sqlx::query_as::<_, GroupProblemDto>(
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
            ($3 OR COALESCE(p.owner_id = $4, FALSE)) AS can_edit,
            0::int8 AS user_submission_count,
            FALSE AS user_solved,
            NULL::text AS user_last_status,
            NULL::int4 AS user_best_score,
            NULL::int8 AS user_best_submission_id
        FROM group_problems gp
        JOIN problems p ON p.id = gp.problem_id
        LEFT JOIN test_cases tc ON tc.problem_id = p.id
        WHERE gp.group_id = $1 AND gp.problem_id = $2
        GROUP BY p.id, gp.display_order, gp.category_id, gp.due_date
        "#,
    )
    .bind(group_id)
    .bind(payload.problem_id)
    .bind(user.is_admin)
    .bind(user.id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|err| {
        error!(error = %err, "Błąd odczytu podpiętego zadania");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
    })?;

    tx.commit().await.map_err(|err| {
        error!(error = %err, "Błąd zatwierdzania podpięcia zadania");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
    })?;

    Ok((StatusCode::OK, Json(attached)))
}

async fn load_bank_problem(
    conn: &mut sqlx::PgConnection,
    problem_id: i32,
    user: &CurrentUser,
) -> Result<BankProblemDto, ApiError> {
    sqlx::query_as::<_, BankProblemDto>(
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
            p.owner_id,
            u.username AS owner_username,
            p.is_shared,
            ($2 OR COALESCE(p.owner_id = $3, FALSE)) AS can_edit,
            (SELECT COUNT(*) FROM group_problems gp WHERE gp.problem_id = p.id) AS group_count,
            p.created_at
        FROM problems p
        LEFT JOIN users u ON u.id = p.owner_id
        LEFT JOIN test_cases tc ON tc.problem_id = p.id
        WHERE p.id = $1
        GROUP BY p.id, u.username
        "#,
    )
    .bind(problem_id)
    .bind(user.is_admin)
    .bind(user.id)
    .fetch_optional(&mut *conn)
    .await
    .map_err(|err| {
        error!(problem_id, error = %err, "Błąd odczytu zadania z bazy zadań");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
    })?
    .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Nie znaleziono zadania"))
}

async fn list_bank_problems(
    State(state): State<AppState>,
    user: CurrentUser,
) -> Result<Json<Vec<BankProblemDto>>, ApiError> {
    let items = sqlx::query_as::<_, BankProblemDto>(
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
            p.owner_id,
            u.username AS owner_username,
            p.is_shared,
            ($1 OR COALESCE(p.owner_id = $2, FALSE)) AS can_edit,
            (SELECT COUNT(*) FROM group_problems gp WHERE gp.problem_id = p.id) AS group_count,
            p.created_at
        FROM problems p
        LEFT JOIN users u ON u.id = p.owner_id
        LEFT JOIN test_cases tc ON tc.problem_id = p.id
        WHERE $1 OR p.owner_id = $2 OR p.is_shared
        GROUP BY p.id, u.username
        ORDER BY p.id DESC
        "#,
    )
    .bind(user.is_admin)
    .bind(user.id)
    .fetch_all(&state.db)
    .await
    .map_err(|err| {
        error!(error = %err, "Błąd pobierania bazy zadań");
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Nie udało się pobrać bazy zadań",
        )
    })?;

    Ok(Json(items))
}

struct ParsedProblemMultipart {
    title: String,
    explicit_slug: Option<String>,
    statement: String,
    eval_mode: String,
    starter_code: Option<String>,
    time_limit_ms: i32,
    memory_limit_kb: i32,
    max_score: i32,
    max_submissions_per_user: Option<i32>,
    is_shared: bool,
    category_id: Option<i32>,
    due_date: Option<NaiveDate>,
    allowed_languages: Option<Vec<String>>,
    display_order: Option<i32>,
    zip_bytes: Option<Vec<u8>>,
}

async fn parse_problem_multipart(
    mut multipart: Multipart,
) -> std::result::Result<ParsedProblemMultipart, ApiError> {
    let mut title: Option<String> = None;
    let mut slug: Option<String> = None;
    let mut statement_md: Option<String> = None;
    let mut eval_mode = "cpp_io".to_string();
    let mut starter_code: Option<String> = None;
    let mut time_limit_ms: i32 = 1000;
    let mut memory_limit_kb: i32 = 262_144;
    let mut max_score: i32 = DEFAULT_MAX_SCORE;
    let mut max_submissions_per_user: Option<i32> = None;
    let mut is_shared = false;
    let mut category_id: Option<i32> = None;
    let mut due_date: Option<NaiveDate> = None;
    let mut allowed_languages: Option<Vec<String>> = None;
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
            "max_score" => {
                if !text.trim().is_empty() {
                    max_score = text.trim().parse::<i32>().map_err(|_| {
                        api_error(
                            StatusCode::BAD_REQUEST,
                            "Pole `max_score` musi być liczbą całkowitą",
                        )
                    })?;
                }
            }
            "max_submissions_per_user" => {
                if !text.trim().is_empty() {
                    let n = text.trim().parse::<i32>().map_err(|_| {
                        api_error(
                            StatusCode::BAD_REQUEST,
                            "Limit zgłoszeń musi mieścić się w przedziale 1..1000",
                        )
                    })?;
                    if !(1..=1000).contains(&n) {
                        return Err(api_error(
                            StatusCode::BAD_REQUEST,
                            "Limit zgłoszeń musi mieścić się w przedziale 1..1000",
                        ));
                    }
                    max_submissions_per_user = Some(n);
                }
            }
            "is_shared" => {
                is_shared = matches!(text.trim(), "true" | "1" | "on");
            }
            "category_id" => {
                if !text.trim().is_empty() {
                    category_id = Some(text.trim().parse::<i32>().map_err(|_| {
                        api_error(StatusCode::BAD_REQUEST, "Wybierz poprawną kategorię zadania")
                    })?);
                }
            }
            "due_date" => {
                if !text.trim().is_empty() {
                    let parsed =
                        NaiveDate::parse_from_str(text.trim(), "%Y-%m-%d").map_err(|_| {
                            api_error(StatusCode::BAD_REQUEST, "Podaj poprawny termin zadania")
                        })?;
                    if !(1..=9999).contains(&parsed.year()) {
                        return Err(api_error(
                            StatusCode::BAD_REQUEST,
                            "Podaj poprawny termin zadania",
                        ));
                    }
                    due_date = Some(parsed);
                }
            }
            "allowed_languages" => {
                let raw = text.trim();
                if !raw.is_empty() {
                    let items: Vec<String> = if raw.starts_with('[') {
                        serde_json::from_str::<Vec<String>>(raw).map_err(|_| {
                            api_error(
                                StatusCode::BAD_REQUEST,
                                "Nieprawidłowy format pola `allowed_languages`",
                            )
                        })?
                    } else {
                        raw.split(',')
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect()
                    };
                    if !items.is_empty() {
                        allowed_languages = Some(
                            normalize_allowed_languages(&items)
                                .map_err(|err| api_error(StatusCode::BAD_REQUEST, &err.to_string()))?,
                        );
                    }
                }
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
        .filter(|t| !t.is_empty() && t.len() <= 255)
        .ok_or_else(|| {
            api_error(
                StatusCode::BAD_REQUEST,
                "Pole `title` jest wymagane (maks. 255 znaków)",
            )
        })?;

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

    if !(1..=MAX_PROBLEM_SCORE).contains(&max_score) {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            &format!("Maksymalna liczba punktów musi mieścić się w przedziale 1..{MAX_PROBLEM_SCORE}"),
        ));
    }

    let explicit_slug = match slug.map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()) {
        Some(s) => {
            if !is_valid_slug(&s) {
                return Err(api_error(
                    StatusCode::BAD_REQUEST,
                    "Pole `slug` może zawierać wyłącznie małe litery a-z, cyfry 0-9 i pojedyncze myślniki",
                ));
            }
            Some(s)
        }
        None => None,
    };

    Ok(ParsedProblemMultipart {
        title,
        explicit_slug,
        statement,
        eval_mode,
        starter_code,
        time_limit_ms,
        memory_limit_kb,
        max_score,
        max_submissions_per_user,
        is_shared,
        category_id,
        due_date,
        allowed_languages,
        display_order,
        zip_bytes,
    })
}

#[allow(clippy::too_many_arguments)]
async fn insert_problem_row(
    tx: &mut sqlx::PgConnection,
    explicit_slug: Option<&str>,
    title: &str,
    statement: &str,
    time_limit_ms: i32,
    memory_limit_kb: i32,
    eval_mode: &str,
    starter: &str,
    stored_languages: &Option<Vec<String>>,
    max_submissions_per_user: Option<i32>,
    owner_id: i32,
    is_shared: bool,
) -> std::result::Result<(i32, String), ApiError> {
    let base_slug = explicit_slug
        .map(str::to_string)
        .unwrap_or_else(|| slugify_ascii(title));
    let max_attempts = if explicit_slug.is_some() { 1 } else { 1000 };

    for attempt in 1..=max_attempts {
        let candidate = if attempt == 1 {
            base_slug.clone()
        } else {
            format!("{base_slug}-{attempt}")
        };

        let inserted = sqlx::query_scalar::<_, i32>(
            r#"
            INSERT INTO problems (
                slug, title, statement, time_limit_ms, memory_limit_kb, eval_mode,
                starter_code, allowed_languages, max_submissions_per_user, owner_id, is_shared
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            ON CONFLICT (slug) DO NOTHING
            RETURNING id
            "#,
        )
        .bind(&candidate)
        .bind(title)
        .bind(statement)
        .bind(time_limit_ms)
        .bind(memory_limit_kb)
        .bind(eval_mode)
        .bind(starter)
        .bind(stored_languages)
        .bind(max_submissions_per_user)
        .bind(owner_id)
        .bind(is_shared)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|err| {
            error!(error = %err, "Błąd wstawiania nowego zadania do tabeli `problems`");
            api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Nie udało się zapisać zadania w bazie danych",
            )
        })?;

        if let Some(id) = inserted {
            return Ok((id, candidate));
        }
    }

    Err(api_error(
        StatusCode::CONFLICT,
        "Zadanie o podanym slugu już istnieje",
    ))
}

struct StoredNewProblem {
    problem_id: i32,
    slug: String,
    problem_dir: std::path::PathBuf,
    has_custom_checker: bool,
    test_count: i64,
    max_points: i32,
    stored_languages: Option<Vec<String>>,
}

async fn store_parsed_problem_in_tx(
    state: &AppState,
    tx: &mut sqlx::PgConnection,
    owner_id: i32,
    parsed: &ParsedProblemMultipart,
) -> std::result::Result<StoredNewProblem, ApiError> {
    // Bez paczki: zadanie powstaje bez testów, które prowadzący doda ręcznie w oknie „Testy i grupy”.
    let unpacked = match parsed.zip_bytes.clone() {
        Some(raw_zip) => tokio::task::spawn_blocking(move || unpack_problem_zip(&raw_zip))
            .await
            .map_err(|_| {
                api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Przerwano zadanie rozpakowywania archiwum .zip",
                )
            })?
            .map_err(|err| api_error(StatusCode::BAD_REQUEST, &err.to_string()))?,
        None => UnpackedProblemPackage {
            tests: Vec::new(),
            checker_cpp: None,
            harness_c: None,
        },
    };

    if parsed.eval_mode == "c_unit" && unpacked.harness_c.is_none() {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Zadanie w trybie `c_unit` wymaga dołączenia pliku `harness.c` wewnątrz paczki `.zip`",
        ));
    }

    let starter = parsed
        .starter_code
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            if parsed.eval_mode == "c_unit" {
                DEFAULT_C_STARTER.to_string()
            } else {
                DEFAULT_CPP_STARTER.to_string()
            }
        });

    let stored_languages = if parsed.eval_mode == "c_unit" {
        None
    } else {
        parsed.allowed_languages.clone()
    };

    let (problem_id, saved_slug) = insert_problem_row(
        tx,
        parsed.explicit_slug.as_deref(),
        &parsed.title,
        &parsed.statement,
        parsed.time_limit_ms,
        parsed.memory_limit_kb,
        &parsed.eval_mode,
        &starter,
        &stored_languages,
        parsed.max_submissions_per_user,
        owner_id,
        parsed.is_shared,
    )
    .await?;

    fs::create_dir_all(&state.problems_dir).await.map_err(|err| {
        error!(error = %err, "Błąd tworzenia katalogu zadań");
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Nie można zapisać plików zadania",
        )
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

        let mut group_numbers: Vec<i32> = unpacked.tests.iter().map(|t| t.group).collect();
        if group_numbers.is_empty() {
            // Zadanie bez testów: jedna grupa na wszystkie punkty, testy dojdą ręcznie.
            group_numbers.push(1);
        }
        let group_points = split_points(parsed.max_score, &group_numbers);
        let has_examples_group = group_numbers.contains(&0);
        let mut group_ids = HashMap::new();
        for (&number, &points) in &group_points {
            let name = if number == 0 { "Przykłady" } else { "" };
            let id: i64 = sqlx::query_scalar(
                "INSERT INTO test_groups (problem_id, number, name, points) VALUES ($1, $2, $3, $4) RETURNING id",
            )
            .bind(problem_id)
            .bind(number)
            .bind(name)
            .bind(points)
            .fetch_one(&mut *tx)
            .await?;
            group_ids.insert(number, id);
        }
        let total_pts: i32 = group_points.values().sum();

        for (idx, tc) in unpacked.tests.iter().enumerate() {
            let ordinal = (idx as i32) + 1;

            let in_rel = format!("{problem_id}/{ordinal}.in");
            let out_rel = format!("{problem_id}/{ordinal}.out");

            fs::write(problem_dir.join(format!("{ordinal}.in")), &tc.input_bytes).await?;
            fs::write(problem_dir.join(format!("{ordinal}.out")), &tc.output_bytes).await?;

            // Bez grupy 0 (np. paczka 1.in, 2.in…) przykładem jest pierwszy test, jak dotychczas.
            let is_sample =
                tc.group == 0 || tc.is_sample_hint || (!has_examples_group && ordinal == 1);
            // Bez numeru w nazwie — numer testu zmienia się przy ręcznym dodawaniu/usuwaniu testów.
            let test_name = tc.stem.clone();

            sqlx::query(
                r#"
                INSERT INTO test_cases (problem_id, ordinal, name, input_path, expected_output_path, is_sample, group_id)
                VALUES ($1, $2, $3, $4, $5, $6, $7)
                "#,
            )
            .bind(problem_id)
            .bind(ordinal)
            .bind(test_name)
            .bind(in_rel)
            .bind(out_rel)
            .bind(is_sample)
            .bind(group_ids[&tc.group])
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
        if let Err(err) = sqlx::query(
            r#"
            UPDATE problems
            SET checker_path = $2,
                harness_path = $3
            WHERE id = $1
            "#,
        )
        .bind(problem_id)
        .bind(&checker_rel)
        .bind(&harness_rel)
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

    Ok(StoredNewProblem {
        problem_id,
        slug: saved_slug,
        problem_dir,
        has_custom_checker: checker_rel.is_some(),
        test_count: unpacked.tests.len() as i64,
        max_points,
        stored_languages,
    })
}

async fn create_bank_problem(
    State(state): State<AppState>,
    user: CurrentUser,
    multipart: Multipart,
) -> Result<(StatusCode, Json<BankProblemDto>), ApiError> {
    let parsed = parse_problem_multipart(multipart).await?;
    let mut tx = state.db.begin().await.map_err(|err| {
        error!(error = %err, "Błąd otwarcia transakcji przy dodawaniu zadania do bazy");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
    })?;

    let stored = store_parsed_problem_in_tx(&state, &mut tx, user.id, &parsed).await?;
    let dto = match load_bank_problem(&mut tx, stored.problem_id, &user).await {
        Ok(dto) => dto,
        Err(err) => {
            let _ = fs::remove_dir_all(&stored.problem_dir).await;
            return Err(err);
        }
    };

    if let Err(err) = tx.commit().await {
        error!(error = %err, "Błąd zatwierdzania transakcji dodawania zadania do bazy");
        let _ = fs::remove_dir_all(&stored.problem_dir).await;
        return Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Nie udało się zatwierdzić zapisu zadania",
        ));
    }

    info!(
        problem_id = stored.problem_id,
        slug = %stored.slug,
        is_shared = parsed.is_shared,
        test_count = stored.test_count,
        "Dodano nowe zadanie bezpośrednio do bazy zadań"
    );

    Ok((StatusCode::CREATED, Json(dto)))
}

async fn set_problem_visibility(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(problem_id): Path<i32>,
    Json(payload): Json<SetProblemVisibilityRequest>,
) -> Result<Json<BankProblemDto>, ApiError> {
    let mut tx = state.db.begin().await.map_err(|err| {
        error!(problem_id, error = %err, "Błąd otwarcia transakcji zmiany widoczności zadania");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
    })?;

    let updated = sqlx::query("UPDATE problems SET is_shared = $2 WHERE id = $1")
        .bind(problem_id)
        .bind(payload.is_shared)
        .execute(&mut *tx)
        .await
        .map_err(|err| {
            error!(problem_id, error = %err, "Błąd zmiany widoczności zadania w bazie");
            api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Nie udało się zmienić widoczności zadania",
            )
        })?;

    if updated.rows_affected() == 0 {
        return Err(api_error(StatusCode::NOT_FOUND, "Nie znaleziono zadania"));
    }

    let dto = load_bank_problem(&mut tx, problem_id, &user).await?;
    tx.commit().await.map_err(|err| {
        error!(problem_id, error = %err, "Błąd zatwierdzania zmiany widoczności zadania");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
    })?;

    info!(problem_id, is_shared = payload.is_shared, "Zmieniono widoczność zadania w bazie");
    Ok(Json(dto))
}

async fn copy_problem_to_bank(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(problem_id): Path<i32>,
) -> Result<(StatusCode, Json<BankProblemDto>), ApiError> {
    #[derive(sqlx::FromRow)]
    struct SourceProblemRow {
        title: String,
        statement: String,
        time_limit_ms: i32,
        memory_limit_kb: i32,
        eval_mode: String,
        checker_path: Option<String>,
        harness_path: Option<String>,
        starter_code: String,
        max_submissions_per_user: Option<i32>,
        allowed_languages: Option<Vec<String>>,
    }

    #[derive(sqlx::FromRow)]
    struct SourceGroupRow {
        id: i64,
        number: i32,
        name: String,
        points: i32,
    }

    #[derive(sqlx::FromRow)]
    struct SourceTestRow {
        ordinal: i32,
        name: String,
        input_path: String,
        expected_output_path: String,
        is_sample: bool,
        group_id: i64,
    }

    let db_err = |err: sqlx::Error| {
        error!(problem_id, error = %err, "Błąd kopiowania zadania w bazie");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się skopiować zadania")
    };

    let mut tx = state.db.begin().await.map_err(db_err)?;

    let src = sqlx::query_as::<_, SourceProblemRow>(
        r#"
        SELECT title, statement, time_limit_ms, memory_limit_kb, eval_mode,
               checker_path, harness_path, starter_code, max_submissions_per_user, allowed_languages
        FROM problems
        WHERE id = $1 AND ($2 OR owner_id = $3 OR is_shared)
        "#,
    )
    .bind(problem_id)
    .bind(user.is_admin)
    .bind(user.id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db_err)?
    .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Nie znaleziono zadania"))?;

    let src_groups = sqlx::query_as::<_, SourceGroupRow>(
        "SELECT id, number, name, points FROM test_groups WHERE problem_id = $1 ORDER BY number ASC",
    )
    .bind(problem_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(db_err)?;

    let src_tests = sqlx::query_as::<_, SourceTestRow>(
        r#"
        SELECT ordinal, name, input_path, expected_output_path, is_sample, group_id
        FROM test_cases
        WHERE problem_id = $1
        ORDER BY ordinal ASC
        "#,
    )
    .bind(problem_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(db_err)?;

    let suffix = " (kopia)";
    let max_base_chars = 255usize.saturating_sub(suffix.chars().count());
    let base_title: String = src.title.chars().take(max_base_chars).collect();
    let new_title = format!("{base_title}{suffix}");

    let (new_problem_id, new_slug) = insert_problem_row(
        &mut tx,
        None,
        &new_title,
        &src.statement,
        src.time_limit_ms,
        src.memory_limit_kb,
        &src.eval_mode,
        &src.starter_code,
        &src.allowed_languages,
        src.max_submissions_per_user,
        user.id,
        false,
    )
    .await?;

    fs::create_dir_all(&state.problems_dir).await.map_err(|err| {
        error!(error = %err, "Błąd tworzenia katalogu zadań podczas kopiowania");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się skopiować plików zadania")
    })?;
    let new_problem_dir = state.problems_dir.join(new_problem_id.to_string());
    if let Err(err) = fs::create_dir(&new_problem_dir).await {
        error!(error = %err, path = %new_problem_dir.display(), "Błąd tworzenia katalogu kopii zadania");
        return Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Nie udało się utworzyć katalogu kopii zadania",
        ));
    }

    let copy_res: Result<()> = async {
        let mut checker_rel = None;
        let mut harness_rel = None;

        if let Some(rel) = &src.checker_path {
            let bytes = crate::sandbox::read_verified_problem_file(
                &state.problems_dir,
                rel,
                MAX_SINGLE_UNPACKED_BYTES,
            )
            .await?;
            fs::write(new_problem_dir.join("checker.cpp"), &bytes).await?;
            checker_rel = Some(format!("{new_problem_id}/checker.cpp"));
        }

        if let Some(rel) = &src.harness_path {
            let bytes = crate::sandbox::read_verified_problem_file(
                &state.problems_dir,
                rel,
                MAX_SINGLE_UNPACKED_BYTES,
            )
            .await?;
            fs::write(new_problem_dir.join("harness.c"), &bytes).await?;
            harness_rel = Some(format!("{new_problem_id}/harness.c"));
        }

        if checker_rel.is_some() || harness_rel.is_some() {
            sqlx::query("UPDATE problems SET checker_path = $2, harness_path = $3 WHERE id = $1")
                .bind(new_problem_id)
                .bind(&checker_rel)
                .bind(&harness_rel)
                .execute(&mut *tx)
                .await?;
        }

        let mut group_map = HashMap::new();
        for g in &src_groups {
            let new_gid: i64 = sqlx::query_scalar(
                "INSERT INTO test_groups (problem_id, number, name, points) VALUES ($1, $2, $3, $4) RETURNING id",
            )
            .bind(new_problem_id)
            .bind(g.number)
            .bind(&g.name)
            .bind(g.points)
            .fetch_one(&mut *tx)
            .await?;
            group_map.insert(g.id, new_gid);
        }

        for tc in &src_tests {
            let in_bytes = crate::sandbox::read_verified_problem_file(
                &state.problems_dir,
                &tc.input_path,
                MAX_SINGLE_UNPACKED_BYTES,
            )
            .await?;
            let out_bytes = crate::sandbox::read_verified_problem_file(
                &state.problems_dir,
                &tc.expected_output_path,
                MAX_SINGLE_UNPACKED_BYTES,
            )
            .await?;

            let in_rel = format!("{new_problem_id}/{}.in", tc.ordinal);
            let out_rel = format!("{new_problem_id}/{}.out", tc.ordinal);
            fs::write(new_problem_dir.join(format!("{}.in", tc.ordinal)), &in_bytes).await?;
            fs::write(new_problem_dir.join(format!("{}.out", tc.ordinal)), &out_bytes).await?;

            sqlx::query(
                r#"
                INSERT INTO test_cases (problem_id, ordinal, name, input_path, expected_output_path, is_sample, group_id)
                VALUES ($1, $2, $3, $4, $5, $6, $7)
                "#,
            )
            .bind(new_problem_id)
            .bind(tc.ordinal)
            .bind(&tc.name)
            .bind(&in_rel)
            .bind(&out_rel)
            .bind(tc.is_sample)
            .bind(group_map[&tc.group_id])
            .execute(&mut *tx)
            .await?;
        }

        Ok(())
    }
    .await;

    if let Err(err) = copy_res {
        error!(problem_id, error = %err, "Błąd kopiowania plików lub testów zadania");
        let _ = fs::remove_dir_all(&new_problem_dir).await;
        return Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Nie udało się skopiować plików testowych zadania",
        ));
    }

    let dto = match load_bank_problem(&mut tx, new_problem_id, &user).await {
        Ok(dto) => dto,
        Err(err) => {
            let _ = fs::remove_dir_all(&new_problem_dir).await;
            return Err(err);
        }
    };

    if let Err(err) = tx.commit().await {
        error!(error = %err, "Błąd zatwierdzania kopii zadania");
        let _ = fs::remove_dir_all(&new_problem_dir).await;
        return Err(api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych"));
    }

    info!(
        source_problem_id = problem_id,
        new_problem_id,
        slug = %new_slug,
        "Skopiowano zadanie do prywatnej bazy użytkownika"
    );

    Ok((StatusCode::CREATED, Json(dto)))
}

async fn upload_problem_to_group(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(group_id): Path<i32>,
    multipart: Multipart,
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

    let parsed = parse_problem_multipart(multipart).await?;

    let mut tx = state.db.begin().await.map_err(|err| {
        error!(error = %err, "Błąd otwarcia transakcji przy dodawaniu zadania");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
    })?;

    let stored = store_parsed_problem_in_tx(&state, &mut tx, user.id, &parsed).await?;

    let order = match parsed.display_order {
        Some(o) => o,
        None => match sqlx::query_scalar::<_, i32>(
            "SELECT (COALESCE(MAX(display_order), 0) + 1)::int4 FROM group_problems WHERE group_id = $1",
        )
        .bind(group_id)
        .fetch_one(&mut *tx)
        .await
        {
            Ok(next) => next,
            Err(err) => {
                error!(error = %err, "Błąd wyliczania display_order");
                let _ = fs::remove_dir_all(&stored.problem_dir).await;
                return Err(api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych"));
            }
        },
    };

    let resolved_category_id = match parsed.category_id {
        Some(cid) => cid,
        None => match resolve_default_category_id(&mut tx, group_id).await {
            Ok(cid) => cid,
            Err(err) => {
                error!(error = %err, "Błąd wyznaczania kategorii domyślnej");
                let _ = fs::remove_dir_all(&stored.problem_dir).await;
                return Err(api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych"));
            }
        },
    };

    let category_id = match sqlx::query_scalar::<_, i32>(
        "INSERT INTO group_problems (group_id, problem_id, display_order, category_id, due_date)
         VALUES ($1, $2, $3, $4, $5) RETURNING category_id",
    )
    .bind(group_id)
    .bind(stored.problem_id)
    .bind(order)
    .bind(resolved_category_id)
    .bind(parsed.due_date)
    .fetch_one(&mut *tx)
    .await
    {
        Ok(category_id) => category_id,
        Err(err) => {
            let _ = fs::remove_dir_all(&stored.problem_dir).await;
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
        let _ = fs::remove_dir_all(&stored.problem_dir).await;
        return Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Nie udało się zatwierdzić zapisu zadania",
        ));
    }

    info!(
        problem_id = stored.problem_id,
        group_id,
        slug = %stored.slug,
        test_count = stored.test_count,
        "Dodano nowe zadanie i przypisano do grupy"
    );

    Ok((
        StatusCode::CREATED,
        Json(GroupProblemDto {
            id: stored.problem_id,
            slug: stored.slug,
            title: parsed.title,
            eval_mode: parsed.eval_mode,
            has_custom_checker: stored.has_custom_checker,
            time_limit_ms: parsed.time_limit_ms,
            memory_limit_kb: parsed.memory_limit_kb,
            test_count: stored.test_count,
            max_points: stored.max_points,
            display_order: order,
            category_id,
            due_date: parsed.due_date,
            max_submissions_per_user: parsed.max_submissions_per_user,
            allowed_languages: stored.stored_languages,
            is_shared: parsed.is_shared,
            can_edit: true,
            user_submission_count: 0,
            user_solved: false,
            user_last_status: None,
            user_best_score: None,
            user_best_submission_id: None,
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

    let mut ready_ids: Vec<_> = reset_rows
        .iter()
        .filter(|row| !row.rejudge_requested)
        .map(|row| row.id)
        .collect();
    ready_ids.sort_unstable();
    let total_rejudged = reset_rows.len();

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

    // Zgłoszenia będące w trakcie oceny (`RUNNING`) zostaną automatycznie dopisane do Redisa
    // przez workera w momencie zadziałania wyzwalacza `finish_before_rejudge`.
    if let Err(err) = state.queue.enqueue_many(&ready_ids).await {
        warn!(
            problem_id,
            error = %err,
            "Redis niedostępny przy rejudge — worker podejmie zgłoszenia z PostgreSQL"
        );
    }

    info!(
        problem_id,
        rejudged_count = total_rejudged,
        "Zakolejkowano ponowne sprawdzenie zgłoszeń zadania (Rejudge)"
    );

    Ok(Json(RejudgeResponse {
        problem_id,
        rejudged_count: total_rejudged,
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
                "Plik '{file_name}' wewnątrz .zip przekracza limit pojedynczego pliku (64 MiB)"
            );
        }
        total_unpacked = total_unpacked.saturating_add(buf.len());
        if total_unpacked > MAX_TOTAL_UNPACKED_BYTES {
            bail!("Łączny rozmiar rozpakowanych plików przekracza limit 256 MiB");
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
    let groups = assign_test_groups(&stems);

    let mut tests = Vec::with_capacity(stems.len());
    for (stem, group) in stems.into_iter().zip(groups) {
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
            group,
            is_sample_hint,
            input_bytes: in_bytes,
            output_bytes: out_bytes,
        });
    }

    // Kolejność: grupami, a w grupie wg nazwy (abc1a, abc1b, …).
    tests.sort_by(|a, b| a.group.cmp(&b.group).then_with(|| compare_test_stems(&a.stem, &b.stem)));

    Ok(UnpackedProblemPackage {
        tests,
        checker_cpp,
        harness_c,
    })
}

/// Numer grupy z nazwy testu wg konwencji OI: `<nazwa><grupa><litery>`, np. `abc3b` → 3, `7` → 7.
/// Grupa 0 i testy `…ocen` / `sample` / `przyklad` / `example` to przykłady.
fn parse_test_group(stem: &str) -> Option<i32> {
    let lower = stem.to_ascii_lowercase();
    if ["sample", "przyklad", "example"].iter().any(|w| lower.contains(w)) {
        return Some(0);
    }
    if let Some(prefix) = lower.strip_suffix("ocen") {
        if prefix.ends_with(|c: char| c.is_ascii_digit()) {
            return Some(0);
        }
    }
    let without_letters = lower.trim_end_matches(|c: char| c.is_ascii_lowercase());
    let digits_start = without_letters
        .rfind(|c: char| !c.is_ascii_digit())
        .map_or(0, |i| i + 1);
    without_letters[digits_start..]
        .parse::<i32>()
        .ok()
        .filter(|n| *n <= 100_000)
}

/// Grupy dla posortowanych nazw testów; nazwy bez numeru dostają kolejne wolne numery (każda osobno).
fn assign_test_groups(stems: &[String]) -> Vec<i32> {
    let parsed: Vec<Option<i32>> = stems.iter().map(|s| parse_test_group(s)).collect();
    let mut next = parsed.iter().flatten().max().copied().unwrap_or(0) + 1;
    parsed
        .into_iter()
        .map(|g| {
            g.unwrap_or_else(|| {
                next += 1;
                next - 1
            })
        })
        .collect()
}

/// Rozdziela `max_score` równo między grupy punktowane (numer > 0); reszta trafia do ostatnich grup.
/// Grupa 0 (przykłady) dostaje 0 pkt, chyba że innych grup nie ma.
fn split_points(max_score: i32, group_numbers: &[i32]) -> std::collections::BTreeMap<i32, i32> {
    let mut groups: std::collections::BTreeMap<i32, i32> =
        group_numbers.iter().map(|&g| (g, 0)).collect();
    let scored: Vec<i32> = match groups.keys().filter(|&&g| g > 0).copied().collect::<Vec<_>>() {
        v if v.is_empty() => groups.keys().copied().collect(),
        v => v,
    };
    let count = scored.len() as i32;
    if count == 0 {
        return groups;
    }
    for (idx, g) in scored.iter().enumerate() {
        let extra = i32::from((idx as i32) >= count - max_score % count);
        groups.insert(*g, max_score / count + extra);
    }
    groups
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
    fn detects_oi_test_groups_from_file_names() {
        assert_eq!(parse_test_group("abc1a"), Some(1));
        assert_eq!(parse_test_group("abc12b"), Some(12));
        assert_eq!(parse_test_group("abc0"), Some(0));
        assert_eq!(parse_test_group("abc1ocen"), Some(0));
        assert_eq!(parse_test_group("sample1"), Some(0));
        assert_eq!(parse_test_group("7"), Some(7));
        assert_eq!(parse_test_group("3c"), Some(3));
        assert_eq!(parse_test_group("duzy"), None);
        assert_eq!(parse_test_group("t99999999999"), None);

        let stems: Vec<String> = ["abc0", "abc1a", "abc1b", "abc2a", "duzy", "inny"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(assign_test_groups(&stems), vec![0, 1, 1, 2, 3, 4]);
    }

    #[test]
    fn splits_points_evenly_between_scored_groups() {
        let pts = split_points(100, &[0, 1, 1, 2, 3]);
        assert_eq!(pts[&0], 0);
        assert_eq!((pts[&1], pts[&2], pts[&3]), (33, 33, 34));
        assert_eq!(pts.values().sum::<i32>(), 100);
        // Same przykłady — punkty i tak muszą gdzieś trafić.
        assert_eq!(split_points(10, &[0]).get(&0), Some(&10));
        assert_eq!(split_points(100, &[1, 2, 3, 4]).values().sum::<i32>(), 100);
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

    #[tokio::test]
    async fn manages_group_categories_and_tasks_safely() {
        use sqlx::postgres::PgPoolOptions;
        use sqlx::Connection;

        dotenvy::dotenv().ok();
        let db_url = std::env::var("DATABASE_URL").expect("DATABASE_URL wymagane do testów admin");
        let schema_name = format!("pw_judge_test_admin_ops_{}", std::process::id());

        {
            let mut setup_conn = sqlx::PgConnection::connect(&db_url).await.unwrap();
            sqlx::query(&format!("DROP SCHEMA IF EXISTS {schema_name} CASCADE"))
                .execute(&mut setup_conn)
                .await
                .unwrap();
            sqlx::query(&format!("CREATE SCHEMA {schema_name}"))
                .execute(&mut setup_conn)
                .await
                .unwrap();
        }

        let schema_clone = schema_name.clone();
        let pool = PgPoolOptions::new()
            .max_connections(2)
            .after_connect(move |conn, _meta| {
                let s = schema_clone.clone();
                Box::pin(async move {
                    sqlx::query(&format!("SET search_path TO {s}"))
                        .execute(conn)
                        .await?;
                    Ok(())
                })
            })
            .connect(&db_url)
            .await
            .unwrap();

        crate::db::init_and_migrate(&pool).await.unwrap();

        let temp_problems =
            std::env::temp_dir().join(format!("pw_judge_admin_test_probs_{}", std::process::id()));
        fs::create_dir_all(temp_problems.join("4")).await.unwrap();
        fs::write(temp_problems.join("4/1.in"), b"test").await.unwrap();

        let state = AppState {
            db: pool.clone(),
            queue: crate::queue::RedisQueue::new("redis://127.0.0.1:6379/", "test_queue".into())
                .unwrap(),
            problems_dir: temp_problems.clone(),
            frontend_dist_dir: temp_problems.clone(),
            cookie_secure: false,
            worker_metrics: crate::worker::WorkerMetrics::new(1, 2),
            max_active_submissions_per_user: 4,
        };

        let admin_id: i32 = sqlx::query_scalar(
            "INSERT INTO users (username, password_hash, is_admin) VALUES ('admin', 'x', TRUE) RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let admin = CurrentUser {
            id: admin_id,
            username: "admin".into(),
            is_admin: true,
            is_instructor: false,
        };

        // 1. Tworzymy nową grupę (otrzymuje automatycznie kategorię 'Ogólne')
        let (_, Json(group)) = create_group(
            State(state.clone()),
            admin.clone(),
            Json(CreateGroupRequest {
                slug: "lab-aisd".into(),
                name: "Lab AiSD".into(),
                description: "Opis".into(),
                is_public: true,
                allowed_languages: Some(vec!["cpp20".into(), "python3".into()]),
            }),
        )
        .await
        .unwrap();
        assert_eq!(group.allowed_languages, vec!["cpp20", "python3"]);

        // 2. Dodajemy kategorię 'Grafy' i zmieniamy jej nazwę na 'Grafy i drzewa'
        let (_, Json(cat)) = create_group_task_category(
            State(state.clone()),
            Path(group.id),
            Json(CreateGroupTaskCategoryRequest {
                name: "Grafy".into(),
            }),
        )
        .await
        .unwrap();

        let Json(renamed_cat) = rename_group_task_category(
            State(state.clone()),
            Path((group.id, cat.id)),
            Json(UpdateGroupTaskCategoryRequest {
                name: "Grafy i drzewa".into(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(renamed_cat.name, "Grafy i drzewa");

        // 2b. Dodajemy kolejną kategorię 'Dynamiki' i ustawiamy własną kolejność kategorii
        let (_, Json(cat_dp)) = create_group_task_category(
            State(state.clone()),
            Path(group.id),
            Json(CreateGroupTaskCategoryRequest {
                name: "Dynamiki".into(),
            }),
        )
        .await
        .unwrap();

        let Json(reordered_cats) = reorder_group_task_categories(
            State(state.clone()),
            Path(group.id),
            Json(ReorderGroupTaskCategoriesRequest {
                ordered_category_ids: vec![cat_dp.id, renamed_cat.id],
            }),
        )
        .await
        .unwrap();
        assert_eq!(reordered_cats[0].id, cat_dp.id);
        assert_eq!(reordered_cats[0].display_order, 1);
        assert_eq!(reordered_cats[1].id, renamed_cat.id);
        assert_eq!(reordered_cats[1].display_order, 2);

        // 3. Podpinamy istniejące zadania #1 i #2 do kategorii 'Grafy i drzewa'
        let due = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        // Ćwiczeniowiec nie podpina cudzego zadania spoza publicznej bazy.
        let instructor_id: i32 = sqlx::query_scalar(
            "INSERT INTO users (username, password_hash, is_instructor) VALUES ('cw', 'x', TRUE) RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let instructor = CurrentUser {
            id: instructor_id,
            username: "cw".into(),
            is_admin: false,
            is_instructor: true,
        };
        let denied = attach_existing_problem_to_group(
            State(state.clone()),
            instructor.clone(),
            Path(group.id),
            Json(AttachProblemRequest {
                problem_id: 1,
                category_id: None,
                due_date: None,
                display_order: None,
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(denied.0, StatusCode::FORBIDDEN);

        let (_, Json(p1)) = attach_existing_problem_to_group(
            State(state.clone()),
            admin.clone(),
            Path(group.id),
            Json(AttachProblemRequest {
                problem_id: 1,
                category_id: Some(renamed_cat.id),
                due_date: Some(due),
                display_order: None,
            }),
        )
        .await
        .unwrap();
        assert_eq!(p1.category_id, renamed_cat.id);
        assert_eq!(p1.due_date, Some(due));

        let (_, Json(p2)) = attach_existing_problem_to_group(
            State(state.clone()),
            admin.clone(),
            Path(group.id),
            Json(AttachProblemRequest {
                problem_id: 2,
                category_id: Some(renamed_cat.id),
                due_date: None,
                display_order: None,
            }),
        )
        .await
        .unwrap();
        assert_eq!(p2.category_id, renamed_cat.id);

        // 4. Zmieniamy kolejność (2 przed 1) przez operację zbiorczą
        let _ = bulk_update_group_tasks(
            State(state.clone()),
            admin.clone(),
            Path(group.id),
            Json(BulkGroupTasksRequest::Reorder {
                ordered_problem_ids: vec![2, 1],
            }),
        )
        .await
        .unwrap();

        let order_p2: i32 = sqlx::query_scalar(
            "SELECT display_order FROM group_problems WHERE group_id = $1 AND problem_id = 2",
        )
        .bind(group.id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(order_p2, 1);

        // 5. Usuwamy kategorię 'Grafy i drzewa' z zachowaniem zadań -> trafiają do 'Ogólne'
        let Json(del_res) = delete_group_task_category(
            State(state.clone()),
            Path((group.id, renamed_cat.id)),
            Query(DeleteGroupTaskCategoryQuery {
                remove_tasks: false,
                target_category_id: None,
            }),
        )
        .await
        .unwrap();
        assert_eq!(del_res.affected_tasks, 2);
        assert!(del_res.moved_to_category_id.is_some());

        // 6. Edycja metadanych zadania #1 oraz trwałe usunięcie zadania #4 (wraz z katalogiem)
        let Json(updated_prob) = update_problem(
            State(state.clone()),
            Path(1),
            Json(UpdateProblemRequest {
                title: "Suma A + B (zmienione)".into(),
                statement_md: "Nowa treść".into(),
                starter_code: None,
                time_limit_ms: 1500,
                memory_limit_mb: 128,
                max_submissions_per_user: Some(3),
                allowed_languages: Some(vec!["c17".into(), "python3".into()]),
                groups: None,
                is_shared: None,
            }),
        )
        .await
        .unwrap();
        assert_eq!(updated_prob.title, "Suma A + B (zmienione)");
        assert_eq!(updated_prob.time_limit_ms, 1500);

        let saved_langs: Option<Vec<String>> =
            sqlx::query_scalar("SELECT allowed_languages FROM problems WHERE id = 1")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(
            saved_langs,
            Some(vec!["c17".to_string(), "python3".to_string()])
        );

        let _ = delete_problem_permanently(State(state.clone()), Path(4))
            .await
            .unwrap();
        assert!(!temp_problems.join("4").exists());

        // Middleware: ćwiczeniowiec zarządza tylko własnymi grupami i zadaniami, bez kont użytkowników.
        {
            use sha2::{Digest, Sha256};
            use tower::ServiceExt;

            sqlx::query(
                "INSERT INTO sessions (token_hash, user_id, expires_at) VALUES ($1, $2, NOW() + INTERVAL '1 hour')",
            )
            .bind(Sha256::digest(b"cw-token").to_vec())
            .bind(instructor_id)
            .execute(&pool)
            .await
            .unwrap();
            sqlx::query("UPDATE problems SET owner_id = $1 WHERE id = 2")
                .bind(instructor_id)
                .execute(&pool)
                .await
                .unwrap();
            let (_, Json(own_group)) = create_group(
                State(state.clone()),
                instructor.clone(),
                Json(CreateGroupRequest {
                    slug: "cw-grupa".into(),
                    name: "Grupa ćwiczeniowca".into(),
                    description: String::new(),
                    is_public: false,
                    allowed_languages: None,
                }),
            )
            .await
            .unwrap();

            let status = |path: String| {
                let app = crate::api::build_router(state.clone());
                async move {
                    app.oneshot(
                        Request::builder()
                            .uri(path)
                            .header("cookie", "pw_session=cw-token")
                            .body(axum::body::Body::empty())
                            .unwrap(),
                    )
                    .await
                    .unwrap()
                    .status()
                }
            };
            assert_eq!(status("/api/admin/users".into()).await, StatusCode::FORBIDDEN);
            assert_eq!(status("/api/admin/session".into()).await, StatusCode::OK);
            assert_eq!(
                status(format!("/api/admin/groups/{}/members", group.id)).await,
                StatusCode::FORBIDDEN
            );
            assert_eq!(
                status(format!("/api/admin/groups/{}/members", own_group.id)).await,
                StatusCode::OK
            );
            assert_eq!(status("/api/admin/problems/1/tests".into()).await, StatusCode::FORBIDDEN);
            assert_eq!(status("/api/admin/problems/2/tests".into()).await, StatusCode::OK);

            // Regresja bezpieczeństwa 1: prywatne zadanie ćwiczeniowca odpięte od grupy NIE wycieka do niezalogowanych ani studentów.
            let secret_pid: i32 = sqlx::query_scalar(
                "INSERT INTO problems (slug, title, statement, owner_id, is_shared) VALUES ('tajny-egzamin', 'Tajny Egzamin', 'Treść tajna', $1, FALSE) RETURNING id",
            )
            .bind(instructor_id)
            .fetch_one(&pool)
            .await
            .unwrap();
            let anon_resp = crate::api::build_router(state.clone())
                .oneshot(
                    Request::builder()
                        .uri(format!("/api/problems/{secret_pid}"))
                        .body(axum::body::Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(anon_resp.status(), StatusCode::NOT_FOUND);
            assert_eq!(
                anon_resp
                    .headers()
                    .get("x-frame-options")
                    .and_then(|v| v.to_str().ok()),
                Some("DENY")
            );
            assert!(anon_resp.headers().contains_key("content-security-policy"));

            // Regresja bezpieczeństwa 2: student w grupie z restrykcją języka (`c17`) nie może jej obejść pomijając `group_id`.
            let student_id: i32 = sqlx::query_scalar(
                "INSERT INTO users (username, password_hash) VALUES ('st1', 'x') RETURNING id",
            )
            .fetch_one(&pool)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO sessions (token_hash, user_id, expires_at) VALUES ($1, $2, NOW() + INTERVAL '1 hour')",
            )
            .bind(Sha256::digest(b"st-token").to_vec())
            .bind(student_id)
            .execute(&pool)
            .await
            .unwrap();

            let restricted_pid: i32 = sqlx::query_scalar(
                "INSERT INTO problems (slug, title, statement, owner_id, is_shared) VALUES ('tylko-c', 'Tylko C', 'Opis', $1, FALSE) RETURNING id",
            )
            .bind(admin_id)
            .fetch_one(&pool)
            .await
            .unwrap();
            let (_, Json(c_only_group)) = create_group(
                State(state.clone()),
                admin.clone(),
                Json(CreateGroupRequest {
                    slug: "c-only-lab".into(),
                    name: "Lab C".into(),
                    description: String::new(),
                    is_public: true,
                    allowed_languages: Some(vec!["c17".into()]),
                }),
            )
            .await
            .unwrap();
            let _ = attach_existing_problem_to_group(
                State(state.clone()),
                admin.clone(),
                Path(c_only_group.id),
                Json(AttachProblemRequest {
                    problem_id: restricted_pid,
                    category_id: None,
                    due_date: None,
                    display_order: None,
                }),
            )
            .await
            .unwrap();

            let bypass_resp = crate::api::build_router(state.clone())
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/submit")
                        .header("cookie", "pw_session=st-token")
                        .header("content-type", "application/json")
                        .body(axum::body::Body::from(
                            serde_json::json!({
                                "problem_id": restricted_pid,
                                "source_code": "print(42)",
                                "language": "python3"
                            })
                            .to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(bypass_resp.status(), StatusCode::BAD_REQUEST);

            // Regresja bezpieczeństwa 3: CSRF odrzuca obcy Origin nawet gdy Sec-Fetch-Site=none
            let csrf_resp = crate::api::build_router(state.clone())
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/auth/logout")
                        .header("host", "sio3.mini.pw.edu.pl")
                        .header("origin", "https://evil.pw.edu.pl")
                        .header("sec-fetch-site", "none")
                        .body(axum::body::Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(csrf_resp.status(), StatusCode::FORBIDDEN);

            // Baza zadań: prywatna vs publiczna, tworzenie bez grupy, zmiana widoczności, kopiowanie i usuwanie
            let instructor2_id: i32 = sqlx::query_scalar(
                "INSERT INTO users (username, password_hash, is_instructor) VALUES ('cw2', 'x', TRUE) RETURNING id",
            )
            .fetch_one(&pool)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO sessions (token_hash, user_id, expires_at) VALUES ($1, $2, NOW() + INTERVAL '1 hour')",
            )
            .bind(Sha256::digest(b"cw2-token").to_vec())
            .bind(instructor2_id)
            .execute(&pool)
            .await
            .unwrap();

            // Student nie ma dostępu do bazy zadań prowadzących
            assert_eq!(
                crate::api::build_router(state.clone())
                    .oneshot(
                        Request::builder()
                            .uri("/api/admin/problems")
                            .header("cookie", "pw_session=st-token")
                            .body(axum::body::Body::empty())
                            .unwrap(),
                    )
                    .await
                    .unwrap()
                    .status(),
                StatusCode::FORBIDDEN
            );

            // Ćwiczeniowiec 1 tworzy zadanie w bazie prywatnej przez POST /api/admin/problems (multipart)
            let boundary = "----pwjudgebanktest";
            let multipart_body = |title: &str, shared: bool| {
                format!(
                    "--{b}\r\nContent-Disposition: form-data; name=\"title\"\r\n\r\n{title}\r\n\
                     --{b}\r\nContent-Disposition: form-data; name=\"statement_md\"\r\n\r\nOpis zadania\r\n\
                     --{b}\r\nContent-Disposition: form-data; name=\"is_shared\"\r\n\r\n{shared}\r\n\
                     --{b}--\r\n",
                    b = boundary,
                    title = title,
                    shared = if shared { "true" } else { "false" }
                )
            };

            let create_priv_resp = crate::api::build_router(state.clone())
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/admin/problems")
                        .header("cookie", "pw_session=cw-token")
                        .header(
                            "content-type",
                            format!("multipart/form-data; boundary={boundary}"),
                        )
                        .body(axum::body::Body::from(multipart_body("Kolokwium Drzewa", false)))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(create_priv_resp.status(), StatusCode::CREATED);
            let priv_bytes = axum::body::to_bytes(create_priv_resp.into_body(), 65536)
                .await
                .unwrap();
            let priv_json: Value = serde_json::from_slice(&priv_bytes).unwrap();
            let cw1_priv_id = priv_json["id"].as_i64().unwrap() as i32;
            assert_eq!(priv_json["is_shared"], false);
            assert_eq!(priv_json["can_edit"], true);
            assert_eq!(priv_json["owner_username"], "cw");

            // Ćwiczeniowiec 2 tworzy własne prywatne zadanie o tym samym tytule (automatyczna deduplikacja slugu)
            let create_priv2_resp = crate::api::build_router(state.clone())
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/admin/problems")
                        .header("cookie", "pw_session=cw2-token")
                        .header(
                            "content-type",
                            format!("multipart/form-data; boundary={boundary}"),
                        )
                        .body(axum::body::Body::from(multipart_body("Kolokwium Drzewa", false)))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(create_priv2_resp.status(), StatusCode::CREATED);

            // Ćwiczeniowiec 2 NIE widzi prywatnego zadania ćwiczeniowca 1 ani nie może go skopiować
            let cw2_list_resp = crate::api::build_router(state.clone())
                .oneshot(
                    Request::builder()
                        .uri("/api/admin/problems")
                        .header("cookie", "pw_session=cw2-token")
                        .body(axum::body::Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(cw2_list_resp.status(), StatusCode::OK);
            let cw2_list: Vec<Value> = serde_json::from_slice(
                &axum::body::to_bytes(cw2_list_resp.into_body(), 65536)
                    .await
                    .unwrap(),
            )
            .unwrap();
            assert!(!cw2_list.iter().any(|p| p["id"] == cw1_priv_id));

            let forbidden_copy = crate::api::build_router(state.clone())
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri(format!("/api/admin/problems/{cw1_priv_id}/copy"))
                        .header("cookie", "pw_session=cw2-token")
                        .body(axum::body::Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(forbidden_copy.status(), StatusCode::FORBIDDEN);

            // Ćwiczeniowiec 1 udostępnia swoje zadanie w bazie publicznej
            let share_resp = crate::api::build_router(state.clone())
                .oneshot(
                    Request::builder()
                        .method("PATCH")
                        .uri(format!("/api/admin/problems/{cw1_priv_id}/visibility"))
                        .header("cookie", "pw_session=cw-token")
                        .header("content-type", "application/json")
                        .body(axum::body::Body::from(r#"{"is_shared":true}"#))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(share_resp.status(), StatusCode::OK);

            // Teraz ćwiczeniowiec 2 widzi je w bazie publicznej (jako nieedytowalne), nie może go usunąć,
            // ale może skopiować do własnej bazy prywatnej
            let cw2_list_after = crate::api::build_router(state.clone())
                .oneshot(
                    Request::builder()
                        .uri("/api/admin/problems")
                        .header("cookie", "pw_session=cw2-token")
                        .body(axum::body::Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            let cw2_items: Vec<Value> = serde_json::from_slice(
                &axum::body::to_bytes(cw2_list_after.into_body(), 65536)
                    .await
                    .unwrap(),
            )
            .unwrap();
            let shared_entry = cw2_items.iter().find(|p| p["id"] == cw1_priv_id).unwrap();
            assert_eq!(shared_entry["is_shared"], true);
            assert_eq!(shared_entry["can_edit"], false);

            let forbidden_del = crate::api::build_router(state.clone())
                .oneshot(
                    Request::builder()
                        .method("DELETE")
                        .uri(format!("/api/admin/problems/{cw1_priv_id}"))
                        .header("cookie", "pw_session=cw2-token")
                        .body(axum::body::Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(forbidden_del.status(), StatusCode::FORBIDDEN);

            let copy_ok = crate::api::build_router(state.clone())
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri(format!("/api/admin/problems/{cw1_priv_id}/copy"))
                        .header("cookie", "pw_session=cw2-token")
                        .body(axum::body::Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(copy_ok.status(), StatusCode::CREATED);
            let copied_json: Value = serde_json::from_slice(
                &axum::body::to_bytes(copy_ok.into_body(), 65536)
                    .await
                    .unwrap(),
            )
            .unwrap();
            let copied_id = copied_json["id"].as_i64().unwrap() as i32;
            assert_eq!(copied_json["is_shared"], false);
            assert_eq!(copied_json["can_edit"], true);
            assert_eq!(copied_json["owner_id"], instructor2_id);

            // Ćwiczeniowiec 2 usuwa własną kopię z bazy prywatnej
            let del_copy = crate::api::build_router(state.clone())
                .oneshot(
                    Request::builder()
                        .method("DELETE")
                        .uri(format!("/api/admin/problems/{copied_id}"))
                        .header("cookie", "pw_session=cw2-token")
                        .body(axum::body::Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(del_copy.status(), StatusCode::OK);
        }

        // Sprzątanie
        let _ = fs::remove_dir_all(&temp_problems).await;
        pool.close().await;
        let mut cleanup_conn = sqlx::PgConnection::connect(&db_url).await.unwrap();
        sqlx::query(&format!("DROP SCHEMA IF EXISTS {schema_name} CASCADE"))
            .execute(&mut cleanup_conn)
            .await
            .unwrap();
    }
}
