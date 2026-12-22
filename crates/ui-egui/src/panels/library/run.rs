//! Running what the Library panel's menus, buttons, keys and drags ask for. What happened is said in the status line, which
//! is also read aloud.

use designcraft_engine::cmd::library::LibrarySort;
use serde_json::{Value, json};

use super::state::{self, ItemView};
use super::{LibraryDrag, counted, key};
use crate::DesignApp;
use crate::app::file_dialogs::{Bound, with_path};
use crate::dialogs::library_forms;
use crate::i18n::tr;

/// The name the status line gives before an error.
const FEATURE: &str = "Library";

/// What an action of the panel does. Items are named by their ids; where no library is named, it is the one in front.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Run {
    /// Adds the selected objects; with Alt held their information is asked for first.
    Add,
    AddPage {
        page: usize,
        separate: bool,
    },
    AddFile,
    Place {
        library: u32,
        items: Vec<String>,
        /// The structure element they go into; 0 is the root.
        parent: Option<u64>,
    },
    Update(String),
    Information(String),
    /// Asks before it deletes.
    Delete(Vec<String>),
    Copy {
        from: u32,
        to: u32,
        items: Vec<String>,
        moves: bool,
    },
    Export(String),
    Sort(LibrarySort),
    View(ItemView),
    Subset,
    ShowAll,
    New,
    Open,
    Save(u32),
    /// Asks first when the library would be lost.
    Close(u32),
}

/// Runs what a button, a menu row or a drop chose. An error goes to the status line.
pub(crate) fn run(app: &mut DesignApp, ctx: &egui::Context, run: Run) {
    let done = match run {
        Run::Add => {
            let first = ctx.input(|i| i.modifiers.alt);
            let front = app.session.libraries.front().map(|library| library.handle);
            front.map_or(Ok(()), |library| add_selection(app, library, first))
        }
        Run::AddPage { page, separate } => add_page(app, page, separate),
        Run::AddFile => add_file(app),
        Run::Place { library, items, parent } => place(app, library, &items, parent),
        Run::Update(item) => update(app, &item),
        Run::Information(item) => library_forms::open_information(app, &item),
        Run::Delete(items) => library_forms::ask_delete(app, items),
        Run::Copy { from, to, items, moves } => copy(app, from, to, &items, moves),
        Run::Export(item) => export(app, &item),
        Run::Sort(sort) => app.run("library.setSort", json!({"sort": sort.key()})).map(drop),
        Run::View(view) => app.run("library.setView", json!({"view": view.id()})).map(drop),
        Run::Subset => library_forms::open_subset(app),
        Run::ShowAll => app.run("library.showSubset", json!({"filter": null})).map(drop),
        Run::New => new_library(app),
        Run::Open => open_library(app),
        Run::Save(library) => save(app, library, |_| {}),
        Run::Close(library) => close(app, library),
    };
    if let Err(e) = done {
        fail(app, e);
    }
}

/// An error of the panel, in the status line and read aloud.
pub(crate) fn fail(app: &mut DesignApp, error: String) {
    app.status_error(FEATURE, error);
    app.ui.status_announce = Some(app.ui.status.clone());
}

fn say(app: &mut DesignApp, text: &str, fill: &[(&str, &str)]) {
    let mut said = tr(&app.ui.language, text).to_owned();
    for (key, value) in fill {
        said = said.replace(key, value);
    }
    app.status_announced(said);
}

fn name_of(app: &DesignApp, library: u32) -> String {
    app.session.libraries.get(library).map(|library| library.name()).unwrap_or_default()
}

/// Selects the items `ids` of `library`, shows them and forgets what is selected in the other libraries.
pub(crate) fn select(app: &mut DesignApp, library: u32, ids: Vec<String>) {
    app.ui.library_tabs.of(library).reveal = ids.last().cloned();
    let list = app.ui.lists.library.of(key(library));
    list.set(ids);
    list.forget_others();
}

/// The ids in a command's answer.
fn ids(answer: &Value) -> Vec<String> {
    answer.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// A count in a command's answer.
fn number(answer: &Value) -> usize {
    answer.as_u64().and_then(|count| usize::try_from(count).ok()).unwrap_or_default()
}

/// Adds the selected objects to `library` as one item; with `ask` the user first gives its name, type and description.
pub(crate) fn add_selection(app: &mut DesignApp, library: u32, ask: bool) -> Result<(), String> {
    if ask {
        return library_forms::open_new_item(app, library);
    }
    add(app, json!({"library": library}))
}

/// `library.add` with `params`: the new item is selected and shown.
pub(crate) fn add(app: &mut DesignApp, params: Value) -> Result<(), String> {
    let added = app.run("library.add", params)?;
    show_added(app, &added);
    Ok(())
}

/// `library.addFile` with `params`.
pub(super) fn add_snippet(app: &mut DesignApp, params: Value) -> Result<(), String> {
    let added = app.run("library.addFile", params)?;
    show_added(app, &added);
    Ok(())
}

/// Selects the item that the answer `added` names and says what came into which library.
fn show_added(app: &mut DesignApp, added: &Value) {
    let library = added["library"].as_u64().and_then(|library| u32::try_from(library).ok()).unwrap_or_default();
    let id = added["id"].as_str().unwrap_or_default().to_owned();
    let item = app.session.libraries.get(library).and_then(|library| library.items.iter().find(|item| item.id == id));
    let name = item.map(|item| item.name.clone()).unwrap_or_default();
    select(app, library, vec![id]);
    warned(app, added, "Added {name} to {library}", &[("{name}", &name), ("{library}", &name_of(app, library))]);
}

/// Says `text`, with the warnings of `answer` after it.
fn warned(app: &mut DesignApp, answer: &Value, text: &str, fill: &[(&str, &str)]) {
    say(app, text, fill);
    add_warnings(app, answer);
}

/// Adds the warnings of `answer` to what the status line says.
fn add_warnings(app: &mut DesignApp, answer: &Value) {
    let warnings = answer["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str);
    let warnings: Vec<&str> = warnings.map(|warning| tr(&app.ui.language, warning)).collect();
    if !warnings.is_empty() {
        let said = format!("{}. {}", app.ui.status, warnings.join("; "));
        app.status_announced(said);
    }
}

fn add_page(app: &mut DesignApp, page: usize, separate: bool) -> Result<(), String> {
    let name = app.session.active().map(|st| st.doc.page_name(page)).unwrap_or_default();
    let added = app.run("library.addPage", json!({"page": page, "separate": separate}))?;
    let ids = ids(&added["ids"]);
    if ids.is_empty() {
        say(app, "Page {n} has no objects", &[("{n}", &name)]);
        return Ok(());
    }
    let count = ids.len();
    let library = added["library"].as_u64().and_then(|library| u32::try_from(library).ok()).unwrap_or_default();
    select(app, library, ids);
    let said = counted(&app.ui.language, count, "Added 1 item to {library}", "Added {n} items to {library}");
    app.status_announced(said.replace("{library}", &name_of(app, library)));
    add_warnings(app, &added);
    Ok(())
}

fn add_file(app: &mut DesignApp) -> Result<(), String> {
    if super::in_browser(app) {
        app.request_files(super::SNIPPET_PURPOSE);
        return Ok(());
    }
    let library = app.session.libraries.front().map(|library| library.handle);
    app.ask_open(super::SNIPPET_PURPOSE, Bound::App, move |app, path| {
        if let Err(e) = add_snippet(app, with_path(&json!({"library": library}), "path", path)) {
            fail(app, e);
        }
        Ok(Value::Null)
    })
    .map(drop)
}

/// Places the items where they were, on the spread in view.
fn place(app: &mut DesignApp, library: u32, items: &[String], parent: Option<u64>) -> Result<(), String> {
    let mut params = json!({"library": library, "items": items, "spread": crate::canvas::current_spread(app)});
    if let Some(parent) = parent {
        params["parent"] = json!(parent);
    }
    placed(app, params)
}

/// `library.place` with `params`, and what the status line says of it.
pub(super) fn placed(app: &mut DesignApp, params: Value) -> Result<(), String> {
    let placed = app.run("library.place", params)?;
    let mut said = vec![counted(&app.ui.language, number(&placed["items"]), "Placed 1 object", "Placed {n} objects")];
    if placed["pasteboard"].as_u64().is_some_and(|outside| outside > 0) {
        said.push(tr(&app.ui.language, "Placed on the pasteboard").to_owned());
    }
    let fonts: Vec<&str> = placed["missingFonts"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if !fonts.is_empty() {
        said.push(tr(&app.ui.language, "Missing fonts: {names}").replace("{names}", &fonts.join(", ")));
    }
    let actions = number(&placed["droppedActions"]);
    if actions > 0 {
        let note = tr(&app.ui.language, "{n} button actions left out: their targets were not copied");
        said.push(note.replace("{n}", &actions.to_string()));
    }
    app.status_announced(said.join(". "));
    add_warnings(app, &placed);
    Ok(())
}

/// Places what was dropped on the canvas with its middle at `at` on `spread`; `size` is its size.
pub(crate) fn place_dropped(app: &mut DesignApp, drag: &LibraryDrag, spread: &Value, at: (f64, f64), size: (f64, f64)) {
    let params = json!({
        "library": drag.library,
        "items": drag.items,
        "spread": spread,
        "x": at.0 - size.0 / 2.0,
        "y": at.1 - size.1 / 2.0,
    });
    if let Err(e) = placed(app, params) {
        fail(app, e);
    }
}

/// Places what was dropped on a structure element.
pub(crate) fn place_into(app: &mut DesignApp, drag: &LibraryDrag, parent: u64) {
    if let Err(e) = place(app, drag.library, &drag.items, Some(parent)) {
        fail(app, e);
    }
}

fn update(app: &mut DesignApp, item: &str) -> Result<(), String> {
    let updated = app.run("library.update", json!({"item": item}))?;
    let library = app.session.libraries.front();
    let name = library.and_then(|library| library.items.iter().find(|found| found.id == item)).map(|item| item.name.clone()).unwrap_or_default();
    warned(app, &updated, "Updated {name}", &[("{name}", &name)]);
    Ok(())
}

fn copy(app: &mut DesignApp, from: u32, to: u32, items: &[String], moves: bool) -> Result<(), String> {
    let copied = app.run("library.copy", json!({"from": from, "to": to, "items": items, "move": moves}))?;
    let count = copied["copied"].as_array().map_or(0, Vec::len);
    let (one, many) =
        if moves { ("Moved 1 item to {name}", "Moved {n} items to {name}") } else { ("Copied 1 item to {name}", "Copied {n} items to {name}") };
    let said = counted(&app.ui.language, count, one, many).replace("{name}", &name_of(app, to));
    app.status_announced(said);
    Ok(())
}

/// Deletes the items the user was asked about.
pub(crate) fn delete(app: &mut DesignApp, library: u32, items: &[String]) -> Result<(), String> {
    let removed = app.run("library.remove", json!({"library": library, "items": items}))?;
    let said = counted(&app.ui.language, number(&removed["removed"]), "Deleted 1 item from {library}", "Deleted {n} items from {library}");
    app.status_announced(said.replace("{library}", &name_of(app, library)));
    Ok(())
}

/// Asks where to save the item and writes it there as a snippet file.
fn export(app: &mut DesignApp, item: &str) -> Result<(), String> {
    let library = app.session.libraries.front().ok_or("no library open")?;
    let (handle, found) = (library.handle, library.items.iter().find(|found| found.id == item).ok_or("the item is gone")?);
    let suggested = format!("{}.{}", file_name(&found.name), designcraft_engine::cmd::SNIPPET_EXTENSION);
    let target = json!({"library": handle, "item": item});
    app.ask_save(&suggested, Bound::App, move |app, path| {
        let written = if app.services.download.is_some() {
            app.run("library.exportItem", target).and_then(|written| {
                let bytes = designcraft_engine::cmd::base64_decode(written["base64"].as_str().unwrap_or_default());
                write(app, &path, &bytes).map(|()| written)
            })
        } else {
            app.run("library.exportItem", with_path(&target, "path", path.clone()))
        };
        match written {
            Ok(written) => {
                let file = std::path::Path::new(&path).file_name().map_or_else(|| path.clone(), |name| name.to_string_lossy().into_owned());
                let count = written["items"].as_u64().unwrap_or_default().to_string();
                warned(app, &written, "Saved snippet {name} ({n} objects)", &[("{n}", &count), ("{name}", &file)]);
            }
            Err(e) => fail(app, e),
        }
        Ok(Value::Null)
    })
    .map(drop)
}

/// `name` without what a file name can't have.
fn file_name(name: &str) -> String {
    let safe: String = name.chars().map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { '-' } else { c }).collect();
    let safe = safe.trim().trim_end_matches('.');
    if safe.is_empty() { "Item".into() } else { safe.chars().take(120).collect() }
}

fn write(app: &mut DesignApp, path: &str, bytes: &[u8]) -> Result<(), String> {
    app.services.write.as_mut().ok_or("no writer")?(path, bytes)
}

/// Brings the Library panel into view.
pub(crate) fn show_panel(app: &mut DesignApp) {
    if let Err(e) = app.run("window.panel.activate", json!({"panel": "library"})) {
        log::warn!("the Library panel: {e}");
    }
}

/// File › New Library…: asks for its file, or makes one in memory where files are downloads.
pub(crate) fn new_library(app: &mut DesignApp) -> Result<(), String> {
    if app.services.download.is_some() {
        app.run("library.new", json!({}))?;
        show_panel(app);
        return Ok(());
    }
    app.ask_save("Library.dclib", Bound::App, |app, path| {
        match app.run("library.new", json!({"path": path})) {
            Ok(_) => show_panel(app),
            Err(e) => fail(app, e),
        }
        Ok(Value::Null)
    })
    .map(drop)
}

/// Open Library…: asks for a file and opens it.
pub(crate) fn open_library(app: &mut DesignApp) -> Result<(), String> {
    if super::in_browser(app) {
        app.request_files(super::LIBRARY_PURPOSE);
        return Ok(());
    }
    app.ask_open(super::LIBRARY_PURPOSE, Bound::App, |app, path| app.open_library_file(json!({"path": path}), &path)).map(drop)
}

/// Saves a library that is in memory only: its text as a download, or in a file the user picks, which it has from then
/// on. `then` runs once it is saved.
pub(crate) fn save(app: &mut DesignApp, library: u32, then: impl FnOnce(&mut DesignApp) + 'static) -> Result<(), String> {
    let name = format!("{}.dclib", file_name(&name_of(app, library)));
    app.ask_save(&name, Bound::App, move |app, path| {
        match save_to(app, library, &path) {
            Ok(()) => {
                say(app, "Saved {name}", &[("{name}", &name_of(app, library))]);
                then(app);
            }
            Err(e) => fail(app, e),
        }
        Ok(Value::Null)
    })
    .map(drop)
}

fn save_to(app: &mut DesignApp, library: u32, path: &str) -> Result<(), String> {
    if app.services.download.is_some() {
        let text = app.session.execute("library.json", &json!({"library": library})).map_err(|e| e.to_string())?;
        write(app, path, text["json"].as_str().unwrap_or_default().as_bytes())?;
        return app.run("library.save", json!({"library": library})).map(drop);
    }
    let before = app.session.libraries.get(library).map(|library| state::view_of(&app.ui.library_views, &app.ui.library_tabs, library));
    app.run("library.save", json!({"library": library, "path": path}))?;
    // The view goes with the library to its file.
    if let Some((before, library)) = before.zip(app.session.libraries.get(library)) {
        state::set_view(&mut app.ui, library, before.view);
        state::set_sort(&mut app.ui, library, before.sort());
    }
    Ok(())
}

/// Closes `library`, asking first when what is in it would be lost.
pub(crate) fn close(app: &mut DesignApp, library: u32) -> Result<(), String> {
    let kept_nowhere = |library: &designcraft_engine::cmd::library::Library| {
        // A download is a copy the user has: only what came after it would be lost.
        library.path.is_none() && if app.services.download.is_some() { library.unsaved } else { !library.items.is_empty() }
    };
    if app.session.libraries.get(library).is_some_and(kept_nowhere) {
        return library_forms::ask_close(app, library);
    }
    close_now(app, library)
}

pub(crate) fn close_now(app: &mut DesignApp, library: u32) -> Result<(), String> {
    let name = name_of(app, library);
    app.run("library.close", json!({"library": library}))?;
    say(app, "Closed {name}", &[("{name}", &name)]);
    Ok(())
}

impl DesignApp {
    /// Opens the library file `file` with the `library.open` parameters `params` and shows the Library panel. A file that
    /// can't be opened gets an alert, as a document does.
    pub(crate) fn open_library_file(&mut self, params: Value, file: &str) -> Result<Value, String> {
        let name = std::path::Path::new(file).file_name().map_or_else(|| file.to_owned(), |name| name.to_string_lossy().into_owned());
        let opened = self.open_named_file("library.open", params, name)?;
        show_panel(self);
        if let Some(library) = opened["library"].as_u64().and_then(|library| u32::try_from(library).ok()) {
            let name = name_of(self, library);
            if opened["reloaded"] == true {
                say(self, "{name} was read again: its file had changed", &[("{name}", &name)]);
            } else if opened["readOnly"] == true {
                let text = super::read_only(&name, &self.ui.language);
                self.status_announced(text);
            }
        }
        Ok(opened)
    }
}
