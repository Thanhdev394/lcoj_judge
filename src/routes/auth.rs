//! Dang nhap SBD / mat khau + session cookie + chong brute-force + tu doi mat khau / ho so thi sinh.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rand::RngCore;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::{Row, SqlitePool};

use super::{ApiError, ApiResult};
use crate::{AppState, Shared};

pub const COOKIE_NAME: &str = "lcoj_session";
const SESSION_TTL: Duration = Duration::from_secs(12 * 3600);
const LOGIN_WINDOW: Duration = Duration::from_secs(60);
const MAX_LOGIN_FAILS_PER_USER_IP: usize = 10;
const MAX_LOGIN_FAILS_PER_IP: usize = 30;

#[derive(Debug, Clone)]
pub struct SessionInfo {
    pub user_id: i64,
    pub username: String,
    pub role: String,
    pub expires: Instant,
}

pub fn to_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

pub fn new_salt() -> String {
    let mut b = [0u8; 8];
    rand::thread_rng().fill_bytes(&mut b);
    to_hex(&b)
}

pub fn hash_password(salt: &str, password: &str) -> String {
    let mut h = Sha256::new();
    h.update(salt.as_bytes());
    h.update(b":");
    h.update(password.as_bytes());
    to_hex(&h.finalize())
}

fn random_token() -> String {
    let mut b = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut b);
    to_hex(&b)
}

fn cookie_token(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    raw.split(';').find_map(|part| {
        let part = part.trim();
        part.strip_prefix(COOKIE_NAME).and_then(|r| r.strip_prefix('=')).map(|v| v.to_string())
    })
}

fn client_ip_key(headers: &HeaderMap, addr: Option<SocketAddr>) -> String {
    if let Some(cf) = headers.get("cf-connecting-ip").and_then(|v| v.to_str().ok()) {
        let t = cf.trim();
        if !t.is_empty() {
            return t.to_string();
        }
    }
    if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        if let Some(first) = xff.split(',').next().map(|s| s.trim()).filter(|s| !s.is_empty()) {
            return first.to_string();
        }
    }
    addr.map(|a| a.ip().to_string()).unwrap_or_else(|| "local".into())
}

fn is_https_request(headers: &HeaderMap) -> bool {
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(',').next().unwrap_or("").trim().eq_ignore_ascii_case("https"))
        .unwrap_or(false)
}

fn check_login_rate_limit(state: &AppState, ip: &str, user: &str) -> Result<(), ApiError> {
    let now = Instant::now();
    let Ok(mut map) = state.login_attempts.lock() else { return Ok(()) };
    let ip_key = format!("ip:{ip}");
    let pair_key = format!("pair:{ip}:{}", user.to_ascii_lowercase());
    for key in [&ip_key, &pair_key] {
        if let Some(ts) = map.get_mut(key) {
            ts.retain(|t| now.duration_since(*t) < LOGIN_WINDOW);
        }
    }
    let ip_count = map.get(&ip_key).map(|v| v.len()).unwrap_or(0);
    let pair_count = map.get(&pair_key).map(|v| v.len()).unwrap_or(0);
    if pair_count >= MAX_LOGIN_FAILS_PER_USER_IP || ip_count >= MAX_LOGIN_FAILS_PER_IP {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "Đăng nhập sai quá nhiều lần, vui lòng thử lại sau 1 phút",
        ));
    }
    Ok(())
}

fn record_login_failure(state: &AppState, ip: &str, user: &str) {
    let now = Instant::now();
    let Ok(mut map) = state.login_attempts.lock() else { return };
    let ip_key = format!("ip:{ip}");
    let pair_key = format!("pair:{ip}:{}", user.to_ascii_lowercase());
    for key in [ip_key, pair_key] {
        let entry = map.entry(key).or_default();
        entry.retain(|t| now.duration_since(*t) < LOGIN_WINDOW);
        entry.push(now);
    }
    // Tranh map phinh to neu co nhieu IP la quet.
    if map.len() > 4096 {
        map.retain(|_, v| {
            v.retain(|t| now.duration_since(*t) < LOGIN_WINDOW);
            !v.is_empty()
        });
    }
}

fn clear_login_failures(state: &AppState, ip: &str, user: &str) {
    if let Ok(mut map) = state.login_attempts.lock() {
        map.remove(&format!("pair:{ip}:{}", user.to_ascii_lowercase()));
    }
}

/// Kiem tra tai khoan `admin` co dang dung mat khau mac dinh `admin123` khong.
pub async fn is_admin_default_password(pool: &SqlitePool) -> bool {
    let Ok(Some(row)) = sqlx::query("SELECT salt, password_hash FROM users WHERE username='admin' LIMIT 1")
        .fetch_optional(pool)
        .await
    else {
        return false;
    };
    let salt: String = row.try_get("salt").unwrap_or_default();
    let stored: String = row.try_get("password_hash").unwrap_or_default();
    !salt.is_empty() && hash_password(&salt, "admin123") == stored
}

pub fn session(state: &AppState, headers: &HeaderMap) -> Option<SessionInfo> {
    let token = cookie_token(headers)?;
    let mut map = state.sessions.lock().ok()?;
    let now = Instant::now();
    map.retain(|_, s| s.expires > now);
    map.get(&token).cloned()
}

pub fn require_user(state: &AppState, headers: &HeaderMap) -> ApiResult<SessionInfo> {
    session(state, headers).ok_or_else(ApiError::unauthorized)
}

pub fn require_admin(state: &AppState, headers: &HeaderMap) -> ApiResult<SessionInfo> {
    let s = require_user(state, headers)?;
    if s.role == "admin" {
        Ok(s)
    } else {
        Err(ApiError::forbidden("administrator only"))
    }
}

#[derive(Deserialize)]
pub struct LoginReq {
    pub username: String,
    pub password: String,
}

pub async fn login(
    State(state): State<Shared>,
    headers: HeaderMap,
    conn: Option<ConnectInfo<SocketAddr>>,
    Json(req): Json<LoginReq>,
) -> ApiResult<Response> {
    let uname = req.username.trim();
    let ip = client_ip_key(&headers, conn.map(|c| c.0));
    check_login_rate_limit(&state, &ip, uname)?;

    let row = sqlx::query(
        "SELECT id, username, full_name, role, salt, password_hash FROM users WHERE username=?",
    )
    .bind(uname)
    .fetch_optional(&state.pool)
    .await?;
    let Some(row) = row else {
        record_login_failure(&state, &ip, uname);
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "wrong username or password"));
    };
    let salt: String = row.try_get("salt")?;
    let stored: String = row.try_get("password_hash")?;
    if hash_password(&salt, &req.password) != stored {
        record_login_failure(&state, &ip, uname);
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "wrong username or password"));
    }
    clear_login_failures(&state, &ip, uname);

    let user_id: i64 = row.try_get("id")?;
    let username: String = row.try_get("username")?;
    let full_name: String = row.try_get("full_name")?;
    let role: String = row.try_get("role")?;

    let token = random_token();
    if let Ok(mut map) = state.sessions.lock() {
        map.insert(
            token.clone(),
            SessionInfo {
                user_id,
                username: username.clone(),
                role: role.clone(),
                expires: Instant::now() + SESSION_TTL,
            },
        );
    }
    let secure_attr = if is_https_request(&headers) { "; Secure" } else { "" };
    let cookie = format!(
        "{COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Lax{secure_attr}; Max-Age={}",
        SESSION_TTL.as_secs()
    );
    Ok((
        [(header::SET_COOKIE, cookie)],
        Json(json!({ "user_id": user_id, "username": username, "full_name": full_name, "role": role })),
    )
        .into_response())
}

pub async fn logout(State(state): State<Shared>, headers: HeaderMap) -> Response {
    if let Some(token) = cookie_token(&headers) {
        if let Ok(mut map) = state.sessions.lock() {
            map.remove(&token);
        }
    }
    let secure_attr = if is_https_request(&headers) { "; Secure" } else { "" };
    let cookie = format!("{COOKIE_NAME}=; Path=/; HttpOnly; SameSite=Lax{secure_attr}; Max-Age=0");
    ([(header::SET_COOKIE, cookie)], Json(json!({ "ok": true }))).into_response()
}

pub async fn me(State(state): State<Shared>, headers: HeaderMap) -> ApiResult<Json<serde_json::Value>> {
    let s = require_user(&state, &headers)?;
    let row = sqlx::query(
        "SELECT u.full_name, u.class_name, u.school_id, COALESCE(sc.name, '') AS school_name \
         FROM users u LEFT JOIN schools sc ON sc.id = u.school_id WHERE u.id=?",
    )
    .bind(s.user_id)
    .fetch_one(&state.pool)
    .await?;
    let full_name: String = row.try_get("full_name")?;
    let class_name: String = row.try_get("class_name")?;
    let school_id: Option<i64> = row.try_get("school_id").unwrap_or(None);
    let school_name: String = row.try_get("school_name").unwrap_or_default();
    let allow_edit: i64 = sqlx::query_scalar(
        "SELECT COALESCE(allow_student_profile_edit, 0) FROM contests ORDER BY id DESC LIMIT 1",
    )
    .fetch_optional(&state.pool)
    .await?
    .unwrap_or(0);
    Ok(Json(json!({
        "user_id": s.user_id,
        "username": s.username,
        "role": s.role,
        "full_name": full_name,
        "class_name": class_name,
        "school_id": school_id,
        "school_name": school_name,
        "allow_profile_edit": s.role == "admin" || allow_edit == 1,
    })))
}

#[derive(Deserialize)]
pub struct SelfPasswordReq {
    #[serde(alias = "old_password")]
    pub current_password: String,
    pub new_password: String,
}

/// POST /api/me/password - thi sinh (hoac admin) tu doi mat khau cua chinh minh.
pub async fn change_my_password(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(req): Json<SelfPasswordReq>,
) -> ApiResult<Json<serde_json::Value>> {
    let s = require_user(&state, &headers)?;
    let new_pw = req.new_password.trim();
    if new_pw.len() < 6 {
        return Err(ApiError::bad("Mật khẩu mới cần tối thiểu 6 ký tự"));
    }
    if new_pw.len() > 128 {
        return Err(ApiError::bad("Mật khẩu mới tối đa 128 ký tự"));
    }
    let row = sqlx::query("SELECT salt, password_hash FROM users WHERE id=?")
        .bind(s.user_id)
        .fetch_one(&state.pool)
        .await?;
    let old_salt: String = row.try_get("salt")?;
    let old_hash: String = row.try_get("password_hash")?;
    if hash_password(&old_salt, &req.current_password) != old_hash {
        return Err(ApiError::bad("Mật khẩu hiện tại không đúng"));
    }
    let salt = new_salt();
    let hash = hash_password(&salt, new_pw);
    // Khi thi sinh tu dat mat khau rieng, xoa plain_ticket_pwd de dam bao rieng tu.
    sqlx::query(
        "UPDATE users SET salt=?, password_hash=?, initial_password='', plain_ticket_pwd='' WHERE id=?",
    )
    .bind(&salt)
    .bind(&hash)
    .bind(s.user_id)
    .execute(&state.pool)
    .await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct SelfProfileReq {
    pub full_name: Option<String>,
    pub class_name: Option<String>,
    #[serde(default)]
    pub school_id: Option<Option<i64>>,
}

/// PUT /api/me/profile - thi sinh tu cap nhat Ho ten / Lop / Truong (khi giao vien bat cho phep).
/// Khong bao gio cho phep doi SBD (username) hay vai tro (role).
pub async fn update_my_profile(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(req): Json<SelfProfileReq>,
) -> ApiResult<Json<serde_json::Value>> {
    let s = require_user(&state, &headers)?;
    if s.role != "admin" {
        let allow_edit: i64 = sqlx::query_scalar(
            "SELECT COALESCE(allow_student_profile_edit, 0) FROM contests ORDER BY id DESC LIMIT 1",
        )
        .fetch_optional(&state.pool)
        .await?
        .unwrap_or(0);
        if allow_edit != 1 {
            return Err(ApiError::forbidden(
                "Giáo viên đang khóa quyền tự sửa thông tin thí sinh",
            ));
        }
    }
    let cur = sqlx::query("SELECT full_name, class_name, school_id FROM users WHERE id=?")
        .bind(s.user_id)
        .fetch_one(&state.pool)
        .await?;
    let full_name = req
        .full_name
        .map(|v| v.trim().to_string())
        .unwrap_or_else(|| cur.try_get("full_name").unwrap_or_default());
    let class_name = req
        .class_name
        .map(|v| v.trim().to_string())
        .unwrap_or_else(|| cur.try_get("class_name").unwrap_or_default());
    if full_name.chars().count() > 120 {
        return Err(ApiError::bad("Họ tên quá dài (tối đa 120 ký tự)"));
    }
    if class_name.chars().count() > 40 {
        return Err(ApiError::bad("Tên lớp quá dài (tối đa 40 ký tự)"));
    }
    let school_id: Option<i64> = match req.school_id {
        Some(Some(sid)) => {
            let exists: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM schools WHERE id=?")
                .bind(sid)
                .fetch_one(&state.pool)
                .await?;
            if exists == 0 {
                return Err(ApiError::bad("Đơn vị (trường) không tồn tại"));
            }
            Some(sid)
        }
        Some(None) => None,
        None => cur.try_get("school_id").unwrap_or(None),
    };
    sqlx::query("UPDATE users SET full_name=?, class_name=?, school_id=? WHERE id=?")
        .bind(&full_name)
        .bind(&class_name)
        .bind(school_id)
        .bind(s.user_id)
        .execute(&state.pool)
        .await?;
    Ok(Json(json!({
        "ok": true,
        "full_name": full_name,
        "class_name": class_name,
        "school_id": school_id,
    })))
}

/// GET /api/schools - danh sach don vi (chi doc) cho form chon truong cua thi sinh.
pub async fn list_public_schools(State(state): State<Shared>) -> ApiResult<Json<serde_json::Value>> {
    let rows: Vec<(i64, String)> = sqlx::query_as("SELECT id, name FROM schools ORDER BY id")
        .fetch_all(&state.pool)
        .await?;
    let list: Vec<serde_json::Value> = rows
        .into_iter()
        .map(|(id, name)| json!({ "id": id, "name": name }))
        .collect();
    Ok(Json(json!(list)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_hash_is_salted() {
        let a = hash_password("s1", "pw");
        let b = hash_password("s2", "pw");
        assert_ne!(a, b);
        assert_eq!(a.len(), 64);
        assert_eq!(a, hash_password("s1", "pw"));
    }

    #[test]
    fn detects_https_forwarded_proto() {
        let mut h = HeaderMap::new();
        assert!(!is_https_request(&h));
        h.insert("x-forwarded-proto", "https".parse().unwrap());
        assert!(is_https_request(&h));
    }
}
