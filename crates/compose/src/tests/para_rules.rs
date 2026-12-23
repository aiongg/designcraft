//! Paragraph rules, borders and shading under each composition revision, and the overprint flags
//! of a rule.

use super::*;
use designcraft_doc::{BoxWidth, Cell, CharAttrs, CharFormat, Leading, Row, RowHeightMode, Rule, StrokeType, Table};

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

/// Three paragraphs, one of them empty, with the same border and shading share one box, the space
/// between them included; with merging off each has its own, whose height the leading does not
/// change under the current rules.
#[test]
fn paragraphs_with_the_same_border_and_shading_share_one_box() {
    let boxes = |revision: u32, merge: bool, leading: f64| {
        let para = ParaAttrs {
            shading_on: Some(true),
            border_on: Some(true),
            border_merge: Some(merge),
            space_after: Some(6.0),
            ..Default::default()
        };
        let ft = set(revision, "One\n\nThree", para, lead(leading));
        let mut v: Vec<Rect> = ft.decos.iter().filter(|d| d.tint < 0.5).map(|d| d.rect).collect();
        v.sort_by(|a, b| a.y0.total_cmp(&b.y0));
        assert_eq!(ft.decos.iter().filter(|d| d.tint > 0.5).count(), 4 * v.len(), "a border around each shading");
        v
    };
    for revision in [1, 2] {
        assert_eq!((boxes(revision, true, 14.0).len(), boxes(revision, false, 14.0).len()), (1, 3), "revision {revision}");
    }
    let (joined, tight, loose) = (boxes(2, true, 14.0)[0], boxes(2, false, 14.0), boxes(2, false, 30.0));
    for r in tight.iter().chain(&loose) {
        assert!((r.height() - tight[0].height()).abs() < 1e-6, "{r:?}, the first {:?}", tight[0]);
    }
    assert!(tight.windows(2).all(|p| p[0].y1 < p[1].y0), "the page shows between them: {tight:?}");
    assert!((joined.y0 - tight[0].y0).abs() < 1e-6 && (joined.y1 - tight[2].y1).abs() < 1e-6, "{joined:?} around {tight:?}");
}

/// Two shaded paragraphs join only where both merge and all their border and shading settings are
/// the same; the font of their paragraph marks doesn't count.
#[test]
fn only_paragraphs_with_equal_settings_join() {
    let shadings = |revision: u32, change: ParaAttrs, size: Option<f64>| {
        let para = ParaAttrs { shading_on: Some(true), border_merge: Some(true), ..Default::default() };
        let ft = set(revision, "One\nTwo", para, |d, sid, _| {
            let story = d.story_mut(sid).unwrap();
            story.paras[1].para.merge(&change);
            let end = story.text.len();
            story.format_chars(4..end, |f: &mut CharFormat| f.over.merge(&CharAttrs { size, ..Default::default() }));
        });
        ft.decos.iter().filter(|d| d.tint < 0.5).count()
    };
    let same = ParaAttrs::default();
    let bordered = ParaAttrs { border_on: Some(true), ..Default::default() };
    let tinted = ParaAttrs { shading_tint: Some(0.4), ..Default::default() };
    let apart = ParaAttrs { border_merge: Some(false), ..Default::default() };
    for revision in [1, 2] {
        assert_eq!(shadings(revision, same.clone(), None), 1, "revision {revision}: shading alone joins");
        assert_eq!(shadings(revision, same.clone(), Some(24.0)), 1, "revision {revision}: another font size");
        for change in [&bordered, &tinted, &apart] {
            assert_eq!(shadings(revision, change.clone(), None), 2, "revision {revision}: {change:?}");
        }
    }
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

/// A paragraph with a Rule Above that starts `offset` above its first baseline.
fn ruled(offset: f64, keep: bool) -> ParaFormat {
    let rule = Rule { on: true, weight: 3.0, offset, keep_in_frame: keep, ..Default::default() };
    ParaFormat { para: ParaAttrs { rule_above: Some(rule), ..Default::default() }, ..Default::default() }
}

/// A one-cell table.
fn cell_table(id: u64, width: f64, row: Row, cell: Cell) -> Table {
    let mut table = Table::new(id, 1, 1, 0, 0, width);
    table.rows[0] = row;
    table.cells[0] = cell;
    table
}

/// Every cell in `ft`, tables in cells included: whether it is overset, its height, the baselines
/// it shows, and the top of its rule.
fn cells(ft: &FrameText) -> Vec<(bool, f64, Vec<f64>, Option<f64>)> {
    ft.tables
        .iter()
        .flat_map(|t| &t.cells)
        .flat_map(|c| {
            let text = &c.text.frames[0];
            let rule = rects(text, DecoRole::RuleAbove).first().map(|r| r.y0);
            std::iter::once((c.overset, c.rect.height(), text.lines.iter().map(|l| l.baseline).collect(), rule)).chain(cells(text))
        })
        .collect()
}

/// Keep In Frame never empties a table cell: where the cell, a cell around it or the frame has no
/// room for the rule and the text, the text shows where it does without Keep In Frame, and the rule
/// comes down into the cell. A row that can grow makes the room.
#[test]
fn keep_in_frame_leaves_the_text_of_a_cell_in_sight() {
    let exactly = |height: f64| Row { mode: RowHeightMode::Exactly, height, ..Default::default() };
    let compose = |revision: u32, table: Table, frame_height: f64| {
        let (mut d, sid, fid) = doc_with("", Rect::new(0.0, 0.0, 300.0, frame_height), ParaAttrs::default());
        d.settings.composition_revision = revision;
        d.story_mut(sid).unwrap().insert_table(0, table);
        cells(compose_story(&d, sid, &ComposeOptions::default()).frame(fid).unwrap())
    };
    let cell = |keep: bool| Cell::with_text("Cell", ruled(40.0, keep));
    let limited = |name: &str, keep: bool| match name {
        "exactly 24 pt" => (cell_table(1, 100.0, exactly(24.0), cell(keep)), 400.0),
        "at most 30 pt" => (cell_table(1, 100.0, Row { max_height: 30.0, ..Default::default() }, cell(keep)), 400.0),
        "turned, in a narrow column" => (cell_table(1, 30.0, Row::default(), Cell { rotation: 90.0, ..cell(keep) }), 400.0),
        "in a table in a cell" => {
            let mut outer = Cell::default();
            outer.text.insert_table(0, cell_table(2, 80.0, Row::default(), cell(keep)));
            (cell_table(1, 100.0, exactly(48.0), outer), 400.0)
        }
        _ => (cell_table(1, 100.0, Row::default(), cell(keep)), 40.0),
    };
    for name in ["exactly 24 pt", "at most 30 pt", "turned, in a narrow column", "in a table in a cell", "in a short frame"] {
        for revision in [1, 2] {
            let [off, on] = [false, true].map(|keep| {
                let (table, frame_height) = limited(name, keep);
                compose(revision, table, frame_height)
            });
            assert!(!on.is_empty() && on.iter().all(|c| !c.0 && !c.2.is_empty()), "{name}, revision {revision}: {on:?}");
            for (off, on) in off.iter().zip(&on) {
                assert_eq!((off.1, &off.2), (on.1, &on.2), "{name}, revision {revision}: the text stays");
            }
            let top = on.last().unwrap().3.unwrap();
            assert!(top > -1e-6, "{name}, revision {revision}: the rule is in the cell: {top}");
        }
    }
    let [old, new] = [1, 2].map(|revision| compose(revision, cell_table(1, 100.0, Row::default(), cell(true)), 400.0).remove(0));
    assert!(new.1 > old.1 && new.2[0] > old.2[0] && !new.0, "a growing row makes room: {old:?}, then {new:?}");
}

/// A rule above a footnote doesn't make the footnote taller, which could send the line that refers
/// to it out of the frame.
#[test]
fn keep_in_frame_takes_no_room_for_a_footnote_from_the_text() {
    let compose = |keep: bool| {
        let (mut d, sid, fid) = doc_with("Body", Rect::new(0.0, 0.0, 300.0, 50.0), ParaAttrs::default());
        d.settings.composition_revision = 2;
        d.story_mut(sid).unwrap().insert_note(4, "Note", ruled(40.0, keep)).unwrap();
        let cs = compose_story(&d, sid, &ComposeOptions::default());
        let ft = cs.frame(fid).unwrap();
        let notes: Vec<(f64, f64)> = ft.notes.iter().map(|n| (n.origin.y, n.text.frames[0].lines[0].baseline)).collect();
        let rule = ft.notes.first().map(|n| rects(&n.text.frames[0], DecoRole::RuleAbove)[0].y0);
        ((cs.overset_at, ft.lines.len(), notes), rule)
    };
    let (off, on) = (compose(false), compose(true));
    assert_eq!((on.0.0, on.0.1, on.0.2.len()), (None, 1, 1), "the line and its footnote show");
    assert_eq!(on.0, off.0);
    assert!(on.1 > Some(-1e-6) && on.1 > off.1, "the rule comes down into the footnote: {:?}", on.1);
}

/// Under the current rules a Text width rule is as long as the text it goes with: a paragraph that
/// shows no glyph has none, whatever its indents, and neither has one whose indents take all of the
/// text. An earlier document keeps drawing them.
#[test]
fn a_text_width_rule_without_length_is_not_drawn() {
    let rules = |revision: u32, text: &str, indent: f64| {
        let rule = Some(Rule { on: true, weight: 2.0, column_width: false, left_indent: indent, right_indent: indent, ..Default::default() });
        let ft = set(revision, text, ParaAttrs { rule_above: rule.clone(), rule_below: rule, ..Default::default() }, |_, _, _| {});
        [rects(&ft, DecoRole::RuleAbove).len(), rects(&ft, DecoRole::RuleBelow).len()]
    };
    for (text, indent) in [("", 0.0), ("", 5.0), ("", -5.0), ("\t", 0.0), ("\t", 5.0), ("Word", 100.0)] {
        assert_eq!((rules(1, text, indent), rules(2, text, indent)), ([1, 1], [0, 0]), "{text:?}, indents {indent}");
    }
    assert_eq!(rules(2, "Word", -5.0), [1, 1], "negative indents make a rule longer than its text");
}

/// Align Left Edge sets a drop cap's origin left of the indent, so that its ink starts there: so do
/// a Text width rule and a Text width border.
#[test]
fn a_text_width_rule_starts_at_the_ink_of_a_drop_cap() {
    let para = ParaAttrs {
        left_indent: Some(20.0),
        drop_cap_lines: Some(2),
        drop_cap_chars: Some(1),
        rule_above: Some(Rule { on: true, weight: 2.0, column_width: false, ..Default::default() }),
        shading_on: Some(true),
        shading_width: Some(BoxWidth::Text),
        ..Default::default()
    };
    let ft = set(2, "Drop caps start a story.", para, |_, _, _| {});
    let line = &ft.lines[0];
    let indent = line.x0 + 20.0;
    assert!(line.glyphs[0].x < indent - 0.1, "the cap's origin: {}", line.glyphs[0].x);
    for role in [DecoRole::RuleAbove, DecoRole::Box] {
        let start = rects(&ft, role)[0].x0;
        assert!((start - indent).abs() < 1e-6, "{role:?}: {start}, the indent {indent}");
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
