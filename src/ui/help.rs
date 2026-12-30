//! The Help tab: the pages in `docs/`, built into the program and drawn from Markdown.
//! Only the Markdown the docs use is understood: headings, paragraphs, bullet and numbered
//! lists, code blocks, tables, and **bold** and `code` inside text.

use eframe::egui::{self, Color32, FontId, RichText, TextFormat, text::LayoutJob};

/// Page title and Markdown, in tab order.
const PAGES: &[(&str, &str)] = &[
    ("What it is", include_str!("../../docs/1-what-it-is.md")),
    ("How it works", include_str!("../../docs/2-how-it-works.md")),
    ("How to use it", include_str!("../../docs/3-how-to-use.md")),
    ("Troubleshooting", include_str!("../../docs/4-troubleshooting.md")),
];

#[derive(Debug, PartialEq)]
enum Block {
    Heading(u8, String),
    Paragraph(String),
    Bullet(String),
    Numbered(String, String),
    Code(String),
    Table(Vec<Vec<String>>),
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum Style {
    Plain,
    Bold,
    Code,
}

fn parse(md: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut lines = md.lines().peekable();
    let mut para = String::new();
    let flush = |para: &mut String, blocks: &mut Vec<Block>| {
        if !para.is_empty() {
            blocks.push(Block::Paragraph(std::mem::take(para)));
        }
    };
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            flush(&mut para, &mut blocks);
            let mut code = Vec::new();
            for l in lines.by_ref() {
                if l.trim().starts_with("```") {
                    break;
                }
                code.push(l);
            }
            blocks.push(Block::Code(code.join("\n")));
        } else if trimmed.is_empty() {
            flush(&mut para, &mut blocks);
        } else if let Some(rest) = trimmed.strip_prefix("### ") {
            flush(&mut para, &mut blocks);
            blocks.push(Block::Heading(3, rest.to_owned()));
        } else if let Some(rest) = trimmed.strip_prefix("## ") {
            flush(&mut para, &mut blocks);
            blocks.push(Block::Heading(2, rest.to_owned()));
        } else if let Some(rest) = trimmed.strip_prefix("# ") {
            flush(&mut para, &mut blocks);
            blocks.push(Block::Heading(1, rest.to_owned()));
        } else if trimmed.starts_with('|') {
            flush(&mut para, &mut blocks);
            let mut rows = vec![cells(trimmed)];
            while let Some(next) = lines.peek().filter(|l| l.trim().starts_with('|')) {
                rows.push(cells(next.trim()));
                lines.next();
            }
            // Drop the |---|---| separator row.
            rows.retain(|r| !r.iter().all(|c| c.chars().all(|ch| ch == '-' || ch == ':' || ch == ' ')));
            blocks.push(Block::Table(rows));
        } else if let Some(rest) = trimmed.strip_prefix("- ") {
            flush(&mut para, &mut blocks);
            blocks.push(Block::Bullet(rest.to_owned()));
        } else if let Some((num, rest)) = numbered(trimmed) {
            flush(&mut para, &mut blocks);
            blocks.push(Block::Numbered(num, rest));
        } else if line.starts_with("  ") && matches!(blocks.last(), Some(Block::Bullet(_) | Block::Numbered(..))) && para.is_empty() {
            // A wrapped continuation of the list item above.
            match blocks.last_mut() {
                Some(Block::Bullet(t) | Block::Numbered(_, t)) => {
                    t.push(' ');
                    t.push_str(trimmed);
                }
                _ => {}
            }
        } else {
            if !para.is_empty() {
                para.push(' ');
            }
            para.push_str(trimmed);
        }
    }
    flush(&mut para, &mut blocks);
    blocks
}

fn cells(row: &str) -> Vec<String> {
    row.trim_matches('|').split('|').map(|c| c.trim().to_owned()).collect()
}

/// "3. Do this" -> ("3.", "Do this")
fn numbered(line: &str) -> Option<(String, String)> {
    let (num, rest) = line.split_once(". ")?;
    (!num.is_empty() && num.chars().all(|c| c.is_ascii_digit())).then(|| (format!("{num}."), rest.to_owned()))
}

/// Split text into plain, **bold** and `code` runs.
fn inline(text: &str) -> Vec<(String, Style)> {
    let mut out: Vec<(String, Style)> = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let bold = rest.find("**");
        let code = rest.find('`');
        let next = match (bold, code) {
            (Some(b), Some(c)) => Some(if b < c { (b, "**", Style::Bold) } else { (c, "`", Style::Code) }),
            (Some(b), None) => Some((b, "**", Style::Bold)),
            (None, Some(c)) => Some((c, "`", Style::Code)),
            (None, None) => None,
        };
        let Some((at, marker, style)) = next else {
            out.push((rest.to_owned(), Style::Plain));
            break;
        };
        let after = &rest[at + marker.len()..];
        let Some(end) = after.find(marker) else {
            out.push((rest.to_owned(), Style::Plain)); // unmatched marker: show as written
            break;
        };
        if at > 0 {
            out.push((rest[..at].to_owned(), Style::Plain));
        }
        out.push((after[..end].to_owned(), style));
        rest = &after[end + marker.len()..];
    }
    out
}

fn job(ui: &egui::Ui, text: &str, size: f32, strong: bool) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = ui.available_width();
    for (run, style) in inline(text) {
        let (font, colour, bg) = match style {
            Style::Plain if strong => (FontId::proportional(size), ui.visuals().strong_text_color(), Color32::TRANSPARENT),
            Style::Plain => (FontId::proportional(size), ui.visuals().text_color(), Color32::TRANSPARENT),
            Style::Bold => (FontId::proportional(size), ui.visuals().strong_text_color(), Color32::TRANSPARENT),
            Style::Code => (FontId::monospace(size * 0.92), Color32::from_rgb(240, 180, 60), ui.visuals().extreme_bg_color),
        };
        job.append(&run, 0.0, TextFormat { font_id: font, color: colour, background: bg, ..Default::default() });
    }
    job
}

pub struct HelpPage {
    page: usize,
    parsed: Vec<Vec<Block>>,
}

impl HelpPage {
    pub fn new() -> Self {
        Self { page: 0, parsed: PAGES.iter().map(|(_, md)| parse(md)).collect() }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for (i, (title, _)) in PAGES.iter().enumerate() {
                ui.selectable_value(&mut self.page, i, *title);
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt(self.page).show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(760.0));
            for block in &self.parsed[self.page] {
                draw(ui, block);
            }
            ui.add_space(24.0);
        });
    }
}

fn draw(ui: &mut egui::Ui, block: &Block) {
    match block {
        Block::Heading(level, text) => {
            ui.add_space(if *level == 1 { 4.0 } else { 12.0 });
            let size = match level {
                1 => 24.0,
                2 => 18.0,
                _ => 15.0,
            };
            ui.label(RichText::new(text).size(size).strong());
            ui.add_space(4.0);
        }
        Block::Paragraph(text) => {
            ui.label(job(ui, text, 14.0, false));
            ui.add_space(6.0);
        }
        Block::Bullet(text) => {
            ui.horizontal_top(|ui| {
                ui.label("•");
                ui.label(job(ui, text, 14.0, false));
            });
        }
        Block::Numbered(num, text) => {
            ui.horizontal_top(|ui| {
                ui.label(RichText::new(num).strong());
                ui.label(job(ui, text, 14.0, false));
            });
        }
        Block::Code(code) => {
            egui::Frame::new().fill(ui.visuals().extreme_bg_color).inner_margin(8.0).corner_radius(4.0).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(code).monospace().size(12.5)).wrap());
            });
            ui.add_space(6.0);
        }
        Block::Table(rows) => {
            let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
            egui::Grid::new(ui.next_auto_id()).num_columns(cols).spacing([20.0, 6.0]).striped(true).show(ui, |ui| {
                for (r, row) in rows.iter().enumerate() {
                    for cell in row {
                        ui.label(job(ui, cell, 13.5, r == 0));
                    }
                    ui.end_row();
                }
            });
            ui.add_space(6.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_block_types() {
        let md = "# Title\n\nSome text\nover two lines.\n\n- one\n  wrapped\n- two\n\n1. first\n\n```\ncode here\n```\n\n| A | B |\n|---|---|\n| 1 | 2 |\n";
        let b = parse(md);
        assert_eq!(b[0], Block::Heading(1, "Title".into()));
        assert_eq!(b[1], Block::Paragraph("Some text over two lines.".into()));
        assert_eq!(b[2], Block::Bullet("one wrapped".into()));
        assert_eq!(b[3], Block::Bullet("two".into()));
        assert_eq!(b[4], Block::Numbered("1.".into(), "first".into()));
        assert_eq!(b[5], Block::Code("code here".into()));
        assert_eq!(b[6], Block::Table(vec![vec!["A".into(), "B".into()], vec!["1".into(), "2".into()]]));
    }

    #[test]
    fn inline_styles_are_split_out() {
        assert_eq!(
            inline("hold **Space** to use `claude` now"),
            [
                ("hold ".to_owned(), Style::Plain),
                ("Space".to_owned(), Style::Bold),
                (" to use ".to_owned(), Style::Plain),
                ("claude".to_owned(), Style::Code),
                (" now".to_owned(), Style::Plain),
            ]
        );
        assert_eq!(inline("a ** b"), [("a ** b".to_owned(), Style::Plain)]);
    }

    #[test]
    fn every_doc_page_parses_without_losing_content() {
        for (title, md) in PAGES {
            let blocks = parse(md);
            assert!(blocks.len() > 5, "{title} looks empty");
            assert!(matches!(blocks[0], Block::Heading(1, _)), "{title} should start with a title");
            let words = md.split_whitespace().count();
            let text: String = blocks
                .iter()
                .map(|b| match b {
                    Block::Heading(_, t) | Block::Paragraph(t) | Block::Bullet(t) | Block::Code(t) => t.clone(),
                    Block::Numbered(n, t) => format!("{n} {t}"),
                    Block::Table(rows) => rows.iter().flatten().cloned().collect::<Vec<_>>().join(" "),
                })
                .collect::<Vec<_>>()
                .join(" ");
            assert!(text.split_whitespace().count() * 10 > words * 8, "{title} lost text when parsed");
        }
    }
}
