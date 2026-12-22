//! Swatch files in the window: Load Swatches, Import Swatches and Save Swatches.

use std::collections::HashSet;
use std::sync::Arc;

use egui::{Id, LayerId, Pos2, Rect, Ui};
use serde_json::{Value, json};

use super::file_dialogs::Bound;
use crate::dialogs::{import_swatches, swatch_forms};
use crate::i18n::tr;
use crate::panels::swatches::{counted, present_loaded, selected_names};
use crate::{DesignApp, ImportedFile};

/// What the file chooser is asked for by Load Swatches and by Import Swatches.
const LOAD: &str = "swatches";
const IMPORT: &str = "importSwatches";

/// Where swatches are read from: a file, or the bytes of one the browser handed over.
#[derive(Clone, Debug)]
pub(crate) enum FileSource {
    Path(String),
    Bytes { name: String, base64: Arc<str> },
}

impl FileSource {
    /// The parameters that name this source in `swatch.read` and `swatch.load`.
    pub(crate) fn params(&self) -> Value {
        match self {
            FileSource::Path(path) => json!({"path": path}),
            FileSource::Bytes { name, base64 } => json!({"base64": &**base64, "name": name}),
        }
    }

    pub(crate) fn from_bytes(name: String, bytes: &[u8]) -> Self {
        FileSource::Bytes { name, base64: designcraft_engine::cmd::base64_encode(bytes).into() }
    }
}

/// A refusal goes to the status line and the live region.
fn refuse<T>(app: &mut DesignApp, why: String) -> Result<T, String> {
    app.status_announced(why.clone());
    Err(why)
}

// ---------- load ----------

/// `app.loadSwatches {path?}`: every swatch and colour group of a file, chosen in a dialog without a path.
pub(crate) fn load(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    if let Some(path) = p.get("path").and_then(Value::as_str) {
        return load_swatches(app, &FileSource::Path(path.to_owned()));
    }
    if let Err(why) = designcraft_engine::cmd::has_doc(&app.session) {
        return refuse(app, why);
    }
    let request = app.import_request(LOAD);
    if let Some(open) = app.services.open_async.as_mut() {
        open(request);
        return Ok(Value::Null);
    }
    app.ask_open(LOAD, Bound::Document, |app, path| load_swatches(app, &FileSource::Path(path)))
}

/// `swatch.load` of all that `source` holds: what came is selected in the panel, and the status line and live region say
/// what happened.
pub(crate) fn load_swatches(app: &mut DesignApp, source: &FileSource) -> Result<Value, String> {
    let done = match app.run("swatch.load", source.params()) {
        Ok(done) => done,
        Err(why) => return refuse(app, why),
    };
    let (names, groups) = (texts(&done, "names"), texts(&done, "groups"));
    if !names.is_empty() || !groups.is_empty() {
        present_loaded(app, &names, &groups);
    }
    let said = loaded_message(&app.ui.language, &done);
    app.status_announced(said);
    Ok(done)
}

fn list<'v>(result: &'v Value, key: &str) -> &'v [Value] {
    result[key].as_array().map(Vec::as_slice).unwrap_or_default()
}

fn texts(result: &Value, key: &str) -> Vec<String> {
    list(result, key).iter().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// How many entries a result's `skipped` has whose reason `test` takes.
fn skipped(result: &Value, test: impl Fn(&str) -> bool) -> usize {
    list(result, "skipped").iter().filter(|s| test(s["reason"].as_str().unwrap_or_default())).count()
}

/// What a `swatch.load` did, for the status line and the live region: how many swatches came, how many of the file's were
/// there already or got another name, and what the file holds that can't be read.
pub(crate) fn loaded_message(lang: &str, result: &Value) -> String {
    let count = |key: &str| result[key].as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
    let (loaded, reused, groups) = (count("added") + count("replaced"), count("reused"), list(result, "groups").len());
    let head = match (loaded, groups, reused) {
        (0, 0, 0) => tr(lang, "There are no swatches to load in {file}").to_owned(),
        (0, 0, _) => counted(
            lang,
            "Nothing new in {file}: its swatch is already in this document",
            "Nothing new in {file}: all {n} swatches are already in this document",
            reused,
        ),
        (0, _, _) => counted(lang, "Loaded 1 color group from {file}", "Loaded {n} color groups from {file}", groups),
        _ => counted(lang, "Loaded 1 swatch from {file}", "Loaded {n} swatches from {file}", loaded),
    };
    let mut text = head;
    if loaded + groups > 0 {
        // An unnamed colour that came along can have a new name too, and isn't among the swatches loaded.
        let names: HashSet<&str> = list(result, "names").iter().filter_map(Value::as_str).collect();
        let to = result["renamed"].as_object().into_iter().flat_map(|renamed| renamed.values()).filter_map(Value::as_str);
        let renamed = to.filter(|name| names.contains(name)).count();
        for (n, part) in [(reused, ", {n} already there"), (renamed, ", {n} renamed")] {
            if n > 0 {
                text.push_str(&tr(lang, part).replace("{n}", &n.to_string()));
            }
        }
    }
    // After the numbers: a file's name may hold "{n}".
    let mut text = match result["file"].as_str().unwrap_or_default() {
        "" => text.replace("{file}", tr(lang, "the file")),
        file => text.replace("{file}", &crate::rtl::isolate(file)),
    };
    text.push('.');

    let (model, value) = ("unsupported color model", "invalid color value");
    let mut add = |n: usize, one: &str, many: &str| {
        if n > 0 {
            text.push(' ');
            text.push_str(&counted(lang, one, many, n));
        }
    };
    add(
        skipped(result, |why| why == model),
        "1 color uses a model DesignCraft can't read and was skipped.",
        "{n} colors use a model DesignCraft can't read and were skipped.",
    );
    add(
        skipped(result, |why| why == value),
        "1 color has values that can't be read and was skipped.",
        "{n} colors have values that can't be read and were skipped.",
    );
    add(
        skipped(result, |why| why != model && why != value),
        "1 swatch can't be read and was skipped.",
        "{n} swatches can't be read and were skipped.",
    );
    for warning in list(result, "warnings").iter().filter_map(Value::as_str).filter(|w| !w.is_empty()) {
        text.push(' ');
        text.push_str(warning);
    }
    text
}

// ---------- import ----------

/// Asks for a file and opens Import Swatches on it; Cancel changes nothing. For the document shown, or with none open for
/// the default swatches while New Color Swatch is open on them.
pub(crate) fn choose_import(app: &mut DesignApp) -> Result<Value, String> {
    let from_new_swatch = app.ui.dialog.as_ref().is_some_and(|d| d.id == swatch_forms::NEW_ID);
    if !from_new_swatch && let Err(why) = designcraft_engine::cmd::has_doc(&app.session) {
        return refuse(app, why);
    }
    let request = app.import_request(IMPORT);
    let asked = request.target;
    if let Some(open) = app.services.open_async.as_mut() {
        open(request);
        return Ok(Value::Null);
    }
    app.ask_open(IMPORT, Bound::Document, move |app, path| import_into(app, asked, FileSource::Path(path)))
}

/// Opens Import Swatches on `source` for `asked`: the document active, or with none open the default swatches.
fn import_into(app: &mut DesignApp, asked: Option<u64>, source: FileSource) -> Result<Value, String> {
    if app.session.active().map(|d| d.uid) != asked {
        let why = tr(&app.ui.language, "Import cancelled: another document is open now; choose the file again").to_owned();
        return refuse(app, why);
    }
    import_swatches::open(app, source).or_else(|why| refuse(app, why))
}

/// Whether the browser delivers `purpose` files to [`delivered`].
pub(crate) fn takes_delivery(purpose: &str) -> bool {
    matches!(purpose, LOAD | IMPORT)
}

/// A file chosen in the browser for Load Swatches or Import Swatches. It goes to the document it was asked for, made
/// active again if the user moved to another meanwhile.
pub(crate) fn delivered(app: &mut DesignApp, file: ImportedFile) {
    let ImportedFile { request, name, bytes } = file;
    let importing = request.purpose == IMPORT;
    // Import Swatches keeps the New Color Swatch it was asked from and brings it back.
    let own = |d: &crate::dialogs::Dialog| importing && d.id == swatch_forms::NEW_ID && d.document.map(|(uid, _)| uid) == request.target;
    if app.ui.dialog.as_ref().is_some_and(|d| !own(d)) {
        let text = tr(&app.ui.language, "{name}: import cancelled while a dialog is open; choose the file again");
        return app.status_announced(text.replace("{name}", &crate::rtl::isolate(&name)));
    }
    let for_defaults = importing && request.target.is_none();
    if !for_defaults && app.session.active().map(|d| d.uid) != request.target && app.activate_import_target(&request).is_err() {
        // The status line has the reason.
        return app.status_announced(app.ui.status.clone());
    }
    let source = FileSource::from_bytes(name, &bytes);
    // Both say what they did and why they refuse.
    let _ = if importing { import_into(app, request.target, source) } else { load_swatches(app, &source) };
}

// ---------- drops ----------

fn panel_id() -> Id {
    Id::unique("swatches-panel-area")
}

/// Keeps where the Swatches panel `ui` is drawn in the main window, for files dropped on it.
pub(crate) fn note_panel(ui: &Ui) {
    let measuring = ui.is_sizing_pass() || craft_ui_widgets::runtime::measure::active(ui.ctx());
    if !measuring && ui.ctx().viewport_id() == egui::ViewportId::ROOT {
        let area = (ui.max_rect().intersect(ui.clip_rect()), ui.layer_id());
        ui.data_mut(|d| d.insert_temp(panel_id(), area));
    }
}

/// Forgets it ahead of each frame, so a panel that isn't drawn any more takes no drops.
pub(crate) fn forget_panel(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove::<(Rect, LayerId)>(panel_id()));
}

/// Whether the Swatches panel is at `at` in the main window, with nothing over it.
pub(crate) fn panel_at(app: &DesignApp, at: Pos2) -> bool {
    let Some(ctx) = &app.egui_ctx else { return false };
    let Some((rect, layer)) = ctx.data(|d| d.get_temp::<(Rect, LayerId)>(panel_id())) else { return false };
    rect.contains(at) && ctx.layer_id_at(at).is_none_or(|top| top == layer)
}

/// A document file dropped on the Swatches panel: Import Swatches opens on it.
pub(crate) fn import_dropped(app: &mut DesignApp, path: String) {
    let asked = app.session.active().map(|d| d.uid);
    // It says why it refuses.
    let _ = import_into(app, asked, FileSource::Path(path));
}

// ---------- save ----------

/// `app.saveSwatches {path?}`: the swatches and colour groups selected in the panel, or all when none is, as a swatch
/// exchange file; without a path a dialog asks where.
pub(crate) fn save(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    if let Err(why) = designcraft_engine::cmd::has_doc(&app.session) {
        return refuse(app, why);
    }
    let (names, groups) = selected_names(app);
    let all = names.is_empty() && groups.is_empty();
    let what = if all { json!({}) } else { json!({"names": names, "groups": groups}) };
    if let Some(path) = p.get("path").and_then(Value::as_str) {
        return save_to(app, path, what);
    }
    // With nothing a file can hold, it says so before asking for a name.
    if let Err(why) = app.run("swatch.save", what.clone()) {
        return refuse(app, why);
    }
    let title = all.then(|| tr(&app.ui.language, "Save all swatches").to_owned());
    app.ask_save_titled("Swatches.ase", title.as_deref(), Bound::Document, move |app, path| save_to(app, &path, what))
}

fn save_to(app: &mut DesignApp, path: &str, mut what: Value) -> Result<Value, String> {
    // A browser downloads the bytes; elsewhere the engine writes the file.
    let download = app.services.download.is_some();
    if !download {
        what["path"] = json!(path);
    }
    let mut done = match app.run("swatch.save", what) {
        Ok(done) => done,
        Err(why) => return refuse(app, why),
    };
    if download {
        let bytes = designcraft_engine::cmd::base64_decode(done["base64"].as_str().unwrap_or_default());
        let written = match app.services.write.as_mut() {
            Some(write) => write(path, &bytes),
            None => Err("no writer".into()),
        };
        if let Err(why) = written {
            return refuse(app, why);
        }
        done = json!({"path": path, "bytes": bytes.len(), "saved": done["saved"], "groups": done["groups"], "skipped": done["skipped"]});
    }
    let said = saved_message(&app.ui.language, &done);
    app.status_announced(said);
    Ok(done)
}

/// What a `swatch.save` did: how many swatches the file has, and which of those asked for it doesn't.
fn saved_message(lang: &str, result: &Value) -> String {
    let saved = result["saved"].as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
    let path = result["path"].as_str().unwrap_or_default();
    let file = std::path::Path::new(path).file_name().map_or_else(|| path.to_owned(), |n| n.to_string_lossy().into_owned());
    let mut text = counted(lang, "Saved 1 swatch to {file}.", "Saved {n} swatches to {file}.", saved).replace("{file}", &crate::rtl::isolate(&file));
    // The others were deleted or renamed while the dialog was open.
    let unfit = |why: &str| why.contains("can't be stored");
    let parts = [
        (
            skipped(result, unfit),
            "1 swatch wasn't saved: tints and gradients can't be stored in a swatch exchange file.",
            "{n} swatches weren't saved: tints and gradients can't be stored in a swatch exchange file.",
        ),
        (
            skipped(result, |why| !unfit(why)),
            "1 item wasn't saved: it is no longer in the document.",
            "{n} items weren't saved: they are no longer in the document.",
        ),
    ];
    for (n, one, many) in parts {
        if n > 0 {
            text.push(' ');
            text.push_str(&counted(lang, one, many, n));
        }
    }
    text
}
