//! File › Export PDF (Print) and the Book panel's Export to PDF: the shared Save PDF dialog of craft-libs over this
//! app's settings, and what its Export button does.
//!
//! **Who owns the dialog.** The open dialog is the entry [`ID`] in `app.ui.dialog`, as for every dialog of the app: the
//! link check, Custom flattener settings, the Ink Manager, a failed export's retry and automation all put that entry
//! aside and bring it back. Its `fields` hold every value, once. The shared dialog is therefore shown unhosted
//! (`PdfExportDialog`, not `HostedPdfExport`, which keeps settings, preset and range in an object of its own): each pass
//! builds its settings from the fields, and what the pass changed goes back into them ([`view`]). [`model`] is the only
//! place that knows how fields, shared settings and `file.exportPdf`'s parameters correspond.
//!
//! **Rules.** What a standard, version or conversion rules out comes from the engine (`pdf_unavailable`), and whether
//! the export would be refused from `check_export_pdf`. The dialog adds only what the engine can't know: a password that
//! has to be typed twice, and what a merge of a book's documents can't keep.
//!
//! **Passwords** are in the fields named `*assword*` while the dialog is open, in the parameters of the export they
//! were typed for, and nowhere else: not in the saved settings, and not in the copy of the dialog that comes back when
//! an export fails.

use serde_json::{Value, json};

use super::{Bound, Dialog, doc_unit, load_color_profile, marks_bleed, page_numbering_param};
use crate::DesignApp;
use crate::app::file_dialogs::with_path;
use crate::export_jobs::{ExportDone, ExportEnd, ExportRequest};
use crate::i18n::tr;

mod check;
mod editor;
pub(crate) mod model;
mod presets;
mod questions;
mod table;
#[cfg(test)]
mod tests;
mod view;

pub(crate) use check::{Check, act as check_action, estimate as check_estimate};
pub(super) use editor::is_editor;
pub(crate) use editor::{open_copy as open_preset_copy, open_edit as open_preset_edit, open_new as open_new_preset};
use model::{
    CONFIRMED, CUSTOM, book_chapter_counts, book_export_merges, book_export_range, keep_merge_options_off, pdf_export_pages, pdf_export_params,
};
pub(crate) use presets::{export_at_once, imported as preset_imported};
pub(super) use questions::{HeldExport, PASSWORDS_FORM, PASSWORDS_ID, STANDARD_FORM, STANDARD_ID, confirm_passwords, confirm_standard};
pub(crate) use table::Table as PresetTable;
pub(super) use view::show;

/// The `app.ui.dialog` id of the dialog.
pub(crate) const ID: &str = "pdfExport";

/// The Export PDF draft's note that its remembered flattener preset is gone, until a flattener is chosen.
pub(crate) const FLATTEN_NOTE: &str = "flattenNote";

/// Why a merge of documents is exported without a standard or tagging.
pub(super) const MERGE_NOTE: &str = "Pages of several documents are merged, which can't be exported with a PDF standard or tagging.";
/// The range is inside one document again.
const MERGE_LIFTED: &str = "The pages come from one document: the PDF standard, tagging and the presets that set a standard can be chosen again.";

/// The field of "Keep these settings with the document".
const KEEP: &str = "keepWithDocument";

/// The field of "Crop to 200 in", shown while a page is larger than that.
const CROP: &str = "cropOversized";

/// The field of "Include Hidden Spreads", named as its option.
const HIDDEN_SPREADS: &str = "includeHiddenSpreads";

/// The longest side of a PDF page, in inches.
const PAGE_LIMIT: f64 = 200.0;

/// The dialog's title.
pub(super) fn title(d: &Dialog) -> &'static str {
    if is_editor(d) { "PDF Export Preset" } else { "Export PDF" }
}

/// File › Export PDF…: the "Export PDF" options dialog. It starts from the settings stored with the
/// document, else as it was last used, else, never used, from the default PDF export preset.
pub fn open_pdf_export(app: &mut DesignApp) {
    let unused = app.ui.pdf_export == crate::PdfExportSettings::default();
    open_as_last_used(app);
    let default = designcraft_engine::presets::default::<designcraft_doc::PdfExportOutput>(&app.session).map(|(name, _)| name);
    let Some(d) = app.ui.dialog.as_mut() else { return };
    let document = d.pdf_presets.get(table::DOCUMENT_SETTINGS).map(|row| row.name.clone());
    if let Some(name) = document.or(default.filter(|_| unused)) {
        // What was said of the settings last used isn't about these.
        for note in ["status", "destinationNote", FLATTEN_NOTE] {
            d.fields.remove(note);
        }
        d.announce_status = false;
        presets::apply(d, &name);
    }
}

/// The "Export PDF" options dialog, seeded from the persisted settings
/// (`UiState.pdf_export`). `pages` is per-job (not persisted); `flatten` falls back to the default
/// flattener preset until the user has chosen a flattener in the dialog (`flatten_chosen`).
/// `title` starts empty: a title given to the
/// dialog is the PDF's title and names the file, and without one the file is named after the
/// document and the PDF takes its title from File Info.
fn open_as_last_used(app: &mut DesignApp) {
    let mut fields = serde_json::to_value(&app.ui.pdf_export).unwrap_or_else(|_| json!({}));
    let mut announce = false;
    if let Value::Object(m) = &mut fields {
        m.insert("pages".into(), json!("all"));
        m.insert("useDocName".into(), json!(app.ui.export_use_doc_name));
        // Changed since its preset was picked, the settings are still that preset's, modified.
        let held = m.remove("presetHeld");
        if app.ui.pdf_export.preset == CUSTOM
            && let Some(held) = held.filter(|held| held.as_str().is_some_and(|name| !name.is_empty()))
        {
            m.insert("preset".into(), held);
        }
        let default = crate::flattener_choice::default_value(app);
        let kept = app.ui.pdf_export.resolved_flatten(&default);
        let flatten = designcraft_engine::flattener::choice(&app.session, kept);
        if flatten.is_none() {
            m.insert(FLATTEN_NOTE.into(), json!(crate::flattener_choice::missing_note(&app.ui.language, kept)));
        }
        m.insert("flatten".into(), json!(flatten.unwrap_or_default()));
        // A remembered destination that is no longer loaded (its file gone, or a profile loaded
        // in an earlier session) falls back to the working CMYK rather than failing the export;
        // so does the working CMYK named, which the menu lists once, as the working CMYK.
        let destination = app.ui.pdf_export.destination.trim();
        let loaded = || {
            destination == designcraft_color::cms::SRGB
                || designcraft_color::cms::profiles().iter().any(|p| p.kind == designcraft_color::cms::ProfileKind::Cmyk && p.name == destination)
        };
        if !destination.is_empty() && (destination == designcraft_color::cms::active_settings().cmyk || !loaded()) {
            m.insert("destination".into(), json!(""));
            if destination != designcraft_color::cms::active_settings().cmyk {
                // The status line says so, and keeps saying it until the dialog closes.
                let note = crate::i18n::tr(&app.ui.language, "The destination profile “{name}” isn't loaded; the working CMYK is used.")
                    .replace("{name}", destination);
                m.insert("status".into(), json!(note));
                m.insert("destinationNote".into(), json!(note));
                // The substitution happens away from focus, so it is announced, unless no conversion uses it.
                announce = !matches!(app.ui.pdf_export.color_conversion.as_str(), "" | "none");
            }
        }
    }
    app.export_check = None;
    let mut d = Dialog::new(ID, fields);
    d.unit = doc_unit(app);
    marks_bleed::open(&mut d, app.session.active().map(|st| &*st.doc));
    d.announce_status = announce;
    presets::start(app, &mut d);
    app.ui.dialog = Some(d);
}

/// The pages of each of the book's documents, as the Book panel lists them (an unreadable document counts none; the
/// export names it). None when the book can't be listed.
fn book_chapter_pages(app: &mut DesignApp) -> Option<Vec<usize>> {
    let listed = app.session.execute("book.list", &json!({})).ok()?;
    Some(listed["documents"].as_array().into_iter().flatten().map(|d| d["pages"].as_u64().unwrap_or(0) as usize).collect())
}

/// The documents' page counts as they are now, for the book export about to ask where to save: the files may have been
/// saved since the dialog was opened. When they differ, the dialog takes the new counts, and a range that now merges puts
/// off what a merge can't keep, as editing the range would. A book that can't be listed leaves the counts as they were.
fn refresh_book_chapter_counts(app: &mut DesignApp, d: &mut Dialog) {
    let Some(counts) = book_chapter_pages(app) else { return };
    if counts == book_chapter_counts(d) {
        return;
    }
    d.fields.insert("chapterPages".into(), json!(counts));
    if book_export_merges(d) {
        keep_merge_options_off(d);
    }
    if let Some(Ok(merges)) = book_export_range(d) {
        d.fields.insert("merging".into(), json!(merges));
    }
}

/// Book panel › Export to PDF: the Export PDF dialog, confirming to `book.exportPdf`. A range across several documents
/// merges them, which keeps no standard or tagging, so no preset that sets one: they start off then, and the form keeps
/// them off while the range stays so.
pub fn open_book_pdf_export(app: &mut DesignApp) {
    open_as_last_used(app);
    let counts = book_chapter_pages(app).unwrap_or_default();
    if let Some(d) = app.ui.dialog.as_mut() {
        d.fields.insert("book".into(), json!(true));
        marks_bleed::open(d, None);
        d.fields.insert("chapterPages".into(), json!(counts));
        // What File › Export PDF remembers is not the book's: no preset's standard, no standard, no tagging, whether or
        // not the range merges. They are chosen again, for a range that takes them.
        keep_merge_options_off(d);
        d.fields.insert("merging".into(), json!(book_export_merges(d)));
    }
}

/// Whether dialog `id` is shown over the one it was opened from, which comes back when it closes.
pub(super) fn is_question(id: &str) -> bool {
    matches!(id, PASSWORDS_ID | STANDARD_ID)
}

/// Whether the dialog is open, also under a dialog opened from it.
pub(super) fn is_open(app: &DesignApp) -> bool {
    std::iter::successors(app.ui.dialog.as_ref(), |d| d.under.as_deref()).chain(app.link_open.held_output.as_ref()).any(|d| d.id == ID)
}

/// The parameters of the export the open dialog `d` asks for: its options, and what belongs to this job.
fn job_params(app: &DesignApp, d: &Dialog) -> Value {
    of_job(app, d, pdf_export_params(d))
}

/// [`job_params`] for `file.pdfSummary`, which warns of what the standard or version rules out.
fn summary_params(app: &DesignApp, d: &Dialog) -> Value {
    of_job(app, d, model::asked_params(d))
}

/// `params` with what only this export has: its pages, title and guides, and the answer to a missed standard.
fn of_job(app: &DesignApp, d: &Dialog, mut params: Value) -> Value {
    if let Some(pages) = pdf_export_pages(d) {
        params["pages"] = json!(pages);
    }
    let title = d.s("title");
    if !title.is_empty() {
        params["title"] = json!(title);
    }
    if d.b("guides") {
        params["guides"] = json!({"rulers": app.ui.guides, "baselineGrid": app.ui.baseline_grid, "documentGrid": app.ui.document_grid});
    }
    if d.b("book") {
        // A book's pages are positions through the book, and it is always one file.
        for key in ["separateFiles", "fileSuffix", "overwrite"] {
            if let Some(params) = params.as_object_mut() {
                params.remove(key);
            }
        }
        return params;
    }
    // A document's pages are typed as the page box names them.
    params["pageNumbering"] = page_numbering_param(app);
    if d.b("askStandard") && d.s("standard") != "none" {
        params["onStandardFailure"] = json!("ask");
    }
    params
}

/// The first page of the export that is larger than a PDF page can be, in words.
fn oversized(app: &DesignApp, params: &Value) -> Option<String> {
    let sizes = designcraft_engine::cmd::oversized_pages(&app.session, params).ok()?;
    let page = sizes.first()?;
    let inches = |points: f64| ((points / 72.0 * 100.0).round() / 100.0).to_string();
    let text = tr(&app.ui.language, "Page {page} is {width} × {height} in. A PDF page can't be larger than {limit} × {limit} in.");
    Some(
        text.replace("{page}", &page.label)
            .replace("{width}", &inches(page.width))
            .replace("{height}", &inches(page.height))
            .replace("{limit}", &PAGE_LIMIT.to_string()),
    )
}

/// Why the engine refuses the export with `params`.
fn refusal_of(app: &DesignApp, params: &Value) -> Option<String> {
    designcraft_engine::cmd::check_export_pdf(&app.session, params).err().map(|e| e.to_string())
}

/// The field of `d` to correct when `check` refuses its options `params` with `message`: that of the first option without
/// which the refusal is lifted or is about something else. The engine's words don't always name the option, a page range
/// that doesn't read for one. `None` when it is an option whose row isn't this app's.
fn refused_field(d: &Dialog, params: &Value, message: &str, check: impl Fn(&Value) -> Option<String>) -> Option<&'static str> {
    let still = |params: &Value| check(params).is_some_and(|said| said == message);
    let without = |option: &str| {
        let mut params = params.clone();
        model::remove(&mut params, option);
        params
    };
    // Before the image options, since a class that no longer downsamples needs no resolution.
    if let Some((field, _)) = model::pdf_images_error(d, "").filter(|_| !still(&without("compression"))) {
        return Some(field);
    }
    if let Some((_, field)) = model::OPTION_FIELDS.iter().find(|(option, _)| !still(&without(option))) {
        return Some(*field);
    }
    // Every page of the document is on a hidden spread: no other range helps.
    let mut hidden = params.clone();
    hidden[HIDDEN_SPREADS] = json!(true);
    (!still(&hidden)).then_some(HIDDEN_SPREADS)
}

/// Keeps the dialog open to be fixed, saying why. The row of `field`, the one to correct, takes the focus, in its section.
fn refuse(app: &mut DesignApp, mut d: Dialog, message: String, field: Option<&str>) -> Result<Value, String> {
    if let Some(section) = field.and_then(model::section_of_field) {
        d.fields.insert("section".into(), json!(section));
    }
    d.focus_field = field.map(str::to_owned);
    d.fields.insert("status".into(), json!(message));
    d.announce_status = true;
    app.ui.dialog = Some(d);
    Err(message)
}

/// Export: checks what would be refused, asks for the passwords again, then about missing links and preflight errors,
/// remembers the settings and hands the export over. Whatever can't be exported keeps the dialog open.
pub(super) fn confirm(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    if is_editor(&d) {
        return editor::save(app, d);
    }
    // Lost since the dialog was last drawn: the user doesn't know of it yet.
    if let Some(message) = model::unprotected(&mut d, &app.ui.language) {
        d.fields.insert("section".into(), json!("security"));
        return refuse(app, d, message, None);
    }
    // Resolutions that don't read are said in the dialog's words, rather than the command's.
    if let Some((field, e)) = model::pdf_images_error(&d, &app.ui.language) {
        return refuse(app, d, e, Some(field));
    }
    if let Some(e) = marks_bleed::check(&d) {
        d.fields.insert("section".into(), json!("marks"));
        let message = tr(&app.ui.language, &e).to_owned();
        return refuse(app, d, message, None);
    }
    if model::password_missing(&d) {
        let message = tr(&app.ui.language, "Type the password, or turn off the option that asks for it.").to_owned();
        d.fields.insert("section".into(), json!("security"));
        return refuse(app, d, message, None);
    }
    if d.b("book") {
        return confirm_book(app, d);
    }
    let params = job_params(app, &d);
    // A range or option the engine refuses is said now, in its words, not after a path is chosen.
    if let Err(e) = designcraft_engine::cmd::check_export_pdf(&app.session, &params) {
        let message = e.to_string();
        let field = refused_field(&d, &params, &message, |params| refusal_of(app, params));
        if let Some(section) = presets::section_of(&message).filter(|_| field.is_none()) {
            d.fields.insert("section".into(), json!(section));
        }
        return refuse(app, d, message, field);
    }
    if !d.b("cropOversized")
        && let Some(message) = oversized(app, &params)
    {
        return refuse(app, d, message, Some(CROP));
    }
    if passwords_unconfirmed(&d) {
        return questions::ask_passwords(app, d);
    }
    // Missing or modified links, then preflight errors, are said before the file is asked for, not after the export.
    let d = match crate::preflight_output::hold_links_and_preflight(app, d) {
        Ok(d) => d,
        Err(held) => return held,
    };
    remember(app, &d);
    let request = ExportRequest {
        command: "file.exportPdf",
        files: d.b("separateFiles").then_some(separate_files),
        params,
        extension: "pdf",
        dialog: Some(model::without_passwords(d)),
        done: Some(exported),
    };
    app.hand_over_export(request)
}

/// The options of an export that failed come back as `d`, without the passwords it had: says that they are typed again. The
/// boxes that ask for them are still ticked, so nothing is exported before.
pub(crate) fn ask_again_for_passwords(d: &mut Dialog, lang: &str) {
    if d.id == ID && model::password_missing(d) {
        view::add_status(d, tr(lang, "The passwords were not kept. Type them again under Security.").to_owned());
    }
}

/// The export that waits for the answer to dialog `d` follows the flattener preset `old` to its name `new`.
pub(crate) fn rename_flattener_held(d: &mut Dialog, old: &str, new: &str) {
    if let Some(held) = d.held_export.as_mut() {
        held.request.rename_flattener(old, new);
    }
}

/// Whether a password was typed that hasn't been typed again since.
fn passwords_unconfirmed(d: &Dialog) -> bool {
    model::typed_passwords(d).is_some_and(|typed| d.fields.get(CONFIRMED) != Some(&typed))
}

/// The files an export with separate files writes.
fn separate_files(app: &DesignApp, params: &Value) -> Vec<String> {
    // Params the engine refuses write nothing; the export says why.
    designcraft_engine::cmd::export_pdf_files(&app.session, params).unwrap_or_default()
}

/// The Book panel's export: one file through `book.exportPdf`. A book export has its own dialog values and leaves what
/// File › Export PDF remembers as it was.
fn confirm_book(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    let params = job_params(app, &d);
    // The pages are counted as the files are now, not as the dialog found them. The options chosen are what the export
    // is checked with, so a merge the files now make is refused, not exported without them.
    refresh_book_chapter_counts(app, &mut d);
    // A range the engine rejects is said now, in its words, not after a path is chosen.
    if let Some(Err(message)) = book_export_range(&d) {
        return refuse(app, d, message, Some("pages"));
    }
    // The engine's rule decides; the dialog says it in its own words, not as the key it names.
    if designcraft_engine::cmd::book::check_export_merge(&app.session, &book_chapter_counts(&d), &params).is_err() {
        let message = tr(&app.ui.language, MERGE_NOTE).to_owned();
        return refuse(app, d, message, Some("pages"));
    }
    // The files merge now, which takes no password.
    if let Some(message) = model::unprotected(&mut d, &app.ui.language) {
        return refuse(app, d, message, Some("pages"));
    }
    if passwords_unconfirmed(&d) {
        return questions::ask_passwords(app, d);
    }
    // The errors the book's latest preflight found are said before the file is asked for. The dialog held meanwhile keeps
    // its passwords.
    #[cfg(not(target_arch = "wasm32"))]
    let d = match crate::preflight_output::hold_book(app, d, &params) {
        Ok(d) => d,
        Err(held) => return held,
    };
    let view = d.b("viewAfter");
    app.ask_save("Book.pdf", Bound::App, move |app, path| {
        app.run("book.exportPdf", with_path(&params, "path", path.clone()))
            .inspect(|result| {
                // The engine's warnings, as it wrote them, in the status line and an alert.
                let book = tr(&app.ui.language, "Book").to_owned();
                app.show_warnings("Export Warnings", &book, result);
                if view {
                    view_file(app, &path);
                }
            })
            // As the Book panel's other actions: the status line keeps the "Book" prefix, and the failure is
            // reported here rather than returned to be shown again without it.
            .or_else(|e| {
                app.status_error("Book", e);
                Ok(Value::Null)
            })
    })
}

/// Keeps the settings for the next export. What belongs to one job isn't kept: pages, title, separate files, flattener
/// settings of its own, the passwords and the limits they protect.
fn remember(app: &mut DesignApp, d: &Dialog) {
    app.ui.export_use_doc_name = d.b("useDocName");
    let kept = &app.ui.pdf_export;
    let Ok(Value::Object(mut saved)) = serde_json::to_value(kept) else { return };
    let own_flattener = d.fields.get("flatten").is_some_and(Value::is_object);
    for (key, value) in &mut saved {
        if !d.fields.contains_key(key) || matches!(key.as_str(), "preset" | "compressImages") || (key == "flatten" && own_flattener) {
            continue;
        }
        *value = if value.is_boolean() { json!(d.b(key)) } else { json!(d.s(key)) };
    }
    // The document's settings are read from it again.
    let held = Some(d.s("preset")).filter(|held| held != table::DOCUMENT_SETTINGS).unwrap_or_else(|| CUSTOM.to_owned());
    // Readers of `preset` (File › Package, older versions) take its values by name, so it names one only while the
    // settings are that preset's.
    saved.insert("preset".into(), json!(if model::modified(d) { CUSTOM } else { held.as_str() }));
    saved.insert("presetHeld".into(), json!(if held == CUSTOM { "" } else { held.as_str() }));
    saved.insert("compressImages".into(), json!(false));
    if !own_flattener {
        saved.insert("flattenChosen".into(), json!(true));
    }
    match serde_json::from_value(Value::Object(saved)) {
        Ok(settings) => {
            app.ui.pdf_export = settings;
            marks_bleed::remember(d, &mut app.ui.pdf_export);
        }
        Err(e) => log::warn!("Export PDF: the settings could not be kept: {e}"),
    }
}

/// The export has ended: a file that misses its standard is asked about, and one that was written is shown when that was
/// asked for. The document may have been closed meanwhile.
fn exported(app: &mut DesignApp, done: ExportDone) {
    let ExportDone { request, path, document, end } = done;
    match end {
        ExportEnd::Written(result) => {
            if let Some(skipped) = result["skippedHidden"].as_u64().filter(|n| *n > 0) {
                app.status(tr(&app.ui.language, "{n} pages on hidden spreads were left out.").replace("{n}", &skipped.to_string()));
            }
            if let Some(d) = request.dialog.as_ref().filter(|d| d.b(KEEP)) {
                presets::keep_with_document(app, d, document);
            }
            if request.dialog.is_some_and(|d| d.b("viewAfter")) {
                let first = result["files"].as_array().and_then(|files| files.first()).and_then(Value::as_str);
                view_file(app, first.unwrap_or(&path));
            }
        }
        // The export would run again on the document as it is, so without it there is nothing to ask.
        ExportEnd::NeedsDecision(result) if app.session.documents().iter().any(|st| st.uid == document) => {
            questions::ask_standard(app, HeldExport { request, path, document }, &result);
        }
        ExportEnd::NeedsDecision(result) => {
            let standard = result["standard"].as_str().and_then(designcraft_engine::separations::Standard::parse).unwrap_or_default();
            app.status(tr(&app.ui.language, "The file doesn't meet {standard}: nothing was written.").replace("{standard}", standard.label()));
        }
        ExportEnd::Failed(_) | ExportEnd::Cancelled => {}
    }
}

/// View PDF after Exporting. The file is written, so a viewer that doesn't open is only said. Where files can't be opened
/// the dialog has no such option, and one remembered does nothing.
fn view_file(app: &mut DesignApp, path: &str) {
    if app.services.open_path.is_none() {
        return;
    }
    if let Err(e) = app.run("app.openFile", json!({"path": path})) {
        app.status_error("Export PDF", e);
    }
}

/// `app.openFile`: the PDF file at `path` in the system's viewer. Only PDF files, since the system's opener starts
/// programs too, and for an agent only inside its folders.
pub(crate) fn open_file(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let path = p.get("path").and_then(Value::as_str).ok_or("app.openFile: `path` is missing")?;
    let file = std::path::Path::new(path);
    if !file.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
        return Err("app.openFile: only PDF files are opened".into());
    }
    designcraft_engine::file_access::check_read(file)?;
    if !designcraft_engine::io::is_file(file) {
        return Err(format!("app.openFile: there is no file {path}"));
    }
    // A browser has no opener.
    let open = app.services.open_path.as_mut().ok_or("app.openFile: files can't be opened with the system's opener here")?;
    open(file, false)?;
    Ok(json!({"path": path}))
}

/// `app.saveExportSummary`: the open dialog's settings in words, as `file.pdfSummary` has them, in a text file.
pub(crate) fn save_summary(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let d = app.ui.dialog.as_ref().filter(|d| d.id == ID).ok_or("app.saveExportSummary: Export PDF is not open")?;
    let params = summary_params(app, d);
    let document = app.session.active().map(|st| st.doc.title.clone()).ok_or("app.saveExportSummary: no document is open")?;
    // Not through `app.run`: the parameters can hold passwords, of which the text only says that they are set.
    let write = move |app: &mut DesignApp, path: String| {
        app.session.execute("file.pdfSummary", &with_path(&params, "path", path.clone())).map_err(|e| e.to_string())?;
        Ok(json!({"path": path}))
    };
    match p.get("path").and_then(Value::as_str) {
        Some(path) => write(app, path.to_owned()),
        None => {
            let name = tr(&app.ui.language, "{name} summary.txt").replace("{name}", &document);
            app.ask_save(&name, Bound::Document, write)
        }
    }
}

/// `app.loadExportProfile`: loads an ICC profile, which the open dialog then lists.
pub(crate) fn load_profile(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    match p.get("path").and_then(Value::as_str) {
        Some(path) => load_color_profile(app, path.to_owned()),
        None => app.ask_open("icc", Bound::App, load_color_profile),
    }
}
