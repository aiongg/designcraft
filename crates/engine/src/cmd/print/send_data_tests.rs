//! `file.print`'s Graphics, Fonts, Print as Bitmap, page group and hidden-page rules.

use std::sync::Arc;

use serde_json::{Value, json};

use super::run::{print_with, print_with_backend};
use crate::Session;

/// A session with `pages` single pages of 180 × 120 pt.
fn session(pages: usize) -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({"width": 180, "height": 120, "pages": pages, "facingPages": false})).unwrap();
    s
}

/// Places a red `side` × `side` pixel picture 72 pt wide in a frame at (20, 20), and returns the
/// frame's id.
fn place_red(s: &mut Session, side: u32) -> Value {
    let mut png = Vec::new();
    // Not one flat color, which the writer could store as anything.
    image::RgbImage::from_fn(side, side, |x, y| image::Rgb([255, (x % 9) as u8, (y % 9) as u8]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let frame = s.execute("frame.create", &json!({"rect": [20, 20, 92, 92], "content": "graphic"})).unwrap()["id"].clone();
    s.execute("file.place", &json!({"base64": crate::cmd::base64_encode(&png), "name": "red.png", "frame": frame})).unwrap();
    s.execute("object.fit", &json!({"ids": [frame], "mode": "fitContentToFrame"})).unwrap();
    frame
}

/// The PDFs of a job with `params`, and its result.
fn printed(s: &mut Session, params: Value) -> (Vec<Vec<u8>>, Value) {
    let mut sent = Vec::new();
    let result = print_with(s, &params, |pdf, _| {
        sent.push(pdf.to_vec());
        Ok(String::new())
    })
    .unwrap();
    (sent, result)
}

/// The width in pixels of each image in `pdf`.
fn image_widths(pdf: &[u8]) -> Vec<u32> {
    let text = String::from_utf8_lossy(pdf);
    text.split("/Width ").skip(1).map(|rest| rest.split(|c: char| !c.is_ascii_digit()).next().unwrap().parse().unwrap()).collect()
}

fn page(pdf: &[u8]) -> Vec<[u8; 4]> {
    let page = designcraft_render::render_pdf_page_checked(pdf, 0, 720).unwrap();
    page.data().iter().map(|p| [p.r, p.g, p.b, p.a]).collect()
}

fn is_red(p: &[u8; 4]) -> bool {
    p[3] > 200 && p[0] > 180 && p[1] < 60 && p[2] < 60
}

fn mentions(result: &Value, text: &str) -> bool {
    result["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains(text))
}

#[test]
fn send_data_sets_the_resolution_placed_images_go_out_at() {
    let mut s = session(1);
    place_red(&mut s, 600);
    let mut width = |params: Value| {
        let widths = image_widths(&printed(&mut s, params.clone()).0[0]);
        assert_eq!(widths.len(), 1, "{params}");
        widths[0]
    };
    let all = width(json!({"sendData": "all"}));
    assert_eq!(all, width(json!({})), "All is what a job without the key sends");
    let fine = width(json!({"sendData": "optimized", "outputResolution": 600}));
    let coarse = width(json!({"sendData": "optimized", "outputResolution": 300}));
    let proxy = width(json!({"sendData": "proxy"}));
    // The picture is an inch wide, so its width is its resolution.
    assert!(proxy <= 72 && proxy < coarse && coarse < fine && fine < all, "{proxy} {coarse} {fine} {all}");
    // The job's own, lower resolution stays.
    let own = json!({"color": {"downsample": "average", "ppi": 50, "abovePpi": 60}});
    assert!(width(json!({"sendData": "optimized", "outputResolution": 600, "compression": own})) < proxy);
}

/// An effect or the flattener makes a picture of the objects it covers: the graphics in it are
/// frames too.
#[test]
fn graphics_print_as_frames_also_under_effects_and_the_flattener() {
    let mut s = session(1);
    let frame = place_red(&mut s, 60);
    let over = s.execute("frame.create", &json!({"rect": [60, 60, 150, 110]})).unwrap()["id"].clone();
    s.execute("object.fill", &json!({"ids": [over], "swatch": "C=100 M=0 Y=0 K=0"})).unwrap();
    for (what, params) in [
        ("plain", json!({"sendData": "none"})),
        ("shadowed group", json!({"sendData": "none"})),
        ("flattened group", json!({"sendData": "none", "flatten": "medium"})),
    ] {
        if what == "shadowed group" {
            let group = s.execute("object.group", &json!({"ids": [frame, over]})).unwrap()["id"].clone();
            s.execute("object.dropShadow", &json!({"ids": [group], "on": true, "distance": 4, "size": 3})).unwrap();
        }
        let (sent, result) = printed(&mut s, params);
        let pixels = page(&sent[0]);
        assert!(!pixels.iter().any(is_red), "{what}: the picture is left out");
        // 4 pixels a point: the diagonals cross at the frame's centre, (56, 56).
        let dark = (54 * 4..58 * 4).flat_map(|y| (54 * 4..58 * 4).map(move |x| y * 720 + x)).filter(|&i| pixels[i][3] > 60 && pixels[i][0] < 200);
        assert!(dark.count() > 4, "{what}: the diagonals show");
        assert_eq!(result["graphics"], json!({"sendData": "none", "replaced": 1}), "{what}");
        assert!(mentions(&result, "replaced by frames: 1"), "{what}: {result}");
    }
    let (sent, result) = printed(&mut s, json!({}));
    assert!(page(&sent[0]).iter().any(is_red), "the document still has its picture");
    assert_eq!(result["graphics"]["replaced"], 0);
}

#[test]
fn bitmap_pages_are_one_picture_at_the_resolution_asked_for() {
    let mut s = session(1);
    s.execute("frame.create", &json!({"rect": [10, 10, 160, 50], "content": "text", "text": "Live text"})).unwrap();
    place_red(&mut s, 60);
    let bitmap = |dpi: u32, more: Value| {
        let mut params = json!({"asBitmap": true, "bitmapResolution": dpi});
        params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        params
    };
    let (sent, result) = printed(&mut s, bitmap(144, json!({})));
    let single = image_widths(&sent[0]);
    assert_eq!(single.len(), 1);
    assert!(!String::from_utf8_lossy(&sent[0]).contains("/Font"), "no text is left");
    assert_eq!(designcraft_render::pdf_page_sizes(&sent[0]).unwrap(), [(180.0, 120.0)]);
    assert!(page(&sent[0]).iter().any(is_red));
    assert!(mentions(&result, "printed as pictures"), "{result}");
    let (sent, _) = printed(&mut s, bitmap(288, json!({"grayscale": true})));
    assert_eq!(image_widths(&sent[0]), [single[0] * 2], "grey pages follow the resolution");
    assert!(page(&sent[0]).iter().all(|p| p[0] == p[1] && p[1] == p[2]));

    // A page too long for the resolution, drawn in tiles, prints at the one it fits.
    s.edit(|d, _| {
        let page = &mut Arc::make_mut(&mut d.spreads[0]).pages[0];
        (page.width, page.height) = (5000.0, 100.0);
        Ok(Value::Null)
    })
    .unwrap();
    let (sent, result) = printed(&mut s, bitmap(300, json!({})));
    let dpi = result["bitmap"]["pages"][0]["dpi"].as_f64().unwrap();
    assert!(dpi < 300.0 && f64::from(image_widths(&sent[0])[0]) > dpi * 5000.0 / 72.0 - 100.0, "{result}");
    assert!(mentions(&result, "page 1 printed at"), "{result}");
    assert!(page(&sent[0]).iter().any(is_red));
}

#[test]
fn keys_out_of_range_or_in_conflict_are_refused_before_spooling() {
    let mut s = session(3);
    for (params, says) in [
        (json!({"sendData": "half"}), "`sendData`"),
        (json!({"outputResolution": 71}), "from 72 to 4800"),
        (json!({"sendData": "all", "outputResolution": "600"}), "from 72 to 4800"),
        (json!({"fonts": "none"}), "`fonts`"),
        (json!({"bitmapResolution": 50}), "from 72 to 1200"),
        (json!({"asBitmap": true, "bitmapResolution": "x"}), "from 72 to 1200"),
        (json!({"asBitmap": 1}), "`asBitmap`"),
        (json!({"asBitmap": true, "colorMode": "cmyk"}), "RGB or grey"),
        (json!({"pagesPerJob": 0}), "from 1 to 999"),
        (json!({"pagesPerJob": 1.5}), "from 1 to 999"),
        (json!({"pagesPerJob": 1000}), "from 1 to 999"),
        (json!({"pagesPerJob": 2, "copies": 2}), "interleave"),
    ] {
        let refused = print_with(&mut s, &params, |_, _| panic!("must not spool: {params}")).unwrap_err().to_string();
        assert!(refused.contains(says), "{params}: {refused}");
    }
    // The document stores them, under the same checks.
    let stored = |settings: Value| json!({"kind": "print", "settings": settings});
    s.execute("document.outputSettings", &stored(json!({"sendData": "proxy", "fonts": "complete", "asBitmap": true, "pagesPerJob": 2}))).unwrap();
    assert!(s.execute("document.outputSettings", &stored(json!({"pagesPerJob": 0}))).is_err());
    assert!(s.execute("document.outputSettings", &stored(json!({"bitmapResolution": 50}))).is_err());
}

#[test]
fn page_groups_are_jobs_titled_with_their_pages() {
    let mut s = session(5);
    let mut groups = |params: Value| {
        let (sent, result) = printed(&mut s, params);
        let pages: Vec<_> = sent.iter().map(|pdf| designcraft_render::pdf_page_count(pdf).unwrap()).collect();
        let titles: Vec<String> = result["jobs"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().to_string()).collect();
        assert_eq!(titles.len(), result["submissions"].as_array().unwrap().len());
        (pages, titles)
    };
    let (pages, titles) = groups(json!({"pagesPerJob": 2, "copies": 3, "collate": false}));
    assert_eq!(pages, [2, 2, 1]);
    assert!(titles[0].ends_with("(pages 1 to 2)") && titles[2].ends_with("(page 5)"), "{titles:?}");
    let (pages, titles) = groups(json!({"pagesPerJob": 2, "reverseOrder": true}));
    assert_eq!(pages, [2, 2, 1]);
    assert!(titles[0].ends_with("(pages 5 to 4)") && titles[2].ends_with("(page 1)"), "{titles:?}");
    let (pages, titles) = groups(json!({"pagesPerJob": 9}));
    assert_eq!((pages, titles[0].contains("page")), (vec![5], false), "one job, as without the key");
}

/// Odd pages are counted among the pages that show.
#[test]
fn hidden_spreads_are_left_out_before_odd_pages_are_counted() {
    let mut s = session(6);
    s.edit(|d, _| {
        for (i, spread) in d.spreads.iter_mut().enumerate() {
            let spread = Arc::make_mut(spread);
            spread.pages[0].height = 100.0 * (i + 1) as f64;
            spread.hidden = i == 2;
        }
        Ok(Value::Null)
    })
    .unwrap();
    let (sent, result) = printed(&mut s, json!({"sequence": "odd"}));
    let heights: Vec<_> = designcraft_render::pdf_page_sizes(&sent[0]).unwrap().into_iter().map(|(_, h)| (h / 100.0).round()).collect();
    assert_eq!(heights, [1.0, 4.0, 6.0], "pages 1, 2, 4, 5 and 6 show");
    assert_eq!(result["skippedHidden"], 1);
    let summary = s.execute("file.printSummary", &json!({"sequence": "odd"})).unwrap();
    assert!(summary.to_string().contains(r#""key":"pages","label":"Pages","value":"3""#), "{summary}");
    let refused = print_with_backend(&mut s, &json!({"pages": "3"}), None, |_, _| panic!("nothing to spool")).unwrap_err().to_string();
    assert!(refused.contains("every page of the range is on a hidden spread"), "{refused}");
}
