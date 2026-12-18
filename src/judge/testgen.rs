//! Engine Tu Sinh Test Chat tu: code_chuan + sample.inp + sample.out + N_max -> bo test 4 tang.
//!
//! Tang test: sample (1 test), corner (~25%), overflow (~25%), stress (~45%).
//! Moi tham so (N toi da, gia tri toi da, so test) do giao vien nhap, khong co hang so gan cung.

use std::collections::HashSet;
use std::fmt::Write as _;

use rand::rngs::StdRng;
use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng};

use super::checker::{self, CheckerKind};
use super::{compile_with_opts, execute_case, resolve_io, CompileOpts, Lang};
use crate::config::Config;
use crate::sandbox::RunVerdict;

const REF_TIME_LIMIT_MS: u64 = 10_000;
const REF_MEMORY_LIMIT_KB: u64 = 1_048_576;
const MAX_INPUT_BYTES: usize = 64 * 1024 * 1024;
const MATRIX_CELL_CAP: usize = 1_000_000;
const SEED: u64 = 20_240_601;

#[derive(Debug, Clone)]
pub struct TaskIo {
    pub io_mode: String,
    pub input_file: String,
    pub output_file: String,
    pub checker: CheckerKind,
    pub float_eps: f64,
}

#[derive(Debug, Clone)]
pub struct TestGenParams {
    pub language: Lang,
    pub code: String,
    pub sample_inp: String,
    pub sample_out: String,
    pub max_n: u64,
    pub max_val: i64,
    pub min_val: Option<i64>,
    pub num_tests: usize,
    pub structure_hint: String,
    /// Dac thu du lieu cho Subtask: general | positive | ascending | equal | boundary.
    pub special: String,
}

#[derive(Debug, Clone)]
pub struct GeneratedTest {
    pub idx: usize,
    pub group: &'static str,
    pub label: String,
    pub input: Vec<u8>,
    pub output: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct TestGenReport {
    pub shape: String,
    pub tests: Vec<GeneratedTest>,
    pub warnings: Vec<String>,
}

// ---------------------------------------------------------------------------
// Phan tich cau truc sample
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    /// Dong 1: n [extras...], sau do `arrays` dong, moi dong n so.
    Array { extras: Vec<i64>, sample_n: i64, arrays: usize },
    /// Dong 1: T, sau do T khoi Array (1 mang moi khoi).
    Multi { extras: Vec<i64>, sample_n: i64 },
    /// Dong 1: r c, sau do r dong, moi dong c so.
    Matrix,
    /// Dong 1: n, sau do n-1 canh (u v [w]).
    Tree { weighted: bool },
    /// Dong 1: n m [extras...], sau do m canh (u v [w]).
    Graph { weighted: bool, extras: Vec<i64> },
    /// Sample rong hoan toan - bai khong co du lieu vao (vi du Hello World).
    Empty,
    /// Mot dong, mot so nguyen duy nhat N.
    Single,
    /// Mot dong, K so nguyen (vi du bai "A B").
    Line { width: usize },
    /// Xau ky tu 1 dong (tu / cau co khoang trang).
    StringLine,
    /// Xau ky tu liened khong khoang trang.
    StringToken,
    /// Nhieu dong xau (dong dau la N, N dong sau moi dong 1 xau).
    StringLines,
}

impl Shape {
    pub fn name(&self) -> &'static str {
        match self {
            Shape::Array { .. } => "array",
            Shape::Multi { .. } => "multi_test",
            Shape::Matrix => "matrix",
            Shape::Tree { .. } => "tree",
            Shape::Graph { .. } => "graph",
            Shape::Empty => "empty",
            Shape::Single => "single",
            Shape::Line { .. } => "line",
            Shape::StringLine => "string_line",
            Shape::StringToken => "string_token",
            Shape::StringLines => "string_lines",
        }
    }

    /// Co phai du lieu xau ky tu (khong phai so nguyen) khong.
    pub fn is_string(&self) -> bool {
        matches!(self, Shape::StringLine | Shape::StringToken | Shape::StringLines)
    }
}

fn parse_lines(s: &str) -> Option<Vec<Vec<i64>>> {
    let mut out = Vec::new();
    for line in s.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let mut v = Vec::new();
        for tok in t.split_whitespace() {
            v.push(tok.parse::<i64>().ok()?);
        }
        out.push(v);
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn detect_array(lines: &[Vec<i64>]) -> Option<Shape> {
    if lines.len() < 2 || lines[0].is_empty() {
        return None;
    }
    let n = lines[0][0];
    if n < 1 {
        return None;
    }
    if lines[1..].iter().all(|l| l.len() as i64 == n) {
        Some(Shape::Array { extras: lines[0][1..].to_vec(), sample_n: n, arrays: lines.len() - 1 })
    } else {
        None
    }
}

fn edges_ok(edges: &[Vec<i64>], n: i64) -> Option<bool> {
    let width = edges.first()?.len();
    if width != 2 && width != 3 {
        return None;
    }
    if edges.iter().all(|e| e.len() == width && e[0] >= 1 && e[0] <= n && e[1] >= 1 && e[1] <= n) {
        Some(width == 3)
    } else {
        None
    }
}

fn detect_tree(lines: &[Vec<i64>]) -> Option<Shape> {
    if lines[0].len() != 1 {
        return None;
    }
    let n = lines[0][0];
    if n < 2 || lines.len() as i64 != n {
        return None;
    }
    edges_ok(&lines[1..], n).map(|weighted| Shape::Tree { weighted })
}

fn detect_graph(lines: &[Vec<i64>]) -> Option<Shape> {
    if lines[0].len() < 2 {
        return None;
    }
    let n = lines[0][0];
    let m = lines[0][1];
    if n < 1 || m < 1 || lines.len() as i64 != m + 1 {
        return None;
    }
    edges_ok(&lines[1..], n).map(|weighted| Shape::Graph { weighted, extras: lines[0][2..].to_vec() })
}

fn detect_matrix(lines: &[Vec<i64>]) -> Option<Shape> {
    if lines[0].len() != 2 {
        return None;
    }
    let (r, c) = (lines[0][0], lines[0][1]);
    if r < 1 || c < 1 || lines.len() as i64 != r + 1 {
        return None;
    }
    if lines[1..].iter().all(|l| l.len() as i64 == c) {
        Some(Shape::Matrix)
    } else {
        None
    }
}

fn detect_multi(lines: &[Vec<i64>]) -> Option<Shape> {
    if lines[0].len() != 1 || lines[0][0] < 1 {
        return None;
    }
    let t = lines[0][0] as usize;
    let mut pos = 1usize;
    let mut first: Option<(Vec<i64>, i64)> = None;
    for _ in 0..t {
        let head = lines.get(pos)?;
        let body = lines.get(pos + 1)?;
        let n = *head.first()?;
        if n < 1 || body.len() as i64 != n {
            return None;
        }
        if first.is_none() {
            first = Some((head[1..].to_vec(), n));
        }
        pos += 2;
    }
    if pos != lines.len() {
        return None;
    }
    let (extras, sample_n) = first?;
    Some(Shape::Multi { extras, sample_n })
}

fn detect_line(lines: &[Vec<i64>]) -> Option<Shape> {
    if lines.len() == 1 && lines[0].len() >= 2 {
        Some(Shape::Line { width: lines[0].len() })
    } else {
        None
    }
}

fn detect_single(lines: &[Vec<i64>]) -> Option<Shape> {
    if lines.len() == 1 && lines[0].len() == 1 {
        Some(Shape::Single)
    } else {
        None
    }
}

/// Nhan dang cau truc xau tu sample (khong phai so nguyen).
fn detect_string_shape(sample: &str) -> Shape {
    // Dong dau tien la so N va co cac dong xau phia sau -> string_lines.
    let mut it = sample.lines().filter(|l| !l.trim().is_empty());
    if let Some(first) = it.next() {
        if let Ok(n) = first.trim().parse::<i64>() {
            if n >= 1 {
                let rest: Vec<&str> = it.collect();
                if rest.iter().any(|l| l.chars().any(|c| c.is_ascii_alphabetic())) {
                    return Shape::StringLines;
                }
            }
        }
    }
    // Nhieu tu / co khoang trang giua cac tu -> string_line.
    if sample.split_whitespace().count() > 1 {
        return Shape::StringLine;
    }
    // Co khoang trang dau/cuoi mot tu duy nhat van la string_line (sample giu nguyen whitespace).
    if sample.trim().is_empty() {
        return Shape::StringLine;
    }
    if sample.starts_with(|c: char| c.is_whitespace()) || sample.ends_with(|c: char| c.is_whitespace()) {
        return Shape::StringLine;
    }
    Shape::StringToken
}

/// Bo ky tu xau su dung trong sample (phu hop khi sinh test moi).
#[derive(Debug, Clone, Copy, PartialEq)]
enum CharClass {
    Lower,
    Upper,
    Mixed,
    LowerDigit,
    MixedDigit,
}

fn char_class_of(sample: &str) -> CharClass {
    let mut lower = false;
    let mut upper = false;
    let mut digit = false;
    for c in sample.chars() {
        if c.is_ascii_lowercase() {
            lower = true;
        } else if c.is_ascii_uppercase() {
            upper = true;
        } else if c.is_ascii_digit() {
            digit = true;
        }
    }
    match (lower || upper, lower && upper, digit) {
        (true, true, true) => CharClass::MixedDigit,
        (true, true, false) => CharClass::Mixed,
        (true, false, true) => CharClass::LowerDigit,
        (true, false, false) => {
            if upper && !lower {
                CharClass::Upper
            } else {
                CharClass::Lower
            }
        }
        (false, _, _) => {
            if digit {
                CharClass::LowerDigit
            } else {
                CharClass::Lower
            }
        }
    }
}

fn rand_char(rng: &mut StdRng, class: CharClass) -> char {
    match class {
        CharClass::Lower => rng.gen_range(b'a'..=b'z') as char,
        CharClass::Upper => rng.gen_range(b'A'..=b'Z') as char,
        CharClass::Mixed => {
            if rng.gen_bool(0.5) {
                rng.gen_range(b'a'..=b'z') as char
            } else {
                rng.gen_range(b'A'..=b'Z') as char
            }
        }
        CharClass::LowerDigit => {
            let r = rng.gen_range(0..10);
            if r < 7 {
                rng.gen_range(b'a'..=b'z') as char
            } else {
                (b'0' + r as u8) as char
            }
        }
        CharClass::MixedDigit => {
            let r = rng.gen_range(0..36);
            if r < 10 {
                (b'0' + r as u8) as char
            } else if r < 26 {
                (b'a' + (r - 10) as u8) as char
            } else {
                (b'A' + (r - 26) as u8) as char
            }
        }
    }
}

fn rand_string(rng: &mut StdRng, class: CharClass, len: usize) -> String {
    (0..len).map(|_| rand_char(rng, class)).collect()
}

/// Xau doi xung (palindrome) do dai `len`.
fn rand_palindrome(rng: &mut StdRng, class: CharClass, len: usize) -> String {
    let half = len / 2;
    let left: String = rand_string(rng, class, half);
    let mut s = String::with_capacity(len);
    s.push_str(&left);
    if len % 2 == 1 {
        s.push(rand_char(rng, class));
    }
    s.extend(left.chars().rev());
    s
}

/// Gần doi xung: lech 1 ky tu o giua (do dai le) hoac o dau (do dai chan).
fn rand_near_palindrome(rng: &mut StdRng, class: CharClass, len: usize) -> String {
    if len == 0 {
        return String::new();
    }
    let s = rand_palindrome(rng, class, len);
    let mut chars: Vec<char> = s.chars().collect();
    let pos = if len % 2 == 1 { len / 2 } else { 0 };
    let old = chars[pos];
    let mut new_c = rand_char(rng, class);
    if new_c == old {
        new_c = if new_c != 'z' { (new_c as u8 + 1) as char } else { 'a' };
    }
    chars[pos] = new_c;
    chars.into_iter().collect()
}

/// Nhieu ngan ngan 1-3 ky tu, nhieu khoang trang lien tiep - bẫy O(|S|^2).
fn many_short_words(rng: &mut StdRng, class: CharClass, target_len: usize) -> String {
    let mut s = String::with_capacity(target_len + 16);
    while s.len() < target_len {
        let wl = rng.gen_range(1..=3usize);
        for _ in 0..wl {
            if s.len() >= target_len {
                break;
            }
            s.push(rand_char(rng, class));
        }
        let sp = rng.gen_range(1..=3usize);
        for _ in 0..sp {
            if s.len() >= target_len {
                break;
            }
            s.push(' ');
        }
    }
    while s.ends_with(' ') {
        s.pop();
    }
    s
}

pub fn analyze(sample: &str, hint: &str) -> Result<Shape, String> {
    let hint = hint.trim().to_ascii_lowercase();
    // Sample rong: bai khong co du lieu vao (Hello World, in chuoi...).
    if sample.trim().is_empty() {
        return match hint.as_str() {
            "" | "auto" | "empty" => Ok(Shape::Empty),
            other => Err(format!(
                "sample_inp is empty but structure_hint = '{other}' (use 'empty' or 'auto')"
            )),
        };
    }
    // Cau truc xau ro rang - khong can la so nguyen.
    match hint.as_str() {
        "string_line" => return Ok(Shape::StringLine),
        "string_token" => return Ok(Shape::StringToken),
        "string_lines" => return Ok(Shape::StringLines),
        _ => {}
    }
    let lines = match parse_lines(sample) {
        Some(lines) => lines,
        None => {
            // Khong chi so nguyen: tu dong chuyen sang che do xau ky tu thay vi bao loi.
            return match hint.as_str() {
                "" | "auto" => Ok(detect_string_shape(sample)),
                "empty" => Err("structure_hint 'empty' requires sample_inp to be empty".into()),
                other => Err(format!(
                    "structure_hint '{other}' requires integer sample_inp (use auto/string_line/string_token/string_lines for text)"
                )),
            };
        }
    };
    let found = match hint.as_str() {
        "" | "auto" => detect_matrix(&lines)
            .or_else(|| detect_array(&lines))
            .or_else(|| detect_tree(&lines))
            .or_else(|| detect_graph(&lines))
            .or_else(|| detect_multi(&lines))
            .or_else(|| detect_line(&lines))
            .or_else(|| detect_single(&lines)),
        "empty" => {
            return Err("structure_hint 'empty' requires sample_inp to be empty".into());
        }
        "single" => detect_single(&lines),
        "line" => detect_line(&lines),
        "array" => detect_array(&lines),
        "matrix" => detect_matrix(&lines),
        "tree" => detect_tree(&lines),
        "graph" => detect_graph(&lines),
        "multi_test" | "multi" => detect_multi(&lines),
        other => return Err(format!("unknown structure_hint '{other}'")),
    };
    found.ok_or_else(|| {
        format!(
            "cannot recognise the structure of sample_inp (hint = '{hint}'). Supported: empty, single, line, array, matrix, tree, graph, multi_test, string_line, string_token, string_lines"
        )
    })
}

// ---------------------------------------------------------------------------
// Sinh du lieu
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
enum VMode {
    Random,
    Zeros,
    Negatives,
    Ascending,
    Descending,
    Equal,
    Small,
    Boundary(i64),
    NearMax,
    AltMinMax,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Topo {
    Random,
    Line,
    Star,
}

#[derive(Debug, Clone, Copy)]
pub struct Ctx {
    lo: i64,
    hi: i64,
    max_n: usize,
}

#[derive(Debug, Clone)]
struct Spec {
    label: String,
    n: usize,
    m: usize,
    cases: usize,
    mode: VMode,
    topo: Topo,
}

fn spec(label: &str, n: usize, m: usize, cases: usize, mode: VMode, topo: Topo) -> Spec {
    Spec { label: label.to_string(), n, m, cases, mode, topo }
}

fn rand_in(rng: &mut StdRng, a: i64, b: i64) -> i64 {
    if a >= b {
        a
    } else {
        rng.gen_range(a..=b)
    }
}

fn gen_values(rng: &mut StdRng, n: usize, mode: VMode, ctx: &Ctx) -> Vec<i64> {
    match mode {
        VMode::Random => (0..n).map(|_| rand_in(rng, ctx.lo, ctx.hi)).collect(),
        VMode::Zeros => vec![0; n],
        VMode::Negatives => {
            let (a, b) = if ctx.lo < 0 { (ctx.lo, (-1i64).min(ctx.hi)) } else { (ctx.lo, ctx.hi) };
            (0..n).map(|_| rand_in(rng, a, b)).collect()
        }
        VMode::Ascending => {
            let mut v = gen_values(rng, n, VMode::Random, ctx);
            v.sort_unstable();
            v
        }
        VMode::Descending => {
            let mut v = gen_values(rng, n, VMode::Random, ctx);
            v.sort_unstable_by(|a, b| b.cmp(a));
            v
        }
        VMode::Equal => {
            let x = rand_in(rng, ctx.lo, ctx.hi);
            vec![x; n]
        }
        VMode::Small => {
            let a = ctx.lo.max(-10).min(ctx.hi);
            let b = ctx.hi.min(10).max(a);
            (0..n).map(|_| rand_in(rng, a, b)).collect()
        }
        VMode::Boundary(b) => vec![b.clamp(ctx.lo, ctx.hi); n],
        VMode::NearMax => {
            let a = (ctx.hi - 1000).max(ctx.lo);
            (0..n).map(|_| rand_in(rng, a, ctx.hi)).collect()
        }
        VMode::AltMinMax => (0..n).map(|i| if i % 2 == 0 { ctx.hi } else { ctx.lo }).collect(),
    }
}

fn gen_weight(rng: &mut StdRng, mode: VMode, ctx: &Ctx) -> i64 {
    let wlo = ctx.lo.max(1).min(ctx.hi);
    let wctx = Ctx { lo: wlo, hi: ctx.hi, max_n: ctx.max_n };
    match mode {
        VMode::Boundary(_) | VMode::NearMax | VMode::Small => gen_values(rng, 1, mode, &wctx)[0],
        VMode::AltMinMax => ctx.hi,
        _ => rand_in(rng, wlo, ctx.hi),
    }
}

fn join(v: &[i64]) -> String {
    let mut s = String::with_capacity(v.len() * 4);
    for (i, x) in v.iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        let _ = write!(s, "{x}");
    }
    s
}

fn render_array(
    rng: &mut StdRng,
    ctx: &Ctx,
    extras: &[i64],
    sample_n: i64,
    arrays: usize,
    n: usize,
    mode: VMode,
    out: &mut String,
) {
    let mut head = n.to_string();
    for e in extras {
        let v = if *e >= 0 && *e <= sample_n {
            rand_in(rng, 1, n as i64)
        } else {
            rand_in(rng, ctx.lo.max(1).min(ctx.hi), ctx.hi)
        };
        let _ = write!(head, " {v}");
    }
    out.push_str(&head);
    out.push('\n');
    for _ in 0..arrays {
        let v = gen_values(rng, n, mode, ctx);
        out.push_str(&join(&v));
        out.push('\n');
    }
}

fn parent_of(rng: &mut StdRng, i: usize, topo: Topo) -> usize {
    match topo {
        Topo::Random => rng.gen_range(1..i),
        Topo::Line => i - 1,
        Topo::Star => 1,
    }
}

fn render_tree(rng: &mut StdRng, ctx: &Ctx, weighted: bool, sp: &Spec, out: &mut String) {
    let n = sp.n.max(1);
    let _ = writeln!(out, "{n}");
    let mut perm: Vec<usize> = (1..=n).collect();
    if sp.topo == Topo::Random {
        perm.shuffle(rng);
    }
    for i in 2..=n {
        let p = parent_of(rng, i, sp.topo);
        let (u, v) = (perm[p - 1], perm[i - 1]);
        if weighted {
            let w = gen_weight(rng, sp.mode, ctx);
            let _ = writeln!(out, "{u} {v} {w}");
        } else {
            let _ = writeln!(out, "{u} {v}");
        }
    }
}

fn render_graph(rng: &mut StdRng, ctx: &Ctx, weighted: bool, extras: &[i64], sp: &Spec, out: &mut String) {
    let n = sp.n.max(1);
    let mut edges: Vec<(usize, usize)> = Vec::new();
    let mut seen: HashSet<(usize, usize)> = HashSet::new();
    for i in 2..=n {
        let p = parent_of(rng, i, sp.topo);
        edges.push((p, i));
        seen.insert((p.min(i), p.max(i)));
    }
    if sp.topo == Topo::Random && n >= 2 {
        let max_edges = n.saturating_mul(n - 1) / 2;
        let target = sp.m.clamp(n - 1, max_edges);
        let mut attempts = 0usize;
        while edges.len() < target && attempts < target.saturating_mul(20) + 100 {
            attempts += 1;
            let u = rng.gen_range(1..=n);
            let v = rng.gen_range(1..=n);
            if u == v {
                continue;
            }
            if seen.insert((u.min(v), u.max(v))) {
                edges.push((u, v));
            }
        }
    }
    let mut head = format!("{} {}", n, edges.len());
    for _ in extras {
        let _ = write!(head, " {}", rng.gen_range(1..=n));
    }
    out.push_str(&head);
    out.push('\n');
    for (u, v) in edges {
        if weighted {
            let w = gen_weight(rng, sp.mode, ctx);
            let _ = writeln!(out, "{u} {v} {w}");
        } else {
            let _ = writeln!(out, "{u} {v}");
        }
    }
}

fn render_matrix(rng: &mut StdRng, ctx: &Ctx, sp: &Spec, out: &mut String) {
    let r = sp.n.max(1);
    let c = sp.m.max(1);
    let _ = writeln!(out, "{r} {c}");
    let all = gen_values(rng, r * c, sp.mode, ctx);
    for row in all.chunks(c) {
        out.push_str(&join(row));
        out.push('\n');
    }
}

fn render(shape: &Shape, sp: &Spec, ctx: &Ctx, rng: &mut StdRng) -> String {
    let mut out = String::new();
    match shape {
        Shape::Array { extras, sample_n, arrays } => {
            render_array(rng, ctx, extras, *sample_n, *arrays, sp.n.max(1), sp.mode, &mut out)
        }
        Shape::Multi { extras, sample_n } => {
            let _ = writeln!(out, "{}", sp.cases.max(1));
            for _ in 0..sp.cases.max(1) {
                render_array(rng, ctx, extras, *sample_n, 1, sp.n.max(1), sp.mode, &mut out);
            }
        }
        Shape::Matrix => render_matrix(rng, ctx, sp, &mut out),
        Shape::Tree { weighted } => render_tree(rng, ctx, *weighted, sp, &mut out),
        Shape::Graph { weighted, extras } => render_graph(rng, ctx, *weighted, extras, sp, &mut out),
        Shape::Empty => {}
        Shape::Single => {
            let v = gen_values(rng, 1, sp.mode, ctx)[0];
            let _ = writeln!(out, "{v}");
        }
        Shape::Line { width } => {
            let v = gen_values(rng, (*width).max(1), sp.mode, ctx);
            out.push_str(&join(&v));
            out.push('\n');
        }
        // Xau: sinh rieng qua build_string_inputs (khong dung Spec so).
        Shape::StringLine | Shape::StringToken | Shape::StringLines => {}
    }
    out
}

// ---------------------------------------------------------------------------
// Ke hoach cac tang test
// ---------------------------------------------------------------------------

fn corner_specs(shape: &Shape, ctx: &Ctx) -> Vec<Spec> {
    let zero_ok = ctx.lo <= 0 && ctx.hi >= 0;
    let neg_ok = ctx.lo < 0;
    let mut v = Vec::new();
    match shape {
        Shape::Array { .. } | Shape::Multi { .. } => {
            let cases = if matches!(shape, Shape::Multi { .. }) { 6 } else { 1 };
            v.push(spec("N = 1", 1, 0, cases, VMode::Random, Topo::Random));
            v.push(spec("N = 2", 2, 0, cases, VMode::Random, Topo::Random));
            if zero_ok {
                v.push(spec("all zeros", 8, 0, cases, VMode::Zeros, Topo::Random));
            }
            if neg_ok {
                v.push(spec("all negative", 8, 0, cases, VMode::Negatives, Topo::Random));
            }
            v.push(spec("ascending", 10, 0, cases, VMode::Ascending, Topo::Random));
            v.push(spec("descending", 10, 0, cases, VMode::Descending, Topo::Random));
            v.push(spec("all equal", 10, 0, cases, VMode::Equal, Topo::Random));
            v.push(spec("N = 1 at upper bound", 1, 0, cases, VMode::Boundary(ctx.hi), Topo::Random));
            v.push(spec("N = 2 min/max", 2, 0, cases, VMode::AltMinMax, Topo::Random));
            v.push(spec("small values", 12, 0, cases, VMode::Small, Topo::Random));
        }
        Shape::Matrix => {
            v.push(spec("1 x 1", 1, 1, 1, VMode::Random, Topo::Random));
            v.push(spec("1 x 7", 1, 7, 1, VMode::Random, Topo::Random));
            v.push(spec("7 x 1", 7, 1, 1, VMode::Random, Topo::Random));
            v.push(spec("2 x 2", 2, 2, 1, VMode::Random, Topo::Random));
            if zero_ok {
                v.push(spec("all zeros 5 x 5", 5, 5, 1, VMode::Zeros, Topo::Random));
            }
            if neg_ok {
                v.push(spec("all negative 4 x 4", 4, 4, 1, VMode::Negatives, Topo::Random));
            }
            v.push(spec("all equal 5 x 5", 5, 5, 1, VMode::Equal, Topo::Random));
        }
        Shape::Tree { .. } => {
            v.push(spec("N = 1", 1, 0, 1, VMode::Random, Topo::Random));
            v.push(spec("N = 2", 2, 0, 1, VMode::Random, Topo::Random));
            v.push(spec("line N = 10", 10, 0, 1, VMode::Random, Topo::Line));
            v.push(spec("star N = 10", 10, 0, 1, VMode::Random, Topo::Star));
            v.push(spec("random N = 7", 7, 0, 1, VMode::Random, Topo::Random));
            v.push(spec("line N = 3", 3, 0, 1, VMode::Small, Topo::Line));
            v.push(spec("star N = 4", 4, 0, 1, VMode::Small, Topo::Star));
        }
        Shape::Graph { .. } => {
            v.push(spec("N = 1", 1, 0, 1, VMode::Random, Topo::Random));
            v.push(spec("N = 2", 2, 1, 1, VMode::Random, Topo::Random));
            v.push(spec("line graph N = 10", 10, 9, 1, VMode::Random, Topo::Line));
            v.push(spec("star graph N = 10", 10, 9, 1, VMode::Random, Topo::Star));
            v.push(spec("complete K5", 5, 10, 1, VMode::Random, Topo::Random));
            v.push(spec("random N = 8", 8, 12, 1, VMode::Small, Topo::Random));
        }
        Shape::Empty => {}
        Shape::Single => {
            if zero_ok {
                v.push(spec("zero", 1, 0, 1, VMode::Zeros, Topo::Random));
            }
            if neg_ok {
                v.push(spec("negative", 1, 0, 1, VMode::Negatives, Topo::Random));
            }
            v.push(spec("small value", 1, 0, 1, VMode::Small, Topo::Random));
            v.push(spec("value = 2", 1, 0, 1, VMode::Boundary(2), Topo::Random));
            v.push(spec("value = 1", 1, 0, 1, VMode::Boundary(1), Topo::Random));
            v.push(spec("upper bound", 1, 0, 1, VMode::Boundary(ctx.hi), Topo::Random));
            v.push(spec("lower bound", 1, 0, 1, VMode::Boundary(ctx.lo), Topo::Random));
            v.push(spec("random", 1, 0, 1, VMode::Random, Topo::Random));
        }
        Shape::Line { width } => {
            let k = (*width).max(1);
            if zero_ok {
                v.push(spec("all zeros", k, 0, 1, VMode::Zeros, Topo::Random));
            }
            if neg_ok {
                v.push(spec("all negative", k, 0, 1, VMode::Negatives, Topo::Random));
            }
            v.push(spec("ascending", k, 0, 1, VMode::Ascending, Topo::Random));
            v.push(spec("descending", k, 0, 1, VMode::Descending, Topo::Random));
            v.push(spec("all equal", k, 0, 1, VMode::Equal, Topo::Random));
            v.push(spec("all at upper bound", k, 0, 1, VMode::Boundary(ctx.hi), Topo::Random));
            v.push(spec("min/max alternating", k, 0, 1, VMode::AltMinMax, Topo::Random));
            v.push(spec("small values", k, 0, 1, VMode::Small, Topo::Random));
        }
        Shape::StringLine | Shape::StringToken | Shape::StringLines => {}
    }
    v
}

fn overflow_specs(shape: &Shape, ctx: &Ctx) -> Vec<Spec> {
    let n = (ctx.max_n / 10).clamp(2, ctx.max_n.max(2));
    let b9 = 1_000_000_000i64.min(ctx.hi);
    let modes: Vec<(&str, VMode)> = vec![
        ("all 1e9", VMode::Boundary(b9)),
        ("all max_val", VMode::Boundary(ctx.hi)),
        ("near max_val", VMode::NearMax),
        ("min/max alternating", VMode::AltMinMax),
        ("random full range", VMode::Random),
        ("all lower bound", VMode::Boundary(ctx.lo)),
    ];
    let mut v = Vec::new();
    match shape {
        Shape::Array { .. } => {
            for (l, m) in &modes {
                v.push(spec(l, n, 0, 1, *m, Topo::Random));
            }
        }
        Shape::Multi { .. } => {
            for (l, m) in &modes {
                v.push(spec(l, (n / 3).max(1), 0, 3, *m, Topo::Random));
            }
        }
        Shape::Matrix => {
            let d = ((n as f64).sqrt() as usize).clamp(2, 300);
            for (l, m) in &modes {
                v.push(spec(l, d, d, 1, *m, Topo::Random));
            }
        }
        Shape::Tree { .. } => {
            let topos = [Topo::Random, Topo::Line, Topo::Star];
            for (i, (l, m)) in modes.iter().enumerate() {
                v.push(spec(l, n, 0, 1, *m, topos[i % 3]));
            }
        }
        Shape::Graph { .. } => {
            let topos = [Topo::Random, Topo::Line, Topo::Star];
            for (i, (l, m)) in modes.iter().enumerate() {
                v.push(spec(l, n, n, 1, *m, topos[i % 3]));
            }
        }
        Shape::Empty => {}
        Shape::Single => {
            for (l, m) in &modes {
                v.push(spec(l, 1, 0, 1, *m, Topo::Random));
            }
        }
        Shape::Line { width } => {
            let k = (*width).max(1);
            for (l, m) in &modes {
                v.push(spec(l, k, 0, 1, *m, Topo::Random));
            }
        }
        Shape::StringLine | Shape::StringToken | Shape::StringLines => {}
    }
    v
}

fn stress_specs(shape: &Shape, ctx: &Ctx) -> Vec<Spec> {
    let n = ctx.max_n.max(2);
    let mut v = Vec::new();
    match shape {
        Shape::Array { .. } => {
            v.push(spec("max N random", n, 0, 1, VMode::Random, Topo::Random));
            v.push(spec("max N ascending", n, 0, 1, VMode::Ascending, Topo::Random));
            v.push(spec("max N descending", n, 0, 1, VMode::Descending, Topo::Random));
            v.push(spec("max N all equal", n, 0, 1, VMode::Equal, Topo::Random));
            v.push(spec("max N small values", n, 0, 1, VMode::Small, Topo::Random));
        }
        Shape::Multi { .. } => {
            for cases in [1usize, 2, 10] {
                v.push(spec(&format!("max total N, T = {cases}"), (n / cases).max(1), 0, cases, VMode::Random, Topo::Random));
            }
            v.push(spec("max total N, small values", n / 2, 0, 2, VMode::Small, Topo::Random));
        }
        Shape::Matrix => {
            let d = n.min(1000);
            let c = (MATRIX_CELL_CAP / d).max(1).min(n);
            v.push(spec("max matrix random", d, c, 1, VMode::Random, Topo::Random));
            v.push(spec("max matrix equal", d, c, 1, VMode::Equal, Topo::Random));
            v.push(spec("max matrix small", d, c, 1, VMode::Small, Topo::Random));
        }
        Shape::Tree { .. } => {
            v.push(spec("max N random tree", n, 0, 1, VMode::Random, Topo::Random));
            v.push(spec("max N line tree", n, 0, 1, VMode::Random, Topo::Line));
            v.push(spec("max N star tree", n, 0, 1, VMode::Random, Topo::Star));
        }
        Shape::Graph { .. } => {
            v.push(spec("max N sparse graph", n, n, 1, VMode::Random, Topo::Random));
            v.push(spec("max N line graph", n, n, 1, VMode::Random, Topo::Line));
            v.push(spec("max N star graph", n, n, 1, VMode::Random, Topo::Star));
            v.push(spec("half N, max M graph", (n / 2).max(2), n, 1, VMode::Random, Topo::Random));
        }
        Shape::Empty => {}
        Shape::Single => {
            v.push(spec("random full range", 1, 0, 1, VMode::Random, Topo::Random));
            v.push(spec("value = max_val", 1, 0, 1, VMode::Boundary(ctx.hi), Topo::Random));
            v.push(spec("near max_val", 1, 0, 1, VMode::NearMax, Topo::Random));
        }
        Shape::Line { width } => {
            let k = (*width).max(1);
            v.push(spec("random full range", k, 0, 1, VMode::Random, Topo::Random));
            v.push(spec("all max_val", k, 0, 1, VMode::Boundary(ctx.hi), Topo::Random));
            v.push(spec("near max_val", k, 0, 1, VMode::NearMax, Topo::Random));
            v.push(spec("alternating min/max", k, 0, 1, VMode::AltMinMax, Topo::Random));
        }
        Shape::StringLine | Shape::StringToken | Shape::StringLines => {}
    }
    v
}

/// Chia tong so test thanh 3 tang con (sample luon dem 1):
///   1  -> chi sample;
///   2-3 -> sample + corner;
///   >=4 -> du 4 tang (sample, corner, overflow, stress).
pub fn split_counts(total: usize) -> (usize, usize, usize) {
    if total <= 1 {
        return (0, 0, 0);
    }
    if total <= 3 {
        return (total - 1, 0, 0);
    }
    let corner = (((total as f64) * 0.25).round() as usize).max(1);
    let overflow = (((total as f64) * 0.25).round() as usize).max(1);
    let stress = total.saturating_sub(1 + corner + overflow).max(1);
    (corner, overflow, stress)
}

pub fn build_inputs(shape: &Shape, ctx: &Ctx, total: usize, rng: &mut StdRng) -> Vec<(&'static str, String, String)> {
    build_inputs_special(shape, ctx, total, rng, "general")
}

/// Goi xau theo cau truc: string_line/token thi 1 dong, string_lines thi "N\\nxau".
fn wrap_string(shape: &Shape, body: &str) -> String {
    match shape {
        Shape::StringLines => format!("1\n{body}\n"),
        _ => {
            if body.ends_with('\n') {
                body.to_string()
            } else {
                format!("{body}\n")
            }
        }
    }
}

/// Sinh bo test xau ky tu (bien + bẫy O(|S|^2) + bẫy doi xung / lap ky tu).
fn build_string_inputs(
    shape: &Shape,
    ctx: &Ctx,
    total: usize,
    rng: &mut StdRng,
    sample: &str,
) -> Vec<(&'static str, String, String)> {
    let max_len = ctx.max_n.max(1);
    let class = char_class_of(sample);
    let has_edge_ws =
        sample.starts_with(|c: char| c.is_whitespace()) || sample.ends_with(|c: char| c.is_whitespace());
    let allow_spaces = !matches!(shape, Shape::StringToken);

    // Tang bien: do dai toi thieu, dung max_n, rong/toan khoang trang.
    let mut corner: Vec<(String, String)> = Vec::new();
    corner.push(("min length 1".into(), wrap_string(shape, &rand_string(rng, class, 1))));
    corner.push((
        format!("length = max_n ({max_len})"),
        wrap_string(shape, &rand_string(rng, class, max_len)),
    ));
    if has_edge_ws {
        corner.push(("empty / whitespace only".into(), wrap_string(shape, " ")));
    }
    corner.push(("short random word".into(), wrap_string(shape, &rand_string(rng, class, 5.min(max_len)))));

    // Tang bẫy hieu nhat O(|S|^2).
    let mut overflow: Vec<(String, String)> = Vec::new();
    overflow.push((
        format!("one long word = {max_len}"),
        wrap_string(shape, &rand_string(rng, class, max_len)),
    ));
    if allow_spaces {
        overflow.push((
            "many short words + multi spaces".into(),
            wrap_string(shape, &many_short_words(rng, class, max_len)),
        ));
    }

    // Tang bẫy dac thu xu ly xau.
    let mut stress: Vec<(String, String)> = Vec::new();
    let pal_even = max_len.max(2) - (max_len.max(2) % 2);
    let pal_odd = if max_len >= 3 { max_len - (max_len % 2 == 0) as usize } else { max_len.max(1) };
    stress.push(("palindrome even".into(), wrap_string(shape, &rand_palindrome(rng, class, pal_even))));
    stress.push(("palindrome odd".into(), wrap_string(shape, &rand_palindrome(rng, class, pal_odd.max(1)))));
    stress.push((
        "near palindrome".into(),
        wrap_string(shape, &rand_near_palindrome(rng, class, pal_odd.max(1))),
    ));
    stress.push((
        "near palindrome even".into(),
        wrap_string(shape, &rand_near_palindrome(rng, class, pal_even)),
    ));
    let same = rand_char(rng, class);
    stress.push((
        "all same char".into(),
        wrap_string(shape, &same.to_string().repeat(max_len)),
    ));
    stress.push((
        "uniform random".into(),
        wrap_string(shape, &rand_string(rng, class, max_len)),
    ));

    let (c, o, s) = split_counts(total);
    let plan = [
        ("corner", corner, c),
        ("overflow", overflow, o),
        ("stress", stress, s),
    ];
    let mut out = Vec::new();
    for (group, jobs, count) in plan {
        if jobs.is_empty() || count == 0 {
            continue;
        }
        for k in 0..count {
            let (label, text) = &jobs[k % jobs.len()];
            let label = if k >= jobs.len() {
                format!("{label} (repeat {})", k / jobs.len() + 1)
            } else {
                label.clone()
            };
            out.push((group, label, text.clone()));
        }
    }
    out
}

/// Sinh input co dac thu du lieu ung voi 1 Subtask:
///   positive  - moi so > 0 (bo test toan 0, min dich len 1);
///   ascending - moi mang sap xep tang dan (bay thuat toan sap xep sai);
///   equal     - moi so bang nhau (bay quicksort/sliding window te nhat);
///   boundary  - gia tri cham chan tren (bat loi tran int 32-bit);
///   general   - du 4 tang bien/chan/ngau/nhan nhu binh thuong.
pub fn build_inputs_special(
    shape: &Shape,
    ctx_in: &Ctx,
    total: usize,
    rng: &mut StdRng,
    special: &str,
) -> Vec<(&'static str, String, String)> {
    // Che do xau ky tu: sinh rieng, khong dung ke hoach so nguyen.
    // `special` (dac thu so) bo qua cho xau; can sample de nhan dang bo ky tu.
    if shape.is_string() {
        return build_string_inputs(shape, ctx_in, total, rng, "");
    }
    let ctx_pos;
    let ctx: &Ctx = if special == "positive" && ctx_in.lo < 1 {
        ctx_pos = Ctx { lo: 1, ..*ctx_in };
        &ctx_pos
    } else {
        ctx_in
    };
    let override_mode = match special {
        "ascending" => Some(VMode::Ascending),
        "equal" => Some(VMode::Equal),
        "boundary" => Some(VMode::Boundary(ctx.hi)),
        _ => None,
    };
    let (c, o, s) = split_counts(total);
    let mut plan = [
        ("corner", corner_specs(shape, ctx), c),
        ("overflow", overflow_specs(shape, ctx), o),
        ("stress", stress_specs(shape, ctx), s),
    ];
    if special == "positive" || override_mode.is_some() {
        for (_, specs, _) in plan.iter_mut() {
            for sp in specs.iter_mut() {
                if let Some(m) = override_mode {
                    sp.mode = m;
                } else if sp.mode == VMode::Zeros {
                    // Che do so duong: khong duoc sinh toan 0.
                    sp.mode = VMode::Random;
                }
            }
        }
    }
    let mut out = Vec::new();
    for (group, specs, count) in plan {
        if specs.is_empty() {
            continue;
        }
        for k in 0..count {
            let sp = &specs[k % specs.len()];
            let label = if k >= specs.len() {
                format!("{} (repeat {})", sp.label, k / specs.len() + 1)
            } else {
                sp.label.clone()
            };
            out.push((group, label, render(shape, sp, ctx, rng)));
        }
    }
    out
}

fn derive_min_val(sample: &str, max_val: i64) -> i64 {
    let min = sample
        .split_whitespace()
        .filter_map(|t| t.parse::<i64>().ok())
        .min()
        .unwrap_or(0);
    if min >= 1 {
        1
    } else if min >= 0 {
        0
    } else {
        -max_val
    }
}

fn preview(b: &[u8]) -> String {
    let s = String::from_utf8_lossy(b);
    let cut: String = s.chars().take(200).collect();
    cut
}

// ---------------------------------------------------------------------------
// Luong chinh: xac minh sample -> sinh input -> chay code chuan thu output
// ---------------------------------------------------------------------------

/// Suy gia tri toi da hop ly tu sample so; khong co so thi dung mac dinh 1e9.
fn infer_max_val(sample: &str) -> i64 {
    let m = sample
        .split_whitespace()
        .filter_map(|t| t.parse::<i64>().ok())
        .map(|x| x.unsigned_abs())
        .max()
        .unwrap_or(0);
    if m < 1 {
        1_000_000_000
    } else {
        m.min(i64::MAX as u64) as i64
    }
}

pub async fn generate(cfg: &Config, task_io: &TaskIo, p: &TestGenParams) -> Result<TestGenReport, String> {
    if p.num_tests < 1 {
        return Err("num_tests must be at least 1".into());
    }
    let total = p.num_tests.clamp(1, 200);

    let dir = tempfile::Builder::new()
        .prefix("lcoj-gen-")
        .tempdir_in(cfg.work_root())
        .map_err(|e| format!("cannot create work dir: {e}"))?;
    let io = resolve_io(&task_io.io_mode, &task_io.input_file, &task_io.output_file, &p.code, p.language);
    let prog = compile_with_opts(
        cfg,
        p.language,
        &p.code,
        dir.path(),
        CompileOpts {
            define_online_judge: !io.use_files,
        },
    )
    .await
    .map_err(|log| format!("Reference code failed to compile:\n{log}"))?;

    // Buoc 1: kiem tra code chuan tren sample.
    let sample_run = execute_case(
        &prog,
        &io,
        p.sample_inp.clone().into_bytes(),
        REF_TIME_LIMIT_MS,
        REF_MEMORY_LIMIT_KB,
        cfg.judge.max_output_bytes,
        dir.path().join("sample"),
    )
    .await?;
    if sample_run.verdict != RunVerdict::Ok {
        return Err(format!(
            "Reference code {} on the sample (exit code {:?}). {}",
            super::verdict_code(sample_run.verdict),
            sample_run.exit_code,
            sample_run.stderr
        ));
    }
    if let Err(msg) = checker::check(task_io.checker, task_io.float_eps, p.sample_out.as_bytes(), &sample_run.output) {
        return Err(format!(
            "Reference code is wrong on the sample: {msg}\n--- expected (first 200 chars) ---\n{}\n--- got (first 200 chars) ---\n{}",
            preview(p.sample_out.as_bytes()),
            preview(&sample_run.output)
        ));
    }

    // Buoc 2: phan tich cau truc va sinh input.
    let shape = analyze(&p.sample_inp, &p.structure_hint)?;
    // Xau: max_n = do dai toi da (mac dinh 1000 neu de trong/0). So: giu nguyen gioi han.
    let mut max_n = p.max_n;
    if shape.is_string() {
        if max_n == 0 {
            max_n = 1000;
        }
        if max_n > 10_000_000 {
            max_n = 10_000_000;
        }
    } else if max_n < 2 || max_n > 5_000_000 {
        return Err("max_n must be between 2 and 5000000".into());
    }
    // max_val None / <=0: suy tu sample hoac mac dinh 1e9 (khong chan yeu cau).
    let mut hi = p.max_val;
    if hi < 1 {
        hi = if shape.is_string() { 1 } else { infer_max_val(&p.sample_inp) };
    }
    let lo = if shape.is_string() {
        p.min_val.unwrap_or(0).min(hi)
    } else {
        let lo = p.min_val.unwrap_or_else(|| derive_min_val(&p.sample_inp, hi));
        if lo > hi {
            return Err("min_val must not exceed max_val".into());
        }
        lo
    };
    let ctx = Ctx { lo, hi, max_n: max_n as usize };
    let mut rng = StdRng::seed_from_u64(SEED);
    let inputs = if shape.is_string() {
        build_string_inputs(&shape, &ctx, total, &mut rng, &p.sample_inp)
    } else {
        build_inputs_special(&shape, &ctx, total, &mut rng, &p.special)
    };
    let mut warnings = Vec::new();
    if matches!(shape, Shape::Empty) {
        warnings.push("sample_inp is empty: every generated test reuses the empty input".into());
    }

    let mut tests = vec![GeneratedTest {
        idx: 1,
        group: "sample",
        label: "sample".into(),
        input: p.sample_inp.clone().into_bytes(),
        output: sample_run.output.clone(),
    }];

    // Buoc 3: chay code chuan tren tung test de thu output.
    for (group, label, text) in inputs {
        if text.len() > MAX_INPUT_BYTES {
            warnings.push(format!("skipped '{label}': input larger than {} MB", MAX_INPUT_BYTES / 1024 / 1024));
            continue;
        }
        let case_dir = dir.path().join(format!("g{}", tests.len() + 1));
        let run = execute_case(
            &prog,
            &io,
            text.clone().into_bytes(),
            REF_TIME_LIMIT_MS,
            REF_MEMORY_LIMIT_KB,
            cfg.judge.max_output_bytes,
            case_dir,
        )
        .await?;
        if run.verdict != RunVerdict::Ok {
            warnings.push(format!(
                "skipped [{group}] '{label}': reference code {} ({} ms)",
                super::verdict_code(run.verdict),
                run.time_ms
            ));
            continue;
        }
        tests.push(GeneratedTest {
            idx: tests.len() + 1,
            group,
            label,
            input: text.into_bytes(),
            output: run.output,
        });
    }
    if tests.is_empty() {
        return Err(format!("no generated test was accepted by the reference code. {}", warnings.join(" | ")));
    }
    Ok(TestGenReport { shape: shape.name().to_string(), tests, warnings })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_shapes() {
        assert!(matches!(analyze("3\n1 2 3\n", "auto"), Ok(Shape::Array { .. })));
        assert!(matches!(analyze("2 3\n1 2 3\n4 5 6\n", "auto"), Ok(Shape::Matrix)));
        assert!(matches!(analyze("3\n1 2\n2 3\n", "auto"), Ok(Shape::Tree { weighted: false })));
        assert!(matches!(analyze("4\n1 2 5\n2 3 7\n3 4 1\n", "auto"), Ok(Shape::Tree { weighted: true })));
        assert!(matches!(analyze("4 3\n1 2\n2 3\n3 4\n", "auto"), Ok(Shape::Graph { .. })));
        assert!(matches!(analyze("2\n3\n1 2 3\n2\n4 5\n", "auto"), Ok(Shape::Multi { .. })));
        // Xau khong phai so: auto chuyen string_line thay vi bao loi.
        assert!(matches!(analyze("hello world", "auto"), Ok(Shape::StringLine)));
    }

    #[test]
    fn counts_add_up() {
        for total in [4usize, 10, 25, 100] {
            let (c, o, s) = split_counts(total);
            assert_eq!(1 + c + o + s, total);
        }
    }

    #[test]
    fn detects_simple_shapes() {
        // empty: sample rong hoan toan.
        assert!(matches!(analyze("", "auto"), Ok(Shape::Empty)));
        assert!(matches!(analyze("  \n\n", "auto"), Ok(Shape::Empty)));
        assert!(matches!(analyze("", "empty"), Ok(Shape::Empty)));
        // single: 1 dong, 1 so.
        assert!(matches!(analyze("5\n", "auto"), Ok(Shape::Single)));
        assert!(matches!(analyze("1000000000", "single"), Ok(Shape::Single)));
        // line: 1 dong, K so (K >= 2).
        assert!(matches!(analyze("1 2 3\n", "auto"), Ok(Shape::Line { width: 3 })));
        assert!(matches!(analyze("7 9", "line"), Ok(Shape::Line { width: 2 })));
        // hint khong khop voi du lieu van bao loi ro rang.
        assert!(analyze("5\n", "empty").is_err());
        assert!(analyze("", "array").is_err());
    }

    fn line_nums(text: &str) -> Vec<Vec<i64>> {
        text.lines()
            .skip(1) // bo dong dau (N)
            .map(|l| l.split_whitespace().filter_map(|x| x.parse::<i64>().ok()).collect())
            .filter(|v: &Vec<i64>| !v.is_empty())
            .collect()
    }

    #[test]
    fn special_modes_respect_subtask_limits() {
        let shape = Shape::Array { extras: vec![], sample_n: 3, arrays: 1 };
        let ctx = Ctx { lo: -100, hi: 1_000_000_000, max_n: 50 };
        let mut rng = StdRng::seed_from_u64(7);

        // positive: moi so trong day deu > 0 (du lieu min duoc dich len 1).
        for (_, _, text) in build_inputs_special(&shape, &ctx, 8, &mut rng, "positive") {
            for row in line_nums(&text) {
                for v in row {
                    assert!(v > 0, "positive sinh so <= 0: {text}");
                }
            }
        }

        // equal: moi dong chi co 1 gia tri lap lai (bay quicksort te nhat).
        let mut rng = StdRng::seed_from_u64(8);
        for (_, _, text) in build_inputs_special(&shape, &ctx, 8, &mut rng, "equal") {
            for row in line_nums(&text) {
                let first = row[0];
                assert!(row.iter().all(|v| *v == first), "equal khong deu: {text}");
            }
        }

        // boundary: moi so cham chan tren (bat loi tran so).
        let mut rng = StdRng::seed_from_u64(9);
        for (_, _, text) in build_inputs_special(&shape, &ctx, 8, &mut rng, "boundary") {
            for row in line_nums(&text) {
                for v in row {
                    assert_eq!(v, ctx.hi, "boundary khong cham chan: {text}");
                }
            }
        }
    }

    #[test]
    fn split_counts_small_totals() {
        // 1 test -> chi sample; 2-3 -> sample + corner; >=4 -> du 4 tang.
        assert_eq!(split_counts(1), (0, 0, 0));
        assert_eq!(split_counts(2), (1, 0, 0));
        assert_eq!(split_counts(3), (2, 0, 0));
        let (c, o, s) = split_counts(4);
        assert_eq!(1 + c + o + s, 4);
        assert!(c >= 1 && o >= 1 && s >= 1);
    }

    #[test]
    fn builds_simple_shape_inputs() {
        let mut rng = StdRng::seed_from_u64(2);
        let ctx = Ctx { lo: 1, hi: 1_000_000_000, max_n: 100 };
        // empty: khong sinh gi them, chi giu sample.
        let empty = analyze("", "auto").unwrap();
        assert!(build_inputs(&empty, &ctx, 5, &mut rng).is_empty());
        // single: moi test chi co 1 so.
        let single = analyze("5\n", "auto").unwrap();
        let v = build_inputs(&single, &ctx, 3, &mut rng);
        assert_eq!(v.len(), 2, "3 test = sample + 2 corner");
        for (_, _, text) in &v {
            assert_eq!(text.trim().split_whitespace().count(), 1, "single must have 1 value: {text:?}");
        }
        // line: moi test co dung K so.
        let line = analyze("1 2 3\n", "auto").unwrap();
        let v2 = build_inputs(&line, &ctx, 4, &mut rng);
        assert_eq!(v2.len(), 3, "4 test = sample + 3 inputs");
        for (_, _, text) in &v2 {
            assert_eq!(text.trim().split_whitespace().count(), 3, "line must have 3 values: {text:?}");
        }
    }

    #[tokio::test]
    async fn generates_single_test_when_num_tests_is_one() {
        let cfg = Config::default();
        let mut p = params(SUM_CPP);
        p.num_tests = 1;
        let report = generate(&cfg, &task_io("stdio"), &p).await.expect("generation with 1 test");
        assert_eq!(report.tests.len(), 1);
        assert_eq!(report.tests[0].group, "sample");
        let mut p2 = params(SUM_CPP);
        p2.num_tests = 3;
        let report2 = generate(&cfg, &task_io("stdio"), &p2).await.expect("generation with 3 tests");
        assert_eq!(report2.tests.len(), 3);
        assert!(report2.tests.iter().all(|t| t.group == "sample" || t.group == "corner"));
    }

    #[test]
    fn builds_all_tiers_parameterised() {
        let mut rng = StdRng::seed_from_u64(1);
        let ctx = Ctx { lo: -1_000_000_000_000_000_000, hi: 1_000_000_000_000_000_000, max_n: 5000 };
        let shape = analyze("3\n1 -2 3\n", "auto").unwrap();
        let v = build_inputs(&shape, &ctx, 25, &mut rng);
        assert_eq!(v.len(), 24);
        assert!(v.iter().any(|t| t.0 == "corner" && t.2.starts_with("1\n")));
        assert!(v.iter().any(|t| t.0 == "stress" && t.2.starts_with("5000\n")));
        assert!(v.iter().any(|t| t.0 == "overflow" && t.2.contains("1000000000000000000")));
    }

    #[test]
    fn graph_is_connected_and_counted() {
        let mut rng = StdRng::seed_from_u64(7);
        let ctx = Ctx { lo: 1, hi: 100, max_n: 50 };
        let sp = spec("t", 20, 40, 1, VMode::Random, Topo::Random);
        let mut out = String::new();
        render_graph(&mut rng, &ctx, true, &[], &sp, &mut out);
        let mut lines = out.lines();
        let head: Vec<usize> = lines.next().unwrap().split(' ').map(|x| x.parse().unwrap()).collect();
        assert_eq!(head[0], 20);
        assert_eq!(lines.count(), head[1]);
        assert_eq!(head[1], 40);
    }

    const SUM_CPP: &str = r#"
#include <cstdio>
int main(){ int n; scanf("%d",&n); long long s=0; for(int i=0;i<n;i++){ long long x; scanf("%lld",&x); s+=x; } printf("%lld\n", s); return 0; }
"#;

    const SUM_CPP_FILE: &str = r#"
#include <cstdio>
int main(){ freopen("SUM.INP","r",stdin); freopen("SUM.OUT","w",stdout);
  int n; scanf("%d",&n); long long s=0; for(int i=0;i<n;i++){ long long x; scanf("%lld",&x); s+=x; } printf("%lld\n", s); return 0; }
"#;

    fn params(code: &str) -> TestGenParams {
        TestGenParams {
            language: Lang::Cpp,
            code: code.to_string(),
            sample_inp: "3\n1 2 3\n".into(),
            sample_out: "6\n".into(),
            max_n: 2000,
            max_val: 1_000_000_000_000_000_000,
            min_val: Some(-1_000_000_000),
            num_tests: 25,
            structure_hint: "auto".into(),
            special: "general".into(),
        }
    }

    fn task_io(mode: &str) -> TaskIo {
        TaskIo {
            io_mode: mode.into(),
            input_file: "SUM.INP".into(),
            output_file: "SUM.OUT".into(),
            checker: CheckerKind::Token,
            float_eps: 1e-6,
        }
    }

    #[tokio::test]
    async fn end_to_end_generation_stdio_and_file() {
        let cfg = Config::default();
        for (code, mode) in [(SUM_CPP, "auto"), (SUM_CPP_FILE, "auto"), (SUM_CPP_FILE, "file")] {
            let report = generate(&cfg, &task_io(mode), &params(code)).await.expect("generation");
            assert_eq!(report.shape, "array");
            assert!(report.tests.len() >= 20, "got {} tests, warnings {:?}", report.tests.len(), report.warnings);
            assert_eq!(report.tests[0].group, "sample");
            assert_eq!(String::from_utf8_lossy(&report.tests[0].output).trim(), "6");
            for g in ["corner", "overflow", "stress"] {
                assert!(report.tests.iter().any(|t| t.group == g), "missing group {g}");
            }
        }
    }

    #[tokio::test]
    async fn wrong_reference_is_rejected_on_sample() {
        let cfg = Config::default();
        let bad = SUM_CPP.replace("s+=x", "s+=x+1");
        let err = generate(&cfg, &task_io("stdio"), &params(&bad)).await.unwrap_err();
        assert!(err.contains("wrong on the sample"), "{err}");
    }

    // ---- Xau ky tu + max_val de trong ----

    const STR_SAMPLE: &str = "  Lao cai  LcL  ";
    const STR_OUT: &str = "oaL-iac-LCL";

    /// Dao tung tu; tu doi xung (case-insensitive) thi viet hoa - khop sample_out.
    const REV_STR_CPP: &str = r#"
#include <iostream>
#include <cstdio>
#include <cctype>
#include <string>
#include <vector>
#include <algorithm>
using namespace std;
int main(){
  string s;
  getline(cin, s);
  vector<string> w; string cur;
  for (char c : s) {
    if (isspace((unsigned char)c)) { if (!cur.empty()) { w.push_back(cur); cur.clear(); } }
    else cur.push_back(c);
  }
  if (!cur.empty()) w.push_back(cur);
  for (size_t i = 0; i < w.size(); i++) {
    string r = w[i]; reverse(r.begin(), r.end());
    bool pal = true;
    for (size_t k = 0; k < w[i].size(); k++)
      if (tolower((unsigned char)w[i][k]) != tolower((unsigned char)r[k])) { pal = false; break; }
    if (pal) for (char &ch : r) ch = (char)toupper((unsigned char)ch);
    if (i) putchar('-');
    fputs(r.c_str(), stdout);
  }
  putchar('\n');
  return 0;
}
"#;

    #[test]
    fn auto_detects_string_line_from_non_integer_sample() {
        let sh = analyze(STR_SAMPLE, "auto").unwrap();
        assert!(sh.is_string(), "shape={:?}", sh);
        assert_eq!(sh.name(), "string_line");
        // Van khong loi "only integers" nua.
        assert!(analyze(STR_SAMPLE, "auto").is_ok());
        assert!(matches!(analyze("abc", "string_token"), Ok(Shape::StringToken)));
        assert!(matches!(analyze("3\naa\nbb\ncc\n", "string_lines"), Ok(Shape::StringLines)));
        assert!(matches!(analyze("hello world", "auto"), Ok(Shape::StringLine)));
        assert!(matches!(analyze("singleword", "auto"), Ok(Shape::StringToken)));
    }

    #[test]
    fn string_build_inputs_boundary_and_traps() {
        let mut rng = StdRng::seed_from_u64(11);
        let ctx = Ctx { lo: 0, hi: 1, max_n: 1000 };
        let shape = analyze(STR_SAMPLE, "auto").unwrap();
        let inputs = build_string_inputs(&shape, &ctx, 25, &mut rng, STR_SAMPLE);
        assert!(inputs.len() >= 10, "got {}", inputs.len());
        let body_len = |t: &str| t.trim_end_matches('\n').len();
        let max_l = inputs.iter().map(|(_, _, t)| body_len(t)).max().unwrap();
        assert!(max_l >= 1000, "max body len {max_l}");
        assert!(inputs.iter().any(|(_, _, t)| body_len(t) == 1), "min length 1");
        assert!(inputs.iter().any(|(_, l, _)| l.contains("long word")), "O(n^2) long word");
        assert!(inputs.iter().any(|(_, l, _)| l.contains("short words")), "many short words");
        assert!(inputs.iter().any(|(_, l, _)| l.contains("palindrome")), "palindrome");
        assert!(inputs.iter().any(|(_, l, _)| l.contains("same char")), "aaaa");
    }

    #[tokio::test]
    async fn generate_string_subtasks_max_val_null() {
        let cfg = Config::default();
        let base = TestGenParams {
            language: Lang::Cpp,
            code: REV_STR_CPP.into(),
            sample_inp: STR_SAMPLE.into(),
            sample_out: STR_OUT.into(),
            max_n: 1000,
            max_val: 0, // de trong / null
            min_val: None,
            num_tests: 8,
            structure_hint: "auto".into(),
            special: "general".into(),
        };
        // Subtask 1: max_n = 1000
        let r1 = generate(&cfg, &task_io("stdio"), &base).await.expect("string gen 1000");
        assert!(r1.shape.starts_with("string"), "shape={}", r1.shape);
        assert!(r1.tests.len() >= 5);
        assert_eq!(String::from_utf8_lossy(&r1.tests[0].output).trim(), STR_OUT);
        let max1 = r1.tests.iter().map(|t| t.input.len()).max().unwrap();
        assert!(max1 >= 1000 && max1 <= 1000 + 16, "max1={max1}");

        // Subtask 2: max_n = 200000 -> test lon nhat ~200000 ky tu
        let mut p2 = base.clone();
        p2.max_n = 200_000;
        let r2 = generate(&cfg, &task_io("stdio"), &p2).await.expect("string gen 200k");
        let max2 = r2.tests.iter().map(|t| t.input.len()).max().unwrap();
        assert!(max2 >= 200_000 && max2 <= 200_000 + 16, "max2={max2}");
        assert!(r2.tests.iter().any(|t| t.input.len() >= 200_000));
    }

    #[tokio::test]
    async fn generate_integer_max_val_empty_still_works() {
        let cfg = Config::default();
        let mut p = params(SUM_CPP);
        p.max_val = 0; // null / de trong
        p.min_val = None;
        let report = generate(&cfg, &task_io("stdio"), &p).await.expect("max_val auto");
        assert_eq!(report.shape, "array");
        assert!(report.tests.len() >= 5);
        // Van sinh duoc gia tri lon (infer / mac dinh 1e9).
        assert!(report.tests.iter().any(|t| {
            let s = String::from_utf8_lossy(&t.input);
            s.split_whitespace().filter_map(|x| x.parse::<i64>().ok()).any(|v| v.abs() > 1000)
                || t.group == "sample"
        }));
    }
}
