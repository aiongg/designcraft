//! The rows of the Swatches panel: which swatches and colour groups it lists, in which order, and where a drag of them
//! lands. Built from a swatch list and its groups, so any holder of the two can show them.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use craft_behavior::{DisplayOrder, ItemSource};
use craft_ui_widgets::contract::{DropAt, ReorderMove};
use craft_ui_widgets::tile_grid::TileGroup;
use designcraft_color::{Swatch, SwatchValue};
use designcraft_doc::{ColorGroup, Document};
use designcraft_engine::cmd::Formula;
use egui::Color32;

use super::marks::{Corner, RowMarks, corner, row_marks};
use super::spots::Spots;
use super::view::SwatchFilter;
use crate::DesignApp;
use crate::list_select::DocKey;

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
pub(super) struct Rows {
    rows: Vec<RowData>,
    /// The first row of each key.
    at: HashMap<RowKey, usize>,
    /// The rows that are swatches: the tiles of the chip sizes.
    tiles: Vec<usize>,
    filter: SwatchFilter,
    spots: Arc<Spots>,
}

impl Rows {
    fn new(rows: Vec<RowData>, filter: SwatchFilter, spots: Arc<Spots>) -> Self {
        let mut at = HashMap::with_capacity(rows.len());
        for (i, row) in rows.iter().enumerate() {
            at.entry(row.key.clone()).or_insert(i);
        }
        let tiles = rows.iter().enumerate().filter(|(_, row)| matches!(row.kind, RowKind::Swatch(_))).map(|(i, _)| i).collect();
        Rows { rows, at, tiles, filter, spots }
    }
}

impl DisplayOrder<RowKey> for Rows {
    fn len(&self) -> usize {
        self.rows.len()
    }

    fn key(&self, at: usize) -> RowKey {
        self.rows[at].key.clone()
    }

    fn index_of(&self, key: &RowKey) -> Option<usize> {
        self.at.get(key).copied()
    }

    fn depth(&self, at: usize) -> usize {
        self.rows.get(at).map_or(0, |row| row.key.depth())
    }

    fn has_children(&self, at: usize) -> bool {
        self.rows.get(at).is_some_and(|row| matches!(row.kind, RowKind::Group { .. }))
    }

    fn open(&self, at: usize) -> bool {
        self.rows.get(at).is_some_and(|row| matches!(row.kind, RowKind::Group { open: true, .. }))
    }

    fn text(&self, at: usize) -> Option<Cow<'_, str>> {
        self.rows.get(at).map(|row| Cow::Borrowed(row.key.name()))
    }
}

impl ItemSource<RowKey> for Rows {}

/// The swatch rows alone, in the same order: the tiles of the chip sizes, whose grid adds the group rows itself.
pub(super) struct Tiles<'r>(&'r Rows);

impl<'r> Tiles<'r> {
    /// The tile of `key`.
    pub(super) fn of(&self, key: &RowKey) -> Option<(&'r RowKey, &'r SwatchRow)> {
        let row = self.0.get(self.0.index_of(key)?)?;
        match &row.kind {
            RowKind::Swatch(swatch) => Some((&row.key, swatch)),
            RowKind::Group { .. } => None,
        }
    }

    fn row(&self, at: usize) -> Option<&'r RowData> {
        self.0.get(*self.0.tiles.get(at)?)
    }
}

impl DisplayOrder<RowKey> for Tiles<'_> {
    fn len(&self) -> usize {
        self.0.tiles.len()
    }

    fn key(&self, at: usize) -> RowKey {
        self.0.rows[self.0.tiles[at]].key.clone()
    }

    fn index_of(&self, key: &RowKey) -> Option<usize> {
        self.0.tiles.binary_search(&self.0.index_of(key)?).ok()
    }

    fn text(&self, at: usize) -> Option<Cow<'_, str>> {
        self.row(at).map(|row| Cow::Borrowed(row.key.name()))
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
        self.rows.get(at)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &RowData> {
        self.rows.iter()
    }

    /// The swatches a placed graphic defines.
    pub(super) fn placed(&self) -> &BTreeSet<String> {
        self.spots.placed()
    }

    /// How spot colour `name` of `doc`, the document of these rows, is mixed and prints.
    pub(super) fn formula(&self, doc: &Document, name: &str) -> Option<&Formula> {
        self.spots.formula(doc, name)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub(super) fn keys(&self) -> impl Iterator<Item = &RowKey> {
        self.rows.iter().map(|row| &row.key)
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
        Tiles(self)
    }

    /// The colour groups over the runs of [`Self::tiles`] they hold; `count` words how many swatches one has.
    pub(super) fn tile_groups(&self, count: impl Fn(usize) -> String) -> Vec<TileGroup<RowKey>> {
        let mut groups: Vec<TileGroup<RowKey>> = Vec::new();
        let mut tiles = 0;
        for row in &self.rows {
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
        let special = keys.iter().filter_map(|key| self.get(self.index_of(key)?)).any(RowData::locked);
        keys.iter().any(|key| key.swatch().is_some()) && !special
    }

    /// Whether the rows `keys` may move ahead of row `insert`: nothing goes ahead of a special swatch, nor above the first
    /// group where only groups show. A folder doesn't move, and rows with one among them would land by the wrong place.
    pub(super) fn takes(&self, keys: &[RowKey], insert: usize) -> bool {
        let moving: HashSet<&RowKey> = keys.iter().collect();
        let next = self.rows.iter().skip(insert).find(|row| !moving.contains(&row.key));
        self.movable(keys)
            && keys.iter().all(|key| key.swatch().is_some())
            && !next.is_some_and(RowData::locked)
            && !(self.groups_only() && insert == 0)
    }

    pub(super) fn groups_only(&self) -> bool {
        self.filter == SwatchFilter::Groups
    }

    /// Whether the place ahead of row `insert` is the one right under the folder row `over`. A drop there is one onto
    /// the folder ([`Self::takes_into`]), at the end of its group; the place ahead of its first swatch is over that one.
    pub(super) fn under_folder(&self, over: Option<&RowKey>, insert: usize) -> bool {
        let above = insert.checked_sub(1).and_then(|at| self.rows.get(at)).map(|row| &row.key);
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
        let moved: HashSet<&RowKey> = mv.keys.iter().collect();
        let stay: Vec<&RowKey> = self.keys().filter(|key| !moved.contains(key)).collect();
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
/// shows a group only when one of its swatches shows; the groups' own shows them all, and no top level. `inks`: of a print
/// document, whose chips blend Lab stops as inks. `spots` are those of the document `swatches` are in.
pub(super) fn rows(
    swatches: &[Swatch],
    groups: &[ColorGroup],
    inks: bool,
    filter: SwatchFilter,
    open: &dyn Fn(&str) -> bool,
    spots: Arc<Spots>,
) -> Rows {
    let grouped: HashSet<&str> = groups.iter().flat_map(|g| g.swatches.iter().map(String::as_str)).collect();
    let mut by_name: HashMap<&str, &Swatch> = HashMap::new();
    for w in swatches {
        by_name.entry(w.name.as_str()).or_insert(w);
    }
    let find = |name: &str| by_name.get(name).copied();
    let shown = |w: &Swatch| !w.hidden && filter.shows(w.kind());
    let row = |w: &Swatch, group: Option<&str>| RowData {
        key: RowKey::Swatch { group: group.map(str::to_owned), name: w.name.clone() },
        kind: RowKind::Swatch(SwatchRow {
            chip: crate::widgets::swatch_colors_with(&find, &w.name, 1.0, inks),
            marks: row_marks(w, spots.placed().contains(&w.name), &find),
            corner: corner(w, &find),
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
    Rows::new(out, filter, spots)
}

/// Whether `filter` lists a colour group none of whose swatches it shows.
fn shows_empty_groups(filter: SwatchFilter) -> bool {
    matches!(filter, SwatchFilter::All | SwatchFilter::Groups)
}

/// What the rows depend on.
#[derive(Clone, PartialEq)]
struct RowsKey {
    /// The document, its state and its copy in memory.
    doc: (DocKey, u64, usize),
    filter: SwatchFilter,
    open: Vec<bool>,
    /// The colour settings the chips are shown through.
    colors: u64,
}

/// The rows of `doc`, the list `identity` at document revision `revision`, kept from pass to pass until something they
/// show changes.
pub(super) fn cached(ctx: &egui::Context, doc: &Arc<Document>, (identity, revision): (DocKey, u64), filter: SwatchFilter) -> Arc<Rows> {
    let open = |group: &str| group_open(ctx, group);
    let key = RowsKey {
        doc: (identity, revision, Arc::as_ptr(doc) as usize),
        filter,
        open: doc.color_groups.iter().map(|g| open(&g.name)).collect(),
        colors: designcraft_color::cms::generation(),
    };
    let id = egui::Id::unique("swatches-rows");
    let last = ctx.data(|d| d.get_temp::<(RowsKey, Arc<Rows>)>(id));
    if let Some((held, rows)) = &last
        && *held == key
    {
        return rows.clone();
    }
    let spots = Spots::of(doc, key.colors, last.as_ref().map(|(_, rows)| &rows.spots));
    let inks = doc.settings.intent == designcraft_doc::Intent::Print;
    let rows = Arc::new(rows(&doc.swatches, &doc.color_groups, inks, filter, &open, spots));
    ctx.data_mut(|d| d.insert_temp(id, (key, rows.clone())));
    rows
}

/// Drops from the selection in the list shown the rows that are gone and those the filter hides. A folded group's
/// swatches still stand in the list.
pub(super) fn settle(app: &mut DesignApp) {
    let filter = app.ui.swatches_view.filter;
    let (doc, identity) = super::defaults::shown(app);
    let list = app.ui.lists.swatches.of(identity);
    if list.bound().items.is_empty() {
        return list.settle(|_| true);
    }
    let mut by_name: HashMap<&str, &Swatch> = HashMap::new();
    for w in &doc.swatches {
        by_name.entry(w.name.as_str()).or_insert(w);
    }
    let shown = |name: &str| by_name.get(name).is_some_and(|w| !w.hidden && filter.shows(w.kind()));
    let members: HashSet<(&str, &str)> = doc.color_groups.iter().flat_map(|g| g.swatches.iter().map(|w| (g.name.as_str(), w.as_str()))).collect();
    let grouped: HashSet<&str> = members.iter().map(|(_, name)| *name).collect();
    let folders: HashSet<&str> = doc
        .color_groups
        .iter()
        .filter(|g| shows_empty_groups(filter) || g.swatches.iter().any(|name| shown(name)))
        .map(|g| g.name.as_str())
        .collect();
    list.settle(|key| match key {
        RowKey::Group(group) => folders.contains(group.as_str()),
        RowKey::Swatch { group: Some(group), name } => shown(name) && members.contains(&(group.as_str(), name.as_str())),
        RowKey::Swatch { group: None, name } => filter != SwatchFilter::Groups && shown(name) && !grouped.contains(name.as_str()),
    });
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
    let mut seen = HashSet::new();
    keys.into_iter().filter_map(RowKey::swatch).filter(|name| seen.insert(*name)).map(str::to_owned).collect()
}
