//! Fonts embedded whole or as subsets: the percentage of glyphs used, the glyph count, and the
//! font's own licence bits.
use std::sync::Arc;

use craft_pdf::cos::{self, Object};
use designcraft_compose::Cache;
use designcraft_doc::{Document, Fill, FlattenerSettings, Item, ItemId, ParaFormat, Shape, SpreadRef, build::NewDocument};
use designcraft_fonts::{FontDb, testing};
use designcraft_geom::{Rect, shapes};
use designcraft_pdf::{ExportReport, PdfOptions, Standard, export_pdf_with_report};
use skrifa::raw::{TableProvider, types::Tag};

/// A font family of its own that has every glyph of the bundled Source Sans 3 and maps the capitals.
fn font(family: &str) -> Vec<u8> {
    let letters: Vec<(char, char)> = ('A'..='Z').map(|c| (c, c)).collect();
    testing::font_mapping(family, &letters).unwrap()
}

fn glyphs_in(font: &[u8]) -> u32 {
    u32::from(skrifa::FontRef::new(font).unwrap().maxp().unwrap().num_glyphs())
}

/// One frame of text for each (family, text).
fn document(texts: &[(&str, &str)]) -> Document {
    let mut d = Document::new(&NewDocument::default());
    let layer = d.default_layer();
    for (i, (family, text)) in texts.iter().enumerate() {
        let y = 36.0 + 200.0 * i as f64;
        let (_, sid) = d.add_text_frame(SpreadRef::Doc(0), Rect::new(36.0, y, 500.0, y + 180.0), layer, text, ParaFormat::default()).unwrap();
        d.story_mut(sid).unwrap().format_paras(0..text.len(), |f| f.chars.font_family = Some((*family).into()));
    }
    d
}

fn export(d: &Document, percent: f64, threshold: u32) -> ExportReport {
    let opts = PdfOptions { font_subset_percent: percent, font_subset_threshold: threshold, created: Some(1_700_000_000), ..PdfOptions::default() };
    export_pdf_with_report(d, &Cache::new(), &opts).expect("export")
}

/// The embedded font whose name contains `family`: its name and how many glyphs its program has.
fn embedded(report: &ExportReport, family: &str) -> (String, u32) {
    let doc = cos::Document::open(Arc::new(report.bytes.clone())).expect("reads");
    let name_of = |d: &cos::Dict| d.name(b"FontName").map(|n| String::from_utf8_lossy(n).into_owned()).filter(|n| n.contains(family));
    let found: Vec<(String, u32)> = doc
        .scan_objects()
        .filter_map(|(_, o)| {
            let descriptor = o.as_dict()?;
            let name = name_of(descriptor)?;
            let file = doc.get(descriptor.reference(b"FontFile2")?);
            let Object::Stream(file) = &*file else { return None };
            Some((name, glyphs_in(&file.decoded().ok()?)))
        })
        .collect();
    assert_eq!(found.len(), 1, "one font object for {family}: {found:?}");
    found.into_iter().next().unwrap()
}

/// Whether the font is embedded whole: every glyph, and no subset tag on its name.
fn is_whole(report: &ExportReport, family: &str, total: u32) -> bool {
    let (name, glyphs) = embedded(report, family);
    assert_eq!(!name.contains('+'), glyphs == total, "the subset tag tells what is embedded: {name}, {glyphs} of {total} glyphs");
    glyphs == total
}

/// Each glyph drawn on the first page: its outline, where it is drawn, and the text it stands for.
fn drawn_glyphs(bytes: &[u8]) -> Vec<(String, String, String)> {
    use hayro_interpret::font::Glyph;
    use hayro_interpret::{
        BlendMode, ClipPath, Context, Device, GlyphDrawMode, Image, InterpreterCache, InterpreterSettings, Paint, PathDrawMode, SoftMask,
        interpret_page,
    };
    struct Rec(Vec<(String, String, String)>);
    impl Device<'_> for Rec {
        fn set_soft_mask(&mut self, _: Option<SoftMask<'_>>) {}
        fn set_blend_mode(&mut self, _: BlendMode) {}
        fn draw_path(&mut self, _: &kurbo::BezPath, _: kurbo::Affine, _: &Paint<'_>, _: &PathDrawMode) {}
        fn push_clip_path(&mut self, _: &ClipPath) {}
        fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'_>>, _: BlendMode) {}
        fn draw_glyph(&mut self, g: &Glyph<'_>, xf: kurbo::Affine, gxf: kurbo::Affine, _: &Paint<'_>, _: &GlyphDrawMode) {
            let Glyph::Outline(outline) = g else { panic!("text is drawn from the font's outlines") };
            let text = match g.as_unicode() {
                Some(hayro_cmap::BfString::Char(c)) => c.to_string(),
                Some(hayro_cmap::BfString::String(s)) => s,
                None => String::new(),
            };
            self.0.push((outline.outline().to_svg(), format!("{:?}", xf * gxf), text));
        }
        fn draw_image(&mut self, _: Image<'_, '_>, _: kurbo::Affine) {}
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

#[test]
fn a_font_is_whole_from_its_share_of_used_glyphs_or_its_glyph_count() {
    const FEW: &str = "DCWholeFew";
    const MANY: &str = "DCWholeMany";
    let total = glyphs_in(&font(FEW));
    for family in [FEW, MANY] {
        FontDb::global().add_font(font(family));
    }
    // The later letter first, so that the embedded glyph numbers aren't in the font's own order.
    let d = document(&[(FEW, "CAB"), (MANY, "ZYXWVUTSRQPONMLKJIHGFEDCBA")]);
    let whole = |r: &ExportReport| [FEW, MANY].map(|f| is_whole(r, f, total));

    let subsets = export(&d, 100.0, 0);
    assert_eq!(whole(&subsets), [false, false]);
    let between = 10.0 * 100.0 / f64::from(total);
    assert_eq!(whole(&export(&d, between, 0)), [false, true], "10 glyphs' share is above one font's use and below the other's");
    assert_eq!(whole(&export(&d, 100.0, total - 1)), [false, false]);
    assert_eq!(whole(&export(&d, 100.0, total)), [true, true], "the glyph count alone embeds a font whole");
    let all = export(&d, 0.0, 0);
    assert_eq!(whole(&all), [true, true]);

    let drawn = drawn_glyphs(&all.bytes);
    assert_eq!(drawn.iter().map(|g| g.2.as_str()).collect::<String>(), "CABZYXWVUTSRQPONMLKJIHGFEDCBA");
    assert_eq!(drawn, drawn_glyphs(&subsets.bytes), "whole fonts draw the same glyphs in the same places");
}

#[test]
fn a_licence_can_require_or_refuse_a_whole_font() {
    const NO_SUBSETTING: &str = "DCWholeNoSubsetting";
    const RESTRICTED: &str = "DCWholeRestricted";
    let total = glyphs_in(&font(RESTRICTED));
    for (family, fs_type) in [(NO_SUBSETTING, 0x0100), (RESTRICTED, 0x0002)] {
        FontDb::global().add_font(testing::with_fs_type(font(family), fs_type).unwrap());
    }
    let d = document(&[(NO_SUBSETTING, "AB"), (RESTRICTED, "AB")]);
    let default = export(&d, 100.0, 0);
    assert!(is_whole(&default, NO_SUBSETTING, total), "a font that forbids subsetting is whole whatever the settings");
    assert!(!default.warnings.iter().any(|w| w.contains(RESTRICTED)), "nothing was asked of it: {:?}", default.warnings);
    let asked = export(&d, 0.0, 0);
    assert!(!is_whole(&asked, RESTRICTED, total));
    assert!(asked.warnings.iter().any(|w| w.contains(RESTRICTED) && w.contains("licence")), "{:?}", asked.warnings);
}

/// The flattener writes only the glyphs on the pages: a whole font isn't promised there.
#[test]
fn a_flattened_file_says_its_fonts_are_subsets() {
    const FLATTENED: &str = "DCWholeFlattened";
    FontDb::global().add_font(font(FLATTENED));
    let d = document(&[(FLATTENED, "AB")]);
    for standard in [Standard::PdfX1a, Standard::PdfX3] {
        let asked = |percent: f64| {
            let opts = PdfOptions { standard, font_subset_percent: percent, created: Some(0), ..Default::default() };
            let report = export_pdf_with_report(&d, &Cache::new(), &opts).unwrap();
            report.warnings.iter().any(|w| w.contains(FLATTENED) && w.contains("subset"))
        };
        assert!(asked(0.0) && !asked(100.0), "{standard:?}");
    }
}

/// Without a standard only the pages with transparency are written again: the file says which lost the whole font.
#[test]
fn a_page_flattened_by_itself_says_it_has_no_whole_font() {
    const PAGED: &str = "DCWholePaged";
    FontDb::global().add_font(font(PAGED));
    let mut d = document(&[(PAGED, "AB")]);
    let layer = d.default_layer();
    let mut glass = Item::new(ItemId(d.alloc()), layer, Shape::Rectangle, shapes::rectangle(Rect::new(300.0, 36.0, 400.0, 136.0)));
    glass.fill = Fill::swatch("[Black]");
    glass.opacity = 0.5;
    d.insert_item(SpreadRef::Doc(0), glass, None).unwrap();
    let lost = |percent: f64, flatten: bool| {
        let flatten = flatten.then(|| (0, FlattenerSettings::default())).into_iter().collect();
        let opts = PdfOptions { flatten, font_subset_percent: percent, created: Some(0), ..Default::default() };
        let report = export_pdf_with_report(&d, &Cache::new(), &opts).unwrap();
        report.warnings.iter().any(|w| w.contains("page(s) 1 ") && w.contains("subset"))
    };
    assert!(lost(0.0, true));
    assert!(!lost(0.0, false) && !lost(100.0, true));
}

/// The glyphs a document doesn't use can't make its export fail.
#[test]
fn a_font_with_a_damaged_unused_glyph_stays_a_subset() {
    const DAMAGED: &str = "DCWholeDamaged";
    let font = font(DAMAGED);
    let total = glyphs_in(&font);
    let glyf = skrifa::FontRef::new(&font).unwrap().table_data(Tag::new(b"glyf")).unwrap().len();
    // The last glyphs' outlines now lie past the end of the table.
    FontDb::global().add_font(testing::with_table_len(font, b"glyf", u32::try_from(glyf).unwrap() - 64).unwrap());
    let report = export(&document(&[(DAMAGED, "AB")]), 0.0, 0);
    assert!(!is_whole(&report, DAMAGED, total));
    assert!(report.warnings.iter().any(|w| w.contains(DAMAGED) && w.contains("subset")), "{:?}", report.warnings);
}
