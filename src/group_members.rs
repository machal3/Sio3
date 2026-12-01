//! Przypisywanie użytkowników do grup. Członek widzi grupę prywatną i jej zadania.
//! Trasy są montowane w `admin_routes`, więc wymagają roli administratora.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use tracing::{error, info};

use crate::api::{api_error, ApiError, AppState};
use crate::auth::normalize_username;

const MAX_USERNAMES_PER_REQUEST: usize = 1000;

pub fn group_member_routes() -> Router<AppState> {
    Router::new()
        .route(
            "/groups/:group_id/members",
            get(list_members).post(add_members),
        )
        .route("/groups/:group_id/members/:user_id", delete(remove_member))
}

#[derive(Serialize, sqlx::FromRow)]
pub struct GroupMemberDto {
    id: i32,
    username: String,
    is_admin: bool,
    added_at: DateTime<Utc>,
}

#[derive(Deserialize)]
struct AddMembersRequest {
    usernames: Vec<String>,
}

#[derive(Serialize)]
pub struct AddMembersResponse {
    pub added: Vec<String>,
    pub already_members: Vec<String>,
    /// Loginy, dla których nie ma konta — nic z nimi nie zrobiono.
    pub unknown: Vec<String>,
    pub members: Vec<GroupMemberDto>,
}

fn db_error(err: sqlx::Error) -> ApiError {
    error!(error = %err, "Błąd bazy danych przy członkostwie w grupie");
    api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
}

async fn ensure_group(conn: &mut PgConnection, group_id: i32) -> Result<(), ApiError> {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM groups WHERE id = $1)")
        .bind(group_id)
        .fetch_one(&mut *conn)
        .await
        .map_err(db_error)?;
    if exists {
        Ok(())
    } else {
        Err(api_error(StatusCode::NOT_FOUND, "Nie znaleziono grupy"))
    }
}

async fn load_members(
    conn: &mut PgConnection,
    group_id: i32,
) -> Result<Vec<GroupMemberDto>, ApiError> {
    sqlx::query_as::<_, GroupMemberDto>(
        r#"
        SELECT u.id, u.username, u.is_admin, gm.added_at
        FROM group_members gm JOIN users u ON u.id = gm.user_id
        WHERE gm.group_id = $1
        ORDER BY u.username
        "#,
    )
    .bind(group_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_error)
}

async fn list_members(
    State(state): State<AppState>,
    Path(group_id): Path<i32>,
) -> Result<Json<Vec<GroupMemberDto>>, ApiError> {
    let mut conn = state.db.acquire().await.map_err(db_error)?;
    ensure_group(&mut conn, group_id).await?;
    Ok(Json(load_members(&mut conn, group_id).await?))
}

/// Dodaje do grupy istniejących użytkowników; wspólne z tworzeniem kont (`auth::create_users`).
pub async fn add_usernames_to_group(
    conn: &mut PgConnection,
    group_id: i32,
    usernames: &[String],
) -> Result<AddMembersResponse, ApiError> {
    ensure_group(conn, group_id).await?;
    let mut added = Vec::new();
    let mut already_members = Vec::new();
    let mut unknown = Vec::new();
    for username in usernames {
        let user_id: Option<i32> = sqlx::query_scalar("SELECT id FROM users WHERE username = $1")
            .bind(username)
            .fetch_optional(&mut *conn)
            .await
            .map_err(db_error)?;
        let Some(user_id) = user_id else {
            unknown.push(username.clone());
            continue;
        };
        let inserted = sqlx::query(
            "INSERT INTO group_members (group_id, user_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        )
        .bind(group_id)
        .bind(user_id)
        .execute(&mut *conn)
        .await
        .map_err(db_error)?;
        if inserted.rows_affected() == 1 {
            added.push(username.clone());
        } else {
            already_members.push(username.clone());
        }
    }
    let members = load_members(conn, group_id).await?;
    Ok(AddMembersResponse {
        added,
        already_members,
        unknown,
        members,
    })
}

/// Normalizuje listę loginów (jak przy tworzeniu kont), usuwa duplikaty i puste wpisy.
pub fn parse_usernames(raw: &[String]) -> Result<Vec<String>, ApiError> {
    let mut names = Vec::new();
    for entry in raw.iter().filter(|s| !s.trim().is_empty()) {
        let name = normalize_username(entry).ok_or_else(|| {
            api_error(
                StatusCode::BAD_REQUEST,
                &format!("Nieprawidłowy login „{}”", entry.trim()),
            )
        })?;
        if !names.contains(&name) {
            names.push(name);
        }
    }
    if names.is_empty() || names.len() > MAX_USERNAMES_PER_REQUEST {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            &format!("Podaj od 1 do {MAX_USERNAMES_PER_REQUEST} loginów"),
        ));
    }
    Ok(names)
}

async fn add_members(
    State(state): State<AppState>,
    Path(group_id): Path<i32>,
    Json(req): Json<AddMembersRequest>,
) -> Result<Json<AddMembersResponse>, ApiError> {
    let names = parse_usernames(&req.usernames)?;
    let mut tx = state.db.begin().await.map_err(db_error)?;
    let result = add_usernames_to_group(&mut tx, group_id, &names).await?;
    tx.commit().await.map_err(db_error)?;
    info!(group_id, added = result.added.len(), "Dodano członków grupy");
    Ok(Json(result))
}

async fn remove_member(
    State(state): State<AppState>,
    Path((group_id, user_id)): Path<(i32, i32)>,
) -> Result<StatusCode, ApiError> {
    let removed = sqlx::query("DELETE FROM group_members WHERE group_id = $1 AND user_id = $2")
        .bind(group_id)
        .bind(user_id)
        .execute(&state.db)
        .await
        .map_err(db_error)?
        .rows_affected();
    if removed == 0 {
        return Err(api_error(
            StatusCode::NOT_FOUND,
            "Ten użytkownik nie należy do grupy",
        ));
    }
    info!(group_id, user_id, "Usunięto członka grupy");
    Ok(StatusCode::NO_CONTENT)
}
