//! Quan ly tien trinh con cloudflared.exe (Offline / Online).
//!
//! - Named Tunnel: `cloudflared tunnel --no-autoupdate run --token <token>`
//!   (dung public_url da gan ten mien lam dia chi cong khai).
//! - Quick Tunnel (fallback khi token rong):
//!   `cloudflared tunnel --no-autoupdate --url http://127.0.0.1:<port>`
//!   - phan tich stderr lay link https://*.trycloudflare.com.
//! - Tren Windows: gan tien trinh con vao Win32 Job Object co cờ
//!   JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE - dong cua so lcoj-judge.exe lai thi
//!   cloudflared.exe bi ket thuc ngay, khong con tien trinh ngam.
//! - Tu dong khoi dong lai sau 3 giay neu mat ket noi khi dang o che do online.
//! - Mot supervisor poll-loop duy nhat (khoi dong toi da 1 lan) - khong bao gio
//!   co 2 cloudflared song song vi trung lap supervisor.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Trang thai chung cua che do Offline / Online va tunnel dang chay.
/// Chi dung qua Arc<Mutex<..>> - KHONG derive Clone (job handle phai dong dung 1 lan).
#[derive(Debug)]
pub struct TunnelState {
    /// "offline" hoac "online" (la luon luon duoc doc tu day - co the doi hot).
    pub mode: String,
    /// stopped | starting | running | reconnecting | missing | error
    pub status: String,
    /// Dia chi dang dung de truy cap (named public_url hoac quick tunnel url).
    pub public_url: String,
    /// Token da luu trong lcoj.toml.
    pub token: String,
    /// public_url da luu trong lcoj.toml (Named Tunnel).
    pub configured_url: String,
    /// Thong bao loi / huong dan (thieu cloudflared.exe, loi spawn...).
    pub message: String,
    /// Dang co tien trinh cloudflared con song.
    pub running: bool,
    /// Dang dung Quick Tunnel (token rong).
    pub using_fallback: bool,
    pub pid: Option<u32>,
    /// Job Object (Windows) - dong handle se kill ca tien trinh con.
    pub job: Option<isize>,
    /// Cho phep spawn: false sau loi/thieu exe - chi start() (mode/config) moi bat lai.
    pub allow_spawn: bool,
    /// Lan cuoi cloudflared chet - cho 3 giay truoc khi ket noi lai.
    pub last_death: Option<Instant>,
    /// Supervisor da duoc khoi dong (chi spawn 1 lan cho toan bo song cua app).
    pub supervisor_running: bool,
    /// Cau hinh dong bo cong vao co dinh qua GitHub Pages + Firebase RTDB.
    pub firebase_url: String,
    pub firebase_room: String,
    pub firebase_secret: String,
    pub portal_base_url: String,
    /// Trang thai dong bo Firebase: "" | "synced" | "offline" | "error: ..."
    pub firebase_status: String,
    /// Lan dong bo Firebase thanh cong gan nhat (epoch giay).
    pub firebase_last_sync: i64,
    /// Moc thoi gian gui heartbeat Firebase gan nhat.
    pub last_fb_push: Option<Instant>,
    /// URL gan nhat da day len Firebase (de day ngay lap tuc khi URL thay doi).
    pub last_fb_url: String,
}

impl TunnelState {
    pub fn new(mode: &str, token: &str, configured_url: &str) -> Self {
        Self {
            mode: mode.to_string(),
            status: "stopped".into(),
            public_url: String::new(),
            token: token.to_string(),
            configured_url: configured_url.to_string(),
            message: String::new(),
            running: false,
            using_fallback: false,
            pid: None,
            job: None,
            allow_spawn: false,
            last_death: None,
            supervisor_running: false,
            firebase_url: String::new(),
            firebase_room: String::new(),
            firebase_secret: String::new(),
            portal_base_url: String::new(),
            firebase_status: String::new(),
            firebase_last_sync: 0,
            last_fb_push: None,
            last_fb_url: String::new(),
        }
    }

    pub fn with_firebase(
        mut self,
        firebase_url: &str,
        firebase_room: &str,
        firebase_secret: &str,
        portal_base_url: &str,
    ) -> Self {
        self.firebase_url = firebase_url.trim().trim_end_matches('/').to_string();
        self.firebase_room = sanitize_room(firebase_room);
        self.firebase_secret = firebase_secret.trim().to_string();
        self.portal_base_url = portal_base_url.trim().to_string();
        self
    }

    pub fn static_portal_url(&self) -> Option<String> {
        build_static_portal_link(&self.portal_base_url, &self.firebase_url, &self.firebase_room)
    }
}

impl Drop for TunnelState {
    fn drop(&mut self) {
        // Dong Job Object khi app chet - JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        // dam bao cloudflared.exe cung bi kill (bao gom ca viec bam X dong cua so).
        close_job(self.job.take());
    }
}

pub type TunnelShared = Arc<Mutex<TunnelState>>;

/// Lam sach ma phong Firebase (chi giu chu cai, so, `_`, `-`).
pub fn sanitize_room(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(64)
        .collect()
}

fn percent_encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(&mut out, "%{b:02X}");
        }
    }
    out
}

/// Tao link co dinh dang GitHub Pages: `<portal_base_url>?fb=<encoded_fb>&room=<room>`.
pub fn build_static_portal_link(portal_base: &str, firebase_url: &str, room: &str) -> Option<String> {
    let base = portal_base.trim();
    let fb = firebase_url.trim().trim_end_matches('/');
    let rm = sanitize_room(room);
    if base.is_empty() || fb.is_empty() || rm.is_empty() {
        return None;
    }
    let sep = if base.contains('?') { '&' } else { '?' };
    Some(format!(
        "{base}{sep}fb={}&room={rm}",
        percent_encode_uri_component(fb)
    ))
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Day trang thai phong thi len Firebase RTDB (`<fb>/rooms/<room>/portal.json`) bang `curl -K -`
/// de khong phai nhung OpenSSL vao binary cross-compile va KHONG lo `auth` secret tren command line.
pub async fn push_firebase_portal(
    firebase_url: &str,
    room: &str,
    secret: &str,
    online: bool,
    target_url: &str,
) -> Result<(), String> {
    let fb = firebase_url.trim().trim_end_matches('/');
    let rm = sanitize_room(room);
    if fb.is_empty() || rm.is_empty() {
        return Ok(());
    }
    if !(fb.starts_with("https://") || fb.starts_with("http://127.0.0.1") || fb.starts_with("http://localhost")) {
        return Err("firebase_url phai bat dau bang https://".into());
    }
    let mut endpoint = format!("{fb}/rooms/{rm}/portal.json");
    if !secret.trim().is_empty() {
        endpoint.push_str("?auth=");
        endpoint.push_str(&percent_encode_uri_component(secret.trim()));
    }
    let payload = serde_json::json!({
        "online": online,
        "url": if online { target_url } else { "" },
        "updated_at": unix_now(),
        "version": env!("CARGO_PKG_VERSION"),
    })
    .to_string();

    let curl_bin = if cfg!(windows) { "curl.exe" } else { "curl" };
    let mut cmd = tokio::process::Command::new(curl_bin);
    cmd.args([
        "-sS",
        "-f",
        "--max-time",
        "8",
        "-X",
        "PUT",
        "-H",
        "Content-Type: application/json",
        "-d",
        &payload,
        "-K",
        "-",
    ]);
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::null());
    cmd.stderr(std::process::Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("khong chay duoc {curl_bin}: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        use tokio::io::AsyncWriteExt;
        let escaped_url = endpoint.replace('\\', "\\\\").replace('"', "\\\"");
        let cfg_line = format!("url = \"{escaped_url}\"\n");
        let _ = stdin.write_all(cfg_line.as_bytes()).await;
    }
    let out = child
        .wait_with_output()
        .await
        .map_err(|e| format!("loi cho {curl_bin}: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            format!("curl tra ma {:?}", out.status.code())
        } else {
            err.chars().take(240).collect()
        });
    }
    Ok(())
}

/// Cap nhat Firebase ngay lap tuc theo trang thai hien tai cua TunnelShared.
pub async fn sync_firebase_now(tunnel: &TunnelShared) {
    let params = {
        let Ok(st) = tunnel.lock() else { return };
        if st.firebase_url.is_empty() || st.firebase_room.is_empty() {
            return;
        }
        let online = st.mode == "online" && !st.public_url.is_empty();
        (
            st.firebase_url.clone(),
            st.firebase_room.clone(),
            st.firebase_secret.clone(),
            online,
            st.public_url.clone(),
        )
    };
    let (fb, room, secret, online, url) = params;
    let res = push_firebase_portal(&fb, &room, &secret, online, &url).await;
    if let Ok(mut st) = tunnel.lock() {
        st.last_fb_push = Some(Instant::now());
        match res {
            Ok(()) => {
                st.firebase_status = if online { "synced".into() } else { "offline".into() };
                st.firebase_last_sync = unix_now();
                st.last_fb_url = if online { url } else { String::new() };
            }
            Err(e) => {
                st.firebase_status = format!("error: {e}");
            }
        }
    }
}

fn close_job(job: Option<isize>) {
    #[cfg(windows)]
    if let Some(h) = job {
        use windows_sys::Win32::Foundation::CloseHandle;
        unsafe {
            let _ = CloseHandle(h as isize as *mut _);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = job;
    }
}

/// Tim cloudflared.exe ngay canh lcoj-judge.exe (thu muc cai dat portable).
pub fn cloudflared_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join("cloudflared.exe");
            if p.exists() {
                return p;
            }
        }
    }
    let local = PathBuf::from("cloudflared.exe");
    if local.exists() {
        return local;
    }
    PathBuf::from(if cfg!(windows) { "cloudflared.exe" } else { "cloudflared" })
}

/// Kiem tra cloudflared co san khong (de hien thong bao huong dan, khong lam sap server).
pub fn cloudflared_exists() -> bool {
    cloudflared_path().exists()
}

/// Trich link Quick Tunnel https://*.trycloudflare.com tu mot dong log stderr.
pub fn extract_try_url(line: &str) -> Option<String> {
    let mut rest = line;
    while let Some(pos) = rest.find("https://") {
        let tail = &rest[pos..];
        // Dung tai whitespace, dau tich hoac dau phay (log hay boc quote/cong).
        let end = tail
            .find(|c: char| c.is_whitespace() || c == '"' || c == ',')
            .unwrap_or(tail.len());
        let cand = &tail[..end].trim_end_matches(['.', ';']);
        if cand.contains(".trycloudflare.com") {
            return Some(cand.to_string());
        }
        rest = &tail[8..];
    }
    None
}

/// Khoi dong (hoac cho phep khoi dong lai) tunnel o che do online.
/// Tra ve Err voi thong bao de FE hien thi - khong bao gio panic, khong dong server.
pub async fn start(tunnel: TunnelShared, port: u16) -> Result<(), String> {
    {
        let mut st = tunnel.lock().map_err(|e| e.to_string())?;
        if st.mode != "online" {
            return Err("dang o che do offline".into());
        }
        if !cloudflared_exists() {
            st.status = "missing".into();
            st.running = false;
            st.allow_spawn = false;
            st.message = format!(
                "Khong tim thay {} - dat file cloudflared.exe cung thu muc voi lcoj-judge.exe roi bam Luu cau hinh / chuyen lai Online.",
                cloudflared_path().display()
            );
            return Err(st.message.clone());
        }
        st.allow_spawn = true;
        if st.running {
            return Ok(());
        }
        if st.status == "missing" || st.status == "error" || st.status == "stopped" {
            st.status = "starting".into();
        }
        if st.supervisor_running {
            // Supervisor dang song - no se thay allow_spawn moi va spawn.
            return Ok(());
        }
        st.supervisor_running = true;
    }
    let t = tunnel.clone();
    tokio::spawn(async move { poll_loop(t, port).await });
    Ok(())
}

/// Dung tunnel: dong Job Object (kill ca cloudflared), danh dau Firebase offline va dat lai trang thai.
pub async fn stop(tunnel: &TunnelShared) {
    let fb_cfg = {
        let mut st = match tunnel.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        st.allow_spawn = false;
        st.running = false;
        st.status = "stopped".into();
        st.public_url.clear();
        st.pid = None;
        st.using_fallback = false;
        st.last_death = None;
        st.last_fb_url.clear();
        close_job(st.job.take());
        if !st.firebase_url.is_empty() && !st.firebase_room.is_empty() {
            Some((
                st.firebase_url.clone(),
                st.firebase_room.clone(),
                st.firebase_secret.clone(),
            ))
        } else {
            None
        }
    };
    if let Some((fb, room, secret)) = fb_cfg {
        let res = push_firebase_portal(&fb, &room, &secret, false, "").await;
        if let Ok(mut st) = tunnel.lock() {
            st.last_fb_push = Some(Instant::now());
            st.firebase_status = match res {
                Ok(()) => "offline".into(),
                Err(e) => format!("error: {e}"),
            };
        }
    }
}

/// Supervisor duy nhat: poll moi 500ms, spawn/kiem tra theo trang thai va gui heartbeat Firebase moi 10s.
/// Khong bao gio exit - song ngang voi app (guard supervisor_running).
async fn poll_loop(tunnel: TunnelShared, port: u16) {
    loop {
        tokio::time::sleep(Duration::from_millis(500)).await;
        // --- Quyet dinh theo trang thai (giu lock ngan) ---
        let mut do_spawn = false;
        let mut need_fb_sync = false;
        {
            let mut st = match tunnel.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            if st.mode != "online" {
                if st.running {
                    st.running = false;
                    st.pid = None;
                    close_job(st.job.take());
                    st.status = "stopped".into();
                    st.public_url.clear();
                }
                continue;
            }
            if !st.firebase_url.is_empty() && !st.firebase_room.is_empty() && !st.public_url.is_empty() {
                let url_changed = st.public_url != st.last_fb_url;
                let due = st
                    .last_fb_push
                    .map(|t| t.elapsed() >= Duration::from_secs(10))
                    .unwrap_or(true);
                if url_changed || due {
                    need_fb_sync = true;
                }
            }
            if !st.running && st.allow_spawn {
                if !cloudflared_exists() {
                    st.status = "missing".into();
                    st.message = format!(
                        "Khong tim thay {} - dat cloudflared.exe cung thu muc voi lcoj-judge.exe.",
                        cloudflared_path().display()
                    );
                    st.allow_spawn = false;
                } else if let Some(d) = st.last_death {
                    if d.elapsed() < Duration::from_secs(3) {
                        if st.status != "reconnecting" {
                            st.status = "reconnecting".into();
                            st.message = "Mat ket noi, khoi dong lai sau 3 giay...".into();
                        }
                    } else {
                        st.last_death = None;
                        st.status = "starting".into();
                        st.using_fallback = st.token.trim().is_empty();
                        if !st.using_fallback {
                            st.public_url = st.configured_url.clone();
                        }
                        do_spawn = true;
                    }
                } else {
                    st.status = "starting".into();
                    st.using_fallback = st.token.trim().is_empty();
                    if !st.using_fallback {
                        st.public_url = st.configured_url.clone();
                    }
                    do_spawn = true;
                }
            }
        }

        if need_fb_sync {
            sync_firebase_now(&tunnel).await;
        }
        if !do_spawn {
            continue;
        }
        // --- Spawn cloudflared ---
        match spawn_once(&tunnel, port).await {
            Ok(waited) => {
                let t = tunnel.clone();
                tokio::spawn(async move {
                    let mut child = waited;
                    let _ = child.wait().await;
                    let mut st = match t.lock() {
                        Ok(g) => g,
                        Err(_) => return,
                    };
                    st.running = false;
                    st.pid = None;
                    st.last_death = Some(Instant::now());
                    close_job(st.job.take());
                    if st.mode == "online" {
                        st.status = "reconnecting".into();
                        st.message =
                            "cloudflared dung, khoi dong lai sau 3 giay...".into();
                    } else {
                        st.status = "stopped".into();
                    }
                });
            }
            Err(e) => {
                let mut st = match tunnel.lock() {
                    Ok(g) => g,
                    Err(_) => return,
                };
                st.running = false;
                st.status = "error".into();
                st.message = e;
                // Khong retry lien tuc - chi start() (luu cau hinh / doi mode) moi bat lai.
                st.allow_spawn = false;
            }
        }
    }
}

/// Mot lan spawn cloudflared.exe + gan vao Job Object (Windows).
async fn spawn_once(tunnel: &TunnelShared, port: u16) -> Result<tokio::process::Child, String> {
    let (token, fallback) = {
        let st = tunnel.lock().map_err(|e| e.to_string())?;
        (st.token.clone(), st.using_fallback)
    };
    let path = cloudflared_path();
    let mut cmd = tokio::process::Command::new(&path);
    if fallback {
        cmd.args([
            "tunnel",
            "--no-autoupdate",
            "--url",
            &format!("http://127.0.0.1:{port}"),
        ]);
    } else {
        cmd.args(["tunnel", "--no-autoupdate", "run", "--token", &token]);
    }
    cmd.stdin(std::process::Stdio::null());
    cmd.stdout(std::process::Stdio::null());
    cmd.stderr(std::process::Stdio::piped());
    cmd.kill_on_drop(true);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("khong khoi dong duoc {}: {e}", path.display()))?;
    let pid = child.id();

    // Gan vao Job Object tren Windows de dong cua so lcoj-judge.exe lai thi
    // cloudflared.exe cung bi kill (JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE).
    #[cfg(windows)]
    let job = create_kill_job().map(|job| {
        if let Some(pid) = pid {
            assign_to_job(job, pid);
        }
        job
    });
    #[cfg(not(windows))]
    let job: Option<isize> = None;

    {
        let mut st = tunnel.lock().map_err(|e| e.to_string())?;
        st.running = true;
        st.status = "running".into();
        st.pid = pid;
        st.job = job;
    }

    // Doc stderr: voi Quick Tunnel thi trich link https://*.trycloudflare.com.
    if let Some(stderr) = child.stderr.take() {
        let t = tunnel.clone();
        tokio::spawn(async move {
            use tokio::io::{AsyncBufReadExt, BufReader};
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(url) = extract_try_url(&line) {
                    let mut st = match t.lock() {
                        Ok(g) => g,
                        Err(_) => return,
                    };
                    if st.using_fallback {
                        st.public_url = url.clone();
                    }
                    st.status = "running".into();
                    st.message = format!("Quick Tunnel: {url}");
                    println!("[tunnel] {url}");
                } else if line.to_lowercase().contains("error")
                    || line.to_lowercase().contains("failed")
                {
                    let mut st = match t.lock() {
                        Ok(g) => g,
                        Err(_) => return,
                    };
                    st.message = line.chars().take(300).collect();
                }
            }
        });
    }

    let what = if fallback { "Quick Tunnel" } else { "Named Tunnel" };
    println!("[tunnel] da khoi dong {what} (pid {pid:?})");
    Ok(child)
}

/// Tao Job Object voi JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE (chi Windows).
#[cfg(windows)]
fn create_kill_job() -> Option<isize> {
    use windows_sys::Win32::System::JobObjects::{
        CreateJobObjectW, JobObjectExtendedLimitInformation, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, SetInformationJobObject,
    };
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return None;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok == 0 {
            use windows_sys::Win32::Foundation::CloseHandle;
            let _ = CloseHandle(job);
            return None;
        }
        Some(job as isize)
    }
}

/// Gan tien trinh con vao Job Object.
#[cfg(windows)]
fn assign_to_job(job: isize, pid: u32) {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE};
    unsafe {
        let h: HANDLE = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
        if !h.is_null() {
            let _ = AssignProcessToJobObject(job as HANDLE, h);
            let _ = CloseHandle(h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_trycloudflare_url_from_log() {
        let line = "2026-01-01T00:00:00Z INF |  https://abc-def-123.trycloudflare.com                                    |";
        assert_eq!(
            extract_try_url(line).as_deref(),
            Some("https://abc-def-123.trycloudflare.com")
        );
        assert_eq!(extract_try_url("INF ready to serve"), None);
        assert_eq!(
            extract_try_url("url=https://x-y.trycloudflare.com,\"ok\"").as_deref(),
            Some("https://x-y.trycloudflare.com")
        );
    }

    #[test]
    fn tunnel_state_defaults_offline() {
        let st = TunnelState::new("offline", "", "");
        assert_eq!(st.mode, "offline");
        assert!(!st.running);
        assert!(!st.allow_spawn);
        assert_eq!(st.status, "stopped");
    }

    #[test]
    fn builds_static_portal_link_like_github_pages_firebase() {
        let link = build_static_portal_link(
            "https://dttlc1.github.io/lcoj/",
            "https://hsgthcs-876a9-default-rtdb.asia-southeast1.firebasedatabase.app/",
            "hsg_thcs_2026",
        );
        assert_eq!(
            link.as_deref(),
            Some("https://dttlc1.github.io/lcoj/?fb=https%3A%2F%2Fhsgthcs-876a9-default-rtdb.asia-southeast1.firebasedatabase.app&room=hsg_thcs_2026")
        );
        assert_eq!(sanitize_room("hsg_2026/../bad!"), "hsg_2026bad");
        assert_eq!(build_static_portal_link("", "https://a.firebaseio.com", "r"), None);
    }
}
