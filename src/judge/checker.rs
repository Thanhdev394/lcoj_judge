//! Cac bo cham:
//! - Token Checker (bo qua khoang trang thua, tu bo UTF-8 BOM)
//! - Float Checker (sai so tuyet doi/tuong doi chuan ICPC theo gia tri ky vong, bao ve so nguyen > 2^53)
//! - Lines Checker (so sanh tung dong, giu khoang trang noi bo, bo khoang trang cuoi dong & dong trong cuoi tep)
//! - IgnoreCase Checker (so sanh token khong phan biet hoa/thuong, phu hop YES/NO)
//! - Custom Checker C++ (testlib.h): checker <input> <user_output> <answer>

use crate::sandbox::{RunOutcome, RunVerdict};

/// Gioi han bo nho cho custom checker (512 MB) de tranh checker loi lam het RAM may chu.
const CHECKER_MEMORY_LIMIT_KB: u64 = 524_288;
/// Gioi han output cua custom checker (16 MB).
const CHECKER_MAX_OUTPUT_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckerKind {
    Token,
    Float,
    Lines,
    IgnoreCase,
}

impl CheckerKind {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "float" => CheckerKind::Float,
            "lines" | "line" => CheckerKind::Lines,
            "icase" | "ignore_case" | "yesno" => CheckerKind::IgnoreCase,
            _ => CheckerKind::Token,
        }
    }

    /// Xac dinh bo cham san co tu `(checker_lang, checker)` cua Task.
    pub fn resolve(checker_lang: &str, checker: &str) -> Self {
        match checker_lang.trim().to_ascii_lowercase().as_str() {
            "lines" | "line" => CheckerKind::Lines,
            "icase" | "ignore_case" | "yesno" => CheckerKind::IgnoreCase,
            _ => Self::parse(checker),
        }
    }
}

/// Bo UTF-8 BOM (`EF BB BF`) dau tep neu co (hay gap o tep `.out` luu tu Notepad tren Windows).
pub fn strip_utf8_bom(b: &[u8]) -> &[u8] {
    b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b)
}

fn tokens(b: &[u8]) -> impl Iterator<Item = &[u8]> {
    strip_utf8_bom(b)
        .split(|c| c.is_ascii_whitespace())
        .filter(|t| !t.is_empty())
}

fn show(t: &[u8]) -> String {
    let s = String::from_utf8_lossy(t);
    if s.chars().count() > 40 {
        let cut: String = s.chars().take(40).collect();
        format!("{cut}...")
    } else {
        s.into_owned()
    }
}

/// So sanh theo tung token, bo qua moi loai khoang trang, dong trong thua va UTF-8 BOM.
pub fn token_check(expected: &[u8], actual: &[u8]) -> Result<(), String> {
    compare(expected, actual, |e, a| {
        if e == a {
            Ok(())
        } else {
            Err(format!("expected '{}', got '{}'", show(e), show(a)))
        }
    })
}

/// So sanh theo tung token khong phan biet chu hoa/thuong ASCII (vd YES/Yes/yes).
pub fn icase_check(expected: &[u8], actual: &[u8]) -> Result<(), String> {
    compare(expected, actual, |e, a| {
        if e.eq_ignore_ascii_case(a) {
            Ok(())
        } else {
            Err(format!("expected '{}', got '{}'", show(e), show(a)))
        }
    })
}

fn trim_line_end(line: &[u8]) -> &[u8] {
    let mut end = line.len();
    while end > 0 && matches!(line[end - 1], b' ' | b'\t' | b'\r') {
        end -= 1;
    }
    &line[..end]
}

fn normalized_lines(b: &[u8]) -> Vec<&[u8]> {
    let stripped = strip_utf8_bom(b);
    let mut lines: Vec<&[u8]> = stripped.split(|&c| c == b'\n').map(trim_line_end).collect();
    while lines.last().map(|l| l.is_empty()).unwrap_or(false) {
        lines.pop();
    }
    lines
}

/// So sanh tung dong: giu nguyen khoang trang dau/giua dong va cau truc xuong dong;
/// bo khoang trang/CR cuoi dong va cac dong trong thua o cuoi tep (chuan Themis/ICPC).
pub fn lines_check(expected: &[u8], actual: &[u8]) -> Result<(), String> {
    let el = normalized_lines(expected);
    let al = normalized_lines(actual);
    let common = el.len().min(al.len());
    for i in 0..common {
        if el[i] != al[i] {
            return Err(format!(
                "line {}: expected '{}', got '{}'",
                i + 1,
                show(el[i]),
                show(al[i])
            ));
        }
    }
    if el.len() > al.len() {
        return Err(format!("output too short: missing line {}", common + 1));
    }
    if al.len() > el.len() {
        return Err(format!("output too long: extra line {}", common + 1));
    }
    Ok(())
}

fn is_plain_integer_str(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    let rest = if bytes[0] == b'-' || bytes[0] == b'+' {
        &bytes[1..]
    } else {
        bytes
    };
    !rest.is_empty() && rest.iter().all(|b| b.is_ascii_digit())
}

/// So sanh so thuc voi sai so `eps` theo chuan Codeforces/ICPC:
///   |expected - actual| <= eps * max(1.0, |expected|)
/// - Tu choi NaN/Inf trong ket qua thi sinh khi dap an la so huu han.
/// - Dung hieu so nguyen 128-bit khi hai token la so nguyen > 2^53 de tranh mat do chinh xac f64.
/// - Token khong phai so thi so sanh chinh xac.
pub fn float_check(expected: &[u8], actual: &[u8], eps: f64) -> Result<(), String> {
    let eps = if eps.is_finite() && eps >= 0.0 { eps } else { 0.0 };
    compare(expected, actual, |e, a| {
        if e == a {
            return Ok(());
        }
        let Ok(se) = std::str::from_utf8(e) else {
            return Err(format!("expected '{}', got '{}'", show(e), show(a)));
        };
        let Ok(sa) = std::str::from_utf8(a) else {
            return Err(format!("expected '{}', got '{}'", show(e), show(a)));
        };
        // Bao ve truong hop hai so nguyen rat lon (> 2^53) bi lam tron giong nhau trong f64.
        if is_plain_integer_str(se) && is_plain_integer_str(sa) {
            if let (Ok(xe), Ok(xa)) = (se.parse::<i128>(), sa.parse::<i128>()) {
                if xe == xa {
                    return Ok(());
                }
                if xe.unsigned_abs() > (1u128 << 53) || xa.unsigned_abs() > (1u128 << 53) {
                    let diff = xe.abs_diff(xa) as f64;
                    let tol = eps * (xe as f64).abs().max(1.0);
                    if diff <= tol {
                        return Ok(());
                    }
                    return Err(format!(
                        "expected '{}', got '{}' (diff={diff:.3e}, tol={tol:.3e})",
                        show(e),
                        show(a)
                    ));
                }
            }
        }
        match (se.parse::<f64>().ok(), sa.parse::<f64>().ok()) {
            (Some(x), Some(y)) if x.is_finite() && y.is_finite() => {
                let diff = (x - y).abs();
                let tol = eps * x.abs().max(1.0);
                if diff <= tol {
                    Ok(())
                } else {
                    Err(format!(
                        "expected '{}', got '{}' (diff={diff:.3e}, tol={tol:.3e})",
                        show(e),
                        show(a)
                    ))
                }
            }
            _ => Err(format!("expected '{}', got '{}'", show(e), show(a))),
        }
    })
}

fn compare(expected: &[u8], actual: &[u8], eq: impl Fn(&[u8], &[u8]) -> Result<(), String>) -> Result<(), String> {
    let mut ei = tokens(expected);
    let mut ai = tokens(actual);
    let mut pos = 0usize;
    loop {
        pos += 1;
        match (ei.next(), ai.next()) {
            (None, None) => return Ok(()),
            (Some(e), Some(a)) => {
                if let Err(detail) = eq(e, a) {
                    return Err(format!("token {pos}: {detail}"));
                }
            }
            (Some(_), None) => return Err(format!("output too short: missing token {pos}")),
            (None, Some(_)) => return Err(format!("output too long: extra token {pos}")),
        }
    }
}

pub fn check(kind: CheckerKind, eps: f64, expected: &[u8], actual: &[u8]) -> Result<(), String> {
    match kind {
        CheckerKind::Token => token_check(expected, actual),
        CheckerKind::Float => float_check(expected, actual, eps),
        CheckerKind::Lines => lines_check(expected, actual),
        CheckerKind::IgnoreCase => icase_check(expected, actual),
    }
}

// ---------------------------------------------------------------------------
// Custom Checker C++ (testlib.h): checker.exe <input> <user_output> <answer>
// ---------------------------------------------------------------------------

/// Ket qua sau khi goi checker custom.
#[derive(Debug, Clone)]
pub enum CheckerVerdict {
    /// Exit 0 (AC) hoac exit 7 voi diem phan (0..1 tren stderr).
    Accept { points: f64, message: String },
    /// Exit 1/2 = WA.
    Wa(String),
    /// Exit khac / signal / timeout / OOM / loi cau hinh = JE.
    Je(String),
}

/// Doc dong "points <x> [ghi chu]" tren stderr (testlib quitp).
pub fn parse_points(stderr: &str) -> Option<f64> {
    for line in stderr.lines() {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("points ") {
            if let Some(tok) = rest.split_whitespace().next() {
                if let Ok(v) = tok.parse::<f64>() {
                    if v.is_finite() {
                        return Some(v);
                    }
                }
            }
        }
    }
    None
}

/// Trich xuat thong diep bo sung tu dong "points <x> <comment>" (neu co).
fn extract_points_note(stderr: &str) -> String {
    for line in stderr.lines() {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("points ") {
            let trimmed = rest.trim_start();
            if let Some(pos) = trimmed.find(char::is_whitespace) {
                let note = trimmed[pos..].trim();
                if !note.is_empty() {
                    return truncate_msg(note);
                }
            }
        }
    }
    String::new()
}

/// Dinh dang exit code cua checker testlib:
/// 0 = AC, 1/2 = WA, 7 = lay diem tu dong "points <x>" tren stderr, khac = JE.
pub fn map_checker_exit(exit_code: Option<i32>, signal: Option<i32>, stderr: &str) -> CheckerVerdict {
    let msg = truncate_msg(stderr);
    match exit_code {
        Some(0) => CheckerVerdict::Accept { points: 1.0, message: String::new() },
        Some(1) | Some(2) => CheckerVerdict::Wa(msg),
        Some(7) => match parse_points(stderr) {
            Some(p) if (0.0..=1.0).contains(&p) => CheckerVerdict::Accept {
                points: p,
                message: extract_points_note(stderr),
            },
            Some(p) => CheckerVerdict::Je(format!("checker points ngoai [0,1]: {p}")),
            None => CheckerVerdict::Je("checker exit 7 nhung khong doc duoc dong 'points <x>' tren stderr".to_string()),
        },
        other => CheckerVerdict::Je(format!("checker loi: exit={other:?} signal={signal:?}. {msg}")),
    }
}

/// Phan loai ket qua chay custom checker co xet den trang thai sandbox (TLE/MLE/OLE -> JE).
/// Tranh loi tren Windows khi TerminateJobObject(..., 1) khien checker TLE bi danh nham thanh WA.
pub fn map_checker_outcome(outcome: &RunOutcome, stderr: &str) -> CheckerVerdict {
    match outcome.verdict {
        RunVerdict::TimeLimit => CheckerVerdict::Je(format!("checker time limit exceeded ({} ms)", outcome.time_ms)),
        RunVerdict::MemoryLimit => {
            CheckerVerdict::Je(format!("checker memory limit exceeded ({} KB)", outcome.memory_kb))
        }
        RunVerdict::OutputLimit => CheckerVerdict::Je("checker output limit exceeded".to_string()),
        RunVerdict::Ok | RunVerdict::RuntimeError => map_checker_exit(outcome.exit_code, outcome.signal, stderr),
    }
}

fn truncate_msg(s: &str) -> String {
    let t: String = s.chars().take(400).collect();
    t.trim().to_string()
}

/// Chay checker custom tren bo input/output/answer da ghi san va don dep thu muc ngay sau khi xong.
pub async fn run_custom_checker(
    cfg: &crate::config::Config,
    prog: &super::compiler::Program,
    dir: &std::path::Path,
    input: &[u8],
    output: &[u8],
    expected: &[u8],
) -> Result<CheckerVerdict, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create checker dir: {e}"))?;
    let in_p = dir.join("input.txt");
    let out_p = dir.join("output.txt");
    let ans_p = dir.join("answer.txt");
    if let Err(e) = std::fs::write(&in_p, input)
        .and_then(|_| std::fs::write(&out_p, output))
        .and_then(|_| std::fs::write(&ans_p, expected))
    {
        let _ = std::fs::remove_dir_all(dir);
        return Err(format!("cannot write checker files: {e}"));
    }
    let err_p = dir.join("checker_stderr.txt");
    let spec = crate::sandbox::RunSpec {
        program: prog.program.clone(),
        args: vec![
            "input.txt".to_string(),
            "output.txt".to_string(),
            "answer.txt".to_string(),
        ],
        cwd: dir.to_path_buf(),
        stdin_path: None,
        stdout_path: dir.join("checker_stdout.txt"),
        stderr_path: err_p.clone(),
        time_limit_ms: 10_000,
        wall_limit_ms: 15_000,
        memory_limit_kb: CHECKER_MEMORY_LIMIT_KB,
        max_output_bytes: CHECKER_MAX_OUTPUT_BYTES,
        watch_output_paths: vec![],
        env: vec![],
        scrub_lcoj_env: true,
    };
    let outcome_res = crate::sandbox::run(spec).await;
    let stderr = String::from_utf8_lossy(&super::compiler::read_capped(&err_p, 8192)).into_owned();
    let _ = std::fs::remove_dir_all(dir);
    let outcome = outcome_res.map_err(|e| format!("cannot run checker: {e}"))?;
    let _ = cfg;
    Ok(map_checker_outcome(&outcome, &stderr))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_ignores_whitespace_and_utf8_bom() {
        assert!(token_check(b"1 2 3\n", b"  1\n2\r\n3  \n\n").is_ok());
        assert!(token_check(b"\xef\xbb\xbf42\n", b"42\n").is_ok());
        assert!(token_check(b"1 2 3", b"1 2").is_err());
        assert!(token_check(b"1 2", b"1 2 3").is_err());
        assert!(token_check(b"1 2", b"1 3").is_err());
    }

    #[test]
    fn float_tolerance_and_edge_cases() {
        assert!(float_check(b"3.1415926", b"3.1415927", 1e-6).is_ok());
        assert!(float_check(b"3.14", b"3.15", 1e-6).is_err());
        assert!(float_check(b"abc 1.0", b"abc 1", 1e-6).is_ok());
        assert!(float_check(b"abc", b"abd", 1e-6).is_err());
        // Sai so tuong doi tinh theo expected (1.0), KHONG tinh theo actual (2.0).
        assert!(float_check(b"1.0", b"2.0", 0.5).is_err());
        // Tu choi NaN / Inf trong ket qua thi sinh.
        assert!(float_check(b"1.0", b"NaN", 1e-6).is_err());
        assert!(float_check(b"1.0", b"inf", 1e-6).is_err());
        assert!(float_check(b"0.0", b"-0.0", 1e-9).is_ok());
        // So nguyen > 2^53 khong bi lam tron f64 khi eps=0.
        assert!(float_check(b"1000000000000000001", b"1000000000000000002", 0.0).is_err());
        assert!(float_check(b"1000000000000000001", b"1000000000000000001", 0.0).is_ok());
        // UTF-8 BOM tren dap an.
        assert!(float_check(b"\xef\xbb\xbf3.1415926\n", b"3.1415927\n", 1e-6).is_ok());
    }

    #[test]
    fn lines_and_icase_checkers() {
        // Lines: bo khoang trang cuoi dong, bo dong trong cuoi tep, nhung giu xuong dong & khoang trang giua.
        assert!(lines_check(b"a  b\nc d\n", b"a  b   \r\nc d\t\n\n\n").is_ok());
        assert!(lines_check(b"a  b\n", b"a b\n").is_err());
        assert!(lines_check(b"1 2\n3 4\n", b"1 2 3 4\n").is_err());
        assert!(lines_check(b"\xef\xbb\xbfhello\n", b"hello\r\n").is_ok());
        // IgnoreCase: YES/NO khong phan biet hoa thuong.
        assert!(icase_check(b"YES\nNO\n", b"Yes  no\n").is_ok());
        assert!(icase_check(b"YES", b"NO").is_err());
    }

    #[test]
    fn parse_points_line_and_comment() {
        assert_eq!(parse_points("points 0.5\n"), Some(0.5));
        assert_eq!(parse_points("points 0.75 half ok\n"), Some(0.75));
        assert_eq!(parse_points("loi\npoints 1.0"), Some(1.0));
        assert_eq!(parse_points("points NaN"), None);
        assert_eq!(parse_points("points inf"), None);
        assert_eq!(parse_points("khong co diem"), None);
    }

    #[test]
    fn map_checker_exit_codes() {
        // 0 = AC.
        match map_checker_exit(Some(0), None, "") {
            CheckerVerdict::Accept { points, .. } => assert_eq!(points, 1.0),
            other => panic!("expected accept, got {other:?}"),
        }
        // 1/2 = WA.
        assert!(matches!(map_checker_exit(Some(1), None, "sai"), CheckerVerdict::Wa(_)));
        assert!(matches!(map_checker_exit(Some(2), None, "sai"), CheckerVerdict::Wa(_)));
        // 7 = diem phan tu stderr (co ca ghi chu).
        match map_checker_exit(Some(7), None, "points 0.25 1/4 cap dung\n") {
            CheckerVerdict::Accept { points, message } => {
                assert!((points - 0.25).abs() < 1e-9);
                assert_eq!(message, "1/4 cap dung");
            }
            other => panic!("expected partial accept, got {other:?}"),
        }
        // 7 khong doc duoc diem = JE.
        assert!(matches!(map_checker_exit(Some(7), None, "khong ro"), CheckerVerdict::Je(_)));
        // Diem ngoai [0,1] = JE.
        assert!(matches!(map_checker_exit(Some(7), None, "points 2.0"), CheckerVerdict::Je(_)));
        // Exit khac / signal = JE.
        assert!(matches!(map_checker_exit(Some(3), None, "boom"), CheckerVerdict::Je(_)));
        assert!(matches!(map_checker_exit(None, Some(9), "segfault"), CheckerVerdict::Je(_)));
    }

    #[test]
    fn map_checker_outcome_treats_tle_mle_ole_as_je_even_with_exit_1() {
        // Mo phong Windows TerminateJobObject(job, 1) khi checker TLE -> phai la JE, khong phai WA!
        let tle = RunOutcome {
            verdict: RunVerdict::TimeLimit,
            exit_code: Some(1),
            signal: None,
            time_ms: 10_001,
            memory_kb: 1000,
            diagnostic: String::new(),
        };
        assert!(matches!(map_checker_outcome(&tle, ""), CheckerVerdict::Je(_)));
        let mle = RunOutcome {
            verdict: RunVerdict::MemoryLimit,
            exit_code: Some(1),
            signal: None,
            time_ms: 100,
            memory_kb: 600_000,
            diagnostic: String::new(),
        };
        assert!(matches!(map_checker_outcome(&mle, ""), CheckerVerdict::Je(_)));
    }
}
