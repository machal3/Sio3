//! Konta użytkowników: hasła argon2id, sesje w ciasteczku `pw_session` (w bazie tylko SHA-256 tokenu).

use argon2::password_hash::rand_core::{OsRng, RngCore};
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::async_trait;
use axum::extract::{ConnectInfo, FromRequestParts, Path, Request, State};
use axum::http::header::{COOKIE, SET_COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;
use tracing::{error, info, warn};

use crate::api::{api_error, ApiError, AppState};

/// Prefiks `__Host-` (wymaga HTTPS) blokuje nadpisanie ciasteczka z sąsiedniej subdomeny.
const SESSION_COOKIE_SECURE: &str = "__Host-pw_session";
const SESSION_COOKIE_PLAIN: &str = "pw_session";
/// Krótka sesja: komputery w laboratoriach są współdzielone.
const SESSION_HOURS: i32 = 12;
const MIN_PASSWORD_LEN: usize = 12;
/// Maksymalna długość hasła w bajtach — chroni przed DoS kryptograficznym (wielomegabajtowe wejście do Argon2).
const MAX_PASSWORD_BYTES: usize = 256;
/// Maksymalna liczba równoczesnych sesji jednego użytkownika (starsze są automatycznie wygaszane).
const MAX_SESSIONS_PER_USER: i64 = 10;
/// Każde hashowanie argon2 zajmuje ~19 MiB RAM — ograniczamy równoległość, żeby zalew logowań nie wyczerpał pamięci.
const MAX_CONCURRENT_HASHES: usize = 4;
const HASH_QUEUE_TIMEOUT: Duration = Duration::from_secs(5);

/// Ochrona brute-force oparta o `(IP, konto)` oraz globalnie `IP`:
/// - zapobiega zablokowaniu konta administratora/ćwiczeniowca przez złośliwego studenta z innego IP,
/// - działa identycznie dla istniejących i nieistniejących loginów (brak enumeracji ról / kont przez HTTP 429).
const ACCOUNT_IP_MAX_FAILURES: u32 = 10;
const ACCOUNT_IP_LOCKOUT_WINDOW: Duration = Duration::from_secs(15 * 60);
const IP_MAX_FAILURES: u32 = 30;
const IP_LOCKOUT_WINDOW: Duration = Duration::from_secs(5 * 60);
const MAX_RATE_LIMIT_ENTRIES: usize = 8192;

const MAX_USERS_PER_BATCH: usize = 500;
/// Bez znaków łatwych do pomylenia (0/O, 1/l/I) — hasła są przepisywane z kartki.
const PASSWORD_ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyzABCDEFGHJKMNPQRSTUVWXYZ23456789";
const GENERATED_PASSWORD_LEN: usize = 12;

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct CurrentUser {
    pub id: i32,
    pub username: String,
    pub is_admin: bool,
    /// Ćwiczeniowiec: zarządza własnymi grupami i zadaniami, ale nie kontami użytkowników.
    pub is_instructor: bool,
}

pub fn is_admin(user: &Option<CurrentUser>) -> bool {
    user.as_ref().is_some_and(|u| u.is_admin)
}

// ---------------------------------------------------------------- hasła i tokeny

pub fn hash_password(password: &str) -> anyhow::Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| anyhow::anyhow!("Błąd hashowania hasła: {e}"))
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash)
        .map(|parsed| {
            Argon2::default()
                .verify_password(password.as_bytes(), &parsed)
                .is_ok()
        })
        .unwrap_or(false)
}

/// Hash do porównania przy nieistniejącym loginie, żeby czas odpowiedzi nie zdradzał, które loginy istnieją.
fn dummy_hash() -> &'static str {
    static DUMMY: OnceLock<String> = OnceLock::new();
    DUMMY.get_or_init(|| hash_password(&generate_password()).expect("argon2 z domyślnymi parametrami"))
}

pub fn generate_password() -> String {
    // Odrzucamy bajty >= 216 (= 4 * 54), żeby rozkład znaków był równomierny.
    let limit = (256 / PASSWORD_ALPHABET.len() * PASSWORD_ALPHABET.len()) as u8;
    let mut out = String::with_capacity(GENERATED_PASSWORD_LEN);
    let mut buf = [0u8; 32];
    while out.len() < GENERATED_PASSWORD_LEN {
        OsRng.fill_bytes(&mut buf);
        for &b in buf.iter().filter(|&&b| b < limit) {
            if out.len() == GENERATED_PASSWORD_LEN {
                break;
            }
            out.push(PASSWORD_ALPHABET[b as usize % PASSWORD_ALPHABET.len()] as char);
        }
    }
    out
}

fn new_session_token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

fn cookie_name(state: &AppState) -> &'static str {
    if state.cookie_secure {
        SESSION_COOKIE_SECURE
    } else {
        SESSION_COOKIE_PLAIN
    }
}

fn session_token<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|pair| pair.trim().strip_prefix(name)?.strip_prefix('='))
        .filter(|t| !t.is_empty())
}

fn session_cookie(state: &AppState, token: &str, max_age_secs: i64) -> String {
    let secure = if state.cookie_secure { "; Secure" } else { "" };
    format!(
        "{}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age_secs}{secure}",
        cookie_name(state)
    )
}

/// Wyznacza adres IP klienta do limitowania zapytań.
/// Nagłówki `X-Real-IP` / `X-Forwarded-For` są honorowane WYŁĄCZNIE wtedy, gdy bezpośrednie połączenie TCP
/// pochodzi z zaufanego lokalnego reverse-proxy (`127.0.0.1` / `::1`) — klient zewnętrzny nie może ich podrobić.
pub fn extract_client_ip(headers: &HeaderMap, conn_info: Option<SocketAddr>) -> IpAddr {
    let Some(peer) = conn_info else {
        return IpAddr::V4(Ipv4Addr::UNSPECIFIED);
    };
    let peer_ip = peer.ip();
    if peer_ip.is_loopback() {
        if let Some(real_ip) = headers
            .get("x-real-ip")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<IpAddr>().ok())
        {
            return real_ip;
        }
        if let Some(fwd) = headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(',').next())
            .and_then(|s| s.trim().parse::<IpAddr>().ok())
        {
            return fwd;
        }
    }
    peer_ip
}

/// Ochrona CSRF: zmieniające stan żądania muszą pochodzić z tej samej domeny (origin), nie tylko z tej samej
/// witryny — `SameSite=Strict` nie chroni przed sąsiednimi subdomenami (np. inne strony w *.pw.edu.pl).
pub async fn reject_cross_site(req: Request, next: Next) -> Result<axum::response::Response, ApiError> {
    if matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS) {
        return Ok(next.run(req).await);
    }
    let headers = req.headers();
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let origin_matches_host = |origin: &str| {
        header("host").is_some_and(|host| {
            origin == format!("https://{host}") || origin == format!("http://{host}")
        })
    };

    let allowed = match (header("sec-fetch-site"), header("origin")) {
        // Jeśli przeglądarka dołączyła `Origin`, zawsze weryfikujemy go względem `Host`
        // (nawet przy `Sec-Fetch-Site: none`, np. rozszerzenia przeglądarki).
        (Some(site), Some(origin)) => {
            (site == "same-origin" || site == "none") && origin_matches_host(origin)
        }
        (Some(site), None) => site == "same-origin" || site == "none",
        (None, Some(origin)) => origin_matches_host(origin),
        // Brak obu nagłówków: klient spoza przeglądarki (curl) — nie przenosi ciasteczek ofiary.
        (None, None) => true,
    };
    if !allowed {
        return Err(api_error(
            StatusCode::FORBIDDEN,
            "Odrzucono żądanie z innej domeny",
        ));
    }
    Ok(next.run(req).await)
}

/// Dodaje nagłówki bezpieczeństwa HTTP chroniące przed XSS, Clickjackingiem i MIME-sniffingiem.
pub async fn security_headers(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let mut res = next.run(req).await;
    let headers = res.headers_mut();
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    headers.insert("x-frame-options", HeaderValue::from_static("DENY"));
    headers.insert(
        "referrer-policy",
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        "permissions-policy",
        HeaderValue::from_static("camera=(), microphone=(), geolocation=()"),
    );
    headers.insert(
        "content-security-policy",
        HeaderValue::from_static(
            "default-src 'self'; \
             script-src 'self'; \
             style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; \
             font-src 'self' data: https://fonts.gstatic.com; \
             img-src 'self' data: https:; \
             connect-src 'self'; \
             frame-ancestors 'none'; \
             base-uri 'self'; \
             form-action 'self'",
        ),
    );
    if state.cookie_secure {
        headers.insert(
            "strict-transport-security",
            HeaderValue::from_static("max-age=31536000; includeSubDomains"),
        );
    }
    res
}

/// Uruchamia argon2 w puli blokującej, maks. `MAX_CONCURRENT_HASHES` naraz; przy przeciążeniu 503.
async fn run_argon2<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, ApiError> {
    static PERMITS: Semaphore = Semaphore::const_new(MAX_CONCURRENT_HASHES);
    let busy = || {
        api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Serwer jest przeciążony, spróbuj ponownie za chwilę",
        )
    };
    let _permit = tokio::time::timeout(HASH_QUEUE_TIMEOUT, PERMITS.acquire())
        .await
        .map_err(|_| busy())?
        .map_err(|_| busy())?;
    tokio::task::spawn_blocking(f).await.map_err(|err| {
        error!(error = %err, "Zadanie argon2 przerwane");
        api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd weryfikacji hasła")
    })
}

#[derive(Default)]
struct LoginRateLimiter {
    account_ip: HashMap<(IpAddr, String), (u32, Instant)>,
    per_ip: HashMap<IpAddr, (u32, Instant)>,
}

fn login_limiter() -> &'static Mutex<LoginRateLimiter> {
    static LIMITER: OnceLock<Mutex<LoginRateLimiter>> = OnceLock::new();
    LIMITER.get_or_init(Default::default)
}

fn bounded_insert<K: Eq + std::hash::Hash + Clone>(
    map: &mut HashMap<K, (u32, Instant)>,
    window: Duration,
    key: K,
) {
    if !map.contains_key(&key) && map.len() >= MAX_RATE_LIMIT_ENTRIES {
        map.retain(|_, (_, since)| since.elapsed() < window);
        if map.len() >= MAX_RATE_LIMIT_ENTRIES {
            if let Some(oldest_key) = map
                .iter()
                .min_by_key(|(_, (_, since))| *since)
                .map(|(k, _)| k.clone())
            {
                map.remove(&oldest_key);
            }
        }
    }
    let entry = map.entry(key).or_insert((0, Instant::now()));
    if entry.1.elapsed() >= window {
        *entry = (1, Instant::now());
    } else {
        entry.0 = entry.0.saturating_add(1);
    }
}

fn is_login_rate_limited(ip: IpAddr, username_key: &str) -> bool {
    let mut guard = login_limiter().lock().unwrap_or_else(|e| e.into_inner());
    guard
        .account_ip
        .retain(|_, (_, since)| since.elapsed() < ACCOUNT_IP_LOCKOUT_WINDOW);
    guard
        .per_ip
        .retain(|_, (_, since)| since.elapsed() < IP_LOCKOUT_WINDOW);

    let ip_blocked = guard
        .per_ip
        .get(&ip)
        .is_some_and(|(count, _)| *count >= IP_MAX_FAILURES);
    let pair_blocked = guard
        .account_ip
        .get(&(ip, username_key.to_string()))
        .is_some_and(|(count, _)| *count >= ACCOUNT_IP_MAX_FAILURES);

    ip_blocked || pair_blocked
}

fn record_login_failure(ip: IpAddr, username_key: &str) {
    let mut guard = login_limiter().lock().unwrap_or_else(|e| e.into_inner());
    bounded_insert(
        &mut guard.account_ip,
        ACCOUNT_IP_LOCKOUT_WINDOW,
        (ip, username_key.to_string()),
    );
    bounded_insert(&mut guard.per_ip, IP_LOCKOUT_WINDOW, ip);
}

fn clear_login_failures_for_pair(ip: IpAddr, username_key: &str) {
    let mut guard = login_limiter().lock().unwrap_or_else(|e| e.into_inner());
    guard.account_ip.remove(&(ip, username_key.to_string()));
}

fn clear_login_failures_for_username(username: &str) {
    let mut guard = login_limiter().lock().unwrap_or_else(|e| e.into_inner());
    guard.account_ip.retain(|(_, u), _| u != username);
}

/// Loginy: małe litery, cyfry, `.`, `_`, `-` (np. numer indeksu lub login z USOS).
pub fn normalize_username(raw: &str) -> Option<String> {
    let name = raw.trim().to_lowercase();
    let valid = (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b));
    valid.then_some(name)
}

async fn hash_blocking(password: String) -> Result<String, ApiError> {
    run_argon2(move || hash_password(&password))
        .await?
        .map_err(|err| {
            error!(error = %err, "Błąd hashowania hasła");
            api_error(StatusCode::INTERNAL_SERVER_ERROR, "Błąd hashowania hasła")
        })
}

fn db_error(err: sqlx::Error, context: &str) -> ApiError {
    error!(error = %err, "{context}");
    api_error(StatusCode::INTERNAL_SERVER_ERROR, context)
}

// ---------------------------------------------------------------- ekstraktor

/// `CurrentUser` jako argument handlera = wymagane logowanie (401); `Option<CurrentUser>` = opcjonalne.
#[async_trait]
impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        if let Some(user) = parts.extensions.get::<CurrentUser>() {
            return Ok(user.clone());
        }
        let unauthorized = || api_error(StatusCode::UNAUTHORIZED, "Musisz być zalogowany");
        let token = session_token(&parts.headers, cookie_name(state)).ok_or_else(unauthorized)?;
        let user = sqlx::query_as::<_, CurrentUser>(
            r#"
            SELECT u.id, u.username, u.is_admin, u.is_instructor
            FROM sessions s JOIN users u ON u.id = s.user_id
            WHERE s.token_hash = $1 AND s.expires_at > NOW()
            "#,
        )
        .bind(token_hash(token))
        .fetch_optional(&state.db)
        .await
        .map_err(|err| db_error(err, "Błąd odczytu sesji"))?
        .ok_or_else(unauthorized)?;
        parts.extensions.insert(user.clone());
        Ok(user)
    }
}

// ---------------------------------------------------------------- /api/auth

pub fn auth_routes() -> Router<AppState> {
    Router::new()
        .route("/login", post(login))
        .route("/logout", post(logout))
        .route("/me", get(me))
}

#[derive(Deserialize)]
struct LoginRequest {
    username: String,
    password: String,
}

#[derive(sqlx::FromRow)]
struct UserWithHash {
    id: i32,
    username: String,
    is_admin: bool,
    is_instructor: bool,
    password_hash: String,
}

async fn login(
    State(state): State<AppState>,
    conn_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    Json(req): Json<LoginRequest>,
) -> Result<Response, ApiError> {
    let client_ip = extract_client_ip(&headers, conn_info.map(|c| c.0));
    let normalized = normalize_username(&req.username);
    let rate_key = normalized.as_deref().unwrap_or("_invalid_");

    // Jednolita kontrola limitu prób dla wszystkich kont — brak możliwości enumeracji kont adminów
    // oraz brak możliwości globalnego zablokowania prowadzącego z innego komputera.
    if is_login_rate_limited(client_ip, rate_key) {
        warn!(ip = %client_ip, "Zablokowano próbę logowania po przekroczeniu limitu błędnych prób");
        return Err(api_error(
            StatusCode::TOO_MANY_REQUESTS,
            "Zbyt wiele nieudanych prób logowania — spróbuj ponownie za kilka minut",
        ));
    }

    let invalid = || api_error(StatusCode::UNAUTHORIZED, "Nieprawidłowy login lub hasło");

    // Ochrona przed DoS Argon2 wielomegabajtowym hasłem (sprawdzana przed zapytaniem do bazy — stały czas).
    if req.password.len() > MAX_PASSWORD_BYTES || req.password.contains('\0') {
        record_login_failure(client_ip, rate_key);
        return Err(invalid());
    }

    let row = match &normalized {
        Some(name) => sqlx::query_as::<_, UserWithHash>(
            "SELECT id, username, is_admin, is_instructor, password_hash FROM users WHERE username = $1",
        )
        .bind(name)
        .fetch_optional(&state.db)
        .await
        .map_err(|err| db_error(err, "Błąd odczytu użytkownika"))?,
        None => None,
    };

    let hash = row.as_ref().map(|r| r.password_hash.clone());
    let password = req.password;
    let ok = run_argon2(move || match &hash {
        Some(h) => verify_password(&password, h),
        None => verify_password(&password, dummy_hash()),
    })
    .await?;

    let Some(user) = row else {
        record_login_failure(client_ip, rate_key);
        return Err(invalid());
    };
    if !ok {
        record_login_failure(client_ip, &user.username);
        return Err(invalid());
    }

    clear_login_failures_for_pair(client_ip, &user.username);

    let token = new_session_token();
    // Ograniczone czyszczenie wygasłych sesji po indeksie `idx_sessions_expires_at` + limit sesji per użytkownik.
    sqlx::query(
        r#"
        DELETE FROM sessions
        WHERE token_hash IN (
            SELECT token_hash FROM sessions WHERE expires_at < NOW() LIMIT 256
        )
        "#,
    )
    .execute(&state.db)
    .await
    .map_err(|err| db_error(err, "Błąd czyszczenia sesji"))?;

    sqlx::query(
        r#"
        DELETE FROM sessions
        WHERE user_id = $1
          AND token_hash NOT IN (
              SELECT token_hash
              FROM sessions
              WHERE user_id = $1 AND expires_at > NOW()
              ORDER BY expires_at DESC
              LIMIT $2
          )
        "#,
    )
    .bind(user.id)
    .bind(MAX_SESSIONS_PER_USER - 1)
    .execute(&state.db)
    .await
    .map_err(|err| db_error(err, "Błąd rotacji sesji użytkownika"))?;

    sqlx::query(
        "INSERT INTO sessions (token_hash, user_id, expires_at) VALUES ($1, $2, NOW() + make_interval(hours => $3))",
    )
    .bind(token_hash(&token))
    .bind(user.id)
    .bind(SESSION_HOURS)
    .execute(&state.db)
    .await
    .map_err(|err| db_error(err, "Nie udało się utworzyć sesji"))?;

    info!(user_id = user.id, "Zalogowano użytkownika");
    let cookie = session_cookie(&state, &token, i64::from(SESSION_HOURS) * 3600);
    let body = CurrentUser {
        id: user.id,
        username: user.username,
        is_admin: user.is_admin,
        is_instructor: user.is_instructor,
    };
    Ok(([(SET_COOKIE, cookie)], Json(body)).into_response())
}

async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Result<Response, ApiError> {
    if let Some(token) = session_token(&headers, cookie_name(&state)) {
        sqlx::query("DELETE FROM sessions WHERE token_hash = $1")
            .bind(token_hash(token))
            .execute(&state.db)
            .await
            .map_err(|err| db_error(err, "Błąd usuwania sesji"))?;
    }
    Ok((
        StatusCode::NO_CONTENT,
        [(SET_COOKIE, session_cookie(&state, "", 0))],
    )
        .into_response())
}

async fn me(user: Option<CurrentUser>) -> Json<Option<CurrentUser>> {
    Json(user)
}

// ---------------------------------------------------------------- /api/admin/users

/// Trasy zarządzania kontami — montowane w `admin_routes`, więc chronione przez `require_admin`.
pub fn admin_user_routes() -> Router<AppState> {
    Router::new()
        .route("/users", get(list_users).post(create_users))
        .route("/users/:user_id", delete(delete_user).patch(set_user_role))
        .route("/users/:user_id/reset-password", post(reset_password))
}

#[derive(Serialize, sqlx::FromRow)]
struct UserDto {
    id: i32,
    username: String,
    is_admin: bool,
    is_instructor: bool,
    created_at: DateTime<Utc>,
}

#[derive(Serialize)]
struct UserCredentials {
    id: i32,
    username: String,
    password: String,
}

#[derive(Deserialize)]
struct CreateUsersRequest {
    usernames: Vec<String>,
    /// Opcjonalnie: od razu dodaj wszystkie podane loginy (nowe i istniejące) do tej grupy.
    #[serde(default)]
    group_id: Option<i32>,
}

#[derive(Serialize)]
struct CreateUsersResponse {
    created: Vec<UserCredentials>,
    /// Loginy, które już istniały — ich hasła nie zostały zmienione.
    skipped: Vec<String>,
    /// Ile kont dopisano do wybranej grupy (bez tych, które już w niej były).
    #[serde(skip_serializing_if = "Option::is_none")]
    added_to_group: Option<usize>,
}

async fn list_users(State(state): State<AppState>) -> Result<Json<Vec<UserDto>>, ApiError> {
    sqlx::query_as::<_, UserDto>(
        "SELECT id, username, is_admin, is_instructor, created_at FROM users ORDER BY is_admin DESC, is_instructor DESC, username",
    )
    .fetch_all(&state.db)
    .await
    .map(Json)
    .map_err(|err| db_error(err, "Nie udało się pobrać listy użytkowników"))
}

async fn create_users(
    State(state): State<AppState>,
    Json(req): Json<CreateUsersRequest>,
) -> Result<Json<CreateUsersResponse>, ApiError> {
    let mut names = Vec::new();
    for raw in req.usernames.iter().filter(|s| !s.trim().is_empty()) {
        let Some(name) = normalize_username(raw) else {
            return Err(api_error(
                StatusCode::BAD_REQUEST,
                &format!(
                    "Nieprawidłowy login „{}” (dozwolone: a-z, 0-9, kropka, podkreślnik, myślnik; max 64 znaki)",
                    raw.trim()
                ),
            ));
        };
        if !names.contains(&name) {
            names.push(name);
        }
    }
    if names.is_empty() || names.len() > MAX_USERS_PER_BATCH {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            &format!("Podaj od 1 do {MAX_USERS_PER_BATCH} loginów"),
        ));
    }

    let mut created = Vec::new();
    let mut skipped = Vec::new();
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|err| db_error(err, "Błąd bazy danych"))?;
    for username in names.clone() {
        let password = generate_password();
        let hash = hash_blocking(password.clone()).await?;
        let id: Option<i32> = sqlx::query_scalar(
            "INSERT INTO users (username, password_hash) VALUES ($1, $2) ON CONFLICT (username) DO NOTHING RETURNING id",
        )
        .bind(&username)
        .bind(hash)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|err| db_error(err, "Nie udało się utworzyć konta"))?;
        match id {
            Some(id) => created.push(UserCredentials { id, username, password }),
            None => skipped.push(username),
        }
    }
    let added_to_group = match req.group_id {
        Some(group_id) => Some(
            crate::group_members::add_usernames_to_group(&mut tx, group_id, &names)
                .await?
                .added
                .len(),
        ),
        None => None,
    };
    tx.commit()
        .await
        .map_err(|err| db_error(err, "Nie udało się zapisać kont"))?;
    info!(created = created.len(), skipped = skipped.len(), "Utworzono konta użytkowników");
    Ok(Json(CreateUsersResponse { created, skipped, added_to_group }))
}

async fn reset_password(
    State(state): State<AppState>,
    Path(user_id): Path<i32>,
) -> Result<Json<UserCredentials>, ApiError> {
    let password = generate_password();
    let hash = hash_blocking(password.clone()).await?;
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|err| db_error(err, "Błąd bazy danych"))?;
    let username: Option<String> =
        sqlx::query_scalar("UPDATE users SET password_hash = $2 WHERE id = $1 RETURNING username")
            .bind(user_id)
            .bind(hash)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|err| db_error(err, "Nie udało się zmienić hasła"))?;
    let Some(username) = username else {
        return Err(api_error(StatusCode::NOT_FOUND, "Nie znaleziono użytkownika"));
    };
    sqlx::query("DELETE FROM sessions WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(|err| db_error(err, "Błąd usuwania sesji"))?;
    tx.commit()
        .await
        .map_err(|err| db_error(err, "Błąd bazy danych"))?;
    clear_login_failures_for_username(&username);
    info!(user_id, "Zresetowano hasło użytkownika");
    Ok(Json(UserCredentials { id: user_id, username, password }))
}

#[derive(Deserialize)]
struct SetUserRoleRequest {
    is_instructor: bool,
}

async fn set_user_role(
    State(state): State<AppState>,
    Path(user_id): Path<i32>,
    Json(req): Json<SetUserRoleRequest>,
) -> Result<Json<UserDto>, ApiError> {
    let user = sqlx::query_as::<_, UserDto>(
        "UPDATE users SET is_instructor = $2 WHERE id = $1 RETURNING id, username, is_admin, is_instructor, created_at",
    )
    .bind(user_id)
    .bind(req.is_instructor)
    .fetch_optional(&state.db)
    .await
    .map_err(|err| db_error(err, "Nie udało się zmienić roli użytkownika"))?
    .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "Nie znaleziono użytkownika"))?;
    info!(user_id, is_instructor = req.is_instructor, "Zmieniono rolę użytkownika");
    Ok(Json(user))
}

async fn delete_user(
    State(state): State<AppState>,
    admin: CurrentUser,
    Path(user_id): Path<i32>,
) -> Result<StatusCode, ApiError> {
    if admin.id == user_id {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "Nie możesz usunąć własnego konta",
        ));
    }
    let deleted = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(&state.db)
        .await
        .map_err(|err| db_error(err, "Nie udało się usunąć użytkownika"))?
        .rows_affected();
    if deleted == 0 {
        return Err(api_error(StatusCode::NOT_FOUND, "Nie znaleziono użytkownika"));
    }
    info!(user_id, "Usunięto konto użytkownika");
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- CLI

/// `pw-judge create-admin <login>`: tworzy konto admina albo ustawia nowe hasło istniejącemu i nadaje mu rolę.
pub async fn create_admin_cli(pool: &sqlx::PgPool, raw_username: &str) -> anyhow::Result<()> {
    let username = normalize_username(raw_username)
        .ok_or_else(|| anyhow::anyhow!("Nieprawidłowy login (dozwolone: a-z, 0-9, . _ -)"))?;
    eprint!("Hasło dla `{username}` (min. {MIN_PASSWORD_LEN} znaków): ");
    let password = read_line_without_echo()?;
    let password = password.trim_end_matches(['\r', '\n']);
    if password.chars().count() < MIN_PASSWORD_LEN {
        anyhow::bail!("Hasło musi mieć co najmniej {MIN_PASSWORD_LEN} znaków");
    }
    if password.len() > MAX_PASSWORD_BYTES || password.contains('\0') {
        anyhow::bail!("Hasło może mieć maksymalnie {MAX_PASSWORD_BYTES} bajtów i nie może zawierać znaku NUL");
    }
    let hash = hash_password(password)?;
    let id: i32 = sqlx::query_scalar(
        r#"
        INSERT INTO users (username, password_hash, is_admin) VALUES ($1, $2, TRUE)
        ON CONFLICT (username) DO UPDATE SET password_hash = EXCLUDED.password_hash, is_admin = TRUE
        RETURNING id
        "#,
    )
    .bind(&username)
    .bind(hash)
    .fetch_one(pool)
    .await?;
    sqlx::query("DELETE FROM sessions WHERE user_id = $1")
        .bind(id)
        .execute(pool)
        .await?;
    println!("Konto administratora `{username}` gotowe.");
    Ok(())
}

/// Czyta linię ze stdin; w terminalu wyłącza echo, żeby hasła nie było widać na ekranie.
fn read_line_without_echo() -> std::io::Result<String> {
    // SAFETY: termios jest w pełni inicjalizowane przez tcgetattr przed użyciem; fd 0 = stdin.
    let saved = unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        (libc::isatty(0) == 1 && libc::tcgetattr(0, &mut t) == 0).then_some(t)
    };
    if let Some(mut t) = saved {
        t.c_lflag &= !libc::ECHO;
        unsafe { libc::tcsetattr(0, libc::TCSANOW, &t) };
    }
    let mut line = String::new();
    let result = std::io::stdin().read_line(&mut line);
    if let Some(t) = saved {
        unsafe { libc::tcsetattr(0, libc::TCSANOW, &t) };
        eprintln!();
    }
    result.map(|_| line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_and_verifies_passwords() {
        let hash = hash_password("poprawne-haslo").unwrap();
        assert!(verify_password("poprawne-haslo", &hash));
        assert!(!verify_password("zle-haslo", &hash));
        assert!(!verify_password("poprawne-haslo", "nie-hash"));
    }

    #[test]
    fn generates_passwords_from_alphabet() {
        let a = generate_password();
        assert_eq!(a.len(), GENERATED_PASSWORD_LEN);
        assert!(a.bytes().all(|b| PASSWORD_ALPHABET.contains(&b)));
        assert_ne!(a, generate_password());
    }

    #[test]
    fn reads_session_cookie() {
        let mut headers = HeaderMap::new();
        assert_eq!(session_token(&headers, SESSION_COOKIE_PLAIN), None);
        headers.insert(
            COOKIE,
            HeaderValue::from_static("theme=dark; pw_session=abc123; __Host-pw_session=xyz"),
        );
        assert_eq!(session_token(&headers, SESSION_COOKIE_PLAIN), Some("abc123"));
        assert_eq!(session_token(&headers, SESSION_COOKIE_SECURE), Some("xyz"));
        headers.insert(COOKIE, HeaderValue::from_static("pw_session=; pw_sessionx=1"));
        assert_eq!(session_token(&headers, SESSION_COOKIE_PLAIN), None);
    }

    #[test]
    fn rate_limits_per_ip_without_blocking_other_ips() {
        let attacker_ip: IpAddr = "198.51.100.10".parse().unwrap();
        let legit_ip: IpAddr = "198.51.100.99".parse().unwrap();

        for _ in 0..ACCOUNT_IP_MAX_FAILURES - 1 {
            record_login_failure(attacker_ip, "admin_test");
        }
        assert!(!is_login_rate_limited(attacker_ip, "admin_test"));
        record_login_failure(attacker_ip, "admin_test");
        assert!(is_login_rate_limited(attacker_ip, "admin_test"));
        // Prawdziwy administrator z innego IP nadal może się zalogować!
        assert!(!is_login_rate_limited(legit_ip, "admin_test"));

        clear_login_failures_for_pair(attacker_ip, "admin_test");
        assert!(!is_login_rate_limited(attacker_ip, "admin_test"));
    }

    #[test]
    fn trusts_forwarded_headers_only_from_loopback() {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", HeaderValue::from_static("203.0.113.7"));

        // Połączenie z sieci zewnętrznej: ignoruje podrobiony X-Forwarded-For
        let ext_peer: SocketAddr = "192.0.2.55:44444".parse().unwrap();
        assert_eq!(
            extract_client_ip(&headers, Some(ext_peer)),
            "192.0.2.55".parse::<IpAddr>().unwrap()
        );

        // Połączenie z lokalnego reverse-proxy (127.0.0.1): odczytuje rzeczywiste IP klienta
        let lo_peer: SocketAddr = "127.0.0.1:55555".parse().unwrap();
        assert_eq!(
            extract_client_ip(&headers, Some(lo_peer)),
            "203.0.113.7".parse::<IpAddr>().unwrap()
        );
    }

    #[test]
    fn hashes_tokens_and_normalizes_usernames() {
        assert_eq!(token_hash("a"), token_hash("a"));
        assert_ne!(token_hash("a"), token_hash("b"));
        assert_eq!(new_session_token().len(), 64);
        assert_eq!(normalize_username("  Jan.Kowalski "), Some("jan.kowalski".into()));
        assert_eq!(normalize_username("jan kowalski"), None);
        assert_eq!(normalize_username(""), None);
    }
}
