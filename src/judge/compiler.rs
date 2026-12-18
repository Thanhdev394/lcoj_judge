//! Bien dich ma nguon (C++17 / Python 3), gom chong cua so (stack), co `-DONLINE_JUDGE`,
//! gioi han bo nho bien dich, va bien dich/cache checker testlib.

use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::config::Config;
use crate::sandbox::{self, RunSpec, RunVerdict};

/// Gioi han bo nho an toan khi bien dich (1.5 GB) de tranh bom template lam treo may cham.
const COMPILE_MEMORY_LIMIT_KB: u64 = 1_572_864;
/// So luong binary checker cache toi da giu lai trong thu muc tam.
const MAX_CACHED_CHECKERS: usize = 64;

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
    /// Bien moi truong rieng cho runtime cua ngon ngu (vi du PYTHONUTF8=1 cho Python).
    pub env: Vec<(String, String)>,
}

/// Tuy chon bien dich ma nguon thi sinh.
#[derive(Debug, Clone, Copy)]
pub struct CompileOpts {
    /// Dinh nghia macro `-DONLINE_JUDGE` cho C++ (bat o che do stdio de tat block
    /// `#ifndef ONLINE_JUDGE` debug/freopen cuc bo; tat o che do file IO de giu freopen).
    pub define_online_judge: bool,
}

impl Default for CompileOpts {
    fn default() -> Self {
        Self { define_online_judge: true }
    }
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

/// Bien moi truong UTF-8 chuan cho Python (tranh loi cp1252/cp1258 tren Windows khi test co UTF-8).
pub fn python_utf8_env() -> Vec<(String, String)> {
    vec![
        ("PYTHONUTF8".into(), "1".into()),
        ("PYTHONIOENCODING".into(), "utf-8".into()),
    ]
}

/// Cac cua so link them cho C++: -static va kich thuoc ngan xep (chong RTE doi nguon sau).
/// `windows` truyen vao rieng de test duoc logic cua Windows tren Linux CI.
pub fn cpp_link_args(windows: bool) -> Vec<String> {
    let mut v = Vec::new();
    if windows {
        v.push("-static".into());
        // 512 MB - chong RTE voi de quy sau N >= 2e5.
        v.push("-Wl,--stack,536870912".into());
    }
    v
}

/// Bien dich ma nguon trong `dir` voi tuy chon mac dinh (`-DONLINE_JUDGE` bat).
/// Loi tra ve la noi dung compile log.
pub async fn compile(cfg: &Config, lang: Lang, source: &str, dir: &Path) -> Result<Program, String> {
    compile_with_opts(cfg, lang, source, dir, CompileOpts::default()).await
}

/// Bien dich ma nguon trong `dir` voi tuy chon chi dinh.
pub async fn compile_with_opts(
    cfg: &Config,
    lang: Lang,
    source: &str,
    dir: &Path,
    opts: CompileOpts,
) -> Result<Program, String> {
    let timeout = cfg.judge.compile_timeout_ms;
    let (program, args, compile_env, result_prog): (PathBuf, Vec<String>, Vec<(String, String)>, Program) =
        match lang {
            Lang::Cpp => {
                let src = dir.join("main.cpp");
                std::fs::write(&src, source).map_err(|e| format!("cannot write source: {e}"))?;
                let exe = dir.join(if cfg!(windows) { "main.exe" } else { "main" });
                let mut args: Vec<String> = vec![
                    "-O2".into(),
                    "-std=c++17".into(),
                    "-fdiagnostics-color=never".into(),
                    "-fmax-errors=20".into(),
                ];
                if opts.define_online_judge {
                    args.push("-DONLINE_JUDGE".into());
                }
                args.extend(cpp_link_args(cfg!(windows)));
                args.push("-o".into());
                args.push(exe.to_string_lossy().into_owned());
                args.push("main.cpp".into());
                (
                    PathBuf::from(&cfg.tools.gpp),
                    args,
                    vec![],
                    Program { program: exe, args: vec![], env: vec![] },
                )
            }
            Lang::Python => {
                let src = dir.join("main.py");
                std::fs::write(&src, source).map_err(|e| format!("cannot write source: {e}"))?;
                let env = python_utf8_env();
                (
                    PathBuf::from(&cfg.tools.python),
                    vec!["-m".into(), "py_compile".into(), "main.py".into()],
                    env.clone(),
                    Program {
                        program: PathBuf::from(&cfg.tools.python),
                        args: vec![src.to_string_lossy().into_owned()],
                        env,
                    },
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
        memory_limit_kb: COMPILE_MEMORY_LIMIT_KB,
        max_output_bytes: 0,
        watch_output_paths: vec![],
        env: compile_env,
        scrub_lcoj_env: true,
    };
    let outcome = sandbox::run(spec).await.map_err(|e| format!("cannot start compiler: {e}"))?;
    let log = String::from_utf8_lossy(&read_capped(&err_path, 64 * 1024)).into_owned();
    if outcome.verdict != RunVerdict::Ok {
        let mut msg = truncate_text(&log, 8000);
        if outcome.verdict == RunVerdict::TimeLimit {
            msg.push_str("\ncompile time limit exceeded");
        } else if outcome.verdict == RunVerdict::MemoryLimit {
            msg.push_str("\ncompile memory limit exceeded");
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
        "-fdiagnostics-color=never".into(),
        "-fmax-errors=20".into(),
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
        memory_limit_kb: COMPILE_MEMORY_LIMIT_KB,
        max_output_bytes: 0,
        watch_output_paths: vec![],
        env: vec![],
        scrub_lcoj_env: true,
    };
    let outcome = sandbox::run(spec).await.map_err(|e| format!("cannot start compiler: {e}"))?;
    let log = String::from_utf8_lossy(&read_capped(&err_path, 64 * 1024)).into_owned();
    if outcome.verdict != RunVerdict::Ok {
        let mut msg = truncate_text(&log, 8000);
        if outcome.verdict == RunVerdict::TimeLimit {
            msg.push_str("\nchecker compile time limit exceeded");
        } else if outcome.verdict == RunVerdict::MemoryLimit {
            msg.push_str("\nchecker compile memory limit exceeded");
        }
        if msg.trim().is_empty() {
            msg = format!("checker compiler exited with code {:?}", outcome.exit_code);
        }
        return Err(msg);
    }
    Ok(Program { program: exe, args: vec![], env: vec![] })
}

fn checker_cache_key(cfg: &Config, source: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"lcoj-checker-v2\0");
    hasher.update(cfg.tools.gpp.as_bytes());
    hasher.update(b"\0");
    hasher.update(TESTLIB_H.as_bytes());
    hasher.update(b"\0");
    hasher.update(source.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(32);
    for b in &digest[..16] {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn prune_checker_cache(cache_dir: &Path, keep: usize) {
    let Ok(rd) = std::fs::read_dir(cache_dir) else { return };
    let mut entries: Vec<(std::time::SystemTime, PathBuf)> = rd
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let p = e.path();
            if !p.is_file() {
                return None;
            }
            let name = p.file_name()?.to_str()?;
            if !name.starts_with("chk_") {
                return None;
            }
            let mtime = e.metadata().ok()?.modified().ok()?;
            Some((mtime, p))
        })
        .collect();
    if entries.len() <= keep {
        return;
    }
    entries.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, old) in entries.into_iter().skip(keep) {
        let _ = std::fs::remove_file(old);
    }
}

/// Bien dich Custom Checker C++ co bo dem (cache theo SHA-256 cua ma nguon + testlib.h + g++).
/// Tranh bien dich lai checker cho moi bai nop trong ky thi, van an toan khi nhieu worker chay song song.
pub async fn compile_checker_cached(cfg: &Config, source: &str, fallback_dir: &Path) -> Result<Program, String> {
    let cache_dir = cfg.work_root().join("lcoj-checker-cache");
    if std::fs::create_dir_all(&cache_dir).is_err() {
        return compile_checker(cfg, source, fallback_dir).await;
    }
    let key = checker_cache_key(cfg, source);
    let ext = if cfg!(windows) { ".exe" } else { "" };
    let target = cache_dir.join(format!("chk_{key}{ext}"));
    if target.metadata().map(|m| m.is_file() && m.len() > 0).unwrap_or(false) {
        return Ok(Program { program: target, args: vec![], env: vec![] });
    }
    let build_dir = match tempfile::Builder::new().prefix("build-").tempdir_in(&cache_dir) {
        Ok(d) => d,
        Err(_) => return compile_checker(cfg, source, fallback_dir).await,
    };
    let built = compile_checker(cfg, source, build_dir.path()).await?;
    // Di chuyen nguyen tu vao cache; neu worker khac vua ghi cung key thi tai su dung tep dich.
    if std::fs::rename(&built.program, &target).is_err() {
        if !target.metadata().map(|m| m.is_file() && m.len() > 0).unwrap_or(false) {
            if std::fs::copy(&built.program, &target).is_err() {
                // Neu khong ghi duoc vao cache, sao chep sang fallback_dir cua bai nop hien tai.
                let local = fallback_dir.join(if cfg!(windows) { "checker.exe" } else { "checker" });
                std::fs::copy(&built.program, &local)
                    .map_err(|e| format!("cannot copy checker binary: {e}"))?;
                return Ok(Program { program: local, args: vec![], env: vec![] });
            }
        }
    }
    prune_checker_cache(&cache_dir, MAX_CACHED_CHECKERS);
    Ok(Program { program: target, args: vec![], env: vec![] })
}
