//! The placed graphics a dialog was opened for. Its OK acts on them, not on whatever is selected or active by then.

use super::Dialog;
use crate::DesignApp;
use serde_json::{Map, Value, json};

/// The fields that name the selected objects and their document as it is.
pub(super) fn fields(app: &DesignApp) -> Map<String, Value> {
    let mut fields = Map::new();
    if let Some(document) = app.session.active() {
        fields.insert("ids".into(), document.selection.items.iter().map(|id| json!(id.0)).collect());
        fields.insert("target".into(), json!(document.uid));
        fields.insert("revision".into(), json!(document.revision));
    }
    fields
}

/// Makes the document `d` was opened for active. The error says why the objects `d` names may be others by now.
pub(super) fn activate(app: &mut DesignApp, d: &Dialog) -> Result<(), String> {
    let Some(target) = d.fields.get("target").and_then(Value::as_u64) else { return Ok(()) };
    let index = app.session.documents().iter().position(|document| document.uid == target);
    let index = index.ok_or("The document this dialog was opened for has closed")?;
    // Undo puts back the document's id counter, so a frame made after it can take a stored id. Checked before
    // activating, which would empty another document's place cursor.
    let revision = d.fields.get("revision").and_then(Value::as_u64);
    if revision.is_some() && revision != app.session.documents().get(index).map(|document| document.revision) {
        return Err("The document changed while the dialog was open".into());
    }
    app.run("file.activate", json!({"index": index})).map(|_| ())
}
