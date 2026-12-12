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
    pub parallel: usize,
    pub compile_timeout_ms: u64,
    pub work_dir: String,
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
        Self { url: "mysql://root:@127.0.0.1:3306/lcoj".into() }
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
        Self { parallel: 2, compile_timeout_ms: 60_000, work_dir: String::new() }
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

pub fn load() -> anyhow::Result<Config> {
    let mut cfg = match find_config_path() {
        Some(path) => {
            println!("[config] doc cau hinh tu {}", path.display());
            let text = std::fs::read_to_string(&path)?;
            toml::from_str::<Config>(&text)?
        }
        None => {
            println!("[config] khong thay lcoj.toml, dung gia tri mac dinh");
            Config::default()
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
    if cfg.judge.parallel == 0 {
        cfg.judge.parallel = 1;
    }
    Ok(cfg)
}
