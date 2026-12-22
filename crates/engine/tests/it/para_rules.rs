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
