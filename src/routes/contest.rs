//! Cong thi sinh: xem de, nop bai, xem ket qua tung test.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{Row, SqlitePool};

use super::auth::{require_user, SessionInfo};
use super::{ApiError, ApiResult};
use crate::judge::{self, Lang};
use crate::models::{Contest, Submission, SubmissionResult, Task, CONTEST_COLS, SUB_COLS, TASK_COLS};
use crate::Shared;

const MAX_CODE_BYTES: usize = 256 * 1024;
const MAX_ACTIVE_SUBMISSIONS: i64 = 5;

pub fn now_ts() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Lay ky thi theo id, hoac ky thi moi nhat neu khong chi dinh.
pub async fn resolve_contest(pool: &SqlitePool, id: Option<i64>) -> ApiResult<Contest> {
    let c = match id {
        Some(id) => {
            sqlx::query_as::<_, Contest>(&format!("SELECT {CONTEST_COLS} FROM contests WHERE id=?"))
                .bind(id)
                .fetch_optional(pool)
                .await?
        }
        None => {
            sqlx::query_as::<_, Contest>(&format!("SELECT {CONTEST_COLS} FROM contests ORDER BY id DESC LIMIT 1"))
                .fetch_optional(pool)
                .await?
        }
    };
    c.ok_or_else(|| ApiError::not_found("no contest"))
}

#[derive(Deserialize)]
pub struct ContestQuery {
    pub contest_id: Option<i64>,
}

pub async fn current(State(state): State<Shared>, Query(q): Query<ContestQuery>) -> ApiResult<Json<Value>> {
    let c = resolve_contest(&state.pool, q.contest_id).await?;
    Ok(Json(json!({ "contest": c, "server_now": now_ts() })))
}

fn started(c: &Contest, now: i64) -> bool {
    c.start_ts.map(|s| now >= s).unwrap_or(true)
}

fn ended(c: &Contest, now: i64) -> bool {
    c.end_ts.map(|e| now > e).unwrap_or(false)
}

pub async fn list_tasks(
    State(state): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<ContestQuery>,
) -> ApiResult<Json<Value>> {
    let s = require_user(&state, &headers)?;
    let c = resolve_contest(&state.pool, q.contest_id).await?;
    let now = now_ts();
    if s.role != "admin" && !started(&c, now) {
        return Ok(Json(json!({ "contest": c, "server_now": now, "started": false, "tasks": [] })));
    }
    let tasks = sqlx::query_as::<_, Task>(&format!(
        "SELECT {TASK_COLS} FROM tasks WHERE contest_id=? ORDER BY position, id"
    ))
    .bind(c.id)
    .fetch_all(&state.pool)
    .await?;
    let rows = sqlx::query(
        "SELECT task_id, MAX(score) AS best, COUNT(*) AS tries FROM submissions WHERE user_id=? GROUP BY task_id",
    )
    .bind(s.user_id)
    .fetch_all(&state.pool)
    .await?;
    let mut best: HashMap<i64, (f64, i64)> = HashMap::new();
    for r in rows {
        let tid: i64 = r.try_get("task_id")?;
        let b: f64 = r.try_get("best")?;
        let t: i64 = r.try_get("tries")?;
        best.insert(tid, (b, t));
    }
    let weights = crate::models::subtask_weights(&state.pool).await.unwrap_or_default();
    let list: Vec<Value> = tasks
        .into_iter()
        .map(|t| {
            let (b, tries) = best.get(&t.id).copied().unwrap_or((0.0, 0));
            let mut v = crate::models::task_json(&t);
            if let Value::Object(m) = &mut v {
                m.insert("best".into(), json!(b));
                m.insert("tries".into(), json!(tries));
                if t.scoring_mode == "subtask" {
                    if let Some(w) = weights.get(&t.id) {
                        m.insert("subtask_weights".into(), json!(w));
                    }
                }
            }
            v
        })
        .collect();
    Ok(Json(json!({ "contest": c, "server_now": now, "started": true, "tasks": list })))
}

#[derive(Deserialize)]
pub struct StatementQuery {
    /// So trang (bat dau tu 0). Mac dinh 0; PDF co 1 trang.
    pub page: Option<i64>,
}

/// Phuc vu de bai dinh kem: PDF (iframe) hoac anh theo thu tu trang (?page=0,1,...).
/// Tep cu chua trong statement_pdf van doc duoc (backward compatible).
pub async fn statement(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Query(q): Query<StatementQuery>,
) -> ApiResult<Response> {
    let s = require_user(&state, &headers)?;
    let row = sqlx::query(
        "SELECT t.statement_pdf, c.start_time AS start_ts \
         FROM tasks t JOIN contests c ON c.id=t.contest_id WHERE t.id=?",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;
    let Some(row) = row else { return Err(ApiError::not_found("task not found")) };
    let start_ts: Option<i64> = row.try_get("start_ts")?;
    if s.role != "admin" && start_ts.map(|st| now_ts() < st).unwrap_or(false) {
        return Err(ApiError::forbidden("contest has not started"));
    }
    let page = q.page.unwrap_or(0).max(0);
    let page_row = sqlx::query(
        "SELECT content_type, data FROM task_statement_pages WHERE task_id=? AND page_no=?",
    )
    .bind(id)
    .bind(page)
    .fetch_optional(&state.pool)
    .await?;
    if let Some(pr) = page_row {
        let content_type: String = pr.try_get("content_type")?;
        let data: Vec<u8> = pr.try_get("data")?;
        let filename = if content_type == "application/pdf" {
            "statement.pdf".to_string()
        } else {
            format!("statement-p{page}")
        };
        return Ok((
            [
                (header::CONTENT_TYPE, content_type),
                (header::CONTENT_DISPOSITION, format!("inline; filename=\"{filename}\"")),
            ],
            data,
        )
            .into_response());
    }
    // Phuong an cu: tep PDF rieng (cac co so du lieu tao truoc khi co bang trang).
    let pdf: Option<Vec<u8>> = row.try_get("statement_pdf")?;
    match pdf {
        Some(bytes) if !bytes.is_empty() && page == 0 => Ok((
            [
                (header::CONTENT_TYPE, "application/pdf"),
                (header::CONTENT_DISPOSITION, "inline; filename=\"statement.pdf\""),
            ],
            bytes,
        )
            .into_response()),
        _ => Err(ApiError::not_found("no statement for this task")),
    }
}

#[derive(Deserialize)]
pub struct SubmitReq {
    pub task_id: i64,
    pub language: String,
    pub code: String,
}

/// Thong tin telemetri cho HUD F1 (chi cua thi sinh dang xem tren bai nay).
pub async fn task_hud(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let s = require_user(&state, &headers)?;
    let task = sqlx::query_as::<_, Task>(&format!("SELECT {TASK_COLS} FROM tasks WHERE id=?"))
        .bind(id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| ApiError::not_found("no task"))?;

    // Danh sach weight tung subtask (empty neu khong che do subtask -> progress mode n=1).
    let weights: Vec<f64> = if task.scoring_mode == "subtask" {
        let wrows = sqlx::query(
            "SELECT DISTINCT subtask, subtask_weight FROM testcases \
             WHERE task_id=? AND subtask IS NOT NULL AND subtask_weight > 0 ORDER BY subtask",
        )
        .bind(id)
        .fetch_all(&state.pool)
        .await?;
        wrows
            .iter()
            .filter_map(|r| r.try_get::<Option<f64>, _>("subtask_weight").ok().flatten())
            .filter(|w| *w > 0.0)
            .collect()
    } else {
        vec![]
    };
    let n = if weights.is_empty() { 1 } else { weights.len() };

    let total_tests: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM testcases WHERE task_id=?")
        .bind(id)
        .fetch_one(&state.pool)
        .await?;

    // Bai nop cua toi tren bai nay.
    let mine = sqlx::query_as::<_, Submission>(&format!(
        "SELECT {SUB_COLS} FROM submissions WHERE task_id=? AND user_id=? ORDER BY id"
    ))
    .bind(id)
    .bind(s.user_id)
    .fetch_all(&state.pool)
    .await?;
    let pending = mine
        .iter()
        .rev()
        .find(|x| x.status == "PENDING" || x.status == "RUNNING");
    let pending_id = pending.map(|p| p.id);

    // Diem tot nhat moi subtask cua toi.
    let mut max_sc: HashMap<i64, f64> = HashMap::new();
    if !weights.is_empty() {
        let rows = sqlx::query(
            "SELECT COALESCE(tc.subtask,1) AS st, SUM(sr.score) AS sc \
             FROM submission_results sr \
             JOIN submissions s ON s.id=sr.submission_id \
             LEFT JOIN testcases tc ON tc.id=sr.testcase_id \
             WHERE s.task_id=? AND s.user_id=? \
               AND s.status NOT IN ('PENDING','RUNNING','QUEUED') \
             GROUP BY s.id, st",
        )
        .bind(id)
        .bind(s.user_id)
        .fetch_all(&state.pool)
        .await?;
        for r in rows.iter() {
            let st: i64 = r.try_get("st").unwrap_or(1);
            let sc: f64 = r.try_get::<Option<f64>, _>("sc").ok().flatten().unwrap_or(0.0);
            let e = max_sc.entry(st).or_insert(0.0);
            if sc > *e {
                *e = sc;
            }
        }
    }

    // Nguoi dat day du diem subtask som nhat (fastest) - dung id submission de so sanh.
    let mut fastest_sid: HashMap<i64, i64> = HashMap::new();
    if !weights.is_empty() {
        let times = sqlx::query(
            "SELECT s.id AS sid, COALESCE(tc.subtask,1) AS st, SUM(sr.time_ms) AS tm, \
                    SUM(sr.score) AS sc, MAX(COALESCE(tc.subtask_weight,0)) AS w \
             FROM submissions s \
             JOIN submission_results sr ON sr.submission_id=s.id \
             LEFT JOIN testcases tc ON tc.id=sr.testcase_id \
             WHERE s.task_id=? AND s.status NOT IN ('PENDING','RUNNING','QUEUED') \
             GROUP BY s.id, st",
        )
        .bind(id)
        .fetch_all(&state.pool)
        .await?;
        let mut best_tm: HashMap<i64, i64> = HashMap::new();
        for r in times.iter() {
            let sid: i64 = r.try_get("sid").unwrap_or(0);
            let st: i64 = r.try_get("st").unwrap_or(1);
            let tm: i64 = r.try_get::<Option<i64>, _>("tm").ok().flatten().unwrap_or(0);
            let sc: f64 = r.try_get::<Option<f64>, _>("sc").ok().flatten().unwrap_or(0.0);
            let w: f64 = r.try_get::<Option<f64>, _>("w").ok().flatten().unwrap_or(0.0);
            let full_sc = task.max_score * w / 100.0;
            if full_sc > 0.0 && sc >= full_sc - 1e-6 {
                match best_tm.get(&st) {
                    Some(&prev) if prev < tm => {}
                    Some(&prev) if prev == tm => {
                        // hoa thoi gian -> giua submission nho hon (som hon)
                        if let Some(cur) = fastest_sid.get(&st) {
                            if sid < *cur {
                                fastest_sid.insert(st, sid);
                            }
                        }
                    }
                    _ => {
                        best_tm.insert(st, tm);
                        fastest_sid.insert(st, sid);
                    }
                }
            }
        }
    }

    // Tien do bai pending (neu dang chấm).
    let pending_done: Option<i64> = if let Some(pid) = pending_id {
        Some(
            sqlx::query_scalar("SELECT COUNT(*) FROM submission_results WHERE submission_id=?")
                .bind(pid)
                .fetch_one(&state.pool)
                .await?,
        )
    } else {
        None
    };

    // Xay danh sach subtask state cho HUD.
    let mut sub_states: Vec<Value> = Vec::with_capacity(weights.len());
    for (i, &w) in weights.iter().enumerate() {
        let st_idx = (i + 1) as i64;
        let sc = max_sc.get(&st_idx).copied().unwrap_or(0.0);
        let full_sc = task.max_score * w / 100.0;
        let my_fast = fastest_sid.get(&st_idx).map(|sid| {
            mine.iter().any(|m| m.id == *sid)
        }).unwrap_or(false);
        let state_s = if mine.is_empty() {
            "none"
        } else if full_sc > 0.0 && sc >= full_sc - 1e-6 {
            if my_fast {
                "fastest"
            } else {
                "ac"
            }
        } else if pending_done.is_some() {
            // Dang chấm bai moi -> vang neu chua du diem.
            "pending"
        } else if sc > 0.0 {
            "partial"
        } else {
            "wrong"
        };
        sub_states.push(json!({
            "i": i + 1,
            "weight": w,
            "score": sc,
            "state": state_s,
        }));
    }

    // Progress mode (n<=1): ty le test da cham / da dat.
    let progress = {
        let best_sub = mine
            .iter()
            .filter(|x| !matches!(x.status.as_str(), "PENDING" | "RUNNING" | "QUEUED"))
            .max_by_key(|x| x.id);
        if let Some(bs) = best_sub {
            let row = sqlx::query(
                "SELECT COUNT(*) AS done, \
                        SUM(CASE WHEN verdict = 'AC' THEN 1 ELSE 0 END) AS passed \
                 FROM submission_results WHERE submission_id=?",
            )
            .bind(bs.id)
            .fetch_one(&state.pool)
            .await?;
            let done: i64 = row.try_get("done").unwrap_or(0);
            let passed: i64 = row.try_get::<Option<i64>, _>("passed").ok().flatten().unwrap_or(0);
            json!({ "done": done, "passed": passed, "total": total_tests })
        } else if let Some(pid) = pending_id {
            let done: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM submission_results WHERE submission_id=?")
                    .bind(pid)
                    .fetch_one(&state.pool)
                    .await?;
            json!({ "done": done, "passed": 0, "total": total_tests })
        } else {
            json!({ "done": 0, "passed": 0, "total": total_tests })
        }
    };

    // Tong diem song cua toi (khong phu thuoc freeze): sum max subtask hoac diem bai tot nhat.
    let live_total: f64 = if !weights.is_empty() {
        max_sc.values().sum()
    } else {
        mine.iter()
            .filter(|x| !matches!(x.status.as_str(), "PENDING" | "RUNNING" | "QUEUED"))
            .map(|x| x.score)
            .fold(0.0f64, f64::max)
    };

    // Bang diem (rank/gap/logo/frozen) - thi sinh xem ban cong khai (show_frozen=false).
    let contest = resolve_contest(&state.pool, Some(task.contest_id)).await?;
    let k = contest.admit_k.max(0);
    let board = super::ranking::compute_board(&state.pool, contest, k, false).await?;
    let me = board.rows.iter().find(|r| r.user_id == s.user_id).cloned();
    // Rank/logo lay tu bang (co the frozen); diem hien thi dung live_total de cap nhat khi dang chấm.
    let rank = me.as_ref().map(|r| r.rank);
    let school_logo = me.as_ref().map(|r| r.school_logo.clone()).filter(|s| !s.is_empty());

    let mut gap = Value::Null;
    let mut leader = Value::Null;
    if let Some(ref m) = me {
        if let Some(first) = board.rows.first() {
            leader = json!({
                "rank": first.rank,
                "total_score": first.total,
                "name": if first.full_name.is_empty() { first.username.clone() } else { first.full_name.clone() },
            });
            if first.user_id != m.user_id {
                if let Some(idx) = board.rows.iter().position(|r| r.user_id == m.user_id) {
                    if idx > 0 {
                        let above = &board.rows[idx - 1];
                        gap = json!({
                            "to_rank": above.rank,
                            "diff": (m.total - above.total).round(),
                        });
                    }
                }
            }
        }
    }

    let now = now_ts();
    let pending_info = pending.map(|p| {
        json!({
            "id": p.id,
            "lang": p.language,
            "since_ts": p.created_ts,
            "elapsed_secs": (now - p.created_ts).max(0),
        })
    });

    Ok(Json(json!({
        "task_id": id,
        "scoring_mode": task.scoring_mode,
        "n": n,
        "max_score": task.max_score,
        "subtasks": sub_states,
        "progress": progress,
        "pending": pending_info,
        "total_score": live_total,
        "rank": rank,
        "school_logo": school_logo,
        "gap": gap,
        "leader": leader,
        "frozen": board.frozen,
    })))
}

pub async fn submit(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(req): Json<SubmitReq>,
) -> ApiResult<Json<Value>> {
    let s = require_user(&state, &headers)?;
    let lang = Lang::parse(&req.language).ok_or_else(|| ApiError::bad("language must be cpp or python"))?;
    if req.code.trim().is_empty() {
        return Err(ApiError::bad("source code is empty"));
    }
    if req.code.len() > MAX_CODE_BYTES {
        return Err(ApiError::bad("source code is larger than 256 KB"));
    }
    let row = sqlx::query(
        "SELECT t.contest_id FROM tasks t WHERE t.id=?",
    )
    .bind(req.task_id)
    .fetch_optional(&state.pool)
    .await?;
    let Some(row) = row else { return Err(ApiError::not_found("task not found")) };
    let contest_id: i64 = row.try_get("contest_id")?;
    // Cooldown nop bai: chi bat khi che do online (offline hoan toan khong giu loi).
    // `submit_cooldown_secs = 0` trong lcoj.toml hoac env de tat.
    {
        let online = state
            .tunnel
            .lock()
            .map(|st| st.mode == "online")
            .unwrap_or(false);
        let cooldown = if online { state.cfg.submit_cooldown_secs } else { 0 };
        if cooldown > 0 {
            let last: Option<i64> = sqlx::query_scalar(
                "SELECT created_at FROM submissions WHERE user_id=? AND task_id=?                  ORDER BY id DESC LIMIT 1",
            )
            .bind(s.user_id)
            .bind(req.task_id)
            .fetch_optional(&state.pool)
            .await?;
            if let Some(ts) = last {
                // since: giay da truoc tu lan nop truoc (i64); left: giay con lai.
                let since = now_ts() - ts;
                let left = cooldown as i64 - since;
                if left > 0 {
                    return Err(ApiError::new(
                        StatusCode::TOO_MANY_REQUESTS,
                        format!("nop qua nhanh, vui loi cho {left}s nua"),
                    ));
                }
            }
        }
    }
    if s.role != "admin" {
        let c = resolve_contest(&state.pool, Some(contest_id)).await?;
        let now = now_ts();
        if !started(&c, now) {
            return Err(ApiError::forbidden("contest has not started"));
        }
        if ended(&c, now) {
            return Err(ApiError::forbidden("contest has ended"));
        }
        let (active,): (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM submissions WHERE user_id=? AND status IN ('PENDING','RUNNING')",
        )
        .bind(s.user_id)
        .fetch_one(&state.pool)
        .await?;
        if active >= MAX_ACTIVE_SUBMISSIONS {
            return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "too many submissions waiting to be judged"));
        }
    }
    let (total,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM testcases WHERE task_id=?")
        .bind(req.task_id)
        .fetch_one(&state.pool)
        .await?;
    let res = sqlx::query(
        "INSERT INTO submissions (user_id, task_id, language, source_code, status, progress_total) \
         VALUES (?,?,?,?, 'PENDING', ?)",
    )
    .bind(s.user_id)
    .bind(req.task_id)
    .bind(lang.as_str())
    .bind(&req.code)
    .bind(total)
    .execute(&state.pool)
    .await?;
    let id = res.last_insert_rowid() as i64;
    judge::broadcast(&state, id, s.user_id, req.task_id, "PENDING", 0.0, 0, total).await;
    let _ = state.queue.send(id);
    Ok(Json(json!({ "id": id, "status": "PENDING" })))
}

#[derive(Deserialize)]
pub struct SubListQuery {
    pub task_id: Option<i64>,
}

pub async fn my_submissions(
    State(state): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<SubListQuery>,
) -> ApiResult<Json<Vec<Submission>>> {
    let s = require_user(&state, &headers)?;
    let rows = sqlx::query_as::<_, Submission>(&format!(
        "SELECT {SUB_COLS} FROM submissions WHERE user_id=? AND (? IS NULL OR task_id=?) ORDER BY id DESC LIMIT 50"
    ))
    .bind(s.user_id)
    .bind(q.task_id)
    .bind(q.task_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}

fn can_see(s: &SessionInfo, owner: i64) -> bool {
    s.role == "admin" || s.user_id == owner
}

pub async fn submission_detail(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let s = require_user(&state, &headers)?;
    let sub = sqlx::query_as::<_, Submission>(&format!("SELECT {SUB_COLS} FROM submissions WHERE id=?"))
        .bind(id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| ApiError::not_found("submission not found"))?;
    if !can_see(&s, sub.user_id) {
        return Err(ApiError::forbidden("not your submission"));
    }
    let extra = sqlx::query("SELECT compile_log, source_code FROM submissions WHERE id=?")
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
    let compile_log: Option<String> = extra.try_get("compile_log")?;
    let source: String = extra.try_get("source_code")?;
    let mut results = sqlx::query_as::<_, SubmissionResult>(
        "SELECT sr.idx, sr.group_name, sr.verdict, sr.time_ms, sr.memory_kb, sr.score, sr.message, \
                COALESCE(tc.subtask, 1) AS subtask, COALESCE(tc.subtask_weight, 0) AS subtask_weight \
         FROM submission_results sr LEFT JOIN testcases tc ON tc.id = sr.testcase_id \
         WHERE sr.submission_id=? ORDER BY sr.idx",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;
    if s.role != "admin" {
        // Khong lo du lieu test an: chi cho xem thong diep chi tiet o nhom sample.
        for r in results.iter_mut() {
            if r.group_name != "sample" {
                r.message = None;
            }
        }
    }
    // Thong tin che do cham de FE hien bang tong hop Subtask.
    let (scoring_mode, max_score): (String, f64) = sqlx::query_as(
        "SELECT t.scoring_mode, t.max_score FROM tasks t JOIN submissions s ON s.task_id=t.id WHERE s.id=?",
    )
    .bind(id)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(json!({
        "submission": sub,
        "compile_log": compile_log,
        "source": source,
        "results": results,
        "scoring_mode": scoring_mode,
        "max_score": max_score
    })))
}
