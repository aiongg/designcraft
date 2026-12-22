//! Repairing links from the Package dialog and with `package.repairAll`: the link commands on the active document,
//! each its own undo step. The dialog's lists are read again after each.

use std::collections::HashSet;
use std::sync::atomic::AtomicBool;

use designcraft_engine::cmd::list_document_links;
use serde_json::{Value, json};

use super::lists::{self, is_here, link_key, needs_repair};
use super::{ID, tr};
use crate::DesignApp;
use crate::app::file_dialogs::{Bound, with_path};
use crate::dialogs::Dialog;
use crate::dialogs::find_missing::relinked_status;
use crate::panels::properties::{edited_linked_stories, run_update_links};

/// The keys ([`link_key`]) of the links selected in the dialog.
pub(super) const PICKED: &str = "picked";

/// What a button of the Links and Images page does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Repair {
    /// Reads the modified ones among the selected links again.
    Update,
    /// Asks for the file of the missing one among the selected links.
    Relink,
    All,
    /// Opens the document of the book that the selected link is in.
    Open,
}

/// The links selected in dialog `d`.
fn picked(d: &Dialog) -> Vec<&Value> {
    let keys: HashSet<&str> = d.fields.get(PICKED).and_then(|p| p["items"].as_array()).into_iter().flatten().filter_map(Value::as_str).collect();
    lists::rows(d, "links").iter().filter(|row| keys.contains(link_key(row).as_str())).collect()
}

/// The rows of dialog `d` that `repair` acts on; without any its button is disabled.
fn rows(d: &Dialog, repair: Repair) -> Vec<&Value> {
    let selected_with = |status: &str| picked(d).into_iter().filter(|row| row["status"] == status && is_here(d, row)).collect::<Vec<_>>();
    match repair {
        Repair::Update => selected_with("modified"),
        // One file is asked for.
        Repair::Relink => Some(selected_with("missing")).filter(|rows| rows.len() == 1).unwrap_or_default(),
        Repair::All => lists::rows(d, "links").iter().filter(|row| needs_repair(row) && is_here(d, row)).collect(),
        Repair::Open => picked(d).into_iter().filter(|row| !is_here(d, row)).take(1).collect(),
    }
}

pub(super) fn enabled(d: &Dialog, repair: Repair) -> bool {
    // Until the lists are read again they show what the last repair may have mended.
    !d.fields.contains_key(lists::READING) && !rows(d, repair).is_empty()
}

/// Runs `repair` from the open Package dialog.
pub(super) fn run(app: &mut DesignApp, repair: Repair) {
    let Some(d) = app.ui.dialog.as_ref().filter(|d| d.id == ID && enabled(d, repair)) else { return };
    let rows: Vec<Value> = rows(d, repair).into_iter().cloned().collect();
    let done = super::same_target(app, d).and_then(|()| match (repair, rows.first()) {
        (_, None) => Ok(Value::Null),
        (Repair::Update, _) => update(app, rows.iter().map(target).collect()),
        (Repair::Relink, Some(row)) => ask_for_file(app, target(row), None),
        (Repair::All, _) => repair_all(app),
        (Repair::Open, Some(row)) => open_document(app, &row["document"]),
    });
    if let Err(why) = done {
        say(app, &why);
    }
}

/// The parameters that name the link of `row` (of `package.inventory` or `links.list`) to the link commands.
fn target(row: &Value) -> Value {
    if row["story"].is_null() { json!({"asset": row["asset"]}) } else { json!({"story": row["story"]}) }
}

/// Says `text` in the status line, and in the Package dialog when it is open, whose lists are read again first.
fn say(app: &mut DesignApp, text: &str) {
    let Some(mut d) = app.ui.dialog.take_if(|d| d.id == ID) else {
        app.status_announced(text);
        return;
    };
    let text = super::read(app, &mut d).err().unwrap_or_else(|| text.to_owned());
    d.fields.insert("status".into(), json!(text));
    d.announce_status = true;
    app.ui.dialog = Some(d);
    app.status(text);
}

fn open_document(app: &mut DesignApp, index: &Value) -> Result<Value, String> {
    let opened = app.run("book.openDocument", json!({"index": index}))?;
    say(app, "");
    Ok(opened)
}

/// Runs `then` once it is agreed that updating `targets` replaces what was changed in the layout in the linked text
/// among them; at once when nothing was.
fn agree_to_update(
    app: &mut DesignApp,
    targets: &[Value],
    then: impl FnOnce(&mut DesignApp) -> Result<Value, String> + 'static,
) -> Result<Value, String> {
    let edited: Vec<String> = targets.iter().flat_map(|target| edited_linked_stories(app, target)).collect();
    if edited.is_empty() {
        return then(app);
    }
    let question = tr(app, "“{}” has been edited in this layout. Updating replaces those edits with the text from the file.");
    let question = question.replace("{}", &edited.join(", "));
    let (title, accept) = (tr(app, "Update Link"), tr(app, "Update"));
    app.ask_confirm(Bound::Document, &title, &question, &accept, None, |app, _| then(app).or_else(|why| failed(app, &why)))
}

/// A repair that failed after a question was answered.
fn failed(app: &mut DesignApp, why: &str) -> Result<Value, String> {
    say(app, why);
    Ok(Value::Null)
}

/// How many links `links.update` of `targets` read again, each its own undo step, and the first warning.
fn update_each(app: &mut DesignApp, targets: Vec<Value>) -> Result<(u64, Option<String>), String> {
    let (mut updated, mut warning) = (0, None);
    for target in targets {
        let done = run_update_links(app, target)?;
        updated += done["updated"].as_u64().unwrap_or(0);
        warning = warning.or_else(|| done["warnings"][0].as_str().map(str::to_owned));
    }
    Ok((updated, warning))
}

/// Update: the links `targets`.
fn update(app: &mut DesignApp, targets: Vec<Value>) -> Result<Value, String> {
    agree_to_update(app, &targets.clone(), move |app| {
        let (updated, warning) = update_each(app, targets)?;
        let text = updated_words(app, updated);
        say(app, &[Some(text), warning].into_iter().flatten().collect::<Vec<_>>().join(". "));
        Ok(json!({"updated": updated}))
    })
}

fn updated_words(app: &DesignApp, updated: u64) -> String {
    if updated == 1 { tr(app, "Updated 1 link") } else { tr(app, "Updated {n} links").replace("{n}", &updated.to_string()) }
}

/// Asks for the file of the missing link `link`, as Relink… does, and relinks the others found where it was. With
/// `asked`, the links a run of Repair All asked for already, the run goes on with the next; Cancel ends it.
fn ask_for_file(app: &mut DesignApp, link: Value, asked: Option<Vec<Value>>) -> Result<Value, String> {
    let start = app.relink_start_folder(link["asset"].as_u64());
    app.ask_open_at("relink", Bound::Document, start, move |app, path| {
        app.remember_relink_pick(&path);
        let mut params = with_path(&link, "path", path);
        if link["story"].is_null() {
            params["findOthers"] = json!(true);
        }
        match app.run("links.relink", params) {
            Ok(done) => {
                let text = relinked_status(&app.ui.language, &done);
                say(app, &text);
                match asked {
                    Some(mut asked) => {
                        asked.push(link);
                        ask_for_next(app, asked).or_else(|why| failed(app, &why))
                    }
                    None => Ok(done),
                }
            }
            Err(why) => failed(app, &why),
        }
    })
}

/// The links of the active document with status `status`, going by the files as they are now: `links.list` waits for
/// the check that goes on after a document was opened.
fn links_with(app: &mut DesignApp, status: &str) -> Result<Vec<Value>, String> {
    let st = app.session.active().ok_or("no document is open")?;
    let mut checks = std::mem::take(&mut app.package.checks);
    let file = st.path.as_deref().map(std::path::Path::new);
    let rows = list_document_links(&st.doc, &app.session.cache, file, &mut checks, &AtomicBool::new(false)).unwrap_or_default();
    app.package.checks = checks;
    Ok(rows.iter().filter(|row| row["status"] == status).map(target).collect())
}

/// Asks for the file of the first missing link that is not among `asked`.
fn ask_for_next(app: &mut DesignApp, asked: Vec<Value>) -> Result<Value, String> {
    match links_with(app, "missing")?.into_iter().find(|link| !asked.contains(link)) {
        Some(link) => ask_for_file(app, link, Some(asked)),
        None => Ok(Value::Null),
    }
}

/// `package.repairAll`: updates the modified links of the active document, relinks the missing ones that are found near
/// it, then asks for the file of each one still missing in turn.
pub(crate) fn repair_all(app: &mut DesignApp) -> Result<Value, String> {
    if app.session.active().is_none() {
        return Err("package.repairAll: no document is open".into());
    }
    if cfg!(target_arch = "wasm32") {
        return Err(tr(app, super::NEEDS_DESKTOP));
    }
    // One update of them all is one undo step.
    let modified = if links_with(app, "modified")?.is_empty() { Vec::new() } else { vec![json!({})] };
    agree_to_update(app, &modified.clone(), move |app| {
        let (updated, warning) = update_each(app, modified)?;
        let mut relinked = 0;
        let mut said = Vec::new();
        if updated > 0 {
            said.push(updated_words(app, updated));
            said.extend(warning);
        }
        if !links_with(app, "missing")?.is_empty() {
            let found = app.run("links.findMissing", json!({}))?;
            relinked = found["relinked"].as_array().map_or(0, Vec::len);
            said.push(tr(app, "Found {count} missing links near the document").replace("{count}", &relinked.to_string()));
        }
        let missing = links_with(app, "missing")?.len();
        if missing > 0 {
            said.push(tr(app, "{missing} still missing").replace("{missing}", &missing.to_string()));
        }
        if said.is_empty() {
            said.push(tr(app, "No link needs a repair"));
        }
        say(app, &said.join(". "));
        ask_for_next(app, Vec::new())?;
        Ok(json!({"updated": updated, "relinked": relinked, "missing": missing}))
    })
}
