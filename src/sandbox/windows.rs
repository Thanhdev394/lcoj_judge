//! Sandbox Windows 10/11: Win32 Job Objects.
//!
//! Tien trinh duoc tao o trang thai tam dung, gan vao Job Object (gioi han RAM theo tien trinh
//! va ca nhom, DIE_ON_UNHANDLED_EXCEPTION tranh treo hop thoai WER, KILL_ON_JOB_CLOSE) roi moi
//! cho chay tiep, nen khong co khoang ho de thoat khoi job.

use super::{any_output_exceeds, apply_env, classify, open_stdio, ClassifyInput, RunOutcome, RunSpec, RunVerdict};
use std::ffi::c_void;
use std::io;
use std::mem::{size_of, zeroed};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::ptr::null;
use std::time::Instant;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicAccountingInformation,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_JOB_MEMORY,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
};
use windows_sys::Win32::System::Threading::{WaitForSingleObject, CREATE_NO_WINDOW, CREATE_SUSPENDED};

#[link(name = "ntdll")]
extern "system" {
    fn NtResumeProcess(process: HANDLE) -> i32;
}

const STATUS_ACCESS_VIOLATION: i32 = 0xC000_0005u32 as i32;
const STATUS_NO_MEMORY: i32 = 0xC000_0017u32 as i32;
const STATUS_INTEGER_DIVIDE_BY_ZERO: i32 = 0xC000_0094u32 as i32;
const STATUS_INTEGER_OVERFLOW: i32 = 0xC000_0095u32 as i32;
const STATUS_STACK_OVERFLOW: i32 = 0xC000_00FDu32 as i32;
const STATUS_COMMITMENT_LIMIT: i32 = 0xC000_012Du32 as i32;

struct Job(HANDLE);

impl Drop for Job {
    fn drop(&mut self) {
        // KILL_ON_JOB_CLOSE: dong handle se giet toan bo tien trinh con lai trong job.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Tong thoi gian CPU (user + kernel) cua ca Job theo micro-giay (chinh xac toi 100ns).
fn job_cpu_us(job: HANDLE) -> u64 {
    unsafe {
        let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = zeroed();
        let ok = QueryInformationJobObject(
            job,
            JobObjectBasicAccountingInformation,
            &mut info as *mut _ as *mut c_void,
            size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
            std::ptr::null_mut(),
        );
        if ok == 0 {
            return 0;
        }
        let total_100ns = (info.TotalUserTime.max(0) as u64).saturating_add(info.TotalKernelTime.max(0) as u64);
        total_100ns / 10
    }
}

/// Dinh bo nho da cap phat cua ca Job (max cua PeakProcessMemoryUsed va PeakJobMemoryUsed), don vi KB.
fn job_peak_kb(job: HANDLE) -> u64 {
    unsafe {
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
        let ok = QueryInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &mut info as *mut _ as *mut c_void,
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            std::ptr::null_mut(),
        );
        if ok == 0 {
            return 0;
        }
        let peak = (info.PeakProcessMemoryUsed as u64).max(info.PeakJobMemoryUsed as u64);
        peak / 1024
    }
}

fn ntstatus_diagnostic(code: Option<i32>) -> String {
    match code {
        Some(STATUS_ACCESS_VIOLATION) => "STATUS_ACCESS_VIOLATION (0xC0000005)".to_string(),
        Some(STATUS_STACK_OVERFLOW) => "STATUS_STACK_OVERFLOW (0xC00000FD)".to_string(),
        Some(STATUS_INTEGER_DIVIDE_BY_ZERO) => "STATUS_INTEGER_DIVIDE_BY_ZERO (0xC0000094)".to_string(),
        Some(STATUS_INTEGER_OVERFLOW) => "STATUS_INTEGER_OVERFLOW (0xC0000095)".to_string(),
        Some(STATUS_NO_MEMORY) => "STATUS_NO_MEMORY (0xC0000017)".to_string(),
        Some(STATUS_COMMITMENT_LIMIT) => "STATUS_COMMITMENT_LIMIT (0xC000012D)".to_string(),
        _ => String::new(),
    }
}

pub fn run(spec: &RunSpec) -> io::Result<RunOutcome> {
    let (stdin, stdout, stderr) = open_stdio(spec)?;
    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args)
        .current_dir(&spec.cwd)
        .stdin(stdin)
        .stdout(stdout)
        .stderr(stderr)
        .creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW);
    apply_env(&mut cmd, spec);

    let mut child = cmd.spawn()?;
    let process = child.as_raw_handle() as HANDLE;

    let job_handle = unsafe { CreateJobObjectW(null(), null()) };
    if job_handle.is_null() {
        let _ = child.kill();
        return Err(io::Error::last_os_error());
    }
    let job = Job(job_handle);

    unsafe {
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
        info.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        if spec.memory_limit_kb > 0 {
            let limit_bytes = (spec.memory_limit_kb.saturating_mul(1024)) as usize;
            info.BasicLimitInformation.LimitFlags |=
                JOB_OBJECT_LIMIT_PROCESS_MEMORY | JOB_OBJECT_LIMIT_JOB_MEMORY;
            info.ProcessMemoryLimit = limit_bytes;
            info.JobMemoryLimit = limit_bytes;
        }
        let ok = SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const c_void,
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok == 0 {
            let err = io::Error::last_os_error();
            let _ = child.kill();
            return Err(err);
        }
        if AssignProcessToJobObject(job.0, process) == 0 {
            let err = io::Error::last_os_error();
            let _ = child.kill();
            return Err(err);
        }
        let st = NtResumeProcess(process);
        if st < 0 {
            let _ = TerminateJobObject(job.0, 1);
            return Err(io::Error::new(
                io::ErrorKind::Other,
                format!("NtResumeProcess failed: 0x{:08X}", st as u32),
            ));
        }
    }

    let start = Instant::now();
    let wall = std::time::Duration::from_millis(spec.wall_limit_ms.max(1));
    let tl_us = spec.time_limit_ms.saturating_mul(1000);
    let mut timed_out = false;
    let mut oom_killed = false;
    let mut output_limit_exceeded = false;

    let status = loop {
        // WaitForSingleObject thuc day tuc thi ngay khi tien trinh thoat (khong cho 15.6ms sleep).
        unsafe {
            WaitForSingleObject(process, 5);
        }
        if let Some(st) = child.try_wait()? {
            break st;
        }
        if any_output_exceeds(spec) {
            output_limit_exceeded = true;
            unsafe {
                TerminateJobObject(job.0, 1);
            }
            break child.wait()?;
        }
        if spec.memory_limit_kb > 0 && job_peak_kb(job.0) > spec.memory_limit_kb {
            oom_killed = true;
            unsafe {
                TerminateJobObject(job.0, 1);
            }
            break child.wait()?;
        }
        let cpu_us = job_cpu_us(job.0);
        if (tl_us > 0 && cpu_us > tl_us) || start.elapsed() >= wall {
            timed_out = true;
            unsafe {
                TerminateJobObject(job.0, 1);
            }
            break child.wait()?;
        }
    };

    let time_us = job_cpu_us(job.0);
    let memory_kb = job_peak_kb(job.0);
    let exit_code = status.code();
    // Dong job (drop) se don sach moi tien trinh con con sot lai.
    drop(job);

    if any_output_exceeds(spec) {
        output_limit_exceeded = true;
    }
    if matches!(exit_code, Some(STATUS_NO_MEMORY) | Some(STATUS_COMMITMENT_LIMIT)) {
        oom_killed = true;
    }

    let verdict = classify(
        spec,
        ClassifyInput {
            exit_code,
            signal: None,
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
    } else {
        ntstatus_diagnostic(exit_code)
    };
    Ok(RunOutcome {
        verdict,
        exit_code,
        signal: None,
        time_ms,
        memory_kb,
        diagnostic,
    })
}
