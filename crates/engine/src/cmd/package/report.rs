//! The package's report: what the printer was asked for, and what is in the package.

use designcraft_doc::{Document, Intent, OutputKind, page};
use designcraft_geom::format_measure;
use serde_json::Value;

use super::fonts::FontRow;
use crate::cmd::preflight::{Issue, Resolved, counts, counts_text};

/// What the report says of one document.
pub(super) struct Section {
    /// Its file name in the package, in a report on several.
    pub(super) heading: Option<String>,
    /// The Document lines.
    pub(super) facts: Vec<(&'static str, String)>,
    pub(super) fonts: Vec<FontRow>,
    /// What is said of the placed PDFs whose fonts are not all known.
    pub(super) unsure: Vec<String>,
    pub(super) links: Vec<LinkLine>,
    pub(super) idml_layer_note: bool,
    /// From `ink.list`.
    pub(super) inks: Value,
    /// The stored print settings, as `key: value`.
    pub(super) print: Vec<String>,
    pub(super) pdf: Option<String>,
    pub(super) profile: Resolved,
    pub(super) issues: Result<Vec<Issue>, String>,
    pub(super) left_out: Vec<String>,
}

pub(super) struct LinkLine {
    pub(super) name: String,
    pub(super) status: String,
    pub(super) path: Option<String>,
    /// Its copy, relative to the package, when the packaged document links to it.
    pub(super) packaged: Option<String>,
}

/// The report's parts that are about the whole package.
pub(super) struct Report<'a> {
    pub(super) instructions: &'a [(&'static str, String)],
    pub(super) title: &'a str,
    pub(super) created: &'a str,
    pub(super) sections: &'a [Section],
    pub(super) warnings: &'a [String],
    /// Every file, relative to the package.
    pub(super) files: &'a [String],
}

/// The Document lines of `d`, whose file is `file`.
pub(super) fn document_facts(d: &Document, file: &str) -> Vec<(&'static str, String)> {
    let st = &d.settings;
    let (across, down) = (st.horizontal_units, st.vertical_units);
    let page: Option<&page::Page> = d.spreads.iter().flat_map(|sp| &sp.pages).next();
    let (w, h) = page.map_or((st.page_width, st.page_height), |p| (p.width, p.height));
    let mixed = d.spreads.iter().flat_map(|sp| &sp.pages).any(|p| (p.width - w).abs() > 0.01 || (p.height - h).abs() > 0.01);
    let edges = |[top, bottom, inside, outside]: [f64; 4]| {
        format!(
            "top {}, bottom {}, inside {}, outside {}",
            format_measure(top, down),
            format_measure(bottom, down),
            format_measure(inside, across),
            format_measure(outside, across)
        )
    };
    let intent = match st.intent {
        Intent::Print => "print",
        Intent::Web => "web",
        Intent::Mobile => "mobile",
    };
    let size = format!("{} x {}{}", format_measure(w, across), format_measure(h, down), if mixed { " (the first page; others differ)" } else { "" });
    vec![
        ("File", file.to_owned()),
        ("Pages", d.page_count().to_string()),
        ("Page size", size),
        ("Bleed", edges(st.bleed)),
        ("Slug", edges(st.slug)),
        ("Colour intent", intent.to_owned()),
    ]
}

/// The print settings kept with `d`, one line each.
pub(super) fn print_settings(d: &Document) -> Vec<String> {
    let shown = |v: &Value| v.as_str().map_or_else(|| v.to_string(), str::to_owned);
    d.settings.output.get(OutputKind::Print).into_iter().flat_map(|o| &o.0).map(|(key, v)| format!("{key}: {}", one_line(&shown(v)))).collect()
}

/// `text` with its line breaks as spaces: a name or a message has one line in the report.
fn one_line(text: &str) -> String {
    text.split(['\n', '\r']).map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")
}

/// `title` over the `lines`, each indented; nothing without lines.
fn block(out: &mut String, title: &str, lines: impl IntoIterator<Item = String>) {
    let mut lines = lines.into_iter().peekable();
    if lines.peek().is_none() {
        return;
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(title);
    out.push('\n');
    for line in lines {
        out.push_str("  ");
        out.push_str(&line.replace(['\n', '\r'], " "));
        out.push('\n');
    }
}

impl Report<'_> {
    pub(super) fn text(&self) -> String {
        let mut out = String::new();
        if !self.instructions.is_empty() {
            out.push_str("Printing Instructions\n");
            for (label, text) in self.instructions {
                // A text of several lines goes on under its label.
                let text = text.replace("\r\n", "\n").replace('\r', "\n");
                let mut lines = text.trim().lines();
                out.push_str(&format!("  {label}: {}\n", lines.next().unwrap_or("").trim_end()));
                for line in lines {
                    out.push_str(format!("    {}", line.trim_end()).trim_end());
                    out.push('\n');
                }
            }
        }
        block(&mut out, &format!("Package report: {}", one_line(self.title)), [format!("Created: {}", self.created)]);
        for section in self.sections {
            section.write(&mut out);
        }
        block(&mut out, "Warnings", self.warnings.iter().cloned());
        block(&mut out, "Package contents", self.files.iter().cloned());
        out
    }
}

impl Section {
    fn write(&self, out: &mut String) {
        if let Some(heading) = &self.heading {
            let heading = one_line(heading);
            out.push_str(&format!("\n{heading}\n{}\n", "=".repeat(heading.chars().count().min(72))));
        }
        block(out, "Document", self.facts.iter().map(|(name, value)| format!("{name}: {value}")));
        let named = self.fonts.iter().filter(|f| f.is_named());
        block(out, "Fonts", named.map(FontRow::line));
        block(out, "Fallback fonts (for characters the fonts above lack)", self.fonts.iter().filter(|f| f.is_fallback()).map(FontRow::line));
        let in_pdfs = self.fonts.iter().filter(|f| f.is_in_placed_pdf()).map(FontRow::line);
        block(out, "Fonts placed PDFs use and don't embed", in_pdfs.chain(self.unsure.iter().cloned()));
        let links = self.links.iter().flat_map(|l| {
            let from = l.path.iter().map(|path| format!("  from {}", one_line(path)));
            let to = l.packaged.iter().map(|path| format!("  in the package: {path}"));
            std::iter::once(format!("{} ({})", l.name, l.status)).chain(from).chain(to)
        });
        block(out, "Links", links);
        if self.idml_layer_note {
            let note = "The IDML copy shows the placed PDFs with their files' own layer settings. The DesignCraft document keeps each placement's Object Layer Options choice.";
            block(out, "Placed PDF layers", [note.to_owned()]);
        }
        block(out, "Inks", ink_lines(&self.inks));
        let none = || vec!["No print settings stored".to_owned()];
        let print = if self.print.is_empty() { none() } else { self.print.clone() };
        block(out, "Print settings", print.into_iter().chain(self.pdf.clone()));
        let profile = one_line(&self.profile.name);
        match &self.issues {
            Ok(issues) => {
                let (errors, warnings) = counts(issues);
                let title = format!("Preflight: {} (profile {profile})", counts_text(errors, warnings));
                if issues.is_empty() {
                    out.push_str(&format!("\n{title}\n"));
                }
                block(out, &title, issues.iter().map(|i| i.message.clone()));
            }
            Err(why) => block(out, "Preflight", [format!("the document could not be checked: {why}")]),
        }
        block(out, &format!("Left out: hidden or non-printing content ({})", self.left_out.len()), self.left_out.iter().cloned());
    }
}

/// The inks of `ink.list`, process inks first.
fn ink_lines(inks: &Value) -> Vec<String> {
    let all = inks["allToProcess"] == true;
    let rows = inks["inks"].as_array().map(Vec::as_slice).unwrap_or_default();
    let line = |ink: &Value| {
        let name = ink["name"].as_str().unwrap_or("");
        if ink["kind"] == "process" {
            return format!("{name} (process)");
        }
        let converted = all || ink["process"] == true;
        format!("{name} (spot{})", if converted { ", converted to process" } else { "" })
    };
    let (process, spot): (Vec<&Value>, Vec<&Value>) = rows.iter().partition(|ink| ink["kind"] == "process");
    process.into_iter().chain(spot).map(line).collect()
}
