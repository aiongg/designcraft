//! The placed graphics a dialog was opened for. Its OK acts on them, not on whatever is selected or active by then.

use super::Dialog;
use crate::DesignApp;
use designcraft_doc::{AssetId, ItemId};
use designcraft_engine::DocState;
use serde_json::{Map, Value, json};

/// The draft field that tells the graphics a dialog is about from others.
pub(super) const GRAPHICS: &str = "graphics";

/// The fields that name the selected objects and their document.
pub(super) fn fields(app: &DesignApp) -> Map<String, Value> {
    let mut fields = Map::new();
    if let Some(document) = app.session.active() {
        let ids: Value = document.selection.items.iter().map(|id| json!(id.0)).collect();
        fields.insert("target".into(), json!(document.uid));
        fields.insert(GRAPHICS.into(), graphics(document, &ids));
        fields.insert("ids".into(), ids);
    }
    fields
}

/// What [`activate`] knows the graphics `about` by: a list of item ids, `{item}` or `{asset}`. An id alone doesn't do:
/// undo puts back the document's id counter, so an object made after it can take the id. The key of a file's bytes is
/// never used again.
pub(super) fn graphics(document: &DocState, about: &Value) -> Value {
    let doc = &document.doc;
    let of_asset = |id: AssetId| doc.assets.get(&id).map(|asset| asset.data.key().0);
    let of_item = |id: &Value| of_asset(doc.item(ItemId(id.as_u64()?))?.graphic()?.asset);
    let files: Vec<Option<u64>> = match about {
        Value::Array(ids) => ids.iter().map(of_item).collect(),
        about => vec![about["asset"].as_u64().map_or_else(|| of_item(&about["item"]), |id| of_asset(AssetId(id)))],
    };
    json!({"about": about, "state": document.identity_epoch, "files": files})
}

/// Makes the document `d` was opened for active. The error says that it has closed, or that a graphic `d` is about has been
/// deleted or shows another file; whatever else changed meanwhile is no matter.
pub(super) fn activate(app: &mut DesignApp, d: &Dialog) -> Result<(), String> {
    let Some(target) = d.fields.get("target").and_then(Value::as_u64) else { return Ok(()) };
    let index = app.session.documents().iter().position(|document| document.uid == target);
    let index = index.ok_or("The document this dialog was opened for has closed")?;
    // Checked before activating, which would empty another document's place cursor.
    let document = app.session.documents().get(index);
    if let (Some(opened), Some(document)) = (d.fields.get(GRAPHICS), document)
        && *opened != graphics(document, &opened["about"])
    {
        return Err("The graphics this dialog was opened for have changed".into());
    }
    app.run("file.activate", json!({"index": index})).map(|_| ())
}
