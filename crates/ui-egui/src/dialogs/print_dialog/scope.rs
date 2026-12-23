//! What the Print dialog was opened for, when it isn't the document as a whole: documents of the open book, or pages, spreads
//! or a parent picked in the Pages panel. The draft's [`FIELD`] holds it; it is never stored.
//!
//! A book is a scope for as long as the dialog is open. Pages are only a start: the fields they filled in stay the user's
//! to change, and are no settings of the document until then ([`filled`]).

use designcraft_doc::Document;
use designcraft_doc::page_range::format_page_range;
use serde_json::{Value, json};

use crate::DesignApp;
use crate::dialogs::{Dialog, typed_page_numbering};
use crate::i18n::tr;

/// The draft's field: `{kind: "book", documents: [indices], members}`, the last as [`members`] gives them, or `{kind: "pages"}`
/// with either `range` (the text of the Range field) or `parents` (names), and `spreads`.
pub(super) const FIELD: &str = "scope";

/// The scope `given` to `file.printDialog` as the draft holds it. `None` for no scope, one of a kind this build doesn't know,
/// and pages the document doesn't have: the dialog opens on the whole document.
pub(super) fn read(app: &DesignApp, given: Option<&Value>) -> Result<Option<Value>, String> {
    let Some(given) = given else { return Ok(None) };
    match given["kind"].as_str() {
        Some("book") => {
            let book = app.session.book.as_ref().ok_or("no book is open")?;
            let documents = given.get("documents").filter(|v| !v.is_null()).cloned();
            let documents = documents.unwrap_or_else(|| (0..book.documents.len()).collect());
            Ok(Some(json!({"kind": "book", "documents": documents, "members": members(app, &documents)})))
        }
        Some("pages") => Ok(app.session.active().and_then(|st| pages(app, &st.doc, given))),
        _ => Ok(None),
    }
}

/// The scope of the pages (1-based positions), spreads or parents that `given` names in `doc`; pages win over parents.
fn pages(app: &DesignApp, doc: &Document, given: &Value) -> Option<Value> {
    let spreads = given["spreads"] == true;
    let positions = given["pages"].as_array().into_iter().flatten().filter_map(Value::as_u64).filter_map(|page| usize::try_from(page).ok());
    let mut pages: Vec<usize> = positions.filter_map(|page| page.checked_sub(1)).filter(|page| *page < doc.page_count()).collect();
    if pages.is_empty() {
        let names: Vec<&str> = given["parents"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        return (!names.is_empty()).then(|| json!({"kind": "pages", "parents": names, "spreads": spreads}));
    }
    if spreads {
        // The whole of each spread, so the range still names what was picked when Spreads is switched off.
        let on: Vec<usize> = pages.iter().filter_map(|&page| doc.page_loc(page)).map(|(spread, _)| spread).collect();
        pages = on.into_iter().flat_map(|spread| pages_of(doc, spread)).collect();
    }
    pages.sort_unstable();
    pages.dedup();
    Some(json!({"kind": "pages", "range": format_page_range(doc, &pages, typed_page_numbering(app)), "spreads": spreads}))
}

/// The 0-based pages of the spread `spread` of `doc`.
fn pages_of(doc: &Document, spread: usize) -> std::ops::Range<usize> {
    let first = doc.first_page_of_spread(spread);
    first..first + doc.spreads.get(spread).map_or(0, |spread| spread.pages.len())
}

/// Fills in the fields that `scope` starts with.
pub(super) fn seed(d: &mut Dialog, scope: Value) {
    if let Some(range) = scope.get("range") {
        d.fields.insert("range".into(), json!("range"));
        d.fields.insert("pages".into(), range.clone());
    }
    if scope.get("parents").is_some() {
        d.fields.insert("parentPages".into(), json!(true));
    }
    // One page at a time is what the document's settings say; whole spreads were asked for.
    if scope["spreads"] == true {
        d.fields.insert("spreads".into(), json!(true));
        d.fields.insert("sequence".into(), json!("all"));
    }
    d.fields.insert(FIELD.into(), scope);
}

fn of(d: &Dialog) -> &Value {
    d.fields.get(FIELD).unwrap_or(&Value::Null)
}

pub(super) fn is_book(d: &Dialog) -> bool {
    of(d)["kind"] == "book"
}

/// The name of what the draft prints: the book's file name without its extension, or the document's title.
pub(super) fn title(app: &DesignApp, d: &Dialog) -> Option<String> {
    let title = if is_book(d) {
        let book = app.session.book.as_ref()?;
        std::path::Path::new(&book.path).file_stem()?.to_string_lossy().into_owned()
    } else {
        super::document(app, d)?.doc.title.clone()
    };
    Some(title).filter(|title| !title.is_empty())
}

/// The command that prints what the draft stands for.
pub(super) fn command(d: &Dialog) -> &'static str {
    if is_book(d) { "book.print" } else { "file.print" }
}

/// The documents of the book to print, as `book.print` takes them.
pub(super) fn documents(d: &Dialog) -> Option<Value> {
    is_book(d).then(|| of(d)["documents"].clone())
}

/// The parents to print while Print Parent Pages is ticked, when the dialog was opened for some.
pub(super) fn parents(d: &Dialog) -> Option<Value> {
    of(d).get("parents").filter(|_| d.fields.get("parentPages") == Some(&json!(true))).cloned()
}

/// The settings a document keeps that the scope filled in and that nobody has chosen since. Print Spread… ticks Spreads.
pub(super) fn filled(d: &Dialog) -> &'static [&'static str] {
    if of(d)["spreads"] == true { &["spreads"] } else { &[] }
}

/// A preset replaced the draft's settings, those that the scope filled in too.
pub(super) fn settings_replaced(d: &mut Dialog) {
    if let Some(Value::Object(scope)) = d.fields.get_mut(FIELD) {
        scope.remove("spreads");
    }
}

/// The documents at the indices `documents` of the open book, by their places in its file; null for one it doesn't have.
fn members(app: &DesignApp, documents: &Value) -> Option<Value> {
    let book = app.session.book.as_ref()?;
    let at = |index: &Value| index.as_u64().and_then(|at| book.documents.get(usize::try_from(at).ok()?));
    let paths: Vec<Option<&String>> = documents.as_array().into_iter().flatten().map(at).collect();
    Some(json!([book.path, paths]))
}

/// Whether the open book still has the documents of the draft's book where they were when the dialog opened.
pub(super) fn same_book(app: &DesignApp, d: &Dialog) -> bool {
    members(app, &of(d)["documents"]).is_some_and(|members| members == of(d)["members"])
}

/// A line for each document of the draft's book whose unsaved changes won't print.
pub(super) fn unsaved(app: &mut DesignApp, d: &Dialog) -> Vec<String> {
    if !is_book(d) {
        return Vec::new();
    }
    let listed = app.session.execute("book.list", &json!({})).unwrap_or_default();
    let rows = listed["documents"].as_array().into_iter().flatten().enumerate();
    let chosen = |at: usize| of(d)["documents"].as_array().is_some_and(|chosen| chosen.contains(&json!(at)));
    let unsaved = rows.filter(|(at, row)| chosen(*at) && row["open"] == true && row["modified"] == true);
    let lang = app.ui.language.as_str();
    let line = |(_, row): (usize, &Value)| {
        let path = std::path::Path::new(row["path"].as_str().unwrap_or_default());
        let name = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        format!("{} {}", tr(lang, "Warning:"), tr(lang, "{name} has unsaved changes; the saved file is printed").replace("{name}", &name))
    };
    unsaved.map(line).collect()
}

/// A number for the state of what the dialog prints from: the draft's document and its revision, or the files of the book.
/// `None` when that isn't open, or not the same any more.
pub(super) fn source(app: &DesignApp, d: &Dialog) -> Option<(u64, u64)> {
    #[cfg(not(target_arch = "wasm32"))]
    if is_book(d) {
        return same_book(app, d).then(|| (u64::MAX, designcraft_engine::cmd::book_print_revision(&app.session)));
    }
    super::document(app, d).map(|st| (st.uid, st.revision))
}
