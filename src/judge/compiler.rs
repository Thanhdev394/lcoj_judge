//! Bien dich ma nguon (C++17 / Python 3), gom chong cua so (stack) va bien dich checker testlib.

use std::io::Read;
use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::sandbox::{self, RunSpec, RunVerdict};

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

pub(crate) fn read_capped(path: &Path, cap: u64) -> Vec<u8> {
    let mut buf = Vec::new();
    if let Ok(f) = std::fs::File::open(path) {
        let _ = f.take(cap).read_to_end(&mut buf);
    }
    buf
}

pub(crate) fn truncate_text(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let cut: String = s.chars().take(max_chars).collect();
        format!("{cut}\n...(truncated)")
    }
}

/// Cac cua so link them cho C++: -static va kich thuoc ngan xep (chong RTE doi nguon sau).
/// `windows` truyen vao rieng de test duoc logic cua Windows tren Linux CI.
pub fn cpp_link_args(windows: bool) -> Vec<String> {
    let mut v = Vec::new();
    if windows {
        v.push("-static".into());
        //512 MB - chong RTE voi de quy sau N >= 2e5.
        v.push("-Wl,--stack,536870912".into());
    }
    v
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
            args.extend(cpp_link_args(cfg!(windows)));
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

/// Tieu de mini testlib.h nhung vao binary (khong can mang khi thi).
pub const TESTLIB_H: &str = include_str!("../../assets/testlib.h");

/// Ghi testlib.h ra `dir` de checker `#include "testlib.h"` khi bien dich.
pub fn write_testlib_h(dir: &Path) -> std::io::Result<PathBuf> {
    let p = dir.join("testlib.h");
    std::fs::write(&p, TESTLIB_H)?;
    Ok(p)
}

/// Bien dich Custom Checker C++ mot lan luot, ghi thanh `checker.exe` trong `dir`.
/// Loi tra ve noi dung compile log (tuong tu [`compile`]).
pub async fn compile_checker(cfg: &Config, source: &str, dir: &Path) -> Result<Program, String> {
    let timeout = cfg.judge.compile_timeout_ms;
    let src = dir.join("checker.cpp");
    std::fs::write(&src, source).map_err(|e| format!("cannot write checker source: {e}"))?;
    write_testlib_h(dir).map_err(|e| format!("cannot write testlib.h: {e}"))?;
    let exe = dir.join(if cfg!(windows) { "checker.exe" } else { "checker" });
    let mut args: Vec<String> = vec![
        "-O2".into(),
        "-std=c++17".into(),
        "-I".into(),
        ".".into(),
        "-o".into(),
        exe.to_string_lossy().into_owned(),
        "checker.cpp".into(),
    ];
    args.extend(cpp_link_args(cfg!(windows)));
    let err_path = dir.join("checker_compile_err.txt");
    let spec = RunSpec {
        program: PathBuf::from(&cfg.tools.gpp),
        args,
        cwd: dir.to_path_buf(),
        stdin_path: None,
        stdout_path: dir.join("checker_compile_out.txt"),
        stderr_path: err_path.clone(),
        time_limit_ms: timeout,
        wall_limit_ms: timeout + 2000,
        memory_limit_kb: 0,
    };
    let outcome = sandbox::run(spec).await.map_err(|e| format!("cannot start compiler: {e}"))?;
    let log = String::from_utf8_lossy(&read_capped(&err_path, 64 * 1024)).into_owned();
    if outcome.verdict != RunVerdict::Ok {
        let mut msg = truncate_text(&log, 8000);
        if msg.trim().is_empty() {
            msg = format!("checker compiler exited with code {:?}", outcome.exit_code);
        }
        return Err(msg);
    }
    Ok(Program { program: exe, args: vec![] })
}


