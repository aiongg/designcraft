//! File › Package… and Package Book…: what a package would hold, and making it.
//!
//! 1. Package lists the fonts, links and inks of the document or of the book's documents, as
//!    `package.inventory` gives them, read on another thread ([`reading`]), and repairs links ([`repair`]).
//! 2. Printing Instructions, when Create Printing Instructions is on.
//! 3. Package Publication: where the package goes and what goes in.
//! 4. The progress of the package, made on another thread ([`job`]).

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::DesignApp;
use crate::app::file_dialogs::Bound;
use crate::book_preflight::held_book;
use crate::dialogs::Dialog;
use crate::dialogs::framework::Form;

mod form;
#[cfg(not(target_arch = "wasm32"))]
mod job;
mod lists;
#[cfg(not(target_arch = "wasm32"))]
mod reading;
mod repair;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use job::{confirm_publication, hold_quit, show_progress};
#[cfg(not(target_arch = "wasm32"))]
use reading::{read, words as reading_words};
pub(crate) use repair::repair_all;

/// The Package dialog's id.
pub const ID: &str = "package";
/// The Printing Instructions dialog's id.
pub const INSTRUCTIONS: &str = "printingInstructions";
/// The Package Publication dialog's id.
pub(crate) const PUBLICATION: &str = "packagePublication";
/// The id of the dialog that shows how far a package is.
pub(crate) const PROGRESS: &str = "packageProgress";

/// The Package dialog on the framework's dialog host.
pub(crate) const FORM: Form = Form::new(form::package).width(820.0);
/// The Printing Instructions dialog on the framework's dialog host.
pub(crate) const INSTRUCTIONS_FORM: Form = Form::new(form::instructions).width(520.0);
/// The Package Publication dialog on the framework's dialog host.
pub(crate) const PUBLICATION_FORM: Form = Form::new(form::publication).width(560.0);

/// Why the browser build can't package (an i18n key).
pub(crate) const NEEDS_DESKTOP: &str = "Packaging needs the desktop version";

/// The Package dialog's pages: (key, label).
const PAGES: [(&str, &str); 4] = [("summary", "Summary"), ("fonts", "Fonts"), ("links", "Links and Images"), ("inks", "Colors and Inks")];

/// The Printing Instructions' fields, as `file.package` names them: (key, label, lines).
const INSTRUCTION_FIELDS: [(&str, &str, usize); 9] = [
    ("filename", "Filename:", 1),
    ("contact", "Contact:", 1),
    ("company", "Company:", 1),
    ("address", "Address:", 3),
    ("phone", "Phone:", 1),
    ("fax", "Fax:", 1),
    ("email", "Email:", 1),
    ("projectDetails", "Project Details:", 4),
    ("instructions", "Instructions:", 4),
];

/// The PDF preset choice for the settings stored with the document.
const DOCUMENT_SETTINGS: &str = "Current Document Settings";

/// The fields that say what is packaged, which each dialog hands on to the next: `scope` (document, book or
/// selected), the document's `doc` (uid) or the `book` as it was ([`held_book`]) with the `documents` selected
/// (indices), and the `name` it is shown by.
const TARGET: [&str; 5] = ["scope", "doc", "book", "documents", "name"];

/// What the window keeps of packaging.
#[derive(Default)]
pub(crate) struct State {
    /// The Package dialog that Cancel in Printing Instructions goes back to.
    returns: Option<Dialog>,
    /// Printing Instructions as last filled in, for the session.
    instructions: Map<String, Value>,
    #[cfg(not(target_arch = "wasm32"))]
    job: Option<job::Job>,
    /// What the Package dialog lists is being read.
    #[cfg(not(target_arch = "wasm32"))]
    reading: Option<reading::Reading>,
    /// How many readings there were, which numbers them.
    #[cfg(not(target_arch = "wasm32"))]
    readings: u64,
    /// What is known of the linked files from one look at them to the next.
    checks: designcraft_engine::cmd::LinkListChecks,
    /// Makes the next package on its thread, which waits for this first.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    gate: Option<std::sync::mpsc::Receiver<()>>,
    /// Reads the next lists on their thread, which waits for this first.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    read_gate: Option<std::sync::mpsc::Receiver<()>>,
}

/// Takes what the threads of packaging have done since the last frame.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn poll(app: &mut DesignApp) {
    reading::poll(app);
    job::poll(app);
}

fn tr(app: &DesignApp, s: &str) -> String {
    crate::i18n::tr(&app.ui.language, s).to_owned()
}

/// Whether dialog `d` is about a document, not a book.
fn of_document(d: &Dialog) -> bool {
    !matches!(d.s("scope").as_str(), "book" | "selected")
}

/// What a question asked from dialog `d` is bound to.
fn bound(d: &Dialog) -> Bound {
    if of_document(d) { Bound::Document } else { Bound::App }
}

/// `app.packageDialog`: the Package dialog on its Summary, for the active document.
pub fn open(app: &mut DesignApp) -> Result<(), String> {
    let Some(st) = app.session.active() else { return Err("no document open".into()) };
    let target = json!({"scope": "document", "doc": st.uid, "name": st.title()});
    open_on(app, target)
}

/// `app.packageBook {documents?}`: the Package dialog for the open book, for the documents given or else those
/// selected in the Book panel, or for all of them.
pub(crate) fn open_book(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let Some(book) = app.session.book.as_ref() else { return Err("no book is open".into()) };
    if book.documents.is_empty() {
        return Err("the book has no documents".into());
    }
    let documents = match p.get("documents") {
        None => book.selection.clone(),
        Some(_) => designcraft_engine::cmd::book::targets(book, p, "app.packageBook").map_err(|e| e.to_string())?,
    };
    let scope = if documents.is_empty() { "book" } else { "selected" };
    let name = stem(Some(&book.path)).unwrap_or_else(|| "Book".into());
    let target = json!({"scope": scope, "documents": documents, "book": held_book(app), "name": name});
    open_on(app, target).map(|()| Value::Null)
}

/// Whether `app.packageBook` would open the dialog now: the book has documents and no package is being made.
pub(crate) fn can_open_book(app: &DesignApp) -> bool {
    crate::menus::enabled(app, "app.packageBook") && !running(app)
}

fn open_on(app: &mut DesignApp, target: Value) -> Result<(), String> {
    if cfg!(target_arch = "wasm32") {
        return Err(tr(app, NEEDS_DESKTOP));
    }
    refuse_second(app)?;
    let mut d = Dialog::new(ID, target);
    for (key, value) in [("page", json!("summary")), ("instructions", json!(false)), ("problemsOnly", json!(false))] {
        d.fields.insert(key.into(), value);
    }
    read(app, &mut d)?;
    crate::dialogs::replace_dialog(app, d);
    Ok(())
}

/// One package is made at a time.
fn refuse_second(app: &DesignApp) -> Result<(), String> {
    if running(app) { Err(tr(app, "A package is being made. Wait until it is done, or cancel it.")) } else { Ok(()) }
}

/// The name of the file at `path` without its extension.
fn stem(path: Option<&str>) -> Option<String> {
    path.and_then(|p| Path::new(p).file_stem()).map(|name| name.to_string_lossy().into_owned())
}

/// The document or book dialog `d` was opened for is still the active document or the open book, with the same
/// documents (automation can change either while the dialog is open, and the package must be of what was summarised).
fn same_target(app: &DesignApp, d: &Dialog) -> Result<(), String> {
    if !of_document(d) {
        let same = app.session.book.is_some() && d.fields.get("book") == Some(&held_book(app));
        return if same { Ok(()) } else { Err(tr(app, "the book changed after the Package dialog opened")) };
    }
    match app.session.active() {
        Some(doc) if d.fields.get("doc").and_then(Value::as_u64) == Some(doc.uid) => Ok(()),
        _ => Err(tr(app, "the active document changed after the Package dialog opened")),
    }
}

/// The page the dialog shows.
fn page_of(d: &Dialog) -> String {
    d.fields.get("page").and_then(Value::as_str).unwrap_or("summary").to_string()
}

/// Dialog `id` about what `from` is about.
fn next(id: &str, from: &Dialog) -> Dialog {
    let target = TARGET.iter().filter_map(|key| Some(((*key).to_owned(), from.fields.get(*key)?.clone())));
    Dialog::new(id, Value::Object(target.collect()))
}

/// Package…: Printing Instructions when asked for, else Package Publication.
pub fn confirm(app: &mut DesignApp, d: &Dialog) -> Result<Value, String> {
    same_target(app, d)?;
    let mut d = d.clone();
    if of_document(&d) {
        // Errors are said before anything else is asked. Those of a book's documents are in the Summary.
        d = match crate::preflight_output::hold(app, d) {
            Ok(d) => d,
            Err(held) => return held,
        };
    }
    if !d.b("instructions") {
        app.ui.dialog = Some(publication(app, &d, Value::Null));
        return Ok(Value::Null);
    }
    let mut asked = next(INSTRUCTIONS, &d);
    asked.fields.insert("filename".into(), json!("Instructions"));
    asked.fields.extend(app.package.instructions.clone());
    d.fields.remove("status");
    app.package.returns = Some(d);
    app.ui.dialog = Some(asked);
    Ok(Value::Null)
}

/// Continue: Package Publication, with the instructions.
pub fn confirm_instructions(app: &mut DesignApp, d: &Dialog) -> Result<Value, String> {
    same_target(app, d)?;
    let filled = keep_instructions(app, d);
    app.package.returns = None;
    app.ui.dialog = Some(publication(app, d, Value::Object(filled)));
    Ok(Value::Null)
}

/// Keeps what is filled in for the session, and returns it.
fn keep_instructions(app: &mut DesignApp, d: &Dialog) -> Map<String, Value> {
    let filled: Map<String, Value> = INSTRUCTION_FIELDS.iter().map(|(key, ..)| ((*key).to_owned(), json!(d.s(key)))).collect();
    app.package.instructions.clone_from(&filled);
    filled
}

/// Cancel in Printing Instructions goes back to the Package dialog, and in the progress it stops the package. Whether
/// the open dialog was one of these.
pub(crate) fn cancelled(app: &mut DesignApp) -> bool {
    let Some(d) = app.ui.dialog.take_if(|d| matches!(d.id.as_str(), INSTRUCTIONS | PROGRESS)) else { return false };
    if d.id == INSTRUCTIONS {
        keep_instructions(app, &d);
        let about = |d: &Dialog| TARGET.map(|key| d.fields.get(key).cloned());
        app.ui.dialog = app.package.returns.take().filter(|package| about(package) == about(&d));
    } else if stop(app) {
        app.ui.dialog = Some(d);
    }
    true
}

/// Enter or a click on the progress' only button, Cancel.
pub(crate) fn confirm_progress(app: &mut DesignApp, d: Dialog) -> Result<Value, String> {
    if stop(app) {
        app.ui.dialog = Some(d);
    }
    Ok(Value::Null)
}

pub(crate) fn progress_title(app: &DesignApp, d: &Dialog) -> String {
    tr(app, "Packaging {name}…").replace("{name}", &d.s("name"))
}

/// Package Publication for what `from` is about; `instructions` are those filled in, or null. What goes in is as last
/// used, and the PDF preset is the one last used for Export PDF.
fn publication(app: &DesignApp, from: &Dialog, instructions: Value) -> Dialog {
    let file =
        if of_document(from) { app.session.active().and_then(|st| st.path.as_deref()) } else { app.session.book.as_ref().map(|b| b.path.as_str()) };
    let base = stem(file).or_else(|| app.session.active().map(|st| st.doc.title.clone())).unwrap_or_default();
    let beside = file
        .and_then(|f| Path::new(f).parent())
        .filter(|folder| designcraft_engine::io::is_dir(folder))
        .map(|folder| folder.to_string_lossy().into_owned());
    let location = beside.or_else(|| app.ui.last_save_folder.clone()).unwrap_or_default();
    let last = &app.ui.pdf_export.preset;
    let preset = crate::pdf_presets::listed(app).into_iter().map(|p| p.name).find(|p| p == last).unwrap_or_else(|| "Desktop Printing".to_owned());
    let used = app.ui.package;
    let mut d = next(PUBLICATION, from);
    for (key, value) in [
        ("location", json!(location)),
        ("folder", json!(format!("{base} Folder"))),
        ("copyFonts", json!(used.copy_fonts)),
        ("copyLinks", json!(used.copy_links)),
        ("updateLinks", json!(used.update_links)),
        ("includeHidden", json!(used.include_hidden)),
        ("idml", json!(used.idml)),
        ("pdf", json!(used.pdf)),
        ("pdfPreset", json!(preset)),
        ("documentHyphenation", json!(used.document_hyphenation)),
        ("viewReport", json!(used.view_report)),
        ("instructions", instructions),
    ] {
        d.fields.insert(key.into(), value);
    }
    d
}

/// Whether Package Publication `d` comes with Printing Instructions, so that there is a report to view.
fn has_instructions(d: &Dialog) -> bool {
    d.fields.get("instructions").is_some_and(Value::is_object)
}

/// Shows Package Publication `d` again with `why` as its message, which takes the focus.
#[cfg(not(target_arch = "wasm32"))]
fn ask_again(app: &mut DesignApp, d: Dialog, why: &str) {
    app.ui.dialog = Some(with_reason(d, why));
    app.status(why);
}

/// `d` saying `why` it is shown again.
fn with_reason(mut d: Dialog, why: &str) -> Dialog {
    d.fields.insert("status".into(), json!(why));
    d.fields.insert(form::FOCUS_STATUS.into(), json!(2));
    d.announce_status = true;
    d
}

/// Choose…: asks for the folder the package's folder is made in.
fn choose_location(app: &mut DesignApp, d: &mut Dialog) {
    let title = tr(app, "Choose Location");
    let start = Some(std::path::PathBuf::from(d.s("location"))).filter(|folder| folder.is_absolute() && designcraft_engine::io::is_dir(folder));
    let asked = app.ask_folder_at(&title, bound(d), start, |app, folder| {
        if let Some(d) = app.ui.dialog.as_mut().filter(|d| d.id == PUBLICATION) {
            let times = d.fields.get(form::CHOSEN).and_then(Value::as_u64).unwrap_or(0);
            d.fields.insert(form::CHOSEN.into(), json!(times + 1));
            d.fields.insert("location".into(), json!(folder));
            d.fields.remove("status");
        }
        Ok(Value::Null)
    });
    if let Err(why) = asked {
        d.fields.insert("status".into(), json!(why));
        d.announce_status = true;
    }
}

/// `app.packageDialog {dir}`: packages into `dir` at once, and shows the warnings in an alert.
pub(crate) fn package_into(app: &mut DesignApp, dir: &str) -> Result<Value, String> {
    refuse_second(app)?;
    let made = app.run("file.package", json!({"dir": dir}))?;
    let said = packaged(&app.ui.language, &made);
    app.status(said.clone());
    app.show_warnings("Package Warnings", &said, &made);
    Ok(made)
}

/// What is said of `made`, the answer of `file.package` or `book.package`.
fn packaged(lang: &str, made: &Value) -> String {
    crate::i18n::tr(lang, "Packaged {count} files into {dir}")
        .replace("{count}", &made["files"].as_array().map_or(0, Vec::len).to_string())
        .replace("{dir}", made["folder"].as_str().unwrap_or_default())
}

/// Whether a package is being made.
#[cfg(not(target_arch = "wasm32"))]
fn running(app: &DesignApp) -> bool {
    app.package.job.is_some()
}

/// Cancels the package being made; false when there is none.
#[cfg(not(target_arch = "wasm32"))]
fn stop(app: &DesignApp) -> bool {
    app.package.job.as_ref().inspect(|job| job.cancel()).is_some()
}

#[cfg(target_arch = "wasm32")]
mod web {
    use serde_json::Value;

    use crate::DesignApp;
    use crate::dialogs::Dialog;

    pub(super) fn running(_: &DesignApp) -> bool {
        false
    }

    pub(super) fn stop(_: &DesignApp) -> bool {
        false
    }

    pub(super) fn read(app: &mut DesignApp, _: &mut Dialog) -> Result<(), String> {
        Err(super::tr(app, super::NEEDS_DESKTOP))
    }

    pub(super) fn reading_words(_: &DesignApp, _: &Dialog) -> Option<String> {
        None
    }

    pub(crate) fn confirm_publication(app: &mut DesignApp, _: Dialog) -> Result<Value, String> {
        Err(super::tr(app, super::NEEDS_DESKTOP))
    }

    pub(crate) fn hold_quit(_: &mut DesignApp) -> bool {
        false
    }

    pub(crate) fn poll(_: &mut DesignApp) {}

    pub(crate) fn show_progress(app: &mut DesignApp, _: &egui::Context, _: bool) {
        app.ui.dialog = None;
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) use web::{confirm_publication, hold_quit, poll, show_progress};
#[cfg(target_arch = "wasm32")]
use web::{read, reading_words, running, stop};

#[cfg(not(target_arch = "wasm32"))]
#[cfg(test)]
mod framework_tests;

#[cfg(not(target_arch = "wasm32"))]
#[cfg(test)]
mod successor_tests;

#[cfg(not(target_arch = "wasm32"))]
#[cfg(test)]
mod tests;
