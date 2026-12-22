//! The import options dialog's preview shows a file as it would be placed.
use designcraft_doc::{ImportOptions, PngBackground};
use designcraft_render::{Rendered, import_preview};
use image::{ExtendedColorType, ImageEncoder};

use super::placed_pdf::pdf;

fn preview(bytes: &[u8], side: u32, options: &ImportOptions) -> Rendered {
    let shown = import_preview(bytes, 0, side, options, None, &|| false).unwrap().picture;
    assert!(shown.width.max(shown.height) <= side, "{}×{} in {side}", shown.width, shown.height);
    shown
}

#[test]
fn a_preview_applies_the_options() {
    let page = pdf("/MediaBox[0 0 40 40]", "1 0 0 rg 0 0 20 40 re f", &[]);
    let clear = preview(&page, 80, &ImportOptions::STORED);
    assert_eq!((clear.pixel(20, 40)[3], clear.pixel(60, 40)[3]), (255, 0));
    let paper = preview(&page, 80, &ImportOptions { pdf_transparent: false, ..ImportOptions::STORED });
    assert_eq!((paper.pixel(20, 40), paper.pixel(60, 40)), (clear.pixel(20, 40), [255; 4]));
    // A choice of layers for a page without any changes nothing.
    let gone = ["Gone".to_string()];
    assert_eq!(import_preview(&page, 0, 80, &ImportOptions::STORED, Some(&gone[..]), &|| false).unwrap().picture.pixels, clear.pixels);

    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png).write_image(&[10, 200, 90, 0].repeat(300 * 100), 300, 100, ExtendedColorType::Rgba8).unwrap();
    assert_eq!(preview(&png, 60, &ImportOptions::STORED).pixel(30, 10)[3], 0);
    let white = preview(&png, 60, &ImportOptions { png_background: PngBackground::White, ..ImportOptions::STORED });
    assert_eq!((white.width, white.height, white.pixel(30, 10)), (60, 20, [255; 4]));

    for (bytes, page) in [(&b"no picture"[..], 0), (&page[..], 7), (&page[..40], 0)] {
        assert!(import_preview(bytes, page, 80, &ImportOptions::STORED, None, &|| false).is_err_and(|why| !why.is_empty()));
    }
}
