//! Bang diem JSON + WebSocket day trang thai Pending/AC/WA tuc thi.

use std::collections::HashMap;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::response::Response;
use axum::Json;
use serde::Deserialize;
use sqlx::SqlitePool;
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
    }
}

/// Tinh bang diem: moi thi sinh x moi bai, xep hang theo tong diem, hoa theo thoi gian, danh dau Top K.
pub async fn compute_board(pool: &SqlitePool, contest: Contest, k: i64) -> Result<Board, sqlx::Error> {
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
            let pending = list.iter().rev().find(|s| is_pending(&s.status));
            let judged: Vec<&Submission> = list
                .iter()
                .copied()
                .filter(|s| !is_pending(&s.status) && s.status != "SE")
                .collect();
            let mut cell = empty_cell();
            cell.tries = list.len() as i64;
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
    })
}

#[derive(Deserialize)]
pub struct RankQuery {
    pub contest_id: Option<i64>,
    pub k: Option<i64>,
}

pub async fn api_ranking(State(state): State<Shared>, Query(q): Query<RankQuery>) -> ApiResult<Json<Board>> {
    let contest = resolve_contest(&state.pool, q.contest_id).await?;
    let k = q.k.unwrap_or(contest.admit_k).max(0);
    Ok(Json(compute_board(&state.pool, contest, k).await?))
}

pub async fn ws_ranking(ws: WebSocketUpgrade, State(state): State<Shared>) -> Response {
    ws.on_upgrade(move |socket| handle_socket(socket, state))
}

async fn handle_socket(mut socket: WebSocket, state: Shared) {
    let mut rx = state.events.subscribe();
    loop {
        tokio::select! {
            msg = rx.recv() => match msg {
                Ok(text) => {
                    if socket.send(Message::Text(text)).await.is_err() {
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
