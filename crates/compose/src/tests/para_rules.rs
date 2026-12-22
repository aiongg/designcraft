//! Paragraph rules, borders and shading under each composition revision, and the overprint flags
//! of a rule.

use super::*;
use designcraft_doc::{CharAttrs, CharFormat, Leading, Rule, StrokeType};

/// The first frame of `text` set with `para` in a document of `revision`, after `edit`.
fn set(revision: u32, text: &str, para: ParaAttrs, edit: impl FnOnce(&mut Document, StoryId, ItemId)) -> FrameText {
    let (mut d, sid, fid) = doc_with(text, Rect::new(0.0, 50.0, 300.0, 400.0), para);
    d.settings.composition_revision = revision;
    edit(&mut d, sid, fid);
    compose_story(&d, sid, &ComposeOptions::default()).frame(fid).unwrap().clone()
}

fn lead(points: f64) -> impl FnOnce(&mut Document, StoryId, ItemId) {
    move |d, sid, _| {
        let story = d.story_mut(sid).unwrap();
        let end = story.text.len();
        story.format_chars(0..end, |f: &mut CharFormat| f.over.merge(&CharAttrs { leading: Some(Leading::Points(points)), ..Default::default() }));
    }
}

fn rects(ft: &FrameText, role: DecoRole) -> Vec<Rect> {
    let mut v: Vec<Rect> = ft.decos.iter().filter(|d| d.role == role).map(|d| d.rect).collect();
    v.sort_by(|a, b| a.y0.total_cmp(&b.y0));
    v
}

/// A document of an earlier release keeps its Text width rule at the column's edge and its border
/// outside the box; under the current rules the rule starts at the text, past both indents, and
/// the border is centred on the box edge.
#[test]
fn a_rule_and_a_border_move_only_under_the_current_rules() {
    let para = ParaAttrs {
        left_indent: Some(20.0),
        first_line_indent: Some(10.0),
        rule_above: Some(Rule { on: true, weight: 2.0, offset: 5.0, column_width: false, ..Default::default() }),
        border_on: Some(true),
        border_weights: Some([6.0; 4]),
        ..Default::default()
    };
    let close = |a: f64, b: f64| (a - b).abs() < 1e-6;
    let [old, new] = [1, 2].map(|revision| set(revision, "Boxed", para.clone(), |_, _, _| {}));
    let (rule, line) = (rects(&old, DecoRole::RuleAbove)[0], &old.lines[0]);
    assert!(close(rule.x0, line.x0) && close(rule.x1, line.end_x), "{rule:?}");
    let edge = rects(&old, DecoRole::Box)[0];
    assert!(close(edge.y1, line.baseline - line.ascent), "wholly above the box: {edge:?}");
    let (rule, line) = (rects(&new, DecoRole::RuleAbove)[0], &new.lines[0]);
    let first = line.glyphs.iter().find(|g| g.visible).unwrap();
    assert!(close(rule.x0, first.x) && rule.x0 > line.x0 + 20.0 && close(rule.x1, line.end_x), "{rule:?}");
    let edge = rects(&new, DecoRole::Box)[0];
    assert!(close(edge.center().y, line.baseline - first.face.typo_ascent * first.sy), "centred on the box edge: {edge:?}");
    assert!(close(line.baseline, old.lines[0].baseline), "the text stays");
}

/// Three paragraphs, one of them empty, with the same border and shading: the border goes around
/// all three, and each has a shading of its own whose height the leading does not change. An
/// earlier document has one shading around them all.
#[test]
fn a_merged_border_holds_a_shading_for_each_paragraph() {
    let para = ParaAttrs { shading_on: Some(true), border_on: Some(true), border_merge: Some(true), space_after: Some(6.0), ..Default::default() };
    let shadings = |revision: u32, leading: f64| {
        let ft = set(revision, "One\n\nThree", para.clone(), lead(leading));
        assert_eq!(ft.decos.iter().filter(|d| d.tint > 0.5).count(), 4, "one border: an edge on each side");
        let mut v: Vec<Rect> = ft.decos.iter().filter(|d| d.tint < 0.5).map(|d| d.rect).collect();
        v.sort_by(|a, b| a.y0.total_cmp(&b.y0));
        v
    };
    assert_eq!(shadings(1, 14.0).len(), 1);
    let (tight, loose) = (shadings(2, 14.0), shadings(2, 30.0));
    assert_eq!((tight.len(), loose.len()), (3, 3));
    for r in tight.iter().chain(&loose) {
        assert!((r.height() - tight[0].height()).abs() < 1e-6, "{r:?}, the first {:?}", tight[0]);
    }
    assert!(tight.windows(2).all(|p| p[0].y1 < p[1].y0), "the page shows between them: {tight:?}");
}

/// Keep In Frame at the top of a frame: the text moves down until the rule is under the frame's top
/// edge (not the inset's), and later lines keep their distance. The rule moves instead where the
/// first baseline is Fixed, and in an earlier document.
#[test]
fn keep_in_frame_moves_the_text_down_to_make_room_for_the_rule() {
    const FRAME_TOP: f64 = 50.0;
    let compose = |revision: u32, keep: bool, fixed: bool| {
        let rule = Rule { on: true, weight: 3.0, offset: 40.0, keep_in_frame: keep, ..Default::default() };
        let ft = set(revision, "Title\nBody", ParaAttrs { rule_above: Some(rule), ..Default::default() }, |d, _, fid| {
            let tf = d.item_mut(fid).and_then(|it| it.text_frame_mut()).unwrap();
            tf.options.inset = [20.0, 0.0, 0.0, 0.0];
            if fixed {
                tf.options.first_baseline = FirstBaseline::Fixed;
            }
        });
        (rects(&ft, DecoRole::RuleAbove)[0].y0, ft.lines[0].baseline, ft.lines[1].baseline - ft.lines[0].baseline)
    };
    let inside = |top: f64| top > FRAME_TOP - 1e-6;
    let (off, on) = (compose(2, false, false), compose(2, true, false));
    assert!(!inside(off.0) && inside(on.0) && on.0 < FRAME_TOP + 20.0, "off {off:?}, on {on:?}");
    assert!(on.1 > off.1 && (on.2 - off.2).abs() < 1e-6, "off {off:?}, on {on:?}");
    for (revision, fixed) in [(2, true), (1, false)] {
        let (off, on) = (compose(revision, false, fixed), compose(revision, true, fixed));
        assert!(!inside(off.0) && inside(on.0) && on.1 == off.1, "revision {revision}: off {off:?}, on {on:?}");
    }
}

/// A frame too short for the rule and the first line keeps its text: the same lines, in the same
/// places, as with Keep In Frame off, in both frames of a thread and in a frame grid.
#[test]
fn a_rule_that_leaves_no_room_does_not_send_the_text_on() {
    let compose = |keep: bool, grid: bool| {
        let rule = Rule { on: true, weight: 3.0, offset: 40.0, keep_in_frame: keep, ..Default::default() };
        let (mut d, sid, first) =
            doc_with("One\nTwo\nThree", Rect::new(0.0, 50.0, 300.0, 80.0), ParaAttrs { rule_above: Some(rule), ..Default::default() });
        d.settings.composition_revision = 2;
        let lid = d.default_layer();
        let (second, _) = d.add_text_frame(SpreadRef::Doc(0), Rect::new(0.0, 100.0, 300.0, 130.0), lid, "", ParaFormat::default()).unwrap();
        d.thread(first, second).unwrap();
        if grid {
            let story = d.story_mut(sid).unwrap();
            story.frame_grid = Some(Default::default());
            for p in &mut story.paras {
                p.para.grid_align = Some(GridAlign::AllLines);
            }
        }
        let cs = compose_story(&d, sid, &ComposeOptions::default());
        let lines: Vec<(usize, f64)> = cs.frames.iter().enumerate().flat_map(|(i, f)| f.lines.iter().map(move |l| (i, l.baseline))).collect();
        let top = |i: usize| rects(&cs.frames[i], DecoRole::RuleAbove)[0].y0;
        (lines, cs.overset_at, [top(0), top(1)])
    };
    for grid in [false, true] {
        let (off, on) = (compose(false, grid), compose(true, grid));
        assert!(off.0.iter().any(|l| l.0 == 0) && off.0.iter().any(|l| l.0 == 1), "lines in both frames: {:?}", off.0);
        assert_eq!((&on.0, on.1), (&off.0, off.1), "grid {grid}");
        assert!(on.2.iter().zip(&off.2).all(|(on, off)| on > off), "the rules come down instead: {:?}, off {:?}", on.2, off.2);
    }
}

/// Overprint Stroke and Overprint Gap each reach their own part of a dashed rule.
#[test]
fn a_rules_stroke_and_gap_overprint_on_their_own() {
    for (overprint, gap_overprint) in [(true, false), (false, true)] {
        let rule = Rule {
            on: true,
            weight: 4.0,
            kind: StrokeType::Dashed { pattern: vec![12.0, 4.0] },
            gap_color: "[Paper]".into(),
            overprint,
            gap_overprint,
            ..Default::default()
        };
        let ft = set(2, "Ruled", ParaAttrs { rule_below: Some(rule), ..Default::default() }, |_, _, _| {});
        let parts: Vec<(&str, bool)> = ft.decos.iter().map(|d| (d.color.as_str(), d.overprint)).collect();
        assert_eq!(parts, [("[Paper]", gap_overprint), ("[Black]", overprint)]);
    }
}
