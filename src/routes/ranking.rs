//! Bang diem JSON + WebSocket day trang thai Pending/AC/WA tuc thi.

use std::collections::HashMap;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::response::Response;
use axum::Json;
use serde::Deserialize;
use sqlx::{Row, SqlitePool};
use tokio::sync::broadcast::error::RecvError;

use super::contest::{now_ts, resolve_contest};
use super::ApiResult;
use crate::models::{
    Board, BoardCell, BoardRow, BoardTask, Contest, Submission, User, SUB_COLS, USER_COLS,
};
use crate::Shared;

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn is_pending(status: &str) -> bool {
    status == "PENDING" || status == "RUNNING"
}

fn empty_cell() -> BoardCell {
    BoardCell {
        state: "none".into(),
        status: String::new(),
        score: 0.0,
        tries: 0,
        done: 0,
        total: 0,
        first: false,
        minutes: 0,
        frozen_tries: 0,
    }
}

/// Moc dong bang ICPC: submission sau thoi diem nay bi an tren bang cong khai.
/// is_frozen: 0 = auto (con <= freeze_minutes truoc ket thuc), 1 = Admin bat (tu freeze_at), 2 = tat.
pub fn freeze_boundary(contest: &Contest) -> Option<i64> {
    match contest.is_frozen {
        2 => None,
        1 => contest.freeze_at,
        _ => {
            if contest.freeze_minutes > 0 {
                contest.end_ts.map(|e| e - contest.freeze_minutes * 60)
            } else {
                None
            }
        }
    }
}

fn freeze_label(contest: &Contest) -> String {
    if freeze_boundary(contest).is_none() {
        return String::new();
    }
    if contest.is_frozen == 1 {
        "BANG DIEM DANG DONG BANG - ADMIN".to_string()
    } else {
        format!("BANG DIEM DANG DONG BANG - {} phut cuoi", contest.freeze_minutes)
    }
}

/// Tinh bang diem: moi thi sinh x moi bai, xep hang theo tong diem, hoa theo thoi gian, danh dau Top K.
pub async fn compute_board(
    pool: &SqlitePool,
    contest: Contest,
    k: i64,
    show_frozen: bool,
) -> Result<Board, sqlx::Error> {
    // show_frozen = true (admin ?judge=1): xem that ket qua trong ky dong bang.
    let boundary = if show_frozen { None } else { freeze_boundary(&contest) };
    let tasks: Vec<(i64, String, String, f64)> =
        sqlx::query_as("SELECT id, code, title, max_score FROM tasks WHERE contest_id=? ORDER BY position, id")
            .bind(contest.id)
            .fetch_all(pool)
            .await?;
    let users = sqlx::query_as::<_, User>(&format!(
        "SELECT {USER_COLS} FROM users WHERE role='student' ORDER BY username"
    ))
    .fetch_all(pool)
    .await?;
    // Thong tin don vi (truong) cho hien thi tren bang xep hang.
    let school_rows: Vec<(i64, i64, String, Option<String>, i64)> = sqlx::query_as(
        "SELECT u.id, s.id, s.name, s.logo_url, CASE WHEN s.logo_data IS NULL THEN 0 ELSE 1 END \
         FROM users u JOIN schools s ON s.id = u.school_id WHERE u.role='student'",
    )
    .fetch_all(pool)
    .await?;
    let mut school_map: HashMap<i64, (String, String)> = HashMap::new();
    for (uid, sid, name, logo_url, has_logo) in school_rows {
        let logo = if has_logo > 0 {
            format!("/api/schools/{sid}/logo")
        } else {
            logo_url.unwrap_or_default()
        };
        school_map.insert(uid, (name, logo));
    }
    let subs = sqlx::query_as::<_, Submission>(&format!(
        "SELECT {SUB_COLS} FROM submissions WHERE task_id IN (SELECT id FROM tasks WHERE contest_id=?) ORDER BY id"
    ))
    .bind(contest.id)
    .fetch_all(pool)
    .await?;

    let mut by_pair: HashMap<(i64, i64), Vec<&Submission>> = HashMap::new();
    let mut first_ac: HashMap<i64, i64> = HashMap::new();
    let mut pending_count = 0i64;
    for s in &subs {
        by_pair.entry((s.user_id, s.task_id)).or_default().push(s);
        if boundary.map(|b| s.created_ts >= b).unwrap_or(false) {
            // Nop tai/sau moc dong bang: khong tinh diem/thuong, khong doi hang.
            continue;
        }
        if s.status == "AC" {
            first_ac.entry(s.task_id).or_insert(s.user_id);
        }
        if is_pending(&s.status) {
            pending_count += 1;
        }
    }
    let start = contest.start_ts;

    let mut rows: Vec<BoardRow> = Vec::with_capacity(users.len());
    for u in &users {
        let mut cells = Vec::with_capacity(tasks.len());
        let mut total = 0.0f64;
        let mut penalty = 0i64;
        for (tid, _, _, _) in &tasks {
            let Some(list) = by_pair.get(&(u.id, *tid)) else {
                cells.push(empty_cell());
                continue;
            };
            // Trong ky dong bang: chi tinh ket qua truoc moc; nop sau moc bi an.
            let (pre, post): (Vec<&Submission>, Vec<&Submission>) = match boundary {
                Some(b) => list
                    .iter()
                    .copied()
                    .partition(|s| s.created_ts < b),
                None => (list.clone(), Vec::new()),
            };
            let base: &Vec<&Submission> = if boundary.is_some() { &pre } else { list };
            let pending = base.iter().rev().find(|s| is_pending(&s.status));
            let judged: Vec<&Submission> = base
                .iter()
                .copied()
                .filter(|s| !is_pending(&s.status) && s.status != "SE" && s.status != "JE")
                .collect();
            let mut cell = empty_cell();
            cell.tries = list.len() as i64;
            cell.frozen_tries = post.len() as i64;
            if boundary.is_some() && pre.is_empty() && !post.is_empty() {
                // Cell phat sinh sau dong bang: hien "?" xanh duong, khong diem.
                cell.state = "frozen".into();
                cell.status = "?".into();
                cells.push(cell);
                continue;
            }
            if let Some(best) = judged.iter().copied().fold(None::<&Submission>, |acc, s| match acc {
                Some(b) if s.score <= b.score + 1e-9 => Some(b),
                _ => Some(s),
            }) {
                cell.score = round2(best.score);
                cell.status = best.status.clone();
                if best.score > 0.0 {
                    cell.minutes = start.map(|st| ((best.created_ts - st).max(0)) / 60).unwrap_or(0);
                    penalty += cell.minutes;
                }
                total += best.score;
                cell.state = if best.status == "AC" {
                    "ac".into()
                } else if best.score > 0.0 {
                    "partial".into()
                } else {
                    cell.status = judged.last().map(|s| s.status.clone()).unwrap_or_default();
                    "wrong".into()
                };
                cell.first = cell.state == "ac" && first_ac.get(tid) == Some(&u.id);
            }
            if let Some(p) = pending {
                cell.state = "pending".into();
                cell.status = p.status.clone();
                cell.done = p.progress_done;
                cell.total = p.progress_total;
            }
            cells.push(cell);
        }
        let (school_name, school_logo) = school_map.get(&u.id).cloned().unwrap_or_default();
        rows.push(BoardRow {
            rank: 0,
            user_id: u.id,
            username: u.username.clone(),
            full_name: u.full_name.clone(),
            class_name: u.class_name.clone(),
            total: round2(total),
            penalty_min: penalty,
            cells,
            admitted: false,
            tie_warning: false,
            school_name,
            school_logo,
        });
    }

    rows.sort_by(|a, b| {
        b.total
            .partial_cmp(&a.total)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.penalty_min.cmp(&b.penalty_min))
            .then(a.username.cmp(&b.username))
    });
    let mut prev_total = f64::NAN;
    let mut prev_rank = 0i64;
    for (i, r) in rows.iter_mut().enumerate() {
        if i > 0 && (r.total - prev_total).abs() < 1e-9 {
            r.rank = prev_rank;
        } else {
            r.rank = i as i64 + 1;
            prev_rank = r.rank;
            prev_total = r.total;
        }
        r.admitted = k > 0 && r.rank <= k;
    }
    let mut tie_warning = false;
    if k > 0 && (k as usize) < rows.len() {
        let boundary = rows[k as usize - 1].total;
        if (rows[k as usize].total - boundary).abs() < 1e-9 {
            tie_warning = true;
            for r in rows.iter_mut() {
                if (r.total - boundary).abs() < 1e-9 {
                    r.tie_warning = true;
                }
            }
        }
    }

    let frozen = freeze_boundary(&contest).is_some();
    let freeze_label = freeze_label(&contest);
    Ok(Board {
        contest,
        k,
        n: users.len() as i64,
        server_now: now_ts(),
        tasks: tasks
            .into_iter()
            .map(|(id, code, title, max_score)| BoardTask { id, code, title, max_score })
            .collect(),
        rows,
        pending_count,
        tie_warning,
        frozen,
        freeze_label,
        current_user_id: None,
    })
}

#[derive(Deserialize)]
pub struct RankQuery {
    pub contest_id: Option<i64>,
    pub k: Option<i64>,
    /// `1` = che do Giam khao (admin): xem that ket qua trong ky dong bang.
    pub judge: Option<String>,
}

pub async fn api_ranking(
    State(state): State<Shared>,
    headers: axum::http::HeaderMap,
    Query(q): Query<RankQuery>,
) -> ApiResult<Json<Board>> {
    let contest = resolve_contest(&state.pool, q.contest_id).await?;
    let k = q.k.unwrap_or(contest.admit_k).max(0);
    // Chi admin moi xem that ket qua trong ky dong bang (?judge=1).
    let show_frozen = q.judge.as_deref() == Some("1")
        && super::auth::require_admin(&state, &headers).is_ok();
    let mut board = compute_board(&state.pool, contest, k, show_frozen).await?;
    // Thong tin thi sinh dang xem (de to vang dong "Ban" tren bang).
    board.current_user_id = super::auth::session(&state, &headers).map(|s| s.user_id);
    Ok(Json(board))
}

/// Hang muc hang doi cham hien tai - dung cho thanh ticker chay ngang tren /ranking.
#[derive(Debug, Clone, serde::Serialize)]
pub struct QueueItem {
    /// "testing" = dang cham, "queued" = cho cham.
    pub kind: &'static str,
    pub submission_id: i64,
    pub user_id: i64,
    pub username: String,
    pub task_code: String,
    pub done: i64,
    pub total: i64,
}

/// GET /api/ranking/queue - danh sach bai DANG cham / DANG cho theo thu tu hang doi.
pub async fn api_queue(State(state): State<Shared>) -> ApiResult<Json<serde_json::Value>> {
    let rows = sqlx::query(
        "SELECT s.id, s.user_id, u.username, t.code, s.progress_done, s.progress_total, s.status          FROM submissions s          JOIN users u ON u.id = s.user_id          JOIN tasks t ON t.id = s.task_id          WHERE s.status = 'RUNNING' OR s.status = 'PENDING'          ORDER BY CASE s.status WHEN 'RUNNING' THEN 0 ELSE 1 END, s.id",
    )
    .fetch_all(&state.pool)
    .await?;
    let mut items: Vec<QueueItem> = Vec::with_capacity(rows.len());
    let mut testing = 0i64;
    let mut queued = 0i64;
    for r in rows {
        let status: String = r.try_get("status")?;
        let kind = if status == "RUNNING" {
            testing += 1;
            "testing"
        } else {
            queued += 1;
            "queued"
        };
        items.push(QueueItem {
            kind,
            submission_id: r.try_get("id")?,
            user_id: r.try_get("user_id")?,
            username: r.try_get("username")?,
            task_code: r.try_get("code")?,
            done: r.try_get("progress_done")?,
            total: r.try_get("progress_total")?,
        });
    }
    Ok(Json(serde_json::json!({
        "items": items,
        "testing": testing,
        "queued": queued,
    })))
}

pub async fn ws_ranking(
    ws: WebSocketUpgrade,
    State(state): State<Shared>,
    headers: axum::http::HeaderMap,
    Query(q): Query<RankQuery>,
) -> Response {
    let judge = q.judge.as_deref() == Some("1")
        && super::auth::require_admin(&state, &headers).is_ok();
    ws.on_upgrade(move |socket| handle_socket(socket, state, judge))
}

async fn handle_socket(mut socket: WebSocket, state: Shared, judge: bool) {
    let mut rx = state.events.subscribe();
    loop {
        tokio::select! {
            msg = rx.recv() => match msg {
                Ok(text) => {
                    // Cong khai: che ket qua bi dong bang (admin ?judge=1 nhan ban that).
                    let out = if !judge {
                        match serde_json::from_str::<serde_json::Value>(&text) {
                            Ok(mut v) if v.get("hidden").and_then(|h| h.as_bool()) == Some(true) => {
                                v["status"] = serde_json::json!("?");
                                v["score"] = serde_json::json!(0.0);
                                v.to_string()
                            }
                            _ => text,
                        }
                    } else {
                        text
                    };
                    if socket.send(Message::Text(out)).await.is_err() {
                        break;
                    }
                }
                Err(RecvError::Lagged(_)) => {
                    if socket.send(Message::Text("{\"type\":\"resync\"}".to_string())).await.is_err() {
                        break;
                    }
                }
                Err(RecvError::Closed) => break,
            },
            incoming = socket.recv() => match incoming {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => break,
                Some(Ok(_)) => {}
            }
        }
    }
}
