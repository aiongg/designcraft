//! What the feathers fade from: a level's or a group's painted edges, the contour a directional feather's Shape names,
//! its Angle and Choke, and the stops of a gradient feather.

use designcraft_compose::Cache;
use designcraft_doc::build::NewDocument;
use designcraft_doc::{Content, DirectionalFeather, DirectionalShape, Document, FeatherStop, Fill, Item, ItemId, ParaFormat, Shape, SpreadRef};
use designcraft_geom::{Affine, PathData, Point, Rect, SubPath, shapes};
use designcraft_render::{Placed, RenderOptions, Rendered, Renderer};

const SIZE: u32 = 160;

fn doc() -> Document {
    Document::new(&NewDocument { width: 160.0, height: 160.0, facing_pages: false, ..Default::default() })
}

fn item(d: &mut Document, path: PathData) -> Item {
    let mut it = Item::new(ItemId(d.alloc()), d.default_layer(), Shape::Path, path);
    it.fill = Fill::swatch("[Black]");
    it
}

fn add(d: &mut Document, it: Item) -> ItemId {
    let id = it.id;
    d.insert_item(SpreadRef::Doc(0), it, None).unwrap();
    id
}

fn draw(d: &Document) -> Rendered {
    draw_in(d, Affine::IDENTITY, 0)
}

fn draw_in(d: &Document, view: Affine, threads: u16) -> Rendered {
    let mut r = Renderer::new();
    r.threads = threads;
    let opts = RenderOptions { background: Some([255, 255, 255, 255]), ..Default::default() };
    r.render(d, &Cache::new(), &[Placed { spread: SpreadRef::Doc(0), xf: Affine::IDENTITY }], (SIZE, SIZE), view, &opts)
}

/// How much of the black at `x`, `y` is left: 0 on bare paper, 1 where a solid black object covers it.
fn ink(img: &Rendered, x: u32, y: u32) -> f64 {
    let black = 30.0;
    (255.0 - f64::from(img.pixel(x, y)[0])) / (255.0 - black)
}

/// `path` in black with a directional feather, alone on the page.
fn faded(path: PathData, df: DirectionalFeather) -> Rendered {
    let mut d = doc();
    let mut it = item(&mut d, path);
    it.effects.directional_feather = DirectionalFeather { on: true, ..df };
    add(&mut d, it);
    draw(&d)
}

/// The most any two pixels at the same place differ by.
fn apart(a: &Rendered, b: &Rendered) -> f64 {
    let all = (0..SIZE).flat_map(|y| (0..SIZE).map(move |x| (x, y)));
    all.map(|(x, y)| (ink(a, x, y) - ink(b, x, y)).abs()).fold(0.0, f64::max)
}

const SQUARE: Rect = Rect::new(20.0, 20.0, 140.0, 140.0);

#[test]
fn choke_shortens_a_directional_fade() {
    let depth = |choke: f64| ink(&faded(shapes::rectangle(SQUARE), DirectionalFeather { widths: [40.0; 4], choke, ..Default::default() }), 80, 40);
    let (soft, half, hard) = (depth(0.0), depth(25.0), depth(60.0));
    assert!(soft + 0.1 < half && half + 0.1 < hard && hard > 0.95, "{soft}, {half}, {hard}");
}

/// On a rectangle the first edge met is the box's side, so every Shape looks alike. An ellipse fades along its arc with
/// Leading Edges, and a shape with a slot also below the slot with All Edges.
#[test]
fn a_directional_fade_starts_at_the_edges_its_shape_names() {
    let top = |path: PathData, shape| faded(path, DirectionalFeather { widths: [30.0, 0.0, 0.0, 0.0], shape, ..Default::default() });
    let [first, leading, all] = [DirectionalShape::FirstEdgeOnly, DirectionalShape::LeadingEdges, DirectionalShape::AllEdges];
    let square = || shapes::rectangle(SQUARE);
    assert!(apart(&top(square(), first), &top(square(), leading)) < 0.03);
    assert!(apart(&top(square(), first), &top(square(), all)) < 0.03);

    // At x = 35 the ellipse's arc is about 20 pt below the top of its box.
    let ellipse = || shapes::ellipse(SQUARE);
    let (box_fade, arc_fade) = (top(ellipse(), first), top(ellipse(), leading));
    assert!(ink(&box_fade, 35, 52) > 0.9 && ink(&arc_fade, 35, 52) < 0.5, "{} and {}", ink(&box_fade, 35, 52), ink(&arc_fade, 35, 52));
    assert!((ink(&box_fade, 80, 30) - ink(&arc_fade, 80, 30)).abs() < 0.05, "at the top of the arc they agree");
    assert!(ink(&arc_fade, 35, 90) > 0.95, "past the width it is opaque");

    // A slot from the right side, y = 70 to 100: a ray at x = 100 crosses it, one at x = 40 does not.
    let corners = [(20.0, 20.0), (140.0, 20.0), (140.0, 70.0), (60.0, 70.0), (60.0, 100.0), (140.0, 100.0), (140.0, 140.0), (20.0, 140.0)];
    let slotted = || PathData::single(SubPath::polyline(&corners.map(|(x, y)| Point::new(x, y)), true));
    let (leading, all) = (top(slotted(), leading), top(slotted(), all));
    assert!(ink(&leading, 100, 104) > 0.95 && ink(&all, 100, 104) < 0.3, "{} and {}", ink(&leading, 100, 104), ink(&all, 100, 104));
    assert!(ink(&all, 40, 104) > 0.95 && ink(&all, 100, 30) < 0.5 && ink(&leading, 100, 30) < 0.5);
}

/// Turned by 90 degrees each width fades the next side round (top, left, bottom, right), on a box that is not a square
/// too; between the right angles the fades run across the sides.
#[test]
fn an_angle_turns_the_directions_of_the_widths() {
    let wide = Rect::new(20.0, 50.0, 140.0, 110.0);
    let [t, l, b, r] = [8.0, 16.0, 24.0, 40.0];
    for shape in [DirectionalShape::FirstEdgeOnly, DirectionalShape::LeadingEdges] {
        let at = |widths, angle| faded(shapes::rectangle(wide), DirectionalFeather { widths, angle, shape, ..Default::default() });
        let turned = at([t, l, b, r], 90.0);
        assert!(apart(&turned, &at([r, t, l, b], 0.0)) < 0.03, "{shape:?}: the top width is on the left");
        assert!(apart(&turned, &at([t, l, b, r], 0.0)) > 0.2, "{shape:?}: which is another picture");
        assert!(apart(&at([20.0, 0.0, 0.0, 0.0], 0.0), &at([20.0, 0.0, 0.0, 0.0], 30.0)) > 0.2, "{shape:?}: so is a slanted one");
    }
    // Along the top side the fade is even at 0 degrees and runs off at 30.
    let slant = |angle| {
        let img = faded(shapes::rectangle(wide), DirectionalFeather { widths: [20.0, 0.0, 0.0, 0.0], angle, ..Default::default() });
        ink(&img, 45, 55) - ink(&img, 30, 55)
    };
    assert!(slant(0.0).abs() < 0.02 && slant(30.0) > 0.2, "{} and {}", slant(0.0), slant(30.0));
}

/// A Stroke level's feathers fade the stroke's band from its own two edges; its middle, on the frame's path, stays.
#[test]
fn a_stroke_levels_feathers_fade_the_strokes_edges() {
    let mut d = doc();
    let mut it = item(&mut d, shapes::rectangle(Rect::new(40.0, 40.0, 120.0, 120.0)));
    it.fill = Fill::none();
    it.stroke = designcraft_doc::Stroke { swatch: "[Black]".into(), weight: 16.0, ..Default::default() };
    it.levels.stroke.effects.feather = 6.0;
    let id = add(&mut d, it);
    // The band at the left runs from x = 32 to 48.
    let img = draw(&d);
    let (outer, middle, inner) = (ink(&img, 32, 80), ink(&img, 40, 80), ink(&img, 47, 80));
    assert!(middle > 0.9 && outer < 0.4 && inner < 0.4, "{outer}, {middle}, {inner}");
    // A directional feather starts at the band's outer edge, not at the path.
    let e = &mut d.item_mut(id).unwrap().levels.stroke.effects;
    e.feather = 0.0;
    e.directional_feather = DirectionalFeather { on: true, widths: [0.0, 8.0, 0.0, 0.0], ..Default::default() };
    let img = draw(&d);
    let (outer, path) = (ink(&img, 33, 80), ink(&img, 41, 80));
    assert!(outer < 0.4 && path > 0.9, "{outer}, {path}");
}

/// A Text level's directional feather starts at the first glyph, however far from the frame's side that is.
#[test]
fn a_text_levels_directional_feather_starts_at_its_ink() {
    let text = |feather: bool| {
        let mut d = doc();
        let lid = d.default_layer();
        // The frame begins 100 pt left of the page and the text 110 pt into it.
        let frame = Rect::new(-100.0, 40.0, 150.0, 120.0);
        let (fid, sid) = d.add_text_frame(SpreadRef::Doc(0), frame, lid, "HHHH", ParaFormat::default()).unwrap();
        let st = d.story_mut(sid).unwrap();
        st.format_chars(0..4, |f| f.over.size = Some(40.0));
        st.paras[0].para.left_indent = Some(110.0);
        if feather {
            d.item_mut(fid).unwrap().levels.text.effects.directional_feather =
                DirectionalFeather { on: true, widths: [0.0, 40.0, 0.0, 0.0], ..Default::default() };
        }
        draw(&d)
    };
    let (plain, feathered) = (text(false), text(true));
    let column = |img: &Rendered, x: u32| (0..SIZE).map(|y| ink(img, x, y)).sum::<f64>();
    let inked: Vec<u32> = (0..SIZE).filter(|x| column(&plain, *x) > 2.0).collect();
    let (first, last) = (inked[0], *inked.last().unwrap());
    assert!(last - first > 60, "the text is wider than the fade: {first} to {last}");
    assert!(column(&feathered, first + 2) < 0.3 * column(&plain, first + 2), "the first glyph fades");
    assert!(column(&feathered, last - 2) > 0.95 * column(&plain, last - 2), "the last one is whole");
}

fn group(d: &mut Document, items: Vec<Item>) -> Item {
    let mut g = Item::new(ItemId(d.alloc()), d.default_layer(), Shape::Group, PathData::default());
    g.content = Content::Group { items: items.into_iter().map(std::sync::Arc::new).collect() };
    g
}

/// A group fades as the one shape its objects paint together: from its outer edge, not along the seam inside it, and
/// half as opaque an object is still part of the shape.
#[test]
fn a_groups_feathers_fade_the_shape_its_objects_make() {
    let mut d = doc();
    let left = item(&mut d, shapes::rectangle(Rect::new(20.0, 30.0, 90.0, 130.0)));
    let mut right = item(&mut d, shapes::rectangle(Rect::new(80.0, 30.0, 140.0, 130.0)));
    right.opacity = 0.5;
    let g = group(&mut d, vec![left, right]);
    let id = add(&mut d, g);
    let plain = draw(&d);
    d.item_mut(id).unwrap().effects.feather = 16.0;
    let basic = draw(&d);
    for x in [70, 82, 88, 92, 110] {
        assert!((ink(&basic, x, 80) - ink(&plain, x, 80)).abs() < 0.03, "x = {x}: no edge inside the group");
    }
    assert!(ink(&basic, 21, 80) < 0.3 && ink(&basic, 138, 80) < 0.15 && ink(&basic, 60, 31) < 0.3, "the outer edge fades");

    let e = &mut d.item_mut(id).unwrap().effects;
    e.feather = 0.0;
    e.directional_feather = DirectionalFeather { on: true, widths: [40.0, 0.0, 0.0, 0.0], ..Default::default() };
    let top = draw(&d);
    let (start, mid, past) = (ink(&top, 50, 32), ink(&top, 50, 50), ink(&top, 50, 80));
    assert!(start < 0.15 && (0.3..0.7).contains(&mid) && past > 0.95, "{start}, {mid}, {past}");
}

/// A shadow that honors other effects is cast by the group as its feathers leave it, each kind of them.
#[test]
fn a_groups_shadow_honors_all_its_feathers() {
    let shadow = |honors_effects: bool, basic: f64, left: f64| {
        let mut d = doc();
        let it = item(&mut d, shapes::rectangle(Rect::new(40.0, 10.0, 120.0, 60.0)));
        let mut g = group(&mut d, vec![it]);
        g.effects.feather = basic;
        g.effects.directional_feather = DirectionalFeather { on: true, widths: [0.0, left, 0.0, 0.0], ..Default::default() };
        // Straight below the group, at y = 85 to 135.
        g.effects.drop_shadow = designcraft_doc::DropShadow {
            on: true,
            color: "[Black]".into(),
            opacity: 1.0,
            angle: 90.0,
            distance: 75.0,
            size: 0.0,
            honors_effects,
            ..Default::default()
        };
        add(&mut d, g);
        draw(&d)
    };
    for (name, basic, left) in [("basic", 20.0, 0.0), ("directional", 0.0, 30.0)] {
        let (whole, faded) = (shadow(false, basic, left), shadow(true, basic, left));
        assert!(ink(&whole, 42, 110) > 0.9 && ink(&faded, 42, 110) < 0.3, "{name}: {} and {}", ink(&whole, 42, 110), ink(&faded, 42, 110));
        assert!(ink(&faded, 90, 110) > 0.9, "{name}: past the fade the shadow is whole");
    }
}

/// Feathered groups inside each other: each needs the shape of all within it, which must not draw that again for every
/// group on the way down. Were it to, this would not end.
#[test]
fn feathers_on_deeply_nested_groups_are_drawn() {
    let mut d = doc();
    let mut it = item(&mut d, shapes::rectangle(SQUARE));
    for _ in 0..30 {
        it = group(&mut d, vec![it]);
        it.effects.feather = 1.0;
    }
    add(&mut d, it);
    let img = draw(&d);
    assert!(ink(&img, 80, 80) > 0.9 && ink(&img, 20, 80) < 0.3);
}

/// A gradient feather goes through all its stops, at their places, and a hard step stays hard.
#[test]
fn a_gradient_feather_goes_through_its_stops() {
    let mut d = doc();
    let mut it = item(&mut d, shapes::rectangle(Rect::new(0.0, 0.0, 160.0, 160.0)));
    let stop = |location, opacity| FeatherStop { location, opacity, midpoint: 0.5 };
    let gf = &mut it.effects.gradient_feather;
    gf.on = true;
    gf.set_stops(vec![stop(0.25, 1.0), stop(0.5, 0.0), stop(0.75, 0.6), stop(0.75, 0.2)]);
    add(&mut d, it);
    let img = draw(&d);
    for (x, want) in [(10, 1.0), (60, 0.5), (80, 0.0), (100, 0.3), (118, 0.57), (122, 0.2), (150, 0.2)] {
        assert!((ink(&img, x, 80) - want).abs() < 0.06, "x = {x}: {}, not {want}", ink(&img, x, 80));
    }
}

/// The tip of a mitred corner reaches much farther past the path than the stroke's weight. A fade from the painted edge
/// starts there, on an object, on its Stroke level and in a group.
#[test]
fn a_contour_fade_starts_at_the_tip_of_a_mitred_corner() {
    let corners = [(80.0, 70.0), (103.0, 150.0), (57.0, 150.0)];
    let fade = DirectionalFeather { on: true, widths: [30.0, 0.0, 0.0, 0.0], shape: DirectionalShape::LeadingEdges, ..Default::default() };
    let at = |level: Option<&str>| {
        let mut d = doc();
        let mut it = item(&mut d, PathData::single(SubPath::polyline(&corners.map(|(x, y)| Point::new(x, y)), true)));
        it.stroke = designcraft_doc::Stroke { swatch: "[Black]".into(), weight: 20.0, ..Default::default() };
        match level {
            Some("object") => it.effects.directional_feather = fade.clone(),
            Some("stroke") => it.levels.stroke.effects.directional_feather = fade.clone(),
            Some(_) => {
                it = group(&mut d, vec![it]);
                it.effects.directional_feather = fade.clone();
            }
            None => {}
        }
        add(&mut d, it);
        draw(&d)
    };
    let plain = at(None);
    let tip = (0..SIZE).find(|y| ink(&plain, 80, *y) > 0.9).unwrap();
    assert!(tip < 45, "the tip is far from the path's corner at y = 70: {tip}");
    for level in ["object", "stroke", "group"] {
        let img = at(Some(level));
        let (near, far) = (ink(&img, 80, tip + 5), ink(&img, 80, tip + 45));
        assert!(near < 0.4 && far > 0.9, "{level}: {near} is left 5 pt below the tip, {far} 45 pt below");
    }
}

/// An unfilled text frame paints its glyphs, wherever a baseline shift or a path puts them: the fade starts at the top
/// of the ink, above the frame too.
#[test]
fn a_contour_fade_starts_at_text_outside_its_frame() {
    let row = |img: &Rendered, y: u32| (0..SIZE).map(|x| ink(img, x, y)).sum::<f64>();
    let cases = [("in the frame", 0.0, false), ("partly above it", 30.0, false), ("above it", 50.0, false), ("on a path", 0.0, true)];
    for (name, shift, on_path) in cases {
        let text = |feather: bool| {
            let mut d = doc();
            let lid = d.default_layer();
            let frame = Rect::new(10.0, 80.0, 155.0, 155.0);
            let (fid, sid) = d.add_text_frame(SpreadRef::Doc(0), frame, lid, "HHHH", ParaFormat::default()).unwrap();
            d.story_mut(sid).unwrap().format_chars(0..4, |f| {
                f.over.size = Some(40.0);
                f.over.baseline_shift = Some(shift);
            });
            let it = d.item_mut(fid).unwrap();
            if on_path {
                it.path = PathData::single(SubPath::polyline(&[Point::new(10.0, 120.0), Point::new(155.0, 120.0)], false));
                let Content::Text(tf) = &mut it.content else { panic!("a text frame") };
                tf.options.path = Some(Default::default());
            }
            if feather {
                it.effects.directional_feather =
                    DirectionalFeather { on: true, widths: [40.0, 0.0, 0.0, 0.0], shape: DirectionalShape::LeadingEdges, ..Default::default() };
            }
            draw(&d)
        };
        let (plain, faded) = (text(false), text(true));
        let top = (0..SIZE).find(|y| row(&plain, *y) > 10.0).unwrap_or_else(|| panic!("{name}: no text"));
        let left = row(&faded, top + 4) / row(&plain, top + 4);
        assert!(left < 0.35, "{name}: {left} is left 4 pt below the ink's top at y = {top}");
    }
}

/// A group's basic feather is the same picture whether the view ends at a point or goes on past it, however unevenly
/// the group is stretched.
#[test]
fn a_groups_feather_does_not_change_at_the_views_edge() {
    for (name, sx, sy) in [("even", 1.0, 1.0), ("flat", 1.0, 0.2), ("tall", 4.0, 1.0)] {
        let mut d = doc();
        let it = item(&mut d, shapes::rectangle(Rect::new(20.0 / sx, 20.0 / sy, 140.0 / sx, 140.0 / sy)));
        let mut g = group(&mut d, vec![it]);
        g.xf = Affine::scale_non_uniform(sx, sy);
        g.effects.feather = 40.0;
        g.effects.feather_options.corners = designcraft_doc::FeatherCorners::Rounded;
        add(&mut d, g);
        for (x, y) in [(0.0, 80.0), (80.0, 0.0)] {
            let (whole, cut) = (draw(&d), draw_in(&d, Affine::translate((-x, -y)), 0));
            // A pixel inside the cut view's edge, in the middle of its side.
            let at = if x > 0.0 { (1, 80) } else { (80, 1) };
            let (a, b) = (ink(&whole, at.0 + x as u32, at.1 + y as u32), ink(&cut, at.0, at.1));
            assert!((a - b).abs() < 0.03, "{name}, cut at {x}, {y}: {b}, not {a}");
        }
    }
}
