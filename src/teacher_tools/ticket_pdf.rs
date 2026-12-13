//! Sinh phieu ban A4 PDF (printpdf), luoi 2 cot x 8 hang co duong cat.
//!
//! Phong chu dung san cua PDF khong co dau tieng Viet nen ten duoc bo dau khi in.

use std::io::BufWriter;

use printpdf::{BuiltinFont, Line, LineDashPattern, Mm, PdfDocument, PdfLayerReference, Point};

use super::excel_import::fold_vi;

pub const TICKET_COLS: usize = 2;
pub const TICKET_ROWS: usize = 8;
const PAGE_W: f32 = 210.0;
const PAGE_H: f32 = 297.0;
const MARGIN: f32 = 8.0;

#[derive(Debug, Clone)]
pub struct Ticket {
    pub username: String,
    pub full_name: String,
    pub class_name: String,
    pub password: String,
    /// Ten don vi (truong) - rong neu thi sinh khong gan don vi.
    pub school: String,
}

fn line(layer: &PdfLayerReference, x1: f32, y1: f32, x2: f32, y2: f32) {
    layer.add_line(Line {
        points: vec![(Point::new(Mm(x1), Mm(y1)), false), (Point::new(Mm(x2), Mm(y2)), false)],
        is_closed: false,
    });
}

fn clip(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

pub fn render(tickets: &[Ticket], contest_name: &str, login_url: &str) -> Result<Vec<u8>, String> {
    let (doc, page1, layer1) = PdfDocument::new("LCOJ tickets", Mm(PAGE_W), Mm(PAGE_H), "Layer 1");
    let font = doc.add_builtin_font(BuiltinFont::Helvetica).map_err(|e| e.to_string())?;
    let bold = doc.add_builtin_font(BuiltinFont::HelveticaBold).map_err(|e| e.to_string())?;

    let per_page = TICKET_COLS * TICKET_ROWS;
    let pages = tickets.len().div_ceil(per_page).max(1);
    let cell_w = (PAGE_W - 2.0 * MARGIN) / TICKET_COLS as f32;
    let cell_h = (PAGE_H - 2.0 * MARGIN) / TICKET_ROWS as f32;
    let contest = clip(&fold_vi(contest_name), 60);
    let url = clip(login_url, 70);

    for p in 0..pages {
        let layer = if p == 0 {
            doc.get_page(page1).get_layer(layer1)
        } else {
            let (pg, ly) = doc.add_page(Mm(PAGE_W), Mm(PAGE_H), "Layer 1");
            doc.get_page(pg).get_layer(ly)
        };

        // Duong cat net dut.
        layer.set_outline_thickness(0.3);
        layer.set_line_dash_pattern(LineDashPattern {
            dash_1: Some(3),
            gap_1: Some(2),
            ..Default::default()
        });
        for c in 0..=TICKET_COLS {
            let x = MARGIN + c as f32 * cell_w;
            line(&layer, x, MARGIN, x, PAGE_H - MARGIN);
        }
        for r in 0..=TICKET_ROWS {
            let y = PAGE_H - MARGIN - r as f32 * cell_h;
            line(&layer, MARGIN, y, PAGE_W - MARGIN, y);
        }

        let start = p * per_page;
        let end = (start + per_page).min(tickets.len());
        for (k, t) in tickets[start..end].iter().enumerate() {
            let col = k % TICKET_COLS;
            let row = k / TICKET_COLS;
            let x = MARGIN + col as f32 * cell_w + 4.0;
            let top = PAGE_H - MARGIN - row as f32 * cell_h;
            layer.use_text(contest.clone(), 8.0, Mm(x), Mm(top - 6.0), &font);
            layer.use_text(format!("SBD: {}", clip(&t.username, 30)), 15.0, Mm(x), Mm(top - 13.0), &bold);
            layer.use_text(
                format!("Ho ten: {}", clip(&fold_vi(&t.full_name), 38)),
                10.5,
                Mm(x),
                Mm(top - 19.0),
                &font,
            );
            // Dong lop ghep ten don vi (truong) de khong lam phong layout the (8 hang).
            let lop_line = if t.school.is_empty() {
                format!("Lop: {}", clip(&fold_vi(&t.class_name), 30))
            } else {
                format!(
                    "Lop: {} - {}",
                    clip(&fold_vi(&t.class_name), 16),
                    clip(&fold_vi(&t.school), 28)
                )
            };
            layer.use_text(lop_line, 10.0, Mm(x), Mm(top - 24.0), &font);
            layer.use_text(format!("Mat khau: {}", clip(&t.password, 30)), 13.0, Mm(x), Mm(top - 30.0), &bold);
            layer.use_text(format!("Dang nhap: {url}"), 7.0, Mm(x), Mm(top - 34.0), &font);
        }
    }

    let mut writer = BufWriter::new(Vec::new());
    doc.save(&mut writer).map_err(|e| e.to_string())?;
    writer.into_inner().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_pdf_bytes() {
        let tickets: Vec<Ticket> = (1..=20)
            .map(|i| Ticket {
                username: format!("TS{i:03}"),
                full_name: "Nguy\u{1ec5}n V\u{103}n A".into(),
                class_name: "10A".into(),
                password: "abc123".into(),
                school: "Truong THPT Lo Cai".into(),
            })
            .collect();
        let bytes = render(&tickets, "Ky thi thu", "http://localhost:8080").unwrap();
        assert!(bytes.starts_with(b"%PDF"));
        assert!(render(&[], "x", "y").unwrap().starts_with(b"%PDF"));
    }
}
