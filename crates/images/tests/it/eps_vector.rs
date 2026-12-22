//! The artwork of an EPS as a PDF: what is kept, replaced and refused.

use designcraft_images::{EpsMode, eps_facts, eps_preview, eps_vector_pdf};

fn eps(body: &str) -> Vec<u8> {
    format!("%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 100 50\n%%EndComments\n{body}\n%%EOF\n").into_bytes()
}

/// `ps` in a DOS EPS with a grey TIFF preview.
fn with_preview(ps: &[u8]) -> Vec<u8> {
    let mut tiff = Vec::new();
    let grey = image::DynamicImage::ImageLuma8(image::GrayImage::from_pixel(10, 5, image::Luma([128])));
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

fn holds(pdf: &[u8], what: &str) -> bool {
    pdf.windows(what.len()).any(|w| w == what.as_bytes())
}

const SPOT: &str = "[/Separation (Test Orange) /DeviceCMYK { 0 exch dup 0.5 mul exch 0 }] setcolorspace 1 setcolor \
                    50 10 moveto 90 10 lineto 70 40 lineto closepath fill";

#[test]
fn artwork_keeps_its_spot_colour_and_goes_before_the_preview() {
    let file = with_preview(&eps(SPOT));
    assert!(eps_preview(&file).is_some());
    let made = eps_vector_pdf(&file).unwrap();
    assert!(holds(&made.pdf, "/Test#20Orange"), "{}", String::from_utf8_lossy(&made.pdf));
    assert!(!holds(&made.pdf, "/Image"), "no picture of it");
    let facts = eps_facts(&file, false).unwrap();
    assert_eq!((facts.mode, facts.pending, facts.reason), (EpsMode::Vector, false, None));
}

#[test]
fn a_font_the_file_lacks_is_replaced_and_named_once() {
    let text = |font: &str| format!("/{font} findfont 12 scalefont setfont 5 20 moveto (Aa) show");
    let facts = eps_facts(&eps(&format!("{} {} {}", text("NoSuchFace"), text("Another"), text("NoSuchFace"))), true).unwrap();
    assert_eq!(facts.mode, EpsMode::VectorWarnings);
    assert_eq!(facts.notes.substituted_fonts, ["NoSuchFace", "Another"]);
    // The names of one file aren't carried to the next, a failed one included.
    assert!(eps_vector_pdf(&eps(&format!("/Third findfont pop {SPOT_ERROR}"))).is_err());
    let next = eps_facts(&eps(&format!("{SPOT} ")), true).unwrap();
    assert!(next.notes.substituted_fonts.is_empty(), "{:?}", next.notes);
}

/// An error before anything is painted.
const SPOT_ERROR: &str = "1 0 idiv";

/// Each of these ends, and says why it shows what it does.
#[test]
fn a_file_that_fails_or_never_ends_keeps_what_was_painted_or_falls_back() {
    let mode = |file: &[u8]| {
        let facts = eps_facts(file, true).unwrap();
        assert!(!facts.pending);
        assert_eq!(facts.reason.is_some(), matches!(facts.mode, EpsMode::Preview | EpsMode::Placeholder), "{facts:?}");
        assert_eq!(!facts.notes.warnings.is_empty(), facts.mode == EpsMode::VectorWarnings, "{facts:?}");
        facts
    };
    for (body, limit) in [
        ("{ } loop", true),
        ("{ 4000000 string pop } loop", true),
        ("/f { 1 f } def f", true),
        // A picture that is announced and isn't there.
        ("100000 100000 8 [100000 0 0 100000 0 0] { ( ) } image", true),
        ("1 0 idiv", false),
        // A binary token of the older language level.
        ("\u{1}\u{2}\u{3}", false),
    ] {
        let broken = mode(&eps(body));
        assert_eq!(broken.mode, EpsMode::Placeholder, "{body}");
        assert_eq!(broken.reason.as_deref() == Some("The file used too much time or memory."), limit, "{body}: {:?}", broken.reason);
        assert_eq!(mode(&with_preview(&eps(body))).mode, EpsMode::Preview, "{body}");
        assert_eq!(mode(&eps(&format!("{SPOT} {body}"))).mode, EpsMode::VectorWarnings, "{body}");
    }
    assert_eq!(mode(&eps("newpath 1 1 moveto")).mode, EpsMode::Placeholder, "nothing is painted");
    assert!(eps_facts(b"%PDF-1.4", true).is_none(), "not an EPS");
}
