//! The rows of the Swatches panel: which swatches and colour groups it lists, in which order, and where a drag of them
//! lands. Built from a swatch list and its groups, so any holder of the two can show them.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use craft_behavior::{DisplayOrder, ItemSource};
use craft_ui_widgets::contract::{DropAt, ReorderMove};
use craft_ui_widgets::tile_grid::TileGroup;
use designcraft_color::{Swatch, SwatchValue};
use designcraft_doc::{ColorGroup, Document};
use egui::Color32;

use super::marks::{Corner, RowMarks, corner, row_marks};
use super::view::SwatchFilter;
use crate::DesignApp;

/// A row of the swatch list: a swatch (top level, or in the colour group `group`) or a colour group's folder.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RowKey {
    Swatch { group: Option<String>, name: String },
    Group(String),
}

impl RowKey {
    pub fn swatch(&self) -> Option<&str> {
        match self {
            RowKey::Swatch { name, .. } => Some(name),
            RowKey::Group(_) => None,
        }
    }

    pub(super) fn name(&self) -> &str {
        match self {
            RowKey::Swatch { name, .. } | RowKey::Group(name) => name,
        }
    }

    /// The row's depth in the tree: a colour group's swatches stand under its folder.
    pub(super) fn depth(&self) -> usize {
        match self {
            RowKey::Swatch { group: Some(_), .. } => 1,
            RowKey::Swatch { group: None, .. } | RowKey::Group(_) => 0,
        }
    }
}

/// What a swatch's row or tile shows.
#[derive(Clone, Debug)]
pub(super) struct SwatchRow {
    /// The chip's colour, or a gradient's ramp.
    pub(super) chip: (Option<Color32>, Option<crate::widgets::ChipGradient>),
    pub(super) marks: RowMarks,
    /// The mark in the chip's corner where no mark columns show.
    pub(super) corner: Option<Corner>,
    /// A tint's percentage, else empty.
    pub(super) percent: String,
    /// A special swatch: it keeps its place, and nothing goes ahead of it.
    locked: bool,
}

pub(super) enum RowKind {
    Swatch(SwatchRow),
    /// `members` counts the group's swatches, with those the filter hides.
    Group {
        open: bool,
        members: usize,
    },
}

pub(super) struct RowData {
    pub(super) key: RowKey,
    pub(super) kind: RowKind,
}

impl RowData {
    fn locked(&self) -> bool {
        matches!(&self.kind, RowKind::Swatch(SwatchRow { locked: true, .. }))
    }
}

/// The rows in display order: the swatches outside colour groups, then each group and, while it is open, its
/// swatches. Under [`SwatchFilter::Groups`] there is no top level.
pub(super) struct Rows(Vec<RowData>, SwatchFilter);

impl DisplayOrder<RowKey> for Rows {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn key(&self, at: usize) -> RowKey {
        self.0[at].key.clone()
    }

    fn index_of(&self, key: &RowKey) -> Option<usize> {
        self.0.iter().position(|row| row.key == *key)
    }

    fn depth(&self, at: usize) -> usize {
        self.0.get(at).map_or(0, |row| row.key.depth())
    }

    fn has_children(&self, at: usize) -> bool {
        self.0.get(at).is_some_and(|row| matches!(row.kind, RowKind::Group { .. }))
    }

    fn open(&self, at: usize) -> bool {
        self.0.get(at).is_some_and(|row| matches!(row.kind, RowKind::Group { open: true, .. }))
    }

    fn text(&self, at: usize) -> Option<Cow<'_, str>> {
        self.0.get(at).map(|row| Cow::Borrowed(row.key.name()))
    }
}

impl ItemSource<RowKey> for Rows {}

/// The swatch rows alone, in the same order: the tiles of the chip sizes, whose grid adds the group rows itself.
pub(super) struct Tiles<'r>(Vec<(&'r RowKey, &'r SwatchRow)>);

impl<'r> Tiles<'r> {
    /// The tile of `key`.
    pub(super) fn of(&self, key: &RowKey) -> Option<(&'r RowKey, &'r SwatchRow)> {
        self.0.iter().find(|(held, _)| *held == key).copied()
    }
}

impl DisplayOrder<RowKey> for Tiles<'_> {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn key(&self, at: usize) -> RowKey {
        self.0[at].0.clone()
    }

    fn index_of(&self, key: &RowKey) -> Option<usize> {
        self.0.iter().position(|(held, _)| *held == key)
    }

    fn text(&self, at: usize) -> Option<Cow<'_, str>> {
        self.0.get(at).map(|(key, _)| Cow::Borrowed(key.name()))
    }
}

impl ItemSource<RowKey> for Tiles<'_> {}

/// Where dragged swatches go: ahead of `before`, or at the end, in colour group `group` or at the top level.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Landing {
    pub(super) before: Option<String>,
    pub(super) group: Option<String>,
}

impl Rows {
    pub(super) fn get(&self, at: usize) -> Option<&RowData> {
        self.0.get(at)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &RowData> {
        self.0.iter()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn keys(&self) -> impl Iterator<Item = &RowKey> {
        self.0.iter().map(|row| &row.key)
    }

    /// The first row of the swatch `name`.
    pub(super) fn of_swatch(&self, name: &str) -> Option<RowKey> {
        self.keys().find(|key| key.swatch() == Some(name)).cloned()
    }

    /// The first swatch row in colour group `group`.
    pub(super) fn first_in(&self, group: &str) -> Option<RowKey> {
        self.keys().find(|key| matches!(key, RowKey::Swatch { group: Some(held), .. } if held == group)).cloned()
    }

    pub(super) fn tiles(&self) -> Tiles<'_> {
        Tiles(
            self.0
                .iter()
                .filter_map(|row| match &row.kind {
                    RowKind::Swatch(swatch) => Some((&row.key, swatch)),
                    RowKind::Group { .. } => None,
                })
                .collect(),
        )
    }

    /// The colour groups over the runs of [`Self::tiles`] they hold; `count` words how many swatches one has.
    pub(super) fn tile_groups(&self, count: impl Fn(usize) -> String) -> Vec<TileGroup<RowKey>> {
        let mut groups: Vec<TileGroup<RowKey>> = Vec::new();
        let mut tiles = 0;
        for row in &self.0 {
            match &row.kind {
                RowKind::Group { open, members } => {
                    groups.push(TileGroup::new(row.key.clone(), tiles, 0, row.key.name()).open(*open).selectable().detail(count(*members)));
                }
                RowKind::Swatch(_) => {
                    tiles += 1;
                    if let Some(group) = groups.last_mut() {
                        group.count += 1;
                    }
                }
            }
        }
        groups
    }

    /// Whether the rows `keys` can be dragged elsewhere: there is a swatch among them and no special one.
    fn movable(&self, keys: &[RowKey]) -> bool {
        keys.iter().any(|key| key.swatch().is_some()) && !self.0.iter().any(|row| keys.contains(&row.key) && row.locked())
    }

    /// Whether the rows `keys` may move ahead of row `insert`: nothing goes ahead of a special swatch, nor above the first
    /// group where only groups show. A folder doesn't move, and rows with one among them would land by the wrong place.
    pub(super) fn takes(&self, keys: &[RowKey], insert: usize) -> bool {
        let next = self.0.iter().skip(insert).find(|row| !keys.contains(&row.key));
        self.movable(keys)
            && keys.iter().all(|key| key.swatch().is_some())
            && !next.is_some_and(RowData::locked)
            && !(self.groups_only() && insert == 0)
    }

    pub(super) fn groups_only(&self) -> bool {
        self.1 == SwatchFilter::Groups
    }

    /// Whether the place ahead of row `insert` is the one right under the folder row `over`. A drop there is one onto
    /// the folder ([`Self::takes_into`]), at the end of its group; the place ahead of its first swatch is over that one.
    pub(super) fn under_folder(&self, over: Option<&RowKey>, insert: usize) -> bool {
        let above = insert.checked_sub(1).and_then(|at| self.0.get(at)).map(|row| &row.key);
        matches!(over, Some(RowKey::Group(_))) && over == above
    }

    /// Whether the rows `keys` may be dropped onto the row `at`: on a colour group's folder.
    pub(super) fn takes_into(&self, keys: &[RowKey], at: &DropAt<RowKey>) -> bool {
        matches!(at, DropAt::Onto(RowKey::Group(_))) && self.movable(keys)
    }

    /// Where the move `mv` puts its swatches. A tree says which group they land in; a grid (`tree` false) leaves that to
    /// the row they land beside. A folder that shows no swatch, folded or empty, is stepped over: what lands under it is
    /// at the top level.
    ///
    /// Adapted from Skylar Taylor's drag reorder (storytold/designcraft#3957).
    pub(super) fn landing(&self, groups: &[ColorGroup], mv: &ReorderMove<RowKey>, tree: bool) -> Landing {
        // `to` counts the rows that stay once the moved ones are taken out.
        let stay: Vec<&RowKey> = self.keys().filter(|key| !mv.keys.contains(key)).collect();
        let next = stay.get(mv.to).copied();
        let prev = mv.to.checked_sub(1).and_then(|at| stay.get(at)).copied();
        let group = match (tree, &mv.parent) {
            (true, Some(RowKey::Group(group))) => Some(group.clone()),
            (true, _) => None,
            (false, _) => match (next, prev) {
                (Some(RowKey::Swatch { group, .. }), _) | (_, Some(RowKey::Swatch { group, .. })) => group.clone(),
                (_, Some(RowKey::Group(group))) if self.first_in(group).is_some() => Some(group.clone()),
                _ => None,
            },
        };
        let before = match (next, prev, &group) {
            (Some(RowKey::Swatch { group: held, name }), _, _) if *held == group => Some(name.clone()),
            // All the swatches the folder shows move: ahead of those of its group that the filter hides.
            (_, Some(RowKey::Group(folder)), Some(group)) if folder == group => {
                let moving = |name: &str| mv.keys.iter().any(|key| key.swatch() == Some(name));
                groups.iter().find(|g| g.name == *group).and_then(|g| g.swatches.iter().find(|name| !moving(name))).cloned()
            }
            _ => None,
        };
        Landing { before, group }
    }
}

/// The temp-data key of a colour group's open state.
fn open_id(group: &str) -> egui::Id {
    egui::Id::unique(("color_group_open", group))
}

pub(super) fn group_open(ctx: &egui::Context, group: &str) -> bool {
    ctx.data(|d| d.get_temp::<bool>(open_id(group))).unwrap_or(true)
}

pub(super) fn set_group_open(ctx: &egui::Context, group: &str, open: bool) {
    ctx.data_mut(|d| d.insert_temp(open_id(group), open));
}

/// The rows of `swatches` and `groups` that `filter` shows; `open` says which groups are unfolded. A filter for one type
/// shows a group only when one of its swatches shows; the groups' own shows them all, and no top level.
pub(super) fn rows(swatches: &[Swatch], groups: &[ColorGroup], filter: SwatchFilter, open: &dyn Fn(&str) -> bool) -> Rows {
    let grouped: HashSet<&str> = groups.iter().flat_map(|g| g.swatches.iter().map(String::as_str)).collect();
    let mut by_name: HashMap<&str, &Swatch> = HashMap::new();
    for w in swatches {
        by_name.entry(w.name.as_str()).or_insert(w);
    }
    let shown = |w: &Swatch| !w.hidden && filter.shows(w.kind());
    let row = |w: &Swatch, group: Option<&str>| RowData {
        key: RowKey::Swatch { group: group.map(str::to_owned), name: w.name.clone() },
        kind: RowKind::Swatch(SwatchRow {
            chip: crate::widgets::swatch_colors_in(swatches, &w.name, 1.0),
            marks: row_marks(w, swatches),
            corner: corner(w, swatches),
            percent: match &w.value {
                SwatchValue::Tint { tint, .. } => format!("{:.0}%", tint * 100.0),
                _ => String::new(),
            },
            locked: w.locked,
        }),
    };
    let groups_only = filter == SwatchFilter::Groups;
    let mut out: Vec<RowData> =
        swatches.iter().filter(|w| !groups_only && shown(w) && !grouped.contains(w.name.as_str())).map(|w| row(w, None)).collect();
    for g in groups {
        let held: Vec<&Swatch> = g.swatches.iter().filter_map(|n| by_name.get(n.as_str()).copied()).filter(|w| !w.hidden).collect();
        let count = held.len();
        let members: Vec<&Swatch> = held.into_iter().filter(|w| shown(w)).collect();
        if members.is_empty() && !shows_empty_groups(filter) {
            continue;
        }
        let open = open(&g.name);
        out.push(RowData { key: RowKey::Group(g.name.clone()), kind: RowKind::Group { open, members: count } });
        if open {
            out.extend(members.into_iter().map(|w| row(w, Some(&g.name))));
        }
    }
    Rows(out, filter)
}

/// Whether `filter` lists a colour group none of whose swatches it shows.
fn shows_empty_groups(filter: SwatchFilter) -> bool {
    matches!(filter, SwatchFilter::All | SwatchFilter::Groups)
}

/// Whether the row `key` stands in the list of `swatches` and `groups` that `filter` shows. A folded group's swatches
/// still stand in it.
pub(super) fn listed(swatches: &[Swatch], groups: &[ColorGroup], filter: SwatchFilter, key: &RowKey) -> bool {
    let shown = |name: &str| swatches.iter().find(|w| w.name == name).is_some_and(|w| !w.hidden && filter.shows(w.kind()));
    match key {
        RowKey::Group(group) => groups.iter().any(|g| g.name == *group && (shows_empty_groups(filter) || g.swatches.iter().any(|name| shown(name)))),
        RowKey::Swatch { group: Some(group), name } => shown(name) && groups.iter().any(|g| g.name == *group && g.swatches.contains(name)),
        RowKey::Swatch { group: None, name } => filter != SwatchFilter::Groups && shown(name) && !groups.iter().any(|g| g.swatches.contains(name)),
    }
}

/// Drops from the selection in the list shown the rows that are gone and those the filter hides.
pub(super) fn settle(app: &mut DesignApp) {
    let filter = app.ui.swatches_view.filter;
    let (doc, identity) = super::defaults::shown(app);
    app.ui.lists.swatches.of(identity).settle(|key| listed(&doc.swatches, &doc.color_groups, filter, key));
}

/// The row of the listed swatch `name` of `doc`.
pub(super) fn row_key(doc: &Document, name: &str) -> Option<RowKey> {
    doc.swatch(name).filter(|w| !w.hidden)?;
    let group = doc.color_groups.iter().find(|g| g.swatches.iter().any(|w| w == name)).map(|g| g.name.clone());
    Some(RowKey::Swatch { group, name: name.to_owned() })
}

/// The colour groups whose rows are among `keys`, in their order.
pub(super) fn group_names<'k>(keys: impl IntoIterator<Item = &'k RowKey>) -> Vec<String> {
    let name = |key: &RowKey| match key {
        RowKey::Group(name) => Some(name.clone()),
        RowKey::Swatch { .. } => None,
    };
    keys.into_iter().filter_map(name).collect()
}

/// The swatch names of `keys`, each once, in their order; group rows are left out.
pub(super) fn swatch_names<'k>(keys: impl IntoIterator<Item = &'k RowKey>) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for name in keys.into_iter().filter_map(RowKey::swatch) {
        if !names.iter().any(|n| n == name) {
            names.push(name.to_owned());
        }
    }
    names
}
