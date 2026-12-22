//! Lab swatches in an exported PDF: a print file takes them as inks, a screen file as RGB.
use craft_pdf::syntax::Pdf;
use designcraft_color::{Color, Gradient, GradientKind, GradientStop, Swatch, SwatchValue};
use designcraft_compose::Cache;
use designcraft_doc::{Document, Fill, Intent, Item, ItemId, Shape, SpreadRef, build::NewDocument};
use designcraft_geom::{Rect, shapes};
use designcraft_pdf::{PdfOptions, Standard, export_pdf_with_report};

const PLUM: Color = Color::Lab { l: 45.0, a: 40.0, b: -20.0 };

/// A box filled with the Lab swatch Plum, and one with a gradient from Plum to a CMYK colour with
/// its midpoint off centre.
fn document(intent: Intent) -> Document {
    let mut d = Document::new(&NewDocument { width: 120.0, height: 120.0, facing_pages: false, ..Default::default() });
    d.settings.intent = intent;
    d.swatches.push(Swatch::color("Plum", PLUM));
    let stops = vec![GradientStop { midpoint: 0.3, ..GradientStop::new(0.0, PLUM) }, GradientStop::new(1.0, Color::cmyk(0.0, 0.2, 0.9, 0.0))];
    d.swatches
        .push(Swatch { value: SwatchValue::Gradient { gradient: Gradient { kind: GradientKind::Linear, stops } }, ..Swatch::color("Fade", PLUM) });
    for (x, swatch) in [(10.0, "Plum"), (65.0, "Fade")] {
        let mut item = Item::new(ItemId(d.alloc()), d.default_layer(), Shape::Rectangle, shapes::rectangle(Rect::new(x, 10.0, x + 40.0, 100.0)));
        item.fill = Fill::swatch(swatch);
        d.insert_item(SpreadRef::Doc(0), item, None).unwrap();
    }
    d
}

fn page_content(bytes: &[u8]) -> String {
    let pdf = Pdf::new(bytes.to_vec()).unwrap();
    let page = &pdf.pages()[0];
    String::from_utf8_lossy(page.page_stream().unwrap()).into_owned()
}

#[test]
fn lab_prints_as_inks_and_shows_as_rgb_on_screen() {
    let print = export_pdf_with_report(&document(Intent::Print), &Cache::new(), &PdfOptions { standard: Standard::PdfX4, ..Default::default() });
    let print = print.unwrap();
    assert!(!print.warnings.iter().any(|w| w.contains("RGB")), "no RGB in the print file: {:?}", print.warnings);

    // How many numbers each fill colour is given in: PDF/A sets RGB through a colour space (`scn`), not `rg`.
    let fills = |content: &str| {
        let (mut numbers, mut fills) = (0, Vec::new());
        for token in content.split_ascii_whitespace() {
            if matches!(token, "k" | "rg" | "g" | "sc" | "scn") {
                fills.push(numbers);
            }
            numbers = if token.parse::<f32>().is_ok() { numbers + 1 } else { 0 };
        }
        fills
    };
    let plain = PdfOptions { compress: false, ..Default::default() };
    let x4 = PdfOptions { standard: Standard::PdfX4, ..plain.clone() };
    let archive = PdfOptions { standard: Standard::PdfA2b, created: Some(1_700_000_000), ..plain.clone() };
    for (intent, options, inks) in
        [(Intent::Print, &plain, true), (Intent::Print, &x4, true), (Intent::Web, &plain, false), (Intent::Print, &archive, false)]
    {
        let mut d = document(intent);
        // The solid box alone.
        d.swatches.retain(|s| s.name != "Fade");
        let report = export_pdf_with_report(&d, &Cache::new(), options).unwrap();
        let content = page_content(&report.bytes);
        assert_eq!(fills(&content), [if inks { 4 } else { 3 }], "{intent:?} {:?}: {content}", options.standard);
    }
}
