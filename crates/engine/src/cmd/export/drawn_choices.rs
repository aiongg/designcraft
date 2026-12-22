//! Which layer choices of placed graphics an output shows, so that an export draws the layers of the
//! PSDs on its pages and of no others.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use designcraft_doc::{AnchorPosition, AssetId, Document, Effects, Item, SpreadRef, Story, StoryId, Table};
use designcraft_geom::{Affine, Rect};

/// A graphic, and the layers a placement of it hides.
pub(crate) type Choice = (AssetId, Vec<String>);
pub(crate) type Choices = BTreeSet<Choice>;

/// As deep as pages are drawn.
const MAX_DEPTH: usize = 64;

/// The layer choice `it` has of its own, the same for the same layers in any order.
pub(super) fn choice_of(it: &Item) -> Option<Choice> {
    if !it.has_pdf_layer_override() {
        return None;
    }
    let asset = it.graphic()?.asset;
    let mut hidden = it.pdf_hidden_layers.clone();
    hidden.sort_unstable();
    hidden.dedup();
    Some((asset, hidden))
}

/// Every choice in `d`, shown or not.
pub(crate) fn every_choice(d: &Document) -> Choices {
    d.placed_items().into_iter().filter_map(choice_of).collect()
}

/// The choices that a print, PDF or image of `pages` shows (0-based positions in the document, as
/// exports take them); `None`: of every page. A sheet draws the items of its spread wherever they
/// are, so an item counts when it, or its shadow or glow, reaches a page or the bleed around it. An
/// export of whole spreads passes all their pages.
///
/// Where an object anchored in text lands is known only once the text is composed. It counts when a
/// frame of its story reaches the page, and one with a custom position also when a frame is
/// elsewhere on the spread.
pub(crate) fn choices_on(d: &Document, pages: Option<&[usize]>) -> Choices {
    choices_shown(d, pages, true)
}

/// [`choices_on`], with what doesn't print too unless `printing`: a picture of a page as the screen shows it.
pub(crate) fn choices_shown(d: &Document, pages: Option<&[usize]>, printing: bool) -> Choices {
    if !d.has_pdf_layer_overrides() {
        return Choices::new();
    }
    let every: Vec<usize>;
    let pages = match pages {
        Some(pages) => pages,
        None => {
            every = (0..d.page_count()).collect();
            &every
        }
    };
    let bleed = d.settings.bleed.iter().copied().fold(0.0, f64::max);
    let mut areas: BTreeMap<usize, Vec<Rect>> = BTreeMap::new();
    for (si, pi) in pages.iter().filter_map(|page| d.page_loc(*page)) {
        if let Some(page) = d.spreads.get(si).and_then(|spread| spread.pages.get(pi)) {
            areas.entry(si).or_default().push(page.bounds().inflate(bleed, bleed));
        }
    }
    let mut shown = Shown::new(d, printing);
    for (si, areas) in areas {
        shown.areas = areas;
        shown.spread(si);
    }
    shown.choices
}

/// The choices in the cells of `table`, which may be a copy that is in no story of `d`.
pub(crate) fn choices_in_table(d: &Document, table: &Table) -> Choices {
    let mut shown = Shown::new(d, true);
    for cell in &table.cells {
        shown.story(&cell.text, None, 0);
    }
    shown.choices
}

/// Where an item is on its spread: its parent's transform, and how far the shadows and glows of the
/// groups around it reach.
#[derive(Clone, Copy)]
struct Place {
    parent: Affine,
    reach: f64,
}

struct Shown<'a> {
    d: &'a Document,
    /// Nonprinting items and layers are left out.
    printing: bool,
    /// The pages shown of the spread at hand, with their bleed.
    areas: Vec<Rect>,
    /// The stories whose objects all count.
    whole: HashSet<StoryId>,
    choices: Choices,
}

impl<'a> Shown<'a> {
    fn new(d: &'a Document, printing: bool) -> Self {
        Self { d, printing, areas: Vec::new(), whole: HashSet::new(), choices: Choices::new() }
    }

    fn spread(&mut self, si: usize) {
        let d = self.d;
        let Some(spread) = d.spreads.get(si) else { return };
        let printing = self.printing;
        let on_shown_layer = |it: &Item| d.layer(it.layer).is_some_and(|layer| layer.visible && (layer.printable || !printing));
        for it in &spread.items {
            if on_shown_layer(it) {
                self.item(it, Some(Place { parent: Affine::IDENTITY, reach: 0.0 }), 0);
            }
        }
        // Of every page of the spread: a parent item can reach over the page next to its own.
        for pi in 0..spread.pages.len() {
            for shown in d.shown_parent_items(SpreadRef::Doc(si), pi) {
                if on_shown_layer(shown.item) {
                    self.item(shown.item, Some(Place { parent: Affine::translate((shown.dx, 0.0)), reach: 0.0 }), 0);
                }
            }
        }
    }

    /// Whether `bounds` and what is `by` around them reach a page. Bounds that aren't finite do.
    fn reaches(&self, bounds: Rect, by: f64) -> bool {
        let r = bounds.inflate(by, by);
        !self.areas.iter().all(|area| r.x1 <= area.x0 || r.x0 >= area.x1 || r.y1 <= area.y0 || r.y0 >= area.y1)
    }

    /// `it` and what is in it; `at` is `None` where all of it counts.
    fn item(&mut self, it: &Item, at: Option<Place>, depth: usize) {
        if depth >= MAX_DEPTH || it.hidden || self.printing && it.nonprinting {
            return;
        }
        let at = at.map(|at| Place { reach: at.reach + effects_reach(it), ..at });
        if let Some(choice) = choice_of(it)
            && at.is_none_or(|at| self.reaches(at.parent.transform_rect_bbox(it.bounds()), at.reach))
        {
            self.choices.insert(choice);
        }
        if let Some(frame) = it.text_frame() {
            self.text(frame.story, at.map(|at| (at.parent.transform_rect_bbox(it.bounds()), at.reach)), depth);
        }
        for child in designcraft_pdf::drawn_children(it) {
            self.item(child, at.map(|at| Place { parent: at.parent * it.xf, ..at }), depth + 1);
        }
    }

    /// The story of a text frame with the bounds and reach `frame`; `None` where all of it counts.
    fn text(&mut self, id: StoryId, frame: Option<(Rect, f64)>, depth: usize) {
        let near = frame.filter(|(bounds, reach)| !self.reaches(*bounds, *reach));
        let seen = if near.is_none() { !self.whole.insert(id) } else { self.whole.contains(&id) };
        if seen {
            return;
        }
        if let Some(story) = self.d.story(id) {
            self.story(story, near, depth);
        }
    }

    /// The objects of `story`; with `near`, the bounds and reach of a frame that is on no page shown,
    /// those that can reach one from there.
    fn story(&mut self, story: &Story, near: Option<(Rect, f64)>, depth: usize) {
        if depth >= MAX_DEPTH {
            return;
        }
        for object in &story.objects {
            let counts = near.is_none_or(|(bounds, reach)| {
                let (w, h) = object.size();
                matches!(object.position, AnchorPosition::Custom { .. }) || self.reaches(bounds, reach + w.max(h) + effects_reach(&object.item))
            });
            if counts {
                self.item(&object.item, None, depth + 1);
            }
        }
        for cell in story.tables.values().flat_map(|table| &table.cells) {
            self.story(&cell.text, near, depth + 1);
        }
        // Footnotes only: the frame that lists the endnotes has their text without its objects.
        for note in &story.notes {
            self.story(&note.text, near, depth + 1);
        }
    }
}

/// How far the shadows and glows of `it` can reach around it. A blur ends within twice its size.
fn effects_reach(it: &Item) -> f64 {
    if !it.any_effects() {
        return 0.0;
    }
    let of = |effects: &Effects| {
        let shadow = if effects.drop_shadow.on { effects.drop_shadow.distance.abs() + effects.drop_shadow.size.abs() } else { 0.0 };
        let glow = if effects.outer_glow.on { effects.outer_glow.size.abs() } else { 0.0 };
        2.0 * (shadow + glow) + 2.0
    };
    let levels = [&it.effects, &it.levels.fill.effects, &it.levels.stroke.effects, &it.levels.text.effects];
    levels.into_iter().map(of).sum::<f64>() + it.graphic().map_or(0.0, |g| of(&g.transparency.effects))
}
