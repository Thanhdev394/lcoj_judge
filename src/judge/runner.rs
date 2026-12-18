//! Chay mot test trong sandbox, nhan dien Auto-IO (ho tro ca macro `#define TASK`),
//! xu ly ten tep khong phan biet hoa/thuong tren Linux, doc output gioi han (OLE) va phan loai ket qua.

use std::path::{Path, PathBuf};

use crate::sandbox::{self, RunSpec, RunVerdict};

use super::compiler::{read_capped, truncate_text, Lang, Program};

// ---------------------------------------------------------------------------
// Nhan dien che do Nhap/Xuat (Auto / Stdio / File)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct IoPlan {
    pub use_files: bool,
    pub input_file: String,
    pub output_file: String,
    /// Cac bien the chu hoa/thuong cua `input_file` xuat hien trong ma nguon (ho tro Linux case-sensitive).
    pub input_aliases: Vec<String>,
}

impl IoPlan {
    pub fn label(&self) -> &'static str {
        if self.use_files {
            "file"
        } else {
            "stdio"
        }
    }
}

fn safe_file_name(name: &str, fallback: &str) -> String {
    let n = Path::new(name.trim())
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    if n.is_empty() {
        fallback.to_string()
    } else {
        n
    }
}

/// Bo chu thich (va giu nguyen chuoi ky tu) de viec quet lenh mo tep khong bi danh lua boi code da comment.
/// Ho tro dau phan cach chu so C++14 (`1'000'000`), raw string `R"d(...)d"` va triple-quoted string Python.
pub fn strip_comments(src: &str, lang: Lang) -> String {
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match lang {
            Lang::Cpp if c == '/' && next == Some('/') => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            Lang::Cpp if c == '/' && next == Some('*') => {
                i += 2;
                while i < chars.len() && !(chars[i] == '*' && chars.get(i + 1) == Some(&'/')) {
                    i += 1;
                }
                i = (i + 2).min(chars.len());
                out.push(' ');
            }
            // C++ raw string literal: R"delim(...)delim"
            Lang::Cpp if c == 'R' && next == Some('"') => {
                let start = i;
                i += 2;
                let delim_start = i;
                while i < chars.len() && chars[i] != '(' && chars[i] != '\n' && (i - delim_start) <= 16 {
                    i += 1;
                }
                if i < chars.len() && chars[i] == '(' {
                    let delim: String = chars[delim_start..i].iter().collect();
                    let closing: Vec<char> = format!("){delim}\"").chars().collect();
                    i += 1;
                    while i < chars.len() {
                        if i + closing.len() <= chars.len() && chars[i..i + closing.len()] == closing[..] {
                            i += closing.len();
                            break;
                        }
                        i += 1;
                    }
                    for ch in &chars[start..i] {
                        out.push(*ch);
                    }
                } else {
                    out.push('R');
                    i = start + 1;
                }
            }
            // C++14/17 digit separator: `1'000'000` (khong phai ky tu literal `'a'`).
            Lang::Cpp
                if c == '\''
                    && i > 0
                    && chars[i - 1].is_ascii_alphanumeric()
                    && next.map(|n| n.is_ascii_alphanumeric()).unwrap_or(false) =>
            {
                out.push(c);
                i += 1;
            }
            Lang::Python if c == '#' => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            // Python triple-quoted string `"""..."""` hoac `'''...'''` (thuong dung lam comment nhieu dong).
            Lang::Python
                if (c == '"' || c == '\'')
                    && next == Some(c)
                    && chars.get(i + 2).copied() == Some(c) =>
            {
                let quote = c;
                i += 3;
                // Bo qua noi dung docstring/block-comment nhieu dong thay vi de lot lenh open() ben trong.
                while i < chars.len() {
                    if chars[i] == '\\' && i + 1 < chars.len() {
                        i += 2;
                        continue;
                    }
                    if chars[i] == quote
                        && chars.get(i + 1).copied() == Some(quote)
                        && chars.get(i + 2).copied() == Some(quote)
                    {
                        i += 3;
                        break;
                    }
                    i += 1;
                }
                out.push(' ');
            }
            _ if c == '"' || c == '\'' => {
                let quote = c;
                out.push(c);
                i += 1;
                while i < chars.len() {
                    let d = chars[i];
                    out.push(d);
                    i += 1;
                    if d == '\\' && i < chars.len() {
                        out.push(chars[i]);
                        i += 1;
                    } else if d == quote || d == '\n' {
                        break;
                    }
                }
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// Trich xuat cac chuoi ky tu trong ma nguon (sau khi bo chu thich) de phat hien ten tep chinh xac.
fn extract_string_literals(cleaned: &str) -> Vec<String> {
    let chars: Vec<char> = cleaned.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' || c == '\'' {
            let quote = c;
            i += 1;
            let mut s = String::new();
            while i < chars.len() {
                let d = chars[i];
                i += 1;
                if d == '\\' && i < chars.len() {
                    s.push(chars[i]);
                    i += 1;
                } else if d == quote || d == '\n' {
                    break;
                } else {
                    s.push(d);
                }
            }
            if !s.is_empty() {
                out.push(s);
            }
        } else {
            i += 1;
        }
    }
    out
}

fn contains_quoted(low: &str, token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    let dq = format!("\"{token}\"");
    let sq = format!("'{token}'");
    low.contains(&dq) || low.contains(&sq)
}

/// Ma nguon co lenh mo tep gan voi ten tep vao/ra hay khong.
/// Ho tro ca dang truc tiep (`freopen("BAI1.INP", ...)`) lan dang macro/noi chuoi pho bien o VOI/HSG
/// (`#define TASK "BAI1"` + `freopen(TASK".inp", ...)` hoac `name + ".INP"`).
pub fn source_uses_files(source: &str, lang: Lang, input_file: &str, output_file: &str) -> bool {
    let cleaned = strip_comments(source, lang);
    let low = cleaned.to_ascii_lowercase();
    const KEYWORDS: [&str; 7] = ["freopen", "ifstream", "ofstream", "fstream", "open(", "assign(", "fopen"];
    if !KEYWORDS.iter().any(|k| low.contains(k)) {
        return false;
    }
    let targets: Vec<String> = [input_file, output_file]
        .iter()
        .map(|n| n.trim().to_ascii_lowercase())
        .filter(|n| !n.is_empty())
        .collect();
    if targets.iter().any(|n| low.contains(n)) {
        return true;
    }
    // Kiem tra mau tach stem + duoi tep: vd `#define TASK "BAI1"` + `TASK".inp"`.
    for target in &targets {
        if let Some((stem, ext)) = target.rsplit_once('.') {
            if !stem.is_empty() && !ext.is_empty() {
                let dot_ext = format!(".{ext}");
                if contains_quoted(&low, stem) && contains_quoted(&low, &dot_ext) {
                    return true;
                }
            }
        }
    }
    false
}

/// Thu thap cac bien the hoa/thuong cua `input_file` tu chuoi trong ma nguon (de tao symlink tren Linux).
fn collect_input_aliases(source: &str, lang: Lang, input_file: &str) -> Vec<String> {
    let mut aliases: Vec<String> = Vec::new();
    let mut push_alias = |cand: String| {
        if cand != input_file
            && !cand.is_empty()
            && !cand.contains('/')
            && !cand.contains('\\')
            && !aliases.contains(&cand)
        {
            aliases.push(cand);
        }
    };
    push_alias(input_file.to_ascii_lowercase());
    push_alias(input_file.to_ascii_uppercase());
    let cleaned = strip_comments(source, lang);
    let lits = extract_string_literals(&cleaned);
    for lit in &lits {
        if lit.eq_ignore_ascii_case(input_file) {
            push_alias(lit.clone());
        }
    }
    // Mau noi chuoi: `"Bai1"` + `".inp"` -> tao bien the `"Bai1.inp"`.
    if let Some((stem_want, ext_want)) = input_file.rsplit_once('.') {
        let dot_ext_want = format!(".{ext_want}");
        let stems: Vec<&String> = lits.iter().filter(|s| s.eq_ignore_ascii_case(stem_want)).collect();
        let exts: Vec<&String> = lits
            .iter()
            .filter(|s| s.eq_ignore_ascii_case(&dot_ext_want))
            .collect();
        for s in &stems {
            for e in &exts {
                push_alias(format!("{s}{e}"));
            }
        }
    }
    aliases
}

pub fn resolve_io(mode: &str, input_file: &str, output_file: &str, source: &str, lang: Lang) -> IoPlan {
    let input = safe_file_name(input_file, "INPUT.INP");
    let output = safe_file_name(output_file, "OUTPUT.OUT");
    let use_files = match mode {
        "file" => true,
        "stdio" => false,
        _ => source_uses_files(source, lang, &input, &output),
    };
    let input_aliases = if use_files {
        collect_input_aliases(source, lang, &input)
    } else {
        vec![]
    };
    IoPlan {
        use_files,
        input_file: input,
        output_file: output,
        input_aliases,
    }
}

// ---------------------------------------------------------------------------
// Chay mot test
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct CaseRun {
    pub verdict: RunVerdict,
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    pub time_ms: u64,
    pub memory_kb: u64,
    pub output: Vec<u8>,
    pub stderr: String,
    /// Chan doan chi tiet tu sandbox (ten tin hieu, loi NTSTATUS, ly do MLE/OLE).
    pub diagnostic: String,
}

/// Tim tep output trong `case_dir`: uu tien dung ten `expected_name`, neu khong thay
/// thi tim tep khop khong phan biet hoa/thuong (dam bao nhat quan giua Linux va Windows).
fn find_output_file(case_dir: &Path, expected_name: &str) -> Option<PathBuf> {
    let exact = case_dir.join(expected_name);
    if exact.is_file() {
        return Some(exact);
    }
    let rd = std::fs::read_dir(case_dir).ok()?;
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
            if name.eq_ignore_ascii_case(expected_name) {
                return Some(p);
            }
        }
    }
    None
}

fn execute_case_blocking(
    prog: &Program,
    io: &IoPlan,
    input: &[u8],
    time_limit_ms: u64,
    memory_limit_kb: u64,
    max_output_bytes: u64,
    case_dir: &Path,
) -> Result<CaseRun, String> {
    // Doc toi da max_output_bytes (mac dinh 64 MB) - vuot qua thi danh OLE, khong nap vao RAM.
    std::fs::create_dir_all(case_dir).map_err(|e| format!("cannot create case dir: {e}"))?;
    let stdout_path = case_dir.join("__stdout.txt");
    let stderr_path = case_dir.join("__stderr.txt");
    let mut watch_output_paths: Vec<PathBuf> = Vec::new();
    let stdin_path = if io.use_files {
        let primary = case_dir.join(&io.input_file);
        std::fs::write(&primary, input).map_err(|e| format!("cannot write input file: {e}"))?;
        // Tren he tep phan biet hoa/thuong (Unix/Linux), tao symlink cho cac bien the hoa/thuong
        // de code viet `freopen("bai1.inp", ...)` chay nhat quan voi Windows.
        #[cfg(unix)]
        {
            for alias in &io.input_aliases {
                let ap = case_dir.join(alias);
                if !ap.exists() {
                    let _ = std::os::unix::fs::symlink(&io.input_file, &ap);
                }
            }
        }
        watch_output_paths.push(case_dir.join(&io.output_file));
        #[cfg(unix)]
        {
            let low = io.output_file.to_ascii_lowercase();
            if low != io.output_file {
                watch_output_paths.push(case_dir.join(low));
            }
            let up = io.output_file.to_ascii_uppercase();
            if up != io.output_file {
                watch_output_paths.push(case_dir.join(up));
            }
        }
        None
    } else {
        let p = case_dir.join("__stdin.txt");
        std::fs::write(&p, input).map_err(|e| format!("cannot write stdin file: {e}"))?;
        Some(p)
    };
    let spec = RunSpec {
        program: prog.program.clone(),
        args: prog.args.clone(),
        cwd: case_dir.to_path_buf(),
        stdin_path,
        stdout_path: stdout_path.clone(),
        stderr_path: stderr_path.clone(),
        time_limit_ms,
        wall_limit_ms: time_limit_ms.saturating_mul(2).saturating_add(1000),
        memory_limit_kb,
        max_output_bytes,
        watch_output_paths,
        env: prog.env.clone(),
        scrub_lcoj_env: true,
    };
    let outcome = sandbox::run_blocking(&spec).map_err(|e| format!("cannot run program: {e}"))?;
    fn file_exceeds(p: &Path, cap: u64) -> bool {
        cap > 0 && std::fs::metadata(p).map(|m| m.len() > cap).unwrap_or(false)
    }
    let (mut output_limit, mut output);
    if io.use_files {
        if let Some(op) = find_output_file(case_dir, &io.output_file) {
            output_limit = file_exceeds(&op, max_output_bytes);
            output = read_capped(&op, max_output_bytes);
        } else {
            output_limit = false;
            output = Vec::new();
        }
        // File mode nhung khong ghi gi ra file -> doc stdout lam phuong an phu.
        if output.is_empty() && !output_limit {
            output_limit = file_exceeds(&stdout_path, max_output_bytes);
            output = read_capped(&stdout_path, max_output_bytes);
        }
    } else {
        output_limit = file_exceeds(&stdout_path, max_output_bytes);
        output = read_capped(&stdout_path, max_output_bytes);
    }
    let stderr = truncate_text(&String::from_utf8_lossy(&read_capped(&stderr_path, 4096)), 300);
    let _ = std::fs::remove_dir_all(case_dir);
    let mut verdict = outcome.verdict;
    if output_limit && verdict == RunVerdict::Ok {
        verdict = RunVerdict::OutputLimit;
    }
    // Chuong trinh bi tu choi cap phat bo nho thuong chet voi bad_alloc / MemoryError.
    if verdict == RunVerdict::RuntimeError && memory_limit_kb > 0 {
        let low = stderr.to_ascii_lowercase();
        if low.contains("bad_alloc")
            || low.contains("memoryerror")
            || low.contains("cannot allocate memory")
            || low.contains("out of memory")
        {
            verdict = RunVerdict::MemoryLimit;
        }
    }
    Ok(CaseRun {
        verdict,
        exit_code: outcome.exit_code,
        signal: outcome.signal,
        time_ms: outcome.time_ms,
        memory_kb: outcome.memory_kb,
        output,
        stderr,
        diagnostic: outcome.diagnostic,
    })
}

pub async fn execute_case(
    prog: &Program,
    io: &IoPlan,
    input: Vec<u8>,
    time_limit_ms: u64,
    memory_limit_kb: u64,
    max_output_bytes: u64,
    case_dir: PathBuf,
) -> Result<CaseRun, String> {
    let prog = prog.clone();
    let io = io.clone();
    tokio::task::spawn_blocking(move || {
        execute_case_blocking(
            &prog,
            &io,
            &input,
            time_limit_ms,
            memory_limit_kb,
            max_output_bytes,
            &case_dir,
        )
    })
    .await
    .map_err(|e| format!("join error: {e}"))?
}

pub fn verdict_code(v: RunVerdict) -> &'static str {
    match v {
        RunVerdict::Ok => "OK",
        RunVerdict::TimeLimit => "TLE",
        RunVerdict::MemoryLimit => "MLE",
        RunVerdict::RuntimeError => "RTE",
        RunVerdict::OutputLimit => "OLE",
    }
}

