//! Print › Save as PDF…: the last entry of the Printer menu, which writes the job to a file instead of sending it.
//!
//! The draft's `destination` is `pdf` then. The printer and the settings that are about it stay in the draft for when a
//! printer is chosen again, and stay in the settings a document keeps; the job leaves them out.

use craft_print::ui::Printer;
use craft_ui::patterns::form_dialogs::Param;
use designcraft_engine::cmd::print_file_params;
use serde_json::{Value, json};

use super::{
    ID, PRINTER_CHOSEN, advanced, edited, job_params, leave_printer, named_section, notes, objection, pdf_preset, refuse, same_document, scope, settings,
    unused,
};
use crate::DesignApp;
use crate::dialogs::{Bound, Dialog, with_path};
use crate::i18n::tr;

pub(super) const FIELD: &str = "destination";
/// The value of [`FIELD`], and of the destination remembered between sessions, for a file.
const PDF: &str = "pdf";

/// The menu entry's name among the printers, with a control character no queue's name has. The library's section layout
/// lists printers only; once it offers its own `Destination::File` there, that replaces this entry.
const ENTRY: &str = "\u{1}pdf";

/// Craft words the dialog replaces for a file, besides those it always does.
pub(super) const RENAMED: &[(&str, &str)] = &[("printDialog.done", "Save"), ("printDialog.print", "Print to PDF\u{2026}")];

/// The rows, by key, of settings that are about the printer. The paper and the scale aren't: a file can hold the pages on
/// sheets.
const UNUSED: [&str; 5] = ["copies", "collate", "duplex", "splitJobs", "pagesPerJob"];

/// Whether the job is saved as a PDF file.
pub(super) fn to_file(d: &Dialog) -> bool {
    d.s(FIELD) == PDF
}

/// Opens the draft on the destination used last.
pub(super) fn recall(app: &DesignApp, d: &mut Dialog) {
    if app.ui.print_destination == PDF {
        d.fields.insert(FIELD.into(), json!(PDF));
    }
}

/// The entry of the Printer menu.
pub(super) fn entry(lang: &str) -> Printer {
    Printer::new(ENTRY).label(tr(lang, "Save as PDF\u{2026}"))
}

/// The name of the Printer menu's chosen entry.
pub(super) fn chosen(d: &Dialog) -> String {
    if to_file(d) { ENTRY.to_owned() } else { d.s("printer") }
}

/// Takes the pick `name` of the Printer menu. Returns what to say through the polite live region: that settings away from the
/// menu became available or stopped being so.
pub(super) fn pick(app: &mut DesignApp, d: &mut Dialog, name: String) -> Option<String> {
    let was_file = to_file(d);
    let is_file = name == ENTRY;
    if is_file {
        d.fields.insert(FIELD.into(), json!(PDF));
        app.ui.print_destination = PDF.to_owned();
    } else {
        d.fields.remove(FIELD);
        d.fields.remove(pdf_preset::FIELD);
        app.ui.print_destination.clear();
        if name != d.s("printer") {
            leave_printer(d);
            d.fields.insert("printer".into(), json!(name));
            app.ui.print_printer = name;
        }
        d.fields.insert(PRINTER_CHOSEN.into(), json!(true));
    }
    edited(d);
    if was_file == is_file {
        return None;
    }
    let said = if is_file { "Copies and printer options unavailable: saving a PDF file" } else { "Copies and printer options available" };
    Some(tr(&app.ui.language, said).to_owned())
}

/// Switches the draft to Save as PDF, as the Printer menu does.
pub(super) fn pick_file(app: &mut DesignApp, d: &mut Dialog) -> Option<String> {
    pick(app, d, ENTRY.to_owned())
}

/// `rows` with the printer's settings disabled while the job goes to a file.
pub(super) fn dim(lang: &str, d: &Dialog, rows: Vec<Param>) -> Vec<Param> {
    if !to_file(d) {
        return rows;
    }
    let why = tr(lang, "Not used when saving a PDF");
    unused::dim(rows, "unusedForPdf", why, |key| UNUSED.contains(&key) || advanced::keyword_of(key).is_some())
}

/// Takes the printer's settings out of the job `params`.
pub(super) fn trim(params: &mut Value) {
    *params = print_file_params(params);
}

/// The draft with the printer's settings as a file has them, for the sections' checks: they can't be a reason not to save.
pub(super) fn without_printer(d: &Dialog) -> Dialog {
    let mut d = d.clone();
    d.fields.remove("copies");
    d.fields.insert("splitJobs".into(), json!(false));
    d
}

/// The file name the save dialog proposes.
fn proposed_name(app: &DesignApp, d: &Dialog) -> String {
    format!("{}.pdf", scope::title(app, d).unwrap_or_else(|| "Print".to_owned()))
}

/// The parameters to ask `file.printSummary` and `file.printLayout` about the draft with: a file's job has a `path`, which they
/// don't write.
pub(super) fn query_params(app: &DesignApp, d: &Dialog) -> Value {
    let params = job_params(app, d);
    if to_file(d) { with_path(&params, "path", proposed_name(app, d)) } else { params }
}

/// Asks where to save the job of the draft `d`, whose sections have no objection; the dialog stays open behind the save dialog,
/// and Cancel returns to it. What the command would refuse is said first, not after a file is chosen.
pub(super) fn ask(app: &mut DesignApp, d: Dialog) -> Result<Value, String> {
    let query = query_params(app, &d);
    if let Err(why) = app.session.execute("file.printSummary", &query) {
        let why = why.to_string();
        return refuse(app, d, named_section(&why), why);
    }
    let job = Job::of(app, &d);
    let name = proposed_name(app, &d);
    // A book prints with no document open.
    let bound = if scope::is_book(&d) { Bound::App } else { Bound::Document };
    app.ui.dialog = Some(d);
    app.ask_save(&name, bound, move |app, path| save(app, path, job))
}

/// What saving a draft runs.
struct Job {
    params: Value,
    /// The draft it is of, whose settings the document keeps.
    draft: Dialog,
}

impl Job {
    fn of(app: &DesignApp, d: &Dialog) -> Self {
        Self { params: job_params(app, d), draft: d.clone() }
    }
}

/// Writes the job to `path`, then keeps its settings with the document and closes the dialog. The job is the open draft's, whose
/// settings may have changed behind the save dialog, or `asked`, the one the save dialog opened for, when the dialog has
/// closed. A refusal keeps the dialog open and stores nothing.
fn save(app: &mut DesignApp, path: String, asked: Job) -> Result<Value, String> {
    let draft = app.ui.dialog.take_if(|d| d.id == ID);
    let job = match &draft {
        Some(d) if to_file(d) => {
            if let Err(why) = same_document(app, d) {
                return refuse(app, d.clone(), None, why);
            }
            if let Some((spec, why)) = objection(app, d) {
                return refuse(app, d.clone(), Some(spec), why);
            }
            Job::of(app, d)
        }
        _ => asked,
    };
    let result = match (app.run(scope::command(&job.draft), with_path(&job.params, "path", path.clone())), draft) {
        (Ok(result), _) => result,
        (Err(why), Some(d)) => return refuse(app, d, named_section(&why), why),
        (Err(why), None) => return Err(why),
    };
    let mut notes = notes(app, &result);
    notes.extend(settings::keep(app, &job.draft).err());
    let file = std::path::Path::new(&path).file_name().map_or_else(|| path.clone(), |name| name.to_string_lossy().into_owned());
    let mut said = tr(&app.ui.language, "Saved {pages} page(s) to {file}").replace("{pages}", &result["pages"].to_string()).replace("{file}", &file);
    if !notes.is_empty() {
        said = format!("{said}. {}", notes.join("; "));
        app.show_warnings("Export Warnings", &file, &json!({"warnings": notes}));
    }
    app.status(said);
    Ok(result)
}
