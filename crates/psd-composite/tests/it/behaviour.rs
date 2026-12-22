//! What a program that shows or hides layers relies on.

use std::cell::Cell;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use craft_psd::descriptor::{Descriptor, UnicodeString, Value, VersionedDescriptor};
use craft_psd::fixtures::Grid;
use craft_psd::metadata::{MetadataItem, write_shmd};
use craft_psd::{
    BlendMode, ChannelData, ColorMode, Compression, GroupSpec, ImageResource, LayerMask, LayerRecord, LayerSpec, MaskData, MaskParameters, MaskSpec,
    PixelData, PsdBuilder, PsdError, PsdFile, ReadAt, RealMask, Rect, SectionType, Source, TaggedBlock, Version,
};
use designcraft_psd_composite::{
    Composite, Error, LayerComps, Limits, MAX_GROUP_DEPTH, Reason, Samples, Visibility, approximations, composite, composite_within,
};

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const CLEAR: [u8; 4] = [255, 255, 255, 0];

fn solid(name: &str, w: u32, color: [u8; 4]) -> LayerSpec {
    LayerSpec::new(name, 0, 0, w, 1, PixelData::Rgba8(color.repeat(w as usize)))
}

/// A layer stored without pixels, as fills and adjustments can be.
fn empty(name: &str, key: [u8; 4], data: Vec<u8>) -> LayerSpec {
    LayerSpec { extra_blocks: vec![TaggedBlock::new(key, data)], ..LayerSpec::new(name, 0, 0, 0, 0, PixelData::Rgba8(Vec::new())) }
}

fn bytes(c: &Composite) -> &[u8] {
    let Samples::U8(v) = &c.samples else { panic!("8-bit samples expected") };
    v
}

fn pixels(c: &Composite) -> Vec<[u8; 4]> {
    bytes(c).as_chunks::<4>().0.to_vec()
}

fn saved(file: &PsdFile) -> Composite {
    composite(file, &Visibility::saved(file)).unwrap()
}

fn hiding(file: &PsdFile, name: &str) -> Visibility {
    let mut v = Visibility::saved(file);
    let index = file.layers().iter().position(|l| l.name() == name).unwrap();
    assert!(v.set(index, false));
    v
}

/// The layers, as saved, give back the merged picture stored in the file, and the layers whose
/// shadow that picture leaves out are the only ones reported.
#[test]
fn saved_visibility_gives_the_merged_picture() {
    let grid = Grid { width: 120, height: 90, layers: 14, cols: 4 };
    let file = grid.build(Version::Psd).unwrap();
    let picture = saved(&file);
    assert!(bytes(&picture) == file.composite_rgba8().unwrap().data);
    let reported: Vec<String> = picture.approximated.iter().map(|a| file.layers()[a.layer].name()).collect();
    let shadowed: Vec<String> = (0..grid.layers).filter(|i| grid.layer(*i).unwrap().shadow).map(Grid::layer_name).collect();
    assert!(!shadowed.is_empty());
    assert_eq!(reported, shadowed);
    assert!(picture.approximated.iter().all(|a| a.reasons == [Reason::Effects]));
}

/// Hiding a group hides what is in it and leaves the choices inside as they were.
#[test]
fn a_hidden_group_hides_its_layers() {
    let mut b = PsdBuilder::new(1, 1);
    b.push_layer(solid("red", 1, RED));
    b.begin_group(GroupSpec::new("outer"));
    b.begin_group(GroupSpec::new("inner"));
    b.push_layer(solid("blue", 1, BLUE));
    b.end_group().unwrap();
    b.end_group().unwrap();
    let file = b.build().unwrap();
    assert_eq!(pixels(&saved(&file)), [BLUE]);
    let v = hiding(&file, "outer");
    assert_eq!(pixels(&composite(&file, &v).unwrap()), [RED]);
    let blue = file.layers().iter().position(|l| l.name() == "blue").unwrap();
    assert_eq!(v.get(blue), Some(true));
}

/// A clipped layer shows only where its base does, goes with it, and does not fall through to
/// the layer under a hidden base.
#[test]
fn clipped_layers_follow_their_base() {
    let mut b = PsdBuilder::new(2, 1);
    b.push_layer(solid("red", 2, RED));
    b.push_layer(solid("base", 1, GREEN));
    b.push_layer(LayerSpec { clipping: true, ..solid("clipped", 2, BLUE) });
    let file = b.build().unwrap();
    assert_eq!(pixels(&saved(&file)), [BLUE, RED]);
    assert_eq!(pixels(&composite(&file, &hiding(&file, "base")).unwrap()), [RED, RED]);
    assert_eq!(pixels(&composite(&file, &hiding(&file, "clipped")).unwrap()), [GREEN, RED]);
}

/// Layers clipped to a pass-through group, or to an adjustment layer, cover what they are clipped
/// to and nothing else.
#[test]
fn layers_clip_to_groups_and_adjustments() {
    let clipped = || LayerSpec { clipping: true, ..solid("clipped", 1, BLUE) };
    let mut b = PsdBuilder::new(3, 1);
    b.push_layer(solid("red", 2, RED));
    b.begin_group(GroupSpec::new("group"));
    b.push_layer(solid("green", 1, GREEN));
    b.end_group().unwrap();
    b.push_layer(LayerSpec { clipping: true, ..solid("clipped", 3, BLUE) });
    let picture = saved(&b.build().unwrap());
    assert_eq!(pixels(&picture), [BLUE, RED, CLEAR]);
    assert!(picture.approximated.is_empty());

    // Type mixes its edges with what is below it, so a group with type is not the same by itself.
    let mut b = PsdBuilder::new(1, 1);
    b.begin_group(GroupSpec::new("group"));
    b.push_layer(LayerSpec { extra_blocks: vec![TaggedBlock::new(*b"TySh", Vec::new())], ..solid("type", 1, GREEN) });
    b.end_group().unwrap();
    b.push_layer(clipped());
    let picture = saved(&b.build().unwrap());
    assert_eq!(pixels(&picture), [BLUE]);
    assert_eq!(picture.approximated.iter().flat_map(|a| a.reasons.clone()).collect::<Vec<_>>(), [Reason::BlendMode]);

    let mut b = PsdBuilder::new(3, 1);
    b.push_layer(solid("red", 2, RED));
    b.push_layer(empty("invert", *b"nvrt", Vec::new()));
    b.push_layer(clipped());
    b.push_layer(LayerSpec { left: 2, ..clipped() });
    let picture = saved(&b.build().unwrap());
    assert_eq!(pixels(&picture), [BLUE, RED, CLEAR]);
    assert_eq!(picture.approximated.len(), 1);
}

/// A type layer stored without pixels is missed only when it has text.
#[test]
fn type_without_pixels_is_missed_when_it_has_text() {
    let reasons = |text: &str| {
        // Version 1, the transform, text version 50 and descriptor version 16.
        let mut data = vec![0, 1];
        data.extend([1.0f64, 0.0, 0.0, 1.0, 0.0, 0.0].iter().flat_map(|v| v.to_be_bytes()));
        data.extend([0, 50, 0, 0, 0, 16]);
        data.extend(Descriptor::new("TxLr").with("Txt ", Value::Text(UnicodeString::new_nul(text))).to_bytes());
        let mut b = PsdBuilder::new(1, 1);
        b.push_layer(empty("type", *b"TySh", data));
        saved(&b.build().unwrap()).approximated.iter().flat_map(|a| a.reasons.clone()).collect::<Vec<_>>()
    };
    assert_eq!(reasons(" \r"), []);
    assert_eq!(reasons("word"), [Reason::MissingPixels]);
}

/// A pass-through group that holds an adjustment layer and is the base of a clipping group leaves
/// the layers beneath it alone, whatever the modes inside.
#[test]
fn a_clip_base_with_an_adjustment_is_rendered_by_itself() {
    let gray = [128, 128, 128, 255];
    let mut b = PsdBuilder::new(2, 1);
    b.push_layer(solid("below", 2, gray));
    b.begin_group(GroupSpec::new("group"));
    b.push_layer(LayerSpec { blend_mode: BlendMode::Multiply, ..solid("multiply", 2, gray) });
    b.push_layer(empty("invert", *b"nvrt", Vec::new()));
    b.end_group().unwrap();
    b.push_layer(LayerSpec { left: 1, clipping: true, ..solid("clipped", 1, BLUE) });
    assert_eq!(pixels(&saved(&b.build().unwrap())), [gray, BLUE]);
}

/// A shape's stroke belongs above the layers clipped to it, but is stored in one picture with the
/// fill: reported when there is such a stroke and such a layer.
#[test]
fn a_stroke_under_clipped_layers_is_reported() {
    let stroke = |on: bool| VersionedDescriptor::new(Descriptor::new("strokeStyle").with("strokeEnabled", Value::Boolean(on))).to_bytes();
    let shape = |on: bool| LayerSpec {
        extra_blocks: vec![
            TaggedBlock::new(*b"vmsk", vec![0, 0, 0, 3, 0, 0, 0, 0]),
            TaggedBlock::new(*b"SoCo", Vec::new()),
            TaggedBlock::new(*b"vstk", stroke(on)),
        ],
        ..solid("shape", 1, RED)
    };
    let clipped = |visible: bool| LayerSpec { clipping: true, visible, ..solid("clipped", 1, BLUE) };
    for (on, visible, expected) in [(true, true, vec![Reason::Stroke]), (false, true, vec![]), (true, false, vec![])] {
        let mut b = PsdBuilder::new(1, 1);
        b.push_layer(shape(on));
        b.push_layer(clipped(visible));
        let reported: Vec<Reason> = saved(&b.build().unwrap()).approximated.into_iter().flat_map(|a| a.reasons).collect();
        assert_eq!(reported, expected, "stroke {on}, clipped layer {visible}");
    }
}

/// Which of the stored mask channels applies: the user's own, or both masks rendered into one
/// while the vector mask is on, and what is reported when that rendering is missing.
#[test]
fn the_right_mask_channel_applies() {
    fn mask(rec: &mut LayerRecord) -> &mut LayerMask {
        let MaskData::Mask(m) = &mut rec.mask else { panic!("the layer has a mask") };
        m
    }
    fn vector(rec: &mut LayerRecord, flags: u8) {
        rec.blocks.push(TaggedBlock::new(*b"vmsk", vec![0, 0, 0, 3, 0, 0, 0, flags]));
    }
    fn user_mask_beside_it(rec: &mut LayerRecord) {
        let rect = mask(rec).rect;
        mask(rec).real = Some(RealMask { flags: 0, background: 0, rect });
        rec.channels.push(ChannelData::encode(-3, Compression::Raw, &[200], 1, 1, 8, Version::Psd).unwrap());
    }
    fn parameters(rec: &mut LayerRecord, parameters: MaskParameters) {
        mask(rec).parameters = Some(parameters);
    }
    const OFF: u8 = 4;
    const RENDERED: u8 = 8;
    // The channel of the user's mask, or of both, holds 100.
    type Case = (&'static str, fn(&mut LayerRecord), u8, &'static [Reason]);
    let cases: [Case; 14] = [
        ("user mask", |_| {}, 100, &[]),
        ("disabled", |r| mask(r).flags = LayerMask::FLAG_DISABLED, 255, &[]),
        ("no density", |r| parameters(r, MaskParameters { user_density: Some(0), ..Default::default() }), 255, &[]),
        ("half density", |r| parameters(r, MaskParameters { user_density: Some(128), ..Default::default() }), 177, &[]),
        (
            "half density outside the mask",
            |r| {
                mask(r).rect = Rect::from_xywh(5, 5, 1, 1);
                parameters(r, MaskParameters { user_density: Some(128), ..Default::default() });
            },
            127,
            &[],
        ),
        (
            "unreadable record without a channel",
            |r| {
                r.channels.retain(|c| c.id != -2);
                r.mask = MaskData::Raw(vec![1, 2, 3]);
            },
            255,
            &[Reason::Mask],
        ),
        ("missing channel", |r| r.channels.retain(|c| c.id != -2), 255, &[Reason::Mask]),
        (
            "missing channel that would hide nothing",
            |r| {
                r.channels.retain(|c| c.id != -2);
                *mask(r) = LayerMask::new(Rect::default(), 255, 0);
            },
            255,
            &[],
        ),
        ("feather", |r| parameters(r, MaskParameters { user_feather: Some(2.0), ..Default::default() }), 100, &[Reason::Mask]),
        (
            "vector mask rendered",
            |r| {
                vector(r, 0);
                mask(r).flags = RENDERED;
            },
            100,
            &[],
        ),
        (
            "vector mask rendered but off",
            |r| {
                vector(r, OFF);
                mask(r).flags = RENDERED;
            },
            255,
            &[],
        ),
        (
            "both rendered",
            |r| {
                vector(r, 0);
                user_mask_beside_it(r);
            },
            100,
            &[],
        ),
        (
            "both rendered, vector mask off",
            |r| {
                vector(r, OFF);
                user_mask_beside_it(r);
            },
            200,
            &[],
        ),
        ("vector mask not rendered", |r| vector(r, 0), 100, &[Reason::VectorMask]),
    ];
    let mut b = PsdBuilder::new(1, 1);
    let spec = MaskSpec { rect: Rect::from_xywh(0, 0, 1, 1), data: vec![100], default_color: 0, disabled: false };
    b.push_layer(LayerSpec { mask: Some(spec), ..solid("red", 1, RED) });
    let file = b.build().unwrap();
    for (name, change, alpha, reasons) in cases {
        let mut file = file.clone();
        change(&mut file.layers_mut()[0]);
        let picture = saved(&file);
        assert_eq!(pixels(&picture), [[255, 0, 0, alpha]], "{name}");
        let reported: Vec<Reason> = picture.approximated.into_iter().flat_map(|a| a.reasons).collect();
        assert_eq!(reported, reasons, "{name}");
    }
}

/// What isn't drawn is reported once per visible layer, and not at all for hidden ones.
#[test]
fn layers_that_are_not_exact_are_reported() {
    // An effects block with its effects as (key, switches).
    let effect =
        |switches: &[(&str, bool)]| Value::Descriptor(switches.iter().fold(Descriptor::new("null"), |d, (key, on)| d.with(key, Value::Boolean(*on))));
    let effects = |items: Vec<(&str, Value)>| {
        let d = items.into_iter().fold(Descriptor::new("null"), |d, (key, value)| d.with(key, value));
        let mut data = 0u32.to_be_bytes().to_vec();
        data.extend(VersionedDescriptor::new(d).to_bytes());
        TaggedBlock::new(*b"lfx2", data)
    };
    let on = || effect(&[("enab", true)]);
    let off = || effect(&[("enab", false)]);
    let with = |name: &str, block: TaggedBlock| LayerSpec { extra_blocks: vec![block], ..solid(name, 1, RED) };
    // A vector mask with no rendering stored beside it: version 3, no flags, no path.
    let vector_mask = TaggedBlock::new(*b"vmsk", vec![0, 0, 0, 3, 0, 0, 0, 0]);
    let mut b = PsdBuilder::new(1, 1);
    b.push_layer(solid("plain", 1, RED));
    b.push_layer(with("shadow", effects(vec![("DrSh", on())])));
    b.push_layer(with("shadow off", effects(vec![("DrSh", off())])));
    b.push_layer(with("shadow not there", effects(vec![("DrSh", effect(&[("present", false), ("enab", true)]))])));
    b.push_layer(with("all off", effects(vec![("masterFXSwitch", Value::Boolean(false)), ("DrSh", on())])));
    b.push_layer(with("listed shadows off", effects(vec![("DrSh", on()), ("dropShadowMulti", Value::List(vec![off(), off()]))])));
    b.push_layer(with("listed shadows", effects(vec![("DrSh", off()), ("dropShadowMulti", Value::List(vec![off(), on()]))])));
    b.push_layer(LayerSpec { visible: false, ..with("hidden shadow", effects(vec![("DrSh", on())])) });
    b.push_layer(with("vector mask", vector_mask.clone()));
    // The pixels of a shape include its outline; a pattern is stored whole and cut by the mask.
    let filled =
        |name: &str, key: [u8; 4]| LayerSpec { extra_blocks: vec![vector_mask.clone(), TaggedBlock::new(key, Vec::new())], ..solid(name, 1, RED) };
    b.push_layer(filled("shape", *b"SoCo"));
    b.push_layer(filled("pattern shape", *b"PtFl"));
    b.push_layer(LayerSpec { blend_mode: BlendMode::Unknown(*b"zzzz"), ..solid("odd mode", 1, RED) });
    // Fill is part of this blend, but whether it is for a clipped layer too isn't known.
    let burn = |name: &str| LayerSpec { blend_mode: BlendMode::ColorBurn, fill_opacity: Some(128), ..solid(name, 1, RED) };
    b.push_layer(burn("burn"));
    b.push_layer(LayerSpec { clipping: true, ..burn("clipped burn") });
    b.push_layer(empty("invert", *b"nvrt", Vec::new()));
    b.push_layer(empty("gradient", *b"GdFl", Vec::new()));
    b.push_layer(solid("no green", 1, RED));
    let mut file = b.build().unwrap();
    file.layers_mut().last_mut().unwrap().channels.retain(|c| c.id != 1);
    let reported: Vec<(String, Vec<Reason>)> = saved(&file).approximated.iter().map(|a| (file.layers()[a.layer].name(), a.reasons.clone())).collect();
    let expected = [
        ("shadow", Reason::Effects),
        ("listed shadows", Reason::Effects),
        ("vector mask", Reason::VectorMask),
        ("pattern shape", Reason::VectorMask),
        ("odd mode", Reason::BlendMode),
        ("clipped burn", Reason::BlendMode),
        ("invert", Reason::Adjustment),
        ("gradient", Reason::MissingPixels),
        ("no green", Reason::MissingPixels),
    ];
    assert_eq!(reported, expected.map(|(name, reason)| (name.to_string(), vec![reason])));
}

/// A solid colour fill stored without pixels covers the canvas.
#[test]
fn a_fill_layer_without_pixels_is_drawn() {
    let color = Descriptor::new("RGBC").with("Rd  ", Value::Double(0.0)).with("Grn ", Value::Double(255.0)).with("Bl  ", Value::Double(0.0));
    let fill = VersionedDescriptor::new(Descriptor::new("null").with("Clr ", Value::Descriptor(color))).to_bytes();
    let mut b = PsdBuilder::new(2, 1);
    b.push_layer(empty("fill", *b"SoCo", fill));
    let picture = saved(&b.build().unwrap());
    assert_eq!(pixels(&picture), [GREEN, GREEN]);
    assert!(picture.approximated.is_empty());
}

/// Modes that mix the channels, and a mode whose Fill is part of the blend, on CMYK inks: black
/// stays where the mode says and only the first kind is reported, and Fill 0 leaves the backdrop
/// alone.
#[test]
fn cmyk_modes_keep_the_black_plate() {
    let run = |mode: BlendMode, fill: u8| {
        let mut b = PsdBuilder::new(1, 1).color_mode(ColorMode::Cmyk);
        b.push_layer(LayerSpec::new("below", 0, 0, 1, 1, PixelData::Cmyka8(vec![200, 40, 90, 30, 255])));
        let above = LayerSpec::new("above", 0, 0, 1, 1, PixelData::Cmyka8(vec![10, 220, 60, 180, 255]));
        b.push_layer(LayerSpec { blend_mode: mode, fill_opacity: Some(fill), ..above });
        let picture = saved(&b.build().unwrap());
        (bytes(&picture).to_vec(), !picture.approximated.is_empty())
    };
    // As stored: the inverse of the inks.
    let below: [u8; 5] = [55, 215, 165, 225, 255];
    let (color, reported) = run(BlendMode::Color, 255);
    assert_eq!(color[3], below[3]);
    assert_ne!(color[..3], below[..3]);
    assert!(reported);
    let (luminosity, reported) = run(BlendMode::Luminosity, 255);
    assert_eq!(luminosity[3], 255 - 180);
    assert!(reported);
    assert_eq!(run(BlendMode::LinearBurn, 0), (below.to_vec(), false));
    let (half, full) = (run(BlendMode::LinearBurn, 128).0, run(BlendMode::LinearBurn, 255).0);
    assert!((0..4).all(|i| full[i] <= half[i] && half[i] <= below[i]) && half != full);
}

fn comp(id: i32, name: &str, captured: i32) -> Value {
    let comp = Descriptor::new("Comp")
        .with("Nm  ", Value::Text(UnicodeString::new_nul(name)))
        .with("compID", Value::Integer(id))
        .with("capturedInfo", Value::Integer(captured));
    Value::Descriptor(comp)
}

/// A layer's comp settings: a comp id and the visibility, when it is written.
fn comp_settings(settings: &[(i32, Option<bool>)]) -> TaggedBlock {
    let setting = |(id, visible): &(i32, Option<bool>)| {
        let mut d = Descriptor::new("null");
        if let Some(visible) = visible {
            d = d.with("enab", Value::Boolean(*visible));
        }
        Value::Descriptor(d.with("compList", Value::List(vec![Value::Integer(*id)])))
    };
    let list = Descriptor::new("null").with("layerSettings", Value::List(settings.iter().map(setting).collect()));
    TaggedBlock::new(*b"shmd", write_shmd(&[MetadataItem::new(*b"cmls", VersionedDescriptor::new(list).to_bytes())]))
}

/// Each comp gives the layers it shows. A setting without a visibility repeats the comp before
/// it; a layer without settings keeps its saved state, and so does every layer in a comp that
/// does not record visibility.
#[test]
fn layer_comps_give_their_visibility() {
    let comps = Value::List(vec![comp(7, "Web", 1), comp(9, "Print", 1), comp(12, "Moved", 2)]);
    let list = Descriptor::new("CompList").with("list", comps).with("lastAppliedComp", Value::Integer(9));
    let mut b = PsdBuilder::new(1, 1).resource(ImageResource::new(1065, VersionedDescriptor::new(list).to_bytes()));
    b.push_layer(solid("red", 1, RED));
    let settings = comp_settings(&[(7, Some(false)), (9, None), (12, Some(false)), (0, Some(true))]);
    b.push_layer(LayerSpec { extra_blocks: vec![settings], ..solid("green", 1, GREEN) });
    let settings = comp_settings(&[(7, None), (9, Some(false)), (0, Some(true))]);
    b.push_layer(LayerSpec { extra_blocks: vec![settings], ..solid("blue", 1, BLUE) });
    let file = PsdFile::from_bytes(&b.to_bytes().unwrap()).unwrap();

    let read = LayerComps::read(&file).unwrap();
    assert_eq!(read.comps.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Web", "Print", "Moved"]);
    assert_eq!(read.last_applied, Some(9));
    let shown = |i: usize| {
        let v = read.comps[i].visibility(&file);
        assert!(v.damaged.is_empty());
        [0, 1, 2].map(|layer| v.visibility.get(layer).unwrap())
    };
    assert_eq!(shown(0), [true, false, true]);
    assert_eq!(shown(1), [true, false, false]);
    assert_eq!(shown(2), [true, true, true]);

    let mut damaged = file.clone();
    damaged.resources.iter_mut().find(|r| r.id == 1065).unwrap().data.truncate(9);
    assert!(LayerComps::read(&damaged).is_err());

    // One layer's settings are damaged: it keeps its saved state, the others follow the comp.
    let mut damaged = file.clone();
    damaged.layers_mut()[1].block_mut(b"shmd").unwrap().data.truncate(30);
    let v = read.comps[1].visibility(&damaged);
    assert_eq!(v.damaged, [1]);
    assert_eq!([0, 1, 2].map(|layer| v.visibility.get(layer).unwrap()), [true, true, false]);
}

/// Choices carried over by layer id find the layers after another was added below them.
#[test]
fn a_choice_is_carried_over_by_layer_id() {
    let mut b = PsdBuilder::new(1, 1);
    b.push_layer(solid("red", 1, RED));
    b.push_layer(solid("green", 1, GREEN));
    let mut file = b.build().unwrap();
    let green = file.layers()[1].layer_id().unwrap();
    file.layers_mut().insert(0, LayerRecord::default());
    let mut v = Visibility::saved(&file);
    assert!(v.set_by_id(&file, green, false));
    assert_eq!(pixels(&composite(&file, &v).unwrap()), [RED]);
    assert!(!v.set_by_id(&file, 9999, false));

    let red = file.layers()[1].layer_id().unwrap();
    let mut many = Visibility::saved(&file);
    assert_eq!(many.set_many_by_id(&file, [(9999, true), (green, false), (red, false), (red, true)]), [9999]);
    assert_eq!(many, v);
}

/// Formats that aren't drawn, files without layers and a visibility of another file are errors.
#[test]
fn what_cannot_be_composited_is_an_error() {
    let mut b = PsdBuilder::new(1, 1);
    b.push_layer(solid("red", 1, RED));
    let file = b.build().unwrap();
    let v = Visibility::saved(&file);
    let mut lab = file.clone();
    lab.header.color_mode = ColorMode::Lab;
    assert!(matches!(composite(&lab, &v), Err(Error::Psd(PsdError::Unsupported(_)))));
    let mut float = file.clone();
    float.header.depth = 32;
    assert!(matches!(composite(&float, &v), Err(Error::Psd(PsdError::Unsupported(_)))));
    let flat = PsdBuilder::new(1, 1).build().unwrap();
    assert!(matches!(composite(&flat, &Visibility::saved(&flat)), Err(Error::Psd(PsdError::Invalid(_)))));
    b.push_layer(solid("green", 1, GREEN));
    assert!(matches!(composite(&b.build().unwrap(), &v), Err(Error::Psd(PsdError::Invalid(_)))));
}

fn one_layer() -> PsdFile {
    let mut b = PsdBuilder::new(1, 1);
    b.push_layer(solid("red", 1, RED));
    b.build().unwrap()
}

fn refused(file: &PsdFile, limits: Limits) -> bool {
    matches!(composite_within(file, &Visibility::saved(file), limits, &|| false), Err(Error::Psd(PsdError::LimitExceeded(_))))
}

/// A canvas a file can claim in a few bytes is refused before anything of its size is allocated.
/// Layers that don't touch the canvas have no effect, wherever they are.
#[test]
fn hostile_rectangles_are_refused_or_draw_nothing() {
    let mut vast = one_layer();
    (vast.header.width, vast.header.height) = (300_000, 300_000);
    assert!(refused(&vast, Limits::default()));

    let placed = |top: i32, left: i32, bottom: i32, right: i32| {
        let mut file = one_layer();
        file.layers_mut()[0].rect = Rect { top, left, bottom, right };
        file
    };
    assert_eq!(pixels(&saved(&placed(i32::MAX - 1, i32::MAX - 1, i32::MAX, i32::MAX))), [CLEAR]);
    assert_eq!(pixels(&saved(&placed(1, 1, i32::MIN, i32::MIN))), [CLEAR]);
}

/// `change` made to one layer of `file`.
fn damaged(file: &PsdFile, index: usize, change: fn(&mut LayerRecord)) -> PsdFile {
    let mut file = file.clone();
    change(&mut file.layers_mut()[index]);
    file
}

/// Damage in a visible layer gives the picture with that layer hidden and is reported; in a
/// hidden layer it changes nothing.
#[track_caller]
fn check_damage(file: &PsdFile, index: usize, change: fn(&mut LayerRecord), name: &str) {
    let file = &damaged(file, index, change);
    let picture = saved(file);
    let mut hidden = Visibility::saved(file);
    hidden.set(index, false);
    let without = composite(file, &hidden).unwrap();
    assert!(picture.samples == without.samples, "{name}: a trace of the damaged layer");
    assert!(without.approximated.is_empty(), "{name}: {:?}", without.approximated);
    let reported: Vec<_> = picture.approximated.iter().map(|a| (a.layer, a.reasons.as_slice())).collect();
    assert_eq!(reported, [(index, [Reason::Damaged].as_slice())], "{name}");
}

#[test]
fn a_damaged_layer_is_left_out_and_reported() {
    let mask = |b: &[u8]| Some(MaskSpec { rect: Rect::from_xywh(0, 0, 3, 1), data: b.to_vec(), default_color: 255, disabled: false });
    let mut b = PsdBuilder::new(3, 1);
    b.push_layer(solid("below", 3, RED));
    b.push_layer(LayerSpec { mask: mask(&[255, 90, 40]), ..solid("base", 2, GREEN) });
    b.push_layer(LayerSpec { mask: mask(&[30, 255, 90]), clipping: true, opacity: 200, ..solid("clipped", 3, BLUE) });
    b.push_layer(LayerSpec { opacity: 100, ..solid("above", 3, GREEN) });
    let file = b.build().unwrap();
    type Damage = fn(&mut LayerRecord);
    let cases: [(&str, Damage); 8] = [
        ("cut row", |r| r.channels[1].data.truncate(3)),
        ("no data", |r| r.channels[2].compression = None),
        ("unknown compression", |r| r.channels[0].compression = Some(Compression::Unknown(9))),
        ("not a ZIP stream", |r| r.channels[3].compression = Some(Compression::Zip)),
        ("too wide", |r| r.rect.right = 400_000),
        ("more than its bytes can hold", |r| {
            r.rect = Rect::from_xywh(-100_000, -100_000, 300_000, 300_000);
            r.channels.iter_mut().for_each(|c| c.compression = Some(Compression::Zip));
        }),
        ("cut mask", |r| r.channels.iter_mut().filter(|c| c.id == -2).for_each(|c| c.data.truncate(1))),
        ("unreadable mask record", |r| r.mask = MaskData::Raw(vec![1, 2, 3])),
    ];
    for (name, change) in cases {
        for index in [1, 2] {
            check_damage(&file, index, change, name);
        }
    }
}

/// What drawing would report is told without it, except for pixels that turn out to be damaged.
#[test]
fn what_is_approximated_can_be_told_without_drawing() {
    let mut b = PsdBuilder::new(1, 1);
    b.push_layer(solid("red", 1, RED));
    b.push_layer(empty("invert", *b"nvrt", Vec::new()));
    b.push_layer(solid("blue", 1, BLUE));
    let file = b.build().unwrap();
    let told = |file: &PsdFile, v: &Visibility| approximations(file, v, Limits::default(), &|| false).unwrap();
    let all = told(&file, &Visibility::saved(&file));
    assert_eq!(all, saved(&file).approximated);
    assert_eq!(all.iter().map(|a| a.layer).collect::<Vec<_>>(), [1]);
    assert!(told(&file, &hiding(&file, "invert")).is_empty());
    let broken = damaged(&file, 0, |r| r.channels[1].data.truncate(1));
    assert_eq!(told(&broken, &Visibility::saved(&broken)), all);
    assert_eq!(saved(&broken).approximated.iter().map(|a| a.layer).collect::<Vec<_>>(), [0, 1]);
    assert_eq!(approximations(&file, &Visibility::saved(&file), Limits::default(), &|| true), Err(Error::Stopped));
}

/// The damage is in the last row, after most of the layer has been drawn.
#[test]
fn a_layer_that_fails_partway_leaves_no_trace() {
    let side = 600;
    let full = |color: [u8; 4]| PixelData::Solid(Box::new(PixelData::Rgba8(color.to_vec())));
    let mut b = PsdBuilder::new(side, side);
    b.push_layer(LayerSpec::new("below", 0, 0, side, side, full(RED)));
    b.push_layer(LayerSpec::new("damaged", 0, 0, side, side, full(BLUE)));
    let cut_last_row = |r: &mut LayerRecord| {
        // The last packet repeats its value for the rest of the row; as a no-op it leaves it short.
        let data = &mut r.channels[1].data;
        let at = data.len() - 2;
        data[at..].fill(0x80);
    };
    check_damage(&b.build().unwrap(), 1, cut_last_row, "last row");
}

/// Section dividers that don't match are tolerated as the layer tree reads them. Groups past the
/// depth limit are refused instead of being left out.
#[test]
fn hostile_nesting_is_tolerated_or_refused() {
    let nested = |opened: usize, closed: usize| {
        let divider =
            |kind| LayerRecord { blocks: vec![TaggedBlock::section_divider(kind, Some(BlendMode::PassThrough), None)], ..LayerRecord::default() };
        let mut file = one_layer();
        let mut layers = vec![divider(SectionType::BoundingDivider); opened];
        layers.append(file.layers_mut());
        layers.extend(vec![divider(SectionType::OpenFolder); closed]);
        *file.layers_mut() = layers;
        file
    };
    for (opened, closed) in [(MAX_GROUP_DEPTH, MAX_GROUP_DEPTH), (3, 0), (0, 3), (5, 2)] {
        assert_eq!(pixels(&saved(&nested(opened, closed))), [RED], "{opened} dividers, {closed} folders");
    }
    assert!(refused(&nested(MAX_GROUP_DEPTH + 1, MAX_GROUP_DEPTH + 1), Limits::default()));
    assert!(refused(&nested(16_000, 16_000), Limits::default()));
}

/// Settings whose parsed form may not fit are refused before they are parsed.
#[test]
fn settings_count_against_the_memory() {
    let with_settings = |len: usize| {
        let mut b = PsdBuilder::new(1, 1);
        b.push_layer(LayerSpec { extra_blocks: vec![TaggedBlock::new(*b"lfx2", vec![0; len])], ..solid("layer", 1, RED) });
        b.build().unwrap()
    };
    let mut limits = Limits::default();
    limits.memory = 16_000;
    assert!(!refused(&with_settings(16), limits.clone()));
    assert!(refused(&with_settings(4_000), limits));
}

/// A healthy channel of more bytes than `craft_psd` decodes is no damage: the caller learns that
/// the file is too large.
#[test]
fn a_channel_too_large_to_decode_is_a_limit() {
    let mut file = one_layer();
    let layer = &mut file.layers_mut()[0];
    layer.rect = Rect::from_xywh(0, 0, 300_000, 30_000);
    // Deflate can get that many bytes out of so few.
    layer.channels = vec![ChannelData::new(0, Some(Compression::Zip), vec![0; 9 << 20])];
    let mut limits = Limits::default();
    limits.memory = u64::MAX;
    assert!(refused(&file, limits));
}

/// A source whose data goes bad after the first read of each place, once it is armed.
struct Changing {
    bytes: Vec<u8>,
    armed: Arc<AtomicBool>,
    seen: Mutex<HashSet<u64>>,
}

impl ReadAt for Changing {
    fn len(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> craft_psd::Result<()> {
        self.bytes.as_slice().read_at(offset, buf)?;
        if self.armed.load(Ordering::Relaxed) && !self.seen.lock().unwrap().insert(offset) {
            buf.fill(0x80);
        }
        Ok(())
    }
}

/// The damaged layer makes the picture be drawn a second time, when the healthy one has changed.
#[test]
fn a_file_that_changes_while_it_is_drawn_is_an_error() {
    let mut b = PsdBuilder::new(1, 1).compression(Compression::Rle);
    b.push_layer(solid("healthy", 1, RED));
    b.push_layer(solid("damaged", 1, BLUE));
    let file = damaged(&b.build().unwrap(), 1, |r| r.channels[1].compression = Some(Compression::Unknown(9)));
    let armed = Arc::new(AtomicBool::new(false));
    let source = Changing { bytes: file.to_bytes().unwrap(), armed: armed.clone(), seen: Mutex::default() };
    let file = PsdFile::from_source(Source::new(source)).unwrap();
    armed.store(true, Ordering::Relaxed);
    assert!(matches!(composite(&file, &Visibility::saved(&file)), Err(Error::Psd(PsdError::Read(_)))));
}

/// Composites the file as saved with a stop check that says so when asked for the `last` time, and
/// counts how often it was asked.
fn asked(file: &PsdFile, last: usize) -> (Result<Composite, Error>, usize) {
    let asks = Cell::new(0);
    let stop = || {
        asks.set(asks.get() + 1);
        asks.get() >= last
    };
    let result = composite_within(file, &Visibility::saved(file), Limits::default(), &stop);
    (result, asks.get())
}

/// Each layer more, and each group more around the others, adds as many steps as the one before:
/// also where the picture needs each group both by itself and on its backdrop.
#[test]
fn steps_grow_evenly_with_layers_and_groups() {
    let layers = |n: usize| {
        let mut b = PsdBuilder::new(1, 1);
        for _ in 0..n {
            b.push_layer(solid("layer", 1, BLUE));
        }
        b.build().unwrap()
    };
    let nested = |depth: usize, innermost: BlendMode, clipped: bool| {
        let mut b = PsdBuilder::new(1, 1);
        for _ in 0..depth {
            b.begin_group(GroupSpec { opacity: if clipped { 255 } else { 200 }, ..GroupSpec::new("group") });
        }
        b.push_layer(LayerSpec { blend_mode: innermost, ..solid("innermost", 1, BLUE) });
        for _ in 0..depth {
            b.end_group().unwrap();
            if clipped {
                b.push_layer(LayerSpec { clipping: true, ..solid("clipped", 1, GREEN) });
            }
        }
        b.build().unwrap()
    };
    let check = |name: &str, file: &dyn Fn(usize) -> PsdFile| {
        let [few, more, most] = [10, 20, 30].map(|n| {
            let (picture, steps) = asked(&file(n), usize::MAX);
            assert_eq!(pixels(&picture.unwrap()).len(), 1);
            steps
        });
        assert!(few < more, "{name}");
        assert_eq!(most - more, more - few, "{name}: {few}, {more}, {most}");
    };
    check("layers", &layers);
    check("groups at part opacity", &|n| nested(n, BlendMode::Normal, false));
    check("clipped to, the same by themselves", &|n| nested(n, BlendMode::Normal, true));
    check("clipped to, different by themselves", &|n| nested(n, BlendMode::Multiply, true));
}

/// A tall layer is drawn in many steps, not in a few long ones.
#[test]
fn steps_grow_with_the_size_of_a_layer() {
    let steps = |height: u32| {
        let mut b = PsdBuilder::new(256, height);
        let pixels = PixelData::Solid(Box::new(PixelData::Rgba8(BLUE.to_vec())));
        b.push_layer(LayerSpec::new("layer", 0, 0, 256, height, pixels));
        asked(&b.build().unwrap(), usize::MAX).1
    };
    let (short, tall) = (steps(256), steps(2_560));
    assert!(tall > 3 * short, "{short}, {tall}");
}

/// Whichever step the caller stops before, that is the end, and it is told so. A check that never
/// says so changes nothing.
#[test]
fn stopping_ends_the_call_at_any_step() {
    let mask = || Some(MaskSpec { rect: Rect::from_xywh(0, 0, 2, 1), data: vec![200, 90], default_color: 0, disabled: false });
    let build = |compression: Compression| {
        let mut b = PsdBuilder::new(3, 1).compression(compression);
        b.push_layer(solid("below", 3, RED));
        b.push_layer(LayerSpec { mask: mask(), ..solid("base", 3, GREEN) });
        b.push_layer(LayerSpec { mask: mask(), clipping: true, ..solid("clipped", 2, BLUE) });
        b.begin_group(GroupSpec { opacity: 100, ..GroupSpec::new("outer") });
        b.begin_group(GroupSpec::new("inner"));
        b.push_layer(LayerSpec { blend_mode: BlendMode::Multiply, ..solid("multiply", 3, GREEN) });
        b.end_group().unwrap();
        b.push_layer(LayerSpec { clipping: true, ..solid("clipped to a group", 2, RED) });
        b.end_group().unwrap();
        b.push_layer(empty("invert", *b"nvrt", Vec::new()));
        b.push_layer(LayerSpec { clipping: true, opacity: 80, ..solid("clipped to an adjustment", 3, BLUE) });
        b.push_layer(solid("damaged", 3, GREEN));
        b.build().unwrap()
    };
    let (mut file, zip) = (build(Compression::Rle), build(Compression::Zip));
    for (rec, zip) in file.layers_mut().iter_mut().zip(zip.layers()).step_by(2) {
        rec.channels = zip.channels.clone();
    }
    file.layers_mut().last_mut().unwrap().channels[1].compression = Some(Compression::Unknown(9));

    let (picture, steps) = asked(&file, usize::MAX);
    assert_eq!(picture, composite(&file, &Visibility::saved(&file)));
    assert!(picture.unwrap().approximated.iter().any(|a| a.reasons == [Reason::Damaged]));
    for last in 1..=steps {
        assert_eq!(asked(&file, last), (Err(Error::Stopped), last));
    }
}
