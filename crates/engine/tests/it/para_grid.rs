//! Type › Align to Grid, what is reported where no baseline grid reaches the text, and the list of
//! substituted glyphs.

use designcraft_doc::{CellAddr, GridAlign, ItemId, Selection, StoryId, TextSel};
use designcraft_engine::Session;
use designcraft_geom::Affine;
use serde_json::{Value, json};

/// A document with `text` in a frame, and the frame's id and story.
fn session(text: &str) -> (Session, ItemId, StoryId) {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    let f = s.execute("frame.create", &json!({"rect": [72, 72, 400, 500], "content": "text", "text": text})).unwrap();
    (s, ItemId(f["id"].as_u64().unwrap()), StoryId(f["story"].as_u64().unwrap()))
}

fn select(s: &mut Session, story: StoryId, anchor: usize, focus: usize) {
    s.execute("text.select", &json!({"story": story.0, "anchor": anchor, "focus": focus})).unwrap();
}

/// Aligned throughout turns off, First Line Only included; anything else turns on. Each change is
/// one undo step, and asking for what the paragraphs already have is none.
#[test]
fn align_to_grid_toggles_the_selected_paragraphs() {
    use GridAlign::{AllLines, FirstLineOnly, None as Off};
    let (mut s, id, story) = session("One\nTwo");
    let aligns = |s: &Session| {
        let d = &s.doc().unwrap().doc;
        d.story(story).unwrap().paras.iter().map(|p| d.styles.resolve_para(p).0.grid_align).collect::<Vec<_>>()
    };
    let steps = |s: &Session| s.doc().unwrap().history.undo.len();
    select(&mut s, story, 5, 5);
    s.execute("type.para", &json!({"attrs": {"gridAlign": "firstLineOnly"}})).unwrap();
    select(&mut s, story, 0, 0);
    let before = steps(&s);
    assert_eq!(s.execute("type.toggleGridAlign", &json!({})).unwrap(), json!({"aligned": true, "paragraphs": 1}));
    assert_eq!(aligns(&s), [AllLines, FirstLineOnly]);
    s.execute("type.toggleGridAlign", &json!({})).unwrap();
    assert_eq!(aligns(&s), [Off, FirstLineOnly]);
    // Both paragraphs, through the selected frame.
    s.execute("selection.set", &json!({"ids": [id.0]})).unwrap();
    assert_eq!(s.execute("type.toggleGridAlign", &json!({})).unwrap()["paragraphs"], 2);
    assert_eq!(aligns(&s), [AllLines; 2]);
    assert_eq!(steps(&s), before + 3);
    s.execute("type.toggleGridAlign", &json!({"on": true})).unwrap();
    assert_eq!(steps(&s), before + 3);
    select(&mut s, story, 5, 5);
    s.execute("type.para", &json!({"attrs": {"gridAlign": "firstLineOnly"}})).unwrap();
    s.execute("selection.set", &json!({"ids": [id.0]})).unwrap();
    s.execute("type.toggleGridAlign", &json!({})).unwrap();
    assert_eq!(aligns(&s), [Off; 2], "first line only is aligned too");
    s.execute("selection.set", &json!({"ids": []})).unwrap();
    let before = steps(&s);
    assert!(s.execute("type.toggleGridAlign", &json!({})).is_err());
    assert_eq!((aligns(&s), steps(&s)), (vec![Off; 2], before));
}

/// The commands that align to the grid say which paragraphs it doesn't reach: those in cells,
/// footnotes, vertical text and turned frames. A frame turned by 180° is one of them only under
/// the first composition rules, and a turned frame with a grid of its own is not.
#[test]
fn grid_commands_report_the_paragraphs_no_grid_reaches() {
    let (mut s, id, story) = session("One\nTwo\nThree");
    let refused = |r: &Value| r["notApplied"].clone();
    let align = json!({"attrs": {"gridAlign": "allLines"}});
    select(&mut s, story, 0, 5);
    assert_eq!(refused(&s.execute("type.para", &align).unwrap()), Value::Null);

    let turn = |s: &mut Session, degrees: f64| {
        s.edit(|d, _| {
            d.item_mut(id).unwrap().xf = Affine::rotate_about(degrees.to_radians(), (300.0, 300.0));
            Ok(())
        })
        .unwrap();
    };
    let rotated = json!([{"reason": "frame is rotated", "count": 2}]);
    for (degrees, revision, want) in [(90.0, 2, &rotated), (1.75, 2, &rotated), (180.0, 1, &rotated), (180.0, 2, &Value::Null)] {
        turn(&mut s, degrees);
        s.execute("doc.setCompositionRevision", &json!({"revision": revision, "allowDowngrade": true})).unwrap();
        for (command, params) in
            [("type.para", &align), ("type.toggleGridAlign", &json!({"on": true})), ("type.gridSettings", &json!({"alignment": "emCenter"}))]
        {
            assert_eq!(refused(&s.execute(command, params).unwrap()), *want, "{command}, {degrees}°, revision {revision}");
        }
    }
    turn(&mut s, 90.0);
    let none = s.execute("type.para", &json!({"attrs": {"gridAlign": "none"}})).unwrap();
    assert_eq!(refused(&none), Value::Null, "nothing asks for the grid");
    s.edit(|d, _| {
        let grid = designcraft_doc::FrameBaselineGrid {
            relative_to: designcraft_doc::FrameGridRelative::TopOfFrame,
            ..designcraft_doc::FrameBaselineGrid::new(0.0, 12.0)
        };
        d.item_mut(id).unwrap().text_frame_mut().unwrap().options.baseline_grid = Some(grid);
        Ok(())
    })
    .unwrap();
    assert_eq!(refused(&s.execute("type.para", &align).unwrap()), Value::Null, "the frame's own grid turns with it");
    s.execute("type.storyDirection", &json!({"vertical": true})).unwrap();
    assert_eq!(refused(&s.execute("type.para", &align).unwrap()), json!([{"reason": "vertical text", "count": 2}]));

    let (mut s, _, story) = session("One\nTwo");
    select(&mut s, story, 3, 3);
    s.execute("footnote.insert", &json!({"text": "Note"})).unwrap();
    assert_eq!(refused(&s.execute("type.para", &align).unwrap()), json!([{"reason": "footnote", "count": 1}]));
    let end = s.doc().unwrap().doc.story(story).unwrap().len();
    select(&mut s, story, end, end);
    let table = s.execute("table.insert", &json!({"rows": 1, "cols": 1})).unwrap()["table"].as_u64().unwrap();
    s.doc_mut().unwrap().selection = Selection::text(TextSel { cell: Some(CellAddr { table, row: 0, col: 0 }), ..TextSel::caret(story, 0) });
    assert_eq!(refused(&s.execute("type.toggleGridAlign", &json!({})).unwrap()), json!([{"reason": "table cell", "count": 1}]));
}

/// The list names each stretch a fallback font draws, with the font that lacks it, in the text and
/// in the cells in it, and only the selected stretch of a selection.
#[test]
fn substituted_glyphs_are_listed_by_stretch() {
    let helper = designcraft_fonts::testing::font_with("DC Test Listed Glyph Helper", &['語', '\u{6587}']).unwrap();
    designcraft_fonts::FontDb::global().add_font(helper);
    let (mut s, _, story) = session("a語語b文");
    s.execute("document.preferences", &json!({"glyphFallback": true})).unwrap();
    select(&mut s, story, 0, 0);
    let table = s.execute("table.insert", &json!({"rows": 1, "cols": 1})).unwrap()["table"].as_u64().unwrap();
    let cell = json!({"table": table, "row": 0, "col": 0});
    s.execute("story.replaceRange", &json!({"story": story.0, "cell": cell, "start": 0, "end": 0, "text": "c語"})).unwrap();
    let text = s.doc().unwrap().doc.story(story).unwrap().text.clone();
    let runs = |s: &mut Session, p: Value| {
        let r = s.execute("text.substitutedGlyphs", &p).unwrap();
        let runs = r["runs"].as_array().unwrap().iter().map(|r| {
            assert!(r["font"].is_string() && r["font"] != r["fallbackFont"], "{r}");
            (r.get("cell").cloned(), r["start"].as_u64().unwrap() as usize..r["end"].as_u64().unwrap() as usize)
        });
        runs.collect::<Vec<_>>()
    };
    let at = |part: &str| text.find(part).map(|i| i..i + part.len()).unwrap();
    let all = runs(&mut s, json!({"story": story.0}));
    assert_eq!(all, [(None, at("語語")), (None, at("文")), (Some(cell), 1..4)]);
    select(&mut s, story, at("b文").start, at("b文").end);
    assert_eq!(runs(&mut s, json!({})), [(None, at("文"))]);
    assert!(s.execute("text.substitutedGlyphs", &json!({"story": 999_999})).is_err());
}
