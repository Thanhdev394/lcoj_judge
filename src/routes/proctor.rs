//! Cong giam thi anti-cheat: heartbeat 5s + anh JPEG vi pham, gioi han dung luong.

use std::net::SocketAddr;

use axum::body::Bytes;
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;

use super::auth::{require_admin, require_user};
use super::{ApiError, ApiResult};
use crate::models::ProctorEvent;
use crate::Shared;

fn clip(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

pub async fn heartbeat(
    State(state): State<Shared>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let s = require_user(&state, &headers)?;
    let hostname = serde_json::from_slice::<Value>(&body)
        .ok()
        .and_then(|v| v.get("hostname").and_then(|h| h.as_str().map(|x| clip(x, 190))))
        .unwrap_or_default();
    sqlx::query(
        "INSERT INTO proctor_status (user_id, hostname, client_ip, last_seen) VALUES (?,?,?,NOW()) \
         ON DUPLICATE KEY UPDATE hostname=VALUES(hostname), client_ip=VALUES(client_ip), last_seen=NOW()",
    )
    .bind(s.user_id)
    .bind(&hostname)
    .bind(addr.ip().to_string())
    .execute(&state.pool)
    .await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct AlertQuery {
    pub note: Option<String>,
}

/// Nhan canh bao vi pham, kem anh JPEG tuy chon (<= max_image_bytes). Xoay vong dung luong luu tru.
pub async fn alert(
    State(state): State<Shared>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(q): Query<AlertQuery>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let s = require_user(&state, &headers)?;
    let max_image = state.cfg.proctor.max_image_bytes;
    if body.len() > max_image {
        return Err(ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, format!("image larger than {max_image} bytes")));
    }
    if !body.is_empty() && !(body.len() > 3 && body[0] == 0xFF && body[1] == 0xD8) {
        return Err(ApiError::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "image must be JPEG"));
    }
    let note = clip(q.note.as_deref().unwrap_or("violation"), 480);
    let image: Option<Vec<u8>> = if body.is_empty() { None } else { Some(body.to_vec()) };
    sqlx::query(
        "INSERT INTO proctor_events (user_id, kind, note, image, image_size, client_ip) VALUES (?, 'alert', ?, ?, ?, ?)",
    )
    .bind(s.user_id)
    .bind(&note)
    .bind(&image)
    .bind(body.len() as i64)
    .bind(addr.ip().to_string())
    .execute(&state.pool)
    .await?;
    rotate_storage(&state).await?;
    Ok(Json(json!({ "ok": true })))
}

/// Khi tong dung luong anh vuot gioi han, xoa anh cu nhat (giu lai nhat ky su kien).
async fn rotate_storage(state: &Shared) -> Result<(), sqlx::Error> {
    let limit = state.cfg.proctor.max_total_bytes;
    let (mut total,): (i64,) = sqlx::query_as("SELECT CAST(COALESCE(SUM(image_size),0) AS SIGNED) FROM proctor_events")
        .fetch_one(&state.pool)
        .await?;
    while total > limit {
        let old: Vec<(i64, i64)> =
            sqlx::query_as("SELECT id, image_size FROM proctor_events WHERE image_size>0 ORDER BY id LIMIT 50")
                .fetch_all(&state.pool)
                .await?;
        if old.is_empty() {
            break;
        }
        for (id, size) in old {
            sqlx::query("UPDATE proctor_events SET image=NULL, image_size=0 WHERE id=?")
                .bind(id)
                .execute(&state.pool)
                .await?;
            total -= size;
            if total <= limit {
                break;
            }
        }
    }
    Ok(())
}

pub async fn status(State(state): State<Shared>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let rows = sqlx::query(
        "SELECT u.id AS user_id, u.username, u.full_name, s.hostname, s.client_ip, \
         CAST(TIMESTAMPDIFF(SECOND, s.last_seen, NOW()) AS SIGNED) AS age_sec, \
         (SELECT COUNT(*) FROM proctor_events e WHERE e.user_id=u.id AND e.kind='alert') AS alerts \
         FROM users u LEFT JOIN proctor_status s ON s.user_id=u.id WHERE u.role='student' ORDER BY u.username",
    )
    .fetch_all(&state.pool)
    .await?;
    let offline_after = state.cfg.proctor.offline_after_sec;
    let mut machines = Vec::with_capacity(rows.len());
    for r in rows {
        let age: Option<i64> = r.try_get("age_sec")?;
        let hostname: Option<String> = r.try_get("hostname")?;
        let ip: Option<String> = r.try_get("client_ip")?;
        let user_id: i64 = r.try_get("user_id")?;
        let username: String = r.try_get("username")?;
        let full_name: String = r.try_get("full_name")?;
        let alerts: i64 = r.try_get("alerts")?;
        machines.push(json!({
            "user_id": user_id,
            "username": username,
            "full_name": full_name,
            "hostname": hostname.unwrap_or_default(),
            "client_ip": ip.unwrap_or_default(),
            "age_sec": age,
            "online": age.map(|a| a <= offline_after).unwrap_or(false),
            "alerts": alerts
        }));
    }
    let (used,): (i64,) = sqlx::query_as("SELECT CAST(COALESCE(SUM(image_size),0) AS SIGNED) FROM proctor_events")
        .fetch_one(&state.pool)
        .await?;
    Ok(Json(json!({
        "machines": machines,
        "storage_bytes": used,
        "storage_limit": state.cfg.proctor.max_total_bytes
    })))
}

#[derive(Deserialize)]
pub struct EventsQuery {
    pub limit: Option<i64>,
}

pub async fn events(
    State(state): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<EventsQuery>,
) -> ApiResult<Json<Vec<ProctorEvent>>> {
    require_admin(&state, &headers)?;
    let limit = q.limit.unwrap_or(60).clamp(1, 500);
    let rows = sqlx::query_as::<_, ProctorEvent>(
        "SELECT e.id, e.user_id, u.username, u.full_name, e.kind, e.note, e.image_size, e.client_ip, \
         CAST(UNIX_TIMESTAMP(e.created_at) AS SIGNED) AS created_ts \
         FROM proctor_events e JOIN users u ON u.id=e.user_id WHERE e.kind='alert' ORDER BY e.id DESC LIMIT ?",
    )
    .bind(limit)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}

pub async fn event_image(State(state): State<Shared>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<Response> {
    require_admin(&state, &headers)?;
    let row = sqlx::query("SELECT image FROM proctor_events WHERE id=?")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?;
    let image: Option<Vec<u8>> = match row {
        Some(r) => r.try_get("image")?,
        None => None,
    };
    match image {
        Some(bytes) if !bytes.is_empty() => Ok(([(header::CONTENT_TYPE, "image/jpeg")], bytes).into_response()),
        _ => Err(ApiError::not_found("no image")),
    }
}
