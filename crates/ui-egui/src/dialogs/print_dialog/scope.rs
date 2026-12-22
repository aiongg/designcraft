//! What the Print dialog was opened for, when it isn't the document as a whole: documents of the open book, or pages, spreads
//! or a parent picked in the Pages panel. The draft's [`FIELD`] holds it; it is never stored.
//!
//! A book is a scope for as long as the dialog is open. Pages are only a start: the fields they filled in stay the user's
//! to change, and the caption goes when they no longer say what it says.

use designcraft_doc::Document;
use designcraft_doc::page_range::format_page_range;
use serde_json::{Value, json};

use crate::DesignApp;
use crate::dialogs::{Dialog, typed_page_numbering};
use crate::i18n::tr;

/// The draft's field: `{kind: "book", documents: [indices]}`, or `{kind: "pages", caption, name, last?}` with either `range`
/// (the text of the Range field) or `parents` (names), and `spreads`.
pub(super) const FIELD: &str = "scope";

/// How many documents the caption of a book names.
const NAMED: usize = 3;

/// The scope `given` to `file.printDialog` as the draft holds it. `None` for no scope, one of a kind this build doesn't know,
/// and pages the document doesn't have: the dialog opens on the whole document.
pub(super) fn read(app: &DesignApp, given: Option<&Value>) -> Result<Option<Value>, String> {
    let Some(given) = given else { return Ok(None) };
    match given["kind"].as_str() {
        Some("book") => {
            let book = app.session.book.as_ref().ok_or("no book is open")?;
            let documents = given.get("documents").filter(|v| !v.is_null()).cloned();
            let documents = documents.unwrap_or_else(|| (0..book.documents.len()).collect());
            Ok(Some(json!({"kind": "book", "documents": documents})))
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
        let caption = if spreads { "Printing parent spread {name}" } else { "Printing parent page {name}" };
        return (!names.is_empty())
            .then(|| json!({"kind": "pages", "parents": names, "spreads": spreads, "caption": caption, "name": names.join(", ")}));
    }
    let range = |pages: &[usize]| format_page_range(doc, pages, typed_page_numbering(app));
    if spreads {
        // The whole of each spread, so the range still names what the caption says when Spreads is switched off.
        let mut on: Vec<usize> = pages.iter().filter_map(|&page| doc.page_loc(page)).map(|(spread, _)| spread).collect();
        on.sort_unstable();
        on.dedup();
        let of = |&spread: &usize| {
            let first = doc.first_page_of_spread(spread);
            first..first + doc.spreads.get(spread).map_or(0, |spread| spread.pages.len())
        };
        let name = |spread: &usize| {
            let names: Vec<String> = of(spread).map(|page| doc.page_name(page)).collect();
            match names.as_slice() {
                [first, .., last] => format!("{first}-{last}"),
                names => names.concat(),
            }
        };
        let name = on.iter().map(name).collect::<Vec<_>>().join(", ");
        let caption = if on.len() == 1 { "Printing spread {name}" } else { "Printing spreads {name}" };
        let pages: Vec<usize> = on.iter().flat_map(of).collect();
        return Some(json!({"kind": "pages", "range": range(&pages), "spreads": true, "caption": caption, "name": name}));
    }
    pages.sort_unstable();
    pages.dedup();
    let mut scope = json!({"kind": "pages", "range": range(&pages), "spreads": false});
    let (caption, name) = match pages.as_slice() {
        [page] => ("Printing page {name}", doc.page_name(*page)),
        [first, .., last] if last - first + 1 == pages.len() => {
            scope["last"] = json!(doc.page_name(*last));
            ("Printing pages {name} to {last}", doc.page_name(*first))
        }
        pages => ("Printing pages {name}", range(pages)),
    };
    scope["caption"] = json!(caption);
    scope["name"] = json!(name);
    Some(scope)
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

/// What the dialog prints, one line each, for its header; none for the document as a whole.
pub(super) fn captions(app: &mut DesignApp, d: &Dialog) -> Vec<String> {
    let scope = of(d);
    match scope["kind"].as_str() {
        Some("book") => book_captions(app, d),
        Some("pages") if stands(d) => {
            let text = |key: &str| scope[key].as_str().unwrap_or_default().to_owned();
            // The names last, so that a brace in one is left alone.
            let caption = tr(&app.ui.language, &text("caption")).replace("{last}", &text("last"));
            vec![caption.replace("{name}", &text("name"))]
        }
        _ => Vec::new(),
    }
}

/// Whether the fields still say what the pages of the scope started them with.
fn stands(d: &Dialog) -> bool {
    let scope = of(d);
    let parents = d.b("parentPages");
    let same = match scope.get("range") {
        Some(range) => !parents && d.s("range") == "range" && d.fields.get("pages") == Some(range),
        None => parents,
    };
    same && scope["spreads"] == d.b("spreads")
}

/// The book's caption, and a line for each document whose unsaved changes won't print.
fn book_captions(app: &mut DesignApp, d: &Dialog) -> Vec<String> {
    let listed = app.session.execute("book.list", &json!({})).unwrap_or_default();
    let all = listed["documents"].as_array().cloned().unwrap_or_default();
    let mut chosen: Vec<usize> = of(d)["documents"].as_array().into_iter().flatten().filter_map(Value::as_u64).map(|at| at as usize).collect();
    chosen.sort_unstable();
    chosen.dedup();
    let rows: Vec<&Value> = chosen.iter().filter_map(|&at| all.get(at)).collect();
    let lang = app.ui.language.as_str();
    let name = |row: &Value| {
        let path = std::path::Path::new(row["path"].as_str().unwrap_or_default());
        path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
    };
    let caption = if rows.len() == all.len() {
        let pages: u64 = rows.iter().filter_map(|row| row["pages"].as_u64()).sum();
        let caption = if rows.len() == 1 { "Printing the book: 1 document, {p} pages" } else { "Printing the book: {n} documents, {p} pages" };
        tr(lang, caption).replace("{n}", &rows.len().to_string()).replace("{p}", &pages.to_string())
    } else {
        let mut names = rows.iter().take(NAMED).map(|row| name(row)).collect::<Vec<_>>().join(", ");
        if rows.len() > NAMED {
            names = tr(lang, "{names} and {k} more").replace("{k}", &(rows.len() - NAMED).to_string()).replace("{names}", &names);
        }
        let caption = if rows.len() == 1 { "Printing 1 selected document: {names}" } else { "Printing {n} selected documents: {names}" };
        tr(lang, caption).replace("{n}", &rows.len().to_string()).replace("{names}", &names)
    };
    let unsaved = rows.iter().filter(|row| row["open"] == true && row["modified"] == true).map(|row| {
        let warning = tr(lang, "{name} has unsaved changes; the saved file is printed").replace("{name}", &name(row));
        format!("{} {warning}", tr(lang, "Warning:"))
    });
    std::iter::once(caption).chain(unsaved).collect()
}

/// A number for the state of what the dialog prints from: the draft's document and its revision, or the files of the book.
/// `None` when that isn't open.
pub(super) fn source(app: &DesignApp, d: &Dialog) -> Option<(u64, u64)> {
    #[cfg(not(target_arch = "wasm32"))]
    if is_book(d) {
        return app.session.book.as_ref().map(|_| (u64::MAX, designcraft_engine::cmd::book_print_revision(&app.session)));
    }
    super::document(app, d).map(|st| (st.uid, st.revision))
}
