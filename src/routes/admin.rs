//! Quan tri giao vien: Auto Test-Gen, nap Excel, phieu PDF, CSV Top K, export Themis.

use std::collections::HashMap;
use std::io::{Cursor, Write};

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rand::Rng;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{MySqlPool, Row};
use zip::write::SimpleFileOptions;

use super::auth::{hash_password, new_salt, require_admin};
use super::contest::resolve_contest;
use super::ranking::compute_board;
use super::{ApiError, ApiResult};
use crate::judge::checker::CheckerKind;
use crate::judge::testgen::{self, TaskIo, TestGenParams};
use crate::judge::Lang;
use crate::models::{
    Contest, Submission, Task, TestcaseMeta, CONTEST_COLS, SUB_COLS, TASK_COLS,
};
use crate::teacher_tools::{csv_export, excel_import, ticket_pdf};
use crate::Shared;

const PASSWORD_ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";

fn gen_password(len: usize) -> String {
    let mut rng = rand::thread_rng();
    (0..len.clamp(4, 32))
        .map(|_| PASSWORD_ALPHABET[rng.gen_range(0..PASSWORD_ALPHABET.len())] as char)
        .collect()
}

// ---------------------------------------------------------------------------
// Ky thi
// ---------------------------------------------------------------------------

pub async fn list_contests(State(state): State<Shared>, headers: HeaderMap) -> ApiResult<Json<Vec<Contest>>> {
    require_admin(&state, &headers)?;
    let rows = sqlx::query_as::<_, Contest>(&format!("SELECT {CONTEST_COLS} FROM contests ORDER BY id DESC"))
        .fetch_all(&state.pool)
        .await?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct SaveContest {
    pub id: Option<i64>,
    pub name: String,
    pub start_ts: Option<i64>,
    pub end_ts: Option<i64>,
    pub admit_k: Option<i64>,
    pub logo_url: Option<String>,
}

pub async fn save_contest(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(req): Json<SaveContest>,
) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    if req.name.trim().is_empty() {
        return Err(ApiError::bad("contest name is required"));
    }
    let k = req.admit_k.unwrap_or(0).max(0);
    let logo = req.logo_url.unwrap_or_default();
    let id = match req.id {
        Some(id) => {
            sqlx::query(
                "UPDATE contests SET name=?, start_time=FROM_UNIXTIME(?), end_time=FROM_UNIXTIME(?), admit_k=?, logo_url=? WHERE id=?",
            )
            .bind(req.name.trim())
            .bind(req.start_ts)
            .bind(req.end_ts)
            .bind(k)
            .bind(&logo)
            .bind(id)
            .execute(&state.pool)
            .await?;
            id
        }
        None => {
            let r = sqlx::query(
                "INSERT INTO contests (name, start_time, end_time, admit_k, logo_url) \
                 VALUES (?, FROM_UNIXTIME(?), FROM_UNIXTIME(?), ?, ?)",
            )
            .bind(req.name.trim())
            .bind(req.start_ts)
            .bind(req.end_ts)
            .bind(k)
            .bind(&logo)
            .execute(&state.pool)
            .await?;
            r.last_insert_id() as i64
        }
    };
    Ok(Json(json!({ "id": id })))
}

// ---------------------------------------------------------------------------
// Bai thi
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct ContestParam {
    pub contest_id: Option<i64>,
}

pub async fn list_tasks(
    State(state): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<ContestParam>,
) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let c = resolve_contest(&state.pool, q.contest_id).await?;
    let tasks = sqlx::query_as::<_, Task>(&format!(
        "SELECT {TASK_COLS} FROM tasks WHERE contest_id=? ORDER BY position, id"
    ))
    .bind(c.id)
    .fetch_all(&state.pool)
    .await?;
    let counts: Vec<(i64, i64)> = sqlx::query_as("SELECT task_id, COUNT(*) FROM testcases GROUP BY task_id")
        .fetch_all(&state.pool)
        .await?;
    let counts: HashMap<i64, i64> = counts.into_iter().collect();
    let list: Vec<Value> = tasks
        .into_iter()
        .map(|t| {
            let n = counts.get(&t.id).copied().unwrap_or(0);
            let mut v = serde_json::to_value(&t).unwrap_or(Value::Null);
            if let Value::Object(m) = &mut v {
                m.insert("tests".into(), json!(n));
            }
            v
        })
        .collect();
    Ok(Json(json!({ "contest": c, "tasks": list })))
}

#[derive(Deserialize)]
pub struct SaveTask {
    pub id: Option<i64>,
    pub contest_id: Option<i64>,
    pub code: Option<String>,
    pub title: Option<String>,
    pub statement_text: Option<String>,
    pub time_limit_ms: Option<i64>,
    pub memory_limit_kb: Option<i64>,
    pub max_score: Option<f64>,
    pub io_mode: Option<String>,
    pub input_file: Option<String>,
    pub output_file: Option<String>,
    pub checker: Option<String>,
    pub float_eps: Option<f64>,
    pub position: Option<i64>,
}

fn valid_code(code: &str) -> bool {
    !code.is_empty() && code.len() <= 32 && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub async fn save_task(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(req): Json<SaveTask>,
) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    if let Some(m) = &req.io_mode {
        if !["auto", "stdio", "file"].contains(&m.as_str()) {
            return Err(ApiError::bad("io_mode must be auto, stdio or file"));
        }
    }
    if let Some(c) = &req.checker {
        if !["token", "float"].contains(&c.as_str()) {
            return Err(ApiError::bad("checker must be token or float"));
        }
    }
    if req.time_limit_ms.map(|v| v < 1).unwrap_or(false) || req.max_score.map(|v| v <= 0.0).unwrap_or(false) {
        return Err(ApiError::bad("time limit and max score must be positive"));
    }
    if let Some(id) = req.id {
        sqlx::query(
            "UPDATE tasks SET title=COALESCE(?,title), statement_text=COALESCE(?,statement_text), \
             time_limit_ms=COALESCE(?,time_limit_ms), memory_limit_kb=COALESCE(?,memory_limit_kb), \
             max_score=COALESCE(?,max_score), io_mode=COALESCE(?,io_mode), input_file=COALESCE(?,input_file), \
             output_file=COALESCE(?,output_file), checker=COALESCE(?,checker), float_eps=COALESCE(?,float_eps), \
             position=COALESCE(?,position) WHERE id=?",
        )
        .bind(&req.title)
        .bind(&req.statement_text)
        .bind(req.time_limit_ms)
        .bind(req.memory_limit_kb)
        .bind(req.max_score)
        .bind(&req.io_mode)
        .bind(&req.input_file)
        .bind(&req.output_file)
        .bind(&req.checker)
        .bind(req.float_eps)
        .bind(req.position)
        .bind(id)
        .execute(&state.pool)
        .await?;
        return Ok(Json(json!({ "id": id })));
    }
    let code = req.code.clone().unwrap_or_default().trim().to_ascii_uppercase();
    if !valid_code(&code) {
        return Err(ApiError::bad("task code must be 1-32 letters, digits or underscore"));
    }
    let contest = resolve_contest(&state.pool, req.contest_id).await?;
    let input_file = req.input_file.clone().filter(|s| !s.trim().is_empty()).unwrap_or(format!("{code}.INP"));
    let output_file = req.output_file.clone().filter(|s| !s.trim().is_empty()).unwrap_or(format!("{code}.OUT"));
    let res = sqlx::query(
        "INSERT INTO tasks (contest_id, code, title, statement_text, time_limit_ms, memory_limit_kb, max_score, \
         io_mode, input_file, output_file, checker, float_eps, position) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)",
    )
    .bind(contest.id)
    .bind(&code)
    .bind(req.title.clone().unwrap_or_else(|| code.clone()))
    .bind(&req.statement_text)
    .bind(req.time_limit_ms.unwrap_or(1000))
    .bind(req.memory_limit_kb.unwrap_or(262_144))
    .bind(req.max_score.unwrap_or(100.0))
    .bind(req.io_mode.clone().unwrap_or_else(|| "auto".into()))
    .bind(&input_file)
    .bind(&output_file)
    .bind(req.checker.clone().unwrap_or_else(|| "token".into()))
    .bind(req.float_eps.unwrap_or(1e-6))
    .bind(req.position.unwrap_or(0))
    .execute(&state.pool)
    .await
    .map_err(|e| {
        if e.to_string().contains("Duplicate") {
            ApiError::bad(format!("task code {code} already exists in this contest"))
        } else {
            ApiError::from(e)
        }
    })?;
    Ok(Json(json!({ "id": res.last_insert_id() as i64 })))
}

pub async fn delete_task(State(state): State<Shared>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    sqlx::query("DELETE FROM tasks WHERE id=?").bind(id).execute(&state.pool).await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn upload_statement(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    if !body.starts_with(b"%PDF") {
        return Err(ApiError::bad("file is not a PDF"));
    }
    sqlx::query("UPDATE tasks SET statement_pdf=? WHERE id=?")
        .bind(body.to_vec())
        .bind(id)
        .execute(&state.pool)
        .await?;
    Ok(Json(json!({ "ok": true, "bytes": body.len() })))
}

pub async fn list_testcases(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> ApiResult<Json<Vec<TestcaseMeta>>> {
    require_admin(&state, &headers)?;
    let rows = sqlx::query_as::<_, TestcaseMeta>(
        "SELECT id, idx, CAST(group_name AS CHAR) AS group_name, weight, \
         CAST(LENGTH(input_data) AS SIGNED) AS input_size, CAST(LENGTH(output_data) AS SIGNED) AS output_size \
         FROM testcases WHERE task_id=? ORDER BY idx",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}

// ---------------------------------------------------------------------------
// Auto Test-Gen
// ---------------------------------------------------------------------------

/// Chap nhan so nguyen hoac so thuc dang 1e18 (jq, Excel, mot so thu vien JSON xuat dang khoa hoc).
fn lenient_opt_i64<'de, D>(d: D) -> Result<Option<i64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v: Option<Value> = Option::deserialize(d)?;
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                Ok(Some(i))
            } else if let Some(f) = n.as_f64() {
                Ok(Some(f.clamp(-9.0e18, 9.0e18) as i64))
            } else {
                Err(serde::de::Error::custom("number out of range"))
            }
        }
        Some(Value::String(s)) => s
            .trim()
            .parse::<f64>()
            .map(|f| Some(f.clamp(-9.0e18, 9.0e18) as i64))
            .map_err(|_| serde::de::Error::custom("not a number")),
        Some(_) => Err(serde::de::Error::custom("expected a number")),
    }
}

#[derive(Deserialize)]
pub struct TestGenReq {
    pub code_chuan: String,
    pub language: Option<String>,
    pub sample_inp: String,
    pub sample_out: String,
    pub max_n: u64,
    #[serde(default, deserialize_with = "lenient_opt_i64")]
    pub max_val: Option<i64>,
    #[serde(default, deserialize_with = "lenient_opt_i64")]
    pub min_val: Option<i64>,
    pub num_tests: Option<usize>,
    pub structure_hint: Option<String>,
}

pub async fn testgen(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(req): Json<TestGenReq>,
) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let task = sqlx::query_as::<_, Task>(&format!("SELECT {TASK_COLS} FROM tasks WHERE id=?"))
        .bind(id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| ApiError::not_found("task not found"))?;
    let lang = Lang::parse(req.language.as_deref().unwrap_or("cpp"))
        .ok_or_else(|| ApiError::bad("language must be cpp or python"))?;
    let params = TestGenParams {
        language: lang,
        code: req.code_chuan.clone(),
        sample_inp: req.sample_inp.clone(),
        sample_out: req.sample_out.clone(),
        max_n: req.max_n,
        max_val: req.max_val.unwrap_or(1_000_000_000),
        min_val: req.min_val,
        num_tests: req.num_tests.unwrap_or(25),
        structure_hint: req.structure_hint.clone().unwrap_or_else(|| "auto".into()),
    };
    let task_io = TaskIo {
        io_mode: task.io_mode.clone(),
        input_file: task.input_file.clone(),
        output_file: task.output_file.clone(),
        checker: CheckerKind::parse(&task.checker),
        float_eps: task.float_eps,
    };
    let report = testgen::generate(&state.cfg, &task_io, &params)
        .await
        .map_err(|m| ApiError::new(axum::http::StatusCode::UNPROCESSABLE_ENTITY, m))?;

    let mut tx = state.pool.begin().await?;
    sqlx::query("DELETE FROM testcases WHERE task_id=?").bind(id).execute(&mut *tx).await?;
    for t in &report.tests {
        sqlx::query(
            "INSERT INTO testcases (task_id, idx, group_name, input_data, output_data, weight) VALUES (?,?,?,?,?,1)",
        )
        .bind(id)
        .bind(t.idx as i64)
        .bind(t.group)
        .bind(&t.input)
        .bind(&t.output)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("UPDATE tasks SET reference_lang=?, reference_code=? WHERE id=?")
        .bind(lang.as_str())
        .bind(&req.code_chuan)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    let tests: Vec<Value> = report
        .tests
        .iter()
        .map(|t| {
            json!({
                "idx": t.idx, "group": t.group, "label": t.label,
                "input_bytes": t.input.len(), "output_bytes": t.output.len()
            })
        })
        .collect();
    Ok(Json(json!({ "shape": report.shape, "warnings": report.warnings, "tests": tests })))
}

pub async fn export_themis(State(state): State<Shared>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<Response> {
    require_admin(&state, &headers)?;
    let task = sqlx::query_as::<_, Task>(&format!("SELECT {TASK_COLS} FROM tasks WHERE id=?"))
        .bind(id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| ApiError::not_found("task not found"))?;
    let rows = sqlx::query("SELECT idx, input_data, output_data FROM testcases WHERE task_id=? ORDER BY idx")
        .bind(id)
        .fetch_all(&state.pool)
        .await?;
    if rows.is_empty() {
        return Err(ApiError::bad("task has no testcases yet"));
    }
    let code = task.code.to_ascii_uppercase();
    let width = rows.len().to_string().len().max(2);
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (i, r) in rows.iter().enumerate() {
        let input: Vec<u8> = r.try_get("input_data")?;
        let output: Vec<u8> = r.try_get("output_data")?;
        let dir = format!("Tasks/{code}/Test{:0w$}", i + 1, w = width);
        let zerr = |e: zip::result::ZipError| ApiError::from(anyhow::anyhow!("zip error: {e}"));
        zip.start_file(format!("{dir}/{code}.INP"), opts).map_err(zerr)?;
        zip.write_all(&input).map_err(|e| ApiError::from(anyhow::anyhow!(e)))?;
        zip.start_file(format!("{dir}/{code}.OUT"), opts).map_err(zerr)?;
        zip.write_all(&output).map_err(|e| ApiError::from(anyhow::anyhow!(e)))?;
    }
    let bytes = zip
        .finish()
        .map_err(|e| ApiError::from(anyhow::anyhow!("zip error: {e}")))?
        .into_inner();
    Ok((
        [
            (header::CONTENT_TYPE, "application/zip".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{code}-themis.zip\"")),
        ],
        bytes,
    )
        .into_response())
}

// ---------------------------------------------------------------------------
// Tai khoan thi sinh (N dong)
// ---------------------------------------------------------------------------

async fn insert_student(
    pool: &MySqlPool,
    username: &str,
    full_name: &str,
    class_name: &str,
    password: &str,
) -> Result<bool, sqlx::Error> {
    let salt = new_salt();
    let hash = hash_password(&salt, password);
    // Luu mat khau goc vao ca initial_password (cu) va plain_ticket_pwd (moi,
    // giao vien mo HeidiSQL thay truc tiep) de khong lam gian doan cong cu cu.
    let r = sqlx::query(
        "INSERT IGNORE INTO users (username, full_name, class_name, role, salt, password_hash, initial_password, plain_ticket_pwd) \
         VALUES (?,?,?,'student',?,?,?,?)",
    )
    .bind(username)
    .bind(full_name)
    .bind(class_name)
    .bind(&salt)
    .bind(&hash)
    .bind(password)
    .bind(password)
    .execute(pool)
    .await?;
    Ok(r.rows_affected() > 0)
}

#[derive(Deserialize)]
pub struct GenUsersReq {
    pub prefix: Option<String>,
    /// So thi sinh can tao (N).
    pub n: usize,
    pub start: Option<i64>,
    pub width: Option<usize>,
    pub class_name: Option<String>,
    pub password_len: Option<usize>,
}

fn sbd_name(prefix: &str, num: i64, width: usize) -> String {
    format!("{prefix}{num:0width$}")
}

pub async fn generate_users(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(req): Json<GenUsersReq>,
) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    if req.n == 0 || req.n > 20_000 {
        return Err(ApiError::bad("n must be between 1 and 20000"));
    }
    let prefix = req.prefix.clone().unwrap_or_else(|| "TS".into());
    if prefix.len() > 20 || !prefix.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(ApiError::bad("prefix must be alphanumeric, at most 20 characters"));
    }
    let start = req.start.unwrap_or(1).max(0);
    let last = start + req.n as i64 - 1;
    let width = req.width.unwrap_or_else(|| last.to_string().len().max(3)).min(12);
    let class_name = req.class_name.clone().unwrap_or_default();
    let mut created = Vec::new();
    let mut skipped = 0usize;
    for i in 0..req.n as i64 {
        let username = sbd_name(&prefix, start + i, width);
        let password = gen_password(req.password_len.unwrap_or(6));
        let name = format!("Thi sinh {username}");
        if insert_student(&state.pool, &username, &name, &class_name, &password).await? {
            created.push(json!({ "username": username, "password": password }));
        } else {
            skipped += 1;
        }
    }
    Ok(Json(json!({ "requested": req.n, "created": created.len(), "skipped": skipped, "accounts": created })))
}

#[derive(Deserialize)]
pub struct ImportQuery {
    pub prefix: Option<String>,
    pub start: Option<i64>,
    pub width: Option<usize>,
    pub password_len: Option<usize>,
}

pub async fn import_users(
    State(state): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<ImportQuery>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let students = excel_import::parse_students(&body).map_err(ApiError::bad)?;
    let prefix = q.prefix.clone().unwrap_or_else(|| "TS".into());
    if prefix.len() > 20 || !prefix.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(ApiError::bad("prefix must be alphanumeric, at most 20 characters"));
    }
    let width = q.width.unwrap_or_else(|| (students.len() + 1).to_string().len().max(3)).min(12);
    let mut counter = q.start.unwrap_or(1).max(0);
    let mut created = Vec::new();
    let mut updated = 0usize;
    for s in &students {
        let username = match &s.sbd {
            Some(v) => v.clone(),
            None => {
                let mut candidate = sbd_name(&prefix, counter, width);
                loop {
                    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM users WHERE username=?")
                        .bind(&candidate)
                        .fetch_one(&state.pool)
                        .await?;
                    counter += 1;
                    if n == 0 {
                        break;
                    }
                    candidate = sbd_name(&prefix, counter, width);
                }
                candidate
            }
        };
        let password = gen_password(q.password_len.unwrap_or(6));
        if insert_student(&state.pool, &username, &s.full_name, &s.class_name, &password).await? {
            created.push(json!({ "username": username, "full_name": s.full_name, "password": password }));
        } else {
            sqlx::query(
                "UPDATE users SET full_name=?, class_name=? WHERE username=? AND role='student'",
            )
            .bind(&s.full_name)
            .bind(&s.class_name)
            .bind(&username)
            .execute(&state.pool)
            .await?;
            updated += 1;
        }
    }
    Ok(Json(json!({ "rows": students.len(), "created": created.len(), "updated": updated, "accounts": created })))
}

pub async fn list_users(State(state): State<Shared>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    // Doc mat khau goc tu cot plain_ticket_pwd (giao vien xem truc tiep tren HeidiSQL).
    let rows = sqlx::query(
        "SELECT id, username, full_name, class_name, CAST(role AS CHAR) AS role, plain_ticket_pwd FROM users ORDER BY role, username",
    )
    .fetch_all(&state.pool)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let id: i64 = r.try_get("id")?;
        let username: String = r.try_get("username")?;
        let full_name: String = r.try_get("full_name")?;
        let class_name: String = r.try_get("class_name")?;
        let role: String = r.try_get("role")?;
        let pw: String = r.try_get("plain_ticket_pwd")?;
        out.push(json!({
            "id": id, "username": username, "full_name": full_name,
            "class_name": class_name, "role": role, "plain_ticket_pwd": pw
        }));
    }
    Ok(Json(json!({ "count": out.len(), "users": out })))
}

#[derive(Deserialize)]
pub struct SetPasswordReq {
    pub username: String,
    pub password: String,
}

pub async fn set_password(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(req): Json<SetPasswordReq>,
) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    if req.password.len() < 4 {
        return Err(ApiError::bad("password must have at least 4 characters"));
    }
    let salt = new_salt();
    let hash = hash_password(&salt, &req.password);
    let r = sqlx::query(
        "UPDATE users SET salt=?, password_hash=?, \
         initial_password=IF(role='student', ?, ''), \
         plain_ticket_pwd=IF(role='student', ?, '') WHERE username=?",
    )
    .bind(&salt)
    .bind(&hash)
    .bind(&req.password)
    .bind(&req.password)
    .bind(&req.username)
    .execute(&state.pool)
    .await?;
    if r.rows_affected() == 0 {
        return Err(ApiError::not_found("user not found"));
    }
    Ok(Json(json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// Phieu ban PDF va CSV
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct TicketQuery {
    pub contest_id: Option<i64>,
    pub class_name: Option<String>,
}

pub async fn tickets_pdf(
    State(state): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<TicketQuery>,
) -> ApiResult<Response> {
    require_admin(&state, &headers)?;
    let contest = resolve_contest(&state.pool, q.contest_id).await?;
    let class = q.class_name.clone().unwrap_or_default();
    let rows = sqlx::query(
        "SELECT username, full_name, class_name, plain_ticket_pwd FROM users \
         WHERE role='student' AND (?='' OR class_name=?) ORDER BY username",
    )
    .bind(&class)
    .bind(&class)
    .fetch_all(&state.pool)
    .await?;
    let mut tickets = Vec::with_capacity(rows.len());
    for r in rows {
        tickets.push(ticket_pdf::Ticket {
            username: r.try_get("username")?,
            full_name: r.try_get("full_name")?,
            class_name: r.try_get("class_name")?,
            password: r.try_get("plain_ticket_pwd")?,
        });
    }
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("localhost");
    let url = format!("http://{host}");
    let pdf = ticket_pdf::render(&tickets, &contest.name, &url).map_err(|e| ApiError::from(anyhow::anyhow!(e)))?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/pdf"),
            (header::CONTENT_DISPOSITION, "attachment; filename=\"tickets.pdf\""),
        ],
        pdf,
    )
        .into_response())
}

#[derive(Deserialize)]
pub struct CsvQuery {
    pub contest_id: Option<i64>,
    pub k: Option<i64>,
}

pub async fn export_csv(
    State(state): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<CsvQuery>,
) -> ApiResult<Response> {
    require_admin(&state, &headers)?;
    let contest = resolve_contest(&state.pool, q.contest_id).await?;
    let k = q.k.unwrap_or(contest.admit_k).max(0);
    let board = compute_board(&state.pool, contest, k).await?;
    if board.pending_count > 0 {
        return Err(ApiError::new(
            axum::http::StatusCode::CONFLICT,
            format!("{} submission(s) are still PENDING or RUNNING, export is locked", board.pending_count),
        ));
    }
    let bytes = csv_export::build_csv(&board);
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (header::CONTENT_DISPOSITION, "attachment; filename=\"scoreboard.csv\""),
        ],
        bytes,
    )
        .into_response())
}

// ---------------------------------------------------------------------------
// Giam sat bai nop va cham lai
// ---------------------------------------------------------------------------

pub async fn list_submissions(State(state): State<Shared>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let rows = sqlx::query_as::<_, Submission>(&format!("SELECT {SUB_COLS} FROM submissions ORDER BY id DESC LIMIT 100"))
        .fetch_all(&state.pool)
        .await?;
    Ok(Json(json!({ "submissions": rows })))
}

pub async fn rejudge(State(state): State<Shared>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let r = sqlx::query("UPDATE submissions SET status='PENDING', score=0, progress_done=0 WHERE id=?")
        .bind(id)
        .execute(&state.pool)
        .await?;
    if r.rows_affected() == 0 {
        return Err(ApiError::not_found("submission not found"));
    }
    let _ = state.queue.send(id);
    Ok(Json(json!({ "queued": 1 })))
}

pub async fn rejudge_task(State(state): State<Shared>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let ids: Vec<(i64,)> = sqlx::query_as("SELECT id FROM submissions WHERE task_id=? ORDER BY id")
        .bind(id)
        .fetch_all(&state.pool)
        .await?;
    sqlx::query("UPDATE submissions SET status='PENDING', score=0, progress_done=0 WHERE task_id=?")
        .bind(id)
        .execute(&state.pool)
        .await?;
    for (sid,) in &ids {
        let _ = state.queue.send(*sid);
    }
    Ok(Json(json!({ "queued": ids.len() })))
}
