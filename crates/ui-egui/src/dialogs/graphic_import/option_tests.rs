//! The Image and Layers tabs over files the tests write.

use super::super::confirm;
use super::super::table_layout_kit as kit;
use super::*;
use crate::browser_import_tests::pdf_pages;
use craft_psd::descriptor::{Descriptor, UnicodeString, Value as Told, VersionedDescriptor};
use craft_psd::metadata::{MetadataItem, write_shmd};
use craft_psd::{GroupSpec, ImageResource, LayerSpec, PixelData, PsdBuilder, TaggedBlock};
use designcraft_doc::{ClippingKind, Graphic, ImportOptions, PngBackground};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::{Harness, kittest::NodeT, kittest::Queryable};

const BUTTON: &[Role] = &[Role::Button];
const CHECK: &[Role] = &[Role::CheckBox];
const RADIO: &[Role] = &[Role::RadioButton];

/// A 4 × 4 RGBA PNG with `chunks` before its image data.
fn png(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let crc = |bytes: &[u8]| {
        !bytes
            .iter()
            .fold(u32::MAX, |crc, byte| (0..8).fold(crc ^ u32::from(*byte), |crc, _| if crc & 1 == 1 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 }))
    };
    let chunk = |kind: &[u8; 4], data: &[u8]| {
        let body = [&kind[..], data].concat();
        [&(data.len() as u32).to_be_bytes()[..], &body, &crc(&body).to_be_bytes()].concat()
    };
    let rows: Vec<u8> = (0..4).flat_map(|_| std::iter::once(0).chain([90, 60, 30, 128].repeat(4))).collect();
    let (a, b) = rows.iter().fold((1u32, 0u32), |(a, b), byte| ((a + u32::from(*byte)) % 65521, (a + u32::from(*byte) + b) % 65521));
    let len = rows.len() as u16;
    // One stored block.
    let data = [&[0x78, 0x01, 1][..], &len.to_le_bytes(), &(!len).to_le_bytes(), &rows, &((b << 16) | a).to_be_bytes()].concat();
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    out.extend(chunk(b"IHDR", &[0, 0, 0, 4, 0, 0, 0, 4, 8, 6, 0, 0, 0]));
    chunks.iter().for_each(|(kind, data)| out.extend(chunk(kind, data)));
    out.extend(chunk(b"IDAT", &data));
    out.extend(chunk(b"IEND", &[]));
    out
}

/// A grey 64 × 32 TIFF with one named channel, "Mask", and one saved path, "Box", which it marks as its clipping path when
/// `marked`. Both are 255 or inside in the left half.
pub(crate) fn tiff(marked: bool) -> Vec<u8> {
    const W: u32 = 64;
    const H: u32 = 32;
    let resource = |id: u16, name: &str, data: &[u8]| {
        let mut out = b"8BIM".to_vec();
        out.extend(id.to_be_bytes());
        out.push(name.len() as u8);
        out.extend(name.as_bytes());
        out.resize(out.len().next_multiple_of(2), 0);
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(data);
        out.resize(out.len().next_multiple_of(2), 0);
        out
    };
    let mut path = vec![0u8, 0, 0, 4];
    path.resize(26, 0);
    for (x, y) in [(0.1, 0.1), (0.5, 0.1), (0.5, 0.9), (0.1, 0.9)] {
        path.extend([0u8, 2]);
        for v in [y, x, y, x, y, x] {
            path.extend(((v * 16_777_216.0) as i32).to_be_bytes());
        }
    }
    let mut resources = [resource(1006, "", b"\x04Mask"), resource(2000, "Box", &path)].concat();
    if marked {
        resources.extend(resource(2999, "", b"\x03Box\0\0\0\0"));
    }
    let mut out = b"II*\0\0\0\0\0".to_vec();
    out.extend((0..W * H).flat_map(|i| [90, if i % W < W / 2 { 255 } else { 0 }]));
    // Tag, type (1 byte, 3 short, 4 long), values.
    let fields: Vec<(u16, u16, Vec<u32>)> = vec![
        (256, 4, vec![W]),
        (257, 4, vec![H]),
        (258, 3, vec![8, 8]),
        (259, 3, vec![1]),
        (262, 3, vec![1]),
        (273, 4, vec![8]),
        (277, 3, vec![2]),
        (278, 4, vec![H]),
        (279, 4, vec![W * H * 2]),
        (338, 3, vec![0]),
        (34377, 1, resources.into_iter().map(u32::from).collect()),
    ];
    let mut directory = (fields.len() as u16).to_le_bytes().to_vec();
    for (tag, kind, values) in fields {
        let size = [1, 1, 2, 4][usize::from(kind) - 1];
        let mut data: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes().into_iter().take(size)).collect();
        if data.len() > 4 {
            let at = out.len() as u32;
            out.extend(&data);
            data = at.to_le_bytes().to_vec();
        }
        data.resize(4, 0);
        directory.extend(tag.to_le_bytes());
        directory.extend(kind.to_le_bytes());
        directory.extend((values.len() as u32).to_le_bytes());
        directory.extend(data);
    }
    directory.extend([0; 4]);
    let at = out.len() as u32;
    out[4..8].copy_from_slice(&at.to_le_bytes());
    out.extend(directory);
    out
}

/// A one-page PDF with `layers`, each its name and whether the file shows it.
pub(crate) fn layered_pdf(layers: &[(&str, bool)]) -> Vec<u8> {
    let refs = |on: Option<bool>| {
        let kept = layers.iter().enumerate().filter(|(_, (_, shown))| on.is_none_or(|on| on == *shown));
        kept.map(|(i, _)| format!("{} 0 R ", i + 5)).collect::<String>()
    };
    let names: String = (0..layers.len()).map(|i| format!("/l{i} {} 0 R", i + 5)).collect();
    let content: String = (0..layers.len()).map(|i| format!("/OC /l{i} BDC 0 0 1 rg {} 0 10 50 re f EMC ", i * 10)).collect();
    let mut objects = vec![
        format!("<</Type/Catalog/Pages 2 0 R/OCProperties<</OCGs[{}]/D<</Order[{}]/OFF[{}]>>>>>>", refs(None), refs(None), refs(Some(false))),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_string(),
        format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 100]/Resources<</Properties<<{names}>>>>/Contents 4 0 R>>"),
        format!("<</Length {}>>\nstream\n{content}\nendstream", content.len()),
    ];
    objects.extend(layers.iter().map(|(name, _)| format!("<</Type/OCG/Name({name})>>")));
    let mut out = "%PDF-1.7\n".to_string();
    let mut table = format!("xref\n0 {}\n0000000000 65535 f\r\n", objects.len() + 1);
    for (i, object) in objects.iter().enumerate() {
        table.push_str(&format!("{:010} 00000 n\r\n", out.len()));
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
    }
    let at = out.len();
    out.push_str(&format!("{table}trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{at}\n%%EOF\n", objects.len() + 1));
    out.into_bytes()
}

/// A PSD of 2 × 1 pixels. From the top: the layer "Logo", the group "Art" with another "Logo" in it, and "Paper", all shown.
/// The comp "Web" hides the "Logo" of the group and "Print" the other one.
pub(crate) fn layered_psd() -> Vec<u8> {
    let comp = |id: i32, name: &str| {
        let comp = Descriptor::new("Comp").with("Nm  ", Told::Text(UnicodeString::new_nul(name)));
        // What a comp with 1 here records is visibility.
        Told::Descriptor(comp.with("compID", Told::Integer(id)).with("capturedInfo", Told::Integer(1)))
    };
    let setting = |id: i32, shown: bool| {
        let setting = Descriptor::new("null").with("enab", Told::Boolean(shown));
        Told::Descriptor(setting.with("compList", Told::List(vec![Told::Integer(id)])))
    };
    let layer = |name: &str, [web, print]: [bool; 2], color: [u8; 4]| {
        let settings = Told::List(vec![setting(7, web), setting(9, print), setting(0, true)]);
        let settings = VersionedDescriptor::new(Descriptor::new("null").with("layerSettings", settings)).to_bytes();
        let block = TaggedBlock::new(*b"shmd", write_shmd(&[MetadataItem::new(*b"cmls", settings)]));
        LayerSpec { extra_blocks: vec![block], ..LayerSpec::new(name, 0, 0, 2, 1, PixelData::Rgba8(color.repeat(2))) }
    };
    let comps = Descriptor::new("CompList").with("list", Told::List(vec![comp(7, "Web"), comp(9, "Print")]));
    let mut file = PsdBuilder::new(2, 1).resource(ImageResource::new(1065, VersionedDescriptor::new(comps).to_bytes()));
    file.push_layer(layer("Paper", [true, true], [255, 255, 255, 255]));
    file.begin_group(GroupSpec::new("Art"));
    file.push_layer(layer("Logo", [false, true], [0, 0, 255, 255]));
    file.end_group().unwrap();
    file.push_layer(layer("Logo", [true, false], [255, 0, 0, 255]));
    file.to_bytes().unwrap()
}

/// Opens the import options of `bytes`, saved in `folder` as `name`, with the draft `fields`.
fn ask(app: &mut DesignApp, folder: &tempfile::TempDir, name: &str, bytes: &[u8], mut fields: Value) {
    let path = folder.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    fields["path"] = json!(path.to_string_lossy());
    let dialog = scripted_dialog(app, fields);
    assert!(dialog.fields["info"].is_object(), "{name} is read");
    app.ui.dialog = Some(dialog);
}

/// The graphic on the page once the loaded one is dropped there, and how its file is read.
fn dropped(app: &mut DesignApp) -> (Graphic, ImportOptions) {
    app.run("place.drop", json!({"x": 36, "y": 36})).unwrap();
    let doc = &app.session.doc().unwrap().doc;
    let graphic = doc.spreads[0].items.last().and_then(|item| item.graphic()).unwrap().clone();
    let options = doc.assets[&graphic.asset].import_options().clone();
    (graphic, options)
}

/// OK straight away places with what the Image tab would show: a marked clipping path clips and an unmarked one doesn't; a
/// PNG is corrected by the gamma it names unless a profile manages its colours. A chosen channel clips without the path
/// only.
#[test]
fn ok_places_with_the_defaults_of_an_unopened_image_tab() {
    let folder = tempfile::tempdir().unwrap();
    let clip = |marked, fields| {
        let mut app = kit::app(1, false);
        ask(&mut app, &folder, "cut.tif", &tiff(marked), fields);
        let note = image::note(app.ui.dialog.as_ref().unwrap());
        confirm(&mut app).unwrap();
        (dropped(&mut app).0.clip.map(|clip| (clip.kind, clip.source_name.clone())), note.is_some())
    };
    assert_eq!(clip(true, json!({})), (Some((ClippingKind::PhotoshopPath, "Box".into())), false));
    assert_eq!(clip(true, json!({"alpha": 0})), (Some((ClippingKind::PhotoshopPath, "Box".into())), true), "the path wins and the dialog says so");
    assert_eq!(clip(false, json!({"alpha": 0})), (Some((ClippingKind::AlphaChannel, "Mask".into())), false));
    assert_eq!(clip(false, json!({})), (None, false));

    let read = |chunks: &[(&[u8; 4], &[u8])], fields| {
        let mut app = kit::app(1, false);
        ask(&mut app, &folder, "cut.png", &png(chunks), fields);
        confirm(&mut app).unwrap();
        dropped(&mut app).1
    };
    let linear: (&[u8; 4], &[u8]) = (b"gAMA", &100_000u32.to_be_bytes());
    assert_eq!(read(&[linear], json!({})), ImportOptions { png_gamma: Some(1.0), ..ImportOptions::STORED });
    assert_eq!(read(&[linear, (b"sRGB", &[0])], json!({})), ImportOptions::STORED);
    let red: (&[u8; 4], &[u8]) = (b"bKGD", &[0, 255, 0, 0, 0, 0]);
    let on_colour = json!({"pngBackground": "file"});
    assert_eq!(read(&[red], on_colour.clone()).png_background, PngBackground::File);
    assert_eq!(read(&[], on_colour).png_background, PngBackground::None, "the file names no colour");
}

/// A file with pages to choose opens on the page number and any other on OK, where typing changes nothing. Enter places the
/// file from either.
#[test]
fn enter_places_the_file_from_where_the_dialog_opens() {
    let folder = tempfile::tempdir().unwrap();
    let decoded = |file: &Value| designcraft_engine::cmd::base64_decode(file["base64"].as_str().unwrap());
    let mut source = kit::app(2, false);
    for spread in [0, 1] {
        source.run("frame.create", json!({"rect": [72, 72, 200, 200], "spread": spread})).unwrap();
    }
    let pdf = decoded(&source.run("file.exportPdf", json!({})).unwrap());
    let document = decoded(&source.run("file.serialize", json!({})).unwrap());
    let jpeg = decoded(&source.run("file.exportJpeg", json!({"pages": "1", "ppi": 72})).unwrap()["images"][0]);
    let gamma: (&[u8; 4], &[u8]) = (b"gAMA", &45_455u32.to_be_bytes());
    for (name, bytes, field) in [
        ("pages.pdf", pdf.clone(), Some("Page")),
        ("boards.ai", pdf, Some("Artboard")),
        ("layout.designcraft", document, Some("Page")),
        ("page.pdf", layered_pdf(&[("Red", true)]), None),
        ("art.psd", layered_psd(), None),
        ("cut.tif", tiff(true), None),
        ("photo.jpg", jpeg, None),
        ("plain.png", png(&[]), None),
        ("gamma.png", png(&[gamma]), None),
    ] {
        let mut app = kit::app(1, false);
        ask(&mut app, &folder, name, &bytes, json!({}));
        let mut h = kit::harness(app);
        let (roles, label) = field.map_or((BUTTON, "OK"), |field| (kit::FIELD, field));
        let on_it = h.query_all_by_label(label).any(|node| roles.contains(&node.accesskit_node().role()) && node.accesskit_node().is_focused());
        assert!(on_it, "{name} opens on {label}");
        if field.is_none() {
            let answers = |h: &Harness<'_, DesignApp>| ANSWERS.map(|key| kit::draft(h).s(key));
            let before = answers(&h);
            kit::type_text(&mut h, "7");
            assert_eq!(answers(&h), before, "{name}");
        }
        kit::key(&mut h, Key::Enter, Modifiers::NONE);
        assert!(h.state().ui.dialog.is_none(), "Enter answers for {name}");
        h.state_mut().run("place.drop", json!({"x": 36, "y": 36})).unwrap_or_else(|e| panic!("{name} is placed: {e}"));
    }
}

/// Each file is read out by name once, with its place among several, and not before the window of its dialog has handed
/// over its first accessibility tree: not again when an option changes or when the file has changed on disk and the dialog
/// shows it anew.
#[test]
fn each_file_is_read_out_once_after_its_dialog_opened() {
    let folder = tempfile::tempdir().unwrap();
    let file = |name: &str, bytes: Vec<u8>| {
        let path = folder.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path.to_string_lossy().to_string()
    };
    // What each of the next frames says of a file. The app takes the announcements of a frame before the next one.
    let named = |h: &mut Harness<'_, DesignApp>| -> Vec<Vec<String>> {
        let frame = |h: &mut Harness<'_, DesignApp>| {
            kit::steps(h, 1);
            let said = craft_ui::runtime::frame::take_output(&h.ctx).announcements;
            said.into_iter().filter(|text| text.contains("photo.psd") || text.contains("cut.tif")).collect()
        };
        (0..8).map(|_| frame(h)).collect()
    };
    let once = |frames: Vec<Vec<String>>, text: &str| {
        assert!(frames[0].is_empty(), "the frame the dialog opens in: {frames:?}");
        assert_eq!(frames.concat(), [text]);
    };
    let mut app = kit::app(1, false);
    app.ui.place_options.show_import_options = true;
    let mut h = kit::harness(app);
    let paths = vec![file("photo.psd", layered_psd()), file("cut.tif", tiff(true))];
    let alone = paths[1..].to_vec();
    h.state_mut().place_paths(paths).unwrap();
    once(named(&mut h), "photo.psd, 1 of 2");
    h.state_mut().ui.dialog.as_mut().unwrap().fields.insert("clip".into(), json!(false));
    assert!(named(&mut h).concat().is_empty(), "an option changed");
    confirm(h.state_mut()).unwrap();
    once(named(&mut h), "cut.tif, 2 of 2");
    file("cut.tif", tiff(false));
    assert_eq!(confirm(h.state_mut()).unwrap_err(), FILE_CHANGED);
    assert!(named(&mut h).concat().is_empty(), "the same dialog");
    confirm(h.state_mut()).unwrap();
    h.state_mut().place_paths(alone).unwrap();
    once(named(&mut h), "cut.tif");
}

/// Nothing the dialog has to say is lost while it reads out nothing yet: the file's name comes first, then what changed as
/// it stands by then. A page turned later is read out in the same frame.
#[test]
fn what_changes_before_the_file_is_read_out_is_said_after_it() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.pdf");
    let bad_range = json!({"pageChoice": "range", "range": "9"});
    let refused = "Page 9 does not exist; the file has 3 pages.";
    // What is set in each of the first two frames, whether OK then finds a file of two pages, and what is said.
    let cases = [
        (json!({"page": "2"}), json!({"page": "3"}), false, vec!["a.pdf", "Page 3 of 3"]),
        (json!({"page": "2"}), json!({"page": "1"}), false, vec!["a.pdf"]),
        (json!({}), bad_range.clone(), false, vec!["a.pdf", refused]),
        (bad_range, json!({"range": "3"}), false, vec!["a.pdf"]),
        (json!({"page": "2"}), json!({}), true, vec!["a.pdf", FILE_CHANGED, "Page 2 of 2"]),
    ];
    for (first, second, changed, expected) in cases {
        std::fs::write(&path, pdf_pages(3)).unwrap();
        let mut app = kit::app(1, false);
        app.ui.place_options.show_import_options = true;
        // Several frames fit into the silence after opening.
        let mut h = kit::harness_stepped(app, egui::vec2(1000.0, 900.0), 0.05);
        let frame = |h: &mut Harness<'_, DesignApp>| -> Vec<String> {
            kit::steps(h, 1);
            let said = craft_ui::runtime::frame::take_output(&h.ctx).announcements;
            said.into_iter().filter(|text| text == "a.pdf" || text == FILE_CHANGED || text.starts_with("Page ")).collect()
        };
        h.state_mut().place_paths(vec![path.to_string_lossy().to_string()]).unwrap();
        // The queue opens the dialog in one frame, and the next one draws it: only then has it a page it opened on.
        assert!(frame(&mut h).is_empty());
        for fields in [first, second] {
            assert!(frame(&mut h).is_empty(), "{expected:?}: too early");
            let fields = fields.as_object().unwrap().clone();
            h.state_mut().ui.dialog.as_mut().unwrap().fields.extend(fields);
        }
        if changed {
            std::fs::write(&path, pdf_pages(2)).unwrap();
            assert_eq!(confirm(h.state_mut()).unwrap_err(), FILE_CHANGED);
        }
        assert_eq!((0..9).flat_map(|_| frame(&mut h)).collect::<Vec<_>>(), expected);

        let next = if kit::draft(&h).s("page") == "2" { "1" } else { "2" };
        h.state_mut().ui.dialog.as_mut().unwrap().fields.insert("page".into(), json!(next));
        let count = if changed { 2 } else { 3 };
        assert_eq!(frame(&mut h), [format!("Page {next} of {count}")], "{expected:?}: at once");
    }
}

/// The dialog says why the channel chosen gives no clipping path, with the preview off too, and stops saying it once
/// nothing is clipped to that channel. OK stays on.
#[test]
fn a_channel_that_gives_no_clipping_path_says_why_before_ok() {
    let folder = tempfile::tempdir().unwrap();
    // The channel's samples follow the grey ones, from byte 8 on.
    let filled = |marked: bool, level: u8| {
        let mut file = tiff(marked);
        file[8..8 + 64 * 32 * 2].as_chunks_mut::<2>().0.iter_mut().for_each(|pixel| pixel[1] = level);
        file
    };
    let prefix = "No clipping path: ";
    for (bytes, preview, says) in [
        (filled(false, 0), true, Some("is empty")),
        (filled(false, 0), false, Some("is empty")),
        (filled(false, 255), true, Some("covers the whole picture")),
        (tiff(false), true, None),
        // The clipping path is used, whatever the channel holds.
        (filled(true, 0), true, None),
    ] {
        let mut app = kit::app(1, false);
        app.ui.place_options.show_preview = preview;
        ask(&mut app, &folder, "cut.tif", &bytes, json!({"tab": "image", "alpha": 0}));
        let mut h = kit::harness(app);
        for _ in 0..500 {
            kit::steps(&mut h, 1);
            if h.state().import_preview.as_ref().is_some_and(|preview| preview.clip.is_some()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(h.state().import_preview.as_ref().unwrap().clip.is_some(), "the clipping path is tried");
        kit::steps(&mut h, 3);
        let said = |h: &Harness<'_, DesignApp>, part: &str| h.query_all_by_label_contains(part).next().is_some();
        assert_eq!(said(&h, prefix), says.is_some());
        let Some(says) = says else { continue };
        assert!(said(&h, says));
        assert!(!kit::disabled(&h, BUTTON, "OK", 0));
        kit::pick(&mut h, "Alpha Channel", "None");
        assert!(!said(&h, prefix));
    }
}

/// A gamma out of range turns OK off and says why, until it is corrected or not used; what can't be chosen says why.
#[test]
fn a_gamma_out_of_range_turns_ok_off() {
    let folder = tempfile::tempdir().unwrap();
    let mut app = kit::app(1, false);
    ask(&mut app, &folder, "a.png", &png(&[(b"gAMA", &45_455u32.to_be_bytes())]), json!({}));
    let mut h = kit::harness(app);
    let says = |h: &Harness<'_, DesignApp>, roles: &[Role], label: &str, reason: &str| {
        let node = h.query_all_by_label(label).find(|node| roles.contains(&node.accesskit_node().role())).unwrap();
        node.accesskit_node().is_disabled() && node.accesskit_node().description().is_some_and(|said| said.contains(reason))
    };
    assert!(says(&h, RADIO, "File-Defined Background Color", "names no background color"));
    kit::click(&mut h, RADIO, "White Background", 0);
    assert_eq!(kit::draft(&h).s("pngBackground"), "white");

    kit::type_and_commit(&mut h, "Gamma Value", 0, "5");
    assert!(kit::disabled(&h, BUTTON, "OK", 0));
    assert!(kit::shows(&h, "Gamma must be from 0.01 to 3.0."));
    assert!(confirm(h.state_mut()).is_err(), "a script is refused too");
    kit::steps(&mut h, 3);
    kit::click(&mut h, CHECK, "Apply Gamma Correction", 0);
    assert!(!kit::disabled(&h, BUTTON, "OK", 0));
    assert!(says(&h, kit::FIELD, "Gamma Value", "Apply Gamma Correction is off"));
    kit::click(&mut h, CHECK, "Apply Gamma Correction", 0);
    kit::type_and_commit(&mut h, "Gamma Value", 0, "1.5");
    kit::click(&mut h, CHECK, "Use Transparency Information", 0);
    assert!(says(&h, RADIO, "White Background", "Use Transparency Information is off"));
    kit::click(&mut h, BUTTON, "OK", 0);
    assert!(h.state().ui.dialog.is_none());
    let options = dropped(h.state_mut()).1;
    assert_eq!(options, ImportOptions { png_transparency: false, png_gamma: Some(1.5), ..ImportOptions::STORED });
}

/// Alt-click and Shift+Space show one layer alone and then the file's own layers again; layers of one name change
/// together; only a choice that differs from the file is placed.
#[test]
fn a_layer_shows_alone_by_pointer_and_keyboard() {
    let folder = tempfile::tempdir().unwrap();
    let mut app = kit::app(1, false);
    let pdf = layered_pdf(&[("Text", true), ("Photo", true), ("Notes", false), ("Photo", true)]);
    ask(&mut app, &folder, "a.pdf", &pdf, json!({"tab": "layers"}));
    let mut h = kit::harness(app);
    let shown = |h: &Harness<'_, DesignApp>| {
        let rows = kit::draft(h).fields["layers"].as_array().unwrap().iter();
        rows.map(|row| row["visible"].as_bool().unwrap()).collect::<Vec<_>>()
    };
    let import = |h: &Harness<'_, DesignApp>| import_param(kit::draft(h), &Facts::of(kit::draft(h)));
    let file = [true, true, false, true];
    assert_eq!(shown(&h), file);
    kit::click_held(&mut h, CHECK, "Show layer Text", 0, Modifiers::ALT);
    assert_eq!(shown(&h), [true, false, false, false]);
    kit::click_held(&mut h, CHECK, "Show layer Text", 0, Modifiers::ALT);
    assert_eq!(shown(&h), file);

    kit::click(&mut h, CHECK, "Show layer Notes", 0);
    assert_eq!(shown(&h), [true, true, true, true]);
    h.get_by_role_and_label(Role::CheckBox, "Show layer Notes").focus();
    kit::steps(&mut h, 3);
    kit::key(&mut h, Key::Space, Modifiers::SHIFT);
    assert_eq!(shown(&h), [false, false, true, false], "the focused layer alone");
    kit::key(&mut h, Key::Space, Modifiers::SHIFT);
    assert_eq!(shown(&h), file);
    assert!(import(&h).get("layers").is_none(), "the file's own layers are no choice");

    kit::click(&mut h, CHECK, "Show layer Photo", 1);
    assert_eq!(shown(&h), [true, false, false, false], "both layers named Photo");
    kit::pick(&mut h, "Update Link Options", "Use the File's Layer Visibility");
    assert_eq!(import(&h)["updateLayers"], "file");
    kit::click(&mut h, BUTTON, "OK", 0);
    assert!(h.state().ui.dialog.is_none());
    dropped(h.state_mut());
    let item = h.state().session.doc().unwrap().doc.spreads[0].items.last().unwrap();
    assert!(item.has_pdf_layer_override() && item.pdf_hidden_layers.contains(&"Photo".to_string()));
    assert!(!item.pdf_hidden_layers.contains(&"Text".to_string()));
}

/// Two layers of one name in a PSD are two choices. A layer comp sets the check boxes, a check box makes it Custom, and OK
/// places the graphic with exactly the layers that are off.
#[test]
fn a_psd_places_with_a_layer_comp_and_a_change_to_it() {
    let folder = tempfile::tempdir().unwrap();
    let mut app = kit::app(1, false);
    ask(&mut app, &folder, "a.psd", &layered_psd(), json!({"tab": "layers"}));
    let mut h = kit::harness(app);
    let shown = |h: &Harness<'_, DesignApp>| {
        let rows = kit::draft(h).fields["layers"].as_array().unwrap().iter();
        rows.map(|row| (row["name"].as_str().unwrap().to_string(), row["visible"] == true)).collect::<Vec<_>>()
    };
    let rows = |visible: [bool; 4]| ["Logo", "Art", "Logo", "Paper"].map(str::to_string).into_iter().zip(visible).collect::<Vec<_>>();
    assert!(kit::picker_shows(&h, "Layer Comp", "Last Document State"));
    kit::pick(&mut h, "Layer Comp", "Print");
    assert_eq!(shown(&h), rows([false, true, true, true]));
    kit::pick(&mut h, "Layer Comp", "Web");
    assert_eq!(shown(&h), rows([true, true, false, true]));
    assert!(kit::shows(&h, "Layer comps change layer visibility only."));
    kit::click(&mut h, CHECK, "Show layer Paper", 0);
    kit::steps(&mut h, 3);
    assert_eq!(shown(&h), rows([true, true, false, false]));
    assert!(kit::picker_shows(&h, "Layer Comp", "Custom"));
    kit::click(&mut h, BUTTON, "OK", 0);
    assert!(h.state().ui.dialog.is_none());
    dropped(h.state_mut());
    let item = h.state().session.doc().unwrap().doc.spreads[0].items.last().unwrap();
    assert_eq!(item.pdf_hidden_layers, ["Art/Logo", "Paper"]);
}

/// A file whose layers can't be chosen says why where they are listed, on every check box and on the comps, also when not
/// even its layers can be read; the same in Object Layer Options.
#[test]
fn layers_that_cannot_be_chosen_say_why_in_place() {
    let reason = "This reason is the file's.";
    let layers = json!([{"name": "Logo", "depth": 0, "visible": true}]);
    let comps = json!([{"name": "Web", "hidden": ["Logo"]}]);
    let info = |layers: &Value| json!({"format": "psd", "layers": layers, "comps": comps, "layerProblem": reason});
    let options = json!({"ids": [1], "layers": layers, "comps": comps, "problem": reason});
    for (id, fields, listed) in [
        (ID, json!({"tab": "layers", "info": info(&layers)}), true),
        (ID, json!({"tab": "layers", "info": info(&json!([]))}), false),
        ("layerOptions", options, true),
    ] {
        let mut app = kit::app(1, false);
        app.ui.dialog = Some(Dialog::new(id, fields));
        let mut h = kit::harness(app);
        assert!(kit::shows(&h, reason), "{id}");
        if !listed {
            continue;
        }
        assert!(kit::disabled(&h, &[Role::ComboBox], "Layer Comp", 0), "{id}");
        assert!(kit::disabled(&h, CHECK, "Show layer Logo", 0), "{id}");
        let node = h.get_by_role_and_label(Role::CheckBox, "Show layer Logo");
        assert!(node.accesskit_node().description().is_some_and(|said| said.contains(reason)), "{id}");
        kit::click(&mut h, CHECK, "Show layer Logo", 0);
        assert!(kit::draft(&h).fields["layers"][0]["visible"] == true, "{id}");
    }
}
