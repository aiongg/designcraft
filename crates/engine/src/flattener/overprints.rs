//! The objects whose overprint may print a wrong amount of ink, because spot inks became process
//! color in flattening. craft-prepress gives the boxes of that art; here they get the objects of
//! the document that paint there.

use std::collections::HashMap;

use designcraft_doc::{Document, Item, ItemId};
use designcraft_geom::{Affine, Rect};
use designcraft_pdf::PageFlattening;

use super::report::Drawn;

/// How far, in points, a box read back from the page can be from the object's own.
const SLACK: f64 = 0.5;

/// Overprinting art of a page that may print a wrong amount of ink. Boxes are compared, so it can
/// also be art that prints right.
#[derive(Clone, Debug, PartialEq)]
pub struct ConvertedOverprint {
    /// Its page, as a 1-based position in the document.
    pub page: usize,
    /// What messages call that page.
    pub label: String,
    /// What it paints, in spread coordinates.
    pub rect: Rect,
    /// The object on the page that paints it or holds what does; `None` when none was found.
    pub id: Option<ItemId>,
}

/// An object, or one in it, that can paint something that overprints.
struct Shape {
    /// The object on the page.
    id: ItemId,
    /// The box of its path, and that with its stroke.
    path: Rect,
    reach: Rect,
    /// Its own fill or stroke overprints.
    own: bool,
    /// It shows text or placed artwork, or is clipped by the frame it is in, so art of it can have
    /// any box within `reach`.
    inner: bool,
}

/// The art `pages` list for spread `si`, whose objects are `stack`: the area of the spread each page
/// shows, and its flattening. An object is listed once for each page; art without one stays apart.
pub(super) fn converted_overprints(doc: &Document, si: usize, stack: &[Drawn<'_>], pages: &[(Rect, PageFlattening)]) -> Vec<ConvertedOverprint> {
    let mut out: Vec<ConvertedOverprint> = Vec::new();
    if pages.iter().all(|(_, page)| page.overprints.is_empty()) {
        return out;
    }
    let mut shapes = Vec::new();
    for s in stack {
        add_shapes(doc, s.item.id, s.item, Affine::translate((s.dx, 0.0)), false, &mut shapes);
    }
    let mut listed: HashMap<(usize, ItemId), usize> = HashMap::new();
    for (area, page) in pages {
        for rect in &page.overprints {
            let rect = *rect + area.origin().to_vec2();
            let (page, label) = page_at(doc, si, *area, rect);
            let ids = painted_by(&shapes, rect, *area);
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

/// Adds the shapes of `x`, which is `id` or in it. `clipped`: a frame it is in clips it.
fn add_shapes(doc: &Document, id: ItemId, x: &Item, parent: Affine, clipped: bool, out: &mut Vec<Shape>) {
    let xf = parent * x.xf;
    let own = overprints(doc, x);
    let holds = x.text_frame().is_some() || x.graphic().is_some_and(|g| !g.fill.is_none() || is_page(doc, g));
    if !x.is_group()
        && (own || holds)
        && let Some(path) = x.bounds_under(parent)
    {
        let s = if x.stroke.is_none() { 0.0 } else { x.stroke.extent() };
        let reach = path.union(xf.transform_rect_bbox(x.local_bounds().inflate(s, s)));
        out.push(Shape { id, path, reach, own, inner: holds || clipped });
    }
    let clips = clipped || x.has_nested_items();
    for c in designcraft_pdf::drawn_children(x).filter(|c| designcraft_pdf::item_exported(c)) {
        add_shapes(doc, id, c, xf, clips, out);
    }
}

/// Whether `g` shows a placed PDF or EPS, the placed files that can overprint.
fn is_page(doc: &Document, g: &designcraft_doc::Graphic) -> bool {
    doc.assets.get(&g.asset).is_some_and(|a| a.mime.contains("pdf") || a.mime.contains("postscript"))
}

/// Whether the fill, stroke or gap of `x` overprints: by its own setting, or as solid [Black].
fn overprints(doc: &Document, x: &Item) -> bool {
    let black = |swatch: &str, tint: f32| doc.settings.overprint_black && swatch == designcraft_color::swatch::BLACK && tint >= 0.999;
    let fill = !x.fill.is_none() && (x.fill.overprint || black(&x.fill.swatch, x.fill.tint));
    let stroke = &x.stroke;
    fill || (!stroke.is_none() && (stroke.overprint || stroke.gap_overprint || black(&stroke.swatch, stroke.tint)))
}

/// The objects that paint the box `rect` on a page showing `area`: those whose own fill or stroke
/// has that box, all of them, since equal ones can't be told apart; else the smallest that can hold it.
fn painted_by(shapes: &[Shape], rect: Rect, area: Rect) -> Vec<ItemId> {
    let mut exact: Vec<ItemId> =
        shapes.iter().filter(|s| s.own && within(rect, s.reach) && within(s.path.intersect(area), rect)).map(|s| s.id).collect();
    if !exact.is_empty() {
        exact.dedup();
        return exact;
    }
    let smallest =
        |holds: &dyn Fn(&Shape) -> bool| shapes.iter().filter(|s| holds(s)).min_by(|a, b| a.reach.area().total_cmp(&b.reach.area())).map(|s| s.id);
    // Text can reach out of its frame.
    smallest(&|s| s.inner && within(rect, s.reach))
        .or_else(|| smallest(&|s| within(rect, s.reach)))
        .or_else(|| smallest(&|s| s.inner && s.reach.contains(rect.center())))
        .into_iter()
        .collect()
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
