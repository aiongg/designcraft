//! Smart Text Reflow settings a file holds wrongly don't keep it from opening.
use designcraft_doc::build::NewDocument;
use designcraft_doc::{AddPagesTo, Document, SmartTextReflow};
use serde_json::{Value, json};

#[test]
fn a_bad_smart_text_reflow_value_loses_only_itself() {
    let new = Document::new(&NewDocument::default());
    let read = |stored: Value| {
        let mut v = serde_json::to_value(&new).unwrap();
        v["settings"]["smartTextReflow"] = stored;
        crate::load(&serde_json::to_vec(&v).unwrap()).unwrap().settings.smart_text_reflow
    };
    let factory = SmartTextReflow::default();
    for whole in [json!(null), json!(false), json!("off"), json!(3), json!([false])] {
        assert_eq!(read(whole.clone()), factory, "{whole}");
    }
    // A bad field beside good ones that differ from the defaults.
    let good = SmartTextReflow { enabled: false, add_pages_to: AddPagesTo::EndOfSection, delete_empty_pages: false, ..factory };
    let stored =
        |limit: Value| json!({"enabled": false, "addPagesTo": "endOfSection", "deleteEmptyPages": false, "limitToPrimary": limit, "later": 1});
    assert_eq!(read(stored(json!(false))), SmartTextReflow { limit_to_primary: false, ..good });
    for bad in [json!(null), json!("no"), json!(0), json!({})] {
        assert_eq!(read(stored(bad.clone())), good, "{bad}");
    }
    // A place to add pages that a later version knows.
    for place in [json!("endOfBook"), json!(null), json!(2), json!({"endOfStory": 1})] {
        assert_eq!(read(json!({"enabled": false, "addPagesTo": place})), SmartTextReflow { enabled: false, ..factory }, "{place}");
    }
}
