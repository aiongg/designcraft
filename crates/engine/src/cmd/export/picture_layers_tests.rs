//! Exports of placed PSDs whose layers were chosen, with files the tests build.

use craft_psd::{ColorMode, GroupSpec, LayerSpec, PixelData, PsdBuilder};
use designcraft_doc::{Document, GRAPHIC_LAYER_RENDERING_WARNING, GraphicLayerOptions, ItemId};
use designcraft_images::LayerProblem;
use serde_json::{Value, json};
use std::sync::Arc;

use crate::Session;
use crate::cmd::{base64_decode, base64_encode};

pub(super) const RED: [u8; 4] = [220, 30, 30, 255];
pub(super) const GREEN: [u8; 4] = [30, 200, 30, 255];
const BLUE: [u8; 4] = [30, 30, 220, 255];
const SIDE: u32 = 40;

/// `width` columns of one colour, as tall as the picture.
fn columns(name: &str, width: u32, colour: [u8; 4]) -> LayerSpec {
    LayerSpec::new(name, 0, 0, width, SIDE, PixelData::Rgba8(colour.repeat((width * SIDE) as usize)))
}

/// A layer "Bottom" of one colour and "Blue" over its left half; both show.
pub(super) fn blue_over(bottom: [u8; 4]) -> Vec<u8> {
    let mut b = PsdBuilder::new(SIDE, SIDE);
    b.push_layer(columns("Bottom", SIDE, bottom));
    b.push_layer(columns("Blue", SIDE / 2, BLUE));
    let merged = (0..SIDE * SIDE).flat_map(|i| if i % SIDE < SIDE / 2 { BLUE } else { bottom }).collect();
    b.composite(PixelData::Rgba8(merged));
    b.to_bytes().unwrap()
}

/// Which of the colours the left or right half of a picture has: red, green, blue.
pub(super) fn colours(png: &[u8], left: bool) -> [bool; 3] {
    let picture = designcraft_images::decode_rgba(png).unwrap();
    let mut found = [false; 3];
    for (x, _, pixel) in picture.enumerate_pixels() {
        if (x < picture.width() / 2) != left {
            continue;
        }
        for (i, found) in found.iter_mut().enumerate() {
            let others = (0..3).filter(|other| *other != i).map(|other| pixel.0[other]).max().unwrap();
            *found |= pixel.0[i] > others.saturating_add(80);
        }
    }
    found
}

fn bytes(v: &Value) -> Vec<u8> {
    base64_decode(v.as_str().unwrap())
}

/// The first page of a PDF or PNG export, as a PNG, and the export's warnings.
pub(super) fn page(s: &mut Session, pdf: bool) -> (Vec<u8>, String) {
    if pdf {
        let r = s.execute("file.exportPdf", &json!({})).unwrap();
        let png = designcraft_render::pdf_page_png(&bytes(&r["base64"]), 0, 200, &[], None).unwrap();
        (png, r["warnings"].to_string())
    } else {
        let r = s.execute("file.exportPng", &json!({"ppi": 144})).unwrap();
        (bytes(&r["images"][0]["base64"]), r["warnings"].to_string())
    }
}

/// `psd` placed `x` from the left of the first page, or of its parent page.
fn place(s: &mut Session, psd: &[u8], x: u32, spread: &str) -> ItemId {
    let params = json!({
        "base64": base64_encode(psd), "name": "art.psd", "x": x, "y": 0, "width": SIDE, "spread": {"kind": spread, "index": 0}
    });
    ItemId(s.execute("file.place", &params).unwrap()["id"].as_u64().unwrap())
}

/// Hides the layers `hidden` in placement `id`, which also has layer options kept from an import.
pub(super) fn choose(s: &mut Session, id: ItemId, hidden: &[&str]) {
    let kept = [("Name", "Blue"), ("OriginalVisibility", "true"), ("CurrentVisibility", "false")];
    let kept = GraphicLayerOptions { layers: vec![kept.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()], ..Default::default() };
    let doc: &mut Document = Arc::make_mut(&mut s.doc_mut().unwrap().doc);
    let changed = doc.update_placed_items(
        |it| it.id == id,
        |it| {
            it.pdf_layer_override = true;
            it.pdf_hidden_layers = hidden.iter().map(|key| key.to_string()).collect();
            if let designcraft_doc::Content::Graphic(g) = &mut it.content {
                g.layer_options = Some(Box::new(kept.clone()));
            }
        },
    );
    assert_eq!(changed, 1);
}

fn new_page() -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({"width": 100, "height": 100, "pages": 1, "facingPages": false})).unwrap();
    s
}

/// Two placements of one file: the left one hides "Blue", the right one shows the file as it is.
/// Each export shows both so, and the document keeps its file and choice.
#[test]
fn exports_show_the_layers_chosen_for_each_placement() {
    for spread in ["parent", "doc"] {
        let mut s = new_page();
        let chosen = place(&mut s, &blue_over(RED), 0, spread);
        place(&mut s, &blue_over(RED), 55, "doc");
        choose(&mut s, chosen, &["Blue"]);
        let before = s.doc().unwrap().doc.clone();
        for pdf in [true, false] {
            let (png, warnings) = page(&mut s, pdf);
            assert_eq!(colours(&png, true), [true, false, false], "{spread}, pdf={pdf}: the chosen layers");
            assert_eq!(colours(&png, false), [true, false, true], "{spread}, pdf={pdf}: the file's own layers");
            assert!(!warnings.contains(GRAPHIC_LAYER_RENDERING_WARNING), "{spread}, pdf={pdf}: {warnings}");
        }
        let pptx = s.execute("file.exportPptx", &json!({})).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes(&pptx["base64"]))).unwrap();
        let media: Vec<String> = zip.file_names().map(|name| name.unwrap().into_owned()).filter(|name| name.starts_with("ppt/media/")).collect();
        let mut blue = Vec::new();
        for name in media {
            let mut png = Vec::new();
            std::io::Read::read_to_end(&mut zip.by_name(&name).unwrap(), &mut png).unwrap();
            blue.push(colours(&png, true)[2]);
        }
        blue.sort_unstable();
        assert_eq!(blue, [false, true], "{spread}: a picture for each choice");
        assert!(Arc::ptr_eq(&before, &s.doc().unwrap().doc), "{spread}: an export leaves the document alone");
    }
}

/// A file in a colour mode whose layers can't be drawn exports the picture saved in it, and says so.
#[test]
fn a_choice_that_cannot_be_drawn_exports_the_stored_picture_with_a_warning() {
    let grey = |name: &str, width: u32, value: u8| {
        LayerSpec::new(name, 0, 0, width, SIDE, PixelData::GrayA8([value, 255].repeat((width * SIDE) as usize)))
    };
    let mut b = PsdBuilder::new(SIDE, SIDE).color_mode(ColorMode::Grayscale);
    b.push_layer(grey("Bottom", SIDE, 60));
    b.push_layer(grey("Top", SIDE / 2, 180));
    b.composite(PixelData::GrayA8((0..SIDE * SIDE).flat_map(|i| [if i % SIDE < SIDE / 2 { 180 } else { 60 }, 255]).collect()));
    let mut file = b.build().unwrap();
    file.header.color_mode = ColorMode::Duotone;
    file.color_mode_data = vec![0; 4];
    let psd = file.to_bytes().unwrap();

    let mut s = new_page();
    let id = place(&mut s, &psd, 0, "doc");
    let as_saved = [true, false].map(|pdf| page(&mut s, pdf).0);
    choose(&mut s, id, &["Top"]);
    for (pdf, as_saved) in [true, false].into_iter().zip(as_saved) {
        let (png, warnings) = page(&mut s, pdf);
        assert!(png == as_saved, "pdf={pdf}: the picture saved in the file");
        assert!(warnings.contains("art.psd") && warnings.contains(LayerProblem::Unsupported.text()), "pdf={pdf}: {warnings}");
    }
}

/// An IDML package holds the file itself, with the choice in the graphic's layer options.
#[test]
fn idml_names_the_layers_chosen_and_keeps_the_file() {
    let mut b = PsdBuilder::new(SIDE, SIDE);
    b.push_layer(LayerSpec { visible: false, ..columns("Off", SIDE, GREEN) });
    b.push_layer(columns("Bottom", SIDE, RED));
    b.begin_group(GroupSpec::new("Set"));
    b.push_layer(columns("Blue", SIDE / 2, BLUE));
    b.end_group().unwrap();
    let psd = b.to_bytes().unwrap();
    for embed in [true, false] {
        let mut s = new_page();
        let id = place(&mut s, &psd, 0, "doc");
        choose(&mut s, id, &["Set/Blue"]);
        let r = s.execute("file.exportIdml", &json!({"embedImages": embed})).unwrap();
        let read = designcraft_idml::import_idml(&bytes(&r["base64"])).unwrap();
        let graphic = |d: &Document| d.spreads[0].items[0].graphic().unwrap().clone();
        let options = graphic(&read).layer_options.unwrap();
        let row = |i: usize| ["Name", "OriginalVisibility", "CurrentVisibility"].map(|key| options.layers[i][key].as_str());
        assert_eq!(options.layers.len(), 4, "embed={embed}");
        assert_eq!(row(0), ["Set", "true", "true"], "embed={embed}");
        assert_eq!(row(1), ["Blue", "true", "false"], "embed={embed}");
        assert_eq!(row(2), ["Bottom", "true", "true"], "embed={embed}");
        assert_eq!(row(3), ["Off", "false", "true"], "embed={embed}");
        assert_eq!(options.parents, [None, Some(0), None, None], "embed={embed}");
        assert!(*read.assets[&graphic(&read).asset].data.load().unwrap() == psd, "embed={embed}: the file is written as it is");
        let again = designcraft_idml::import_idml(&designcraft_idml::export_idml(&read)).unwrap();
        assert_eq!(graphic(&again).layer_options, Some(options), "embed={embed}: read again");
    }
}
