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
fn default_config_toml() -> String {
    let d = Config::default();
    format!(
        "# LCOJ-Judge - cau hinh mac dinh tu tao (Zero-Config).
# Chinh sua de phu hop; xem lcoj.toml.example.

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
    Ok(cfg)
}
