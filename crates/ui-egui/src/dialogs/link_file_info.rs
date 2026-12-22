//! File Information (`linkFileInfo`): the metadata in a placed graphic's file, to read and copy.
//!
//! The metadata is read once, when the dialog opens: at once from bytes in memory, else on a thread of its own, since
//! the linked file may be large or on a share that doesn't answer. The answer goes into the dialog's fields: `groups`
//! (as `links.metadata` gives them) or `error`; without either it is still being read. The dialog keeps what it read, so
//! it goes on showing it when another document becomes the active one.

use craft_ui_widgets::contract::{Props as _, Show as _, ShowContainer as _, Sizing};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::layout_components::Stack;
use craft_ui_widgets::style::TypeRole;
use craft_ui_widgets::table::{MetadataGroup, MetadataRow, MetadataTable};
use designcraft_doc::{AssetId, Document, ItemId};
use egui::Ui;
use serde_json::{Value, json};

use super::Dialog;
use super::framework::Form;
use crate::DesignApp;
use crate::panels::properties::LinkKey;

/// The dialog's id.
pub(crate) const ID: &str = "linkFileInfo";
const CMD: &str = "links.fileInfo";
/// The field Copy sets for the form to act on in its next pass.
const COPY: &str = "copy";

pub(crate) const FORM: Form = Form { actions: &[("Copy", COPY)], ..Form::new(show).width(520.0).opens_at_width() };

/// A read on its thread: what `links.metadata` answers, or why it couldn't. It ends with the dialog, and with it the
/// answer.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) type Reading = std::sync::Arc<std::sync::Mutex<std::sync::mpsc::Receiver<Result<Value, String>>>>;

fn tr(app: &DesignApp, s: &str) -> String {
    crate::i18n::tr(&app.ui.language, s).to_owned()
}

pub(crate) fn title(app: &DesignApp, d: &Dialog) -> String {
    tr(app, "File Information: {name}").replace("{name}", &d.s("name"))
}

/// The graphic the row `key` stands for; for a placement, the one it shows, on a page or anchored in text.
fn graphic_of(doc: &Document, key: LinkKey) -> Option<AssetId> {
    let shown = |id: ItemId| doc.item(id).or_else(|| doc.anchored_item(id)).and_then(|it| it.graphic()).map(|g| g.asset);
    match key {
        LinkKey::Asset(asset) | LinkKey::PageAsset(_, asset) => Some(asset),
        LinkKey::Item(item) => shown(item),
        LinkKey::Story(_) | LinkKey::PageStory(..) | LinkKey::LinkedItem(_) | LinkKey::LinkedStory(_) | LinkKey::Page(_) => None,
    }
}

/// `links.fileInfo {asset?}`: opens File Information for graphic `asset`, else for the graphic of the Links panel's
/// lead row.
pub(crate) fn open(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let no_document = || format!("{CMD}: no document is open");
    let doc = app.session.active().map(|st| (st.uid, st.identity_epoch)).ok_or_else(no_document)?;
    let lead = crate::panels::properties::lead_link(app, doc);
    let st = app.session.active().ok_or_else(no_document)?;
    let asset = match p.get("asset") {
        None | Some(Value::Null) => {
            let picked = lead.and_then(|key| graphic_of(&st.doc, key));
            picked.ok_or_else(|| format!("{CMD}: select a graphic in the Links panel or give `asset`"))?
        }
        Some(v) => AssetId(v.as_u64().ok_or_else(|| format!("{CMD}: `asset` is an asset id"))?),
    };
    let a = st.doc.assets.get(&asset).ok_or_else(|| format!("{CMD}: no asset {}", asset.0))?;
    let (name, data) = (a.name.clone(), a.data.clone());
    let mut d = Dialog::new(ID, json!({"asset": asset.0, "name": name}));
    if let Some(bytes) = data.resident() {
        let read = designcraft_engine::cmd::link_metadata(&name, Ok(bytes)).map_err(|e| e.to_string());
        let answer = read.inspect_err(|e| app.status_error("File Information", e))?;
        d.fields.insert("groups".into(), answer["groups"].clone());
    } else {
        #[cfg(not(target_arch = "wasm32"))]
        match read_on_thread(app.egui_ctx.clone(), name, data) {
            Ok(reading) => d.link_file_read = Some(reading),
            Err(e) => finish(&mut d, Err(e)),
        }
        // A browser has no thread to read it on, and no file to read.
        #[cfg(target_arch = "wasm32")]
        d.fields.insert("error".into(), json!("This graphic's file isn't loaded."));
    }
    super::replace_dialog(app, d);
    Ok(json!({"asset": asset.0}))
}

/// Reads the metadata of the graphic `name` from `data`, which may read its linked file, and wakes `wake` when done.
#[cfg(not(target_arch = "wasm32"))]
fn read_on_thread(wake: Option<egui::Context>, name: String, data: designcraft_doc::AssetData) -> Result<Reading, String> {
    let (send, receive) = std::sync::mpsc::channel();
    // An agent's request reads only files inside its folders, on this thread too.
    let confined = designcraft_engine::file_access::current();
    std::thread::Builder::new()
        .name("designcraft-file-info".into())
        .spawn(move || {
            let bytes = designcraft_engine::file_access::confine(confined.as_ref(), || data.load());
            let read = designcraft_engine::cmd::link_metadata(&name, bytes).map_err(|e| e.to_string());
            // The dialog may have closed meanwhile.
            if send.send(read).is_ok()
                && let Some(ctx) = wake
            {
                ctx.request_repaint();
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(std::sync::Arc::new(std::sync::Mutex::new(receive)))
}

/// Puts the answer of the thread's read into the dialog.
#[cfg(not(target_arch = "wasm32"))]
fn finish(d: &mut Dialog, read: Result<Value, String>) {
    d.link_file_read = None;
    match read {
        Ok(answer) => d.fields.insert("groups".into(), answer["groups"].clone()),
        Err(e) => d.fields.insert("error".into(), json!(e)),
    };
}

/// Takes the thread's answer once it is there.
#[cfg(not(target_arch = "wasm32"))]
fn poll(d: &mut Dialog) {
    use std::sync::mpsc::TryRecvError;
    let Some(reading) = d.link_file_read.clone() else { return };
    let got = reading.lock().map_or(Err(TryRecvError::Disconnected), |receive| receive.try_recv());
    match got {
        Ok(read) => finish(d, read),
        Err(TryRecvError::Disconnected) => finish(d, Err("The file couldn't be read".into())),
        Err(TryRecvError::Empty) => {}
    }
}

/// The groups `links.metadata` gave, their titles and field names in the interface language; a name that is no word of
/// ours (an XMP property) stays as it is. `None` until they are read.
fn groups_of(app: &DesignApp, d: &Dialog) -> Option<Vec<MetadataGroup>> {
    let mut groups = Vec::new();
    for group in d.fields.get("groups")?.as_array()? {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let rows: Vec<MetadataRow> =
            group["rows"].as_array().into_iter().flatten().map(|row| MetadataRow::new(tr(app, &text(&row["field"])), text(&row["value"]))).collect();
        if !rows.is_empty() {
            groups.push(MetadataGroup::new(tr(app, &text(&group["title"])), rows));
        }
    }
    Some(groups)
}

/// The rows as text: each group's title over its "field: value" lines, an empty line between groups.
fn as_text(groups: &[MetadataGroup]) -> String {
    let mut blocks = Vec::new();
    for group in groups {
        let rows = group.rows.iter().map(|row| format!("{}: {}", row.name, row.value));
        blocks.push(std::iter::once(group.name.clone()).chain(rows).collect::<Vec<_>>().join("\n"));
    }
    blocks.join("\n\n")
}

fn show(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    #[cfg(not(target_arch = "wasm32"))]
    poll(d);
    let groups = groups_of(app, d);
    if d.fields.remove(COPY).is_some_and(|copy| copy == true)
        && let Some(groups) = groups.as_ref().filter(|groups| !groups.is_empty())
    {
        let status = match app.copy_plain_text(as_text(groups)) {
            Ok(()) => tr(app, "File information copied"),
            Err(e) => e,
        };
        d.fields.insert("status".into(), json!(status));
        // Announced at the start of the next pass.
        d.announce_status = true;
        ui.ctx().request_repaint();
    }
    let message = match &groups {
        Some(groups) if groups.is_empty() => Some(tr(app, "This file has no metadata.")),
        Some(_) => None,
        None => Some(d.fields.get("error").and_then(Value::as_str).map_or_else(|| tr(app, "Reading…"), |e| tr(app, e))),
    };
    let label = tr(app, "File Information");
    let note = tr(app, "Read only. DesignCraft doesn't write into linked files.");
    let status = Some(d.s("status")).filter(|status| !status.is_empty());
    let room = super::framework::body_room(ui);
    Stack::new().id_salt("link_file_info").fill_width().show(ui, |ui, _| {
        if let Some(message) = &message {
            Text::new(message.clone()).sizing(Sizing::FillWidth).show(ui);
        } else if let Some(groups) = &groups {
            Stack::new().id_salt("link_file_info_rows").fill_width().room_height(room).show(ui, |ui, _| {
                let _ = MetadataTable::new(label.clone(), groups).show(ui);
            });
        }
        Text::new(note.clone()).role(TypeRole::Caption).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
        if let Some(status) = &status {
            Text::new(status.clone()).role(TypeRole::Caption).sizing(Sizing::FillWidth).show(ui);
        }
    });
    None
}
