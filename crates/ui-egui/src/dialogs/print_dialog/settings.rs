//! The document's stored print settings: read when the dialog opens, written by Save and by a
//! successful Print. They go through `document.outputSettings`, which adds one undo step when they
//! differ from the stored ones and none when they are the same.

use designcraft_doc::OutputKind;
use designcraft_engine::Session;
use designcraft_engine::cmd::{UnknownOutputSetting, output_settings_from_params, print_stored_keys};
use serde_json::{Map, Value, json};

use super::{print_seed, scope};
use crate::DesignApp;
use crate::dialogs::Dialog;

const COMMAND: &str = "document.outputSettings";

/// Fills the draft `d` from the document's stored print settings. A value this build refuses is left
/// out, so its control keeps the default, and the dialog says so.
pub(super) fn recall(app: &mut DesignApp, d: &mut Dialog) {
    let stored = app.session.execute(COMMAND, &json!({"kind": OutputKind::Print.id()})).unwrap_or_default();
    let Some(stored) = stored["settings"].as_object() else { return };
    let (kept, refused) = usable(&app.session, stored);
    print_seed(d, &Value::Object(kept));
    if let Some(why) = refused {
        let said = crate::i18n::tr(&app.ui.language, "Some saved print settings could not be used: {message}").replace("{message}", &why);
        d.fields.insert("status".into(), json!(said));
        d.announce_status = true;
    }
}

/// The stored settings `key` is judged with: those that say whether it applies.
fn judged_with(key: &str) -> &'static [&'static str] {
    match key {
        "colorManagement" | "simulateOverprint" => &["colorMode", "grayscale"],
        "flip" | "negative" => &["colorMode", "grayscale", "separationsOutput"],
        "inks" => &["colorMode", "plateResolution", "separationsOutput"],
        _ => &[],
    }
}

/// The members of `stored` the command accepts, each judged by itself or with those of [`judged_with`], and why the first of the others was refused.
fn usable(s: &Session, stored: &Map<String, Value>) -> (Map<String, Value>, Option<String>) {
    let mut kept = Map::new();
    let mut refused = None;
    for (key, value) in stored {
        let mut one = Map::new();
        one.insert(key.clone(), value.clone());
        one.extend(stored.iter().filter(|(k, _)| judged_with(key).contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())));
        match output_settings_from_params(s, OutputKind::Print, "file.print", &Value::Object(one), UnknownOutputSetting::Refuse) {
            Ok(valid) => kept.extend(valid.0),
            Err(e) => refused = refused.or_else(|| Some(e.to_string())),
        }
    }
    (kept, refused)
}

/// Keeps the settings of the job `params` with the document: the keys a document stores, without the
/// ones chosen per job.
pub(super) fn store(app: &mut DesignApp, params: &Value) -> Result<Value, String> {
    app.run(COMMAND, json!({"kind": OutputKind::Print.id(), "settings": stored_form(params)}))
}

/// [`store`]s the settings `kept` of a job that was sent or saved from the draft `d`; a book has no document to keep them.
pub(super) fn keep(app: &mut DesignApp, d: &Dialog, kept: &Value) -> Result<Value, String> {
    if scope::is_book(d) { Ok(Value::Null) } else { store(app, kept) }
}

/// The members of `params` a document keeps.
pub(super) fn stored_form(params: &Value) -> Value {
    let kept = params.as_object().into_iter().flatten().filter(|(key, value)| print_stored_keys().contains(&key.as_str()) && !value.is_null());
    Value::Object(kept.map(|(key, value)| (key.clone(), value.clone())).collect())
}
