//! Ręczne zarządzanie testami i grupami zadania (bez paczki `.zip`).
//! Trasy są montowane w `admin_routes`, więc wymagają roli administratora.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::{DefaultBodyLimit, Multipart, Path, State};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use tokio::fs;
use tracing::{error, info, warn};

use crate::admin::{MAX_PROBLEM_SCORE, MAX_SINGLE_UNPACKED_BYTES};
use crate::api::{api_error, ApiError, AppState};
use crate::models::TestGroupDto;
use crate::sandbox::{read_verified_problem_file, resolve_safe_problem_path};

/// Większych plików nie edytujemy w przeglądarce — tylko podmiana plikiem i pobranie.
const MAX_EDITABLE_BYTES: u64 = 256 * 1024;
const MAX_TESTS_PER_PROBLEM: i64 = 1000;

pub fn test_admin_routes() -> Router<AppState> {
    Router::new()
        .route(
            "/problems/:problem_id/tests",
            get(list_tests)
                .post(create_test)
                .layer(DefaultBodyLimit::max(2 * MAX_SINGLE_UNPACKED_BYTES + 1024 * 1024)),
        )
        .route(
            "/problems/:problem_id/tests/:test_id",
            delete(delete_test)
                .patch(update_test)
                .layer(DefaultBodyLimit::max(2 * MAX_SINGLE_UNPACKED_BYTES + 1024 * 1024)),
        )
        .route("/problems/:problem_id/tests/:test_id/content", get(test_content))
        .route("/problems/:problem_id/tests/:test_id/download/:kind", get(download_test_file))
        .route("/problems/:problem_id/groups", post(create_group))
        .route(
            "/problems/:problem_id/groups/:group_id",
            delete(delete_group).patch(update_group),
        )
}

#[derive(Serialize, sqlx::FromRow)]
pub struct AdminTestDto {
    id: i64,
    ordinal: i32,
    name: String,
    group_number: i32,
    is_sample: bool,
    #[sqlx(skip)]
    input_size: Option<u64>,
    #[sqlx(skip)]
    output_size: Option<u64>,
    #[serde(skip)]
    input_path: String,
    #[serde(skip)]
    expected_output_path: String,
}

#[derive(Serialize)]
pub struct ProblemTestsDto {
    groups: Vec<TestGroupDto>,
    tests: Vec<AdminTestDto>,
}

fn db_error(err: sqlx::Error) -> ApiError {
    error!(error = %err, "Błąd bazy danych przy zarządzaniu testami");
    api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd bazy danych")
}

fn bad_request(msg: &str) -> ApiError {
    api_error(StatusCode::BAD_REQUEST, msg)
}

fn problem_file(state: &AppState, rel: &str) -> Result<PathBuf, ApiError> {
    resolve_safe_problem_path(&state.problems_dir, rel).map_err(|err| {
        error!(error = %err, "Niebezpieczna ścieżka pliku testu");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nieprawidłowa ścieżka pliku testu")
    })
}

/// Unikalna nazwa pliku: nowa zawartość nigdy nie nadpisuje pliku, który worker może właśnie czytać.
fn fresh_rel_path(problem_id: i32, test_id: i64, ext: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("{problem_id}/t{test_id}-{nanos}.{ext}")
}

async fn load_tests(
    conn: &mut PgConnection,
    state: &AppState,
    problem_id: i32,
) -> Result<ProblemTestsDto, ApiError> {
    let groups = sqlx::query_as::<_, TestGroupDto>(
        r#"
        SELECT tg.id, tg.number, tg.name, tg.points,
               (SELECT COUNT(*) FROM test_cases tc WHERE tc.group_id = tg.id) AS test_count
        FROM test_groups tg WHERE tg.problem_id = $1 ORDER BY tg.number
        "#,
    )
    .bind(problem_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_error)?;

    let mut tests = sqlx::query_as::<_, AdminTestDto>(
        r#"
        SELECT tc.id, tc.ordinal, tc.name, tg.number AS group_number, tc.is_sample,
               tc.input_path, tc.expected_output_path
        FROM test_cases tc JOIN test_groups tg ON tg.id = tc.group_id
        WHERE tc.problem_id = $1 ORDER BY tc.ordinal
        "#,
    )
    .bind(problem_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_error)?;

    for t in &mut tests {
        t.input_size = file_size(state, &t.input_path).await;
        t.output_size = file_size(state, &t.expected_output_path).await;
    }
    Ok(ProblemTestsDto { groups, tests })
}

async fn file_size(state: &AppState, rel: &str) -> Option<u64> {
    let path = problem_file(state, rel).ok()?;
    fs::metadata(path).await.ok().map(|m| m.len())
}

async fn ensure_problem(conn: &mut PgConnection, problem_id: i32) -> Result<(), ApiError> {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM problems WHERE id = $1)")
        .bind(problem_id)
        .fetch_one(&mut *conn)
        .await
        .map_err(db_error)?;
    if exists {
        Ok(())
    } else {
        Err(api_error(StatusCode::NOT_FOUND, "Nie znaleziono zadania"))
    }
}

/// Numeracja testów 1..n wg (numer grupy, dotychczasowa kolejność) i przeliczenie wyników starych zgłoszeń.
async fn renumber_and_rescore(conn: &mut PgConnection, problem_id: i32) -> Result<(), ApiError> {
    // Przesunięcie zamiast od razu nowych numerów: unikalność (problem_id, ordinal) i CHECK (ordinal > 0).
    // Nazwy z paczek sprzed tej zmiany zawierały numer testu („4 (abc2a)”), który po renumeracji byłby mylący.
    sqlx::query(
        r#"UPDATE test_cases SET name = regexp_replace(name, '^\d+ \((.*)\)$', '\1')
           WHERE problem_id = $1 AND name ~ '^\d+ \(.*\)$'"#,
    )
    .bind(problem_id)
    .execute(&mut *conn)
    .await
    .map_err(db_error)?;
    sqlx::query("UPDATE test_cases SET ordinal = ordinal + 1000000 WHERE problem_id = $1")
        .bind(problem_id)
        .execute(&mut *conn)
        .await
        .map_err(db_error)?;
    sqlx::query(
        r#"
        UPDATE test_cases tc SET ordinal = r.rn
        FROM (
            SELECT t.id, ROW_NUMBER() OVER (ORDER BY tg.number, t.ordinal)::int4 AS rn
            FROM test_cases t JOIN test_groups tg ON tg.id = t.group_id
            WHERE t.problem_id = $1
        ) r
        WHERE tc.id = r.id
        "#,
    )
    .bind(problem_id)
    .execute(&mut *conn)
    .await
    .map_err(db_error)?;
    crate::scoring::rescore_problem(conn, problem_id)
        .await
        .map_err(|err| {
            error!(problem_id, error = %err, "Błąd przeliczania wyników po zmianie testów");
            api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się przeliczyć wyników")
        })?;
    Ok(())
}

async fn list_tests(
    State(state): State<AppState>,
    Path(problem_id): Path<i32>,
) -> Result<Json<ProblemTestsDto>, ApiError> {
    let mut conn = state.db.acquire().await.map_err(db_error)?;
    ensure_problem(&mut conn, problem_id).await?;
    Ok(Json(load_tests(&mut conn, &state, problem_id).await?))
}

// ---------------------------------------------------------------- dodawanie / edycja testu

#[derive(Default)]
struct TestForm {
    name: Option<String>,
    group_number: Option<i32>,
    is_sample: Option<bool>,
    input: Option<Vec<u8>>,
    output: Option<Vec<u8>>,
}

async fn read_test_form(mut multipart: Multipart) -> Result<TestForm, ApiError> {
    let mut form = TestForm::default();
    while let Some(field) = multipart.next_field().await.map_err(|err| {
        warn!(error = %err, "Błąd odczytu formularza testu");
        bad_request("Nieprawidłowy formularz lub przekroczony rozmiar pliku (maks. 64 MiB)")
    })? {
        let name = field.name().unwrap_or("").to_string();
        let bytes = field
            .bytes()
            .await
            .map_err(|_| bad_request("Nie udało się odczytać pola formularza"))?;
        let text = || String::from_utf8(bytes.to_vec()).map_err(|_| bad_request("Niepoprawny tekst UTF-8"));
        match name.as_str() {
            "input" | "output" => {
                if bytes.len() > MAX_SINGLE_UNPACKED_BYTES {
                    return Err(api_error(
                        StatusCode::PAYLOAD_TOO_LARGE,
                        "Plik testu przekracza 64 MiB",
                    ));
                }
                if name == "input" {
                    form.input = Some(bytes.to_vec());
                } else {
                    form.output = Some(bytes.to_vec());
                }
            }
            "name" => {
                let value = text()?.trim().to_string();
                if value.chars().count() > 100 || value.contains('\0') {
                    return Err(bad_request("Nazwa testu może mieć maks. 100 znaków"));
                }
                form.name = Some(value);
            }
            "group_number" => {
                form.group_number = Some(
                    text()?
                        .trim()
                        .parse()
                        .map_err(|_| bad_request("Numer grupy musi być liczbą"))?,
                );
            }
            "is_sample" => form.is_sample = Some(matches!(text()?.trim(), "true" | "1" | "on")),
            _ => {}
        }
    }
    Ok(form)
}

async fn group_id_for(
    conn: &mut PgConnection,
    problem_id: i32,
    number: i32,
) -> Result<i64, ApiError> {
    sqlx::query_scalar("SELECT id FROM test_groups WHERE problem_id = $1 AND number = $2")
        .bind(problem_id)
        .bind(number)
        .fetch_optional(&mut *conn)
        .await
        .map_err(db_error)?
        .ok_or_else(|| bad_request("Wybrana grupa nie istnieje — najpierw ją utwórz"))
}

async fn write_new_file(state: &AppState, rel: &str, bytes: &[u8]) -> Result<(), ApiError> {
    let path = problem_file(state, rel)?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).await.map_err(|err| {
            error!(error = %err, "Błąd tworzenia katalogu zadania");
            api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się zapisać pliku testu")
        })?;
    }
    fs::write(&path, bytes).await.map_err(|err| {
        error!(error = %err, path = %path.display(), "Błąd zapisu pliku testu");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się zapisać pliku testu")
    })
}

async fn remove_files(state: &AppState, rels: &[String]) {
    for rel in rels {
        if let Ok(path) = problem_file(state, rel) {
            if let Err(err) = fs::remove_file(&path).await {
                warn!(error = %err, path = %path.display(), "Nie udało się usunąć starego pliku testu");
            }
        }
    }
}

async fn create_test(
    State(state): State<AppState>,
    Path(problem_id): Path<i32>,
    multipart: Multipart,
) -> Result<(StatusCode, Json<ProblemTestsDto>), ApiError> {
    let form = read_test_form(multipart).await?;
    let (Some(input), Some(output)) = (form.input, form.output) else {
        return Err(bad_request("Podaj wejście i oczekiwane wyjście testu"));
    };
    let group_number = form.group_number.ok_or_else(|| bad_request("Wybierz grupę testu"))?;

    let mut tx = state.db.begin().await.map_err(db_error)?;
    ensure_problem(&mut tx, problem_id).await?;
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM test_cases WHERE problem_id = $1")
        .bind(problem_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_error)?;
    if count >= MAX_TESTS_PER_PROBLEM {
        return Err(bad_request(&format!(
            "Zadanie może mieć maks. {MAX_TESTS_PER_PROBLEM} testów"
        )));
    }
    let group_id = group_id_for(&mut tx, problem_id, group_number).await?;
    let test_id: i64 = sqlx::query_scalar("SELECT nextval(pg_get_serial_sequence('test_cases', 'id'))")
        .fetch_one(&mut *tx)
        .await
        .map_err(db_error)?;
    let in_rel = fresh_rel_path(problem_id, test_id, "in");
    let out_rel = fresh_rel_path(problem_id, test_id, "out");
    write_new_file(&state, &in_rel, &input).await?;
    let written = [in_rel.clone(), out_rel.clone()];

    let result = async {
        write_new_file(&state, &out_rel, &output).await?;
        let name = form
            .name
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| format!("test {}", count + 1));
        sqlx::query(
            r#"
            INSERT INTO test_cases (id, problem_id, ordinal, name, input_path, expected_output_path, is_sample, group_id)
            VALUES ($1, $2, (SELECT COALESCE(MAX(ordinal), 0) + 1 FROM test_cases WHERE problem_id = $2), $3, $4, $5, $6, $7)
            "#,
        )
        .bind(test_id)
        .bind(problem_id)
        .bind(&name)
        .bind(&in_rel)
        .bind(&out_rel)
        .bind(form.is_sample.unwrap_or(group_number == 0))
        .bind(group_id)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
        renumber_and_rescore(&mut tx, problem_id).await?;
        tx.commit().await.map_err(db_error)
    }
    .await;
    if let Err(err) = result {
        remove_files(&state, &written).await;
        return Err(err);
    }

    info!(problem_id, test_id, "Dodano ręcznie test");
    let mut conn = state.db.acquire().await.map_err(db_error)?;
    Ok((StatusCode::CREATED, Json(load_tests(&mut conn, &state, problem_id).await?)))
}

async fn update_test(
    State(state): State<AppState>,
    Path((problem_id, test_id)): Path<(i32, i64)>,
    multipart: Multipart,
) -> Result<Json<ProblemTestsDto>, ApiError> {
    let form = read_test_form(multipart).await?;
    let mut tx = state.db.begin().await.map_err(db_error)?;
    let current: Option<(String, String)> = sqlx::query_as(
        "SELECT input_path, expected_output_path FROM test_cases WHERE id = $1 AND problem_id = $2 FOR UPDATE",
    )
    .bind(test_id)
    .bind(problem_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db_error)?;
    let Some((old_in, old_out)) = current else {
        return Err(api_error(StatusCode::NOT_FOUND, "Nie znaleziono testu"));
    };

    let group_id = match form.group_number {
        Some(n) => Some(group_id_for(&mut tx, problem_id, n).await?),
        None => None,
    };

    let mut written = Vec::new();
    let mut replaced = Vec::new();
    let mut new_in = None;
    let mut new_out = None;
    let result = async {
        if let Some(bytes) = &form.input {
            let rel = fresh_rel_path(problem_id, test_id, "in");
            write_new_file(&state, &rel, bytes).await?;
            written.push(rel.clone());
            replaced.push(old_in.clone());
            new_in = Some(rel);
        }
        if let Some(bytes) = &form.output {
            let rel = fresh_rel_path(problem_id, test_id, "out");
            write_new_file(&state, &rel, bytes).await?;
            written.push(rel.clone());
            replaced.push(old_out.clone());
            new_out = Some(rel);
        }
        sqlx::query(
            r#"
            UPDATE test_cases
            SET name = COALESCE(NULLIF($3, ''), name),
                group_id = COALESCE($4, group_id),
                is_sample = COALESCE($5, is_sample),
                input_path = COALESCE($6, input_path),
                expected_output_path = COALESCE($7, expected_output_path)
            WHERE id = $1 AND problem_id = $2
            "#,
        )
        .bind(test_id)
        .bind(problem_id)
        .bind(form.name.as_deref())
        .bind(group_id)
        .bind(form.is_sample)
        .bind(new_in.as_deref())
        .bind(new_out.as_deref())
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
        renumber_and_rescore(&mut tx, problem_id).await?;
        tx.commit().await.map_err(db_error)
    }
    .await;
    if let Err(err) = result {
        remove_files(&state, &written).await;
        return Err(err);
    }
    remove_files(&state, &replaced).await;

    info!(problem_id, test_id, "Zaktualizowano test");
    let mut conn = state.db.acquire().await.map_err(db_error)?;
    Ok(Json(load_tests(&mut conn, &state, problem_id).await?))
}

async fn delete_test(
    State(state): State<AppState>,
    Path((problem_id, test_id)): Path<(i32, i64)>,
) -> Result<Json<ProblemTestsDto>, ApiError> {
    let mut tx = state.db.begin().await.map_err(db_error)?;
    let removed: Option<(String, String)> = sqlx::query_as(
        "DELETE FROM test_cases WHERE id = $1 AND problem_id = $2 RETURNING input_path, expected_output_path",
    )
    .bind(test_id)
    .bind(problem_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db_error)?;
    let Some((in_rel, out_rel)) = removed else {
        return Err(api_error(StatusCode::NOT_FOUND, "Nie znaleziono testu"));
    };
    renumber_and_rescore(&mut tx, problem_id).await?;
    tx.commit().await.map_err(db_error)?;
    remove_files(&state, &[in_rel, out_rel]).await;

    info!(problem_id, test_id, "Usunięto test");
    let mut conn = state.db.acquire().await.map_err(db_error)?;
    Ok(Json(load_tests(&mut conn, &state, problem_id).await?))
}

// ---------------------------------------------------------------- podgląd i pobieranie

#[derive(Serialize)]
struct TestContentDto {
    /// `None`, gdy plik jest za duży do edycji w przeglądarce albo nie jest tekstem UTF-8.
    input: Option<String>,
    output: Option<String>,
}

async fn test_paths(state: &AppState, problem_id: i32, test_id: i64) -> Result<(String, String), ApiError> {
    sqlx::query_as("SELECT input_path, expected_output_path FROM test_cases WHERE id = $1 AND problem_id = $2")
        .bind(test_id)
        .bind(problem_id)
        .fetch_optional(&state.db)
        .await
        .map_err(db_error)?
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Nie znaleziono testu"))
}

async fn read_editable(state: &AppState, rel: &str) -> Option<String> {
    let bytes = read_verified_problem_file(&state.problems_dir, rel, MAX_EDITABLE_BYTES as usize)
        .await
        .ok()?;
    String::from_utf8(bytes).ok()
}

async fn test_content(
    State(state): State<AppState>,
    Path((problem_id, test_id)): Path<(i32, i64)>,
) -> Result<Json<TestContentDto>, ApiError> {
    let (in_rel, out_rel) = test_paths(&state, problem_id, test_id).await?;
    Ok(Json(TestContentDto {
        input: read_editable(&state, &in_rel).await,
        output: read_editable(&state, &out_rel).await,
    }))
}

#[derive(Deserialize)]
struct DownloadPath {
    problem_id: i32,
    test_id: i64,
    kind: String,
}

async fn download_test_file(
    State(state): State<AppState>,
    Path(p): Path<DownloadPath>,
) -> Result<Response, ApiError> {
    let (in_rel, out_rel) = test_paths(&state, p.problem_id, p.test_id).await?;
    let (rel, ext) = match p.kind.as_str() {
        "in" => (in_rel, "in"),
        "out" => (out_rel, "out"),
        _ => return Err(api_error(StatusCode::NOT_FOUND, "Nieznany rodzaj pliku")),
    };
    let bytes = read_verified_problem_file(&state.problems_dir, &rel, MAX_SINGLE_UNPACKED_BYTES)
        .await
        .map_err(|err| {
            error!(error = %err, "Błąd odczytu pliku testu");
            api_error(StatusCode::NOT_FOUND, "Brak pliku testu na dysku")
        })?;
    let disposition = format!("attachment; filename=\"test-{}-{}.{ext}\"", p.problem_id, p.test_id);
    Ok((
        [
            (CONTENT_TYPE, "application/octet-stream".to_string()),
            (CONTENT_DISPOSITION, disposition),
        ],
        bytes,
    )
        .into_response())
}

// ---------------------------------------------------------------- grupy

#[derive(Deserialize)]
struct CreateGroupRequest {
    number: i32,
    #[serde(default)]
    name: String,
    #[serde(default)]
    points: i32,
}

async fn create_group(
    State(state): State<AppState>,
    Path(problem_id): Path<i32>,
    Json(req): Json<CreateGroupRequest>,
) -> Result<(StatusCode, Json<ProblemTestsDto>), ApiError> {
    if !(0..=100_000).contains(&req.number) {
        return Err(bad_request("Numer grupy musi mieścić się w przedziale 0..100000"));
    }
    if !(0..=MAX_PROBLEM_SCORE).contains(&req.points) {
        return Err(bad_request("Nieprawidłowa liczba punktów grupy"));
    }
    let name = req.name.trim();
    if name.chars().count() > 100 || name.contains('\0') {
        return Err(bad_request("Nazwa grupy może mieć maks. 100 znaków"));
    }
    let mut tx = state.db.begin().await.map_err(db_error)?;
    ensure_problem(&mut tx, problem_id).await?;
    let inserted = sqlx::query(
        "INSERT INTO test_groups (problem_id, number, name, points) VALUES ($1, $2, $3, $4) ON CONFLICT (problem_id, number) DO NOTHING",
    )
    .bind(problem_id)
    .bind(req.number)
    .bind(name)
    .bind(req.points)
    .execute(&mut *tx)
    .await
    .map_err(db_error)?;
    if inserted.rows_affected() == 0 {
        return Err(api_error(StatusCode::CONFLICT, "Grupa o tym numerze już istnieje"));
    }
    crate::scoring::rescore_problem(&mut tx, problem_id)
        .await
        .map_err(|err| {
            error!(problem_id, error = %err, "Błąd przeliczania wyników");
            api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się przeliczyć wyników")
        })?;
    tx.commit().await.map_err(db_error)?;
    let mut conn = state.db.acquire().await.map_err(db_error)?;
    Ok((StatusCode::CREATED, Json(load_tests(&mut conn, &state, problem_id).await?)))
}

#[derive(Deserialize)]
struct UpdateGroupRequest {
    #[serde(default)]
    name: String,
    points: i32,
}

/// Zmiana nazwy i punktów istniejącej grupy testów; wyniki starych zgłoszeń są przeliczane.
async fn update_group(
    State(state): State<AppState>,
    Path((problem_id, group_id)): Path<(i32, i64)>,
    Json(req): Json<UpdateGroupRequest>,
) -> Result<Json<ProblemTestsDto>, ApiError> {
    if !(0..=MAX_PROBLEM_SCORE).contains(&req.points) {
        return Err(bad_request("Nieprawidłowa liczba punktów grupy"));
    }
    let name = req.name.trim();
    if name.chars().count() > 100 || name.contains('\0') {
        return Err(bad_request("Nazwa grupy może mieć maks. 100 znaków"));
    }
    let mut tx = state.db.begin().await.map_err(db_error)?;
    // Zwraca stare punkty (podzapytanie widzi wiersz sprzed UPDATE).
    let old_points: Option<i32> = sqlx::query_scalar(
        r#"UPDATE test_groups tg SET name = $3, points = $4
           FROM (SELECT id, points FROM test_groups WHERE id = $1) old
           WHERE tg.id = old.id AND tg.problem_id = $2
           RETURNING old.points"#,
    )
    .bind(group_id)
    .bind(problem_id)
    .bind(name)
    .bind(req.points)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db_error)?;
    let Some(old_points) = old_points else {
        return Err(api_error(StatusCode::NOT_FOUND, "Nie znaleziono grupy"));
    };
    // Sama zmiana nazwy nie wpływa na wyniki.
    if old_points != req.points {
        crate::scoring::rescore_problem(&mut tx, problem_id)
            .await
            .map_err(|err| {
                error!(problem_id, error = %err, "Błąd przeliczania wyników");
                api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się przeliczyć wyników")
            })?;
    }
    tx.commit().await.map_err(db_error)?;
    let mut conn = state.db.acquire().await.map_err(db_error)?;
    Ok(Json(load_tests(&mut conn, &state, problem_id).await?))
}

async fn delete_group(
    State(state): State<AppState>,
    Path((problem_id, group_id)): Path<(i32, i64)>,
) -> Result<Json<ProblemTestsDto>, ApiError> {
    let mut tx = state.db.begin().await.map_err(db_error)?;
    let has_tests: Option<bool> = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM test_cases WHERE group_id = tg.id) FROM test_groups tg WHERE tg.id = $1 AND tg.problem_id = $2",
    )
    .bind(group_id)
    .bind(problem_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db_error)?;
    match has_tests {
        None => return Err(api_error(StatusCode::NOT_FOUND, "Nie znaleziono grupy")),
        Some(true) => {
            return Err(api_error(
                StatusCode::CONFLICT,
                "Grupa zawiera testy — najpierw je usuń lub przenieś",
            ))
        }
        Some(false) => {}
    }
    sqlx::query("DELETE FROM test_groups WHERE id = $1")
        .bind(group_id)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    crate::scoring::rescore_problem(&mut tx, problem_id)
        .await
        .map_err(|err| {
            error!(problem_id, error = %err, "Błąd przeliczania wyników");
            api_error(StatusCode::INTERNAL_SERVER_ERROR, "Nie udało się przeliczyć wyników")
        })?;
    tx.commit().await.map_err(db_error)?;
    let mut conn = state.db.acquire().await.map_err(db_error)?;
    Ok(Json(load_tests(&mut conn, &state, problem_id).await?))
}
