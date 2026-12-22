//! A placed file's import options on the canvas and in exports: placements of the same bytes with
//! different options show different pixels in one document.
use std::sync::Arc;

use designcraft_doc::{AssetId, Content, ImportOptions, ItemId, PngBackground};
use designcraft_engine::{Session, cmd::base64_encode};
use designcraft_render::Renderer;
use serde_json::json;

const SIDE: u32 = 100;

/// A document of `placed` files in a row of squares over a cyan shape, each with its options.
fn row(name: &str, bytes: &[u8], placed: &[ImportOptions]) -> Session {
    let mut s = Session::new();
    let width = SIDE as usize * placed.len();
    s.execute("file.new", &json!({"pages": 1, "facingPages": false, "width": width, "height": SIDE})).unwrap();
    let shape = s.execute("frame.create", &json!({"rect": [0, 0, width, SIDE]})).unwrap()["id"].as_u64().unwrap();
    s.execute("object.fill", &json!({"ids": [shape], "swatch": "C=100 M=0 Y=0 K=0"})).unwrap();
    for (i, options) in placed.iter().enumerate() {
        s.execute("selection.set", &json!({"ids": []})).unwrap();
        let at = SIDE as usize * i + 10;
        let id = s.execute("file.place", &json!({"base64": base64_encode(bytes), "name": name, "x": at, "y": 10, "width": 80})).unwrap()["id"]
            .as_u64()
            .unwrap();
        s.edit(|d, _| {
            let shared = d.item(ItemId(id)).unwrap().graphic().unwrap().asset;
            let mut asset = (*d.assets[&shared]).clone();
            asset.id = AssetId(d.alloc());
            asset.set_import(options.clone());
            let own = asset.id;
            d.assets.insert(own, Arc::new(asset));
            d.update_placed_items(
                |it| it.id == ItemId(id),
                |it| {
                    if let Content::Graphic(g) = &mut it.content {
                        g.asset = own;
                    }
                },
            );
            Ok(())
        })
        .unwrap();
    }
    s
}

/// The colours at `x`, `y` of each square, and of the bare shape, on the canvas and in the PDF.
fn seen(s: &Session, squares: usize, (x, y): (u32, u32)) -> [(Vec<[u8; 3]>, [u8; 3]); 2] {
    let d = &s.doc().unwrap().doc;
    let canvas = Renderer::new().render_page(d, &s.cache, 0, 1.0, false, &Default::default()).unwrap();
    let pdf = designcraft_pdf::export_pdf(d, &s.cache, &Default::default()).unwrap();
    let page = designcraft_render::render_pdf_page(&pdf, 0, SIDE * squares as u32).unwrap();
    let on_canvas = |x: u32, y: u32| {
        let [r, g, b, _] = canvas.pixel(x, y);
        [r, g, b]
    };
    let in_pdf = |x: u32, y: u32| {
        let p = page.data()[y as usize * usize::from(page.width()) + x as usize];
        [p.r, p.g, p.b]
    };
    let at = |i: usize| SIDE * i as u32 + x;
    [
        ((0..squares).map(|i| on_canvas(at(i), y)).collect(), on_canvas(3, 3)),
        ((0..squares).map(|i| in_pdf(at(i), y)).collect(), in_pdf(3, 3)),
    ]
}

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 6)
}

#[test]
fn placements_of_one_png_show_their_own_options() {
    // See-through everywhere, with orange stored under it.
    let pixels = image::RgbaImage::from_pixel(8, 8, image::Rgba([230, 120, 20, 0]));
    let mut png = Vec::new();
    pixels.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    let opaque = ImportOptions { png_transparency: false, ..ImportOptions::STORED };
    let white = ImportOptions { png_background: PngBackground::White, ..ImportOptions::STORED };
    let bright = ImportOptions { png_gamma: Some(1.0), ..opaque.clone() };
    let mut s = row("clear.png", &png, &[ImportOptions::STORED, opaque, white, bright]);
    for (place, (shown, shape)) in ["canvas", "PDF"].iter().zip(seen(&s, 4, (50, 50))) {
        assert!(near(shown[0], shape), "{place}: see-through as stored: {shown:?} over {shape:?}");
        assert!(near(shown[1], [230, 120, 20]), "{place}: the stored colour shows: {shown:?}");
        assert!(near(shown[2], [255; 3]), "{place}: on white: {shown:?}");
        assert!((0..3).all(|c| shown[3][c] > shown[1][c]), "{place}: a gamma of 1.0 is brighter: {shown:?}");
    }

    // A format that writes the files themselves writes the changed ones anew.
    let count = |s: &mut Session| {
        let html = s.execute("file.exportHtml", &json!({})).unwrap()["text"].as_str().unwrap().to_owned();
        html.matches(&base64_encode(&png)).count()
    };
    assert_eq!(count(&mut s), 1, "only the placement with the default options keeps the file");
}

/// A one-page PDF, 80 points square, whose left half is red.
fn half_red_pdf() -> Vec<u8> {
    let content = "1 0 0 rg 0 0 40 80 re f";
    let objects = [
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 80 80]/Contents 4 0 R>>".to_owned(),
        format!("<</Length {}>>\nstream\n{content}\nendstream", content.len()),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out += &format!("{} 0 obj\n{object}\nendobj\n", i + 1);
    }
    let xref = out.len();
    out += &format!("xref\n0 {}\n0000000000 65535 f\r\n", objects.len() + 1);
    for offset in offsets {
        out += &format!("{offset:010} 00000 n\r\n");
    }
    out += &format!("trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1);
    out.into_bytes()
}

#[test]
fn opaque_paper_hides_what_lies_under_a_placed_page() {
    let paper = ImportOptions { pdf_transparent: false, ..ImportOptions::STORED };
    let s = row("half.pdf", &half_red_pdf(), &[ImportOptions::STORED, paper]);
    for (place, (empty, shape)) in ["canvas", "PDF"].iter().zip(seen(&s, 2, (70, 50))) {
        assert!(near(empty[0], shape), "{place}: the shape shows through the page: {empty:?} over {shape:?}");
        assert!(near(empty[1], [255; 3]), "{place}: white paper: {empty:?}");
    }
    for (place, (drawn, _)) in ["canvas", "PDF"].iter().zip(seen(&s, 2, (30, 50))) {
        assert!(near(drawn[0], drawn[1]) && drawn[0][0] > 200 && drawn[0][2] < 60, "{place}: the page is over its paper: {drawn:?}");
    }
}
