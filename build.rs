//! Nhung thong tin phien ban build vao binary:
//!   LCOJ_GIT_HASH  - ma commit git rut ngan (fallback "dev" neu khong co git).
//!   LCOJ_BUILD_DATE - ngay build dinh dang YYYY-MM-DD (UTC).
//! Cac bien nay duoc doc bang env!("LCOJ_GIT_HASH") / env!("LCOJ_BUILD_DATE")
//! va phuc vu tai /api/version + nhan watermark tren giao dien.

use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn git_hash() -> String {
    let out = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success());
    match out {
        Some(o) => {
            let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if s.is_empty() {
                "dev".to_string()
            } else {
                s
            }
        }
        None => "dev".to_string(),
    }
}

/// Doan ngay YYYY-MM-DD (UTC) tu so giay epoch bang thuat toan civil-from-days
/// (Howard Hinnant) - khong can thu vien phu thuoc.
fn ymd_from_epoch_secs(secs: i64) -> (i64, u32, u32) {
    let days = secs.div_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn build_date() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (y, m, d) = ymd_from_epoch_secs(secs);
    format!("{y:04}-{m:02}-{d:02}")
}

fn main() {
    // Xay lai khi commit thay doi (chi anh huong nhan watermark).
    println!("cargo:rerun-if-changed=.git/HEAD");
    println!("cargo:rerun-if-changed=.git/refs/heads");
    let hash = git_hash();
    let date = build_date();
    println!("cargo:rustc-env=LCOJ_GIT_HASH={hash}");
    println!("cargo:rustc-env=LCOJ_BUILD_DATE={date}");
}

#[cfg(test)]
mod tests {
    use super::ymd_from_epoch_secs;

    #[test]
    fn epoch_is_1970_01_01() {
        assert_eq!(ymd_from_epoch_secs(0), (1970, 1, 1));
    }

    #[test]
    fn known_dates() {
        // 2000-02-29 (nhuot nam), 2026-12-12 00:00 UTC.
        assert_eq!(ymd_from_epoch_secs(951_782_400), (2000, 2, 29));
        assert_eq!(ymd_from_epoch_secs(1_797_033_600), (2026, 12, 12));
    }
}
