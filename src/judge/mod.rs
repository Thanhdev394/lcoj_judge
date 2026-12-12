//! Luong judge chuan: bien dich -> nhan dien Auto-IO -> chay tung test -> ban WebSocket.

pub mod checker;
pub mod testgen;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sqlx::Row;
use tokio::sync::{mpsc, Semaphore};

use crate::config::Config;
use crate::models::{Task, WsEvent, TASK_COLS};
use crate::sandbox::{self, RunSpec, RunVerdict};
use crate::Shared;

use checker::CheckerKind;

const MAX_OUTPUT_BYTES: u64 = 64 * 1024 * 1024;

// ---------------------------------------------------------------------------
// Ngon ngu va chuong trinh da bien dich
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Cpp,
    Python,
}

impl Lang {
    pub fn parse(s: &str) -> Option<Lang> {
        match s.trim().to_ascii_lowercase().as_str() {
            "cpp" | "c++" | "cc" | "cxx" => Some(Lang::Cpp),
            "python" | "py" | "python3" => Some(Lang::Python),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Lang::Cpp => "cpp",
            Lang::Python => "python",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Program {
    pub program: PathBuf,
    pub args: Vec<String>,
}

fn read_capped(path: &Path, cap: u64) -> Vec<u8> {
    let mut buf = Vec::new();
    if let Ok(f) = std::fs::File::open(path) {
        let _ = f.take(cap).read_to_end(&mut buf);
    }
    buf
}

fn truncate_text(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let cut: String = s.chars().take(max_chars).collect();
        format!("{cut}\n...(truncated)")
    }
}

/// Bien dich ma nguon trong `dir`. Loi tra ve la noi dung compile log.
pub async fn compile(cfg: &Config, lang: Lang, source: &str, dir: &Path) -> Result<Program, String> {
    let timeout = cfg.judge.compile_timeout_ms;
    let (program, args, result_prog): (PathBuf, Vec<String>, Program) = match lang {
        Lang::Cpp => {
            let src = dir.join("main.cpp");
            std::fs::write(&src, source).map_err(|e| format!("cannot write source: {e}"))?;
            let exe = dir.join(if cfg!(windows) { "main.exe" } else { "main" });
            let mut args: Vec<String> = vec!["-O2".into(), "-std=c++17".into()];
            if cfg!(windows) {
                args.push("-static".into());
                args.push("-Wl,--stack,268435456".into());
            }
            args.push("-o".into());
            args.push(exe.to_string_lossy().into_owned());
            args.push("main.cpp".into());
            (
                PathBuf::from(&cfg.tools.gpp),
                args,
                Program { program: exe, args: vec![] },
            )
        }
        Lang::Python => {
            let src = dir.join("main.py");
            std::fs::write(&src, source).map_err(|e| format!("cannot write source: {e}"))?;
            (
                PathBuf::from(&cfg.tools.python),
                vec!["-m".into(), "py_compile".into(), "main.py".into()],
                Program { program: PathBuf::from(&cfg.tools.python), args: vec![src.to_string_lossy().into_owned()] },
            )
        }
    };
    let err_path = dir.join("compile_err.txt");
    let spec = RunSpec {
        program,
        args,
        cwd: dir.to_path_buf(),
        stdin_path: None,
        stdout_path: dir.join("compile_out.txt"),
        stderr_path: err_path.clone(),
        time_limit_ms: timeout,
        wall_limit_ms: timeout + 2000,
        memory_limit_kb: 0,
    };
    let outcome = sandbox::run(spec).await.map_err(|e| format!("cannot start compiler: {e}"))?;
    let log = String::from_utf8_lossy(&read_capped(&err_path, 64 * 1024)).into_owned();
    if outcome.verdict != RunVerdict::Ok {
        let mut msg = truncate_text(&log, 8000);
        if outcome.verdict == RunVerdict::TimeLimit {
            msg.push_str("\ncompile time limit exceeded");
        }
        if msg.trim().is_empty() {
            msg = format!("compiler exited with code {:?}", outcome.exit_code);
        }
        return Err(msg);
    }
    Ok(result_prog)
}

// ---------------------------------------------------------------------------
// Nhan dien che do Nhap/Xuat (Auto / Stdio / File)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct IoPlan {
    pub use_files: bool,
    pub input_file: String,
    pub output_file: String,
}

impl IoPlan {
    pub fn label(&self) -> &'static str {
        if self.use_files {
            "file"
        } else {
            "stdio"
        }
    }
}

fn safe_file_name(name: &str, fallback: &str) -> String {
    let n = Path::new(name.trim())
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    if n.is_empty() {
        fallback.to_string()
    } else {
        n
    }
}

/// Bo chu thich (va giu nguyen chuoi ky tu) de viec quet lenh mo tep khong bi danh lua boi code da comment.
pub fn strip_comments(src: &str, lang: Lang) -> String {
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match lang {
            Lang::Cpp if c == '/' && next == Some('/') => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            Lang::Cpp if c == '/' && next == Some('*') => {
                i += 2;
                while i < chars.len() && !(chars[i] == '*' && chars.get(i + 1) == Some(&'/')) {
                    i += 1;
                }
                i += 2;
                out.push(' ');
            }
            Lang::Python if c == '#' => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            _ if c == '"' || c == '\'' => {
                let quote = c;
                out.push(c);
                i += 1;
                while i < chars.len() {
                    let d = chars[i];
                    out.push(d);
                    i += 1;
                    if d == '\\' && i < chars.len() {
                        out.push(chars[i]);
                        i += 1;
                    } else if d == quote || d == '\n' {
                        break;
                    }
                }
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// Ma nguon co lenh mo tep gan voi ten tep vao/ra hay khong.
pub fn source_uses_files(source: &str, lang: Lang, input_file: &str, output_file: &str) -> bool {
    let low = strip_comments(source, lang).to_ascii_lowercase();
    const KEYWORDS: [&str; 7] = ["freopen", "ifstream", "ofstream", "fstream", "open(", "assign(", "fopen"];
    if !KEYWORDS.iter().any(|k| low.contains(k)) {
        return false;
    }
    [input_file, output_file]
        .iter()
        .filter(|n| !n.trim().is_empty())
        .any(|n| low.contains(&n.trim().to_ascii_lowercase()))
}

pub fn resolve_io(mode: &str, input_file: &str, output_file: &str, source: &str, lang: Lang) -> IoPlan {
    let input = safe_file_name(input_file, "INPUT.INP");
    let output = safe_file_name(output_file, "OUTPUT.OUT");
    let use_files = match mode {
        "file" => true,
        "stdio" => false,
        _ => source_uses_files(source, lang, &input, &output),
    };
    IoPlan { use_files, input_file: input, output_file: output }
}

// ---------------------------------------------------------------------------
// Chay mot test
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct CaseRun {
    pub verdict: RunVerdict,
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    pub time_ms: u64,
    pub memory_kb: u64,
    pub output: Vec<u8>,
    pub stderr: String,
}

fn execute_case_blocking(
    prog: &Program,
    io: &IoPlan,
    input: &[u8],
    time_limit_ms: u64,
    memory_limit_kb: u64,
    case_dir: &Path,
) -> Result<CaseRun, String> {
    std::fs::create_dir_all(case_dir).map_err(|e| format!("cannot create case dir: {e}"))?;
    let stdout_path = case_dir.join("__stdout.txt");
    let stderr_path = case_dir.join("__stderr.txt");
    let stdin_path = if io.use_files {
        std::fs::write(case_dir.join(&io.input_file), input).map_err(|e| format!("cannot write input file: {e}"))?;
        None
    } else {
        let p = case_dir.join("__stdin.txt");
        std::fs::write(&p, input).map_err(|e| format!("cannot write stdin file: {e}"))?;
        Some(p)
    };
    let spec = RunSpec {
        program: prog.program.clone(),
        args: prog.args.clone(),
        cwd: case_dir.to_path_buf(),
        stdin_path,
        stdout_path: stdout_path.clone(),
        stderr_path: stderr_path.clone(),
        time_limit_ms,
        wall_limit_ms: time_limit_ms.saturating_mul(2).saturating_add(1000),
        memory_limit_kb,
    };
    let outcome = sandbox::run_blocking(&spec).map_err(|e| format!("cannot run program: {e}"))?;
    let mut output = Vec::new();
    if io.use_files {
        output = read_capped(&case_dir.join(&io.output_file), MAX_OUTPUT_BYTES);
    }
    if output.is_empty() {
        output = read_capped(&stdout_path, MAX_OUTPUT_BYTES);
    }
    let stderr = truncate_text(&String::from_utf8_lossy(&read_capped(&stderr_path, 4096)), 300);
    let _ = std::fs::remove_dir_all(case_dir);
    // Chuong trinh bi tu choi cap phat bo nho thuong chet voi bad_alloc / MemoryError.
    let mut verdict = outcome.verdict;
    if verdict == RunVerdict::RuntimeError && memory_limit_kb > 0 {
        let low = stderr.to_ascii_lowercase();
        if low.contains("bad_alloc") || low.contains("memoryerror") || low.contains("cannot allocate memory") {
            verdict = RunVerdict::MemoryLimit;
        }
    }
    Ok(CaseRun {
        verdict,
        exit_code: outcome.exit_code,
        signal: outcome.signal,
        time_ms: outcome.time_ms,
        memory_kb: outcome.memory_kb,
        output,
        stderr,
    })
}

pub async fn execute_case(
    prog: &Program,
    io: &IoPlan,
    input: Vec<u8>,
    time_limit_ms: u64,
    memory_limit_kb: u64,
    case_dir: PathBuf,
) -> Result<CaseRun, String> {
    let prog = prog.clone();
    let io = io.clone();
    tokio::task::spawn_blocking(move || {
        execute_case_blocking(&prog, &io, &input, time_limit_ms, memory_limit_kb, &case_dir)
    })
    .await
    .map_err(|e| format!("join error: {e}"))?
}

pub fn verdict_code(v: RunVerdict) -> &'static str {
    match v {
        RunVerdict::Ok => "OK",
        RunVerdict::TimeLimit => "TLE",
        RunVerdict::MemoryLimit => "MLE",
        RunVerdict::RuntimeError => "RTE",
    }
}

// ---------------------------------------------------------------------------
// Hang doi cham bai
// ---------------------------------------------------------------------------

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

pub fn broadcast(state: &Shared, id: i64, user_id: i64, task_id: i64, status: &str, score: f64, done: i64, total: i64) {
    let ev = WsEvent {
        kind: "submission",
        submission_id: id,
        user_id,
        task_id,
        status: status.to_string(),
        score,
        done,
        total,
    };
    if let Ok(text) = serde_json::to_string(&ev) {
        let _ = state.events.send(text);
    }
}

pub async fn worker(state: Shared, mut rx: mpsc::UnboundedReceiver<i64>) {
    let sem = Arc::new(Semaphore::new(state.cfg.judge.parallel.max(1)));
    while let Some(id) = rx.recv().await {
        let permit = match sem.clone().acquire_owned().await {
            Ok(p) => p,
            Err(_) => break,
        };
        let st = state.clone();
        tokio::spawn(async move {
            if let Err(e) = judge_submission(&st, id).await {
                eprintln!("[judge] loi khi cham bai #{id}: {e:#}");
                let _ = sqlx::query(
                    "UPDATE submissions SET status='SE', compile_log=?, judged_at=strftime('%s','now') WHERE id=?",
                )
                .bind(format!("system error: {e:#}"))
                .bind(id)
                .execute(&st.pool)
                .await;
                broadcast(&st, id, 0, 0, "SE", 0.0, 0, 0);
            }
            drop(permit);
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
    let tests: Vec<(i64, i64, String, i64)> = sqlx::query_as(
        "SELECT id, idx, group_name, weight FROM testcases WHERE task_id=? ORDER BY idx",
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
    broadcast(state, id, user_id, task_id, "RUNNING", 0.0, 0, total);

    if tests.is_empty() {
        sqlx::query("UPDATE submissions SET status='SE', compile_log='task has no testcases', judged_at=strftime('%s','now') WHERE id=?")
            .bind(id)
            .execute(pool)
            .await?;
        broadcast(state, id, user_id, task_id, "SE", 0.0, 0, 0);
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
            broadcast(state, id, user_id, task_id, "CE", 0.0, 0, total);
            return Ok(());
        }
    };

    let io = resolve_io(&task.io_mode, &task.input_file, &task.output_file, &source, lang);
    let kind = CheckerKind::parse(&task.checker);
    let tl = task.time_limit_ms.max(1) as u64;
    let ml = task.memory_limit_kb.max(0) as u64;

    let total_weight: i64 = tests.iter().map(|t| t.3.max(0)).sum::<i64>().max(1);
    let mut passed_weight = 0i64;
    let mut verdicts: Vec<String> = Vec::new();
    let mut max_time = 0i64;
    let mut max_mem = 0i64;

    for (n, (tid, idx, group, weight)) in tests.iter().enumerate() {
        let data = sqlx::query("SELECT input_data, output_data FROM testcases WHERE id=?")
            .bind(tid)
            .fetch_one(pool)
            .await?;
        let input: Vec<u8> = data.try_get("input_data")?;
        let expected: Vec<u8> = data.try_get("output_data")?;

        let case_dir = work.path().join(format!("t{idx}"));
        let run = execute_case(&prog, &io, input, tl, ml, case_dir).await;
        let (verdict, time_ms, mem_kb, message) = match run {
            Err(e) => ("RTE".to_string(), 0i64, 0i64, e),
            Ok(r) => match r.verdict {
                RunVerdict::Ok => match checker::check(kind, task.float_eps, &expected, &r.output) {
                    Ok(()) => ("AC".to_string(), r.time_ms as i64, r.memory_kb as i64, String::new()),
                    Err(m) => ("WA".to_string(), r.time_ms as i64, r.memory_kb as i64, m),
                },
                RunVerdict::RuntimeError => (
                    "RTE".to_string(),
                    r.time_ms as i64,
                    r.memory_kb as i64,
                    format!("exit code {:?}, signal {:?}. {}", r.exit_code, r.signal, r.stderr),
                ),
                other => (verdict_code(other).to_string(), r.time_ms as i64, r.memory_kb as i64, String::new()),
            },
        };
        max_time = max_time.max(time_ms);
        max_mem = max_mem.max(mem_kb);
        let test_score = if verdict == "AC" {
            passed_weight += (*weight).max(0);
            task.max_score * (*weight).max(0) as f64 / total_weight as f64
        } else {
            0.0
        };
        verdicts.push(verdict.clone());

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

        let done = n as i64 + 1;
        let running_score = round2(task.max_score * passed_weight as f64 / total_weight as f64);
        sqlx::query("UPDATE submissions SET progress_done=?, score=? WHERE id=?")
            .bind(done)
            .bind(running_score)
            .bind(id)
            .execute(pool)
            .await?;
        broadcast(state, id, user_id, task_id, "RUNNING", running_score, done, total);
    }

    let score = round2(task.max_score * passed_weight as f64 / total_weight as f64);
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
    broadcast(state, id, user_id, task_id, &status, score, total, total);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        execute_case(&prog, &io, b"1\n".to_vec(), tl, ml, dir.path().join("t1")).await.unwrap()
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
}
