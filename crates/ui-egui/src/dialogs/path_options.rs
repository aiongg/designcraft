//! Type › Type on a Path › Type on a Path Options: the options of the selected type on a path, with a live preview.
//!
//! The form opens with the options of the first one selected and sends `type.pathOptions` only what was edited, so the
//! others keep the rest of theirs and a value left alone keeps the digits its field doesn't show.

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

/// The object whose options the form shows, and those options, as they were when it opened.
const OBJECT: &str = "_object";
const OPENED: &str = "_opened";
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

/// The name `type.pathOptions` has for an option.
fn name(option: impl serde::Serialize) -> String {
    serde_json::to_value(option).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

/// The options the dialog opened with; `None` when there was no type on a path to read them from.
fn opened(d: &Dialog) -> Option<PathType> {
    serde_json::from_value(d.fields.get(OPENED)?.clone()).ok()
}

/// The path of the object whose options the form shows.
fn measured_path(app: &DesignApp, d: &Dialog) -> Option<PathWarp> {
    let id = ItemId(d.fields.get(OBJECT)?.as_u64()?);
    let previewed = d.fields.get(PREVIEW_DOC).and_then(Value::as_u64);
    let st = app.session.documents().iter().find(|st| Some(st.uid) == previewed).or_else(|| app.session.active())?;
    let it = st.doc.item(id)?;
    Some(st.doc.path_type_warp(it, it.text_frame()?.options.path.as_ref()?))
}

/// The brackets the dialog opened with, measured for the direction of `flip`.
fn opened_brackets(app: &DesignApp, d: &Dialog, was: &PathType, flip: bool) -> (f64, Option<f64>) {
    match measured_path(app, d).filter(|_| flip != was.flip) {
        Some(path) => path.mirrored(was.start, was.end),
        None => (was.start, was.end),
    }
}

/// Fills the draft, once, from the first selected type on a path. A field the dialog was opened with keeps its value.
fn seed(app: &DesignApp, d: &mut Dialog) {
    if d.fields.contains_key(OPENED) {
        return;
    }
    let first = designcraft_engine::cmd::path_type::selected(&app.session).first().copied();
    let options = |id: ItemId| app.session.active()?.doc.item(id)?.text_frame()?.options.path.clone();
    let Some((id, was)) = first.and_then(|id| Some((id, options(id)?))) else { return };
    d.fields.insert(OBJECT.into(), json!(id.0));
    d.fields.insert(OPENED.into(), json!(was));
    let flip = d.fields.get("flip").and_then(Value::as_bool).unwrap_or(was.flip);
    let (start, end) = bracket_texts(opened_brackets(app, d, &was, flip));
    for (key, value) in [
        ("effect", json!(name(was.effect))),
        ("flip", json!(flip)),
        ("align", json!(name(was.align))),
        ("toPath", json!(name(was.to_path))),
        ("spacing", json!(number_text(was.spacing, 1))),
        ("start", json!(start)),
        ("end", json!(end)),
        ("preview", json!(true)),
        (MEASURED, json!(flip)),
    ] {
        d.fields.entry(key).or_insert(value);
    }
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

/// Once Flip has changed, Start and End show the brackets as they are measured from the path's other end, edited ones
/// too: what the command makes of them.
fn turn_brackets(app: &DesignApp, d: &mut Dialog) {
    let (flip, measured) = (d.b("flip"), d.b(MEASURED));
    if flip == measured {
        return;
    }
    let (Some(was), Some(path)) = (opened(d), measured_path(app, d)) else { return };
    // A text that is no number waits, with its direction, until it is one.
    let Ok((start, end)) = drafted_brackets(d, opened_brackets(app, d, &was, measured)) else { return };
    let (turned, exact) = (path.mirrored(start, end), opened_brackets(app, d, &was, flip));
    let same = |a: f64, b: f64| (a - b).abs() < 1e-6;
    let start = if same(turned.0, exact.0) { exact.0 } else { turned.0 };
    let end = if turned.1.zip(exact.1).is_some_and(|(a, b)| same(a, b)) { exact.1 } else { turned.1 };
    let (start, end) = bracket_texts((start, end));
    d.fields.insert("start".into(), json!(start));
    d.fields.insert("end".into(), json!(end));
    d.fields.insert(MEASURED.into(), json!(flip));
}

/// A field left after an edit shows the value the command takes from it: a spacing in its range, and brackets on the
/// path that don't cross. With several objects the brackets stay as typed, for each path to stop them.
fn settle(app: &DesignApp, d: &mut Dialog, key: &str) {
    let Some(was) = opened(d) else { return };
    let settled = if key == "spacing" {
        spacing(d).ok().map(|v| number_text(v, 1))
    } else if designcraft_engine::cmd::path_type::selected(&app.session).len() > 1 {
        None
    } else {
        let exact = opened_brackets(app, d, &was, d.b(MEASURED));
        let (Some(path), Ok((start, end))) = (measured_path(app, d), drafted_brackets(d, exact)) else { return };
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
fn params(app: &DesignApp, d: &Dialog) -> Result<Map<String, Value>, NoNumber> {
    let mut p = Map::new();
    if d.b("delete") {
        p.insert("delete".into(), json!(true));
        return Ok(p);
    }
    let Some(was) = opened(d) else { return Ok(p) };
    for (key, was) in [("effect", name(was.effect)), ("align", name(was.align)), ("toPath", name(was.to_path))] {
        if d.s(key) != was {
            p.insert(key.into(), json!(d.s(key)));
        }
    }
    if d.b("flip") != was.flip {
        p.insert("flip".into(), json!(d.b("flip")));
    }
    if d.s("spacing") != number_text(was.spacing, 1) {
        p.insert("spacing".into(), json!(spacing(d)?));
    }
    let texts = bracket_texts(opened_brackets(app, d, &was, d.b(MEASURED)));
    if d.s("start") != texts.0 {
        p.insert("start".into(), json!(points(d, "start")?));
    }
    if d.s("end") != texts.1 {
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
    let params = match params(app, d) {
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
    let result = match params(app, &d) {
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
