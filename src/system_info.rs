//! Thong tin he thong cho tab "May cham (Judge)" cua Admin.

use std::path::Path;

/// So nhan CPU.
pub fn cpu_cores() -> u32 {
    std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(0)
}

/// RAM con trong (MB).
#[cfg(unix)]
pub fn ram_free_mb() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/meminfo").ok()?;
    for line in s.lines() {
        if let Some(rest) = line.strip_prefix("MemAvailable:") {
            let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kb / 1024);
        }
    }
    None
}

/// RAM con trong (MB) tren Windows (GlobalMemoryStatusEx).
#[cfg(windows)]
pub fn ram_free_mb() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    unsafe {
        let mut ms: MEMORYSTATUSEX = std::mem::zeroed();
        ms.dwLength = std::mem::size_of_val(&ms) as u32;
        if GlobalMemoryStatusEx(&mut ms) != 0 {
            return Some(ms.ullAvailPhys / (1024 * 1024));
        }
    }
    None
}

/// Dung luong con trong cua o dia chua `path` (MB).
#[cfg(unix)]
pub fn disk_free_mb(path: &Path) -> Option<u64> {
    let c = std::ffi::CString::new(path.to_str()?).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    let frsize = st.f_frsize as u64;
    Some(st.f_bavail as u64 * frsize / (1024 * 1024))
}

/// Dung luong con trong cua o dia chua `path` (MB) tren Windows.
#[cfg(windows)]
pub fn disk_free_mb(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut avail: u64 = 0;
    let mut total: u64 = 0;
    let mut total_free: u64 = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut total_free)
    };
    if ok == 0 {
        return None;
    }
    Some(avail / (1024 * 1024))
}

/// Thoi gian may da chay (giay).
#[cfg(unix)]
pub fn uptime_sec() -> u64 {
    std::fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next().and_then(|v| v.parse::<f64>().ok()))
        .map(|v| v as u64)
        .unwrap_or(0)
}

/// Thoi gian may da chay (giay) tren Windows (GetTickCount64).
#[cfg(windows)]
pub fn uptime_sec() -> u64 {
    use windows_sys::Win32::System::SystemInformation::GetTickCount64;
    unsafe { GetTickCount64() / 1000 }
}

/// Thong tin build/patch cua binary.
pub fn build_info() -> (String, String, String) {
    (
        env!("CARGO_PKG_VERSION").to_string(),
        env!("LCOJ_GIT_HASH").to_string(),
        env!("LCOJ_BUILD_DATE").to_string(),
    )
}
