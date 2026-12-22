//! File › Print: the table of the dialog's sections, the `file.print` parameters its draft stands
//! for, and what Print and Save do.
//!
//! The draft is the app's [`Dialog`] with the id [`ID`]: the control channel sets its fields and
//! confirms it. [`host`] shows it in craft-print's dialog. A section is one [`SectionSpec`] in
//! [`PRINT_SECTIONS`] and one file here; a new one needs both and nothing else.

use craft_ui::patterns::form_dialogs::Param;
use designcraft_engine::cmd::{
    DEFAULT_PRINT_BITMAP_RESOLUTION, DEFAULT_PRINT_OUTPUT_RESOLUTION, DEFAULT_PRINT_PLATE_RESOLUTION, DEFAULT_PRINT_PROOF_RESOLUTION,
    is_print_sequence_refusal, proof_json,
};
use serde_json::{Map, Value, json};

use super::print_controls::PaperDraft;
use super::{Dialog, page_numbering_param};
use crate::DesignApp;
use separations::PlacedInks;

mod advanced;
pub(super) mod booklet;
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
mod ink_notes;
mod marks_bleed;
mod output;
mod parts;
mod pass_through;
mod pdf_preset;
pub(crate) mod placed_files;
pub(crate) mod preset_editor;
pub(crate) mod presets;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod presets_tests;
pub(super) mod preview;
mod printer_info;
mod scope;
mod separations;
mod settings;
pub(super) mod setup;
#[cfg(test)]
mod setup_tests;
mod summary;
#[cfg(test)]
mod tests;
pub(super) mod textures;
mod trapping;
mod unused;

#[cfg(windows)]
pub(super) use driver_choices::copy_back;

/// The dialog's id.
pub(crate) const ID: &str = "print";

/// The draft field that makes the confirm keep the settings with the document instead of printing.
const SAVE: &str = "save";

/// Stored settings no section has a control for, kept as they are: see [`print_seed`].
const CARRIED: &str = "carriedSettings";

/// The document the draft belongs to: see [`document`].
const DOCUMENT: &str = "doc";

/// Whether the printer was picked for this job; otherwise it is the one used last, or none yet, and gives way to the
/// system's default when the spooler doesn't list it.
pub(super) const PRINTER_CHOSEN: &str = "printerChosen";

/// The draft's own notes. The control channel reads them and is refused when it sets one: see
/// [`note_refusal`].
const BOOKKEEPING: [&str; 6] = [DOCUMENT, PRINTER_CHOSEN, CARRIED, settings::OPENED, scope::FIELD, presets::TAKEN];

/// Whether the draft field `key` is a note of the dialog itself, no setting.
fn is_note(key: &str) -> bool {
    BOOKKEEPING.contains(&key)
}

/// Why the control channel can't set `fields` in the dialog `id`: one of them is a note of this dialog, or of a print preset's.
pub(crate) fn note_refusal(id: &str, fields: impl IntoIterator<Item = impl AsRef<str>>) -> Option<String> {
    let note = fields.into_iter().find(|field| [ID, preset_editor::ID].contains(&id) && is_note(field.as_ref()))?;
    Some(format!("`{}` is the dialog's own note and can't be set", note.as_ref()))
}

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
    let mut fields = json!({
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
        "layers": "visibleAndPrintable",
        "includeNonPrinting": false,
        "guidesOn": false,
        "paperSize": "",
        "paperWidth": "",
        "paperHeight": "",
        "paperOffset": "0 pt",
        "paperGap": "0 pt",
        "paperTransverse": false,
        "orientation": "auto",
        "position": "center",
        "scaling": "shrinkToFit",
        "scaleWidth": 100,
        "scaleHeight": 100,
        "constrain": true,
        "tile": "off",
        "overlap": "0 pt",
        "thumbnails": false,
        "perSheet": "4",
        "duplex": "default",
    });
    // An object of its own: with every field in one, `json!` passes the compiler's recursion limit.
    let output = json!({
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
        "ignoreSpreadOverrides": false,
        "spotOverlapsToProcess": false,
        "separationsOutput": "plates",
        "plateResolution": DEFAULT_PRINT_PLATE_RESOLUTION,
        "screening": "default",
        "dotShape": "round",
        "inks": [],
        "flip": "none",
        "negative": false,
        "simulateOverprint": false,
        "trapping": "off",
        "trapChecklist": false,
        "printSource": "document",
        "proofResolution": DEFAULT_PRINT_PROOF_RESOLUTION,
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
    });
    if let (Some(fields), Value::Object(output)) = (fields.as_object_mut(), output) {
        fields.extend(output);
    }
    fields
}

/// Puts in the draft what its settings start with that the user chose elsewhere: the condition a proof prints with and the
/// transparency flattener.
fn open_choices(app: &DesignApp, d: &mut Dialog) {
    d.fields.insert(color::CONDITION.into(), proof_json(&app.ui.proof_setup));
    d.fields.insert("flatten".into(), json!(crate::flattener_choice::default_value(app)));
}

/// A draft for the active document: its stored print settings, or else the user's default preset, over the defaults, on the
/// printer and the section used last, with the fields `given` over that; null is a field left out.
pub(crate) fn draft(app: &mut DesignApp, given: Value) -> Dialog {
    draft_for(app, None, given)
}

/// [`draft`] for `scope` when there is one ([`scope::read`]). Every way of opening the dialog makes its
/// draft here. A book has no document whose settings to start from, and its draft belongs to none.
fn draft_for(app: &mut DesignApp, scope: Option<Value>, given: Value) -> Dialog {
    let mut d = Dialog::new(ID, json!({}));
    d.unit = super::doc_unit(app);
    let of_book = scope.as_ref().is_some_and(|scope| scope["kind"] == "book");
    // The printer's name is checked once the spooler has listed its queues.
    d.fields.insert("printer".into(), json!(app.ui.print_printer));
    super::marks_bleed::open(&mut d, app.session.active().filter(|_| !of_book).map(|st| &*st.doc));
    open_choices(app, &mut d);
    if !of_book {
        d.fields.insert(DOCUMENT.into(), crate::object_style_dialog::document_key(app));
        settings::recall(app, &mut d);
        general::note_current_page(app, &mut d);
    }
    presets::open(app, &mut d);
    destination::recall(app, &mut d);
    match scope {
        // Opens on General, where the pages are.
        Some(scope) => {
            scope::seed(&mut d, scope);
            // What was picked elsewhere is no change of the stored settings.
            if !of_book {
                settings::note_opened(&mut d);
                presets::note_shown(&mut d);
            }
        }
        None => {
            if let Some(spec) = section(&app.ui.print_section).filter(|spec| (spec.shown)(app, &d)) {
                d.fields.insert("section".into(), json!(spec.id));
            }
        }
    }
    let Value::Object(mut given) = given else { return d };
    given.retain(|key, value| !value.is_null() && !is_note(key));
    // The preset first: the fields given beside it go over its settings.
    if let Some(Value::String(name)) = given.remove(presets::FIELD)
        && let Err(why) = presets::choose(app, &mut d, &name)
    {
        blame(&mut d, None, &why);
    }
    if given.contains_key("printer") {
        d.fields.insert(PRINTER_CHOSEN.into(), json!(true));
    }
    d.fields.extend(given);
    separations::settle(app, &mut d, PlacedInks::Known);
    d
}

/// File › Print.
pub fn open_print(app: &mut DesignApp) {
    let d = draft(app, Value::Null);
    app.ui.dialog = Some(d);
}

/// `file.printDialog {section?, scope?}`: opens the dialog, on `section` when one is named, for the documents or pages of
/// `scope`.
pub(crate) fn open_command(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    const COMMAND: &str = "file.printDialog";
    let mut given = json!({});
    if let Some(v) = p.get("section").filter(|v| !v.is_null()) {
        let spec = v.as_str().and_then(section).ok_or_else(|| {
            let ids: Vec<&str> = PRINT_SECTIONS.iter().map(|spec| spec.id).collect();
            format!("{COMMAND}: `section` is one of {}, not {v}", ids.join(", "))
        })?;
        given["section"] = json!(spec.id);
    }
    let scope = scope::read(app, p.get("scope")).map_err(|why| format!("{COMMAND}: {why}"))?;
    if app.session.active().is_none() && scope.is_none() {
        return Err(format!("{COMMAND}: no document is open"));
    }
    super::cancel(app);
    let d = draft_for(app, scope, given);
    app.ui.dialog = Some(d);
    Ok(Value::Null)
}

/// The document the draft `d` was opened on, while it is the active one and was not reverted since; none
/// for a book, whose documents print from their files. What the dialog shows and does about a document goes
/// through this, so it never mixes two.
fn document<'a>(app: &'a DesignApp, d: &Dialog) -> Option<&'a designcraft_engine::DocState> {
    let key = crate::object_style_dialog::document_key(app);
    app.session.active().filter(|_| !scope::is_book(d) && d.fields.get(DOCUMENT) == Some(&key))
}

/// Shows the draft `d` again after a dialog that took its place. When its document was closed meanwhile the draft is
/// dropped, and the status line says so. A book's draft and a preset's need no document.
pub(super) fn give_back(app: &mut DesignApp, d: Dialog) {
    let uid = d.fields.get(DOCUMENT).filter(|_| d.id != preset_editor::ID).map(|key| key.get(0).and_then(Value::as_u64));
    if uid.is_none_or(|uid| app.session.documents().iter().any(|st| Some(st.uid) == uid)) {
        app.ui.dialog = Some(d);
    } else {
        let said = crate::i18n::tr(&app.ui.language, "Print closed: its document is no longer open.").to_owned();
        app.status_announced(said);
    }
}

/// Gives the draft `d` the condition its proof prints with.
pub(super) fn set_proof(d: &mut Dialog, condition: Value) {
    d.fields.insert(color::CONDITION.into(), condition);
    edited(d);
}

/// Refuses for a draft whose document isn't the active one ([`document`]). A book's draft has none, nor has a preset's while
/// no document is open.
fn same_document(app: &DesignApp, d: &Dialog) -> Result<(), String> {
    match document(app, d) {
        Some(_) => Ok(()),
        None if scope::is_book(d) || !d.fields.contains_key(DOCUMENT) => Ok(()),
        None => Err("The active document changed after Print opened. Go back to it, or open Print again.".to_owned()),
    }
}

/// What follows a change of the draft's settings, whoever made it: a refusal or a notice was about the
/// settings as they were.
pub(super) fn edited(d: &mut Dialog) {
    d.fields.remove("status");
    d.fields.remove("statusSection");
    d.fields.remove(host::NOTICE);
    d.announce_status = false;
}

/// Shows `text`, which is no refusal, above the sections until the next change; the window reads it out.
fn say(d: &mut Dialog, text: String) {
    d.fields.insert(host::NOTICE.into(), json!(text));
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

/// The printer `name` is chosen for the draft (empty: the system's default queue), also when it is the
/// one the draft has. What belonged to another one goes. Returns whether the printer changed.
pub(super) fn choose_printer(d: &mut Dialog, name: &str) -> bool {
    d.fields.insert(PRINTER_CHOSEN.into(), json!(true));
    if d.s("printer") == name {
        return false;
    }
    forget_printer(d);
    d.fields.insert("printer".into(), json!(name));
    edited(d);
    true
}

/// Drops what belongs to the printer the draft leaves: its paper, its options, its driver settings and whether it gets the
/// PDF as it is.
fn forget_printer(d: &mut Dialog) {
    setup::forget_media(d);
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
    general::settle_params(app, d, &mut params);
    params
}

/// What the document keeps of the draft: also the settings this job has no use for.
fn kept_params(app: &DesignApp, d: &Dialog) -> Value {
    let mut params = settings_params(d);
    general::settle_params(app, d, &mut params);
    params
}

/// Adds to `params` what the dialog knows of the job's paper, for a query that would otherwise ask the printer or do without.
fn add_paper(paper: &PaperDraft, params: &mut Value) {
    if let Some(known) = &paper.paper {
        params["paperSize"] = json!([known.width, known.height]);
        // Margins that make no sense count as not known.
        params["imageable"] = json!(known.margins.filter(|_| known.printable().is_some()));
    }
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
    // Shown now, the dialog prints what it shows.
    d.fields.remove(presets::DIRECT);
    let why = blame(&mut d, spec, &why);
    app.ui.dialog = Some(d);
    Err(why)
}

/// Makes the draft say the refusal `why` on the section `spec`, or on the shown one. Returns it as it is said.
fn blame(d: &mut Dialog, spec: Option<&SectionSpec>, why: &str) -> String {
    match spec {
        Some(spec) => {
            d.fields.insert("section".into(), json!(spec.id));
            d.fields.insert("statusSection".into(), json!(spec.id));
        }
        None => {
            d.fields.remove("statusSection");
        }
    }
    let why = plain(why).to_owned();
    d.fields.insert("status".into(), json!(why));
    d.announce_status = true;
    why
}

/// The refusal `why` of a command without the words that name the command.
pub(super) fn plain(why: &str) -> &str {
    why.strip_prefix("invalid parameters for `").and_then(|rest| rest.split_once("`: ")).map_or(why, |(_, message)| message)
}

/// The section whose parameter, or a member of it, the refusal `why` is about: after the command's own
/// name, a refusal has it in backquotes before any value, which could itself read like a parameter.
/// The checks of the job's PDF name Export PDF as the command. `None` when it names none. The refusal
/// about Odd or Even Pages names no key.
fn named_section(why: &str) -> Option<&'static SectionSpec> {
    // Not the name of the preset the value came from.
    let why = plain(why).rsplit_once(" (from the print preset `").map_or_else(|| plain(why), |(refusal, _)| refusal);
    if is_print_sequence_refusal(why) {
        return section("general");
    }
    let mut quoted = why.split('`').skip(1).step_by(2);
    let commands = ["file.print", "book.print", "file.exportPdf", settings::COMMAND];
    let key = quoted.find(|name| !commands.contains(name))?.split('.').next()?;
    PRINT_SECTIONS.iter().find(|spec| spec.keys.contains(&key))
}

/// Print, or Save when the draft has [`SAVE`]: the sections' checks, then the job or the store. A
/// refusal keeps the dialog open, saying why.
pub(super) fn confirm(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    // Taken off the draft, so a refused Save doesn't turn the next Print into one.
    let save = d.fields.remove(SAVE).is_some_and(|v| v == true);
    if let Err(why) = same_document(app, &d).and_then(|()| presets::settle(app, &mut d)) {
        return refuse(app, d, None, why);
    }
    // The control channel may have changed the draft since it was last shown.
    separations::settle(app, &mut d, if save { PlacedInks::Known } else { PlacedInks::Read });
    if let Some((spec, why)) = objection(app, &d) {
        return refuse(app, d, Some(spec), why);
    }
    if save && scope::is_book(&d) {
        return refuse(app, d, None, "A book has no document to keep print settings with.".to_owned());
    }
    if save {
        return match settings::store(app, &d) {
            Ok(stored) => {
                app.status(crate::i18n::tr(&app.ui.language, "Print settings saved with the document").to_owned());
                Ok(stored)
            }
            Err(why) => refuse(app, d, named_section(&why), why),
        };
    }
    // Missing or modified links and preflight errors are said before printing, not after; those of a book's documents by the print.
    let d = if scope::is_book(&d) {
        d
    } else {
        match crate::preflight_output::hold_links_and_preflight(app, d) {
            Ok(d) => d,
            Err(held) => return held,
        }
    };
    if destination::to_file(&d) {
        return destination::ask(app, d);
    }
    let params = match presets::direct(&d) {
        Some(name) => presets::direct_params(app, &d, name),
        None => job_params(app, &d),
    };
    submit(app, d, params)
}

/// Sends the job `params`.
fn submit(app: &mut DesignApp, d: Dialog, params: Value) -> Result<Value, String> {
    #[cfg(windows)]
    if let Some(error) = d.print_driver.error.clone() {
        return refuse(app, d, None, error);
    }
    #[cfg(windows)]
    app.session.stage_print_driver_settings(d.print_driver.settings.clone());
    let result = app.run(scope::command(&d), params.clone());
    #[cfg(windows)]
    app.session.stage_print_driver_settings(None);
    finish(app, d, &params, result)
}

/// What the `result` of a job says it left out or changed, in the interface language where that is this module's text.
fn notes(app: &DesignApp, result: &Value) -> Vec<String> {
    let mut notes: Vec<String> = result["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
    let hidden = result["skippedHidden"].as_u64().unwrap_or(0);
    if hidden > 0 {
        let said = crate::i18n::tr(&app.ui.language, "Pages left out because their spread is hidden: {count}");
        notes.push(said.replace("{count}", &hidden.to_string()));
    }
    notes
}

/// What follows the job `params`, by its `result`. A job that was sent keeps its settings with the
/// document, unless a preset printed at once, and says what it left out or changed. A refusal, or a failure after some of the jobs went
/// out, keeps the dialog open and stores nothing.
fn finish(app: &mut DesignApp, mut d: Dialog, params: &Value, result: Result<Value, String>) -> Result<Value, String> {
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
    let mut notes = notes(app, &r);
    let preset = presets::direct(&d);
    if preset.is_none() {
        // The job is on its way: what couldn't be kept is said beside it.
        notes.extend(settings::keep(app, &d).err());
    }
    let printer = r["printer"].as_str().unwrap_or_else(|| crate::i18n::tr(&app.ui.language, "the default printer"));
    let said = if preset.is_some() { "Submitted {count} page(s) to {printer} with preset {name}" } else { "Submitted {count} page(s) to {printer}" };
    let said = crate::i18n::tr(&app.ui.language, said).replace("{count}", &r["pages"].to_string()).replace("{printer}", printer);
    let said = said.replace("{name}", preset.unwrap_or_default());
    if !notes.is_empty() {
        let title = scope::title(app, &d).unwrap_or_default();
        app.show_warnings("Print Warnings", &title, &json!({"warnings": notes}));
    }
    app.status(said.clone());
    notes.insert(0, said);
    app.ui.status_announce = Some(notes.join(". "));
    Ok(r)
}
