//! Ket noi MariaDB / MySQL, tu dong tao co so du lieu, chay migration va tao tai khoan admin.

use anyhow::{anyhow, Context};
use sqlx::mysql::{MySqlPool, MySqlPoolOptions};

use crate::config::DatabaseConfig;
use crate::routes::auth;

const MIGRATION_001: &str = include_str!("../migrations/001_init_mariadb.sql");

/// Tach "mysql://user:pass@host:port/dbname?x=y" thanh (url khong co db, ten db).
fn split_url(url: &str) -> anyhow::Result<(String, String)> {
    let scheme_end = url.find("://").ok_or_else(|| anyhow!("database.url phai bat dau bang mysql://"))? + 3;
    let rest = &url[scheme_end..];
    let slash = rest.find('/');
    let (host_part, db_part) = match slash {
        Some(i) => (&rest[..i], &rest[i + 1..]),
        None => (rest, ""),
    };
    let db = db_part.split('?').next().unwrap_or("");
    let db = if db.is_empty() { "lcoj" } else { db };
    if !db.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(anyhow!("ten co so du lieu chi duoc chua chu, so va dau gach duoi: {db}"));
    }
    let base = format!("{}{}", &url[..scheme_end], host_part);
    Ok((base, db.to_string()))
}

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

pub async fn connect(cfg: &DatabaseConfig) -> anyhow::Result<MySqlPool> {
    let (base, db) = split_url(&cfg.url)?;

    let admin_pool = MySqlPoolOptions::new()
        .max_connections(1)
        .connect(&base)
        .await
        .with_context(|| "khong ket noi duoc MariaDB/MySQL, kiem tra database.url trong lcoj.toml")?;
    sqlx::query(&format!(
        "CREATE DATABASE IF NOT EXISTS `{db}` CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci"
    ))
    .execute(&admin_pool)
    .await?;
    admin_pool.close().await;

    let full_url = format!("{base}/{db}");
    let pool = MySqlPoolOptions::new().max_connections(16).connect(&full_url).await?;

    for stmt in split_statements(MIGRATION_001) {
        sqlx::query(&stmt)
            .execute(&pool)
            .await
            .with_context(|| format!("migration loi o lenh: {}", stmt.lines().next().unwrap_or("")))?;
    }

    // Co so du lieu tao truoc khi co cot plain_ticket_pwd van phai duoc nang cap:
    // kiem tra information_schema truoc khi ALTER de hoat dong tren ca MariaDB
    // (ADD COLUMN IF NOT EXISTS) va MySQL (khong ho tro IF NOT EXISTS).
    let (has_plain,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM information_schema.COLUMNS \
         WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'users' AND COLUMN_NAME = 'plain_ticket_pwd'",
    )
    .fetch_one(&pool)
    .await?;
    if has_plain == 0 {
        sqlx::query(
            "ALTER TABLE users ADD COLUMN plain_ticket_pwd VARCHAR(64) NOT NULL DEFAULT '' AFTER initial_password",
        )
        .execute(&pool)
        .await
        .context("khong them duoc cot plain_ticket_pwd vao bang users")?;
    }

    seed(&pool).await?;
    Ok(pool)
}

async fn seed(pool: &MySqlPool) -> anyhow::Result<()> {
    let (users,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM users").fetch_one(pool).await?;
    if users == 0 {
        let salt = auth::new_salt();
        let hash = auth::hash_password(&salt, "admin123");
        sqlx::query(
            "INSERT INTO users (username, full_name, role, salt, password_hash, initial_password, plain_ticket_pwd) \
             VALUES ('admin', 'Administrator', 'admin', ?, ?, '', '')",
        )
        .bind(&salt)
        .bind(&hash)
        .execute(pool)
        .await?;
        println!("[db] da tao tai khoan quan tri mac dinh: admin / admin123 (hay doi mat khau)");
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
    fn url_split() {
        let (b, d) = split_url("mysql://root:pw@127.0.0.1:3306/lcoj?ssl=0").unwrap();
        assert_eq!(b, "mysql://root:pw@127.0.0.1:3306");
        assert_eq!(d, "lcoj");
        let (b, d) = split_url("mysql://root@localhost").unwrap();
        assert_eq!(b, "mysql://root@localhost");
        assert_eq!(d, "lcoj");
        assert!(split_url("mysql://x/a-b").is_err());
    }

    #[test]
    fn migration_statements() {
        let s = split_statements(MIGRATION_001);
        assert!(s.len() >= 8);
        assert!(s.iter().all(|x| x.starts_with("CREATE TABLE")));
    }
}
