//! The window's own library commands: what a tab shows, the dialogs and the ways to a file. Items are changed by the
//! engine's `library.*` commands.

use designcraft_engine::cmd::library::{Library, LibrarySort};
use serde_json::{Value, json};

use super::run;
use super::state::{self, ItemView, read_filters, view_of};
use super::{key, menu};
use crate::DesignApp;
use crate::dialogs::library_forms;

/// Whether the command `id` can run; `None` for one that isn't of the panel.
pub(crate) fn available(app: &DesignApp, id: &str) -> Option<bool> {
    let front = app.session.libraries.front();
    Some(match id {
        "library.newDialog" | "library.openDialog" => true,
        "library.show" | "library.setView" | "library.setSort" | "library.showSubset" => front.is_some(),
        "library.showInfo" => front.is_some_and(|library| !library.read_only && picked(app, library).len() == 1),
        "library.confirmDelete" => front.is_some_and(|library| !library.read_only && !picked(app, library).is_empty()),
        _ => return None,
    })
}

/// The items selected in `library`.
fn picked<'a>(app: &'a DesignApp, library: &Library) -> &'a [String] {
    app.ui.lists.library.keys_of(Some(key(library.handle)))
}

/// Runs the window command `id`; `None` for one that isn't of the panel.
pub(crate) fn run_command(app: &mut DesignApp, id: &str, p: &Value) -> Option<Result<Value, String>> {
    Some(match id {
        "library.newDialog" => run::new_library(app).map(|()| Value::Null),
        "library.openDialog" => run::open_library(app).map(|()| Value::Null),
        "library.show" => show(app, p),
        "library.setView" => set_view(app, p),
        "library.setSort" => set_sort(app, p),
        "library.showSubset" => show_subset(app, p),
        "library.showInfo" => show_info(app, p),
        "library.confirmDelete" => confirm_delete(app, p),
        _ => return None,
    })
}

/// Refuses parameters of `p` that `known` doesn't list.
fn check(id: &str, p: &Value, known: &[&str]) -> Result<(), String> {
    match p {
        Value::Null => Ok(()),
        Value::Object(given) => match given.keys().find(|key| !known.contains(&key.as_str())) {
            Some(key) => Err(format!("{id}: unknown parameter `{key}`; the command takes: {}", known.join(", "))),
            None => Ok(()),
        },
        _ => Err(format!("{id}: the parameters must be an object")),
    }
}

/// The library `library` names, else the one in front.
fn library<'a>(app: &'a DesignApp, id: &str, p: &Value) -> Result<&'a Library, String> {
    match p.get("library").filter(|v| !v.is_null()) {
        None => app.session.libraries.front().ok_or_else(|| format!("{id}: no library open")),
        Some(handle) => {
            let open = handle.as_u64().and_then(|handle| u32::try_from(handle).ok()).and_then(|handle| app.session.libraries.get(handle));
            open.ok_or_else(|| format!("{id}: no open library {handle}"))
        }
    }
}

/// `library.show`: the Library panel with the library in front.
fn show(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    const ID: &str = "library.show";
    check(ID, p, &["library"])?;
    let handle = library(app, ID, p)?.handle;
    app.run("library.activate", json!({"library": handle}))?;
    run::show_panel(app);
    Ok(json!({"library": handle}))
}

fn set_view(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    const ID: &str = "library.setView";
    check(ID, p, &["library", "view"])?;
    let view = p.get("view").and_then(Value::as_str).and_then(ItemView::parse);
    let view = view.ok_or_else(|| format!("{ID}: `view` must be thumbnail, large or list"))?;
    let library = library(app, ID, p)?.clone();
    let before = app.ui.lists.library.keys_of(Some(key(library.handle))).last().cloned();
    state::set_view(&mut app.ui, &library, view);
    // What is selected stays in sight.
    app.ui.library_tabs.of(library.handle).reveal = before;
    Ok(json!({"library": library.handle, "view": view.id()}))
}

fn set_sort(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    const ID: &str = "library.setSort";
    check(ID, p, &["library", "sort"])?;
    let sort = p.get("sort").and_then(Value::as_str).and_then(LibrarySort::from_key);
    let sort = sort.ok_or_else(|| format!("{ID}: `sort` must be custom, name, newest, oldest or type"))?;
    let library = library(app, ID, p)?.clone();
    state::set_sort(&mut app.ui, &library, sort);
    let said = crate::i18n::tr(&app.ui.language, "Sorted by {name}").replace("{name}", &menu::sort_name(sort, &app.ui.language));
    app.status_announced(said);
    Ok(json!({"library": library.handle, "sort": sort.key()}))
}

/// `library.showSubset`: the dialog without a filter, else the items the filter finds. Null shows all.
fn show_subset(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    const ID: &str = "library.showSubset";
    check(ID, p, &["library", "filter", "shown"])?;
    let Some(filter) = p.get("filter") else {
        return library_forms::open_subset(app).map(|()| Value::Null);
    };
    let within = match p.get("shown").filter(|v| !v.is_null()) {
        None => false,
        Some(within) => within.as_bool().ok_or_else(|| format!("{ID}: `shown` must be true or false"))?,
    };
    let filters = read_filters(filter).map_err(|e| format!("{ID}: {e}"))?;
    let library = library(app, ID, p)?;
    let (handle, sort) = (library.handle, view_of(&app.ui.library_views, &app.ui.library_tabs, library).sort());
    let tab = app.ui.library_tabs.of(handle);
    if !within || filters.is_empty() {
        tab.filters.clear();
    }
    tab.filters.extend(filters);
    let Some(library) = app.session.libraries.get(handle) else { return Ok(Value::Null) };
    let shown = state::shown(tab, library, sort);
    let (count, total, all) = (shown.places.len(), library.items.len(), tab.filters.is_empty());
    app.ui.lists.library.of(key(handle)).settle(|id| shown.index.contains_key(id));
    let said = crate::i18n::tr(&app.ui.language, if all { "All {m} items show" } else { "{n} of {m} items" });
    app.status_announced(said.replace("{n}", &count.to_string()).replace("{m}", &total.to_string()));
    Ok(json!({"library": handle, "shown": count, "total": total}))
}

/// The items `p` names in `key`, else those selected, of the library in front.
fn items(app: &DesignApp, id: &str, p: &Value, name: &str) -> Result<Vec<String>, String> {
    let library = app.session.libraries.front().ok_or_else(|| format!("{id}: no library open"))?;
    let given = match p.get(name).filter(|v| !v.is_null()) {
        None => picked(app, library).to_vec(),
        Some(Value::String(item)) => vec![item.clone()],
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(str::to_owned))
            .collect::<Option<_>>()
            .ok_or_else(|| format!("{id}: `{name}` must have item ids"))?,
        Some(_) => return Err(format!("{id}: `{name}` must have item ids")),
    };
    match given.iter().find(|item| !library.items.iter().any(|found| found.id == **item)) {
        Some(item) => Err(format!("{id}: no item {item} in {}", library.name())),
        None => Ok(given),
    }
}

fn show_info(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    const ID: &str = "library.showInfo";
    check(ID, p, &["item"])?;
    match items(app, ID, p, "item")?.as_slice() {
        [item] => library_forms::open_information(app, item).map(|()| Value::Null),
        _ => Err(crate::i18n::tr(&app.ui.language, menu::ONE_ITEM).to_owned()),
    }
}

fn confirm_delete(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    const ID: &str = "library.confirmDelete";
    check(ID, p, &["items"])?;
    let items = items(app, ID, p, "items")?;
    library_forms::ask_delete(app, items).map(|()| Value::Null)
}

/// The Window menu's rows for the open libraries: each shows the panel with its library in front.
pub(crate) fn window_items(app: &DesignApp) -> Vec<crate::menus::Item> {
    let item = |library: &Library| crate::menus::Item::Cmd {
        label: library.name(),
        id: "library.show".into(),
        params: json!({"library": library.handle}),
        shortcut: None,
    };
    let mut items: Vec<_> = app.session.libraries.iter().map(item).collect();
    if !items.is_empty() {
        items.insert(0, crate::menus::Item::Sep);
    }
    items
}

/// `ui.inspect`'s `libraryPanel`.
pub(crate) fn report(app: &DesignApp) -> Value {
    let row = |library: &Library| {
        let view = view_of(&app.ui.library_views, &app.ui.library_tabs, library);
        let filters = app.ui.library_tabs.get(library.handle).map(|tab| tab.filters.as_slice()).unwrap_or_default();
        let subset = (!filters.is_empty()).then(|| json!({"shown": library.shown(filters, LibrarySort::Custom).len(), "total": library.items.len()}));
        json!({
            "library": library.handle,
            "name": library.name(),
            "view": view.view.id(),
            "sort": view.sort().key(),
            "subset": subset,
            "selected": picked(app, library),
        })
    };
    json!({
        "libraries": app.session.libraries.iter().map(row).collect::<Vec<_>>(),
        "front": app.session.libraries.front().map(|library| library.handle),
    })
}
