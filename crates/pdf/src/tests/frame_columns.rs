//! Column rules in the exported page: where they are painted, their segments and their overprint.

use super::*;
use designcraft_doc::{ColumnRuleLength, ColumnRuleType};

const WEIGHT: f64 = 2.0;

/// A frame of two columns with rules as long as them, and a box over its gutter that is above the
/// frame or below it.
fn ruled(kind: ColumnRuleType, box_above: bool) -> Document {
    let mut d = Document::new(&NewDocument::default());
    d.settings.overprint_black = false;
    let covering = Rect::new(136.0, 100.0, 236.0, 150.0);
    if !box_above {
        add_box(&mut d, covering, designcraft_color::swatch::BLACK);
    }
    let lid = d.default_layer();
    let (fid, _) = d.add_text_frame(SpreadRef::Doc(0), Rect::new(36.0, 36.0, 336.0, 300.0), lid, "Text", ParaFormat::default()).unwrap();
    let o = &mut d.item_mut(fid).unwrap().text_frame_mut().unwrap().options;
    (o.columns, o.column_rule, o.column_rule_weight) = (2, true, WEIGHT);
    (o.column_rule_length, o.column_rule_type) = (ColumnRuleLength::Column, kind);
    if box_above {
        add_box(&mut d, covering, designcraft_color::swatch::BLACK);
    }
    d
}

fn paths(d: &Document) -> Vec<kurbo::Rect> {
    drawn(&export_pdf(d, &Cache::new(), &PdfOptions::default()).unwrap()).1
}

#[test]
fn an_object_above_the_frame_covers_its_rule_and_one_below_does_not() {
    for above in [true, false] {
        let paths = paths(&ruled(ColumnRuleType::Solid, above));
        let at = |wide: f64| paths.iter().position(|r| (r.width() - wide).abs() < 0.01).unwrap();
        let (rule, covering) = (at(WEIGHT), at(100.0));
        assert_eq!(rule < covering, above, "{paths:?}");
        // The rule goes on behind the object.
        assert!(paths[rule].y0 < paths[covering].y0 && paths[rule].y1 > paths[covering].y1);
    }
}

#[test]
fn the_page_has_the_segments_that_are_composed() {
    for kind in [ColumnRuleType::Solid, ColumnRuleType::Dashed, ColumnRuleType::Dotted] {
        let d = ruled(kind, true);
        let sid = *d.stories.keys().next().unwrap();
        let composed = designcraft_compose::compose_story(&d, sid, &designcraft_compose::ComposeOptions::default()).frames[0].decos.len();
        let written = paths(&d).iter().filter(|r| (r.width() - WEIGHT).abs() < 0.01).count();
        assert_eq!(written, composed, "{kind:?}");
    }
}

#[test]
fn an_overprinting_rule_is_written_as_one() {
    for overprint in [false, true] {
        let mut d = ruled(ColumnRuleType::Dashed, true);
        let fid = d.stories.values().next().unwrap().frames[0];
        d.item_mut(fid).unwrap().text_frame_mut().unwrap().options.column_rule_overprint = overprint;
        let states = crate::print_tests::overprint_states(&export_pdf(&d, &Cache::new(), &PdfOptions::default()).unwrap());
        assert_eq!(states.iter().any(|(fill, _, _)| *fill), overprint, "{states:?}");
    }
}
