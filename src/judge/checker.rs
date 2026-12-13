//! Cac bo cham: Token Checker (bo qua khoang trang thua) va Float Checker (sai so tuong doi/tuyet doi).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckerKind {
    Token,
    Float,
}

impl CheckerKind {
    pub fn parse(s: &str) -> Self {
        if s.eq_ignore_ascii_case("float") {
            CheckerKind::Float
        } else {
            CheckerKind::Token
        }
    }
}

fn tokens(b: &[u8]) -> impl Iterator<Item = &[u8]> {
    b.split(|c| c.is_ascii_whitespace()).filter(|t| !t.is_empty())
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

/// So sanh theo tung token, bo qua moi loai khoang trang va dong trong thua.
pub fn token_check(expected: &[u8], actual: &[u8]) -> Result<(), String> {
    compare(expected, actual, |e, a| e == a)
}

/// So sanh so thuc voi sai so `eps` (tuyet doi hoac tuong doi). Token khong phai so thi so sanh chinh xac.
pub fn float_check(expected: &[u8], actual: &[u8], eps: f64) -> Result<(), String> {
    compare(expected, actual, |e, a| {
        if e == a {
            return true;
        }
        let pe = std::str::from_utf8(e).ok().and_then(|s| s.parse::<f64>().ok());
        let pa = std::str::from_utf8(a).ok().and_then(|s| s.parse::<f64>().ok());
        match (pe, pa) {
            (Some(x), Some(y)) if x.is_finite() && y.is_finite() => {
                let diff = (x - y).abs();
                diff <= eps || diff <= eps * x.abs().max(y.abs())
            }
            _ => false,
        }
    })
}

fn compare(expected: &[u8], actual: &[u8], eq: impl Fn(&[u8], &[u8]) -> bool) -> Result<(), String> {
    let mut ei = tokens(expected);
    let mut ai = tokens(actual);
    let mut pos = 0usize;
    loop {
        pos += 1;
        match (ei.next(), ai.next()) {
            (None, None) => return Ok(()),
            (Some(e), Some(a)) => {
                if !eq(e, a) {
                    return Err(format!("token {pos}: expected '{}', got '{}'", show(e), show(a)));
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_ignores_whitespace() {
        assert!(token_check(b"1 2 3\n", b"  1\n2\r\n3  \n\n").is_ok());
        assert!(token_check(b"1 2 3", b"1 2").is_err());
        assert!(token_check(b"1 2", b"1 2 3").is_err());
        assert!(token_check(b"1 2", b"1 3").is_err());
    }

    #[test]
    fn float_tolerance() {
        assert!(float_check(b"3.1415926", b"3.1415927", 1e-6).is_ok());
        assert!(float_check(b"3.14", b"3.15", 1e-6).is_err());
        assert!(float_check(b"abc 1.0", b"abc 1", 1e-6).is_ok());
        assert!(float_check(b"abc", b"abd", 1e-6).is_err());
    }

    #[test]
    fn parse_points_line() {
        assert_eq!(parse_points("points 0.5\n"), Some(0.5));
        assert_eq!(parse_points("loi\npoints 1.0"), Some(1.0));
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
        // 7 = diem phan tu stderr.
        match map_checker_exit(Some(7), None, "points 0.25\n") {
            CheckerVerdict::Accept { points, .. } => assert!((points - 0.25).abs() < 1e-9),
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
    /// Exit khac / signal / loi cau hinh = JE.
    Je(String),
}

/// Doc dong "points <x>" tren stderr (testlib quitp).
pub fn parse_points(stderr: &str) -> Option<f64> {
    for line in stderr.lines() {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("points ") {
            if let Ok(v) = rest.trim().parse::<f64>() {
                return Some(v);
            }
        }
    }
    None
}

/// Dinh dang exit code cua checker testlib:
/// 0 = AC, 1/2 = WA, 7 = lay diem tu dong "points <x>" tren stderr, khac = JE.
pub fn map_checker_exit(exit_code: Option<i32>, signal: Option<i32>, stderr: &str) -> CheckerVerdict {
    let msg = truncate_msg(stderr);
    match exit_code {
        Some(0) => CheckerVerdict::Accept { points: 1.0, message: String::new() },
        Some(1) | Some(2) => CheckerVerdict::Wa(msg),
        Some(7) => match parse_points(stderr) {
            Some(p) if (0.0..=1.0).contains(&p) => CheckerVerdict::Accept { points: p, message: String::new() },
            Some(p) => CheckerVerdict::Je(format!("checker points ngoai [0,1]: {p}")),
            None => CheckerVerdict::Je("checker exit 7 nhung khong doc duoc dong 'points <x>' tren stderr".to_string()),
        },
        other => CheckerVerdict::Je(format!("checker loi: exit={other:?} signal={signal:?}. {msg}")),
    }
}

fn truncate_msg(s: &str) -> String {
    let t: String = s.chars().take(400).collect();
    t.trim().to_string()
}

/// Chay checker custom tren bo input/output/answer da ghi san.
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
    std::fs::write(&in_p, input).map_err(|e| format!("cannot write checker input: {e}"))?;
    std::fs::write(&out_p, output).map_err(|e| format!("cannot write checker output: {e}"))?;
    std::fs::write(&ans_p, expected).map_err(|e| format!("cannot write checker answer: {e}"))?;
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
        memory_limit_kb: 0,
    };
    let outcome = crate::sandbox::run(spec)
        .await
        .map_err(|e| format!("cannot run checker: {e}"))?;
    let stderr = String::from_utf8_lossy(&super::compiler::read_capped(&err_p, 8192)).into_owned();
    let _ = cfg;
    Ok(map_checker_exit(outcome.exit_code, outcome.signal, &stderr))
}
