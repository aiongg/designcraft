//! Pages panel: parents at the top, document spreads with live thumbnails below.

use designcraft_doc::SpreadId;
#[cfg(test)]
use designcraft_doc::{Document, PageId};
use egui::Color32;
use serde_json::json;

use self::menu::{Act, MenuEntry, empty_entries, layout_entries, page_entries, parent_menu_entries};
pub(super) use self::selection::{
    clear_page_selection, select_page_range, select_single_page, select_spread_pages, selected_pages, toggle_page_selection,
};
pub(crate) use self::selection::{explicit_selection, reconcile_selection, select_parent, selected_parent, target_parent};
#[cfg(all(test, not(target_arch = "wasm32")))]
use self::thumbs::{MAX_IN_FLIGHT, begin, ended};
#[cfg(test)]
use self::thumbs::{THUMB_QUIET_SECS, THUMB_REFRESHES_PER_FRAME, THUMB_RENDERS, THUMBS, ThumbClock, ThumbKey};
use self::thumbs::{ThumbOf, thumb};
#[cfg(not(target_arch = "wasm32"))]
use self::thumbs::{inline, worker};
use crate::DesignApp;

/// Thumbnail sizes of the Pages panel (Panel Options › Size), InDesign's six.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IconSize {
    ExtraSmall,
    #[default]
    Small,
    Medium,
    Large,
    ExtraLarge,
    Jumbo,
}

impl IconSize {
    pub const ALL: [IconSize; 6] = [IconSize::ExtraSmall, IconSize::Small, IconSize::Medium, IconSize::Large, IconSize::ExtraLarge, IconSize::Jumbo];

    pub fn label(self) -> &'static str {
        match self {
            IconSize::ExtraSmall => "Extra Small",
            IconSize::Small => "Small",
            IconSize::Medium => "Medium",
            IconSize::Large => "Large",
            IconSize::ExtraLarge => "Extra Large",
            IconSize::Jumbo => "Jumbo",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            IconSize::ExtraSmall => "extraSmall",
            IconSize::Small => "small",
            IconSize::Medium => "medium",
            IconSize::Large => "large",
            IconSize::ExtraLarge => "extraLarge",
            IconSize::Jumbo => "jumbo",
        }
    }

    pub fn from_key(k: &str) -> Option<IconSize> {
        IconSize::ALL.into_iter().find(|s| s.key() == k)
    }

    /// Height of a page thumbnail.
    fn page_h(self) -> f32 {
        [14.0, 24.0, THUMB_H, 55.0, 80.0, 120.0][self as usize]
    }

    /// Height of a parent row.
    fn row_h(self) -> f32 {
        [18.0, ROW_H, 40.0, 56.0, 76.0, 110.0][self as usize]
    }
}

/// How the Pages panel's parts share a change of the panel's height (Panel Options › Resize).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PanelResize {
    Proportional,
    PagesFixed,
    #[default]
    ParentsFixed,
}

impl PanelResize {
    pub const ALL: [PanelResize; 3] = [PanelResize::Proportional, PanelResize::PagesFixed, PanelResize::ParentsFixed];

    pub fn label(self) -> &'static str {
        match self {
            PanelResize::Proportional => "Proportional",
            PanelResize::PagesFixed => "Pages Fixed",
            PanelResize::ParentsFixed => "Parents Fixed",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            PanelResize::Proportional => "proportional",
            PanelResize::PagesFixed => "pagesFixed",
            PanelResize::ParentsFixed => "parentsFixed",
        }
    }

    pub fn from_key(k: &str) -> Option<PanelResize> {
        PanelResize::ALL.into_iter().find(|s| s.key() == k)
    }
}

/// The Pages panel's Panel Options, as InDesign's (kept with the UI settings).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PanelOptions {
    /// Which state icons the thumbnails show.
    pub icon_transparency: bool,
    pub icon_transition: bool,
    pub icon_rotated: bool,
    pub page_size: IconSize,
    /// One spread to a row; off, spreads lie side by side and wrap.
    pub pages_vertical: bool,
    pub page_thumbnails: bool,
    pub parent_size: IconSize,
    pub parent_thumbnails: bool,
    pub parents_vertical: bool,
    pub pages_on_top: bool,
    pub resize: PanelResize,
}

impl Default for PanelOptions {
    fn default() -> Self {
        PanelOptions {
            icon_transparency: true,
            icon_transition: true,
            icon_rotated: true,
            page_size: IconSize::Medium,
            pages_vertical: true,
            page_thumbnails: true,
            parent_size: IconSize::Small,
            parent_thumbnails: true,
            parents_vertical: true,
            pages_on_top: false,
            resize: PanelResize::ParentsFixed,
        }
    }
}

/// What is being dragged in the Pages panel.
#[derive(Clone, Debug, PartialEq)]
enum PageDrag {
    /// Document pages (sorted, deduplicated 0-based absolute indices).
    Pages(Vec<usize>),
    /// A parent (`None` = [None]) and the page indices that were selected when the drag started.
    Parent { parent: Option<SpreadId>, pages: Vec<usize> },
}

/// The footer: page count and buttons, always at the panel's bottom.
const FOOTER_H: f32 = 28.0;
/// The draggable rule between the parents and the pages.
const DIVIDER_H: f32 = 9.0;
/// Parent rows shown at first; the divider shows more.
const PARENTS_DEFAULT_ROWS: f32 = 4.5;
/// Selected-page tint (multiplied over the thumbnail).
const SELECTED_TINT: Color32 = Color32::from_rgb(0x88, 0xc7, 0xfb);
/// Page-number badge of the selected page.
const BADGE: Color32 = Color32::from_rgb(0x2f, 0x73, 0xe0);
/// Thumbnail height (InDesign: about 28×37 pt for Letter).
const THUMB_H: f32 = 37.0;
/// Parent rows.
const ROW_H: f32 = 29.0;
/// The New Parent row under the parents.
const NEW_PARENT_H: f32 = 20.0;
/// An alternate layout's column: its header's height and the narrowest column.
const LAYOUT_HEADER_H: f32 = 34.0;
const LAYOUT_COL_MIN: f32 = 96.0;

/// A spread's label under its thumbnails, as InDesign's: one name for a single page, "2–3" for
/// pages numbered on in one section (an en dash), and the names apart ("2, 1", "8, A") when a section starts
/// inside the spread.
/// The names read left to right as the thumbnails are drawn, so a spread bound right to left
/// lists its second page first.
///
/// With it, the characters that stand for the page `target`: its name, or the dash for a page a range leaves out.
pub(crate) fn spread_label(
    app: &DesignApp,
    doc: &designcraft_doc::Document,
    (first, n): (usize, usize),
    target: Option<usize>,
) -> (String, Option<std::ops::Range<usize>>) {
    let mut order: Vec<usize> = (first..first + n).collect();
    // In the order the thumbnails are drawn: by each page's x (a right-to-left pair shows its second page on the left).
    if let Some(sp) = doc.page_loc(first).and_then(|(si, _)| doc.spreads.get(si)) {
        let x = |abs: usize| sp.pages.get(abs.saturating_sub(first)).map_or(0.0, |p| p.x);
        order.sort_by(|&a, &b| x(a).total_cmp(&x(b)));
    }
    let starts = |abs: usize| abs == 0 || doc.sections.iter().any(|s| s.start == abs);
    let apart = !app.session.prefs.absolute_page_numbers && (first + 1..first + n).any(starts);
    if !apart && order.len() > 2 {
        order.drain(1..order.len() - 1);
    }
    let target = target.filter(|abs| (first..first + n).contains(abs));
    let mut text = String::new();
    let (mut chars, mut mark, mut dash) = (0, None, None);
    for (at, abs) in order.into_iter().enumerate() {
        if at > 0 {
            let between = if apart { ", " } else { "\u{2013}" };
            text.push_str(between);
            dash = Some(chars..chars + between.chars().count());
            chars += between.chars().count();
        }
        let name = app.session.page_label(abs);
        let len = name.chars().count();
        if target == Some(abs) {
            mark = Some(chars..chars + len);
        }
        text.push_str(&name);
        chars += len;
    }
    (text, mark.or(dash.filter(|_| target.is_some())))
}

/// A row of the Pages panel's parents list: [None] (`parent` = `None`) or a parent.
struct ParentRow {
    label: String,
    prefix: Option<String>,
    /// Index in `doc.parents` and id.
    parent: Option<(usize, SpreadId)>,
    /// Page outlines (left, width) and the icon's width, for an icon 1 high.
    pages: Vec<(f32, f32)>,
    unit_w: f32,
}

impl ParentRow {
    /// A parent's row, from the spread's own pages; blank pages of `aspect` when it has no size.
    fn new(i: usize, sp: &designcraft_doc::Spread, aspect: f32) -> ParentRow {
        let b = sp.bounds();
        let (pages, unit_w) = if b.width() > 0.0 && b.height() > 0.0 && b.width().is_finite() && b.height().is_finite() {
            let k = 1.0 / b.height();
            (sp.pages.iter().map(|p| (((p.x - b.x0) * k) as f32, (p.width * k) as f32)).collect(), (b.width() * k) as f32)
        } else {
            let n = sp.pages.len().max(1);
            ((0..n).map(|k| (aspect * k as f32, aspect)).collect(), aspect * n as f32)
        };
        ParentRow {
            label: sp.parent.as_ref().map(|i| i.label()).unwrap_or_default(),
            prefix: sp.parent.as_ref().map(|i| i.prefix.clone()),
            parent: Some((i, sp.id)),
            pages,
            unit_w,
        }
    }

    /// Whether the row's parent is the one the panel has chosen: the targeted one while parents are edited, else the one
    /// clicked.
    fn chosen(&self, p: &Plan) -> bool {
        self.parent.is_some_and(|(i, id)| p.cur_parent == Some(i) || p.selected_parent == Some(id))
    }

    fn none(aspect: f32) -> ParentRow {
        ParentRow { label: "[None]".into(), prefix: None, parent: None, pages: vec![(0.0, aspect)], unit_w: aspect }
    }
}

/// What the Pages panel shows this frame and how its parts share the room.
struct Plan {
    /// The document's uid and revision.
    version: (u64, u64),
    editing_parents: bool,
    /// The [None] row, then each parent.
    rows: Vec<ParentRow>,
    /// A parent has a colour label, so every parent's icon keeps room for one under it.
    parent_labels: bool,
    opts: PanelOptions,
    /// A parent's row and the height of its icon.
    row_h: f32,
    icon_h: f32,
    parent_thumbnails: bool,
    /// How far the divider can move, and the heights the parents and the pages get.
    parents_min: f32,
    parents_max: f32,
    parents_h: f32,
    space: f32,
    pages_h: f32,
    /// The targeted page, while document pages are edited.
    target: Option<usize>,
    /// The current page (the first without a target) and its spread.
    cur: usize,
    cur_spread: Option<usize>,
    /// Document pages currently selected in the Pages panel (0-based absolute indices).
    selected_pages: Vec<usize>,
    /// The parent (index in `doc.parents`) targeted while parents are edited.
    cur_parent: Option<usize>,
    /// Outside Edit Parents, the parent clicked in the list (the panel menu acts on it).
    selected_parent: Option<SpreadId>,
    tallest: f64,
    /// A page thumbnail's height.
    th: f32,
    thumbnails: bool,
    layouts: Vec<designcraft_doc::LayoutRange>,
    columns: bool,
}

/// The width of a parent's tile when the parents lie side by side (Show Vertically off): its icon and the prefix.
fn tile_width(icon_h: f32, unit_w: f32) -> f32 {
    (icon_h * unit_w + 16.0).max(44.0)
}

impl Plan {
    fn new(app: &DesignApp, ui: &egui::Ui, doc: &designcraft_doc::Document, version: (u64, u64), editing_parents: bool) -> Plan {
        let aspect = (doc.settings.page_width / doc.settings.page_height.max(1.0)) as f32;
        // While parents are edited, the row of the targeted parent is selected.
        let cur_parent = editing_parents.then(|| crate::canvas::current_parent_page(app)).flatten().map(|(i, _)| i);
        let selected_parent = selected_parent(app).filter(|id| !editing_parents && doc.parent_index(*id).is_some());
        let mut rows = vec![ParentRow::none(aspect)];
        rows.extend(doc.parents.iter().enumerate().map(|(i, p)| ParentRow::new(i, p, aspect)));
        let parent_labels = doc.parents.iter().any(|p| p.parent.as_ref().and_then(|i| i.color_label.as_ref()).is_some_and(|l| l.rgb().is_some()));
        // As in InDesign: parents and pages each scroll on their own (parents on top unless Panel
        // Options says pages), a divider between them resizes them, the footer stays at the bottom.
        let opts = app.ui.pages_panel.clone();
        let total = {
            let h = ui.available_height();
            if h.is_finite() && h < 4000.0 { h } else { 480.0 }
        }
        .max(160.0);
        let row_h = opts.parent_size.row_h();
        let icon_h = row_h - 5.0;
        // Extra Small has no room for a thumbnail; Show Thumbnails off draws blank pages.
        let parent_thumbnails = opts.parent_thumbnails && opts.parent_size != IconSize::ExtraSmall;
        let natural = if opts.parents_vertical {
            rows.len() as f32 * row_h
        } else {
            let width = (ui.available_width() - 4.0).max(1.0);
            let (mut lines, mut x) = (1.0_f32, 0.0_f32);
            for row in &rows {
                let w = tile_width(icon_h, row.unit_w) + 6.0;
                if x > 0.0 && x + w > width {
                    lines += 1.0;
                    x = 0.0;
                }
                x += w;
            }
            lines * (icon_h + 22.0)
        } + NEW_PARENT_H;
        let space = (total - FOOTER_H - DIVIDER_H).max(2.0 * ROW_H);
        let parents_max = (space - 2.0 * ROW_H).max(ROW_H);
        // A row taller than the room left (large icons in a short panel) gets that room.
        let parents_min = row_h.min(natural).min(parents_max);
        // The divider's place as last dragged, and how a change of the panel's height is shared.
        let parents_h = match app.ui.pages_parents_height {
            None => natural.min(PARENTS_DEFAULT_ROWS * ROW_H),
            Some([h, at]) => match opts.resize {
                PanelResize::ParentsFixed => h,
                PanelResize::PagesFixed => h + (space - at),
                PanelResize::Proportional => h * space / at.max(1.0),
            },
        }
        .clamp(parents_min, parents_max)
        .min(natural);
        let pages_h = (space - parents_h).max(ROW_H);
        let target = crate::canvas::current_page(app).filter(|_| !editing_parents);
        let cur = target.unwrap_or(0);
        let cur_spread = doc.page_loc(cur).map(|l| l.0);
        let selected_pages = selected_pages(app, doc, cur, editing_parents);
        let tallest = doc.spreads.iter().flat_map(|sp| sp.pages.iter().map(|p| p.height)).fold(doc.settings.page_height, f64::max).max(1.0);
        let th = opts.page_size.page_h();
        // Extra Small has no room for a thumbnail; Show Thumbnails off draws blank pages.
        let thumbnails = opts.page_thumbnails && opts.page_size != IconSize::ExtraSmall;
        let layouts = doc.layouts();
        let columns = layouts.len() > 1;
        Plan {
            version,
            editing_parents,
            rows,
            parent_labels,
            opts,
            row_h,
            icon_h,
            parent_thumbnails,
            parents_min,
            parents_max,
            parents_h,
            space,
            pages_h,
            target,
            cur,
            cur_spread,
            selected_pages,
            cur_parent,
            selected_parent,
            tallest,
            th,
            thumbnails,
            layouts,
            columns,
        }
    }

    /// One scale for the whole document (pages of their own size show in proportion): the document's page size at the
    /// panel's size, unless a taller page would pass 1.8 times it.
    fn scale(&self, doc: &designcraft_doc::Document) -> f32 {
        (self.th / doc.settings.page_height.max(1.0) as f32).min(1.8 * self.th / self.tallest as f32)
    }
}

/// Whether moving `pages` to slot `insert_at` (`0..=page_count`) leaves the page order unchanged.
pub(super) fn is_noop_move(pages: &[usize], insert_at: usize) -> bool {
    let mut sorted = pages.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let (Some(&first), Some(&last)) = (sorted.first(), sorted.last()) else {
        return true;
    };
    let contiguous = last.saturating_sub(first).saturating_add(1) == sorted.len();
    contiguous && insert_at >= first && insert_at <= last.saturating_add(1)
}

/// A resolved drop in the Pages panel: either reordering/copying page(s) to an insertion slot
/// (`0..=page_count`), or applying a parent to a target page.
enum PageDrop {
    Reorder { pages: Vec<usize>, insert_at: usize, copy: bool },
    ApplyParent { parent: Option<SpreadId>, pages: Vec<usize>, target: usize },
}

/// Applies a resolved drop: pages reorder to `insert_at` (Alt copies a page that is a spread of its own there, in one
/// undo step; non-copyable Alt-drags are rejected by the drop targets), parents apply.
fn apply_drop(app: &mut DesignApp, doc: &designcraft_doc::Document, drop: Option<PageDrop>) {
    match drop {
        Some(PageDrop::Reorder { pages, insert_at, copy }) => match pages.as_slice() {
            [from] => {
                let from = *from;
                let copy_si = copy
                    .then(|| doc.page_loc(from).and_then(|(si, _)| (doc.spreads.get(si).is_some_and(|s| s.pages.len() == 1)).then_some(si)))
                    .flatten();
                if let Some(si) = copy_si {
                    if insert_at == doc.page_count() {
                        let _ = app.run("layout.pages.duplicateSpread", json!({"spread": si, "atEnd": true}));
                    } else if doc.supports_multi_page_move() {
                        let _ = app.run("layout.pages.duplicateSpread", json!({"spread": si, "to": insert_at}));
                    }
                } else if !copy && doc.supports_multi_page_move() && !is_noop_move(&pages, insert_at) {
                    let to = insert_at.saturating_sub(usize::from(from < insert_at));
                    let _ = app.run("layout.pages.move", json!({"from": from, "to": to}));
                }
            }
            [] => {}
            _ if !copy && doc.supports_multi_page_move() && !is_noop_move(&pages, insert_at) => {
                let _ = app.run("layout.pages.move", json!({"pages": pages, "before": insert_at}));
            }
            _ => {}
        },
        Some(PageDrop::ApplyParent { parent, pages, target }) => {
            let target_pages = if pages.len() > 1 && pages.contains(&target) { pages } else { vec![target] };
            let _ = app.run("layout.pages.applyParent", json!({"pages": target_pages, "parent": parent.map(|id| id.0)}));
        }
        None => {}
    }
}

/// Adds `count` pages after page `after`, in spreads of their own: the pages of a spread that doesn't shuffle are not
/// parted, and none joins it.
pub(crate) fn add_pages(app: &mut DesignApp, after: usize, count: usize) {
    let kept = app.session.active().and_then(|st| st.doc.spreads.get(st.doc.page_loc(after)?.0)).is_some_and(|sp| !sp.allow_shuffle);
    let params = if kept { json!({"after": after, "count": count, "join": false}) } else { json!({"after": after, "count": count}) };
    let _ = app.run("layout.pages.insert", params);
}

pub fn show(app: &mut DesignApp, ui: &mut egui::Ui) {
    reconcile_selection(app);
    let Some(st) = app.session.active() else {
        state_icons::forget(ui.ctx());
        return;
    };
    // Thumbnails the background thread finished since the last frame.
    #[cfg(not(target_arch = "wasm32"))]
    if !inline() {
        worker::poll(ui.ctx());
    }
    let doc = st.doc.clone();
    let plan = Plan::new(app, ui, &doc, (st.uid, st.revision), st.editing_parents);
    framework::show(app, ui, &doc, &plan);
}

/// The panel menu's page commands, acting on the selected pages (or the current page; Delete stays disabled when selection was explicitly cleared).
pub fn panel_menu(app: &mut DesignApp, ui: &mut egui::Ui) {
    reconcile_selection(app);
    let Some(st) = app.session.active() else { return };
    let doc = st.doc.clone();
    let cur = crate::canvas::current_page(app).unwrap_or(0);
    let explicit = explicit_selection(app, &doc);
    let explicit_empty = explicit.as_ref().is_some_and(Vec::is_empty);
    let selected = explicit.unwrap_or_else(|| if !st.editing_parents && cur < doc.page_count() { vec![cur] } else { Vec::new() });
    let lead = selected.first().copied().unwrap_or(cur);
    let Some((si, _)) = doc.page_loc(lead).or_else(|| doc.page_loc(cur)) else { return };
    let layouts = doc.layouts();
    // The dock's menu button opens a framework menu: its rows are `MenuItem`s.
    framework::panel_menu(app, ui, (&doc, &layouts), &selected, (lead, si), !explicit_empty);
}

/// Panel Options…, with the panel's current options.
pub fn open_panel_options(app: &mut DesignApp) {
    let o = &app.ui.pages_panel;
    app.ui.dialog = Some(crate::dialogs::Dialog::new(
        "pagesPanelOptions",
        json!({
            "iconTransparency": o.icon_transparency, "iconTransition": o.icon_transition, "iconRotated": o.icon_rotated,
            "pageSize": o.page_size.key(), "pagesVertical": o.pages_vertical, "pageThumbnails": o.page_thumbnails,
            "parentSize": o.parent_size.key(), "parentThumbnails": o.parent_thumbnails, "parentsVertical": o.parents_vertical,
            "layout": if o.pages_on_top { "pagesOnTop" } else { "parentsOnTop" }, "resize": o.resize.key(),
        }),
    ));
}

/// The spreads holding layout `l`'s pages (every layout starts a spread of its own).
fn spread_range(doc: &designcraft_doc::Document, l: &designcraft_doc::LayoutRange) -> std::ops::Range<usize> {
    let first = doc.page_loc(l.start).map_or(doc.spreads.len(), |(si, _)| si);
    let end = l.end.checked_sub(1).and_then(|last| doc.page_loc(last)).map_or(first, |(si, _)| si.saturating_add(1));
    first..end.max(first)
}

/// The size of layout `l`'s first page, in points.
fn layout_size(doc: &designcraft_doc::Document, l: &designcraft_doc::LayoutRange) -> (f64, f64) {
    doc.page(l.start).map_or((doc.settings.page_width, doc.settings.page_height), |p| (p.width, p.height))
}

/// The layout (index into `layouts`) holding absolute page `abs`.
pub(crate) fn layout_index(layouts: &[designcraft_doc::LayoutRange], abs: usize) -> usize {
    layouts.iter().rposition(|l| l.start <= abs).unwrap_or(0)
}

/// At most `n` characters of `s`, with an ellipsis when cut.
fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { format!("{}…", s.chars().take(n.saturating_sub(1)).collect::<String>()) }
}

/// Create Alternate Layout…, from layout `k`, at its pages' other orientation.
pub(crate) fn open_create_alternate(app: &mut DesignApp, doc: &designcraft_doc::Document, layouts: &[designcraft_doc::LayoutRange], k: usize) {
    let Some(l) = layouts.get(k) else { return };
    let (w, h) = layout_size(doc, l);
    let (nw, nh) = (h, w);
    let name = format!("{} {}", l.name, if nw > nh { "H" } else { "V" });
    app.ui.dialog = Some(crate::dialogs::Dialog::new("cmd:layout.createAlternate", json!({"name": name, "width": nw, "height": nh, "from": l.name})));
}

/// Alternate Layout Options… for layout `k`: its name and page size.
pub(crate) fn open_layout_options(app: &mut DesignApp, doc: &designcraft_doc::Document, layouts: &[designcraft_doc::LayoutRange], k: usize) {
    let Some(l) = layouts.get(k) else { return };
    let (w, h) = layout_size(doc, l);
    app.ui.dialog = Some(crate::dialogs::Dialog::new(
        "cmd:layout.alternate.options",
        json!({"layout": l.name, "name": l.name, "width": w, "height": h, "sizeWas": [w, h]}),
    ));
}

/// New Parent… dialog: next free prefix, Name, Based on Parent, Number of Pages and Page Size.
pub(crate) fn open_new_parent(app: &mut DesignApp) {
    let Some(st) = app.session.active() else { return };
    let doc = &st.doc;
    let units = doc.settings.horizontal_units;
    let bases: Vec<serde_json::Value> =
        doc.parents.iter().filter_map(|p| p.parent.as_ref().map(|i| json!([p.id.0.to_string(), i.label()]))).collect();
    let pages = if doc.settings.facing_pages { 2 } else { 1 };
    let mut d = crate::dialogs::Dialog::new(
        "newParent",
        json!({
            "prefix": doc.next_parent_prefix(),
            "name": "Parent",
            "basedOn": "",
            "bases": bases,
            "pages": pages,
            "units": units,
        }),
    );
    d.unit = units;
    d.document = Some((st.uid, st.identity_epoch));
    crate::dialogs::set_exact_measure(&mut d, "width", doc.settings.page_width);
    crate::dialogs::set_exact_measure(&mut d, "height", doc.settings.page_height);
    app.ui.dialog = Some(d);
}

/// Parent Options… for parent `id`: prefix, name, Based on Parent, Number of Pages and Page Size.
pub(crate) fn open_parent_options(app: &mut DesignApp, doc: &designcraft_doc::Document, id: SpreadId) {
    let Some(sp) = doc.parent_index(id).and_then(|i| doc.parents.get(i)) else { return };
    let Some(info) = sp.parent.as_ref() else { return };
    let units = doc.settings.horizontal_units;
    let bases: Vec<serde_json::Value> =
        doc.parents.iter().filter(|p| p.id != id).filter_map(|p| p.parent.as_ref().map(|i| json!([p.id.0.to_string(), i.label()]))).collect();
    let pages = sp.pages.len().max(1);
    let uniform_size = sp.pages.first().and_then(|p0| {
        sp.pages.iter().all(|p| (p.width - p0.width).abs() < 0.01 && (p.height - p0.height).abs() < 0.01).then_some((p0.width, p0.height))
    });
    let mut d = crate::dialogs::Dialog::new(
        "parentOptions",
        json!({
            "parent": id.0,
            "prefix": info.prefix,
            "name": info.name,
            "basedOn": info.based_on.map(|b| b.0.to_string()).unwrap_or_default(),
            "bases": bases,
            "pages": pages,
            "pagesShown": pages,
            "units": units,
        }),
    );
    d.unit = units;
    d.document = app.session.active().map(|st| (st.uid, st.identity_epoch));
    if let Some((w, h)) = uniform_size {
        crate::dialogs::set_exact_measure(&mut d, "width", w);
        crate::dialogs::set_exact_measure(&mut d, "height", h);
    } else {
        d.fields.insert("width".into(), json!(""));
        d.fields.insert("height".into(), json!(""));
    }
    if let Some(w) = d.fields.get("width").cloned() {
        d.fields.insert("widthShown".into(), w);
    }
    if let Some(h) = d.fields.get("height").cloned() {
        d.fields.insert("heightShown".into(), h);
    }
    app.ui.dialog = Some(d);
}

mod flow;
mod framework;
mod island;
mod label_bar;
mod menu;
mod moved;
mod selection;
mod spread_rows;
mod state_icons;
mod thumbs;

#[cfg(not(target_arch = "wasm32"))]
#[cfg(test)]
mod successor_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "pages/footer_tests.rs"]
mod pages_footer_workflow_tests;
#[cfg(test)]
mod spread_label_tests;
#[cfg(test)]
mod thumb_tests;
