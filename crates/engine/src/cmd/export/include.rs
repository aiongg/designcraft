//! What an exported PDF includes: its layers, objects set not to print, and the guides and grids of
//! the layout. The PDF writer and the renders made for flattening and effects all leave out what
//! doesn't print, and the flattener leaves non-printing stand-ins in its copy that must stay out, so
//! the choice is made on a copy of the document before any of them runs.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use designcraft_doc::{Content, Document, Item, LayerId, Orientation, Page, Spread, Story, StoryId, WrapMode};
use designcraft_geom::{Point, Rect};
use designcraft_pdf::{LayerGroup, LayoutGuideLine, PdfOptions};

/// How deep items, footnotes and cells are followed into each other: as deep as the PDF writer
/// draws them.
const NESTING: usize = 64;

/// The layers an export writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ExportLayers {
    All,
    Visible,
    #[default]
    VisibleAndPrintable,
}

impl ExportLayers {
    pub(crate) const IDS: [(&'static str, ExportLayers); 3] =
        [("all", ExportLayers::All), ("visible", ExportLayers::Visible), ("visibleAndPrintable", ExportLayers::VisibleAndPrintable)];
}

/// Which guides and grids the layout shows. The window keeps these switches, not the document; the
/// default is what a new window shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ShownGuides {
    /// Margins, columns and ruler guides.
    pub guides: bool,
    pub baseline_grid: bool,
    pub document_grid: bool,
}

impl Default for ShownGuides {
    fn default() -> Self {
        ShownGuides { guides: true, baseline_grid: false, document_grid: false }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Include {
    pub export_layers: ExportLayers,
    /// Create PDF Layers.
    pub create_layers: bool,
    /// Non-Printing Objects.
    pub non_printing: bool,
    /// Visible Guides and Grids: those of `shown`.
    pub guides: bool,
    pub shown: ShownGuides,
}

impl Include {
    /// Whether the file has layers that start hidden.
    pub(crate) fn hides_layers(&self) -> bool {
        self.create_layers && self.export_layers == ExportLayers::All
    }
}

/// `d` as `inc` exports it, with the layer groups and guides it asks for set in `opts` (whose pages
/// are already chosen). `d` itself when nothing in it changes.
///
/// What the copy changes gets allocations of its own, which the composition cache tells apart from
/// the open document's.
pub(crate) fn prepare<'a>(d: &'a Document, inc: &Include, opts: &mut PdfOptions) -> Cow<'a, Document> {
    if inc.guides {
        opts.layout_guides = Arc::new(guide_lines(d, opts, inc.shown));
    }
    let mut layers = d.layers.clone();
    for l in &mut layers {
        l.visible |= inc.export_layers == ExportLayers::All;
        l.printable |= l.visible && (inc.export_layers != ExportLayers::VisibleAndPrintable || inc.non_printing);
    }
    if inc.create_layers {
        let groups = layers.iter().zip(&d.layers).filter(|(l, _)| designcraft_pdf::layer_exported(l)).map(|(l, shown)| LayerGroup {
            layer: l.id,
            name: l.name.clone(),
            visible: shown.visible,
        });
        opts.layers = Some(Arc::new(groups.collect()));
    }
    let mut out = Cow::Borrowed(d);
    if layers != d.layers {
        let unwrapped: HashSet<LayerId> =
            layers.iter().zip(&d.layers).filter(|(l, before)| l.wraps_text() && !before.wraps_text()).map(|(l, _)| l.id).collect();
        let doc = out.to_mut();
        doc.layers = layers;
        if !unwrapped.is_empty() {
            keep_unwrapped(doc, &unwrapped);
        }
    }
    if inc.non_printing && (PRINT.finds_items(d, |_| true) || PRINT.finds_stories(d, |_| true)) {
        let doc = out.to_mut();
        PRINT.items(doc, |_| true);
        PRINT.stories(doc, |_| true);
    }
    out
}

/// Text stays where the layout has it when a hidden layer whose objects don't wrap text while it is
/// hidden is written: the objects on `layers` wrap nothing.
fn keep_unwrapped(doc: &mut Document, layers: &HashSet<LayerId>) {
    let on_layers = |id| doc.top_level_of(id).and_then(|top| doc.item(top)).is_some_and(|it| layers.contains(&it.layer));
    // A story that also runs through other layers keeps its anchored objects' wrap for those.
    let stories: HashSet<StoryId> = doc
        .stories
        .values()
        .filter(|st| UNWRAP.in_story(st, 0) && !st.frames.is_empty() && st.frames.iter().all(|f| on_layers(*f)))
        .map(|st| st.id)
        .collect();
    UNWRAP.items(doc, |it| layers.contains(&it.layer));
    UNWRAP.stories(doc, |st| stories.contains(&st.id));
}

/// Objects set not to print.
const PRINT: Edit = Edit { picks: |it| it.nonprinting, apply: |it| it.nonprinting = false };

/// Objects that wrap text.
const UNWRAP: Edit = Edit {
    picks: Item::has_wrap,
    apply: |it| {
        it.wrap.mode = WrapMode::None;
        if let Content::Graphic(g) = &mut it.content {
            g.wrap.mode = WrapMode::None;
        }
    },
};

/// A change to the items `picks` finds, however deep they are in groups, frames and multi-state
/// objects, and in the text of stories, footnotes, endnotes and table cells. Only what holds such an
/// item is copied.
struct Edit {
    picks: fn(&Item) -> bool,
    apply: fn(&mut Item),
}

impl Edit {
    fn in_item(&self, it: &Item, depth: usize) -> bool {
        (self.picks)(it) || (depth < NESTING && it.children().iter().any(|c| self.in_item(c, depth + 1)))
    }

    fn in_story(&self, st: &Story, depth: usize) -> bool {
        st.objects.iter().any(|o| self.in_item(&o.item, 0))
            || (depth < NESTING
                && (st.notes.iter().chain(&st.endnotes).any(|n| self.in_story(&n.text, depth + 1))
                    || st.tables.values().flat_map(|t| &t.cells).any(|c| self.in_story(&c.text, depth + 1))))
    }

    /// Whether [`Edit::items`] changes anything.
    fn finds_items(&self, d: &Document, on: impl Fn(&Item) -> bool) -> bool {
        d.spreads.iter().chain(&d.parents).flat_map(|sp| sp.items.iter()).any(|it| on(it) && self.in_item(it, 0))
    }

    /// Whether [`Edit::stories`] changes anything.
    fn finds_stories(&self, d: &Document, on: impl Fn(&Story) -> bool) -> bool {
        d.stories.values().any(|st| on(st) && self.in_story(st, 0))
    }

    /// Edit the items of the spreads and parents whose top-level item is one of `on`.
    fn items(&self, d: &mut Document, on: impl Fn(&Item) -> bool) {
        for sp in d.spreads.iter_mut().chain(&mut d.parents) {
            let found: Vec<usize> = sp.items.iter().enumerate().filter(|(_, it)| on(it) && self.in_item(it, 0)).map(|(i, _)| i).collect();
            if found.is_empty() {
                continue;
            }
            let sp = Arc::make_mut(sp);
            for i in found {
                if let Some(it) = sp.items.get_mut(i) {
                    self.item(Arc::make_mut(it), 0);
                }
            }
        }
    }

    /// Edit the items anchored in the stories `on` picks.
    fn stories(&self, d: &mut Document, on: impl Fn(&Story) -> bool) {
        let found: Vec<StoryId> = d.stories.values().filter(|st| on(st) && self.in_story(st, 0)).map(|st| st.id).collect();
        for id in found {
            if let Some(st) = d.story_mut(id) {
                self.story(st, 0);
            }
        }
    }

    fn item(&self, it: &mut Item, depth: usize) {
        if (self.picks)(it) {
            (self.apply)(it);
        }
        if depth >= NESTING {
            return;
        }
        for c in it.children_mut().into_iter().flatten().filter(|c| self.in_item(c, depth + 1)) {
            self.item(Arc::make_mut(c), depth + 1);
        }
    }

    fn story(&self, st: &mut Story, depth: usize) {
        for o in st.objects.iter_mut().filter(|o| self.in_item(&o.item, 0)) {
            self.item(&mut Arc::make_mut(o).item, 0);
        }
        if depth >= NESTING {
            return;
        }
        for n in st.notes.iter_mut().chain(&mut st.endnotes).filter(|n| self.in_story(&n.text, depth + 1)) {
            self.story(&mut Arc::make_mut(n).text, depth + 1);
        }
        for t in st.tables.values_mut().filter(|t| t.cells.iter().any(|c| self.in_story(&c.text, depth + 1))) {
            for c in Arc::make_mut(t).cells.iter_mut().filter(|c| self.in_story(&c.text, depth + 1)) {
                self.story(&mut c.text, depth + 1);
            }
        }
    }
}

/// The colour of ruler guides on screen.
const GUIDE_COLOR: [u8; 3] = [74, 227, 255];

/// The most baseline grid lines of a page: one per point of the tallest page (216 in), as on screen.
const MAX_BASELINES: usize = 216 * 72;

/// The most document grid lines on one axis of a page, as on screen: a denser grid keeps its major
/// lines, or draws nothing when those are too many too.
const MAX_GRID_LINES: f64 = 4096.0;

/// What `shown` shows of `d`'s guides and grids on the spreads `opts` exports, back to front as the
/// layout stacks them: the document grid, then each page's baseline grid, margins, columns and ruler
/// guides. The lines that cross the pasteboard on screen end at the bleed.
fn guide_lines(d: &Document, opts: &PdfOptions, shown: ShownGuides) -> Vec<LayoutGuideLine> {
    let spreads: BTreeSet<usize> = designcraft_pdf::sheet_spreads(d, opts).into_iter().collect();
    let mut out = Vec::new();
    for spread in spreads {
        let Some(sp) = d.spreads.get(spread) else { continue };
        let area = sp.bleed_rect(d.settings.bleed).unwrap_or_else(|| sp.bounds());
        let mut line = |rgb, x0, y0, x1, y1| out.push(LayoutGuideLine { spread, from: Point::new(x0, y0), to: Point::new(x1, y1), rgb });
        if shown.document_grid {
            document_grid(d, sp, area, &mut line);
        }
        for p in &sp.pages {
            if shown.baseline_grid {
                baseline_grid(d, p, &mut line);
            }
            if shown.guides {
                page_guides(d, p, area, &mut line);
            }
        }
    }
    out
}

/// Takes a line's colour, then its start and its end as x and y.
type Line<'a> = dyn FnMut([u8; 3], f64, f64, f64, f64) + 'a;

/// The document grid over `area`, counted from the top-left corner of each page; the outer pages'
/// grids reach out over the bleed.
fn document_grid(d: &Document, sp: &Spread, area: Rect, line: &mut Line) {
    let grid = &d.settings.grid;
    // The screen draws the subdivisions at this alpha; here they are as they look on white paper.
    const MINOR_ALPHA: u32 = 110;
    let minor = grid.color.map(|v| 255 - ((255 - u32::from(v)) * MINOR_ALPHA / 255) as u8);
    let outer = sp.outer_page_indices();
    for major in [false, true] {
        let color = if major { grid.color } else { minor };
        for (i, p) in sp.pages.iter().enumerate() {
            let b = p.bounds();
            let x0 = if outer.is_some_and(|(l, _)| l == i) { area.x0 } else { b.x0 };
            let x1 = if outer.is_some_and(|(_, r)| r == i) { area.x1 } else { b.x1 };
            for (x, _) in grid_lines(b.x0, grid.vertical, grid.subdivisions, (x0, x1)).into_iter().filter(|l| l.1 == major) {
                line(color, x, area.y0, x, area.y1);
            }
            for (y, _) in grid_lines(b.y0, grid.horizontal, grid.subdivisions, (area.y0, area.y1)).into_iter().filter(|l| l.1 == major) {
                line(color, x0, y, x1, y);
            }
        }
    }
}

/// The grid lines in `lo..hi`, every `major / subdivisions` from `origin`, each with whether it is a
/// major line. None when the spacing is unusable.
fn grid_lines(origin: f64, major: f64, subdivisions: u32, (lo, hi): (f64, f64)) -> Vec<(f64, bool)> {
    let sub = subdivisions.max(1);
    for (step, every) in [(major / f64::from(sub), i64::from(sub)), (major, 1)] {
        let (first, end) = (((lo - origin) / step).ceil(), ((hi - origin) / step).ceil());
        if step > 0.0 && first.is_finite() && end.is_finite() && end - first <= MAX_GRID_LINES {
            return (first as i64..end as i64).map(|n| (origin + n as f64 * step, n.rem_euclid(every) == 0)).collect();
        }
    }
    Vec::new()
}

/// `p`'s baseline grid. The zoom it shows from on screen doesn't count: an export has no zoom.
fn baseline_grid(d: &Document, p: &Page, line: &mut Line) {
    let grid = &d.settings.baseline_grid;
    let (b, step) = (p.bounds(), grid.increment.max(1.0));
    let start = grid.origin(p);
    let first = if start < 0.0 { start.rem_euclid(step) } else { start };
    for y in (0..MAX_BASELINES).map(|n| first + n as f64 * step).take_while(|y| *y < p.height) {
        line(grid.color, b.x0, b.y0 + y, b.x1, b.y0 + y);
    }
}

/// `p`'s margins, columns and ruler guides, with those it shows from its parent page. A spread's
/// guides cross `area`, a page's guides the page.
fn page_guides(d: &Document, p: &Page, area: Rect, line: &mut Line) {
    let (m, margin) = (p.margin_rect(), d.settings.margin_color);
    line(margin, m.x0, m.y0, m.x1, m.y0);
    line(margin, m.x0, m.y1, m.x1, m.y1);
    line(margin, m.x0, m.y0, m.x0, m.y1);
    line(margin, m.x1, m.y0, m.x1, m.y1);
    for between in p.column_rects().windows(2) {
        let [left, right] = between else { continue };
        for x in [left.x1, right.x0] {
            line(d.settings.column_color, x, left.y0, x, left.y1);
        }
    }
    for g in p.guides.iter().cloned().chain(d.parent_guides(p)).filter(|g| g.visible_in(d)) {
        let span = if g.spread { area } else { p.bounds() };
        match g.orientation {
            Orientation::Horizontal => line(GUIDE_COLOR, span.x0, g.position, span.x1, g.position),
            Orientation::Vertical => line(GUIDE_COLOR, g.position, span.y0, g.position, span.y1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use designcraft_color::{Color, ColorType, Swatch, SwatchValue};
    use designcraft_compose::Cache;
    use designcraft_doc::build::NewDocument;
    use designcraft_doc::{AnchorPosition, AnchoredObject, Fill, Guide, ItemId, Layer, ParaFormat, Shape, SpreadRef, TextWrap};
    use designcraft_geom::shapes;

    /// A 10 × 10 box filled with a spot ink called `ink`, which names it in a PDF that draws it.
    fn boxed(d: &mut Document, layer: LayerId, ink: &str) -> Item {
        let color = Color::cmyk(0.0, 0.5, 0.5, 0.0);
        d.swatches.push(Swatch { value: SwatchValue::Color { color, color_type: ColorType::Spot }, ..Swatch::color(ink, color) });
        let mut it = Item::new(ItemId(d.alloc()), layer, Shape::Rectangle, shapes::rectangle(Rect::new(80.0, 80.0, 90.0, 90.0)));
        it.name = ink.into();
        it.fill = Fill::swatch(ink);
        it
    }

    fn group(d: &mut Document, layer: LayerId, items: Vec<Item>) -> Item {
        let mut it = Item::new(ItemId(d.alloc()), layer, Shape::Group, shapes::rectangle(Rect::ZERO));
        it.content = Content::Group { items: items.into_iter().map(Arc::new).collect() };
        it
    }

    fn anchored(it: Item) -> AnchoredObject {
        AnchoredObject::new(it, AnchorPosition::Inline { y_offset: 0.0 })
    }

    fn insert(d: &mut Document, it: Item) {
        d.insert_item(SpreadRef::Doc(0), it, None).unwrap();
    }

    /// Which of `inks` the PDF of `d` with `inc` draws, composed with `cache`.
    fn drawn<'i>(d: &Document, cache: &Cache, inc: &Include, inks: &[&'i str]) -> Vec<&'i str> {
        let mut opts = PdfOptions { compress: false, ..PdfOptions::default() };
        let doc = prepare(d, inc, &mut opts);
        let pdf = designcraft_pdf::export_pdf(&doc, cache, &opts).unwrap();
        let text = String::from_utf8_lossy(&pdf);
        inks.iter().copied().filter(|ink| text.contains(&format!("/{ink}"))).collect()
    }

    /// Layers from the top: Text; Notes, set not to print; Draft, hidden and wrapping nothing while
    /// it is. Each holds a box in the ink of its name.
    fn layered() -> Document {
        let mut d = Document::new(&NewDocument::default());
        let base = d.layers.first().unwrap().clone();
        let (text, notes, draft) = (base.id, LayerId(d.alloc()), LayerId(d.alloc()));
        d.layers = vec![
            Layer { name: "Text".into(), ..base.clone() },
            Layer { id: notes, name: "Notes".into(), printable: false, ..base.clone() },
            Layer { id: draft, name: "Draft".into(), visible: false, suppress_wrap_when_hidden: true, ..base },
        ];
        for (layer, ink) in [(text, "InkText"), (notes, "InkNotes"), (draft, "InkDraft")] {
            let it = boxed(&mut d, layer, ink);
            insert(&mut d, it);
        }
        d
    }

    fn by_id(id: &str) -> Option<ExportLayers> {
        ExportLayers::IDS.iter().find(|l| l.0 == id).map(|l| l.1)
    }

    #[test]
    fn export_layers_chooses_what_is_drawn_and_which_groups_there_are() {
        let d = layered();
        let inks = ["InkText", "InkNotes", "InkDraft"];
        let shown = [("Text", true), ("Notes", true), ("Draft", false)];
        for (id, layers) in [("visibleAndPrintable", 1), ("visible", 2), ("all", 3)] {
            let inc = Include { export_layers: by_id(id).unwrap(), create_layers: true, ..Default::default() };
            assert_eq!(drawn(&d, &Cache::new(), &inc, &inks), inks[..layers], "{id}");
            let mut opts = PdfOptions::default();
            prepare(&d, &inc, &mut opts);
            let groups: Vec<_> = opts.layers.iter().flat_map(|l| l.iter()).map(|g| (g.name.as_str(), g.visible)).collect();
            assert_eq!(groups, shown[..layers], "{id}: the document's order, on as in the layout");
        }
        assert_eq!(by_id("printable"), None);
        let printing = Include { non_printing: true, ..Default::default() };
        assert_eq!(drawn(&d, &Cache::new(), &printing, &inks), inks[..2], "a layer set not to print is drawn, a hidden one isn't");
        let mut opts = PdfOptions::default();
        assert!(matches!(prepare(&d, &Include::default(), &mut opts), Cow::Borrowed(_)) && opts.layers.is_none());
    }

    #[test]
    fn non_printing_objects_are_drawn_wherever_they_are_and_hidden_ones_never() {
        let mut d = Document::new(&NewDocument::default());
        let lid = d.default_layer();
        let quiet = |d: &mut Document, ink: &str| Item { nonprinting: true, ..boxed(d, lid, ink) };
        let (top, inner, inline, note) = (quiet(&mut d, "InkTop"), quiet(&mut d, "InkGroup"), quiet(&mut d, "InkInline"), quiet(&mut d, "InkNote"));
        let hidden = Item { hidden: true, ..quiet(&mut d, "InkHidden") };
        let nested = group(&mut d, lid, vec![inner, hidden]);
        let outer = group(&mut d, lid, vec![nested]);
        insert(&mut d, top);
        insert(&mut d, outer);
        let frame = Rect::new(72.0, 200.0, 400.0, 500.0);
        let (_, sid) = d.add_text_frame(SpreadRef::Doc(0), frame, lid, "Some text", ParaFormat::default()).unwrap();
        let st = d.story_mut(sid).unwrap();
        st.insert_note(4, "A note", ParaFormat::default()).unwrap();
        Arc::make_mut(st.notes.first_mut().unwrap()).text.insert_object(0, anchored(note));
        st.insert_object(0, anchored(inline));

        // One cache for both, as in an open document: neither draws the other's composition.
        let cache = Cache::new();
        let all = ["InkTop", "InkGroup", "InkInline", "InkNote", "InkHidden"];
        let before = d.clone();
        assert!(drawn(&d, &cache, &Include::default(), &all).is_empty());
        assert_eq!(drawn(&d, &cache, &Include { non_printing: true, ..Default::default() }, &all), all[..4]);
        assert!(drawn(&d, &cache, &Include::default(), &all).is_empty());
        assert!(d == before, "the document itself keeps its settings");
    }

    #[test]
    fn a_hidden_layer_written_into_the_pdf_leaves_the_text_where_it_was() {
        let mut d = layered();
        let (text, draft) = (d.layers[0].id, d.layers[2].id);
        let frame = Rect::new(72.0, 200.0, 400.0, 500.0);
        let (_, sid) = d.add_text_frame(SpreadRef::Doc(0), frame, text, &"Words that fill lines. ".repeat(20), ParaFormat::default()).unwrap();
        let mut it = boxed(&mut d, draft, "InkWrap");
        it.path = shapes::rectangle(Rect::new(72.0, 200.0, 250.0, 300.0));
        it.wrap = TextWrap { mode: WrapMode::BoundingBox, ..Default::default() };
        insert(&mut d, it);
        let lines = |d: &Document| {
            let composed = Cache::new().get(d, sid, None);
            composed.frames.iter().flat_map(|f| &f.lines).map(|l| (l.range.clone(), l.baseline)).collect::<Vec<_>>()
        };
        let mut shown = d.clone();
        shown.layers[2].visible = true;
        assert_ne!(lines(&shown), lines(&d), "the object wraps the text while its layer shows");
        let mut opts = PdfOptions::default();
        let out = prepare(&d, &Include { export_layers: ExportLayers::All, ..Default::default() }, &mut opts);
        assert_eq!(lines(&out), lines(&d));
    }

    #[test]
    fn guides_are_those_the_layout_shows_on_the_exported_spreads() {
        let mut d = Document::new(&NewDocument { pages: 3, facing_pages: false, ..Default::default() });
        let base = d.layers[0].clone();
        let off = LayerId(d.alloc());
        d.layers.push(Layer { id: off, show_guides: false, ..base.clone() });
        let guide = |position, layer| Guide {
            orientation: Orientation::Horizontal,
            position,
            spread: false,
            locked: false,
            layer: Some(layer),
            liquid: false,
        };
        for sp in &mut d.spreads {
            Arc::make_mut(sp).pages[0].guides = vec![guide(111.0, base.id), guide(222.0, off)];
        }
        let lines = |d: &Document, shown: ShownGuides| {
            let mut opts = PdfOptions { pages: Some(vec![1]), ..Default::default() };
            prepare(d, &Include { guides: true, shown, ..Default::default() }, &mut opts);
            opts.layout_guides.to_vec()
        };
        let shown = lines(&d, ShownGuides::default());
        assert!(!shown.is_empty() && shown.iter().all(|l| l.spread == 1), "only the exported page's spread");
        assert!(shown.iter().any(|l| l.from.y == 111.0) && !shown.iter().any(|l| l.from.y == 222.0), "a guide on a layer with its guides off isn't");
        let none = ShownGuides { guides: false, baseline_grid: false, document_grid: false };
        assert!(lines(&d, none).is_empty());
        let grids = ShownGuides { baseline_grid: true, document_grid: true, ..none };
        let colors: HashSet<_> = lines(&d, grids).iter().map(|l| l.rgb).collect();
        assert!(colors.contains(&d.settings.baseline_grid.color) && colors.contains(&d.settings.grid.color));

        // A huge page with a tiny, or an unusable, step stays bounded.
        for step in [1e-9, 0.0, -1.0, f64::NAN] {
            d.settings.grid.horizontal = step;
            d.settings.grid.vertical = step;
            d.settings.baseline_grid.increment = step;
            Arc::make_mut(&mut d.spreads[1]).pages[0].height = 1e12;
            assert!(lines(&d, grids).len() <= MAX_BASELINES, "{step}");
        }
    }
}
