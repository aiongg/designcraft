//! The composition revision and paragraph rules in an open document.

use designcraft_compose::DecoRole;
use designcraft_doc::{ItemId, StoryId};
use designcraft_engine::Session;
use serde_json::json;

/// Switching an open, composed document to the current rules moves a Text width rule to the text
/// and the text down for Keep In Frame, and refits an auto-size frame around it. Undo puts it all
/// back.
#[test]
fn switching_the_composition_revision_recomposes_the_open_document() {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    s.execute("doc.setCompositionRevision", &json!({"revision": 1, "allowDowngrade": true})).unwrap();
    let f = s.execute("frame.create", &json!({"rect": [72, 72, 300, 400], "content": "text", "text": "Title\nBody"})).unwrap();
    s.execute("text.select", &json!({"story": f["story"], "anchor": 0, "focus": 0})).unwrap();
    let rule = json!({"on": true, "weight": 3, "offset": 40, "columnWidth": false, "keepInFrame": true});
    s.execute("type.para", &json!({"attrs": {"leftIndent": 20, "ruleAbove": rule}})).unwrap();
    s.execute("object.textFrameOptions", &json!({"ids": [f["id"]], "autoSize": "heightOnly", "autoSizeReference": "topLeft"})).unwrap();
    let (id, story) = (ItemId(f["id"].as_u64().unwrap()), StoryId(f["story"].as_u64().unwrap()));
    // The first baseline under the frame's top, where the rule starts, and the frame's height.
    let state = |s: &Session| {
        let doc = &s.doc().unwrap().doc;
        let frame = doc.item(id).unwrap().inner_bounds();
        let cs = s.cache.get(doc, story, None);
        let rule = cs.frames[0].decos.iter().find(|d| d.role == DecoRole::RuleAbove).unwrap().rect;
        [cs.frames[0].lines[0].baseline - frame.y0, rule.x0, frame.height()]
    };
    let old = state(&s);
    s.execute("doc.setCompositionRevision", &json!({"revision": 2})).unwrap();
    let new = state(&s);
    assert!(new.iter().zip(&old).all(|(new, old)| new > old), "baseline, rule start, frame height: {old:?}, then {new:?}");
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(state(&s), old);
}

/// Fit Frame to Content keeps the room Keep In Frame makes for a rule above, whichever way the text
/// is aligned in the frame, so the text stays where it was in it.
#[test]
fn fitting_a_frame_keeps_the_room_for_its_rule_above() {
    let first_baseline = |s: &Session, id: ItemId| {
        let d = &s.doc().unwrap().doc;
        let it = d.item(id).unwrap();
        let cs = designcraft_compose::compose_story(d, it.text_frame().unwrap().story, &Default::default());
        assert!(!cs.is_overset());
        cs.frame(id).unwrap().lines[0].baseline - it.inner_bounds().y0
    };
    for align in ["top", "center", "bottom"] {
        for kept in [false, true] {
            let mut s = Session::new();
            s.execute("file.new", &json!({})).unwrap();
            let f = s.execute("frame.create", &json!({"rect": [72, 72, 372, 400], "content": "text", "text": "Kept rule\nSecond"})).unwrap();
            let id = ItemId(f["id"].as_u64().unwrap());
            s.execute("text.select", &json!({"story": f["story"], "anchor": 0, "focus": 1})).unwrap();
            s.execute("type.para", &json!({"attrs": {"ruleAbove": {"on": true, "weight": 3, "offset": 40, "keepInFrame": kept}}})).unwrap();
            s.execute("object.textFrameOptions", &json!({"ids": [id.0], "verticalJustification": align})).unwrap();
            s.execute("object.fit", &json!({"mode": "fitFrameToContent", "axis": "height", "ids": [id.0]})).unwrap();
            let fitted = s.doc().unwrap().doc.item(id).unwrap().inner_bounds().height();
            assert!(fitted < 100.0, "{align}: {fitted}");
            assert_eq!(first_baseline(&s, id) > 42.9, kept, "{align}, kept {kept}: {}", first_baseline(&s, id));
        }
    }
}
