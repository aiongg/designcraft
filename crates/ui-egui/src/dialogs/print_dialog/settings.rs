//! The document's stored print settings: read when the dialog opens, written by Save and by a
//! successful Print. They go through `document.outputSettings`, which adds one undo step when they
//! differ from the stored ones and none when they are the same.
//!
//! A stored member counts as understood when the untouched draft gives the same setting back for it.
//! Every other member (from a later version, of a wrong type, a profile that isn't loaded here) stays
//! in the document as it is until the user changes the control it belongs to. The draft lists those
//! members in [`KEPT`].

use designcraft_doc::OutputKind;
use designcraft_engine::Session;
use designcraft_engine::cmd::{UnknownOutputSetting, output_settings_from_params, print_stored_keys};
use serde_json::{Map, Value, json};

use super::{print_params, print_seed};
use crate::DesignApp;
use crate::dialogs::Dialog;

const COMMAND: &str = "document.outputSettings";

/// The draft field with the stored members that stay as they are: each one's key, and what the
/// controls it belongs to stood for when the dialog opened ([`controls`]).
pub(super) const KEPT: &str = "keptSettings";

/// The older `grayscale` and a printer profile belong to the Color choice.
const COLOR: [&str; 3] = ["colorMode", "grayscale", "colorManagement"];

/// What the controls of the stored member `key`, worth `stored`, stand for in the draft's parameters
/// `shown`; null for a member no control of the dialog stores, such as a key chosen per job.
fn controls(shown: &Value, key: &str, stored: &Value) -> Value {
    match key {
        _ if !print_stored_keys().contains(&key) => Value::Null,
        _ if COLOR.contains(&key) => json!([shown["colorMode"], shown["colorManagement"]]),
        // Only its conversion has a control that replaces it: see [`stays`].
        "output" if ["conversion", "destination"].iter().all(|member| stored[*member].is_null()) => Value::Null,
        "output" => shown["colorMode"].clone(),
        _ => shown[key].clone(),
    }
}

/// Whether the stored member `key` stays, whose controls stood for `then` when the dialog opened, now
/// that the draft's parameters are `shown`.
fn stays(key: &str, then: &Value, shown: &Value) -> bool {
    if key == "output" {
        // A conversion gives way to another color mode that converts, and to nothing else.
        let converts = matches!(shown["colorMode"].as_str(), Some("rgb" | "cmyk"));
        return then.is_null() || shown["colorMode"] == *then || !converts;
    }
    // A key without a control gives null both times.
    controls(shown, key, &Value::Null) == *then
}

/// Fills the draft `d` from the document's stored print settings, and names the members that stay as
/// they are because this build doesn't understand them. Their controls keep their defaults; of `marks`
/// and `colorManagement` they show the parts that are understood.
pub(super) fn recall(app: &mut DesignApp, d: &mut Dialog) {
    let stored = stored(app);
    let (mut usable, mut lost) = usable(&app.session, &stored);
    let mut untouched = d.clone();
    print_seed(&mut untouched, &Value::Object(usable.clone()));
    let shown = print_params(&untouched);
    for (key, value) in stored.iter().filter(|(key, _)| usable.contains_key(*key)) {
        if !understood(key, value, &shown) {
            lost.push((key.clone(), format!("`{key}` (this version doesn't know all of it)")));
        }
    }
    let in_parts = |key: &str| matches!(key, "marks" | "colorManagement");
    usable.retain(|key, _| in_parts(key) || !lost.iter().any(|(name, _)| name == key));
    print_seed(d, &Value::Object(usable));
    if lost.is_empty() {
        return;
    }
    let shown = print_params(d);
    let kept: Map<String, Value> = lost.iter().map(|(key, _)| (key.clone(), controls(&shown, key, &stored[key]))).collect();
    d.fields.insert(KEPT.into(), Value::Object(kept));
    let whys: Vec<&str> = lost.iter().map(|(_, why)| why.as_str()).collect();
    let said = "Some saved print settings could not be used here. They stay saved with the document until you change them: {message}";
    super::say(d, crate::i18n::tr(&app.ui.language, said).replace("{message}", &whys.join("; ")));
}

/// The print settings stored with the active document; empty without any.
fn stored(app: &mut DesignApp) -> Map<String, Value> {
    let answer = app.session.execute(COMMAND, &json!({"kind": OutputKind::Print.id()})).unwrap_or_default();
    answer["settings"].as_object().cloned().unwrap_or_default()
}

/// The members of `stored` the command accepts, each judged alone (`colorManagement` with the colour
/// mode its profile is for), and the others with why each was refused.
fn usable(s: &Session, stored: &Map<String, Value>) -> (Map<String, Value>, Vec<(String, String)>) {
    let mut usable = Map::new();
    let mut refused = Vec::new();
    for (key, value) in stored {
        let mut one = Map::new();
        one.insert(key.clone(), value.clone());
        if key == "colorManagement" {
            one.extend(stored.iter().filter(|(k, _)| matches!(k.as_str(), "colorMode" | "grayscale")).map(|(k, v)| (k.clone(), v.clone())));
        }
        match output_settings_from_params(s, OutputKind::Print, "file.print", &Value::Object(one), UnknownOutputSetting::Refuse) {
            Ok(valid) => usable.extend(valid.0),
            Err(e) => refused.push((key.clone(), format!("`{key}` ({e})"))),
        }
    }
    (usable, refused)
}

/// Whether the untouched draft, whose parameters are `shown`, gives back the stored member `key` as
/// the setting it was: `value`, however it was written.
fn understood(key: &str, value: &Value, shown: &Value) -> bool {
    match key {
        // Composite Gray, by its older name.
        "grayscale" => *value == json!(false) || (*value == json!(true) && shown["colorMode"] == "gray"),
        _ => {
            let value = in_full(key, value);
            // Nothing in it, nothing to lose.
            value.is_null() || value.as_object().is_some_and(Map::is_empty) || same(&value, &in_full(key, &shown[key]))
        }
    }
}

/// `value` of the setting `key` as the dialog writes it: without null members, and with those that
/// `marks` or `colorManagement` leaves out at their defaults. Members this build doesn't know stay.
fn in_full(key: &str, value: &Value) -> Value {
    let mut full = match key {
        "marks" => json!({"crop": false, "bleed": false, "pageInfo": false, "weight": 0.25, "offset": 6.0}),
        "colorManagement" => json!({"handling": "app", "preserveRgb": false, "preserveCmyk": false}),
        _ => return without_nulls(value),
    };
    match without_nulls(value) {
        Value::Bool(on) if key == "marks" => {
            for mark in ["crop", "bleed", "pageInfo"] {
                full[mark] = json!(on);
            }
        }
        Value::Object(given) => {
            // Same as Source, by the names it goes by.
            let source = |member: &str, v: &Value| member == "profile" && (v == "" || *v == designcraft_engine::cmd::DOCUMENT_CMYK);
            for (member, v) in given.into_iter().filter(|(member, v)| !source(member, v)) {
                full[member.as_str()] = v;
            }
        }
        other => return other,
    }
    full
}

/// `value` without its null members, at any depth: null is a setting left out.
fn without_nulls(value: &Value) -> Value {
    match value {
        Value::Object(members) => {
            Value::Object(members.iter().filter(|(_, v)| !v.is_null()).map(|(key, v)| (key.clone(), without_nulls(v))).collect())
        }
        other => other.clone(),
    }
}

/// Whether two values are one setting: numbers by their amount, as a field shows a length with three
/// decimals.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.as_f64().zip(b.as_f64()).is_some_and(|(a, b)| (a - b).abs() < 0.005),
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
        (Value::Object(a), Value::Object(b)) => a.len() == b.len() && a.iter().all(|(key, v)| b.get(key).is_some_and(|other| same(v, other))),
        _ => a == b,
    }
}

/// Ends the keeping of stored members whose controls changed. It runs at every change, so changing a
/// control back doesn't bring the old member back.
pub(super) fn release_changed(d: &mut Dialog) {
    if !d.fields.contains_key(KEPT) {
        return;
    }
    let shown = print_params(d);
    if let Some(Value::Object(kept)) = d.fields.get_mut(KEPT) {
        kept.retain(|key, then| stays(key, then, &shown));
    }
}

/// Keeps the settings of the job `params` of the draft `d` with the document: the keys a document
/// stores, without the ones chosen per job, around the members that stay as they are.
pub(super) fn store(app: &mut DesignApp, d: &Dialog, params: &Value) -> Result<Value, String> {
    let shown = print_params(d);
    let kept = d.fields.get(KEPT).and_then(Value::as_object).cloned().unwrap_or_default();
    let keep: Vec<&str> = kept.iter().filter(|(key, then)| stays(key, then, &shown)).map(|(key, _)| key.as_str()).collect();
    let stored = stored(app);
    // Beside a colour key that stays, a colour key the document doesn't have would say something new.
    let new_beside_kept = |key: &str| COLOR.contains(&key) && !stored.contains_key(key) && COLOR.iter().any(|other| keep.contains(other));
    let mut settings = stored_form(params);
    if let Some(settings) = settings.as_object_mut() {
        settings.retain(|key, _| !keep.contains(&key.as_str()) && !new_beside_kept(key));
    }
    app.run(COMMAND, json!({"kind": OutputKind::Print.id(), "settings": settings, "keep": keep}))
}

/// The members of `params` a document keeps.
pub(super) fn stored_form(params: &Value) -> Value {
    let kept = params.as_object().into_iter().flatten().filter(|(key, value)| print_stored_keys().contains(&key.as_str()) && !value.is_null());
    Value::Object(kept.map(|(key, value)| (key.clone(), value.clone())).collect())
}
