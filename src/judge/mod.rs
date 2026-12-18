//! Luong judge chuan: bien dich -> nhan dien Auto-IO -> chay tung test -> ban WebSocket.

pub mod checker;
pub mod compiler;
pub mod runner;
pub mod testgen;

pub use compiler::*;
pub use runner::*;

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use sqlx::Row;
use tokio::sync::{mpsc, Notify};

use crate::models::{Task, WsEvent, TASK_COLS};
use crate::sandbox::RunVerdict;
use crate::Shared;

use checker::CheckerKind;

// ---------------------------------------------------------------------------
// Hang doi cham bai va tinh diem chinh xac
// ---------------------------------------------------------------------------

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// Chia `total_pts` thanh `count` phan (lam tron 2 chu so thap phan) sao cho tong
/// bang chinh xac `round2(total_pts)` den tung 0.01 (tranh sai lech tich luy nhu 30/9 -> 29.97).
pub(crate) fn distribute_score_cents(total_pts: f64, count: usize) -> Vec<f64> {
    if count == 0 {
        return Vec::new();
    }
    let total_cents = (total_pts.max(0.0) * 100.0).round() as i64;
    let base = total_cents / count as i64;
    let rem = (total_cents % count as i64) as usize;
    (0..count)
        .map(|i| {
            let cents = if i < rem { base + 1 } else { base };
            cents as f64 / 100.0
        })
        .collect()
}

/// Phan loai ket qua tu `CheckerVerdict::Accept { points }` theo diem phan [0, 1].
pub(crate) fn classify_accept_points(points: f64) -> (&'static str, f64) {
    let p = if points.is_finite() {
        points.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if p <= 0.0 {
        ("WA", 0.0)
    } else if p < 1.0 - 1e-9 {
        ("PARTIAL", p)
    } else {
        ("AC", 1.0)
    }
}

/// Tong hop trang thai cuoi cung cua bai nop:
/// uu tien JE (loi checker/test) de khong bi che khuat thanh PARTIAL.
pub(crate) fn summarize_submission_status(score: f64, max_score: f64, verdicts: &[String]) -> String {
    if verdicts.iter().any(|v| v == "JE") {
        "JE".to_string()
    } else if score >= max_score - 1e-9 && verdicts.iter().all(|v| v == "AC") {
        "AC".to_string()
    } else if score > 0.0 {
        "PARTIAL".to_string()
    } else {
        verdicts
            .iter()
            .find(|v| v.as_str() != "AC")
            .cloned()
            .unwrap_or_else(|| "WA".to_string())
    }
}

pub async fn broadcast(
    state: &Shared,
    id: i64,
    user_id: i64,
    task_id: i64,
    status: &str,
    score: f64,
    done: i64,
    total: i64,
) {
    // Dang dong bang thi danh dau hidden - WebSocket cong khai se che ket qua.
    let mut hidden = false;
    if let Ok(row) =
        sqlx::query("SELECT c.freeze_minutes, c.is_frozen, c.freeze_at, c.end_time FROM contests c JOIN tasks t ON t.contest_id=c.id WHERE t.id=?")
            .bind(task_id)
            .fetch_one(&state.pool)
            .await
    {
        let freeze_minutes: i64 = row.try_get("freeze_minutes").unwrap_or(0);
        let is_frozen: i64 = row.try_get("is_frozen").unwrap_or(0);
        let freeze_at: Option<i64> = row.try_get("freeze_at").unwrap_or(None);
        let end_time: Option<i64> = row.try_get("end_time").unwrap_or(None);
        let boundary = match is_frozen {
            2 => None,
            1 => freeze_at,
            _ => {
                if freeze_minutes > 0 {
                    end_time.map(|e| e - freeze_minutes * 60)
                } else {
                    None
                }
            }
        };
        if let Some(b) = boundary {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            hidden = now > b;
        }
    }
    let ev = WsEvent {
        kind: "submission",
        submission_id: id,
        user_id,
        task_id,
        status: if hidden { "?".to_string() } else { status.to_string() },
        score: if hidden { 0.0 } else { score },
        done,
        total,
        hidden,
    };
    if let Ok(text) = serde_json::to_string(&ev) {
        let _ = state.events.send(text);
    }
}

/// Thong ke may cham - doc tu tab "May cham (Judge)" cua Admin.
#[derive(Debug, Clone, serde::Serialize)]
pub struct JudgeStats {
    pub workers: usize,
    pub running: usize,
    pub judged_total: u64,
    pub time_sum_ms: u64,
}

/// Trang thai atom cua hang doi cham bai (chung voi AppState).
#[derive(Debug, Default)]
pub struct JudgeState {
    pub workers: std::sync::atomic::AtomicUsize,
    pub running: std::sync::atomic::AtomicUsize,
    pub judged: std::sync::atomic::AtomicU64,
    pub time_sum_ms: std::sync::atomic::AtomicU64,
    notify: Notify,
    in_flight: Mutex<HashSet<i64>>,
    requeue_after: Mutex<HashSet<i64>>,
}

impl JudgeState {
    pub fn new(workers: usize) -> Self {
        Self {
            workers: std::sync::atomic::AtomicUsize::new(workers.max(1)),
            ..Default::default()
        }
    }

    pub fn notify_workers(&self) {
        self.notify.notify_waiters();
    }

    pub fn stats(&self) -> JudgeStats {
        JudgeStats {
            workers: self.workers.load(std::sync::atomic::Ordering::SeqCst),
            running: self.running.load(std::sync::atomic::Ordering::SeqCst),
            judged_total: self.judged.load(std::sync::atomic::Ordering::SeqCst),
            time_sum_ms: self.time_sum_ms.load(std::sync::atomic::Ordering::SeqCst),
        }
    }
}

pub async fn worker(state: Shared, mut rx: mpsc::UnboundedReceiver<i64>) {
    use std::sync::atomic::Ordering;
    while let Some(id) = rx.recv().await {
        // Chan cham song song cung mot submission_id (vd admin bam Cham lai nhieu lan).
        let already_running = {
            let mut guard = state.judge.in_flight.lock().unwrap_or_else(|e| e.into_inner());
            if !guard.insert(id) {
                let mut rq = state.judge.requeue_after.lock().unwrap_or_else(|e| e.into_inner());
                rq.insert(id);
                true
            } else {
                false
            }
        };
        if already_running {
            continue;
        }
        // Gioi han so bai cham dong thoi = judge_workers (mac dinh 1 de chay CPU chinh xac),
        // doi bang Notify thay vi sleep polling.
        loop {
            let notified = state.judge.notify.notified();
            tokio::pin!(notified);
            if state.judge.running.load(Ordering::SeqCst) < state.judge.workers.load(Ordering::SeqCst) {
                break;
            }
            notified.await;
        }
        state.judge.running.fetch_add(1, Ordering::SeqCst);
        let st = state.clone();
        tokio::spawn(async move {
            let t0 = std::time::Instant::now();
            if let Err(e) = judge_submission(&st, id).await {
                eprintln!("[judge] loi khi cham bai #{id}: {e:#}");
                let (uid, tid) = sqlx::query_as::<_, (i64, i64)>(
                    "SELECT user_id, task_id FROM submissions WHERE id=?",
                )
                .bind(id)
                .fetch_optional(&st.pool)
                .await
                .ok()
                .flatten()
                .unwrap_or((0, 0));
                let _ = sqlx::query(
                    "UPDATE submissions SET status='SE', compile_log=?, judged_at=strftime('%s','now') WHERE id=?",
                )
                .bind(format!("system error: {e:#}"))
                .bind(id)
                .execute(&st.pool)
                .await;
                broadcast(&st, id, uid, tid, "SE", 0.0, 0, 0).await;
            }
            let should_requeue = {
                let mut guard = st.judge.in_flight.lock().unwrap_or_else(|e| e.into_inner());
                guard.remove(&id);
                let mut rq = st.judge.requeue_after.lock().unwrap_or_else(|e| e.into_inner());
                rq.remove(&id)
            };
            st.judge.running.fetch_sub(1, Ordering::SeqCst);
            st.judge.judged.fetch_add(1, Ordering::SeqCst);
            st.judge
                .time_sum_ms
                .fetch_add(t0.elapsed().as_millis() as u64, Ordering::SeqCst);
            st.judge.notify.notify_waiters();
            if should_requeue {
                let _ = st.queue.send(id);
            }
        });
    }
}

/// Dua cac bai dang do (do tat may giua chung) tro lai hang doi.
pub async fn requeue_unfinished(state: &Shared) -> anyhow::Result<()> {
    sqlx::query("UPDATE submissions SET status='PENDING', progress_done=0 WHERE status='RUNNING'")
        .execute(&state.pool)
        .await?;
    let ids: Vec<(i64,)> = sqlx::query_as("SELECT id FROM submissions WHERE status='PENDING' ORDER BY id")
        .fetch_all(&state.pool)
        .await?;
    for (id,) in ids {
        let _ = state.queue.send(id);
    }
    Ok(())
}

async fn judge_submission(state: &Shared, id: i64) -> anyhow::Result<()> {
    let pool = &state.pool;
    let cfg = &state.cfg;
    let row = sqlx::query("SELECT user_id, task_id, language, source_code FROM submissions WHERE id=?")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    let Some(row) = row else { return Ok(()) };
    let user_id: i64 = row.try_get("user_id")?;
    let task_id: i64 = row.try_get("task_id")?;
    let language: String = row.try_get("language")?;
    let source: String = row.try_get("source_code")?;
    let lang = Lang::parse(&language).ok_or_else(|| anyhow::anyhow!("unsupported language {language}"))?;

    let task = sqlx::query_as::<_, Task>(&format!("SELECT {TASK_COLS} FROM tasks WHERE id=?"))
        .bind(task_id)
        .fetch_one(pool)
        .await?;
    let tests: Vec<(i64, i64, String, i64, i64, f64)> = sqlx::query_as(
        "SELECT id, idx, group_name, weight, subtask, subtask_weight FROM testcases WHERE task_id=? ORDER BY idx",
    )
    .bind(task_id)
    .fetch_all(pool)
    .await?;
    let total = tests.len() as i64;

    sqlx::query("DELETE FROM submission_results WHERE submission_id=?").bind(id).execute(pool).await?;
    sqlx::query("UPDATE submissions SET status='RUNNING', score=0, progress_done=0, progress_total=?, time_ms=0, memory_kb=0, compile_log=NULL WHERE id=?")
        .bind(total)
        .bind(id)
        .execute(pool)
        .await?;
    broadcast(state, id, user_id, task_id, "RUNNING", 0.0, 0, total).await;

    if tests.is_empty() {
        sqlx::query("UPDATE submissions SET status='SE', compile_log='task has no testcases', judged_at=strftime('%s','now') WHERE id=?")
            .bind(id)
            .execute(pool)
            .await?;
        broadcast(state, id, user_id, task_id, "SE", 0.0, 0, 0).await;
        return Ok(());
    }

    // Xac dinh che do Nhap/Xuat TRUOC khi bien dich de gan `-DONLINE_JUDGE` dung cho stdio
    // (tat block `#ifndef ONLINE_JUDGE` debug cuc bo) ma khong lam hong `freopen` o che do file.
    let io = resolve_io(&task.io_mode, &task.input_file, &task.output_file, &source, lang);
    let compile_opts = CompileOpts {
        define_online_judge: !io.use_files,
    };

    let work = tempfile::Builder::new().prefix("lcoj-").tempdir_in(cfg.work_root())?;
    let prog = match compile_with_opts(cfg, lang, &source, work.path(), compile_opts).await {
        Ok(p) => p,
        Err(log) => {
            sqlx::query("UPDATE submissions SET status='CE', score=0, io_used=?, compile_log=?, judged_at=strftime('%s','now') WHERE id=?")
                .bind(io.label())
                .bind(&log)
                .bind(id)
                .execute(pool)
                .await?;
            broadcast(state, id, user_id, task_id, "CE", 0.0, 0, total).await;
            return Ok(());
        }
    };

    let kind = CheckerKind::resolve(&task.checker_lang, &task.checker);
    let tl = task.time_limit_ms.max(1) as u64;
    let ml = task.memory_limit_kb.max(0) as u64;

    // Custom Checker C++: bien dich va cache theo SHA-256 (khong bien dich lai moi bai nop).
    // Neu checker loi bien dich -> danh JE (loi he cham), khong do loi CE cho thi sinh.
    let use_custom = task.checker_lang == "cpp" && !task.checker_code.trim().is_empty();
    let checker_prog = if use_custom {
        match compiler::compile_checker_cached(cfg, &task.checker_code, work.path()).await {
            Ok(p) => Some(p),
            Err(log) => {
                let msg = format!("custom checker CE: {log}");
                sqlx::query(
                    "UPDATE submissions SET status='JE', score=0, io_used=?, compile_log=?, judged_at=strftime('%s','now') WHERE id=?",
                )
                .bind(io.label())
                .bind(&msg)
                .bind(id)
                .execute(pool)
                .await?;
                broadcast(state, id, user_id, task_id, "JE", 0.0, 0, total).await;
                return Ok(());
            }
        }
    } else {
        None
    };

    // Che do subtask chuan IOI/VOI: diem subtask = ty trong * min(ty le diem tung test trong nhom).
    // Voi bo cham nhi phan (0/1), min = 1 khi va chi khi 100% test trong subtask deu AC.
    let subtask_mode = task.scoring_mode == "subtask";
    let mut sub_weight: HashMap<i64, f64> = HashMap::new();
    let mut sub_min_pts: HashMap<i64, f64> = HashMap::new();
    let mut sub_test_ids: HashMap<i64, Vec<i64>> = HashMap::new();
    for (tid, _, _, _, st, sw) in tests.iter() {
        sub_weight
            .entry(*st)
            .and_modify(|w| *w = w.max(*sw))
            .or_insert(*sw);
        sub_min_pts.entry(*st).or_insert(1.0);
        sub_test_ids.entry(*st).or_default().push(*tid);
    }
    let mut subtask_scored = 0f64;
    // Vi tri cuoi (0-based) cua tung subtask trong danh sach test de chot diem khi chay qua.
    let mut sub_last_pos: HashMap<i64, usize> = HashMap::new();
    for (n, (_, _, _, _, st, _)) in tests.iter().enumerate() {
        sub_last_pos.insert(*st, n);
    }

    let total_weight: i64 = tests.iter().map(|t| t.3.max(0)).sum::<i64>().max(1);
    let mut passed_weight = 0f64;
    let mut verdicts: Vec<String> = Vec::new();
    let mut max_time = 0i64;
    let mut max_mem = 0i64;

    for (n, (tid, idx, group, weight, st, _sw)) in tests.iter().enumerate() {
        let data = sqlx::query("SELECT input_data, output_data FROM testcases WHERE id=?")
            .bind(tid)
            .fetch_one(pool)
            .await?;
        let input: Vec<u8> = data.try_get("input_data")?;
        let expected: Vec<u8> = data.try_get("output_data")?;

        let case_dir = work.path().join(format!("t{idx}"));
        let run = execute_case(&prog, &io, input.clone(), tl, ml, cfg.judge.max_output_bytes, case_dir).await;
        let (verdict, time_ms, mem_kb, message, points) = match run {
            Err(e) => ("RTE".to_string(), 0i64, 0i64, e, 0f64),
            Ok(r) => match r.verdict {
                RunVerdict::Ok => {
                    let (v, pts, m) = if let Some(cp) = &checker_prog {
                        let chk_dir = work.path().join(format!("chk{idx}"));
                        match checker::run_custom_checker(cfg, cp, &chk_dir, &input, &r.output, &expected)
                            .await
                        {
                            Ok(checker::CheckerVerdict::Accept { points, message }) => {
                                let (ver, clamped) = classify_accept_points(points);
                                (ver, clamped, message)
                            }
                            Ok(checker::CheckerVerdict::Wa(m)) => ("WA", 0f64, m),
                            Ok(checker::CheckerVerdict::Je(m)) => ("JE", 0f64, m),
                            Err(m) => ("JE", 0f64, m),
                        }
                    } else {
                        match checker::check(kind, task.float_eps, &expected, &r.output) {
                            Ok(()) => ("AC", 1f64, String::new()),
                            Err(m) => ("WA", 0f64, m),
                        }
                    };
                    (v.to_string(), r.time_ms as i64, r.memory_kb as i64, m, pts)
                }
                RunVerdict::RuntimeError => {
                    let mut parts: Vec<String> = Vec::new();
                    if !r.diagnostic.is_empty() {
                        parts.push(r.diagnostic);
                    }
                    parts.push(format!("exit code {:?}, signal {:?}", r.exit_code, r.signal));
                    if !r.stderr.trim().is_empty() {
                        parts.push(r.stderr);
                    }
                    (
                        "RTE".to_string(),
                        r.time_ms as i64,
                        r.memory_kb as i64,
                        parts.join(". "),
                        0f64,
                    )
                }
                other => (
                    verdict_code(other).to_string(),
                    r.time_ms as i64,
                    r.memory_kb as i64,
                    r.diagnostic,
                    0f64,
                ),
            },
        };
        max_time = max_time.max(time_ms);
        max_mem = max_mem.max(mem_kb);
        let weight_f = (*weight).max(0) as f64;
        let accepted = verdict == "AC" || verdict == "PARTIAL";
        let test_score = if !subtask_mode && accepted {
            let p = points.clamp(0.0, 1.0);
            passed_weight += weight_f * p;
            task.max_score * weight_f * p / total_weight as f64
        } else {
            0.0
        };
        verdicts.push(verdict.clone());
        if subtask_mode {
            let eff = if accepted { points.clamp(0.0, 1.0) } else { 0.0 };
            sub_min_pts.entry(*st).and_modify(|m| *m = m.min(eff));
        }

        sqlx::query(
            "INSERT INTO submission_results (submission_id, testcase_id, idx, group_name, verdict, time_ms, memory_kb, score, message) \
             VALUES (?,?,?,?,?,?,?,?,?)",
        )
        .bind(id)
        .bind(tid)
        .bind(idx)
        .bind(group)
        .bind(&verdict)
        .bind(time_ms)
        .bind(mem_kb)
        .bind(round2(test_score))
        .bind(&message)
        .execute(pool)
        .await?;

        // Chot diem subtask khi chay qua test cuoi cua nhom (chia deu chinh xac den 0.01).
        let mut running_score;
        if subtask_mode {
            if sub_last_pos.get(st) == Some(&n) {
                let mult = sub_min_pts.get(st).copied().unwrap_or(0.0);
                let w = sub_weight.get(st).copied().unwrap_or(0.0);
                let subtask_pts = round2(task.max_score * w / 100.0 * mult);
                if subtask_pts > 0.0 {
                    subtask_scored = round2(subtask_scored + subtask_pts);
                }
                let ids = sub_test_ids.get(st).cloned().unwrap_or_default();
                let shares = distribute_score_cents(subtask_pts, ids.len());
                for (tc_id, per_test) in ids.iter().zip(shares.into_iter()) {
                    sqlx::query(
                        "UPDATE submission_results SET score=? WHERE submission_id=? AND testcase_id=?",
                    )
                    .bind(per_test)
                    .bind(id)
                    .bind(tc_id)
                    .execute(pool)
                    .await?;
                }
            }
            running_score = subtask_scored;
        } else {
            running_score = round2(task.max_score * passed_weight / total_weight as f64);
        }
        let done = n as i64 + 1;
        running_score = round2(running_score);
        sqlx::query("UPDATE submissions SET progress_done=?, score=? WHERE id=?")
            .bind(done)
            .bind(running_score)
            .bind(id)
            .execute(pool)
            .await?;
        broadcast(state, id, user_id, task_id, "RUNNING", running_score, done, total).await;
    }

    let score = if subtask_mode {
        round2(subtask_scored)
    } else {
        round2(task.max_score * passed_weight / total_weight as f64)
    };
    let status = summarize_submission_status(score, task.max_score, &verdicts);
    sqlx::query(
        "UPDATE submissions SET status=?, score=?, progress_done=?, time_ms=?, memory_kb=?, io_used=?, judged_at=strftime('%s','now') WHERE id=?",
    )
    .bind(&status)
    .bind(score)
    .bind(total)
    .bind(max_time)
    .bind(max_mem)
    .bind(io.label())
    .bind(id)
    .execute(pool)
    .await?;
    broadcast(state, id, user_id, task_id, &status, score, total, total).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn auto_detects_file_io() {
        let code = r#"#include <cstdio>
int main(){ freopen("BAI1.INP","r",stdin); freopen("BAI1.OUT","w",stdout); return 0; }"#;
        assert!(source_uses_files(code, Lang::Cpp, "BAI1.INP", "BAI1.OUT"));
        let code2 = "#include <fstream>\nint main(){ std::ifstream f(\"bai1.inp\"); }";
        assert!(source_uses_files(code2, Lang::Cpp, "BAI1.INP", "BAI1.OUT"));
    }

    #[test]
    fn auto_ignores_commented_and_plain_stdio() {
        let code = "#include <iostream>\nint main(){ // freopen(\"BAI1.INP\",\"r\",stdin);\n std::cin.tie(0); }";
        assert!(!source_uses_files(code, Lang::Cpp, "BAI1.INP", "BAI1.OUT"));
        let py = "# f = open('BAI1.INP')\nprint(input())";
        assert!(!source_uses_files(py, Lang::Python, "BAI1.INP", "BAI1.OUT"));
        let py2 = "f = open('BAI1.INP')\nprint(f.read())";
        assert!(source_uses_files(py2, Lang::Python, "BAI1.INP", "BAI1.OUT"));
    }

    #[test]
    fn resolve_modes() {
        let code = "int main(){ freopen(\"A.INP\",\"r\",stdin); }";
        assert!(resolve_io("auto", "A.INP", "A.OUT", code, Lang::Cpp).use_files);
        assert!(!resolve_io("stdio", "A.INP", "A.OUT", code, Lang::Cpp).use_files);
        assert!(resolve_io("file", "A.INP", "A.OUT", "int main(){}", Lang::Cpp).use_files);
    }

    async fn run_case_cpp(code: &str, tl: u64, ml: u64) -> CaseRun {
        let cfg = Config::default();
        let dir = tempfile::tempdir().unwrap();
        let prog = compile(&cfg, Lang::Cpp, code, dir.path()).await.expect("compile");
        let io = resolve_io("stdio", "A.INP", "A.OUT", code, Lang::Cpp);
        execute_case(&prog, &io, b"1\n".to_vec(), tl, ml, cfg.judge.max_output_bytes, dir.path().join("t1"))
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn sandbox_reports_ok_tle_mle_rte() {
        let ok = run_case_cpp("#include <cstdio>\nint main(){ puts(\"hi\"); }", 1000, 262_144).await;
        assert_eq!(ok.verdict, RunVerdict::Ok);
        assert_eq!(String::from_utf8_lossy(&ok.output).trim(), "hi");

        let tle = run_case_cpp("int main(){ volatile long long x=0; for(;;) x++; }", 300, 262_144).await;
        assert_eq!(tle.verdict, RunVerdict::TimeLimit);

        let mle = run_case_cpp(
            "#include <cstring>\nint main(){ for(int i=0;i<64;i++){ char*p=new char[16<<20]; memset(p,1,16<<20);} return 0; }",
            2000,
            65_536,
        )
        .await;
        assert_eq!(mle.verdict, RunVerdict::MemoryLimit);

        let rte = run_case_cpp("int main(){ int*p=0; *p=1; return 0; }", 1000, 262_144).await;
        assert_eq!(rte.verdict, RunVerdict::RuntimeError);

        let ce = compile(&Config::default(), Lang::Cpp, "int main(){ nope }", tempfile::tempdir().unwrap().path()).await;
        assert!(ce.is_err());
    }

    #[test]
    fn cpp_stack_flag_512mb_on_windows() {
        // Chong RTE doi nguon sau N >= 2e5: -Wl,--stack,536870912 (512 MB).
        let w = compiler::cpp_link_args(true);
        assert!(w.contains(&"-Wl,--stack,536870912".to_string()), "thieu cua so stack: {w:?}");
        assert!(w.contains(&"-static".to_string()));
        // Khong truyen cua so nay tren Linux (dung rlimit).
        let l = compiler::cpp_link_args(false);
        assert!(l.is_empty(), "Linux khong can stack flag: {l:?}");
    }

    #[tokio::test]
    async fn output_limit_exceeded_when_stdout_over_cap() {
        // In ~3 MB, gioi han 1 MB -> OLE thay vi nap vao RAM.
        let cfg = Config::default();
        let dir = tempfile::tempdir().unwrap();
        let code = "#include <string>\n#include <cstdio>\nint main(){ std::string s(1048576,'x'); for(int i=0;i<3;i++) puts(s.c_str()); }";
        let prog = compile(&cfg, Lang::Cpp, code, dir.path()).await.expect("compile");
        let io = resolve_io("stdio", "A.INP", "A.OUT", code, Lang::Cpp);
        let run = execute_case(
            &prog,
            &io,
            b"".to_vec(),
            5000,
            262_144,
            1024 * 1024,
            dir.path().join("ole"),
        )
        .await
        .unwrap();
        assert_eq!(run.verdict, RunVerdict::OutputLimit);
        assert_eq!(verdict_code(run.verdict), "OLE");
        // Doc bi cat tai 1MB - khong nap 3MB vao RAM.
        assert!(run.output.len() <= 1024 * 1024);
    }

    #[tokio::test]
    async fn deep_recursion_pipeline_ok() {
        // De quy sau (N = 100000): pipeline khong bi crash. Windows dung cua so
        // -Wl,--stack,536870912 (512 MB) de chong RTE voi N >= 2e5 - xem cpp_link_args.
        let cfg = Config::default();
        let dir = tempfile::tempdir().unwrap();
        let code = "#include <cstdio>\n__attribute__((noinline)) static long long f(long long n){ return n==0?0:f(n-1)+1; }\nint main(){ long long r=f(100000); printf(\"%lld\\n\", r); }";
        let prog = compile(&cfg, Lang::Cpp, code, dir.path()).await.expect("compile");
        let io = resolve_io("stdio", "A.INP", "A.OUT", code, Lang::Cpp);
        let run = execute_case(&prog, &io, b"".to_vec(), 5000, 262_144, cfg.judge.max_output_bytes, dir.path().join("deep"))
            .await
            .unwrap();
        assert_eq!(run.verdict, RunVerdict::Ok, "stderr: {}", run.stderr);
        assert_eq!(String::from_utf8_lossy(&run.output).trim(), "100000");
    }

    #[tokio::test]
    async fn compile_checker_with_testlib() {
        let cfg = Config::default();
        let dir = tempfile::tempdir().unwrap();
        let src = "#include \"testlib.h\"\nint main(int argc, char** argv){ registerTestlibCmd(argc, argv); if (ans.readLong() == ouf.readLong()) quitp(1.0); quitf(1, \"wrong\"); }";
        let prog = compiler::compile_checker(&cfg, src, dir.path()).await.expect("checker compile");
        assert!(prog.program.exists(), "checker binary phai ton tai");
        // testlib.h da duoc ghi ra thu moc bien dich.
        assert!(dir.path().join("testlib.h").exists());
    }

    #[test]
    fn freeze_boundary_modes() {
        use crate::models::Contest;
        use crate::routes::ranking::freeze_boundary;
        let base = Contest {
            id: 1,
            name: "t".into(),
            start_ts: Some(1000),
            end_ts: Some(7000),
            admit_k: 0,
            logo_url: String::new(),
            enable_webcam: 0,
            freeze_minutes: 60,
            is_frozen: 0,
            freeze_at: None,
            allow_student_profile_edit: 0,
        };
        // Auto: boundary = end - freeze_minutes*60.
        assert_eq!(freeze_boundary(&base), Some(7000 - 3600));
        // Admin bat buoc: dung freeze_at.
        let mut forced = base.clone();
        forced.is_frozen = 1;
        forced.freeze_at = Some(5000);
        assert_eq!(freeze_boundary(&forced), Some(5000));
        // Tat dong bang.
        let mut off = base.clone();
        off.is_frozen = 2;
        assert_eq!(freeze_boundary(&off), None);
        // Khong set phut dong bang.
        let mut nofreeze = base.clone();
        nofreeze.freeze_minutes = 0;
        assert_eq!(freeze_boundary(&nofreeze), None);
        // Admin bat ma chua co thoi diem -> chua dong bang.
        let mut notyet = base.clone();
        notyet.is_frozen = 1;
        notyet.freeze_at = None;
        assert_eq!(freeze_boundary(&notyet), None);
    }

    #[test]
    fn auto_detects_voi_macro_and_ignores_digit_sep_and_python_docstring() {
        let macro_cpp = "#include <cstdio>\n#define TASK \"BAI1\"\nint main(){ freopen(TASK\".inp\",\"r\",stdin); freopen(TASK\".out\",\"w\",stdout); }";
        assert!(source_uses_files(macro_cpp, Lang::Cpp, "BAI1.INP", "BAI1.OUT"));

        let concat_cpp = "#include <fstream>\n#include <string>\nint main(){ std::string t = \"BAI1\"; std::ifstream f(t + \".INP\"); }";
        assert!(source_uses_files(concat_cpp, Lang::Cpp, "BAI1.INP", "BAI1.OUT"));

        // C++14 digit separator khong duoc lam hong comment stripping.
        let digit_sep = "int main(){ const int MOD = 1'000'000'007; // freopen(\"BAI1.INP\",\"r\",stdin);\n return MOD; }";
        assert!(!source_uses_files(digit_sep, Lang::Cpp, "BAI1.INP", "BAI1.OUT"));

        // Python triple-quoted docstring comment khong kich hoat file IO gia.
        let py_doc = "\"\"\"\nf = open('BAI1.INP')\n\"\"\"\nprint(input())\n";
        assert!(!source_uses_files(py_doc, Lang::Python, "BAI1.INP", "BAI1.OUT"));
    }

    #[tokio::test]
    async fn case_insensitive_file_io_and_voi_macro_execution() {
        let cfg = Config::default();
        let dir = tempfile::tempdir().unwrap();
        // Task cau hinh SUM.INP/SUM.OUT nhung thi sinh dung macro chu thuong "sum" + ".inp"/".out".
        let code = r#"#include <cstdio>
#define TASK "sum"
int main() {
    if (!freopen(TASK".inp", "r", stdin)) return 1;
    if (!freopen(TASK".out", "w", stdout)) return 1;
    long long a, b;
    if (scanf("%lld %lld", &a, &b) != 2) return 2;
    printf("%lld\n", a + b);
    return 0;
}"#;
        let io = resolve_io("auto", "SUM.INP", "SUM.OUT", code, Lang::Cpp);
        assert!(io.use_files, "phai nhan dien file IO tu macro TASK");
        let prog = compile_with_opts(
            &cfg,
            Lang::Cpp,
            code,
            dir.path(),
            CompileOpts { define_online_judge: !io.use_files },
        )
        .await
        .expect("compile");
        let run = execute_case(
            &prog,
            &io,
            b"19 23\n".to_vec(),
            2000,
            262_144,
            cfg.judge.max_output_bytes,
            dir.path().join("case_ci"),
        )
        .await
        .unwrap();
        assert_eq!(run.verdict, RunVerdict::Ok, "stderr: {} diag: {}", run.stderr, run.diagnostic);
        assert_eq!(String::from_utf8_lossy(&run.output).trim(), "42");
    }

    #[tokio::test]
    async fn online_judge_macro_disables_local_debug_in_stdio_and_keeps_file_io() {
        let cfg = Config::default();
        let dir = tempfile::tempdir().unwrap();

        // 1. Che do stdio: #ifndef ONLINE_JUDGE freopen("local_debug.inp") duoc bo qua nho -DONLINE_JUDGE.
        let stdio_code = r#"#include <cstdio>
int main() {
#ifndef ONLINE_JUDGE
    if (!freopen("local_debug.inp", "r", stdin)) return 9;
#endif
    int x = 0;
    if (scanf("%d", &x) != 1) return 2;
    printf("%d\n", x * 2);
    return 0;
}"#;
        let io1 = resolve_io("auto", "SUM.INP", "SUM.OUT", stdio_code, Lang::Cpp);
        assert!(!io1.use_files);
        let prog1 = compile_with_opts(
            &cfg,
            Lang::Cpp,
            stdio_code,
            dir.path(),
            CompileOpts { define_online_judge: !io1.use_files },
        )
        .await
        .expect("compile stdio");
        let r1 = execute_case(&prog1, &io1, b"21\n".to_vec(), 2000, 262_144, cfg.judge.max_output_bytes, dir.path().join("c1"))
            .await
            .unwrap();
        assert_eq!(r1.verdict, RunVerdict::Ok);
        assert_eq!(String::from_utf8_lossy(&r1.output).trim(), "42");

        // 2. Che do file: #ifndef ONLINE_JUDGE freopen("SUM.INP") van chay vi khong bat -DONLINE_JUDGE.
        let file_code = r#"#include <cstdio>
int main() {
#ifndef ONLINE_JUDGE
    if (!freopen("SUM.INP", "r", stdin)) return 9;
    if (!freopen("SUM.OUT", "w", stdout)) return 9;
#endif
    int x = 0;
    if (scanf("%d", &x) != 1) return 2;
    printf("%d\n", x + 1);
    return 0;
}"#;
        let dir2 = tempfile::tempdir().unwrap();
        let io2 = resolve_io("auto", "SUM.INP", "SUM.OUT", file_code, Lang::Cpp);
        assert!(io2.use_files);
        let prog2 = compile_with_opts(
            &cfg,
            Lang::Cpp,
            file_code,
            dir2.path(),
            CompileOpts { define_online_judge: !io2.use_files },
        )
        .await
        .expect("compile file");
        let r2 = execute_case(&prog2, &io2, b"41\n".to_vec(), 2000, 262_144, cfg.judge.max_output_bytes, dir2.path().join("c2"))
            .await
            .unwrap();
        assert_eq!(r2.verdict, RunVerdict::Ok);
        assert_eq!(String::from_utf8_lossy(&r2.output).trim(), "42");
    }

    #[tokio::test]
    async fn deep_recursion_exceeds_default_8mb_linux_stack() {
        // 200_000 tang de quy * >=80 byte/khung = >16 MB stack (vuot moc mac dinh 8 MB tren Linux).
        let code = r#"#include <cstdio>
__attribute__((noinline)) static long long f(long long n) {
    volatile char frame[64];
    frame[0] = (char)(n & 127);
    if (n == 0) return frame[0];
    return f(n - 1) + 1 + (frame[0] & 0);
}
int main() { printf("%lld\n", f(200000)); return 0; }"#;
        let run = run_case_cpp(code, 5000, 262_144).await;
        assert_eq!(run.verdict, RunVerdict::Ok, "diag: {} stderr: {}", run.diagnostic, run.stderr);
        assert_eq!(String::from_utf8_lossy(&run.output).trim(), "200000");
    }

    #[tokio::test]
    async fn near_limit_memory_ok_and_high_memory_rte_not_mle() {
        // Dung 52 MB RSS trong gioi han 64 MB (~81%): phai OK (khong MLE gia do RLIMIT_AS).
        let ok_code = r#"#include <cstdio>
#include <cstring>
int main() {
    size_t sz = 52u << 20;
    char* p = new char[sz];
    memset(p, 7, sz);
    printf("%d\n", (int)p[sz - 1]);
    return 0;
}"#;
        let ok = run_case_cpp(ok_code, 3000, 65_536).await;
        assert_eq!(ok.verdict, RunVerdict::Ok, "mem_kb={} diag={}", ok.memory_kb, ok.diagnostic);
        assert_eq!(String::from_utf8_lossy(&ok.output).trim(), "7");

        // Dung 52 MB RSS trong gioi han 64 MB roi segfault -> phai la RTE (khong danh nham MLE).
        let rte_code = r#"#include <cstring>
int main() {
    size_t sz = 52u << 20;
    char* p = new char[sz];
    memset(p, 7, sz);
    volatile int* bad = nullptr;
    *bad = 1;
    return p[0];
}"#;
        let rte = run_case_cpp(rte_code, 3000, 65_536).await;
        assert_eq!(rte.verdict, RunVerdict::RuntimeError, "mem_kb={} diag={}", rte.memory_kb, rte.diagnostic);
        #[cfg(unix)]
        assert!(rte.diagnostic.contains("SIGSEGV"), "diag: {}", rte.diagnostic);
    }

    #[tokio::test]
    async fn ole_stops_infinite_output_promptly_as_ole() {
        let cfg = Config::default();
        let dir = tempfile::tempdir().unwrap();
        let code = r#"#include <cstdio>
#include <cstring>
int main() {
    static char buf[65536];
    memset(buf, 'A', sizeof(buf));
    for (;;) { fwrite(buf, 1, sizeof(buf), stdout); }
}"#;
        let prog = compile(&cfg, Lang::Cpp, code, dir.path()).await.expect("compile");
        let io = resolve_io("stdio", "A.INP", "A.OUT", code, Lang::Cpp);
        let t0 = std::time::Instant::now();
        let run = execute_case(
            &prog,
            &io,
            b"".to_vec(),
            5000,
            262_144,
            512 * 1024,
            dir.path().join("ole_inf"),
        )
        .await
        .unwrap();
        assert_eq!(run.verdict, RunVerdict::OutputLimit, "diag: {}", run.diagnostic);
        assert!(t0.elapsed() < std::time::Duration::from_secs(3), "OLE phai dung som");
    }

    #[tokio::test]
    async fn tle_cuts_off_promptly_near_limit() {
        let t0 = std::time::Instant::now();
        let run = run_case_cpp("int main(){ volatile long long x=0; for(;;) x++; }", 250, 262_144).await;
        assert_eq!(run.verdict, RunVerdict::TimeLimit);
        assert!(run.time_ms > 250, "time_ms={}", run.time_ms);
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(2),
            "TLE 250ms phai duoc cat som, thuc te {:?}",
            t0.elapsed()
        );
    }

    #[tokio::test]
    async fn testlib_checker_accuracy_and_cache() {
        let cfg = Config::default();
        let dir = tempfile::tempdir().unwrap();
        let src = r#"#include "testlib.h"
int main(int argc, char** argv) {
    registerTestlibCmd(argc, argv);
    int mode = inf.readInt();
    if (mode == 1) {
        double e = ans.readDouble();
        double g = ouf.readDouble();
        ouf.readEof();
        if (doubleCompare(e, g, 1e-6)) quitf(_ok, "exact");
        quitf(_wa, "mismatch");
    } else if (mode == 2) {
        long long e = ans.readLong();
        long long g = ouf.readLong();
        ouf.readEof();
        if (e == g) quitp(0.5, "half credit");
        quitf(_wa, "wrong int");
    }
    quitf(_fail, "bad mode");
}"#;
        let p1 = compiler::compile_checker_cached(&cfg, src, dir.path())
            .await
            .expect("compile cached 1");
        let p2 = compiler::compile_checker_cached(&cfg, src, dir.path())
            .await
            .expect("compile cached 2");
        assert_eq!(p1.program, p2.program, "lan 2 phai dung lai binary trong cache");

        // 1. Float + UTF-8 BOM trong answer -> AC.
        let v_ok = checker::run_custom_checker(&cfg, &p1, &dir.path().join("c1"), b"1\n", b"3.1415927\n", b"\xef\xbb\xbf3.1415926\n")
            .await
            .unwrap();
        assert!(matches!(v_ok, checker::CheckerVerdict::Accept { points, .. } if (points - 1.0).abs() < 1e-9));

        // 2. Thi sinh in NaN -> WA (KHONG duoc AC).
        let v_nan = checker::run_custom_checker(&cfg, &p1, &dir.path().join("c2"), b"1\n", b"NaN\n", b"1.0\n")
            .await
            .unwrap();
        assert!(matches!(v_nan, checker::CheckerVerdict::Wa(_)), "NaN phai la WA, got {v_nan:?}");

        // 3. Thi sinh in so tran int64 -> WA (KHONG duoc ep thanh LLONG_MAX).
        let v_ovf = checker::run_custom_checker(
            &cfg,
            &p1,
            &dir.path().join("c3"),
            b"2\n",
            b"99999999999999999999999999999\n",
            b"9223372036854775807\n",
        )
        .await
        .unwrap();
        assert!(matches!(v_ovf, checker::CheckerVerdict::Wa(_)), "overflow phai la WA, got {v_ovf:?}");

        // 4. Dap an (ans) hong/rong -> JE (_fail = 3), KHONG phai WA.
        let v_je = checker::run_custom_checker(&cfg, &p1, &dir.path().join("c4"), b"2\n", b"5\n", b"")
            .await
            .unwrap();
        assert!(matches!(v_je, checker::CheckerVerdict::Je(_)), "ans rong phai la JE, got {v_je:?}");

        // 5. Partial quitp(0.5, "half credit") giu nguyen diem va ghi chu.
        let v_part = checker::run_custom_checker(&cfg, &p1, &dir.path().join("c5"), b"2\n", b"7\n", b"7\n")
            .await
            .unwrap();
        match v_part {
            checker::CheckerVerdict::Accept { points, message } => {
                assert!((points - 0.5).abs() < 1e-9);
                assert_eq!(message, "half credit");
            }
            other => panic!("expected partial accept, got {other:?}"),
        }
        // Thu muc checker tam phai duoc don dep ngay sau moi test.
        assert!(!dir.path().join("c5").exists());
    }

    #[test]
    fn subtask_cent_distribution_and_verdict_summary() {
        for (pts, count) in [(30.0, 9), (30.0, 7), (100.0, 3), (30.0, 6), (0.0, 5)] {
            let shares = distribute_score_cents(pts, count);
            assert_eq!(shares.len(), count);
            let sum: f64 = shares.iter().sum();
            assert!((sum - round2(pts)).abs() < 1e-9, "pts={pts} count={count} shares={shares:?} sum={sum}");
        }
        assert_eq!(classify_accept_points(0.0), ("WA", 0.0));
        assert_eq!(classify_accept_points(0.5), ("PARTIAL", 0.5));
        assert_eq!(classify_accept_points(1.0), ("AC", 1.0));
        // Co JE o bat ky test nao -> tong bai phai la JE (khong che khuat thanh PARTIAL).
        assert_eq!(
            summarize_submission_status(50.0, 100.0, &["AC".into(), "JE".into()]),
            "JE"
        );
        assert_eq!(
            summarize_submission_status(100.0, 100.0, &["AC".into(), "AC".into()]),
            "AC"
        );
        assert_eq!(
            summarize_submission_status(50.0, 100.0, &["AC".into(), "WA".into()]),
            "PARTIAL"
        );
    }

    #[tokio::test]
    async fn python_utf8_io_works() {
        let cfg = Config::default();
        let dir = tempfile::tempdir().unwrap();
        let code = "s = input()\nprint(s.upper())\n";
        let prog = compile(&cfg, Lang::Python, code, dir.path()).await.expect("py compile");
        let io = resolve_io("stdio", "A.INP", "A.OUT", code, Lang::Python);
        let run = execute_case(
            &prog,
            &io,
            "Lào Cai\n".as_bytes().to_vec(),
            3000,
            262_144,
            cfg.judge.max_output_bytes,
            dir.path().join("py_utf8"),
        )
        .await
        .unwrap();
        assert_eq!(run.verdict, RunVerdict::Ok, "stderr: {}", run.stderr);
        assert_eq!(String::from_utf8_lossy(&run.output).trim(), "LÀO CAI");
    }
}
