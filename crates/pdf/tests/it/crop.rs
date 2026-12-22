//! Crop Image Data to Frames: the pixels no frame shows are left out, and the page looks the same.
use std::sync::Arc;

use designcraft_compose::Cache;
use designcraft_doc::{Asset, AssetId, Content, Document, Fill, Graphic, Item, ItemId, Shape, SpreadRef, build::NewDocument};
use designcraft_geom::{Affine, Point, Rect, shapes};
use designcraft_pdf::{CompressionSettings, Downsample, ImageCompression, PdfOptions, export_pdf};

const PX: (u32, u32) = (80, 60);

/// Every pixel has a colour of its own, so a shift by one shows.
fn colour(x: u32, y: u32) -> [u8; 4] {
    [(x * 3) as u8, (y * 4) as u8, ((x + y) % 7 * 30) as u8, 255]
}

fn encoded(img: impl Into<image::DynamicImage>, format: image::ImageFormat) -> Vec<u8> {
    let mut bytes = Vec::new();
    img.into().write_to(&mut std::io::Cursor::new(&mut bytes), format).unwrap();
    bytes
}

fn rgb_png() -> Vec<u8> {
    encoded(image::RgbaImage::from_fn(PX.0, PX.1, |x, y| image::Rgba(colour(x, y))), image::ImageFormat::Png)
}

/// Smooth, so that JPEG and resampling change it little.
fn gradient() -> image::RgbImage {
    image::RgbImage::from_fn(PX.0, PX.1, |x, y| image::Rgb([(x * 2) as u8 + 40, (y * 3) as u8 + 40, 120]))
}

fn cmyk_tiff() -> Vec<u8> {
    let inks: Vec<u8> = (0..PX.1).flat_map(|y| (0..PX.0).flat_map(move |x| [(x * 3) as u8, (y * 4) as u8, 0, 0])).collect();
    let mut bytes = Vec::new();
    let mut encoder = tiff::encoder::TiffEncoder::new(std::io::Cursor::new(&mut bytes)).unwrap();
    encoder.write_image::<tiff::encoder::colortype::CMYK8>(PX.0, PX.1, &inks).unwrap();
    bytes
}

fn asset(d: &mut Document, data: Vec<u8>) -> AssetId {
    let id = AssetId(d.alloc());
    let mime = designcraft_images::mime(&data).into();
    let asset = Asset { id, name: "photo".into(), mime, data: data.into(), pixels: Some(PX), ..Default::default() };
    d.assets.insert(id, Arc::new(asset));
    id
}

/// Image `asset`, a point a pixel, placed by `graphic` in a frame `frame` that `item` turns.
fn place(d: &mut Document, asset: AssetId, frame: Rect, graphic: Affine, item: Affine) {
    place_filled(d, asset, frame, graphic, item, Fill::default());
}

/// [`place`], with `fill` applied to the image itself.
fn place_filled(d: &mut Document, asset: AssetId, frame: Rect, graphic: Affine, item: Affine, fill: Fill) {
    let mut it = Item::new(ItemId(d.alloc()), d.default_layer(), Shape::Rectangle, shapes::rectangle(frame));
    it.xf = item;
    it.content = Content::Graphic(Graphic {
        layer_options: None,
        asset,
        size: (f64::from(PX.0), f64::from(PX.1)),
        xf: graphic,
        clip: None,
        auto_fit: Default::default(),
        fit_align: 4,
        crop: [0.0; 4],
        wrap: Default::default(),
        fill,
        transparency: Default::default(),
        color: None,
    });
    d.insert_item(SpreadRef::Doc(0), it, None).unwrap();
}

fn export(d: &Document, crop: bool, compression: &CompressionSettings) -> Vec<u8> {
    let opts = PdfOptions { crop_to_frames: crop, compression: compression.clone(), created: Some(1_700_000_000), ..Default::default() };
    export_pdf(d, &Cache::new(), &opts).unwrap()
}

/// The size of each image XObject.
fn image_sizes(bytes: &[u8]) -> Vec<(u32, u32)> {
    use craft_pdf::syntax::object::Name;
    craft_pdf::syntax::Pdf::new(bytes.to_vec())
        .expect("parse")
        .objects()
        .into_iter()
        .filter_map(|o| o.into_stream())
        .filter(|s| s.dict().get::<Name>("Subtype").is_some_and(|n| n.as_str() == "Image"))
        .map(|s| (s.dict().get::<u32>("Width").unwrap(), s.dict().get::<u32>("Height").unwrap()))
        .collect()
}

fn samples(bytes: &[u8]) -> u32 {
    image_sizes(bytes).iter().map(|(w, h)| w * h).sum()
}

/// An image as the first page draws it, its pixels as RGBA.
struct Drawn {
    size: (u32, u32),
    rgba: Vec<[u8; 4]>,
    /// Pixels to page, y growing upwards.
    xf: kurbo::Affine,
}

impl Drawn {
    /// The pixel over page point `p`.
    fn at(&self, p: kurbo::Point) -> Option<[u8; 4]> {
        let q = self.xf.inverse() * p;
        let inside = q.x >= 0.0 && q.y >= 0.0 && q.x < f64::from(self.size.0) && q.y < f64::from(self.size.1);
        inside.then(|| self.rgba[q.y as usize * self.size.0 as usize + q.x as usize])
    }
}

fn drawn_images(bytes: &[u8]) -> Vec<Drawn> {
    use hayro_interpret::font::Glyph;
    use hayro_interpret::{
        BlendMode, ClipPath, Context, Device, GlyphDrawMode, Image, ImageData, InterpreterCache, InterpreterSettings, Paint, PathDrawMode, SoftMask,
        interpret_page,
    };
    struct Rec(Vec<Drawn>);
    impl Device<'_> for Rec {
        fn set_soft_mask(&mut self, _: Option<SoftMask<'_>>) {}
        fn set_blend_mode(&mut self, _: BlendMode) {}
        fn draw_path(&mut self, _: &kurbo::BezPath, _: kurbo::Affine, _: &Paint<'_>, _: &PathDrawMode) {}
        fn push_clip_path(&mut self, _: &ClipPath) {}
        fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'_>>, _: BlendMode) {}
        fn draw_glyph(&mut self, _: &Glyph<'_>, _: kurbo::Affine, _: kurbo::Affine, _: &Paint<'_>, _: &GlyphDrawMode) {}
        fn draw_image(&mut self, image: Image<'_, '_>, xf: kurbo::Affine) {
            let Image::Raster(raster) = image else { return };
            raster.with_rgba(
                |data, alpha| {
                    let size = (data.width(), data.height());
                    let mut rgba: Vec<[u8; 4]> = match &data {
                        ImageData::Rgb(d) => d.data.as_chunks::<3>().0.iter().map(|p| [p[0], p[1], p[2], 255]).collect(),
                        ImageData::Luma(d) => d.data.iter().map(|&v| [v, v, v, 255]).collect(),
                    };
                    if let Some(alpha) = alpha {
                        rgba.iter_mut().zip(&alpha.data).for_each(|(p, a)| p[3] = *a);
                    }
                    self.0.push(Drawn { size, rgba, xf });
                },
                None,
            );
        }
        fn pop_clip_path(&mut self) {}
        fn pop_transparency_group(&mut self) {}
    }
    let pdf = craft_pdf::syntax::Pdf::new(bytes.to_vec()).expect("parse");
    let cache = InterpreterCache::new();
    let mut ctx = Context::new(kurbo::Affine::IDENTITY, kurbo::Rect::new(0.0, 0.0, 1.0, 1.0), &cache, pdf.xref(), InterpreterSettings::default());
    let mut rec = Rec(Vec::new());
    interpret_page(&pdf.pages()[0], &mut ctx, &mut rec);
    rec.0
}

/// The most a colour channel differs between two exports over the image pixels that placement `k`
/// (its `frame`, `graphic` and `item` as [`place`] took them) shows.
fn difference(d: &Document, whole: &[u8], cropped: &[u8], k: usize, (frame, graphic, item): (Rect, Affine, Affine)) -> u8 {
    let height = d.spreads[0].pages[0].height;
    let (whole, cropped) = (drawn_images(whole), drawn_images(cropped));
    let mut worst = 0;
    let mut seen = 0;
    for (x, y) in (0..PX.1).flat_map(|y| (0..PX.0).map(move |x| (x, y))) {
        let p = graphic * Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
        if !frame.contains(p) {
            continue;
        }
        let p = item * p;
        let page = kurbo::Point::new(p.x, height - p.y);
        let (a, b) = (whole[k].at(page).expect("the whole image"), cropped[k].at(page).expect("a pixel its frame shows"));
        worst = a.iter().zip(&b).fold(worst, |m, (a, b)| m.max(a.abs_diff(*b)));
        seen += 1;
    }
    assert!(seen > 0, "the frame shows some of the image");
    worst
}

/// A frame that shows a part away from every edge of the image.
const FRAME: Rect = Rect::new(100.0, 100.0, 130.0, 120.0);

fn straight() -> Affine {
    Affine::translate((80.0, 80.0))
}

#[test]
fn a_cropped_image_looks_like_the_whole_one_in_its_frame() {
    let sheared = straight() * Affine::rotate(0.3) * Affine::new([1.0, 0.0, 0.2, 1.0, 0.0, 0.0]);
    let mut half_clear = image::RgbaImage::from_fn(PX.0, PX.1, |x, y| image::Rgba(colour(x, y)));
    half_clear.enumerate_pixels_mut().for_each(|(x, _, p)| p[3] = (x * 3) as u8);
    let grey = image::GrayImage::from_fn(PX.0, PX.1, |x, y| image::Luma([(x * 2 + y) as u8]));
    let files = [
        ("RGB PNG", rgb_png()),
        ("PNG with alpha", encoded(half_clear, image::ImageFormat::Png)),
        ("grey PNG", encoded(grey, image::ImageFormat::Png)),
        ("RGB TIFF", encoded(gradient(), image::ImageFormat::Tiff)),
        ("CMYK TIFF", cmyk_tiff()),
    ];
    for (name, file) in files {
        for (graphic, item) in [(straight(), Affine::IDENTITY), (sheared, Affine::IDENTITY), (straight(), Affine::rotate_about(0.4, FRAME.center()))]
        {
            let mut d = Document::new(&NewDocument::default());
            let id = asset(&mut d, file.clone());
            place(&mut d, id, FRAME, graphic, item);
            let (whole, cropped) = (export(&d, false, &Default::default()), export(&d, true, &Default::default()));
            assert!(samples(&cropped) * 2 < samples(&whole), "{name}: {:?} of {:?}", image_sizes(&cropped), image_sizes(&whole));
            assert_eq!(difference(&d, &whole, &cropped, 0, (FRAME, graphic, item)), 0, "{name}");
        }
    }
}

#[test]
fn an_image_placed_twice_keeps_both_parts() {
    let mut d = Document::new(&NewDocument::default());
    let id = asset(&mut d, rgb_png());
    // The left and the right end of the image's upper half.
    let left = (Rect::new(80.0, 80.0, 100.0, 95.0), straight(), Affine::IDENTITY);
    let right = (Rect::new(300.0, 80.0, 320.0, 95.0), Affine::translate((240.0, 80.0)), Affine::IDENTITY);
    for (frame, graphic, item) in [left, right] {
        place(&mut d, id, frame, graphic, item);
    }
    let (whole, cropped) = (export(&d, false, &Default::default()), export(&d, true, &Default::default()));
    assert!(samples(&cropped) < samples(&whole));
    for (k, placement) in [left, right].into_iter().enumerate() {
        assert_eq!(difference(&d, &whole, &cropped, k, placement), 0, "placement {k}");
    }
}

/// The same file placed as two assets, each showing its own part.
#[test]
fn equal_files_are_cropped_each_to_its_own_frame() {
    let mut d = Document::new(&NewDocument::default());
    let placements = [
        (Rect::new(80.0, 80.0, 100.0, 95.0), straight(), Affine::IDENTITY),
        (Rect::new(300.0, 120.0, 320.0, 140.0), Affine::translate((240.0, 80.0)), Affine::IDENTITY),
    ];
    for (frame, graphic, item) in placements {
        let id = asset(&mut d, rgb_png());
        place(&mut d, id, frame, graphic, item);
    }
    let (whole, cropped) = (export(&d, false, &Default::default()), export(&d, true, &Default::default()));
    for (k, placement) in placements.into_iter().enumerate() {
        assert_eq!(difference(&d, &whole, &cropped, k, placement), 0, "placement {k}");
    }
}

#[test]
fn a_crop_keeps_the_resolution_downsampling_chose() {
    let color = ImageCompression { downsample: Downsample::Bicubic, ppi: 144.0, above_ppi: 150.0, ..Default::default() };
    let compression = CompressionSettings { gray: color.clone(), color, ..Default::default() };
    // 288 pixels an inch.
    let graphic = Affine::translate((90.0, 90.0)) * Affine::scale(0.25);
    let frame = Rect::new(95.0, 94.0, 105.0, 101.0);
    let mut d = Document::new(&NewDocument::default());
    let id = asset(&mut d, encoded(gradient(), image::ImageFormat::Png));
    place(&mut d, id, frame, graphic, Affine::IDENTITY);
    let (whole, cropped) = (export(&d, false, &compression), export(&d, true, &compression));
    assert!(samples(&whole) < PX.0 * PX.1, "downsampled");
    assert!(samples(&cropped) < samples(&whole));
    let pixels_a_point = |bytes: &[u8]| {
        let [a, b, ..] = drawn_images(bytes)[0].xf.as_coeffs();
        1.0 / a.hypot(b)
    };
    let (w, c) = (pixels_a_point(&whole), pixels_a_point(&cropped));
    assert!(c >= w * 0.99 && c < w * 1.1, "{c} pixels a point cropped, {w} whole");
    assert!(difference(&d, &whole, &cropped, 0, (frame, graphic, Affine::IDENTITY)) < 12);
}

#[test]
fn a_jpeg_is_written_again_only_for_a_worthwhile_crop() {
    let jpeg = encoded(gradient(), image::ImageFormat::Jpeg);
    let export_framed = |frame: Rect| {
        let mut d = Document::new(&NewDocument::default());
        let id = asset(&mut d, jpeg.clone());
        place(&mut d, id, frame, straight(), Affine::IDENTITY);
        (export(&d, false, &Default::default()), export(&d, true, &Default::default()), d)
    };
    // All but the image's last four columns, one of which the crop's margin leaves out.
    let (_, passed, _) = export_framed(Rect::new(80.0, 80.0, 156.0, 140.0));
    assert_eq!(image_sizes(&passed), [PX], "not worth a second lossy generation");
    let (whole, cropped, d) = export_framed(FRAME);
    assert!(samples(&cropped) * 2 < samples(&whole));
    assert!(difference(&d, &whole, &cropped, 0, (FRAME, straight(), Affine::IDENTITY)) < 12);
}

/// A swatch colours a grey image through a mask of the image's darkness, which is cropped too.
#[test]
fn a_grey_image_coloured_by_a_swatch_is_cropped() {
    let grey = image::GrayImage::from_fn(PX.0, PX.1, |x, y| image::Luma([(x * 2 + y) as u8]));
    let mut d = Document::new(&NewDocument::default());
    let id = asset(&mut d, encoded(grey, image::ImageFormat::Png));
    let black = Fill { swatch: designcraft_color::swatch::BLACK.into(), ..Fill::none() };
    place_filled(&mut d, id, FRAME, straight(), Affine::IDENTITY, black);
    let (whole, cropped) = (export(&d, false, &Default::default()), export(&d, true, &Default::default()));
    assert!(drawn_images(&whole).is_empty(), "the image is in a mask");
    assert!(samples(&cropped) * 2 < samples(&whole), "{:?} of {:?}", image_sizes(&cropped), image_sizes(&whole));
}

#[test]
fn an_image_its_frame_shows_all_of_is_written_as_without_the_option() {
    let mut d = Document::new(&NewDocument::default());
    let id = asset(&mut d, rgb_png());
    place(&mut d, id, Rect::new(80.0, 80.0, 160.0, 140.0), straight(), Affine::IDENTITY);
    assert_eq!(export(&d, true, &Default::default()), export(&d, false, &Default::default()));
}
