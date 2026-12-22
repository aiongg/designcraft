use super::*;
use craft_psd::descriptor::{Descriptor, UnicodeString, Value, VersionedDescriptor};
use craft_psd::metadata::{MetadataItem, write_shmd};
use craft_psd::{GroupSpec, ImageResource, LayerSpec, PixelData, PsdBuilder, TaggedBlock};

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn go_on() -> bool {
    false
}

fn solid(name: &str, colour: [u8; 4]) -> LayerSpec {
    LayerSpec::new(name, 0, 0, 2, 1, PixelData::Rgba8(colour.repeat(2)))
}

fn off(layer: LayerSpec) -> LayerSpec {
    LayerSpec { visible: false, ..layer }
}

fn read(bytes: &[u8]) -> LayeredPicture {
    LayeredPicture::read(bytes).unwrap().expect("a file with layers")
}

fn keys(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

fn pixels(psd: &[u8]) -> Vec<u8> {
    PsdFile::from_bytes(psd).unwrap().composite_rgba8().unwrap().data
}

/// A choice shows its layers, a hidden group hides what it holds, and the choice the file was saved
/// with needs no copy, however it is spelled.
#[test]
fn a_choice_is_drawn_and_the_saved_one_is_not() {
    let mut b = PsdBuilder::new(2, 1);
    b.push_layer(solid("Paper", RED));
    b.begin_group(GroupSpec { visible: false, ..GroupSpec::new("Marks") });
    b.push_layer(solid("Dot", GREEN));
    b.push_layer(off(solid("Cross", BLUE)));
    b.end_group().unwrap();
    let picture = read(&b.to_bytes().unwrap());
    let listed: Vec<_> = picture.layers().iter().map(|l| (l.key.as_str(), l.name.as_str(), l.depth, l.visible)).collect();
    let expected = [("Marks", "Marks", 0, false), ("Marks/Cross", "Cross", 1, false), ("Marks/Dot", "Dot", 1, true), ("Paper", "Paper", 0, true)];
    assert_eq!(listed, expected);
    for (hidden, shown) in [(&["Marks/Cross"][..], GREEN), (&[][..], BLUE), (&["Marks", "Paper"][..], [255, 255, 255, 0])] {
        let flat = picture.draw(&keys(hidden), &go_on).unwrap().unwrap();
        assert_eq!(pixels(&flat.psd), shown.repeat(2), "without {hidden:?}");
        assert_eq!((flat.approximated, flat.unreadable), (0, 0));
        assert!(LayeredPicture::read(&flat.psd).unwrap().is_none(), "the copy is flat");
    }
    let saved = keys(&["Marks/Cross", "No such layer", "Marks"]);
    assert!(picture.is_as_saved(&saved) && !picture.is_as_saved(&[]));
    assert_eq!(picture.draw(&saved, &go_on), Ok(None));
    assert_eq!(picture.draw(&[], &|| true), Err(LayerProblem::TooLong));
}

/// The first `colours` samples of each pixel and its alpha (the last), as layer pixels.
fn layer_pixels(mode: ColorMode, depth: u16, colours: usize, px: &[[u8; 5]]) -> PixelData {
    let narrow: Vec<u8> = px.iter().flat_map(|p| p[..colours].iter().copied().chain([p[4]])).collect();
    let wide: Vec<u16> = narrow.iter().map(|v| u16::from(*v) * 257).collect();
    match (mode, depth) {
        (ColorMode::Rgb, 8) => PixelData::Rgba8(narrow),
        (ColorMode::Rgb, _) => PixelData::Rgba16(wide),
        (ColorMode::Grayscale, 8) => PixelData::GrayA8(narrow),
        (ColorMode::Grayscale, _) => PixelData::GrayA16(wide),
        (_, 8) => PixelData::Cmyka8(narrow),
        _ => PixelData::Cmyka16(wide),
    }
}

/// The copy reads back as the colours and alpha of the layers, in every colour mode and depth, by the
/// readers that draw and export placed files.
#[test]
fn a_copy_reads_back_as_the_picture_that_was_drawn() {
    let opaque = [[200, 40, 90, 30, 255], [0, 255, 128, 255, 255], [10, 20, 30, 0, 255], [255, 0, 7, 99, 255]];
    let clear = [[200, 40, 90, 30, 255], [200, 40, 90, 30, 128], [10, 230, 60, 150, 40], [9, 9, 9, 9, 0]];
    for (mode, colours) in [(ColorMode::Rgb, 3), (ColorMode::Grayscale, 1), (ColorMode::Cmyk, 4)] {
        for (depth, version) in [(8, Version::Psd), (16, Version::Psd), (8, Version::Psb), (16, Version::Psb)] {
            for px in [opaque, clear] {
                let case = format!("{mode:?} {depth} {version:?} {}", px[3][4]);
                let mut b = PsdBuilder::new(2, 2).color_mode(mode).depth(depth).version(version).resolution(300.0).icc_profile(vec![1, 2, 3]);
                b.push_layer(LayerSpec::new("below", 0, 0, 2, 2, layer_pixels(mode, depth, colours, &px)));
                b.push_layer(LayerSpec::new("above", 0, 0, 2, 2, layer_pixels(mode, depth, colours, &[[60, 60, 60, 60, 255]; 4])));
                let bytes = b.to_bytes().unwrap();
                let flat = read(&bytes).draw(&keys(&["above"]), &go_on).unwrap().unwrap().psd;

                let (from, to) = (PsdFile::from_bytes(&bytes).unwrap(), PsdFile::from_bytes(&flat).unwrap());
                assert_eq!((to.header.version, to.header.color_mode, to.header.depth), (version, mode, depth), "{case}");
                assert_eq!(usize::from(to.header.channels), colours + usize::from(px == clear), "{case}");
                for id in [ids::RESOLUTION_INFO, ids::ICC_PROFILE] {
                    assert_eq!(to.resource(id).map(|r| &r.data), from.resource(id).map(|r| &r.data), "{case}: resource {id}");
                }

                let (samples, alpha) = if mode == ColorMode::Cmyk {
                    let raster = crate::decode_cmyk_psd(&flat).unwrap();
                    (raster.cmyk, raster.alpha.unwrap_or_else(|| vec![255; 4]))
                } else {
                    let rgba = pixels(&flat);
                    (rgba.clone(), rgba.as_chunks::<4>().0.iter().map(|p| p[3]).collect())
                };
                for (i, want) in px.iter().enumerate() {
                    assert_eq!(alpha[i], want[4], "{case}: alpha of pixel {i}");
                    if want[4] == 0 {
                        continue;
                    }
                    // Taking the white off 8-bit samples enlarges their rounding.
                    let near = if depth == 8 && mode != ColorMode::Cmyk { 255 / (2 * i32::from(want[4])) + 1 } else { 1 };
                    for (got, want) in samples[i * 4..].iter().zip(&want[..colours]) {
                        assert!((i32::from(*got) - i32::from(*want)).abs() <= near, "{case}: pixel {i}: {got}, not {want}");
                    }
                }
            }
        }
    }
}

/// No two layers have one key, whatever they are called: a name can look like the path or the number
/// of another layer.
#[test]
fn every_layer_has_a_key_of_its_own() {
    let mut b = PsdBuilder::new(2, 1);
    for name in ["a#2", "a", "a"] {
        b.push_layer(solid(name, RED));
    }
    b.begin_group(GroupSpec::new("a/b"));
    b.push_layer(solid("c", RED));
    b.end_group().unwrap();
    b.begin_group(GroupSpec::new("a"));
    b.push_layer(solid("b/c", RED));
    b.push_layer(solid("", RED));
    b.push_layer(solid("", RED));
    b.end_group().unwrap();
    b.push_layer(solid("a\\#2", RED));
    b.push_layer(solid("", RED));
    let picture = read(&b.to_bytes().unwrap());
    let listed: Vec<&str> = picture.layers().iter().map(|l| l.key.as_str()).collect();
    assert_eq!(listed, ["", r"a\\\#2", "a", "a/", "a/#2", r"a/b\/c", r"a\/b", r"a\/b/c", "a#2", "a#3", r"a\#2"]);
    assert_eq!(listed.iter().collect::<HashSet<_>>().len(), listed.len());
}

fn comp(id: i32, captured: i32) -> Value {
    let comp = Descriptor::new("Comp")
        .with("Nm  ", Value::Text(UnicodeString::new_nul(&format!("Comp {id}"))))
        .with("compID", Value::Integer(id))
        .with("capturedInfo", Value::Integer(captured));
    Value::Descriptor(comp)
}

fn comp_list(comps: Vec<Value>) -> ImageResource {
    let list = Descriptor::new("CompList").with("list", Value::List(comps));
    ImageResource::new(COMP_LIST, VersionedDescriptor::new(list).to_bytes())
}

/// A layer that comp `id` shows or hides.
fn in_comp(id: i32, shown: bool, layer: LayerSpec) -> LayerSpec {
    let setting = Descriptor::new("null").with("enab", Value::Boolean(shown)).with("compList", Value::List(vec![Value::Integer(id)]));
    let settings = Descriptor::new("null").with("layerSettings", Value::List(vec![Value::Descriptor(setting)]));
    let item = MetadataItem::new(*b"cmls", VersionedDescriptor::new(settings).to_bytes());
    LayerSpec { extra_blocks: vec![TaggedBlock::new(*b"shmd", write_shmd(&[item]))], ..layer }
}

/// A comp says for each listed layer whether it shows it. One that doesn't record visibility is left
/// out.
#[test]
fn comps_give_the_layers_they_show() {
    let mut b = PsdBuilder::new(2, 1).resource(comp_list(vec![comp(7, 1), comp(8, 2), comp(9, 1)]));
    b.push_layer(solid("Paper", RED));
    b.begin_group(GroupSpec::new("Text"));
    b.push_layer(in_comp(7, false, solid("English", GREEN)));
    b.push_layer(in_comp(9, true, off(solid("French", BLUE))));
    b.end_group().unwrap();
    let picture = read(&b.to_bytes().unwrap());
    let comps = picture.comps().unwrap();
    let shown: Vec<_> = comps.iter().map(|c| (c.name.as_str(), c.shows.as_slice())).collect();
    // Text, French, English, Paper.
    assert_eq!(shown, [("Comp 7", &[true, false, false, true][..]), ("Comp 9", &[true, true, true, true][..])]);

    let mut cut = PsdFile::from_bytes(&b.to_bytes().unwrap()).unwrap();
    cut.resources.iter_mut().filter(|r| r.id == COMP_LIST).for_each(|r| r.data.truncate(9));
    let cut = read(&cut.to_bytes().unwrap());
    assert_eq!((cut.comps(), cut.layers().len()), (Err(LayerProblem::Damaged), 4), "the layers can still be chosen");
}

/// Small files that claim a lot of work are refused before it is done.
#[test]
fn hostile_files_are_refused() {
    let one = |resource: Option<ImageResource>, block: Vec<u8>| {
        let b = PsdBuilder::new(2, 1);
        let mut b = if let Some(r) = resource { b.resource(r) } else { b };
        b.push_layer(LayerSpec { extra_blocks: vec![TaggedBlock::new(*b"shmd", block)], ..solid("a", RED) });
        read(&b.to_bytes().unwrap()).comps()
    };
    let many = || Some(comp_list((0..400).map(|id| comp(id, 1)).collect()));
    assert_eq!(one(many(), Vec::new()).map(|c| c.len()), Ok(400));
    assert_eq!(one(many(), vec![0; 200_000]), Err(LayerProblem::TooLarge), "settings times comps");
    assert_eq!(one(many(), vec![0; MAX_COMP_BLOCK + 1]), Err(LayerProblem::TooLarge), "one layer's settings");
    assert_eq!(one(Some(ImageResource::new(COMP_LIST, vec![0; MAX_COMP_BLOCK + 1])), Vec::new()), Err(LayerProblem::TooLarge), "the list");

    let listed = |layers: usize, comps: i32| {
        let mut b = PsdBuilder::new(2, 1).resource(comp_list((0..comps).map(|id| comp(id, 1)).collect()));
        for _ in 0..layers {
            b.push_layer(LayerSpec::new("a", 0, 0, 0, 0, PixelData::Rgba8(Vec::new())));
        }
        read(&b.to_bytes().unwrap()).comps().map(|comps| comps.len())
    };
    assert_eq!(listed(1_000, 20), Ok(20));
    assert_eq!(listed(1_100, 1_000), Err(LayerProblem::TooLarge), "layers times comps");

    let nested = |groups: usize, layers: usize| {
        let mut b = PsdBuilder::new(2, 1);
        for _ in 0..groups {
            b.begin_group(GroupSpec::new("g".repeat(255)));
        }
        for _ in 0..layers {
            b.push_layer(LayerSpec::new("a", 0, 0, 0, 0, PixelData::Rgba8(Vec::new())));
        }
        for _ in 0..groups {
            b.end_group().unwrap();
        }
        LayeredPicture::read(&b.to_bytes().unwrap()).map(|p| p.map_or(0, |p| p.layers().len()))
    };
    assert_eq!(nested(MAX_GROUP_DEPTH, 1), Ok(MAX_GROUP_DEPTH + 1));
    assert_eq!(nested(MAX_GROUP_DEPTH + 1, 1), Err(LayerProblem::TooLarge), "nested too deep");
    assert_eq!(nested(MAX_GROUP_DEPTH, 400), Err(LayerProblem::TooLarge), "keys of megabytes");
}

/// What can't be drawn is still listed, with the reason; what has no layers, or none that can be read,
/// is told apart.
#[test]
fn files_that_cannot_be_drawn_say_why() {
    let mut b = PsdBuilder::new(2, 1);
    b.push_layer(solid("a", RED));
    let bytes = b.to_bytes().unwrap();
    let with = |at: usize, value: &[u8]| {
        let mut changed = bytes.clone();
        changed[at..at + value.len()].copy_from_slice(value);
        changed
    };
    let side = 20_000u32.to_be_bytes();
    let hide = keys(&["a"]);
    for (changed, why) in [(with(24, &[0, 9]), LayerProblem::Unsupported), (with(14, &[side, side].concat()), LayerProblem::TooLarge)] {
        let picture = read(&changed);
        assert_eq!((picture.layers().len(), picture.problem()), (1, Some(why)));
        assert_eq!((picture.draw(&hide, &go_on), picture.approximated(&hide, &go_on)), (Err(why), None));
        assert_eq!((picture.draw(&[], &go_on), picture.approximated(&[], &go_on)), (Ok(None), Some(0)), "as saved");
    }
    let section = usize::try_from(HeadView::from_bytes(&bytes).unwrap().layer_section_offset).unwrap();
    // More layer records than the section can hold.
    let damaged = with(section + 8, &[0x7f, 0xff]);
    assert_eq!(LayeredPicture::read(&damaged).err(), Some(LayerProblem::Damaged));
    assert!(crate::psd::open(&damaged).is_some(), "its merged picture is sound");
    for bytes in [b"no picture".to_vec(), PsdBuilder::new(2, 1).to_bytes().unwrap()] {
        assert!(LayeredPicture::read(&bytes).unwrap().is_none());
    }
}

/// Layers that aren't drawn exactly and layers that can't be read are counted apart, and only while
/// they show.
#[test]
fn inexact_and_damaged_layers_are_counted() {
    let mut b = PsdBuilder::new(2, 1);
    b.push_layer(solid("Paper", RED));
    b.push_layer(solid("Broken", GREEN));
    let invert = LayerSpec::new("Invert", 0, 0, 0, 0, PixelData::Rgba8(Vec::new()));
    b.push_layer(LayerSpec { extra_blocks: vec![TaggedBlock::new(*b"nvrt", Vec::new())], ..invert });
    b.push_layer(off(solid("Off", BLUE)));
    let mut file = b.build().unwrap();
    file.layers_mut()[1].channels[1].data.truncate(1);
    let picture = read(&file.to_bytes().unwrap());
    let counts = |hidden: &[&str]| {
        let flat = picture.draw(&keys(hidden), &go_on).unwrap().unwrap();
        (flat.approximated, flat.unreadable, picture.approximated(&keys(hidden), &go_on))
    };
    assert_eq!(counts(&[]), (1, 1, Some(1)));
    assert_eq!(counts(&["Broken", "Off"]), (1, 0, Some(1)));
    assert_eq!(counts(&["Invert", "Off"]), (0, 1, Some(0)));
    assert_eq!(picture.approximated(&[], &|| true), None);
}
