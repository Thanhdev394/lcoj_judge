//! Doc danh sach thi sinh tu .xlsx (calamine).
//!
//! - Ho tro cot "Ho dem" + "Ten" hoac mot cot "Ho va ten".
//! - Tu dong tim dong tieu de, bo qua dong gop o (tieu de lon chi co mot o co chu) va dong trong.
//! - Mat khau goc tu sinh khi nap se duoc luu vao cot `plain_ticket_pwd` cua bang
//!   `users` (xem truc tiep tren DB Browser for SQLite) — xem insert_student trong routes/admin.rs.

use std::io::Cursor;

use calamine::{Data, Reader, Xlsx};
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, PartialEq)]
pub struct StudentRow {
    pub sbd: Option<String>,
    pub full_name: String,
    pub class_name: String,
    /// Ten don vi (truong) doc tu cot "Don vi"/"Truong" - tuy chon.
    pub don_vi: Option<String>,
}

/// Bo dau tieng Viet de so khop ten cot va in PDF voi phong chu co ban.
pub fn fold_vi(s: &str) -> String {
    s.nfd()
        .filter(|c| !('\u{0300}'..='\u{036F}').contains(c))
        .map(|c| match c {
            '\u{111}' => 'd',
            '\u{110}' => 'D',
            other => other,
        })
        .collect()
}

fn cell_text(c: &Data) -> String {
    match c {
        Data::Empty => String::new(),
        Data::String(s) => s.trim().to_string(),
        Data::Int(i) => i.to_string(),
        Data::Float(f) => {
            if f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{}", *f as i64)
            } else {
                f.to_string()
            }
        }
        other => other.to_string().trim().to_string(),
    }
}

#[derive(Debug, Default, Clone)]
struct Cols {
    sbd: Option<usize>,
    ho_dem: Option<usize>,
    ten: Option<usize>,
    full: Option<usize>,
    lop: Option<usize>,
    don_vi: Option<usize>,
}

fn detect_header(row: &[String]) -> Option<Cols> {
    let mut c = Cols::default();
    for (i, cell) in row.iter().enumerate() {
        let key = fold_vi(cell).to_lowercase();
        match key.trim() {
            "sbd" | "so bao danh" | "ma thi sinh" | "ma hs" | "ma hoc sinh" => c.sbd = Some(i),
            "ho dem" | "ho lot" | "ho va ten dem" | "ho" => c.ho_dem = Some(i),
            "ten" => c.ten = Some(i),
            "ho va ten" | "ho ten" | "hoten" | "ten hoc sinh" | "ten thi sinh" => c.full = Some(i),
            "lop" => c.lop = Some(i),
            "don vi" | "truong" | "truong hoc" | "don vi truong" | "donvi" => c.don_vi = Some(i),
            _ => {}
        }
    }
    if c.full.is_some() || c.ten.is_some() {
        Some(c)
    } else {
        None
    }
}

fn get(row: &[String], idx: Option<usize>) -> String {
    idx.and_then(|i| row.get(i)).cloned().unwrap_or_default()
}

fn normalize_spaces(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Phan tich luoi o (dong x cot) da chuyen thanh chuoi.
pub fn parse_grid(grid: &[Vec<String>]) -> Result<Vec<StudentRow>, String> {
    let (header_idx, cols) = grid
        .iter()
        .take(30)
        .enumerate()
        .find_map(|(i, r)| detect_header(r).map(|c| (i, c)))
        .ok_or_else(|| {
            "khong tim thay dong tieu de (can cot 'Ho va ten' hoac 'Ho dem' + 'Ten')".to_string()
        })?;
    let used_cols = [cols.sbd, cols.ho_dem, cols.ten, cols.full, cols.lop, cols.don_vi].iter().flatten().count();
    let mut out = Vec::new();
    for row in &grid[header_idx + 1..] {
        let non_empty = row.iter().filter(|c| !c.trim().is_empty()).count();
        if non_empty == 0 {
            continue;
        }
        // Dong gop o (tieu de/ghi chu): chi co dung mot o co chu trong bang nhieu cot.
        if non_empty == 1 && used_cols >= 2 {
            continue;
        }
        let name = if cols.full.is_some() {
            normalize_spaces(&get(row, cols.full))
        } else {
            normalize_spaces(&format!("{} {}", get(row, cols.ho_dem), get(row, cols.ten)))
        };
        if name.is_empty() || name.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let sbd = normalize_spaces(&get(row, cols.sbd));
        let don_vi = normalize_spaces(&get(row, cols.don_vi));
        out.push(StudentRow {
            sbd: if sbd.is_empty() { None } else { Some(sbd) },
            full_name: name,
            class_name: normalize_spaces(&get(row, cols.lop)),
            don_vi: if don_vi.is_empty() { None } else { Some(don_vi) },
        });
    }
    if out.is_empty() {
        return Err("khong co thi sinh nao trong tep".into());
    }
    Ok(out)
}

pub fn parse_students(bytes: &[u8]) -> Result<Vec<StudentRow>, String> {
    let mut wb: Xlsx<_> =
        Xlsx::new(Cursor::new(bytes.to_vec())).map_err(|e| format!("khong doc duoc tep xlsx: {e}"))?;
    let range = wb
        .worksheet_range_at(0)
        .ok_or_else(|| "tep khong co bang tinh nao".to_string())?
        .map_err(|e| format!("loi doc bang tinh: {e}"))?;
    let grid: Vec<Vec<String>> = range.rows().map(|r| r.iter().map(cell_text).collect()).collect();
    parse_grid(&grid)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(cells: &[&str]) -> Vec<String> {
        cells.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn split_name_columns_and_skip_merged() {
        let grid = vec![
            row(&["DANH SACH THI SINH KY THI THU", "", "", ""]),
            row(&["", "", "", ""]),
            row(&["STT", "SBD", "H\u{1ecd} \u{111}\u{1ec7}m", "T\u{ea}n", "L\u{1edb}p"]),
            row(&["1", "TS001", "Nguyen Van", "An", "10A"]),
            row(&["LOP 10B", "", "", "", ""]),
            row(&["2", "", "Tran Thi", "Binh", "10B"]),
        ];
        let r = parse_grid(&grid).unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].sbd.as_deref(), Some("TS001"));
        assert_eq!(r[0].full_name, "Nguyen Van An");
        assert_eq!(r[1].sbd, None);
        assert_eq!(r[1].class_name, "10B");
    }

    #[test]
    fn single_full_name_column() {
        let grid = vec![row(&["Ho va ten"]), row(&["Le Van C"]), row(&["Pham D"])];
        let r = parse_grid(&grid).unwrap();
        assert_eq!(r.len(), 2);
    }

    #[test]
    fn folds_diacritics() {
        assert_eq!(fold_vi("Nguy\u{1ec5}n \u{110}\u{1ee9}c"), "Nguyen Duc");
    }

    #[test]
    fn reads_school_column_don_vi() {
        let grid = vec![
            row(&["SBD", "Ho va ten", "Lop", "Don vi"]),
            row(&["TS001", "Nguyen Van An", "10A", "Truong THPT Lo Cai"]),
            row(&["TS002", "Tran Thi Binh", "10B", ""]),
        ];
        let r = parse_grid(&grid).unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].don_vi.as_deref(), Some("Truong THPT Lo Cai"));
        assert_eq!(r[1].don_vi, None);
        // Cot "Truong" cung duoc doc.
        let grid2 = vec![
            row(&["Ho va ten", "Truong"]),
            row(&["Le Van C", "THCS Le Quy Don"]),
        ];
        let r2 = parse_grid(&grid2).unwrap();
        assert_eq!(r2[0].don_vi.as_deref(), Some("THCS Le Quy Don"));
    }
}
