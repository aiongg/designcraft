//! The entries of the Pages panel's menus and what each one does.

use designcraft_doc::{PageSide, SpreadId};
use serde_json::json;

use super::selection::{select_parent, selected_parent, target_parent};
use super::{layout_index, open_create_alternate, open_layout_options, open_panel_options, open_parent_options};
use crate::DesignApp;

/// One parent command: Duplicate Parent Spread, Parent Options… or Delete Parent.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum ParentAction {
    Duplicate,
    Options,
    Delete,
}

impl ParentAction {
    const ALL: [ParentAction; 3] = [ParentAction::Duplicate, ParentAction::Options, ParentAction::Delete];

    fn label(self) -> &'static str {
        match self {
            ParentAction::Duplicate => "Duplicate Parent Spread",
            ParentAction::Options => "Parent Options…",
            ParentAction::Delete => "Delete Parent",
        }
    }

    fn run(self, app: &mut DesignApp, doc: &designcraft_doc::Document, id: SpreadId) {
        match self {
            ParentAction::Duplicate => {
                if let Ok(r) = app.run("layout.parents.duplicate", json!({"parent": id.0})) {
                    select_parent(app, r.get("id").and_then(serde_json::Value::as_u64).map(SpreadId));
                }
            }
            ParentAction::Options => open_parent_options(app, doc, id),
            ParentAction::Delete => {
                if app.run("layout.parents.delete", json!({"id": id.0})).is_ok() {
                    app.views.clear();
                    if selected_parent(app) == Some(id) {
                        select_parent(app, None);
                    }
                }
            }
        }
    }
}

/// What an entry of a Pages panel menu does.
#[derive(Clone)]
pub(super) enum Act {
    InsertPages(usize),
    MovePages(Vec<usize>),
    MovePagesToDocument(Vec<usize>),
    DuplicateSpread {
        spreads: Vec<usize>,
        at_end: bool,
    },
    DeletePages(Vec<usize>),
    NewParent,
    Parent(ParentAction, SpreadId),
    ApplyParent(Vec<usize>),
    /// A command on a page's parent items: Override All, Remove All Local Overrides, Detach All.
    PageCommand {
        id: &'static str,
        page: usize,
    },
    CreateAlternate(usize),
    DuplicateAlternate(usize),
    AlternateOptions(usize),
    ExportLayout(usize),
    DeleteAlternate(usize),
    /// Numbering & Section Options… for the page named: the page the menu was opened on.
    Section(usize),
    Shuffle {
        si: usize,
        allow: bool,
    },
    ToPreviousSpread {
        page: usize,
        si: usize,
    },
    SplitSpread {
        si: usize,
    },
    PanelOptions,
}

impl Act {
    /// Does it. `layouts` are the document's layouts, for the layout commands.
    pub(super) fn run(self, app: &mut DesignApp, doc: &designcraft_doc::Document, layouts: &[designcraft_doc::LayoutRange]) {
        match self {
            Act::InsertPages(page) => {
                crate::dialogs::open_insert_pages(app, page);
            }
            Act::MovePages(pages) => {
                crate::dialogs::open_move_pages(app, pages);
            }
            Act::MovePagesToDocument(pages) => {
                crate::dialogs::open_move_pages_to_document(app, pages);
            }
            Act::DuplicateSpread { spreads, at_end } => {
                let params = match spreads.as_slice() {
                    [si] if at_end => json!({"spread": si, "atEnd": true}),
                    [si] => json!({"spread": si}),
                    [] => return,
                    _ if at_end => json!({"spreads": spreads, "atEnd": true}),
                    _ => json!({"spreads": spreads}),
                };
                let _ = app.run("layout.pages.duplicateSpread", params);
            }
            Act::DeletePages(pages) => {
                if !pages.is_empty() {
                    let _ = crate::dialogs::delete_pages(app, pages);
                }
            }
            Act::NewParent => {
                crate::menus::activate(app, "layout.parents.new", &serde_json::Value::Null);
            }
            Act::Parent(action, id) => action.run(app, doc, id),
            Act::ApplyParent(pages) => {
                crate::dialogs::open_apply_parent(app, &pages);
            }
            Act::PageCommand { id, page } => {
                let _ = app.run(id, json!({"page": page}));
            }
            Act::CreateAlternate(k) => open_create_alternate(app, doc, layouts, k),
            Act::DuplicateAlternate(k) => {
                let _ = app.run("layout.alternate.duplicate", json!({"layout": k}));
            }
            Act::AlternateOptions(k) => open_layout_options(app, doc, layouts, k),
            Act::ExportLayout(k) => {
                let name = layouts.get(k).map(|l| l.name.clone());
                crate::export_batch_dialog::open(app, name.map(|n| vec![n]), None);
            }
            Act::DeleteAlternate(k) => {
                if app.run("layout.alternate.delete", json!({"layout": k})).is_ok() {
                    app.views.clear();
                }
            }
            Act::Section(page) => {
                // The dialog opens on the page in view, so the clicked page is brought into view first, leaving Edit Parents
                // as a page click does, as the section marker does.
                if app.session.active().is_some_and(|st| st.editing_parents) {
                    let _ = app.run("layout.parents.edit", json!({"on": false}));
                    if let Some(v) = app.view_mut() {
                        v.fitted = false;
                    }
                }
                crate::canvas::go_to_page(app, page);
                crate::menus::activate(app, "layout.section", &serde_json::Value::Null);
            }
            Act::Shuffle { si, allow } => {
                let _ = app.run("layout.spreadShuffle", json!({"spread": si, "allow": allow}));
            }
            Act::ToPreviousSpread { page, si } => {
                let _ = app.run("layout.pages.toSpread", json!({"page": page + 1, "spread": si.saturating_sub(1)}));
            }
            Act::SplitSpread { si } => {
                let _ = app.run("layout.pages.splitSpread", json!({"spread": si}));
            }
            Act::PanelOptions => open_panel_options(app),
        }
    }
}

/// An entry of a Pages panel menu.
pub(super) enum MenuEntry {
    Item {
        label: String,
        enabled: bool,
        check: Option<bool>,
        hint: Option<String>,
        act: Act,
    },
    Sep,
    /// A submenu, which is a row that opens `items`.
    Sub {
        label: String,
        enabled: bool,
        items: Vec<MenuEntry>,
    },
}

impl MenuEntry {
    fn item(label: impl Into<String>, act: Act) -> MenuEntry {
        MenuEntry::Item { label: label.into(), enabled: true, check: None, hint: None, act }
    }

    fn enabled(mut self, on: bool) -> MenuEntry {
        if let MenuEntry::Item { enabled, .. } = &mut self {
            *enabled = on;
        }
        self
    }
}

/// The entries of the menu on the panel's empty part, as InDesign's: the commands that need no page.
pub(super) fn empty_entries(lang: &str, selected: &[usize], cur: usize) -> Vec<MenuEntry> {
    let tr = |label: &str| crate::i18n::tr(lang, label).to_owned();
    let move_pages = if selected.is_empty() { vec![cur] } else { selected.to_vec() };
    vec![
        MenuEntry::item(tr("Insert Pages…"), Act::InsertPages(cur)),
        MenuEntry::item(tr("Move Pages…"), Act::MovePages(move_pages)),
        MenuEntry::Sep,
        MenuEntry::item(tr("Panel Options…"), Act::PanelOptions),
    ]
}

/// The entries of the commands on layout `k` of `count`: in its column header's menu and in the panel menu.
pub(super) fn layout_entries(lang: &str, count: usize, k: usize) -> Vec<MenuEntry> {
    let tr = |label: &str| crate::i18n::tr(lang, label).to_owned();
    vec![
        MenuEntry::item(tr("Create Alternate Layout…"), Act::CreateAlternate(k)),
        MenuEntry::item(tr("Duplicate Alternate Layout"), Act::DuplicateAlternate(k)),
        MenuEntry::item(tr("Alternate Layout Options…"), Act::AlternateOptions(k)),
        MenuEntry::item(tr("Export Layout…"), Act::ExportLayout(k)),
        MenuEntry::item(tr("Delete Alternate Layout"), Act::DeleteAlternate(k)).enabled(count > 1),
    ]
}

/// The parent commands. `target` set: each acts on that parent (named in the entry when `named`); unset: each is a
/// submenu of the parents.
pub(super) fn parent_entries(lang: &str, doc: &designcraft_doc::Document, target: Option<SpreadId>, named: bool) -> Vec<MenuEntry> {
    let tr = |label: &str| crate::i18n::tr(lang, label).to_owned();
    let label_of = |id: SpreadId| doc.parent_index(id).and_then(|i| doc.parents.get(i)).and_then(|p| p.parent.as_ref()).map(|i| i.label());
    let mut entries = vec![MenuEntry::item(tr("New Parent…"), Act::NewParent)];
    for action in ParentAction::ALL {
        let label = tr(action.label());
        entries.push(match target {
            Some(id) => {
                let shown = match label_of(id) {
                    Some(name) if named => format!("{} “{name}”", label.trim_end_matches('…')) + if label.ends_with('…') { "…" } else { "" },
                    _ => label,
                };
                MenuEntry::item(shown, Act::Parent(action, id))
            }
            None => MenuEntry::Sub {
                label: label.trim_end_matches('…').to_owned(),
                enabled: !doc.parents.is_empty(),
                items: doc
                    .parents
                    .iter()
                    .filter_map(|p| p.parent.as_ref().map(|info| MenuEntry::item(info.label(), Act::Parent(action, p.id))))
                    .collect(),
            },
        });
    }
    entries
}

/// The entries of the menu of page `abs` in spread `si`, in InDesign's order: pages, parents, layouts and numbering,
/// shuffling. `apply_parent_pages` are the 0-based pages Apply Parent to Pages… opens with when they differ from the
/// pages the other entries act on (the panel menu without a Pages panel selection).
pub(super) fn page_entries(
    app: &DesignApp,
    (doc, layouts): (&designcraft_doc::Document, &[designcraft_doc::LayoutRange]),
    selected: &[usize],
    (abs, si): (usize, usize),
    allow_delete: bool,
    apply_parent_pages: Option<Vec<usize>>,
) -> Vec<MenuEntry> {
    let lang = app.ui.language.as_str();
    let tr = |label: &str| crate::i18n::tr(lang, label).to_owned();
    let multi = selected.len() > 1 && selected.contains(&abs);
    let target_pages = if multi { selected.to_vec() } else { vec![abs] };
    let delete_pages = if allow_delete { target_pages.clone() } else { Vec::new() };
    let pages_in_spread = doc.spreads.get(si).map_or(1, |sp| sp.pages.len());
    let mut target_spreads: Vec<usize> =
        if multi { target_pages.iter().filter_map(|&p| doc.page_loc(p).map(|(s, _)| s)).collect() } else { vec![si] };
    target_spreads.sort_unstable();
    target_spreads.dedup();
    if target_spreads.is_empty() {
        target_spreads.push(si);
    }
    let multi_spreads = target_spreads.len() > 1;
    let mut entries = vec![
        MenuEntry::item(tr("Insert Pages…"), Act::InsertPages(abs)),
        MenuEntry::item(tr("Move Pages…"), Act::MovePages(target_pages.clone())),
        MenuEntry::item(tr("Move Pages to Document…"), Act::MovePagesToDocument(target_pages.clone())).enabled(app.session.documents().len() > 1),
        MenuEntry::item(
            if multi_spreads { tr("Duplicate Spreads") } else { tr("Duplicate Spread") },
            Act::DuplicateSpread { spreads: target_spreads.clone(), at_end: false },
        ),
        MenuEntry::item(
            if multi_spreads { tr("Duplicate Spreads at End of Document") } else { tr("Duplicate Spread at End of Document") },
            Act::DuplicateSpread { spreads: target_spreads, at_end: true },
        ),
        MenuEntry::item(if multi { tr("Delete Pages") } else { tr("Delete Page") }, Act::DeletePages(delete_pages)).enabled(allow_delete),
    ];
    if pages_in_spread > 1 {
        let first = doc.first_page_of_spread(si);
        let spread_pages = if allow_delete { (first..first.saturating_add(pages_in_spread)).collect() } else { Vec::new() };
        entries.push(MenuEntry::item(tr("Delete Spread"), Act::DeletePages(spread_pages)).enabled(allow_delete));
    }
    entries.push(MenuEntry::Sep);
    entries.extend(parent_entries(lang, doc, target_parent(app, doc), true));
    let apply_parent_pages = apply_parent_pages.unwrap_or_else(|| target_pages.clone());
    entries.push(MenuEntry::item(tr("Apply Parent to Pages…"), Act::ApplyParent(apply_parent_pages)));
    entries.push(MenuEntry::item(tr("Override All Parent Page Items"), Act::PageCommand { id: "layout.overrideParentItems", page: abs }));
    entries.push(MenuEntry::Sub {
        label: tr("Parent Pages"),
        enabled: true,
        items: [("layout.removeOverrides", "Remove All Local Overrides"), ("layout.detachAll", "Detach All Objects from Parent")]
            .into_iter()
            .map(|(id, label)| MenuEntry::item(tr(label), Act::PageCommand { id, page: abs }))
            .collect(),
    });
    entries.push(MenuEntry::Sep);
    entries.extend(layout_entries(lang, layouts.len(), layout_index(layouts, abs)));
    entries.push(MenuEntry::item(tr("Numbering & Section Options…"), Act::Section(abs)));
    entries.push(MenuEntry::Sep);
    let shuffle = doc.spreads.get(si).is_none_or(|sp| sp.allow_shuffle);
    entries.push(MenuEntry::Item {
        label: tr("Allow Selected Spread to Shuffle"),
        enabled: true,
        check: Some(shuffle),
        hint: None,
        act: Act::Shuffle { si, allow: !shuffle },
    });
    // Not in InDesign's menu (it drags pages into spreads): kept for spreads of up to 10 pages.
    if si > 0 {
        entries.push(MenuEntry::Item {
            label: tr("Add to Previous Spread"),
            enabled: true,
            check: None,
            hint: Some(tr("Spreads of up to 10 pages")),
            act: Act::ToPreviousSpread { page: abs, si },
        });
    }
    if pages_in_spread > 1 {
        // The command refuses a spread with a single-sided page: only facing pages can be split.
        let splittable = doc.spreads.get(si).is_some_and(|sp| sp.pages.iter().all(|p| p.side != PageSide::Single));
        entries.push(MenuEntry::Item {
            label: tr("Split Spread into Single Pages"),
            enabled: splittable,
            check: None,
            hint: Some(tr("Keeps facing pages and each page's side")),
            act: Act::SplitSpread { si },
        });
    }
    entries.push(MenuEntry::Sep);
    entries.push(MenuEntry::item(tr("Panel Options…"), Act::PanelOptions));
    entries
}
