//! Sandbox Linux (GitHub Actions ubuntu-24.04): setrlimit + process group + wait4.

use super::{classify, open_stdio, RunOutcome, RunSpec};
use std::io;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::time::{Duration, Instant};

const FSIZE_LIMIT_BYTES: u64 = 512 * 1024 * 1024;

fn tv_to_ms(sec: i64, usec: i64) -> u64 {
    (sec.max(0) as u64) * 1000 + (usec.max(0) as u64) / 1000
}

pub fn run(spec: &RunSpec) -> io::Result<RunOutcome> {
    let (stdin, stdout, stderr) = open_stdio(spec)?;
    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args)
        .current_dir(&spec.cwd)
        .stdin(stdin)
        .stdout(stdout)
        .stderr(stderr);

    let mem_bytes = spec.memory_limit_kb.saturating_mul(1024);
    let cpu_secs = spec.time_limit_ms.div_ceil(1000) + 1;

    // SAFETY: chi goi cac ham async-signal-safe (setpgid, setrlimit) giua fork va exec.
    unsafe {
        cmd.pre_exec(move || {
            if libc::setpgid(0, 0) != 0 {
                return Err(io::Error::last_os_error());
            }
            let cpu = libc::rlimit {
                rlim_cur: cpu_secs as libc::rlim_t,
                rlim_max: (cpu_secs + 1) as libc::rlim_t,
            };
            if libc::setrlimit(libc::RLIMIT_CPU, &cpu) != 0 {
                return Err(io::Error::last_os_error());
            }
            if mem_bytes > 0 {
                let mem = libc::rlimit { rlim_cur: mem_bytes as libc::rlim_t, rlim_max: mem_bytes as libc::rlim_t };
                if libc::setrlimit(libc::RLIMIT_AS, &mem) != 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            let fsz = libc::rlimit {
                rlim_cur: FSIZE_LIMIT_BYTES as libc::rlim_t,
                rlim_max: FSIZE_LIMIT_BYTES as libc::rlim_t,
            };
            if libc::setrlimit(libc::RLIMIT_FSIZE, &fsz) != 0 {
                return Err(io::Error::last_os_error());
            }
            let core = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
            let _ = libc::setrlimit(libc::RLIMIT_CORE, &core);
            Ok(())
        });
    }

    let child = cmd.spawn()?;
    let pid = child.id() as libc::pid_t;
    let start = Instant::now();
    let wall = Duration::from_millis(spec.wall_limit_ms.max(1));

    let mut status: libc::c_int = 0;
    // SAFETY: rusage la struct POD, zero-init hop le.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    let mut timed_out = false;

    loop {
        let r = unsafe { libc::wait4(pid, &mut status, libc::WNOHANG, &mut usage) };
        if r == pid {
            break;
        }
        if r < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        if start.elapsed() >= wall {
            timed_out = true;
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
            loop {
                let r2 = unsafe { libc::wait4(pid, &mut status, 0, &mut usage) };
                if r2 == pid {
                    break;
                }
                if r2 < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                    break;
                }
            }
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }

    // Don sach moi tien trinh con con sot lai trong nhom.
    unsafe {
        libc::kill(-pid, libc::SIGKILL);
    }
    drop(child);

    let exited = libc::WIFEXITED(status);
    let exit_code = if exited { Some(libc::WEXITSTATUS(status)) } else { None };
    let signal = if libc::WIFSIGNALED(status) { Some(libc::WTERMSIG(status)) } else { None };
    let mut time_ms = tv_to_ms(usage.ru_utime.tv_sec as i64, usage.ru_utime.tv_usec as i64)
        + tv_to_ms(usage.ru_stime.tv_sec as i64, usage.ru_stime.tv_usec as i64);
    if timed_out {
        time_ms = time_ms.max(spec.time_limit_ms.saturating_add(1));
    }
    if signal == Some(libc::SIGXCPU) {
        timed_out = true;
    }
    let memory_kb = usage.ru_maxrss.max(0) as u64;
    let verdict = classify(spec, exit_code, signal, timed_out, time_ms, memory_kb);
    Ok(RunOutcome { verdict, exit_code, signal, time_ms, memory_kb })
}
