//! File › Print Booklet: how the pages pair up on printer spreads, the preview and the summary of that plan, and the two ways
//! out, a print job and a PDF file.
//!
//! The draft is the app's [`Dialog`] with the id [`ID`]: the control channel sets its fields and confirms it. Everything the
//! dialog says about the booklet comes from one `file.bookletPlan` ([`plan::State`]). The document keeps nothing of the
//! dialog; the user's choices come back in the next one ([`remembered`]).
//!
//! The fields: `type`, `pages`, `spaceBetween`, `bleedBetween`, `creep`, `signatureSize`, `autoMargins`, `marginTop` and so on
//! (kept while the margins are automatic, and not sent), `printBlankSpreads`, `scaleToFit`, `paper` (empty: the printer
//! spread's size; `custom` with `paperWidth` and `paperHeight`), `orientation` (empty: the printer spread's), `printer`,
//! `copies`, `duplex`, `pane` (`preview` or `summary`) and `spread`, the printer spread shown, from 1. `settingsFrom` says where
//! the print settings come from: `document`, `preset` (named by `preset`) or `custom` (the ones in `staged`).

use designcraft_engine::cmd::{booklet_settings, is_booklet_job_setting};
use designcraft_geom::units::parse_measure;
use serde_json::{Map, Value, json};

use super::print_dialog::{PRINTER_CHOSEN, booklet as print_settings, host::NOTICE, plain, queue_warnings};
use super::{Bound, Dialog, doc_unit, link_forms, page_numbering_param, with_path};
use crate::DesignApp;
use crate::i18n::tr;

mod names;
mod plan;
mod presets;
mod preview;
mod setup;
mod summary;
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod tests;
mod window;

pub(crate) use window::{Runtime, leave_settings, show};

/// The dialog's id.
pub(crate) const ID: &str = "printBooklet";
/// The id of its "Print Settings…" dialog, which holds it.
pub(super) use print_settings::ID as SETTINGS_ID;

/// The document the draft belongs to.
const DOCUMENT: &str = "doc";
/// What the confirm does: [`PRINT`] or [`EXPORT`]. Without it, what the default button does.
const ACTION: &str = "action";
const PRINT: &str = "print";
const EXPORT: &str = "export";
/// The way out used last, as [`ACTION`] has it.
const ROUTE: &str = "route";
const SPREAD: &str = "spread";

/// Whether this build prints: a browser has no printers.
const PRINTS: bool = cfg!(not(target_arch = "wasm32"));

/// The booklet types, by `file.printBooklet`'s `type`.
const KINDS: [(&str, &str); 5] = [
    ("saddleStitch", "2-up Saddle Stitch"),
    ("perfectBound", "2-up Perfect Bound"),
    ("twoUpConsecutive", "Consecutive 2-up"),
    ("threeUpConsecutive", "Consecutive 3-up"),
    ("fourUpConsecutive", "Consecutive 4-up"),
];

/// The paper sizes offered besides the printer spread's own size and Custom: page-size presets
/// (`designcraft_doc::build::PRESETS`) by name, which `file.printBooklet` takes as `paper`.
const PAPERS: [&str; 7] = ["Letter", "Legal", "Tabloid", "A5", "A4", "A3", "B5"];
const CUSTOM: &str = "custom";

const DUPLEX: [(&str, &str); 5] =
    [("auto", "Automatic"), ("default", "Printer default"), ("off", "One-sided"), ("longEdge", "Long edge"), ("shortEdge", "Short edge")];

/// The fields of the margins, in the order `margins` lists them.
const MARGINS: [&str; 4] = ["marginTop", "marginBottom", "marginLeft", "marginRight"];
/// Every field that holds a measure.
const MEASURES: [&str; 9] = ["spaceBetween", "bleedBetween", "creep", MARGINS[0], MARGINS[1], MARGINS[2], MARGINS[3], "paperWidth", "paperHeight"];

/// The longest gap or side of a sheet, the largest creep and the widest margin that `file.printBooklet` takes, in points.
const MAX_LENGTH: f64 = 14_400.0;
const MAX_CREEP: f64 = 1_440.0;
const MAX_MARGIN: f64 = 1_440.0;

/// What a booklet type offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Offers {
    space_between: bool,
    /// Bleed Between Pages and Signature Size.
    signatures: bool,
    /// Creep and Print Blank Printer Spreads.
    folds: bool,
}

fn offers(kind: &str) -> Offers {
    let folds = matches!(kind, "saddleStitch" | "perfectBound");
    Offers { space_between: kind != "saddleStitch", signatures: kind == "perfectBound", folds }
}

/// Whether the booklet type `kind` has a use for the field `key`.
fn offered(kind: &str, key: &str) -> bool {
    let offers = offers(kind);
    match key {
        "spaceBetween" => offers.space_between,
        "bleedBetween" | "signatureSize" => offers.signatures,
        "creep" | "printBlankSpreads" => offers.folds,
        _ => true,
    }
}

/// The fields a new draft starts with.
pub(super) fn defaults() -> Value {
    json!({
        "type": "saddleStitch",
        "pages": "",
        "spaceBetween": "0 pt",
        "bleedBetween": "0 pt",
        "creep": "0 pt",
        "signatureSize": "16",
        "autoMargins": true,
        "printBlankSpreads": true,
        "scaleToFit": true,
        "paper": "",
        "paperWidth": "",
        "paperHeight": "",
        "orientation": "",
        "copies": 1,
        "duplex": "auto",
        "pane": "preview",
        "settingsFrom": "document",
        "preset": "",
        "staged": {},
        (ROUTE): PRINT,
        (SPREAD): 1,
    })
}

/// The draft for the active document, with the fields `given` over what was chosen last. A bare number given for a measure is
/// in the document's ruler unit.
pub(crate) fn draft(app: &DesignApp, given: Value) -> Dialog {
    let mut d = Dialog::new(ID, json!({}));
    d.unit = doc_unit(app);
    d.fields.insert(DOCUMENT.into(), crate::object_style_dialog::document_key(app));
    d.fields.insert("printer".into(), json!(app.ui.print_printer));
    for key in ["spaceBetween", "bleedBetween", "creep"] {
        d.set_measure(key, 0.0);
    }
    recall(&mut d, &app.ui.print_booklet);
    if let Value::Object(given) = given {
        if given.contains_key("printer") {
            d.fields.insert(PRINTER_CHOSEN.into(), json!(true));
        }
        d.fields.extend(given.into_iter().filter(|(key, _)| key != DOCUMENT));
    }
    settle(&mut d);
    d
}

/// Makes the fields consistent, whoever set them: a number in a measure is its text.
fn settle(d: &mut Dialog) {
    for key in MEASURES.iter().chain(&["signatureSize"]) {
        if let Some(Value::Number(n)) = d.fields.get(*key) {
            let text = n.to_string();
            d.fields.insert((*key).into(), json!(text));
        }
    }
    // The dialog's earlier name of this type.
    if d.s("type") == "twoUp" {
        d.fields.insert("type".into(), json!("twoUpConsecutive"));
    }
    let paper = d.s("paper");
    if let Some(offered) = PAPERS.iter().find(|name| **name != paper && name.eq_ignore_ascii_case(paper.trim())) {
        d.fields.insert("paper".into(), json!(offered));
    }
}

/// The measure in the field `key`, in points: 0 for an empty one, `None` for text that is no measure.
fn length(d: &Dialog, key: &str) -> Option<f64> {
    if d.s(key).trim().is_empty() || d.fields.get(key).is_none_or(Value::is_null) {
        return Some(0.0);
    }
    let points = match d.fields.get(key) {
        Some(Value::Number(n)) => parse_measure(&n.to_string(), d.unit).ok(),
        _ => d.m(key),
    };
    points.filter(|points| points.is_finite())
}

/// Signature Size, when it is a whole number.
fn signature_size(d: &Dialog) -> Option<u64> {
    d.s("signatureSize").trim().parse().ok()
}

/// File › Print Booklet…, with the `file.printBooklet` options in `p` filled in. An option the dialog has no field for is
/// refused, so it isn't dropped.
pub(crate) fn open(app: &mut DesignApp, p: &Value) -> Result<(), String> {
    if app.session.active().is_none() {
        return Err("no document".into());
    }
    let mut given = Map::new();
    let mut staged = Map::new();
    for (key, value) in p.as_object().into_iter().flatten().filter(|(key, value)| !value.is_null() && !matches!(key.as_str(), "path" | "print")) {
        read_option(app, &mut given, key, value)?;
        if booklet_settings(&Map::from_iter([(key.clone(), value.clone())])).contains_key(key) {
            staged.insert(key.clone(), value.clone());
        }
    }
    if !staged.is_empty() {
        given.insert("settingsFrom".into(), json!("custom"));
        given.insert("staged".into(), Value::Object(staged));
    }
    // Replacing a dialog ends its transaction, as its Cancel does: an open style preview must not stay applied.
    super::cancel(app);
    app.ui.dialog = Some(draft(app, Value::Object(given)));
    Ok(())
}

/// Puts the option `key: value` of `file.printBooklet` into the dialog's fields.
fn read_option(app: &DesignApp, given: &mut Map<String, Value>, key: &str, value: &Value) -> Result<(), String> {
    let points = |v: f64| json!(format!("{} pt", (v * 1000.0).round() / 1000.0));
    // A number is in points; a text is the dialog's field as typed.
    let measure = |v: &Value| match v {
        Value::Number(n) => n.as_f64().map(points),
        Value::String(text) if text.trim().is_empty() || parse_measure(text, doc_unit(app)).is_ok() => Some(v.clone()),
        _ => None,
    };
    let one_of = |ids: &[&str]| match value.as_str() {
        Some(id) if ids.contains(&id) => Ok(json!(id)),
        _ => Err(format!("`{key}`: one of {}, not {value}", ids.join(", "))),
    };
    let field = match key {
        "type" if value == "twoUp" => json!("twoUpConsecutive"),
        "type" => one_of(&KINDS.map(|(id, _)| id))?,
        "orientation" => one_of(&["portrait", "landscape"])?,
        "spaceBetween" | "bleedBetween" | "creep" => measure(value).ok_or_else(|| format!("`{key}`: a measure, not {value}"))?,
        "signatureSize" => value.as_u64().map(|n| json!(n.to_string())).ok_or_else(|| format!("`signatureSize`: a whole number, not {value}"))?,
        "autoMargins" | "printBlankSpreads" | "scaleToFit" => {
            value.as_bool().map(Value::Bool).ok_or_else(|| format!("`{key}`: true or false, not {value}"))?
        }
        "pages" => value.as_str().map(|text| json!(text)).ok_or("`pages`: a range such as \"1-4\" for the dialog")?,
        "margins" => {
            let sides = ["top", "bottom", "left", "right"].iter().enumerate();
            for (at, side) in sides {
                let given_side = value.get(*side).or_else(|| value.get(at)).filter(|v| !v.is_null());
                let text =
                    given_side.map_or(Some(points(0.0)), measure).ok_or("`margins`: {top, bottom, left, right} or [top, bottom, left, right]")?;
                given.insert(MARGINS[at].into(), text);
            }
            return Ok(());
        }
        "paper" => return read_paper(given, value, points),
        _ if booklet_settings(&Map::from_iter([(key.to_owned(), value.clone())])).contains_key(key) => return Ok(()),
        _ => return Err(format!("app.printBooklet: the dialog has no field for `{key}`: give a `path`, or `print: true`")),
    };
    given.insert(key.into(), field);
    Ok(())
}

/// A page-size preset the dialog lists by name, spelled in any case; another preset or `[width, height]` as a Custom size.
fn read_paper(given: &mut Map<String, Value>, value: &Value, points: impl Fn(f64) -> Value) -> Result<(), String> {
    let mut custom = |width: f64, height: f64| {
        given.insert("paper".into(), json!(CUSTOM));
        given.insert("paperWidth".into(), points(width));
        given.insert("paperHeight".into(), points(height));
    };
    match value {
        Value::String(name) => {
            if let Some(offered) = PAPERS.iter().find(|paper| paper.eq_ignore_ascii_case(name.trim())) {
                given.insert("paper".into(), json!(offered));
                return Ok(());
            }
            let preset = designcraft_doc::build::PRESETS.iter().find(|preset| preset.name.eq_ignore_ascii_case(name.trim()));
            let preset = preset.ok_or_else(|| format!("`paper`: no paper size `{name}`"))?;
            custom(preset.width, preset.height);
        }
        Value::Array(size) => match size.iter().map(Value::as_f64).collect::<Option<Vec<_>>>().as_deref() {
            Some([width, height]) => custom(*width, *height),
            _ => return Err("`paper`: a page-size preset name or [width, height] in points".into()),
        },
        _ => return Err("`paper`: a page-size preset name or [width, height] in points".into()),
    }
    Ok(())
}

/// Fills the draft from what `kept` remembers. A value that can't be read leaves its field at the default.
fn recall(d: &mut Dialog, kept: &Value) {
    let mut take = |key: &str, usable: &dyn Fn(&Value) -> bool| {
        if let Some(value) = kept.get(key).filter(|value| usable(value)) {
            d.fields.insert(key.into(), value.clone());
        }
    };
    let listed = |ids: &[(&str, &str)], value: &Value| ids.iter().any(|(id, _)| value == id);
    take("type", &|v| listed(&KINDS, v));
    take("duplex", &|v| listed(&DUPLEX, v));
    take("paper", &|v| v.as_str().is_some_and(|v| v.is_empty() || v == CUSTOM || PAPERS.contains(&v)));
    take("orientation", &|v| v == "portrait" || v == "landscape");
    take("signatureSize", &|v| v.as_str().is_some_and(|v| v.parse::<u64>().is_ok()));
    take("copies", &|v| v.as_u64().is_some_and(|v| (1..=999).contains(&v)));
    take("pane", &|v| v == "preview" || v == "summary");
    take("settingsFrom", &|v| v == "document" || v == "preset" || v == CUSTOM);
    take("preset", &Value::is_string);
    take(ROUTE, &|v| v == PRINT || v == EXPORT);
    for key in ["autoMargins", "printBlankSpreads", "scaleToFit"] {
        take(key, &Value::is_boolean);
    }
    if let Some(staged) = kept.get("staged").and_then(Value::as_object) {
        d.fields.insert("staged".into(), Value::Object(booklet_settings(staged)));
    }
    for key in MEASURES {
        if let Some(points) = kept.get(key).and_then(Value::as_f64) {
            d.set_measure(key, points);
        }
    }
}

/// What the next Print Booklet starts from: the choices that aren't about this document or this printer, measures in points. Text
/// that is no value of its field is left out.
fn remembered(d: &Dialog) -> Value {
    let mut kept = Map::new();
    for key in [
        "type",
        "duplex",
        "paper",
        "orientation",
        "copies",
        "pane",
        "settingsFrom",
        "preset",
        ROUTE,
        "autoMargins",
        "printBlankSpreads",
        "scaleToFit",
    ] {
        kept.extend(d.fields.get(key).map(|value| (key.to_owned(), value.clone())));
    }
    if signature_size(d).is_some() {
        kept.insert("signatureSize".into(), json!(d.s("signatureSize").trim()));
    }
    let mut staged = d.fields.get("staged").and_then(Value::as_object).cloned().unwrap_or_default();
    staged.remove(print_settings::DRIVER_OPTIONS);
    kept.insert("staged".into(), Value::Object(staged));
    for key in MEASURES.iter().filter(|key| !MARGINS.contains(key) || !d.b("autoMargins")) {
        let empty = d.s(key).trim().is_empty();
        kept.extend(length(d, key).filter(|_| d.fields.contains_key(*key) && !empty).map(|points| ((*key).to_owned(), json!(points))));
    }
    Value::Object(kept)
}

/// The document the draft was opened for, while it is the active one and was not reverted since.
fn document<'a>(app: &'a DesignApp, d: &Dialog) -> Option<&'a designcraft_engine::DocState> {
    let key = crate::object_style_dialog::document_key(app);
    app.session.active().filter(|_| d.fields.get(DOCUMENT) == Some(&key))
}

const DOCUMENT_CHANGED: &str = "The active document changed after Print Booklet opened. Go back to it, or open Print Booklet again.";

/// Whether the booklet can go to a printer: one is chosen, or the system's default will be.
fn has_printer(d: &Dialog) -> bool {
    PRINTS && !d.s("printer").is_empty()
}

/// Whether the plan, the summary and the preview are those of a print job: Print was used last, or nothing yet, and there is a
/// printer.
fn prints(d: &Dialog) -> bool {
    has_printer(d) && d.s(ROUTE) != EXPORT
}

/// Where the print settings come from, as [`params`] sends them.
#[derive(Clone, Debug, Default, PartialEq)]
struct PrintSettings {
    /// The parameters that ask for them.
    params: Map<String, Value>,
    /// The settings themselves.
    settings: Map<String, Value>,
    /// What the engine isn't told and so can't say: a level, and a text in the interface language.
    notes: Vec<(plan::Level, String)>,
}

/// What the print settings can be taken from.
#[derive(Clone, Debug, Default)]
struct Sources {
    document: print_settings::Stored,
    /// The preset the draft names; `None` without it.
    preset: Option<print_settings::Stored>,
}

/// The settings of the preset the draft names, when it asks for one.
fn named_preset(app: &DesignApp, d: &Dialog) -> Option<Map<String, Value>> {
    if d.s("settingsFrom") == "preset" { presets::settings(app, &d.s("preset")) } else { None }
}

fn sources(app: &mut DesignApp, d: &Dialog) -> Sources {
    let preset = named_preset(app, d).map(|preset| print_settings::of_preset(app, &preset));
    Sources { document: print_settings::stored(app), preset }
}

/// The print settings the draft asks for.
fn settings_of(app: &DesignApp, d: &Dialog, sources: &Sources) -> PrintSettings {
    let lang = app.ui.language.as_str();
    match d.s("settingsFrom").as_str() {
        CUSTOM => {
            let staged = d.fields.get("staged").and_then(Value::as_object).cloned().unwrap_or_default();
            PrintSettings { params: staged.clone(), settings: staged, notes: Vec::new() }
        }
        "preset" => {
            let name = d.s("preset");
            let Some(preset) = &sources.preset else {
                let why = tr(lang, "There is no print preset named {name}. Choose another one.").replace("{name}", &name);
                return PrintSettings { notes: vec![(plan::Level::Error, why)], ..PrintSettings::default() };
            };
            let said = ["Some settings of the preset could not be used here: {message}", "Settings of the preset a booklet has no use for: {names}"];
            taken(lang, ("preset", json!(name)), preset, said, plan::Level::Warning)
        }
        _ => {
            let said = [
                "Some saved print settings could not be used here. They stay saved with the document: {message}",
                "Saved print settings a booklet has no use for: {names}",
            ];
            taken(lang, ("useDocumentSettings", json!(true)), &sources.document, said, plan::Level::Info)
        }
    }
}

/// The settings `stored`, asked for with the parameter `ask`, whose answer names those a booklet has no use for. With one that
/// this build can't use, that would refuse them all: then each usable one is a parameter, and `said` names the refused and the
/// unused ones, these at the level `unused` as the engine does.
fn taken(lang: &str, (key, ask): (&str, Value), stored: &print_settings::Stored, said: [&str; 2], unused: plan::Level) -> PrintSettings {
    let settings = stored.settings.clone();
    if stored.refused.is_empty() {
        return PrintSettings { params: Map::from_iter([(key.to_owned(), ask)]), settings, notes: Vec::new() };
    }
    let mut notes = vec![(plan::Level::Warning, tr(lang, said[0]).replace("{message}", &stored.refused.join("; ")))];
    if !stored.unused.is_empty() {
        let names: Vec<String> = stored.unused.iter().map(|name| format!("`{name}`")).collect();
        notes.push((unused, tr(lang, said[1]).replace("{names}", &names.join(", "))));
    }
    PrintSettings { params: settings.clone(), settings, notes }
}

/// The `file.printBooklet` parameters of the draft, for a print job with `print`. What the booklet type doesn't offer is left
/// out. The fields have been checked ([`setup::errors`]).
fn params(app: &DesignApp, d: &Dialog, settings: &PrintSettings, print: bool) -> Value {
    let mut params = settings.params.clone();
    params.retain(|key, _| print || !is_booklet_job_setting(key));
    let kind = d.s("type");
    let mut set = |key: &str, value: Value| {
        params.insert(key.to_owned(), value);
    };
    set("type", json!(kind));
    if let Some(guides) = print_settings::guides(app, &settings.settings) {
        set("guides", guides);
    }
    let pages = d.s("pages");
    if !pages.trim().is_empty() {
        set("pages", json!(pages.trim()));
        set("pageNumbering", page_numbering_param(app));
    }
    for key in ["spaceBetween", "bleedBetween", "creep"].into_iter().filter(|key| offered(&kind, key)) {
        set(key, json!(length(d, key).unwrap_or(0.0)));
    }
    if offered(&kind, "signatureSize") {
        set("signatureSize", signature_size(d).map_or_else(|| json!(d.s("signatureSize")), |size| json!(size)));
    }
    if offered(&kind, "printBlankSpreads") {
        set("printBlankSpreads", json!(d.b("printBlankSpreads")));
    }
    let auto = d.b("autoMargins");
    set("autoMargins", json!(auto));
    if !auto {
        set("margins", json!(MARGINS.map(|side| length(d, side).unwrap_or(0.0))));
    }
    set("scaleToFit", json!(d.b("scaleToFit")));
    let paper = d.s("paper");
    if !paper.is_empty() {
        let size = || json!([length(d, "paperWidth").unwrap_or(0.0), length(d, "paperHeight").unwrap_or(0.0)]);
        set("paper", if paper == CUSTOM { size() } else { json!(paper) });
        // Left out, the sheet lies as the printer spread does.
        if !d.s("orientation").is_empty() {
            set("orientation", json!(d.s("orientation")));
        }
    }
    if print {
        set("print", json!(true));
        set("printer", json!(d.s("printer")));
        set("copies", json!(d.n("copies").unwrap_or(1.0)));
        set("duplex", json!(d.s("duplex")));
    }
    Value::Object(params)
}

/// Another printer is chosen: the options of the one before are not for it.
fn leave_printer(d: &mut Dialog) {
    if let Some(staged) = d.fields.get_mut("staged").and_then(Value::as_object_mut) {
        staged.remove(print_settings::DRIVER_OPTIONS);
    }
}

/// What follows an edit of the draft: a refusal was about the settings as they were.
fn edited(d: &mut Dialog) {
    d.fields.remove("status");
    d.fields.remove(NOTICE);
    d.announce_status = false;
}

/// Sets the field `key` through the control channel, as an edit in the dialog does.
pub(super) fn field_set(d: &mut Dialog, key: &str) {
    if key == "printer" {
        d.fields.insert(PRINTER_CHOSEN.into(), json!(true));
        leave_printer(d);
    }
    if key != "status" {
        edited(d);
    }
}

/// Keeps the dialog open, saying `why`.
fn refuse(app: &mut DesignApp, mut d: Dialog, why: String) -> Result<Value, String> {
    let why = plain(&why).to_owned();
    d.fields.remove(ACTION);
    d.fields.insert("status".into(), json!(why));
    d.announce_status = true;
    app.ui.dialog = Some(d);
    Err(why)
}

/// Why the draft can't be printed or exported now, with a plan of the draft as it is.
fn objection(app: &mut DesignApp, d: &mut Dialog, print: bool) -> Option<String> {
    let mut runtime = std::mem::take(&mut app.print_booklet);
    settle(d);
    runtime.state.bring_up_to_date(app, d);
    let why = runtime.state.objection(app, d, print);
    app.print_booklet = runtime;
    why
}

/// Print, or Export… when the draft's [`ACTION`] says so. A refusal keeps the dialog open, saying why.
pub(super) fn confirm(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    let print = match d.s(ACTION).as_str() {
        PRINT => true,
        EXPORT => false,
        _ => has_printer(&d),
    };
    if let Some(why) = objection(app, &mut d, print) {
        return refuse(app, d, why);
    }
    // Missing or modified links are said before the booklet is printed or saved.
    let mut d = match link_forms::hold_output(app, d) {
        Ok(d) => d,
        Err(held) => return held,
    };
    d.fields.remove(ACTION);
    d.fields.insert(ROUTE.into(), json!(if print { PRINT } else { EXPORT }));
    app.ui.print_booklet = remembered(&d);
    let sources = sources(app, &d);
    let settings = settings_of(app, &d, &sources);
    let params = params(app, &d, &settings, print);
    if print { send(app, d, params) } else { ask(app, d, params) }
}

/// The result's `warnings` as they are said.
fn warnings(result: &Value) -> Vec<&str> {
    result["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}

/// Sends the print job `params`.
fn send(app: &mut DesignApp, d: Dialog, params: Value) -> Result<Value, String> {
    let result = app.run("file.printBooklet", params);
    finish(app, d, result)
}

/// What follows a job, by its `result`: a refusal keeps the dialog open; a job that went out is said, with its warnings.
fn finish(app: &mut DesignApp, d: Dialog, result: Result<Value, String>) -> Result<Value, String> {
    let title = document(app, &d).map(|st| st.doc.title.clone()).unwrap_or_default();
    let result = match result {
        Ok(result) => result,
        Err(why) => {
            let why = names::in_words(app, &d, &why);
            return refuse(app, d, why);
        }
    };
    app.ui.print_printer = d.s("printer");
    let printer =
        result["printer"].as_str().filter(|name| !name.is_empty()).unwrap_or_else(|| tr(&app.ui.language, "the default printer")).to_owned();
    let said = tr(&app.ui.language, "Sent to {printer}: {count} printer spreads");
    let said = said.replace("{count}", &result["sheets"].to_string()).replace("{printer}", &printer);
    let mut warned: Vec<String> = warnings(&result).into_iter().map(|warning| names::in_words(app, &d, warning)).collect();
    warned.extend(queue_warnings(&d));
    let whole = std::iter::once(said.as_str()).chain(warned.iter().map(String::as_str)).collect::<Vec<_>>().join(". ");
    if !warned.is_empty() {
        app.show_warnings("Print Warnings", &title, &json!({"warnings": warned}));
    }
    app.status(whole.clone());
    app.ui.status_announce = Some(whole);
    Ok(result)
}

/// Asks where to save the booklet `params`; the dialog stays open behind the save dialog, and Cancel returns to it.
fn ask(app: &mut DesignApp, d: Dialog, params: Value) -> Result<Value, String> {
    let Some(st) = document(app, &d) else { return refuse(app, d, DOCUMENT_CHANGED.to_owned()) };
    let name = format!("{} booklet.pdf", st.doc.title);
    app.ui.dialog = Some(d);
    app.ask_save(&name, Bound::Document, move |app, path| save(app, path, params))
}

/// Writes the booklet to `path` and closes the dialog. The booklet is the open draft's, which may have changed behind the save
/// dialog, or `asked`, the one the save dialog opened for, when the dialog has closed. A refusal keeps the dialog open.
fn save(app: &mut DesignApp, path: String, asked: Value) -> Result<Value, String> {
    let mut draft = app.ui.dialog.take_if(|d| d.id == ID);
    let params = match &mut draft {
        Some(d) => {
            if let Some(why) = objection(app, d, false) {
                return refuse(app, d.clone(), why);
            }
            let sources = sources(app, d);
            let settings = settings_of(app, d, &sources);
            params(app, d, &settings, false)
        }
        None => asked,
    };
    let result = match (crate::menus::export_booklet(app, &with_path(&params, "path", path)), draft) {
        (Ok(result), _) => result,
        (Err(why), Some(d)) => {
            let why = names::in_words(app, &d, &why);
            return refuse(app, d, why);
        }
        (Err(why), None) => return Err(why),
    };
    // The list of warnings stands in the status line already.
    if warnings(&result).is_empty() {
        let said = tr(&app.ui.language, "Exported {count} printer spreads").replace("{count}", &result["sheets"].to_string());
        app.status(said.clone());
        app.ui.status_announce = Some(said);
    }
    Ok(result)
}

/// "Print Settings…": opens the child dialog on the draft's print settings.
fn open_settings(app: &mut DesignApp, d: Dialog) {
    let sources = sources(app, &d);
    let settings = settings_of(app, &d, &sources).settings;
    let printer = if PRINTS { d.s("printer") } else { String::new() };
    let mut child = print_settings::open(app, &settings, &printer);
    // What the rows stand for before an edit, to tell an OK without one.
    let opened = print_settings::settings(&child);
    child.fields.insert(OPENED.into(), Value::Object(opened));
    child.held = Some(Box::new(d));
    app.ui.dialog = Some(child);
}

/// The child dialog's settings as it opened.
const OPENED: &str = "_opened";

/// OK of "Print Settings…": the booklet dialog comes back with the settings, as its own ones when they were changed.
pub(super) fn confirm_settings(app: &mut DesignApp, mut child: Dialog) -> Result<Value, String> {
    if let Some(why) = print_settings::check(&mut child) {
        return refuse(app, child, why);
    }
    let settings = Value::Object(print_settings::settings(&child));
    let Some(mut d) = child.held.take().map(|held| *held) else { return Ok(settings) };
    if child.fields.get(OPENED) != Some(&settings) {
        d.fields.insert("settingsFrom".into(), json!(CUSTOM));
        d.fields.insert("staged".into(), settings.clone());
        edited(&mut d);
    }
    app.ui.dialog = Some(d);
    Ok(settings)
}
