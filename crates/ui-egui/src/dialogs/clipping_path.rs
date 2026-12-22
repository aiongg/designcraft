//! Object › Clipping Path › Clipping Path…: what cuts out the selected graphics, and how closely, shown on the page while
//! the dialog is open. OK makes `object.clippingPath` of what was changed, on the graphics the dialog was opened for.

use super::frame_forms::unless;
use super::frame_forms::{field, message, resolved};
use super::framework::Form;
use super::graphic_import::keep;
use super::{
    Dialog, PREVIEW_DOC, PREVIEWED, clear_preview_replaced, end_dialog_preview, placements, preview_in_other_document, record_preview_owner,
    take_off_dialog_preview,
};
use crate::DesignApp;
use crate::i18n::tr;
use craft_behavior::Mixed;
use craft_ui_panels::sections::GroupBox;
use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::choice::Checkbox;
use craft_ui_widgets::contract::{Bind, Entry, Politeness, Props as _, Show as _, ShowContainer as _, announce};
use craft_ui_widgets::layout_components::Stack;
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::runtime::focus::Initial;
use craft_ui_widgets::text::{NumberField, StepArrows};
use designcraft_doc::ItemId;
use egui::Ui;
use serde_json::{Map, Value, json};

pub(crate) const ID: &str = "clippingPath";
/// Type, the first control, takes the focus.
pub(crate) const FORM: Form = Form::new(show).width(440.0).initial_focus(Initial::First);

/// The Type of a path edited by hand, which can't be chosen.
const EDITED: &str = "edited";
/// The options of the command, which the draft fields are named after.
const OPTIONS: [&str; 7] = ["threshold", "tolerance", "inset", "invert", "includeInsideEdges", "restrictToFrame", "useHighResolution"];
/// The fields OK compares with what the dialog opened with, which `SHOWN` holds.
const SHOWN: &str = "_shown";
/// Whether one of the graphics has a path edited by hand.
const HAS_EDITS: &str = "_edited";
/// The type such a path was made from; `null` when it can't be made again.
const MADE_FROM: &str = "_madeFrom";
/// The graphics that have a clipping path.
const CLIPPED: &str = "_clipped";
/// The parameters OK asked about before replacing a path edited by hand.
const ASKED: &str = "_asked";
/// The parameters waiting to be previewed, and since when.
const WAITING: &str = "_waiting";
/// How long the fields must rest before the page follows them.
const REST: f64 = 0.15;

const REPLACE_EDITS: &str = "Replace the edited clipping path?";
const NO_PATHS: &str = "The picture has no saved paths.";
const NO_CHANNELS: &str = "The picture has no transparency and no alpha channels.";
const NOT_ALPHA: &str = "Applies to Alpha Channel";
const NOT_PATH: &str = "Applies to Saved Path";
const NOT_EDGES: &str = "Applies to Detect Edges";
const NOT_TRACED: &str = "Applies to Alpha Channel and Detect Edges";
const NO_TYPE: &str = "Choose a type first";
const BY_HAND: &str = "The path was edited by hand";
const NOT_AGAIN: &str = "The path can't be made again from the file";
const NOT_A_MEASURE: &str = "Inset Frame must be a length, e.g. 6 or 2 mm.";

/// The dialog over the selected graphics.
pub(crate) fn dialog(app: &mut DesignApp) -> Result<Dialog, String> {
    if !designcraft_engine::cmd::selection_has_picture(&app.session) {
        return Err("Select a frame with a placed graphic".into());
    }
    let listed = app.session.execute("object.clippingPathOptions", &json!({})).map_err(|e| e.to_string())?;
    let items = listed["items"].as_array().cloned().unwrap_or_default();
    let mut d = Dialog::new(ID, Value::Object(placements::fields(app)));
    d.unit = app.session.active().map(|st| st.doc.settings.horizontal_units).unwrap_or_default();
    seed(&mut d, &items);
    Ok(d)
}

/// Fills the draft in for the graphics `items`, as `object.clippingPathOptions` reports them.
fn seed(d: &mut Dialog, items: &[Value]) {
    let clipped: Vec<&Value> = items.iter().filter(|item| item["type"] != "none").collect();
    let kinds: Vec<&str> = items.iter().map(|item| type_of(&item["type"])).collect();
    let kind = agreed(kinds.iter().copied()).unwrap_or_default();
    let paths = offered(items, "paths");
    let alphas = offered(items, "alphas");
    // What a path is made from is chosen beside its type; a type that isn't the graphic's opens on its first choice.
    let made_from = agreed(clipped.iter().map(|item| item["madeFrom"].as_str().unwrap_or_default())).unwrap_or_default().to_string();
    let choice = |of: &str, list: &[(String, String)]| {
        let own = (made_from == of).then(|| agreed(clipped.iter().map(|item| own_choice(item, list)))).flatten().flatten();
        let first = || list.first().filter(|_| items.len() == 1).map(|(key, _)| key.clone());
        own.or_else(first).unwrap_or_default()
    };
    let mut fields = Map::new();
    fields.insert("type".into(), json!(kind));
    fields.insert("path".into(), json!(choice("savedPath", &paths)));
    fields.insert("alpha".into(), json!(choice("alpha", &alphas)));
    for (key, default) in OPTIONS.into_iter().zip([json!(25.0), json!(2.0), json!(0.0), json!(false), json!(false), json!(false), json!(true)]) {
        let value = if clipped.is_empty() { default } else { agreed(clipped.iter().map(|item| item[key].clone())).unwrap_or_default() };
        fields.insert(key.into(), value);
    }
    fields.insert("_paths".into(), json!(paths));
    fields.insert("_alphas".into(), json!(alphas));
    fields.insert(HAS_EDITS.into(), json!(kinds.contains(&EDITED)));
    fields.insert(MADE_FROM.into(), if made_from.is_empty() { Value::Null } else { json!(made_from) });
    fields.insert(CLIPPED.into(), clipped.iter().map(|item| item["id"].clone()).collect());
    fields.insert("preview".into(), json!(true));
    d.fields.extend(fields);
    if let Some(inset) = d.fields.get("inset").and_then(Value::as_f64) {
        d.set_measure("inset", inset);
    } else {
        d.fields.insert("inset".into(), json!(""));
    }
    let shown: Map<String, Value> = ["type", "path", "alpha"].into_iter().chain(OPTIONS).map(|key| (key.to_string(), value(d, key))).collect();
    d.fields.insert(SHOWN.into(), Value::Object(shown));
}

/// The Type of a path the report calls `reported`.
fn type_of(reported: &Value) -> &'static str {
    match reported.as_str() {
        Some("photoshopPath") => "savedPath",
        Some("alphaChannel") => "alpha",
        Some("detectEdges") => "edges",
        Some("userModifiedPath") => EDITED,
        _ => "none",
    }
}

/// The value all of `values` are; `None` when they differ, or there are none.
fn agreed<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.all(|value| value == first).then_some(first)
}

/// The paths or channels to choose from, each as the parameter that names it (written as JSON) and its caption: of one
/// graphic by index, the path its file marks first; of several by name.
fn offered(items: &[Value], which: &str) -> Vec<(String, String)> {
    let of = |item: &Value| -> Vec<(i64, String)> {
        let entries = item["sources"][which].as_array().into_iter().flatten().enumerate();
        entries
            .filter_map(|(at, entry)| match entry {
                Value::String(name) => Some((i64::try_from(at).ok()?, name.clone())),
                entry => Some((entry["index"].as_i64()?, entry["name"].as_str()?.to_string())),
            })
            .collect()
    };
    if let [item] = items {
        let mut entries = of(item);
        let marked = item["sources"]["markedPath"].as_i64().filter(|_| which == "paths");
        entries.sort_by_key(|(index, _)| Some(*index) != marked);
        return entries.into_iter().map(|(index, name)| (json!(index).to_string(), name)).collect();
    }
    let mut names: Vec<String> = Vec::new();
    for (_, name) in items.iter().flat_map(of) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names.into_iter().map(|name| (json!(name).to_string(), name)).collect()
}

/// Which of `list` the path of `item` was made from.
fn own_choice(item: &Value, list: &[(String, String)]) -> Option<String> {
    let (index, name) = (item["sourceIndex"].to_string(), item["sourceName"].as_str().unwrap_or_default());
    let exact = list.iter().find(|(key, caption)| *key == index && caption == name);
    exact.or_else(|| list.iter().find(|(_, caption)| caption == name)).map(|(key, _)| key.clone())
}

/// The field `key` of the draft as the command takes it; `null` while it is unset.
fn value(d: &Dialog, key: &str) -> Value {
    match key {
        "inset" => d.m(key).filter(|v| v.is_finite()).map_or(Value::Null, |v| json!(v)),
        "threshold" | "tolerance" => d.n(key).filter(|v| v.is_finite()).map_or(Value::Null, |v| json!(v)),
        "type" | "path" | "alpha" => match d.s(key) {
            unset if unset.is_empty() => Value::Null,
            chosen => json!(chosen),
        },
        key => d.fields.get(key).filter(|v| v.is_boolean()).cloned().unwrap_or_default(),
    }
}

fn changed(d: &Dialog, key: &str) -> bool {
    d.fields.get(SHOWN).is_some_and(|shown| shown[key] != value(d, key))
}

/// The options a path of `kind` has; `kind` is empty while the graphics differ.
fn options_of(kind: &str) -> &'static [&'static str] {
    match kind {
        "savedPath" => &["inset", "invert"],
        "alpha" => &["threshold", "tolerance", "inset", "invert", "includeInsideEdges"],
        "edges" => &OPTIONS,
        "" => &["threshold", "tolerance", "inset", "invert"],
        EDITED => &["invert"],
        _ => &[],
    }
}

/// The field that says which path or channel a path of `kind` is made from.
fn source_key(kind: &str) -> Option<&'static str> {
    match kind {
        "savedPath" => Some("path"),
        "alpha" => Some("alpha"),
        _ => None,
    }
}

/// The type chosen, when it, or what it is made from, isn't what the graphics have.
fn new_source(d: &Dialog) -> Option<String> {
    let kind = d.s("type");
    let new = changed(d, "type") || source_key(&kind).is_some_and(|key| changed(d, key));
    (new && !kind.is_empty() && kind != EDITED).then_some(kind)
}

/// The parameters of `object.clippingPath` that make of the graphics what the draft says; `None` when it changes nothing.
/// A new source takes all options with it, else only the changed ones go. The error says which field can't be read.
fn params(d: &Dialog) -> Result<Option<Map<String, Value>>, String> {
    // An empty field is unset: the graphics keep their own.
    if !d.s("inset").trim().is_empty() && value(d, "inset").is_null() {
        return Err(NOT_A_MEASURE.into());
    }
    let mut p = Map::new();
    let source = new_source(d);
    if let Some(kind) = &source {
        p.insert("type".into(), json!(kind));
        if let Some(key) = source_key(kind)
            && let Ok(choice) = serde_json::from_str::<Value>(&d.s(key))
        {
            p.insert(key.into(), choice);
        }
    }
    for key in options_of(&d.s("type")) {
        let value = value(d, key);
        if !value.is_null() && (source.is_some() || changed(d, key)) {
            p.insert((*key).into(), value);
        }
    }
    if p.is_empty() {
        return Ok(None);
    }
    // Without a type the command gives a graphic without a clipping path one.
    let ids = if source.is_none() { CLIPPED } else { "ids" };
    if let Some(ids) = d.fields.get(ids).filter(|ids| ids.is_array()) {
        p.insert("ids".into(), ids.clone());
    }
    if d.b("replaceEdits") {
        p.insert("replaceEdits".into(), json!(true));
    }
    Ok(Some(p))
}

/// Whether `p` would replace a path edited by hand that nobody agreed to lose. Removing it is plain enough.
fn loses_edits(d: &Dialog, p: &Map<String, Value>) -> bool {
    d.b(HAS_EDITS) && !d.b("replaceEdits") && p.get("type").is_some_and(|kind| kind != "none")
}

/// The labels of OK and Cancel while the dialog asks about a path edited by hand.
pub(super) fn footer_labels(d: &Dialog) -> Option<(&'static str, &'static str)> {
    (d.id == ID && asking(d)).then_some(("Replace", "Cancel"))
}

/// Whether the question is about what the draft says now.
fn asking(d: &Dialog) -> bool {
    d.fields.get(ASKED).is_some_and(|asked| params(d).ok().flatten().is_some_and(|p| *asked == Value::Object(p)))
}

/// The dialog's OK.
pub(super) fn confirm(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    // The preview goes from its document; the change is made once, as one undo step.
    if d.fields.contains_key(PREVIEWED) {
        take_off_dialog_preview(app, &mut d);
    }
    let mut p = match params(&d) {
        Ok(Some(p)) => p,
        Ok(None) => return Ok(Value::Null),
        Err(e) => return keep(app, d, e),
    };
    if loses_edits(&d, &p) {
        if !asking(&d) {
            d.fields.insert(ASKED.into(), Value::Object(p));
            return keep(app, d, REPLACE_EDITS.into());
        }
        p.insert("replaceEdits".into(), json!(true));
    }
    match placements::activate(app, &d).and_then(|()| app.run("object.clippingPath", Value::Object(p))) {
        Ok(done) => {
            say(app, &done);
            Ok(done)
        }
        Err(e) => keep(app, d, e),
    }
}

/// Puts what `done`, the command's answer, couldn't do as asked on the status line.
fn say(app: &mut DesignApp, done: &Value) {
    let lang = app.ui.language.clone();
    let skipped: Vec<&str> = done["skipped"].as_array().into_iter().flatten().filter_map(|skip| skip["reason"].as_str()).collect();
    let mut said: Vec<String> = done["warning"].as_str().map(|warning| tr(&lang, warning).to_string()).into_iter().collect();
    if let Some(reason) = skipped.first() {
        let count = skipped.len().to_string();
        said.push(tr(&lang, "Objects without a new clipping path: {n} ({reason})").replace("{n}", &count).replace("{reason}", tr(&lang, reason)));
    }
    if !said.is_empty() {
        app.status_announced(said.join(" "));
    }
}

/// Preview on: the page shows the draft once it has rested; off, or with nothing changed, it shows the document.
fn preview(app: &mut DesignApp, ui: &Ui, d: &mut Dialog) {
    if !d.b("preview") {
        if d.fields.contains_key(PREVIEWED) || d.fields.contains_key(PREVIEW_DOC) {
            end_dialog_preview(app, d);
            d.fields.remove("status");
        }
        d.fields.remove("_anchors");
        clear_preview_replaced(d);
        return;
    }
    if preview_in_other_document(app, d) {
        return;
    }
    let mut p = match params(d) {
        Ok(Some(p)) => p,
        problem => {
            if d.fields.contains_key(PREVIEWED) {
                take_off_dialog_preview(app, d);
                d.fields.remove("_anchors");
                d.fields.remove("status");
            }
            match problem {
                Err(e) => drop(d.fields.insert("status".into(), json!(e))),
                Ok(_) if d.s("status") == NOT_A_MEASURE => drop(d.fields.remove("status")),
                Ok(_) => {}
            }
            return;
        }
    };
    // OK asks before an edited path is replaced; the preview shows what would come of it.
    if loses_edits(d, &p) {
        p.insert("replaceEdits".into(), json!(true));
    }
    // The coarse grid keeps up with the fields. A path only inverted isn't traced.
    let kind = d.s("type");
    if kind == "edges" && OPTIONS.iter().any(|key| *key != "invert" && p.contains_key(*key)) {
        p.insert("useHighResolution".into(), json!(false));
    }
    let p = Value::Object(p);
    if d.fields.get(PREVIEWED) == Some(&p) || !rested(ui, d, &p) {
        return;
    }
    if !d.fields.contains_key(PREVIEWED) {
        if let Err(e) = app.session.begin_interaction("Clipping Path") {
            d.fields.insert("status".into(), json!(e.to_string()));
            return;
        }
        record_preview_owner(app, d);
    }
    match app.session.preview("object.clippingPath", p.clone()) {
        Ok(()) => {
            d.fields.remove("status");
            let anchors = anchors(app, d);
            d.fields.insert("_anchors".into(), json!(anchors));
            announce(ui.ctx(), anchors_text(&app.ui.language, anchors), Politeness::Polite);
        }
        Err(e) => {
            d.fields.remove("_anchors");
            d.fields.insert("status".into(), json!(e.to_string()));
            d.announce_status = true;
        }
    }
    d.fields.insert(PREVIEWED.into(), p);
}

/// Whether `p` has been what the draft says for [`REST`] seconds; asks for a frame when it will have been.
fn rested(ui: &Ui, d: &mut Dialog, p: &Value) -> bool {
    let now = ui.input(|input| input.time);
    let since = d.fields.get(WAITING).filter(|waiting| waiting["for"] == *p).and_then(|waiting| waiting["since"].as_f64());
    let since = since.unwrap_or_else(|| {
        d.fields.insert(WAITING.into(), json!({"for": p, "since": now}));
        now
    });
    let left = REST - (now - since);
    if left > 0.0 {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left));
        return false;
    }
    d.fields.remove(WAITING);
    true
}

/// How many points the clipping paths of the dialog's graphics have on the page.
fn anchors(app: &DesignApp, d: &Dialog) -> usize {
    let Some(st) = app.session.active() else { return 0 };
    let ids = d.fields.get("ids").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64);
    let clips = ids.filter_map(|id| st.doc.item(ItemId(id))?.graphic()?.clip.as_deref().map(|clip| clip.path.anchor_count()));
    clips.sum()
}

fn anchors_text(lang: &str, anchors: usize) -> String {
    tr(lang, "Clipping path: {n} anchors").replace("{n}", &anchors.to_string())
}

// ---------------------------------------------------------------------------------------------------------------------
// The form

/// A picker over the draft string `key`, from `options` as (value, caption), off with a `reason`.
fn pick(ui: &mut Ui, d: &mut Dialog, key: &str, label: &str, options: &[(String, String)], reason: Option<&str>, lang: &str) {
    let current = d.s(key);
    let entries: Vec<Entry<String>> = options.iter().map(|(value, caption)| Entry::new(value.clone(), caption.clone())).collect();
    let caption = tr(lang, label).to_string();
    field(ui, &caption, key, |ui| {
        let picker = Select::new(caption.clone(), Bind::given(current.clone()), &entries).keeps_name(true).id_salt(("clipping_path_pick", key));
        let picker = if options.iter().any(|(value, _)| *value == current) { picker } else { picker.placeholder(String::new()) };
        if let Some(next) = unless(picker, reason, lang).show(ui).events.committed().filter(|next| **next != current).cloned() {
            d.fields.insert(key.into(), json!(next));
        }
    });
}

/// A number field over `key`, off with a `reason`.
fn number(ui: &mut Ui, d: &mut Dialog, key: &str, label: &str, most: f64, reason: Option<&str>, lang: &str) {
    let caption = tr(lang, label).to_string();
    field(ui, &caption, key, |ui| {
        let number = NumberField::new(caption.clone(), Bind::given(d.n(key).filter(|v| v.is_finite())))
            .id_salt(("clipping_path_number", key))
            .range(0.0..=most)
            .step(1.0)
            .step_arrows(StepArrows::Leading);
        let number = if key == "tolerance" { number.unit("px") } else { number.snap_typed(true).fixed_decimals(0).commit_decimals(0) };
        if let Some(typed) = unless(number, reason, lang).show(ui).edit.events.landed().copied() {
            d.fields.insert(key.into(), json!(typed));
        }
    });
}

/// A check box over `key`, neither on nor off while the graphics differ, off with a `reason`.
fn check(ui: &mut Ui, d: &mut Dialog, key: &str, label: &str, reason: Option<&str>, lang: &str) {
    let shown = d.fields.get(key).and_then(Value::as_bool).map_or(Mixed::Mixed, Mixed::Same);
    let check = Checkbox::new(Bind::given(shown)).label(tr(lang, label).to_string()).id_salt(("clipping_path_check", key.to_owned()));
    if let Some(on) = unless(check, reason, lang).show(ui).events.committed().copied() {
        d.fields.insert(key.into(), json!(on));
    }
}

/// Why the option `key` is off for a path of `kind`; `None` when it is on.
fn off(kind: &str, key: &str) -> Option<&'static str> {
    if options_of(kind).contains(&key) {
        return None;
    }
    Some(match (kind, key) {
        (EDITED, _) => BY_HAND,
        ("none", _) => NO_TYPE,
        (_, "restrictToFrame" | "useHighResolution") => NOT_EDGES,
        _ => NOT_TRACED,
    })
}

fn list(d: &Dialog, key: &str) -> Vec<(String, String)> {
    d.fields.get(key).and_then(|list| serde_json::from_value(list.clone()).ok()).unwrap_or_default()
}

fn show(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    let (paths, alphas) = (list(d, "_paths"), list(d, "_alphas"));
    Stack::new().id_salt("clipping_path").fill_width().show(ui, |ui, _| {
        let mut types = vec![("none", "None"), ("savedPath", "Saved Path"), ("alpha", "Alpha Channel"), ("edges", "Detect Edges")];
        if d.fields.get(SHOWN).is_some_and(|shown| shown["type"] == EDITED) {
            types.push((EDITED, "User-Modified Path"));
        }
        let types: Vec<(String, String)> = types.into_iter().map(|(value, caption)| (value.to_string(), tr(&lang, caption).to_string())).collect();
        let before = d.s("type");
        pick(ui, d, "type", "Type", &types, None, &lang);
        let kind = d.s("type");
        if kind != before {
            // Agreed for the type Reset chose, not for this one.
            d.fields.remove("replaceEdits");
        }
        let missing = match kind.as_str() {
            "savedPath" if paths.is_empty() => Some(NO_PATHS),
            "alpha" if alphas.is_empty() => Some(NO_CHANNELS),
            EDITED => Some(BY_HAND),
            _ => None,
        };
        if let Some(missing) = missing {
            message(ui, tr(&lang, missing));
        }
        let path_off = if kind == "savedPath" { paths.is_empty().then_some(NO_PATHS) } else { Some(NOT_PATH) };
        pick(ui, d, "path", "Path", &paths, path_off, &lang);
        let alpha_off = if kind == "alpha" { alphas.is_empty().then_some(NO_CHANNELS) } else { Some(NOT_ALPHA) };
        pick(ui, d, "alpha", "Alpha", &alphas, alpha_off, &lang);
        GroupBox::new(tr(&lang, "Options").to_string(), None).id_salt("clipping_path_options").show(ui, |ui, _| {
            Stack::new().id_salt("clipping_path_option_rows").show(ui, |ui, _| {
                number(ui, d, "threshold", "Threshold", 255.0, off(&kind, "threshold"), &lang);
                number(ui, d, "tolerance", "Tolerance", 10.0, off(&kind, "tolerance"), &lang);
                let caption = tr(&lang, "Inset Frame").to_string();
                field(ui, &caption, "inset", |ui| {
                    resolved(ui, d, "inset", &caption, off(&kind, "inset").is_none(), Some((-1000.0, 1000.0)));
                });
                for (key, label) in [
                    ("invert", "Invert"),
                    ("includeInsideEdges", "Include Inside Edges"),
                    ("restrictToFrame", "Restrict to Frame"),
                    ("useHighResolution", "Use High-Resolution Image"),
                ] {
                    check(ui, d, key, label, off(&kind, key), &lang);
                }
            });
        });
        if kind == EDITED {
            let made_from = d.fields.get(MADE_FROM).and_then(Value::as_str).map(str::to_string);
            let reset = Button::new(tr(&lang, "Reset to Generated Path").to_string()).id_salt("clipping_path_reset");
            let clicked = unless(reset, made_from.is_none().then_some(NOT_AGAIN), &lang).show(ui).clicked();
            if let Some(made_from) = made_from.filter(|_| clicked) {
                d.fields.insert("type".into(), json!(made_from));
                d.fields.insert("replaceEdits".into(), json!(true));
            }
        }
        check(ui, d, "preview", "Preview", None, &lang);
        if let Some(anchors) = d.fields.get("_anchors").and_then(Value::as_u64) {
            message(ui, &anchors_text(&lang, usize::try_from(anchors).unwrap_or(usize::MAX)));
        }
        let status = d.s("status");
        if !status.is_empty() {
            message(ui, tr(&lang, &status));
        }
    });
    if d.fields.contains_key(ASKED) && !asking(d) {
        d.fields.remove(ASKED);
        if d.s("status") == REPLACE_EDITS {
            d.fields.remove("status");
        }
    }
    // A measuring run of the body changes nothing on the page.
    if !(ui.is_sizing_pass() || craft_ui_widgets::runtime::measure::active(ui.ctx())) && !asking(d) {
        preview(app, ui, d);
    }
    None
}

#[cfg(test)]
mod tests;
