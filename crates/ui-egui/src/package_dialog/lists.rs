//! What the Package dialog says: the lists of `package.inventory` in words.

use serde_json::{Value, json};

use super::of_document;
use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::i18n::tr;

/// The answer of `package.inventory`.
pub(super) const INVENTORY: &str = "inventory";
/// The number of the reading that brings the next one; not there when none is awaited.
pub(super) const READING: &str = "reading";
/// The uid of the document that was active when [`HERE`] was found.
const ACTIVE: &str = "active";
/// Which document of the book is the active one (its index).
const HERE: &str = "here";
/// How a row of a closed document says why it can't be repaired.
const OPEN_FIRST: &str = "Open the document to repair it";

/// The parameters of `package.inventory` for what dialog `d` is about.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn inventory_params(d: &Dialog) -> Value {
    match d.s("scope").as_str() {
        "book" => json!({"scope": "book"}),
        "selected" => json!({"documents": d.fields.get("documents")}),
        _ => json!({"scope": "document"}),
    }
}

/// Takes `found`, the answer of `package.inventory`, for what dialog `d` lists.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn arrived(app: &DesignApp, d: &mut Dialog, found: Value) {
    d.fields.insert(INVENTORY.into(), found);
    d.fields.remove(ACTIVE);
    follow_active(app, d);
}

/// Whether there is anything to list yet.
pub(super) fn is_read(d: &Dialog) -> bool {
    d.fields.contains_key(INVENTORY)
}

/// Notes which document of the book is active, once another one became it: only its links can be repaired.
pub(super) fn follow_active(app: &DesignApp, d: &mut Dialog) {
    let active = json!(app.session.active().map(|st| st.uid));
    if of_document(d) || d.fields.get(ACTIVE) == Some(&active) {
        return;
    }
    let real = |path: &str| std::fs::canonicalize(path).unwrap_or_else(|_| path.into());
    let path = app.session.active().and_then(|st| st.path.as_deref()).map(real);
    let here = documents(d).iter().find(|doc| path.is_some() && doc["file"].as_str().map(real) == path).map(|doc| doc["index"].clone());
    d.fields.insert(HERE.into(), here.unwrap_or_default());
    d.fields.insert(ACTIVE.into(), active);
}

/// The rows of the inventory's list `list`: `documents`, `fonts`, `links` or `inks`.
pub(super) fn rows<'a>(d: &'a Dialog, list: &str) -> &'a [Value] {
    d.fields.get(INVENTORY).and_then(|found| found[list].as_array()).map(Vec::as_slice).unwrap_or_default()
}

fn documents(d: &Dialog) -> &[Value] {
    rows(d, "documents")
}

/// Whether `row` is of the active document, where its link can be repaired.
pub(super) fn is_here(d: &Dialog, row: &Value) -> bool {
    of_document(d) || (!row["document"].is_null() && d.fields.get(HERE) == Some(&row["document"]))
}

/// Whether the link of `row` needs a repair.
pub(super) fn needs_repair(row: &Value) -> bool {
    row["status"] == "missing" || row["status"] == "modified"
}

/// What tells the link of `row` from the others of the inventory.
pub(super) fn link_key(row: &Value) -> String {
    let id = if row["story"].is_null() { format!("asset {}", row["asset"]) } else { format!("story {}", row["story"]) };
    if row["document"].is_null() { id } else { format!("{} {id}", row["document"]) }
}

/// How many of `rows` have one of `statuses`.
fn count(rows: &[Value], statuses: &[&str]) -> usize {
    rows.iter().filter(|r| r["status"].as_str().is_some_and(|s| statuses.contains(&s))).count()
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

/// Scope: what is packaged.
pub(super) fn scope(lang: &str, d: &Dialog) -> String {
    let scope = match d.s("scope").as_str() {
        "book" => "Book",
        "selected" => "Selected documents",
        _ => "Entire Publication",
    };
    tr(lang, scope).to_owned()
}

/// The Summary's lines: (text, whether it warns).
pub(super) fn summary_lines(lang: &str, d: &Dialog) -> Vec<(String, bool)> {
    let line = |s: &str, numbers: &[(&str, usize)]| {
        numbers.iter().fold(tr(lang, s).to_owned(), |line, (key, n)| line.replace(&format!("{{{key}}}"), &n.to_string()))
    };
    let (fonts, links, inks) = (rows(d, "fonts"), rows(d, "links"), rows(d, "inks"));
    // Text in a style its family lacks is drawn in another one.
    let missing_fonts = count(fonts, &["missing", "substituted"]);
    let (modified, missing) = (count(links, &["modified"]), count(links, &["missing"]));
    let rgb = links.iter().filter(|l| l["rgbInPrint"] == true).count();
    let unsure = links.iter().filter(|l| l["fontsUnsure"] == true).count();
    let process = inks.iter().filter(|i| i["kind"] == "process").count();
    let spot = inks.iter().filter(|i| i["kind"] == "spot" && i["toProcess"] != true).count();
    let mut out = vec![
        (line("Fonts: {used} in use, {missing} unavailable", &[("used", fonts.len()), ("missing", missing_fonts)]), missing_fonts > 0),
        (
            line(
                "Links and Images: {found} linked, {modified} changed, {missing} not found",
                &[("found", links.len()), ("modified", modified), ("missing", missing)],
            ),
            modified + missing > 0,
        ),
        (line("RGB images: {rgb}", &[("rgb", rgb)]), rgb > 0),
        (line("Embedded images: {embedded}", &[("embedded", count(links, &["embedded"]))]), false),
        (line("Colors and Inks: {process} process, {spot} spot", &[("process", process), ("spot", spot)]), false),
    ];
    if unsure > 0 {
        out.insert(1, (line("PDFs whose fonts were not all checked: {unsure}", &[("unsure", unsure)]), true));
    }
    if let Some(found) = d.fields.get(INVENTORY) {
        out.push(preflight_line(lang, &found["preflight"]));
    }
    out
}

/// What `preflight` of the inventory or of one of its documents says, and whether it warns.
fn preflight_line(lang: &str, preflight: &Value) -> (String, bool) {
    let n = |key: &str| preflight[key].as_u64().unwrap_or(0);
    let unchecked = preflight["unchecked"].as_array().map(|names| names.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "));
    let text = match (preflight["error"].as_str(), unchecked.filter(|names| !names.is_empty())) {
        (Some(why), _) => return (tr(lang, "Preflight could not check: {error}").replace("{error}", why), true),
        (None, Some(names)) => tr(lang, "Preflight errors: {errors}, warnings: {warnings}; not checked: {names}").replace("{names}", &names),
        (None, None) => tr(lang, "Preflight errors: {errors}, warnings: {warnings}").to_owned(),
    };
    let warns = n("errors") + n("warnings") > 0 || preflight["unchecked"].as_array().is_some_and(|names| !names.is_empty());
    (text.replace("{errors}", &n("errors").to_string()).replace("{warnings}", &n("warnings").to_string()), warns)
}

/// A line for each document of a book, and whether it warns.
pub(super) fn document_lines(lang: &str, d: &Dialog) -> Vec<(String, bool)> {
    if of_document(d) {
        return Vec::new();
    }
    let problems = |list: &str, doc: &Value| rows(d, list).iter().filter(|r| r["document"] == doc["index"] && r["problem"] == true).count();
    let line = |doc: &Value| {
        let (fonts, links) = (problems("fonts", doc), problems("links", doc));
        let (preflight, warns) = preflight_line(lang, &doc["preflight"]);
        let text = tr(lang, "{name}: font problems: {fonts}, link problems: {links}. {preflight}")
            .replace("{fonts}", &fonts.to_string())
            .replace("{links}", &links.to_string())
            .replace("{preflight}", &preflight)
            .replace("{name}", text(doc, "title"));
        (text, warns || fonts + links > 0)
    };
    documents(d).iter().map(line).collect()
}

/// A page's list: its id, column headers and rows.
pub(super) struct Listed {
    pub(super) id: &'static str,
    pub(super) header: Vec<String>,
    pub(super) rows: Vec<Row>,
}

pub(super) struct Row {
    pub(super) key: String,
    /// A cell for each header.
    pub(super) cells: Vec<String>,
    /// A line under the first cell.
    pub(super) note: Option<String>,
    /// The row for a screen reader: its cells, without the marks.
    pub(super) spoken: String,
}

/// The list page `page` shows (Fonts, Links and Images, Colors and Inks); `None` for the Summary.
pub(super) fn page_table(lang: &str, d: &Dialog, page: &str) -> Option<Listed> {
    let say = |s: &str| tr(lang, s).to_owned();
    let problems_only = d.b("problemsOnly");
    let shown = |list: &str| rows(d, list).iter().filter(move |r| !problems_only || r["problem"] == true);
    let in_book = !of_document(d);
    let headers = |names: &[&str]| {
        let mut header: Vec<String> = names.iter().map(|name| say(name)).collect();
        if in_book {
            header.insert(1, say("Document"));
        }
        header
    };
    let document = |row: &Value| documents(d).iter().find(|doc| in_book && doc["index"] == row["document"]).map(|doc| text(doc, "title").to_owned());
    Some(match page {
        "fonts" => {
            let row = |(at, f): (usize, &Value)| {
                let name = format!("{} {}", text(f, "family"), text(f, "style")).trim().to_owned();
                let uses: Vec<&str> = f["uses"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|u| tr(lang, use_words(u))).collect();
                let cells = [say(source_words(text(f, "source"))), uses.join(", "), say(licence_words(text(f, "licence")))].map(plain).into();
                line(at.to_string(), name, document(f), cells, status(lang, f), None)
            };
            let rows = shown("fonts").enumerate().map(row).collect();
            Listed { id: "package_fonts", header: headers(&["Name", "Source", "Used In", "Licence", "Status"]), rows }
        }
        "links" => {
            let row = |l: &Value| {
                let page = text(l, "page");
                let note = (needs_repair(l) && !is_here(d, l)).then(|| say(OPEN_FIRST));
                let spoken_page = if page.is_empty() { String::new() } else { say("page {page}").replace("{page}", page) };
                let cells = vec![(page.to_owned(), spoken_page), plain(say(color_words(text(l, "colorSpace"))))];
                line(link_key(l), text(l, "name").to_owned(), document(l), cells, status(lang, l), note)
            };
            Listed { id: "package_links", header: headers(&["Name", "Page", "Color", "Status"]), rows: shown("links").map(row).collect() }
        }
        "inks" => {
            // The ink's kind: the "Type:" key (the "Type" key is the menu's, which reads Text).
            let kind = say("Type:").trim_end_matches([':', '：']).trim_end().to_owned();
            let row = |(at, i): (usize, &Value)| {
                let (name, process) = (text(i, "name"), i["kind"] == "process");
                // The catalogs name the process inks' plates.
                let name = if process && !name.starts_with("Process ") { say(&format!("Process {name}")) } else { name.to_owned() };
                let converted = if i["toProcess"] == true { say("To process") } else { String::new() };
                let cells = vec![name, say(if process { "Process" } else { "Spot" }), converted];
                let spoken = spoken(cells.clone());
                Row { key: at.to_string(), cells, note: None, spoken }
            };
            let rows = rows(d, "inks").iter().enumerate().map(row).collect();
            Listed { id: "package_inks", header: vec![say("Name"), kind, say("Converted")], rows }
        }
        _ => return None,
    })
}

/// The cells that say something, as one name.
fn spoken(mut cells: Vec<String>) -> String {
    cells.retain(|cell| !cell.is_empty());
    cells.join(", ")
}

/// A cell's text as it is shown and as it is spoken.
type Cell = (String, String);

fn plain(text: String) -> Cell {
    (text.clone(), text)
}

/// A row named `name`, with `cells` between the document's name and the status.
fn line(key: String, name: String, document: Option<String>, cells: Vec<Cell>, status: Cell, note: Option<String>) -> Row {
    let all = [name].into_iter().chain(document).map(plain).chain(cells).chain([status]);
    let (cells, mut said): (Vec<String>, Vec<String>) = all.unzip();
    said.extend(note.clone());
    Row { key, cells, note, spoken: spoken(said) }
}

/// The status of `row`, a font's or a link's: a problem is shown with a mark before its words.
fn status(lang: &str, row: &Value) -> Cell {
    let words = match text(row, "status") {
        "missing" => "Missing",
        "modified" => "Modified",
        "substituted" => "Substituted",
        "protected" => "Protected",
        "incomplete" => "Incomplete",
        "embedded" => "Embedded",
        "checking" => "Checking…",
        "tooLarge" => "Too large to check",
        _ => "OK",
    };
    let mut words = tr(lang, words).to_owned();
    if row["rgbInPrint"] == true {
        words = format!("{words}, {}", tr(lang, "RGB"));
    }
    if row["fontsUnsure"] == true {
        words = format!("{words}, {}", tr(lang, "it may use other fonts it does not embed"));
    }
    let shown = if row["problem"] == true { format!("\u{26A0} {words}") } else { words.clone() };
    (shown, words)
}

fn source_words(source: &str) -> &'static str {
    match source {
        "bundled" => "Bundled",
        "installed" => "Installed",
        "document" => "Document",
        "added" => "Added",
        _ => "",
    }
}

fn use_words(place: &str) -> &'static str {
    match place {
        "overset" => "Overset text",
        "pasteboard" => "Pasteboard",
        "placedPdf" => "Placed PDF",
        "fallback" => "Fallback characters",
        _ => "Text",
    }
}

fn licence_words(licence: &str) -> &'static str {
    match licence {
        "ok" => "OK",
        "restricted" => "Restricted",
        "bitmapOnly" => "Bitmaps only",
        "notStated" => "Not stated",
        _ => "",
    }
}

fn color_words(space: &str) -> &'static str {
    match space {
        "rgb" => "RGB",
        "cmyk" => "CMYK",
        "gray" => "Gray",
        "lab" => "Lab",
        "other" => "Other",
        _ => "",
    }
}
