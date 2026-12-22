//! Each test page is built here, object by object.

use super::*;

type InkCmyk = (&'static str, [f32; 4]);

const GOLD: InkCmyk = ("Brand Gold", [0.0, 0.3, 1.0, 0.0]);
const NAVY: InkCmyk = ("Brand Navy", [1.0, 0.8, 0.0, 0.3]);
const TEAL: InkCmyk = ("Teal", [0.9, 0.0, 0.4, 0.1]);

/// A Separation colour space with a DeviceCMYK alternate.
fn separation((name, [c, m, y, k]): InkCmyk) -> String {
    let name = name.replace(' ', "#20");
    format!("[/Separation/{name}/DeviceCMYK<</FunctionType 2/Domain[0 1]/N 1/C0[0 0 0 0]/C1[{c} {m} {y} {k}]>>]")
}

fn stream(dict: &str, data: &str) -> String {
    format!("<<{dict}/Length {}>>\nstream\n{data}\nendstream", data.len())
}

fn pdf(objects: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut xref = format!("xref\n0 {}\n0000000000 65535 f\r\n", objects.len() + 1);
    for (i, object) in objects.iter().enumerate() {
        xref.push_str(&format!("{:010} 00000 n\r\n", out.len()));
        out.extend(format!("{} 0 obj\n{object}\nendobj\n", i + 1).into_bytes());
    }
    let at = out.len();
    out.extend(format!("{xref}trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{at}\n%%EOF\n", objects.len() + 1).into_bytes());
    out
}

/// A page that paints `content`. Its resources name the spaces Gold, Teal and Duo (a DeviceN space of gold and navy);
/// navy alone is only in the form, the shading Fade and the image Picture. The image Palette is indexed in gold.
fn page(content: &str) -> Vec<u8> {
    let (gold, navy, teal) = (separation(GOLD), separation(NAVY), separation(TEAL));
    let fade = "<</FunctionType 2/Domain[0 1]/N 1/C0[1]/C1[0]>>";
    let resources = format!(
        "/ColorSpace<</Gold {gold}/Teal {teal}/Duo[/DeviceN[/Brand#20Gold/Brand#20Navy]/DeviceCMYK 8 0 R]>>\
         /XObject<</Form 5 0 R/Picture 6 0 R/Palette 7 0 R>>\
         /Shading<</Fade<</ShadingType 2/ColorSpace {navy}/Coords[0 0 100 0]/Function {fade}>>>>\
         /ExtGState<</Clear<</ca 0/CA 0>>>>/Font<</F<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>>>"
    );
    let image = "/Type/XObject/Subtype/Image/Width 1/Height 1/BitsPerComponent 8/ColorSpace";
    // The CMYK of gold and navy added up.
    let duo = "{2 copy 0.8 mul exch 0.3 mul add 2 index 2 index 0.3 mul 5 -1 roll pop}";
    pdf(&[
        "<</Type/Catalog/Pages 2 0 R>>".into(),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".into(),
        format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 100]/Resources<<{resources}>>/Contents 4 0 R>>"),
        stream("", content),
        stream(
            &format!("/Type/XObject/Subtype/Form/BBox[0 0 100 100]/Resources<</ColorSpace<</Navy {navy}>>>>"),
            "/Navy cs 1 scn 50 50 40 40 re f",
        ),
        stream(&format!("{image}{navy}"), "A"),
        stream(&format!("{image}[/Indexed{gold} 1<00FF>]"), "\u{1}"),
        stream("/FunctionType 4/Domain[0 1 0 1]/Range[0 1 0 1 0 1 0 1]", duo),
    ])
}

fn assert_inks(case: &str, found: &PdfSpots, want: &[InkCmyk]) {
    let names: Vec<&str> = found.spots.iter().map(|s| s.name.as_str()).collect();
    let wanted: Vec<&str> = want.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, wanted, "{case}");
    for (spot, (_, ink)) in found.spots.iter().zip(want) {
        let same = matches!(spot.color, SpotColor::Cmyk(c) if c.iter().zip(ink).all(|(a, b)| (a - b).abs() < 1e-5));
        assert!(same, "{case}: {spot:?} is not {ink:?}");
    }
}

#[test]
fn a_page_lists_the_inks_it_paints_in_paint_order_with_their_cmyk() {
    let cases: [(&str, &str, &[InkCmyk]); 12] = [
        ("directly, then in a form", "/Gold cs 1 scn 0 0 40 40 re f /Form Do", &[GOLD, NAVY]),
        ("in a form, then directly", "/Form Do /Gold cs 1 scn 0 0 40 40 re f /Form Do", &[NAVY, GOLD]),
        ("a stroke, then a shading", "/Gold CS 1 SCN 5 5 40 40 re S /Fade sh", &[GOLD, NAVY]),
        ("an image", "q 40 0 0 40 0 0 cm /Picture Do Q", &[NAVY]),
        ("an indexed image", "q 40 0 0 40 0 0 cm /Palette Do Q", &[GOLD]),
        ("a DeviceN space", "/Duo cs 1 0.5 scn 0 0 40 40 re f", &[GOLD, NAVY]),
        ("text", "BT /F 12 Tf 10 10 Td /Gold cs 1 scn (Hi) Tj ET", &[GOLD]),
        ("invisible text", "BT /F 12 Tf 3 Tr 10 10 Td /Gold cs 1 scn (Hi) Tj ET", &[]),
        ("a process colour", "0 1 1 0 k 0 0 40 40 re f", &[]),
        ("a path that is not painted", "/Gold cs 1 scn /Gold CS 1 SCN 0 0 40 40 re n", &[]),
        ("paths and a shading at opacity 0", "/Clear gs /Gold cs 1 scn /Teal CS 1 SCN 0 0 40 40 re B /Fade sh", &[]),
        ("an image at opacity 0", "/Clear gs q 40 0 0 40 0 0 cm /Picture Do Q", &[]),
    ];
    for (case, content, want) in cases {
        let found = pdf_page_spots(&page(content), 0).unwrap_or_else(|e| panic!("{case}: {e}"));
        assert_inks(case, &found, want);
        assert!(found.complete, "{case}");
    }
}

/// With butt caps a stroke of a single closed point draws nothing (ISO 32000-2 §8.5.3.2).
#[test]
fn a_stroke_that_draws_nothing_leaves_no_ink_to_the_next_paint() {
    let found = pdf_page_spots(&page("/Gold CS 1 SCN 5 5 m h S /Teal cs 1 scn 0 0 40 40 re f"), 0).unwrap();
    assert_inks("a point stroked in gold, then teal", &found, &[TEAL]);
}

#[test]
fn a_page_past_the_paint_limit_gives_the_inks_found_so_far() {
    let bytes = page("/Gold cs 1 scn 0 0 40 40 re f /Form Do /Teal cs 1 scn 0 0 40 40 re f");
    let cut = page_spots_within(&bytes, 0, 2).unwrap();
    assert_inks("two paints of three", &cut, &[GOLD, NAVY]);
    assert!(!cut.complete);
    let whole = page_spots_within(&bytes, 0, 3).unwrap();
    assert_inks("all three", &whole, &[GOLD, NAVY, TEAL]);
    assert!(whole.complete);
}

#[test]
fn a_missing_page_and_damaged_files_are_errors() {
    let bytes = page("/Gold cs 1 scn 0 0 40 40 re f /Form Do");
    for at in [1, usize::MAX] {
        assert!(pdf_page_spots(&bytes, at).is_err(), "page {at}");
    }
    for garbage in [b"".as_slice(), b"not a PDF", b"%PDF-1.7\ngarbage"] {
        assert!(pdf_page_spots(garbage, 0).is_err(), "{garbage:?}");
    }
    // A cut file may still be repaired; it must only not panic.
    for n in (0..bytes.len()).step_by(29) {
        let _ = pdf_page_spots(&bytes[..n], 0);
    }
}
