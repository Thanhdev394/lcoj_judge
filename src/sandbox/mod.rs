//! Tang chay tien trinh an toan: gioi han thoi gian (ms), bo nho (KB), don sach tien trinh con.
//!
//! - Windows: Win32 Job Objects (xem `windows.rs`).
//! - Unix: setrlimit + process group + wait4 (xem `unix.rs`).

use std::fs::File;
use std::io;
use std::path::PathBuf;
use std::process::Stdio;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as backend;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use self::windows as backend;

#[derive(Debug, Clone)]
pub struct RunSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// Tep dua vao stdin (None = rong).
    pub stdin_path: Option<PathBuf>,
    pub stdout_path: PathBuf,
    pub stderr_path: PathBuf,
    /// Gioi han thoi gian CPU (ms).
    pub time_limit_ms: u64,
    /// Gioi han thoi gian thuc (ms) de tranh treo.
    pub wall_limit_ms: u64,
    /// Gioi han bo nho (KB), 0 = khong gioi han.
    pub memory_limit_kb: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunVerdict {
    Ok,
    TimeLimit,
    MemoryLimit,
    RuntimeError,
    /// Output (stdout/.OUT) vuot qua gioi han cho phep - Output Limit Exceeded.
    OutputLimit,
}

#[derive(Debug, Clone)]
pub struct RunOutcome {
    pub verdict: RunVerdict,
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    pub time_ms: u64,
    pub memory_kb: u64,
}

/// Chay dong bo (chan luong goi). Dung `run` trong ngu canh async.
pub fn run_blocking(spec: &RunSpec) -> io::Result<RunOutcome> {
    backend::run(spec)
}

pub async fn run(spec: RunSpec) -> io::Result<RunOutcome> {
    match tokio::task::spawn_blocking(move || run_blocking(&spec)).await {
        Ok(r) => r,
        Err(e) => Err(io::Error::new(io::ErrorKind::Other, e.to_string())),
    }
}

pub(crate) fn open_stdio(spec: &RunSpec) -> io::Result<(Stdio, Stdio, Stdio)> {
    let stdin = match &spec.stdin_path {
        Some(p) => Stdio::from(File::open(p)?),
        None => Stdio::null(),
    };
    let stdout = Stdio::from(File::create(&spec.stdout_path)?);
    let stderr = Stdio::from(File::create(&spec.stderr_path)?);
    Ok((stdin, stdout, stderr))
}

/// Phan loai ket qua chay (dung chung cho hai backend).
pub(crate) fn classify(
    spec: &RunSpec,
    exit_code: Option<i32>,
    signal: Option<i32>,
    timed_out: bool,
    time_ms: u64,
    memory_kb: u64,
) -> RunVerdict {
    if timed_out || (spec.time_limit_ms > 0 && time_ms > spec.time_limit_ms) {
        return RunVerdict::TimeLimit;
    }
    let failed = signal.is_some() || exit_code != Some(0);
    if spec.memory_limit_kb > 0 {
        if memory_kb > spec.memory_limit_kb {
            return RunVerdict::MemoryLimit;
        }
        if failed && memory_kb.saturating_mul(10) >= spec.memory_limit_kb.saturating_mul(8) {
            return RunVerdict::MemoryLimit;
        }
    }
    if failed {
        RunVerdict::RuntimeError
    } else {
        RunVerdict::Ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_basic() {
        let spec = RunSpec {
            program: PathBuf::new(),
            args: vec![],
            cwd: PathBuf::new(),
            stdin_path: None,
            stdout_path: PathBuf::new(),
            stderr_path: PathBuf::new(),
            time_limit_ms: 1000,
            wall_limit_ms: 3000,
            memory_limit_kb: 1000,
        };
        assert_eq!(classify(&spec, Some(0), None, false, 10, 10), RunVerdict::Ok);
        assert_eq!(classify(&spec, Some(0), None, false, 2000, 10), RunVerdict::TimeLimit);
        assert_eq!(classify(&spec, Some(1), None, false, 10, 10), RunVerdict::RuntimeError);
        assert_eq!(classify(&spec, None, Some(11), false, 10, 950), RunVerdict::MemoryLimit);
        assert_eq!(classify(&spec, Some(0), None, false, 10, 2000), RunVerdict::MemoryLimit);
    }
}
