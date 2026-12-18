//! Xuat bang diem CSV (UTF-8 BOM) danh dau Top K va canh bao dong diem.

use crate::models::Board;

fn esc(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn num(x: f64) -> String {
    format!("{x:.2}")
}

/// Tra ve noi dung CSV da co BOM o dau de Excel mo dung tieng Viet.
pub fn build_csv(board: &Board) -> Vec<u8> {
    let mut out: Vec<u8> = vec![0xEF, 0xBB, 0xBF];
    let mut header: Vec<String> = vec!["Rank".into(), "SBD".into(), "Ho ten".into(), "Lop".into()];
    for t in &board.tasks {
        header.push(esc(&t.code));
    }
    header.push("Tong diem".into());
    header.push("Thoi gian (phut)".into());
    header.push("Ket qua".into());
    header.push("Ghi chu".into());
    let mut text = header.join(",");
    text.push_str("\r\n");

    for r in &board.rows {
        let mut f: Vec<String> = vec![r.rank.to_string(), esc(&r.username), esc(&r.full_name), esc(&r.class_name)];
        for c in &r.cells {
            f.push(if c.state == "none" { String::new() } else { num(c.score) });
        }
        f.push(num(r.total));
        f.push(r.penalty_min.to_string());
        f.push(if board.k > 0 && r.admitted { format!("TOP {}", board.k) } else { String::new() });
        f.push(if r.tie_warning { "DONG DIEM TAI RANH GIOI".to_string() } else { String::new() });
        text.push_str(&f.join(","));
        text.push_str("\r\n");
    }
    out.extend_from_slice(text.as_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{BoardCell, BoardRow, BoardTask, Contest};

    #[test]
    fn csv_has_bom_and_marks() {
        let contest = Contest {
            id: 1,
            name: "c".into(),
            start_ts: None,
            end_ts: None,
            admit_k: 1,
            logo_url: String::new(),
            enable_webcam: 0,
            freeze_minutes: 0,
            is_frozen: 0,
            freeze_at: None,
            allow_student_profile_edit: 0,
        };
        let cell = BoardCell {
            state: "ac".into(),
            status: "AC".into(),
            score: 100.0,
            tries: 1,
            done: 0,
            total: 0,
            first: true,
            minutes: 3,
            frozen_tries: 0,
        };
        let mk = |rank, name: &str, tie| BoardRow {
            rank,
            user_id: rank,
            username: format!("TS{rank}"),
            full_name: name.into(),
            class_name: String::new(),
            school_name: String::new(),
            school_logo: String::new(),
            total: 100.0,
            penalty_min: 3,
            cells: vec![cell.clone()],
            admitted: rank <= 1,
            tie_warning: tie,
        };
        let board = Board {
            contest,
            k: 1,
            n: 2,
            server_now: 0,
            tasks: vec![BoardTask { id: 1, code: "BAI1".into(), title: "t".into(), max_score: 100.0 }],
            rows: vec![mk(1, "A, B", true), mk(1, "C", true)],
            pending_count: 0,
            tie_warning: true,
            frozen: false,
            freeze_label: String::new(),
            current_user_id: None,
        };
        let bytes = build_csv(&board);
        assert_eq!(&bytes[..3], &[0xEF, 0xBB, 0xBF]);
        let s = String::from_utf8(bytes[3..].to_vec()).unwrap();
        assert!(s.contains("\"A, B\""));
        assert!(s.contains("TOP 1"));
        assert!(s.contains("DONG DIEM"));
    }
}
