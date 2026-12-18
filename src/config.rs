//! Doc cau hinh tu lcoj.toml va bien moi truong.

use serde::Deserialize;
use std::path::PathBuf;

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub server: ServerConfig,
    pub database: DatabaseConfig,
    pub tools: ToolsConfig,
    pub judge: JudgeConfig,
    pub proctor: ProctorConfig,
    /// Che do khoi chay: "offline" (mang LAN, giam sat nghiem ngat) hoac
    /// "online" (Cloudflare Tunnel, cho phep tra cu tai nha, co cooldown nop bai).
    #[serde(default = "default_mode")]
    pub mode: String,
    /// Token cua Cloudflare Named Tunnel (rong = dung Quick Tunnel fallback).
    #[serde(default)]
    pub tunnel_token: String,
    /// Dia chi HTTPS cong khai gan voi Named Tunnel, vi du https://lcoj.dttlc.id.vn.
    #[serde(default)]
    pub public_url: String,
    /// Gioi han so giay toi thieu giua hai lan nop bai cung mot thi sinh (che do online).
    #[serde(default = "default_cooldown")]
    pub submit_cooldown_secs: u64,
    /// URL Firebase Realtime Database de dong bo cong vao co dinh (GitHub Pages Portal).
    #[serde(default)]
    pub firebase_url: String,
    /// Ma phong thi tren Firebase RTDB (vd: hsg_thcs_2026).
    #[serde(default)]
    pub firebase_room: String,
    /// Khoa bi mat/token ghi vao Firebase RTDB (chi luu cuc bo trong lcoj.toml, KHONG dua len URL).
    #[serde(default)]
    pub firebase_secret: String,
    /// Dia chi trang tinh GitHub Pages Portal (vd: https://dttlc1.github.io/lcoj/).
    #[serde(default)]
    pub portal_base_url: String,
}

fn default_mode() -> String {
    "offline".into()
}

fn default_cooldown() -> u64 {
    5
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    pub bind: String,
    pub port: u16,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct DatabaseConfig {
    /// Chuoi ket noi SQLite, vi du: sqlite:lcoj.db?mode=rwc
    /// (chap nhan ca ten khoa `db_url` trong lcoj.toml).
    #[serde(alias = "db_url")]
    pub url: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ToolsConfig {
    pub gpp: String,
    pub python: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct JudgeConfig {
    /// So luong bai cham dong thoi (1 = chay tuan tu, do chinh xac cao cho bai nang).
    /// Dung ten khoa `judge_workers` trong lcoj.toml cung duoc.
    #[serde(alias = "judge_workers")]
    pub parallel: usize,
    pub compile_timeout_ms: u64,
    pub work_dir: String,
    /// Gioi han output (stdout/.OUT) cua thi sinh: vuot qua thi danh OLE.
    pub max_output_bytes: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ProctorConfig {
    pub max_image_bytes: usize,
    pub max_total_bytes: i64,
    pub offline_after_sec: i64,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self { bind: "0.0.0.0".into(), port: 8080 }
    }
}

impl Default for DatabaseConfig {
    fn default() -> Self {
        // Zero-Config: SQLite nhung, tu tao tep lcoj.db ngay thu muc hien hanh.
        Self { url: "sqlite:lcoj.db?mode=rwc".into() }
    }
}

impl Default for ToolsConfig {
    fn default() -> Self {
        let python = if cfg!(windows) { "python" } else { "python3" };
        Self { gpp: "g++".into(), python: python.into() }
    }
}

impl Default for JudgeConfig {
    fn default() -> Self {
        // Mac dinh 1 worker de thoi gian chay CPU chinh xac (khong canh tranh L3 cache /
        // bang thong RAM); tang len 2 neu may manh qua truong trinh admin.
        Self {
            parallel: 1,
            compile_timeout_ms: 60_000,
            work_dir: String::new(),
            max_output_bytes: 64 * 1024 * 1024,
        }
    }
}

impl Default for ProctorConfig {
    fn default() -> Self {
        Self { max_image_bytes: 1024 * 1024, max_total_bytes: 500 * 1024 * 1024, offline_after_sec: 15 }
    }
}

impl Config {
    /// Thu muc goc de tao thu muc lam viec cho tung lan chay.
    pub fn work_root(&self) -> PathBuf {
        if self.judge.work_dir.trim().is_empty() {
            std::env::temp_dir()
        } else {
            PathBuf::from(self.judge.work_dir.trim())
        }
    }
}

/// Tim tep cau hinh: LCOJ_CONFIG, ./lcoj.toml, hoac canh tep thuc thi.
fn find_config_path() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("LCOJ_CONFIG") {
        let p = PathBuf::from(p);
        if p.exists() {
            return Some(p);
        }
    }
    let local = PathBuf::from("lcoj.toml");
    if local.exists() {
        return Some(local);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join("lcoj.toml");
            if p.exists() {
                return Some(p);
            }
        }
    }
    None
}

/// Noi dung lcoj.toml mac dinh khi chuong trinh chua co tep cau hinh.
pub fn default_config_toml() -> String {
    let d = Config::default();
    format!(
        "# LCOJ-Judge - cau hinh mac dinh tu tao (Zero-Config).
# Chinh sua de phu hop; xem lcoj.toml.example.

# Che do khoi chay: offline (mang LAN phong may) hoac online (Internet qua Cloudflare Tunnel).
# Ghi de bang tham so dong lenh: lcoj-judge.exe --mode offline | --mode online
mode = \"{mode}\"
# Token Cloudflare Named Tunnel (de trong de dung Quick Tunnel https://*.trycloudflare.com).
tunnel_token = \"{tunnel_token}\"
# Dia chi HTTPS cong khai gan voi Named Tunnel.
public_url = \"{public_url}\"
# Gioi han so giay giua hai lan nop bai (chi ap dung o che do online).
submit_cooldown_secs = {submit_cooldown_secs}
# Cong vao co dinh qua GitHub Pages + Firebase Realtime Database (tuy chon, khong can mua ten mien).
firebase_url = \"{firebase_url}\"
firebase_room = \"{firebase_room}\"
firebase_secret = \"{firebase_secret}\"
portal_base_url = \"{portal_base_url}\"
[server]
bind = \"{bind}\"
port = {port}

[database]
# SQLite nhung trong binary: tu tao tep lcoj.db neu chua co.
db_url = \"{db_url}\"

[tools]
gpp = \"{gpp}\"
python = \"{python}\"

[judge]
# So luong bai cham dong thoi (1 = chay tuan tu, thoi gian chay chinh xac nhat).
judge_workers = {parallel}
compile_timeout_ms = {compile_timeout_ms}
# Gioi han output cua thi sinh; vuot qua thi danh OLE.
max_output_bytes = {max_output_bytes}
work_dir = \"{work_dir}\"

[proctor]
max_image_bytes = {max_image_bytes}
max_total_bytes = {max_total_bytes}
offline_after_sec = {offline_after_sec}

",
        bind = d.server.bind,
        port = d.server.port,
        db_url = d.database.url,
        gpp = d.tools.gpp,
        python = d.tools.python,
        parallel = d.judge.parallel,
        compile_timeout_ms = d.judge.compile_timeout_ms,
        work_dir = d.judge.work_dir,
        max_output_bytes = d.judge.max_output_bytes,
        max_image_bytes = d.proctor.max_image_bytes,
        max_total_bytes = d.proctor.max_total_bytes,
        offline_after_sec = d.proctor.offline_after_sec,
        // Config::default() cho mode rong va cooldown 0 (derive) - khi tao file
        // moi phai ghi gia tri mac dinh that (offline / 5s).
        mode = if d.mode.is_empty() { "offline".to_string() } else { d.mode.clone() },
        tunnel_token = d.tunnel_token,
        public_url = d.public_url,
        submit_cooldown_secs = if d.submit_cooldown_secs == 0 { default_cooldown() } else { d.submit_cooldown_secs },
        firebase_url = d.firebase_url,
        firebase_room = d.firebase_room,
        firebase_secret = d.firebase_secret,
        portal_base_url = d.portal_base_url,
    )
}

pub fn load() -> anyhow::Result<Config> {
    let mut cfg = match find_config_path() {
        Some(path) => {
            println!("[config] doc cau hinh tu {}", path.display());
            let text = std::fs::read_to_string(&path)?;
            toml::from_str::<Config>(&text)?
        }
        None => {
            // Zero-Config: tu tao lcoj.toml voi cau hinh mac dinh; neu khong ghi
            // duoc (thu muc chi doc) van chay tiep voi gia tri mac dinh.
            let text = default_config_toml();
            match std::fs::write("lcoj.toml", &text) {
                Ok(()) => println!("[config] khong thay lcoj.toml, da tao lcoj.toml mac dinh"),
                Err(e) => println!("[config] khong tao duoc lcoj.toml ({e}), dung gia tri mac dinh"),
            }
            toml::from_str::<Config>(&text)?
        }
    };
    if let Ok(v) = std::env::var("LCOJ_DATABASE_URL") {
        cfg.database.url = v;
    }
    if let Ok(v) = std::env::var("LCOJ_BIND") {
        cfg.server.bind = v;
    }
    if let Ok(v) = std::env::var("LCOJ_PORT") {
        cfg.server.port = v.parse()?;
    }
    if let Ok(v) = std::env::var("LCOJ_GPP") {
        cfg.tools.gpp = v;
    }
    if let Ok(v) = std::env::var("LCOJ_PYTHON") {
        cfg.tools.python = v;
    }
    if let Ok(v) = std::env::var("LCOJ_PARALLEL") {
        cfg.judge.parallel = v.parse()?;
    }
    if let Ok(v) = std::env::var("LCOJ_JUDGE_WORKERS") {
        cfg.judge.parallel = v.parse()?;
    }
    if let Ok(v) = std::env::var("LCOJ_MAX_OUTPUT_BYTES") {
        cfg.judge.max_output_bytes = v.parse()?;
    }
    if cfg.judge.parallel == 0 {
        cfg.judge.parallel = 1;
    }
    if cfg.judge.max_output_bytes == 0 {
        cfg.judge.max_output_bytes = 64 * 1024 * 1024;
    }
    if let Ok(v) = std::env::var("LCOJ_MODE") {
        cfg.mode = v;
    }
    if let Ok(v) = std::env::var("LCOJ_SUBMIT_COOLDOWN_SECS") {
        cfg.submit_cooldown_secs = v.parse()?;
    }
    if let Ok(v) = std::env::var("LCOJ_FIREBASE_URL") {
        cfg.firebase_url = v;
    }
    if let Ok(v) = std::env::var("LCOJ_FIREBASE_ROOM") {
        cfg.firebase_room = v;
    }
    if let Ok(v) = std::env::var("LCOJ_FIREBASE_SECRET") {
        cfg.firebase_secret = v;
    }
    if let Ok(v) = std::env::var("LCOJ_PORTAL_BASE_URL") {
        cfg.portal_base_url = v;
    }
    cfg.mode = cfg.mode.trim().to_lowercase();
    if cfg.mode != "offline" && cfg.mode != "online" {
        return Err(anyhow::anyhow!("mode must be offline or online (got '{}')", cfg.mode));
    }
    if cfg.submit_cooldown_secs > 3600 {
        cfg.submit_cooldown_secs = 3600;
    }
    Ok(cfg)
}

/// Phan tich tham so dong lenh `--mode offline` / `--mode online` / `--mode=online`.
/// Tra ve None neu khong co tham so mode (dung gia tri trong lcoj.toml).
pub fn parse_cli_mode(args: &[String]) -> anyhow::Result<Option<String>> {
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--mode" {
            let v = args
                .get(i + 1)
                .ok_or_else(|| anyhow::anyhow!("--mode can value: offline or online"))?;
            validate_mode(v)?;
            return Ok(Some(v.to_lowercase()));
        }
        if let Some(v) = a.strip_prefix("--mode=") {
            validate_mode(v)?;
            return Ok(Some(v.to_lowercase()));
        }
        i += 1;
    }
    Ok(None)
}

fn validate_mode(v: &str) -> anyhow::Result<()> {
    let v = v.to_lowercase();
    if v == "offline" || v == "online" {
        Ok(())
    } else {
        Err(anyhow::anyhow!("mode must be offline or online (got '{v}')"))
    }
}

/// Cap nhat (them hoac thay) mot khoa top-level trong noi dung lcoj.toml.
pub fn upsert_toml_key(text: &str, key: &str, value: &str) -> String {
    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
    let line = format!("{key} = \"{escaped}\"");
    let mut out = String::new();
    let mut replaced = false;
    for l in text.lines() {
        let trimmed = l.trim();
        let is_key = !trimmed.starts_with('#')
            && !trimmed.starts_with('[')
            && trimmed
                .strip_prefix(key)
                .map(|rest| rest.trim_start().starts_with('='))
                .unwrap_or(false);
        if is_key && !replaced {
            out.push_str(&line);
            out.push('\n');
            replaced = true;
        } else {
            out.push_str(l);
            out.push('\n');
        }
    }
    if !replaced {
        // Chèn TRƯỚC section header dau tien (vd [server]) de khoa luon nam
        // top-level - neu append cuoi file roi roi vao [proctor] thi load() bo qua.
        let lines: Vec<&str> = out.lines().collect();
        let first_section = lines.iter().position(|l| l.trim_start().starts_with('['));
        let mut result = String::new();
        match first_section {
            Some(idx) => {
                for l in &lines[..idx] {
                    result.push_str(l);
                    result.push('\n');
                }
                result.push_str(&line);
                result.push('\n');
                for l in &lines[idx..] {
                    result.push_str(l);
                    result.push('\n');
                }
            }
            None => {
                result.push_str(&out);
                result.push_str(&line);
                result.push('\n');
            }
        }
        return result;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parse_mode_flag_forms() {
        assert_eq!(
            parse_cli_mode(&args(&["lcoj-judge.exe", "--mode", "offline"])).unwrap(),
            Some("offline".to_string())
        );
        assert_eq!(
            parse_cli_mode(&args(&["--no-browser", "--mode=online"])).unwrap(),
            Some("online".to_string())
        );
        assert_eq!(parse_cli_mode(&args(&["--no-browser"])).unwrap(), None);
        assert!(parse_cli_mode(&args(&["--mode"])).is_err());
        assert!(parse_cli_mode(&args(&["--mode", "cloud"])).is_err());
    }

    #[test]
    fn upsert_replaces_and_appends() {
        let base = "[server]\nport = 8080\n";
        let r = upsert_toml_key(base, "mode", "online");
        assert!(r.contains("mode = \"online\""), "{r}");
        assert!(r.contains("port = 8080"), "{r}");
        let r2 = upsert_toml_key(&r, "mode", "offline");
        assert!(r2.contains("mode = \"offline\"") && !r2.contains("mode = \"online\""), "{r2}");
        let r3 = upsert_toml_key(&r2, "tunnel_token", "abc\"def");
        assert!(r3.contains("tunnel_token = \"abc\\\"def\""), "{r3}");
    }

    #[test]
    fn tunnel_keys_roundtrip_through_upsert_and_parse() {
        // Luu tunnel_token (co ky tu dac biet) + public_url -> doc lai bang toml.
        let text = upsert_toml_key(&default_config_toml(), "tunnel_token", "tok\"en\\123");
        let text = upsert_toml_key(&text, "public_url", "https://lcoj-x.trycloudflare.com");
        let v: toml::Value = toml::from_str(&text).expect("toml van parse duoc");
        assert_eq!(v["tunnel_token"].as_str(), Some("tok\"en\\123"));
        assert_eq!(v["public_url"].as_str(), Some("https://lcoj-x.trycloudflare.com"));
        // Ghi lai lan nua -> van dung (upsert thay the, khong nhan doi).
        let text2 = upsert_toml_key(&text, "tunnel_token", "moi");
        let v2: toml::Value = toml::from_str(&text2).unwrap();
        assert_eq!(v2["tunnel_token"].as_str(), Some("moi"));
        assert_eq!(v2["public_url"].as_str(), Some("https://lcoj-x.trycloudflare.com"));
        assert_eq!(
            text2.matches("tunnel_token").count(),
            1,
            "khong duoc tao khoa trung"
        );
    }

    #[test]
    fn default_config_has_offline_mode() {
        let cfg: Config = toml::from_str(&default_config_toml()).unwrap();
        assert_eq!(cfg.mode, "offline");
        assert_eq!(cfg.submit_cooldown_secs, 5);
        assert_eq!(cfg.tunnel_token, "");
        assert_eq!(cfg.public_url, "");
    }
}
