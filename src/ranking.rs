use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::api::{api_error, ApiError, AppState};
use crate::auth::CurrentUser;

pub fn routes() -> Router<AppState> {
    Router::new().route("/groups/:slug/ranking", get(ranking).put(save_preferences))
}

#[derive(Default, Deserialize, Serialize, sqlx::FromRow)]
struct Preferences {
    hide_username: bool,
    hide_points: bool,
}

#[derive(Deserialize)]
struct Filter {
    category_id: Option<i32>,
}

#[derive(Serialize, sqlx::FromRow)]
struct Entry {
    place: i64,
    username: Option<String>,
    total: Option<i64>,
    scores: Option<serde_json::Value>,
}

#[derive(Serialize)]
struct Ranking {
    entries: Vec<Entry>,
    preferences: Option<Preferences>,
}

fn db_error(err: sqlx::Error) -> ApiError {
    tracing::error!(error = %err, "Błąd rankingu grupy");
    api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd rankingu grupy")
}

async fn visible_group(db: &PgPool, slug: &str, user: Option<&CurrentUser>) -> Result<i32, ApiError> {
    sqlx::query_scalar("SELECT id FROM groups WHERE slug = $1 AND ($2 OR can_view_group(id, $3))")
        .bind(slug)
        .bind(user.is_some_and(|u| u.is_admin))
        .bind(user.map(|u| u.id))
        .fetch_optional(db)
        .await
        .map_err(db_error)?
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Nie znaleziono grupy"))
}

async fn ranking(
    State(state): State<AppState>,
    user: Option<CurrentUser>,
    Path(slug): Path<String>,
    Query(filter): Query<Filter>,
) -> Result<Json<Ranking>, ApiError> {
    let group_id = visible_group(&state.db, &slug, user.as_ref()).await?;
    let entries = sqlx::query_as::<_, Entry>(
        r#"
        WITH participants AS (
            SELECT user_id FROM group_members WHERE group_id = $1
            UNION
            SELECT user_id FROM submissions WHERE group_id = $1 AND user_id IS NOT NULL
        ), best AS (
            SELECT s.user_id, s.problem_id, MAX(s.score) AS points
            FROM submissions s
            JOIN group_problems gp ON gp.group_id = s.group_id AND gp.problem_id = s.problem_id
            WHERE s.group_id = $1 AND s.user_id IS NOT NULL AND s.score IS NOT NULL
              AND ($2::int IS NULL OR gp.category_id = $2)
            GROUP BY s.user_id, s.problem_id
        ), totals AS (
            SELECT p.user_id, COALESCE(SUM(b.points), 0) AS total,
                   COALESCE(jsonb_object_agg(b.problem_id, b.points)
                       FILTER (WHERE b.problem_id IS NOT NULL), '{}') AS scores
            FROM participants p LEFT JOIN best b USING (user_id)
            GROUP BY p.user_id
        )
        SELECT RANK() OVER (ORDER BY t.total DESC) AS place,
               CASE WHEN NOT COALESCE(pref.hide_username, FALSE) THEN u.username END AS username,
               CASE WHEN NOT COALESCE(pref.hide_points, FALSE) THEN t.total END AS total,
               CASE WHEN NOT COALESCE(pref.hide_points, FALSE) THEN t.scores END AS scores
        FROM totals t JOIN users u ON u.id = t.user_id
        LEFT JOIN group_ranking_preferences pref ON pref.group_id = $1 AND pref.user_id = t.user_id
        ORDER BY t.total DESC, t.user_id
        "#,
    )
    .bind(group_id)
    .bind(filter.category_id)
    .fetch_all(&state.db)
    .await
    .map_err(db_error)?;

    let preferences = if let Some(user) = user {
        Some(sqlx::query_as::<_, Preferences>(
            "SELECT hide_username, hide_points FROM group_ranking_preferences WHERE group_id = $1 AND user_id = $2",
        )
        .bind(group_id)
        .bind(user.id)
        .fetch_optional(&state.db)
        .await
        .map_err(db_error)?
        .unwrap_or_default())
    } else {
        None
    };
    Ok(Json(Ranking { entries, preferences }))
}

async fn save_preferences(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(slug): Path<String>,
    Json(pref): Json<Preferences>,
) -> Result<StatusCode, ApiError> {
    let group_id = visible_group(&state.db, &slug, Some(&user)).await?;
    sqlx::query(
        "INSERT INTO group_ranking_preferences (group_id, user_id, hide_username, hide_points)
         VALUES ($1, $2, $3, $4) ON CONFLICT (group_id, user_id) DO UPDATE
         SET hide_username = EXCLUDED.hide_username, hide_points = EXCLUDED.hide_points",
    )
    .bind(group_id)
    .bind(user.id)
    .bind(pref.hide_username)
    .bind(pref.hide_points)
    .execute(&state.db)
    .await
    .map_err(db_error)?;
    Ok(StatusCode::NO_CONTENT)
}
