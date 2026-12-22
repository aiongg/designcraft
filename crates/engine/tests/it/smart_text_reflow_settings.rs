//! Smart Text Reflow is a document's setting: saved with it, with defaults for new documents that
//! are set with no document open, and read from the application preference of earlier builds.
use designcraft_doc::{DocSettings, Item, StoryId};
use designcraft_engine::{Prefs, Session};
use serde_json::{Value, json};

fn reflow(s: &mut Session) -> Value {
    s.execute("document.preferences", &json!({})).unwrap()["smartTextReflow"].clone()
}

fn defaults(s: &mut Session) -> Value {
    s.execute("prefs.documentDefaults", &json!({})).unwrap()["smartTextReflow"].clone()
}

fn factory() -> Value {
    serde_json::to_value(DocSettings::default().smart_text_reflow).unwrap()
}

fn with(changes: Value) -> Value {
    let mut v = factory();
    for (k, c) in changes.as_object().unwrap() {
        v[k] = c.clone();
    }
    v
}

fn reopen(s: &mut Session) {
    let bytes = s.execute("file.serialize", &json!({})).unwrap();
    s.execute("file.openBytes", &json!({"name": "reflow.designcraft", "base64": bytes["base64"]})).unwrap();
}

fn type_pages(s: &mut Session) -> StoryId {
    let sid = s.doc().unwrap().doc.settings.primary_story.unwrap();
    s.execute("text.select", &json!({"story": sid.0, "anchor": 0, "focus": 0})).unwrap();
    s.execute("text.insert", &json!({"text": "Words keep coming and the page fills up quickly with them. ".repeat(250)})).unwrap();
    sid
}

fn pages(s: &Session) -> usize {
    s.doc().unwrap().doc.page_count()
}

#[test]
fn each_document_keeps_its_own_settings() {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    s.execute("file.new", &json!({})).unwrap();
    let changes = json!({"addPagesTo": "endOfDocument", "deleteEmptyPages": false});
    s.execute("document.preferences", &json!({"smartTextReflow": changes})).unwrap();
    let undo = s.doc().unwrap().history.undo.len();
    for bad in [
        json!(null),
        json!(true),
        json!({"enabled": "yes"}),
        json!({"limitToPrimary": null}),
        json!({"nope": true}),
        json!({"enabled": false, "addPagesTo": "x"}),
    ] {
        assert!(s.execute("document.preferences", &json!({"smartTextReflow": bad})).is_err(), "{bad}");
    }
    assert_eq!(s.doc().unwrap().history.undo.len(), undo);
    assert_eq!(reflow(&mut s), with(changes.clone()));
    reopen(&mut s);
    assert_eq!(reflow(&mut s), with(changes), "saved with the document");
    s.execute("file.new", &json!({})).unwrap();
    assert_eq!((reflow(&mut s), defaults(&mut s)), (factory(), factory()), "no other document and no default changed");
}

#[test]
fn defaults_set_with_no_document_are_what_new_documents_start_with() {
    let mut s = Session::new();
    let changes = json!({"enabled": false, "addPagesTo": "endOfSection", "limitToPrimary": false});
    s.execute("prefs.set", &json!({"documentDefaults": {"smartTextReflow": changes}})).unwrap();
    for bad in [json!({"addPagesTo": "x"}), json!({"enabled": 1}), json!({"nope": true}), json!(false)] {
        assert!(s.execute("prefs.set", &json!({"documentDefaults": {"smartTextReflow": bad}})).is_err(), "{bad}");
    }
    assert_eq!(defaults(&mut s), with(changes.clone()));
    for new in [json!({}), json!({"preset": "A4"})] {
        s.execute("file.new", &new).unwrap();
        assert_eq!(reflow(&mut s), with(changes.clone()), "{new}");
    }
    s.execute("file.newSample", &json!({})).unwrap();
    assert_eq!(reflow(&mut s), factory(), "only File › New takes the defaults");
}

/// An earlier build's `smartTextReflow: false` becomes the default for new documents. The
/// `prefs.set` key goes on switching it, or the open document's switch.
#[test]
fn the_application_switch_of_earlier_builds_becomes_a_default() {
    let mut s = Session::new();
    s.prefs = serde_json::from_value::<Prefs>(json!({"smartTextReflow": false, "scaleStrokes": false})).unwrap();
    s.prefs.sanitize();
    assert_eq!(defaults(&mut s), with(json!({"enabled": false})));
    assert!(s.execute("prefs.set", &json!({})).unwrap().get("smartTextReflow").is_none());
    s.execute("prefs.set", &json!({"smartTextReflow": true})).unwrap();
    assert_eq!(defaults(&mut s), factory());
    s.execute("file.new", &json!({})).unwrap();
    s.execute("prefs.set", &json!({"smartTextReflow": false})).unwrap();
    assert_eq!((reflow(&mut s), defaults(&mut s)), (with(json!({"enabled": false})), factory()));
    assert!(s.execute("prefs.set", &json!({"smartTextReflow": "off"})).is_err());
}

#[test]
fn the_switch_stops_reflow_and_turning_it_on_reflows_in_the_same_step() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 2, "primaryTextFrame": true})).unwrap();
    s.execute("document.preferences", &json!({"smartTextReflow": {"enabled": false}})).unwrap();
    // Neither an empty page removed nor one added for the text.
    let sid = type_pages(&mut s);
    assert_eq!(pages(&s), 2);
    s.execute("text.select", &json!({"story": sid.0, "anchor": 0, "focus": 0})).unwrap();
    let undo = s.doc().unwrap().history.undo.len();
    s.execute("document.preferences", &json!({"smartTextReflow": {"enabled": true}})).unwrap();
    assert!(pages(&s) > 2);
    assert_eq!(s.doc().unwrap().history.undo.len(), undo + 1);
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(pages(&s), 2);
    assert_eq!(reflow(&mut s)["enabled"], false);
}

/// A document from before the setting and the parent's primary frame: frames on the pages only.
#[test]
fn a_document_of_an_earlier_build_reflows_and_saves_as_before() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 1, "facingPages": false, "primaryTextFrame": true})).unwrap();
    s.edit(|d, _| {
        let parents: Vec<_> = d.parents[0].items.iter().map(|it| it.id).collect();
        for id in parents {
            d.remove_item(id)?;
        }
        let sp = std::sync::Arc::make_mut(&mut d.spreads[0]);
        sp.pages[0].overridden.clear();
        let frame = sp.items[0].id;
        d.item_mut(frame).unwrap().overrides = None;
        Ok(())
    })
    .unwrap();
    reopen(&mut s);
    let sid = type_pages(&mut s);
    assert!(pages(&s) > 1);
    let d = s.doc().unwrap().doc.clone();
    for f in &d.story(sid).unwrap().frames {
        let it: &Item = d.item(*f).unwrap();
        assert_eq!(it.overrides, None);
        assert_eq!(it.bounds(), d.page(d.page_of_item(*f).unwrap()).unwrap().margin_rect());
        assert!(!serde_json::to_string(it).unwrap().contains("\"primary\""));
    }
    assert!(d.parents.iter().all(|p| p.items.is_empty()));
    assert!(!serde_json::to_string(&d.settings).unwrap().contains("smartTextReflow"));
    d.check().unwrap();
}
