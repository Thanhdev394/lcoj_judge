//! Quan tri giao vien: Auto Test-Gen, nap Excel, phieu PDF, CSV Top K, export Themis.

use std::collections::HashMap;
use std::io::{Cursor, Read, Write};

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rand::Rng;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{Row, SqlitePool};
use zip::write::SimpleFileOptions;

use super::auth::{hash_password, new_salt, require_admin};
use super::contest::resolve_contest;
use super::ranking::compute_board;
use super::{ApiError, ApiResult};
use crate::config::Config;
use crate::judge::checker::CheckerKind;
use crate::judge::testgen::{self, TaskIo, TestGenParams};
use crate::judge::Lang;
use crate::models::{
    Contest, Submission, Task, TestcaseMeta, CONTEST_COLS, SUB_COLS, TASK_COLS,
};
use crate::teacher_tools::{csv_export, excel_import, ticket_pdf};
use crate::Shared;

// Bo sinh mat khau: chu hoa + chu thuong + so, loai cac ky tu de nhem khi in
// phieu bao danh (0, O, o, 1, l, I).
const PASSWORD_UPPER: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ"; // A-Z loai O, I
const PASSWORD_LOWER: &[u8] = b"abcdefghijkmnpqrstuvwxyz"; // a-z loai o, l
const PASSWORD_DIGIT: &[u8] = b"23456789"; // 0-9 loai 0, 1

/// Sinh mat khau ngau nhien 6-8 ky tu, dam bao it nhat 1 chu hoa,
/// 1 chu thuong va 1 chu so.
fn gen_password(len: usize) -> String {
    use rand::seq::SliceRandom;
    let len = len.clamp(6, 8);
    let mut rng = rand::thread_rng();
    let mut chars: Vec<u8> = vec![
        PASSWORD_UPPER[rng.gen_range(0..PASSWORD_UPPER.len())],
        PASSWORD_LOWER[rng.gen_range(0..PASSWORD_LOWER.len())],
        PASSWORD_DIGIT[rng.gen_range(0..PASSWORD_DIGIT.len())],
    ];
    let all: Vec<u8> = PASSWORD_UPPER
        .iter()
        .chain(PASSWORD_LOWER.iter())
        .chain(PASSWORD_DIGIT.iter())
        .copied()
        .collect();
    while chars.len() < len {
        chars.push(all[rng.gen_range(0..all.len())]);
    }
    chars.shuffle(&mut rng);
    chars.into_iter().map(|c| c as char).collect()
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
    /// 1 = bat webcam giam sat tren cong thi sinh, 0/None = tat (mac dinh).
    pub enable_webcam: Option<i64>,
    /// So phut dong bang truoc ket thuc (0 = tat).
    pub freeze_minutes: Option<i64>,
    /// 0 = auto, 1 = dong bang buoc, 2 = tat dong bang.
    pub is_frozen: Option<i64>,
    /// 1 = cho phep thi sinh tu sua Ho ten / Lop / Truong, 0 = khoa (mac dinh).
    pub allow_student_profile_edit: Option<i64>,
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
    let webcam = req.enable_webcam.unwrap_or(0).clamp(0, 1);
    let freeze_minutes = req.freeze_minutes.unwrap_or(0).max(0);
    let is_frozen = req.is_frozen.unwrap_or(0).clamp(0, 2);
    let allow_profile_edit = req.allow_student_profile_edit.unwrap_or(0).clamp(0, 1);
    let id = match req.id {
        Some(id) => {
            sqlx::query(
                "UPDATE contests SET name=?, start_time=?, end_time=?, admit_k=?, logo_url=?, \
                 enable_webcam=?, freeze_minutes=?, is_frozen=?, allow_student_profile_edit=? WHERE id=?",
            )
            .bind(req.name.trim())
            .bind(req.start_ts)
            .bind(req.end_ts)
            .bind(k)
            .bind(&logo)
            .bind(webcam)
            .bind(freeze_minutes)
            .bind(is_frozen)
            .bind(allow_profile_edit)
            .bind(id)
            .execute(&state.pool)
            .await?;
            id
        }
        None => {
            let r = sqlx::query(
                "INSERT INTO contests (name, start_time, end_time, admit_k, logo_url, enable_webcam, \
                 freeze_minutes, is_frozen, allow_student_profile_edit) VALUES (?,?,?,?,?,?,?,?,?)",
            )
            .bind(req.name.trim())
            .bind(req.start_ts)
            .bind(req.end_ts)
            .bind(k)
            .bind(&logo)
            .bind(webcam)
            .bind(freeze_minutes)
            .bind(is_frozen)
            .bind(allow_profile_edit)
            .execute(&state.pool)
            .await?;
            r.last_insert_rowid() as i64
        }
    };
    Ok(Json(json!({ "id": id })))
}

// ---------------------------------------------------------------------------
// Dong bang / giai bang (Scoreboard Freeze chuan ICPC)
// ---------------------------------------------------------------------------

/// Dong bang ngay: ket qua nop sau thoi diem nay bi an tren bang cong khai.
pub async fn freeze_contest(State(state): State<Shared>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    sqlx::query("UPDATE contests SET is_frozen=1, freeze_at=strftime('%s','now') WHERE id=?")
        .bind(id)
        .execute(&state.pool)
        .await?;
    let _ = state.events.send("{\"type\":\"resync\"}".to_string());
    Ok(Json(json!({ "frozen": true })))
}

/// Giai bang: tat dong bang, bang cong khai hien that ket qua ngay.
pub async fn unfreeze_contest(State(state): State<Shared>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    sqlx::query("UPDATE contests SET is_frozen=2, freeze_at=NULL WHERE id=?")
        .bind(id)
        .execute(&state.pool)
        .await?;
    let _ = state.events.send("{\"type\":\"resync\"}".to_string());
    Ok(Json(json!({ "frozen": false })))
}

// ---------------------------------------------------------------------------
// May cham (Judge)
// ---------------------------------------------------------------------------

async fn tool_version(program: &str, flag: &str) -> (String, String) {
    let out = tokio::process::Command::new(program)
        .arg(flag)
        .output()
        .await;
    match out {
        Ok(o) => {
            let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
            if text.trim().is_empty() {
                text = String::from_utf8_lossy(&o.stderr).into_owned();
            }
            let first = text.lines().next().unwrap_or("").trim().to_string();
            (first, String::new())
        }
        Err(e) => (String::new(), format!("khong chay duoc: {e}")),
    }
}

/// GET /api/admin/judge/status - thong tin may cham cho tab Admin.
pub async fn judge_status(State(state): State<Shared>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let (gpp_ver, gpp_err) = tool_version(&state.cfg.tools.gpp, "--version").await;
    let gcc_path = state.cfg.tools.gpp.replace("g++", "gcc");
    let (gcc_ver, gcc_err) = tool_version(&gcc_path, "--version").await;
    let (py_ver, py_err) = tool_version(&state.cfg.tools.python, "--version").await;

    // Quyen ghi thu tam.
    let temp_ok = tempfile::tempdir()
        .and_then(|d| std::fs::write(d.path().join("probe.txt"), b"ok"))
        .is_ok();

    let stats = state.judge.stats();
    let pending: i64 =
        sqlx::query("SELECT COUNT(*) FROM submissions WHERE status='PENDING' OR status='RUNNING'")
            .fetch_one(&state.pool)
            .await
            .map(|r| r.try_get::<i64, _>(0).unwrap_or(0))
            .unwrap_or(0);
    let avg_ms = if stats.judged_total > 0 {
        stats.time_sum_ms / stats.judged_total
    } else {
        0
    };

    // Thu muc chua lcoj.db (dung de do dung luong con trong).
    let db_path = state.cfg.database.url.clone();
    let db_file = db_path
        .trim_start_matches("sqlite:")
        .trim_start_matches("//")
        .to_string();
    let disk_free = crate::system_info::disk_free_mb(std::path::Path::new(&db_file)).or_else(|| {
        // Duong dan tuong doi → dung thu muc hien tai.
        crate::system_info::disk_free_mb(std::path::Path::new("."))
    });

    let (version, git_hash, build_date) = crate::system_info::build_info();
    let lan_ips: Vec<String> = crate::lan_ipv4s().iter().map(|ip| ip.to_string()).collect();

    let sandbox_desc = if cfg!(windows) {
        "Win32 Job Objects (CPU micro-giay, RAM tien trinh + job, chong WER, OLE truc tiep)".to_string()
    } else {
        "Linux setrlimit (CPU, AS headroom, stack 512MB, FSIZE) + /proc RSS/CPU/OLE monitor".to_string()
    };

    let admin_default_password = super::auth::is_admin_default_password(&state.pool).await;

    Ok(Json(json!({
        "tools": {
            "gpp": { "path": state.cfg.tools.gpp, "version": gpp_ver, "error": gpp_err },
            "gcc": { "path": gcc_path, "version": gcc_ver, "error": gcc_err },
            "python": { "path": state.cfg.tools.python, "version": py_ver, "error": py_err },
        },
        "sandbox": sandbox_desc,
        "testlib": {
            "embedded": true,
            "bytes": crate::judge::compiler::TESTLIB_H.len(),
        },
        "temp_writable": temp_ok,
        "queue": {
            "workers": stats.workers,
            "running": stats.running,
            "pending": pending,
            "judged_total": stats.judged_total,
            "avg_ms": avg_ms,
        },
        "system": {
            "os": std::env::consts::OS,
            "cpu_cores": crate::system_info::cpu_cores(),
            "ram_free_mb": crate::system_info::ram_free_mb(),
            "disk_free_mb": disk_free,
            "uptime_sec": crate::system_info::uptime_sec(),
        },
        "build": {
            "version": version,
            "git_hash": git_hash,
            "build_date": build_date,
        },
        "db_file": db_file,
        "lan_ips": lan_ips,
        "port": state.cfg.server.port,
        "admin_default_password": admin_default_password,
    })))
}

#[derive(Deserialize)]
pub struct WorkersReq {
    pub workers: i64,
}

/// POST /api/admin/judge/workers - chinh so bai cham dong thoi tai cho.
pub async fn judge_workers(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(req): Json<WorkersReq>,
) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let w = req.workers.clamp(1, 64);
    state
        .judge
        .workers
        .store(w as usize, std::sync::atomic::Ordering::SeqCst);
    state.judge.notify_workers();
    Ok(Json(json!({ "workers": w })))
}

async fn selftest_one(cfg: &Config, lang: crate::judge::Lang, src: &str) -> Value {
    use std::time::Instant;
    let dir = match tempfile::Builder::new().prefix("lcoj-st-").tempdir_in(cfg.work_root()) {
        Ok(d) => d,
        Err(e) => {
            return json!({ "ok": false, "stage": "temp", "message": format!("{e:#}") });
        }
    };
    let t0 = Instant::now();
    let prog = match crate::judge::compile(cfg, lang, src, dir.path()).await {
        Ok(p) => p,
        Err(log) => {
            return json!({ "ok": false, "stage": "compile", "compile_ms": t0.elapsed().as_millis(), "message": log });
        }
    };
    let compile_ms = t0.elapsed().as_millis();
    let io = crate::judge::resolve_io("stdio", "A.INP", "A.OUT", src, lang);
    let input = b"1 2\n".to_vec();
    let t1 = Instant::now();
    let run = crate::judge::execute_case(
        &prog,
        &io,
        input,
        5_000,
        256 * 1024,
        cfg.judge.max_output_bytes,
        dir.path().join("case"),
    )
    .await;
    let run_ms = t1.elapsed().as_millis();
    let run = match run {
        Ok(r) => r,
        Err(e) => {
            return json!({ "ok": false, "stage": "run", "compile_ms": compile_ms, "message": e });
        }
    };
    let run_ok = run.verdict == crate::sandbox::RunVerdict::Ok;
    let check = crate::judge::checker::check(
        crate::judge::checker::CheckerKind::Token,
        1e-6,
        b"3\n",
        &run.output,
    );
    let msg = if !run_ok {
        format!("verdict={}: {}", crate::judge::verdict_code(run.verdict), run.diagnostic)
    } else {
        check.as_ref().err().cloned().unwrap_or_default()
    };
    json!({
        "ok": run_ok && check.is_ok(),
        "compile_ms": compile_ms,
        "run_ms": run_ms,
        "verdict": crate::judge::verdict_code(run.verdict),
        "message": msg,
    })
}

/// POST /api/admin/judge/selftest - bien dich + chay A+B qua dung pipeline sandbox + kiem tra bo cham.
pub async fn judge_selftest(State(state): State<Shared>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    const CPP_SRC: &str = "#include <iostream>\nint main(){long long a,b;if(!(std::cin>>a>>b))return 0;std::cout<<a+b<<'\\n';}\n";
    const PY_SRC: &str = "a,b=map(int,input().split())\nprint(a+b)\n";
    let cfg = state.cfg.clone();
    let cpp = selftest_one(&cfg, crate::judge::Lang::Cpp, CPP_SRC).await;
    let python = selftest_one(&cfg, crate::judge::Lang::Python, PY_SRC).await;
    let float_ok = crate::judge::checker::float_check(b"1.0", b"2.0", 0.5).is_err()
        && crate::judge::checker::float_check(b"3.1415926", b"3.1415927", 1e-6).is_ok();
    let bom_ok = crate::judge::checker::token_check(b"\xef\xbb\xbf3\n", b"3\n").is_ok();
    let lines_ok = crate::judge::checker::lines_check(b"a  b\nc\n", b"a  b \r\nc\n\n").is_ok()
        && crate::judge::checker::lines_check(b"a  b\n", b"a b\n").is_err();
    let ok = cpp["ok"] == true && python["ok"] == true && float_ok && bom_ok && lines_ok;
    Ok(Json(json!({
        "ok": ok,
        "cpp": cpp,
        "python": python,
        "accuracy_checks": {
            "float_icpc": float_ok,
            "utf8_bom": bom_ok,
            "lines_strict": lines_ok,
        }
    })))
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
    let weights = crate::models::subtask_weights(&state.pool).await.unwrap_or_default();
    let list: Vec<Value> = tasks
        .into_iter()
        .map(|t| {
            let n = counts.get(&t.id).copied().unwrap_or(0);
            let mut v = crate::models::task_json(&t);
            if let Value::Object(m) = &mut v {
                m.insert("tests".into(), json!(n));
                if t.scoring_mode == "subtask" {
                    if let Some(w) = weights.get(&t.id) {
                        m.insert("subtask_weights".into(), json!(w));
                    }
                }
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
    pub input_spec: Option<String>,
    pub output_spec: Option<String>,
    pub note_text: Option<String>,
    pub sample_input: Option<String>,
    pub sample_output: Option<String>,
    /// 'diff' (mac dinh) hoac 'cpp' (Custom Checker C++ testlib).
    pub checker_mode: Option<String>,
    /// Nguon C++ cua custom checker (chi dung khi checker_mode = 'cpp').
    pub checker_code: Option<String>,
    /// Che do cham diem: 'test' (mac dinh) hoac 'subtask' (chom gom IOI/VOI).
    pub scoring_mode: Option<String>,
    /// Nhieu cum Sample DMOJ (input/output/note rieng). Co gia tri thi backend
    /// luu vao samples_json va dong bo samples[0] vao sample_input/sample_output.
    pub samples: Option<Vec<crate::models::SampleEntry>>,
    /// Muc Rang buoc & Phan bo diem (Subtasks).
    pub constraints_text: Option<String>,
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
    if let Some(m) = &req.scoring_mode {
        if !["test", "subtask"].contains(&m.as_str()) {
            return Err(ApiError::bad("scoring_mode must be test or subtask"));
        }
    }
    let checker_lang = match req.checker_mode.as_deref() {
        None => None,
        Some("cpp") => Some("cpp".to_string()),
        Some("lines") => Some("lines".to_string()),
        Some("icase") => Some("icase".to_string()),
        Some("diff") | Some("") => Some("diff".to_string()),
        Some(other) => return Err(ApiError::bad(format!("unknown checker mode: {other}"))),
    };
    if let Some(code) = &req.checker_code {
        if code.len() > 200_000 {
            return Err(ApiError::bad("checker code too large"));
        }
    }
    if req.time_limit_ms.map(|v| v < 1).unwrap_or(false) || req.max_score.map(|v| v <= 0.0).unwrap_or(false) {
        return Err(ApiError::bad("time limit and max score must be positive"));
    }
    // Dong bo 2 chieu: luu danh sach samples moi vao samples_json va copy
    // phan tu dau tien vao 2 cot cu (sample_input/sample_output) de tab
    // Tu sinh test van doc duoc.
    let mut sample_input = req.sample_input.clone();
    let mut sample_output = req.sample_output.clone();
    let samples_json = match &req.samples {
        Some(list) if !list.is_empty() => {
            sample_input = Some(list[0].input.clone());
            sample_output = Some(list[0].output.clone());
            serde_json::to_string(list).map_err(|e| ApiError::bad(format!("samples invalid: {e}")))?
        }
        _ => String::new(),
    };
    if let Some(id) = req.id {
        sqlx::query(
            "UPDATE tasks SET title=COALESCE(?,title), statement_text=COALESCE(?,statement_text), \
             time_limit_ms=COALESCE(?,time_limit_ms), memory_limit_kb=COALESCE(?,memory_limit_kb), \
             max_score=COALESCE(?,max_score), io_mode=COALESCE(?,io_mode), input_file=COALESCE(?,input_file), \
             output_file=COALESCE(?,output_file), checker=COALESCE(?,checker), float_eps=COALESCE(?,float_eps), \
             position=COALESCE(?,position), input_spec=COALESCE(?,input_spec), output_spec=COALESCE(?,output_spec), \
             note_text=COALESCE(?,note_text), sample_input=COALESCE(?,sample_input), \
             sample_output=COALESCE(?,sample_output), \
             samples_json=CASE WHEN ? THEN ? ELSE samples_json END, \
             constraints_text=COALESCE(?,constraints_text), \
             checker_lang=COALESCE(?,checker_lang), checker_code=COALESCE(?,checker_code), \
             scoring_mode=COALESCE(?,scoring_mode) WHERE id=?",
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
        .bind(&req.input_spec)
        .bind(&req.output_spec)
        .bind(&req.note_text)
        .bind(&sample_input)
        .bind(&sample_output)
        .bind(!samples_json.is_empty())
        .bind(&samples_json)
        .bind(&req.constraints_text)
        .bind(&checker_lang)
        .bind(&req.checker_code)
        .bind(&req.scoring_mode)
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
         io_mode, input_file, output_file, checker, float_eps, position, input_spec, output_spec, note_text, \
         sample_input, sample_output, samples_json, constraints_text, checker_lang, checker_code, scoring_mode) \
         VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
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
    .bind(&req.input_spec)
    .bind(&req.output_spec)
    .bind(&req.note_text)
    .bind(&sample_input)
    .bind(&sample_output)
    .bind(&samples_json)
    // constraints_text NOT NULL - payload cu khong co khoa thi dung rong.
    .bind(req.constraints_text.clone().unwrap_or_default())
    .bind(checker_lang.unwrap_or_else(|| "diff".into()))
    .bind(req.checker_code.clone().unwrap_or_default())
    .bind(req.scoring_mode.clone().unwrap_or_else(|| "test".into()))
    .execute(&state.pool)
    .await
    .map_err(|e| {
        if e.to_string().contains("Duplicate") {
            ApiError::bad(format!("task code {code} already exists in this contest"))
        } else {
            ApiError::from(e)
        }
    })?;
    Ok(Json(json!({ "id": res.last_insert_rowid() as i64 })))
}

pub async fn delete_task(State(state): State<Shared>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    sqlx::query("DELETE FROM tasks WHERE id=?").bind(id).execute(&state.pool).await?;
    Ok(Json(json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// De bai dinh kem: PDF hoac nhieu anh (toi da 20 MB)
// ---------------------------------------------------------------------------

const MAX_STATEMENT_BYTES: usize = 20 * 1024 * 1024;
const MAX_STATEMENT_PAGES: usize = 50;
const ALLOWED_STATEMENT_TYPES: &[&str] = &["application/pdf", "image/png", "image/jpeg", "image/webp"];

/// Giai ma Base64 (RFC 4648, bo qua dau '=' va khoang trang).
fn b64_decode(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4 + 3);
    let mut acc: u32 = 0;
    let mut bits = 0u32;
    for ch in input.chars() {
        let v = match ch {
            'A'..='Z' => ch as u32 - 'A' as u32,
            'a'..='z' => ch as u32 - 'a' as u32 + 26,
            '0'..='9' => ch as u32 - '0' as u32 + 52,
            '+' => 62,
            '/' => 63,
            '=' | ' ' | '\n' | '\r' | '\t' => continue,
            _ => return Err(format!("ky tu base64 khong hop le: '{ch}'")),
        };
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xFF) as u8);
        }
        acc &= (1u32 << bits) - 1;
    }
    Ok(out)
}

/// Kiem tra magic so cua tung dinh dang de bao loi som.
fn looks_like(content_type: &str, data: &[u8]) -> bool {
    match content_type {
        "application/pdf" => data.starts_with(b"%PDF"),
        "image/png" => data.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]),
        "image/jpeg" => data.len() > 3 && data[0] == 0xFF && data[1] == 0xD8 && data[2] == 0xFF,
        "image/webp" => data.len() > 12 && data.starts_with(b"RIFF") && &data[8..12] == b"WEBP",
        _ => false,
    }
}

#[derive(Deserialize)]
pub struct StatementPageIn {
    pub content_type: String,
    pub data_base64: String,
}

#[derive(Deserialize)]
pub struct StatementUploadReq {
    pub pages: Vec<StatementPageIn>,
}

/// Nop de bai: JSON {pages:[{content_type, data_base64}]} (nhieu anh hoac PDF),
/// hoac body thô bat dau bang % backward-compatible %PDF (truoc day).
pub async fn upload_statement(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let pages: Vec<(String, Vec<u8>)> = if body.starts_with(b"%PDF") {
        vec![("application/pdf".to_string(), body.to_vec())]
    } else {
        let req: StatementUploadReq = serde_json::from_slice(&body)
            .map_err(|e| ApiError::bad(format!("invalid statement JSON: {e}")))?;
        if req.pages.is_empty() {
            return Err(ApiError::bad("pages is empty"));
        }
        if req.pages.len() > MAX_STATEMENT_PAGES {
            return Err(ApiError::bad(format!("at most {MAX_STATEMENT_PAGES} pages")));
        }
        let mut out = Vec::with_capacity(req.pages.len());
        let mut total = 0usize;
        for p in req.pages {
            if !ALLOWED_STATEMENT_TYPES.contains(&p.content_type.as_str()) {
                return Err(ApiError::bad(
                    "content_type must be application/pdf, image/png, image/jpeg or image/webp",
                ));
            }
            let data = b64_decode(&p.data_base64).map_err(ApiError::bad)?;
            if data.is_empty() {
                return Err(ApiError::bad("page data is empty"));
            }
            total += data.len();
            if total > MAX_STATEMENT_BYTES {
                return Err(ApiError::bad("statement larger than 20 MB"));
            }
            if !looks_like(&p.content_type, &data) {
                return Err(ApiError::bad(format!("data does not match {}", p.content_type)));
            }
            out.push((p.content_type, data));
        }
        out
    };
    let mut tx = state.pool.begin().await?;
    sqlx::query("DELETE FROM task_statement_pages WHERE task_id=?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    for (page_no, (content_type, data)) in pages.iter().enumerate() {
        sqlx::query(
            "INSERT INTO task_statement_pages (task_id, page_no, content_type, data) VALUES (?,?,?,?)",
        )
        .bind(id)
        .bind(page_no as i64)
        .bind(content_type)
        .bind(data)
        .execute(&mut *tx)
        .await?;
    }
    // Giu cot cu statement_pdf dong thoi de DB Browser for SQLite va cac endpoint cu van doc duoc.
    let legacy_pdf: Option<Vec<u8>> = if pages[0].0 == "application/pdf" {
        Some(pages[0].1.clone())
    } else {
        None
    };
    sqlx::query("UPDATE tasks SET statement_pdf=? WHERE id=?")
        .bind(legacy_pdf)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true, "pages": pages.len(), "bytes": pages.iter().map(|p| p.1.len()).sum::<usize>() })))
}

/// Xoa toan bo de bai dinh kem cua bai.
pub async fn delete_statement(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let mut tx = state.pool.begin().await?;
    sqlx::query("DELETE FROM task_statement_pages WHERE task_id=?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE tasks SET statement_pdf=NULL WHERE id=?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn list_testcases(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> ApiResult<Json<Vec<TestcaseMeta>>> {
    require_admin(&state, &headers)?;
    let rows = sqlx::query_as::<_, TestcaseMeta>(
        "SELECT id, idx, group_name, weight, \
         LENGTH(input_data) AS input_size, LENGTH(output_data) AS output_size, \
         subtask, subtask_weight \
         FROM testcases WHERE task_id=? ORDER BY idx",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}

// ---------------------------------------------------------------------------
// Tai len bo test co san (zip hoac nhieu tep) + quan ly test le
// ---------------------------------------------------------------------------

const MAX_TEST_FILE_BYTES: usize = 20 * 1024 * 1024;

/// Doc toan bo tệp .zip thanh danh sach (ten trong zip, noi dung).
fn read_zip_entries(data: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(data)).map_err(|e| format!("zip khong hop le: {e}"))?;
    let mut out = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| format!("doc zip: {e}"))?;
        if entry.is_dir() {
            continue;
        }
        if entry.size() as usize > MAX_TEST_FILE_BYTES {
            continue;
        }
        let name = entry.name().to_string();
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).map_err(|e| format!("doc zip {name}: {e}"))?;
        out.push((name, buf));
    }
    Ok(out)
}

/// Ghep cac tep .inp/.out thanh cap theo khoa (khong phan biet hoa thuong).
/// - Cau truc phang DMOJ: `01.inp` + `01.out` -> khoa `01`.
/// - Cau truc Themis: `.../Test01/SUM.INP` + `.../Test01/SUM.OUT` -> khoa lay so
///   trong thu muc `Test01` (vi cac file trong moi thu muc deu cung ten bai).
/// - Thu muc khac (`bai/01.inp`) -> khoa la tien to ten tep.
/// Tra ve (cap da ghep sap xep theo so neu duoc, so tep bi bo qua vi thieu cap).
fn pair_test_files(files: Vec<(String, Vec<u8>)>) -> (Vec<(String, Vec<u8>, Vec<u8>)>, usize) {
    use std::collections::HashMap;
    let mut inputs: HashMap<String, Vec<u8>> = HashMap::new();
    let mut outputs: HashMap<String, Vec<u8>> = HashMap::new();
    let mut skipped = 0usize;
    for (name, data) in files {
        let norm = name.replace('\\', "/");
        let (dir_part, fname) = match norm.rsplit_once('/') {
            Some((d, f)) => (d, f.to_string()),
            None => ("", norm.clone()),
        };
        let Some((stem, ext)) = fname.rsplit_once('.') else {
            skipped += 1;
            continue;
        };
        let stem = stem.to_lowercase();
        if stem.is_empty() {
            skipped += 1;
            continue;
        }
        // Thu muc dang Test01 / TEST12 thi dung so trong thu muc lam khoa.
        let dir_name = dir_part.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
        let key = if dir_name.starts_with("test") {
            let rest = &dir_name[4..];
            if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
                rest.to_string()
            } else {
                stem.clone()
            }
        } else {
            stem.clone()
        };
        match ext.to_ascii_lowercase().as_str() {
            "inp" => {
                inputs.insert(key, data);
            }
            "out" => {
                outputs.insert(key, data);
            }
            _ => {} // tep khac (README, ...) thi bo qua khong dem loi
        }
    }
    let mut keys: Vec<String> = inputs
        .keys()
        .filter(|k| outputs.contains_key(*k))
        .cloned()
        .collect();
    keys.sort_by(|a, b| match (a.parse::<u64>(), b.parse::<u64>()) {
        (Ok(x), Ok(y)) => x.cmp(&y),
        _ => a.cmp(b),
    });
    let matched = keys.len();
    let unpaired = (inputs.len() - matched) + (outputs.len() - matched);
    let pairs = keys
        .into_iter()
        .map(|k| {
            let input = inputs.remove(&k).unwrap_or_default();
            let output = outputs.remove(&k).unwrap_or_default();
            (k, input, output)
        })
        .collect();
    (pairs, skipped + unpaired)
}

#[derive(Deserialize)]
pub struct TestUploadFile {
    pub name: String,
    pub data_base64: String,
}

#[derive(Deserialize)]
pub struct TestUploadReq {
    pub zip_base64: Option<String>,
    pub files: Option<Vec<TestUploadFile>>,
}

/// Tai len bo test: gui {zip_base64} hoac {files:[{name, data_base64}]}.
/// Cat cap theo tien to ten tep va append vao testcases (khong xoa test cu).
pub async fn upload_testcases(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(req): Json<TestUploadReq>,
) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    if let Some(z) = req.zip_base64.filter(|s| !s.trim().is_empty()) {
        let data = b64_decode(&z).map_err(ApiError::bad)?;
        files.extend(read_zip_entries(&data).map_err(ApiError::bad)?);
    }
    if let Some(list) = req.files {
        if files.is_empty() && list.is_empty() {
            return Err(ApiError::bad("no files uploaded"));
        }
        let mut total = 0usize;
        for f in list {
            let data = b64_decode(&f.data_base64).map_err(ApiError::bad)?;
            total += data.len();
            if total > 64 * 1024 * 1024 {
                return Err(ApiError::bad("uploaded files larger than 64 MB"));
            }
            files.push((f.name, data));
        }
    }
    if files.is_empty() {
        return Err(ApiError::bad("no files uploaded"));
    }
    let (pairs, skipped) = pair_test_files(files);
    if pairs.is_empty() {
        return Err(ApiError::bad("khong ghep duoc cap .inp/.o tu cac tep da tai len"));
    }
    let (max_idx, has_sample): (i64, i64) = sqlx::query_as(
        "SELECT COALESCE(MAX(idx), 0), COALESCE(SUM(CASE WHEN group_name='sample' THEN 1 ELSE 0 END), 0) \
         FROM testcases WHERE task_id=?",
    )
    .bind(id)
    .fetch_one(&state.pool)
    .await?;
    let mut tx = state.pool.begin().await?;
    let mut imported = 0usize;
    for (i, (_key, input, output)) in pairs.into_iter().enumerate() {
        let group = if max_idx == 0 && i == 0 && has_sample == 0 { "sample" } else { "corner" };
        sqlx::query(
            "INSERT INTO testcases (task_id, idx, group_name, input_data, output_data, weight) VALUES (?,?,?,?,?,1)",
        )
        .bind(id)
        .bind(max_idx + 1 + i as i64)
        .bind(group)
        .bind(input)
        .bind(output)
        .execute(&mut *tx)
        .await?;
        imported += 1;
    }
    tx.commit().await?;
    Ok(Json(json!({ "imported": imported, "skipped": skipped })))
}

#[derive(Deserialize)]
pub struct ManualTestReq {
    pub group: Option<String>,
    pub input: String,
    pub output: String,
}

/// Them mot cap test thu cong.
pub async fn add_testcase(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(req): Json<ManualTestReq>,
) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let group = req.group.unwrap_or_else(|| "corner".into());
    if !["sample", "corner", "overflow", "stress"].contains(&group.as_str()) {
        return Err(ApiError::bad("group must be sample, corner, overflow or stress"));
    }
    if req.input.len() > MAX_TEST_FILE_BYTES || req.output.len() > MAX_TEST_FILE_BYTES {
        return Err(ApiError::bad("test data larger than 20 MB"));
    }
    let (max_idx,): (i64,) =
        sqlx::query_as("SELECT COALESCE(MAX(idx), 0) FROM testcases WHERE task_id=?")
            .bind(id)
            .fetch_one(&state.pool)
            .await?;
    let res = sqlx::query(
        "INSERT INTO testcases (task_id, idx, group_name, input_data, output_data, weight) VALUES (?,?,?,?,?,1)",
    )
    .bind(id)
    .bind(max_idx + 1)
    .bind(&group)
    .bind(req.input.as_bytes())
    .bind(req.output.as_bytes())
    .execute(&state.pool)
    .await?;
    Ok(Json(json!({ "id": res.last_insert_rowid() as i64, "idx": max_idx + 1 })))
}

/// Xoa mot test.
pub async fn delete_testcase(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(tc): Path<i64>,
) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let r = sqlx::query("DELETE FROM testcases WHERE id=?")
        .bind(tc)
        .execute(&state.pool)
        .await?;
    if r.rows_affected() == 0 {
        return Err(ApiError::not_found("testcase not found"));
    }
    Ok(Json(json!({ "ok": true })))
}

/// Xem truoc noi dung input/output cua mot test (text/plain).
pub async fn testcase_data(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(tc): Path<i64>,
    Query(q): Query<TestcaseDataQuery>,
) -> ApiResult<Response> {
    require_admin(&state, &headers)?;
    let column = match q.kind.as_deref().unwrap_or("input") {
        "input" => "input_data",
        "output" => "output_data",
        other => return Err(ApiError::bad(format!("unknown kind '{other}'"))),
    };
    // column la hang so tuy chon trong danh sach an toan, khong phai du lieu nguoi dung.
    let row = sqlx::query(&format!("SELECT {column} AS data FROM testcases WHERE id=?"))
        .bind(tc)
        .fetch_optional(&state.pool)
        .await?;
    let Some(row) = row else { return Err(ApiError::not_found("testcase not found")) };
    let data: Vec<u8> = row.try_get("data")?;
    Ok((
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        data,
    )
        .into_response())
}

#[derive(Deserialize)]
pub struct TestcaseDataQuery {
    pub kind: Option<String>,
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
    /// Dinh dang chia Subtask (VOI/HSG): rong thi dung che do 1 gioi han chung.
    #[serde(default)]
    pub subtasks: Option<Vec<SubTaskGen>>,
}

/// Cau hinh 1 hang Subtask trong bang sinh test chia nhom.
#[derive(Deserialize, Clone)]
pub struct SubTaskGen {
    pub num_tests: usize,
    pub weight: f64,
    pub max_n: u64,
    #[serde(default, deserialize_with = "lenient_opt_i64")]
    pub min_val: Option<i64>,
    #[serde(default, deserialize_with = "lenient_opt_i64")]
    pub max_val: Option<i64>,
    /// general | positive | ascending | equal | boundary.
    #[serde(default)]
    pub special: Option<String>,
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
        // null / <=0 → generate() suy tu sample hoac mac dinh 1e9.
        max_val: req.max_val.unwrap_or(0),
        min_val: req.min_val,
        num_tests: req.num_tests.unwrap_or(25),
        structure_hint: req.structure_hint.clone().unwrap_or_else(|| "auto".into()),
        special: "general".into(),
    };
    let task_io = TaskIo {
        io_mode: task.io_mode.clone(),
        input_file: task.input_file.clone(),
        output_file: task.output_file.clone(),
        checker: CheckerKind::resolve(&task.checker_lang, &task.checker),
        float_eps: task.float_eps,
    };
    // Che do chia Subtask (VOI/HSG): moi hang rieng gioi han + ty trong; luu gom theo subtask.
    if let Some(subs) = &req.subtasks {
        if !subs.is_empty() {
            return generate_subtask_tests(&state, id, &task_io, &req, lang, subs).await;
        }
    }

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

/// Sinh test chia theo Subtask: tung hang co rieng max_n / max_val / so test / ty trong.
/// Luu vao testcases voi subtask = i, subtask_weight = weight_i va chuyen bai sang
/// scoring_mode = 'subtask' (cham gom nhom - 100% test trong subtask moi nhan diem).
async fn generate_subtask_tests(
    state: &Shared,
    id: i64,
    task_io: &TaskIo,
    req: &TestGenReq,
    lang: Lang,
    subs: &[SubTaskGen],
) -> ApiResult<Json<Value>> {
    let total_w: f64 = subs.iter().map(|s| s.weight).sum();
    if (total_w - 100.0).abs() > 0.01 {
        return Err(ApiError::bad(format!(
            "tong ty trong cac Subtask phai bang 100.0% (hien tai {total_w}%)"
        )));
    }
    for (i, s) in subs.iter().enumerate() {
        if s.num_tests == 0 || s.num_tests > 100 {
            return Err(ApiError::bad(format!("Subtask #{}: so test phai tu 1 den 100", i + 1)));
        }
        // max_n = 0 → engine mac dinh 1000 cho xau; so nguyen validate sau o generate().
        if s.max_n > 5_000_000 {
            return Err(ApiError::bad(format!("Subtask #{}: max_n khong duoc lon hon 5000000", i + 1)));
        }
        // max_val co the de trong (null/<=0): engine suy tu sample hoac mac dinh 1e9.
        if let Some(m) = &s.special {
            if !["general", "positive", "ascending", "equal", "boundary"].contains(&m.as_str()) {
                return Err(ApiError::bad(format!("Subtask #{}: dac thu du lieu khong hop le", i + 1)));
            }
        }
    }

    let mut tx = state.pool.begin().await?;
    sqlx::query("DELETE FROM testcases WHERE task_id=?").bind(id).execute(&mut *tx).await?;
    let mut idx = 0usize;
    let mut saved: Vec<Value> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    for (i, s) in subs.iter().enumerate() {
        let sub_id = (i + 1) as i64;
        // Subtask 1 giu test sample; cac subtask sau sinh them 1 de bo sample trung.
        let num = if i == 0 { s.num_tests } else { s.num_tests + 1 };
        let params = TestGenParams {
            language: lang,
            code: req.code_chuan.clone(),
            sample_inp: req.sample_inp.clone(),
            sample_out: req.sample_out.clone(),
            max_n: s.max_n,
            // null / <=0 → generate() suy tu sample hoac mac dinh 1e9.
            max_val: s.max_val.unwrap_or(0),
            min_val: s.min_val,
            num_tests: num,
            structure_hint: req.structure_hint.clone().unwrap_or_else(|| "auto".into()),
            special: s.special.clone().unwrap_or_else(|| "general".into()),
        };
        let report = testgen::generate(&state.cfg, task_io, &params)
            .await
            .map_err(|m| ApiError::new(axum::http::StatusCode::UNPROCESSABLE_ENTITY, m))?;
        for w in &report.warnings {
            warnings.push(format!("Subtask #{}: {w}", i + 1));
        }
        for t in &report.tests {
            if i > 0 && t.group == "sample" {
                continue;
            }
            idx += 1;
            sqlx::query(
                "INSERT INTO testcases (task_id, idx, group_name, input_data, output_data, weight, subtask, subtask_weight) \
                 VALUES (?,?,?,?,?,1,?,?)",
            )
            .bind(id)
            .bind(idx as i64)
            .bind(t.group)
            .bind(&t.input)
            .bind(&t.output)
            .bind(sub_id)
            .bind(s.weight)
            .execute(&mut *tx)
            .await?;
            saved.push(json!({
                "idx": idx, "group": t.group, "label": t.label, "subtask": sub_id,
                "weight": s.weight, "input_bytes": t.input.len(), "output_bytes": t.output.len()
            }));
        }
    }
    if saved.is_empty() {
        return Err(ApiError::bad("khong sinh duoc test nao cho cac Subtask"));
    }
    sqlx::query(
        "UPDATE tasks SET reference_lang=?, reference_code=?, scoring_mode='subtask' WHERE id=?",
    )
    .bind(lang.as_str())
    .bind(&req.code_chuan)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    let shape = testgen::analyze(&req.sample_inp, &req.structure_hint.clone().unwrap_or_else(|| "auto".into()))
        .map(|s| s.name().to_string())
        .unwrap_or_else(|_| "unknown".to_string());
    Ok(Json(json!({
        "shape": shape, "scoring_mode": "subtask",
        "warnings": warnings, "tests": saved
    })))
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
    pool: &SqlitePool,
    username: &str,
    full_name: &str,
    class_name: &str,
    password: &str,
    school_id: Option<i64>,
) -> Result<bool, sqlx::Error> {
    let salt = new_salt();
    let hash = hash_password(&salt, password);
    // Luu mat khau goc vao ca initial_password (cu) va plain_ticket_pwd (moi,
    // giao vien mo DB Browser for SQLite thay truc tiep) de khong lam gian doan cong cu cu.
    let r = sqlx::query(
        "INSERT OR IGNORE INTO users (username, full_name, class_name, role, salt, password_hash, initial_password, plain_ticket_pwd, school_id) \
         VALUES (?,?,?,'student',?,?,?,?,?)",
    )
    .bind(username)
    .bind(full_name)
    .bind(class_name)
    .bind(&salt)
    .bind(&hash)
    .bind(password)
    .bind(password)
    .bind(school_id)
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
    /// Don vi (truong) gan cho ca lo tai khoan nay.
    pub school_id: Option<i64>,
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
        if insert_student(&state.pool, &username, &name, &class_name, &password, req.school_id).await? {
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
    /// Don vi mac dinh gan cho dong thieu cot "Don vi"/"Truong".
    pub school_id: Option<i64>,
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
    // Don vi (truong) tu cot Excel "Don vi"/"Truong" - ten phai trung ten trong danh muc.
    let mut school_cache: std::collections::HashMap<String, Option<i64>> = std::collections::HashMap::new();
    for s in &students {
        let school_id = match s.don_vi.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
            // Cot Excel khong co: dung don vi mac dinh (dropdown khi nap).
            None => q.school_id,
            Some(name) => {
                if let Some(hit) = school_cache.get(name) {
                    *hit
                } else {
                    let hit: Option<i64> = sqlx::query_scalar("SELECT id FROM schools WHERE name=?")
                        .bind(name)
                        .fetch_optional(&state.pool)
                        .await?;
                    if hit.is_none() {
                        println!("[import] khong tim thay don vi '{name}' - thi sinh bo qua khong gan");
                    }
                    school_cache.insert(name.to_string(), hit);
                    hit
                }
            }
        };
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
        if insert_student(&state.pool, &username, &s.full_name, &s.class_name, &password, school_id).await? {
            created.push(json!({ "username": username, "full_name": s.full_name, "password": password }));
        } else {
            sqlx::query(
                "UPDATE users SET full_name=?, class_name=?, school_id=? WHERE username=? AND role='student'",
            )
            .bind(&s.full_name)
            .bind(&s.class_name)
            .bind(school_id)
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
    // Doc mat khau goc tu cot plain_ticket_pwd (giao vien xem truc tiep tren DB Browser for SQLite).
    let rows = sqlx::query(
        "SELECT u.id, u.username, u.full_name, u.class_name, u.role, u.plain_ticket_pwd, \
                u.school_id, COALESCE(s.name, '') AS school_name, COALESCE(s.logo_url, '') AS school_logo, \
                CASE WHEN s.logo_data IS NULL THEN 0 ELSE 1 END AS school_has_logo \
         FROM users u LEFT JOIN schools s ON s.id = u.school_id \
         ORDER BY u.role, u.username",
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
        let school_id: Option<i64> = r.try_get("school_id")?;
        let school_name: String = r.try_get("school_name")?;
        let school_logo: String = r.try_get("school_logo")?;
        let school_has_logo: i64 = r.try_get("school_has_logo")?;
        out.push(json!({
            "id": id, "username": username, "full_name": full_name,
            "class_name": class_name, "role": role, "plain_ticket_pwd": pw,
            "school_id": school_id, "school_name": school_name,
            "school_logo": school_logo, "school_has_logo": school_has_logo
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
         initial_password=CASE WHEN role='student' THEN ? ELSE '' END, \
         plain_ticket_pwd=CASE WHEN role='student' THEN ? ELSE '' END WHERE username=?",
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
// Quan ly tai khoan: sua thong tin, doi mat khau, xoa
// ---------------------------------------------------------------------------

/// Lay username + role cua mot user (None neu khong ton tai).
async fn load_user_role(pool: &sqlx::SqlitePool, id: i64) -> Option<(String, String)> {
    sqlx::query("SELECT username, role FROM users WHERE id=?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .map(|r| {
            (
                r.try_get::<String, _>("username").unwrap_or_default(),
                r.try_get::<String, _>("role").unwrap_or_default(),
            )
        })
}

#[derive(Deserialize)]
pub struct UpdateUserReq {
    pub username: Option<String>,
    pub full_name: Option<String>,
    pub class_name: Option<String>,
    /// Don vi (truong): missing = giu nguyen, null = bo gan, so = gan moi.
    #[serde(default, deserialize_with = "double_option_i64")]
    pub school_id: Option<Option<i64>>,
}

/// Doc JSON null thanh Some(None) (de phan biet "gui null" voi "khong gui").
fn double_option_i64<'de, D>(d: D) -> Result<Option<Option<i64>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Some(Deserialize::deserialize(d)?))
}

/// PUT /api/admin/users/:id - sua SBD / ho ten / lop.
/// Khong cho doi username cua tai khoan admin goc; role khong bao gio doi.
pub async fn update_user(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(req): Json<UpdateUserReq>,
) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let Some((old_username, role)) = load_user_role(&state.pool, id).await else {
        return Err(ApiError::not_found("user not found"));
    };
    let is_root_admin = old_username == "admin";

    let new_username = req.username.as_ref().map(|u| u.trim().to_string());
    if let Some(u) = &new_username {
        if u.is_empty() || u.len() > 32 || !u.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            return Err(ApiError::bad("username must be 1-32 letters, digits, underscore or dash"));
        }
        if is_root_admin && *u != old_username {
            return Err(ApiError::bad("cannot change username of the root admin account"));
        }
        if *u != old_username {
            let dup: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE username=? AND id!=?")
                .bind(u)
                .bind(id)
                .fetch_one(&state.pool)
                .await?;
            if dup > 0 {
                return Err(ApiError::bad(format!("SBD '{u}' already exists")));
            }
        }
    }
    let full_name = req.full_name.as_ref().map(|s| s.trim().to_string());
    let class_name = req.class_name.as_deref().map(|s| s.trim().to_string());
    sqlx::query(
        "UPDATE users SET username=COALESCE(?,username), full_name=COALESCE(?,full_name), \
         class_name=COALESCE(?,class_name) WHERE id=?",
    )
    .bind(new_username)
    .bind(full_name)
    .bind(class_name)
    .bind(id)
    .execute(&state.pool)
    .await?;
    // school_id co y nghia rieng: None = khong gui (giu nguyen), Some(None) = bo gan (NULL).
    if let Some(school_id) = req.school_id {
        sqlx::query("UPDATE users SET school_id=?1 WHERE id=?2")
            .bind(school_id)
            .bind(id)
            .execute(&state.pool)
            .await?;
    }
    let _ = role;
    Ok(Json(json!({ "ok": true, "id": id })))
}

#[derive(Deserialize)]
pub struct ChangePasswordReq {
    /// Mat khau moi tuy chinh; bo trong de sinh mat khau ngau nhien (co chu hoa).
    pub password: Option<String>,
}

/// PUT /api/admin/users/:id/password - doi mat khau (hoac tao ngau nhien).
/// Cap nhat ca password_hash (dang nhap) lan initial_password + plain_ticket_pwd
/// (hien thi tren bang va xuat phieu ban PDF).
pub async fn change_user_password(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(req): Json<ChangePasswordReq>,
) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let Some((username, role)) = load_user_role(&state.pool, id).await else {
        return Err(ApiError::not_found("user not found"));
    };
    let password = match req.password {
        Some(p) => {
            let p = p.trim().to_string();
            if p.len() < 4 {
                return Err(ApiError::bad("password must have at least 4 characters"));
            }
            p
        }
        None => gen_password(6),
    };
    let salt = new_salt();
    let hash = hash_password(&salt, &password);
    sqlx::query(
        "UPDATE users SET salt=?, password_hash=?, \
         initial_password=CASE WHEN role='student' THEN ? ELSE '' END, \
         plain_ticket_pwd=CASE WHEN role='student' THEN ? ELSE '' END WHERE id=?",
    )
    .bind(&salt)
    .bind(&hash)
    .bind(&password)
    .bind(&password)
    .bind(id)
    .execute(&state.pool)
    .await?;
    Ok(Json(json!({ "ok": true, "id": id, "username": username, "role": role, "password": password })))
}

/// DELETE /api/admin/users/:id - xoa tai khoan thi sinh (cascade bai nop, ket qua,
/// su kien giam sat). Chan xoa tai khoan admin o tang API.
pub async fn delete_user(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let Some((username, role)) = load_user_role(&state.pool, id).await else {
        return Err(ApiError::not_found("user not found"));
    };
    if username == "admin" || role == "admin" {
        return Err(ApiError::bad("cannot delete an administrator account"));
    }
    // proctor_status.user_id khong co FK -> xoa thu cong; cac bang con
    // (submissions -> submission_results, proctor_events) cascade theo FK.
    sqlx::query("DELETE FROM proctor_status WHERE user_id=?")
        .bind(id)
        .execute(&state.pool)
        .await?;
    sqlx::query("DELETE FROM users WHERE id=?")
        .bind(id)
        .execute(&state.pool)
        .await?;
    Ok(Json(json!({ "ok": true, "id": id, "username": username })))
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
        "SELECT u.username, u.full_name, u.class_name, u.plain_ticket_pwd, COALESCE(s.name, '') AS school \
         FROM users u LEFT JOIN schools s ON s.id = u.school_id \
         WHERE u.role='student' AND (?='' OR u.class_name=?) ORDER BY u.username",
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
            school: r.try_get("school")?,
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
    // Admin xem that: export khong bi an trong ky dong bang.
    let board = compute_board(&state.pool, contest, k, true).await?;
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
    let meta: Option<(i64, i64, i64)> = sqlx::query_as(
        "SELECT user_id, task_id, progress_total FROM submissions WHERE id=?",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;
    let Some((user_id, task_id, total)) = meta else {
        return Err(ApiError::not_found("submission not found"));
    };
    sqlx::query(
        "UPDATE submissions SET status='PENDING', score=0, progress_done=0, time_ms=0, memory_kb=0, compile_log=NULL, judged_at=NULL WHERE id=?",
    )
    .bind(id)
    .execute(&state.pool)
    .await?;
    crate::judge::broadcast(&state, id, user_id, task_id, "PENDING", 0.0, 0, total).await;
    let _ = state.queue.send(id);
    Ok(Json(json!({ "queued": 1 })))
}

pub async fn rejudge_task(State(state): State<Shared>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let rows: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT id, user_id, progress_total FROM submissions WHERE task_id=? ORDER BY id",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;
    sqlx::query(
        "UPDATE submissions SET status='PENDING', score=0, progress_done=0, time_ms=0, memory_kb=0, compile_log=NULL, judged_at=NULL WHERE task_id=?",
    )
    .bind(id)
    .execute(&state.pool)
    .await?;
    for (sid, uid, total) in &rows {
        crate::judge::broadcast(&state, *sid, *uid, id, "PENDING", 0.0, 0, *total).await;
        let _ = state.queue.send(*sid);
    }
    Ok(Json(json!({ "queued": rows.len() })))
}

// ---------------------------------------------------------------------------
// Don vi (truong)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct SchoolIn {
    pub name: String,
    pub logo_url: Option<String>,
    /// Anh logo tai len duoi dang data URL (data:image/png;base64,...).
    pub logo_file: Option<String>,
}

/// Tach data URL -> (bytes, mime). Tra ve None neu khong phai data URL hop le.
fn parse_data_url(s: &str) -> Option<(Vec<u8>, String)> {
    let rest = s.strip_prefix("data:")?;
    let (head, payload) = rest.split_once(',')?;
    let mime = head.split(';').next().unwrap_or("application/octet-stream").to_string();
    if !head.contains(";base64") {
        return None;
    }
    let bytes = b64_decode(payload).ok()?;
    Some((bytes, mime))
}

/// GET /api/admin/schools - danh sach don vi (truong).
pub async fn list_schools(State(state): State<Shared>, headers: HeaderMap) -> ApiResult<Json<Vec<crate::models::School>>> {
    require_admin(&state, &headers)?;
    let rows = sqlx::query_as::<_, crate::models::School>(
        "SELECT s.id, s.name, s.logo_url, s.logo_mime, \
                CASE WHEN s.logo_data IS NULL THEN 0 ELSE 1 END AS has_logo, \
                (SELECT COUNT(*) FROM users u WHERE u.school_id = s.id AND u.role='student') AS student_count \
         FROM schools s ORDER BY s.id",
    )
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}

/// POST /api/admin/schools - them don vi (co the gui anh logo data URL).
pub async fn create_school(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(req): Json<SchoolIn>,
) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let name = req.name.trim().to_string();
    if name.is_empty() || name.len() > 100 {
        return Err(ApiError::bad("ten don vi 1-100 ky tu"));
    }
    let dup: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM schools WHERE name=?")
        .bind(&name)
        .fetch_one(&state.pool)
        .await?;
    if dup > 0 {
        return Err(ApiError::bad(format!("don vi '{name}' da ton tai")));
    }
    let logo_url = req.logo_url.as_deref().map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
    let mut logo_data: Option<Vec<u8>> = None;
    let mut logo_mime: Option<String> = None;
    if let Some(f) = req.logo_file.as_deref().filter(|v| !v.is_empty()) {
        let (bytes, mime) = parse_data_url(f).ok_or_else(|| ApiError::bad("logo_file khong phai data URL hop le"))?;
        logo_data = Some(bytes);
        logo_mime = Some(mime);
    }
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO schools (name, logo_url, logo_data, logo_mime, created_at) VALUES (?1, ?2, ?3, ?4, datetime('now')) RETURNING id",
    )
    .bind(&name)
    .bind(&logo_url)
    .bind(&logo_data)
    .bind(&logo_mime)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(json!({ "ok": true, "id": id, "name": name })))
}

/// PUT /api/admin/schools/:id - sua ten / logo.
/// logo_file rong ("") de xoa anh da tai len; null de giu nguyen.
pub async fn update_school(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(req): Json<SchoolIn>,
) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let name = req.name.trim().to_string();
    if name.is_empty() || name.len() > 100 {
        return Err(ApiError::bad("ten don vi 1-100 ky tu"));
    }
    let dup: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM schools WHERE name=? AND id!=?")
        .bind(&name)
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
    if dup > 0 {
        return Err(ApiError::bad(format!("don vi '{name}' da ton tai")));
    }
    let exists: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM schools WHERE id=?")
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
    if exists == 0 {
        return Err(ApiError::not_found("school not found"));
    }
    let logo_url = req.logo_url.as_deref().map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
    sqlx::query("UPDATE schools SET name=?1, logo_url=?2 WHERE id=?3")
        .bind(&name)
        .bind(&logo_url)
        .bind(id)
        .execute(&state.pool)
        .await?;
    if let Some(f) = req.logo_file.as_deref() {
        if f.is_empty() {
            sqlx::query("UPDATE schools SET logo_data=NULL, logo_mime=NULL WHERE id=?")
                .bind(id)
                .execute(&state.pool)
                .await?;
        } else {
            let (bytes, mime) = parse_data_url(f).ok_or_else(|| ApiError::bad("logo_file khong phai data URL hop le"))?;
            sqlx::query("UPDATE schools SET logo_data=?1, logo_mime=?2 WHERE id=?3")
                .bind(&bytes)
                .bind(&mime)
                .bind(id)
                .execute(&state.pool)
                .await?;
        }
    }
    Ok(Json(json!({ "ok": true, "id": id, "name": name })))
}

/// DELETE /api/admin/schools/:id - xoa don vi (users.school_id tu SET NULL).
pub async fn delete_school(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let r = sqlx::query("DELETE FROM schools WHERE id=?")
        .bind(id)
        .execute(&state.pool)
        .await?;
    if r.rows_affected() == 0 {
        return Err(ApiError::not_found("school not found"));
    }
    Ok(Json(json!({ "ok": true })))
}

/// GET /api/schools/:id/logo - anh logo da tai len (dung cho bang xep hang + danh sach).
pub async fn school_logo(State(state): State<Shared>, Path(id): Path<i64>) -> Result<axum::response::Response, ApiError> {
    let row: Option<(Vec<u8>, Option<String>)> = sqlx::query_as("SELECT logo_data, logo_mime FROM schools WHERE id=?")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?;
    let Some((data, mime)) = row else {
        return Err(ApiError::not_found("logo not found"));
    };
    let mime = mime.unwrap_or_else(|| "image/png".into());
    Ok((
        [
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, "public, max-age=3600".to_string()),
        ],
        data,
    )
        .into_response())
}

// ---------------------------------------------------------------------------
// Che do Offline / Online - Cloudflare Named Tunnel + sao luu du lieu
// ---------------------------------------------------------------------------

/// GET /api/admin/tunnel - trang thai hien tai (danh cho tab May cham).
pub async fn tunnel_status(
    State(state): State<Shared>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let admin_default_password = super::auth::is_admin_default_password(&state.pool).await;
    let st = state
        .tunnel
        .lock()
        .map_err(|_| ApiError::bad("tunnel state locked"))?;
    Ok(Json(json!({
        "mode": st.mode,
        "status": st.status,
        "public_url": st.public_url,
        "configured_url": st.configured_url,
        "token_set": !st.token.is_empty(),
        "using_fallback": st.using_fallback,
        "running": st.running,
        "message": st.message,
        "cloudflared_exists": crate::tunnel::cloudflared_exists(),
        "cooldown_secs": if st.mode == "online" { state.cfg.submit_cooldown_secs } else { 0 },
        "firebase_url": st.firebase_url,
        "firebase_room": st.firebase_room,
        "firebase_secret_set": !st.firebase_secret.is_empty(),
        "portal_base_url": st.portal_base_url,
        "static_portal_url": st.static_portal_url(),
        "firebase_status": st.firebase_status,
        "firebase_last_sync": st.firebase_last_sync,
        "admin_default_password": admin_default_password,
    })))
}

#[derive(Deserialize)]
pub struct TunnelModeReq {
    pub mode: String,
}

/// POST /api/admin/tunnel/mode - chuyen doi nong offline <-> online.
pub async fn tunnel_set_mode(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(req): Json<TunnelModeReq>,
) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let mode = req.mode.trim().to_lowercase();
    if mode != "offline" && mode != "online" {
        return Err(ApiError::bad("mode must be offline or online"));
    }
    {
        let mut st = state
            .tunnel
            .lock()
            .map_err(|_| ApiError::bad("tunnel state locked"))?;
        st.mode = mode.clone();
    }
    // Luu vao lcoj.toml de lan sau khoi dong dung che do.
    persist_config_key("mode", &mode)?;
    if mode == "offline" {
        crate::tunnel::stop(&state.tunnel).await;
    } else {
        // Moi lan chuyen sang online deu sao luu du lieu truoc.
        if let Err(e) = crate::db::backup_now(&state.pool).await {
            println!("[db] sao luu that bai: {e}");
        }
        let t = state.tunnel.clone();
        let port = state.cfg.server.port;
        tokio::spawn(async move {
            if let Err(e) = crate::tunnel::start(t, port).await {
                println!("[tunnel] {e}");
            }
        });
    }
    let st = state
        .tunnel
        .lock()
        .map_err(|_| ApiError::bad("tunnel state locked"))?;
    Ok(Json(json!({
        "ok": true,
        "mode": st.mode,
        "status": st.status,
        "message": st.message,
        "public_url": st.public_url,
        "static_portal_url": st.static_portal_url(),
    })))
}

#[derive(Deserialize)]
pub struct TunnelConfigReq {
    pub public_url: Option<String>,
    pub tunnel_token: Option<String>,
    pub firebase_url: Option<String>,
    pub firebase_room: Option<String>,
    pub firebase_secret: Option<String>,
    pub clear_firebase_secret: Option<bool>,
    pub portal_base_url: Option<String>,
}

fn is_allowed_portal_url(u: &str) -> bool {
    u.starts_with("https://")
        || u.starts_with("http://127.0.0.1")
        || u.starts_with("http://localhost")
}

/// POST /api/admin/tunnel/config - luu ten mien + token Cloudflare va/hoac Cong Firebase vao lcoj.toml.
pub async fn tunnel_config(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(req): Json<TunnelConfigReq>,
) -> ApiResult<Json<Value>> {
    require_admin(&state, &headers)?;

    // Validate cac truong URL duoc gui len truoc khi ghi.
    let next_public_url = req
        .public_url
        .map(|s| s.trim().trim_end_matches('/').to_string());
    if let Some(ref u) = next_public_url {
        if !u.is_empty() && !u.starts_with("https://") {
            return Err(ApiError::bad("public_url must start with https://"));
        }
    }
    let next_fb_url = req
        .firebase_url
        .map(|s| s.trim().trim_end_matches('/').to_string());
    if let Some(ref u) = next_fb_url {
        if !u.is_empty() && !is_allowed_portal_url(u) {
            return Err(ApiError::bad("firebase_url must start with https://"));
        }
    }
    let next_portal_base = req.portal_base_url.map(|s| s.trim().to_string());
    if let Some(ref u) = next_portal_base {
        if !u.is_empty() && !is_allowed_portal_url(u) {
            return Err(ApiError::bad("portal_base_url must start with https://"));
        }
    }
    let next_fb_room = req.firebase_room.map(|s| crate::tunnel::sanitize_room(&s));
    let next_token = req.tunnel_token.map(|s| s.trim().to_string());
    let next_fb_secret = if req.clear_firebase_secret.unwrap_or(false) {
        Some(String::new())
    } else {
        req.firebase_secret
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };

    if let Some(ref u) = next_public_url {
        persist_config_key("public_url", u)?;
    }
    if let Some(ref tok) = next_token {
        persist_config_key("tunnel_token", tok)?;
    }
    if let Some(ref fb) = next_fb_url {
        persist_config_key("firebase_url", fb)?;
    }
    if let Some(ref rm) = next_fb_room {
        persist_config_key("firebase_room", rm)?;
    }
    if let Some(ref sec) = next_fb_secret {
        persist_config_key("firebase_secret", sec)?;
    }
    if let Some(ref pb) = next_portal_base {
        persist_config_key("portal_base_url", pb)?;
    }

    let (restart, sync_fb, resp_body) = {
        let mut st = state
            .tunnel
            .lock()
            .map_err(|_| ApiError::bad("tunnel state locked"))?;
        let old_token = st.token.clone();
        let old_url = st.configured_url.clone();

        if let Some(u) = next_public_url {
            st.configured_url = u;
        }
        if let Some(tok) = next_token {
            st.token = tok;
        }
        if let Some(fb) = next_fb_url {
            st.firebase_url = fb;
        }
        if let Some(rm) = next_fb_room {
            st.firebase_room = rm;
        }
        if let Some(sec) = next_fb_secret {
            st.firebase_secret = sec;
        }
        if let Some(pb) = next_portal_base {
            st.portal_base_url = pb;
        }

        let token_changed = old_token != st.token;
        let url_changed = old_url != st.configured_url;
        let restart = if st.mode == "online" {
            !st.running
                || token_changed
                || (st.using_fallback && !st.token.is_empty())
                || (!st.using_fallback && url_changed && !st.token.is_empty())
        } else {
            false
        };
        let sync_fb = !restart
            && st.mode == "online"
            && !st.firebase_url.is_empty()
            && !st.firebase_room.is_empty();

        let body = json!({
            "ok": true,
            "public_url": st.configured_url,
            "token_set": !st.token.is_empty(),
            "firebase_url": st.firebase_url,
            "firebase_room": st.firebase_room,
            "firebase_secret_set": !st.firebase_secret.is_empty(),
            "portal_base_url": st.portal_base_url,
            "static_portal_url": st.static_portal_url(),
        });
        (restart, sync_fb, body)
    };

    if restart {
        crate::tunnel::stop(&state.tunnel).await;
        let t = state.tunnel.clone();
        let port = state.cfg.server.port;
        tokio::spawn(async move {
            if let Err(e) = crate::tunnel::start(t, port).await {
                println!("[tunnel] {e}");
            }
        });
    } else if sync_fb {
        crate::tunnel::sync_firebase_now(&state.tunnel).await;
    }

    Ok(Json(resp_body))
}

/// GET /api/admin/tunnel/portal.html - tai tep index.html cong vao co dinh de day len GitHub Pages.
pub async fn download_portal_html(
    State(state): State<Shared>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    require_admin(&state, &headers)?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8".to_string()),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"index.html\"".to_string(),
            ),
        ],
        super::PORTAL_HTML.as_bytes().to_vec(),
    )
        .into_response())
}

/// GET /api/admin/backup/download - tao ban sao luu moi va tai ve ngay.
pub async fn backup_download(
    State(state): State<Shared>,
    headers: HeaderMap,
) -> ApiResult<axum::response::Response> {
    require_admin(&state, &headers)?;
    let path = crate::db::backup_now(&state.pool).await?;
    let bytes = std::fs::read(&path).map_err(|e| ApiError::bad(format!("doc ban sao luu that bai: {e}")))?;
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("lcoj.db")
        .to_string();
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{fname}\""),
            ),
        ],
        bytes,
    )
        .into_response())
}

/// Ghi hoac thay mot khoa top-level trong lcoj.toml (tao tep neu chua co).
fn persist_config_key(key: &str, value: &str) -> Result<(), ApiError> {
    let path = std::path::Path::new("lcoj.toml");
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let next = crate::config::upsert_toml_key(&text, key, value);
    std::fs::write(path, next).map_err(|e| ApiError::bad(format!("khong ghi duoc lcoj.toml: {e}")))
}

// ---------------------------------------------------------------------------
// GET /api/runtime - thong tin cong khai cho trang thi sinh (khong can login)
// ---------------------------------------------------------------------------

pub async fn runtime(State(state): State<Shared>) -> Json<Value> {
    let st = state.tunnel.lock().unwrap_or_else(|e| e.into_inner());
    Json(json!({
        "mode": st.mode,
        "status": st.status,
        "public_url": st.public_url,
        "static_portal_url": st.static_portal_url(),
        "cooldown_secs": if st.mode == "online" { state.cfg.submit_cooldown_secs } else { 0 },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gen_password_has_upper_lower_digit_no_confusing() {
        for _ in 0..300 {
            let p = gen_password(6);
            assert!((6..=8).contains(&p.len()), "do dai khong hop le: {p}");
            assert!(p.chars().any(|c| c.is_ascii_uppercase()), "thieu chu hoa: {p}");
            assert!(p.chars().any(|c| c.is_ascii_lowercase()), "thieu chu thuong: {p}");
            assert!(p.chars().any(|c| c.is_ascii_digit()), "thieu so: {p}");
            for bad in ['0', 'O', 'o', '1', 'l', 'I'] {
                assert!(!p.contains(bad), "ky tu nham '{bad}': {p}");
            }
        }
        // Do dai bi clamp vao6..8.
        assert_eq!(gen_password(4).len(), 6);
        assert_eq!(gen_password(64).len(), 8);
        assert_eq!(gen_password(0).len(), 6);
    }

    #[test]
    fn base64_decodes_known_vectors() {
        assert_eq!(b64_decode("TWFu").unwrap(), b"Man");
        assert_eq!(b64_decode("SGVsbG8=").unwrap(), b"Hello");
        assert_eq!(b64_decode("aGVsbG8gd29ybGQ=").unwrap(), b"hello world");
        // Bo qua dau '=' va khoang trang/dong moi.
        assert_eq!(b64_decode("SGVs bG8=\n").unwrap(), b"Hello");
        assert!(b64_decode("!!!khong hop le!!!").is_err());
    }

    #[test]
    fn base64_roundtrip_random_bytes() {
        // Byte 0..=255 xep thanh mang, ma hoa bang base64 thu cong roi giai ma lai.
        let data: Vec<u8> = (0u8..=255).collect();
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut enc = String::new();
        for chunk in data.chunks(3) {
            let b0 = chunk[0] as u32;
            let b1 = *chunk.get(1).unwrap_or(&0) as u32;
            let b2 = *chunk.get(2).unwrap_or(&0) as u32;
            let n = (b0 << 16) | (b1 << 8) | b2;
            enc.push(alphabet[(n >> 18) as usize & 63] as char);
            enc.push(alphabet[(n >> 12) as usize & 63] as char);
            enc.push(if chunk.len() > 1 { alphabet[(n >> 6) as usize & 63] as char } else { '=' });
            enc.push(if chunk.len() > 2 { alphabet[n as usize & 63] as char } else { '=' });
        }
        assert_eq!(b64_decode(&enc).unwrap(), data);
    }

    #[test]
    fn pairs_flat_dmoj_layout() {
        let flat = vec![
            ("02.inp".to_string(), b"3\n".to_vec()),
            ("01.inp".to_string(), b"1\n".to_vec()),
            ("01.out".to_string(), b"2\n".to_vec()),
            ("02.out".to_string(), b"4\n".to_vec()),
            ("README.md".to_string(), b"x".to_vec()),
        ];
        let (pairs, skipped) = pair_test_files(flat);
        // Sap xep theo so: 01 truoc 02.
        assert_eq!(pairs.len(), 2);
        assert_eq!(pairs[0].0, "01");
        assert_eq!(pairs[0].1, b"1\n");
        assert_eq!(pairs[0].2, b"2\n");
        assert_eq!(pairs[1].0, "02");
        assert_eq!(skipped, 0);
    }

    #[test]
    fn pairs_themis_layout_by_folder() {
        // Themis: moi thu muc TestXX chua TENBAI.INP + TENBAI.OUT cung ten.
        let themis = vec![
            ("Tasks/SUM/Test01/SUM.INP".to_string(), b"1\n".to_vec()),
            ("Tasks/SUM/Test01/SUM.OUT".to_string(), b"2\n".to_vec()),
            ("Tasks/SUM/Test02/SUM.INP".to_string(), b"3\n".to_vec()),
            ("Tasks/SUM/Test02/SUM.OUT".to_string(), b"4\n".to_vec()),
            ("Tasks/SUM/Test10/SUM.INP".to_string(), b"5\n".to_vec()),
            ("Tasks/SUM/Test10/SUM.OUT".to_string(), b"6\n".to_vec()),
        ];
        let (pairs, skipped) = pair_test_files(themis);
        assert_eq!(pairs.len(), 3, "3 cap Test01/Test02/Test10");
        assert_eq!(pairs[0].0, "01");
        assert_eq!(pairs[1].0, "02");
        assert_eq!(pairs[2].0, "10", "sap xep so: 10 sau 02");
        assert_eq!(pairs[2].1, b"5\n");
        assert_eq!(skipped, 0);
    }

    #[test]
    fn reports_unpaired_files() {
        let missing = vec![
            ("03.inp".to_string(), b"1\n".to_vec()),
            ("04.out".to_string(), b"2\n".to_vec()),
        ];
        let (pairs, skipped) = pair_test_files(missing);
        assert!(pairs.is_empty());
        assert_eq!(skipped, 2, "thieu cap .inp/.out bi dem bo qua");
    }
}
