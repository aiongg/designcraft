use super::bevel::satin_mask;
use super::shadows::{dilate, erode};
use super::*;

#[test]
fn a_huge_blur_size_reaches_the_planner_finite_and_squarable() {
    for v in [f64::MAX, f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
        let b = bound(v);
        assert!(b.is_finite() && (b * 3.0 + 4.0 * b).is_finite(), "{v}");
    }
    assert_eq!(bound(7.5), 7.5);
    assert_eq!(split(f64::MAX, 50.0), (MAX_SIGMA / 2.0 * 2.0 * 0.5, 2.0 * MAX_SIGMA * 0.5));
    for s in [1.0e300, f64::MAX, f64::INFINITY] {
        let d = std_dev(s);
        assert_eq!(f64::from(d), MAX_SIGMA);
        assert!((d * d).is_finite());
    }
    assert_eq!(std_dev(-3.0), 0.0);
    assert_eq!(std_dev(f64::NAN), 0.0);
    assert_eq!(std_dev(12.5), 12.5);
}

/// Spread grows a half-transparent shape as a half-transparent shape and an opaque one opaque;
/// the antialiased edge of an opaque shape still counts as its edge.
#[test]
fn spread_keeps_partial_opacity_apart_from_edge_coverage() {
    let (w, h) = (30, 30);
    let square = |a: u8, edge: u8| -> Vec<u8> {
        (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                if (10..20).contains(&x) && (10..20).contains(&y) {
                    a
                } else if x == 20 && (10..20).contains(&y) {
                    edge
                } else {
                    0
                }
            })
            .collect()
    };
    let half = dilate(&square(128, 0), w, h, 3.0);
    assert_eq!(half[15 * w + 15], 128, "the inside keeps its opacity");
    assert_eq!(half[15 * w + 21], 128, "the grown part has the shape's opacity, not full");
    assert!(half.iter().all(|&a| a <= 128), "nothing turns opaque");
    assert_eq!(half[15 * w + 25], 0, "and it grows by the radius only");
    let opaque = dilate(&square(255, 128), w, h, 3.0);
    assert_eq!(opaque[15 * w + 22], 255, "an opaque shape grows opaque");
    assert_eq!(opaque[15 * w + 25], 0);
    // The half-covered column is the opaque shape's edge: growth counts from its middle.
    assert!((100..160).contains(&opaque[15 * w + 23]), "{}", opaque[15 * w + 23]);
}

#[test]
fn a_wide_blur_is_drawn_offscreen_at_a_lower_resolution() {
    let object = Rect::new(150.0, 150.0, 350.0, 350.0);
    let small = Offscreen { x0: 140.0, y0: 140.0, scale: 1.0, width: 220, height: 220 };
    assert_eq!(offscreen(object, 10.0, 1440, 900), Some(small));
    // A 10,000 pt drop shadow at 100%: 3σ is 15,000 px, which asked for 30,204 px a side and as
    // much padding again inside vello's filter layer. Drawn at 1/14.65 it is 1,024 px wide.
    let wide = Offscreen { x0: -14852.0, y0: -14852.0, scale: 15_002.0 / 1024.0, width: 2062, height: 2062 };
    assert_eq!(offscreen(object, 15_002.0, 1440, 900), Some(wide));
}

/// A coverage mask covers the whole widened area at a lower resolution when it is wider than
/// `MAX_SIDE` or holds more than `MAX_MASK_PIXELS`; a small one stays at full resolution.
#[test]
fn a_coverage_mask_covers_its_whole_area_within_its_pixel_budget() {
    let small = Offscreen { x0: 140.0, y0: 140.0, scale: 1.0, width: 220, height: 220 };
    assert_eq!(mask_offscreen(Rect::new(150.0, 150.0, 350.0, 350.0), 10.0, 1440, 900), Some(small));
    for (reach, w, h) in [(Rect::new(0.0, 0.0, 65_535.0, 100.0), u16::MAX, 100), (Rect::new(0.0, 0.0, 20_000.0, 20_000.0), 20_000, 20_000)] {
        let o = mask_offscreen(reach, 10.0, w, h).unwrap();
        assert_eq!((o.x0, o.y0), (-10.0, -10.0));
        assert!(o.x0 + f64::from(o.width) * o.scale >= reach.x1 + 10.0, "{o:?}");
        assert!(o.y0 + f64::from(o.height) * o.scale >= reach.y1 + 10.0, "{o:?}");
        assert!(f64::from(o.width) * f64::from(o.height) <= MAX_MASK_PIXELS + f64::from(o.width) + f64::from(o.height), "{o:?}");
    }
}

/// An inner shadow on a frame holding an image whose left half is transparent: the shadow
/// lines the image's opaque part (its edge in the middle of the frame), not only the frame.
#[test]
fn an_inner_shadow_follows_a_transparent_images_edge() {
    let (d, mut it) = half_image_frame();
    let s = &mut it.effects.inner_shadow;
    s.on = true;
    s.color = "[Black]".into();
    s.opacity = 1.0;
    s.distance = 0.0;
    s.size = 20.0;
    let lum = render_row(d, it);
    // The image's opaque part starts at x = 200: just inside it the shadow darkens it; in its
    // middle (x = 250, 50 pt from every edge but the frame's right one) it stays light.
    assert!(lum(204) + 60 < lum(250), "shadow at the image's own edge: {} vs {}", lum(204), lum(250));
    // The transparent half shows the page: no shadow painted there.
    assert!(lum(150) > 700, "nothing over the transparent part: {}", lum(150));
}

/// Satin on a frame holding an image whose left half is transparent multiplies only over the
/// image's opaque part, plain or inverted: the page shows through the transparent half.
#[test]
fn satin_follows_a_transparent_images_edge() {
    for invert in [false, true] {
        let (d, mut it) = half_image_frame();
        let s = &mut it.effects.satin;
        s.on = true;
        s.color = "[Black]".into();
        s.opacity = 1.0;
        s.angle = 0.0;
        s.distance = 100.0;
        s.size = 4.0;
        s.invert = invert;
        let lum = render_row(d, it);
        // The copies are 50 pt to each side. Over the frame they leave the satin on 100 to 150
        // (plain) or 150 to 250 (inverted), over the transparent half of the image.
        let clear = if invert { 175 } else { 125 };
        assert!(lum(clear) > 700, "invert {invert}: satin over the transparent part at x = {clear}: {}", lum(clear));
        // Over the image's opaque part the copies (150 to 250 and 250 to 350) leave plain satin on
        // all of it and inverted satin on none of it.
        let shaded = lum(225) < 100;
        assert_eq!(shaded, !invert, "invert {invert}: lum at x = 225 is {}", lum(225));
    }
}

/// Satin on a frame holding a uniformly half-transparent image: where both copies cover the
/// same partial coverage (all of the image with a distance of 0, its middle with a short one),
/// plain satin leaves the image as it is; inverted satin shades it.
#[test]
fn satin_leaves_a_uniform_half_transparent_image_plain() {
    for (distance, invert) in [(0.0, false), (40.0, false), (0.0, true)] {
        let (d, mut it) = image_frame(|_| image::Rgba([255, 255, 255, 128]));
        let s = &mut it.effects.satin;
        s.on = true;
        s.color = "[Black]".into();
        s.opacity = 1.0;
        s.angle = 0.0;
        s.distance = distance;
        s.size = 4.0;
        s.invert = invert;
        let lum = render_row(d, it);
        // The image is white over a white page; satin multiplies black over it.
        let shaded = lum(200) < 700;
        assert_eq!(shaded, invert, "distance {distance}, invert {invert}: lum at x = 200 is {}", lum(200));
    }
}

/// The satin mask is the difference of the shifted coverages: none where both copies cover the
/// same half coverage, half along an edge only one copy reaches, and the inverse keeps the
/// pixmap's own coverage where they agree.
#[test]
fn the_satin_mask_compares_partial_coverage() {
    let half = vello_cpu::color::PremulRgba8 { r: 128, g: 128, b: 128, a: 128 };
    let pm = vello_cpu::Pixmap::from_parts(vec![half; 40 * 40], 40, 40);
    let plain = satin_mask(&pm, Vec2::new(3.0, 0.0), false);
    assert_eq!(plain.sample(20, 20).a, 0);
    assert_eq!(plain.sample(1, 20).a, 128);
    let inverted = satin_mask(&pm, Vec2::new(3.0, 0.0), true);
    assert_eq!(inverted.sample(20, 20).a, 128);
    assert_eq!(inverted.sample(1, 20).a, 64);
}

/// An inner glow from the center on a frame holding an image whose left half is transparent
/// fills only the image's opaque part, fading toward that part's own edge.
#[test]
fn a_center_inner_glow_follows_a_transparent_images_edge() {
    let (d, mut it) = half_image_frame();
    let g = &mut it.effects.inner_glow;
    g.on = true;
    g.center = true;
    g.color = "[Black]".into();
    g.opacity = 1.0;
    g.size = 20.0;
    g.mode = Default::default();
    let lum = render_row(d, it);
    // The transparent half shows the page: no glow painted there.
    assert!(lum(150) > 700, "nothing over the transparent part: {}", lum(150));
    // The opaque part runs from x = 200 to 300: dark in its middle, light at its own left edge.
    assert!(lum(250) + 60 < lum(204), "glow fades toward the image's own edge: {} vs {}", lum(250), lum(204));
}

/// A directional feather is measured from the edges of what the object paints: an image
/// smaller than its frame fades at its own right edge, and the empty part of the frame stays
/// out of the fade (as in InDesign).
#[test]
fn directional_feather_follows_an_image_inside_its_frame() {
    let (d, mut it) = offset_image_frame();
    let df = &mut it.effects.directional_feather;
    (df.on, df.widths) = (true, [0.0, 0.0, 0.0, 70.0]);
    let lum = render_row(d, it);
    // The image runs to x = 200; the 70 pt fade runs 130..200.
    assert!(lum(120) < 60, "solid before the fade: {}", lum(120));
    assert!(lum(150) > lum(120) + 100, "the fade runs inward from the image's edge: {} vs {}", lum(150), lum(120));
    assert!(lum(195) > 600, "nearly transparent at the image's right edge: {}", lum(195));
    assert!(lum(250) > 700, "the empty part of the frame: {}", lum(250));
}

/// An image larger than its frame is cropped by it, so what shows ends at the frame's edge and
/// the directional feather fades there.
#[test]
fn directional_feather_fades_at_the_frames_edge_when_the_image_overhangs_it() {
    let (d, mut it) = image_frame(|_| image::Rgba([0, 0, 0, 255]));
    if let designcraft_doc::Content::Graphic(g) = &mut it.content {
        g.size = (400.0, 400.0);
        g.xf = Affine::translate((-100.0, -100.0));
    }
    let df = &mut it.effects.directional_feather;
    (df.on, df.widths) = (true, [0.0, 0.0, 0.0, 70.0]);
    let lum = render_row(d, it);
    // The frame's right edge is at x = 300: the fade runs 230..300.
    assert!(lum(220) < 60, "solid before the fade: {}", lum(220));
    assert!(lum(295) > 600, "nearly transparent at the frame's edge: {}", lum(295));
}

/// A fill paints the whole frame, so a frame with a fill fades at its own edge even when its
/// image is smaller.
#[test]
fn directional_feather_follows_a_filled_frames_edge() {
    let (d, mut it) = offset_image_frame();
    it.fill = designcraft_doc::Fill::swatch("C=0 M=100 Y=0 K=0");
    let df = &mut it.effects.directional_feather;
    (df.on, df.widths) = (true, [0.0, 0.0, 0.0, 70.0]);
    let lum = render_row(d, it);
    // The fill reaches the frame's right edge at x = 300: the fade runs 230..300.
    assert!(lum(220) < 700, "the fill before the fade: {}", lum(220));
    assert!(lum(295) > 700, "nearly transparent at the frame's edge: {}", lum(295));
}

/// An inverted clipping path shows the graphic outside the path, so what it paints ends where
/// the path removes a side of it: the directional feather fades at that retained edge.
#[test]
fn directional_feather_fades_at_an_inverted_clips_retained_edge() {
    let (d, mut it) = image_frame(|_| image::Rgba([0, 0, 0, 255]));
    if let designcraft_doc::Content::Graphic(g) = &mut it.content {
        // The frame's right half (x = 200 to 300) is outside the path, so it is removed.
        let hole = designcraft_geom::Shape::to_path(&Rect::new(100.0, 0.0, 200.0, 200.0), 0.1);
        g.clip = Some(std::sync::Arc::new(designcraft_doc::ClippingPath {
            invert: true,
            ..designcraft_doc::ClippingPath::new(designcraft_doc::ClippingKind::PhotoshopPath, designcraft_geom::PathData::from_bezpath(&hole))
        }));
    }
    let df = &mut it.effects.directional_feather;
    (df.on, df.widths) = (true, [0.0, 0.0, 0.0, 70.0]);
    let lum = render_row(d, it);
    // What remains ends at x = 200: the 70 pt fade runs 130..200, not 230..300.
    assert!(lum(120) < 60, "solid before the fade: {}", lum(120));
    assert!(lum(195) > 600, "nearly transparent at the retained edge: {}", lum(195));
    assert!(lum(250) > 700, "the removed part of the frame: {}", lum(250));
}

/// A non-rectangular inverted clip leaves pixels inside its box, so the feather stays at the visible edge.
#[test]
fn directional_feather_keeps_a_non_rectangular_inverted_clips_pixels() {
    let (d, mut it) = image_frame(|_| image::Rgba([0, 0, 0, 255]));
    if let designcraft_doc::Content::Graphic(g) = &mut it.content {
        // A triangle whose box is the frame's right half; on the sampled row (the middle) it
        // removes x = 200 to 250 only, so the image still shows up to the frame's edge at 300.
        let mut hole = BezPath::new();
        hole.move_to((100.0, 0.0));
        hole.line_to((200.0, 0.0));
        hole.line_to((100.0, 200.0));
        hole.close_path();
        g.clip = Some(std::sync::Arc::new(designcraft_doc::ClippingPath {
            invert: true,
            ..designcraft_doc::ClippingPath::new(designcraft_doc::ClippingKind::PhotoshopPath, designcraft_geom::PathData::from_bezpath(&hole))
        }));
    }
    let df = &mut it.effects.directional_feather;
    (df.on, df.widths) = (true, [0.0, 0.0, 0.0, 70.0]);
    let lum = render_row(d, it);
    // The fade runs 230..300 at the frame's edge, not 130..200 at the triangle's box.
    assert!(lum(180) < 60, "solid before the fade: {}", lum(180));
    assert!(lum(225) > 700, "the triangle's part of the row: {}", lum(225));
    assert!(lum(295) > 600, "nearly transparent at the visible edge: {}", lum(295));
}

/// Two overlapping rectangles cover as much area as their combined box, yet an inverted
/// (even-odd) clip shows the image where they overlap, so they are not a rectangular hole.
#[test]
fn directional_feather_keeps_pixels_where_two_inverted_clip_rectangles_overlap() {
    let (d, mut it) = image_frame(|_| image::Rgba([0, 0, 0, 255]));
    if let designcraft_doc::Content::Graphic(g) = &mut it.content {
        // 150..200 x 0..200 and 100..180 x 0..125 in the frame: 10,000 each, 20,000 together,
        // the same as their box, the frame's right half. On the sampled row (the middle) they
        // overlap at 150..180 (250..280 on the page), which shows.
        let mut hole = BezPath::new();
        for (x0, y0, x1, y1) in [(150.0, 0.0, 200.0, 200.0), (100.0, 0.0, 180.0, 125.0)] {
            hole.move_to((x0, y0));
            hole.line_to((x1, y0));
            hole.line_to((x1, y1));
            hole.line_to((x0, y1));
            hole.close_path();
        }
        g.clip = Some(std::sync::Arc::new(designcraft_doc::ClippingPath {
            invert: true,
            ..designcraft_doc::ClippingPath::new(designcraft_doc::ClippingKind::PhotoshopPath, designcraft_geom::PathData::from_bezpath(&hole))
        }));
    }
    let df = &mut it.effects.directional_feather;
    (df.on, df.widths) = (true, [0.0, 0.0, 0.0, 70.0]);
    let lum = render_row(d, it);
    // The fade runs 230..300 at the frame's edge, not 130..200 at the left edge of the box.
    assert!(lum(160) < 60, "solid left of the box: {}", lum(160));
    assert!(lum(225) > 700, "hidden by one rectangle: {}", lum(225));
    assert!(lum(255) < 500, "the overlap still shows: {}", lum(255));
}

/// A triangle drawn twice in one subpath touches only its box's corners and covers as much
/// area as the box, yet an inverted (even-odd) clip shows the whole image through it.
#[test]
fn directional_feather_keeps_pixels_under_an_inverted_clip_drawn_twice() {
    let (d, mut it) = image_frame(|_| image::Rgba([0, 0, 0, 255]));
    if let designcraft_doc::Content::Graphic(g) = &mut it.content {
        // The frame's right half's triangle, twice: 2 x 10,000 = the box's 20,000.
        let mut hole = BezPath::new();
        hole.move_to((100.0, 0.0));
        for _ in 0..2 {
            hole.line_to((200.0, 0.0));
            hole.line_to((100.0, 200.0));
            hole.line_to((100.0, 0.0));
        }
        hole.close_path();
        g.clip = Some(std::sync::Arc::new(designcraft_doc::ClippingPath {
            invert: true,
            ..designcraft_doc::ClippingPath::new(designcraft_doc::ClippingKind::PhotoshopPath, designcraft_geom::PathData::from_bezpath(&hole))
        }));
    }
    let df = &mut it.effects.directional_feather;
    (df.on, df.widths) = (true, [0.0, 0.0, 0.0, 70.0]);
    let lum = render_row(d, it);
    // Nothing is cut away, so the fade runs 230..300 at the frame's edge, not 130..200.
    assert!(lum(180) < 60, "solid before the fade: {}", lum(180));
    assert!(lum(215) < 60, "inside the twice-drawn triangle: {}", lum(215));
    assert!(lum(295) > 600, "nearly transparent at the frame's edge: {}", lum(295));
}

/// Eroding keeps a half-transparent area at half coverage away from its edge and clears the
/// band along the edge.
#[test]
fn erosion_keeps_partial_coverage_and_clears_the_edge_band() {
    let half = vello_cpu::color::PremulRgba8 { r: 128, g: 128, b: 128, a: 128 };
    let pm = vello_cpu::Pixmap::from_parts(vec![half; 40 * 40], 40, 40);
    let out = erode(&pm, 5.0);
    assert_eq!(out.sample(20, 20).a, 128);
    assert_eq!(out.sample(2, 20).a, 0);
    assert_eq!(out.sample(20, 37).a, 0);
    assert_eq!(out.sample(6, 20).a, 128);
}

/// Eroding clears every pixel within the radius of a one-pixel hole, along the axes and the
/// diagonals, and keeps the pixels beyond it.
#[test]
fn erosion_clears_around_a_small_hole() {
    let opaque = vello_cpu::color::PremulRgba8 { r: 255, g: 255, b: 255, a: 255 };
    let mut data = vec![opaque; 40 * 40];
    data[20 * 40 + 20] = vello_cpu::color::PremulRgba8 { r: 0, g: 0, b: 0, a: 0 };
    let out = erode(&vello_cpu::Pixmap::from_parts(data, 40, 40), 5.0);
    for (x, y) in [(20, 20), (24, 20), (16, 20), (20, 24), (20, 16), (23, 23), (17, 17), (23, 17), (17, 23)] {
        assert_eq!(out.sample(x, y).a, 0, "({x}, {y}) is within 5 pixels of the hole");
    }
    for (x, y) in [(27, 20), (20, 13), (25, 25), (14, 14)] {
        assert_eq!(out.sample(x, y).a, 255, "({x}, {y}) is more than 5 pixels from the hole");
    }
}

/// A 200 pt frame at (100, 100) holding a 100 × 200 black image at its left edge: the right
/// half of the frame is empty, in a new document.
fn offset_image_frame() -> (designcraft_doc::Document, Item) {
    let (d, mut it) = image_frame(|_| image::Rgba([0, 0, 0, 255]));
    if let designcraft_doc::Content::Graphic(g) = &mut it.content {
        g.size = (100.0, 200.0);
    }
    (d, it)
}

/// A 200 pt frame at (100, 100) holding a 20 × 20 image with a transparent left half and an
/// opaque white right half, in a new document.
fn half_image_frame() -> (designcraft_doc::Document, Item) {
    image_frame(|x| if x < 10 { image::Rgba([0, 0, 0, 0]) } else { image::Rgba([255, 255, 255, 255]) })
}

/// A 200 pt frame at (100, 100) holding a 20 × 20 image whose pixels in column x are
/// `pixel(x)`, in a new document.
fn image_frame(pixel: impl Fn(u32) -> image::Rgba<u8>) -> (designcraft_doc::Document, Item) {
    use designcraft_doc::Document;
    use designcraft_doc::build::NewDocument;
    let mut d = Document::new(&NewDocument::default());
    let lid = d.default_layer();
    let img = image::RgbaImage::from_fn(20, 20, |x, _| pixel(x));
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    let aid = designcraft_doc::AssetId(d.alloc());
    d.assets.insert(
        aid,
        std::sync::Arc::new(designcraft_doc::Asset {
            id: aid,
            name: "half.png".into(),
            mime: "image/png".into(),
            data: designcraft_doc::AssetData::embedded(png),
            pixels: Some((20, 20)),
            ..Default::default()
        }),
    );
    let mut it = Item::new(
        designcraft_doc::ItemId(d.alloc()),
        lid,
        designcraft_doc::Shape::Rectangle,
        designcraft_geom::shapes::rectangle(Rect::new(100.0, 100.0, 300.0, 300.0)),
    );
    it.content = designcraft_doc::Content::Graphic(designcraft_doc::Graphic {
        transparency: Default::default(),
        layer_options: None,
        asset: aid,
        size: (200.0, 200.0),
        xf: Affine::translate((100.0, 100.0)),
        clip: None,
        auto_fit: Default::default(),
        fit_align: 4,
        crop: [0.0; 4],
        wrap: Default::default(),
        fill: Default::default(),
        color: None,
    });
    (d, it)
}

/// The first page with `it` added, rendered at 100%: the sum of R, G and B at x on row 200.
fn render_row(mut d: designcraft_doc::Document, it: Item) -> impl Fn(u32) -> u32 {
    d.insert_item(designcraft_doc::SpreadRef::Doc(0), it, None).unwrap();
    let cache = crate::Cache::new();
    let mut r = Renderer::new();
    r.threads = 0;
    let page = r.render_page(&d, &cache, 0, 1.0, false, &crate::RenderOptions::default()).unwrap();
    move |x: u32| {
        let p = page.pixel(x, 200);
        u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])
    }
}

/// A document with one image frame casting a drop shadow, and the frame's id.
fn shadowed_image() -> (designcraft_doc::Document, designcraft_doc::ItemId) {
    use designcraft_doc::build::NewDocument;
    use designcraft_doc::{Document, SpreadRef};
    let mut d = Document::new(&NewDocument::default());
    let lid = d.default_layer();
    let img = image::RgbaImage::from_fn(64, 48, |x, y| image::Rgba([(x * 4) as u8, (y * 5) as u8, 128, 255]));
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    let aid = designcraft_doc::AssetId(d.alloc());
    d.assets.insert(
        aid,
        Arc::new(designcraft_doc::Asset {
            id: aid,
            name: "photo.png".into(),
            mime: "image/png".into(),
            data: designcraft_doc::AssetData::embedded(png),
            pixels: Some((64, 48)),
            ..Default::default()
        }),
    );
    let id = designcraft_doc::ItemId(d.alloc());
    let mut it = Item::new(id, lid, designcraft_doc::Shape::Rectangle, designcraft_geom::shapes::rectangle(Rect::new(0.0, 0.0, 160.0, 120.0)));
    it.xf = Affine::translate((100.0, 100.0));
    it.content = designcraft_doc::Content::Graphic(designcraft_doc::Graphic {
        transparency: Default::default(),
        layer_options: None,
        asset: aid,
        size: (160.0, 120.0),
        xf: Affine::IDENTITY,
        clip: None,
        auto_fit: Default::default(),
        fit_align: 4,
        crop: [0.0; 4],
        wrap: Default::default(),
        fill: Default::default(),
        color: None,
    });
    let s = &mut it.effects.drop_shadow;
    (s.on, s.color, s.opacity, s.size, s.distance) = (true, "[Black]".into(), 0.75, 12.0, 9.0);
    d.insert_item(SpreadRef::Doc(0), it, None).unwrap();
    (d, id)
}

/// Moving a shadowed frame, or the view, by whole pixels places the kept shadow again: the
/// shadow is drawn and blurred once, and every frame matches a render that draws it afresh.
/// A new effect setting, zoom, colour or a move by part of a pixel draws it again.
#[test]
fn a_moved_shadow_is_drawn_once_and_placed_again() {
    use designcraft_doc::SpreadRef;
    let (mut d, id) = shadowed_image();
    let cache = crate::Cache::new();
    let placed = [crate::Placed { spread: SpreadRef::Doc(0), xf: Affine::IDENTITY }];
    let opts = crate::RenderOptions { background: Some([255, 255, 255, 255]), ..Default::default() };
    let mut kept = Renderer::new();
    kept.threads = 2;
    let render = |r: &mut Renderer, d: &designcraft_doc::Document, size: (u32, u32), view: Affine| r.render(d, &cache, &placed, size, view, &opts);
    let fresh = |d: &designcraft_doc::Document, size: (u32, u32), view: Affine| {
        let mut r = Renderer::new();
        r.threads = 2;
        r.render(d, &crate::Cache::new(), &placed, size, view, &opts)
    };
    let close = |a: &crate::Rendered, b: &crate::Rendered, what: &str| {
        let worst = a.pixels.iter().zip(&b.pixels).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
        assert!(a.pixels.len() == b.pixels.len() && worst <= 1, "{what}: off by {worst}");
    };
    let view = Affine::scale(1.5);
    close(&render(&mut kept, &d, (500, 450), view), &fresh(&d, (500, 450), view), "first render");
    assert_eq!(kept.kept.drawn, 1);
    for step in 1..=4 {
        let it = d.item_mut(id).unwrap();
        it.xf = Affine::translate((2.0, 4.0 / 3.0)) * it.xf;
        close(&render(&mut kept, &d, (500, 450), view), &fresh(&d, (500, 450), view), "after a move");
        // A patch of the view, as the canvas repaints after an edit.
        let patch = Affine::translate((-150.0, -140.0)) * view;
        close(&render(&mut kept, &d, (120, 90), patch), &fresh(&d, (120, 90), patch), "a patch");
        assert_eq!(kept.kept.drawn, 1, "step {step}: placed again, not drawn");
    }
    // Panning by whole pixels.
    let panned = Affine::translate((-37.0, 11.0)) * view;
    close(&render(&mut kept, &d, (500, 450), panned), &fresh(&d, (500, 450), panned), "panned");
    assert_eq!(kept.kept.drawn, 1);
    // Part of a pixel, another zoom, another size, another colour: drawn again.
    let it = d.item_mut(id).unwrap();
    it.xf = Affine::translate((0.25, 0.0)) * it.xf;
    render(&mut kept, &d, (500, 450), view);
    assert_eq!(kept.kept.drawn, 2);
    render(&mut kept, &d, (500, 450), Affine::scale(2.0));
    assert_eq!(kept.kept.drawn, 3);
    d.item_mut(id).unwrap().effects.drop_shadow.size = 20.0;
    close(&render(&mut kept, &d, (500, 450), view), &fresh(&d, (500, 450), view), "a new size");
    assert_eq!(kept.kept.drawn, 4);
    d.swatches.push(designcraft_color::Swatch::color("Extra", designcraft_color::Color::rgb8(1, 2, 3)));
    render(&mut kept, &d, (500, 450), view);
    assert_eq!(kept.kept.drawn, 5, "a swatch change drops kept images");
    // An image changed in place (its only document owner editing it).
    let asset = d.assets.values_mut().next().unwrap();
    Arc::make_mut(asset).name = "edited.png".into();
    render(&mut kept, &d, (500, 450), view);
    assert_eq!(kept.kept.drawn, 6, "an edited image drops kept images");
    // Single-threaded renders (exports) draw as before and keep nothing.
    let mut single = Renderer::new();
    single.threads = 0;
    render(&mut single, &d, (500, 450), view);
    assert_eq!(single.kept.drawn, 0);
}

/// A text frame's Spread shadow is drawn once and placed again, whole even when it was first
/// drawn with only part of the frame in view, until its text changes.
#[test]
fn a_text_frames_spread_shadow_is_kept_until_its_text_changes() {
    use designcraft_doc::build::NewDocument;
    use designcraft_doc::{Document, ParaFormat, SpreadRef};
    let mut d = Document::new(&NewDocument::default());
    let lid = d.default_layer();
    let text = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight";
    let (fid, sid) = d.add_text_frame(SpreadRef::Doc(0), Rect::new(20.0, 20.0, 200.0, 400.0), lid, text, ParaFormat::default()).unwrap();
    d.story_mut(sid).unwrap().format_chars(0..text.len(), |f| f.over.size = Some(36.0));
    let s = &mut d.item_mut(fid).unwrap().effects.drop_shadow;
    (s.on, s.color, s.opacity, s.size, s.spread, s.distance) = (true, "[Black]".into(), 1.0, 4.0, 50.0, 9.0);
    let cache = crate::Cache::new();
    let placed = [crate::Placed { spread: SpreadRef::Doc(0), xf: Affine::IDENTITY }];
    let opts = crate::RenderOptions { background: Some([255, 255, 255, 255]), ..Default::default() };
    let check = |r: &mut Renderer, d: &Document, size: (u32, u32), view: Affine| {
        let a = r.render(d, &cache, &placed, size, view, &opts);
        let mut fresh = Renderer::new();
        fresh.threads = 2;
        let b = fresh.render(d, &cache, &placed, size, view, &opts);
        let worst = a.pixels.iter().zip(&b.pixels).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
        assert!(worst <= 1, "{size:?} {view:?}: off by {worst}");
    };
    // Another test's system font scan finishing composes the story again. It finishes once, so
    // start over when it did.
    let scanned = || designcraft_fonts::FontDb::global().system_fonts_cataloged();
    let mut kept = loop {
        let before = scanned();
        let mut kept = Renderer::new();
        kept.threads = 2;
        // Only the first lines in view, then the whole frame.
        check(&mut kept, &d, (250, 80), Affine::IDENTITY);
        check(&mut kept, &d, (250, 450), Affine::IDENTITY);
        check(&mut kept, &d, (250, 200), Affine::translate((0.0, -200.0)));
        if before == scanned() {
            break kept;
        }
    };
    assert_eq!(kept.kept.drawn, 1);
    d.story_mut(sid).unwrap().insert(0, "more ");
    check(&mut kept, &d, (250, 450), Affine::IDENTITY);
    assert_eq!(kept.kept.drawn, 2, "new text draws the shadow again");
}

/// A shadow drawn while its image decodes in the background has the placeholder's shape: it
/// isn't kept, and the render once the image is decoded draws it again.
#[test]
fn a_shadow_drawn_while_its_image_decodes_is_not_kept() {
    use designcraft_doc::SpreadRef;
    let (d, _) = shadowed_image();
    let cache = crate::Cache::new();
    let placed = [crate::Placed { spread: SpreadRef::Doc(0), xf: Affine::IDENTITY }];
    let opts = crate::RenderOptions { defer_images: true, background: Some([255, 255, 255, 255]), ..Default::default() };
    let mut r = Renderer::new();
    r.threads = 2;
    r.render(&d, &cache, &placed, (500, 450), Affine::IDENTITY, &opts);
    assert!(r.images_pending());
    assert!(r.kept.entries.is_empty(), "drawn from the placeholder");
    for _ in 0..500 {
        if !r.images_pending() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        r.render(&d, &cache, &placed, (500, 450), Affine::IDENTITY, &opts);
    }
    assert!(!r.images_pending(), "the image decoded");
    assert_eq!(r.kept.entries.len(), 1, "kept once drawn from the image");
}

/// In the CMYK blend space view the ink passes keep an image per plate, placed again on a move.
#[test]
fn the_ink_passes_keep_their_shadows() {
    use designcraft_doc::SpreadRef;
    let (mut d, id) = shadowed_image();
    d.settings.blend_space = designcraft_doc::BlendSpace::Cmyk;
    let cache = crate::Cache::new();
    let placed = [crate::Placed { spread: SpreadRef::Doc(0), xf: Affine::IDENTITY }];
    let opts = crate::RenderOptions { blend_space_view: true, background: Some([255, 255, 255, 255]), ..Default::default() };
    let mut r = Renderer::new();
    r.threads = 2;
    r.render(&d, &cache, &placed, (500, 450), Affine::IDENTITY, &opts);
    // One for each ink pass, and one for the ordinary drawing around their area.
    assert_eq!(r.kept.drawn, 3);
    for _ in 0..3 {
        let it = d.item_mut(id).unwrap();
        it.xf = Affine::translate((3.0, 1.0)) * it.xf;
        r.render(&d, &cache, &placed, (500, 450), Affine::IDENTITY, &opts);
    }
    assert_eq!(r.kept.drawn, 3);
    // Renders served from the CMYK viewport snapshot count towards the expiry too.
    assert!(!r.kept.entries.is_empty());
    for _ in 0..=KEEP_RENDERS {
        r.render(&d, &cache, &placed, (500, 450), Affine::IDENTITY, &opts);
    }
    assert_eq!(r.kept.drawn, 3, "the snapshot served every render");
    assert!(r.kept.entries.is_empty(), "images unused for {KEEP_RENDERS} renders are dropped");
}

/// A view turned 90° with the frame turned back by 90° leaves the frame where it was on the
/// device, but turns the shadow's offset: the shadow is drawn again.
#[test]
fn a_turned_view_draws_the_shadow_again() {
    use designcraft_doc::SpreadRef;
    let (mut d, id) = shadowed_image();
    let cache = crate::Cache::new();
    let placed = [crate::Placed { spread: SpreadRef::Doc(0), xf: Affine::IDENTITY }];
    let opts = crate::RenderOptions { background: Some([255, 255, 255, 255]), ..Default::default() };
    let mut kept = Renderer::new();
    kept.threads = 2;
    let view = Affine::scale(1.5);
    kept.render(&d, &cache, &placed, (500, 450), view, &opts);
    assert_eq!(kept.kept.drawn, 1);
    // Exact quarter turns, so that the frame's spread → device transform stays the same.
    let (turn, back) = (Affine::new([0.0, 1.0, -1.0, 0.0, 0.0, 0.0]), Affine::new([0.0, -1.0, 1.0, 0.0, 0.0, 0.0]));
    let it = d.item_mut(id).unwrap();
    it.xf = back * it.xf;
    assert_eq!((view * turn * it.xf).as_coeffs(), (view * Affine::translate((100.0, 100.0))).as_coeffs());
    let turned = view * turn;
    let image = kept.render(&d, &cache, &placed, (500, 450), turned, &opts);
    let mut r = Renderer::new();
    r.threads = 2;
    let fresh = r.render(&d, &crate::Cache::new(), &placed, (500, 450), turned, &opts);
    let worst = image.pixels.iter().zip(&fresh.pixels).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
    assert!(worst <= 1, "off by {worst}");
    assert_eq!(kept.kept.drawn, 2);
}

/// A feathered object fades to transparent at its edge, its bevel and inner glow included: where
/// the feather shows what is behind the object, the highlight and shadow leave it as it is.
#[test]
fn feathers_fade_the_inner_effects_with_the_object() {
    use designcraft_doc::build::NewDocument;
    use designcraft_doc::{Document, Fill, SpreadRef};
    let doc = |image: bool, feather: u8, inner: u8| {
        let mut d = Document::new(&NewDocument::default());
        let lid = d.default_layer();
        let mut back = Item::new(
            designcraft_doc::ItemId(d.alloc()),
            lid,
            designcraft_doc::Shape::Rectangle,
            designcraft_geom::shapes::rectangle(Rect::new(50.0, 50.0, 350.0, 350.0)),
        );
        back.fill = Fill::swatch("C=0 M=100 Y=0 K=0");
        d.insert_item(SpreadRef::Doc(0), back, None).unwrap();
        let mut it = Item::new(
            designcraft_doc::ItemId(d.alloc()),
            lid,
            designcraft_doc::Shape::Rectangle,
            designcraft_geom::shapes::rectangle(Rect::new(100.0, 100.0, 300.0, 300.0)),
        );
        if image {
            let img = image::RgbaImage::from_pixel(20, 20, image::Rgba([40, 160, 90, 255]));
            let mut png = Vec::new();
            img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
            let aid = designcraft_doc::AssetId(d.alloc());
            d.assets.insert(
                aid,
                std::sync::Arc::new(designcraft_doc::Asset {
                    id: aid,
                    name: "green.png".into(),
                    mime: "image/png".into(),
                    data: designcraft_doc::AssetData::embedded(png),
                    pixels: Some((20, 20)),
                    ..Default::default()
                }),
            );
            it.content = designcraft_doc::Content::Graphic(designcraft_doc::Graphic {
                transparency: Default::default(),
                layer_options: None,
                asset: aid,
                size: (200.0, 200.0),
                xf: Affine::translate((100.0, 100.0)),
                clip: None,
                auto_fit: Default::default(),
                fit_align: 4,
                crop: [0.0; 4],
                wrap: Default::default(),
                fill: Default::default(),
                color: None,
            });
        } else {
            it.fill = Fill::swatch("C=100 M=0 Y=0 K=0");
        }
        let e = &mut it.effects;
        match feather {
            0 => e.feather = 30.0,
            1 => (e.directional_feather.on, e.directional_feather.widths) = (true, [30.0; 4]),
            _ => e.gradient_feather.on = true,
        }
        match inner {
            0 => {}
            1 => (e.bevel.on, e.bevel.size) = (true, 12.0),
            2 => (e.inner_glow.on, e.inner_glow.color, e.inner_glow.opacity, e.inner_glow.size) = (true, "[Paper]".into(), 1.0, 20.0),
            3 => {
                (e.inner_glow.on, e.inner_glow.color, e.inner_glow.opacity, e.inner_glow.size) = (true, "[Black]".into(), 1.0, 20.0);
                e.inner_glow.center = true;
            }
            _ => {
                (e.satin.on, e.satin.color, e.satin.opacity) = (true, "[Black]".into(), 1.0);
                (e.satin.distance, e.satin.invert) = (0.0, true);
            }
        }
        d.insert_item(SpreadRef::Doc(0), it, None).unwrap();
        d
    };
    let px = |d: &Document, threads: u16, x: u32| {
        let mut r = Renderer::new();
        r.threads = threads;
        r.render_page(d, &crate::Cache::new(), 0, 1.0, false, &crate::RenderOptions::default()).unwrap().pixel(x, 200)
    };
    let diff = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).map(|(p, q)| u32::from(p.abs_diff(q))).sum::<u32>();
    for image in [false, true] {
        for feather in 0..3 {
            for threads in [0, 4] {
                let plain = doc(image, feather, 0);
                // The object's faded edges: the left and right ones for the basic and directional
                // feathers, the right one for the gradient feather (opaque on the left).
                let edges: &[u32] = if feather == 2 { &[299] } else { &[100, 299] };
                for &x in edges {
                    let behind = px(&plain, threads, 70);
                    let faded = px(&plain, threads, x);
                    assert!(diff(faded, behind) < 40, "image {image} feather {feather}: the edge at {x} shows what is behind");
                    for inner in [1, 2, 3, 4] {
                        let with = px(&doc(image, feather, inner), threads, x);
                        assert!(
                            diff(with, faded) < 30,
                            "image {image} feather {feather} inner {inner} threads {threads}: {with:?} over the faded edge at {x}, {faded:?} without"
                        );
                    }
                }
                // Inside the bevel and glow bands the effect still shows, faded with the object
                // where the feather reaches.
                let inside = px(&plain, threads, 110);
                for inner in [1, 2] {
                    let with = px(&doc(image, feather, inner), threads, 110);
                    assert!(
                        diff(with, inside) > 0,
                        "image {image} feather {feather} inner {inner} threads {threads}: {with:?} at 110, {inside:?} without the effect"
                    );
                }
            }
        }
    }
}

/// A hardened outer glow grows by the item's transform's largest stretch, so a scaled item's glow
/// grows with it. The multithreaded renderer draws the glow offscreen, cropped to its reach,
/// and that reach scales too.
#[test]
fn a_scaled_items_hard_glow_is_not_cropped() {
    use designcraft_doc::build::NewDocument;
    use designcraft_doc::{Document, SpreadRef};
    let mut d = Document::new(&NewDocument::default());
    let lid = d.default_layer();
    let mut it = Item::new(
        designcraft_doc::ItemId(d.alloc()),
        lid,
        designcraft_doc::Shape::Rectangle,
        designcraft_geom::shapes::rectangle(Rect::new(50.0, 50.0, 90.0, 90.0)),
    );
    it.xf = Affine::scale(3.0);
    it.fill = designcraft_doc::Fill::swatch(designcraft_color::swatch::BLACK);
    let g = &mut it.effects.outer_glow;
    (g.on, g.color, g.opacity, g.size, g.spread) = (true, designcraft_color::swatch::BLACK.into(), 1.0, 20.0, 100.0);
    // max_scale's own cases: a plain scale, a rotation and a shear.
    assert_eq!(max_scale(it.xf), Some(3.0));
    assert!((max_scale(Affine::rotate(0.7)).unwrap() - 1.0).abs() < 1e-12);
    assert!((max_scale(Affine::skew(1.0, 0.0)).unwrap() - (1.0 + 5f64.sqrt()) / 2.0).abs() < 1e-12);
    assert_eq!(max_scale(Affine::scale(f64::INFINITY)), None);
    // The 20 pt growth is 60 pt on the spread: the glow covers 90..330.
    assert_eq!(outset_scaled(&it, 3.0), outset(&it) + 40.0);
    d.insert_item(SpreadRef::Doc(0), it, None).unwrap();
    let cache = crate::Cache::new();
    for threads in [0, 2] {
        let mut r = Renderer::new();
        r.threads = threads;
        let page = r.render_page(&d, &cache, 0, 1.0, false, &crate::RenderOptions::default()).unwrap();
        let p = page.pixel(100, 210);
        let lum = u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]);
        assert!(lum < 200, "{threads} threads: the glow 50 pt left of the scaled square is drawn, luminance {lum}");
    }
}

/// Culling measures a scaled item's stroke and hardened glow as they are drawn, through its
/// transform, so a view (or a repaint patch) that shows only that part still draws it.
#[test]
fn a_scaled_items_hard_glow_and_stroke_are_not_culled() {
    use designcraft_doc::build::NewDocument;
    use designcraft_doc::{Document, SpreadRef};
    let square = |glow: bool| {
        let mut d = Document::new(&NewDocument::default());
        let lid = d.default_layer();
        let mut it = Item::new(
            designcraft_doc::ItemId(d.alloc()),
            lid,
            designcraft_doc::Shape::Rectangle,
            designcraft_geom::shapes::rectangle(Rect::new(50.0, 50.0, 90.0, 90.0)),
        );
        it.xf = Affine::scale(3.0);
        it.fill = designcraft_doc::Fill::swatch(designcraft_color::swatch::BLACK);
        if glow {
            let g = &mut it.effects.outer_glow;
            (g.on, g.color, g.opacity, g.size, g.spread) = (true, designcraft_color::swatch::BLACK.into(), 1.0, 20.0, 100.0);
        } else {
            (it.stroke.swatch, it.stroke.weight) = (designcraft_color::swatch::BLACK.into(), 20.0);
        }
        d.insert_item(SpreadRef::Doc(0), it, None).unwrap();
        d
    };
    let cache = crate::Cache::new();
    let opts = crate::RenderOptions { background: Some([255, 255, 255, 255]), ..Default::default() };
    // The square covers 150..270 on the spread. Its glow grows 60 pt (to 90), past the
    // unscaled 33 pt reach; its 20 pt stroke is 60 pt wide (to 120), past the unscaled 22 pt.
    for (glow, x) in [(true, 95.0), (false, 123.0)] {
        let d = square(glow);
        for threads in [0, 2] {
            let mut r = Renderer::new();
            r.threads = threads;
            let place = [crate::Placed { spread: SpreadRef::Doc(0), xf: Affine::IDENTITY }];
            let image = r.render(&d, &cache, &place, (4, 20), Affine::translate((-x, -200.0)), &opts);
            let p = image.pixel(1, 10);
            let lum = u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]);
            assert!(lum < 200, "glow {glow}, {threads} threads: the view at x {x} shows the scaled square's edge, luminance {lum}");
        }
    }
}

/// The box of an object with a shadow, which an exported selection is cut to, holds the whole shadow and has no room on the
/// sides the shadow doesn't fall on: for the object's own angle, the document's light and the shadow of a level.
#[test]
fn the_box_of_a_shadowed_object_follows_its_shadow() {
    use designcraft_doc::build::NewDocument;
    use designcraft_doc::{Document, SpreadRef};
    let square = Rect::new(100.0, 100.0, 140.0, 140.0);
    for case in ["own angle", "global light", "fill level"] {
        let mut d = Document::new(&NewDocument::default());
        let (id, lid) = (designcraft_doc::ItemId(d.alloc()), d.default_layer());
        let mut it = Item::new(id, lid, designcraft_doc::Shape::Rectangle, designcraft_geom::shapes::rectangle(square));
        it.fill = designcraft_doc::Fill::swatch(designcraft_color::swatch::BLACK);
        d.settings.global_light = if case == "global light" { 135.0 } else { -45.0 };
        let s = if case == "fill level" { &mut it.levels.fill.effects.drop_shadow } else { &mut it.effects.drop_shadow };
        (s.on, s.color, s.opacity, s.size, s.spread) = (true, designcraft_color::swatch::BLACK.into(), 1.0, 4.0, 0.0);
        (s.distance, s.global_light, s.angle) = (30.0, case == "global light", if case == "global light" { -45.0 } else { 135.0 });
        d.insert_item(SpreadRef::Doc(0), it, None).unwrap();

        let (cache, mut r) = (crate::Cache::new(), Renderer::new());
        r.threads = 0;
        let opts = RenderOptions { paper: false, printing_only: true, ..Default::default() };
        let bounds = crate::items_visual_bounds(&d, &cache, SpreadRef::Doc(0), &[id], &opts).unwrap();
        // Down and to the right: nothing is left free on the other two sides.
        assert!((bounds.x0 - square.x0).abs() < 1e-6 && (bounds.y0 - square.y0).abs() < 1e-6, "{case}: {bounds:?}");

        let canvas = Rect::new(0.0, 0.0, 300.0, 300.0);
        let img = r.render_spread_rect_on(&d, &cache, SpreadRef::Doc(0), canvas, 1.0, &opts).unwrap();
        let painted = (0..img.height).flat_map(|y| (0..img.width).map(move |x| (x, y))).filter(|(x, y)| img.pixel(*x, *y)[3] > 0);
        let ink =
            painted.map(|(x, y)| Rect::new(f64::from(x), f64::from(y), f64::from(x) + 1.0, f64::from(y) + 1.0)).reduce(|a, b| a.union(b)).unwrap();
        assert!(ink.x1 > square.x1 && ink.y1 > square.y1, "{case}, the shadow is drawn: {ink:?}");
        // A pixel of slack: ink covers whole pixels.
        assert!(bounds.inflate(1.0, 1.0).contains_rect(ink), "{case}: {bounds:?} / {ink:?}");
    }
}
