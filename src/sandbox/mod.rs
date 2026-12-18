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
    /// Gioi han thoi gian CPU (ms), 0 = khong gioi han.
    pub time_limit_ms: u64,
    /// Gioi han thoi gian thuc (ms) de tranh treo.
    pub wall_limit_ms: u64,
    /// Gioi han bo nho (KB), 0 = khong gioi han.
    pub memory_limit_kb: u64,
    /// Gioi han kich thuoc tep dau ra (byte), 0 = dung gioi han mac dinh (512 MB).
    pub max_output_bytes: u64,
    /// Danh sach tep dau ra phu can giam sat OLE (vi du tep .OUT khi dung file IO).
    pub watch_output_paths: Vec<PathBuf>,
    /// Bien moi truong bo sung truyen cho tien trinh con.
    pub env: Vec<(String, String)>,
    /// Xoa cac bien moi truong `LCOJ_*` khoi tien trinh con de tang co lap.
    pub scrub_lcoj_env: bool,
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
    /// Thong tin chan doan them (ten tin hieu Unix, NTSTATUS Windows, nguyen nhan MLE/OLE).
    pub diagnostic: String,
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

/// Ap dung bien moi truong an toan cho tien trinh con.
pub(crate) fn apply_env(cmd: &mut std::process::Command, spec: &RunSpec) {
    if spec.scrub_lcoj_env {
        for (k, _) in std::env::vars() {
            if k.starts_with("LCOJ_") {
                cmd.env_remove(k);
            }
        }
    }
    for (k, v) in &spec.env {
        cmd.env(k, v);
    }
}

/// Kiem tra tep stdout hoac bat ky tep dau ra phu nao da vuot `max_output_bytes` chua.
pub(crate) fn any_output_exceeds(spec: &RunSpec) -> bool {
    if spec.max_output_bytes == 0 {
        return false;
    }
    let cap = spec.max_output_bytes;
    if std::fs::metadata(&spec.stdout_path)
        .map(|m| m.len() > cap)
        .unwrap_or(false)
    {
        return true;
    }
    spec.watch_output_paths
        .iter()
        .any(|p| std::fs::metadata(p).map(|m| m.len() > cap).unwrap_or(false))
}

/// Tham so dau vao cho bo phan loai ket qua dung chung hai he dieu hanh.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ClassifyInput {
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    pub timed_out: bool,
    pub oom_killed: bool,
    pub output_limit_exceeded: bool,
    /// Tong thoi gian CPU (micro-giay) de tranh sai so lam tron mili-giay.
    pub time_us: u64,
    pub memory_kb: u64,
}

/// Phan loai ket qua chay chinh xac theo thu tu uu tien:
/// OLE -> OOM -> TLE (so sanh theo micro-giay) -> MLE (dinh RSS/commit > gioi han) -> RTE -> OK.
/// Khong dung nguong uoc luong 80% de tranh danh nham RTE (segfault/assert) thanh MLE.
pub(crate) fn classify(spec: &RunSpec, inp: ClassifyInput) -> RunVerdict {
    if inp.output_limit_exceeded {
        return RunVerdict::OutputLimit;
    }
    if inp.oom_killed {
        return RunVerdict::MemoryLimit;
    }
    let tl_us = spec.time_limit_ms.saturating_mul(1000);
    if inp.timed_out || (tl_us > 0 && inp.time_us > tl_us) {
        return RunVerdict::TimeLimit;
    }
    if spec.memory_limit_kb > 0 && inp.memory_kb > spec.memory_limit_kb {
        return RunVerdict::MemoryLimit;
    }
    let failed = inp.signal.is_some() || inp.exit_code != Some(0);
    if failed {
        RunVerdict::RuntimeError
    } else {
        RunVerdict::Ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_spec() -> RunSpec {
        RunSpec {
            program: PathBuf::new(),
            args: vec![],
            cwd: PathBuf::new(),
            stdin_path: None,
            stdout_path: PathBuf::new(),
            stderr_path: PathBuf::new(),
            time_limit_ms: 1000,
            wall_limit_ms: 3000,
            memory_limit_kb: 1000,
            max_output_bytes: 0,
            watch_output_paths: vec![],
            env: vec![],
            scrub_lcoj_env: false,
        }
    }

    #[test]
    fn classify_basic_and_exact_boundaries() {
        let spec = test_spec();
        assert_eq!(
            classify(
                &spec,
                ClassifyInput {
                    exit_code: Some(0),
                    signal: None,
                    timed_out: false,
                    oom_killed: false,
                    output_limit_exceeded: false,
                    time_us: 10_000,
                    memory_kb: 10,
                }
            ),
            RunVerdict::Ok
        );
        // Dung bang moc gioi han (1000.000 ms, 1000 KB) -> van hop le (OK).
        assert_eq!(
            classify(
                &spec,
                ClassifyInput {
                    exit_code: Some(0),
                    signal: None,
                    timed_out: false,
                    oom_killed: false,
                    output_limit_exceeded: false,
                    time_us: 1_000_000,
                    memory_kb: 1000,
                }
            ),
            RunVerdict::Ok
        );
        // Vuot 1 micro-giay (1000.001 ms) -> TLE.
        assert_eq!(
            classify(
                &spec,
                ClassifyInput {
                    exit_code: Some(0),
                    signal: None,
                    timed_out: false,
                    oom_killed: false,
                    output_limit_exceeded: false,
                    time_us: 1_000_001,
                    memory_kb: 10,
                }
            ),
            RunVerdict::TimeLimit
        );
        // Segfault khi dung 95% bo nho (chua vuot gioi han) -> RTE, khong danh nham MLE.
        assert_eq!(
            classify(
                &spec,
                ClassifyInput {
                    exit_code: None,
                    signal: Some(11),
                    timed_out: false,
                    oom_killed: false,
                    output_limit_exceeded: false,
                    time_us: 10_000,
                    memory_kb: 950,
                }
            ),
            RunVerdict::RuntimeError
        );
        // Vuot bo nho (1001 KB > 1000 KB) -> MLE.
        assert_eq!(
            classify(
                &spec,
                ClassifyInput {
                    exit_code: Some(0),
                    signal: None,
                    timed_out: false,
                    oom_killed: false,
                    output_limit_exceeded: false,
                    time_us: 10_000,
                    memory_kb: 1001,
                }
            ),
            RunVerdict::MemoryLimit
        );
        // Bi giet do OOM du RSS ghi nhan thap -> MLE.
        assert_eq!(
            classify(
                &spec,
                ClassifyInput {
                    exit_code: None,
                    signal: Some(9),
                    timed_out: false,
                    oom_killed: true,
                    output_limit_exceeded: false,
                    time_us: 10_000,
                    memory_kb: 500,
                }
            ),
            RunVerdict::MemoryLimit
        );
        // Bi giet do SIGXFSZ / OLE -> OLE (khong danh nham RTE).
        assert_eq!(
            classify(
                &spec,
                ClassifyInput {
                    exit_code: None,
                    signal: Some(25),
                    timed_out: false,
                    oom_killed: false,
                    output_limit_exceeded: true,
                    time_us: 10_000,
                    memory_kb: 10,
                }
            ),
            RunVerdict::OutputLimit
        );
    }
}
