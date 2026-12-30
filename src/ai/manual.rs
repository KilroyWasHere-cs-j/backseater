//! The aircraft manuals, searchable. Each aircraft has its own folder under
//! `supporting_files/module_docs/`; a question about one aircraft only ever sees the
//! documents in that folder.
//!
//! PDFs are converted with `pdftotext` and HTML is stripped to text. The text is cached
//! next to the source (`.cache/`), cut into passages and ranked with BM25.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::ai::stt::hide_window;
use crate::dcs::aircraft::AircraftType;

/// Aim for passages about this long (characters).
const PASSAGE_CHARS: usize = 1500;
const K1: f32 = 1.5;
const B: f32 = 0.75;

pub fn docs_root() -> PathBuf {
    crate::utils::paths::supporting_files().join("module_docs")
}

pub struct Passage {
    /// Source document, e.g. "DCS F-16C Viper Guide".
    pub source: String,
    /// What a search balances on: the top-level folder for a manual split over many pages, else the document.
    pub group: String,
    /// Where in it, e.g. "page 212" (or "part 14" for documents without pages).
    pub place: String,
    pub text: String,
    terms: HashMap<String, u32>,
    len: usize,
}

pub struct Manual {
    passages: Vec<Passage>,
    /// How many passages contain each term.
    doc_freq: HashMap<String, usize>,
    avg_len: f32,
}

impl Manual {
    /// Load every document for `aircraft`. Errors if it has no documents or none can be read.
    pub fn load(aircraft: AircraftType) -> Result<Self, String> {
        let dir = aircraft.docs_dir().ok_or("no manual is set up for this aircraft")?;
        Self::load_dir(&docs_root().join(dir))
    }

    pub fn load_dir(dir: &Path) -> Result<Self, String> {
        let mut files = Vec::new();
        collect_documents(dir, 0, &mut files);
        files.sort();
        if files.is_empty() {
            return Err(format!("no PDF or HTML manuals in {}", dir.display()));
        }

        let mut passages = Vec::new();
        let mut problems = Vec::new();
        for file in &files {
            match document_text(file) {
                Ok(text) => {
                    let (source, group) = names(dir, file);
                    passages.extend(split(&source, &group, &text, file_is_paged(file)));
                }
                Err(e) => problems.push(format!("{}: {e}", file.display())),
            }
        }
        if passages.is_empty() {
            return Err(problems.join("; "));
        }
        for p in &problems {
            eprintln!("manual: skipped {p}");
        }
        Ok(Self::index(passages))
    }

    fn index(mut passages: Vec<Passage>) -> Self {
        let mut doc_freq: HashMap<String, usize> = HashMap::new();
        let mut total = 0usize;
        for p in &mut passages {
            let tokens = tokenize(&p.text);
            p.len = tokens.len();
            total += p.len;
            for t in tokens {
                *p.terms.entry(t).or_insert(0) += 1;
            }
            for t in p.terms.keys() {
                *doc_freq.entry(t.clone()).or_insert(0) += 1;
            }
        }
        let avg_len = (total as f32 / passages.len().max(1) as f32).max(1.0);
        Self { passages, doc_freq, avg_len }
    }

    /// The `n` passages that best match `question`, best first.
    pub fn search(&self, question: &str, n: usize) -> Vec<&Passage> {
        let query: HashSet<String> = tokenize(question).into_iter().collect();
        let total = self.passages.len() as f32;
        let mut scored: Vec<(f32, &Passage)> = self
            .passages
            .iter()
            .map(|p| {
                let score = query
                    .iter()
                    .filter_map(|t| {
                        let tf = *p.terms.get(t)? as f32;
                        let df = *self.doc_freq.get(t)? as f32;
                        let idf = ((total - df + 0.5) / (df + 0.5) + 1.0).ln();
                        Some(idf * tf * (K1 + 1.0) / (tf + K1 * (1.0 - B + B * p.len as f32 / self.avg_len)))
                    })
                    .sum();
                (score, p)
            })
            .filter(|(s, _)| *s > 0.0)
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        scored.into_iter().take(n).map(|(_, p)| p).collect()
    }

    /// Like [`search`](Self::search), but every document that matches at all gets at least
    /// `per_source` of the `n` places, so a big manual cannot crowd out a small guide.
    pub fn search_balanced(&self, question: &str, n: usize, per_source: usize) -> Vec<&Passage> {
        let ranked = self.search(question, usize::MAX);
        let mut seen: HashMap<&str, usize> = HashMap::new();
        let mut chosen: Vec<&Passage> = Vec::new();
        for p in &ranked {
            let count = seen.entry(p.group.as_str()).or_insert(0);
            if *count < per_source && chosen.len() < n {
                *count += 1;
                chosen.push(p);
            }
        }
        for p in &ranked {
            if chosen.len() >= n {
                break;
            }
            if !chosen.iter().any(|c| std::ptr::eq(*c, *p)) {
                chosen.push(p);
            }
        }
        // Keep best-first order overall.
        chosen.sort_by_key(|c| ranked.iter().position(|r| std::ptr::eq(*r, *c)));
        chosen
    }

    pub fn len(&self) -> usize {
        self.passages.len()
    }
}

#[derive(PartialEq)]
enum Kind {
    Pdf,
    Html,
}

fn kind(p: &Path) -> Option<Kind> {
    match p.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "pdf" => Some(Kind::Pdf),
        "html" | "htm" => Some(Kind::Html),
        _ => None,
    }
}

/// Pages that are navigation or scaffolding in an HTML manual, not content.
const SKIP_PAGES: &[&str] = &["404", "print_page", "search", "test", "procedure_old", "index", "credits"];

/// Every PDF and HTML file under `dir`, looking in sub-folders too (a manual saved as many pages).
fn collect_documents(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for path in entries.filter_map(|e| e.ok().map(|e| e.path())) {
        let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            if depth < 5 {
                collect_documents(&path, depth + 1, out);
            }
        } else if kind(&path).is_some() {
            let stem = path.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
            if depth > 0 && SKIP_PAGES.contains(&stem.as_str()) {
                continue;
            }
            out.push(path);
        }
    }
}

/// Does this folder, or one below it, hold a PDF or HTML file?
pub fn has_documents(dir: &Path) -> bool {
    let mut found = Vec::new();
    collect_documents(dir, 0, &mut found);
    !found.is_empty()
}

/// (what to call the document, what to balance searches on). A file in a sub-folder is named by
/// its path inside the module and grouped by its top-level folder.
fn names(root: &Path, file: &Path) -> (String, String) {
    let rel = file.strip_prefix(root).unwrap_or(file);
    let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    if parts.len() <= 1 {
        let name = source_name(file);
        return (name.clone(), name);
    }
    let stem = source_name(file);
    let folders = parts[..parts.len() - 1].join(" > ");
    (format!("{folders} > {stem}"), parts[0].clone())
}

fn file_is_paged(p: &Path) -> bool {
    kind(p) == Some(Kind::Pdf)
}

fn source_name(p: &Path) -> String {
    p.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned())
}

/// The document's text, from the cache when it is up to date.
fn document_text(file: &Path) -> Result<String, String> {
    let cache_dir = file.parent().ok_or("no folder")?.join(".cache");
    let cache = cache_dir.join(format!("{}.v2.txt", source_name(file)));
    let mtime = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok();
    if let (Some(src), Some(cached)) = (mtime(file), mtime(&cache)) {
        if cached >= src {
            if let Ok(text) = fs::read_to_string(&cache) {
                return Ok(text);
            }
        }
    }
    let text = match kind(file) {
        Some(Kind::Pdf) => pdf_text(file)?,
        Some(Kind::Html) => html_to_text(&fs::read_to_string(file).map_err(|e| e.to_string())?),
        None => return Err("unsupported file type".into()),
    };
    let _ = fs::create_dir_all(&cache_dir);
    let _ = fs::write(&cache, &text);
    Ok(text)
}

/// Pages are separated by form feeds, as `pdftotext` writes them.
fn pdf_text(file: &Path) -> Result<String, String> {
    let out = std::env::temp_dir().join(format!("backseater-{}.txt", std::process::id()));
    let mut last_err = String::from("pdftotext not found (put pdftotext.exe on PATH, or in supporting_files/pdftotext/)");
    for exe in pdftotext_candidates() {
        let mut cmd = Command::new(&exe);
        cmd.args(["-enc", "UTF-8"]).arg(file).arg(&out);
        hide_window(&mut cmd);
        match cmd.output() {
            Ok(o) if o.status.success() => {
                let text = fs::read(&out).map_err(|e| e.to_string());
                let _ = fs::remove_file(&out);
                return Ok(String::from_utf8_lossy(&text?).into_owned());
            }
            Ok(o) => last_err = format!("pdftotext failed: {}", String::from_utf8_lossy(&o.stderr).trim()),
            Err(_) => {}
        }
    }
    Err(last_err)
}

fn pdftotext_candidates() -> Vec<PathBuf> {
    let mut v = vec![
        crate::utils::paths::supporting_files().join("pdftotext").join("pdftotext.exe"),
        PathBuf::from("pdftotext"),
    ];
    v.push(PathBuf::from(r"C:\Program Files\Git\ucrt64\bin\pdftotext.exe"));
    v
}

/// Strip an HTML page down to readable text: no scripts, styles or tags, common entities decoded.
pub fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 4);
    let bytes = html.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let rest = &html[i..];
            let lower: String = rest.chars().take(8).collect::<String>().to_ascii_lowercase();
            let skip_to = if lower.starts_with("<script") {
                Some("</script>")
            } else if lower.starts_with("<style") {
                Some("</style>")
            } else if lower.starts_with("<nav") {
                Some("</nav>") // the menu repeated on every page of a manual
            } else if lower.starts_with("<footer") {
                Some("</footer>")
            } else if rest.starts_with("<!--") {
                Some("-->")
            } else {
                None
            };
            if let Some(end) = skip_to {
                i += find_ci(rest, end).map_or(rest.len(), |p| p + end.len());
                continue;
            }
            let close = rest.find('>').map_or(rest.len(), |p| p + 1);
            let tag = lower.trim_start_matches('<').trim_start_matches('/');
            let block = ["p", "div", "br", "li", "tr", "h1", "h2", "h3", "h4", "h5", "h6", "section", "table", "ul", "ol", "pre"]
                .iter()
                .any(|t| tag.starts_with(t) && !tag[t.len()..].starts_with(|c: char| c.is_ascii_alphabetic()));
            out.push(if block { '\n' } else { ' ' });
            i += close;
        } else {
            let next = html[i..].find('<').map_or(html.len(), |p| i + p);
            out.push_str(&html[i..next]);
            i = next;
        }
    }
    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    // Bilingual pages (like the PoBit guide) carry every sentence in Chinese and English.
    // The questions are in English, so drop the Chinese rather than dilute every passage with it.
    let decoded: String = decoded.chars().filter(|c| !is_cjk(*c)).collect();
    decoded
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Chinese, Japanese and Korean characters and the full-width punctuation that goes with them.
fn is_cjk(c: char) -> bool {
    matches!(c, '\u{2E80}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}' | '\u{F900}'..='\u{FAFF}' | '\u{FF00}'..='\u{FFEF}')
}

fn find_ci(haystack: &str, needle: &str) -> Option<usize> {
    let (h, n) = (haystack.as_bytes(), needle.as_bytes());
    h.windows(n.len()).position(|w| w.eq_ignore_ascii_case(n))
}

/// Cut a document into passages. Paged documents (PDF) keep their page numbers.
fn split(source: &str, group: &str, text: &str, paged: bool) -> Vec<Passage> {
    let mut out = Vec::new();
    let mut part = 0;
    let sections: Vec<(String, &str)> = if paged {
        text.split('\x0c').enumerate().map(|(i, t)| (format!("page {}", i + 1), t)).collect()
    } else {
        vec![(String::new(), text)]
    };
    for (label, body) in sections {
        for chunk in chunks(body, PASSAGE_CHARS) {
            part += 1;
            let place = if paged { label.clone() } else { format!("part {part}") };
            out.push(Passage {
                source: source.to_owned(),
                group: group.to_owned(),
                place,
                text: if group != source { format!("[{source}]\n{chunk}") } else { chunk },
                terms: HashMap::new(),
                len: 0,
            });
        }
    }
    out
}

/// Pack lines into chunks of about `size` characters, never splitting a line.
fn chunks(text: &str, size: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if !cur.is_empty() && cur.len() + line.len() > size {
            out.push(std::mem::take(&mut cur));
        }
        cur.push_str(line);
        cur.push('\n');
    }
    if cur.trim().len() > 20 {
        out.push(cur);
    }
    out
}

const STOP: &[&str] = &[
    "a", "an", "the", "is", "are", "was", "do", "does", "did", "how", "what", "which", "when", "where", "why", "i", "me",
    "my", "you", "we", "to", "of", "in", "on", "for", "and", "or", "it", "its", "this", "that", "can", "should", "with",
    "at", "by", "be", "from", "as", "tell", "about", "please",
];

/// Lower-case alphanumeric words, minus filler. Hyphenated names split ("AIM-120" -> aim, 120).
pub fn tokenize(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .filter(|w| !STOP.contains(&w.as_str()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manual() -> Manual {
        Manual::index(split(
            "Guide",
            "Guide",
            "Landing gear handle: lower the gear below 300 knots.\n\x0cThe INS alignment takes about 4 minutes. Set the knob to NAV.\n\x0cRefuelling uses the receptacle on the spine.",
            true,
        ))
    }

    #[test]
    fn finds_the_right_page() {
        let m = manual();
        let hits = m.search("How long does INS alignment take?", 2);
        assert_eq!(hits[0].place, "page 2");
        assert_eq!(hits[0].source, "Guide");
    }

    #[test]
    fn unrelated_questions_find_nothing() {
        assert!(manual().search("quantum chromodynamics", 3).is_empty());
    }

    #[test]
    fn html_loses_tags_scripts_and_entities() {
        let t = html_to_text("<html><style>p{x:y}</style><body><h1>Gear</h1><p>Speed &lt; 300<b>kt</b></p><script>var a=1;</script></body></html>");
        assert_eq!(t, "Gear\nSpeed < 300 kt");
    }

    #[test]
    fn menus_and_footers_are_dropped() {
        let html = "<nav><ul><li>Startup</li><li>Landing</li></ul></nav><p>Throttle to IDLE.</p><footer>Copyright</footer>";
        assert_eq!(html_to_text(html), "Throttle to IDLE.");
    }

    #[test]
    fn bilingual_html_keeps_only_the_english() {
        let t = html_to_text("<p>在设置中选择 Uninstall 。 Select Uninstall.</p>");
        assert_eq!(t, "Uninstall Select Uninstall.");
    }

    #[test]
    fn hyphenated_names_split_into_words() {
        assert_eq!(tokenize("the AIM-120 missile"), ["aim", "120", "missile"]);
    }

    #[test]
    fn scoped_to_a_folder() {
        assert!(Manual::load(AircraftType::Unknown).is_err());
    }
}

#[cfg(test)]
mod live {
    use super::*;

    /// Needs the real manuals and pdftotext: `cargo test live_manuals -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_manuals() {
        for (ac, q) in [(AircraftType::F16, "How do I align the INS?"), (AircraftType::C130, "How do I start the engines?")] {
            let t = std::time::Instant::now();
            let m = Manual::load(ac).unwrap();
            println!("{ac:?}: {} passages in {:?}", m.len(), t.elapsed());
            for p in m.search(q, 3) {
                println!("  {} {} :: {}", p.source, p.place, p.text.lines().next().unwrap_or(""));
            }
        }
    }
}

#[cfg(test)]
mod live_pobit {
    use super::*;

    /// `cargo test live_pobit -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_pobit() {
        let m = Manual::load(AircraftType::F16).unwrap();
        for q in ["How do I install the PoBit F-16D rear seat and HUD TV?", "What does the PoBit installer do?"] {
            println!("Q: {q}");
            for p in m.search(q, 3) {
                println!("  {} {} :: {}", p.source, p.place, p.text.lines().next().unwrap_or(""));
            }
        }
    }
}

#[cfg(test)]
mod live_mix {
    use super::*;

    /// `cargo test live_mix -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_mix() {
        let m = Manual::load(AircraftType::F16).unwrap();
        for q in [
            "How do I employ the HARM?",
            "How do I use the AIM-120D datalink?",
            "How do I use the AGM-65 Maverick CPD target queue?",
            "What are the GBU-54 weapon modes?",
            "How do I use the JSOW?",
        ] {
            let hits = m.search_balanced(q, 8, 2);
            let pobit = hits.iter().filter(|p| p.source.starts_with("POBIT")).count();
            println!("{q} -> {pobit}/{} from PoBit", hits.len());
        }
    }
}

#[cfg(test)]
mod balance_tests {
    use super::*;

    #[test]
    fn a_small_guide_is_not_crowded_out() {
        let mut passages = Vec::new();
        for i in 0..20 {
            passages.extend(split("Big manual", "Big manual", &format!("harm missile {} {} {}", "harm ".repeat(i + 3), "x", "y"), false));
        }
        passages.extend(split("Small guide", "Small guide", "harm modes quick reference for the pod", false));
        let m = Manual::index(passages);
        let plain = m.search("harm", 5);
        assert!(plain.iter().all(|p| p.source == "Big manual"));
        let balanced = m.search_balanced("harm", 5, 2);
        assert!(balanced.iter().any(|p| p.source == "Small guide"));
        assert_eq!(balanced.len(), 5);
    }
}

#[cfg(test)]
mod live_modules {
    use super::*;

    /// Index every module folder and ask each a question: `cargo test live_modules -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_modules() {
        for (id, q) in [
            ("a10c", "How do I align the INS?"),
            ("ah64d", "How do I start the APU?"),
            ("f100d", "What is the engine start procedure?"),
            ("ch47f", "How do I start the APU?"),
            ("p47d", "How do I start the engine?"),
            ("f4u1d", "What are the engine start steps?"),
            ("spitfire", "How do I start the engine?"),
            ("f5e", "How do I do an engine start?"),
            ("mig29", "How do I start the engines?"),
            ("mi24p", "How do I start the engines?"),
            ("uh1h", "How do I start the engine?"),
            ("f104", "How do I start the engine?"),
        ] {
            let t = std::time::Instant::now();
            let m = Manual::load_dir(&docs_root().join(id)).unwrap();
            let hits = m.search_balanced(q, 6, 2);
            println!("\n{id}: {} passages in {:?}; '{q}' ->", m.len(), t.elapsed());
            for h in hits {
                println!("   {} [{}]: {}", h.source, h.place, h.text.chars().take(80).collect::<String>().replace('\n', " "));
            }
        }
    }
}
