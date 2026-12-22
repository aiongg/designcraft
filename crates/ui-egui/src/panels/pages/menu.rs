//! The entries of the Pages panel's menus and what each one does.

use designcraft_doc::SpreadId;
use serde_json::json;

use super::added::ONE_PAGE;
use super::names::NamedList;
use super::parent_acts::{ParentAct, items_state, move_refusal, pages_to_save, panel_target};
use super::selection::selected_parents;
use super::spread_rows::{SpreadAct, spread_rows};
use super::{layout_index, open_create_alternate, open_layout_options, open_panel_options};
use crate::DesignApp;

/// What Color Label and Hide Parent Items act on.
#[derive(Clone)]
pub(super) enum LabelTarget {
    /// 0-based pages.
    Pages(Vec<usize>),
    /// At least one.
    Parents(Vec<SpreadId>),
}

impl LabelTarget {
    /// The parameter that names it in both commands.
    pub(super) fn params(&self) -> serde_json::Value {
        match self {
            LabelTarget::Pages(pages) => json!({"pages": pages}),
            LabelTarget::Parents(ids) => json!({"parents": ids.iter().map(|id| id.0).collect::<Vec<_>>()}),
        }
    }
}

/// What an entry of a Pages panel menu does.
#[derive(Clone)]
pub(super) enum Act {
    InsertPages(usize),
    MovePages(Vec<usize>),
    MovePagesToDocument(Vec<usize>),
    DuplicatePage {
        page: usize,
        at_end: bool,
    },
    DuplicateSpread {
        spreads: Vec<usize>,
        at_end: bool,
    },
    DeletePages(Vec<usize>),
    /// The parents' own commands, and those that make parents or hide their items.
    Parent(ParentAct),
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
    /// Shuffling, joining, splitting and hiding spreads.
    Spread(SpreadAct),
    /// Page Attributes › Color Label: `color` as `layout.pages.colorLabel` takes it.
    ColorLabel {
        target: LabelTarget,
        color: &'static str,
    },
    /// Page Numbering: `mode` as `view.pageNumbering` takes it.
    PageNumbering(&'static str),
    PanelOptions,
    SelectByName(NamedList),
}

impl Act {
    /// Does it. `layouts` are the document's layouts, for the layout commands.
    pub(super) fn run(self, app: &mut DesignApp, doc: &designcraft_doc::Document, layouts: &[designcraft_doc::LayoutRange]) {
        match self {
            Act::InsertPages(page) => {
                crate::dialogs::open_insert_pages(app, page);
            }
            Act::MovePages(pages) => {
                crate::dialogs::framework::page_forms::open_move(app, &pages);
            }
            Act::MovePagesToDocument(pages) => {
                crate::dialogs::framework::page_forms::open_move_to_document(app, &pages);
            }
            Act::DuplicatePage { page, at_end } => {
                let params = if at_end { json!({"page": page, "atEnd": true}) } else { json!({"page": page}) };
                let _ = app.run("layout.pages.duplicatePage", params);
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
            Act::Parent(act) => act.run(app, doc),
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
                // The dialog opens on the page in view, so the clicked page is brought into view first.
                if go_to_page_clicked(app, page) {
                    crate::menus::activate(app, "layout.section", &serde_json::Value::Null);
                }
            }
            Act::Spread(act) => act.run(app, doc),
            Act::ColorLabel { target, color } => {
                let mut params = target.params();
                params["color"] = json!(color);
                let _ = app.run("layout.pages.colorLabel", params);
            }
            Act::PageNumbering(mode) => {
                let _ = app.run("view.pageNumbering", json!({"mode": mode}));
            }
            Act::PanelOptions => open_panel_options(app),
            Act::SelectByName(part) => app.ui.pages_select_by_name = Some(part),
        }
    }
}

/// The check mark of a menu row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Checked {
    Off,
    On,
    /// On for some of what the row acts on, off for the rest.
    Mixed,
}

impl From<bool> for Checked {
    fn from(on: bool) -> Checked {
        if on { Checked::On } else { Checked::Off }
    }
}

/// Goes to a page picked in the panel, leaving Edit Parents, so that the canvas moves on document pages again and fits
/// the page's spread. Whether the page is in view: one on a hidden spread raises the alert instead, and leaves the
/// parents as they are.
pub(super) fn go_to_page_clicked(app: &mut DesignApp, page: usize) -> bool {
    let asks = crate::canvas::out_of_sight(app, page);
    if !asks && app.session.active().is_some_and(|st| st.editing_parents) {
        let _ = app.run("layout.parents.edit", json!({"on": false}));
        if let Some(view) = app.view_mut() {
            view.fitted = false;
        }
    }
    crate::canvas::go_to_page(app, page);
    !asks
}

/// An entry of a Pages panel menu.
pub(super) enum MenuEntry {
    Item {
        label: String,
        enabled: bool,
        check: Option<Checked>,
        /// What it does, or, while it is disabled, why it can't run.
        hint: Option<String>,
        act: Act,
    },
    /// One of a submenu's exclusive choices, with the colour it stands for, if any.
    Choice {
        label: String,
        enabled: bool,
        chosen: bool,
        rgb: Option<[u8; 3]>,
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

/// The parent commands in their menu order: New Parent…, then Parent Options…, Duplicate and Delete for the parents
/// `on`, named in the entries when `named`. With none, each is a submenu of the parents.
fn parent_entries(lang: &str, doc: &designcraft_doc::Document, on: &[SpreadId], named: bool) -> Vec<MenuEntry> {
    let tr = |label: &str| crate::i18n::tr(lang, label).to_owned();
    let label_of = |id: SpreadId| doc.parent_index(id).and_then(|i| doc.parents.get(i)).and_then(|p| p.parent.as_ref()).map(|i| i.label());
    let acts: [(&str, fn(SpreadId) -> ParentAct); 3] = [
        ("Parent Options…", ParentAct::Options),
        ("Duplicate Parent Spread", |id| ParentAct::Duplicate(vec![id])),
        ("Delete Parent Spread", |id| ParentAct::Delete(vec![id])),
    ];
    let one = |act: ParentAct, label: &str| MenuEntry::item(label, Act::Parent(act));
    let mut entries = vec![one(ParentAct::New, &tr("New Parent…"))];
    match on {
        [] => entries.extend(acts.map(|(label, act)| MenuEntry::Sub {
            label: tr(label).trim_end_matches('…').to_owned(),
            enabled: !doc.parents.is_empty(),
            items: doc.parents.iter().filter_map(|p| p.parent.as_ref().map(|info| one(act(p.id), &info.label()))).collect(),
        })),
        [id] => entries.extend(acts.map(|(label, act)| {
            let label = tr(label);
            let shown = match label_of(*id) {
                Some(name) if named => format!("{} “{name}”", label.trim_end_matches('…')) + if label.ends_with('…') { "…" } else { "" },
                _ => label,
            };
            one(act(*id), &shown)
        })),
        [first, ..] => {
            entries.push(MenuEntry::Item {
                label: tr("Parent Options…"),
                enabled: false,
                check: None,
                hint: Some(tr("Select one parent.")),
                act: Act::Parent(ParentAct::Options(*first)),
            });
            entries.push(one(ParentAct::Duplicate(on.to_vec()), &tr("Duplicate Parent Spreads")));
            entries.push(one(ParentAct::Delete(on.to_vec()), &tr("Delete Parent Spreads")));
        }
    }
    entries
}

/// Hide Parent Items, or Show Parent Items when none of the spreads of `target` shows them.
fn items_entry(lang: &str, doc: &designcraft_doc::Document, target: LabelTarget) -> MenuEntry {
    let (refused, shows) = items_state(doc, &target);
    MenuEntry::Item {
        label: crate::i18n::tr(lang, if shows { "Hide Parent Items" } else { "Show Parent Items" }).to_owned(),
        enabled: refused.is_none(),
        check: None,
        hint: refused.map(|reason| crate::i18n::tr(lang, reason).to_owned()),
        act: Act::Parent(ParentAct::Items { target, show: !shows }),
    }
}

/// The entries of parent `id`'s menu in the parents list. On one of several selected parents, they act on all of them.
pub(super) fn parent_menu_entries(app: &DesignApp, doc: &designcraft_doc::Document, id: SpreadId) -> Vec<MenuEntry> {
    let lang = app.ui.language.as_str();
    let tr = |label: &str| crate::i18n::tr(lang, label).to_owned();
    let selected = selected_parents(app);
    let on = if selected.contains(&id) { selected } else { vec![id] };
    let mut entries = parent_entries(lang, doc, &on, false);
    let refused = move_refusal(app, &on);
    entries.push(MenuEntry::Item {
        label: tr("Move Parent…"),
        enabled: refused.is_none(),
        check: None,
        hint: refused.map(tr),
        act: Act::Parent(ParentAct::Move(on.clone())),
    });
    entries.push(MenuEntry::item(tr("Select Unused Parents"), Act::Parent(ParentAct::SelectUnused)));
    entries.push(items_entry(lang, doc, LabelTarget::Parents(on.clone())));
    entries.push(MenuEntry::Sep);
    entries.push(page_attributes(lang, doc, LabelTarget::Parents(on)));
    entries.extend(select_by_name_entries(lang, NamedList::Parents));
    entries
}

/// The end of the menu of a page's thumbnail or of a parent: the row that arms select-by-name in `part`.
pub(super) fn select_by_name_entries(lang: &str, part: NamedList) -> [MenuEntry; 2] {
    let label = crate::i18n::tr(lang, crate::list_select::SELECT_BY_NAME).to_owned();
    [MenuEntry::Sep, MenuEntry::item(label, Act::SelectByName(part))]
}

/// Page Attributes › Color Label for `target`. The label every target has of its own is the chosen one.
fn page_attributes(lang: &str, doc: &designcraft_doc::Document, target: LabelTarget) -> MenuEntry {
    let tr = |label: &str| crate::i18n::tr(lang, label).to_owned();
    // Each target's own label by the name the command takes: `parent` for a page without one.
    let (own, has_parent): (Vec<&str>, bool) = match &target {
        LabelTarget::Pages(pages) => {
            let pages: Vec<&designcraft_doc::Page> = pages.iter().filter_map(|abs| doc.page(*abs)).collect();
            (pages.iter().map(|p| p.color_label.as_ref().map_or("parent", |l| l.name())).collect(), pages.iter().any(|p| p.parent.is_some()))
        }
        LabelTarget::Parents(ids) => {
            let infos = ids.iter().filter_map(|id| doc.parent_index(*id)).filter_map(|i| doc.parents.get(i)).filter_map(|p| p.parent.as_ref());
            (infos.map(|i| i.color_label.as_ref().map_or("none", |l| l.name())).collect(), false)
        }
    };
    let shared = own.first().filter(|first| own.iter().all(|l| l == *first)).copied();
    let choice = |label: &str, color: &'static str, rgb: Option<[u8; 3]>, enabled: bool| MenuEntry::Choice {
        label: tr(label),
        enabled,
        chosen: enabled && shared == Some(color),
        rgb,
        act: Act::ColorLabel { target: target.clone(), color },
    };
    let mut items: Vec<MenuEntry> = designcraft_doc::LAYER_COLORS.iter().map(|(name, rgb)| choice(name, name, Some(*rgb), true)).collect();
    items.push(MenuEntry::Sep);
    items.push(choice("None", "none", None, true));
    items.push(choice("Use Parent Color", "parent", None, has_parent));
    let labels = MenuEntry::Sub { label: tr("Color Label"), enabled: !own.is_empty(), items };
    MenuEntry::Sub { label: tr("Page Attributes"), enabled: true, items: vec![labels] }
}

/// The entries of the menu of page `abs` in spread `si`, in InDesign's order: pages, parents, layouts and numbering,
/// spreads. `apply_parent_pages` are the 0-based pages Apply Parent to Pages… opens with when they differ from the
/// pages the other entries act on (the panel menu without a Pages panel selection). Without `allow_delete` the entries that
/// delete pages are disabled.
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
    let duplicate_page = |label: &str, at_end: bool| MenuEntry::Item {
        label: tr(label),
        enabled: !multi,
        check: None,
        hint: multi.then(|| tr(ONE_PAGE)),
        act: Act::DuplicatePage { page: abs, at_end },
    };
    let mut entries = vec![
        MenuEntry::item(tr("Insert Pages…"), Act::InsertPages(target_pages.last().copied().unwrap_or(abs))),
        MenuEntry::item(tr("Move Pages…"), Act::MovePages(target_pages.clone())),
        MenuEntry::item(tr("Move Pages to Document…"), Act::MovePagesToDocument(target_pages.clone())).enabled(app.session.documents().len() > 1),
        duplicate_page("Duplicate Page", false),
        duplicate_page("Duplicate Page at End of Document", true),
        MenuEntry::item(
            if multi_spreads { tr("Duplicate Spreads") } else { tr("Duplicate Spread") },
            Act::DuplicateSpread { spreads: target_spreads.clone(), at_end: false },
        ),
        MenuEntry::item(
            if multi_spreads { tr("Duplicate Spreads at End of Document") } else { tr("Duplicate Spread at End of Document") },
            Act::DuplicateSpread { spreads: target_spreads.clone(), at_end: true },
        ),
        MenuEntry::item(if multi { tr("Delete Pages") } else { tr("Delete Page") }, Act::DeletePages(delete_pages)).enabled(allow_delete),
    ];
    if pages_in_spread > 1 {
        let first = doc.first_page_of_spread(si);
        let spread_pages = if allow_delete { (first..first.saturating_add(pages_in_spread)).collect() } else { Vec::new() };
        entries.push(MenuEntry::item(tr("Delete Spread"), Act::DeletePages(spread_pages)).enabled(allow_delete));
    }
    entries.push(MenuEntry::Sep);
    // Only the panel menu with no page selected gives `apply_parent_pages`: the selected parents then take the label.
    let (target, to_save) = if apply_parent_pages.is_some() {
        (panel_target(app, doc, abs), pages_to_save(app, doc))
    } else {
        (LabelTarget::Pages(target_pages.clone()), Ok(target_pages.clone()))
    };
    let apply_parent_pages = apply_parent_pages.unwrap_or_else(|| target_pages.clone());
    entries.push(MenuEntry::item(tr("Apply Parent to Pages…"), Act::ApplyParent(apply_parent_pages)));
    let mut parents = parent_entries(lang, doc, &selected_parents(app), true);
    parents.push(MenuEntry::Item {
        label: tr("Save As Parent"),
        enabled: to_save.is_ok(),
        check: None,
        hint: to_save.as_ref().err().map(|reason| tr(reason)),
        act: Act::Parent(ParentAct::FromPages(to_save.unwrap_or_default())),
    });
    parents.push(MenuEntry::item(tr("Load Parent Pages…"), Act::Parent(ParentAct::Load)));
    parents.push(MenuEntry::item(tr("Select Unused Parents"), Act::Parent(ParentAct::SelectUnused)));
    parents.push(items_entry(lang, doc, target.clone()));
    parents.push(MenuEntry::Sep);
    parents.extend(
        [
            ("layout.overrideParentItems", "Override All Parent Page Items"),
            ("layout.removeOverrides", "Remove All Local Overrides"),
            ("layout.detachAll", "Detach All Objects from Parent"),
        ]
        .map(|(id, label)| MenuEntry::item(tr(label), Act::PageCommand { id, page: abs })),
    );
    entries.push(MenuEntry::Sub { label: tr("Parent Pages"), enabled: true, items: parents });
    entries.push(MenuEntry::Sep);
    let layout = layout_index(layouts, abs);
    let mut layout_rows = layout_entries(lang, layouts.len(), layout);
    if !allow_delete {
        // It deletes the layout's pages.
        layout_rows.pop();
        layout_rows.push(MenuEntry::item(tr("Delete Alternate Layout"), Act::DeleteAlternate(layout)).enabled(false));
    }
    entries.extend(layout_rows);
    entries.push(MenuEntry::item(tr("Numbering & Section Options…"), Act::Section(abs)));
    entries.push(page_attributes(lang, doc, target));
    entries.push(MenuEntry::Sep);
    entries.extend(spread_rows(app, doc, &target_spreads, (abs, si)));
    entries.push(MenuEntry::Sep);
    let absolute = app.session.prefs.absolute_page_numbers;
    let numbering = |label: &str, mode: &'static str, chosen: bool| MenuEntry::Choice {
        label: tr(label),
        enabled: true,
        chosen,
        rgb: None,
        act: Act::PageNumbering(mode),
    };
    entries.push(MenuEntry::Sub {
        label: tr("Page Numbering"),
        enabled: true,
        items: vec![numbering("Section Numbering", "section", !absolute), numbering("Absolute Numbering", "absolute", absolute)],
    });
    entries.push(MenuEntry::item(tr("Panel Options…"), Act::PanelOptions));
    entries
}

/// The pages Delete Page, the first of `entries` that deletes any, acts on.
#[cfg(test)]
pub(super) fn deleted_by(entries: &[MenuEntry]) -> Vec<usize> {
    let deleted = entries.iter().find_map(|entry| match entry {
        MenuEntry::Item { act: Act::DeletePages(pages), .. } => Some(pages.clone()),
        _ => None,
    });
    deleted.unwrap()
}

/// The parents `entries`, submenus included, act on.
#[cfg(test)]
pub(super) fn parents_of(entries: &[MenuEntry]) -> Vec<SpreadId> {
    entries
        .iter()
        .flat_map(|entry| match entry {
            MenuEntry::Sub { items, .. } => parents_of(items),
            MenuEntry::Item { act, .. } | MenuEntry::Choice { act, .. } => match act {
                Act::Parent(ParentAct::Options(id)) => vec![*id],
                Act::Parent(ParentAct::Duplicate(ids) | ParentAct::Delete(ids) | ParentAct::Move(ids) | ParentAct::Items { target: LabelTarget::Parents(ids), .. })
                | Act::ColorLabel { target: LabelTarget::Parents(ids), .. } => ids.clone(),
                _ => Vec::new(),
            },
            MenuEntry::Sep => Vec::new(),
        })
        .collect()
}
