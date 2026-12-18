//! Cac struct du lieu dung chung: Contest, Task, Testcase, User, Submission, ProctorEvent, Board.

use serde::{Deserialize, Serialize};
use sqlx::{FromRow, Row};

// Luu y: thoi gian trong SQLite la so nguyen epoch giay, doc truc tiep khong
// can UNIX_TIMESTAMP; cac cot TEXT doc truc tiep khong can CAST(... AS CHAR).
pub const CONTEST_COLS: &str = "id, name, start_time AS start_ts, end_time AS end_ts, admit_k, \
     logo_url, enable_webcam, freeze_minutes, is_frozen, freeze_at, allow_student_profile_edit";

pub const TASK_COLS: &str = "id, contest_id, code, title, statement_text, \
     (statement_pdf IS NOT NULL) AS has_pdf, time_limit_ms, memory_limit_kb, max_score, \
     io_mode, input_file, output_file, checker, float_eps, position, reference_lang, \
     checker_code, checker_lang, \
     input_spec, output_spec, note_text, sample_input, sample_output, \
     samples_json, constraints_text, \
     scoring_mode, \
     (SELECT COUNT(*) FROM task_statement_pages p WHERE p.task_id = tasks.id) AS statement_pages, \
     COALESCE((SELECT p.content_type FROM task_statement_pages p WHERE p.task_id = tasks.id \
       AND p.page_no = 0 LIMIT 1), '') AS statement_type";

pub const USER_COLS: &str = "id, username, full_name, class_name, role";

pub const SUB_COLS: &str = "id, user_id, task_id, language, status, score, progress_done, progress_total, \
     time_ms, memory_kb, io_used, created_at AS created_ts";

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Contest {
    pub id: i64,
    pub name: String,
    pub start_ts: Option<i64>,
    pub end_ts: Option<i64>,
    pub admit_k: i64,
    pub logo_url: String,
    /// 1 = ky thi bat webcam giam sat tren cong thi sinh, 0 = tat (mac dinh).
    pub enable_webcam: i64,
    /// So phut dong bang truoc khi ket thuc (0 = tat dong bang theo thoi gian).
    pub freeze_minutes: i64,
    /// 0 = auto (dong bang khi con <= freeze_minutes), 1 = bat buoc (Admin dong bang), 2 = tat.
    pub is_frozen: i64,
    /// Thoi diem Admin dong bang (chi dung khi is_frozen = 1).
    pub freeze_at: Option<i64>,
    /// 1 = cho phep thi sinh tu sua Ho ten / Lop / Truong (luon khoa SBD), 0 = khoa (mac dinh).
    pub allow_student_profile_edit: i64,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Task {
    pub id: i64,
    pub contest_id: i64,
    pub code: String,
    pub title: String,
    pub statement_text: Option<String>,
    pub has_pdf: i64,
    pub time_limit_ms: i64,
    pub memory_limit_kb: i64,
    pub max_score: f64,
    pub io_mode: String,
    pub input_file: String,
    pub output_file: String,
    pub checker: String,
    pub float_eps: f64,
    pub position: i64,
    pub reference_lang: String,
    /// Mo ta du lieu vao hien thi tren cong thi sinh (Dinh dang: DMOJ/VNOJ).
    pub input_spec: Option<String>,
    /// Mo ta du lieu ra hien thi tren cong thi sinh.
    pub output_spec: Option<String>,
    /// Ghi chu (Note) hien thi cuoi de.
    pub note_text: Option<String>,
    /// Sample Input luu trong DB de dong bo voi tab Tu sinh test.
    pub sample_input: Option<String>,
    /// Sample Output luu trong DB de dong bo voi tab Tu sinh test.
    pub sample_output: Option<String>,
    /// JSON cac cum Sample DMOJ: [{"input":"...","output":"...","note":"..."}].
    /// Rong = bai cu -> fallback sang sample_input/sample_output.
    pub samples_json: String,
    /// Muc Rang buoc & Phan bo diem (Subtasks) tren cong thi sinh.
    pub constraints_text: String,
    /// 'test': cham tung test le; 'subtask': chom gom theo Subtask (IOI/VOI).
    pub scoring_mode: String,
    /// So trang de bai dinh kem trong task_statement_pages (0 = chua co).
    pub statement_pages: i64,
    /// Content type cua trang dau: 'application/pdf', 'image/png', ... ('' = khong co).
    pub statement_type: String,
    /// Nguon Custom Checker C++ (rong = khong dung custom).
    pub checker_code: String,
    /// Che do chench: 'diff' (mac dinh) hoac 'cpp' (custom checker testlib).
    pub checker_lang: String,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct TestcaseMeta {
    pub id: i64,
    pub idx: i64,
    pub group_name: String,
    pub weight: i64,
    pub input_size: i64,
    pub output_size: i64,
    /// So thu tu Subtask (1,2,3...) - chi y nghia khi scoring_mode = 'subtask'.
    pub subtask: i64,
    /// Ty trong diem cua Subtask (tong = 100.0).
    pub subtask_weight: f64,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct User {
    pub id: i64,
    pub username: String,
    pub full_name: String,
    pub class_name: String,
    pub role: String,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Submission {
    pub id: i64,
    pub user_id: i64,
    pub task_id: i64,
    pub language: String,
    pub status: String,
    pub score: f64,
    pub progress_done: i64,
    pub progress_total: i64,
    pub time_ms: i64,
    pub memory_kb: i64,
    pub io_used: String,
    pub created_ts: i64,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct SubmissionResult {
    pub idx: i64,
    pub group_name: String,
    pub verdict: String,
    pub time_ms: i64,
    pub memory_kb: i64,
    pub score: f64,
    pub message: Option<String>,
    /// Subtask cua test nay (join testcases) - 1 khi bai cu khong co cot.
    pub subtask: i64,
    /// Ty trong diem Subtask tuong ung.
    pub subtask_weight: f64,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct ProctorEvent {
    pub id: i64,
    pub user_id: i64,
    pub username: String,
    pub full_name: String,
    pub kind: String,
    pub note: String,
    pub image_size: i64,
    pub client_ip: String,
    pub created_ts: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct BoardTask {
    pub id: i64,
    pub code: String,
    pub title: String,
    pub max_score: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct BoardCell {
    /// none | pending | ac | partial | wrong | frozen
    pub state: String,
    pub status: String,
    pub score: f64,
    pub tries: i64,
    pub done: i64,
    pub total: i64,
    pub first: bool,
    pub minutes: i64,
    /// So lan nop sau moc dong bang (bi an tren bang cong khai).
    pub frozen_tries: i64,
}

/// Don vi (truong) cua thi sinh.
#[derive(Debug, Clone, Serialize, FromRow)]
pub struct School {
    pub id: i64,
    pub name: String,
    pub logo_url: Option<String>,
    pub logo_mime: Option<String>,
    /// Co logo tai len (logo_data) khong - neu co thi dung /api/schools/:id/logo.
    pub has_logo: i64,
    /// So thi sinh dang gan don vi nay.
    pub student_count: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct BoardRow {
    pub rank: i64,
    pub user_id: i64,
    pub username: String,
    pub full_name: String,
    pub class_name: String,
    pub total: f64,
    pub penalty_min: i64,
    pub cells: Vec<BoardCell>,
    pub admitted: bool,
    pub tie_warning: bool,
    /// Ten don vi (truong) - rong neu khong gan.
    pub school_name: String,
    /// URL anh truong (local logo hoac URL ben ngoai) - rong neu khong co.
    pub school_logo: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Board {
    pub contest: Contest,
    pub k: i64,
    pub n: i64,
    pub server_now: i64,
    pub tasks: Vec<BoardTask>,
    pub rows: Vec<BoardRow>,
    pub pending_count: i64,
    pub tie_warning: bool,
    /// Dang trong ky dong bang (cong khai thay "?" xanh duong).
    pub frozen: bool,
    /// Nhan banner dong bang, vi du: BANG DIEM DANG DONG BANG - 60 phut cuoi.
    pub freeze_label: String,
    /// user_id cua thi sinh dang xem bang (null khi chua dang nhap) - dung de to vang dong (Ban).
    pub current_user_id: Option<i64>,
}

/// Su kien day qua WebSocket moi khi bai thay doi trang thai.
#[derive(Debug, Clone, Serialize)]
pub struct WsEvent {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub submission_id: i64,
    pub user_id: i64,
    pub task_id: i64,
    pub status: String,
    pub score: f64,
    pub done: i64,
    pub total: i64,
    /// true = ket qua bi an vi dang dong bang (chi admin ?judge=1 xem duoc that).
    pub hidden: bool,
}

// ---------------------------------------------------------------------------
// Nhieu Sample DMOJ (input / output / note rieng cho tung cum)
// ---------------------------------------------------------------------------

/// Mot cum Sample tren de bai (dang DMOJ - moi cum mot note rieng).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SampleEntry {
    pub input: String,
    pub output: String,
    #[serde(default)]
    pub note: String,
}

/// Doc danh sach Sample tu samples_json; neu rong / loi JSON ma bai cu co
/// sample_input / sample_output thi tra ve dung 1 cum fallback.
pub fn parse_samples(
    samples_json: &str,
    sample_input: &Option<String>,
    sample_output: &Option<String>,
) -> Vec<SampleEntry> {
    let trimmed = samples_json.trim();
    if !trimmed.is_empty() {
        if let Ok(list) = serde_json::from_str::<Vec<SampleEntry>>(trimmed) {
            if !list.is_empty() {
                return list;
            }
        }
    }
    let si = sample_input.clone().unwrap_or_default();
    let so = sample_output.clone().unwrap_or_default();
    if si.is_empty() && so.is_empty() {
        return Vec::new();
    }
    vec![SampleEntry {
        input: si,
        output: so,
        note: String::new(),
    }]
}

#[cfg(test)]
mod sample_tests {
    use super::*;

    #[test]
    fn samples_json_preferred_over_legacy_columns() {
        let json = r#"[{"input":"1 2","output":"3","note":"tong"},{"input":"2","output":"2","note":""}]"#;
        let list = parse_samples(json, &Some("OLD".into()), &Some("OLD2".into()));
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].note, "tong");
        assert_eq!(list[0].input, "1 2");
    }

    #[test]
    fn legacy_fallback_when_samples_json_empty() {
        let list = parse_samples("", &Some("3\n1 2 3".into()), &Some("6".into()));
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].input, "3\n1 2 3");
        assert_eq!(list[0].output, "6");
        assert_eq!(list[0].note, "");
    }

    #[test]
    fn empty_everything_gives_no_samples() {
        assert!(parse_samples("", &None, &None).is_empty());
        assert!(parse_samples("", &Some(String::new()), &None).is_empty());
        // JSON hong -> fallback
        assert_eq!(parse_samples("{not json", &Some("a".into()), &None).len(), 1);
        // Mang rong -> fallback
        assert_eq!(parse_samples("[]", &Some("a".into()), &Some("b".into())).len(), 1);
    }

    #[test]
    fn note_defaults_when_missing() {
        let list = parse_samples(r#"[{"input":"x","output":"y"}]"#, &None, &None);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].note, "");
    }
}

/// Chuyen Task thanh JSON cho API: giu toan bo field + them `samples`
/// (fallback tu sample_input/sample_output neu samples_json rong).
pub fn task_json(t: &Task) -> serde_json::Value {
    let mut v = serde_json::to_value(t).unwrap_or(serde_json::Value::Null);
    if let serde_json::Value::Object(m) = &mut v {
        let samples = parse_samples(&t.samples_json, &t.sample_input, &t.sample_output);
        m.insert("samples".into(), serde_json::to_value(&samples).unwrap_or_default());
    }
    v
}

/// Ty trong diem tung Subtask cua cac bai (chi bai scoring_mode=subtask
/// co testcases gan subtask_weight > 0). Dung khi constraints_text trong
/// de hien thi danh sach phan bo diem tu dong.
pub async fn subtask_weights(
    pool: &sqlx::SqlitePool,
) -> anyhow::Result<std::collections::HashMap<i64, Vec<serde_json::Value>>> {
    let rows = sqlx::query(
        "SELECT task_id, subtask, MAX(subtask_weight) AS w FROM testcases \
         WHERE subtask_weight > 0 GROUP BY task_id, subtask ORDER BY task_id, subtask",
    )
    .fetch_all(pool)
    .await?;
    let mut out: std::collections::HashMap<i64, Vec<serde_json::Value>> =
        std::collections::HashMap::new();
    for r in rows {
        let tid: i64 = r.try_get("task_id")?;
        let st: i64 = r.try_get("subtask")?;
        let w: f64 = r.try_get("w")?;
        out.entry(tid)
            .or_default()
            .push(serde_json::json!({ "subtask": st, "weight": w }));
    }
    Ok(out)
}
