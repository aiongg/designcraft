//! Type on a Path Options in IDML: the effect, the side of the stroke and the spacing.

use super::*;
use designcraft_doc::{PathEffect, PathSide, PathType};

fn on_a_line(options: PathType) -> Document {
    let mut d = Document::new(&NewDocument::default());
    let lid = d.default_layer();
    let (id, _) = d.add_text_frame(SpreadRef::Doc(0), Rect::new(40.0, 40.0, 400.0, 100.0), lid, "Along", ParaFormat::default()).unwrap();
    let it = d.item_mut(id).unwrap();
    it.shape = Shape::GraphicLine;
    it.path = shapes::line(designcraft_geom::Point::new(40.0, 80.0), designcraft_geom::Point::new(400.0, 80.0));
    it.text_frame_mut().unwrap().options.path = Some(options);
    d
}

fn options(d: &Document) -> PathType {
    d.spreads[0].items.iter().find_map(|it| it.text_frame()?.options.path.clone()).unwrap()
}

#[test]
fn the_effect_side_and_spacing_of_type_on_a_path_round_trip() {
    let effects = [PathEffect::Rainbow, PathEffect::Skew, PathEffect::Ribbon3d, PathEffect::StairStep, PathEffect::Gravity];
    let sides = [PathSide::Top, PathSide::Center, PathSide::Bottom];
    for (i, effect) in effects.into_iter().enumerate() {
        let set = PathType { effect, to_path: sides[i % 3], spacing: i as f64 * 2.5, ..Default::default() };
        let r = import_idml_report(&export_idml(&on_a_line(set.clone())), &|_| None).unwrap();
        assert_eq!(options(&r.document), set);
        assert!(!r.warnings.iter().any(|w| w.contains("type on a path")), "{:?}", r.warnings);
    }
}

/// A file with an effect or a spacing this app doesn't have opens with the nearest it has, and says so.
#[test]
fn unknown_options_of_type_on_a_path_are_reported() {
    let line = r#"<Properties><PathGeometry><GeometryPathType PathOpen="true"><PathPointArray><PathPointType Anchor="0 50"/><PathPointType Anchor="300 50"/></PathPointArray></GeometryPathType></PathGeometry></Properties>"#;
    let ns = r#"xmlns:idPkg="http://ns.adobe.com/AdobeInDesign/idml/1.0/packaging""#;
    let spread = format!(
        r#"<idPkg:Spread {ns}><Spread Self="sp"><Page Self="p" GeometricBounds="0 0 400 400" ItemTransform="1 0 0 1 0 0"/><GraphicLine Self="line">{line}<TextPath Self="linetp" ParentStory="s" PathEffect="TwirlPathEffect" PathAlignment="TopPathAlignment" PathSpacing="-3"/></GraphicLine></Spread></idPkg:Spread>"#
    );
    let story = format!(
        r#"<idPkg:Story {ns}><Story Self="s"><ParagraphStyleRange><CharacterStyleRange><Content>Along</Content></CharacterStyleRange></ParagraphStyleRange></Story></idPkg:Story>"#
    );
    let designmap =
        format!(r#"<Document {ns} Self="d"><idPkg:Story src="Stories/Story_s.xml"/><idPkg:Spread src="Spreads/Spread_sp.xml"/></Document>"#);
    let files = [("designmap.xml", designmap.as_str()), ("Spreads/Spread_sp.xml", &spread), ("Stories/Story_s.xml", &story)];
    let r = import_idml_report(&zip_files(&files), &|_| None).unwrap();
    assert_eq!(options(&r.document), PathType { to_path: PathSide::Top, ..Default::default() });
    for told in ["TwirlPathEffect", "spacing of -3 pt"] {
        assert!(r.warnings.iter().any(|w| w.contains(told)), "nothing about {told}: {:?}", r.warnings);
    }
}
