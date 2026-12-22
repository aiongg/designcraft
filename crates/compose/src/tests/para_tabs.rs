//! Default tab stops spaced by the ruler unit, and the tab stops of right-to-left paragraphs.

use super::*;
use designcraft_doc::{TabStop, TextDirection};
use designcraft_geom::Unit;

const WIDTH: f64 = 300.0;

fn stop(position: f64) -> TabStop {
    TabStop { position, align: TabAlign::Left, leader: String::new(), align_on: String::new() }
}

/// `text` in a frame [`WIDTH`] wide of a document of `revision` whose horizontal ruler counts in `unit`: the byte range
/// of each line, and how far from the line's start edge of the column the text after each of its tabs starts.
fn after_tabs(text: &str, para: ParaAttrs, revision: u32, unit: Unit) -> Vec<(Range<usize>, Vec<f64>)> {
    let rtl = para.direction == Some(TextDirection::RightToLeft);
    let (mut d, sid, _) = doc_with(text, Rect::new(0.0, 0.0, WIDTH, 400.0), para);
    d.settings.composition_revision = revision;
    d.settings.horizontal_units = unit;
    let cs = compose_story(&d, sid, &ComposeOptions::default());
    let starts = |l: &Line| -> Vec<f64> {
        let shown = |from: usize, to: usize| l.glyphs.iter().filter(move |g| g.visible && g.adv > 0.0 && (from..to).contains(&g.byte));
        let tabs = text[l.range.clone()].match_indices('\t').map(|(i, _)| l.range.start + i + 1);
        tabs.filter_map(|from| {
            let to = text[from..].find('\t').map_or(text.len(), |n| from + n);
            if rtl {
                shown(from, to).map(|g| WIDTH - g.x - g.adv).reduce(f64::min)
            } else {
                shown(from, to).map(|g| g.x).reduce(f64::min)
            }
        })
        .collect()
    };
    all_lines(&cs).into_iter().map(|l| (l.range.clone(), starts(l))).collect()
}

/// At composition revision 2 the default stops sit at whole steps of the ruler unit's interval, several tabs in a row
/// each taking one, and they go on after the last stop of the paragraph. At revision 1 they are where picas have them,
/// whatever the unit.
#[test]
fn default_tab_stops_follow_the_ruler_unit() {
    let text = format!("A\tB{}C", "\t".repeat(5));
    let set = |stops: &[f64], revision: u32, unit: Unit| {
        let para = ParaAttrs { tabs: Some(stops.iter().map(|x| stop(*x)).collect()), ..Default::default() };
        after_tabs(&text, para, revision, unit)[0].1.clone()
    };
    for unit in Unit::ALL {
        for stops in [&[][..], &[50.0][..]] {
            let old = set(stops, 1, unit);
            assert_eq!(old, set(stops, 1, Unit::Picas), "{unit:?} at revision 1");
            let new = set(stops, 2, unit);
            let metric = matches!(unit, Unit::Millimeters | Unit::Centimeters | Unit::Q | Unit::Ha);
            assert_eq!(new != old, metric || unit == Unit::Ciceros, "{unit:?}: {old:?}, then {new:?}");
            // B follows one tab and C five more.
            if stops.is_empty() {
                let step = (new[1] - new[0]) / 5.0;
                assert!((new[0] - step).abs() < 1e-6, "{unit:?}: {new:?}");
                assert!(!metric || (Unit::Millimeters.from_pt(step) - 10.0).abs() < 0.01, "{unit:?}: {step}");
            } else {
                assert!((new[0] - 50.0).abs() < 1e-6, "no default stop before the paragraph's own: {new:?}");
                let first = set(&[], 2, unit)[0];
                let steps = new[1] / first;
                assert!((steps - steps.round()).abs() < 1e-6 && new[1] > 50.0 + 4.0 * first, "{unit:?}: {new:?}");
            }
        }
    }
}

/// At composition revision 2 a right-to-left paragraph with tabs is the mirror image of the left-to-right one: the same
/// lines, and the text after each tab as far from the edge the lines start at, whatever its indents. At revision 1 its
/// stops are measured from the left indent, which puts them off by the difference of the indents.
#[test]
fn right_to_left_tab_stops_count_from_the_right_edge() {
    let text = "1\tName\tand words enough to run on to a second line and more\tend";
    // The indent at the side the lines start, the first-line indent, the indent at their end, and the stops.
    let cases: [(f64, f64, f64, &[f64]); 5] = [
        (0.0, 0.0, 0.0, &[100.0]),
        (20.0, 10.0, 0.0, &[100.0, 160.0]),
        (40.0, -40.0, 25.0, &[]),
        (40.0, -20.0, 5.0, &[30.0, 90.0]),
        (30.0, 0.0, 60.0, &[]),
    ];
    for (start, first, end, stops) in cases {
        let para = |rtl: bool, justify: bool| ParaAttrs {
            direction: Some(if rtl { TextDirection::RightToLeft } else { TextDirection::LeftToRight }),
            align: Some(if justify {
                Align::FullyJustified
            } else if rtl {
                Align::Right
            } else {
                Align::Left
            }),
            left_indent: Some(if rtl { end } else { start }),
            right_indent: Some(if rtl { start } else { end }),
            first_line_indent: Some(first),
            tabs: Some(stops.iter().map(|x| stop(*x)).collect()),
            ..Default::default()
        };
        for justify in [false, true] {
            let ltr = after_tabs(text, para(false, justify), 2, Unit::Points);
            let rtl = after_tabs(text, para(true, justify), 2, Unit::Points);
            assert!(ltr.len() > 1, "the text wraps");
            assert_eq!(ltr.len(), rtl.len());
            for ((a, from_left), (b, from_right)) in ltr.iter().zip(&rtl) {
                assert_eq!(a, b, "{start} {first} {end} {stops:?}");
                assert_eq!(from_left.len(), from_right.len());
                let same = from_left.iter().zip(from_right).all(|(l, r)| (l - r).abs() < 0.01);
                assert!(same, "{start} {first} {end} {stops:?}: {from_left:?} and {from_right:?}");
            }
        }
        if let Some(position) = stops.first().filter(|x| **x > start) {
            let old = after_tabs(text, para(true, false), 1, Unit::Points)[0].1[0];
            assert!((old - (position + start + first - end)).abs() < 0.01, "revision 1: {old}");
        }
    }
}
