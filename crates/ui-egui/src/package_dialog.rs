//! File › Package…: InDesign's Package dialog. Summary counts what the package carries (fonts,
//! links and images, inks), with a warning where something is missing or modified; Fonts, Links
//! and Images and Colors and Inks list them (Show Problems Only). Package… asks for the folder to
//! create and writes the package (`file.package`), after the Printing Instructions when Create
//! Printing Instructions is on.

use serde_json::{Value, json};

use crate::DesignApp;
use crate::app::file_dialogs::Bound;
use crate::dialogs::Dialog;

mod form;

/// The Package dialog's id.
pub const ID: &str = "package";
/// The Printing Instructions dialog's id.
pub const INSTRUCTIONS: &str = "printingInstructions";

/// The dialog's pages: (key, label).
const PAGES: [(&str, &str); 4] = [("summary", "Summary"), ("fonts", "Fonts"), ("links", "Links and Images"), ("inks", "Colors and Inks")];

/// The process inks every package prints with.
const PROCESS_INKS: [&str; 4] = ["Process Cyan", "Process Magenta", "Process Yellow", "Process Black"];

/// The Printing Instructions' fields: (key, label, lines).
const INSTRUCTION_FIELDS: [(&str, &str, usize); 7] = [
    ("contact", "Contact:", 1),
    ("company", "Company:", 1),
    ("address", "Address:", 3),
    ("phone", "Phone:", 1),
    ("fax", "Fax:", 1),
    ("email", "Email:", 1),
    ("instructions", "Instructions:", 4),
];

/// Open the Package dialog on its Summary, with the document's fonts, links and spot inks.
pub fn open(app: &mut DesignApp) -> Result<(), String> {
    if app.session.active().is_none() {
        return Err("no document open".into());
    }
    let fonts: Vec<Value> = app
        .session
        .execute("font.list", &json!({}))
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .iter()
        // Fonts only unused styles name are not in the document's text.
        .filter(|f| f["inStylesOnly"] != true)
        .map(|f| {
            let status = font_status(f);
            let name = format!("{} {}", f["family"].as_str().unwrap_or(""), f["style"].as_str().unwrap_or("")).trim().to_string();
            json!({"name": name, "source": f["source"].as_str().unwrap_or(""), "status": status})
        })
        .collect();
    let links: Vec<Value> = app
        .session
        .execute("links.list", &json!({}))
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .map(|l| {
            let page = l["uses"].as_array().and_then(|u| u.iter().find_map(|u| u["page"].as_str())).unwrap_or("");
            json!({"name": l["name"].as_str().unwrap_or(""), "page": page, "status": l["status"].as_str().unwrap_or("ok")})
        })
        .collect();
    // Spot inks, of swatches and of placed graphics (`other`), print on their own plates unless
    // the Ink Manager makes them process.
    let inks = app.session.execute("ink.list", &json!({})).unwrap_or_default();
    let all_process = inks["allToProcess"].as_bool().unwrap_or(false);
    let spot: Vec<Value> = inks["inks"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|i| !all_process && i["kind"] != "process" && !i["process"].as_bool().unwrap_or(false))
                .filter_map(|i| i["name"].as_str())
                .map(|n| json!(n))
                .collect()
        })
        .unwrap_or_default();
    // The packaged PDF's preset: the one last used for Export PDF, as InDesign suggests it.
    let last = app.ui.pdf_export.preset.clone();
    let preset = crate::dialogs::pdf_presets().find(|p| *p == last).unwrap_or("Desktop Printing");
    let doc = app.session.active().map(|d| d.uid);
    app.ui.dialog = Some(Dialog::new(
        ID,
        json!({"page": "summary", "doc": doc, "fonts": fonts, "links": links, "spot": spot, "instructions": false, "idml": true, "pdf": false,
            "pdfPreset": preset, "problemsOnly": false}),
    ));
    Ok(())
}

/// A `font.list` entry's status here: a missing font, or a style its family lacks, is missing
/// (as `file.package` counts them); a style it stands in for is substituted.
fn font_status(f: &Value) -> &'static str {
    if f["missing"].as_bool().unwrap_or(false) || f["styleMissing"].as_bool().unwrap_or(false) {
        "missing"
    } else if f["matchStatus"] == "styleSubstitute" {
        "substituted"
    } else {
        "ok"
    }
}

/// The document the dialog was opened on is still the active one (automation can switch
/// documents while it is open, and the package must be of the one summarised).
fn same_document(app: &DesignApp, d: &Dialog) -> Result<(), String> {
    match app.session.active() {
        Some(doc) if d.fields.get("doc").and_then(Value::as_u64) == Some(doc.uid) => Ok(()),
        _ => Err("the active document changed after the Package dialog opened".into()),
    }
}

/// The page the dialog shows.
fn page_of(d: &Dialog) -> String {
    d.fields.get("page").and_then(Value::as_str).unwrap_or("summary").to_string()
}

fn rows(d: &Dialog, key: &str) -> Vec<Value> {
    d.fields.get(key).and_then(Value::as_array).cloned().unwrap_or_default()
}

/// How many of `rows` have one of `statuses`.
fn count(rows: &[Value], statuses: &[&str]) -> usize {
    rows.iter().filter(|r| r["status"].as_str().is_some_and(|s| statuses.contains(&s))).count()
}

/// The Summary's lines: (text, whether it warns).
fn summary_lines(lang: &str, d: &Dialog) -> Vec<(String, bool)> {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_string();
    let (fonts, links) = (rows(d, "fonts"), rows(d, "links"));
    let missing_fonts = count(&fonts, &["missing"]);
    let (modified, missing) = (count(&links, &["modified"]), count(&links, &["missing"]));
    vec![
        (
            tr("Fonts: {used} in use, {missing} unavailable")
                .replace("{used}", &fonts.len().to_string())
                .replace("{missing}", &missing_fonts.to_string()),
            missing_fonts > 0,
        ),
        (
            tr("Links and Images: {found} linked, {modified} changed, {missing} not found")
                .replace("{found}", &links.len().to_string())
                .replace("{modified}", &modified.to_string())
                .replace("{missing}", &missing.to_string()),
            modified + missing > 0,
        ),
        (tr("Embedded images: {embedded}").replace("{embedded}", &count(&links, &["embedded"]).to_string()), false),
        (
            tr("Colors and Inks: {process} process, {spot} spot")
                .replace("{process}", &PROCESS_INKS.len().to_string())
                .replace("{spot}", &rows(d, "spot").len().to_string()),
            false,
        ),
    ]
}

/// How a status is shown: coloured with the theme's warning or error colour.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Level {
    Warn,
    Bad,
}

fn status_text(lang: &str, status: &str) -> (String, Option<Level>) {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_string();
    match status {
        "missing" => (format!("\u{26A0} {}", tr("Missing")), Some(Level::Bad)),
        "modified" => (format!("\u{25B2} {}", tr("Modified")), Some(Level::Warn)),
        "substituted" => (tr("Substituted"), Some(Level::Warn)),
        "embedded" => (tr("Embedded"), None),
        _ => (tr("OK"), None),
    }
}

/// A page's list: its id, column headers and rows (each with the level of its status, which is its last cell).
struct Listed {
    id: &'static str,
    header: Vec<String>,
    rows: Vec<(Vec<String>, Option<Level>)>,
}

/// The list the page `page` shows (Fonts, Links and Images, Colors and Inks); `None` for the Summary.
fn page_table(lang: &str, d: &Dialog, page: &str) -> Option<Listed> {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_string();
    let problems_only = d.b("problemsOnly");
    Some(match page {
        "fonts" => {
            let rows = rows(d, "fonts")
                .iter()
                .filter(|f| !problems_only || f["status"] != "ok")
                .map(|f| {
                    let (status, level) = status_text(lang, f["status"].as_str().unwrap_or("ok"));
                    let source = match f["source"].as_str().unwrap_or("") {
                        "bundled" => tr("Bundled"),
                        "installed" => tr("Installed"),
                        "document" => tr("Document"),
                        "added" => tr("Added"),
                        _ => String::new(),
                    };
                    (vec![f["name"].as_str().unwrap_or("").to_string(), source, status], level)
                })
                .collect();
            Listed { id: "package_fonts", header: vec![tr("Name"), tr("Source"), tr("Status")], rows }
        }
        "links" => {
            let rows = rows(d, "links")
                .iter()
                .filter(|l| !problems_only || matches!(l["status"].as_str(), Some("missing" | "modified")))
                .map(|l| {
                    let (status, level) = status_text(lang, l["status"].as_str().unwrap_or("ok"));
                    (vec![l["name"].as_str().unwrap_or("").to_string(), l["page"].as_str().unwrap_or("").to_string(), status], level)
                })
                .collect();
            Listed { id: "package_links", header: vec![tr("Name"), tr("Page"), tr("Status")], rows }
        }
        "inks" => {
            let spot = rows(d, "spot");
            let mut inks: Vec<_> = PROCESS_INKS.iter().map(|n| (vec![tr(n), tr("Process")], None)).collect();
            inks.extend(spot.iter().filter_map(Value::as_str).map(|n| (vec![n.to_string(), tr("Spot")], None)));
            // The ink's kind: the "Type:" key (the "Type" key is the menu's, which reads Text).
            let kind = tr("Type:").trim_end_matches([':', '：']).trim_end().to_string();
            Listed { id: "package_inks", header: vec![tr("Name"), kind], rows: inks }
        }
        _ => return None,
    })
}

/// The `pdf` of `file.package`: false, or the options of the chosen PDF preset.
fn pdf_param(d: &Dialog) -> Value {
    if d.b("pdf") { crate::dialogs::pdf_preset_params(&d.s("pdfPreset")) } else { json!(false) }
}

/// Package…: the Printing Instructions first when asked for, else the folder.
pub fn confirm(app: &mut DesignApp, d: &Dialog) -> Result<Value, String> {
    same_document(app, d)?;
    // Errors are said before the instructions and the folder are asked for.
    let d = match crate::preflight_output::hold(app, d.clone()) {
        Ok(d) => d,
        Err(held) => return held,
    };
    let (idml, pdf) = (d.b("idml"), pdf_param(&d));
    if d.b("instructions") {
        app.ui.dialog = Some(Dialog::new(INSTRUCTIONS, json!({"idml": idml, "pdf": pdf, "doc": d.fields.get("doc")})));
        return Ok(Value::Null);
    }
    package_to_folder(app, idml, pdf, None, d)
}

/// The instructions as they go into the package's Instructions.txt: the contact lines, then the
/// instructions. Empty fields are left out.
fn instructions_text(d: &Dialog) -> String {
    let mut out = String::new();
    for (key, label) in
        [("contact", "Contact"), ("company", "Company"), ("address", "Address"), ("phone", "Phone"), ("fax", "Fax"), ("email", "Email")]
    {
        let v = d.s(key);
        let v = v.trim();
        if !v.is_empty() {
            out += &format!("{label}: {}\n", v.replace('\n', "\n  "));
        }
    }
    let ins = d.s("instructions");
    if !ins.trim().is_empty() {
        if !out.is_empty() {
            out.push('\n');
        }
        out += ins.trim();
        out.push('\n');
    }
    out
}

/// Continue: the folder, with the instructions.
pub fn confirm_instructions(app: &mut DesignApp, d: &Dialog) -> Result<Value, String> {
    same_document(app, d)?;
    let text = instructions_text(d);
    package_to_folder(app, d.b("idml"), d.fields.get("pdf").cloned().unwrap_or(json!(false)), Some(text).filter(|t| !t.is_empty()), d.clone())
}

/// Ask for the folder to create ("<title> Folder") and package the document into it once it is
/// chosen (Cancel packages nothing). Packaging that fails reopens `asking`, the dialog that asked,
/// with its options. `pdf`:
/// false, true or the PDF's `file.exportPdf` options.
pub fn package_to_folder(app: &mut DesignApp, idml: bool, pdf: Value, instructions: Option<String>, asking: Dialog) -> Result<Value, String> {
    let name = app.session.active().map(|d| format!("{} Folder", d.doc.title)).unwrap_or_default();
    app.ask_save(&name, Bound::Document, move |app, dir| {
        let mut p = json!({"dir": dir, "idml": idml, "pdf": pdf});
        if let Some(t) = instructions {
            p["instructions"] = json!(t);
        }
        let r = app.run("file.package", p);
        match &r {
            Ok(v) => app.status(
                crate::i18n::tr(&app.ui.language, "Packaged {count} files into {dir}")
                    .replace("{count}", &v["files"].as_array().map_or(0, |f| f.len()).to_string())
                    .replace("{dir}", v["dir"].as_str().unwrap_or("")),
            ),
            Err(_) if app.ui.dialog.is_none() => app.ui.dialog = Some(asking),
            Err(_) => {}
        }
        r
    })
}

/// The Package dialog on the framework's dialog host.
pub(crate) const FORM: crate::dialogs::framework::Form = crate::dialogs::framework::Form::new(form::package).width(720.0);
/// The Printing Instructions dialog on the framework's dialog host.
pub(crate) const INSTRUCTIONS_FORM: crate::dialogs::framework::Form = crate::dialogs::framework::Form::new(form::instructions).width(520.0);

#[cfg(test)]
mod tests;

#[cfg(not(target_arch = "wasm32"))]
#[cfg(test)]
mod framework_tests;

#[cfg(not(target_arch = "wasm32"))]
#[cfg(test)]
mod successor_tests;
