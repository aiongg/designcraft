//! File › Print: the table of the dialog's sections, the `file.print` parameters its draft stands
//! for, and what Print and Save do.
//!
//! The draft is the app's [`Dialog`] with the id [`ID`]: the control channel sets its fields and
//! confirms it. [`host`] shows it in craft-print's dialog. A section is one [`SectionSpec`] in
//! [`PRINT_SECTIONS`] and one file here; a new one needs both and nothing else.

use craft_ui::patterns::form_dialogs::Param;
use designcraft_engine::cmd::{
    DEFAULT_PRINT_BITMAP_RESOLUTION, DEFAULT_PRINT_OUTPUT_RESOLUTION, DEFAULT_PRINT_PLATE_RESOLUTION, is_print_sequence_refusal,
};
use serde_json::{Map, Value, json};

use super::{Dialog, link_forms, page_numbering_param};
use crate::DesignApp;

mod advanced;
mod color;
mod destination;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod destination_tests;
#[cfg(any(windows, test))]
mod driver_choices;
mod failed;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod failed_tests;
mod general;
mod graphics;
pub(crate) mod host;
mod image_quality;
mod marks_bleed;
mod output;
mod parts;
mod pass_through;
mod pdf_preset;
mod preview;
mod printer_info;
mod scope;
mod separations;
mod settings;
mod setup;
mod summary;
#[cfg(test)]
mod tests;
mod textures;
mod unused;

#[cfg(windows)]
pub(super) use driver_choices::copy_back;

/// The dialog's id.
pub(crate) const ID: &str = "print";

/// The draft field that makes the confirm keep the settings with the document instead of printing.
const SAVE: &str = "save";

/// Stored settings no section has a control for, kept as they are: see [`print_seed`].
const CARRIED: &str = "carriedSettings";

/// One section of the dialog. Its fields in the draft have the names of its rows' keys; no other
/// section writes them.
pub(crate) struct SectionSpec {
    /// The value of the draft's `section` while it shows, and the id of its `file.printSummary` group.
    pub(crate) id: &'static str,
    /// Its name in the list, an i18n key.
    pub(crate) label: &'static str,
    /// The `file.print` keys it writes and reads back. A refusal that names one shows this section.
    pub(crate) keys: &'static [&'static str],
    /// Whether it is listed: a section without a control is not.
    pub(crate) shown: fn(&DesignApp, &Dialog) -> bool,
    /// Its rows, made again every pass.
    pub(crate) rows: fn(&mut DesignApp, &Dialog) -> Vec<Param>,
    /// Sets its fields from the `file.print` parameters it finds; a key that is missing leaves its fields.
    pub(crate) seed: fn(&mut Dialog, &Value),
    /// Adds its fields to the `file.print` parameters. Runs whether or not the section is listed.
    pub(crate) params: fn(&Dialog, &mut Value),
    /// Why its fields can't print, an i18n key: keeps the dialog open.
    pub(crate) check: fn(&Dialog) -> Option<String>,
    /// Like `check`, for what takes the document to say: asked when the dialog is confirmed.
    pub(crate) verify: fn(&DesignApp, &Dialog) -> Option<String>,
    /// Runs the action a button of its rows asked for ([`Param::action`]). The sections layout draws
    /// no title-row buttons, so a section's buttons stand in its rows.
    pub(crate) action: fn(&mut DesignApp, &mut Dialog, &str),
    /// What to say through the polite live region when an edit turned the first draft into the second: a
    /// change of its rows away from the control edited, in the interface language given.
    pub(crate) announcement: fn(&str, &Dialog, &Dialog) -> Option<String>,
}

impl SectionSpec {
    /// A section that is always listed, with no fields of its own yet.
    pub(crate) const fn new(id: &'static str, label: &'static str, rows: fn(&mut DesignApp, &Dialog) -> Vec<Param>) -> Self {
        SectionSpec {
            id,
            label,
            keys: &[],
            shown: |_, _| true,
            rows,
            seed: |_, _| {},
            params: |_, _| {},
            check: |_| None,
            verify: |_, _| None,
            action: |_, _, _| {},
            announcement: |_, _, _| None,
        }
    }
}

/// The sections, in list order.
pub(crate) const PRINT_SECTIONS: &[SectionSpec] = &[
    general::SECTION,
    setup::SECTION,
    marks_bleed::SECTION,
    output::SECTION,
    graphics::SECTION,
    color::SECTION,
    advanced::SECTION,
    summary::SECTION,
];

/// The section listed under `id`.
fn section(id: &str) -> Option<&'static SectionSpec> {
    PRINT_SECTIONS.iter().find(|spec| spec.id == id)
}

/// The fields a new draft starts with.
pub(super) fn defaults() -> Value {
    json!({
        "section": "general",
        "copies": 1,
        "collate": true,
        "colorMode": "unchanged",
        "textAsBlack": false,
        "colorHandling": "app",
        "printerProfile": "",
        "preserveRgb": false,
        "preserveCmyk": false,
        "range": "all",
        "pages": "1",
        "sequence": "all",
        "reverseOrder": false,
        "spreads": false,
        "separateSizes": false,
        "parentPages": false,
        "printBlankPages": true,
        "layers": "visiblePrintable",
        "nonPrinting": false,
        "guidesOn": false,
        "scaling": "shrinkToFit",
        "duplex": "default",
        "bleed": false,
        "slug": false,
        "marksCrop": false,
        "marksBleed": false,
        "marksRegistration": false,
        "marksColorBars": false,
        "marksPageInfo": false,
        "marksType": "default",
        "marksWeight": "0.25 pt",
        "marksOffset": "6 pt",
        "standard": "none",
        "flatten": "",
        "separationsOutput": "plates",
        "plateResolution": DEFAULT_PRINT_PLATE_RESOLUTION,
        "screening": "default",
        "inks": [],
        "flip": "none",
        "negative": false,
        "simulateOverprint": false,
        "compressImages": false,
        "imageQuality": "",
        "downsample": "none",
        "downsamplePpi": 300.0,
        "downsampleAbove": 450.0,
        "sendData": "all",
        "outputResolution": DEFAULT_PRINT_OUTPUT_RESOLUTION,
        "fonts": "subset",
        "asBitmap": false,
        "bitmapResolution": DEFAULT_PRINT_BITMAP_RESOLUTION,
        "splitJobs": false,
        "pagesPerJob": parts::PAGES,
    })
}

/// File › Print: the document's stored print settings over the defaults, on the printer and the
/// section used last.
pub fn open_print(app: &mut DesignApp) {
    open(app, None);
}

/// The dialog, for `scope` when there is one ([`scope::read`]). A book has no document whose settings to start from.
fn open(app: &mut DesignApp, scope: Option<Value>) {
    let printers = app.session.execute("file.printers", &json!({})).unwrap_or_default();
    let mut d = Dialog::new(ID, json!({"printers": printers["printers"], "defaultPrinter": printers["default"]}));
    d.unit = super::doc_unit(app);
    let of_book = scope.as_ref().is_some_and(|scope| scope["kind"] == "book");
    super::marks_bleed::open(&mut d, app.session.active().filter(|_| !of_book).map(|st| &*st.doc));
    if !of_book {
        settings::recall(app, &mut d);
        general::note_current_page(app, &mut d);
    }
    let last = app.ui.print_printer.as_str();
    let printer = if !last.is_empty() && listed(&d, last) { last.to_owned() } else { system_printer(&d) };
    d.fields.insert("printer".into(), json!(printer));
    destination::recall(app, &mut d);
    match scope {
        // Opens on General, where the pages are.
        Some(scope) => scope::seed(&mut d, scope),
        None => {
            if let Some(spec) = section(&app.ui.print_section).filter(|spec| (spec.shown)(app, &d)) {
                d.fields.insert("section".into(), json!(spec.id));
            }
        }
    }
    app.ui.dialog = Some(d);
}

/// `file.printDialog {section?, scope?}`: opens the dialog, on `section` when one is named, for the documents or pages of
/// `scope`.
pub(crate) fn open_command(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    const COMMAND: &str = "file.printDialog";
    let named = match p.get("section") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_str().and_then(section).ok_or_else(|| {
            let ids: Vec<&str> = PRINT_SECTIONS.iter().map(|spec| spec.id).collect();
            format!("{COMMAND}: `section` is one of {}, not {v}", ids.join(", "))
        })?),
    };
    let scope = scope::read(app, p.get("scope")).map_err(|why| format!("{COMMAND}: {why}"))?;
    if app.session.active().is_none() && scope.is_none() {
        return Err(format!("{COMMAND}: no document is open"));
    }
    super::cancel(app);
    open(app, scope);
    if let (Some(spec), Some(d)) = (named, app.ui.dialog.as_mut()) {
        d.fields.insert("section".into(), json!(spec.id));
    }
    Ok(Value::Null)
}

/// Whether the printer `name` is among the draft's printers.
fn listed(d: &Dialog, name: &str) -> bool {
    d.fields.get("printers").and_then(Value::as_array).is_some_and(|names| names.iter().any(|listed| listed.as_str() == Some(name)))
}

/// The system's default printer, else the first one; empty without printers.
fn system_printer(d: &Dialog) -> String {
    let default = d.fields.get("defaultPrinter").and_then(Value::as_str);
    default.or_else(|| d.fields.get("printers")?.as_array()?.first()?.as_str()).unwrap_or_default().to_owned()
}

/// What belongs to the printer the draft leaves: its paper, its options, its driver settings and whether it gets the PDF as
/// it is.
pub(super) fn forget_printer(d: &mut Dialog) {
    d.fields.remove("media");
    d.fields.remove("driverOptions");
    d.fields.remove(pass_through::FIELD);
    d.fields.remove(host::NOTICE);
    #[cfg(windows)]
    d.forget_printer_driver();
}

/// A choice field as `file.print` takes it: a text as typed, a boolean or number as given, and `fallback` when it is
/// missing, null or empty.
fn print_choice(d: &Dialog, k: &str, fallback: Value) -> Value {
    match d.fields.get(k) {
        None | Some(Value::Null) => fallback,
        Some(Value::String(s)) if s.is_empty() => fallback,
        Some(v) => v.clone(),
    }
}

/// Puts the parameter `key` of `p` into the field of the same name, when `p` has it.
fn seed_field(d: &mut Dialog, p: &Value, key: &str) {
    if let Some(v) = p.get(key).filter(|v| !v.is_null()) {
        d.fields.insert(key.into(), v.clone());
    }
}

/// The `file.print` parameters the draft stands for: those of [`settings_params`] its destination has a use for. A file's
/// `path` is chosen when the job is saved.
pub(crate) fn print_params(d: &Dialog) -> Value {
    let mut params = settings_params(d);
    if destination::to_file(d) {
        destination::trim(&mut params);
    } else if pass_through::on(d) {
        pass_through::trim(&mut params);
    }
    params
}

/// The printer, then each section's own settings, whether or not this job uses them: what a document keeps.
fn settings_params(d: &Dialog) -> Value {
    let mut params = d.fields.get(CARRIED).filter(|v| v.is_object()).cloned().unwrap_or_else(|| json!({}));
    let printer = d.s("printer");
    params["printer"] = if printer.is_empty() { Value::Null } else { json!(printer) };
    for spec in PRINT_SECTIONS {
        (spec.params)(d, &mut params);
    }
    params
}

/// The inverse of [`print_params`] for stored settings: fills the draft from the `file.print`
/// parameters `params`. A stored key no section has is carried, so printing or saving from the
/// dialog keeps it; the Summary names it.
pub(crate) fn print_seed(d: &mut Dialog, params: &Value) {
    for spec in PRINT_SECTIONS {
        (spec.seed)(d, params);
    }
    let carried: Map<String, Value> = params
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, _)| !PRINT_SECTIONS.iter().any(|spec| spec.keys.contains(&key.as_str())))
        .filter(|(key, _)| designcraft_engine::cmd::print_stored_keys().contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    if carried.is_empty() {
        d.fields.remove(CARRIED);
    } else {
        d.fields.insert(CARRIED.into(), Value::Object(carried));
    }
}

/// The parameters of the job the draft stands for: `file.print`'s for the active document, whose page names a typed range
/// may use, or `book.print`'s.
fn job_params(app: &DesignApp, d: &Dialog) -> Value {
    let mut params = print_params(d);
    match scope::documents(d) {
        Some(documents) => {
            params["documents"] = documents;
            // A PDF preset's tagging, which pages merged from several documents can't keep.
            params["tagged"] = Value::Null;
        }
        None => params["pageNumbering"] = page_numbering_param(app),
    }
    general::add_view_guides(app, d, &mut params);
    params
}

/// What the document keeps of the draft.
fn kept_params(app: &DesignApp, d: &Dialog) -> Value {
    let mut params = settings_params(d);
    general::add_view_guides(app, d, &mut params);
    params
}

/// The first section, in table order, whose fields can't print, and why.
fn refusal(d: &Dialog) -> Option<(&'static SectionSpec, String)> {
    let d = &if destination::to_file(d) { destination::without_printer(d) } else { pass_through::as_sent(d) };
    PRINT_SECTIONS.iter().find_map(|spec| (spec.check)(d).map(|why| (spec, why)))
}

/// [`refusal`], or the first section that can't print in the active document, and why.
fn objection(app: &DesignApp, d: &Dialog) -> Option<(&'static SectionSpec, String)> {
    refusal(d).or_else(|| PRINT_SECTIONS.iter().find_map(|spec| (spec.verify)(app, d).map(|why| (spec, why))))
}

/// Keeps the dialog open, saying `why` on the section `spec`, or on the shown one.
fn refuse(app: &mut DesignApp, mut d: Dialog, spec: Option<&SectionSpec>, why: String) -> Result<Value, String> {
    match spec {
        Some(spec) => {
            d.fields.insert("section".into(), json!(spec.id));
            d.fields.insert("statusSection".into(), json!(spec.id));
        }
        None => {
            d.fields.remove("statusSection");
        }
    }
    let why = plain(&why).to_owned();
    d.fields.insert("status".into(), json!(why));
    d.announce_status = true;
    app.ui.dialog = Some(d);
    Err(why)
}

/// The refusal `why` of a command without the words that name the command.
fn plain(why: &str) -> &str {
    why.strip_prefix("invalid parameters for `").and_then(|rest| rest.split_once("`: ")).map_or(why, |(_, message)| message)
}

/// The section whose parameter, or a member of it, the refusal `why` names in backquotes, as commands
/// do; `None` when it names none, or keys of several sections. The one about Odd or Even Pages has no key in it.
fn named_section(why: &str) -> Option<&'static SectionSpec> {
    if is_print_sequence_refusal(plain(why)) {
        return section("general");
    }
    let quoted: Vec<&str> = why.split('`').skip(1).step_by(2).filter_map(|word| word.split('.').next()).collect();
    let mut named = PRINT_SECTIONS.iter().filter(|spec| quoted.iter().any(|word| spec.keys.contains(word)));
    named.next().filter(|_| named.next().is_none())
}

/// Print, or Save when the draft has [`SAVE`]: the sections' checks, then the job or the store. A
/// refusal keeps the dialog open, saying why.
pub(super) fn confirm(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    // Taken off the draft, so a refused Save doesn't turn the next Print into one.
    let save = d.fields.remove(SAVE).is_some_and(|v| v == true);
    if let Some((spec, why)) = objection(app, &d) {
        return refuse(app, d, Some(spec), why);
    }
    let params = job_params(app, &d);
    if save && scope::is_book(&d) {
        return refuse(app, d, None, "A book has no document to keep print settings with.".to_owned());
    }
    if save {
        return match settings::store(app, &kept_params(app, &d)) {
            Ok(stored) => {
                app.status(crate::i18n::tr(&app.ui.language, "Print settings saved with the document").to_owned());
                Ok(stored)
            }
            Err(why) => refuse(app, d, named_section(&why), why),
        };
    }
    // Missing or modified links are said before printing, not after; those of a book's documents by the print.
    let d = if scope::is_book(&d) {
        d
    } else {
        match link_forms::hold_output(app, d) {
            Ok(d) => d,
            Err(held) => return held,
        }
    };
    if destination::to_file(&d) {
        return destination::ask(app, d);
    }
    submit(app, d, params)
}

/// Sends the job `params`, then keeps its settings with the document; a book keeps none. A refusal
/// keeps the dialog open and stores nothing.
fn submit(app: &mut DesignApp, mut d: Dialog, params: Value) -> Result<Value, String> {
    let kept = kept_params(app, &d);
    #[cfg(windows)]
    if let Some(error) = d.print_driver.error.clone() {
        return refuse(app, d, None, error);
    }
    #[cfg(windows)]
    app.session.stage_print_driver_settings(d.print_driver.settings.clone());
    let result = app.run(scope::command(&d), params.clone());
    #[cfg(windows)]
    app.session.stage_print_driver_settings(None);
    let r = match result {
        Ok(r) => r,
        Err(why) => {
            failed::note(&mut d, app.session.take_print_failure());
            return refuse(app, d, named_section(&why), why);
        }
    };
    if let Some(printer) = params["printer"].as_str() {
        app.ui.print_printer = printer.to_owned();
    }
    let stored = settings::keep(app, &d, &kept);
    let printer = r["printer"].as_str().unwrap_or_else(|| crate::i18n::tr(&app.ui.language, "the default printer"));
    let mut said = crate::i18n::tr(&app.ui.language, "Submitted {count} page(s) to {printer}")
        .replace("{count}", &r["pages"].to_string())
        .replace("{printer}", printer);
    if let Err(why) = stored {
        // The job is on its way: what couldn't be kept is said beside it.
        said = format!("{said}. {why}");
    }
    app.status(said);
    Ok(r)
}
