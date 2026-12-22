//! Type › Type on a Path › Type on a Path Options: the options of the selected type on a path, with a live preview.
//!
//! A field in which the selected objects differ is blank. The form sends `type.pathOptions` only what was edited, so each
//! object keeps the rest of its own and a value left alone keeps the digits its field doesn't show.

use craft_ui_widgets::contract::{Props as _, ShowContainer as _};
use craft_ui_widgets::layout_components::Stack;
use craft_ui_widgets::runtime::focus::Initial;
use designcraft_doc::{ItemId, PathType};
use designcraft_geom::{Unit, units::parse_measure, warp::PathWarp};
use egui::Ui;
use serde_json::{Map, Value, json};

use super::frame_forms::{FOCUS, captioned, check, field, select, text};
use super::framework::Form;
use super::text_forms::message;
use super::{Dialog, PREVIEW_DOC, PREVIEWED};
use crate::DesignApp;
use crate::i18n::tr;

pub(crate) const ID: &str = "cmd:type.pathOptions";
const COMMAND: &str = "type.pathOptions";

/// Delete Type from Path is a footer button that accepts with `delete` set.
pub(crate) const FORM: Form = Form::new(form).width(380.0).initial_focus(Initial::First).extra(&[("Delete Type from Path", "delete")]);

const EFFECTS: [(&str, &str); 5] =
    [("rainbow", "Rainbow"), ("skew", "Skew"), ("ribbon3d", "3D Ribbon"), ("stairStep", "Stair Step"), ("gravity", "Gravity")];
const ALIGNS: [(&str, &str); 4] = [("ascender", "Ascender"), ("descender", "Descender"), ("center", "Center"), ("baseline", "Baseline")];
const SIDES: [(&str, &str); 3] = [("top", "Top"), ("center", "Center"), ("bottom", "Bottom")];
/// The fields typed into, and their captions.
const NUMBERS: [(&str, &str); 3] = [("spacing", "Spacing (pt):"), ("start", "Start (pt):"), ("end", "End (pt):")];

/// The selected objects and their options, as they were when the dialog opened.
const OPENED: &str = "_opened";
/// What the fields showed before they were edited ([`super::edited`]).
const SHOWN: &str = "_shown";
/// The value of Flip the Start and End fields are measured for.
const MEASURED: &str = "_measuredFlip";
/// The status line is about a field that holds no number.
const INVALID: &str = "_invalid";

/// The dialog's title, with the number of objects when there are several.
pub(super) fn title(app: &DesignApp) -> String {
    let lang = &app.ui.language;
    match designcraft_engine::cmd::path_type::selected(&app.session).len() {
        0 | 1 => tr(lang, "Type on a Path Options").to_owned(),
        n => tr(lang, "Type on a Path Options ({count} objects)").replace("{count}", &n.to_string()),
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The draft

/// `v` without the zeros after its last digit, to `decimals` places.
fn number_text(v: f64, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_owned() } else { s }
}

fn bracket_texts((start, end): (f64, Option<f64>)) -> (String, String) {
    (number_text(start, 2), end.map(|e| number_text(e, 2)).unwrap_or_default())
}

/// The objects the dialog opened on and their options then.
fn opened(d: &Dialog) -> Vec<(ItemId, PathType)> {
    d.fields.get(OPENED).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
}

/// The path of object `id` in the document the dialog is about.
fn path_of(app: &DesignApp, d: &Dialog, id: ItemId) -> Option<PathWarp> {
    let previewed = d.fields.get(PREVIEW_DOC).and_then(Value::as_u64);
    let st = app.session.documents().iter().find(|st| Some(st.uid) == previewed).or_else(|| app.session.active())?;
    let it = st.doc.item(id)?;
    Some(st.doc.path_type_warp(it, it.text_frame()?.options.path.as_ref()?))
}

/// Flip as the draft has it; `None` while it is mixed.
fn flip(d: &Dialog) -> Option<bool> {
    d.fields.get("flip").and_then(Value::as_bool)
}

/// The brackets object `id` had when the dialog opened, measured for the direction `flip` gives it.
fn opened_brackets(app: &DesignApp, d: &Dialog, (id, was): &(ItemId, PathType), flip: Option<bool>) -> (f64, Option<f64>) {
    match path_of(app, d, *id).filter(|_| flip.is_some_and(|flip| flip != was.flip)) {
        Some(path) => path.mirrored(was.start, was.end),
        None => (was.start, was.end),
    }
}

/// The options of the objects as fields, the brackets measured for `flip`; blank where the objects differ.
fn shown_fields(app: &DesignApp, d: &Dialog, flip: Option<bool>) -> Map<String, Value> {
    let fields = opened(d).into_iter().map(|object| {
        let (start, end) = bracket_texts(opened_brackets(app, d, &object, flip));
        let was = object.1;
        json!({
            "effect": was.effect,
            "flip": was.flip,
            "align": was.align,
            "toPath": was.to_path,
            "spacing": number_text(was.spacing, 1),
            "start": start,
            "end": end,
        })
    });
    match super::shared_fields(fields) {
        Some(Value::Object(shown)) => shown,
        _ => Map::new(),
    }
}

/// Fills the draft, once, from the selected type on a path. A field the dialog was opened with keeps its value.
fn seed(app: &DesignApp, d: &mut Dialog) {
    if d.fields.contains_key(OPENED) {
        return;
    }
    let options = |id: ItemId| Some((id, app.session.active()?.doc.item(id)?.text_frame()?.options.path.clone()?));
    let objects: Vec<_> = designcraft_engine::cmd::path_type::selected(&app.session).into_iter().filter_map(options).collect();
    if objects.is_empty() {
        return;
    }
    d.fields.insert(OPENED.into(), json!(objects));
    let shown = shown_fields(app, d, flip(d));
    for (key, value) in &shown {
        d.fields.entry(key.clone()).or_insert_with(|| value.clone());
    }
    d.fields.entry("preview").or_insert(json!(true));
    d.fields.insert(MEASURED.into(), json!(flip(d)));
    d.fields.insert(SHOWN.into(), Value::Object(shown));
}

/// The field `key` holds no number.
struct NoNumber(&'static str);

impl NoNumber {
    fn message(&self, lang: &str) -> String {
        let caption = NUMBERS.iter().find(|(key, _)| *key == self.0).map_or(self.0, |(_, caption)| tr(lang, *caption));
        tr(lang, "Enter a number in {field}.").replace("{field}", caption.trim_end_matches([':', '：', ' ']))
    }
}

/// The points in the field `key`: a number, or a measure in any unit.
fn points(d: &Dialog, key: &'static str) -> Result<f64, NoNumber> {
    parse_measure(&d.s(key), Unit::Points).ok().filter(|v| v.is_finite()).ok_or(NoNumber(key))
}

/// Spacing goes in tenths of a point, inside its range.
fn spacing(d: &Dialog) -> Result<f64, NoNumber> {
    points(d, "spacing").map(|v| PathType::spacing_in_range((v * 10.0).round() / 10.0))
}

/// The end bracket in its field; an empty one is the path's end.
fn end(d: &Dialog) -> Result<Option<f64>, NoNumber> {
    if d.s("end").trim().is_empty() { Ok(None) } else { points(d, "end").map(Some) }
}

/// The start and end brackets the fields stand for: the exact ones of `was` where the text is still theirs.
fn drafted_brackets(d: &Dialog, was: (f64, Option<f64>)) -> Result<(f64, Option<f64>), NoNumber> {
    let texts = bracket_texts(was);
    Ok((if d.s("start") == texts.0 { was.0 } else { points(d, "start")? }, if d.s("end") == texts.1 { was.1 } else { end(d)? }))
}

/// Once Flip has changed, Start and End show the brackets as they are measured from the path's other end, an edited one
/// too: what the command makes of them. With several objects an edited one stays as typed, since each path has a
/// length of its own.
fn turn_brackets(app: &DesignApp, d: &mut Dialog) {
    let (flip, measured) = (flip(d), d.fields.get(MEASURED).and_then(Value::as_bool));
    if flip == measured {
        return;
    }
    let objects = opened(d);
    let shown = shown_fields(app, d, flip);
    let now = |key: &str| shown.get(key).cloned().unwrap_or_default();
    let mut turned = [("start", now("start")), ("end", now("end"))];
    if let [object] = &objects[..] {
        // A text that is no number waits, with its direction, until it is one.
        let Ok((start, end)) = drafted_brackets(d, opened_brackets(app, d, object, measured)) else { return };
        let Some(path) = path_of(app, d, object.0) else { return };
        let (to, exact) = (path.mirrored(start, end), opened_brackets(app, d, object, flip));
        let same = |a: f64, b: f64| (a - b).abs() < 1e-6;
        let start = if same(to.0, exact.0) { exact.0 } else { to.0 };
        let end = if to.1.zip(exact.1).is_some_and(|(a, b)| same(a, b)) { exact.1 } else { to.1 };
        let (start, end) = bracket_texts((start, end));
        turned = [("start", json!(start)), ("end", json!(end))];
    } else {
        for (key, value) in &mut turned {
            if super::edited(d, key) {
                *value = json!(d.s(key));
            }
        }
    }
    for (key, value) in turned {
        if let Some(Value::Object(before)) = d.fields.get_mut(SHOWN) {
            before.insert(key.into(), now(key));
        }
        d.fields.insert(key.into(), value);
    }
    d.fields.insert(MEASURED.into(), json!(flip));
}

/// A field left after an edit shows the value the command takes from it: a spacing in its range, and brackets on the
/// path that don't cross. With several objects the brackets stay as typed, for each path to stop them.
fn settle(app: &DesignApp, d: &mut Dialog, key: &str) {
    let settled = if key == "spacing" {
        spacing(d).ok().map(|v| number_text(v, 1))
    } else {
        let objects = opened(d);
        let [object] = &objects[..] else { return };
        let exact = opened_brackets(app, d, object, flip(d));
        let (Some(path), Ok((start, end))) = (path_of(app, d, object.0), drafted_brackets(d, exact)) else { return };
        let on_path = |v: f64| v.max(0.0).min(path.length());
        let last = end.map_or(path.length(), on_path);
        match (key, end) {
            ("start", _) if path.is_closed() => Some(number_text(on_path(start), 2)),
            ("start", _) => Some(number_text(on_path(start).min(last), 2)),
            ("end", Some(_)) if path.is_closed() => Some(number_text(last, 2)),
            ("end", Some(_)) => Some(number_text(last.max(on_path(start)), 2)),
            _ => None,
        }
    };
    if let Some(settled) = settled {
        d.fields.insert(key.into(), json!(settled));
    }
}

/// `type.pathOptions`' params: the options that were edited, or `delete` alone.
fn params(d: &Dialog) -> Result<Map<String, Value>, NoNumber> {
    let mut p = Map::new();
    if d.b("delete") {
        p.insert("delete".into(), json!(true));
        return Ok(p);
    }
    if !d.fields.contains_key(OPENED) {
        return Ok(p);
    }
    for key in ["effect", "align", "toPath"] {
        if super::edited(d, key) {
            p.insert(key.into(), json!(d.s(key)));
        }
    }
    if let Some(flip) = flip(d).filter(|_| super::edited(d, "flip")) {
        p.insert("flip".into(), json!(flip));
    }
    if super::edited(d, "spacing") {
        p.insert("spacing".into(), json!(spacing(d)?));
    }
    if super::edited(d, "start") {
        p.insert("start".into(), json!(points(d, "start")?));
    }
    if super::edited(d, "end") {
        p.insert("end".into(), json!(end(d)?));
    }
    Ok(p)
}

// ---------------------------------------------------------------------------------------------------------------------
// The form

fn form(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    seed(app, d);
    let lang = app.ui.language.clone();
    let mut left = None;
    Stack::new().id_salt("path_options").fill_width().show(ui, |ui, _| {
        choice(ui, d, &lang, "effect", "Effect:", &EFFECTS);
        check(ui, d, "flip", tr(&lang, "Flip"), true);
        choice(ui, d, &lang, "align", "Align:", &ALIGNS);
        choice(ui, d, &lang, "toPath", "To Path:", &SIDES);
        for (key, caption) in NUMBERS {
            let label = tr(&lang, caption);
            field(ui, label, key, |ui| {
                if text(ui, d, key, label, true).is_some() {
                    left = Some(key);
                }
            });
        }
        check(ui, d, "preview", tr(&lang, "Preview"), true);
        if let Some(status) = d.fields.get("status").and_then(Value::as_str) {
            message(ui, &format!("\u{26A0} {}", tr(&lang, status)), true);
        }
    });
    turn_brackets(app, d);
    if let Some(key) = left {
        settle(app, d, key);
    }
    preview(app, d);
    None
}

fn choice(ui: &mut Ui, d: &mut Dialog, lang: &str, key: &str, caption: &str, options: &[(&str, &str)]) {
    let label = tr(lang, caption);
    let options = captioned(lang, options);
    field(ui, label, key, |ui| select(ui, d, key, label, &options, true));
}

/// Preview on: the edited options show on the page, again after each change; off, or nothing edited: the page is as it was.
fn preview(app: &mut DesignApp, d: &mut Dialog) {
    let params = match params(d) {
        Ok(p) => p,
        Err(e) => {
            d.fields.insert("status".into(), json!(e.message(&app.ui.language)));
            d.fields.insert(INVALID.into(), json!(true));
            return;
        }
    };
    if d.fields.remove(INVALID).is_some() {
        d.fields.remove("status");
    }
    if !d.b("preview") {
        if d.fields.contains_key(PREVIEWED) || d.fields.contains_key(PREVIEW_DOC) {
            super::end_dialog_preview(app, d);
            d.fields.remove("status");
        }
        super::clear_preview_replaced(d);
        return;
    }
    if super::preview_in_other_document(app, d) {
        return;
    }
    let (params, shown) = (Value::Object(params), d.fields.get(PREVIEWED).cloned());
    if shown.as_ref() == Some(&params) {
        return;
    }
    if params.as_object().is_none_or(Map::is_empty) {
        if shown.is_some() {
            super::take_off_dialog_preview(app, d);
            d.fields.remove("status");
        }
        return;
    }
    if shown.is_none() {
        if let Err(e) = app.session.begin_interaction("Type on a Path Options") {
            d.fields.insert("status".into(), json!(e.to_string()));
            return;
        }
        super::record_preview_owner(app, d);
    }
    match app.session.preview(COMMAND, params.clone()) {
        Ok(()) => d.fields.remove("status"),
        Err(e) => d.fields.insert("status".into(), json!(e.to_string())),
    };
    d.fields.insert(PREVIEWED.into(), params);
}

/// OK and Delete Type from Path. The preview goes from its document and the options change once, as one undo step;
/// with nothing edited nothing runs. A field that holds no number, or a refusal, keeps the dialog open.
pub(super) fn confirm(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    if d.fields.contains_key(PREVIEWED) {
        super::take_off_dialog_preview(app, &mut d);
    }
    seed(app, &mut d);
    turn_brackets(app, &mut d);
    let result = match params(&d) {
        Ok(p) if p.is_empty() => Ok(Value::Null),
        Ok(p) => app.run(COMMAND, Value::Object(p)),
        Err(e) => {
            d.fields.insert(FOCUS.into(), json!(e.0));
            Err(e.message(&app.ui.language))
        }
    };
    if let Err(e) = &result {
        // The next OK is not a Delete.
        d.fields.remove("delete");
        d.fields.insert("status".into(), json!(e));
        d.announce_status = true;
        app.ui.dialog = Some(d);
    }
    result
}

#[cfg(test)]
mod tests;
