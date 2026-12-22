//! What writing a document to IDML and reading it back changed: [`round_trip_diff`].
//!
//! It compares what a reader of the document would miss: its pages, items, text and styles, by
//! the names and resolved values they show, not by ids or by how the model stores them. What
//! IDML has no place for and [`unwritten`](crate::unwritten) reports is left out of the
//! comparison: the original's text is compared as the writer writes it, with editorial notes gone
//! and endnote references as the numbers they show.
//!
//! [`COMPARED`] lists what it looks at. Everything else can change without a word, such as blend
//! modes and effects, text wrap, tabs, rules, colour values, what a style is made of, and the place
//! of anchored objects.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use designcraft_color::SwatchValue;
use designcraft_doc::{
    CharFormat, ColumnsKind, Content, Document, HyperlinkDest, Item, Leading, Level, ListType, NumberStyle, ParaFormat, ParaProps, Shape, Spread,
    SpreadFlatten, Story, StoryId, StrokeType, Styles, Table, TextFrameOptions, story as st,
};
use designcraft_geom::{Affine, Point, Rect};
use serde_json::Value;

use crate::export::{partly_visible, range_attrs, range_overlays};

/// What [`round_trip_diff`] compares, in words for the interface.
pub const COMPARED: &[&str] = &[
    "pages, margins, columns, bleed and slug, and how spreads are flattened",
    "sections and chapter numbering",
    "the names of layers, swatches, styles and conditions",
    "the place, size, outline, corners, colours, stroke and opacity of items",
    "whether items are hidden, locked or nonprinting",
    "text frame options and threads",
    "text, footnotes and tables",
    "applied styles, fonts, size, leading, text colour, conditions and ruby",
    "alignment, indents, paragraph spacing and lists",
    "the targets of hyperlinks and image links",
];

/// How far lengths (pt), sizes and angles (degrees) may move.
const NEAR: f64 = 0.01;
/// How far tints and opacities (0–1) may move.
const NEAR_SHARE: f64 = 0.001;
/// Differences listed one by one; the last entry of a longer list counts the rest.
const MAX_DIFFERENCES: usize = 10_000;
/// Characters of text shown before and after the place where two texts part.
const EXCERPT: (usize, usize) = (15, 40);

/// One thing that is not the same in two documents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Difference {
    /// Where: `page 2, item 3`, `document`.
    pub path: String,
    /// What: `font`, `width`, `paragraph style`.
    pub property: String,
    pub before: String,
    /// Empty when it is gone.
    pub after: String,
}

/// How `after`, which is `before` written to IDML and read back, differs from it. Items are
/// matched by name where a name is used once on their page, else by their kind and place.
pub fn round_trip_diff(before: &Document, after: &Document) -> Vec<Difference> {
    let mut diff = Diff { a: before, b: after, out: Vec::new(), more: 0, work: VecDeque::new(), stories: HashMap::new(), used: HashSet::new() };
    diff.document();
    diff.pages();
    for (i, (sa, sb)) in before.spreads.iter().zip(&after.spreads).enumerate() {
        let first = before.first_page_of_spread(i);
        diff.spread(sa, sb, &|page| format!("page {}", first + page + 1));
    }
    for (sa, sb) in before.parents.iter().zip(&after.parents) {
        let label = parent_label(sa);
        diff.spread(sa, sb, &|page| format!("parent {label}, page {}", page + 1));
    }
    diff.run();
    // Stories in no frame, or in a frame that found no partner.
    let left: Vec<_> = before.stories.values().filter(|s| !diff.stories.contains_key(&s.id)).collect();
    let right: Vec<_> = after.stories.values().filter(|s| !diff.used.contains(&s.id)).collect();
    for (i, (sa, sb)) in left.into_iter().zip(right).enumerate() {
        diff.pair_stories(&format!("unplaced story {}", i + 1), sa.id, sb.id);
    }
    diff.run();
    diff.finish()
}

/// Two parts of the documents still to be compared.
enum Work<'d> {
    Items(ItemPair<'d>),
    Stories { path: String, a: &'d Story, b: &'d Story },
}

struct ItemPair<'d> {
    path: String,
    a: &'d Item,
    b: &'d Item,
    /// The transform of the groups around each item.
    outer: (Affine, Affine),
    /// The left edges of their pages; none for an anchored object, whose place the text decides.
    origin: Option<(f64, f64)>,
}

struct Diff<'d> {
    a: &'d Document,
    b: &'d Document,
    out: Vec<Difference>,
    more: usize,
    work: VecDeque<Work<'d>>,
    /// The original's stories and the copies they were matched with.
    stories: HashMap<StoryId, StoryId>,
    /// The copy's stories already matched.
    used: HashSet<StoryId>,
}

impl<'d> Diff<'d> {
    fn push(&mut self, path: &str, property: &str, before: impl ToString, after: impl ToString) {
        if self.out.len() >= MAX_DIFFERENCES {
            self.more += 1;
            return;
        }
        self.out.push(Difference { path: path.into(), property: property.into(), before: before.to_string(), after: after.to_string() });
    }

    fn same<T: PartialEq + ToString>(&mut self, path: &str, property: &str, a: T, b: T) {
        if a != b {
            self.push(path, property, a, b);
        }
    }

    fn near(&mut self, path: &str, property: &str, a: f64, b: f64, by: f64) {
        if !is_near(a, b, by) {
            self.push(path, property, shown(a), shown(b));
        }
    }

    fn finish(mut self) -> Vec<Difference> {
        if self.more > 0 {
            self.out.push(Difference {
                path: "document".into(),
                property: "further differences".into(),
                before: String::new(),
                after: self.more.to_string(),
            });
        }
        self.out
    }

    fn run(&mut self) {
        while let Some(work) = self.work.pop_front() {
            match work {
                Work::Items(pair) => self.item(pair),
                Work::Stories { path, a, b } => self.story(&path, a, b),
            }
        }
    }

    // ---------- the document ----------

    fn document(&mut self) {
        let (a, b) = (self.a, self.b);
        const AT: &str = "document";
        self.same(AT, "pages", a.page_count(), b.page_count());
        self.same(AT, "spreads", a.spreads.len(), b.spreads.len());
        self.same(AT, "parent pages", a.parents.len(), b.parents.len());
        self.same(AT, "stories", a.stories.values().len(), b.stories.values().len());
        self.hyperlinks();
        self.same(AT, "facing pages", a.settings.facing_pages, b.settings.facing_pages);
        self.same(AT, "chapter number", a.chapter_label(), b.chapter_label());
        self.same(AT, "chapter numbering", format!("{:?}", a.settings.chapter_source), format!("{:?}", b.settings.chapter_source));
        for (i, side) in ["top", "bottom", "inside", "outside"].iter().enumerate() {
            self.near(AT, &format!("bleed {side}"), a.settings.bleed[i], b.settings.bleed[i], NEAR);
            self.near(AT, &format!("slug {side}"), a.settings.slug[i], b.settings.slug[i], NEAR);
        }
        self.names("layer", a.layers.iter().map(|l| &l.name), b.layers.iter().map(|l| &l.name));
        self.names("paragraph style", a.styles.paragraph.iter().map(|s| &s.name), b.styles.paragraph.iter().map(|s| &s.name));
        self.names("character style", a.styles.character.iter().map(|s| &s.name), b.styles.character.iter().map(|s| &s.name));
        self.names("object style", a.styles.object.iter().map(|s| &s.name), b.styles.object.iter().map(|s| &s.name));
        self.names("cell style", a.styles.cell.iter().map(|s| &s.name), b.styles.cell.iter().map(|s| &s.name));
        self.names("table style", a.styles.table.iter().map(|s| &s.name), b.styles.table.iter().map(|s| &s.name));
        // Unnamed colours (hidden) are no swatches: they count where they are used.
        let listed = |d: &'d Document| d.swatches.iter().filter(|s| !s.hidden).map(|s| &s.name);
        self.names("swatch", listed(a), listed(b));
        for s in &a.swatches {
            if let SwatchValue::Tint { base, tint } = &s.value
                && let Some(SwatchValue::Tint { base: base_b, tint: tint_b }) = b.swatch(&s.name).map(|s| &s.value)
            {
                let at = format!("swatch {}", s.name);
                self.same(&at, "base colour", base, base_b);
                self.near(&at, "tint", f64::from(*tint), f64::from(*tint_b), NEAR_SHARE);
            }
        }
        self.names("condition", a.conditions.iter().map(|c| &c.name), b.conditions.iter().map(|c| &c.name));
        for c in &a.conditions {
            if let Some(found) = b.conditions.iter().find(|found| found.name == c.name) {
                let shows = |visible: bool| if visible { "shown" } else { "hidden" };
                self.same(&format!("condition {}", c.name), "visibility", shows(c.visible), shows(found.visible));
            }
        }
        self.own_dashes("document", &style_strokes(&a.styles), &style_strokes(&b.styles));
        self.sections();
    }

    /// Compares the types of strokes that have dashes or stripes of their own, which IDML has no
    /// place for. Both lists have the strokes by their name.
    fn own_dashes(&mut self, at: &str, a: &[(String, &StrokeType)], b: &[(String, &StrokeType)]) {
        let own = |kind: &StrokeType| {
            let mut lost = false;
            let _ = crate::names::stroke_type_out(kind, || lost = true);
            lost
        };
        for (name, before) in a.iter().filter(|(_, kind)| own(kind)) {
            let after = b.iter().find(|(other, _)| other == name).map(|(_, kind)| *kind);
            if after != Some(*before) {
                self.push(at, &format!("{name} stroke type"), stroke_type(before), after.map(stroke_type).unwrap_or_default());
            }
        }
    }

    /// Hyperlinks by name; those of one name by where they lead, in any order.
    fn hyperlinks(&mut self) {
        fn led_by_name(d: &Document) -> BTreeMap<&str, Vec<String>> {
            let mut out: BTreeMap<&str, Vec<String>> = BTreeMap::new();
            for link in &d.hyperlinks {
                let to = match &link.dest {
                    HyperlinkDest::Url(url) => url.clone(),
                    HyperlinkDest::Email(address) => format!("mailto:{address}"),
                    HyperlinkDest::Page(page) => format!("page {}", page + 1),
                    HyperlinkDest::Anchor(_) => "a text anchor".to_string(),
                };
                out.entry(link.name.trim()).or_default().push(to);
            }
            out
        }
        let (a, mut b) = (led_by_name(self.a), led_by_name(self.b));
        for (name, before) in a {
            let mut after = b.remove(name).unwrap_or_default();
            let gone = before.into_iter().filter(|to| match after.iter().position(|other| other == to) {
                Some(at) => {
                    after.remove(at);
                    false
                }
                None => true,
            });
            let gone: Vec<String> = gone.collect();
            self.targets(name, gone, after);
        }
        for (name, added) in b {
            self.targets(name, Vec::new(), added);
        }
    }

    /// The targets of the hyperlinks `name` that found no equal, in pairs; an empty one has no partner.
    fn targets(&mut self, name: &str, before: Vec<String>, after: Vec<String>) {
        for i in 0..before.len().max(after.len()) {
            let to = |list: &[String]| list.get(i).cloned().unwrap_or_default();
            self.push(&format!("hyperlink {name}"), "target", to(&before), to(&after));
        }
    }

    /// Names one document has and the other lacks. Built-ins, in brackets, are left out: readers
    /// add the ones a file doesn't mention.
    fn names<'s>(&mut self, property: &str, a: impl Iterator<Item = &'s String>, b: impl Iterator<Item = &'s String>) {
        let (a, b) = (own_names(a), own_names(b));
        for gone in a.difference(&b) {
            self.push("document", property, gone, "");
        }
        for added in b.difference(&a) {
            self.push("document", property, "", added);
        }
    }

    fn sections(&mut self) {
        let (a, b) = (sections(self.a), sections(self.b));
        self.same("document", "sections", a.len(), b.len());
        for (sa, sb) in a.iter().zip(&b) {
            let at = format!("section at page {}", sa.start + 1);
            self.same(&at, "start page", sa.start + 1, sb.start + 1);
            let start = |s: &SectionShown| s.number.map_or("continues".to_string(), |n| n.to_string());
            self.same(&at, "page numbering starts at", start(sa), start(sb));
            self.same(&at, "numbering style", format!("{:?}", sa.style), format!("{:?}", sb.style));
            self.same(&at, "prefix", sa.prefix, sb.prefix);
            self.same(&at, "marker", sa.marker, sb.marker);
        }
    }

    fn pages(&mut self) {
        let (a, b) = (self.a, self.b);
        for (i, (sa, sb)) in a.spreads.iter().zip(&b.spreads).enumerate() {
            if sa.flatten != sb.flatten {
                let mode = |s: &Spread| match s.flatten {
                    None => "default".to_string(),
                    Some(SpreadFlatten::None) => "none".into(),
                    Some(SpreadFlatten::Custom { settings: s }) => format!(
                        "custom: {} {} {} {} {} {}",
                        s.raster_vector_balance, s.line_art_ppi, s.gradient_ppi, s.outline_text, s.outline_strokes, s.clip_complex_regions
                    ),
                };
                self.push(&format!("page {}", a.first_page_of_spread(i) + 1), "spread flattening", mode(sa), mode(sb));
            }
        }
        let pairs = a.spreads.iter().flat_map(|s| &s.pages).zip(b.spreads.iter().flat_map(|s| &s.pages));
        let names: Vec<_> = (1..).zip(pairs).map(|(n, pair)| (format!("page {n}"), pair)).collect();
        let parents = a.parents.iter().zip(&b.parents).flat_map(|(sa, sb)| {
            let label = parent_label(sa);
            (1..).zip(sa.pages.iter().zip(&sb.pages)).map(move |(n, pair)| (format!("parent {label}, page {n}"), pair))
        });
        for (at, (pa, pb)) in names.into_iter().chain(parents) {
            self.near(&at, "width", pa.width, pb.width, NEAR);
            self.near(&at, "height", pa.height, pb.height, NEAR);
            for (side, ma, mb) in [
                ("top", pa.margins.top, pb.margins.top),
                ("bottom", pa.margins.bottom, pb.margins.bottom),
                ("inside", pa.margins.inside, pb.margins.inside),
                ("outside", pa.margins.outside, pb.margins.outside),
            ] {
                self.near(&at, &format!("margin {side}"), ma, mb, NEAR);
            }
            self.same(&at, "columns", pa.columns.count.max(1), pb.columns.count.max(1));
            let applied = |d: &Document, p: &designcraft_doc::Page| {
                p.parent.and_then(|id| d.parents.iter().find(|s| s.id == id)).map_or("[None]".to_string(), |s| parent_label(s))
            };
            self.same(&at, "parent page", applied(a, pa), applied(b, pb));
        }
    }

    // ---------- items ----------

    fn spread(&mut self, sa: &'d Spread, sb: &'d Spread, name: &dyn Fn(usize) -> String) {
        let on_pages = |sp: &'d Spread| {
            let mut pages: Vec<Vec<&'d Item>> = vec![Vec::new(); sp.pages.len().max(1)];
            for it in sp.items.iter() {
                let page = sp.page_at_x(it.bounds().center().x).unwrap_or(0);
                if let Some(list) = pages.get_mut(page) {
                    list.push(it);
                }
            }
            pages
        };
        let (a, b) = (on_pages(sa), on_pages(sb));
        for (page, (la, lb)) in a.iter().zip(&b).enumerate() {
            let left = |sp: &Spread| sp.pages.get(page).map_or(0.0, |p| p.x);
            self.items(&name(page), la, lb, (Affine::IDENTITY, Affine::IDENTITY), Some((left(sa), left(sb))));
        }
    }

    /// Matches two lists of items and queues the pairs; an item without a partner is a difference.
    fn items(&mut self, path: &str, a: &[&'d Item], b: &[&'d Item], outer: (Affine, Affine), origin: Option<(f64, f64)>) {
        self.same(path, "items", a.len(), b.len());
        for (i, k) in matched(a, b, outer) {
            match (i.and_then(|i| Some((i, *a.get(i)?))), k.and_then(|k| b.get(k).copied())) {
                (Some((i, a)), Some(b)) => self.work.push_back(Work::Items(ItemPair { path: item_path(path, i, a), a, b, outer, origin })),
                (Some((i, a)), None) => self.push(&item_path(path, i, a), "item", kind(a), ""),
                (None, Some(b)) => self.push(path, "item", "", kind(b)),
                (None, None) => {}
            }
        }
    }

    fn item(&mut self, pair: ItemPair<'d>) {
        let ItemPair { path, a, b, outer, origin } = pair;
        let at = path.as_str();
        self.same(at, "kind", kind(a), kind(b));
        self.geometry(at, (a, outer.0), (b, outer.1), origin);
        self.paint(at, a, b);
        for (corner, (ca, cb)) in a.corners.corners.iter().zip(&b.corners.corners).enumerate() {
            let shape =
                |c: &designcraft_geom::corners::Corner| if c.is_none() { "none".to_string() } else { format!("{:?} {}", c.shape, shown(c.size)) };
            let same = match (ca.is_none(), cb.is_none()) {
                (true, true) => true,
                (false, false) => ca.shape == cb.shape && is_near(ca.size, cb.size, NEAR),
                _ => false,
            };
            if !same {
                self.push(at, &format!("corner {}", corner + 1), shape(ca), shape(cb));
            }
        }
        self.same(at, "object style", object_style(a), object_style(b));
        self.same(at, "hidden", a.hidden, b.hidden);
        self.same(at, "locked", a.locked, b.locked);
        self.same(at, "nonprinting", a.nonprinting, b.nonprinting);
        let layer = |d: &Document, it: &Item| d.layers.iter().find(|l| l.id == it.layer).map_or(String::new(), |l| l.name.clone());
        self.same(at, "layer", layer(self.a, a), layer(self.b, b));
        if let (Content::Text(ta), Content::Text(tb)) = (&a.content, &b.content) {
            self.same(at, "type on a path", ta.options.path.is_some(), tb.options.path.is_some());
            self.json(at, "text frame", &frame_options(&ta.options), &frame_options(&tb.options));
            self.pair_stories(at, ta.story, tb.story);
        }
        if let (Some(ga), Some(gb)) = (a.graphic(), b.graphic()) {
            let link = |d: &Document, g: &designcraft_doc::Graphic| d.assets.get(&g.asset).and_then(|a| a.link.clone()).map(|l| l.replace('\\', "/"));
            // A link that is only a file name is written as the image's name.
            if let Some(before) = link(self.a, ga).filter(|l| l.contains('/')) {
                self.same(at, "link", before, link(self.b, gb).unwrap_or_default());
            }
        }
        if !a.children().is_empty() || !b.children().is_empty() {
            let children = |it: &'d Item| it.children().iter().map(|c| &**c).collect::<Vec<&'d Item>>();
            self.items(at, &children(a), &children(b), (outer.0 * a.xf, outer.1 * b.xf), origin);
        }
    }

    /// Position and size on the page, and the outline: turned, slanted or reshaped items can have
    /// the same bounds.
    fn geometry(&mut self, at: &str, (a, outer_a): (&Item, Affine), (b, outer_b): (&Item, Affine), origin: Option<(f64, f64)>) {
        let (ra, rb) = (a.bounds_under(outer_a).unwrap_or(Rect::ZERO), b.bounds_under(outer_b).unwrap_or(Rect::ZERO));
        if let Some((left_a, left_b)) = origin {
            self.near(at, "x", ra.x0 - left_a, rb.x0 - left_b, NEAR);
            self.near(at, "y", ra.y0, rb.y0, NEAR);
        }
        self.near(at, "width", ra.width(), rb.width(), NEAR);
        self.near(at, "height", ra.height(), rb.height(), NEAR);
        let (xa, xb) = (outer_a * a.xf, outer_b * b.xf);
        let corner = |r: Rect| Point::new(r.x0, r.y0);
        let anchors = |it: &Item, xf: Affine, from: Point| {
            it.path.subpaths.iter().flat_map(|s| &s.anchors).map(|p| xf * p.p - from).map(|v| (v.x, v.y)).collect::<Vec<_>>()
        };
        let (pa, pb) = (anchors(a, xa, corner(ra)), anchors(b, xb, corner(rb)));
        // One anchor, or all of them, scaled about the corner: twice the tolerance for both ends.
        let same = pa.len() == pb.len() && pa.iter().zip(&pb).all(|(p, q)| is_near(p.0, q.0, 2.0 * NEAR) && is_near(p.1, q.1, 2.0 * NEAR));
        let groups = a.is_group() && b.is_group();
        if same && !groups {
            return;
        }
        let turned = |xf: Affine| {
            let c = xf.as_coeffs();
            c[1].atan2(c[0]).to_degrees()
        };
        let by = (turned(xa) - turned(xb)).rem_euclid(360.0);
        if by.min(360.0 - by) > NEAR {
            self.push(at, "rotation", shown(turned(xa)), shown(turned(xb)));
        } else if !same && is_near(ra.width(), rb.width(), NEAR) && is_near(ra.height(), rb.height(), NEAR) {
            self.push(at, "outline", format!("{} points", pa.len()), format!("{} points", pb.len()));
        }
    }

    fn paint(&mut self, at: &str, a: &Item, b: &Item) {
        self.same(at, "fill", a.fill.swatch.as_str(), b.fill.swatch.as_str());
        if !is_none(&a.fill.swatch) && a.fill.swatch == b.fill.swatch {
            self.near(at, "fill tint", a.fill.tint.into(), b.fill.tint.into(), NEAR_SHARE);
        }
        self.same(at, "stroke", a.stroke.swatch.as_str(), b.stroke.swatch.as_str());
        if !is_none(&a.stroke.swatch) && a.stroke.swatch == b.stroke.swatch {
            self.near(at, "stroke tint", a.stroke.tint.into(), b.stroke.tint.into(), NEAR_SHARE);
            self.near(at, "stroke weight", a.stroke.weight, b.stroke.weight, NEAR);
            if a.stroke.kind != b.stroke.kind {
                self.push(at, "stroke type", stroke_type(&a.stroke.kind), stroke_type(&b.stroke.kind));
            }
        }
        for (level, name) in
            [(Level::Object, "opacity"), (Level::Fill, "fill opacity"), (Level::Stroke, "stroke opacity"), (Level::Text, "text opacity")]
        {
            if let (Some(ta), Some(tb)) = (a.transparency(level), b.transparency(level)) {
                self.near(at, name, ta.opacity.into(), tb.opacity.into(), NEAR_SHARE);
            }
        }
    }

    /// Compares serialized settings, each by its own key.
    fn json(&mut self, at: &str, property: &str, a: &Value, b: &Value) {
        match (a, b) {
            (Value::Object(ma), Value::Object(mb)) => {
                for key in ma.keys().chain(mb.keys().filter(|k| !ma.contains_key(*k))) {
                    let get = |m: &serde_json::Map<String, Value>| m.get(key).cloned().unwrap_or(Value::Null);
                    self.json(at, &format!("{property} {key}"), &get(ma), &get(mb));
                }
            }
            (Value::Array(la), Value::Array(lb)) if la.len() == lb.len() => {
                for (i, (va, vb)) in la.iter().zip(lb).enumerate() {
                    self.json(at, &format!("{property} {}", i + 1), va, vb);
                }
            }
            (Value::Number(na), Value::Number(nb)) => {
                self.near(at, property, na.as_f64().unwrap_or(f64::NAN), nb.as_f64().unwrap_or(f64::NAN), NEAR);
            }
            // A setting at its default is not serialized.
            _ if a != b => {
                let text = |v: &Value| match v {
                    Value::Null => "default".to_string(),
                    Value::String(s) => s.clone(),
                    v => v.to_string(),
                };
                self.push(at, property, text(a), text(b));
            }
            _ => {}
        }
    }

    // ---------- text ----------

    /// Queues the stories of two matched frames, once per story: the frames of a thread share one.
    fn pair_stories(&mut self, at: &str, a: StoryId, b: StoryId) {
        if let Some(known) = self.stories.get(&a).copied() {
            if known != b {
                self.push(at, "text thread", "continues the story", "starts another story");
            }
            return;
        }
        if !self.used.insert(b) {
            self.push(at, "text thread", "starts a story", "continues another story");
            return;
        }
        self.stories.insert(a, b);
        if let (Some(sa), Some(sb)) = (self.a.story(a), self.b.story(b)) {
            self.work.push_back(Work::Stories { path: at.to_string(), a: sa, b: sb });
        }
    }

    fn story(&mut self, at: &str, a: &'d Story, b: &'d Story) {
        self.same(at, "footnotes", a.notes.len(), b.notes.len());
        for (i, (na, nb)) in a.notes.iter().zip(&b.notes).enumerate() {
            self.work.push_back(Work::Stories { path: format!("{at}, footnote {}", i + 1), a: &na.text, b: &nb.text });
        }
        self.same(at, "cross-references", a.xrefs.len(), b.xrefs.len());
        let objects = |s: &'d Story| s.objects.iter().map(|o| &o.item).collect::<Vec<&'d Item>>();
        if !a.objects.is_empty() || !b.objects.is_empty() {
            self.items(&format!("{at}, anchored objects"), &objects(a), &objects(b), (Affine::IDENTITY, Affine::IDENTITY), None);
        }
        let (pa, pb) = (paragraphs(self.a, a), paragraphs(self.b, b));
        self.same(at, "paragraphs", pa.len(), pb.len());
        for (i, (a, b)) in pa.iter().zip(&pb).enumerate() {
            let at = format!("{at}, paragraph {}", i + 1);
            self.same(&at, "paragraph style", a.style, b.style);
            self.paragraph_format(&at, &a.props, &b.props);
            if a.text == b.text {
                self.characters(&at, a, b);
            } else {
                let (before, after) = excerpts(&a.text, &b.text);
                self.push(&at, "text", before, after);
            }
            match (a.table, b.table) {
                (Some(a), Some(b)) => self.table(&at, a, b),
                (a, b) => self.same(&at, "table", a.is_some(), b.is_some()),
            }
        }
    }

    fn paragraph_format(&mut self, at: &str, a: &ParaProps, b: &ParaProps) {
        self.same(at, "alignment", format!("{:?}", a.align), format!("{:?}", b.align));
        for (property, a, b) in [
            ("left indent", a.left_indent, b.left_indent),
            ("right indent", a.right_indent, b.right_indent),
            ("first line indent", a.first_line_indent, b.first_line_indent),
            ("last line indent", a.last_line_indent, b.last_line_indent),
            ("space before", a.space_before, b.space_before),
            ("space after", a.space_after, b.space_after),
        ] {
            self.near(at, property, a, b, NEAR);
        }
        self.same(at, "list", list(a), list(b));
        self.own_dashes(at, &paragraph_strokes(a), &paragraph_strokes(b));
    }

    /// Compares the formatting of two paragraphs of the same text, each property where it first
    /// differs.
    fn characters(&mut self, at: &str, a: &Paragraph, b: &Paragraph) {
        let (mut ra, mut rb) = (a.runs.iter(), b.runs.iter());
        let (mut na, mut nb) = (ra.next(), rb.next());
        let (mut taken_a, mut taken_b) = (0, 0);
        let mut found: HashSet<&'static str> = HashSet::new();
        while let (Some(x), Some(y)) = (na, nb) {
            for (property, before, after) in x.look.differences(&y.look) {
                if found.insert(property) {
                    self.push(at, property, before, after);
                }
            }
            let step = (x.chars - taken_a).min(y.chars - taken_b);
            taken_a += step;
            taken_b += step;
            if taken_a == x.chars {
                (na, taken_a) = (ra.next(), 0);
            }
            if taken_b == y.chars {
                (nb, taken_b) = (rb.next(), 0);
            }
        }
    }

    fn table(&mut self, at: &str, a: &'d Table, b: &'d Table) {
        self.same(at, "table rows", a.rows.len(), b.rows.len());
        self.same(at, "table columns", a.columns.len(), b.columns.len());
        if a.rows.len() != b.rows.len() || a.columns.len() != b.columns.len() {
            return;
        }
        self.own_dashes(at, &table_strokes(&a.options), &table_strokes(&b.options));
        let columns = a.columns.len().max(1);
        let mut covered = vec![false; a.cells.len()];
        for (i, (ca, cb)) in a.cells.iter().zip(&b.cells).enumerate() {
            // What a merged cell covers is not written.
            if covered.get(i).copied().unwrap_or(true) {
                continue;
            }
            let (row, column) = (i / columns, i % columns);
            for r in row..row.saturating_add(ca.row_span.max(1) as usize).min(a.rows.len()) {
                for c in column..column.saturating_add(ca.col_span.max(1) as usize).min(columns) {
                    if let Some(slot) = covered.get_mut(r * columns + c) {
                        *slot = true;
                    }
                }
            }
            let at = format!("{at}, cell {}:{}", row + 1, column + 1);
            self.same(&at, "spanned rows", ca.row_span.max(1), cb.row_span.max(1));
            self.same(&at, "spanned columns", ca.col_span.max(1), cb.col_span.max(1));
            self.same(&at, "fill", ca.fill.as_str(), cb.fill.as_str());
            if !is_none(&ca.fill) && ca.fill == cb.fill {
                self.near(&at, "fill tint", ca.fill_tint.into(), cb.fill_tint.into(), NEAR_SHARE);
            }
            self.own_dashes(&at, &cell_strokes(ca), &cell_strokes(cb));
            self.work.push_back(Work::Stories { path: at, a: &ca.text, b: &cb.text });
        }
    }
}

/// A paragraph as the writer writes it.
struct Paragraph<'d> {
    text: String,
    style: &'d str,
    props: ParaProps,
    runs: Vec<Run>,
    table: Option<&'d Table>,
}

/// Characters that look the same.
struct Run {
    chars: usize,
    look: Look,
}

struct Look {
    style: String,
    font: String,
    size: f64,
    leading: Leading,
    color: String,
    tint: f32,
    /// In the order of their names: text shows when any of them does.
    conditions: Vec<String>,
    /// The reading, and whether it is set character by character.
    ruby: (String, bool),
}

impl Look {
    /// `overlays`: the styles laid over the text that give it conditions ([`range_overlays`]).
    fn of(styles: &Styles, base: &designcraft_doc::CharProps, f: &CharFormat, overlays: &[String]) -> Look {
        let style = if f.style.is_empty() { st::NO_CHAR_STYLE.to_string() } else { f.style.clone() };
        let mut p = styles.resolve_char(base, &CharFormat { style: f.style.clone(), over: range_attrs(styles, f, overlays) });
        p.conditions.sort_unstable();
        let mono = !p.ruby.is_empty() && p.ruby_type == designcraft_doc::ruby::RubyType::PerCharacter;
        Look {
            style,
            font: format!("{} {}", p.font_family, p.font_style),
            size: p.size,
            leading: p.leading,
            color: p.fill,
            tint: p.fill_tint,
            conditions: p.conditions,
            ruby: (p.ruby, mono),
        }
    }

    fn differences(&self, after: &Look) -> Vec<(&'static str, String, String)> {
        let mut out = Vec::new();
        if self.style != after.style {
            out.push(("character style", self.style.clone(), after.style.clone()));
        }
        if self.font != after.font {
            out.push(("font", self.font.clone(), after.font.clone()));
        }
        if !is_near(self.size, after.size, NEAR) {
            out.push(("size", shown(self.size), shown(after.size)));
        }
        let same_leading = match (self.leading, after.leading) {
            (Leading::Points(a), Leading::Points(b)) => is_near(a, b, NEAR),
            (a, b) => a == b,
        };
        if !same_leading {
            let leading = |l: Leading| match l {
                Leading::Auto => "auto".to_string(),
                Leading::Points(v) => shown(v),
            };
            out.push(("leading", leading(self.leading), leading(after.leading)));
        }
        if self.color != after.color {
            out.push(("text colour", self.color.clone(), after.color.clone()));
        } else if !is_near(self.tint.into(), after.tint.into(), NEAR_SHARE) {
            out.push(("text tint", shown(self.tint.into()), shown(after.tint.into())));
        }
        if self.conditions != after.conditions {
            out.push(("conditions", self.conditions.join(", "), after.conditions.join(", ")));
        }
        if self.ruby != after.ruby {
            let ruby = |(text, mono): &(String, bool)| if *mono { format!("{text} (per character)") } else { text.clone() };
            out.push(("ruby", ruby(&self.ruby), ruby(&after.ruby)));
        }
        out
    }
}

/// The paragraphs of `s`, a story of `d`, with their text as the writer writes it.
fn paragraphs<'d>(d: &'d Document, s: &'d Story) -> Vec<Paragraph<'d>> {
    let plain = ParaFormat::default();
    let first_endnote = if s.endnotes.is_empty() { 0 } else { d.endnote_start(s.id) };
    let mut endnotes = 0;
    let runs: Vec<_> = s.runs().collect();
    let mut run = 0;
    let ranges = s.para_ranges();
    let mut out = Vec::with_capacity(ranges.len());
    for (i, range) in ranges.into_iter().enumerate() {
        let (props, base) = d.styles.resolve_para(s.paras.get(i).unwrap_or(&plain));
        let overlays = range_overlays(d, s, range.clone(), &props);
        let mut p = Paragraph {
            text: String::new(),
            style: s.paras.get(i).map_or("", |p| p.style.as_str()),
            props,
            runs: Vec::new(),
            table: s.para_table(i).map(|t| &**t),
        };
        let start = range.start;
        let mut looked: Option<(usize, Vec<String>)> = None;
        for (at, c) in s.text.get(range).unwrap_or_default().char_indices() {
            while runs.get(run).is_some_and(|(r, _)| r.end <= start + at) {
                run += 1;
            }
            let written = match c {
                designcraft_doc::ANCHOR_MARK | designcraft_doc::INDEX_MARK | designcraft_doc::NOTE_MARK => continue,
                designcraft_doc::ENDNOTE_REF => {
                    endnotes += 1;
                    d.endnote_options.label(first_endnote.saturating_add(endnotes - 1))
                }
                c => match designcraft_doc::vars::var_index(c).and_then(|i| d.text_variables.get(i)) {
                    Some(variable) => format!("<{}>", variable.name),
                    None => c.to_string(),
                },
            };
            let chars = written.chars().count();
            p.text.push_str(&written);
            let over: Vec<String> = overlays.iter().filter(|(r, _)| r.contains(&(start + at))).map(|(_, style)| style.clone()).collect();
            if looked.as_ref().is_none_or(|(seen, under)| *seen != run || *under != over) {
                let format = runs.get(run).map(|(_, f)| (*f).clone()).unwrap_or_default();
                p.runs.push(Run { chars: 0, look: Look::of(&d.styles, &base, &format, &over) });
                looked = Some((run, over));
            }
            if let Some(last) = p.runs.last_mut() {
                last.chars += chars;
            }
        }
        p.runs.retain(|r| r.chars > 0);
        out.push(p);
    }
    out
}

/// The list a paragraph is in, by what its label is made of; nothing for a paragraph in none.
fn list(p: &ParaProps) -> String {
    let text = |s: &str| crate::names::list_text_out(s);
    match p.list_type {
        ListType::None => String::new(),
        ListType::Bullets => format!("bullet {}{}", p.bullet_char, text(&p.list_separator)),
        ListType::Numbers => {
            let start = p.start_at.map_or(String::new(), |n| format!(" from {n}"));
            let of = if p.list_name.is_empty() { String::new() } else { format!(" in {}", p.list_name) };
            format!("{:?} numbers {}{start}{of}", p.number_style, text(&p.number_expression))
        }
    }
}

const EDGES: [&str; 4] = ["top", "left", "bottom", "right"];

/// The strokes a paragraph shows, by name.
fn paragraph_strokes(p: &ParaProps) -> Vec<(String, &StrokeType)> {
    let all = [
        (p.rule_above.on, "rule above", &p.rule_above.kind),
        (p.rule_below.on, "rule below", &p.rule_below.kind),
        (p.border_on, "border", &p.border_type),
    ];
    all.into_iter().filter(|(on, ..)| *on).map(|(_, name, kind)| (name.to_string(), kind)).collect()
}

/// The strokes a cell shows, by name.
fn cell_strokes(cell: &designcraft_doc::Cell) -> Vec<(String, &StrokeType)> {
    let diagonal = (cell.diagonal.lines != designcraft_doc::DiagonalLines::None).then_some(("diagonal line", &cell.diagonal.stroke));
    let edges = EDGES.into_iter().zip(&cell.strokes);
    edges.chain(diagonal).filter(|(_, stroke)| stroke.is_visible()).map(|(name, stroke)| (name.to_string(), &stroke.kind)).collect()
}

/// The strokes a table shows around itself and between its cells, by name.
fn table_strokes(t: &designcraft_doc::TableOptions) -> Vec<(String, &StrokeType)> {
    let mut all = vec![("border".to_string(), &t.border)];
    all.extend(EDGES.into_iter().zip(&t.borders).filter_map(|(edge, stroke)| Some((format!("{edge} border"), stroke.as_ref()?))));
    for (what, strokes) in [("row", &t.row_strokes), ("column", &t.column_strokes)] {
        let Some(strokes) = strokes else { continue };
        if strokes.first > 0 {
            all.push((format!("first {what}"), &strokes.first_stroke));
        }
        if strokes.next > 0 {
            all.push((format!("next {what}"), &strokes.next_stroke));
        }
    }
    all.into_iter().filter(|(_, stroke)| stroke.is_visible()).map(|(name, stroke)| (name, &stroke.kind)).collect()
}

/// The strokes object, cell and table styles set that can show, by name. Those of paragraph styles
/// show on the paragraphs that have them.
fn style_strokes(s: &Styles) -> Vec<(String, &StrokeType)> {
    let mut out: Vec<(String, &StrokeType)> = Vec::new();
    let mut partly = Vec::new();
    for o in &s.object {
        out.extend(o.stroke.iter().filter(|stroke| !stroke.is_none()).map(|stroke| (format!("object style {}", o.name), &stroke.kind)));
    }
    for c in &s.cell {
        out.extend(c.stroke.iter().filter(|stroke| stroke.is_visible()).map(|stroke| (format!("cell style {}", c.name), &stroke.kind)));
        partly.extend(EDGES.into_iter().zip(&c.strokes).map(|(edge, stroke)| (format!("cell style {} {edge}", c.name), stroke)));
    }
    for t in &s.table {
        out.extend(t.border.iter().filter(|stroke| stroke.is_visible()).map(|stroke| (format!("table style {}", t.name), &stroke.kind)));
        partly.extend(EDGES.into_iter().zip(&t.borders).map(|(edge, stroke)| (format!("table style {} {edge}", t.name), stroke)));
        for (what, strokes) in [("row", &t.row_strokes), ("column", &t.column_strokes)] {
            for (which, count, stroke) in [("first", strokes.first, &strokes.first_stroke), ("next", strokes.next, &strokes.next_stroke)] {
                if count != Some(0) {
                    partly.push((format!("table style {} {which} {what}", t.name), stroke));
                }
            }
        }
    }
    out.extend(partly.into_iter().filter(|(_, stroke)| partly_visible(stroke)).filter_map(|(name, stroke)| Some((name, stroke.kind.as_ref()?))));
    out
}

fn stroke_type(kind: &StrokeType) -> String {
    match kind {
        StrokeType::Dashed { pattern } => format!("Dashed {}", pattern.iter().map(|v| shown(*v)).collect::<Vec<_>>().join(" ")),
        StrokeType::Stripes { bands } => format!("{} stripes", bands.len()),
        StrokeType::Style { name } => name.clone(),
        kind => kind.label().to_string(),
    }
}

/// A section as readers see it.
struct SectionShown<'d> {
    start: usize,
    /// None: the numbers continue.
    number: Option<u32>,
    style: NumberStyle,
    prefix: &'d str,
    marker: &'d str,
}

/// The document's sections, the first page always starting one, as it does in a file.
fn sections(d: &Document) -> Vec<SectionShown<'_>> {
    let mut out: Vec<_> = d
        .sections
        .iter()
        .filter(|s| s.start < d.page_count())
        .map(|s| SectionShown {
            start: s.start,
            number: s.start_number.or((s.start == 0).then_some(1)),
            style: s.style,
            prefix: &s.prefix,
            marker: &s.marker,
        })
        .collect();
    out.sort_by_key(|s| s.start);
    if out.first().is_none_or(|s| s.start != 0) {
        out.insert(0, SectionShown { start: 0, number: Some(1), style: NumberStyle::default(), prefix: "", marker: "" });
    }
    out
}

fn own_names<'s>(names: impl Iterator<Item = &'s String>) -> BTreeSet<&'s str> {
    names.map(String::as_str).filter(|n| !n.starts_with('[')).collect()
}

/// What [`matched`] tells items apart by.
struct Seen<'d> {
    name: &'d str,
    kind: String,
    /// The middle of the item, its width and its height.
    place: [f64; 4],
}

impl Seen<'_> {
    /// The place to a tenth of a point, which every way of writing it keeps.
    fn near(&self) -> [i64; 4] {
        self.place.map(|v| (v * 10.0).round() as i64)
    }

    fn away(&self, other: &Seen) -> f64 {
        (self.place[0] - other.place[0]).hypot(self.place[1] - other.place[1])
    }
}

/// The items not paired yet.
struct Pairs {
    partner: Vec<Option<usize>>,
    taken: Vec<bool>,
}

impl Pairs {
    /// Pairs the items left that have the same `key`, in order.
    fn by<'s, K: Eq + std::hash::Hash>(&mut self, a: &'s [Seen<'s>], b: &'s [Seen<'s>], key: impl Fn(&'s Seen<'s>) -> K) {
        let mut waiting: HashMap<K, VecDeque<usize>> = HashMap::new();
        for (k, it) in b.iter().enumerate().filter(|(k, _)| !self.taken[*k]) {
            waiting.entry(key(it)).or_default().push_back(k);
        }
        for (i, it) in a.iter().enumerate() {
            if self.partner[i].is_none()
                && let Some(k) = waiting.get_mut(&key(it)).and_then(VecDeque::pop_front)
            {
                self.partner[i] = Some(k);
                self.taken[k] = true;
            }
        }
    }
}

/// Lists longer than this together are paired in order, not by how near the items are.
const MAX_COMPARED: usize = 4_000_000;

/// Pairs of positions in `a` and `b`. Items with a name used once in both lists belong together,
/// then those of the same name (or both without one) and kind in the same place, then those of a
/// kind in the same place whatever their names, or the same name whatever their kind. The others of
/// one name and kind are paired in order when there are as many of each, else each with the
/// nearest. What is left has no partner: it is gone, or was added.
fn matched(a: &[&Item], b: &[&Item], outer: (Affine, Affine)) -> Vec<(Option<usize>, Option<usize>)> {
    fn seen<'d>(items: &[&'d Item], outer: Affine) -> Vec<Seen<'d>> {
        let place = |it: &Item| it.bounds_under(outer).map_or([0.0; 4], |r| [r.center().x, r.center().y, r.width(), r.height()]);
        items.iter().map(|it| Seen { name: &it.name, kind: kind(it), place: place(it) }).collect()
    }
    let (a, b) = (seen(a, outer.0), seen(b, outer.1));
    let once = |items: &[Seen]| {
        let mut at: HashMap<String, Option<usize>> = HashMap::new();
        for (i, it) in items.iter().enumerate().filter(|(_, it)| !it.name.is_empty()) {
            at.entry(it.name.to_string()).and_modify(|e| *e = None).or_insert(Some(i));
        }
        at
    };
    let (named_a, named_b) = (once(&a), once(&b));
    let mut pairs = Pairs { partner: vec![None; a.len()], taken: vec![false; b.len()] };
    for (name, i) in &named_a {
        if let (Some(i), Some(Some(k))) = (i, named_b.get(name)) {
            pairs.partner[*i] = Some(*k);
            pairs.taken[*k] = true;
        }
    }
    pairs.by(&a, &b, |it| (it.name, it.kind.as_str(), it.near()));
    pairs.by(&a, &b, |it| (it.kind.as_str(), it.near()));
    pairs.by(&a, &b, |it| (it.name, it.near()));
    // By name and kind: the items of each list that are left.
    let mut alike: BTreeMap<(&str, &str), (Vec<usize>, Vec<usize>)> = BTreeMap::new();
    for (i, it) in a.iter().enumerate().filter(|(i, _)| pairs.partner[*i].is_none()) {
        alike.entry((it.name, it.kind.as_str())).or_default().0.push(i);
    }
    for (k, it) in b.iter().enumerate().filter(|(k, _)| !pairs.taken[*k]) {
        alike.entry((it.name, it.kind.as_str())).or_default().1.push(k);
    }
    for (mut left, mut right) in alike.into_values() {
        if left.len() != right.len() && left.len().saturating_mul(right.len()) <= MAX_COMPARED {
            // Each of the shorter list takes the nearest of the longer one.
            let nearest = |from: &[usize], to: &mut Vec<usize>, away: &dyn Fn(usize, usize) -> f64| -> Vec<usize> {
                let one = |&at: &usize| {
                    let best = (0..to.len()).min_by(|&x, &y| away(at, to[x]).total_cmp(&away(at, to[y])))?;
                    Some(to.remove(best))
                };
                from.iter().filter_map(one).collect()
            };
            if left.len() < right.len() {
                right = nearest(&left, &mut right, &|i, k| a[i].away(&b[k]));
            } else {
                left = nearest(&right, &mut left, &|k, i| a[i].away(&b[k]));
            }
        }
        for (i, k) in left.into_iter().zip(right) {
            pairs.partner[i] = Some(k);
            pairs.taken[k] = true;
        }
    }
    let added = (0..b.len()).filter(|k| !pairs.taken[*k]).map(|k| (None, Some(k)));
    pairs.partner.iter().enumerate().map(|(i, k)| (Some(i), *k)).chain(added).collect()
}

fn item_path(path: &str, i: usize, it: &Item) -> String {
    if it.name.is_empty() { format!("{path}, item {}", i + 1) } else { format!("{path}, item {} ({})", i + 1, it.name) }
}

fn parent_label(sp: &Spread) -> String {
    sp.parent.as_ref().map(designcraft_doc::ParentInfo::label).unwrap_or_default()
}

/// What an item is, as far as IDML tells kinds apart.
fn kind(it: &Item) -> String {
    let shape = match it.shape {
        Shape::Oval => "oval",
        Shape::Polygon | Shape::Path => "polygon",
        Shape::GraphicLine => "line",
        Shape::Rectangle | Shape::Group => "rectangle",
    };
    match &it.content {
        Content::Text(t) if t.options.path.is_none() => "text frame".into(),
        Content::Text(_) => format!("{shape} with type on it"),
        Content::Group { .. } if it.shape == Shape::Group => "group".into(),
        Content::Group { items } if !items.is_empty() => format!("{shape} with items in it"),
        Content::Graphic(_) => format!("{shape} with a graphic"),
        _ => shape.into(),
    }
}

fn object_style(it: &Item) -> &str {
    if it.object_style.is_empty() { designcraft_doc::NO_OBJECT_STYLE } else { &it.object_style }
}

/// A frame's options without what has no effect as they stand.
fn frame_options(o: &TextFrameOptions) -> Value {
    let mut o = o.clone();
    if o.columns_kind == ColumnsKind::FixedNumber {
        o.column_width = 0.0;
    }
    // Compared on its own.
    o.path = None;
    serde_json::to_value(&o).unwrap_or(Value::Null)
}

fn is_none(swatch: &str) -> bool {
    swatch == designcraft_color::swatch::NONE
}

fn is_near(a: f64, b: f64, by: f64) -> bool {
    a == b || (a - b).abs() <= by
}

/// A number as people read it.
fn shown(v: f64) -> String {
    let rounded = (v * 1000.0).round() / 1000.0;
    // Without the sign of a zero.
    (rounded + 0.0).to_string()
}

/// The two texts around the first character that differs.
fn excerpts(a: &str, b: &str) -> (String, String) {
    let same = a.chars().zip(b.chars()).take_while(|(a, b)| a == b).count();
    let from = same.saturating_sub(EXCERPT.0);
    let cut = |s: &str| {
        let mut out: String = if from > 0 { "…".into() } else { String::new() };
        let mut rest = s.chars().skip(from);
        // Marks and breaks are private-use characters.
        out.extend(rest.by_ref().take(same - from + EXCERPT.1).map(|c| if ('\u{E000}'..='\u{F8FF}').contains(&c) { '·' } else { c }));
        if rest.next().is_some() {
            out.push('…');
        }
        out
    };
    (cut(a), cut(b))
}
