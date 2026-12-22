//! What a print job leaves out or sends whole: placeholders, placed-image compression, complete
//! fonts and picture pages.

use std::sync::Arc;

use designcraft_compose::Cache;
use designcraft_doc::{AssetRole, Document};
use skrifa::raw::TableProvider as _;

use crate::tests::{doc_with_text, extract_text, image_xobjects, place};
use crate::*;

fn png(side: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(side, side, |x, y| image::Rgb([(x * 7 % 256) as u8, (y * 5 % 256) as u8, (x * y % 256) as u8]));
    let mut bytes = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
    bytes
}

fn export(d: &Document, opts: &PdfOptions) -> ExportReport {
    export_pdf_with_report(d, &Cache::new(), opts).unwrap()
}

#[test]
fn rgb_pages_hold_their_pixels_at_their_size() {
    let pages = [(3u32, 2u32), (1, 4)].map(|(w, h)| {
        let pixels: Vec<u8> = (0..w * h * 3).map(|n| (n * 11) as u8).collect();
        RgbPage { points: (w as f32 * 10.0, h as f32 * 10.0), size: (w, h), pixels }
    });
    let want: Vec<Vec<u8>> = pages.iter().map(|page| page.pixels.clone()).collect();
    let bytes = rgb_pdf(pages.into_iter().map(Ok), "Two pages").unwrap();
    let mut images = image_xobjects(&bytes);
    images.sort_by_key(|(_, samples)| samples.len());
    let mut sorted = want;
    sorted.sort_by_key(Vec::len);
    assert_eq!(images, sorted.into_iter().map(|samples| ("DeviceRGB".to_string(), samples)).collect::<Vec<_>>());
    let pdf = craft_pdf::syntax::Pdf::new(bytes).unwrap();
    assert_eq!(pdf.pages().iter().map(|page| page.render_dimensions()).collect::<Vec<_>>(), [(30.0, 20.0), (10.0, 40.0)]);
}

#[test]
fn placeholders_leave_out_images_and_nothing_else() {
    let mut d = doc_with_text("Beside the picture");
    place(&mut d, png(20), (20, 20));
    let all = export(&d, &PdfOptions::default());
    let none = export(&d, &PdfOptions { placeholder_graphics: true, ..Default::default() });
    assert_eq!((image_xobjects(&all.bytes).len(), image_xobjects(&none.bytes).len()), (1, 0));
    assert_eq!(extract_text(&none.bytes), extract_text(&all.bytes));
    assert_eq!(none.pages, all.pages);
    assert_eq!(drawn_graphics(&d, &Cache::new(), &PdfOptions::default()), Ok(1));
    let second = PdfOptions { pages: Some(vec![1]), ..Default::default() };
    assert_eq!(drawn_graphics(&d, &Cache::new(), &second), Ok(0), "the picture is on page 1");
    // A picture the export made of the page's own objects stays one.
    for asset in d.assets.values_mut() {
        Arc::make_mut(asset).role = AssetRole::Rendered;
    }
    let rendered = export(&d, &PdfOptions { placeholder_graphics: true, ..Default::default() });
    assert_eq!(image_xobjects(&rendered.bytes).len(), 1);
}

#[test]
fn placed_compression_spares_the_pictures_an_export_made() {
    let mut d = Document::new(&Default::default());
    // 200 pixels, 50 pt each: far below 9 ppi, so scale the frame's graphic down to 72 pt.
    place(&mut d, png(200), (200, 200));
    d.update_items(
        |it| it.graphic().is_some(),
        |it| {
            if let designcraft_doc::Content::Graphic(g) = &mut it.content {
                g.xf = designcraft_geom::Affine::translate((72.0, 72.0)) * designcraft_geom::Affine::scale(72.0 / 200.0);
            }
        },
    );
    let mut placed = CompressionSettings::default();
    for class in [&mut placed.color, &mut placed.gray] {
        (class.downsample, class.ppi, class.above_ppi) = (Downsample::Average, 72.0, 72.0);
    }
    let opts = PdfOptions { placed_compression: Some(placed), ..Default::default() };
    let samples = |d: &Document| image_xobjects(&export(d, &opts).bytes)[0].1.len();
    let file = samples(&d);
    for asset in d.assets.values_mut() {
        Arc::make_mut(asset).role = AssetRole::Rendered;
    }
    assert!(file < samples(&d), "a placed file is reduced, a rendered picture isn't");
}

/// `font` with its embedding permission set to Restricted.
fn restricted(mut font: Vec<u8>) -> Vec<u8> {
    let tables = usize::from(u16::from_be_bytes([font[4], font[5]]));
    let record = (0..tables).map(|i| 12 + 16 * i).find(|&r| &font[r..r + 4] == b"OS/2").unwrap();
    let table = u32::from_be_bytes(font[record + 8..record + 12].try_into().unwrap()) as usize;
    font[table + 8..table + 10].copy_from_slice(&2u16.to_be_bytes());
    font
}

/// How many glyphs each font program in the PDF holds. The bundled and test fonts are TrueType, which goes in as a
/// font file of its own.
fn embedded_glyphs(bytes: &[u8]) -> Vec<u16> {
    let pdf = craft_pdf::syntax::Pdf::new(bytes.to_vec()).unwrap();
    let streams = pdf.objects().into_iter().filter_map(|o| o.into_stream());
    streams.filter_map(|s| Some(skrifa::FontRef::new(&s.decoded().ok()?).ok()?.maxp().ok()?.num_glyphs())).collect()
}

#[test]
fn complete_fonts_hold_more_than_the_text_and_restricted_ones_keep_their_subset() {
    let in_font = |text: &str, family: &str| {
        let mut d = doc_with_text(text);
        let sid = *d.stories.keys().next().unwrap();
        d.story_mut(sid).unwrap().format_chars(0..text.len(), |f| f.over.font_family = Some(family.into()));
        d
    };
    let d = in_font("Only a few of the glyphs", designcraft_fonts::DEFAULT_FAMILY);
    let complete = PdfOptions { font_subset_percent: 0.0, ..Default::default() };
    let (subset, whole) = (export(&d, &PdfOptions::default()), export(&d, &complete));
    let face = designcraft_fonts::FontDb::global().face(designcraft_fonts::DEFAULT_FAMILY, "Regular");
    let all = face.skrifa().unwrap().maxp().unwrap().num_glyphs();
    assert_eq!(embedded_glyphs(&whole.bytes), [all]);
    let used = embedded_glyphs(&subset.bytes);
    assert!(used.len() == 1 && used[0] < all, "{used:?} of {all}");
    assert_eq!(extract_text(&whole.bytes), extract_text(&subset.bytes), "the added glyphs are on no page");
    assert!(whole.subset_fallbacks.is_empty(), "{:?}", whole.subset_fallbacks);
    // Archiving forbids drawing .notdef and some character codes: every added glyph must pass.
    let archive = PdfOptions { standard: Standard::PdfA2b, ..complete.clone() };
    assert!(export_pdf_with_report(&d, &Cache::new(), &archive).is_ok());
    // PDF/X-1a is written anew with the glyphs its pages draw: the export says that the fonts aren't whole.
    let flattened = export(&d, &PdfOptions { standard: Standard::PdfX1a, ..complete.clone() });
    assert_eq!(flattened.subset_fallbacks.len(), 1, "{:?}", flattened.warnings);
    assert!(flattened.warnings.iter().any(|w| w.contains("PDF/X-1a") && w.contains(designcraft_fonts::DEFAULT_FAMILY)), "{:?}", flattened.warnings);
    assert!(embedded_glyphs(&flattened.bytes).iter().all(|&glyphs| glyphs < all));

    const FAMILY: &str = "DC Test PDF Restricted";
    let font = designcraft_fonts::testing::font_with(FAMILY, &['a', 'b']).unwrap();
    designcraft_fonts::FontDb::global().add_font(restricted(font));
    let d = in_font("ab", FAMILY);
    let kept = export(&d, &complete);
    assert_eq!(kept.subset_fallbacks.len(), 1);
    assert!(kept.subset_fallbacks[0].starts_with(FAMILY), "{:?}", kept.subset_fallbacks);
    assert!(kept.warnings.iter().any(|w| w.contains(FAMILY)), "{:?}", kept.warnings);
    let used = embedded_glyphs(&kept.bytes);
    assert_eq!((used.len(), used), (1, embedded_glyphs(&export(&d, &PdfOptions::default()).bytes)), "the same subset");
}
