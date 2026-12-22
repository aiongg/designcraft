//! The document's stored print settings: read when the dialog opens, written by Save and by a
//! successful Print. They go through `document.outputSettings`, which adds one undo step when they
//! differ from the stored ones and none when they are the same.
//!
//! A stored member this build doesn't know or refuses (from a later version, or a profile that isn't
//! loaded here) stays in the document until the user changes the control it belongs to. The draft
//! lists those members in [`KEPT`].

use designcraft_doc::OutputKind;
use designcraft_engine::Session;
use designcraft_engine::cmd::{UnknownOutputSetting, output_settings_from_params, print_stored_keys};
use serde_json::{Map, Value, json};

use super::{kept_params, print_seed, scope, settings_params};
use crate::DesignApp;
use crate::dialogs::Dialog;

const COMMAND: &str = "document.outputSettings";

/// The draft field with the stored members that stay as they are: each one's key, and what the
/// controls it belongs to stood for when the dialog opened ([`controls`]), whether or not the job has a
/// use for them.
pub(super) const KEPT: &str = "keptSettings";

/// What the controls of the stored member `key` stand for in `params` ([`settings_params`]); null for a member
/// without a control. Members that are one choice in the dialog share their controls:
/// - the colour keys: a profile is for the mode it was stored with, and a conversion in `output` gives
///   way to a mode that converts;
/// - Paper Size names a size (`paper`) or the queue's own paper (`media`, which is never stored);
/// - Scaling is `scaling` or, with percentages, `scale`;
/// - Scale To Fit, tiles and thumbnails turn each other off.
fn controls(params: &Value, key: &str) -> Value {
    match key {
        "colorMode" | "grayscale" | "colorManagement" => json!([params["colorMode"], params["colorManagement"]]),
        "output" => json!(matches!(params["colorMode"].as_str(), Some("rgb" | "cmyk"))),
        "paper" => json!([params["paper"], params["media"]]),
        "scaling" | "scale" => json!([params["scaling"], params["scale"]]),
        "tile" | "thumbnails" => {
            let fits = params["scale"].is_null() && params["scaling"] != "exact";
            json!([params["tile"], params["thumbnails"], fits])
        }
        _ => params[key].clone(),
    }
}

/// Fills the draft `d` from the document's stored print settings. The control of a member this build
/// can't use keeps its default, and the dialog names every one of them.
pub(super) fn recall(app: &mut DesignApp, d: &mut Dialog) {
    let (usable, refused) = stored(app);
    if usable.is_empty() && refused.is_empty() {
        return;
    }
    print_seed(d, &Value::Object(usable));
    if refused.is_empty() {
        return;
    }
    let shown = settings_params(d);
    let kept: Map<String, Value> = refused.iter().map(|(key, _)| (key.clone(), controls(&shown, key))).collect();
    d.fields.insert(KEPT.into(), Value::Object(kept));
    let whys: Vec<&str> = refused.iter().map(|(_, why)| why.as_str()).collect();
    let said = "Some saved print settings could not be used here. They stay saved with the document until you change them: {message}";
    super::say(d, crate::i18n::tr(&app.ui.language, said).replace("{message}", &whys.join("; ")));
}

/// The document's stored print settings this build can use, and the others with why each was refused.
pub(super) fn stored(app: &mut DesignApp) -> (Map<String, Value>, Vec<(String, String)>) {
    let stored = app.session.execute(COMMAND, &json!({"kind": OutputKind::Print.id()})).unwrap_or_default();
    stored["settings"].as_object().map(|stored| usable(&app.session, stored)).unwrap_or_default()
}

/// The stored settings `key` is judged with: those that say whether it applies.
fn judged_with(key: &str) -> &'static [&'static str] {
    match key {
        "colorManagement" | "simulateOverprint" => &["colorMode", "grayscale"],
        "flip" | "negative" => &["colorMode", "grayscale", "separationsOutput"],
        "inks" => &["colorMode", "plateResolution", "separationsOutput"],
        "tile" => &["scaling", "scale"],
        _ => &[],
    }
}

/// The members of `stored` the command accepts, each judged by itself or with those of
/// [`judged_with`], and the others with why each was refused.
fn usable(s: &Session, stored: &Map<String, Value>) -> (Map<String, Value>, Vec<(String, String)>) {
    let mut kept = Map::new();
    let mut refused = Vec::new();
    for (key, value) in stored {
        let mut one = Map::new();
        one.insert(key.clone(), value.clone());
        one.extend(stored.iter().filter(|(k, _)| judged_with(key).contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())));
        match output_settings_from_params(s, OutputKind::Print, "file.print", &Value::Object(one), UnknownOutputSetting::Refuse) {
            Ok(valid) => kept.extend(valid.0),
            Err(e) => refused.push((key.clone(), format!("`{key}` ({e})"))),
        }
    }
    (kept, refused)
}

/// Ends the keeping of stored members whose controls stand for something else than when the dialog
/// opened. It runs at every change, so changing a control back doesn't bring the old member back.
pub(super) fn release_changed(d: &mut Dialog) {
    if !d.fields.contains_key(KEPT) {
        return;
    }
    let shown = settings_params(d);
    if let Some(Value::Object(kept)) = d.fields.get_mut(KEPT) {
        kept.retain(|key, then| controls(&shown, key) == *then);
    }
}

/// Keeps the settings of the draft `d` with the document: the keys a document stores, also those this
/// job has no use for, without the ones chosen per job, around the members that stay as they are.
pub(super) fn store(app: &mut DesignApp, d: &Dialog) -> Result<Value, String> {
    let params = &kept_params(app, d);
    let kept = d.fields.get(KEPT).and_then(Value::as_object).cloned().unwrap_or_default();
    let stays = |key: &str| kept.get(key).is_some_and(|then| controls(params, key) == *then);
    let mut keep: Vec<&str> = kept.keys().map(String::as_str).filter(|key| stays(key)).collect();
    if stays("scale") {
        // Both are the Scaling control's, which nobody changed.
        keep.push("scaling");
    }
    let mut settings = stored_form(params);
    if let Some(settings) = settings.as_object_mut() {
        // The control shows its default for a member that stays, and the older `grayscale` is the colour mode's.
        settings.retain(|key, _| !keep.contains(&key.as_str()) && !(key == "colorMode" && stays("grayscale")));
    }
    app.run(COMMAND, json!({"kind": OutputKind::Print.id(), "settings": settings, "keep": keep}))
}

/// [`store`]s the settings of the draft `d` once its job was sent or saved; a book has no document to keep them.
pub(super) fn keep(app: &mut DesignApp, d: &Dialog) -> Result<Value, String> {
    if scope::is_book(d) { Ok(Value::Null) } else { store(app, d) }
}

/// The members of `params` a document keeps.
pub(super) fn stored_form(params: &Value) -> Value {
    let kept = params.as_object().into_iter().flatten().filter(|(key, value)| print_stored_keys().contains(&key.as_str()) && !value.is_null());
    Value::Object(kept.map(|(key, value)| (key.clone(), value.clone())).collect())
}
