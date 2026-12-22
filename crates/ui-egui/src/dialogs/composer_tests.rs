//! The Composer list of the Justification dialog.

use super::table_layout_kit as kit;
use super::*;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

/// Under a Japanese composer the list has the hint as its description. Choosing one edits the composer alone, and going
/// back to the paragraph's own leaves nothing to apply, so OK adds no undo step.
#[test]
fn the_justification_dialog_explains_the_japanese_composers() {
    let (mut app, _) = kit::two_paragraphs();
    app.session.prefs.cjk_features = Some(true);
    app.run("type.para", json!({"attrs": {"composer": "paragraph", "worldReady": false}})).unwrap();
    app.run("app.justificationDialog", json!({})).unwrap();
    let mut h = kit::harness(app);
    let edits = |h: &Harness<'_, DesignApp>| {
        let fields = &kit::draft(h).fields;
        ["composer", "worldReady"].map(|key| fields.get(key).cloned().unwrap_or(Value::Null))
    };
    let explained = |h: &Harness<'_, DesignApp>| {
        let list = h.query_all_by_role_and_label(Role::ComboBox, "Composer:").next().expect("the Composer list");
        list.accesskit_node().description().is_some_and(|d| d.contains(text_forms::JAPANESE_COMPOSER_HINT))
    };
    let undo = kit::undo_steps(&h);
    assert!(!explained(&h));
    kit::pick(&mut h, "Composer:", "World-Ready Single-line Composer");
    assert_eq!(edits(&h), [json!("singleLine"), json!(true)]);
    kit::pick(&mut h, "Composer:", "Japanese Paragraph Composer");
    assert_eq!(edits(&h), [json!("japanese"), Value::Null]);
    assert!(explained(&h));
    kit::pick(&mut h, "Composer:", "Paragraph Composer");
    assert_eq!(edits(&h), [Value::Null, Value::Null]);
    assert!(!explained(&h));
    kit::click(&mut h, &[Role::Button], "OK", 0);
    assert_eq!(kit::undo_steps(&h), undo);
}
