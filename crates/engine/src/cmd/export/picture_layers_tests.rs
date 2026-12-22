//! Exports of placed PSDs whose layers were chosen, with files the tests build.

use craft_psd::{ColorMode, GroupSpec, LayerSpec, PixelData, PsdBuilder};
use designcraft_doc::{AnchorPosition, AnchoredObject, Document, GRAPHIC_LAYER_RENDERING_WARNING, GraphicLayerOptions, Item, ItemId, SpreadRef};
use designcraft_geom::{Affine, Point, Rect};
use designcraft_images::LayerProblem;
use serde_json::{Value, json};
use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::drawn_choices::{choices_on, every_choice};
use super::picture_layers::{Pictures, with_picture_layers};
use crate::Session;
use crate::cmd::graphic_layers::tests::{Made, psd};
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
    place_as(s, psd, "art.psd", x, (spread, 0))
}

fn place_as(s: &mut Session, psd: &[u8], name: &str, x: u32, (kind, index): (&str, usize)) -> ItemId {
    let params = json!({"base64": base64_encode(psd), "name": name, "x": x, "y": 0, "width": SIDE, "spread": {"kind": kind, "index": index}});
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
    new_pages(1, false)
}

fn new_pages(pages: usize, facing: bool) -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({"width": 100, "height": 100, "pages": pages, "facingPages": facing})).unwrap();
    s
}

/// A PSD with a shadow, which isn't drawn: a choice of its layers gives a warning. `base` tells one from another.
fn shadowed(base: &'static str) -> Vec<u8> {
    psd(&[Made { shadow: true, ..Made::new("Shadow") }, Made::new("Logo"), Made::new(base)])
}

fn document(s: &mut Session) -> &mut Document {
    Arc::make_mut(&mut s.doc_mut().unwrap().doc)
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

/// An export of one page draws, and reports on, the PSDs on it, on its parent page and in its text, and no others.
#[test]
fn an_export_of_some_pages_draws_and_reports_only_what_they_show() {
    let mut s = new_pages(2, false);
    let parent = place_as(&mut s, &shadowed("Parent"), "parent.psd", 0, ("parent", 0));
    let anchored = place_as(&mut s, &shadowed("Anchored"), "anchored.psd", 0, ("doc", 0));
    let other = place_as(&mut s, &shadowed("Other"), "other.psd", 50, ("doc", 1));
    for id in [parent, anchored, other] {
        choose(&mut s, id, &["Logo"]);
    }
    let d = document(&mut s);
    let object = AnchoredObject::new(d.item(anchored).unwrap().clone(), AnchorPosition::default());
    Arc::make_mut(&mut d.spreads[0]).items = Vec::new().into();
    let layer = d.default_layer();
    let (_, story) = d.add_text_frame(SpreadRef::Doc(0), Rect::new(0.0, 45.0, 90.0, 95.0), layer, "Body", Default::default()).unwrap();
    d.story_mut(story).unwrap().insert_object(0, object);

    for (page, shown) in [(1usize, [true, true, false]), (2, [true, false, true])] {
        for command in ["file.exportPng", "file.exportPdf"] {
            let warnings = s.execute(command, &json!({"pages": [page]})).unwrap()["warnings"].to_string();
            let told = ["parent.psd", "anchored.psd", "other.psd"].map(|name| warnings.contains(name));
            assert_eq!(told, shown, "{command}, page {page}: {warnings}");
        }
        let d = &s.doc().unwrap().doc;
        let (pictured, _) = with_picture_layers(d, Some(&[page - 1]), &|| false);
        let left: Vec<ItemId> = pictured.placed_items().into_iter().filter(|it| it.has_pdf_layer_override()).map(|it| it.id).collect();
        assert_eq!(left, [if page == 1 { other } else { anchored }], "page {page}: not drawn");
    }
}

/// On a spread, a PSD counts for each page it reaches, by its glow or in the bleed too, and for none from the pasteboard
/// or when it doesn't print.
#[test]
fn a_psd_counts_for_every_page_it_reaches() {
    let mut s = new_pages(3, true);
    let id = place_as(&mut s, &shadowed("Base"), "art.psd", 0, ("doc", 1));
    choose(&mut s, id, &["Logo"]);
    let start = Document::clone(&s.doc().unwrap().doc);
    let [left, right] = [0, 1].map(|page| start.spreads[1].pages[page].bounds());
    let (spine, middle) = (left.x1, left.center().y);
    let near = Point::new(spine - f64::from(SIDE), middle);
    let change = |d: &mut Document, f: &dyn Fn(&mut Item)| f(d.item_mut(id).unwrap());
    let nothing = |_: &mut Document| {};
    let glow = |d: &mut Document| {
        change(d, &|it| {
            it.effects.outer_glow.on = true;
            it.effects.outer_glow.size = f64::from(SIDE);
        });
    };
    let bleed = |d: &mut Document| d.settings.bleed = [f64::from(SIDE); 4];
    let hide = |d: &mut Document| change(d, &|it| it.hidden = true);
    let no_print = |d: &mut Document| change(d, &|it| it.nonprinting = true);
    let cases: [(&str, Point, &dyn Fn(&mut Document), [bool; 2]); 10] = [
        ("left page", left.center(), &nothing, [true, false]),
        ("right page", right.center(), &nothing, [false, true]),
        ("over the spine", Point::new(spine, middle), &nothing, [true, true]),
        ("near the spine", near, &nothing, [true, false]),
        ("near it, with a glow", near, &glow, [true, true]),
        ("near it, with a bleed", near, &bleed, [true, true]),
        ("above the pages", Point::new(spine, -f64::from(SIDE)), &nothing, [false, false]),
        ("above them, in the bleed", Point::new(spine, -f64::from(SIDE)), &bleed, [true, true]),
        ("hidden", left.center(), &hide, [false, false]),
        ("nonprinting", left.center(), &no_print, [false, false]),
    ];
    for (name, at, prepare, counts) in cases {
        let mut d = start.clone();
        change(&mut d, &|it| it.xf = Affine::translate(at - it.bounds().center()) * it.xf);
        prepare(&mut d);
        assert_eq!([1, 2].map(|page| !choices_on(&d, Some(&[page])).is_empty()), counts, "{name}");
        assert_eq!(!choices_on(&d, None).is_empty(), counts != [false, false], "{name}: every page");
    }
}

/// Two files of one name are told apart in the warnings. An export that can't hold their pictures says so of each and shows
/// the pictures saved in the files; one that is stopped changes nothing and says nothing.
#[test]
fn each_file_has_its_own_warning() {
    let mut s = new_page();
    for (base, x) in [("One", 0), ("Two", 50)] {
        let id = place(&mut s, &shadowed(base), x, "doc");
        choose(&mut s, id, &["Logo"]);
    }
    let warnings = s.execute("file.exportPng", &json!({})).unwrap()["warnings"].clone();
    let told = |warnings: &[String]| warnings.iter().filter(|w| w.starts_with("art.psd (")).count();
    assert_eq!(told(&serde_json::from_value::<Vec<String>>(warnings.clone()).unwrap()), 2, "{warnings}");

    let d = &s.doc().unwrap().doc;
    let full = Pictures::draw_within(d, &every_choice(d), 1, &|| false).unwrap();
    let warnings = full.warnings(d, &every_choice(d));
    assert_eq!(told(&warnings), 2, "{warnings:?}");
    assert!(warnings.iter().all(|w| w.contains("memory")), "{warnings:?}");
    assert!(full.doc.assets.len() == d.assets.len() && every_choice(&full.doc).is_empty(), "the saved pictures show");

    let (stopped, warnings) = with_picture_layers(d, None, &|| true);
    assert!(matches!(stopped, Cow::Borrowed(_)) && warnings.is_empty());
}

/// HTML, a copy and a batch export show the layers chosen. A batch says of each file only what concerns its pages, once,
/// after the file's path.
#[test]
fn html_copies_and_batches_show_the_layers_chosen() {
    let mut s = new_pages(2, false);
    let id = place(&mut s, &blue_over(RED), 0, "doc");
    choose(&mut s, id, &["Blue"]);
    let html = s.execute("file.exportHtml", &json!({})).unwrap()["text"].as_str().unwrap().to_string();
    let image = html.split(";base64,").nth(1).unwrap().split('"').next().unwrap();
    assert_eq!(colours(&base64_decode(image), true), [true, false, false], "HTML");
    s.execute("selection.set", &json!({"ids": [id.0]})).unwrap();
    s.execute("edit.copy", &json!({})).unwrap();
    let copy = crate::cmd::copied_objects(&s).unwrap().formats(&AtomicBool::default());
    assert_eq!(colours(&copy.png.unwrap(), true), [true, false, false], "a copy");

    let warned = place_as(&mut s, &shadowed("Base"), "shadow.psd", 50, ("doc", 0));
    choose(&mut s, warned, &["Logo"]);
    let job = json!({"versions": [{"name": "Images", "format": "png"}, {"name": "Print", "format": "pdf"}]});
    let r = s.execute("file.exportBatch", &json!({"job": job})).unwrap();
    let warnings: Vec<String> = serde_json::from_value(r["warnings"].clone()).unwrap();
    let files = r["files"].as_array().unwrap();
    assert_eq!(files.len(), 3);
    for file in files {
        let (path, first) = (file["path"].as_str().unwrap(), file["pages"][0] == 1);
        let told = warnings.iter().filter(|w| w.starts_with(&format!("{path}: shadow.psd: "))).count();
        assert_eq!(told, usize::from(first), "{path}: {warnings:?}");
    }
    assert_eq!(warnings.iter().filter(|w| w.contains("shadow.psd")).count(), 2, "{warnings:?}");
    assert_eq!(colours(&bytes(&files[0]["base64"]), true), [true, false, false], "a batch");
}

/// Choosing or resetting the layers of a PSD takes away the options an import left it, in the same undo step: preflight
/// has nothing to report then.
#[test]
fn choosing_layers_replaces_the_options_kept_from_an_import() {
    let mut s = new_page();
    let id = place(&mut s, &blue_over(RED), 0, "doc");
    choose(&mut s, id, &["Blue"]);
    let kept = |s: &Session| s.doc().unwrap().doc.item(id).unwrap().graphic().unwrap().layer_options.is_some();
    let reported = |s: &mut Session| s.execute("preflight.run", &json!({})).unwrap().to_string().contains("unsupportedGraphicLayers");
    assert!(kept(&s) && reported(&mut s));
    for mut params in [json!({"layers": [{"name": "Blue", "visible": false}]}), json!({"useDefaults": true}), json!({"hidden": ["Bottom"]})] {
        params["ids"] = json!([id.0]);
        s.execute("object.layerOptions", &params).unwrap();
        assert!(!kept(&s) && !reported(&mut s), "{params}");
        s.execute("edit.undo", &json!({})).unwrap();
        assert!(kept(&s), "{params}: undone");
    }
}

/// The preview of a page of another document shows the layers chosen, of a nonprinting PSD too; one that isn't wanted any
/// more gives no picture.
#[test]
fn the_preview_of_a_layout_page_shows_the_layers_chosen() {
    let mut s = new_page();
    let id = place(&mut s, &blue_over(RED), 0, "doc");
    choose(&mut s, id, &["Blue"]);
    document(&mut s).item_mut(id).unwrap().nonprinting = true;
    let file = base64_decode(s.execute("file.serialize", &json!({})).unwrap()["base64"].as_str().unwrap());
    let layout = crate::cmd::LayoutSource::read("a.designcraft", &file, None).unwrap();
    assert_eq!(colours(&layout.preview(0, 200, &|| false).unwrap().to_png(), true), [true, false, false]);
    assert!(layout.preview(0, 200, &|| true).is_err());
}
