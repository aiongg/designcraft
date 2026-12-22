//! Mixed inks in an exported PDF: a fill and a gradient stop name the inks they print with.
use craft_pdf::syntax::{
    Pdf,
    object::{Array, Dict, Name, Object},
};
use designcraft_color::{
    Color, ColorType, Gradient, GradientKind, GradientStop, InkPart, InkRef, MixedInk, ProcessInk, Swatch, SwatchValue, cms::SRGB,
};
use designcraft_compose::Cache;
use designcraft_doc::{Document, Fill, Item, ItemId, Shape, SpreadRef, build::NewDocument};
use designcraft_geom::{Rect, shapes};
use designcraft_pdf::{ColorConversion, OutputSettings, PdfOptions, Standard, export_pdf_with_report};

/// A box filled with `fill` at `tint`, in a document with the spots Gold and Navy, the mixed ink "Gold Sky"
/// (Cyan 20, Gold 50) and the gradient "Fade" on `stops`.
fn document(fill: &str, tint: f32, stops: Vec<GradientStop>) -> Document {
    let mut d = Document::new(&NewDocument { width: 120.0, height: 120.0, facing_pages: false, ..Default::default() });
    for (name, color) in [("Gold", Color::cmyk(0.0, 0.3, 0.9, 0.1)), ("Navy", Color::cmyk(1.0, 0.8, 0.0, 0.4))] {
        d.swatches.push(Swatch { value: SwatchValue::Color { color, color_type: ColorType::Spot }, ..Swatch::color(name, color) });
    }
    let parts = vec![InkPart::new(InkRef::Process(ProcessInk::Cyan), 20.0), InkPart::new(InkRef::Spot("Gold".into()), 50.0)];
    d.swatches.push(Swatch { mixed: Some(MixedInk::new(parts)), ..Swatch::color("Gold Sky", Color::BLACK) });
    d.swatches.push(Swatch {
        value: SwatchValue::Gradient { gradient: Gradient { kind: GradientKind::Linear, stops } },
        ..Swatch::color("Fade", Color::BLACK)
    });
    d.refresh_gradient_stops();
    let mut item = Item::new(ItemId(d.alloc()), d.default_layer(), Shape::Rectangle, shapes::rectangle(Rect::new(10.0, 10.0, 110.0, 110.0)));
    item.fill = Fill { tint, ..Fill::swatch(fill) };
    d.insert_item(SpreadRef::Doc(0), item, None).unwrap();
    d
}

fn space(array: &Array<'_>) -> (String, Vec<String>) {
    let text = |n: Name<'_>| String::from_utf8_lossy(n.as_ref()).into_owned();
    let mut it = array.flex_iter();
    let family = text(it.next::<Name<'_>>().unwrap());
    let inks = match family.as_str() {
        "Separation" => vec![text(it.next::<Name<'_>>().unwrap())],
        "DeviceN" => it.next::<Array<'_>>().unwrap().iter::<Name<'_>>().map(text).collect(),
        _ => Vec::new(),
    };
    (family, inks)
}

/// The box's fill: the inks its color space names with their amounts, in the order written. Device color
/// has the operator's name in their place.
fn fill_of(d: &Document, options: &PdfOptions) -> (Vec<String>, Vec<f32>) {
    let report = export_pdf_with_report(d, &Cache::new(), &PdfOptions { compress: false, ..options.clone() }).unwrap();
    let pdf = Pdf::new(report.bytes).unwrap();
    let page = &pdf.pages()[0];
    let mut found = None;
    let mut ops = page.operations();
    while let Some(op) = ops.next() {
        let operator: &[u8] = op.operator;
        let numbers = || op.operands().cloned().filter_map(Object::into_f32).collect::<Vec<f32>>();
        match operator {
            b"k" | b"rg" | b"g" => found = Some((vec![String::from_utf8_lossy(operator).into_owned()], numbers())),
            b"cs" => {
                let name = op.operands().last().cloned().and_then(Object::into_name).expect("a color space's name");
                let array = page.resources().color_spaces.get::<Array<'_>>(name.as_ref());
                found = Some((array.map(|a| space(&a).1).unwrap_or_default(), Vec::new()));
            }
            b"scn" | b"sc" => {
                if let Some((_, values)) = &mut found {
                    *values = numbers();
                }
            }
            _ => {}
        }
    }
    found.expect("the page has a fill")
}

fn near(got: &[f32], want: &[f32]) -> bool {
    got.len() == want.len() && got.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.005)
}

#[test]
fn a_mixed_fill_names_the_inks_it_prints_with() {
    let x4 = PdfOptions { standard: Standard::PdfX4, ..Default::default() };
    let check = |d: &Document, options: &PdfOptions, inks: &[&str], amounts: &[f32]| {
        let (names, values) = fill_of(d, options);
        assert_eq!(names, inks, "{values:?}");
        assert!(near(&values, amounts), "{names:?}: {values:?}, not {amounts:?}");
    };
    check(&document("Gold Sky", 1.0, Vec::new()), &x4, &["Cyan", "Gold"], &[0.2, 0.5]);
    // An object's tint takes the same share of every ink.
    let mut d = document("Gold Sky", 0.4, Vec::new());
    check(&d, &PdfOptions::default(), &["Cyan", "Gold"], &[0.08, 0.2]);
    d.inks.aliases = vec![("Gold".into(), "Navy".into())];
    check(&d, &x4, &["Cyan", "Navy"], &[0.08, 0.2]);
    // On the plate of a process ink the amounts add up.
    d.inks.aliases = vec![("Gold".into(), "Cyan".into())];
    check(&d, &x4, &["k"], &[0.28, 0.0, 0.0, 0.0]);

    // Without a spot plate the inks are plain CMYK; with one ink left, it is that ink's Separation.
    let mut d = document("Gold Sky", 1.0, Vec::new());
    d.inks.all_to_process = true;
    let (names, values) = fill_of(&d, &x4);
    assert!(!names.iter().any(|n| n == "Cyan" || n == "Gold") && values.len() == 4, "{names:?} {values:?}");
    assert!(values[0] > 0.19 && values[1] > 0.1 && values[2] > 0.4, "Gold's inks beside the cyan: {values:?}");
    d.inks.all_to_process = false;
    if let Some(mix) = d.swatches.iter_mut().find_map(|w| w.mixed.as_mut()) {
        mix.parts[0].included = false;
    }
    check(&d, &x4, &["Gold"], &[0.5]);

    // A file in sRGB has no inks.
    let srgb = OutputSettings { conversion: ColorConversion::Destination, destination: SRGB.into(), ..Default::default() };
    let (names, values) = fill_of(&document("Gold Sky", 1.0, Vec::new()), &PdfOptions { output: srgb, ..Default::default() });
    assert!(!names.iter().any(|n| n == "Gold" || n == "Cyan") && values.len() == 3, "{names:?} {values:?}");
}

/// S18: stops in every color mode shade in the inks they print with, and the ones that had none are
/// counted in one warning.
#[test]
fn a_gradient_with_a_mixed_stop_shades_in_its_inks() {
    let on = |name: &str, offset| GradientStop { swatch: Some(name.into()), ..GradientStop::new(offset, Color::BLACK) };
    let stops = vec![
        GradientStop::new(0.0, Color::rgb(0.8, 0.2, 0.1)),
        GradientStop::new(0.2, Color::lab(45.0, 40.0, -20.0)),
        on("Navy", 0.4),
        on("Gold Sky", 0.6),
        on("[Paper]", 1.0),
    ];
    let d = document("Fade", 1.0, stops);
    let report = export_pdf_with_report(&d, &Cache::new(), &PdfOptions { standard: Standard::PdfX4, ..Default::default() }).unwrap();
    let converted: Vec<&String> = report.warnings.iter().filter(|w| w.contains("Fade")).collect();
    assert!(matches!(converted[..], [w] if w.contains("2 stop(s) in RGB or Lab")), "{:?}", report.warnings);
    let pdf = Pdf::new(report.bytes).unwrap();
    let patterns = &pdf.pages()[0].resources().patterns;
    let (name, _) = patterns.entries().next().expect("the gradient is a shading");
    let pattern = patterns.get::<Dict<'_>>(name.as_ref()).unwrap();
    let shading = pattern.get::<Dict<'_>>(b"Shading").unwrap();
    let (family, inks) = space(&shading.get::<Array<'_>>(b"ColorSpace").unwrap());
    assert_eq!(family, "DeviceN");
    assert_eq!(inks.iter().filter(|n| ["Navy", "Gold"].contains(&n.as_str())).count(), 2, "{inks:?}");
    assert!(inks.iter().any(|n| n == "Cyan") && !inks.iter().any(|n| n == "Gold Sky"), "{inks:?}");
}

/// A mixed ink stop keeps the amounts of its inks when none of them has a spot plate, as the fill does.
#[test]
fn a_mixed_stop_without_a_spot_plate_shades_in_its_process_inks() {
    let on = |name: &str, offset| GradientStop { swatch: Some(name.into()), ..GradientStop::new(offset, Color::BLACK) };
    let mut d = document("Fade", 1.0, vec![on("Gold Sky", 0.0), GradientStop::new(1.0, Color::cmyk(0.0, 0.0, 0.0, 0.5))]);
    d.inks.aliases = vec![("Gold".into(), "Cyan".into())];
    let options = PdfOptions { standard: Standard::PdfX4, compress: false, ..Default::default() };
    let pdf = Pdf::new(export_pdf_with_report(&d, &Cache::new(), &options).unwrap().bytes).unwrap();
    let patterns = &pdf.pages()[0].resources().patterns;
    let (name, _) = patterns.entries().next().expect("the gradient is a shading");
    let shading = patterns.get::<Dict<'_>>(name.as_ref()).unwrap().get::<Dict<'_>>(b"Shading").unwrap();
    assert_eq!(shading.get::<Name<'_>>(b"ColorSpace").unwrap().as_ref(), b"DeviceCMYK");
    let function = shading.get::<Dict<'_>>(b"Function").unwrap();
    let first = function.get::<Array<'_>>(b"Functions").and_then(|parts| parts.iter::<Dict<'_>>().next()).unwrap_or(function);
    let start: Vec<f32> = first.get::<Array<'_>>(b"C0").unwrap().iter::<f32>().collect();
    assert!(near(&start, &[0.7, 0.0, 0.0, 0.0]), "{start:?}");
}
