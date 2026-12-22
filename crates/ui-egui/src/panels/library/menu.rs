//! What can be done with a library and the items selected in it. One model says for each action whether it can run, on
//! what and why not; the footer, the panel menu and the row menu all show it.

use designcraft_engine::cmd::library::{Library, LibraryItem, LibrarySort};
use serde_json::{Value, json};

use super::run::Run;
use super::state::{ItemView, view_of};
use crate::DesignApp;
use crate::i18n::tr;
use crate::panels::action_menu;

pub(crate) type Entry = action_menu::Entry<Run>;
pub(crate) type Part = action_menu::Part<Run>;

const SELECT_OBJECTS: &str = "Select objects first";
pub(super) const ONE_ITEM: &str = "Select one item";
const SOME_ITEMS: &str = "Select items first";
const OPEN_DOCUMENT: &str = "Open a document to place items";
const SHOW_PAGE: &str = "Show a page of a document first";
/// As `library.update` says it.
const UPDATE_WHAT: &str = "Select one library item and the objects that replace it";
const NO_XML: &str = "Every selected item needs an XML tag to go into the structure";
const NO_ELEMENT: &str = "Select an element that can hold others in the Structure list of the Tags panel first";

/// The name of an order in the Sort Items menu (an i18n key).
fn sort_label(sort: LibrarySort) -> &'static str {
    match sort {
        LibrarySort::Custom => "Custom Order",
        LibrarySort::Name => "Name",
        LibrarySort::Newest => "Newest First",
        LibrarySort::Oldest => "Oldest First",
        LibrarySort::Type => "Type",
    }
}

/// The name of a sort by its key, for messages.
pub(super) fn sort_name(sort: LibrarySort, lang: &str) -> String {
    tr(lang, sort_label(sort)).to_owned()
}

/// Every action of the panel for the items selected in the library in front.
pub(crate) struct Actions<'a> {
    library: &'a Library,
    /// The selected items in pick order.
    picks: Vec<&'a LibraryItem>,
    /// The page in view: its number from 0 and its name.
    page: Option<(usize, String)>,
    document: bool,
    /// Whether objects are selected on the canvas.
    objects: bool,
    /// The other open libraries: number, name and whether they can be written.
    others: Vec<(u32, String, bool)>,
    /// The structure element the items can go into, or why there is none.
    element: Result<u64, &'static str>,
    filtered: bool,
    view: ItemView,
    sort: LibrarySort,
    lang: &'a str,
}

impl<'a> Actions<'a> {
    /// The actions for the items `keys` of `library`, in pick order; `element` comes from [`structure_target`].
    pub fn of(app: &'a DesignApp, library: &'a Library, keys: &[String], element: Option<u64>) -> Self {
        let st = app.session.active();
        let view = view_of(&app.ui.library_views, &app.ui.library_tabs, library);
        let others = app.session.libraries.iter().filter(|other| other.handle != library.handle);
        Actions {
            library,
            picks: keys.iter().filter_map(|key| library.items.iter().find(|item| item.id == *key)).collect(),
            page: crate::canvas::current_page(app).zip(st).map(|(page, st)| (page, st.doc.page_name(page))),
            document: st.is_some(),
            objects: st.is_some_and(|st| !st.selection.items.is_empty()),
            others: others.map(|other| (other.handle, other.name(), !other.read_only)).collect(),
            element: element.ok_or(NO_ELEMENT),
            filtered: app.ui.library_tabs.get(library.handle).is_some_and(|tab| !tab.filters.is_empty()),
            view: view.view,
            sort: view.sort(),
            lang: &app.ui.language,
        }
    }

    fn tr(&self, text: &str) -> String {
        tr(self.lang, text).to_owned()
    }

    fn ids(&self) -> Vec<String> {
        self.picks.iter().map(|item| item.id.clone()).collect()
    }

    /// Why the library takes no change; `Ok` when it does.
    fn writable(&self) -> Result<(), String> {
        if self.library.read_only { Err(super::read_only(&self.library.name(), self.lang)) } else { Ok(()) }
    }

    fn some(&self) -> Result<Vec<String>, String> {
        if self.picks.is_empty() { Err(self.tr(SOME_ITEMS)) } else { Ok(self.ids()) }
    }

    fn one(&self) -> Result<&'a LibraryItem, String> {
        match self.picks.as_slice() {
            [item] => Ok(*item),
            _ => Err(self.tr(ONE_ITEM)),
        }
    }

    /// The selected items ready to be placed.
    fn placeable(&self) -> Result<Vec<String>, String> {
        if !self.document {
            return Err(self.tr(OPEN_DOCUMENT));
        }
        let ids = self.some()?;
        match self.picks.iter().find_map(|item| Some((&item.name, item.problem.as_ref()?))) {
            Some((name, problem)) => Err(format!("{name}: {problem}")),
            None => Ok(ids),
        }
    }

    fn add(&self) -> Entry {
        let run = self.writable().and_then(|()| if self.objects { Ok(Run::Add) } else { Err(self.tr(SELECT_OBJECTS)) });
        let alt =
            if cfg!(target_os = "macos") { "Hold Option to enter its name and type first" } else { "Hold Alt to enter its name and type first" };
        Entry::new("add", self.tr("Add Item"), run).notes([self.tr(alt)])
    }

    /// New Library Item as the footer calls [`Self::add`].
    fn new_item(&self) -> Entry {
        let mut entry = self.add();
        entry.label = self.tr("New Library Item");
        entry
    }

    fn add_page(&self, separate: bool) -> Entry {
        let (id, label) =
            if separate { ("add_page_separate", "Add Items on Page {n} as Separate Objects") } else { ("add_page", "Add Items on Page {n}") };
        let name = self.page.as_ref().map_or("–", |(_, name)| name.as_str());
        let run = self.writable().and_then(|()| {
            let (page, _) = self.page.as_ref().ok_or_else(|| self.tr(SHOW_PAGE))?;
            Ok(Run::AddPage { page: *page, separate })
        });
        Entry::new(id, self.tr(label).replace("{n}", name), run)
    }

    fn place(&self) -> Entry {
        let run = self.placeable().map(|items| Run::Place { library: self.library.handle, items, parent: None });
        Entry::new("place", self.tr("Place Item(s)"), run)
    }

    fn place_in_element(&self) -> Entry {
        let run = self.placeable().and_then(|items| {
            if self.picks.iter().any(|item| !item.xml) {
                return Err(self.tr(NO_XML));
            }
            let parent = self.element.map_err(|why| self.tr(why))?;
            Ok(Run::Place { library: self.library.handle, items, parent: Some(parent) })
        });
        Entry::new("place_in_element", self.tr("Place Item(s) in Selected Element"), run)
    }

    fn update(&self) -> Entry {
        let run = self.writable().and_then(|()| match self.picks.as_slice() {
            [item] if self.objects => Ok(Run::Update(item.id.clone())),
            _ => Err(self.tr(UPDATE_WHAT)),
        });
        Entry::new("update", self.tr("Update Library Item"), run)
    }

    fn information(&self, label: &str) -> Entry {
        let run = self.writable().and_then(|()| self.one()).map(|item| Run::Information(item.id.clone()));
        Entry::new("information", self.tr(label), run)
    }

    fn delete(&self, label: &str) -> Entry {
        let run = self.writable().and_then(|()| self.some()).map(Run::Delete);
        Entry::new("delete", self.tr(label), run)
    }

    fn copies(&self, moves: bool) -> Part {
        let label = self.tr(if moves { "Move to Library" } else { "Copy to Library" });
        let entry = |(to, name, writable): &(u32, String, bool)| {
            let source = if moves { self.writable() } else { Ok(()) };
            let run = source.and_then(|()| self.some()).and_then(|items| {
                if *writable { Ok(Run::Copy { from: self.library.handle, to: *to, items, moves }) } else { Err(super::read_only(name, self.lang)) }
            });
            Entry::new(if moves { "move" } else { "copy" }, name.clone(), run).of(u64::from(*to))
        };
        let mut entries: Vec<Entry> = self.others.iter().map(entry).collect();
        if entries.is_empty() {
            entries.push(Entry::new("no_other", self.tr("No Other Library"), Err(self.tr("Open another library first"))));
        }
        Part::Submenu(label, entries)
    }

    fn export(&self) -> Entry {
        let run = self.one().and_then(|item| match &item.problem {
            Some(problem) => Err(format!("{}: {problem}", item.name)),
            None => Ok(Run::Export(item.id.clone())),
        });
        Entry::new("export", self.tr("Export Item as Snippet…"), run)
    }

    fn add_file(&self) -> Entry {
        Entry::new("add_file", self.tr("Add Snippet File…"), self.writable().map(|()| Run::AddFile))
    }

    fn sorts(&self) -> Part {
        let entry = |sort: LibrarySort| Entry::new(sort.key(), self.tr(sort_label(sort)), Ok(Run::Sort(sort))).radio(sort == self.sort);
        Part::Submenu(self.tr("Sort Items"), LibrarySort::ALL.into_iter().map(entry).collect())
    }

    fn views(&self) -> Part {
        let entry = |view: ItemView| Entry::new(view.id(), self.tr(view.label()), Ok(Run::View(view))).radio(view == self.view);
        Part::Submenu(self.tr("View"), ItemView::ALL.into_iter().map(entry).collect())
    }

    fn subset(&self, label: &str) -> Entry {
        Entry::new("subset", self.tr(label), Ok(Run::Subset))
    }

    /// The buttons under the items, each with its icon. The last one also takes dragged items.
    pub fn footer(&self) -> [(Entry, &'static str); 4] {
        [
            (self.information("Library Item Information"), "info"),
            (self.subset("Show Library Subset"), "search"),
            (self.new_item(), "plus"),
            (self.delete("Delete Library Item"), "trash"),
        ]
    }

    /// The rows for the selected items.
    pub fn row_menu(&self) -> Vec<Part> {
        vec![
            Part::Row(self.place()),
            Part::Row(self.place_in_element()),
            Part::Row(self.information("Library Item Information…")),
            Part::Row(self.update()),
            Part::Rule,
            self.copies(false),
            self.copies(true),
            Part::Row(self.export()),
            Part::Rule,
            Part::Row(self.delete("Delete Library Item")),
        ]
    }

    /// The Library Panel Menu.
    fn panel_menu(&self) -> Vec<Part> {
        let mut parts = vec![
            Part::Row(self.add()),
            Part::Row(self.add_page(false)),
            Part::Row(self.add_page(true)),
            Part::Rule,
            Part::Row(self.place()),
            Part::Row(self.place_in_element()),
            Part::Row(self.update()),
            Part::Row(self.information("Library Item Information…")),
            Part::Row(self.delete("Delete Items…")),
            Part::Rule,
            self.copies(false),
            self.copies(true),
            Part::Row(self.export()),
            Part::Row(self.add_file()),
            Part::Rule,
            self.sorts(),
            self.views(),
            Part::Row(self.subset("Show Subset…")),
        ];
        if self.filtered {
            parts.push(Part::Row(Entry::new("show_all", self.tr("Show All"), Ok(Run::ShowAll))));
        }
        parts.push(Part::Rule);
        parts.extend(files(self.lang));
        parts.push(Part::Row(Entry::new("close", self.tr("Close Library"), Ok(Run::Close(self.library.handle)))));
        if self.library.path.is_none() {
            parts.push(Part::Row(Entry::new("save", self.tr("Save Library…"), Ok(Run::Save(self.library.handle)))));
        }
        parts
    }
}

/// The rows that need no open library.
fn files(lang: &str) -> [Part; 2] {
    let entry = |id, label: &str, run| Part::Row(Entry::new(id, tr(lang, label).to_owned(), Ok(run)));
    [entry("new", "New Library…", Run::New), entry("open", "Open Library…", Run::Open)]
}

/// The rows of the Library Panel Menu, which the dock draws apart from the panel.
pub(crate) fn panel_parts(app: &mut DesignApp) -> Vec<Part> {
    let Some(library) = app.session.libraries.front().map(|library| library.handle) else {
        return files(&app.ui.language).into();
    };
    let element = structure_target(app);
    let keys = app.ui.lists.library.of(super::key(library)).keys().to_vec();
    let app = &*app;
    app.session.libraries.get(library).map(|library| Actions::of(app, library, &keys, element).panel_menu()).unwrap_or_default()
}

/// The element selected in the Structure list of the active document, when it can hold others.
pub(super) fn structure_target(app: &mut DesignApp) -> Option<u64> {
    let (document, element) = app.ui.structure_element?;
    let shown = app.session.active().map(|st| (st.uid, st.identity_epoch));
    if shown != Some(document) {
        return None;
    }
    let structure = app.session.execute("xml.structure", &json!({})).ok()?;
    let holds = |row: &Value| row["element"].as_u64() == Some(element) && row["kind"] == "element";
    structure["tree"].as_array()?.iter().any(holds).then_some(element)
}
