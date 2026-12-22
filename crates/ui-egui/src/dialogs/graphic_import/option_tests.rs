//! The Image and Layers tabs over files the tests write.

use super::super::confirm;
use super::super::table_layout_kit as kit;
use super::*;
use designcraft_doc::{ClippingKind, Graphic, ImportOptions, PngBackground};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::{Harness, kittest::NodeT, kittest::Queryable};

const BUTTON: &[Role] = &[Role::Button];
const CHECK: &[Role] = &[Role::CheckBox];
const RADIO: &[Role] = &[Role::RadioButton];

/// A 4 × 4 RGBA PNG with `chunks` before its image data.
fn png(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let crc = |bytes: &[u8]| {
        !bytes.iter().fold(u32::MAX, |crc, byte| {
            (0..8).fold(crc ^ u32::from(*byte), |crc, _| if crc & 1 == 1 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 })
        })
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
pub(super) fn tiff(marked: bool) -> Vec<u8> {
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
