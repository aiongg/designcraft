//! Overprint through IDML: an object style's flags, and a swatch's overprint default, which IDML
//! has no attribute for and gets on what uses the swatch.

use std::io::Read;

use craft_xml::Local;
use designcraft_color::{Color, ColorType, Swatch, SwatchValue, swatch};
use designcraft_doc::build::NewDocument;
use designcraft_doc::{
    CellStrokeAttrs, CellStyle, Document, Fill, Item, ItemId, ObjectStyle, ParaAttrs, ParaFormat, ParagraphStyle, Shape, SpreadRef, Stroke,
};
use designcraft_geom::{Rect, shapes};
use designcraft_idml::{ExportOptions, export_idml, export_idml_report, import_idml};

/// The first story's part of an IDML package.
fn story_xml(idml: &[u8]) -> craft_xml::El {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(idml)).unwrap();
    let name = zip.file_names().map(Result::unwrap).find(|n| n.starts_with("Stories/")).unwrap().into_owned();
    let mut bytes = Vec::new();
    zip.by_name(&name).unwrap().read_to_end(&mut bytes).unwrap();
    craft_xml::parse(&bytes).unwrap()
}

#[test]
fn an_object_styles_overprint_flags_round_trip() {
    let mut doc = Document::new(&NewDocument::default());
    for (name, fill, stroke, gap) in [("Fill", true, false, false), ("Stroke", false, true, false), ("Gap", false, false, true)] {
        doc.styles_mut().object.push(ObjectStyle {
            name: name.into(),
            fill: Some(Fill { overprint: fill, ..Fill::swatch(swatch::BLACK) }),
            stroke: Some(Stroke { overprint: stroke, gap_overprint: gap, ..Default::default() }),
            ..Default::default()
        });
    }
    let back = import_idml(&export_idml(&doc)).unwrap();
    for style in doc.styles.object.iter().filter(|s| ["Fill", "Stroke", "Gap"].contains(&s.name.as_str())) {
        let read = back.styles.object_style(&style.name).unwrap();
        assert_eq!((&read.fill, &read.stroke), (&style.fill, &style.stroke), "{}", style.name);
    }
}

/// "Varnish", a spot, on an object, in styles and in text; each style based on one of them sets
/// [Black] instead.
fn varnished(overprint: bool) -> Document {
    let mut doc = Document::new(&NewDocument::default());
    let value = SwatchValue::Color { color: Color::cmyk(0.0, 0.0, 0.5, 0.0), color_type: ColorType::Spot };
    doc.swatches.push(Swatch { value, overprint, ..Swatch::color("Varnish", Color::BLACK) });
    let layer = doc.default_layer();
    for fill in ["Varnish", swatch::BLACK] {
        let mut it = Item::new(ItemId(doc.alloc()), layer, Shape::Rectangle, shapes::rectangle(Rect::new(300.0, 72.0, 400.0, 172.0)));
        it.name = fill.into();
        it.fill = Fill::swatch(fill);
        it.stroke = Stroke { gap_swatch: fill.into(), ..Default::default() };
        doc.insert_item(SpreadRef::Doc(0), it, None).unwrap();
    }
    let styles = doc.styles_mut();
    for (name, based_on, color) in [("Shaded", None, "Varnish"), ("Shaded black", Some("Shaded"), swatch::BLACK)] {
        styles.paragraph.push(ParagraphStyle {
            name: name.into(),
            based_on: based_on.map(Into::into),
            next_style: None,
            para: ParaAttrs { shading_color: Some(color.into()), ..Default::default() },
            chars: Default::default(),
            shortcut: String::new(),
        });
        let mut cell = CellStyle { name: name.into(), based_on: based_on.map(Into::into), ..Default::default() };
        cell.strokes[0] = CellStrokeAttrs { color: Some(color.into()), ..Default::default() };
        styles.cell.push(cell);
    }
    let (_, story) =
        doc.add_text_frame(SpreadRef::Doc(0), Rect::new(72.0, 72.0, 272.0, 272.0), layer, "Varnish black", ParaFormat::default()).unwrap();
    let story = doc.story_mut(story).unwrap();
    story.format_chars(0..8, |f| f.over.fill = Some("Varnish".into()));
    story.format_chars(8..13, |f| f.over.fill = Some(swatch::BLACK.into()));
    doc
}

/// What uses the swatch overprints, and what inherits from that but takes another colour doesn't.
#[test]
fn a_swatchs_overprint_default_is_written_on_what_uses_it() {
    let (idml, warnings) = export_idml_report(&varnished(true), &ExportOptions::default());
    assert!(warnings.iter().any(|w| w == "1 swatch overprint default(s) were written on the objects that use them"), "{warnings:?}");
    let back = import_idml(&idml).unwrap();
    assert!(!back.swatch("Varnish").unwrap().overprint, "the default itself has no place in IDML");
    let item = |name: &str| back.spreads[0].items.iter().find(|it| it.name == name).unwrap();
    let flags = |name: &str| (item(name).fill.overprint, item(name).stroke.overprint, item(name).stroke.gap_overprint);
    assert_eq!((flags("Varnish"), flags(swatch::BLACK)), ((true, false, true), (false, false, false)));
    let shading = |name: &str| back.styles.resolve_para_style(name).0.shading_overprint;
    assert_eq!((shading("Shaded"), shading("Shaded black")), (true, false));
    let edge = |name: &str| designcraft_doc::resolve_cell_style(&back.styles.cell, name).strokes[0].overprint;
    assert_eq!((edge("Shaded"), edge("Shaded black")), (Some(true), Some(false)));
    let story = story_xml(&idml);
    let runs: Vec<_> = story
        .find_all(Local("CharacterStyleRange"))
        .filter_map(|r| Some((r.attr("FillColor")?.to_owned(), r.attr("OverprintFill")?.to_owned())))
        .collect();
    assert_eq!(runs, [("Color/Varnish".to_owned(), "true".to_owned()), ("Color/Black".to_owned(), "false".to_owned())]);
}

/// Without such a swatch, text says nothing about overprint, and there is no warning.
#[test]
fn a_document_without_overprint_defaults_is_written_as_before() {
    let (idml, warnings) = export_idml_report(&varnished(false), &ExportOptions::default());
    assert!(!warnings.iter().any(|w| w.contains("overprint")), "{warnings:?}");
    assert!(story_xml(&idml).find_all(Local("CharacterStyleRange")).all(|r| r.attr("OverprintFill").is_none()));
}
