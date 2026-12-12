//! Dang nhap SBD / mat khau + session cookie.

use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::{header, HeaderMap};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rand::RngCore;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::Row;

use super::{ApiError, ApiResult};
use crate::{AppState, Shared};

pub const COOKIE_NAME: &str = "lcoj_session";
const SESSION_TTL: Duration = Duration::from_secs(12 * 3600);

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

pub async fn login(State(state): State<Shared>, Json(req): Json<LoginReq>) -> ApiResult<Response> {
    let row = sqlx::query(
        "SELECT id, username, full_name, CAST(role AS CHAR) AS role, salt, password_hash FROM users WHERE username=?",
    )
    .bind(req.username.trim())
    .fetch_optional(&state.pool)
    .await?;
    let Some(row) = row else {
        return Err(ApiError::new(axum::http::StatusCode::UNAUTHORIZED, "wrong username or password"));
    };
    let salt: String = row.try_get("salt")?;
    let stored: String = row.try_get("password_hash")?;
    if hash_password(&salt, &req.password) != stored {
        return Err(ApiError::new(axum::http::StatusCode::UNAUTHORIZED, "wrong username or password"));
    }
    let user_id: i64 = row.try_get("id")?;
    let username: String = row.try_get("username")?;
    let full_name: String = row.try_get("full_name")?;
    let role: String = row.try_get("role")?;

    let token = random_token();
    if let Ok(mut map) = state.sessions.lock() {
        map.insert(
            token.clone(),
            SessionInfo { user_id, username: username.clone(), role: role.clone(), expires: Instant::now() + SESSION_TTL },
        );
    }
    let cookie = format!("{COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}", SESSION_TTL.as_secs());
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
    let cookie = format!("{COOKIE_NAME}=; Path=/; HttpOnly; Max-Age=0");
    ([(header::SET_COOKIE, cookie)], Json(json!({ "ok": true }))).into_response()
}

pub async fn me(State(state): State<Shared>, headers: HeaderMap) -> ApiResult<Json<serde_json::Value>> {
    let s = require_user(&state, &headers)?;
    let row = sqlx::query("SELECT full_name, class_name FROM users WHERE id=?")
        .bind(s.user_id)
        .fetch_one(&state.pool)
        .await?;
    let full_name: String = row.try_get("full_name")?;
    let class_name: String = row.try_get("class_name")?;
    Ok(Json(json!({
        "user_id": s.user_id,
        "username": s.username,
        "role": s.role,
        "full_name": full_name,
        "class_name": class_name
    })))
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
}
