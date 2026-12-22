//! Interactive PDF: hyperlink annotations (frames and text ranges → URLs, e-mail, pages) and the
//! bookmark outline.

use std::cell::OnceCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use craft_pdf::write::backend as krilla;
use designcraft_compose::{ComposedStory, Placement};
use designcraft_doc::{Bookmark, Document, HyperlinkDest, HyperlinkSource, Item, ItemId, ItemLoc, SpreadRef, Story, StoryId};
use designcraft_geom::{Affine, Rect};
use krilla::action::{Action, LinkAction};
use krilla::annotation::{Annotation, LinkAnnotation, Target};
use krilla::destination::XyzDestination;
use krilla::outline::{Outline, OutlineNode};

use crate::export::Sheet;
use crate::{PdfError, Result};

/// A link annotation on text with the story and paragraph it starts in, which tag it.
pub(crate) type StoryLink = (Annotation, (designcraft_doc::StoryId, usize));

/// A URL a PDF link annotation may carry. Only ordinary web and mail schemes are written; a
/// `javascript:`, `data:`, `file:` or custom scheme is left out rather than embedded in the PDF
/// (audit: DesignCraft #4).
fn allowed_link(url: &str) -> Option<&str> {
    designcraft_doc::is_safe_link_url(url).then_some(url)
}

/// Index of the output sheet showing absolute page `abs`.
pub(crate) fn sheet_of_page(doc: &Document, sheets: &[Sheet], abs: usize) -> Option<usize> {
    let (si, pi) = doc.page_loc(abs)?;
    let page = doc.spreads.get(si)?.pages.get(pi)?.bounds();
    sheets.iter().position(|s| s.spread == si && s.trim.x0 <= page.center().x && page.center().x <= s.trim.x1)
}

/// Whether the item at `loc` shows in the PDF: it is on an exported layer, neither it nor a
/// group around it is hidden, and it is not an inactive state of a multi-state object (a frame
/// draws all the states pasted into it). A link on a hidden item would cover nothing. A nonprinting item
/// on a document spread keeps its link: an object rasterized for its soft effects leaves a
/// nonprinting stand-in that carries the object's links (`link_stand_in` in the engine's PDF
/// flattening). Flattening leaves no stand-in on a parent spread, so a nonprinting parent item is
/// one the PDF does not draw, and it has no link.
fn shown(doc: &Document, loc: &ItemLoc) -> bool {
    let Some(sp) = doc.spread(loc.spread) else { return false };
    let mut children: Option<&[std::sync::Arc<designcraft_doc::Item>]> = None;
    let mut only: Option<usize> = None;
    for (depth, &i) in loc.path.iter().enumerate() {
        let item = match children {
            None => sp.items.get(i),
            Some(items) => items.get(i),
        };
        let Some(it) = item.filter(|_| only.is_none_or(|a| a == i)) else { return false };
        if it.hidden
            || (it.nonprinting && matches!(loc.spread, SpreadRef::Parent(_)))
            || (depth == 0 && !doc.layer(it.layer).is_some_and(crate::export::layer_exported))
        {
            return false;
        }
        only = (!it.states.is_empty() && !it.has_nested_items()).then_some(it.active_state);
        children = Some(it.children());
    }
    true
}

/// Where a link goes.
enum Dest {
    Url(String),
    /// A sheet of the export.
    Sheet(usize),
}

/// A hyperlink or cross-reference that goes somewhere.
struct Source {
    dest: Dest,
    /// The annotation's description.
    contents: String,
    /// The story and paragraph it starts in, for one on text.
    para: Option<(StoryId, usize)>,
}

/// The links of the document's hyperlinks and cross-references on the sheets of an export. Each source is looked at
/// once, whatever the number of pages.
pub(crate) struct Links<'a> {
    doc: &'a Document,
    sheets: &'a [Sheet],
    sources: Vec<Source>,
    /// For each spread, the areas (spread space) with a link and its source, in the order of the sources.
    on: HashMap<usize, Vec<(usize, Rect)>>,
    reported: OnceCell<crate::forms::actions::Reported>,
}

impl<'a> Links<'a> {
    /// The links on `sheets`: without `hyperlinks` only those of buttons, which aren't hyperlinks. Ends with
    /// [`PdfError::Cancelled`] once `stop` says so.
    pub(crate) fn of(
        doc: &'a Document,
        cache: &designcraft_compose::Cache,
        sheets: &'a [Sheet],
        hyperlinks: bool,
        stop: &dyn Fn() -> bool,
    ) -> Result<Self> {
        let mut links = Links { doc, sheets, sources: Vec::new(), on: HashMap::new(), reported: OnceCell::new() };
        let marked = |st: &&Arc<Story>| !st.xrefs.is_empty();
        if !hyperlinks || (doc.hyperlinks.is_empty() && !doc.stories.values().any(|st| marked(&st))) {
            return Ok(links);
        }
        let index = cache.xref_index(doc);
        let mut pages: HashMap<usize, Option<usize>> = HashMap::new();
        let mut sheet_of = |page: usize| *pages.entry(page).or_insert_with(|| sheet_of_page(doc, sheets, page));
        let mut places = Places::new(doc, cache, sheets);
        for h in &doc.hyperlinks {
            if stop() {
                return Err(PdfError::Cancelled);
            }
            let dest = match &h.dest {
                HyperlinkDest::Url(u) => allowed_link(u).map(|u| Dest::Url(u.to_string())),
                HyperlinkDest::Email(e) => Some(Dest::Url(format!("mailto:{e}"))),
                HyperlinkDest::Page(p) => sheet_of(*p).map(Dest::Sheet),
                // The page the anchor's text has landed on, as a cross-reference resolves it.
                HyperlinkDest::Anchor(a) => index.page_index(*a).and_then(&mut sheet_of).map(Dest::Sheet),
            };
            let Some(dest) = dest else { continue };
            let para = match &h.source {
                HyperlinkSource::Text { story, start, .. } => doc.story(*story).map(|st| (*story, st.para_at((*start).min(st.len())))),
                HyperlinkSource::Item { .. } => None,
            };
            links.add(Source { dest, contents: h.name.clone(), para }, places.of(&h.source));
        }
        // Cross-references link to their destination's page.
        for st in doc.stories.values().filter(marked) {
            for ((pos, _), x) in st.text.match_indices(designcraft_doc::XREF_MARK).zip(&st.xrefs) {
                if stop() {
                    return Err(PdfError::Cancelled);
                }
                let Some(i) = index.page_index(x.target).and_then(&mut sheet_of) else { continue };
                let at = HyperlinkSource::Text { story: st.id, start: pos, end: pos + designcraft_doc::XREF_MARK.len_utf8() };
                let contents = format!("Cross-reference: {}", x.format);
                links.add(Source { dest: Dest::Sheet(i), contents, para: Some((st.id, st.para_at(pos))) }, places.of(&at));
            }
        }
        Ok(links)
    }

    fn add(&mut self, source: Source, areas: Vec<(usize, Rect)>) {
        for (spread, area) in areas {
            self.on.entry(spread).or_default().push((self.sources.len(), area));
        }
        self.sources.push(source);
    }

    /// The sources with an area on sheet `sh`, and where on it.
    fn on_sheet(&self, sh: &Sheet) -> impl Iterator<Item = (usize, krilla::geom::Rect)> {
        self.on.get(&sh.spread).into_iter().flatten().filter_map(|(source, area)| Some((*source, on_page(*area, sh)?)))
    }

    /// How many link annotations the hyperlinks and cross-references get on all sheets.
    pub(crate) fn count(&self) -> usize {
        self.sheets.iter().map(|sh| self.on_sheet(sh).count()).sum()
    }

    /// The link annotations of sheet `idx`; those on text come apart, with their paragraph. `buttons_as_fields`:
    /// buttons are written as fields with their actions, so they get no link.
    pub(crate) fn annotations(&self, idx: usize, buttons_as_fields: bool) -> (Vec<Annotation>, Vec<StoryLink>) {
        let (doc, sheets) = (self.doc, self.sheets);
        let (mut out, mut tagged) = (Vec::new(), Vec::new());
        let Some(sh) = sheets.get(idx) else { return (out, tagged) };
        for (source, rect) in self.on_sheet(sh) {
            let Some(source) = self.sources.get(source) else { continue };
            let target = match &source.dest {
                Dest::Url(url) => Target::Action(Action::Link(LinkAction::new(url.clone()))),
                Dest::Sheet(i) => Target::Destination(XyzDestination::new(*i, krilla::geom::Point::from_xy(0.0, 0.0)).into()),
            };
            let a = Annotation::new_link(LinkAnnotation::new(rect, target), Some(source.contents.clone()));
            match source.para {
                Some(key) => tagged.push((a, key)),
                None => out.push(a),
            }
        }
        // Buttons: their bounds act on release, with the first page or URL action that resolves.
        for (xf, it) in crate::export::exported_items(doc, sh.spread) {
            let Some(b) = it.button.as_ref().filter(|_| !buttons_as_fields && it.form_field.is_none()) else { continue };
            let reported = self.reported.get_or_init(|| crate::forms::actions::reported(doc));
            let Some((action, page)) = crate::forms::actions::link_action(doc, sheets, idx, it.id, b, reported) else { continue };
            let Some(rect) = on_page(xf.transform_rect_bbox(it.bounds()), sh) else { continue };
            let target = match (action, page) {
                (designcraft_doc::ButtonAction::GoToUrl { url }, _) => Target::Action(Action::Link(LinkAction::new(url.to_string()))),
                (_, Some(i)) => Target::Destination(XyzDestination::new(i, krilla::geom::Point::from_xy(0.0, 0.0)).into()),
                (_, None) => continue,
            };
            out.push(Annotation::new_link(LinkAnnotation::new(rect, target), Some(it.name.clone())));
        }
        (out, tagged)
    }
}

/// The part of `area` (spread space) sheet `sh` shows, on its page. `None` for none.
fn on_page(area: Rect, sh: &Sheet) -> Option<krilla::geom::Rect> {
    let r = area.intersect(sh.shown());
    if r.width() <= 0.0 || r.height() <= 0.0 {
        return None;
    }
    krilla::geom::Rect::from_ltrb((r.x0 - sh.media.x0) as f32, (r.y0 - sh.media.y0) as f32, (r.x1 - sh.media.x0) as f32, (r.y1 - sh.media.y0) as f32)
}

/// A story composed for one place, with its lines in the frames that show there.
struct ShownText {
    composed: Arc<ComposedStory>,
    /// The frames (by their index in `composed`), each with its spread and the transform of its text space to it.
    frames: Vec<(usize, usize, Affine)>,
    /// The bytes of each line, with its frame's place in `frames` and its own in the frame.
    lines: Vec<(Range<usize>, usize, usize)>,
    /// No line starts or ends before one listed earlier, so that the lines of a range are found without looking at all.
    ordered: bool,
}

impl ShownText {
    fn new(composed: Arc<ComposedStory>, frames: Vec<(usize, usize, Affine)>) -> Self {
        let lines: Vec<_> = frames
            .iter()
            .enumerate()
            .filter_map(|(at, (ft, ..))| Some((at, composed.frames.get(*ft)?)))
            .flat_map(|(at, ft)| ft.lines.iter().enumerate().map(move |(l, line)| (line.range.clone(), at, l)))
            .collect();
        let ordered = lines.is_sorted_by(|(a, ..), (b, ..)| a.start <= b.start && a.end <= b.end);
        ShownText { composed, frames, lines, ordered }
    }

    /// The areas of the bytes `start..end`, each with its spread.
    fn areas(&self, start: usize, end: usize, out: &mut Vec<(usize, Rect)>) {
        let within = if self.ordered {
            let from = self.lines.partition_point(|(line, ..)| line.end <= start);
            let to = self.lines.partition_point(|(line, ..)| line.start < end);
            self.lines.get(from..to).unwrap_or_default()
        } else {
            self.lines.as_slice()
        };
        for (line, at, l) in within {
            if line.end <= start || line.start >= end {
                continue;
            }
            let Some((ft, spread, xf)) = self.frames.get(*at) else { continue };
            let Some(l) = self.composed.frames.get(*ft).and_then(|ft| ft.lines.get(*l)) else { continue };
            // Every glyph the source's characters produced, not only the ones that own
            // their bytes: the glyphs of generated text — a cross-reference's — all point
            // at the one marker character, and only the first of them owns it, so asking
            // for owned bytes measured the first letter and nothing else (#1446).
            //
            // The bullet or number a paragraph's list adds is not the paragraph's text,
            // but the composer gives it the first character's offset and no length, so a
            // link starting at that character took the label in and the rectangle
            // covered text outside the link. So `list_label` glyphs are left out, and so are the zero-length glyphs that are not
            // generated text (kenten marks, ruby, kashidas, tab leaders, a cluster's later glyphs): they
            // sit over or inside text that is counted already (noted in review).
            for (x0, x1) in visual_link_spans(l.glyphs.iter().filter_map(|g| {
                // Decorative marks do not partition a text row. Generated cross-reference
                // glyphs do count even when only their first glyph owns the source byte.
                if g.list_label || (g.len == 0 && g.generated_text.is_none()) {
                    return None;
                }
                let stacked = self.composed.styles.get(g.style as usize).is_some_and(|style| style.warichu);
                Some((link_row(stacked, g.y), g.x, g.x + g.adv, g.byte >= start && g.byte < end))
            })) {
                let r = Rect::new(x0, l.baseline - l.ascent, x1, l.baseline + l.descent);
                out.push((*spread, xf.transform_rect_bbox(r)));
            }
        }
    }
}

/// Finds where links' sources are on the exported spreads.
struct Places<'a> {
    doc: &'a Document,
    cache: &'a designcraft_compose::Cache,
    /// The exported spreads, in document order.
    spreads: BTreeSet<usize>,
    /// Where every item with a link, and every frame of a story with one, is.
    located: HashMap<ItemId, ItemLoc>,
    /// For each top-level item of a parent, the spreads that show it and its transform there, page by page. Made for the
    /// first source on a parent.
    shown_parents: Option<ShownParents>,
    /// The items anchored in text. Made for the first story with a frame that is one.
    anchored: Option<HashMap<ItemId, &'a Item>>,
    stories: HashMap<StoryId, Rc<Vec<ShownText>>>,
}

/// Top-level parent item → (spread, absolute page, transform).
type ShownParents = HashMap<ItemId, Vec<(usize, usize, Affine)>>;

impl<'a> Places<'a> {
    fn new(doc: &'a Document, cache: &'a designcraft_compose::Cache, sheets: &[Sheet]) -> Self {
        let mut wanted: HashSet<ItemId> = HashSet::new();
        let mut stories: HashSet<StoryId> = doc.stories.values().filter(|st| !st.xrefs.is_empty()).map(|st| st.id).collect();
        for h in &doc.hyperlinks {
            match &h.source {
                HyperlinkSource::Item { id } => _ = wanted.insert(*id),
                HyperlinkSource::Text { story, .. } => _ = stories.insert(*story),
            }
        }
        for story in stories {
            wanted.extend(cache.get(doc, story, None).frames.iter().map(|ft| ft.frame));
        }
        Places {
            doc,
            cache,
            spreads: sheets.iter().map(|sh| sh.spread).collect(),
            located: locate(doc, &wanted),
            shown_parents: None,
            anchored: None,
            stories: HashMap::new(),
        }
    }

    /// The areas `source` covers, each with its spread: on one spread first its own items, then what each page shows of
    /// its parent.
    fn of(&mut self, source: &HyperlinkSource) -> Vec<(usize, Rect)> {
        match source {
            HyperlinkSource::Item { id } => {
                let Some(loc) = self.located.get(id).cloned() else { return Vec::new() };
                let Some(bounds) = self.doc.item_at(&loc).map(Item::bounds) else { return Vec::new() };
                self.on(&loc).into_iter().map(|(spread, _, xf)| (spread, xf.transform_rect_bbox(bounds))).collect()
            }
            HyperlinkSource::Text { story, start, end } => {
                let mut out = Vec::new();
                for text in self.story(*story).iter() {
                    text.areas(*start, *end, &mut out);
                }
                out
            }
        }
    }

    /// Where the item at `loc` is drawn: the spread, the page that shows it for an item of a parent (#2910), and the
    /// transform of its parent's space to the spread.
    fn on(&mut self, loc: &ItemLoc) -> Vec<(usize, Option<usize>, Affine)> {
        let doc = self.doc;
        if !shown(doc, loc) {
            return Vec::new();
        }
        match loc.spread {
            SpreadRef::Doc(si) => self.spreads.contains(&si).then(|| (si, None, doc.parent_xf(loc))).into_iter().collect(),
            SpreadRef::Parent(_) => {
                let top = doc.spread(loc.spread).zip(loc.path.first()).and_then(|(sp, i)| sp.items.get(*i)).map(|it| it.id);
                let shown = self.shown_parents.get_or_insert_with(|| shown_parents(doc, &self.spreads));
                let pages = top.and_then(|top| shown.get(&top)).map(Vec::as_slice).unwrap_or_default();
                pages.iter().map(|(si, page, xf)| (*si, Some(*page), *xf * doc.parent_xf(loc))).collect()
            }
        }
    }

    /// Story `sid` wherever it shows: its own frames, then, for frames on a parent, as composed for each page that shows it
    /// (its page numbers).
    fn story(&mut self, sid: StoryId) -> Rc<Vec<ShownText>> {
        if let Some(known) = self.stories.get(&sid) {
            return Rc::clone(known);
        }
        let (doc, cache) = (self.doc, self.cache);
        let own = cache.get(doc, sid, None);
        let mut frames = Vec::new();
        let mut pages: BTreeSet<usize> = BTreeSet::new();
        let mut placements: Option<HashMap<ItemId, Placement>> = None;
        for (at, ft) in own.frames.iter().enumerate() {
            if let Some(loc) = self.located.get(&ft.frame).cloned() {
                let Some(it) = doc.item_at(&loc) else { continue };
                for (spread, page, xf) in self.on(&loc) {
                    match page {
                        None => frames.push((at, spread, xf * doc.text_xf(it))),
                        Some(page) => _ = pages.insert(page),
                    }
                }
                continue;
            }
            // A frame anchored in another story.
            let anchored = self.anchored.get_or_insert_with(|| {
                let mut items = HashMap::new();
                for (_, it) in doc.anchored_items() {
                    items.entry(it.id).or_insert(it);
                }
                items
            });
            let Some(it) = anchored.get(&ft.frame) else { continue };
            let placements = placements.get_or_insert_with(|| {
                designcraft_compose::frame_placements_with(doc, sid, &mut |host| cache.get(doc, host, None)).into_iter().collect()
            });
            if let Some(Placement { spread: SpreadRef::Doc(si), xf }) = placements.get(&ft.frame)
                && self.spreads.contains(si)
            {
                frames.push((at, *si, *xf * doc.text_xf(it)));
            }
        }
        let mut out = vec![ShownText::new(own, frames)];
        for page in pages {
            let composed = cache.get(doc, sid, Some(page));
            let mut frames = Vec::new();
            for (at, ft) in composed.frames.iter().enumerate() {
                let Some(loc) = self.located.get(&ft.frame).cloned() else { continue };
                let Some(it) = doc.item_at(&loc) else { continue };
                let here = self.on(&loc).into_iter().filter(|(_, on, _)| *on == Some(page));
                frames.extend(here.map(|(spread, _, xf)| (at, spread, xf * doc.text_xf(it))));
            }
            out.push(ShownText::new(composed, frames));
        }
        let out = Rc::new(out);
        self.stories.insert(sid, Rc::clone(&out));
        out
    }
}

/// Where each item of `wanted` is ([`Document::find`]), found in one walk.
fn locate(doc: &Document, wanted: &HashSet<ItemId>) -> HashMap<ItemId, ItemLoc> {
    fn walk(it: &Item, spread: SpreadRef, path: &mut Vec<usize>, wanted: &HashSet<ItemId>, out: &mut HashMap<ItemId, ItemLoc>) {
        if wanted.contains(&it.id) {
            out.entry(it.id).or_insert_with(|| ItemLoc { spread, path: path.clone() });
        }
        for (i, child) in it.children().iter().enumerate() {
            path.push(i);
            walk(child, spread, path, wanted, out);
            path.pop();
        }
    }
    let mut out = HashMap::new();
    if wanted.is_empty() {
        return out;
    }
    for spread in doc.spread_refs() {
        for (i, it) in doc.spread(spread).into_iter().flat_map(|sp| sp.items.iter()).enumerate() {
            walk(it, spread, &mut vec![i], wanted, &mut out);
        }
    }
    out
}

/// Every top-level parent item the pages of `spreads` show.
fn shown_parents(doc: &Document, spreads: &BTreeSet<usize>) -> ShownParents {
    let mut out = ShownParents::new();
    let mut first = 0usize;
    for (si, sp) in doc.spreads.iter().enumerate() {
        for pi in (0..sp.pages.len()).filter(|_| spreads.contains(&si)) {
            let page = first.saturating_add(pi);
            for (xf, it) in crate::export::shown_parent_items(doc, si, pi) {
                let on = out.entry(it.id).or_default();
                // An item a page shows through two parents is where the first puts it.
                if on.last().is_none_or(|(_, last, _)| *last != page) {
                    on.push((si, page, xf));
                }
            }
        }
        first = first.saturating_add(sp.pages.len());
    }
    out
}

/// Selected horizontal spans, split by intervening unselected text, not by empty
/// letter spacing. The composer retains logical glyph order after bidi positioning;
/// sort the positioned text by row and x instead. Separate rows (warichu, for example)
/// must not act as separators for one another. Non-finite or zero-width glyphs cannot
/// define clickable coverage or a visible separator.
fn link_row(stacked: bool, y: f64) -> f64 {
    if stacked { y } else { 0.0 }
}

fn visual_link_spans(glyphs: impl Iterator<Item = (f64, f64, f64, bool)>) -> Vec<(f64, f64)> {
    let mut glyphs: Vec<_> = glyphs.filter(|(y, x0, x1, _)| y.is_finite() && x0.is_finite() && x1.is_finite() && x1 > x0).collect();
    glyphs.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    let mut out = Vec::new();
    let mut first = 0;
    while first < glyphs.len() {
        let row = glyphs[first].0;
        let end = first + glyphs[first..].iter().take_while(|g| g.0 == row).count();
        let items = &glyphs[first..end];
        let selected = items.iter().filter(|g| g.3);
        let left = selected.clone().map(|g| g.1).fold(f64::INFINITY, f64::min);
        let right = selected.map(|g| g.2).fold(f64::NEG_INFINITY, f64::max);
        let mut cursor = left;
        // Subtract unselected advances even when they overlap selected glyphs. Prefer
        // a smaller clickable region over assigning another text cluster this link.
        for (_, x0, x1, _) in items.iter().filter(|g| !g.3) {
            if *x1 <= cursor || *x0 >= right {
                continue;
            }
            if *x0 > cursor {
                out.push((cursor, *x0));
            }
            cursor = cursor.max(*x1);
        }
        if cursor < right {
            out.push((cursor, right));
        }
        first = end;
    }
    out
}

#[cfg(test)]
mod visual_link_tests {
    use super::{link_row, visual_link_spans};

    #[test]
    fn bidi_selection_does_not_cover_intervening_unselected_text() {
        // Logical order differs from visual order: selected Hebrew at the right,
        // then a selected digit at the left, with unselected digits between them.
        let glyphs = [(0.0, 30.0, 40.0, true), (0.0, 0.0, 10.0, true), (0.0, 10.0, 20.0, false), (0.0, 20.0, 30.0, false)];
        assert_eq!(visual_link_spans(glyphs.into_iter()), [(0.0, 10.0), (30.0, 40.0)]);
    }

    #[test]
    fn letter_spacing_and_zero_width_marks_do_not_split_selected_text() {
        let glyphs = [(0.0, 0.0, 10.0, true), (0.0, 12.0, 22.0, true), (0.0, 11.0, 11.0, false)];
        assert_eq!(visual_link_spans(glyphs.into_iter()), [(0.0, 22.0)]);
    }

    #[test]
    fn baseline_shifted_unselected_text_is_still_a_separator() {
        let glyphs = [(link_row(false, 0.0), 0.0, 10.0, true), (link_row(false, -5.0), 10.0, 20.0, false), (link_row(false, 0.0), 20.0, 30.0, true)];
        assert_eq!(visual_link_spans(glyphs.into_iter()), [(0.0, 10.0), (20.0, 30.0)]);
    }

    #[test]
    fn overlapping_unselected_advance_is_not_clickable() {
        let glyphs = [(0.0, 0.0, 20.0, true), (0.0, 10.0, 15.0, false), (0.0, 15.0, 25.0, true)];
        assert_eq!(visual_link_spans(glyphs.into_iter()), [(0.0, 10.0), (15.0, 25.0)]);
    }

    #[test]
    fn another_text_row_is_not_a_separator() {
        let glyphs = [(0.0, 0.0, 10.0, true), (0.0, 20.0, 30.0, true), (link_row(true, 5.0), 10.0, 20.0, false)];
        assert_eq!(visual_link_spans(glyphs.into_iter()), [(0.0, 30.0)]);
    }
}

/// How many entries [`outline`] has.
pub(crate) fn outline_count(doc: &Document, sheets: &[Sheet]) -> usize {
    let mut count = 0usize;
    let mut pending: Vec<&Bookmark> = doc.bookmarks.iter().collect();
    while let Some(b) = pending.pop() {
        // An entry whose page isn't exported takes those under it along.
        if sheet_of_page(doc, sheets, b.page).is_some() {
            count = count.saturating_add(1);
            pending.extend(&b.children);
        }
    }
    count
}

/// The document outline from the bookmarks (bookmarks to pages that weren't exported are skipped).
pub(crate) fn outline(doc: &Document, sheets: &[Sheet]) -> Option<Outline> {
    fn node(doc: &Document, sheets: &[Sheet], b: &Bookmark) -> Option<OutlineNode> {
        let i = sheet_of_page(doc, sheets, b.page)?;
        let mut n = OutlineNode::new(b.name.clone(), XyzDestination::new(i, krilla::geom::Point::from_xy(0.0, 0.0)));
        for c in &b.children {
            if let Some(cn) = node(doc, sheets, c) {
                n.push_child(cn);
            }
        }
        Some(n)
    }
    if doc.bookmarks.is_empty() {
        return None;
    }
    let mut o = Outline::new();
    for b in &doc.bookmarks {
        if let Some(n) = node(doc, sheets, b) {
            o.push_child(n);
        }
    }
    Some(o)
}

#[cfg(test)]
mod tests {
    use super::allowed_link;

    #[test]
    fn only_web_and_mail_schemes_become_link_annotations() {
        for ok in ["https://example.com", "HTTP://example.com", "mailto:a@b.example"] {
            assert_eq!(allowed_link(ok), Some(ok));
        }
        for bad in [
            "javascript:alert(1)",
            "JavaScript:alert(1)",
            "data:text/html,x",
            "file:///etc/passwd",
            "ftp://example.com",
            "vbscript:x",
            "example.com",
            "",
        ] {
            assert_eq!(allowed_link(bad), None, "{bad}");
        }
    }
}

/// The links are those of a plain model that asks every spread for every source.
#[cfg(test)]
mod model_tests {
    use designcraft_compose::Cache;
    use designcraft_doc::build::NewDocument;
    use designcraft_doc::{AnchorPosition, AnchoredObject, CrossRef, Hyperlink, ParaFormat};

    use super::*;
    use crate::PdfOptions;

    /// Where the item at `loc` is drawn on page `pi` of spread `si`, as the transform of its parent:
    /// an item of the spread itself (on any of its pages: `pi` is `None`), or an item of a parent page
    /// that page shows (#2910), moved onto it as the PDF draws it.
    fn placed_on(doc: &Document, loc: &ItemLoc, si: usize, pi: Option<usize>) -> Option<Affine> {
        if !shown(doc, loc) {
            return None;
        }
        match (loc.spread, pi) {
            (SpreadRef::Doc(s), None) => (s == si).then(|| doc.parent_xf(loc)),
            (SpreadRef::Parent(_), Some(pi)) => {
                let top = doc.spread(loc.spread)?.items.get(*loc.path.first()?)?.id;
                let (xf, _) = crate::export::shown_parent_items(doc, si, pi).into_iter().find(|(_, it)| it.id == top)?;
                Some(xf * doc.parent_xf(loc))
            }
            _ => None,
        }
    }

    /// The pages a link's rectangles are looked for on: the spread's own items (`None`), then each
    /// page's parent items.
    fn page_slots(doc: &Document, si: usize) -> impl Iterator<Item = Option<usize>> {
        let pages = doc.spreads.get(si).map_or(0, |sp| sp.pages.len());
        std::iter::once(None).chain((0..pages).map(Some))
    }

    /// Spread-space rectangles covered by a hyperlink source on spread `si`.
    fn source_rects(doc: &Document, cache: &designcraft_compose::Cache, src: &HyperlinkSource, si: usize) -> Vec<Rect> {
        match src {
            HyperlinkSource::Item { id } => {
                let (Some(loc), Some(it)) = (doc.find(*id), doc.item(*id)) else { return vec![] };
                page_slots(doc, si).filter_map(|pi| placed_on(doc, &loc, si, pi)).map(|xf| xf.transform_rect_bbox(it.bounds())).collect()
            }
            HyperlinkSource::Text { story, start, end } => {
                let first = doc.first_page_of_spread(si);
                let own = cache.get(doc, *story, None);
                let on_parent = own.frames.iter().any(|ft| doc.find(ft.frame).is_some_and(|l| matches!(l.spread, SpreadRef::Parent(_))));
                let mut out = Vec::new();
                for pi in page_slots(doc, si) {
                    // Text on a parent page is composed for each page that shows it (its page numbers).
                    let cs = match pi {
                        None => own.clone(),
                        Some(pi) if on_parent => cache.get(doc, *story, Some(first + pi)),
                        Some(_) => continue,
                    };
                    for ft in &cs.frames {
                        let Some(it) = doc.item(ft.frame).or_else(|| doc.anchored_item(ft.frame)) else { continue };
                        let m: Affine = match doc.find(ft.frame) {
                            Some(loc) => {
                                let Some(xf) = placed_on(doc, &loc, si, pi) else { continue };
                                xf * doc.text_xf(it)
                            }
                            None => {
                                if pi.is_some() {
                                    continue;
                                }
                                let Some(placement) =
                                    designcraft_compose::frame_placement_with(doc, *story, ft.frame, &mut |host| cache.get(doc, host, None))
                                else {
                                    continue;
                                };
                                if placement.spread != SpreadRef::Doc(si) {
                                    continue;
                                }
                                placement.xf * doc.text_xf(it)
                            }
                        };
                        for l in &ft.lines {
                            if l.range.end <= *start || l.range.start >= *end {
                                continue;
                            }
                            // Every glyph the source's characters produced, not only the ones that own
                            // their bytes: the glyphs of generated text — a cross-reference's — all point
                            // at the one marker character, and only the first of them owns it, so asking
                            // for owned bytes measured the first letter and nothing else (#1446).
                            //
                            // The bullet or number a paragraph's list adds is not the paragraph's text,
                            // but the composer gives it the first character's offset and no length, so a
                            // link starting at that character took the label in and the rectangle
                            // covered text outside the link. So `list_label` glyphs are left out, and so are the zero-length glyphs that are not
                            // generated text (kenten marks, ruby, kashidas, tab leaders, a cluster's later glyphs): they
                            // sit over or inside text that is counted already (noted in review).
                            for (x0, x1) in visual_link_spans(l.glyphs.iter().filter_map(|g| {
                                // Decorative marks do not partition a text row. Generated cross-reference
                                // glyphs do count even when only their first glyph owns the source byte.
                                if g.list_label || (g.len == 0 && g.generated_text.is_none()) {
                                    return None;
                                }
                                let stacked = cs.styles.get(g.style as usize).is_some_and(|style| style.warichu);
                                Some((link_row(stacked, g.y), g.x, g.x + g.adv, g.byte >= *start && g.byte < *end))
                            })) {
                                let r = Rect::new(x0, l.baseline - l.ascent, x1, l.baseline + l.descent);
                                out.push(m.transform_rect_bbox(r));
                            }
                        }
                    }
                }
                out
            }
        }
    }

    /// (sheet, source, area on the sheet) of the links on text and items, in the order they are written.
    fn model(d: &Document, cache: &Cache, sheets: &[Sheet]) -> Vec<(usize, usize, [i64; 4])> {
        let xrefs = d.stories.values().flat_map(|st| {
            let marks = st.text.match_indices(designcraft_doc::XREF_MARK).zip(&st.xrefs);
            marks.map(|((at, mark), _)| HyperlinkSource::Text { story: st.id, start: at, end: at + mark.len() })
        });
        let sources: Vec<HyperlinkSource> = d.hyperlinks.iter().map(|h| h.source.clone()).chain(xrefs).collect();
        let mut out = Vec::new();
        for (i, sh) in sheets.iter().enumerate() {
            for (source, at) in sources.iter().enumerate() {
                let areas = source_rects(d, cache, at, sh.spread);
                out.extend(areas.into_iter().filter_map(|r| on_page(r, sh)).map(|r| (i, source, rounded(r))));
            }
        }
        out
    }

    fn rounded(r: krilla::geom::Rect) -> [i64; 4] {
        [r.left(), r.top(), r.right(), r.bottom()].map(|v| (f64::from(v) * 1000.0).round() as i64)
    }

    /// Text through frames on pages 1, 2, 4 and in a group, on the parent, in a frame anchored in the first story, and
    /// in a hidden frame; links on ranges of all of it that start and end anywhere, on items of every kind, and
    /// cross-references.
    fn document() -> Document {
        let mut d = Document::new(&NewDocument { pages: 5, facing_pages: true, ..Default::default() });
        let layer = d.default_layer();
        let words = "Some words to flow from one frame to the next one. ".repeat(40);
        let mut frames = Vec::new();
        for (si, x) in [(0, 60.0), (1, 60.0), (1, 700.0), (2, 60.0)] {
            let text = if frames.is_empty() { words.as_str() } else { "" };
            let rect = Rect::new(x, 60.0, x + 160.0, 160.0);
            frames.push(d.add_text_frame(SpreadRef::Doc(si), rect, layer, text, ParaFormat::default()).unwrap());
        }
        for pair in frames.windows(2) {
            d.thread(pair[0].0, pair[1].0).unwrap();
        }
        let (body, main) = frames[0];
        let on_parent =
            d.add_text_frame(SpreadRef::Parent(0), Rect::new(40.0, 700.0, 300.0, 740.0), layer, "Running head here", ParaFormat::default());
        let (parent_item, head) = on_parent.unwrap();
        let (hidden, unseen) =
            d.add_text_frame(SpreadRef::Doc(0), Rect::new(300.0, 300.0, 400.0, 340.0), layer, "Not seen", ParaFormat::default()).unwrap();
        d.item_mut(hidden).unwrap().hidden = true;
        // A frame of its own story, moved into the main story as an anchored object.
        let (loose, inner) =
            d.add_text_frame(SpreadRef::Doc(0), Rect::new(0.0, 0.0, 90.0, 30.0), layer, "Inside a frame", ParaFormat::default()).unwrap();
        let at = d.find(loose).unwrap().path[0];
        let spread = Arc::make_mut(&mut d.spreads[0]);
        let item = (*spread.items[at]).clone();
        let kept: Vec<_> = spread.items.iter().filter(|it| it.id != loose).cloned().collect();
        spread.items = kept.into();
        d.story_mut(main).unwrap().insert_object(5, AnchoredObject::new(item, AnchorPosition::default()));
        d.story_mut(main).unwrap().insert_xref(40, CrossRef { text: Some("page 9".into()), ..Default::default() });

        let len = d.story(main).unwrap().len();
        let text = |story, start: usize, end: usize| HyperlinkSource::Text { story, start, end };
        let mut sources = vec![
            text(main, 0, len),
            text(head, 0, 7),
            text(head, 8, 100),
            text(unseen, 0, 8),
            text(inner, 2, 9),
            text(main, 30, 30),
            text(main, len, len + 10),
            text(StoryId(9_999), 0, 5),
            HyperlinkSource::Item { id: body },
            HyperlinkSource::Item { id: parent_item },
            HyperlinkSource::Item { id: hidden },
            HyperlinkSource::Item { id: loose },
            HyperlinkSource::Item { id: ItemId(9_999) },
        ];
        // Ranges all over the story, of many lengths.
        sources.extend((0..200usize).map(|i| (i * 7919 % len, 1 + i * 104_729 % 300)).map(|(start, n)| text(main, start, start + n)));
        d.hyperlinks = sources
            .into_iter()
            .enumerate()
            .map(|(i, source)| Hyperlink {
                id: i as u64,
                name: i.to_string(),
                source,
                dest: HyperlinkDest::Url("https://example.com".into()),
                visible: false,
            })
            .collect();
        d
    }

    #[test]
    fn links_are_where_the_model_puts_them() {
        let d = document();
        let cache = Cache::new();
        for (pages, spreads, bleed) in [(None, false, false), (None, true, true), (Some(vec![1, 2]), false, true), (Some(vec![3, 0]), false, false)] {
            let opts = PdfOptions { pages: pages.clone(), spreads, bleed, ..Default::default() };
            let sheets = crate::export::page_sheets(&d, &opts).unwrap();
            let links = Links::of(&d, &cache, &sheets, true, &|| false).unwrap();
            // The cross-reference goes nowhere, so only the model places it.
            let expected: Vec<_> = model(&d, &cache, &sheets).into_iter().filter(|(_, source, _)| *source < d.hyperlinks.len()).collect();
            let found: Vec<_> =
                sheets.iter().enumerate().flat_map(|(i, sh)| links.on_sheet(sh).map(move |(source, r)| (i, source, rounded(r)))).collect();
            assert!(expected.len() > 50, "{pages:?}: {}", expected.len());
            assert_eq!(found, expected, "{pages:?} {spreads}");
            assert_eq!(links.count(), expected.len());
        }
        assert!(matches!(Links::of(&d, &cache, &[], true, &|| true), Err(PdfError::Cancelled)));
    }
}
