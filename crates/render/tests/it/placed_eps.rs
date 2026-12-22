//! A placed EPS shows its artwork, and the preview it holds when there is none or while it is made.
use std::time::{Duration, Instant};

use designcraft_compose::Cache;
use designcraft_doc::build::NewDocument;
use designcraft_doc::{Asset, AssetData, AssetId, Content, Document, Graphic, Item, ItemId, Shape, SpreadRef};
use designcraft_geom::{Affine, Rect, shapes};
use designcraft_render::{RenderOptions, Rendered, Renderer};

/// A black box in the middle third of 90 × 30 points.
const BOX: &str = "0 0 0 1 setcmykcolor 30 0 moveto 60 0 lineto 60 30 lineto 30 30 lineto closepath fill";
const GREY: u8 = 128;

/// An EPS that runs `body`, in a DOS EPS whose TIFF preview is plain grey.
fn eps(body: &str) -> Vec<u8> {
    let ps = format!("%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 90 30\n%%EndComments\n{body}\n%%EOF\n").into_bytes();
    let mut tiff = Vec::new();
    let grey = image::DynamicImage::ImageLuma8(image::GrayImage::from_pixel(9, 3, image::Luma([GREY])));
    grey.write_to(&mut std::io::Cursor::new(&mut tiff), image::ImageFormat::Tiff).unwrap();
    let mut dos = vec![0xC5, 0xD0, 0xD3, 0xC6];
    for v in [30, ps.len(), 0, 0, 30 + ps.len(), tiff.len()] {
        dos.extend(u32::try_from(v).unwrap().to_le_bytes());
    }
    dos.extend([0xFF, 0xFF]);
    dos.extend(ps);
    dos.extend(tiff);
    dos
}

/// A page of 90 × 30 points filled by the placed `file`.
fn document(file: Vec<u8>) -> Document {
    let mut d = Document::new(&NewDocument { width: 90.0, height: 30.0, facing_pages: false, ..Default::default() });
    let id = AssetId(d.alloc());
    let asset = Asset { id, name: "art.eps".into(), mime: "application/postscript".into(), data: AssetData::embedded(file), ..Default::default() };
    let asset = d.add_asset(asset);
    let id = ItemId(d.alloc());
    let mut item = Item::new(id, d.default_layer(), Shape::Rectangle, shapes::rectangle(Rect::new(0.0, 0.0, 90.0, 30.0)));
    item.content = Content::Graphic(Graphic {
        transparency: Default::default(),
        layer_options: None,
        asset,
        size: (90.0, 30.0),
        xf: Affine::IDENTITY,
        clip: None,
        auto_fit: Default::default(),
        fit_align: 4,
        content_aware: false,
        center_in_frame: false,
        display: Default::default(),
        crop: [0.0; 4],
        wrap: Default::default(),
        fill: Default::default(),
        color: None,
    });
    d.insert_item(SpreadRef::Doc(0), item, None).unwrap();
    d
}

fn page(d: &Document, scale: f64, options: &RenderOptions) -> Rendered {
    let mut renderer = Renderer::new();
    renderer.threads = 0;
    renderer.render_page(d, &Cache::new(), 0, scale, false, options).unwrap()
}

/// What the page shows left of the box and in it.
fn shades(page: &Rendered) -> (u8, u8) {
    let at = |x: u32| page.pixel(page.width * x / 90, page.height / 2)[0];
    (at(10), at(45))
}

#[test]
fn artwork_stays_sharp_and_a_broken_file_shows_its_preview() {
    let d = document(eps(BOX));
    // Pixels across the box's left edge that are neither paper nor ink.
    let blur = |scale: f64| {
        let page = page(&d, scale, &RenderOptions::default());
        let (paper, ink) = shades(&page);
        assert!(paper > 250 && ink < 60, "at {scale}: {paper} beside {ink}");
        (page.width / 6..page.width / 2).filter(|x| (ink + 10..paper - 10).contains(&page.pixel(*x, page.height / 2)[0])).count()
    };
    assert!(blur(8.0) <= blur(1.0) + 1, "{} pixels at 8, {} at 1", blur(8.0), blur(1.0));

    let broken = page(&document(eps("1 0 idiv")), 2.0, &RenderOptions::default());
    let (left, middle) = shades(&broken);
    assert!(left.abs_diff(GREY) < 40 && left == middle, "{left} and {middle}");
}

/// The canvas doesn't wait: it shows the preview until the artwork is there.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_preview_stands_in_while_the_artwork_is_made() {
    // After the box it loops until it is stopped, which takes a while.
    let d = document(eps(&format!("{BOX} {{ }} loop")));
    let options = RenderOptions { defer_images: true, ..Default::default() };
    let started = Instant::now();
    let mut previewed = false;
    loop {
        let (left, middle) = shades(&page(&d, 1.0, &options));
        if left > 250 && middle < 60 {
            break;
        }
        previewed |= left == middle && left.abs_diff(GREY) < 40;
        assert!(started.elapsed() < Duration::from_secs(120), "still {left} and {middle}");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(previewed);
}
