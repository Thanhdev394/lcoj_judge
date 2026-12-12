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
}
