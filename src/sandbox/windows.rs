//! Sandbox Windows 10/11: Win32 Job Objects.
//!
//! Tien trinh duoc tao o trang thai tam dung, gan vao Job Object (gioi han RAM,
//! KILL_ON_JOB_CLOSE) roi moi cho chay tiep, nen khong co khoang ho de thoat khoi job.

use super::{classify, open_stdio, RunOutcome, RunSpec};
use std::ffi::c_void;
use std::io;
use std::mem::{size_of, zeroed};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::ptr::null;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicAccountingInformation,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
};
use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};

#[link(name = "ntdll")]
extern "system" {
    fn NtResumeProcess(process: HANDLE) -> i32;
}

struct Job(HANDLE);

impl Drop for Job {
    fn drop(&mut self) {
        // KILL_ON_JOB_CLOSE: dong handle se giet toan bo tien trinh con lai trong job.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn job_cpu_ms(job: HANDLE) -> u64 {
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
        let total_100ns = (info.TotalUserTime.max(0) as u64) + (info.TotalKernelTime.max(0) as u64);
        total_100ns / 10_000
    }
}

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
        (info.PeakProcessMemoryUsed as u64) / 1024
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
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if spec.memory_limit_kb > 0 {
            info.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_PROCESS_MEMORY;
            info.ProcessMemoryLimit = (spec.memory_limit_kb.saturating_mul(1024)) as usize;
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
        NtResumeProcess(process);
    }

    let start = Instant::now();
    let wall = Duration::from_millis(spec.wall_limit_ms.max(1));
    let mut timed_out = false;
    let status = loop {
        if let Some(st) = child.try_wait()? {
            break st;
        }
        let cpu = job_cpu_ms(job.0);
        if (spec.time_limit_ms > 0 && cpu > spec.time_limit_ms) || start.elapsed() >= wall {
            timed_out = true;
            unsafe {
                TerminateJobObject(job.0, 1);
            }
            break child.wait()?;
        }
        std::thread::sleep(Duration::from_millis(2));
    };

    let mut time_ms = job_cpu_ms(job.0);
    if timed_out {
        time_ms = time_ms.max(spec.time_limit_ms.saturating_add(1));
    }
    let memory_kb = job_peak_kb(job.0);
    let exit_code = status.code();
    // Dong job (drop) se don sach moi tien trinh con con sot lai.
    drop(job);
    let verdict = classify(spec, exit_code, None, timed_out, time_ms, memory_kb);
    Ok(RunOutcome { verdict, exit_code, signal: None, time_ms, memory_kb })
}
