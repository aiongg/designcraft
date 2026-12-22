//! What a document uses: the placed files and stories in scope of a package, and the fonts of
//! their text with where each is used.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;

use designcraft_compose::{Cache, ComposedStory};
use designcraft_doc::{AssetId, Content, Document, FOOTNOTE_REF, Item, ItemId, Spread, Story, StoryId};
use designcraft_fonts::FaceRef;
use designcraft_geom::Affine;

use crate::cmd::fonts::{FontTally, tally_run};

/// Groups in groups looked into. A document nested deeper is taken whole.
const MAX_DEPTH: usize = 64;

/// Where text set in a font is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Use {
    Text,
    /// Past the end of its story's frames, or in a story without one.
    Overset,
    /// In a frame that touches no page.
    Pasteboard,
}

impl Use {
    pub(super) fn id(self) -> &'static str {
        match self {
            Use::Text => "text",
            Use::Overset => "overset",
            Use::Pasteboard => "pasteboard",
        }
    }
}

/// An object as [`Used::of`] finds it.
#[derive(Clone, Copy, Debug)]
struct Placed {
    /// Its layer shows and prints, and neither it nor a group around it is hidden or nonprinting.
    counts: bool,
    on_page: bool,
}

/// The placed files and stories of a document that go into a package.
#[derive(Debug, Default)]
pub(super) struct Used {
    pub(super) assets: BTreeSet<AssetId>,
    /// Files only hidden or nonprinting content uses, when that is left out.
    pub(super) left_out: BTreeSet<AssetId>,
    pub(super) stories: BTreeSet<StoryId>,
    /// Whether text that conditions or deletions hide counts.
    hidden_text: bool,
    objects: HashMap<ItemId, Placed>,
}

impl Used {
    /// What `d` uses; with `hidden` off, without what only hidden or nonprinting content uses.
    pub(super) fn of(d: &Document, hidden: bool) -> Self {
        let all: BTreeSet<AssetId> = d.used_assets().into_iter().filter(|id| d.assets.get(id).is_some_and(|a| !a.is_icc_profile())).collect();
        let Some(objects) = objects(d) else {
            return Used { assets: all, stories: d.stories.keys().copied().collect(), hidden_text: true, ..Used::default() };
        };
        if hidden {
            return Used { assets: all, stories: d.stories.keys().copied().collect(), hidden_text: true, objects, ..Used::default() };
        }
        let mut used = Used { objects, ..Used::default() };
        used.stories = used.counted_stories(d);
        let mut assets = BTreeSet::new();
        for sp in d.spreads.iter().chain(&d.parents) {
            sp.items.iter().for_each(|it| used.item_assets(it, &mut assets));
        }
        for (host, it) in d.anchored_items() {
            if used.stories.contains(&host) && used.counts(it.id) {
                own_assets(it, &mut assets);
            }
        }
        // Graphic cells have no object of their own.
        for story in used.stories.iter().filter_map(|id| d.stories.get(id)) {
            cell_assets(story, &mut assets);
        }
        used.left_out = all.difference(&assets).copied().collect();
        used.assets = all.intersection(&assets).copied().collect();
        used
    }

    fn counts(&self, id: ItemId) -> bool {
        self.objects.get(&id).is_some_and(|o| o.counts)
    }

    fn item_assets(&self, it: &Item, out: &mut BTreeSet<AssetId>) {
        if self.counts(it.id) {
            own_assets(it, out);
        }
        it.children().iter().for_each(|child| self.item_assets(child, out));
    }

    /// The stories with a frame that counts, and those with no frame in the document. A frame
    /// anchored in text counts when its host story does, which is found in rounds.
    fn counted_stories(&mut self, d: &Document) -> BTreeSet<StoryId> {
        let anchored = d.anchored_items();
        // Whether the object itself would count, kept while its host is not known to.
        let own: HashMap<ItemId, bool> = anchored.iter().map(|(_, it)| (it.id, self.counts(it.id))).collect();
        for (_, it) in &anchored {
            if let Some(o) = self.objects.get_mut(&it.id) {
                o.counts = false;
            }
        }
        let mut counted = BTreeSet::new();
        loop {
            let before = counted.len();
            for (id, story) in &d.stories {
                let mut frames = story.frames.iter().filter_map(|f| self.objects.get(f)).peekable();
                if frames.peek().is_none() || frames.any(|f| f.counts) {
                    counted.insert(*id);
                }
            }
            if counted.len() == before {
                return counted;
            }
            for (host, it) in &anchored {
                if counted.contains(host)
                    && own.get(&it.id) == Some(&true)
                    && let Some(o) = self.objects.get_mut(&it.id)
                {
                    o.counts = true;
                }
            }
        }
    }

    /// The fonts the text of the stories in scope is set in, with the characters each sets, and
    /// where each is used.
    pub(super) fn fonts(&self, d: &Document, cache: &Cache) -> (FontTally, FontUses) {
        let (mut tally, mut uses) = (FontTally::new(), FontUses::new());
        for (id, story) in self.stories.iter().filter_map(|id| Some((id, d.stories.get(id)?))) {
            let composed = cache.get(d, *id, None);
            let parts = self.parts(story, &composed);
            self.story_fonts(d, story, &parts, 0, &mut tally, &mut uses);
        }
        (tally, uses)
    }

    /// Where the bytes of `story` are, in order and without a gap.
    fn parts(&self, story: &Story, composed: &ComposedStory) -> Vec<(Range<usize>, Use)> {
        let mut parts: Vec<(Range<usize>, Use)> = Vec::new();
        let mut at = 0;
        for f in &composed.frames {
            let off = self.objects.get(&f.frame).is_some_and(|o| !o.on_page);
            let end = f.range.end.min(story.text.len());
            if end > at {
                parts.push((at..end, if off { Use::Pasteboard } else { Use::Text }));
                at = end;
            }
        }
        // Text between what the last frame shows and its overset is hidden there, not overset.
        let end = if story.frames.is_empty() { at } else { composed.overset_at.unwrap_or(story.text.len()).clamp(at, story.text.len()) };
        if end > at {
            let last = parts.last().map_or(Use::Text, |(_, u)| *u);
            parts.push((at..end, last));
            at = end;
        }
        parts.push((
            at..usize::MAX,
            if composed.is_overset() || story.frames.is_empty() { Use::Overset } else { parts.last().map_or(Use::Text, |p| p.1) },
        ));
        parts
    }

    fn story_fonts(&self, d: &Document, st: &Story, parts: &[(Range<usize>, Use)], depth: usize, tally: &mut FontTally, uses: &mut FontUses) {
        if depth > MAX_DEPTH {
            return;
        }
        let place = |at: usize| parts.iter().find(|(r, _)| r.contains(&at)).map_or(Use::Text, |p| p.1);
        let runs: Vec<_> = st.runs().collect();
        let mut tables = HashMap::new();
        for (pi, r) in st.para_ranges().iter().enumerate() {
            let Some(para) = st.paras.get(pi) else { continue };
            if let Some(table) = para.table {
                tables.insert(table, place(r.start));
            }
            let (_, base) = d.styles.resolve_para(para);
            let first = runs.partition_point(|(run, _)| run.end < r.start);
            for (run, format) in runs[first..].iter().take_while(|(run, _)| run.start <= r.end) {
                if !self.hidden_text && d.hides_run(&base, format) {
                    continue;
                }
                let props = d.styles.resolve_char(&base, format);
                let within = run.start.max(r.start)..run.end.min(r.end);
                if r.is_empty() {
                    // The font of its mark still sets its line.
                    if run.contains(&r.start) {
                        count(d, &props, "", place(r.start), tally, uses);
                    }
                    continue;
                }
                for (part, place) in parts {
                    let text = st.text.get(within.start.max(part.start)..within.end.min(part.end).max(within.start.max(part.start)));
                    if let Some(text) = text.filter(|t| !t.is_empty()) {
                        count(d, &props, text, *place, tally, uses);
                    }
                }
            }
        }
        // Text in cells and notes is where the table or the reference to the note is.
        for (id, table) in &st.tables {
            let place = tables.get(id).copied().unwrap_or(Use::Overset);
            for cell in &table.cells {
                self.story_fonts(d, &cell.text, &[(0..usize::MAX, place)], depth + 1, tally, uses);
            }
        }
        let references = st.text.match_indices(FOOTNOTE_REF).map(|(at, _)| place(at));
        for (note, place) in st.notes.iter().zip(references.chain(std::iter::repeat(place(0)))) {
            self.story_fonts(d, &note.text, &[(0..usize::MAX, place)], depth + 1, tally, uses);
        }
        for note in &st.endnotes {
            self.story_fonts(d, &note.text, &[(0..usize::MAX, place(0))], depth + 1, tally, uses);
        }
    }
}

/// Where each font (family, style) is used.
pub(super) type FontUses = BTreeMap<(String, String), BTreeSet<Use>>;

fn count(d: &Document, props: &designcraft_doc::CharProps, text: &str, place: Use, tally: &mut FontTally, uses: &mut FontUses) {
    let mut here = FontTally::new();
    tally_run(d, props, text, &mut here);
    for (font, (n, characters)) in here {
        uses.entry(font.clone()).or_default().insert(place);
        let entry = tally.entry(font).or_default();
        entry.0 += n;
        entry.1.extend(characters);
    }
}

fn own_assets(it: &Item, out: &mut BTreeSet<AssetId>) {
    if let Content::Graphic(g) = &it.content {
        out.insert(g.asset);
    }
    out.extend(it.media.as_ref().and_then(|m| m.poster));
}

/// The graphics of `story`'s table cells, in nested tables and notes too.
fn cell_assets(story: &Story, out: &mut BTreeSet<AssetId>) {
    let mut stories = vec![story];
    while let Some(st) = stories.pop() {
        for cell in st.tables.values().flat_map(|t| &t.cells) {
            out.extend(cell.graphic.as_ref().map(|g| g.asset));
            stories.push(&cell.text);
        }
        stories.extend(st.notes.iter().chain(&st.endnotes).map(|n| &n.text));
    }
}

/// Every object of `d`; `None` when it is nested too deep to be looked through.
fn objects(d: &Document) -> Option<HashMap<ItemId, Placed>> {
    let mut out = HashMap::new();
    let prints = |it: &Item| d.layer(it.layer).is_none_or(|layer| layer.visible && layer.printable);
    for sp in &d.spreads {
        for it in &sp.items {
            walk(Some(sp), it, Affine::IDENTITY, prints(it), 0, &mut out)?;
        }
    }
    for it in d.parents.iter().flat_map(|sp| &sp.items) {
        walk(None, it, Affine::IDENTITY, prints(it), 0, &mut out)?;
    }
    // An object in text is on the layer of the frame that shows it: its host story decides. A
    // group comes before what is in it.
    for (_, it) in d.anchored_items() {
        if !out.contains_key(&it.id) {
            walk(None, it, Affine::IDENTITY, true, 0, &mut out)?;
        }
    }
    d.stories.values().all(|st| nesting(st, 0)).then_some(out)
}

fn walk(sp: Option<&Spread>, it: &Item, parent: Affine, counts: bool, depth: usize, out: &mut HashMap<ItemId, Placed>) -> Option<()> {
    if depth > MAX_DEPTH {
        return None;
    }
    let counts = counts && !it.hidden && !it.nonprinting;
    let on_page = sp.is_none_or(|sp| {
        let b = parent.transform_rect_bbox(it.bounds());
        sp.pages.iter().map(designcraft_doc::Page::bounds).any(|p| b.x1 > p.x0 && b.x0 < p.x1 && b.y1 > p.y0 && b.y0 < p.y1)
    });
    out.insert(it.id, Placed { counts, on_page });
    it.children().iter().try_for_each(|child| walk(sp, child, parent * it.xf, counts, depth + 1, out))
}

/// Whether the tables and notes of `st` nest no deeper than is looked into.
fn nesting(st: &Story, depth: usize) -> bool {
    depth <= MAX_DEPTH
        && st.tables.values().flat_map(|t| &t.cells).all(|c| nesting(&c.text, depth + 1))
        && st.notes.iter().chain(&st.endnotes).all(|n| nesting(&n.text, depth + 1))
}

/// Add the faces that draw the visible glyphs of `cs` (table cells and footnotes included) to
/// `out`, each once.
pub(super) fn drawn_faces(cs: &ComposedStory, depth: usize, out: &mut Vec<FaceRef>) {
    // Cells and footnotes hold composed stories of their own; tables nest only so deep.
    if depth > 16 {
        return;
    }
    for f in &cs.frames {
        for g in f.lines.iter().flat_map(|l| &l.glyphs).filter(|g| g.visible) {
            if !out.iter().any(|o| o.id() == g.face.id()) {
                out.push(g.face);
            }
        }
        for c in f.tables.iter().flat_map(|t| &t.cells) {
            drawn_faces(&c.text, depth + 1, out);
        }
        for n in &f.notes {
            drawn_faces(&n.text, depth + 1, out);
        }
    }
}
