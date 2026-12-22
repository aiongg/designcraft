//! What page rules do to the objects and the liquid guides of a page that changed size.

use std::collections::HashMap;
use std::sync::Arc;

use designcraft_doc::{AutoSize, Content, Document, Guide, Item, ItemId, LayerId, LiquidRule, ObjectLiquid, Orientation, PageId, SpreadRef, StoryId};
use designcraft_geom::{Affine, Rect, Vec2};
use serde::Serialize;

use crate::cmd::layout::adjust::lines::{SAME, Span};
use crate::cmd::layout::adjust::place::{Held, Placement, keeps_proportions, transform_item};
use crate::cmd::layout::adjust::{NOTICEABLE, noticeable, reaches};
use crate::cmd::object::{bake, refit, resize_container, scale_item};

/// What the page rules of one command did: made before it resizes a page, asked with [`Self::finish`] after the last one.
pub(crate) struct Adaptation {
    /// Whether the Scale rule scales stroke weights with their object.
    strokes: bool,
    pages: usize,
    guides_moved: usize,
    /// The objects of those pages, each with its page and where the rule found it, from the corner of the resized page.
    found: HashMap<ItemId, (PageId, Rect)>,
}

/// Counts of what page rules did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Adapted {
    /// Pages, parent pages included, whose rule ran.
    pub pages: usize,
    /// Objects their page's rule put at another place, at the same size.
    pub moved: usize,
    pub resized: usize,
    pub guides_moved: usize,
}

impl Adaptation {
    pub fn new(strokes: bool) -> Adaptation {
        Adaptation { strokes, pages: 0, guides_moved: 0, found: HashMap::new() }
    }

    /// Runs the rule of page `pi` of spread `sr` after the page went from `old` to its present bounds. Its objects and
    /// guides are still placed for `old`. `item_pages` holds the page each of the spread's objects was on before the
    /// command, so that resizing several pages doesn't give an object to another one.
    pub fn run(&mut self, d: &mut Document, sr: SpreadRef, pi: usize, old: Rect, item_pages: &[Option<usize>]) {
        let Some(change) = PageChange::new(d, sr, pi, old) else { return };
        self.pages += 1;
        let locked: Vec<LayerId> = d.layers.iter().filter(|l| l.locked || l.lock_guides).map(|l| l.id).collect();
        let follows = |g: &Guide| g.liquid && !g.spread && !g.locked && g.layer.is_none_or(|l| !locked.contains(&l));
        let Some(sp) = d.spread_mut(sr) else { return };
        let Some(page) = sp.pages.get_mut(pi) else { return };
        let mut cuts = Cuts::default();
        for g in page.guides.iter_mut().filter(|g| follows(g)) {
            let upright = g.orientation == Orientation::Vertical;
            let across = if upright { &mut cuts.upright } else { &mut cuts.level };
            across.push(g.position);
            let to = change.guide(g.position, upright);
            self.guides_moved += usize::from((to - g.position).abs() > NOTICEABLE);
            g.position = to;
        }
        let page = page.id;
        for (it, _) in sp.items.iter_mut().zip(item_pages).filter(|(_, on)| **on == Some(pi)) {
            let from = it.bounds();
            let m = change.transform(it, from, &cuts);
            self.found.insert(it.id, (page, from - change.new.origin().to_vec2()));
            if m.is_finite() && m != Affine::IDENTITY {
                apply(Arc::make_mut(it), from, m, change.rule, self.strokes);
            }
        }
    }

    /// The counts, by the sizes objects end up with; `None` when no page has a rule or none changed size.
    pub fn finish(self, d: &mut Document) -> Option<Adapted> {
        if self.pages == 0 {
            return None;
        }
        // These passes run after the edit too. Here they let the counts go by what the objects become.
        crate::cmd::flex::sync(d);
        let auto_sized = self.objects(d).flat_map(|(it, _, _)| auto_sized_frames(it)).collect();
        crate::autosize::fit(d, auto_sized);
        let corners: HashMap<PageId, Vec2> =
            d.spreads.iter().chain(&d.parents).flat_map(|sp| &sp.pages).map(|pg| (pg.id, pg.bounds().origin().to_vec2())).collect();
        let mut out = Adapted { pages: self.pages, guides_moved: self.guides_moved, ..Default::default() };
        for (it, page, from) in self.objects(d) {
            let Some(corner) = corners.get(&page) else { continue };
            let (to, least) = (it.bounds() - *corner, noticeable(it));
            if (to.width() - from.width()).abs().max((to.height() - from.height()).abs()) > least {
                out.resized += 1;
            } else if (to.x0 - from.x0).abs().max((to.y0 - from.y0).abs()) > least {
                out.moved += 1;
            }
        }
        Some(out)
    }

    fn objects<'a>(&'a self, d: &'a Document) -> impl Iterator<Item = (&'a Item, PageId, Rect)> {
        let items = d.spreads.iter().chain(&d.parents).flat_map(|sp| sp.items.iter());
        items.filter_map(move |it| self.found.get(&it.id).map(|(page, from)| (it.as_ref(), *page, *from)))
    }
}

/// The frames of `it`, itself included, that are as large as their text.
fn auto_sized_frames(it: &Item) -> Vec<(ItemId, StoryId)> {
    let (mut found, mut stack) = (Vec::new(), vec![it]);
    while let Some(it) = stack.pop() {
        found.extend(it.text_frame().filter(|t| t.options.auto_size != AutoSize::Off).map(|t| (it.id, t.story)));
        stack.extend(it.children().iter().map(Arc::as_ref));
    }
    found
}

/// A page that changed size, with its rule. Both boxes are in spread coordinates.
struct PageChange {
    rule: LiquidRule,
    old: Rect,
    new: Rect,
}

/// Where the liquid guides of a page were.
#[derive(Default)]
struct Cuts {
    upright: Vec<f64>,
    level: Vec<f64>,
}

/// One axis of a page, before and after.
#[derive(Clone, Copy)]
struct Axis {
    old: (f64, f64),
    new: (f64, f64),
}

impl PageChange {
    /// `None` when the page's rule has nothing to do.
    fn new(d: &Document, sr: SpreadRef, pi: usize, old: Rect) -> Option<PageChange> {
        let (rule, new) = (d.effective_page_rule(sr, pi), d.spread(sr)?.pages.get(pi)?.bounds());
        let resized = (new.width() - old.width()).abs() > SAME || (new.height() - old.height()).abs() > SAME;
        let measurable = old.width() >= SAME && old.height() >= SAME && old.is_finite() && new.is_finite();
        (rule != LiquidRule::Off && resized && measurable).then_some(PageChange { rule, old, new })
    }

    fn x(&self) -> Axis {
        Axis { old: (self.old.x0, self.old.x1), new: (self.new.x0, self.new.x1) }
    }

    fn y(&self) -> Axis {
        Axis { old: (self.old.y0, self.old.y1), new: (self.new.y0, self.new.y1) }
    }

    /// The Scale rule's one factor: the page's objects still fit on it along both axes.
    fn scale(&self) -> f64 {
        self.x().ratio().min(self.y().ratio())
    }

    /// Where a liquid guide goes: where the centre of an object there would.
    fn guide(&self, at: f64, upright: bool) -> f64 {
        let axis = if upright { self.x() } else { self.y() };
        match self.rule {
            LiquidRule::Off | LiquidRule::ControlledByParent => at,
            LiquidRule::Scale => axis.about_centre(at, self.scale()),
            LiquidRule::ReCenter => axis.about_centre(at, 1.0),
            LiquidRule::GuideBased | LiquidRule::ObjectBased => axis.at(at),
        }
    }

    /// What the rule does to `it`, whose bounds are `from`.
    fn transform(&self, it: &Item, from: Rect, cuts: &Cuts) -> Affine {
        let (x, y) = (self.x(), self.y());
        if !reaches(from, self.old) {
            return Affine::translate((x.beside(from.x0, from.x1), y.beside(from.y0, from.y1)));
        }
        let placement = match self.rule {
            LiquidRule::Off | LiquidRule::ControlledByParent => return Affine::IDENTITY,
            LiquidRule::ReCenter => return Affine::translate(self.new.center() - self.old.center()),
            LiquidRule::Scale => {
                let k = self.scale();
                let span = |axis: Axis, lo: f64, hi: f64| around(axis.about_centre((lo + hi) / 2.0, k), (hi - lo) * k);
                return Placement { x: span(x, from.x0, from.x1), y: span(y, from.y0, from.y1) }.transform(from, true);
            }
            LiquidRule::GuideBased => Placement { x: x.crossed(from.x0, from.x1, &cuts.upright), y: y.crossed(from.y0, from.y1, &cuts.level) },
            LiquidRule::ObjectBased => {
                let l = it.liquid.unwrap_or(ObjectLiquid { resize_width: true, resize_height: true, ..Default::default() });
                Placement {
                    x: x.pinned(from.x0, from.x1, (l.pin_left, l.pin_right), l.resize_width),
                    y: y.pinned(from.y0, from.y1, (l.pin_top, l.pin_bottom), l.resize_height),
                }
            }
        };
        placement.transform(from, keeps_proportions(it))
    }
}

impl Axis {
    fn ratio(self) -> f64 {
        (self.new.1 - self.new.0) / (self.old.1 - self.old.0)
    }

    /// The place at the same fraction of the page.
    fn at(self, v: f64) -> f64 {
        self.new.0 + (v - self.old.0) * self.ratio()
    }

    /// The place `k` times as far from the page's centre.
    fn about_centre(self, v: f64, k: f64) -> f64 {
        (self.new.0 + self.new.1) / 2.0 + (v - (self.old.0 + self.old.1) / 2.0) * k
    }

    /// How far an object off the page moves, to stay as far from the page edge it is beyond.
    fn beside(self, lo: f64, hi: f64) -> f64 {
        if hi <= self.old.0 + SAME {
            self.new.0 - self.old.0
        } else if lo >= self.old.1 - SAME {
            self.new.1 - self.old.1
        } else {
            0.0
        }
    }

    /// An object that one of the liquid guides `cuts` crosses stretches with the page. Any other keeps its size, and its
    /// centre the fraction of the page it is at.
    fn crossed(self, lo: f64, hi: f64, cuts: &[f64]) -> Span {
        if cuts.iter().any(|g| *g > lo + SAME && *g < hi - SAME) {
            Span { lo: self.at(lo), hi: self.at(hi), held: (false, false) }.at_least_minimum(hi - lo)
        } else {
            around(self.at((lo + hi) / 2.0), hi - lo)
        }
    }

    /// An object that keeps its distance from the page edges it is pinned to and grows with the page when it `resizes`.
    fn pinned(self, lo: f64, hi: f64, pins: (bool, bool), resizes: bool) -> Span {
        let size = if resizes { (hi - lo) * self.ratio() } else { hi - lo };
        let (from_low, from_high) = (self.new.0 + (lo - self.old.0), self.new.1 - (self.old.1 - hi));
        let (lo_to, hi_to) = match pins {
            (true, true) if resizes => (from_low, from_high),
            (true, true) => return Span { held: pins, ..around((from_low + from_high) / 2.0, size) },
            (true, false) => (from_low, from_low + size),
            (false, true) => (from_high - size, from_high),
            (false, false) => return around(self.at((lo + hi) / 2.0), size).at_least_minimum(hi - lo),
        };
        Span { lo: lo_to, hi: hi_to, held: pins }.at_least_minimum(hi - lo)
    }
}

fn around(centre: f64, size: f64) -> Span {
    Span { lo: centre - size / 2.0, hi: centre + size / 2.0, held: (false, false) }
}

/// Gives `it`, whose bounds are `from`, the scale and translation `m` its page's rule asks for.
fn apply(it: &mut Item, from: Rect, m: Affine, rule: LiquidRule, strokes: bool) {
    let [sx, _, _, sy, ..] = m.as_coeffs();
    if (sx - 1.0).abs() <= 1e-9 && (sy - 1.0).abs() <= 1e-9 {
        it.xf = Affine::translate(m * from.center() - from.center()) * it.xf;
    } else if !(it.xf.inverse() * m * it.xf).is_finite() {
        // An object squashed flat has no space of its own to scale in.
        it.xf = m * it.xf;
    } else if rule == LiquidRule::Scale {
        scale_item(it, m, sx, strokes);
    } else if it.flex.is_some() {
        resize_container(it, m);
    } else if it.is_group() || matches!(it.content, Content::Unassigned | Content::Text(_)) {
        transform_item(it, m, m, &Held::default());
    } else {
        stretch_frame(it, m);
    }
}

/// Stretches a frame around its placed graphic or pasted-in objects, which keep their size and their distance from the
/// frame's top left corner. A frame with Auto-Fit on fits its graphic again.
fn stretch_frame(it: &mut Item, m: Affine) {
    let corner = it.inner_bounds().origin();
    let inner = it.xf.inverse() * m * it.xf;
    bake(it, inner);
    let by = Affine::translate(it.inner_bounds().origin() - corner);
    match &mut it.content {
        Content::Graphic(g) => g.xf = by * g.xf,
        Content::Group { items } => {
            for child in items {
                let child = Arc::make_mut(child);
                child.xf = by * child.xf;
            }
        }
        Content::Unassigned | Content::Text(_) => {}
    }
    refit(it);
}
