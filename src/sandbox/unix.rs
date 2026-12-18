//! Sandbox Unix/Linux (CI ubuntu-24.04):
//! - setrlimit (RLIMIT_CPU, RLIMIT_STACK, RLIMIT_AS voi headroom, RLIMIT_FSIZE theo max_output_bytes, RLIMIT_CORE=0)
//! - process group + wait4 (do CPU micro-giay, peak RSS)
//! - giam sat /proc/<pid> truc tiep tren Linux de cat som TLE/MLE/OLE chinh xac.

use super::{any_output_exceeds, apply_env, classify, open_stdio, ClassifyInput, RunOutcome, RunSpec, RunVerdict};
use std::io;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::time::{Duration, Instant};

const DEFAULT_FSIZE_LIMIT_BYTES: u64 = 512 * 1024 * 1024;
const MIN_STACK_BYTES: u64 = 64 * 1024 * 1024;
const MAX_STACK_BYTES: u64 = 512 * 1024 * 1024;
/// Khoang du khong gian dia chi ao (RLIMIT_AS) cho thu vien dung chung (glibc/Python)
/// trong khi bo nho vat ly (VmHWM/VmRSS/ru_maxrss) duoc kiem soat chat theo `memory_limit_kb`.
const VIRTUAL_AS_HEADROOM_BYTES: u64 = 128 * 1024 * 1024;
/// Nguong du khi cat som TLE bang /proc/<pid>/stat (do phan giai tick 10ms);
/// ket luan cuoi cung van so sanh chinh xac theo rusage (micro-giay) tu wait4.
const LIVE_CPU_GRACE_MS: u64 = 50;

fn tv_to_us(tv: libc::timeval) -> u64 {
    let sec = tv.tv_sec.max(0) as u64;
    let usec = tv.tv_usec.max(0) as u64;
    sec.saturating_mul(1_000_000).saturating_add(usec)
}

fn ru_maxrss_kb(raw: libc::c_long) -> u64 {
    let v = raw.max(0) as u64;
    #[cfg(target_os = "macos")]
    {
        v / 1024
    }
    #[cfg(not(target_os = "macos"))]
    {
        v
    }
}

fn signal_name(sig: i32) -> &'static str {
    match sig {
        libc::SIGSEGV => "SIGSEGV (segmentation fault / stack overflow)",
        libc::SIGFPE => "SIGFPE (division by zero / arithmetic error)",
        libc::SIGABRT => "SIGABRT (aborted / assertion failed)",
        libc::SIGBUS => "SIGBUS (bus error)",
        libc::SIGILL => "SIGILL (illegal instruction)",
        libc::SIGKILL => "SIGKILL (killed)",
        libc::SIGXFSZ => "SIGXFSZ (output limit exceeded)",
        libc::SIGXCPU => "SIGXCPU (CPU time limit exceeded)",
        libc::SIGPIPE => "SIGPIPE (broken pipe)",
        _ => "signal",
    }
}

/// Doc tong thoi gian CPU (ms) cua tien trinh (gom tat ca thread va tien trinh con da doi)
/// tu `/proc/<pid>/stat`.
#[cfg(target_os = "linux")]
fn proc_cpu_ms(pid: libc::pid_t) -> Option<u64> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rparen = text.rfind(')')?;
    let mut fields = text[rparen + 1..].split_whitespace();
    // Sau ')': field 0 = state (3), field 11 = utime (14), 12 = stime (15), 13 = cutime (16), 14 = cstime (17).
    let utime: u64 = fields.nth(11)?.parse().ok()?;
    let stime: u64 = fields.next()?.parse().ok()?;
    let cutime: u64 = fields.next()?.parse().ok()?;
    let cstime: u64 = fields.next()?.parse().ok()?;
    let ticks = utime.saturating_add(stime).saturating_add(cutime).saturating_add(cstime);
    let clk_tck = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if clk_tck <= 0 {
        return None;
    }
    Some(ticks.saturating_mul(1000) / (clk_tck as u64))
}

#[cfg(not(target_os = "linux"))]
fn proc_cpu_ms(_pid: libc::pid_t) -> Option<u64> {
    None
}

/// Doc dinh bo nho vat ly (VmHWM / VmRSS, don vi KB) tu `/proc/<pid>/status`.
#[cfg(target_os = "linux")]
fn proc_peak_rss_kb(pid: libc::pid_t) -> Option<u64> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let mut best: Option<u64> = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("VmHWM:").or_else(|| line.strip_prefix("VmRSS:")) {
            if let Some(val) = rest.split_whitespace().next().and_then(|s| s.parse::<u64>().ok()) {
                best = Some(best.map_or(val, |b| b.max(val)));
            }
        }
    }
    best
}

#[cfg(not(target_os = "linux"))]
fn proc_peak_rss_kb(_pid: libc::pid_t) -> Option<u64> {
    None
}

fn kill_and_reap(pid: libc::pid_t, status: &mut libc::c_int, usage: &mut libc::rusage) {
    unsafe {
        libc::kill(-pid, libc::SIGKILL);
    }
    loop {
        let r2 = unsafe { libc::wait4(pid, status, 0, usage) };
        if r2 == pid {
            break;
        }
        if r2 < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            break;
        }
    }
}

pub fn run(spec: &RunSpec) -> io::Result<RunOutcome> {
    let (stdin, stdout, stderr) = open_stdio(spec)?;
    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args)
        .current_dir(&spec.cwd)
        .stdin(stdin)
        .stdout(stdout)
        .stderr(stderr);
    apply_env(&mut cmd, spec);

    let mem_bytes = spec.memory_limit_kb.saturating_mul(1024);
    let as_limit_bytes = if mem_bytes > 0 {
        mem_bytes
            .saturating_mul(2)
            .max(mem_bytes.saturating_add(VIRTUAL_AS_HEADROOM_BYTES))
    } else {
        0
    };
    let desired_stack_bytes = if mem_bytes > 0 {
        mem_bytes.clamp(MIN_STACK_BYTES, MAX_STACK_BYTES)
    } else {
        MAX_STACK_BYTES
    };
    let cpu_secs = if spec.time_limit_ms > 0 {
        spec.time_limit_ms.div_ceil(1000).saturating_add(2)
    } else {
        0
    };
    // Cho phep ghi vuot max_output_bytes 4 KB de phan biet chinh xac dung bang moc vs vuot moc,
    // dong thoi chan ghi hang tram MB xuong o cung khi gap vong lap in vo tan.
    let fsize_bytes = if spec.max_output_bytes > 0 {
        spec.max_output_bytes.saturating_add(4096)
    } else {
        DEFAULT_FSIZE_LIMIT_BYTES
    };

    // SAFETY: chi goi cac ham async-signal-safe (setpgid, getrlimit, setrlimit) giua fork va exec.
    unsafe {
        cmd.pre_exec(move || {
            if libc::setpgid(0, 0) != 0 {
                return Err(io::Error::last_os_error());
            }
            // Tang gioi han stack mem (mac dinh Linux chi 8 MB -> de RTE gia khi de quy sau).
            let mut cur_stk = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
            if libc::getrlimit(libc::RLIMIT_STACK, &mut cur_stk) == 0 {
                let target = if cur_stk.rlim_max == libc::RLIM_INFINITY {
                    desired_stack_bytes as libc::rlim_t
                } else {
                    (desired_stack_bytes as libc::rlim_t).min(cur_stk.rlim_max)
                };
                if target > cur_stk.rlim_cur {
                    let new_stk = libc::rlimit {
                        rlim_cur: target,
                        rlim_max: cur_stk.rlim_max,
                    };
                    let _ = libc::setrlimit(libc::RLIMIT_STACK, &new_stk);
                }
            }
            if cpu_secs > 0 {
                let cpu = libc::rlimit {
                    rlim_cur: cpu_secs as libc::rlim_t,
                    rlim_max: (cpu_secs + 1) as libc::rlim_t,
                };
                if libc::setrlimit(libc::RLIMIT_CPU, &cpu) != 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            if as_limit_bytes > 0 {
                let mem = libc::rlimit {
                    rlim_cur: as_limit_bytes as libc::rlim_t,
                    rlim_max: as_limit_bytes as libc::rlim_t,
                };
                if libc::setrlimit(libc::RLIMIT_AS, &mem) != 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            let fsz = libc::rlimit {
                rlim_cur: fsize_bytes as libc::rlim_t,
                rlim_max: fsize_bytes as libc::rlim_t,
            };
            if libc::setrlimit(libc::RLIMIT_FSIZE, &fsz) != 0 {
                return Err(io::Error::last_os_error());
            }
            let core = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
            let _ = libc::setrlimit(libc::RLIMIT_CORE, &core);
            Ok(())
        });
    }

    let child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) if spec.memory_limit_kb > 0 && e.raw_os_error() == Some(libc::ENOMEM) => {
            // Mang tinh BSS lon hon gioi han bo nho -> execve tra ENOMEM -> MLE chinh xac.
            return Ok(RunOutcome {
                verdict: RunVerdict::MemoryLimit,
                exit_code: None,
                signal: None,
                time_ms: 0,
                memory_kb: spec.memory_limit_kb.saturating_add(1),
                diagnostic: "static memory exceeds memory limit (ENOMEM at exec)".to_string(),
            });
        }
        Err(e) => return Err(e),
    };
    let pid = child.id() as libc::pid_t;
    let start = Instant::now();
    let wall = Duration::from_millis(spec.wall_limit_ms.max(1));

    let mut status: libc::c_int = 0;
    // SAFETY: rusage la struct POD, zero-init hop le.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    let mut timed_out = false;
    let mut oom_killed = false;
    let mut output_limit_exceeded = false;
    let mut observed_peak_rss_kb: u64 = 0;
    let mut iter: u32 = 0;
    let mut last_probe = Instant::now();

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

        // Giam sat OLE / MLE / CPU / Wall dinh ky (~5ms/lan) de cat som chinh xac.
        if last_probe.elapsed() >= Duration::from_millis(5) {
            last_probe = Instant::now();
            if any_output_exceeds(spec) {
                output_limit_exceeded = true;
                kill_and_reap(pid, &mut status, &mut usage);
                break;
            }
            if spec.memory_limit_kb > 0 {
                if let Some(rss) = proc_peak_rss_kb(pid) {
                    observed_peak_rss_kb = observed_peak_rss_kb.max(rss);
                    if rss > spec.memory_limit_kb {
                        oom_killed = true;
                        kill_and_reap(pid, &mut status, &mut usage);
                        break;
                    }
                }
            }
            if spec.time_limit_ms > 0 {
                if let Some(cpu_ms) = proc_cpu_ms(pid) {
                    if cpu_ms > spec.time_limit_ms.saturating_add(LIVE_CPU_GRACE_MS) {
                        timed_out = true;
                        kill_and_reap(pid, &mut status, &mut usage);
                        break;
                    }
                }
            }
        }

        if start.elapsed() >= wall {
            timed_out = true;
            kill_and_reap(pid, &mut status, &mut usage);
            break;
        }

        // Chu ky ngu thich nghi: nhanh cho test ngan, nhe CPU cho test dai.
        let sleep_dur = if iter < 25 {
            Duration::from_micros(200)
        } else if iter < 75 {
            Duration::from_millis(1)
        } else {
            Duration::from_millis(5)
        };
        iter = iter.saturating_add(1);
        std::thread::sleep(sleep_dur);
    }

    // Don sach moi tien trinh con con sot lai trong nhom.
    unsafe {
        libc::kill(-pid, libc::SIGKILL);
    }
    drop(child);

    let exited = libc::WIFEXITED(status);
    let exit_code = if exited { Some(libc::WEXITSTATUS(status)) } else { None };
    let signal = if libc::WIFSIGNALED(status) { Some(libc::WTERMSIG(status)) } else { None };
    let time_us = tv_to_us(usage.ru_utime).saturating_add(tv_to_us(usage.ru_stime));
    if signal == Some(libc::SIGXFSZ) || any_output_exceeds(spec) {
        output_limit_exceeded = true;
    }
    if signal == Some(libc::SIGXCPU) {
        timed_out = true;
    }
    let memory_kb = ru_maxrss_kb(usage.ru_maxrss).max(observed_peak_rss_kb);
    let verdict = classify(
        spec,
        ClassifyInput {
            exit_code,
            signal,
            timed_out,
            oom_killed,
            output_limit_exceeded,
            time_us,
            memory_kb,
        },
    );
    let mut time_ms = time_us / 1000;
    if verdict == RunVerdict::TimeLimit && spec.time_limit_ms > 0 {
        time_ms = time_ms.max(spec.time_limit_ms.saturating_add(1));
    }
    let diagnostic = if output_limit_exceeded {
        format!("output exceeded {} bytes", spec.max_output_bytes)
    } else if oom_killed {
        format!("peak memory {} KB exceeded {} KB", memory_kb, spec.memory_limit_kb)
    } else if let Some(sig) = signal {
        signal_name(sig).to_string()
    } else {
        String::new()
    };
    Ok(RunOutcome {
        verdict,
        exit_code,
        signal,
        time_ms,
        memory_kb,
        diagnostic,
    })
}
