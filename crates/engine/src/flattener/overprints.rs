//! The objects whose overprint may print a wrong amount of ink, because spot inks became process
//! color in flattening. craft-prepress gives the boxes of that art; here they get the objects of
//! the document that can paint there: every one that can, since the box doesn't tell which did.

use std::collections::{HashMap, HashSet};

use designcraft_doc::{AssetId, Document, Fill, Graphic, Item, ItemId, Level, StoryId, Transparency};
use designcraft_geom::{Affine, Rect};
use designcraft_pdf::PageFlattening;
use serde_json::Value;

use super::report::Drawn;

/// How far, in points, a box read back from the page can be from the object's own: craft-prepress
/// moves the box of art up to a point outside the page or a clip to its edge.
const SLACK: f64 = 1.5;

/// How deep text frames anchored in text are followed.
const NESTING: usize = 64;

/// Overprinting art of a page that may print a wrong amount of ink, and an object that can be it.
/// Boxes are compared, so it can also be art that prints right.
#[derive(Clone, Debug, PartialEq)]
pub struct ConvertedOverprint {
    /// Its page, as a 1-based position in the document.
    pub page: usize,
    /// What messages call that page.
    pub label: String,
    /// What it paints, in spread coordinates.
    pub rect: Rect,
    /// An object on the page that can paint it, or hold what does. Each one that can has an entry.
    /// `None` when there is none.
    pub id: Option<ItemId>,
}

/// How far something can overprint.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Overprint {
    No,
    /// Only as opaque 100% [Black], by the document's preference. That prints right over converted
    /// inks, as it names one ink and replaces all of it, except in a picture of too many spot inks.
    SolidBlack,
    Yes,
}

impl Overprint {
    /// The same art drawn with transparency (`faded`), where black no longer replaces all of its ink.
    fn drawn(self, faded: bool) -> Self {
        if faded && self == Self::SolidBlack { Self::Yes } else { self }
    }
}

/// Whether `x` as a whole has an opacity, a blend mode or an effect, whatever its own levels and
/// the objects in it have.
fn fades(x: &Item) -> bool {
    x.transparency(Level::Object).is_some_and(|t| t.any())
}

/// Where the art of a [`Shape`] can be.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reach {
    Within(Rect),
    /// Text can hang out of its frame.
    Meets(Rect),
    /// An object anchored in text can be anywhere.
    Anywhere,
}

impl Reach {
    fn holds(self, rect: Rect) -> bool {
        match self {
            Self::Within(b) => within(rect, b),
            Self::Meets(b) => rect.x0 <= b.x1 + SLACK && b.x0 <= rect.x1 + SLACK && rect.y0 <= b.y1 + SLACK && b.y0 <= rect.y1 + SLACK,
            Self::Anywhere => true,
        }
    }
}

/// Something an object on the page paints that can overprint.
struct Shape {
    /// The object on the page.
    id: ItemId,
    reach: Reach,
    overprint: Overprint,
}

/// The art `pages` list for spread `si`, whose objects are `stack`: the area of the spread each page
/// shows, and its flattening. An object is listed once for each page; art without one stays apart.
pub(super) fn converted_overprints(doc: &Document, si: usize, stack: &[Drawn<'_>], pages: &[(Rect, PageFlattening)]) -> Vec<ConvertedOverprint> {
    let mut out: Vec<ConvertedOverprint> = Vec::new();
    if pages.iter().all(|(_, page)| page.overprints.is_empty()) {
        return out;
    }
    let mut finder = Finder::new(doc);
    for s in stack {
        finder.add(s.item.id, s.item, Affine::translate((s.dx, 0.0)), false);
    }
    let mut listed: HashMap<(usize, ItemId), usize> = HashMap::new();
    for (area, page) in pages {
        let least = if page.many_spots { Overprint::SolidBlack } else { Overprint::Yes };
        for rect in &page.overprints {
            let rect = *rect + area.origin().to_vec2();
            let (page, label) = page_at(doc, si, *area, rect);
            let mut ids = finder.can_paint(rect, least);
            if ids.is_empty() {
                ids = finder.can_paint(rect, Overprint::SolidBlack);
            }
            if ids.is_empty() {
                out.push(ConvertedOverprint { page, label, rect, id: None });
                continue;
            }
            for id in ids {
                let at = *listed.entry((page, id)).or_insert(out.len());
                match out.get_mut(at) {
                    Some(known) => known.rect = known.rect.union(rect),
                    None => out.push(ConvertedOverprint { page, label: label.clone(), rect, id: Some(id) }),
                }
            }
        }
    }
    out
}

/// What on a spread can overprint. An object is left out only when nothing in it can.
struct Finder<'a> {
    doc: &'a Document,
    shapes: Vec<Shape>,
    /// A text or table style overprints something.
    styles: bool,
    /// The objects anchored in each story.
    anchored: HashMap<StoryId, Vec<&'a Item>>,
    /// What was found of each story: its own text, and what is anchored in it.
    stories: HashMap<StoryId, (Overprint, Overprint)>,
    assets: HashMap<AssetId, Overprint>,
}

impl<'a> Finder<'a> {
    fn new(doc: &'a Document) -> Self {
        let mut anchored: HashMap<StoryId, Vec<&Item>> = HashMap::new();
        for (story, it) in doc.anchored_items() {
            anchored.entry(story).or_default().push(it);
        }
        // Object styles are copied into the objects.
        let styles = match serde_json::to_value(&*doc.styles) {
            Ok(Value::Object(all)) => all.iter().any(|(kind, styles)| !kind.contains("object") && switched_on(styles)),
            _ => true,
        };
        Self { doc, shapes: Vec::new(), styles, anchored, stories: HashMap::new(), assets: HashMap::new() }
    }

    /// The different objects that can paint `rect` with art that overprints at `least` so far.
    fn can_paint(&self, rect: Rect, least: Overprint) -> Vec<ItemId> {
        let mut seen = HashSet::new();
        self.shapes.iter().filter(|s| s.overprint >= least && s.reach.holds(rect)).map(|s| s.id).filter(|id| seen.insert(*id)).collect()
    }

    /// Adds what `x` paints, which is `id` or in it. `faded`: something it is in [`fades`].
    fn add(&mut self, id: ItemId, x: &Item, parent: Affine, faded: bool) {
        let faded = faded || fades(x);
        if !x.is_group()
            && let Some(path) = x.bounds_under(parent)
        {
            // A mitered corner reaches further than the stroke is wide.
            let s = if x.stroke.is_none() { 0.0 } else { x.stroke.extent().max(x.stroke.weight * x.stroke.miter_limit) };
            let reach = path.union((parent * x.xf).transform_rect_bbox(x.local_bounds().inflate(s, s)));
            let art = x.graphic().map_or(Overprint::No, |g| self.graphic(g));
            self.push(id, Reach::Within(reach), self.paint(x).max(art).drawn(faded));
            if let Some(sid) = x.text_frame().map(|t| t.story) {
                let (text, anchored) = self.story(sid, 0);
                let faded = faded || x.text_level().is_some_and(Transparency::any);
                self.push(id, Reach::Meets(reach), text.drawn(faded));
                self.push(id, Reach::Anywhere, anchored.drawn(faded));
            }
        }
        for c in designcraft_pdf::drawn_children(x).filter(|c| designcraft_pdf::item_exported(c)) {
            self.add(id, c, parent * x.xf, faded);
        }
    }

    fn push(&mut self, id: ItemId, reach: Reach, overprint: Overprint) {
        if overprint > Overprint::No {
            self.shapes.push(Shape { id, reach, overprint });
        }
    }

    /// The fill, stroke and gap of `x`.
    fn paint(&self, x: &Item) -> Overprint {
        let stroke = &x.stroke;
        let stroked =
            || self.ink(&stroke.swatch, stroke.tint, stroke.overprint).max(self.ink(&stroke.gap_swatch, stroke.gap_tint, stroke.gap_overprint));
        let stroked = if stroke.is_none() { Overprint::No } else { stroked() };
        self.fill(&x.fill).drawn(x.levels.fill.any()).max(stroked.drawn(x.levels.stroke.any()))
    }

    fn fill(&self, f: &Fill) -> Overprint {
        if f.is_none() { Overprint::No } else { self.ink(&f.swatch, f.tint, f.overprint) }
    }

    fn ink(&self, swatch: &str, tint: f32, set: bool) -> Overprint {
        let black = self.doc.settings.overprint_black && swatch == designcraft_color::swatch::BLACK && tint >= 0.999;
        match (set, black) {
            (true, _) => Overprint::Yes,
            (_, true) if tint < 1.0 => Overprint::Yes,
            (_, true) => Overprint::SolidBlack,
            _ => Overprint::No,
        }
    }

    /// Placed artwork: a PDF by what is in it, an EPS always, an image by the swatch that colors it.
    fn graphic(&mut self, g: &Graphic) -> Overprint {
        let doc = self.doc;
        let art = *self.assets.entry(g.asset).or_insert_with(|| match doc.assets.get(&g.asset) {
            Some(a) if a.mime.contains("postscript") => Overprint::Yes,
            Some(a) if a.mime.contains("pdf") => {
                if a.output_bytes().is_ok_and(|out| !designcraft_pdf::has_overprint(&out.bytes)) {
                    Overprint::No
                } else {
                    Overprint::Yes
                }
            }
            _ => Overprint::No,
        });
        art.max(self.fill(&g.fill).drawn(g.transparency.any()))
    }

    /// The text of story `sid` with its notes and tables, and the objects anchored in it. Text is
    /// [Black] unless something else is chosen, so it counts as that at least, where that overprints.
    fn story(&mut self, sid: StoryId, depth: usize) -> (Overprint, Overprint) {
        if depth > NESTING {
            return (Overprint::Yes, Overprint::Yes);
        }
        if let Some(known) = self.stories.get(&sid) {
            return *known;
        }
        // For a story that comes back to itself.
        self.stories.insert(sid, (Overprint::Yes, Overprint::Yes));
        let set = self.styles || self.doc.story(sid).is_some_and(|st| serde_json::to_value(st).map_or(true, |st| switched_on(&st)));
        let text = match (set, self.doc.settings.overprint_black) {
            (true, _) => Overprint::Yes,
            (_, true) => Overprint::SolidBlack,
            _ => Overprint::No,
        };
        let mut anchored = Overprint::No;
        // Groups are in the list beside the objects in them, so one that fades counts for all.
        let mut faded = false;
        for it in self.anchored.get(&sid).cloned().unwrap_or_default().into_iter().filter(|it| designcraft_pdf::item_exported(it)) {
            faded |= fades(it);
            anchored = anchored.max(self.paint(it));
            if let Some(g) = it.graphic() {
                anchored = anchored.max(self.graphic(g));
            }
            if let Some(inner) = it.text_frame().map(|t| t.story) {
                let (text, further) = self.story(inner, depth.saturating_add(1));
                let faded = it.text_level().is_some_and(Transparency::any);
                anchored = anchored.max(text.drawn(faded)).max(further.drawn(faded));
            }
        }
        let found = (text, anchored.drawn(faded));
        self.stories.insert(sid, found);
        found
    }
}

/// Whether a stored overprint setting anywhere in `v` is on: characters, ruby, emphasis marks,
/// paragraph shading and borders, cells and their strokes each have their own.
fn switched_on(v: &Value) -> bool {
    match v {
        Value::Object(fields) => fields.iter().any(|(key, v)| {
            let set = *v == Value::Bool(true) || v.as_str() == Some("on");
            (set && key.to_ascii_lowercase().contains("overprint")) || switched_on(v)
        }),
        Value::Array(items) => items.iter().any(switched_on),
        _ => false,
    }
}

fn within(inner: Rect, outer: Rect) -> bool {
    inner.x0 >= outer.x0 - SLACK && inner.y0 >= outer.y0 - SLACK && inner.x1 <= outer.x1 + SLACK && inner.y1 <= outer.y1 + SLACK
}

/// The page of spread `si` that `rect` is on or nearest to, of those in `area`, and its name.
fn page_at(doc: &Document, si: usize, area: Rect, rect: Rect) -> (usize, String) {
    let x = rect.center().x;
    let pages = doc.spreads.get(si).map_or(&[][..], |sp| sp.pages.as_slice());
    let off = |b: Rect| (b.x0 - x).max(x - b.x1).max(0.0);
    let nearest = pages
        .iter()
        .enumerate()
        .map(|(i, page)| (i, page.bounds()))
        .min_by(|(_, a), (_, b)| within(*b, area).cmp(&within(*a, area)).then(off(*a).total_cmp(&off(*b))));
    let page = doc.first_page_of_spread(si).saturating_add(nearest.map_or(0, |(i, _)| i));
    (page.saturating_add(1), doc.page_name(page))
}
