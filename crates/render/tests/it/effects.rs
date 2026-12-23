//! Golden images for the soft object effects (drop shadow, outer glow, inner shadow, feather),
//! plus property checks and a multithreaded == single-threaded check.
//!
//! Goldens live in `tests/golden/*.png` and are compared with a tolerance (antialiasing and blur
//! rounding may differ by a few levels between SIMD levels). Regenerate them after an intended
//! change with `DESIGNCRAFT_BLESS=1 cargo test -p designcraft-render --test it effects::`.

use designcraft_compose::Cache;
use designcraft_doc::build::NewDocument;
use designcraft_doc::{Document, Fill, Item, ItemId, ParaFormat, Shape, SpreadRef};
use designcraft_geom::{Affine, Rect, Vec2, shapes};
use designcraft_render::{Placed, RenderOptions, Rendered, Renderer};

const SIZE: u32 = 160;

fn doc() -> Document {
    Document::new(&NewDocument { width: 160.0, height: 160.0, facing_pages: false, ..Default::default() })
}

fn rect_item(d: &mut Document, r: Rect, swatch: &str) -> ItemId {
    let id = ItemId(d.alloc());
    let lid = d.default_layer();
    let mut it = Item::new(id, lid, Shape::Rectangle, shapes::rectangle(r));
    it.fill = Fill::swatch(swatch);
    d.insert_item(SpreadRef::Doc(0), it, None).unwrap();
    id
}

fn render_with(d: &Document, threads: u16) -> Rendered {
    let mut r = Renderer::new();
    r.threads = threads;
    let opts = RenderOptions { background: Some([255, 255, 255, 255]), ..Default::default() };
    r.render(d, &Cache::new(), &[Placed { spread: SpreadRef::Doc(0), xf: Affine::translate(Vec2::ZERO) }], (SIZE, SIZE), Affine::IDENTITY, &opts)
}

fn render(d: &Document) -> Rendered {
    render_with(d, 0)
}

fn lum(p: [u8; 4]) -> u32 {
    p[0] as u32 + p[1] as u32 + p[2] as u32
}

const WHITE: u32 = 765;

/// Tolerant comparison with `tests/golden/{name}.png` (written when missing or when blessing).
fn golden(name: &str, img: &Rendered) {
    let path = format!("{}/tests/golden/{name}.png", env!("CARGO_MANIFEST_DIR"));
    let bless = std::env::var_os("DESIGNCRAFT_BLESS").is_some();
    let Ok(bytes) = std::fs::read(&path).map_err(|_| ()).and_then(|b| if bless { Err(()) } else { Ok(b) }) else {
        std::fs::create_dir_all(format!("{}/tests/golden", env!("CARGO_MANIFEST_DIR"))).unwrap();
        std::fs::write(&path, img.to_png()).unwrap();
        eprintln!("wrote golden {path}");
        return;
    };
    let want = image::load_from_memory(&bytes).unwrap().to_rgba8();
    assert_eq!((want.width(), want.height()), (img.width, img.height), "{name}: size");
    let got = img.to_straight();
    let (mut bad, mut sum, mut worst) = (0usize, 0u64, 0u8);
    for (a, b) in got.as_chunks::<4>().0.iter().zip(want.as_raw().as_chunks::<4>().0) {
        let d = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max().unwrap();
        sum += d as u64;
        worst = worst.max(d);
        if d > 8 {
            bad += 1;
        }
    }
    let n = (img.width * img.height) as usize;
    let mean = sum as f64 / n as f64;
    if bad * 200 > n || mean > 1.0 {
        let out = std::env::temp_dir().join(format!("designcraft-golden-{name}.png"));
        let _ = std::fs::write(&out, img.to_png());
        panic!("{name}: {bad} pixels differ by > 8 (worst {worst}, mean {mean:.2}); got {}", out.display());
    }
}

fn shadow_doc(spread: f64) -> Document {
    let mut d = doc();
    let id = rect_item(&mut d, Rect::new(30.0, 30.0, 100.0, 100.0), "C=100 M=0 Y=0 K=0");
    let ds = &mut d.item_mut(id).unwrap().effects.drop_shadow;
    ds.on = true;
    ds.distance = 12.0;
    ds.angle = 135.0;
    ds.size = 10.0;
    ds.spread = spread;
    ds.opacity = 0.8;
    d
}

#[test]
fn drop_shadow_is_soft_offset_and_under_the_object() {
    let img = render(&shadow_doc(0.0));
    golden("drop-shadow", &img);
    // The object is unchanged on top.
    let c = img.pixel(60, 60);
    assert!(c[0] < 60 && c[2] > 200, "object on top: {c:?}");
    // Below-right is shadowed, above-left is not.
    assert!(lum(img.pixel(104, 70)) < 500, "shadow below-right: {:?}", img.pixel(104, 70));
    assert_eq!(lum(img.pixel(22, 22)), WHITE);
    // Soft: the shadow fades out gradually past its hard edge (100 + 8.5 offset).
    let row: Vec<u32> = (104..130).map(|x| lum(img.pixel(x, 80))).collect();
    let mid = row.iter().filter(|&&v| v > 60 && v < 700).count();
    assert!(mid >= 6, "gradual falloff: {row:?}");
    assert!(row.windows(2).all(|w| w[1] + 2 >= w[0]), "monotonic: {row:?}");
}

#[test]
fn drop_shadow_spread_hardens_and_grows() {
    let soft = render(&shadow_doc(0.0));
    let hard = render(&shadow_doc(100.0));
    golden("drop-shadow-spread", &hard);
    // Full spread: no blur, the silhouette grows by `size` → solid well past the offset edge.
    let x = 100 + 8 + 6;
    assert!(lum(hard.pixel(x, 80)) < lum(soft.pixel(x, 80)), "spread grows the shadow");
    assert_eq!(lum(hard.pixel(126, 80)), WHITE, "hard edge");
}

#[test]
fn drop_shadow_of_text_follows_the_glyphs() {
    let mut d = doc();
    let lid = d.default_layer();
    let (fid, sid) = d.add_text_frame(SpreadRef::Doc(0), Rect::new(10.0, 10.0, 150.0, 150.0), lid, "Shadow", ParaFormat::default()).unwrap();
    d.story_mut(sid).unwrap().format_chars(0..6, |f| f.over.size = Some(40.0));
    let ds = &mut d.item_mut(fid).unwrap().effects.drop_shadow;
    ds.on = true;
    ds.angle = 135.0;
    ds.distance = 4.0;
    ds.size = 3.0;
    let img = render(&d);
    golden("drop-shadow-text", &img);
    // No frame-shaped shadow: the bottom-right of the (unfilled) frame is clear.
    assert_eq!(lum(img.pixel(140, 140)), WHITE);
}

#[test]
fn outer_glow_surrounds_the_object() {
    let mut d = doc();
    let id = rect_item(&mut d, Rect::new(50.0, 50.0, 110.0, 110.0), "[Black]");
    let g = &mut d.item_mut(id).unwrap().effects.outer_glow;
    g.on = true;
    g.size = 12.0;
    g.color = "C=0 M=100 Y=0 K=0".into();
    g.opacity = 1.0;
    // Normal, so the glow shows on the white page (screened, magenta on white is white).
    g.mode = designcraft_color::BlendMode::Normal;
    let img = render(&d);
    golden("outer-glow", &img);
    for (x, y) in [(46, 80), (114, 80), (80, 46), (80, 114)] {
        let p = img.pixel(x, y);
        assert!(p[1] < 200 && p[0] > p[1] + 40, "magenta glow at {x},{y}: {p:?}");
    }
    assert_eq!(lum(img.pixel(10, 10)), WHITE);
}

/// An effect's blend mode works on what's behind it: a glow screened onto a dark backdrop
/// lightens it in the glow's colour, where Normal paints the glow's colour over it.
#[test]
fn outer_glow_blends_with_its_mode() {
    let glow = |mode| {
        let mut d = doc();
        rect_item(&mut d, Rect::new(0.0, 0.0, 160.0, 160.0), "C=100 M=90 Y=10 K=0");
        let id = rect_item(&mut d, Rect::new(50.0, 50.0, 110.0, 110.0), "[Black]");
        let g = &mut d.item_mut(id).unwrap().effects.outer_glow;
        g.on = true;
        g.size = 12.0;
        g.color = "C=0 M=0 Y=100 K=0".into();
        g.opacity = 1.0;
        g.mode = mode;
        render(&d)
    };
    let screen = glow(designcraft_color::BlendMode::Screen);
    let normal = glow(designcraft_color::BlendMode::Normal);
    let backdrop = screen.pixel(10, 10);
    let (s, n) = (screen.pixel(46, 80), normal.pixel(46, 80));
    // Screen only lightens: every channel at least the backdrop's, and the navy shows through
    // (blue stays high), where Normal paints yellow (blue drops).
    assert!(s.iter().zip(backdrop).take(3).all(|(a, b)| *a + 2 >= b), "screen lightens: {s:?} over {backdrop:?}");
    assert!(s[2] > n[2] + 25, "screen keeps the backdrop's blue: {s:?} vs normal {n:?}");
}

/// A screened glow over blank paper shows in its colour: it blends with the objects below, and
/// the paper is not one of them.
#[test]
fn screened_outer_glow_shows_on_blank_paper() {
    let mut d = doc();
    let id = rect_item(&mut d, Rect::new(50.0, 50.0, 110.0, 110.0), "[Black]");
    let g = &mut d.item_mut(id).unwrap().effects.outer_glow;
    g.on = true;
    g.size = 12.0;
    g.color = "C=0 M=0 Y=100 K=0".into();
    g.opacity = 1.0;
    g.mode = designcraft_color::BlendMode::Screen;
    let img = render(&d);
    let p = img.pixel(46, 80);
    assert!(p[2] < 200 && p[0] > p[2] + 40, "yellow glow beside the item: {p:?}");
}

#[test]
fn inner_shadow_darkens_inside_the_lit_edge() {
    let mut d = doc();
    let id = rect_item(&mut d, Rect::new(30.0, 30.0, 130.0, 130.0), "C=0 M=0 Y=100 K=0");
    let s = &mut d.item_mut(id).unwrap().effects.inner_shadow;
    s.on = true;
    s.angle = 135.0;
    s.distance = 8.0;
    s.size = 8.0;
    s.opacity = 1.0;
    let img = render(&d);
    golden("inner-shadow", &img);
    // Light from the top-left: the shadow sits inside the top-left edges.
    assert!(lum(img.pixel(33, 80)) + 100 < lum(img.pixel(126, 80)), "{:?} vs {:?}", img.pixel(33, 80), img.pixel(126, 80));
    assert!(lum(img.pixel(80, 33)) + 100 < lum(img.pixel(80, 126)));
    // Nothing outside the shape.
    assert_eq!(lum(img.pixel(26, 80)), WHITE);
}

#[test]
fn feather_fades_the_edge_inward() {
    let mut d = doc();
    let id = rect_item(&mut d, Rect::new(30.0, 30.0, 130.0, 130.0), "[Black]");
    d.item_mut(id).unwrap().effects.feather = 16.0;
    let img = render(&d);
    golden("feather", &img);
    d.item_mut(id).unwrap().effects.feather = 0.0;
    let solid = lum(render(&d).pixel(80, 80));
    let edge = lum(img.pixel(30, 80));
    let mid = lum(img.pixel(38, 80));
    let inside = lum(img.pixel(80, 80));
    assert!(edge > 600, "nearly transparent at the path: {edge}");
    assert!(mid > solid + 60 && mid < 650, "half way: {mid}");
    assert!(inside <= solid + 6, "solid inside: {inside} vs {solid}");
    assert_eq!(lum(img.pixel(27, 80)), WHITE, "nothing outside");
}

/// The canvas draws a shadow offscreen, cut to what the object paints: the long tip of a mitred corner is part of it.
#[test]
fn a_shadow_has_the_tips_of_mitred_corners_on_the_canvas_too() {
    let mut d = doc();
    let id = rect_item(&mut d, Rect::new(10.0, 10.0, 20.0, 20.0), "[Black]");
    let it = d.item_mut(id).unwrap();
    let corners = [(45.0, 70.0), (68.0, 150.0), (22.0, 150.0)].map(|(x, y)| designcraft_geom::Point::new(x, y));
    it.path = designcraft_geom::PathData::single(designcraft_geom::SubPath::polyline(&corners, true));
    it.stroke = designcraft_doc::Stroke { swatch: "[Black]".into(), weight: 20.0, ..Default::default() };
    let ds = &mut it.effects.drop_shadow;
    (ds.on, ds.color, ds.opacity, ds.angle, ds.distance, ds.size) = (true, "[Black]".into(), 1.0, 180.0, 70.0, 0.0);
    // The tip lies some 36 pt above the corner, its shadow 70 pt to the right of it.
    for threads in [0, 2] {
        let img = render_with(&d, threads);
        assert!(lum(img.pixel(45, 42)) < 300 && lum(img.pixel(115, 42)) < 300, "{threads} threads: {:?}", img.pixel(115, 42));
    }
}

#[test]
fn shadow_of_an_object_outside_the_view_still_reaches_it() {
    let mut d = doc();
    let id = rect_item(&mut d, Rect::new(-60.0, 40.0, -2.0, 120.0), "[Paper]");
    let ds = &mut d.item_mut(id).unwrap().effects.drop_shadow;
    ds.on = true;
    ds.angle = 180.0;
    ds.distance = 20.0;
    ds.size = 2.0;
    ds.opacity = 1.0;
    let img = render(&d);
    assert!(lum(img.pixel(8, 80)) < 200, "{:?}", img.pixel(8, 80));
}

/// Points 70..90 of the page at 8 px a point (400% on a 2x screen), where a wide blur is drawn
/// offscreen at a lower resolution.
fn render_zoomed(d: &Document) -> Rendered {
    let mut r = Renderer::new();
    let opts = RenderOptions { background: Some([255, 255, 255, 255]), ..Default::default() };
    let view = Affine::scale(8.0) * Affine::translate(Vec2::new(-70.0, -70.0));
    r.render(d, &Cache::new(), &[Placed { spread: SpreadRef::Doc(0), xf: Affine::translate(Vec2::ZERO) }], (SIZE, SIZE), view, &opts)
}

#[test]
fn a_wide_feather_keeps_the_object_sharp_at_high_zoom() {
    let mut d = doc();
    // A huge yellow frame holding a small black square (pt 78..82, px 64..96 when zoomed).
    let id = rect_item(&mut d, Rect::new(-5000.0, -5000.0, 5160.0, 5160.0), "C=0 M=0 Y=100 K=0");
    let kid = Item {
        fill: Fill::swatch("[Black]"),
        ..Item::new(ItemId(d.alloc()), d.default_layer(), Shape::Rectangle, shapes::rectangle(Rect::new(78.0, 78.0, 82.0, 82.0)))
    };
    d.item_mut(id).unwrap().content = designcraft_doc::Content::Group { items: vec![std::sync::Arc::new(kid)] };
    let plain = render_zoomed(&d);
    // 3σ of a 1,000 pt feather is 6,000 px here, so its mask is drawn at about 1/6 resolution.
    d.item_mut(id).unwrap().effects.feather = 1000.0;
    let img = render_zoomed(&d);
    let worst = plain.pixels.iter().zip(&img.pixels).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(worst <= 4, "the inside of a feathered object matches the object: max channel difference {worst}");
}

#[test]
fn a_wide_inner_effect_stays_inside_the_shape_at_high_zoom() {
    let mut d = doc();
    // A black backdrop shows a screened glow; white paper shows a shadow.
    let backdrop = rect_item(&mut d, Rect::new(0.0, 0.0, 160.0, 160.0), "[Black]");
    // The shape's right edge is at pt 80, px 80 when zoomed.
    let id = rect_item(&mut d, Rect::new(-2000.0, -2000.0, 80.0, 2160.0), "C=100 M=0 Y=0 K=0");
    for glow in [false, true] {
        d.item_mut(backdrop).unwrap().fill = Fill::swatch(if glow { "[Black]" } else { "[None]" });
        let plain = render_zoomed(&d);
        let e = &mut d.item_mut(id).unwrap().effects;
        // 3σ is 24,000 px, so the effect is drawn at about 1/23 resolution.
        if glow {
            e.inner_glow.on = true;
            e.inner_glow.size = 2000.0;
            e.inner_glow.opacity = 1.0;
        } else {
            e.inner_shadow.on = true;
            e.inner_shadow.color = "[Black]".into();
            e.inner_shadow.distance = 0.0;
            e.inner_shadow.size = 2000.0;
            e.inner_shadow.opacity = 1.0;
        }
        let img = render_zoomed(&d);
        assert_ne!(lum(img.pixel(78, 80)), lum(plain.pixel(78, 80)), "glow {glow}: the effect shows inside the edge");
        for x in 81..110 {
            assert_eq!(lum(img.pixel(x, 80)), lum(plain.pixel(x, 80)), "glow {glow}: nothing outside the edge at x {x}");
        }
        let e = &mut d.item_mut(id).unwrap().effects;
        e.inner_glow.on = false;
        e.inner_shadow.on = false;
    }
}

/// Multithreaded contexts draw effects offscreen; the result must match single-threaded.
#[test]
fn multithreaded_effects_match_single_threaded() {
    let mut docs = vec![shadow_doc(0.0), shadow_doc(40.0)];
    let mut d = doc();
    rect_item(&mut d, Rect::new(0.0, 0.0, 160.0, 160.0), "C=0 M=30 Y=60 K=0");
    let id = rect_item(&mut d, Rect::new(30.0, 30.0, 130.0, 130.0), "C=100 M=0 Y=0 K=0");
    {
        let it = d.item_mut(id).unwrap();
        it.effects.feather = 10.0;
        it.effects.inner_shadow.on = true;
        it.effects.outer_glow.on = true;
        it.effects.drop_shadow.on = true;
        it.opacity = 0.8;
    }
    docs.push(d.clone());
    {
        let e = &mut d.item_mut(id).unwrap().effects;
        (e.drop_shadow.knockout, e.drop_shadow.honors_effects) = (true, true);
        (e.bevel.on, e.bevel.style) = (true, designcraft_doc::BevelStyle::OuterBevel);
        for noise in [&mut e.drop_shadow.noise, &mut e.outer_glow.noise, &mut e.inner_shadow.noise, &mut e.feather_options.noise] {
            *noise = 50.0;
        }
    }
    docs.push(d);
    for (i, d) in docs.iter().enumerate() {
        let a = render_with(d, 0);
        let b = render_with(d, 3);
        let off = |by: u8| a.pixels.iter().zip(&b.pixels).filter(|(x, y)| x.abs_diff(**y) > by).count();
        // Every layer drawn offscreen rounds to 8 bits once more. With all effects at once a few channels add that up
        // to 5; a shifted effect or other grain would be far off in many.
        let limit = if i == 3 { 6 } else { 4 };
        assert_eq!(off(limit), 0, "case {i}: channels off by more than {limit}");
        assert!(off(3) * 1000 < a.pixels.len(), "case {i}: {} channels of {} off by more than 3", off(3), a.pixels.len());
    }
}

/// A frame (30..130) holding a pasted-in black square that overhangs it (Edit › Paste Into).
fn pasted_into(d: &mut Document) -> ItemId {
    let id = rect_item(d, Rect::new(30.0, 30.0, 130.0, 130.0), "[None]");
    let kid = Item {
        fill: Fill::swatch("[Black]"),
        ..Item::new(ItemId(d.alloc()), d.default_layer(), Shape::Rectangle, shapes::rectangle(Rect::new(0.0, 0.0, 160.0, 160.0)))
    };
    d.item_mut(id).unwrap().content = designcraft_doc::Content::Group { items: vec![std::sync::Arc::new(kid)] };
    assert!(d.item(id).unwrap().has_nested_items());
    id
}

#[test]
fn effects_apply_to_a_frame_with_pasted_in_items() {
    let mut d = doc();
    let id = pasted_into(&mut d);
    let plain = render(&d);
    let black = lum(plain.pixel(80, 80));
    assert!(black < 200 && lum(plain.pixel(31, 80)) <= black + 6, "the content fills the frame: {:?} {:?}", plain.pixel(31, 80), plain.pixel(80, 80));
    assert_eq!(lum(plain.pixel(27, 80)), WHITE, "clipped by the frame");
    // Basic Feather fades the frame's edge, content and all.
    d.item_mut(id).unwrap().effects.feather = 16.0;
    let img = render(&d);
    assert!(lum(img.pixel(30, 80)) > 600, "nearly transparent at the path: {:?}", img.pixel(30, 80));
    assert!(lum(img.pixel(80, 80)) <= black + 6, "solid inside");
    assert_eq!(lum(img.pixel(27, 80)), WHITE, "still clipped");
    // Inner Glow: white screened in from the edges.
    d.item_mut(id).unwrap().effects.feather = 0.0;
    let g = &mut d.item_mut(id).unwrap().effects.inner_glow;
    g.on = true;
    g.size = 12.0;
    g.opacity = 1.0;
    let img = render(&d);
    assert!(lum(img.pixel(32, 80)) > black + 150, "lit at the edge: {:?}", img.pixel(32, 80));
    assert!(lum(img.pixel(80, 80)) <= black + 6, "dark in the middle");
    // Drop shadow: cast by the content's silhouette, outside the frame.
    d.item_mut(id).unwrap().effects.inner_glow.on = false;
    let ds = &mut d.item_mut(id).unwrap().effects.drop_shadow;
    ds.on = true;
    ds.angle = 180.0;
    ds.global_light = false;
    ds.distance = 12.0;
    ds.size = 0.0;
    ds.opacity = 1.0;
    let img = render(&d);
    assert!(lum(img.pixel(136, 80)) < 300, "the shadow to the right: {:?}", img.pixel(136, 80));
}

#[test]
fn inner_glow_mode_and_technique() {
    let mut d = doc();
    let id = rect_item(&mut d, Rect::new(30.0, 30.0, 130.0, 130.0), "[Paper]");
    let g = &mut d.item_mut(id).unwrap().effects.inner_glow;
    g.on = true;
    g.color = "[Black]".into();
    g.opacity = 1.0;
    g.size = 20.0;
    // Screen (the default) can't darken white paper; Multiply can.
    let screen = render(&d);
    assert!(lum(screen.pixel(32, 80)) > 740, "{:?}", screen.pixel(32, 80));
    d.item_mut(id).unwrap().effects.inner_glow.mode = designcraft_color::BlendMode::Multiply;
    let soft = render(&d);
    assert!(lum(soft.pixel(32, 80)) + 150 < lum(screen.pixel(32, 80)), "a dark edge: {:?}", soft.pixel(32, 80));
    // Precise keeps the glow nearer the edge than Softer.
    d.item_mut(id).unwrap().effects.inner_glow.technique = designcraft_doc::GlowTechnique::Precise;
    let precise = render(&d);
    assert!(lum(precise.pixel(42, 80)) > lum(soft.pixel(42, 80)) + 30, "{:?} vs {:?}", precise.pixel(42, 80), soft.pixel(42, 80));
}

#[test]
fn feather_choke_and_corners() {
    let mut d = doc();
    let id = rect_item(&mut d, Rect::new(30.0, 30.0, 130.0, 130.0), "[Black]");
    d.item_mut(id).unwrap().effects.feather = 16.0;
    let diffused = render(&d);
    golden("feather", &diffused);
    // Choke: half the width stays opaque, so the fade is shorter.
    d.item_mut(id).unwrap().effects.feather_options.choke = 50.0;
    let choked = render(&d);
    assert!(lum(choked.pixel(38, 80)) + 60 < lum(diffused.pixel(38, 80)), "{:?} vs {:?}", choked.pixel(38, 80), diffused.pixel(38, 80));
    assert!(lum(choked.pixel(30, 80)) > 500, "still transparent at the path");
    // Sharp corners keep more of the corner than Rounded ones (past the fade, near the corner).
    d.item_mut(id).unwrap().effects.feather_options =
        designcraft_doc::FeatherOptions { choke: 0.0, corners: designcraft_doc::FeatherCorners::Sharp, ..Default::default() };
    let sharp = render(&d);
    d.item_mut(id).unwrap().effects.feather_options.corners = designcraft_doc::FeatherCorners::Rounded;
    let rounded = render(&d);
    assert!(lum(sharp.pixel(41, 41)) + 20 < lum(rounded.pixel(41, 41)), "{:?} vs {:?}", sharp.pixel(41, 41), rounded.pixel(41, 41));
}

/// A 160 × 160 pt frame without fill at (0, 0) holding a 16 × 16 px image, 10 pt a pixel, that
/// is transparent apart from a black square in its middle (pt 60..100).
fn transparent_image_frame(d: &mut Document) -> ItemId {
    let all = Rect::new(0.0, 0.0, 160.0, 160.0);
    image_frame(d, all, all, |x, y| if (6..10).contains(&x) && (6..10).contains(&y) { [0, 0, 0, 255] } else { [0, 0, 0, 0] })
}

/// A frame without fill holding a 16 × 16 px image that is stretched over `placed` (spread space) and has the colour
/// `pixel` gives for each column and row.
fn image_frame(d: &mut Document, frame: Rect, placed: Rect, pixel: impl Fn(usize, usize) -> [u8; 4]) -> ItemId {
    use image::ImageEncoder;
    let px: Vec<u8> = (0..16 * 16).flat_map(|i| pixel(i % 16, i / 16)).collect();
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(std::io::Cursor::new(&mut png)).write_image(&px, 16, 16, image::ExtendedColorType::Rgba8).unwrap();
    let aid = designcraft_doc::AssetId(d.alloc());
    d.assets.insert(
        aid,
        std::sync::Arc::new(designcraft_doc::Asset {
            page: 0,
            id: aid,
            name: "a".into(),
            mime: "image/png".into(),
            link: None,
            data: designcraft_doc::AssetData::embedded(png),
            pixels: Some((16, 16)),
            ..Default::default()
        }),
    );
    let id = rect_item(d, frame, "[None]");
    d.item_mut(id).unwrap().content = designcraft_doc::Content::Graphic(designcraft_doc::Graphic {
        transparency: Default::default(),
        layer_options: None,
        asset: aid,
        size: (placed.width(), placed.height()),
        xf: Affine::translate(placed.origin().to_vec2()),
        clip: None,
        auto_fit: Default::default(),
        fit_align: 4,
        crop: [0.0; 4],
        wrap: Default::default(),
        fill: Fill::none(),
        color: None,
    });
    id
}

/// A shadow with nothing but spread ends its size away from the object's edge, at 400 %, for an
/// edge on a pixel boundary and one inside a pixel.
#[test]
fn a_hard_spread_shadow_ends_its_size_from_the_edge() {
    for right in [30.0, 30.1] {
        let mut d = doc();
        let id = rect_item(&mut d, Rect::new(15.0, 5.0, right, 35.0), "C=100 M=0 Y=0 K=0");
        let ds = &mut d.item_mut(id).unwrap().effects.drop_shadow;
        (ds.on, ds.color, ds.opacity) = (true, "[Black]".into(), 1.0);
        (ds.distance, ds.size, ds.spread) = (0.0, 5.0, 100.0);
        for threads in [0, 3] {
            let mut r = Renderer::new();
            r.threads = threads;
            let opts = RenderOptions { background: Some([255, 255, 255, 255]), ..Default::default() };
            let placed = [Placed { spread: SpreadRef::Doc(0), xf: Affine::IDENTITY }];
            let img = r.render(&d, &Cache::new(), &placed, (SIZE, SIZE), Affine::scale(4.0), &opts);
            // The shadow's width right of the object, from how dark each pixel is.
            let full = f64::from(WHITE - lum(img.pixel(130, 80)));
            let covered: f64 = (124..SIZE).map(|x| f64::from(WHITE - lum(img.pixel(x, 80))) / full).sum();
            let ends = (124.0 + covered) / 4.0;
            assert!((ends - right - 5.0).abs() * 4.0 < 0.25, "{threads} threads: the shadow of an edge at {right} ends at {ends}");
        }
    }
}

/// Spread grows the shadow of what an image paints, not of its frame: the transparent rest of
/// the image casts nothing, in single- and multithreaded rendering alike.
#[test]
fn spread_grows_what_an_image_paints_not_its_frame() {
    let mut d = doc();
    let id = transparent_image_frame(&mut d);
    let ds = &mut d.item_mut(id).unwrap().effects.drop_shadow;
    ds.on = true;
    ds.color = "[Black]".into();
    ds.distance = 0.0;
    ds.size = 20.0;
    ds.spread = 100.0;
    ds.opacity = 1.0;
    for threads in [0, 3] {
        let img = render_with(&d, threads);
        assert!(lum(img.pixel(110, 80)) < 100, "{threads} threads: the square's shadow grows past it: {:?}", img.pixel(110, 80));
        for (x, y) in [(5, 80), (150, 80), (80, 5), (80, 155), (5, 5)] {
            assert_eq!(lum(img.pixel(x, y)), WHITE, "{threads} threads: no shadow along the frame at ({x}, {y})");
        }
    }
}

/// A group's drop shadow and outer glow are cast by its objects together, offset as set.
#[test]
fn a_groups_drop_shadow_is_cast_by_its_objects() {
    let mut d = doc();
    let lid = d.default_layer();
    let kid = |d: &mut Document, r: Rect| {
        std::sync::Arc::new(Item {
            fill: Fill::swatch("C=100 M=0 Y=0 K=0"),
            ..Item::new(ItemId(d.alloc()), lid, Shape::Rectangle, shapes::rectangle(r))
        })
    };
    let items = vec![kid(&mut d, Rect::new(20.0, 20.0, 60.0, 60.0)), kid(&mut d, Rect::new(90.0, 20.0, 130.0, 60.0))];
    let gid = ItemId(d.alloc());
    let mut g = Item::new(gid, lid, Shape::Group, shapes::rectangle(Rect::new(20.0, 20.0, 130.0, 60.0)));
    g.content = designcraft_doc::Content::Group { items };
    d.insert_item(SpreadRef::Doc(0), g, None).unwrap();
    let plain = render(&d);
    let ds = &mut d.item_mut(gid).unwrap().effects.drop_shadow;
    ds.on = true;
    ds.color = "[Black]".into();
    // Straight down by 40 pt, hard.
    ds.angle = 90.0;
    ds.distance = 40.0;
    ds.size = 0.0;
    ds.opacity = 1.0;
    for threads in [0, 3] {
        let img = render_with(&d, threads);
        assert_eq!(lum(plain.pixel(40, 80)), WHITE);
        assert!(lum(img.pixel(40, 80)) < 120, "{threads} threads: under the first object: {:?}", img.pixel(40, 80));
        assert!(lum(img.pixel(110, 80)) < 120, "{threads} threads: under the second object: {:?}", img.pixel(110, 80));
        assert_eq!(lum(img.pixel(75, 80)), WHITE, "{threads} threads: not between them");
        assert_eq!(img.pixel(40, 40), plain.pixel(40, 40), "{threads} threads: the objects stay on top");
    }
    let e = &mut d.item_mut(gid).unwrap().effects;
    e.drop_shadow.on = false;
    e.outer_glow = designcraft_doc::OuterGlow { on: true, color: "[Black]".into(), opacity: 1.0, size: 10.0, spread: 100.0, ..Default::default() };
    let img = render(&d);
    assert!(lum(img.pixel(65, 40)) < 120, "the glow surrounds the objects: {:?}", img.pixel(65, 40));
    assert_eq!(lum(img.pixel(75, 40)), WHITE, "and stops {} pt from them", 10);
}

/// A knockout group's shadow is cast by what the group paints: an object that knocks out the one
/// behind it takes that one's shadow away too.
#[test]
fn a_knockout_groups_shadow_follows_what_it_paints() {
    let mut d = doc();
    let lid = d.default_layer();
    let r = Rect::new(20.0, 20.0, 60.0, 60.0);
    let kid = |d: &mut Document, opacity: f32| {
        std::sync::Arc::new(Item {
            fill: Fill::swatch("C=100 M=0 Y=0 K=0"),
            opacity,
            ..Item::new(ItemId(d.alloc()), lid, Shape::Rectangle, shapes::rectangle(r))
        })
    };
    let items = vec![kid(&mut d, 1.0), kid(&mut d, 0.0)];
    let gid = ItemId(d.alloc());
    let mut g = Item::new(gid, lid, Shape::Group, shapes::rectangle(r));
    g.content = designcraft_doc::Content::Group { items };
    d.insert_item(SpreadRef::Doc(0), g, None).unwrap();
    let ds = &mut d.item_mut(gid).unwrap().effects.drop_shadow;
    ds.on = true;
    ds.color = "[Black]".into();
    ds.angle = 90.0;
    ds.distance = 40.0;
    // A size above 0 with a Spread above 0 is a growth, which takes the grown silhouette.
    ds.size = 4.0;
    ds.opacity = 1.0;
    let img = render(&d);
    assert!(lum(img.pixel(40, 80)) < 120, "a plain group casts its first object's shadow: {:?}", img.pixel(40, 80));
    d.item_mut(gid).unwrap().knockout = true;
    for spread in [0.0, 50.0] {
        d.item_mut(gid).unwrap().effects.drop_shadow.spread = spread;
        for threads in [0, 3] {
            let img = render_with(&d, threads);
            assert_eq!(lum(img.pixel(40, 40)), WHITE, "the group paints nothing");
            assert_eq!(lum(img.pixel(40, 80)), WHITE, "spread {spread}, {threads} threads: and casts no shadow: {:?}", img.pixel(40, 80));
        }
    }
}

/// Knockout acts between a group's objects only: an object knocking out what is behind it leaves
/// the group's own shadow there.
#[test]
fn a_knockout_groups_objects_leave_its_shadow_alone() {
    let mut d = doc();
    let lid = d.default_layer();
    let kid = |d: &mut Document, r: Rect, opacity: f32| {
        std::sync::Arc::new(Item {
            fill: Fill::swatch("C=100 M=0 Y=0 K=0"),
            opacity,
            ..Item::new(ItemId(d.alloc()), lid, Shape::Rectangle, shapes::rectangle(r))
        })
    };
    // The opaque object's shadow falls 40 pt down, on 20..60 × 60..100; the transparent one covers
    // its right half from 70 down.
    let items = vec![kid(&mut d, Rect::new(20.0, 20.0, 60.0, 60.0), 1.0), kid(&mut d, Rect::new(40.0, 70.0, 80.0, 110.0), 0.0)];
    let gid = ItemId(d.alloc());
    let mut g = Item::new(gid, lid, Shape::Group, shapes::rectangle(Rect::new(20.0, 20.0, 80.0, 110.0)));
    g.content = designcraft_doc::Content::Group { items };
    g.knockout = true;
    d.insert_item(SpreadRef::Doc(0), g, None).unwrap();
    for (size, spread) in [(0.0, 0.0), (4.0, 100.0)] {
        let ds = &mut d.item_mut(gid).unwrap().effects.drop_shadow;
        ds.on = true;
        ds.color = "[Black]".into();
        ds.angle = 90.0;
        ds.distance = 40.0;
        ds.size = size;
        ds.spread = spread;
        ds.opacity = 1.0;
        for threads in [0, 3] {
            let img = render_with(&d, threads);
            let at = |x, y| lum(img.pixel(x, y));
            assert!(at(30, 80) < 120, "size {size}, {threads} threads: the shadow beside the transparent object: {:?}", img.pixel(30, 80));
            assert!(at(50, 80) < 120, "size {size}, {threads} threads: the shadow under the transparent object stays: {:?}", img.pixel(50, 80));
            assert_eq!(at(75, 105), WHITE, "size {size}, {threads} threads: the transparent object paints nothing");
            assert_ne!(at(40, 40), WHITE, "the opaque object is drawn");
        }
    }
}

/// With Spread, the shadow keeps the ink a text frame's glyphs paint outside the frame: here
/// descenders below a frame whose first baseline sits on its bottom edge.
#[test]
fn spread_keeps_the_shadow_of_glyphs_overhanging_their_frame() {
    let text = |shadow: bool| {
        let mut d = doc();
        let lid = d.default_layer();
        let (fid, sid) = d.add_text_frame(SpreadRef::Doc(0), Rect::new(20.0, 20.0, 140.0, 40.0), lid, "gyp", ParaFormat::default()).unwrap();
        let it = d.item_mut(fid).unwrap();
        let tf = it.text_frame_mut().unwrap();
        tf.options.first_baseline = designcraft_doc::FirstBaseline::Fixed;
        tf.options.first_baseline_min = 20.0;
        if shadow {
            let ds = &mut it.effects.drop_shadow;
            ds.on = true;
            ds.color = "[Black]".into();
            ds.distance = 0.0;
            ds.size = 6.0;
            ds.spread = 100.0;
            ds.opacity = 1.0;
        }
        d.story_mut(sid).unwrap().format_chars(0..3, |f| {
            f.over.font_family = Some("Source Serif 4".into());
            f.over.size = Some(40.0);
        });
        d
    };
    let ink = |img: &Rendered, y: u32| (0..SIZE).any(|x| lum(img.pixel(x, y)) < 384);
    let plain = render(&text(false));
    let bottom = (0..SIZE).rev().find(|&y| ink(&plain, y)).expect("the glyphs are drawn");
    assert!(bottom > 45, "the descenders reach below the frame (40 pt): {bottom}");
    let d = text(true);
    for threads in [0, 3] {
        let img = render_with(&d, threads);
        assert!(ink(&img, bottom + 3), "{threads} threads: the shadow grows past the descenders");
    }
}

/// The Text level's inner glow follows the glyphs past their frame: descenders that hang far
/// below the frame's bottom edge get the glow on their edges too.
#[test]
fn a_text_level_inner_glow_reaches_glyphs_overhanging_their_frame() {
    let text = |glow: bool| {
        let mut d = doc();
        let lid = d.default_layer();
        let (fid, sid) = d.add_text_frame(SpreadRef::Doc(0), Rect::new(10.0, 60.0, 150.0, 80.0), lid, "gyp", ParaFormat::default()).unwrap();
        let it = d.item_mut(fid).unwrap();
        let tf = it.text_frame_mut().unwrap();
        tf.options.first_baseline = designcraft_doc::FirstBaseline::Fixed;
        tf.options.first_baseline_min = 20.0;
        let g = &mut it.levels.text.effects.inner_glow;
        g.on = glow;
        g.size = 2.0;
        g.opacity = 1.0;
        d.story_mut(sid).unwrap().format_chars(0..3, |f| {
            f.over.font_family = Some("Source Serif 4".into());
            f.over.size = Some(70.0);
        });
        d
    };
    let ink = |img: &Rendered, y: u32| (0..SIZE).any(|x| lum(img.pixel(x, y)) < 384);
    let plain = render(&text(false));
    // Well past the frame's bottom (80 pt) and the few points of slack round it.
    let far = 92;
    assert!(ink(&plain, far), "the descenders reach well below the frame");
    let d = text(true);
    for threads in [0, 3] {
        let img = render_with(&d, threads);
        let lit = (far..SIZE).any(|y| (0..SIZE).any(|x| lum(img.pixel(x, y)) > lum(plain.pixel(x, y)) + 60));
        assert!(lit, "{threads} threads: the inner glow lightens the overhanging descenders");
    }
}

/// A group of rectangles (spread space, cyan) on the first spread.
fn group_of(d: &mut Document, rects: &[Rect]) -> ItemId {
    let lid = d.default_layer();
    let items = rects
        .iter()
        .map(|r| {
            std::sync::Arc::new(Item {
                fill: Fill::swatch("C=100 M=0 Y=0 K=0"),
                ..Item::new(ItemId(d.alloc()), lid, Shape::Rectangle, shapes::rectangle(*r))
            })
        })
        .collect();
    let gid = ItemId(d.alloc());
    let bounds = rects.iter().fold(rects[0], |a, r| a.union(*r));
    let mut g = Item::new(gid, lid, Shape::Group, shapes::rectangle(bounds));
    g.content = designcraft_doc::Content::Group { items };
    d.insert_item(SpreadRef::Doc(0), g, None).unwrap();
    gid
}

/// With Spread, the blur of an object just outside the view reaches into it as it does without
/// Spread, in single- and multithreaded rendering alike.
#[test]
fn spread_shadow_of_an_object_outside_the_view_blurs_in() {
    let mut d = doc();
    let id = rect_item(&mut d, Rect::new(-60.0, 60.0, -20.0, 100.0), "[Black]");
    let ds = &mut d.item_mut(id).unwrap().effects.drop_shadow;
    ds.on = true;
    ds.color = "[Black]".into();
    ds.distance = 0.0;
    ds.size = 60.0;
    ds.opacity = 1.0;
    for threads in [0, 3] {
        d.item_mut(id).unwrap().effects.drop_shadow.spread = 0.0;
        let without = lum(render_with(&d, threads).pixel(0, 80));
        d.item_mut(id).unwrap().effects.drop_shadow.spread = 10.0;
        let with = lum(render_with(&d, threads).pixel(0, 80));
        assert!(without < WHITE - 50, "{threads} threads: the blur reaches in: {without}");
        assert!(with < WHITE - 50 && with <= without + 5, "{threads} threads: with Spread too, and no lighter: {with} against {without}");
    }
}

/// An isolated group's objects stay apart from each other, not its effect from the page: a Screen
/// glow blends with what is behind the group whether the group isolates its objects or not.
#[test]
fn an_isolated_groups_glow_blends_with_the_page() {
    let mut d = doc();
    rect_item(&mut d, Rect::new(0.0, 0.0, 160.0, 160.0), "C=100 M=0 Y=0 K=0");
    let gid = group_of(&mut d, &[Rect::new(60.0, 60.0, 100.0, 100.0)]);
    d.item_mut(gid).unwrap().effects.outer_glow =
        designcraft_doc::OuterGlow { on: true, color: "C=0 M=0 Y=100 K=0".into(), opacity: 1.0, size: 20.0, spread: 100.0, ..Default::default() };
    let open = render(&d).pixel(50, 80);
    let behind = render(&{
        let mut e = d.clone();
        e.item_mut(gid).unwrap().effects.outer_glow.on = false;
        e
    })
    .pixel(50, 80);
    assert_ne!(open, behind, "the glow shows");
    for (isolate, knockout) in [(true, false), (false, true)] {
        let g = d.item_mut(gid).unwrap();
        g.isolate = isolate;
        g.knockout = knockout;
        let img = render(&d);
        for c in 0..4 {
            assert!(img.pixel(50, 80)[c].abs_diff(open[c]) <= 2, "isolate {isolate}, knockout {knockout}: {:?} against {open:?}", img.pixel(50, 80));
        }
    }
}

/// An object faded out by its feather paints nothing, so it casts no part of its group's shadow.
#[test]
fn a_group_member_faded_out_casts_no_shadow() {
    let mut d = doc();
    let gid = group_of(&mut d, &[Rect::new(20.0, 20.0, 60.0, 60.0), Rect::new(90.0, 20.0, 130.0, 60.0)]);
    let g = d.item_mut(gid).unwrap();
    let designcraft_doc::Content::Group { items } = &mut g.content else { unreachable!() };
    let faded = std::sync::Arc::make_mut(&mut items[1]);
    faded.effects.gradient_feather = designcraft_doc::GradientFeather { on: true, start: 0.0, end: 0.0, ..Default::default() };
    let ds = &mut g.effects.drop_shadow;
    ds.on = true;
    ds.color = "[Black]".into();
    ds.angle = 90.0;
    ds.distance = 40.0;
    ds.size = 0.0;
    ds.opacity = 1.0;
    for threads in [0, 3] {
        let img = render_with(&d, threads);
        assert_eq!(lum(img.pixel(110, 40)), WHITE, "{threads} threads: the faded object paints nothing");
        assert!(lum(img.pixel(40, 80)) < 120, "{threads} threads: the other object casts its shadow: {:?}", img.pixel(40, 80));
        assert_eq!(lum(img.pixel(110, 80)), WHITE, "{threads} threads: the faded one casts none");
    }
}

/// A knockout group's object the render skips clears nothing, in the group or in its shadow.
#[test]
fn a_knockout_group_object_the_render_skips_clears_nothing() {
    let mut d = doc();
    let gid = group_of(&mut d, &[Rect::new(20.0, 20.0, 60.0, 60.0), Rect::new(20.0, 20.0, 60.0, 60.0)]);
    let g = d.item_mut(gid).unwrap();
    g.knockout = true;
    let ds = &mut g.effects.drop_shadow;
    ds.on = true;
    ds.color = "[Black]".into();
    ds.angle = 90.0;
    ds.distance = 40.0;
    ds.size = 0.0;
    ds.opacity = 1.0;
    let designcraft_doc::Content::Group { items } = &g.content else { unreachable!() };
    let skipped = items[1].id;
    let mut r = Renderer::new();
    let opts = RenderOptions { background: Some([255, 255, 255, 255]), hidden: vec![skipped], ..Default::default() };
    let placed = [Placed { spread: SpreadRef::Doc(0), xf: Affine::IDENTITY }];
    let img = r.render(&d, &Cache::new(), &placed, (SIZE, SIZE), Affine::IDENTITY, &opts);
    assert_ne!(lum(img.pixel(40, 40)), WHITE, "the first object is drawn");
    assert!(lum(img.pixel(40, 80)) < 120, "and casts its shadow: {:?}", img.pixel(40, 80));
}

/// A group's shadow and glow draw its objects again; the frame counts each once.
#[test]
fn a_groups_shadow_does_not_count_its_objects_again() {
    let mut d = doc();
    let gid = group_of(&mut d, &[Rect::new(20.0, 20.0, 60.0, 60.0), Rect::new(90.0, 20.0, 130.0, 60.0)]);
    let count = |d: &Document| {
        let mut r = Renderer::new();
        let opts = RenderOptions { background: Some([255, 255, 255, 255]), ..Default::default() };
        r.render(d, &Cache::new(), &[Placed { spread: SpreadRef::Doc(0), xf: Affine::IDENTITY }], (SIZE, SIZE), Affine::IDENTITY, &opts);
        r.stats.items
    };
    let plain = count(&d);
    let ds = &mut d.item_mut(gid).unwrap().effects.drop_shadow;
    ds.on = true;
    ds.color = "[Black]".into();
    ds.distance = 10.0;
    ds.size = 4.0;
    ds.spread = 50.0;
    ds.opacity = 1.0;
    assert_eq!(count(&d), plain);
}

/// The objects of group `gid`, to change one.
fn kids(d: &mut Document, gid: ItemId) -> &mut Vec<std::sync::Arc<Item>> {
    let designcraft_doc::Content::Group { items } = &mut d.item_mut(gid).unwrap().content else { unreachable!() };
    items
}

/// A hard black inner shadow, `distance` pt long, falling from the light at `angle`.
fn hard_inner_shadow(angle: f64, distance: f64) -> designcraft_doc::InnerShadow {
    designcraft_doc::InnerShadow { on: true, color: "[Black]".into(), opacity: 1.0, angle, distance, size: 0.0, ..Default::default() }
}

/// Every kind of effect drawn inside an object, choked and not, by name.
fn inner_effects() -> Vec<(&'static str, designcraft_doc::Effects)> {
    use designcraft_doc::{Bevel, Effects, InnerGlow, InnerShadow, Satin};
    let shadow = |choke: f64| InnerShadow { on: true, color: "[Black]".into(), opacity: 1.0, distance: 6.0, size: 8.0, choke, ..Default::default() };
    let glow =
        |center: bool, choke: f64| InnerGlow { on: true, color: "[Paper]".into(), opacity: 1.0, size: 12.0, center, choke, ..Default::default() };
    let satin = |invert: bool| Satin { on: true, color: "[Black]".into(), opacity: 1.0, distance: 14.0, size: 6.0, invert, ..Default::default() };
    vec![
        ("inner shadow", Effects { inner_shadow: shadow(0.0), ..Default::default() }),
        ("half choked inner shadow", Effects { inner_shadow: shadow(50.0), ..Default::default() }),
        ("edge glow", Effects { inner_glow: glow(false, 0.0), ..Default::default() }),
        ("hard edge glow", Effects { inner_glow: glow(false, 100.0), ..Default::default() }),
        ("center glow", Effects { inner_glow: glow(true, 25.0), ..Default::default() }),
        ("satin", Effects { satin: satin(false), ..Default::default() }),
        ("inverted satin", Effects { satin: satin(true), ..Default::default() }),
        ("bevel", Effects { bevel: Bevel { on: true, size: 10.0, ..Default::default() }, ..Default::default() }),
    ]
}

/// A group's inner shadow runs along the outer edge of its objects together: not along the seam
/// where two overlap, not in the gap to a third, and past an object that is hidden.
#[test]
fn a_groups_inner_shadow_follows_its_objects_together() {
    let mut d = doc();
    let (a, b) = (Rect::new(20.0, 20.0, 70.0, 70.0), Rect::new(50.0, 40.0, 110.0, 90.0));
    let (apart, hidden) = (Rect::new(20.0, 110.0, 70.0, 150.0), Rect::new(0.0, 20.0, 40.0, 70.0));
    let gid = group_of(&mut d, &[a, b, apart, hidden]);
    std::sync::Arc::make_mut(&mut kids(&mut d, gid)[3]).hidden = true;
    let plain = render(&d);
    // Lit from the top left: the shadow falls inside the left and top edges.
    d.item_mut(gid).unwrap().effects.inner_shadow = hard_inner_shadow(135.0, 6.0);
    for threads in [0, 3] {
        let img = render_with(&d, threads);
        for (x, y) in [(22, 45), (45, 22), (90, 42), (22, 130)] {
            assert!(lum(img.pixel(x, y)) < 100, "{threads} threads: shadow inside the outer edge at ({x}, {y}): {:?}", img.pixel(x, y));
        }
        for (x, y, what) in [
            (52, 55, "the second object's left edge, over the first"),
            (60, 42, "the second object's top edge, over the first"),
            (68, 30, "an edge away from the light"),
            (45, 100, "the gap between the objects"),
            (10, 45, "the hidden object"),
        ] {
            assert_eq!(img.pixel(x, y), plain.pixel(x, y), "{threads} threads: {what}, at ({x}, {y})");
        }
    }
}

/// Two overlapping objects that together make a rectangle take each effect in a group as one
/// rectangle does: the effects inside it, a bevel's bands on either side of the edge, and the grain.
#[test]
fn a_groups_effect_looks_as_on_one_object_of_that_shape() {
    use designcraft_doc::{Bevel, BevelStyle, DropShadow, Effects, InnerGlow, InnerShadow};
    // A yellow highlight, which shows on the white page too.
    let bevel = |style, soften| Effects {
        bevel: Bevel { on: true, size: 10.0, style, soften, highlight: "C=0 M=0 Y=100 K=0".into(), ..Default::default() },
        ..Default::default()
    };
    let (color, noise) = (|| "[Black]".to_string(), 80.0);
    let more = [
        ("outer bevel", bevel(BevelStyle::OuterBevel, 0.0)),
        ("emboss", bevel(BevelStyle::Emboss, 0.0)),
        ("pillow emboss", bevel(BevelStyle::PillowEmboss, 0.0)),
        ("softened emboss", bevel(BevelStyle::Emboss, 12.0)),
        (
            "grainy drop shadow",
            Effects { drop_shadow: DropShadow { on: true, color: color(), distance: 12.0, noise, ..Default::default() }, ..Default::default() },
        ),
        (
            "grainy inner shadow",
            Effects { inner_shadow: InnerShadow { on: true, color: color(), size: 12.0, noise, ..Default::default() }, ..Default::default() },
        ),
        (
            "grainy inner glow",
            Effects { inner_glow: InnerGlow { on: true, opacity: 1.0, size: 16.0, noise, ..Default::default() }, ..Default::default() },
        ),
    ];
    for (name, effects) in inner_effects().into_iter().chain(more) {
        let mut one = doc();
        let id = rect_item(&mut one, Rect::new(20.0, 30.0, 130.0, 120.0), "C=100 M=0 Y=0 K=0");
        let plain = render(&one);
        one.item_mut(id).unwrap().effects = effects.clone();
        let mut two = doc();
        let gid = group_of(&mut two, &[Rect::new(20.0, 30.0, 90.0, 120.0), Rect::new(60.0, 30.0, 130.0, 120.0)]);
        two.item_mut(gid).unwrap().effects = effects;
        for threads in [0, 3] {
            let (want, got) = (render_with(&one, threads), render_with(&two, threads));
            assert_ne!(want.pixels, plain.pixels, "{name} shows");
            let worst = want.pixels.iter().zip(&got.pixels).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(worst <= Some(10), "{name}, {threads} threads: the group is up to {worst:?} levels from the rectangle");
        }
    }
}

/// Opacity is no edge: an effect inside what holds a translucent object or level runs along the outer edge only, and
/// lies on the translucent part as strongly as that part shows. Far from every edge it changes a part at 50 % half as
/// much as an opaque one: not at all, or for a glow from the center and an inverted satin by half.
#[test]
fn an_inner_effect_follows_the_edge_of_a_translucent_object_not_its_opacity() {
    type Build = fn(&mut Document, f32) -> ItemId;
    const WHOLE: Rect = Rect::new(10.0, 10.0, 150.0, 150.0);
    let holders: [(&str, Build); 5] = [
        ("a group's object", |d, opacity| {
            let gid = group_of(d, &[WHOLE]);
            std::sync::Arc::make_mut(&mut kids(d, gid)[0]).opacity = opacity;
            gid
        }),
        ("the Fill level of a group's object", |d, opacity| {
            let gid = group_of(d, &[WHOLE]);
            std::sync::Arc::make_mut(&mut kids(d, gid)[0]).levels.fill.opacity = opacity;
            gid
        }),
        // Its edge against the opaque one is 10 pt from the middle.
        ("a group's object beside an opaque one", |d, opacity| {
            let gid = group_of(d, &[Rect::new(10.0, 10.0, 90.0, 150.0), Rect::new(90.0, 10.0, 150.0, 150.0)]);
            std::sync::Arc::make_mut(&mut kids(d, gid)[0]).opacity = opacity;
            gid
        }),
        ("a group in a group", |d, opacity| {
            let inner = group_of(d, &[WHOLE]);
            let mut nested = d.item(inner).unwrap().clone();
            nested.opacity = opacity;
            d.spread_mut(SpreadRef::Doc(0)).unwrap().items.retain(|i| i.id != inner);
            let outer = group_of(d, &[WHOLE]);
            *kids(d, outer) = vec![std::sync::Arc::new(nested)];
            outer
        }),
        ("the Graphic level of an image frame", |d, opacity| {
            let id = image_frame(d, WHOLE, WHOLE, |_, _| [0, 160, 230, 255]);
            let designcraft_doc::Content::Graphic(g) = &mut d.item_mut(id).unwrap().content else { unreachable!() };
            g.transparency.opacity = opacity;
            id
        }),
    ];
    for (holder, build) in holders {
        for (name, effects) in inner_effects() {
            for threads in [0, 3] {
                // How far the effect takes the middle from its own colour to that of the effect.
                let share = |opacity: f32| {
                    let mut d = doc();
                    let id = build(&mut d, opacity);
                    let plain = render_with(&d, threads);
                    d.item_mut(id).unwrap().effects = effects.clone();
                    let img = render_with(&d, threads);
                    assert_ne!(img.pixels, plain.pixels, "{name} in {holder} at {opacity} shows");
                    let (own, shown) = (lum(plain.pixel(80, 80)), lum(img.pixel(80, 80)));
                    let full = if name.contains("glow") { WHITE } else { 0 };
                    f64::from(own.abs_diff(shown)) / f64::from(own.abs_diff(full))
                };
                let opaque = share(1.0);
                for opacity in [0.75_f32, 0.5] {
                    let (got, want) = (share(opacity), f64::from(opacity) * opaque);
                    assert!((got - want).abs() < 0.06, "{name} in {holder} at {opacity}, {threads} threads: {got:.2} of the way, not {want:.2}");
                }
            }
        }
    }
}

/// Choke grows the band inside a placed image and a stroke, as it does inside a path: at 100 % a glow of 12 pt is
/// solid for about that far from the edge, and leaves what is farther in alone.
#[test]
fn choke_grows_an_inner_glow_in_an_image_and_a_stroke() {
    let glow = designcraft_doc::InnerGlow { on: true, color: "[Paper]".into(), opacity: 1.0, size: 12.0, choke: 100.0, ..Default::default() };
    let image = |d: &mut Document, glow: Option<designcraft_doc::InnerGlow>| {
        // Its left edge is at 10.
        let whole = Rect::new(10.0, 10.0, 150.0, 150.0);
        let id = image_frame(d, whole, whole, |_, _| [0, 160, 230, 255]);
        d.item_mut(id).unwrap().effects.inner_glow = glow.unwrap_or_default();
    };
    let stroke = |d: &mut Document, glow: Option<designcraft_doc::InnerGlow>| {
        // A line 140 pt wide from the left edge at 10 to 150.
        let path = shapes::line(designcraft_geom::Point::new(80.0, -40.0), designcraft_geom::Point::new(80.0, 200.0));
        let mut it = Item::new(ItemId(d.alloc()), d.default_layer(), Shape::GraphicLine, path);
        it.stroke = designcraft_doc::Stroke { swatch: "C=100 M=0 Y=0 K=0".into(), weight: 140.0, ..Default::default() };
        it.levels.stroke.effects.inner_glow = glow.unwrap_or_default();
        d.insert_item(SpreadRef::Doc(0), it, None).unwrap();
    };
    type Build<'a> = &'a dyn Fn(&mut Document, Option<designcraft_doc::InnerGlow>);
    for (what, build) in [("an image", &image as Build), ("a stroke", &stroke)] {
        for threads in [0, 3] {
            let picture = |glow: Option<designcraft_doc::InnerGlow>| {
                let mut d = doc();
                build(&mut d, glow);
                render_with(&d, threads)
            };
            let (plain, img) = (picture(None), picture(Some(glow.clone())));
            for x in [12, 18] {
                assert!(lum(img.pixel(x, 80)) + 20 > WHITE, "{what}, {threads} threads: solid at x {x}: {:?}", img.pixel(x, 80));
            }
            assert_eq!(img.pixel(40, 80), plain.pixel(40, 80), "{what}, {threads} threads: nothing far from the edge");
        }
    }
}

/// An effect so wide that it is drawn at a lower resolution (3σ is over 1,024 px) stays on what it lies in to the
/// pixel, for everything whose effects follow what is painted. The right edge of each but the text is at pt 80, px 80.
#[test]
fn a_wide_inner_effect_stays_on_what_is_painted_at_high_zoom() {
    use designcraft_color::BlendMode::Normal;
    use designcraft_doc::Effects;
    type Build = fn(&mut Document) -> &mut Effects;
    const LEFT: Rect = Rect::new(-2000.0, -2000.0, 80.0, 2160.0);
    let holders: [(&str, Build); 4] = [
        ("a group", |d| {
            let gid = group_of(d, &[LEFT]);
            &mut d.item_mut(gid).unwrap().effects
        }),
        ("the Stroke level", |d| {
            let path = shapes::line(designcraft_geom::Point::new(-920.0, -2000.0), designcraft_geom::Point::new(-920.0, 2160.0));
            let mut it = Item::new(ItemId(d.alloc()), d.default_layer(), Shape::GraphicLine, path);
            it.stroke = designcraft_doc::Stroke { swatch: "C=100 M=0 Y=0 K=0".into(), weight: 2000.0, ..Default::default() };
            let id = it.id;
            d.insert_item(SpreadRef::Doc(0), it, None).unwrap();
            &mut d.item_mut(id).unwrap().levels.stroke.effects
        }),
        ("the Text level", |d| {
            let lid = d.default_layer();
            let (fid, sid) = d.add_text_frame(SpreadRef::Doc(0), Rect::new(60.0, 60.0, 160.0, 160.0), lid, "MMMM", ParaFormat::default()).unwrap();
            d.story_mut(sid).unwrap().format_chars(0..4, |f| f.over.size = Some(30.0));
            &mut d.item_mut(fid).unwrap().levels.text.effects
        }),
        ("an image", |d| {
            let id = image_frame(d, Rect::new(-2000.0, -2000.0, 2160.0, 2160.0), LEFT, |_, _| [0, 160, 230, 255]);
            &mut d.item_mut(id).unwrap().effects
        }),
    ];
    for (holder, build) in holders {
        let mut d = doc();
        build(&mut d);
        let plain = render_zoomed(&d);
        for (name, mut effects) in inner_effects() {
            // Choke leaves less to blur.
            if name.contains("choked") || name.contains("hard") {
                continue;
            }
            // Magenta, which shows on the paper and on black text alike.
            let magenta = || "C=0 M=100 Y=0 K=0".to_string();
            let Effects { inner_shadow: shadow, inner_glow: glow, satin, bevel, .. } = &mut effects;
            (shadow.size, glow.size, satin.size, bevel.size) = (160.0, 160.0, 160.0, 160.0);
            (shadow.color, glow.color, satin.color, bevel.highlight, bevel.shadow) = (magenta(), magenta(), magenta(), magenta(), magenta());
            (shadow.mode, glow.mode, satin.mode, bevel.highlight_mode, bevel.shadow_mode) = (Normal, Normal, Normal, Normal, Normal);
            let mut d = doc();
            *build(&mut d) = effects;
            let img = render_zoomed(&d);
            let (mut bare, mut changed) = (0, 0);
            for (x, y) in (0..SIZE).flat_map(|y| (0..SIZE).map(move |x| (x, y))) {
                let (was, now) = (plain.pixel(x, y), img.pixel(x, y));
                let off = was.iter().zip(now).map(|(a, b)| a.abs_diff(b)).max().unwrap();
                if lum(was) == WHITE {
                    bare += 1;
                    assert!(off <= 1, "{name} in {holder}: ({x}, {y}), where nothing is painted, is {now:?}");
                } else if off > 20 {
                    changed += 1;
                }
            }
            assert!(bare > 0, "{holder} leaves some of the view bare");
            assert!(changed > 0 || !matches!(name, "inner shadow" | "edge glow"), "{name} in {holder} shows");
        }
    }
}

/// The effects inside a group stay on the ink of its objects: outside a hole they enclose, and on
/// the glyphs of a text frame, not in the frame.
#[test]
fn an_effect_inside_a_group_stays_on_its_ink() {
    let mut d = doc();
    let lid = d.default_layer();
    // Four bars round a hole.
    let bars = [(10.0, 10.0, 90.0, 30.0), (10.0, 60.0, 90.0, 80.0), (10.0, 10.0, 30.0, 80.0), (70.0, 10.0, 90.0, 80.0)];
    let gid = group_of(&mut d, &bars.map(|(x0, y0, x1, y1)| Rect::new(x0, y0, x1, y1)));
    let (fid, sid) = d.add_text_frame(SpreadRef::Doc(0), Rect::new(10.0, 90.0, 150.0, 150.0), lid, "Ink", ParaFormat::default()).unwrap();
    d.story_mut(sid).unwrap().format_chars(0..3, |f| f.over.size = Some(50.0));
    let text = d.item(fid).unwrap().clone();
    d.spread_mut(SpreadRef::Doc(0)).unwrap().items.retain(|i| i.id != fid);
    kids(&mut d, gid).push(std::sync::Arc::new(text));
    let plain = render(&d);
    assert_eq!(lum(plain.pixel(50, 45)), WHITE, "the bars leave a hole");
    for (name, effects) in inner_effects() {
        d.item_mut(gid).unwrap().effects = effects;
        for threads in [0, 3] {
            let img = render_with(&d, threads);
            let (mut bars, mut glyphs) = (0, 0);
            for (x, y) in (0..SIZE).flat_map(|y| (0..SIZE).map(move |x| (x, y))) {
                if lum(plain.pixel(x, y)) == WHITE {
                    assert!(lum(img.pixel(x, y)) > WHITE - 6, "{name}, {threads} threads: nothing where the objects paint nothing, at ({x}, {y})");
                } else if lum(img.pixel(x, y)).abs_diff(lum(plain.pixel(x, y))) > 20 {
                    *(if y < 85 { &mut bars } else { &mut glyphs }) += 1;
                }
            }
            assert!(bars > 0, "{name}, {threads} threads: on the bars");
            // Dark effects don't show on black text, and the stems are too thin for a glow from the center.
            assert!(glyphs > 0 || !name.contains("edge glow"), "{name}, {threads} threads: on the glyphs");
        }
    }
}

/// An outer group's effect follows the union of all its objects at any depth, without their own
/// shadows, and leaves a nested group's own effect as it is.
#[test]
fn an_outer_groups_inner_effect_leaves_its_nested_groups_own_effects_alone() {
    let mut d = doc();
    let outer = group_of(&mut d, &[Rect::new(60.0, 20.0, 100.0, 60.0)]);
    let inner = group_of(&mut d, &[Rect::new(20.0, 20.0, 60.0, 60.0)]);
    let mut nested = d.item(inner).unwrap().clone();
    d.spread_mut(SpreadRef::Doc(0)).unwrap().items.retain(|i| i.id != inner);
    // Its own: a yellow shadow 30 pt below it, and a white shadow inside its left edge.
    let ds = &mut nested.effects.drop_shadow;
    (ds.on, ds.color, ds.opacity) = (true, "C=0 M=0 Y=100 K=0".into(), 1.0);
    (ds.angle, ds.distance, ds.size) = (90.0, 30.0, 0.0);
    ds.mode = designcraft_color::BlendMode::Normal;
    nested.effects.inner_shadow =
        designcraft_doc::InnerShadow { color: "[Paper]".into(), mode: designcraft_color::BlendMode::Normal, ..hard_inner_shadow(180.0, 6.0) };
    kids(&mut d, outer).push(std::sync::Arc::new(nested));
    let own = render(&d);
    assert_ne!(lum(own.pixel(40, 75)), WHITE, "the nested group's shadow shows");
    assert!(lum(own.pixel(22, 40)) > WHITE - 6, "and its white inner shadow: {:?}", own.pixel(22, 40));
    // Lit from below: the outer group's shadow falls inside the bottom edges.
    d.item_mut(outer).unwrap().effects.inner_shadow = hard_inner_shadow(-90.0, 6.0);
    for threads in [0, 3] {
        let img = render_with(&d, threads);
        for (x, what) in [(40, "nested"), (80, "direct")] {
            assert!(lum(img.pixel(x, 57)) < 100, "{threads} threads: inside the {what} object's bottom edge: {:?}", img.pixel(x, 57));
        }
        for (x, y, what) in [(40, 75, "the nested group's shadow"), (40, 87, "that shadow's own bottom edge"), (22, 40, "its inner shadow")] {
            assert_eq!(img.pixel(x, y), own.pixel(x, y), "{threads} threads: {what}");
        }
    }
}

/// A group's gradient feather and opacity fade the effects inside it together with its objects.
#[test]
fn a_groups_feather_and_opacity_take_its_inner_effects_along() {
    let build = |shadow: bool, feather: bool, opacity: f32| {
        let mut d = doc();
        let gid = group_of(&mut d, &[Rect::new(20.0, 20.0, 80.0, 100.0), Rect::new(70.0, 20.0, 140.0, 100.0)]);
        let g = d.item_mut(gid).unwrap();
        g.opacity = opacity;
        if shadow {
            // Inside the top edge, along the whole width.
            g.effects.inner_shadow = hard_inner_shadow(90.0, 10.0);
        }
        g.effects.gradient_feather = designcraft_doc::GradientFeather { on: feather, start: 1.0, end: 0.0, ..Default::default() };
        d
    };
    for threads in [0, 3] {
        let at = |shadow, feather, opacity, x: u32| lum(render_with(&build(shadow, feather, opacity), threads).pixel(x, 25));
        let shade = |feather, opacity, x| at(false, feather, opacity, x).abs_diff(at(true, feather, opacity, x));
        assert!(shade(true, 1.0, 25) > 200, "{threads} threads: at the opaque end the shadow shows");
        assert!(shade(true, 1.0, 138) < 30, "{threads} threads: at the clear end it is gone with the objects");
        assert!(shade(true, 1.0, 110) < shade(true, 1.0, 50), "{threads} threads: it fades along the feather");
        let half = (WHITE + at(true, false, 1.0, 50)) / 2;
        assert!(at(true, false, 0.5, 50).abs_diff(half) < 12, "{threads} threads: at 50 % the shadow is half as dark");
    }
}

/// A view of part of a group shows that part as the whole view does: what an effect's shift or blur
/// carries in from outside the view is drawn there too.
#[test]
fn a_part_of_a_groups_inner_effect_is_drawn_as_in_the_whole() {
    use designcraft_doc::{Bevel, BevelTechnique, Effects, InnerShadow};
    let mut d = doc();
    let gid = group_of(&mut d, &[Rect::new(20.0, 20.0, 65.0, 60.0), Rect::new(60.0, 20.0, 140.0, 60.0)]);
    // At x = 105 the shadow depends on the first object, 50 pt to the left.
    let shadow = InnerShadow { size: 6.0, choke: 30.0, ..hard_inner_shadow(180.0, 50.0) };
    // Small and hard, so that all its reach is Soften's blur.
    let bevel = Bevel { on: true, size: 2.0, technique: BevelTechnique::ChiselHard, soften: 16.0, ..Default::default() };
    let opts = RenderOptions { background: Some([255, 255, 255, 255]), ..Default::default() };
    let placed = [Placed { spread: SpreadRef::Doc(0), xf: Affine::IDENTITY }];
    let cases = [("shadow", Effects { inner_shadow: shadow, ..Default::default() }), ("bevel", Effects { bevel, ..Default::default() })];
    for ((name, effects), threads) in cases.into_iter().flat_map(|c| [(c.clone(), 0), (c, 3)]) {
        d.item_mut(gid).unwrap().effects = effects;
        let whole = render_with(&d, threads);
        let mut r = Renderer::new();
        r.threads = threads;
        let part = r.render(&d, &Cache::new(), &placed, (60, 60), Affine::translate((-100.0, -10.0)), &opts);
        for (x, y) in (0..60).flat_map(|y| (0..60).map(move |x| (x, y))) {
            let (a, b) = (part.pixel(x, y), whole.pixel(x + 100, y + 10));
            assert!(
                a.iter().zip(b).all(|(p, q)| p.abs_diff(q) <= 6),
                "{name}, {threads} threads: ({}, {}): {a:?} in part, {b:?} whole",
                x + 100,
                y + 10
            );
        }
    }
}

/// A level is its own layer inside the object: a fill level at 0 % shows what is behind the frame
/// while the stroke still draws; at 100 % the fill covers it.
#[test]
fn a_clear_fill_level_shows_whats_behind_and_keeps_the_stroke() {
    let frame = |fill_opacity: f32| {
        let mut d = doc();
        d.swatches.push(designcraft_color::swatch::Swatch::color("Red", designcraft_color::Color::rgb8(255, 0, 0)));
        d.swatches.push(designcraft_color::swatch::Swatch::color("Blue", designcraft_color::Color::rgb8(0, 0, 255)));
        rect_item(&mut d, Rect::new(0.0, 0.0, 160.0, 160.0), "Blue");
        let id = rect_item(&mut d, Rect::new(40.0, 40.0, 120.0, 120.0), "Red");
        let it = d.item_mut(id).unwrap();
        it.stroke = designcraft_doc::Stroke { swatch: "[Black]".into(), weight: 6.0, ..Default::default() };
        it.levels.fill.opacity = fill_opacity;
        render(&d)
    };
    let (clear, solid) = (frame(0.0), frame(1.0));
    let (c, s) = (clear.pixel(80, 80), solid.pixel(80, 80));
    assert!(c[2] > c[0] + 100, "blue shows through the clear fill: {c:?}");
    assert!(s[0] > s[2] + 100, "the opaque fill is red: {s:?}");
    // The stroke runs along x = 40 in both.
    for p in [clear.pixel(40, 80), solid.pixel(40, 80)] {
        assert!(lum(p) < 150, "stroke drawn: {p:?}");
    }
}

/// The Text level's shadow is cast by the glyphs alone: it darkens the page beside them, not the
/// frame's empty part or round its filled box.
#[test]
fn a_text_level_shadow_follows_the_glyphs_not_the_frame() {
    let text = |shadow: bool| {
        let mut d = doc();
        let lid = d.default_layer();
        let (fid, sid) = d.add_text_frame(SpreadRef::Doc(0), Rect::new(10.0, 10.0, 150.0, 150.0), lid, "Shadow", ParaFormat::default()).unwrap();
        d.story_mut(sid).unwrap().format_chars(0..6, |f| f.over.size = Some(40.0));
        let it = d.item_mut(fid).unwrap();
        it.fill = Fill::swatch(designcraft_color::swatch::PAPER);
        if shadow {
            let ds = &mut it.levels.text.effects.drop_shadow;
            ds.on = true;
            ds.angle = 135.0;
            ds.distance = 4.0;
            ds.size = 3.0;
        }
        render(&d)
    };
    let (plain, shadowed) = (text(false), text(true));
    let mut beside = 0;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (a, b) = (lum(plain.pixel(x, y)), lum(shadowed.pixel(x, y)));
            if a == WHITE && b + 30 < a {
                beside += 1;
                // The one line of 40 pt text sits at the top of the frame.
                assert!(y < 80, "shadow away from the glyphs at {x},{y}");
            }
        }
    }
    assert!(beside > 0, "the glyphs cast a shadow");
}

/// A red square whose Fill level has an inner shadow (or not), on white.
fn fill_level_shadow(fill: Fill, shadow: bool) -> Rendered {
    let mut d = doc();
    d.swatches.push(designcraft_color::swatch::Swatch::color("Red", designcraft_color::Color::rgb8(255, 0, 0)));
    let id = rect_item(&mut d, Rect::new(40.0, 40.0, 120.0, 120.0), "Red");
    let it = d.item_mut(id).unwrap();
    it.fill = fill;
    let s = &mut it.levels.fill.effects.inner_shadow;
    s.on = shadow;
    s.distance = 8.0;
    s.size = 8.0;
    render(&d)
}

/// The Fill level's inner shadow darkens the inside of the shape and nothing outside it.
#[test]
fn a_fill_level_inner_shadow_stays_inside_the_shape() {
    let red = || Fill::swatch("Red");
    let (plain, shadowed) = (fill_level_shadow(red(), false), fill_level_shadow(red(), true));
    let mut inside = 0;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (a, b) = (lum(plain.pixel(x, y)), lum(shadowed.pixel(x, y)));
            let outside = !(38..=122).contains(&x) || !(38..=122).contains(&y);
            if outside {
                assert!(a.abs_diff(b) < 30, "inner shadow painted outside the fill at {x},{y}");
            } else if b + 30 < a {
                inside += 1;
            }
        }
    }
    assert!(inside > 0, "the inner shadow darkens the fill");
}

/// A frame without a fill draws nothing for its Fill level's effects.
#[test]
fn a_fill_level_inner_shadow_without_a_fill_paints_nothing() {
    let (plain, shadowed) = (fill_level_shadow(Fill::none(), false), fill_level_shadow(Fill::none(), true));
    for y in 0..SIZE {
        for x in 0..SIZE {
            assert_eq!(lum(shadowed.pixel(x, y)), lum(plain.pixel(x, y)), "Fill-level effect painted without a fill at {x},{y}");
        }
    }
}

/// An open line's Stroke level takes inner effects: a light inner glow lightens the black stroke's
/// band, and only there.
#[test]
fn an_open_paths_stroke_level_inner_glow_lightens_the_stroke() {
    let line = |glow: bool| {
        let mut d = doc();
        let id = ItemId(d.alloc());
        let path = shapes::line(designcraft_geom::Point::new(20.0, 80.0), designcraft_geom::Point::new(140.0, 80.0));
        let mut it = Item::new(id, d.default_layer(), Shape::GraphicLine, path);
        it.stroke = designcraft_doc::Stroke { swatch: designcraft_color::swatch::BLACK.into(), weight: 16.0, ..Default::default() };
        it.levels.stroke.effects.inner_glow.on = glow;
        d.insert_item(SpreadRef::Doc(0), it, None).unwrap();
        render(&d)
    };
    let (plain, glowing) = (line(false), line(true));
    let mut lit = 0;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (a, b) = (lum(plain.pixel(x, y)), lum(glowing.pixel(x, y)));
            if b > a + 30 {
                lit += 1;
                assert!((70..=90).contains(&y) && (18..=142).contains(&x), "glow away from the stroke at {x},{y}");
            }
        }
    }
    assert!(lit > 0, "the inner glow lightens the stroke");
}

/// A black shadow at full strength that falls `distance` away from a light at `angle`.
fn black_shadow(angle: f64, distance: f64) -> designcraft_doc::DropShadow {
    designcraft_doc::DropShadow { on: true, color: "[Black]".into(), opacity: 1.0, angle, distance, size: 0.0, ..Default::default() }
}

/// With Object Knocks Out Shadow a half-transparent object, or a group with one in it, looks where it lies as it does
/// without a shadow. The shadow beside it stays as it is.
#[test]
fn a_knocked_out_shadow_does_not_show_through_a_translucent_object() {
    let r = Rect::new(30.0, 30.0, 110.0, 110.0);
    for (group, threads) in [(false, 0), (false, 3), (true, 0), (true, 3)] {
        let mut d = doc();
        let id = if group { group_of(&mut d, &[r]) } else { rect_item(&mut d, r, "C=100 M=0 Y=0 K=0") };
        let it = d.item_mut(id).unwrap();
        match &mut it.content {
            designcraft_doc::Content::Group { items } => std::sync::Arc::make_mut(&mut items[0]).opacity = 0.5,
            _ => it.levels.fill.opacity = 0.5,
        }
        let plain = render_with(&d, threads);
        let mut shadowed = |knockout| {
            d.item_mut(id).unwrap().effects.drop_shadow = designcraft_doc::DropShadow { knockout, size: 6.0, ..black_shadow(135.0, 20.0) };
            render_with(&d, threads)
        };
        let (under, out) = (shadowed(false), shadowed(true));
        let what = format!("group {group}, {threads} threads");
        assert!(lum(under.pixel(80, 80)) + 60 < lum(plain.pixel(80, 80)), "{what}: the shadow shows through");
        assert!(lum(out.pixel(118, 80)) < WHITE - 60, "{what}: the shadow beside the object");
        for y in 0..SIZE {
            for x in 0..SIZE {
                let inside = (31..109).contains(&x) && (31..109).contains(&y);
                let beside = !(29..111).contains(&x) || !(29..111).contains(&y);
                let want = if inside { &plain } else { &under };
                if inside || beside {
                    assert!(lum(out.pixel(x, y)).abs_diff(lum(want.pixel(x, y))) <= 6, "{what}: at {x},{y}");
                }
            }
        }
    }
}

/// With Shadow Honors Other Effects a feather fades the shadow as it fades the object: here towards the right.
#[test]
fn a_shadow_that_honors_other_effects_fades_with_the_object() {
    let r = Rect::new(30.0, 20.0, 110.0, 60.0);
    for (group, spread) in [(false, 0.0), (false, 100.0), (true, 0.0)] {
        let mut d = doc();
        let id = if group { group_of(&mut d, &[r]) } else { rect_item(&mut d, r, "[Black]") };
        let e = &mut d.item_mut(id).unwrap().effects;
        if group {
            e.gradient_feather = designcraft_doc::GradientFeather { on: true, start: 1.0, end: 0.0, ..Default::default() };
        } else {
            e.directional_feather = designcraft_doc::DirectionalFeather { on: true, widths: [0.0, 0.0, 0.0, 40.0], ..Default::default() };
        }
        // Straight below the object, at 90..130, grown by up to 2 pt.
        let mut shadow = |honors_effects| {
            let size = if spread > 0.0 { 2.0 } else { 0.0 };
            d.item_mut(id).unwrap().effects.drop_shadow = designcraft_doc::DropShadow { honors_effects, size, spread, ..black_shadow(90.0, 70.0) };
            render(&d)
        };
        let (off, on) = (shadow(false), shadow(true));
        let what = format!("group {group}, spread {spread}");
        assert!(lum(off.pixel(104, 110)) < 150, "{what}: disregarded, the shadow is whole: {:?}", off.pixel(104, 110));
        assert!(lum(on.pixel(104, 110)) > lum(off.pixel(104, 110)) + 200, "{what}: honored, it fades: {:?}", on.pixel(104, 110));
        assert!(lum(on.pixel(32, 110)).abs_diff(lum(off.pixel(32, 110))) < 60, "{what}: where the object is whole its shadow is");
    }
}

/// A shadow that honors other effects has the shape of all the object shows apart from it: its feathers, its outer glow
/// and its bevel's bands outside the edge, each alone and together. Black throughout, a hard shadow straight below is
/// the object without one again, pixel for pixel; one that doesn't honor them leaves out what lies outside the object.
#[test]
fn a_shadow_that_honors_other_effects_has_the_shape_of_what_the_object_shows() {
    use designcraft_color::{BlendMode, swatch::BLACK};
    use designcraft_doc::{BevelStyle, BevelTechnique, Content, DirectionalFeather, DropShadow, OuterGlow};
    use designcraft_geom::Point;
    const DOWN: u32 = 72;
    let r = Rect::new(45.0, 22.0, 115.0, 50.0);
    let styles = [None, Some(BevelStyle::InnerBevel), Some(BevelStyle::OuterBevel), Some(BevelStyle::Emboss), Some(BevelStyle::PillowEmboss)];
    for (case, threads) in (0..styles.len() * 8).flat_map(|case| [(case, 0), (case, 3)]) {
        let (style, group, feathered, glows) = (styles[case / 8], case & 1 != 0, case & 2 != 0, case & 4 != 0);
        let mut d = doc();
        let id = if group { group_of(&mut d, &[r]) } else { rect_item(&mut d, r, BLACK) };
        let it = d.item_mut(id).unwrap();
        if let Content::Group { items } = &mut it.content {
            std::sync::Arc::make_mut(&mut items[0]).fill = Fill::swatch(BLACK);
        }
        let e = &mut it.effects;
        e.directional_feather = DirectionalFeather { on: feathered, widths: [0.0, 0.0, 0.0, 30.0], ..Default::default() };
        e.outer_glow = OuterGlow { on: glows, color: BLACK.into(), size: 6.0, spread: 50.0, mode: BlendMode::Normal, ..Default::default() };
        let b = &mut e.bevel;
        // The light on the left: the highlight lies past the left edge, the shadow past the right one.
        (b.on, b.global_light, b.angle, b.size, b.depth) = (style.is_some(), false, 180.0, 6.0, 300.0);
        (b.style, b.technique) = (style.unwrap_or_default(), BevelTechnique::ChiselHard);
        (b.highlight, b.highlight_mode, b.shadow_mode) = (BLACK.into(), BlendMode::Normal, BlendMode::Normal);
        let alone = render_with(&d, threads);
        let mut cast = |honors_effects| {
            d.item_mut(id).unwrap().effects.drop_shadow = DropShadow { honors_effects, ..black_shadow(90.0, f64::from(DOWN)) };
            render_with(&d, threads)
        };
        let (plain, honored) = (cast(false), cast(true));
        let what = format!("group {group}, {threads} threads, feathered {feathered}, glow {glows}, {style:?}");
        // Bands inside the edge lie over the object: they darken it where a feather lets through, and are no outline.
        let bands = feathered && style.is_some_and(|s| s != BevelStyle::OuterBevel);
        for (x, y) in (0..DOWN).flat_map(|y| (0..SIZE).map(move |x| (x, y))) {
            if bands && r.contains(Point::new(f64::from(x), f64::from(y))) {
                continue;
            }
            let (want, got) = (lum(alone.pixel(x, y)), lum(honored.pixel(x, y + DOWN)));
            assert!(want.abs_diff(got) <= 12, "{what}: the shadow of {x},{y} is {got}, the object {want}");
        }
        let left = matches!(style, Some(BevelStyle::OuterBevel | BevelStyle::Emboss));
        let right = matches!(style, Some(BevelStyle::OuterBevel | BevelStyle::PillowEmboss));
        for (x, shown) in [(42, glows || left), (117, glows || right)] {
            let (off, on) = (lum(plain.pixel(x, 36 + DOWN)), lum(honored.pixel(x, 36 + DOWN)));
            assert!(off >= WHITE - 3 && (on < WHITE - 60) == shown, "{what}: at {x} {off} without the option, {on} with it");
        }
    }
}

/// A Precise outer glow keeps closer to the edge than a Softer one.
#[test]
fn a_precise_outer_glow_stays_near_the_edge() {
    let glow = |technique| {
        let mut d = doc();
        let id = rect_item(&mut d, Rect::new(50.0, 50.0, 110.0, 110.0), "[Black]");
        d.item_mut(id).unwrap().effects.outer_glow = designcraft_doc::OuterGlow {
            on: true,
            color: "[Black]".into(),
            opacity: 1.0,
            size: 14.0,
            mode: designcraft_color::BlendMode::Normal,
            technique,
            ..Default::default()
        };
        render(&d)
    };
    let (soft, precise) = (glow(designcraft_doc::GlowTechnique::Softer), glow(designcraft_doc::GlowTechnique::Precise));
    assert!(lum(precise.pixel(110, 80)) < WHITE - 60, "a glow at the edge: {:?}", precise.pixel(110, 80));
    assert!(lum(precise.pixel(118, 80)) > lum(soft.pixel(118, 80)) + 30, "{:?} against {:?}", precise.pixel(118, 80), soft.pixel(118, 80));
}

/// A grey square (50..110) with a bevel lit from the left, on a grey page. With `opacity`, its fill's.
fn beveled(opacity: f32, threads: u16, bevel: impl FnOnce(&mut designcraft_doc::Bevel)) -> Rendered {
    let mut d = doc();
    d.swatches.push(designcraft_color::swatch::Swatch::color("Grey", designcraft_color::Color::rgb8(128, 128, 128)));
    rect_item(&mut d, Rect::new(0.0, 0.0, 160.0, 160.0), "Grey");
    let id = rect_item(&mut d, Rect::new(50.0, 50.0, 110.0, 110.0), "Grey");
    let it = d.item_mut(id).unwrap();
    it.levels.fill.opacity = opacity;
    let b = &mut it.effects.bevel;
    (b.on, b.global_light, b.angle, b.size) = (true, false, 180.0, 10.0);
    (b.highlight_opacity, b.shadow_opacity) = (1.0, 1.0);
    bevel(b);
    render_with(&d, threads)
}

/// Each bevel style puts its light band on the lit side and its dark one on the other, inside or outside the edge;
/// pointing down, they change sides, each staying inside or outside. Bands outside leave a translucent object's inside
/// alone too.
#[test]
fn bevel_styles_place_their_bands_inside_or_outside_the_edge() {
    use designcraft_doc::{BevelDirection, BevelStyle};
    // The bands (1 light, -1 dark) at the left edge, outside and inside it, then at the right, inside and outside it.
    for (style, bands) in [
        (BevelStyle::InnerBevel, [0, 1, -1, 0]),
        (BevelStyle::OuterBevel, [1, 0, 0, -1]),
        (BevelStyle::Emboss, [1, 0, -1, 0]),
        (BevelStyle::PillowEmboss, [0, 1, 0, -1]),
    ] {
        let mirrored: Vec<i64> = bands.into_iter().rev().collect();
        for (direction, bands) in [(BevelDirection::Up, bands.to_vec()), (BevelDirection::Down, mirrored)] {
            for (opacity, threads) in [(1.0, 0), (1.0, 3), (0.5, 0)] {
                let what = format!("{style:?} {direction:?}, opacity {opacity}, {threads} threads");
                let plain = beveled(opacity, threads, |b| b.on = false);
                let img = beveled(opacity, threads, |b| (b.style, b.direction) = (style, direction));
                let change = |x| i64::from(lum(img.pixel(x, 80))) - i64::from(lum(plain.pixel(x, 80)));
                for (x, band) in [47, 52, 107, 112].into_iter().zip(&bands) {
                    let v = change(x) * if *band == 0 { 1 } else { *band };
                    assert!(if *band == 0 { v.abs() < 70 } else { v > 110 }, "{what}: {} at x {x}, a band of {band}", change(x));
                }
                assert!(change(80).abs() <= 3, "{what}: the middle stays");
                if style == BevelStyle::OuterBevel {
                    assert!((52..108).all(|x| change(x).abs() <= 3), "{what}: nothing inside the edge");
                }
            }
        }
    }
}

/// Soften blurs the hard edge of a band that Chisel Hard leaves.
#[test]
fn soften_blurs_a_hard_bevel() {
    let step = |soften: f64| {
        let img = beveled(1.0, 0, |b| (b.technique, b.soften) = (designcraft_doc::BevelTechnique::ChiselHard, soften));
        (52..62).map(|x| lum(img.pixel(x, 80)).abs_diff(lum(img.pixel(x + 1, 80)))).max().unwrap()
    };
    assert!(step(0.0) > step(8.0) + 100, "{} against {}", step(0.0), step(8.0));
}

/// The reach reported for an outer bevel, which repaints and exports go by, holds all of it.
#[test]
fn an_outer_bevel_stays_within_its_reported_reach() {
    let mut d = doc();
    let id = rect_item(&mut d, Rect::new(70.0, 70.0, 90.0, 90.0), "[Black]");
    let it = d.item_mut(id).unwrap();
    let b = &mut it.effects.bevel;
    (b.on, b.global_light, b.angle, b.altitude) = (true, false, 180.0, 0.0);
    (b.style, b.size, b.depth, b.soften, b.shadow_opacity) = (designcraft_doc::BevelStyle::OuterBevel, 10.0, 400.0, 16.0, 1.0);
    let reach = designcraft_render::effect_outset(it);
    let img = render(&d);
    assert!(lum(img.pixel(100, 80)) < WHITE - 60, "the shadow outside: {:?}", img.pixel(100, 80));
    assert!(90.0 + reach < f64::from(SIZE), "the page shows what lies past the reach: {reach}");
    for x in (90.0 + reach).ceil() as u32..SIZE {
        assert!(lum(img.pixel(x, 80)) >= WHITE - 3, "painted {reach} pt past the edge, at x {x}");
    }
}

/// A bevel of any style needs a closed shape: an open line draws as without one.
#[test]
fn an_open_path_takes_no_bevel() {
    use designcraft_doc::BevelStyle;
    let line = |style: Option<BevelStyle>| {
        let mut d = doc();
        let id = ItemId(d.alloc());
        let path = shapes::line(designcraft_geom::Point::new(20.0, 80.0), designcraft_geom::Point::new(140.0, 80.0));
        let mut it = Item::new(id, d.default_layer(), Shape::GraphicLine, path);
        it.stroke = designcraft_doc::Stroke { swatch: designcraft_color::swatch::BLACK.into(), weight: 16.0, ..Default::default() };
        it.effects.bevel.on = style.is_some();
        it.effects.bevel.style = style.unwrap_or_default();
        d.insert_item(SpreadRef::Doc(0), it, None).unwrap();
        render(&d)
    };
    let plain = line(None);
    for style in [BevelStyle::InnerBevel, BevelStyle::OuterBevel, BevelStyle::Emboss, BevelStyle::PillowEmboss] {
        assert!(line(Some(style)).pixels == plain.pixels, "{style:?}");
    }
}

/// Satin blends in its mode: magenta over cyan is darkest multiplied, which is how satin starts, and lightest screened.
#[test]
fn satin_blends_in_its_mode() {
    use designcraft_color::BlendMode;
    let satin = |mode: Option<BlendMode>| {
        let mut d = doc();
        let id = rect_item(&mut d, Rect::new(20.0, 20.0, 120.0, 120.0), "C=100 M=0 Y=0 K=0");
        let s = &mut d.item_mut(id).unwrap().effects.satin;
        (s.on, s.color, s.opacity, s.angle, s.distance, s.size) = (true, "C=0 M=100 Y=0 K=0".into(), 1.0, 0.0, 40.0, 0.0);
        s.mode = mode.unwrap_or(s.mode);
        // The copies lie 20 pt to each side, so one of them covers the left 20 pt.
        lum(render(&d).pixel(30, 70))
    };
    let [start, multiply, normal, screen] = [None, Some(BlendMode::Multiply), Some(BlendMode::Normal), Some(BlendMode::Screen)].map(satin);
    assert_eq!(start, multiply);
    assert!(multiply + 60 < normal && normal + 60 < screen, "{multiply}, {normal}, {screen}");
}

/// The midpoint of a gradient feather's last stop is where the opacity is halfway: with 87 the
/// ramp keeps the band opaque for most of its length, then drops.
#[test]
fn a_gradient_feather_midpoint_shapes_the_ramp() {
    let build = |midpoint: f32| {
        let mut d = doc();
        rect_item(&mut d, Rect::new(0.0, 0.0, 160.0, 160.0), "[Black]");
        let band = rect_item(&mut d, Rect::new(0.0, 0.0, 160.0, 160.0), "[Paper]");
        d.item_mut(band).unwrap().effects.gradient_feather = designcraft_doc::GradientFeather {
            on: true,
            start: 1.0,
            end: 0.0,
            midpoint,
            vector: Some([80.0, 160.0, 80.0, 0.0]),
            ..Default::default()
        };
        render(&d)
    };
    let (straight, bent) = (build(0.5), build(0.87));
    // Black is 30 here: half white over it is about 142.
    let half = bent.pixel(80, 21)[0];
    assert!(half.abs_diff(142) <= 14, "50% white at 87% along: {half}");
    let mid = bent.pixel(80, 80)[0];
    assert!(mid > 230, "clearly whiter than linear at 50%: {mid}");
    assert!(straight.pixel(80, 80)[0].abs_diff(142) <= 14, "midpoint 50 stays linear: {}", straight.pixel(80, 80)[0]);
}

/// [`render_with`] at `zoom`.
fn render_at(d: &Document, zoom: f64) -> Rendered {
    let mut r = Renderer::new();
    r.threads = 0;
    let opts = RenderOptions { background: Some([255, 255, 255, 255]), ..Default::default() };
    let side = (f64::from(SIZE) * zoom) as u32;
    r.render(d, &Cache::new(), &[Placed { spread: SpreadRef::Doc(0), xf: Affine::IDENTITY }], (side, side), Affine::scale(zoom), &opts)
}

/// Noise lightens a black shadow cell by cell and never darkens it. The cells lie on the page, not on the screen: a
/// closer view shows the same ones, larger, and they move with the object.
#[test]
fn noise_grains_a_shadow_alike_at_every_zoom() {
    // A hard black shadow well clear of its object: its middle is flat without noise.
    let shadow = |noise: f64, x: f64| {
        let mut d = doc();
        let id = rect_item(&mut d, Rect::new(10.0 + x, 10.0, 50.0 + x, 50.0), "[Paper]");
        let s = &mut d.item_mut(id).unwrap().effects.drop_shadow;
        (s.on, s.angle, s.distance, s.size, s.opacity, s.noise) = (true, 180.0, 60.0, 0.0, 1.0, noise);
        d
    };
    // The shadow covers x = 70 to 110, y = 10 to 50 (page points).
    let patch = |img: &Rendered, zoom: u32, x0: u32| -> Vec<u32> {
        (20 * zoom..40 * zoom).flat_map(|y| ((x0 + 80) * zoom..(x0 + 100) * zoom).map(move |x| (x, y))).map(|(x, y)| lum(img.pixel(x, y))).collect()
    };
    let flat = patch(&render_at(&shadow(0.0, 0.0), 2.0), 2, 0);
    let grained = render_at(&shadow(60.0, 0.0), 2.0);
    let near = patch(&grained, 2, 0);
    let spread = |v: &[u32]| v.iter().max().unwrap() - v.iter().min().unwrap();
    assert!(spread(&flat) < 5 && spread(&near) > 150, "{} and {}", spread(&flat), spread(&near));
    assert!(flat.iter().zip(&near).all(|(a, b)| b + 5 >= *a), "noise only takes away from the shadow");
    // At four times the size each cell is 2 x 2 pixels of the same tone as the one pixel it was.
    let closer = render_at(&shadow(60.0, 0.0), 4.0);
    for (x, y) in (160..200).flat_map(|x| (40..80).map(move |y| (x, y))) {
        for (dx, dy) in [(0, 0), (1, 1)] {
            let (a, b) = (lum(grained.pixel(x, y)), lum(closer.pixel(2 * x + dx, 2 * y + dy)));
            assert!(a.abs_diff(b) <= 6, "({x}, {y}): {a} and {b}");
        }
    }
    assert_eq!(patch(&render_at(&shadow(60.0, 20.0), 2.0), 2, 20), near, "the grain moves with the object");
}

/// Every effect with Noise shows it, and a feather only in its fade: the opaque middle stays whole.
#[test]
fn noise_reaches_each_effect_and_leaves_a_feathers_middle_whole() {
    use designcraft_doc::Effects;
    let cases: [(&str, fn(&mut Effects, f64)); 6] = [
        ("drop shadow", |e, n| (e.drop_shadow.on, e.drop_shadow.noise) = (true, n)),
        ("inner shadow", |e, n| (e.inner_shadow.on, e.inner_shadow.noise) = (true, n)),
        ("outer glow", |e, n| {
            (e.outer_glow.on, e.outer_glow.noise) = (true, n);
            (e.outer_glow.color, e.outer_glow.mode) = ("[Black]".into(), Default::default());
        }),
        ("inner glow", |e, n| (e.inner_glow.on, e.inner_glow.noise) = (true, n)),
        ("basic feather", |e, n| (e.feather, e.feather_options.noise) = (20.0, n)),
        ("directional feather", |e, n| {
            (e.directional_feather.on, e.directional_feather.widths, e.directional_feather.noise) = (true, [0.0, 30.0, 0.0, 0.0], n);
        }),
    ];
    for (name, set) in cases {
        let draw = |noise: f64| {
            let mut d = doc();
            let id = rect_item(&mut d, Rect::new(30.0, 30.0, 130.0, 130.0), "C=100 M=0 Y=0 K=0");
            set(&mut d.item_mut(id).unwrap().effects, noise);
            render_at(&d, 2.0)
        };
        let (plain, grained) = (draw(0.0), draw(80.0));
        let changed = plain.pixels.iter().zip(&grained.pixels).filter(|(a, b)| a.abs_diff(**b) > 10).count();
        assert!(changed > 200, "{name}: {changed} values changed");
        // (100, 80) on the page: outside the shadows' and the glows' reach, and past both fades.
        assert_eq!(plain.pixel(200, 160), grained.pixel(200, 160), "{name}: the middle");
    }
}

/// A bevel lit from the left: how light it is just inside its left edge and just inside its right one.
fn bevel_edges(set: impl Fn(&mut Document, ItemId)) -> (u32, u32) {
    let img = bevelled(set);
    (lum(img.pixel(32, 80)), lum(img.pixel(127, 80)))
}

fn bevelled(set: impl Fn(&mut Document, ItemId)) -> Rendered {
    let mut d = doc();
    let id = rect_item(&mut d, Rect::new(30.0, 30.0, 130.0, 130.0), "C=100 M=0 Y=0 K=0");
    let b = &mut d.item_mut(id).unwrap().effects.bevel;
    (b.on, b.size, b.angle, b.global_light, b.highlight_opacity, b.shadow_opacity) = (true, 12.0, 180.0, false, 1.0, 1.0);
    set(&mut d, id);
    render(&d)
}

/// The lower the light, the more a bevel's lit side differs from its other one; from straight above they are alike.
/// With Use Global Light the document's altitude counts, not the bevel's.
#[test]
fn a_bevel_flattens_as_its_light_rises() {
    let relief = |own: f64, global: Option<f64>| {
        let (lit, dark) = bevel_edges(|d, id| {
            let b = &mut d.item_mut(id).unwrap().effects.bevel;
            (b.altitude, b.global_light) = (own, global.is_some());
            d.settings.global_light = 180.0;
            d.settings.global_altitude = global.unwrap_or(d.settings.global_altitude);
        });
        i64::from(lit) - i64::from(dark)
    };
    let (low, high, above) = (relief(10.0, None), relief(60.0, None), relief(90.0, None));
    assert!(low > high + 30 && high > above + 30, "{low}, {high}, {above}");
    assert!(above.abs() <= 6, "no side is lit: {above}");
    assert_eq!(relief(10.0, Some(60.0)), high);
}

/// Technique sets how gradually the highlight ends, and the highlight takes its blend mode: white has nothing to
/// multiply.
#[test]
fn a_bevels_technique_hardens_its_edge() {
    use designcraft_doc::BevelTechnique::{ChiselHard, ChiselSoft, Smooth};
    // How many pixels from the left edge inwards are neither the plain fill nor the full highlight.
    let between = |technique| {
        let img = bevelled(|d, id| d.item_mut(id).unwrap().effects.bevel.technique = technique);
        let row: Vec<u32> = (30..80).map(|x| lum(img.pixel(x, 80))).collect();
        let (fill, full) = (row[49], *row.iter().max().unwrap());
        row.iter().filter(|v| **v > fill + 10 && **v + 10 < full).count()
    };
    let (smooth, soft, hard) = (between(Smooth), between(ChiselSoft), between(ChiselHard));
    assert!(smooth > soft && soft > hard, "{smooth}, {soft}, {hard}");
    let (screened, _) = bevel_edges(|_, _| {});
    let (multiplied, _) = bevel_edges(|d, id| d.item_mut(id).unwrap().effects.bevel.highlight_mode = designcraft_color::BlendMode::Multiply);
    assert!(screened > multiplied + 60, "{screened} and {multiplied}");
}
