//! Output › Profile Inclusion Policy and the PDF/X output intent, read back from the exported PDF.
use std::sync::Arc;

use craft_image_codecs::{ChannelLayout, Format, Image};
use craft_pdf::syntax::Pdf;
use craft_pdf::syntax::object::{Array, Dict, Name, Object, Stream};
use designcraft_color::cms::{self, COATED_FOGRA39, GENERIC_CMYK};
use designcraft_color::{Color, Swatch};
use designcraft_compose::Cache;
use designcraft_doc::{Asset, AssetData, AssetId, Content, Document, Fill, Graphic, Item, ItemId, Shape, SpreadRef, build::NewDocument};
use designcraft_geom::{Affine, Rect, shapes};
use designcraft_pdf::{
    ColorConversion, ExportReport, OutputSettings, PdfOptions, ProfilePolicy, Standard, check_output, check_pdfx1a, check_pdfx4,
    export_pdf_with_report,
};

/// `icc` marked as ICC `major`.1, which every PDF version embeds.
fn marked(icc: &[u8], major: u8) -> Vec<u8> {
    let mut icc = icc.to_vec();
    icc[8..10].copy_from_slice(&[major, 0x10]);
    icc
}

fn adobe_rgb() -> Vec<u8> {
    marked(&cms::profile_icc(cms::ADOBE_RGB).unwrap().to_bytes(), 4)
}

fn press_cmyk(major: u8) -> Vec<u8> {
    marked(craft_cms::builtin::COATED_CMYK_ICC, major)
}

fn image(layout: ChannelLayout, pixel: &[u8], icc: Option<Vec<u8>>, format: Format) -> Vec<u8> {
    let img = Image::from_u8(2, 2, layout, pixel.repeat(4)).unwrap().with_icc(icc);
    craft_image_codecs::encode(&img, format, &Default::default()).unwrap()
}

fn shape(d: &mut Document, x: f64) -> Item {
    Item::new(ItemId(d.alloc()), d.default_layer(), Shape::Rectangle, shapes::rectangle(Rect::new(x, 36.0, x + 50.0, 86.0)))
}

fn fill(d: &mut Document, x: f64, name: &str, color: Color) {
    d.swatches.push(Swatch::color(name, color));
    let mut item = shape(d, x);
    item.fill = Fill::swatch(name);
    d.insert_item(SpreadRef::Doc(0), item, None).unwrap();
}

fn place(d: &mut Document, x: f64, name: &str, data: Vec<u8>) {
    let asset = AssetId(d.alloc());
    d.assets
        .insert(asset, Arc::new(Asset { id: asset, name: name.into(), data: AssetData::embedded(data), pixels: Some((2, 2)), ..Default::default() }));
    let mut item = shape(d, x);
    item.content = Content::Graphic(Graphic {
        layer_options: None,
        asset,
        size: (50.0, 50.0),
        xf: Affine::translate((x, 36.0)),
        clip: None,
        auto_fit: Default::default(),
        fit_align: 4,
        crop: [0.0; 4],
        wrap: Default::default(),
        fill: Default::default(),
        transparency: Default::default(),
        color: None,
    });
    d.insert_item(SpreadRef::Doc(0), item, None).unwrap();
}

/// A CMYK fill and an RGB fill.
fn fills() -> Document {
    let mut d = Document::new(&NewDocument::default());
    fill(&mut d, 36.0, "Press Blue", Color::cmyk(0.9, 0.4, 0.0, 0.1));
    fill(&mut d, 96.0, "Screen Orange", Color::rgb(0.9, 0.5, 0.1));
    d
}

/// [`fills`], an RGB image with a profile and one without, and a CMYK image with a profile.
fn pictures() -> Document {
    let mut d = fills();
    place(&mut d, 156.0, "tagged.png", image(ChannelLayout::Rgb, &[200, 60, 30], Some(adobe_rgb()), Format::Png));
    place(&mut d, 216.0, "untagged.png", image(ChannelLayout::Rgb, &[30, 60, 200], None, Format::Png));
    place(&mut d, 276.0, "press.tif", image(ChannelLayout::Cmyk, &[20, 200, 180, 10], Some(press_cmyk(2)), Format::Tiff));
    d
}

fn export(d: &Document, standard: Standard, output: OutputSettings) -> ExportReport {
    export_policy(d, standard, output, None)
}

fn export_policy(d: &Document, standard: Standard, output: OutputSettings, profiles: Option<ProfilePolicy>) -> ExportReport {
    let opts = PdfOptions { standard, output, profiles, created: Some(1_700_000_000), ..Default::default() };
    export_pdf_with_report(d, &Cache::new(), &opts).unwrap()
}

fn converting(conversion: ColorConversion) -> OutputSettings {
    OutputSettings { conversion, ..Default::default() }
}

/// The ICC profile streams of the file: how many describe RGB, and how many CMYK.
fn profiles(bytes: &[u8]) -> (usize, usize) {
    let pdf = Pdf::new(bytes.to_vec()).unwrap();
    let spaces: Vec<Vec<u8>> = pdf
        .objects()
        .into_iter()
        .filter_map(Object::into_stream)
        .filter_map(|s| s.decoded().ok().map(|data| data.into_owned()))
        .filter(|data| data.get(36..40) == Some(b"acsp".as_slice()))
        .map(|data| data[16..20].to_vec())
        .collect();
    let count = |space: &[u8]| spaces.iter().filter(|s| s.as_slice() == space).count();
    (count(b"RGB "), count(b"CMYK"))
}

/// The first page's default colour spaces: whether it has `/DefaultRGB`, and `/DefaultCMYK`.
fn defaults(bytes: &[u8]) -> (bool, bool) {
    let pdf = Pdf::new(bytes.to_vec()).unwrap();
    let has = |key: &[u8]| pdf.pages()[0].resources().get_color_space(&Name::new_unescaped(key)).is_some();
    (has(b"DefaultRGB"), has(b"DefaultCMYK"))
}

#[test]
fn each_policy_writes_its_own_profiles() {
    let d = pictures();
    let written = |profiles_asked| {
        let bytes = export_policy(&d, Standard::None, converting(ColorConversion::None), Some(profiles_asked)).bytes;
        (profiles(&bytes), defaults(&bytes))
    };
    // The tagged RGB image keeps its profile under every policy; Tagged Source adds the CMYK
    // image's, RGB and Tagged CMYK the document's RGB too, and All the document's two.
    assert_eq!(written(ProfilePolicy::None), ((1, 0), (false, false)));
    assert_eq!(written(ProfilePolicy::TaggedSource), ((1, 1), (false, false)));
    assert_eq!(written(ProfilePolicy::RgbAndTaggedCmyk), ((2, 1), (true, false)));
    assert_eq!(written(ProfilePolicy::All), ((2, 2), (true, true)));

    // Everything is converted into the document's CMYK: no profile, or that one.
    let converted =
        |profiles_asked| profiles(&export_policy(&d, Standard::None, converting(ColorConversion::Destination), Some(profiles_asked)).bytes);
    assert_eq!(converted(ProfilePolicy::None), (0, 0));
    assert_eq!(converted(ProfilePolicy::Destination), (0, 1));

    // Into sRGB, the destination describes the colours that carry no profile.
    let output = OutputSettings { destination: cms::SRGB.into(), ..converting(ColorConversion::Destination) };
    let bytes = export_policy(&d, Standard::None, output, Some(ProfilePolicy::Destination)).bytes;
    assert_eq!((profiles(&bytes), defaults(&bytes)), ((2, 0), (true, false)));
}

/// PDF/X-4 takes no RGB without a profile, whatever the policy says, and the export says what it
/// added; its CMYK profile is the output intent's own stream.
#[test]
fn pdfx4_characterizes_rgb_under_every_policy() {
    let d = pictures();
    for (asked, told) in [(ProfilePolicy::None, true), (ProfilePolicy::TaggedSource, true), (ProfilePolicy::All, false)] {
        let r = export_policy(&d, Standard::PdfX4, converting(ColorConversion::None), Some(asked));
        assert_eq!(check_pdfx4(&r.bytes), Vec::<String>::new(), "{asked:?}");
        assert_eq!(r.warnings.iter().any(|w| w.contains("`output.profiles`")), told, "{asked:?}: {:?}", r.warnings);
        assert_eq!(defaults(&r.bytes), (true, asked == ProfilePolicy::All), "{asked:?}");
    }
    let r = export_policy(&fills(), Standard::PdfX4, converting(ColorConversion::None), Some(ProfilePolicy::All));
    assert_eq!(profiles(&r.bytes), (1, 1));
}

/// PDF/A keeps its own rules: the same file, and a warning.
#[test]
fn pdfa_writes_the_same_profiles_whatever_is_asked() {
    let d = pictures();
    let unset = export(&d, Standard::PdfA2b, OutputSettings::default());
    let all = export_policy(&d, Standard::PdfA2b, converting(ColorConversion::None), Some(ProfilePolicy::All));
    assert_eq!(unset.bytes, all.bytes);
    assert!(all.warnings.iter().any(|w| w.contains("PDF/A-2b") && w.contains("`all`")), "{:?}", all.warnings);
}

/// The PDF/X output intent: its condition, identifier and registry, and its embedded profile.
struct Intent {
    condition: String,
    identifier: String,
    registry: Option<String>,
    profile: Option<Vec<u8>>,
}

fn intent(bytes: &[u8]) -> Intent {
    let pdf = Pdf::new(bytes.to_vec()).unwrap();
    let catalog = pdf.xref().get::<Dict<'_>>(pdf.xref().root_id()).unwrap();
    let intents = catalog.get::<Array<'_>>(b"OutputIntents").unwrap();
    let oi = intents.iter::<Dict<'_>>().find(|oi| oi.get::<Name<'_>>(b"S").is_some_and(|s| s.as_ref() == b"GTS_PDFX")).unwrap();
    let text = |key: &[u8]| {
        let raw = oi.get::<craft_pdf::syntax::object::String<'_>>(key)?;
        Some(match raw.as_bytes().strip_prefix(b"\xFE\xFF") {
            Some(units) => String::from_utf16(&units.chunks(2).map(|u| u16::from_be_bytes([u[0], u[1]])).collect::<Vec<_>>()).unwrap(),
            None => String::from_utf8(raw.as_bytes().to_vec()).unwrap(),
        })
    };
    Intent {
        condition: text(b"OutputCondition").unwrap(),
        identifier: text(b"OutputConditionIdentifier").unwrap(),
        registry: text(b"RegistryName"),
        profile: oi.get::<Stream<'_>>(b"DestOutputProfile").map(|s| s.decoded().unwrap().into_owned()),
    }
}

/// The three fields read back as they were typed, non-ASCII text and PDF delimiters included, next
/// to the embedded profile, in both PDF/X standards; an empty identifier stays `Custom`.
#[test]
fn output_intent_fields_are_written() {
    const PRESS: &str = "Profiles test press (ICC v2)";
    cms::register_icc(&press_cmyk(2), Some(PRESS.into())).unwrap();
    let mut d = Document::new(&NewDocument::default());
    fill(&mut d, 36.0, "Press Blue", Color::cmyk(0.9, 0.4, 0.0, 0.1));
    for standard in [Standard::PdfX4, Standard::PdfX1a] {
        let named = OutputSettings { output_intent: PRESS.into(), ..Default::default() };
        let output = OutputSettings {
            output_condition: "Büttenpapier (gestrichen) 紙".into(),
            output_condition_id: r"House\1 (A)".into(),
            registry: "http://registry.example/".into(),
            ..named.clone()
        };
        let r = export(&d, standard, output.clone());
        let checked = if standard == Standard::PdfX4 { check_pdfx4(&r.bytes) } else { check_pdfx1a(&r.bytes) };
        assert_eq!(checked, Vec::<String>::new(), "{standard:?}");
        let i = intent(&r.bytes);
        assert_eq!((i.condition, i.identifier, i.registry), (output.output_condition, output.output_condition_id, Some(output.registry)));
        assert_eq!(i.profile, Some(press_cmyk(2)), "{standard:?}");
        // The document's CMYK colours are written for another press.
        assert!(r.warnings.iter().any(|w| w.contains(PRESS) && w.contains(COATED_FOGRA39)), "{standard:?}: {:?}", r.warnings);

        let i = intent(&export(&d, standard, named).bytes);
        assert_eq!((i.condition.as_str(), i.identifier.as_str(), i.registry), (PRESS, "Custom", None), "{standard:?}");
    }
    // Another identifier leaves the registry of the profile's own behind.
    let output = OutputSettings { output_condition_id: "House 1".into(), ..Default::default() };
    let i = intent(&export(&d, Standard::PdfX4, output).bytes);
    assert_eq!((i.identifier.as_str(), i.registry), ("House 1", None));
}

#[test]
fn output_intents_a_pdfx_file_cannot_have_are_refused() {
    let d = fills();
    let refused = |standard, output: OutputSettings| {
        let opts = PdfOptions { standard, output, ..Default::default() };
        export_pdf_with_report(&d, &Cache::new(), &opts).unwrap_err().to_string()
    };
    let named = |name: &str| OutputSettings { output_intent: name.into(), ..Default::default() };
    let rgb = refused(Standard::PdfX1a, named(cms::ADOBE_RGB));
    assert_eq!(rgb, format!("output.outputIntent: PDF/X-1a files print in CMYK, and `{}` is an RGB profile", cms::ADOBE_RGB));
    for standard in [Standard::PdfX4, Standard::PdfX1a] {
        let unknown = refused(standard, named("No such press"));
        assert!(unknown.contains("output.outputIntent") && unknown.contains("`No such press`"), "{unknown}");
    }
    let v4 = refused(Standard::PdfX1a, named(GENERIC_CMYK));
    assert!(v4.contains("output.outputIntent") && v4.contains("ICC v4"), "{v4}");
    // Coated FOGRA39 is ICC v4 too: a PDF/X-1a file can only name it by its registered identifier.
    let unnamed = refused(Standard::PdfX1a, OutputSettings { output_condition_id: "House 1".into(), ..Default::default() });
    assert!(unnamed.contains("output.outputConditionId"), "{unnamed}");

    for (key, output) in [
        ("outputCondition", OutputSettings { output_condition: "x".repeat(101), ..Default::default() }),
        ("outputConditionId", OutputSettings { output_condition_id: "A\nB".into(), ..Default::default() }),
        ("registry", OutputSettings { registry: "x".repeat(101), ..Default::default() }),
    ] {
        let e = check_output(&output).unwrap_err().to_string();
        assert!(e.contains(&format!("output.{key}")), "{e}");
    }
    assert!(check_output(&OutputSettings { output_condition: "é".repeat(100), ..Default::default() }).is_ok());
}

/// Outside PDF/X the output intent fields change nothing and are warned about.
#[test]
fn output_intent_fields_outside_pdfx_are_ignored_with_a_warning() {
    let d = fills();
    let output = OutputSettings { output_intent: "No such press".into(), output_condition_id: "House 1".into(), ..Default::default() };
    for standard in [Standard::None, Standard::PdfA2b] {
        let r = export(&d, standard, output.clone());
        assert!(r.warnings.iter().any(|w| w == "Output intent fields apply to PDF/X files."), "{:?}", r.warnings);
        assert_eq!(r.bytes, export(&d, standard, OutputSettings::default()).bytes);
    }
}
