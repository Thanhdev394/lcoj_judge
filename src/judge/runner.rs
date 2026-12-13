//! Chay mot test trong sandbox, doc output gioi han (OLE) va phan loai ket qua.

use std::path::{Path, PathBuf};

use crate::sandbox::{self, RunSpec, RunVerdict};

use super::compiler::{read_capped, truncate_text, Lang, Program};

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
    max_output_bytes: u64,
    case_dir: &Path,
) -> Result<CaseRun, String> {
    // Doc toi da max_output_bytes (mac dinh 64 MB) - vuot qua thi danh OLE, khong nap vao RAM.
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
    fn file_exceeds(p: &Path, cap: u64) -> bool {
        std::fs::metadata(p).map(|m| m.len() > cap).unwrap_or(false)
    }
    let mut output_limit = false;
    let mut output = Vec::new();
    if io.use_files {
        let op = case_dir.join(&io.output_file);
        output_limit = file_exceeds(&op, max_output_bytes);
        output = read_capped(&op, max_output_bytes);
        // File mode nhung khong ghi gi ra file -> doc stdout lam phuong an phu.
        if output.is_empty() && !output_limit {
            output_limit = file_exceeds(&stdout_path, max_output_bytes);
            output = read_capped(&stdout_path, max_output_bytes);
        }
    } else {
        output_limit = file_exceeds(&stdout_path, max_output_bytes);
        output = read_capped(&stdout_path, max_output_bytes);
    }
    let stderr = truncate_text(&String::from_utf8_lossy(&read_capped(&stderr_path, 4096)), 300);
    let _ = std::fs::remove_dir_all(case_dir);
    // Chuong trinh bi tu choi cap phat bo nho thuong chet voi bad_alloc / MemoryError.
    let mut verdict = outcome.verdict;
    if output_limit && verdict == RunVerdict::Ok {
        verdict = RunVerdict::OutputLimit;
    }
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
    max_output_bytes: u64,
    case_dir: PathBuf,
) -> Result<CaseRun, String> {
    let prog = prog.clone();
    let io = io.clone();
    tokio::task::spawn_blocking(move || {
        execute_case_blocking(
            &prog,
            &io,
            &input,
            time_limit_ms,
            memory_limit_kb,
            max_output_bytes,
            &case_dir,
        )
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
        RunVerdict::OutputLimit => "OLE",
    }
}

