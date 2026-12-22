//! The length and type of column rules, and where Fixed Width columns start.

use super::*;
use designcraft_doc::{ColumnRuleLength, ColumnRuleType, ColumnsKind, TextDirection};

fn with(length: ColumnRuleLength, kind: ColumnRuleType) -> impl Fn(&mut Document, StoryId) {
    move |d, sid| {
        let fid = d.story(sid).unwrap().frames[0];
        let o = &mut d.item_mut(fid).unwrap().text_frame_mut().unwrap().options;
        (o.column_rule_length, o.column_rule_type, o.column_rule_overprint) = (length, kind, true);
    }
}

#[test]
fn a_rule_as_long_as_the_columns_needs_no_text_to_fill_them() {
    let frame = Rect::new(0.0, 0.0, 300.0, 400.0);
    for text in ["", "Text"] {
        let (_, _, text_long) = ruled(text, frame, 2, with(ColumnRuleLength::Text, ColumnRuleType::Solid));
        let (d, fid, rules) = ruled(text, frame, 2, with(ColumnRuleLength::Column, ColumnRuleType::Solid));
        let area = d.item(fid).unwrap().text_area();
        assert_eq!(rules.len(), 1);
        assert!((rules[0].y0 - area.y0).abs() < 1e-9 && (rules[0].y1 - area.y1).abs() < 1e-9, "{rules:?} down {area:?}");
        assert!(text_long.iter().all(|r| r.height() < rules[0].height()));
    }
}

#[test]
fn dashes_and_dots_stay_on_the_solid_rule() {
    let frame = Rect::new(0.0, 0.0, 300.0, 400.0);
    let draw = |kind| ruled(LOREM, frame, 3, with(ColumnRuleLength::Column, kind)).2;
    let solid = draw(ColumnRuleType::Solid);
    let (dashed, dotted) = (draw(ColumnRuleType::Dashed), draw(ColumnRuleType::Dotted));
    assert!(solid.len() < dashed.len() && dashed.len() < dotted.len());
    for bars in [&dashed, &dotted] {
        assert!(bars.iter().all(|b| b.height() > 0.0 && solid.iter().any(|s| s.x0 == b.x0 && s.x1 == b.x1 && b.y0 >= s.y0 && b.y1 <= s.y1)));
        assert!(bars.windows(2).all(|w| w[0].x0 != w[1].x0 || w[0].y1 < w[1].y0), "gaps between the segments of a rule");
        assert!(solid.iter().all(|s| bars.iter().any(|b| b.x0 == s.x0 && b.y0 == s.y0)), "each rule starts with a segment");
    }
    // A hairline down an endless frame doesn't take a segment per point.
    let tall = [Rect::new(0.0, 0.0, 100.0, 1e9), Rect::new(110.0, 0.0, 200.0, 1e9)];
    for kind in [ColumnRuleType::Dashed, ColumnRuleType::Dotted] {
        let o =
            TextFrameOptions { column_rule_weight: 1e-3, column_rule_type: kind, column_rule_length: ColumnRuleLength::Column, ..Default::default() };
        assert!((2..100_000).contains(&column_rule_rects(&tall, &[], &o).len()));
    }
}

/// Fixed Width columns leave the rest of the frame empty on the side the story ends at. A document
/// with the earlier rules keeps it at the right in a right-to-left story too.
#[test]
fn fixed_width_columns_start_where_the_story_reads_from() {
    let frame = Rect::new(0.0, 0.0, 300.0, 200.0);
    let columns = |direction, revision| {
        let (mut d, sid, fid) = doc_with("Text", frame, ParaAttrs::default());
        d.settings.composition_revision = revision;
        d.story_mut(sid).unwrap().direction = direction;
        let o = &mut d.item_mut(fid).unwrap().text_frame_mut().unwrap().options;
        (o.columns, o.columns_kind, o.column_width, o.gutter) = (3, ColumnsKind::FixedWidth, 80.0, 10.0);
        compose_story(&d, sid, &ComposeOptions::default()).frames[0].columns.clone()
    };
    for (direction, revision, left, right) in [
        (TextDirection::LeftToRight, 2, true, false),
        (TextDirection::RightToLeft, 2, false, true),
        (TextDirection::LeftToRight, 1, true, false),
        (TextDirection::RightToLeft, 1, true, false),
    ] {
        let columns = columns(direction, revision);
        assert_eq!(columns.len(), 3);
        assert!(columns.iter().all(|c| (c.width() - 80.0).abs() < 1e-9));
        let forward = columns.windows(2).all(|w| w[0].x1 < w[1].x0);
        assert_eq!(forward, direction == TextDirection::LeftToRight, "{direction:?}: reading order");
        let (x0, x1) = columns.iter().fold((f64::MAX, f64::MIN), |(a, b), c| (a.min(c.x0), b.max(c.x1)));
        assert_eq!(((x0 - frame.x0).abs() < 1e-9, (x1 - frame.x1).abs() < 1e-9), (left, right), "{direction:?}, revision {revision}: {columns:?}");
    }
}
