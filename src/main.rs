//! LCOJ-Judge: Online Judge dong goi thanh mot tep thuc thi duy nhat.
//!
//! Khoi dong: doc/tu tao lcoj.toml -> mo SQLite nhung (tu tao lcoj.db + migration)
//! -> worker cham bai -> Axum server (tu mo trinh du tren Windows, tat bang --no-browser).

mod config;
mod db;
mod katex_assets;
mod judge;
mod models;
mod routes;
mod sandbox;
mod system_info;
mod teacher_tools;
mod tunnel;

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use sqlx::SqlitePool;
use tokio::sync::{broadcast, mpsc};

/// Quet cac card mang IPv4 noi bo: chi giu interface dang len, bo qua loopback,
/// bo trung lap. Tra ve danh sach IP de in ra terminal khi server khoi dong.
#[cfg(unix)]
pub fn lan_ipv4s() -> Vec<Ipv4Addr> {
    let mut out: Vec<Ipv4Addr> = Vec::new();
    unsafe {
        let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut ifap) != 0 {
            return out;
        }
        let mut cur = ifap;
        while !cur.is_null() {
            let entry = &*cur;
            let up = (entry.ifa_flags as u32 & libc::IFF_UP as u32) != 0;
            if up && !entry.ifa_addr.is_null() && (*entry.ifa_addr).sa_family as i32 == libc::AF_INET {
                let sin = &*(entry.ifa_addr as *const libc::sockaddr_in);
                let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                if !ip.is_loopback() && !out.contains(&ip) {
                    out.push(ip);
                }
            }
            cur = entry.ifa_next;
        }
        libc::freeifaddrs(ifap);
    }
    out
}

/// Phien ban Windows: GetAdaptersAddresses (Win32) quet toan bo card mang.
#[cfg(windows)]
pub fn lan_ipv4s() -> Vec<Ipv4Addr> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_INCLUDE_PREFIX, IP_ADAPTER_ADDRESSES_LH,
    };

    const AF_INET: u32 = 2;
    let mut out: Vec<Ipv4Addr> = Vec::new();
    let mut size: u32 = 0;
    // Lan dau goi voi con tro trong de lay kich thuoc bo nho can thiet.
    unsafe {
        let _ = GetAdaptersAddresses(
            AF_INET,
            GAA_FLAG_INCLUDE_PREFIX,
            std::ptr::null(),
            std::ptr::null_mut(),
            &mut size,
        );
    }
    if size == 0 {
        return out;
    }
    // Vec<u64> dam bao canh hang doi 8 byte cho cau truc Win32.
    let mut buf: Vec<u64> = vec![0u64; (size as usize + 7) / 8];
    let base = buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
    let err = unsafe {
        GetAdaptersAddresses(AF_INET, GAA_FLAG_INCLUDE_PREFIX, std::ptr::null(), base, &mut size)
    };
    if err != 0 {
        return out;
    }
    let mut adapter = base;
    while !adapter.is_null() {
        let mut unicast = unsafe { (*adapter).FirstUnicastAddress };
        while !unicast.is_null() {
            let sa = unsafe { (*unicast).Address.lpSockaddr };
            // SOCKADDR: 2 byte dau la so dinh dang (AF_INET = 2), 4 byte ke la IP.
            if !sa.is_null() && unsafe { *(sa as *const u16) } as u32 == AF_INET {
                let oct = unsafe { std::slice::from_raw_parts((sa as *const u8).add(4), 4) };
                let ip = Ipv4Addr::new(oct[0], oct[1], oct[2], oct[3]);
                if !ip.is_loopback() && !out.contains(&ip) {
                    out.push(ip);
                }
            }
            unicast = unsafe { (*unicast).Next };
        }
        adapter = unsafe { (*adapter).Next };
    }
    out
}

/// In ro danh sach http://<LAN_IP>:<PORT> ngay khi web server khoi dong thanh cong.
fn print_lan_urls(port: u16) {
    let ips = lan_ipv4s();
    if ips.is_empty() {
        println!(
            "[server] khong tim thay card mang IPv4 noi bo; chi truy cap qua http://127.0.0.1:{port}"
        );
        return;
    }
    println!("[server] dia chi truy cap tu cac may tren mang LAN:");
    for ip in &ips {
        println!("  http://{ip}:{port}");
    }
}

/// Mo trinh duyet mac dinh cua Windows den trang web (chi chay tren Windows;
/// loi mo trinh duyet duoc bo qua de khong anh huong toi server).
fn open_default_browser(url: &str) {
    #[cfg(windows)]
    {
        match std::process::Command::new("cmd").args(["/c", "start", "", url]).spawn() {
            Ok(_) => println!("[server] da mo trinh duyet mac dinh: {url}"),
            Err(e) => println!("[server] khong mo duoc trinh duyet ({e}), truy cap thu cong: {url}"),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = url;
    }
}

pub struct AppState {
    pub pool: SqlitePool,
    pub cfg: config::Config,
    /// Kenh phat su kien trang thai bai nop toi WebSocket.
    pub events: broadcast::Sender<String>,
    /// Hang doi id bai nop can cham.
    pub queue: mpsc::UnboundedSender<i64>,
    pub sessions: Mutex<HashMap<String, routes::auth::SessionInfo>>,
    /// Theo doi so lan dang nhap that bai (chong do mat khau brute-force khi mo Online).
    pub login_attempts: Mutex<HashMap<String, Vec<std::time::Instant>>>,
    /// Thong ke may cham (worker, queue, tong da cham) cho tab Admin.
    pub judge: judge::JudgeState,
    /// Trang thai che do Offline / Online + cloudflared.exe + Firebase Portal (doi hot qua admin).
    pub tunnel: tunnel::TunnelShared,
}

pub type Shared = Arc<AppState>;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    println!("LCOJ-Judge v{}", env!("CARGO_PKG_VERSION"));
    // Zero-Config: dung `--no-browser` de tat viec tu mo trinh duyet khi khoi dong.
    let args: Vec<String> = std::env::args().collect();
    let no_browser = args.iter().any(|a| a == "--no-browser");
    // `--mode offline` / `--mode online` ghi de len gia tri trong lcoj.toml.
    let cli_mode = config::parse_cli_mode(&args)?;
    let mut cfg = config::load()?;
    if let Some(m) = cli_mode {
        println!("[config] dung che do tu dong lenh: --mode {m}");
        cfg.mode = m;
    }
    let pool = db::connect(&cfg.database).await?;
    println!("[db] da ket noi co so du lieu");

    let (events, _) = broadcast::channel::<String>(1024);
    let (queue, queue_rx) = mpsc::unbounded_channel::<i64>();
    let tunnel_state: tunnel::TunnelShared = Arc::new(Mutex::new(
        tunnel::TunnelState::new(&cfg.mode, &cfg.tunnel_token, &cfg.public_url).with_firebase(
            &cfg.firebase_url,
            &cfg.firebase_room,
            &cfg.firebase_secret,
            &cfg.portal_base_url,
        ),
    ));
    let state: Shared = Arc::new(AppState {
        pool,
        cfg: cfg.clone(),
        events,
        queue,
        sessions: Mutex::new(HashMap::new()),
        login_attempts: Mutex::new(HashMap::new()),
        judge: judge::JudgeState::new(cfg.judge.parallel.max(1)),
        tunnel: tunnel_state,
    });

    tokio::spawn(judge::worker(state.clone(), queue_rx));
    judge::requeue_unfinished(&state).await?;

    let app = routes::router(state.clone());
    let addr: SocketAddr = format!("{}:{}", cfg.server.bind, cfg.server.port).parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    println!("[server] dang chay tai http://{addr}  (thi sinh: /  bang diem: /ranking  giao vien: /admin  giam thi: /proctor)");
    print_lan_urls(addr.port());
    if cfg.mode == "online" {
        // Che do online: sao luu du lieu truoc khi mo cong Internet.
        let pool = state.pool.clone();
        tokio::spawn(async move {
            if let Err(e) = db::backup_now(&pool).await {
                println!("[db] sao luu that bai: {e}");
            }
        });
        let t = state.tunnel.clone();
        let port = addr.port();
        tokio::spawn(async move {
            if let Err(e) = tunnel::start(t, port).await {
                println!("[tunnel] {e}");
            }
        });
        println!("[server] che do ONLINE: Cloudflare Tunnel + cooldown nop bai {}s", cfg.submit_cooldown_secs);
    } else {
        println!("[server] che do OFFLINE: chi mang LAN, giam sat phong thi nghiem ngat");
    }
    if !no_browser {
        open_default_browser(&format!("http://127.0.0.1:{}", addr.port()));
    }
    let shutdown_tunnel = state.tunnel.clone();
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(async move {
            let _ = tokio::signal::ctrl_c().await;
            println!("[server] dang dung may chu va ngat ket noi tunnel...");
            tunnel::stop(&shutdown_tunnel).await;
        })
        .await?;
    Ok(())
}
