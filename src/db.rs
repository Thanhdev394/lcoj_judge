//! Ket noi SQLite nhung (tep lcoj.db ngay thu muc hien hanh), tu dong tao
//! co so du lieu, chay migration va seed tai khoan admin / ky thi mac dinh.

use anyhow::Context;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{Executor, Row, SqlitePool};
use std::str::FromStr;

use crate::config::DatabaseConfig;
use crate::routes::auth;

const MIGRATION_001: &str = include_str!("../migrations/001_init_sqlite.sql");
const MIGRATION_SCHOOLS: &str = include_str!("../migrations/003_schools.sql");
const MIGRATION_SUBTASK: &str = include_str!("../migrations/004_subtask.sql");

fn split_statements(sql: &str) -> Vec<String> {
    let cleaned: String = sql
        .lines()
        .filter(|l| !l.trim_start().starts_with("--"))
        .collect::<Vec<_>>()
        .join("\n");
    cleaned
        .split(';')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Mo ket noi SQLite: tu tao tep `lcoj.db` neu chua co (mode=rwc), thiet lap
/// WAL + busy_timeout de chiu tai nhieu thi sinh nop bai cung luc, chay migration
/// va seed.
pub async fn connect(cfg: &DatabaseConfig) -> anyhow::Result<SqlitePool> {
    let url = cfg.url.trim();
    let options = match SqliteConnectOptions::from_str(url) {
        Ok(o) => o,
        Err(e) => {
            println!("[db] database.db_url khong hop le ({e}), dung sqlite:lcoj.db?mode=rwc");
            SqliteConnectOptions::from_str("sqlite:lcoj.db?mode=rwc").expect("sqlite url mac dinh hop le")
        }
    }
    .create_if_missing(true);

    let pool = SqlitePoolOptions::new()
        .max_connections(16)
        .after_connect(|conn, _| {
            Box::pin(async move {
                // Cho toi da 5s khi co ket noi khac dang ghi (nhieu bai nop cung luc).
                conn.execute(sqlx::query("PRAGMA busy_timeout = 5000")).await?;
                conn.execute(sqlx::query("PRAGMA foreign_keys = ON")).await?;
                Ok(())
            })
        })
        .connect_with(options)
        .await
        .context("khong mo duoc tep SQLite, kiem tra database.db_url trong lcoj.toml")?;

    for stmt in split_statements(MIGRATION_001) {
        sqlx::query(&stmt)
            .execute(&pool)
            .await
            .with_context(|| format!("migration loi o lenh: {}", stmt.lines().next().unwrap_or("")))?;
    }
    // Bang Don vi (Truong) - idempotent (CREATE IF NOT EXISTS).
    for stmt in split_statements(MIGRATION_SCHOOLS) {
        sqlx::query(&stmt)
            .execute(&pool)
            .await
            .with_context(|| format!("migration schools loi o lenh: {}", stmt.lines().next().unwrap_or("")))?;
    }
    // Cot Subtask (idempotent) - chay SAU ensure_columns (index can cot subtask).
    ensure_columns(&pool).await?;
    for stmt in split_statements(MIGRATION_SUBTASK) {
        sqlx::query(&stmt)
            .execute(&pool)
            .await
            .with_context(|| format!("migration subtask loi o lenh: {}", stmt.lines().next().unwrap_or("")))?;
    }

    println!("[db] su dung SQLite nhung: {url}");
    seed(&pool).await?;
    Ok(pool)
}

/// Them cot moi vao lcoj.db da co (migrate an toan, chi chay khi cot con thieu).
/// Ten bang/cot la hang so ben trong code nen dung format! khong co rui ro SQL injection.
async fn ensure_columns(pool: &SqlitePool) -> anyhow::Result<()> {
    // (bang, cot, lenh ALTER) - moi dong se duoc chay neu PRAGMA table_info thieu cot.
    let wanted: &[(&str, &str, &str)] = &[
        ("contests", "enable_webcam", "ALTER TABLE contests ADD COLUMN enable_webcam INTEGER NOT NULL DEFAULT 0"),
        ("tasks", "input_spec", "ALTER TABLE tasks ADD COLUMN input_spec TEXT"),
        ("tasks", "checker_code", "ALTER TABLE tasks ADD COLUMN checker_code TEXT NOT NULL DEFAULT ''"),
        ("tasks", "checker_lang", "ALTER TABLE tasks ADD COLUMN checker_lang TEXT DEFAULT 'diff'"),
        ("contests", "freeze_minutes", "ALTER TABLE contests ADD COLUMN freeze_minutes INTEGER NOT NULL DEFAULT 0"),
        ("contests", "is_frozen", "ALTER TABLE contests ADD COLUMN is_frozen INTEGER NOT NULL DEFAULT 0"),
        ("contests", "freeze_at", "ALTER TABLE contests ADD COLUMN freeze_at INTEGER"),
        ("tasks", "output_spec", "ALTER TABLE tasks ADD COLUMN output_spec TEXT"),
        ("tasks", "note_text", "ALTER TABLE tasks ADD COLUMN note_text TEXT"),
        ("tasks", "sample_input", "ALTER TABLE tasks ADD COLUMN sample_input TEXT"),
        ("tasks", "sample_output", "ALTER TABLE tasks ADD COLUMN sample_output TEXT"),
        ("users", "school_id", "ALTER TABLE users ADD COLUMN school_id INTEGER REFERENCES schools(id) ON DELETE SET NULL"),
        ("tasks", "scoring_mode", "ALTER TABLE tasks ADD COLUMN scoring_mode TEXT NOT NULL DEFAULT 'test'"),
        ("testcases", "subtask", "ALTER TABLE testcases ADD COLUMN subtask INTEGER NOT NULL DEFAULT 1"),
        ("testcases", "subtask_weight", "ALTER TABLE testcases ADD COLUMN subtask_weight REAL NOT NULL DEFAULT 0"),
        ("tasks", "samples_json", "ALTER TABLE tasks ADD COLUMN samples_json TEXT NOT NULL DEFAULT ''"),
        ("tasks", "constraints_text", "ALTER TABLE tasks ADD COLUMN constraints_text TEXT NOT NULL DEFAULT ''"),
    ];
    for (table, column, alter) in wanted {
        let pragma = format!("PRAGMA table_info({table})");
        let rows = sqlx::query(&pragma).fetch_all(pool).await?;
        let has = rows.iter().any(|r| r.try_get::<String, _>("name").map(|s| s == *column).unwrap_or(false));
        if !has {
            sqlx::query(alter).execute(pool).await.with_context(|| format!("them cot {table}.{column} that bai"))?;
            println!("[db] da them cot {table}.{column}");
        }
    }
    Ok(())
}

async fn seed(pool: &SqlitePool) -> anyhow::Result<()> {
    let (users,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM users").fetch_one(pool).await?;
    if users == 0 {
        let salt = auth::new_salt();
        let hash = auth::hash_password(&salt, "admin123");
        sqlx::query(
            "INSERT OR IGNORE INTO users (username, full_name, role, salt, password_hash, initial_password, plain_ticket_pwd) \
             VALUES ('admin', 'Administrator', 'admin', ?, ?, '', '')",
        )
        .bind(&salt)
        .bind(&hash)
        .execute(pool)
        .await?;
        println!("[db] da tao tai khoan quan tri mac dinh: admin / admin123 (hay doi mat khau)");
    }
    // Seed 2 don vi (truong) mac dinh neu danh muc con trong.
    let (schools,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM schools").fetch_one(pool).await?;
    if schools == 0 {
        sqlx::query(
            "INSERT OR IGNORE INTO schools (name, logo_url, created_at) VALUES \
             ('Trường THPT Lào Cai', 'https://encrypted-tbn0.gstatic.com/images?q=tbn:ANd9GcTPmqElv88bBMI8u6uhcaGwlJwEuUB-foxhwp19iOYsv7y4SYfB2DVeokTj&s=10', datetime('now')), \
             ('Trường THCS Lê Quý Đôn', 'https://scontent.fhan14-5.fna.fbcdn.net/v/t39.30808-6/517377566_751244680981255_3641728068257784246_n.jpg?stp=dst-jpg_tt6&cstp=mx749x748&ctp=s749x748&_nc_cat=102&_nc_map=urlgen_bucketless&ccb=1-7&_nc_sid=6ee11a&_nc_eui2=AeHjA90dwEDRAwWrIwwnX79BqXMM_IOKiwqpcwz8g4qLCv5XdycghGKLrBD1zEUANJdGzm0Rg4b2CSWu-1UkM_SI&_nc_ohc=9rG0D2MrP-IQ7kNvwHVfLlJ&_nc_oc=AdpjJpjwjwHBD2tfZus0zY_PjMnQ2Xxap2ZEVqxgiLC7Un56-pzupkBau4hK9b9M0ng&_nc_zt=23&_nc_ht=scontent.fhan14-5.fna&_nc_gid=V_rXDXzohxDa3jVOlbLwYw&_nc_ss=7b3a8&oh=00_AQW_8Gr34yDo-uUQg2H4mxKr53ftpmoFSha9zRLxQFdKyA&oe=6B240A65', datetime('now'))",
        )
        .execute(pool)
        .await?;
        println!("[db] da seed 2 don vi (truong) mac dinh");
    }
    let (contests,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM contests").fetch_one(pool).await?;
    if contests == 0 {
        sqlx::query("INSERT INTO contests (name, admit_k) VALUES ('Ky thi mac dinh', 0)")
            .execute(pool)
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_statements() {
        let s = split_statements(MIGRATION_001);
        assert!(s.len() >= 10, "it nhat 8 bang + PRAGMA + index");
        assert!(s.iter().all(|x| {
            x.starts_with("CREATE TABLE")
                || x.starts_with("CREATE INDEX")
                || x.starts_with("PRAGMA")
        }));
        assert!(s.iter().any(|x| x.starts_with("PRAGMA journal_mode = WAL")));
    }

    #[test]
    fn sqlite_url_default() {
        let cfg = DatabaseConfig::default();
        assert!(cfg.url.starts_with("sqlite:"), "url mac dinh phai la SQLite: {}", cfg.url);
    }
}

// ---------------------------------------------------------------------------
// Sao luu du lieu (Auto-Backup khi che do online)
// ---------------------------------------------------------------------------

/// Tao mot ban sao luu nhat quan cua lcoj.db vao thu muc `backups/`
/// dang `lcoj_backup_YYYYMMDD_HHMMSS.db` va giu lai 20 ban gan nhat.
/// Dung `VACUUM INTO` - ban sao luu dong bo duoc ngay khi server dang chay.
pub async fn backup_now(pool: &SqlitePool) -> anyhow::Result<std::path::PathBuf> {
    let dir = std::path::Path::new("backups");
    std::fs::create_dir_all(dir)?;
    let ts = chrono::Local::now().format("%Y%m%d_%H%M%S");
    let path = dir.join(format!("lcoj_backup_{ts}.db"));
    // VACUUM INTO that bai neu target da ton tai - truong hop 2 lan backup cung giay
    // (vd: chuyen online roi nhan nut Tai ngay) -> xoa file cu cung ten truoc.
    if path.exists() {
        let _ = std::fs::remove_file(&path);
    }
    let lit = path.display().to_string().replace('\'', "''");
    sqlx::query(&format!("VACUUM INTO '{lit}'"))
        .execute(pool)
        .await
        .with_context(|| format!("sao luu that bai: {}", path.display()))?;
    prune_backups(dir, 20);
    println!("[db] da sao luu vao {}", path.display());
    Ok(path)
}

/// Giu lai `keep` ban sao luu gan nhat, xoa cac ban cu hon (theo ten timestamp).
pub fn prune_backups(dir: &std::path::Path, keep: usize) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<std::path::PathBuf> = rd
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with("lcoj_backup_") && n.ends_with(".db"))
                .unwrap_or(false)
        })
        .collect();
    files.sort();
    files.reverse(); // ten timestamp tang dan -> lon nhat truoc
    for old in files.into_iter().skip(keep) {
        if std::fs::remove_file(&old).is_ok() {
            println!("[db] da xoa ban sao luu cu {}", old.display());
        }
    }
}

#[cfg(test)]
mod backup_tests {
    use super::*;

    #[test]
    fn prune_keeps_newest_files() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..25 {
            let p = dir.path().join(format!("lcoj_backup_20260101_{i:06}.db"));
            std::fs::write(&p, b"x").unwrap();
        }
        std::fs::write(dir.path().join("khac.txt"), b"y").unwrap();
        prune_backups(dir.path(), 20);
        let n = std::fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(n, 21, "20 backup + 1 file khac"); // 20 backup + 1 file khac
        let has_old = dir.path().join("lcoj_backup_20260101_000000.db").exists();
        assert!(!has_old, "ban cu nhat bi xoa");
        assert!(dir.path().join("lcoj_backup_20260101_000024.db").exists());
    }
}
