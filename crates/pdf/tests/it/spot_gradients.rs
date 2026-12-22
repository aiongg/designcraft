//! Gradients on spot swatches shade in their inks: Separation for one spot, DeviceN for a spot
//! with process inks or a second spot.
use craft_pdf::syntax::{
    Pdf,
    object::{Array, Dict, Name},
};
use designcraft_color::{Color, ColorType, Gradient, GradientKind, GradientStop, Swatch, SwatchValue};
use designcraft_compose::Cache;
use designcraft_doc::{Document, Fill, Item, ItemId, Shape, SpreadRef, build::NewDocument};
use designcraft_geom::{Rect, shapes};
use designcraft_pdf::{PdfOptions, Standard, export_pdf_with_report};

const CYAN: &str = "C=100 M=0 Y=0 K=0";

fn spot(d: &mut Document, name: &str, color: Color) {
    d.swatches.push(Swatch { value: SwatchValue::Color { color, color_type: ColorType::Spot }, ..Swatch::color(name, color) });
}

/// A document with spot inks Gold and Silver, a 40 % tint of Gold, and one box filled with a gradient on `stops`
/// (swatch name or plain color, location).
fn document(stops: &[(Result<&str, Color>, f32)], midpoint: f32) -> Document {
    document_with(stops, midpoint, false)
}

/// [`document`], the box's fill overprinting when `overprint`.
fn document_with(stops: &[(Result<&str, Color>, f32)], midpoint: f32, overprint: bool) -> Document {
    let mut d = Document::new(&NewDocument { width: 120.0, height: 120.0, facing_pages: false, ..Default::default() });
    spot(&mut d, "Gold", Color::cmyk(0.0, 0.3, 0.9, 0.1));
    spot(&mut d, "Silver", Color::cmyk(0.2, 0.15, 0.1, 0.3));
    d.swatches.push(Swatch { value: SwatchValue::Tint { base: "Gold".into(), tint: 0.4 }, ..Swatch::color("Gold 40%", Color::BLACK) });
    let stops = stops
        .iter()
        .map(|(s, offset)| match s {
            Ok(name) => GradientStop { swatch: Some(name.to_string()), midpoint, ..GradientStop::new(*offset, d.resolve_color(name, 1.0).unwrap()) },
            Err(c) => GradientStop { midpoint, ..GradientStop::new(*offset, *c) },
        })
        .collect();
    d.swatches.push(Swatch {
        value: SwatchValue::Gradient { gradient: Gradient { kind: GradientKind::Linear, stops } },
        ..Swatch::color("Fade", Color::BLACK)
    });
    let mut item = Item::new(ItemId(d.alloc()), d.default_layer(), Shape::Rectangle, shapes::rectangle(Rect::new(10.0, 10.0, 110.0, 110.0)));
    item.fill = Fill { overprint, ..Fill::swatch("Fade") };
    d.insert_item(SpreadRef::Doc(0), item, None).unwrap();
    d
}

fn endpoint(function: &Dict<'_>, first: bool) -> Vec<f32> {
    if let Some(functions) = function.get::<Array<'_>>(b"Functions") {
        let functions: Vec<_> = functions.iter::<Dict<'_>>().collect();
        return endpoint(if first { functions.first().unwrap() } else { functions.last().unwrap() }, first);
    }
    function.get::<Array<'_>>(if first { b"C0" } else { b"C1" }).unwrap().iter::<f32>().collect()
}

/// Each shading on the page: its color space family, colorant names, and the colors at its
/// two ends.
struct Shading {
    family: String,
    colorants: Vec<String>,
    start: Vec<f32>,
    end: Vec<f32>,
}

fn export(d: &Document, standard: Standard) -> (Vec<Shading>, Vec<String>) {
    let report = export_pdf_with_report(d, &Cache::new(), &PdfOptions { standard, compress: false, ..Default::default() }).unwrap();
    let pdf = Pdf::new(report.bytes).unwrap();
    let patterns = &pdf.pages()[0].resources().patterns;
    let mut out = Vec::new();
    for (name, _) in patterns.entries() {
        let pattern = patterns.get::<Dict<'_>>(name.as_ref()).unwrap();
        let shading = pattern.get::<Dict<'_>>(b"Shading").unwrap();
        let text = |n: Name<'_>| String::from_utf8_lossy(n.as_ref()).into_owned();
        let (family, colorants) = match shading.get::<Name<'_>>(b"ColorSpace") {
            Some(n) => (text(n), Vec::new()),
            None => {
                let space = shading.get::<Array<'_>>(b"ColorSpace").unwrap();
                let mut it = space.flex_iter();
                let family = text(it.next::<Name<'_>>().unwrap());
                let colorants = match family.as_str() {
                    "Separation" => vec![text(it.next::<Name<'_>>().unwrap())],
                    "DeviceN" => it.next::<Array<'_>>().unwrap().iter::<Name<'_>>().map(text).collect(),
                    _ => Vec::new(),
                };
                (family, colorants)
            }
        };
        let function = shading.get::<Dict<'_>>(b"Function").unwrap();
        out.push(Shading { family, colorants, start: endpoint(&function, true), end: endpoint(&function, false) });
    }
    assert!(!out.is_empty(), "the gradient is a shading");
    (out, report.warnings)
}

fn close(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01)
}

fn no_conversion(warnings: &[String]) {
    assert!(!warnings.iter().any(|w| w.contains("Fade")), "{warnings:?}");
}

#[test]
fn a_spot_defined_in_lab_shades_with_process_inks() {
    let mut d = document(&[(Ok("Gold"), 0.0), (Err(Color::cmyk(1.0, 0.0, 0.0, 0.0)), 1.0)], 0.5);
    let gold = d.swatches.iter_mut().find(|s| s.name == "Gold").unwrap();
    gold.value = SwatchValue::Color { color: Color::lab(75.0, 10.0, 60.0), color_type: ColorType::Spot };
    let (shadings, warnings) = export(&d, Standard::PdfX4);
    no_conversion(&warnings);
    assert_eq!(shadings[0].family, "DeviceN");
    assert!(shadings[0].colorants.iter().any(|c| c == "Gold"), "{:?}", shadings[0].colorants);
}

#[test]
fn a_spot_to_paper_gradient_is_a_separation_shading() {
    for standard in [Standard::None, Standard::PdfX4] {
        let (shadings, warnings) = export(&document(&[(Ok("Gold"), 0.0), (Ok("[Paper]"), 1.0)], 0.5), standard);
        no_conversion(&warnings);
        let s = &shadings[0];
        assert_eq!((s.family.as_str(), s.colorants.as_slice()), ("Separation", &["Gold".to_string()][..]), "{standard:?}");
        assert!(close(&s.start, &[1.0]) && close(&s.end, &[0.0]), "{:?} → {:?}", s.start, s.end);
    }
    // A tint of the spot shades in the same Separation.
    let (shadings, _) = export(&document(&[(Ok("Gold"), 0.0), (Ok("Gold 40%"), 1.0)], 0.5), Standard::PdfX4);
    assert_eq!(shadings[0].family, "Separation");
    assert!(close(&shadings[0].end, &[0.4]), "{:?}", shadings[0].end);
    // Converted to process in the Ink Manager: CMYK.
    let mut d = document(&[(Ok("Gold"), 0.0), (Ok("[Paper]"), 1.0)], 0.5);
    d.inks.to_process.push("Gold".into());
    let (shadings, _) = export(&d, Standard::PdfX4);
    assert_eq!(shadings[0].family, "DeviceCMYK");
    assert!(close(&shadings[0].start, &[0.0, 0.3, 0.9, 0.1]), "{:?}", shadings[0].start);
}

/// Stops follow the Ink Manager as fills do (`designcraft_pdf::inks`): an alias that would close
/// a loop is left out, so Gold prints on Silver's plate and Silver on its own.
#[test]
fn gradient_stops_follow_ink_aliases_as_fills_do() {
    let mut d = document(&[(Ok("Gold"), 0.0), (Ok("[Paper]"), 1.0)], 0.5);
    d.inks.aliases = vec![("Gold".into(), "Silver".into()), ("Silver".into(), "Gold".into())];
    let set = designcraft_pdf::inks::ink_set(&d);
    assert_eq!(designcraft_pdf::inks::spot_output(&d, &set, "Gold"), ("Silver", false));
    let (shadings, _) = export(&d, Standard::PdfX4);
    assert_eq!((shadings[0].family.as_str(), shadings[0].colorants.as_slice()), ("Separation", &["Silver".to_string()][..]));
    assert!(close(&shadings[0].start, &[1.0]), "{:?}", shadings[0].start);
}

/// Stops on a spot aliased to a process ink shade in that ink, not in the colour the stops hold for the spot.
#[test]
fn stops_aliased_to_a_process_ink_shade_in_that_ink() {
    let mut d = document(&[(Ok("Gold"), 0.0), (Ok("Gold 40%"), 1.0)], 0.5);
    d.inks.aliases = vec![("Gold".into(), "Cyan".into())];
    let (shadings, _) = export(&d, Standard::PdfX4);
    assert_eq!(shadings[0].family, "DeviceCMYK");
    assert!(close(&shadings[0].start, &[1.0, 0.0, 0.0, 0.0]) && close(&shadings[0].end, &[0.4, 0.0, 0.0, 0.0]), "{:?}", shadings[0].start);
}

#[test]
fn a_spot_to_cyan_gradient_is_a_device_n_shading() {
    let (shadings, warnings) = export(&document(&[(Ok("Gold"), 0.0), (Ok(CYAN), 1.0)], 0.5), Standard::PdfX4);
    no_conversion(&warnings);
    let s = &shadings[0];
    assert_eq!(s.family, "DeviceN");
    assert_eq!(s.colorants, ["Cyan", "Gold"]);
    assert!(close(&s.start, &[0.0, 1.0]) && close(&s.end, &[1.0, 0.0]), "{:?} → {:?}", s.start, s.end);
    // A midpoint stays in the inks: the colors at the ends are unchanged and in DeviceN.
    let (shadings, _) = export(&document(&[(Ok("Gold"), 0.0), (Ok(CYAN), 1.0)], 0.25), Standard::PdfX4);
    assert_eq!(shadings[0].family, "DeviceN");
    assert!(close(&shadings[0].start, &[0.0, 1.0]) && close(&shadings[0].end, &[1.0, 0.0]));
}

#[test]
fn a_two_spot_gradient_is_a_device_n_shading() {
    let (shadings, warnings) = export(&document(&[(Ok("Gold"), 0.0), (Ok("Silver"), 1.0)], 0.5), Standard::PdfX4);
    no_conversion(&warnings);
    let s = &shadings[0];
    assert_eq!(s.family, "DeviceN");
    assert_eq!(s.colorants, ["Gold", "Silver"]);
    assert!(close(&s.start, &[1.0, 0.0]) && close(&s.end, &[0.0, 1.0]), "{:?} → {:?}", s.start, s.end);
    // Stop opacity is a soft mask over the same inks.
    let mut d = document(&[(Ok("Gold"), 0.0), (Ok("Silver"), 1.0)], 0.5);
    if let Some(SwatchValue::Gradient { gradient }) = d.swatches.iter_mut().find(|w| w.name == "Fade").map(|w| &mut w.value) {
        gradient.stops[0].opacity = 0.4;
    }
    let (shadings, warnings) = export(&d, Standard::PdfX4);
    no_conversion(&warnings);
    assert!(shadings.iter().any(|s| s.family == "DeviceN" && s.colorants == ["Gold", "Silver"]));
}

#[test]
fn a_process_gradient_to_paper_prints_in_cmyk() {
    let (shadings, warnings) = export(&document(&[(Ok(CYAN), 0.0), (Ok("[Paper]"), 1.0)], 0.5), Standard::PdfX4);
    no_conversion(&warnings);
    assert_eq!(shadings[0].family, "DeviceCMYK");
    assert!(close(&shadings[0].start, &[1.0, 0.0, 0.0, 0.0]) && close(&shadings[0].end, &[0.0, 0.0, 0.0, 0.0]));
}

/// Nonzero overprint mode doesn't apply to shadings, so an overprinting process gradient names
/// only the inks it uses and leaves the other plates alone.
#[test]
fn an_overprinting_process_gradient_is_a_device_n_shading_of_its_inks() {
    for standard in [Standard::None, Standard::PdfX4] {
        let (shadings, warnings) = export(&document_with(&[(Ok(CYAN), 0.0), (Ok("[Paper]"), 1.0)], 0.5, true), standard);
        no_conversion(&warnings);
        let s = &shadings[0];
        assert_eq!((s.family.as_str(), s.colorants.as_slice()), ("DeviceN", &["Cyan".to_string()][..]), "{standard:?}");
        assert!(close(&s.start, &[1.0]) && close(&s.end, &[0.0]), "{:?} → {:?}", s.start, s.end);
    }
    // Plain-color stops too.
    let c_to_m = [(Err(Color::cmyk(1.0, 0.0, 0.0, 0.0)), 0.0), (Err(Color::cmyk(0.0, 1.0, 0.0, 0.0)), 1.0)];
    let (shadings, _) = export(&document_with(&c_to_m, 0.5, true), Standard::PdfX4);
    let s = &shadings[0];
    assert_eq!((s.family.as_str(), s.colorants.as_slice()), ("DeviceN", &["Cyan".to_string(), "Magenta".to_string()][..]));
    assert!(close(&s.start, &[1.0, 0.0]) && close(&s.end, &[0.0, 1.0]), "{:?} → {:?}", s.start, s.end);
    // Without overprint it stays in DeviceCMYK.
    let (shadings, _) = export(&document(&c_to_m, 0.5), Standard::PdfX4);
    assert_eq!(shadings[0].family, "DeviceCMYK");
}

/// PDF/A forbids DeviceN's PostScript tint transform: the gradient goes to process color, with
/// a warning, and the export still succeeds.
#[test]
fn pdf_a_writes_mixed_spot_gradients_in_process_color() {
    let (shadings, warnings) = export(&document(&[(Ok("Gold"), 0.0), (Ok(CYAN), 1.0)], 0.5), Standard::PdfA2b);
    assert!(warnings.iter().any(|w| w.contains("'Fade'") && w.contains("spot inks printed as process")), "{warnings:?}");
    assert!(shadings.iter().all(|s| s.family != "DeviceN"));
}

/// Stops with plain colors (every document saved before stops named swatches) export as they
/// did: the spot's values in DeviceCMYK.
#[test]
fn plain_color_stops_keep_their_device_space() {
    let gold = Color::cmyk(0.0, 0.3, 0.9, 0.1);
    let (shadings, warnings) = export(&document(&[(Err(gold), 0.0), (Err(Color::cmyk(1.0, 0.0, 0.0, 0.0)), 1.0)], 0.5), Standard::PdfX4);
    no_conversion(&warnings);
    assert_eq!(shadings[0].family, "DeviceCMYK");
    assert!(close(&shadings[0].start, &[0.0, 0.3, 0.9, 0.1]));
}

/// A gradient written in its inks (here for its `[Paper]` stop) has the midpoint between two RGB stops where the same
/// colour as a stop has it: halfway in RGB and then converted, not halfway between the converted inks.
#[test]
fn a_midpoint_between_rgb_stops_converts_as_a_stop_does() {
    let (red, cyan, middle) = (Color::rgb(1.0, 0.0, 0.0), Color::rgb(0.0, 1.0, 1.0), Color::rgb(0.5, 0.5, 0.5));
    let output = designcraft_pdf::OutputSettings {
        conversion: designcraft_pdf::ColorConversion::Destination,
        destination: designcraft_color::cms::GENERIC_CMYK.into(),
        ..Default::default()
    };
    let opts = PdfOptions { output, ..Default::default() };
    // The space and the ends of the first span of the gradient's shading.
    let first_span = |stops: [Color; 2], midpoint: f32| {
        let d = document(&[(Err(stops[0]), 0.0), (Err(stops[1]), 0.5), (Ok("[Paper]"), 1.0)], midpoint);
        let pdf = Pdf::new(export_pdf_with_report(&d, &Cache::new(), &opts).unwrap().bytes).unwrap();
        let patterns = &pdf.pages()[0].resources().patterns;
        let (name, _) = patterns.entries().next().expect("a shading pattern");
        let shading = patterns.get::<Dict<'_>>(name.as_ref()).unwrap().get::<Dict<'_>>(b"Shading").unwrap();
        assert_eq!(shading.get::<Name<'_>>(b"ColorSpace").unwrap().as_ref(), b"DeviceCMYK");
        let functions = shading.get::<Dict<'_>>(b"Function").unwrap().get::<Array<'_>>(b"Functions").unwrap();
        let first = functions.iter::<Dict<'_>>().next().unwrap();
        (endpoint(&first, true), endpoint(&first, false))
    };
    let (start, midpoint) = first_span([red, cyan], 0.25);
    let (stop, _) = first_span([middle, middle], 0.5);
    let (other, _) = first_span([cyan, cyan], 0.5);
    let half: Vec<f32> = start.iter().zip(&other).map(|(a, b)| (a + b) / 2.0).collect();
    assert!(!close(&stop, &half), "the two ways differ for these colours: {stop:?}");
    assert!(close(&midpoint, &stop), "the midpoint {midpoint:?}, the same colour as a stop {stop:?}");
}

/// The kinds of stop the generated gradients are made of.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Gold,
    Silver,
    GoldTint,
    Cyan,
    Paper,
    PlainCmyk,
    PlainGray,
    PlainLab,
    PlainRgb,
}

const KINDS: [Kind; 9] =
    [Kind::Gold, Kind::Silver, Kind::GoldTint, Kind::Cyan, Kind::Paper, Kind::PlainCmyk, Kind::PlainGray, Kind::PlainLab, Kind::PlainRgb];

const LAB: Color = Color::Lab { l: 45.0, a: 40.0, b: -20.0 };
const RED: [f32; 3] = [0.8, 0.2, 0.0];

impl Kind {
    fn stop(self) -> Result<&'static str, Color> {
        match self {
            Kind::Gold => Ok("Gold"),
            Kind::Silver => Ok("Silver"),
            Kind::GoldTint => Ok("Gold 40%"),
            Kind::Cyan => Ok(CYAN),
            Kind::Paper => Ok("[Paper]"),
            Kind::PlainCmyk => Err(Color::cmyk(0.1, 0.6, 0.0, 0.2)),
            Kind::PlainGray => Err(Color::gray(0.4)),
            Kind::PlainLab => Err(LAB),
            Kind::PlainRgb => Err(Color::rgb(RED[0], RED[1], RED[2])),
        }
    }

    fn is_spot(self) -> bool {
        matches!(self, Kind::Gold | Kind::Silver | Kind::GoldTint)
    }

    /// The ink the stop lays on each plate (Cyan, Magenta, Yellow, Black, Gold, Silver).
    fn plates(self) -> [f32; 6] {
        let nearest = |c: Color| {
            let cms = designcraft_color::cms::active();
            let [c, m, y, k] = cms.to_cmyk(&c, cms.settings().intent);
            [c, m, y, k, 0.0, 0.0]
        };
        match self {
            Kind::Gold => [0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            Kind::Silver => [0.0, 0.0, 0.0, 0.0, 0.0, 1.0],
            Kind::GoldTint => [0.0, 0.0, 0.0, 0.0, 0.4, 0.0],
            Kind::Cyan => [1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            Kind::Paper => [0.0; 6],
            Kind::PlainCmyk => [0.1, 0.6, 0.0, 0.2, 0.0, 0.0],
            Kind::PlainGray => [0.0, 0.0, 0.0, 0.4, 0.0, 0.0],
            Kind::PlainLab => nearest(LAB),
            Kind::PlainRgb => nearest(Color::rgb(RED[0], RED[1], RED[2])),
        }
    }
}

/// A shading function (linear pieces, stitched) at `t`.
fn value_at(function: &Dict<'_>, t: f32) -> Vec<f32> {
    let Some(functions) = function.get::<Array<'_>>(b"Functions") else {
        let end = |key: &[u8]| -> Vec<f32> { function.get::<Array<'_>>(key).unwrap().iter::<f32>().collect() };
        return end(b"C0").iter().zip(end(b"C1")).map(|(a, b)| a + (b - a) * t).collect();
    };
    let bounds: Vec<f32> = function.get::<Array<'_>>(b"Bounds").unwrap().iter::<f32>().collect();
    let k = bounds.iter().filter(|b| **b < t).count();
    let from = if k == 0 { 0.0 } else { bounds[k - 1] };
    let to = bounds.get(k).copied().unwrap_or(1.0);
    value_at(&functions.iter::<Dict<'_>>().nth(k).unwrap(), (t - from) / (to - from))
}

/// The page's one shading at each of `at`: its color space family and colorants, and the values.
fn shading_at(d: &Document, standard: Standard, at: &[f32]) -> (String, Vec<String>, Vec<Vec<f32>>) {
    let report = export_pdf_with_report(d, &Cache::new(), &PdfOptions { standard, compress: false, ..Default::default() }).unwrap();
    let pdf = Pdf::new(report.bytes).unwrap();
    let patterns = &pdf.pages()[0].resources().patterns;
    let (name, _) = patterns.entries().next().expect("the gradient is a shading");
    let pattern = patterns.get::<Dict<'_>>(name.as_ref()).unwrap();
    let shading = pattern.get::<Dict<'_>>(b"Shading").unwrap();
    let text = |n: Name<'_>| String::from_utf8_lossy(n.as_ref()).into_owned();
    let (family, colorants) = match shading.get::<Name<'_>>(b"ColorSpace") {
        Some(n) => (text(n), Vec::new()),
        None => {
            let space = shading.get::<Array<'_>>(b"ColorSpace").unwrap();
            let mut it = space.flex_iter();
            let family = text(it.next::<Name<'_>>().unwrap());
            let colorants = match family.as_str() {
                "Separation" => vec![text(it.next::<Name<'_>>().unwrap())],
                "DeviceN" => it.next::<Array<'_>>().unwrap().iter::<Name<'_>>().map(text).collect(),
                _ => Vec::new(),
            };
            (family, colorants)
        }
    };
    let function = shading.get::<Dict<'_>>(b"Function").unwrap();
    (family, colorants, at.iter().map(|t| value_at(&function, *t)).collect())
}

/// A print file lays each stop's own inks at the stop, their mean at the midpoint, and nothing at
/// a [Paper] stop whatever colour the paper is on screen: every pair of stop kinds, and triples of
/// them. An RGB stop prints the CMYK nearest to it beside a spot, whose plate it leaves in place;
/// without a spot the shading is RGB, where no ink is white.
#[test]
fn every_kind_of_stop_prints_its_own_inks() {
    const PLATES: [&str; 6] = ["Cyan", "Magenta", "Yellow", "Black", "Gold", "Silver"];
    let pairs = KINDS.iter().flat_map(|a| KINDS.iter().map(move |b| vec![*a, *b]));
    let triples = (0..KINDS.len() * KINDS.len()).map(|i| vec![KINDS[i % 9], KINDS[(i / 9 + 2 * i) % 9], KINDS[(i / 9 + 5 * i + 3) % 9]]);
    for (n, kinds) in pairs.chain(triples).enumerate() {
        let midpoint = [0.5, 0.3, 0.8][n % 3];
        let standard = [Standard::None, Standard::PdfX4][n % 2];
        let offsets: &[f32] = if kinds.len() == 2 { &[0.0, 1.0] } else { &[0.0, 0.4, 1.0] };
        let stops: Vec<_> = kinds.iter().zip(offsets).map(|(k, o)| (k.stop(), *o)).collect();
        let mut d = document(&stops, midpoint);
        for w in &mut d.swatches {
            if let SwatchValue::Paper { color } = &mut w.value {
                *color = Color::cmyk(0.0, 0.05, 0.2, 0.0);
            }
        }
        d.refresh_gradient_stops();
        let mut at = offsets.to_vec();
        at.extend(offsets.windows(2).map(|w| w[0] + (w[1] - w[0]) * midpoint));
        let (family, colorants, values) = shading_at(&d, standard, &at);
        let what = format!("{kinds:?}, midpoint {midpoint}, {standard:?}, {family} {colorants:?}: {values:?}");
        let near = |a: f32, b: f32| (a - b).abs() < 0.012;

        if kinds.contains(&Kind::PlainRgb) && !kinds.iter().any(|k| k.is_spot()) {
            assert_eq!(family, "DeviceRGB", "{what}");
            for (kind, v) in kinds.iter().zip(&values) {
                let want = match kind {
                    Kind::Paper => [1.0; 3],
                    Kind::PlainRgb => RED,
                    _ => continue,
                };
                assert!(v.iter().zip(want).all(|(a, b)| near(*a, b)), "{kind:?} is {want:?}: {what}");
            }
            continue;
        }
        let inks: Vec<[f32; 6]> = kinds.iter().map(|k| k.plates()).collect();
        let mean = |w: &[[f32; 6]]| std::array::from_fn(|p| (w[0][p] + w[1][p]) / 2.0);
        let want: Vec<[f32; 6]> = inks.iter().copied().chain(inks.windows(2).map(mean)).collect();
        for (v, want) in values.iter().zip(want) {
            let mut got = [0.0f32; 6];
            match family.as_str() {
                "DeviceCMYK" => got[..4].copy_from_slice(v),
                // Lightness, of black ink.
                "DeviceGray" => got[3] = 1.0 - v[0],
                _ => {
                    for (name, tint) in colorants.iter().zip(v) {
                        got[PLATES.iter().position(|p| p == name).unwrap_or_else(|| panic!("plate {name}: {what}"))] = *tint;
                    }
                }
            }
            assert!(got.iter().zip(want).all(|(a, b)| near(*a, b)), "the plates get {got:?}, not {want:?}: {what}");
        }
    }
}
