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

/// The engine's refusal `error` as a sentence for the user, without the name of the command that refused.
pub(crate) fn refusal_text(error: &str) -> String {
    let said = error.strip_prefix("invalid parameters for `").and_then(|rest| rest.split_once("`: ")).map_or(error, |(_, said)| said);
    let mut rest = said.chars();
    let mut text: String = rest.next().into_iter().flat_map(char::to_uppercase).chain(rest).collect();
    if !text.ends_with(['.', '!', '?']) {
        text.push('.');
    }
    text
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
        Err(why) => return refuse(app, refusal_text(&why)),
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
    let mut text = match (loaded, groups, reused) {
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

/// Where [`note_panel`] saw the panel, and its layer.
pub(crate) fn noted_panel(ctx: &egui::Context) -> Option<(Rect, LayerId)> {
    ctx.data(|d| d.get_temp(panel_id()))
}

/// Whether the Swatches panel is at `at` in the main window, with nothing over it.
pub(crate) fn panel_at(app: &DesignApp, at: Pos2) -> bool {
    let Some(ctx) = &app.egui_ctx else { return false };
    let Some((rect, layer)) = noted_panel(ctx) else { return false };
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
        return refuse(app, refusal_text(&why));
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
        Err(why) => return refuse(app, refusal_text(&why)),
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

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;
    use crate::app::file_dialogs::testing::answer_with;
    use crate::dialogs::Dialog;
    use crate::panels::swatches::{RowKey, shown};
    use crate::{ImportRequest, Inbox, Services};

    fn app() -> DesignApp {
        let services = Services { inbox: Some(Inbox::default()), ..Default::default() };
        let mut app = DesignApp::new(designcraft_engine::Session::new(), services);
        app.run("file.new", json!({})).unwrap();
        app
    }

    /// "Red" at the top level; "Navy", "Mint" and a tint of "Mint" in the group "Kit"; "Teal" in "Rest".
    fn palette() -> DesignApp {
        let mut app = app();
        for (name, color) in [("Red", "#c03030"), ("Navy", "#203060"), ("Mint", "#40c090"), ("Teal", "#108080")] {
            app.run("swatch.create", json!({"name": name, "color": color})).unwrap();
        }
        app.run("swatch.create", json!({"name": "Pale", "base": "Mint", "tint": 0.5})).unwrap();
        app.run("swatch.newColorGroup", json!({"name": "Kit", "swatches": ["Navy", "Mint", "Pale"]})).unwrap();
        app.run("swatch.newColorGroup", json!({"name": "Rest", "swatches": ["Teal"]})).unwrap();
        app
    }

    fn in_group(group: Option<&str>, name: &str) -> RowKey {
        RowKey::Swatch { group: group.map(str::to_owned), name: name.to_owned() }
    }

    fn pick(app: &mut DesignApp, rows: Vec<RowKey>) {
        let (_, doc) = shown(app);
        app.ui.lists.swatches.of(doc).set(rows);
    }

    fn undo_steps(app: &DesignApp) -> usize {
        app.session.active().unwrap().history.undo.len()
    }

    fn said(app: &mut DesignApp) -> String {
        app.ui.status_announce.take().unwrap_or_default()
    }

    /// Load Swatches selects what it added under the names it has here, the last in front, and says what happened. A second
    /// load of the file and a damaged file change nothing, the selection included.
    #[test]
    fn loading_selects_what_came_and_a_load_that_adds_nothing_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("kit.ase").to_string_lossy().to_string();
        palette().run("swatch.save", json!({"path": file})).unwrap();
        let mut app = app();
        app.run("swatch.create", json!({"name": "Red", "color": "#c03030"})).unwrap();
        app.run("swatch.create", json!({"name": "Mint", "color": "#ffffff"})).unwrap();
        app.answer_dialogs(answer_with(Some(file.clone())));
        app.run("app.loadSwatches", json!({})).unwrap();
        app.settle_dialogs();
        let (_, doc) = shown(&app);
        let picked = app.ui.lists.swatches.keys_of(Some(doc)).to_vec();
        assert_eq!(picked, [in_group(Some("Kit"), "Navy"), in_group(Some("Kit"), "Mint 2"), in_group(Some("Rest"), "Teal")]);
        let first = said(&mut app);
        assert!(first.contains("kit.ase"), "{first}");

        let steps = undo_steps(&app);
        app.run("app.loadSwatches", json!({"path": file})).unwrap();
        let second = said(&mut app);
        assert!(second.contains("kit.ase") && second != first, "{second}");
        let bytes = std::fs::read(&file).unwrap();
        std::fs::write(&file, &bytes[..bytes.len() - 20]).unwrap();
        let refused = app.run("app.loadSwatches", json!({"path": file})).unwrap_err();
        assert_eq!((said(&mut app), &app.ui.status), (refused.clone(), &refused));
        assert!(!refused.contains("swatch.load"), "in words for the user: {refused}");
        assert_eq!(undo_steps(&app), steps);
        assert_eq!(app.ui.lists.swatches.keys_of(Some(doc)), picked);
    }

    /// Save Swatches writes the rows selected: a group whole, a swatch in its group, and all of them with nothing selected.
    /// A selection of which a file can hold nothing is refused before a name is asked for.
    #[test]
    fn saving_writes_the_selected_rows_and_refuses_ahead_of_the_dialog() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("out.ase").to_string_lossy().to_string();
        let mut app = palette();
        let asked = Rc::new(Cell::new(0));
        let (seen, mut answer) = (asked.clone(), answer_with(Some(file.clone())));
        app.answer_dialogs(move |request| {
            seen.set(seen.get() + 1);
            answer(request)
        });
        let kit = || RowKey::Group("Kit".into());
        let all = &[("Red", None), ("Navy", Some("Kit")), ("Mint", Some("Kit")), ("Teal", Some("Rest"))][..];
        for (rows, wanted) in [
            (vec![kit()], &all[1..3]),
            (vec![in_group(Some("Kit"), "Mint"), kit()], &all[1..3]),
            (vec![in_group(None, "Red"), in_group(Some("Kit"), "Mint"), in_group(Some("Kit"), "Pale")], &[all[0], all[2]][..]),
        ] {
            pick(&mut app, rows);
            app.run("app.saveSwatches", json!({})).unwrap();
            app.settle_dialogs();
            let read = app.run("swatch.read", json!({"path": file})).unwrap();
            let read: Vec<_> = read["swatches"].as_array().unwrap().iter().map(|w| (w["name"].as_str().unwrap(), w["group"].as_str())).collect();
            assert_eq!(read, wanted);
        }
        pick(&mut app, Vec::new());
        app.run("app.saveSwatches", json!({})).unwrap();
        app.settle_dialogs();
        let read = app.run("swatch.read", json!({"path": file})).unwrap();
        let names: Vec<&str> = read["swatches"].as_array().unwrap().iter().filter_map(|w| w["name"].as_str()).collect();
        assert!(all.iter().all(|(name, _)| names.contains(name)) && !names.contains(&"Pale"), "{names:?}");

        std::fs::remove_file(&file).unwrap();
        let before = asked.get();
        pick(&mut app, vec![in_group(Some("Kit"), "Pale")]);
        let refused = app.run("app.saveSwatches", json!({})).unwrap_err();
        app.settle_dialogs();
        assert_eq!((said(&mut app), asked.get()), (refused, before));
        assert!(!std::path::Path::new(&file).exists());
    }

    /// Only a new name of a swatch that was loaded counts as renamed, not that of an unnamed colour that came along, and a
    /// file's name is taken as it is.
    #[test]
    fn the_message_counts_renamed_swatches_and_keeps_the_files_name() {
        let result = |renamed: Value| json!({"added": 2, "names": ["Red 2", "Blue"], "renamed": renamed, "file": "{n} שלום.ase"});
        let plain = loaded_message("", &result(json!({})));
        assert_eq!(loaded_message("", &result(json!({"C=1": "C=1 2"}))), plain);
        assert_ne!(loaded_message("", &result(json!({"Red": "Red 2"}))), plain);
        assert!(plain.contains("\u{2068}{n} שלום.ase\u{2069}"), "{plain}");
    }

    fn deliver(app: &mut DesignApp, request: ImportRequest, bytes: &[u8]) {
        let file = ImportedFile { request, name: "kit.ase".into(), bytes: bytes.to_vec() };
        app.services.inbox.clone().unwrap().lock().unwrap().push(file);
        app.drain_inbox();
    }

    /// A file the browser delivers for Import Swatches opens the dialog over New Color Swatch, also with no document open.
    /// It never takes another dialog's place, and one whose document has closed meanwhile is let go.
    #[test]
    fn a_delivered_file_is_imported_for_what_asked() {
        let file = palette().run("swatch.save", json!({})).unwrap();
        let bytes = designcraft_engine::cmd::base64_decode(file["base64"].as_str().unwrap());
        let open = |app: &DesignApp| app.ui.dialog.as_ref().map(|d| d.id.clone());
        let importing = Some(import_swatches::ID.to_owned());

        let mut app = app();
        app.run("file.close", json!({})).unwrap();
        app.run("app.newColorSwatchDialog", json!({})).unwrap();
        let request = app.import_request(IMPORT);
        deliver(&mut app, request, &bytes);
        assert_eq!(open(&app), importing, "for the default swatches");

        let mut app = self::app();
        let request = app.import_request(IMPORT);
        app.ui.dialog = Some(Dialog::new("alert", json!({})));
        deliver(&mut app, request.clone(), &bytes);
        assert_eq!(open(&app).as_deref(), Some("alert"));
        assert!(!said(&mut app).is_empty());

        app.ui.dialog = None;
        app.run("file.new", json!({})).unwrap();
        deliver(&mut app, request.clone(), &bytes);
        assert_eq!((open(&app), app.session.active_index()), (importing, Some(0)), "in the document that asked");

        app.ui.dialog = None;
        app.run("file.close", json!({"index": 0})).unwrap();
        deliver(&mut app, request, &bytes);
        assert_eq!(open(&app), None);
        assert!(!said(&mut app).is_empty());
    }
}
