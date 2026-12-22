//! Pixel values: the ones PhotoCraft's compositor is held to, and each blend mode that the random
//! trees leave out.

use craft_psd::{BlendMode, ColorMode, LayerSpec, MaskSpec, PixelData, PsdBuilder, Rect, TaggedBlock};
use designcraft_psd_composite::{Samples, Visibility, composite};

/// The colour of `above`, set up by `spec`, over an opaque `below`: a one-pixel file of `mode`.
/// Colours are as the file stores them, so CMYK is given as the inverse of its inks.
fn over(mode: ColorMode, below: &[u8], above: &[u8], alpha: u8, spec: impl FnOnce(&mut LayerSpec)) -> Vec<u8> {
    let layer = |name: &str, color: &[u8], alpha: u8| {
        let invert = |v: &u8| if mode == ColorMode::Cmyk { 255 - v } else { *v };
        let samples = color.iter().map(invert).chain([alpha]).collect();
        let pixels = match mode {
            ColorMode::Grayscale => PixelData::GrayA8(samples),
            ColorMode::Cmyk => PixelData::Cmyka8(samples),
            _ => PixelData::Rgba8(samples),
        };
        LayerSpec::new(name, 0, 0, 1, 1, pixels)
    };
    let mut b = PsdBuilder::new(1, 1).color_mode(mode);
    b.push_layer(layer("below", below, 255));
    let mut top = layer("above", above, alpha);
    spec(&mut top);
    b.push_layer(top);
    let file = b.build().unwrap();
    let picture = composite(&file, &Visibility::saved(&file)).unwrap();
    let Samples::U8(mut samples) = picture.samples else { panic!("8-bit samples expected") };
    assert_eq!(samples.pop(), Some(255));
    samples
}

#[track_caller]
fn assert_near(got: &[u8], want: &[u8], tolerance: u8, what: &str) {
    assert!(got.len() == want.len() && got.iter().zip(want).all(|(g, w)| g.abs_diff(*w) <= tolerance), "{what}: {got:?}, expected {want:?}");
}

/// The measured values of PhotoCraft's `special_eight_fill_matches_photoshop`: the modes in which
/// Fill is part of the blend, at three Fills.
#[test]
fn fill_matches_the_measured_values() {
    use BlendMode::*;
    let (below, above) = ([200, 150, 100], [100, 180, 220]);
    let (below2, above2) = ([60, 120, 180], [210, 90, 30]);
    type Rgb = [u8; 3];
    let measured: [(BlendMode, [Rgb; 3]); 8] = [
        (ColorBurn, [[176, 132, 88], [51, 94, 159], [30, 0, 33]]),
        (LinearBurn, [[122, 112, 82], [49, 79, 124], [26, 0, 11]]),
        (ColorDodge, [[249, 232, 176], [76, 132, 186], [156, 163, 197]]),
        (LinearDodge, [[250, 240, 210], [113, 143, 188], [217, 187, 202]]),
        (VividLight, [[193, 188, 157], [71, 109, 162], [117, 81, 80]]),
        (LinearLight, [[171, 202, 192], [100, 100, 130], [183, 63, 33]]),
        (HardMix, [[245, 225, 165], [65, 105, 166], [102, 0, 47]]),
        (Difference, [[150, 60, 10], [7, 97, 172], [97, 53, 158]]),
    ];
    for (mode, [half, quarter, most]) in measured {
        for (below, above, fill, want) in [(below, above, 128, half), (below2, above2, 64, quarter), (below2, above2, 191, most)] {
            let got = over(ColorMode::Rgb, &below, &above, 255, |l| {
                l.blend_mode = mode;
                l.fill_opacity = Some(fill);
            });
            // Hard Mix divides by what Fill leaves, which magnifies the rounding of the values.
            assert_near(&got, &want, if mode == HardMix { 3 } else { 1 }, &format!("{mode:?} at Fill {fill}"));
        }
    }
}

/// The measured values of PhotoCraft's `text_gamma_lightens_dark_edges`: the edge of blue type on
/// gray. The same pixels in another layer mix evenly.
#[test]
fn type_edges_match_the_measured_values() {
    let edge =
        |alpha: u8, key: [u8; 4]| over(ColorMode::Rgb, &[129; 3], &[0, 51, 153], alpha, |l| l.extra_blocks.push(TaggedBlock::new(key, Vec::new())));
    assert_near(&edge(175, *b"TySh"), &[57, 80, 146], 1, "69% covered");
    assert_near(&edge(239, *b"TySh"), &[13, 57, 152], 1, "94% covered");
    assert_near(&edge(175, *b"cust"), &[40, 75, 145], 1, "not type");
}

/// The cases of PhotoCraft's `hard_mix_edges_match_photoshop`, which hold for inks too.
#[test]
fn hard_mix_extremes_match_the_reference() {
    for (below, above, want) in [(255, 0, 255), (0, 255, 0), (153, 153, 255), (76, 76, 0)] {
        for (mode, channels) in [(ColorMode::Grayscale, 1), (ColorMode::Rgb, 3), (ColorMode::Cmyk, 4)] {
            let got = over(mode, &vec![below; channels], &vec![above; channels], 255, |l| l.blend_mode = BlendMode::HardMix);
            assert_eq!(got, vec![want; channels], "{mode:?}: {above} over {below}");
        }
    }
}

/// One value of every blend mode that the random trees leave out, worked out from its formula. The
/// modes that work channel by channel give each ink what they give a colour channel.
#[test]
fn every_blend_mode_gives_its_value() {
    use BlendMode::*;
    let (below, above) = ([200, 150, 100], [60, 180, 90]);
    let by_channel = [
        (ColorBurn, [21, 106, 0]),
        (LinearBurn, [5, 75, 0]),
        (Lighten, [200, 180, 100]),
        (ColorDodge, [255, 255, 155]),
        (LinearDodge, [255, 255, 190]),
        (Overlay, [171, 193, 71]),
        (SoftLight, [177, 169, 82]),
        (VividLight, [138, 255, 35]),
        (LinearLight, [65, 255, 25]),
        (PinLight, [120, 150, 100]),
        (HardMix, [255, 255, 0]),
        (Exclusion, [166, 118, 119]),
        (Subtract, [140, 0, 10]),
        (Divide, [255, 213, 255]),
    ];
    let whole_colour = [
        (DarkerColor, [60, 180, 90]),
        (LighterColor, [200, 150, 100]),
        (Hue, [98, 198, 123]),
        (Saturation, [208, 148, 88]),
        (Color, [85, 205, 115]),
        (Luminosity, [175, 125, 75]),
    ];
    for (mode, want) in by_channel.into_iter().chain(whole_colour) {
        let got = over(ColorMode::Rgb, &below, &above, 255, |l| l.blend_mode = mode);
        assert_near(&got, &want, 1, &format!("{mode:?}"));
    }
    for (mode, [r, g, b]) in by_channel {
        let got = over(ColorMode::Cmyk, &[200, 150, 100, 200], &[60, 180, 90, 60], 255, |l| l.blend_mode = mode);
        assert_near(&got, &[r, g, b, r], 1, &format!("{mode:?} on inks"));
    }
}

/// 16-bit samples are not reduced to 8 bits anywhere: an opaque layer comes back as stored, and a
/// mix is right to the last bit.
#[test]
fn sixteen_bit_samples_keep_their_precision() {
    let below: [u16; 4] = [1, 12_345, 65_534, 65_535];
    let above: [u16; 4] = [60_000, 300, 20_001, 20_000];
    let layer = |name: &str, p: [u16; 4]| LayerSpec::new(name, 0, 0, 1, 1, PixelData::Rgba16(p.to_vec()));
    let mut b = PsdBuilder::new(1, 1).depth(16);
    b.push_layer(layer("below", below));
    b.push_layer(layer("above", above));
    let file = b.build().unwrap();
    let mut v = Visibility::saved(&file);
    let Samples::U16(mixed) = composite(&file, &v).unwrap().samples else { panic!("16-bit samples expected") };
    let k = f64::from(above[3]) / 65535.0;
    for i in 0..3 {
        let want = f64::from(below[i]) * (1.0 - k) + f64::from(above[i]) * k;
        assert!((f64::from(mixed[i]) - want).abs() <= 1.0, "channel {i}: {} for {want}", mixed[i]);
    }
    v.set(1, false);
    assert_eq!(composite(&file, &v).unwrap().samples, Samples::U16(below.to_vec()));
}

/// A masked layer of more pixels than are drawn at a time, partly off the canvas, equals the same
/// content cut into small layers that don't touch each other's pixels.
#[test]
fn a_large_layer_equals_its_pieces() {
    const CANVAS: (u32, u32) = (640, 460);
    let whole = Rect::from_xywh(-30, -20, 700, 520);
    let masked = Rect::from_xywh(41, 33, 590, 401);
    let inside = |r: Rect, x: i32, y: i32| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
    let mask = |x: i32, y: i32| if inside(masked, x, y) { (x * 5 + y * 3) as u8 } else { 255 };
    let each = |r: Rect| (r.top..r.bottom).flat_map(move |y| (r.left..r.right).map(move |x| (x, y)));
    let piece = |r: Rect, mask_rect: Rect| {
        let pixels = each(r).flat_map(|(x, y)| [(x * 7 + y) as u8, (x + y * 11) as u8]).collect();
        let mut spec = LayerSpec::new("piece", r.left, r.top, r.width() as u32, r.height() as u32, PixelData::GrayA8(pixels));
        spec.opacity = 200;
        let data = each(mask_rect).map(|(x, y)| mask(x, y)).collect();
        spec.mask = Some(MaskSpec { rect: mask_rect, data, default_color: 255, disabled: false });
        spec
    };
    let composited = |pieces: Vec<LayerSpec>| {
        let mut b = PsdBuilder::new(CANVAS.0, CANVAS.1).color_mode(ColorMode::Grayscale);
        b.push_layer(LayerSpec::new("below", 0, 0, CANVAS.0, CANVAS.1, PixelData::Solid(Box::new(PixelData::GrayA8(vec![90, 255])))));
        for spec in pieces {
            b.push_layer(spec);
        }
        let file = b.build().unwrap();
        composite(&file, &Visibility::saved(&file)).unwrap().samples
    };
    let mut pieces = Vec::new();
    for top in (whole.top..whole.bottom).step_by(100) {
        for left in (whole.left..whole.right).step_by(100) {
            let r = Rect { top, left, bottom: whole.bottom.min(top + 100), right: whole.right.min(left + 100) };
            pieces.push(piece(r, r));
        }
    }
    let (one, many) = (composited(vec![piece(whole, masked)]), composited(pieces));
    assert!(one == many);
}
