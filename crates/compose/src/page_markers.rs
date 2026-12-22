//! Page number markers: what Current, Next and Previous Page Number show, and how a paragraph
//! that runs on into frames on other pages is laid out with them.
//!
//! **What they show.** A marker shows a page name of the frame its line is set in ([`PageNames`]):
//! Current that frame's own page, Next and Previous the page of the frame after or before the
//! *tracked* frame in its thread. The tracked frame ([`tracked_frame`]) is the topmost frame of
//! another thread that the marker's frame touches or overlaps, so a small frame at the foot of a
//! column reads "Continued on page 7"; without one it is the marker's own frame. A marker without
//! such a neighbour shows nothing. On a parent page all three show the parent's prefix, and a
//! parent item shown on a document page has no neighbours.
//!
//! **Layout.** The names have widths, so they decide where lines break, and where lines break
//! decides which frame, and so which name, a marker gets. [`PageRelays`] settles that.

use std::collections::HashSet;
use std::sync::Arc;

use designcraft_doc::{Document, Item, ItemId, SpreadRef, Story, StoryId, story};
use designcraft_geom::{Affine, Point, Rect};

use crate::shape::{Glyph, SubstCtx};
use crate::{ComposeOptions, FrameSpec, Placement};

/// What Current Page Number shows in a frame beside the pages of its spread.
pub const PASTEBOARD: &str = "PB";

/// What a page number marker shows where there are no pages: in a story without a frame.
const NO_PAGE: &str = "#";

/// How far apart two edges may be and still touch, in points.
const TOUCH: f64 = 0.01;

/// Whether `c` is a Current, Next or Previous Page Number marker.
pub fn is_page_marker(c: char) -> bool {
    matches!(c, story::PAGE_NUMBER | story::NEXT_PAGE_NUMBER | story::PREV_PAGE_NUMBER)
}

/// What each page number marker shows in one frame. `None` where there are no pages (`#`); an
/// empty name shows nothing and takes no room.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PageNames {
    pub current: Option<String>,
    pub next: Option<String>,
    pub previous: Option<String>,
}

impl PageNames {
    /// All three markers show `name`, as on a parent page its prefix.
    pub fn same(name: Option<String>) -> Self {
        Self { next: name.clone(), previous: name.clone(), current: name }
    }

    /// A parent item on the page named `name`: it is in no thread, so it has no neighbours.
    pub fn parent_item(name: String) -> Self {
        Self { current: Some(name), next: Some(String::new()), previous: Some(String::new()) }
    }

    /// The text the page number marker `marker` shows.
    pub fn shown(&self, marker: char) -> &str {
        let name = match marker {
            story::NEXT_PAGE_NUMBER => &self.next,
            story::PREV_PAGE_NUMBER => &self.previous,
            _ => &self.current,
        };
        name.as_deref().unwrap_or(NO_PAGE)
    }
}

/// Which page number markers a story shows, its table cells, footnotes and endnotes included.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    /// Any that depends on the page its frame is on (section markers too).
    pub page: bool,
    /// Next or Previous Page Number.
    pub neighbours: bool,
}

impl Marks {
    pub fn of(st: &Story) -> Self {
        let mut marks = Self::default();
        crate::vars::story_each(st, 0, &mut |s| {
            marks.neighbours |= s.text.contains([story::NEXT_PAGE_NUMBER, story::PREV_PAGE_NUMBER]);
            marks.page |= s.text.contains([story::PAGE_NUMBER, story::SECTION_MARKER]);
        });
        marks.page |= marks.neighbours;
        marks
    }
}

/// Where a frame is: its spread and its bounding box there.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Spot {
    pub spread: SpreadRef,
    pub bounds: Rect,
}

/// A frame of a thread that a frame touching it tracks.
struct Threaded {
    frame: ItemId,
    story: StoryId,
    bounds: Rect,
}

/// Reads the page names of frames. `placed`: where anchored frames sit on their spreads.
pub(crate) struct NameReader<'a> {
    doc: &'a Document,
    placed: &'a [(ItemId, Placement)],
    /// The frames of threads on the spread asked for last, back to front.
    threads: Option<(SpreadRef, Vec<Threaded>)>,
}

impl<'a> NameReader<'a> {
    pub fn new(doc: &'a Document, placed: &'a [(ItemId, Placement)]) -> Self {
        Self { doc, placed, threads: None }
    }

    /// Where frame `id` is; `None` for a frame on no spread.
    fn spot(&self, id: ItemId) -> Option<Spot> {
        if let Some(loc) = self.doc.find(id) {
            return Some(Spot { spread: loc.spread, bounds: self.doc.spread_bounds(&loc).unwrap_or(Rect::ZERO) });
        }
        let place = self.placed.iter().find_map(|(placed, p)| (*placed == id).then_some(*p))?;
        let bounds = self.doc.anchored_item(id)?.bounds_under(place.xf).unwrap_or(Rect::ZERO);
        Some(Spot { spread: place.spread, bounds })
    }

    /// The names the markers show in frame `frame` of story `sid`, which is at `spot`. Next and
    /// Previous are read only when `neighbours` asks for them.
    pub fn names(&mut self, (sid, frame): (StoryId, ItemId), spot: Option<Spot>, neighbours: bool) -> PageNames {
        let Some(spot) = spot else { return PageNames::default() };
        let current = page_name(self.doc, spot);
        if matches!(spot.spread, SpreadRef::Parent(_)) {
            return PageNames::same(current);
        }
        if !neighbours {
            return PageNames { current, ..PageNames::default() };
        }
        let tracked = self.tracked((sid, frame), spot);
        PageNames { current, next: self.neighbour(tracked, true), previous: self.neighbour(tracked, false) }
    }

    /// The frame, and its story, that Next and Previous follow in frame `frame` of story `sid`.
    fn tracked(&mut self, (sid, frame): (StoryId, ItemId), spot: Spot) -> (StoryId, ItemId) {
        let on_top = self.threads_on(spot.spread).iter().rev().find(|t| t.story != sid && touches(t.bounds, spot.bounds));
        on_top.map_or((sid, frame), |t| (t.story, t.frame))
    }

    /// The page name of the frame after (`next`) or before `frame` in the thread of `sid`; empty
    /// at the end of the thread.
    fn neighbour(&self, (sid, frame): (StoryId, ItemId), next: bool) -> Option<String> {
        let frames = self.doc.story(sid).map_or(&[][..], |st| &st.frames[..]);
        let exists = |id: &&ItemId| self.doc.find(**id).is_some() || self.doc.anchored_item(**id).is_some();
        let (before, after) = match frames.iter().position(|f| *f == frame) {
            Some(at) => (frames.get(..at).unwrap_or_default(), frames.get(at + 1..).unwrap_or_default()),
            None => (&[][..], &[][..]),
        };
        let found = if next { after.iter().find(exists) } else { before.iter().rev().find(exists) };
        match found {
            Some(id) => self.spot(*id).and_then(|spot| page_name(self.doc, spot)),
            None => Some(String::new()),
        }
    }

    fn threads_on(&mut self, spread: SpreadRef) -> &[Threaded] {
        if self.threads.as_ref().is_none_or(|(of, _)| *of != spread) {
            self.threads = Some((spread, self.read_threads(spread)));
        }
        self.threads.as_ref().map_or(&[][..], |(_, t)| &t[..])
    }

    /// The frames of threads that show on `spread`, in the order they are drawn: layers back to
    /// front, and the frames anchored in text after those on the spread itself.
    fn read_threads(&self, spread: SpreadRef) -> Vec<Threaded> {
        let doc = self.doc;
        let mut out = Vec::new();
        let mut add = |it: &Item, around: Affine| {
            if let Some(tf) = it.text_frame()
                && is_thread(doc, tf.story)
                && let Some(bounds) = it.bounds_under(around)
            {
                out.push(Threaded { frame: it.id, story: tf.story, bounds });
            }
        };
        let items = doc.spread(spread).map(|sp| &sp.items);
        for layer in doc.layers.iter().rev().filter(|l| l.visible) {
            for it in items.into_iter().flat_map(|items| items.iter()).filter(|it| it.layer == layer.id) {
                walk_shown(it, &mut add);
            }
        }
        if self.placed.iter().any(|(_, p)| p.spread == spread) {
            let anchored = doc.anchored_items();
            for (id, place) in self.placed.iter().filter(|(_, p)| p.spread == spread) {
                if let Some((_, it)) = anchored.iter().find(|(_, it)| it.id == *id && !it.hidden) {
                    add(it, place.xf);
                }
            }
        }
        out
    }
}

/// `f` for `it` and the items in it that show, each with the transform of the groups around it.
fn walk_shown(it: &Item, f: &mut impl FnMut(&Item, Affine)) {
    let mut stack = vec![(it, Affine::IDENTITY)];
    while let Some((it, around)) = stack.pop() {
        if it.hidden {
            continue;
        }
        f(it, around);
        let inside = around * it.xf;
        let from = stack.len();
        stack.extend(it.shown_children().map(|c| (c.as_ref(), inside)));
        if let Some(added) = stack.get_mut(from..) {
            added.reverse();
        }
    }
}

/// Whether story `sid` runs through more than one frame.
fn is_thread(doc: &Document, sid: StoryId) -> bool {
    doc.story(sid).is_some_and(|st| st.frames.len() > 1)
}

/// Whether `a` and `b` overlap or meet at an edge.
fn touches(a: Rect, b: Rect) -> bool {
    a.x0 <= b.x1 + TOUCH && b.x0 <= a.x1 + TOUCH && a.y0 <= b.y1 + TOUCH && b.y0 <= a.y1 + TOUCH
}

/// The page name of a frame at `spot`: its page's, the prefix of the parent it is on, or
/// [`PASTEBOARD`] when its centre is on no page of its spread.
fn page_name(doc: &Document, spot: Spot) -> Option<String> {
    let sp = doc.spread(spot.spread)?;
    let Point { x, y } = spot.bounds.center();
    match spot.spread {
        SpreadRef::Parent(_) => Some(sp.parent.as_ref().map_or_else(|| "A".into(), |p| p.prefix.clone())),
        SpreadRef::Doc(si) => {
            let on_page = sp.pages.iter().map(designcraft_doc::Page::bounds).any(|b| x >= b.x0 && x <= b.x1 && y >= b.y0 && y <= b.y1);
            let page = sp.page_at_x(x).filter(|_| on_page);
            Some(page.map_or_else(|| PASTEBOARD.into(), |pi| doc.page_name(doc.first_page_of_spread(si).saturating_add(pi))))
        }
    }
}

/// The names the markers show in each frame of story `sid`, in thread order. Next and Previous
/// are read only when `neighbours` asks for them. `placed`: where anchored frames sit on their
/// spreads.
pub fn page_names(doc: &Document, sid: StoryId, placed: &[(ItemId, Placement)], neighbours: bool) -> Vec<PageNames> {
    let mut reader = NameReader::new(doc, placed);
    let frames = doc.story(sid).map_or(&[][..], |st| &st.frames[..]);
    frames
        .iter()
        .map(|f| {
            let spot = reader.spot(*f);
            reader.names((sid, *f), spot, neighbours)
        })
        .collect()
}

/// The frame whose neighbours in its thread Next and Previous Page Number show in frame `frame`
/// of story `sid`: the topmost frame of another thread that `frame` touches or overlaps on its
/// document spread (one on a hidden layer, or hidden itself, doesn't count), else `frame`. `None`
/// when that story is no thread, on a parent page, and for a frame on no spread. `placed`: where
/// anchored frames sit on their spreads.
pub fn tracked_frame(doc: &Document, sid: StoryId, frame: ItemId, placed: &[(ItemId, Placement)]) -> Option<ItemId> {
    let mut reader = NameReader::new(doc, placed);
    let spot = reader.spot(frame).filter(|s| matches!(s.spread, SpreadRef::Doc(_)))?;
    let (story, tracked) = reader.tracked((sid, frame), spot);
    is_thread(doc, story).then_some(tracked)
}

/// A text of a marker with its glyphs.
pub(crate) type NameForm = (String, Vec<Glyph>);

fn width(glyphs: &[Glyph]) -> f64 {
    glyphs.iter().map(|g| g.adv).sum()
}

/// The glyphs of the widest of a marker's possible texts, holding all of them for
/// [`with_names`].
pub(crate) fn widest(mut forms: Vec<NameForm>, vertical: bool) -> Vec<Glyph> {
    let widest = forms.iter().map(|(_, glyphs)| glyphs).max_by(|a, b| width(a).total_cmp(&width(b)));
    let mut out = widest.cloned().unwrap_or_default();
    // Tate-chu-yoko is set for the text as a whole, before `with_names` puts one of these in it.
    for (_, glyphs) in &mut forms {
        crate::shape::collapse_tcy(glyphs, vertical);
    }
    if let Some(first) = out.first_mut() {
        first.page_forms = Some(Arc::new(forms));
    }
    out
}

/// `line` with each marker that was given the width of its widest text ([`widest`]) showing its
/// name in `names`, at the start of that width. `None` when the line has no such marker.
pub(crate) fn with_names(line: &[Glyph], names: &PageNames) -> Option<Vec<Glyph>> {
    line.iter().any(|g| g.page_forms.is_some()).then(|| {
        let mut out = Vec::with_capacity(line.len());
        let mut rest = line;
        while let Some(first) = rest.first() {
            let own = 1 + rest.iter().skip(1).take_while(|g| first.page_forms.is_some() && g.byte == first.byte && g.len == 0).count();
            let (cluster, after) = rest.split_at(own);
            let form = first.page_forms.as_ref().and_then(|forms| forms.iter().find(|(text, _)| text == names.shown(first.ch)));
            match form {
                Some((_, glyphs)) => out.extend(in_place_of(cluster, first, glyphs)),
                None => out.extend(cluster.iter().cloned()),
            }
            rest = after;
        }
        out
    })
}

/// [`with_names`] of a line placed in `frame`, when the paragraph's markers were given their widest widths.
pub(crate) fn named_in(line: &[Glyph], subst: &SubstCtx, frame: &FrameSpec) -> Option<Vec<Glyph>> {
    if subst.reserved_names.is_empty() { None } else { with_names(line, &frame.page_names()) }
}

/// `glyphs`, a marker's text, set in the width and place of `cluster`, which starts with `first`.
fn in_place_of(cluster: &[Glyph], first: &Glyph, glyphs: &[Glyph]) -> Vec<Glyph> {
    let mut out: Vec<Glyph> = glyphs
        .iter()
        .map(|g| Glyph {
            style: first.style,
            shift: first.shift,
            no_break: first.no_break,
            character_alignment: first.character_alignment,
            leading_model: first.leading_model,
            character_direction: first.character_direction,
            bidi_offset: first.bidi_offset,
            bidi_end: first.bidi_end,
            ..g.clone()
        })
        .collect();
    let room = width(cluster) - width(&out);
    if let (Some(last), Some(end)) = (out.last_mut(), cluster.last()) {
        last.adv += room;
        last.track_hang = end.track_hang;
    }
    out
}

/// The frames whose names a marker's fixed width holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reserve {
    /// Those the paragraph has reached, and one more.
    Reached,
    /// Every frame from the paragraph's first on.
    All,
}

/// The names a paragraph's markers show from story byte `byte` on, set in frame `frame`.
struct NamesFrom {
    byte: usize,
    frame: usize,
    names: PageNames,
}

/// The lays of the paragraph being set, when its markers need more than one. Shaping takes the
/// names of the frame the paragraph starts in; a line set in a frame with other names records
/// them from its first byte on, and the paragraph is laid again (#2886).
///
/// A paragraph that only runs on through its thread is laid once more for each frame it enters.
/// A name can also be narrow enough to bring its line back to the frame before, where the marker
/// needs that frame's wider name, which sends the line on again (#3699). Once a lay asks for names
/// an earlier one has already been laid with, laying it again can only repeat what came of them:
/// then every marker is as wide as the widest name it could show, and the lines take the names of
/// their frames once they are set ([`with_names`]). The names then no longer decide where lines
/// break, so that lay is the last: only when it runs past the frames the widths were made for is
/// there one more, made for them all.
///
/// Markers settle in reading order, each as soon as the frame it is in keeps it. Where no frame
/// keeps a marker, the ones before it stay where they are, though moving one on could make room.
#[derive(Default)]
pub(crate) struct PageRelays {
    paragraph: usize,
    /// The frame the paragraph's first line was tried in.
    first: usize,
    /// In byte order.
    from: Vec<NamesFrom>,
    /// The furthest frame a line with other names was set in.
    reached: usize,
    /// The names already laid with: the bytes and frames of `from`.
    tried: Vec<Vec<(usize, usize)>>,
    reserve: Option<Reserve>,
    /// The paragraph is being laid again for its markers.
    relaying: bool,
}

/// A line about to be set in frame `frame`, with the drop cap's glyphs (`lead`) on the first.
pub(crate) struct SetLine<'a> {
    pub story: &'a Story,
    pub opts: &'a ComposeOptions,
    pub frames: &'a [FrameSpec],
    pub frame: usize,
    /// The substitutions the line was shaped with.
    pub subst: &'a SubstCtx,
    pub lead: &'a [Glyph],
    pub line: &'a [Glyph],
}

impl PageRelays {
    /// Paragraph `paragraph` is about to be laid from frame `frame` on. Unless this is a lay its
    /// own markers asked for, it starts afresh, so that a paragraph's layout depends only on
    /// where it starts.
    pub fn begin(&mut self, paragraph: usize, frame: usize) {
        if !(self.relaying && self.paragraph == paragraph) {
            *self = Self { paragraph, first: frame, ..Self::default() };
        }
        self.relaying = false;
    }

    /// Put the names of this lay into `sub`.
    pub fn fill(&self, frames: &[FrameSpec], sub: &mut SubstCtx) {
        sub.page_names_from = self.from.iter().map(|f| (f.byte, f.names.clone())).collect();
        let Some(reserve) = self.reserve else { return };
        let last = match reserve {
            Reserve::Reached => self.reached.saturating_add(1),
            Reserve::All => usize::MAX,
        };
        let mut seen = HashSet::new();
        let names = frames.iter().take(last.saturating_add(1)).skip(self.first).map(FrameSpec::page_names);
        sub.reserved_names = names.filter(|n| seen.insert(n.clone())).collect();
    }

    /// Whether the paragraph has to be laid again because the page number markers in `line` were
    /// shaped with other names than its frame's.
    pub fn lay_again(&mut self, line: &SetLine<'_>) -> bool {
        // Composed for one page (a parent item): the names are the same in every frame.
        let Some(frame) = line.frames.get(line.frame).filter(|_| line.opts.page_names.is_none()) else { return false };
        let marker = |g: &Glyph| line.story.text.get(g.byte..)?.chars().next().filter(|c| is_page_marker(*c));
        let mut marked = line.lead.iter().chain(line.line).filter_map(|g| Some((g.byte, marker(g)?))).peekable();
        if marked.peek().is_none() {
            return false;
        }
        let again = if self.reserve.is_some() {
            self.outgrown(line.frame)
        } else {
            let names = frame.page_names();
            marked.any(|(byte, c)| line.subst.page_names_at(byte).shown(c) != names.shown(c)) && self.record(line, names)
        };
        self.relaying = again;
        again
    }

    /// Whether frame `frame` is past those the fixed widths were made for; the next lay's are
    /// made for all.
    fn outgrown(&mut self, frame: usize) -> bool {
        let outgrown = self.reserve == Some(Reserve::Reached) && frame > self.reached.saturating_add(1);
        if outgrown {
            self.reserve = Some(Reserve::All);
        }
        outgrown
    }

    /// Note that `line` needs `names`, its frame's, or give the markers fixed widths.
    fn record(&mut self, line: &SetLine<'_>, names: PageNames) -> bool {
        let Some(byte) = line.lead.iter().chain(line.line).map(|g| g.byte).min() else { return false };
        self.reached = self.reached.max(line.frame);
        self.from.retain(|f| f.byte < byte);
        self.from.push(NamesFrom { byte, frame: line.frame, names });
        let next: Vec<(usize, usize)> = self.from.iter().map(|f| (f.byte, f.frame)).collect();
        // A frame entered takes a lay, and one or two more when its names bring the line back.
        let entered = self.reached.saturating_sub(self.first).saturating_add(1);
        let most = entered.saturating_mul(3).saturating_add(4);
        if self.tried.len() >= most || self.tried.contains(&next) {
            self.reserve = Some(Reserve::Reached);
        } else {
            self.tried.push(next);
        }
        true
    }
}
