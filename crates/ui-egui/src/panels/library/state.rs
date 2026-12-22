//! What the Library panel keeps: the view and the sort of each library, saved by its file, and for the session what each
//! tab shows of its library.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use designcraft_engine::cmd::library::{Library, LibraryFilter, LibrarySort};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::pictures::Pictures;

/// How the items of a library show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemView {
    #[default]
    Thumbnail,
    Large,
    List,
}

impl ItemView {
    pub const ALL: [ItemView; 3] = [ItemView::Thumbnail, ItemView::Large, ItemView::List];

    /// The name `library.setView` and `ui.inspect` use.
    pub fn id(self) -> &'static str {
        match self {
            ItemView::Thumbnail => "thumbnail",
            ItemView::Large => "large",
            ItemView::List => "list",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|view| view.id() == id)
    }

    /// Its name in the panel menu (an i18n key).
    pub fn label(self) -> &'static str {
        match self {
            ItemView::Thumbnail => "Thumbnail View",
            ItemView::Large => "Large Thumbnail View",
            ItemView::List => "List View",
        }
    }
}

/// The view and the order of one library, as `ui.json` keeps them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FileView {
    pub view: ItemView,
    /// A key of [`LibrarySort`]. One that isn't known counts as the order of the file.
    sort: String,
}

impl FileView {
    pub fn sort(&self) -> LibrarySort {
        LibrarySort::from_key(&self.sort).unwrap_or_default()
    }
}

/// The views of the libraries by the paths of their files. A library shown as every new one has no entry.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FileViews(BTreeMap<String, FileView>);

/// The items a tab shows, in their order.
#[derive(Debug)]
pub(super) struct Shown {
    revision: u64,
    sort: LibrarySort,
    filters: Vec<LibraryFilter>,
    /// Where each is in the library.
    pub places: Vec<usize>,
    /// Where each id is in `places`.
    pub index: HashMap<String, usize>,
}

/// What a tab shows of its library, for the session.
#[derive(Clone, Debug, Default)]
pub struct Tab {
    /// The searches of Show Library Subset, each in what the one before it left. Empty: everything shows.
    pub filters: Vec<LibraryFilter>,
    /// The view of a library that has no file.
    unsaved: FileView,
    shown: Option<Arc<Shown>>,
    /// The item the list scrolls to in its next pass.
    pub(super) reveal: Option<String>,
}

/// The tabs of the Library panel. Session state, never saved.
#[derive(Clone, Debug, Default)]
pub struct Tabs {
    tabs: HashMap<u32, Tab>,
    pub(super) pictures: Pictures,
    /// How large the items dragged now are together, asked of the engine once for each drag.
    pub(crate) carried: Option<(super::LibraryDrag, Option<(f64, f64)>)>,
}

impl Tabs {
    pub fn of(&mut self, library: u32) -> &mut Tab {
        self.tabs.entry(library).or_default()
    }

    pub fn get(&self, library: u32) -> Option<&Tab> {
        self.tabs.get(&library)
    }

    /// Forgets the libraries `live` doesn't list.
    pub fn retain(&mut self, live: &[u32]) {
        self.tabs.retain(|library, _| live.contains(library));
        self.pictures.retain(live);
    }
}

/// The view and the order of `library`.
pub fn view_of(views: &FileViews, tabs: &Tabs, library: &Library) -> FileView {
    let kept = match &library.path {
        Some(path) => views.0.get(path),
        None => tabs.get(library.handle).map(|tab| &tab.unsaved),
    };
    kept.cloned().unwrap_or_default()
}

/// Changes the view and the order of `library` with `f`.
fn change_view(ui: &mut crate::UiState, library: &Library, f: impl FnOnce(&mut FileView)) {
    let mut view = view_of(&ui.library_views, &ui.library_tabs, library);
    f(&mut view);
    match &library.path {
        Some(path) if view == FileView::default() => {
            ui.library_views.0.remove(path);
        }
        Some(path) => {
            ui.library_views.0.insert(path.clone(), view);
        }
        None => ui.library_tabs.of(library.handle).unsaved = view,
    }
}

/// Shows `library` in `view`.
pub fn set_view(ui: &mut crate::UiState, library: &Library, view: ItemView) {
    change_view(ui, library, |file| file.view = view);
}

/// Lists `library` in the order `sort`. The order of the file needs no name, so a library in it has no entry.
pub fn set_sort(ui: &mut crate::UiState, library: &Library, sort: LibrarySort) {
    let key = if sort == LibrarySort::default() { String::new() } else { sort.key().to_owned() };
    change_view(ui, library, |file| file.sort = key);
}

/// The items `library` shows with the searches of `tab` in the order `sort`, made anew only when one of these changed.
pub(super) fn shown(tab: &mut Tab, library: &Library, sort: LibrarySort) -> Arc<Shown> {
    let same = |shown: &&Arc<Shown>| shown.revision == library.revision && shown.sort == sort && shown.filters == tab.filters;
    if let Some(shown) = tab.shown.as_ref().filter(same) {
        return Arc::clone(shown);
    }
    let places = library.shown(&tab.filters, sort);
    let id = |place: &usize| library.items.get(*place).map(|item| item.id.clone());
    let index = places.iter().enumerate().filter_map(|(at, place)| Some((id(place)?, at))).collect();
    let made = Arc::new(Shown { revision: library.revision, sort, filters: tab.filters.clone(), places, index });
    tab.shown = Some(Arc::clone(&made));
    made
}

/// The filter `value` as `library.list` takes it: one, a list of them or none.
pub(super) fn read_filters(value: &Value) -> Result<Vec<LibraryFilter>, String> {
    match value {
        Value::Null => Ok(Vec::new()),
        Value::Array(filters) => filters.iter().map(LibraryFilter::read).collect(),
        filter => LibraryFilter::read(filter).map(|filter| vec![filter]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A saved view survives a restart by its file; the usual one leaves nothing behind.
    #[test]
    fn a_library_keeps_its_view_by_its_file_and_the_usual_view_takes_no_room() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = designcraft_engine::Session::new();
        let mut ui = crate::UiState::default();
        for name in ["brand.dclib", "extra.dclib"] {
            let path = dir.path().join(name).to_string_lossy().into_owned();
            session.execute("library.new", &serde_json::json!({"path": path})).unwrap();
        }
        let [brand, extra] = [0, 1].map(|at| session.libraries.iter().nth(at).unwrap().clone());
        set_view(&mut ui, &brand, ItemView::List);
        set_sort(&mut ui, &brand, LibrarySort::Name);
        let saved = serde_json::to_value(&ui).unwrap();
        let again: crate::UiState = serde_json::from_value(saved).unwrap();
        let view = view_of(&again.library_views, &again.library_tabs, &brand);
        assert_eq!((view.view, view.sort()), (ItemView::List, LibrarySort::Name));
        assert_eq!(view_of(&again.library_views, &again.library_tabs, &extra), FileView::default());
        set_view(&mut ui, &brand, ItemView::Thumbnail);
        set_sort(&mut ui, &brand, LibrarySort::Custom);
        assert_eq!(ui.library_views, FileViews::default());
    }
}
