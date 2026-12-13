//! Luong judge chuan: bien dich -> nhan dien Auto-IO -> chay tung test -> ban WebSocket.

pub mod checker;
pub mod compiler;
pub mod runner;
pub mod testgen;

pub use compiler::*;
pub use runner::*;

use std::collections::HashMap;

use sqlx::Row;
use tokio::sync::mpsc;

use crate::models::{Task, WsEvent, TASK_COLS};
use crate::sandbox::RunVerdict;
use crate::Shared;

use checker::CheckerKind;

// ---------------------------------------------------------------------------
// Hang doi cham bai
// ---------------------------------------------------------------------------

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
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
}

impl JudgeState {
    pub fn new(workers: usize) -> Self {
        Self {
            workers: std::sync::atomic::AtomicUsize::new(workers.max(1)),
            ..Default::default()
        }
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
        // Gioi han so bai cham dong thoi = judge_workers (mac dinh 1 de chay CPU chinh xac).
        while state.judge.running.load(Ordering::SeqCst) >= state.judge.workers.load(Ordering::SeqCst) {
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        }
        state.judge.running.fetch_add(1, Ordering::SeqCst);
        let st = state.clone();
        tokio::spawn(async move {
            let t0 = std::time::Instant::now();
            if let Err(e) = judge_submission(&st, id).await {
                eprintln!("[judge] loi khi cham bai #{id}: {e:#}");
                let _ = sqlx::query(
                    "UPDATE submissions SET status='SE', compile_log=?, judged_at=strftime('%s','now') WHERE id=?",
                )
                .bind(format!("system error: {e:#}"))
                .bind(id)
                .execute(&st.pool)
                .await;
                broadcast(&st, id, 0, 0, "SE", 0.0, 0, 0).await;
            }
            st.judge.running.fetch_sub(1, Ordering::SeqCst);
            st.judge.judged.fetch_add(1, Ordering::SeqCst);
            st.judge
                .time_sum_ms
                .fetch_add(t0.elapsed().as_millis() as u64, Ordering::SeqCst);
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
    sqlx::query("UPDATE submissions SET status='RUNNING', score=0, progress_done=0, progress_total=?, compile_log=NULL WHERE id=?")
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

    let work = tempfile::Builder::new().prefix("lcoj-").tempdir_in(cfg.work_root())?;
    let prog = match compile(cfg, lang, &source, work.path()).await {
        Ok(p) => p,
        Err(log) => {
            sqlx::query("UPDATE submissions SET status='CE', score=0, compile_log=?, judged_at=strftime('%s','now') WHERE id=?")
                .bind(&log)
                .bind(id)
                .execute(pool)
                .await?;
            broadcast(state, id, user_id, task_id, "CE", 0.0, 0, total).await;
            return Ok(());
        }
    };

    let io = resolve_io(&task.io_mode, &task.input_file, &task.output_file, &source, lang);
    let kind = CheckerKind::parse(&task.checker);
    let tl = task.time_limit_ms.max(1) as u64;
    let ml = task.memory_limit_kb.max(0) as u64;

    // Custom Checker C++: bien dich mot lan, chay moi test qua checker.exe.
    let use_custom = task.checker_lang == "cpp" && !task.checker_code.trim().is_empty();
    let checker_prog = if use_custom {
        match compiler::compile_checker(cfg, &task.checker_code, work.path()).await {
            Ok(p) => Some(p),
            Err(log) => {
                let msg = format!("custom checker CE: {log}");
                sqlx::query(
                    "UPDATE submissions SET status='CE', score=0, compile_log=?, judged_at=strftime('%s','now') WHERE id=?",
                )
                .bind(&msg)
                .bind(id)
                .execute(pool)
                .await?;
                broadcast(state, id, user_id, task_id, "CE", 0.0, 0, total).await;
                return Ok(());
            }
        }
    } else {
        None
    };

    // Che do subtask: diem gom theo nhom - tat ca test trong subtask deu AC moi nhan diem.
    let subtask_mode = task.scoring_mode == "subtask";
    let mut sub_order: Vec<i64> = Vec::new();
    let mut sub_weight: HashMap<i64, f64> = HashMap::new();
    let mut sub_ok: HashMap<i64, bool> = HashMap::new();
    let mut sub_test_ids: HashMap<i64, Vec<i64>> = HashMap::new();
    for (tid, _, _, _, st, sw) in tests.iter() {
        if !sub_weight.contains_key(st) {
            sub_order.push(*st);
            sub_weight.insert(*st, *sw);
            sub_ok.insert(*st, true);
        }
        sub_test_ids.entry(*st).or_default().push(*tid);
    }
    let mut subtask_scored = 0f64;
    // Vị trí cuối (0-based) của từng subtask trong danh sách test để chốt điểm khi chạy qua.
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
                            Ok(checker::CheckerVerdict::Accept { points, message }) => ("AC", points, message),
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
                RunVerdict::RuntimeError => (
                    "RTE".to_string(),
                    r.time_ms as i64,
                    r.memory_kb as i64,
                    format!("exit code {:?}, signal {:?}. {}", r.exit_code, r.signal, r.stderr),
                    0f64,
                ),
                other => (
                    verdict_code(other).to_string(),
                    r.time_ms as i64,
                    r.memory_kb as i64,
                    String::new(),
                    0f64,
                ),
            },
        };
        max_time = max_time.max(time_ms);
        max_mem = max_mem.max(mem_kb);
        let weight_f = (*weight).max(0) as f64;
        let test_score = if !subtask_mode && verdict == "AC" {
            passed_weight += weight_f * points.clamp(0.0, 1.0);
            task.max_score * weight_f * points.clamp(0.0, 1.0) / total_weight as f64
        } else {
            0.0
        };
        verdicts.push(verdict.clone());
        if subtask_mode {
            sub_ok.entry(*st).and_modify(|ok| *ok = *ok && verdict == "AC");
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

        // Chot diem subtask khi chay qua test cuoi cua nhom.
        let mut running_score;
        if subtask_mode {
            if sub_last_pos.get(st) == Some(&n) {
                let achieved = sub_ok.get(st).copied().unwrap_or(false);
                let w = sub_weight.get(st).copied().unwrap_or(0.0);
                let subtask_pts = if achieved { task.max_score * w / 100.0 } else { 0.0 };
                if achieved {
                    subtask_scored += subtask_pts;
                }
                // Ghi diem tung test trong subtask: deu / so test neu dat, 0 neu khong.
                let ids = sub_test_ids.get(st).cloned().unwrap_or_default();
                let n_tests = ids.len().max(1) as f64;
                let per_test = if achieved { subtask_pts / n_tests } else { 0.0 };
                for tc_id in &ids {
                    sqlx::query(
                        "UPDATE submission_results SET score=? WHERE submission_id=? AND testcase_id=?",
                    )
                    .bind(round2(per_test))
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
    let status = if score >= task.max_score - 1e-9 && verdicts.iter().all(|v| v == "AC") {
        "AC".to_string()
    } else if score > 0.0 {
        "PARTIAL".to_string()
    } else {
        verdicts.iter().find(|v| v.as_str() != "AC").cloned().unwrap_or_else(|| "WA".to_string())
    };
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
}
