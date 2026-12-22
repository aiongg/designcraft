//! Preview in Paragraph Rules and Paragraph Borders and Shading, and the controls a rule's colour and type turn off.

use super::table_layout_kit as kit;
use super::*;
use designcraft_doc::{ParaAttrs, StoryId};
use egui::accesskit::Role;
use egui_kittest::{Harness, kittest::Queryable as _};

/// The two-paragraph document with the dialog of `command` open, and the story's id.
fn open(command: &str, params: Value) -> (Harness<'static, DesignApp>, StoryId) {
    let (mut app, story) = kit::two_paragraphs();
    app.run(command, params).unwrap();
    (kit::harness(app), StoryId(story))
}

/// The first paragraph's own attributes, as the page shows them now.
fn shown(h: &Harness<'_, DesignApp>, story: StoryId) -> ParaAttrs {
    h.state().session.doc().unwrap().doc.story(story).unwrap().paras[0].para.clone()
}

fn set(h: &mut Harness<'_, DesignApp>, edits: Value) {
    let d = h.state_mut().ui.dialog.as_mut().unwrap();
    d.fields.extend(edits.as_object().unwrap().clone());
    kit::steps(h, 3);
}

/// Ticks `switches`, then Preview, and checks that the page shows the edits with no undo step until `button`; the paragraph
/// as it was, and as the page showed it.
fn previewed(h: &mut Harness<'_, DesignApp>, story: StoryId, edit: fn(&mut Harness<'_, DesignApp>), button: &str) -> (ParaAttrs, ParaAttrs) {
    let (before, steps) = (shown(h, story), kit::undo_steps(h));
    kit::click(h, &[Role::CheckBox], "Preview", 0);
    assert!(h.state().session.doc().unwrap().interaction.is_none(), "nothing is edited yet");
    edit(h);
    let on_page = shown(h, story);
    assert_ne!(on_page, before, "the page shows the edits");
    assert_eq!(kit::undo_steps(h), steps, "a preview is no undo step");
    kit::click(h, &[Role::Button], button, 0);
    assert!(h.state().ui.dialog.is_none() && h.state().session.doc().unwrap().interaction.is_none());
    assert_eq!(kit::undo_steps(h), steps + usize::from(button == "OK"));
    (before, on_page)
}

/// Cancel leaves nothing of a preview behind; OK keeps what it showed in one undo step.
#[test]
fn previews_go_with_cancel_and_become_one_step_with_ok() {
    let rule: fn(&mut Harness<'_, DesignApp>) = |h| {
        kit::click(h, &[Role::CheckBox], "Rule On", 0);
        kit::type_and_commit(h, "Weight:", 0, "4");
    };
    // The preview goes on across the two tabs.
    let boxes: fn(&mut Harness<'_, DesignApp>) = |h| {
        kit::click(h, &[Role::CheckBox], "Border", 0);
        kit::click(h, &[Role::RadioButton, Role::Button, Role::Tab], "Shading", 0);
        kit::click(h, &[Role::CheckBox], "Shading", 0);
    };
    for (command, params, edit) in
        [("app.paragraphRulesDialog", json!({"rule": "ruleBelow"}), rule), ("app.paragraphBordersDialog", json!({}), boxes)]
    {
        let (mut h, story) = open(command, params.clone());
        let (before, _) = previewed(&mut h, story, edit, "Cancel");
        assert_eq!(shown(&h, story), before, "{command}: Cancel");
        h.state_mut().run(command, params).unwrap();
        kit::steps(&mut h, 3);
        let (before, on_page) = previewed(&mut h, story, edit, "OK");
        assert_eq!(shown(&h, story), on_page, "{command}: OK");
        h.state_mut().run("edit.undo", json!({})).unwrap();
        assert_eq!(shown(&h, story), before, "{command}: Undo");
    }
}

/// A dialog opened over one that shows a preview ends the preview, and shows the document's own values. So does a command
/// that opens its dialog without saying so in its label (closing an unsaved document).
#[test]
fn a_dialog_opened_over_a_preview_ends_it() {
    let previews = [
        ("app.paragraphRulesDialog", json!({"preview": true, "ruleAbove.on": true, "ruleAbove.weight": 4})),
        ("app.hyphenationDialog", json!({"preview": true, "hyphMinWord": 9})),
    ];
    for (first, edits) in previews {
        for (then, dialog) in [
            ("app.paragraphRulesDialog", "paragraphRules"),
            ("app.paragraphBordersDialog", "paragraphLocal"),
            ("app.hyphenationDialog", "hyphenation"),
            ("file.close", "closeDocument"),
        ] {
            let (mut h, story) = open(first, json!({}));
            let (before, steps) = (shown(&h, story), kit::undo_steps(&h));
            let clean = kit::draft(&h).fields["current"].clone();
            set(&mut h, edits.clone());
            assert_ne!(shown(&h, story), before, "{first}: the page shows the edits");
            crate::menus::activate(h.state_mut(), then, &Value::Null);
            let d = kit::draft(&h);
            assert_eq!(d.id, dialog);
            assert!(first != then || d.fields["current"] == clean, "{then} over a preview shows the document's values: {:?}", d.fields["current"]);
            kit::steps(&mut h, 3);
            assert!(h.state().session.doc().unwrap().interaction.is_none(), "{then} over {first}: no preview is left open");
            assert_eq!((shown(&h, story), kit::undo_steps(&h)), (before, steps), "{then} over {first}");
        }
    }
}

/// The sections that share the Borders and Shading dialog have no preview.
#[test]
fn keep_options_offer_no_preview() {
    let (h, _) = open("app.keepOptionsDialog", json!({}));
    assert!(h.query_by_label("Preview").is_none());
}

/// A refused value shows no preview and its reason, OK keeps the dialog open for it, and a correct value shows again.
#[test]
fn a_refused_rule_keeps_the_dialog_open_with_the_reason() {
    let (mut h, story) = open("app.paragraphRulesDialog", json!({"rule": "ruleBelow"}));
    let before = shown(&h, story);
    kit::click(&mut h, &[Role::CheckBox], "Preview", 0);
    set(&mut h, json!({"ruleBelow.on": true, "ruleBelow.weight": 1001}));
    assert_eq!(shown(&h, story), before);
    let reason = kit::draft(&h).s("status");
    assert!(reason.contains("weight") && kit::shows(&h, &reason), "{reason}");
    let steps = kit::undo_steps(&h);
    kit::click(&mut h, &[Role::Button], "OK", 0);
    assert_eq!((kit::draft(&h).s("status").contains("weight"), kit::undo_steps(&h)), (true, steps));
    set(&mut h, json!({"ruleBelow.weight": 4}));
    assert_ne!(shown(&h, story), before);
    assert_eq!(kit::draft(&h).s("status"), "");
}

/// Overprint Gap waits for a type with gaps and a gap colour; Tint is off for a colour that has none, and the saved tint
/// stays.
#[test]
fn a_rules_type_and_colours_enable_overprint_gap_and_tint() {
    let (mut h, _) = open("app.paragraphRulesDialog", json!({"rule": "ruleBelow"}));
    let gap_off = |h: &Harness<'_, DesignApp>| kit::disabled(h, &[Role::CheckBox], "Overprint Gap", 0);
    let tint_off = |h: &Harness<'_, DesignApp>| kit::disabled(h, &[Role::SpinButton], "Tint:", 0);
    set(&mut h, json!({"ruleBelow.on": true, "ruleBelow.gapColor": "[Black]"}));
    assert!(gap_off(&h), "a solid rule has no gaps");
    set(&mut h, json!({"ruleBelow.type": {"kind": "dashed", "pattern": [12.0, 4.0]}}));
    assert!(!gap_off(&h));
    set(&mut h, json!({"ruleBelow.gapColor": "[None]"}));
    assert!(gap_off(&h), "nothing is painted in the gaps");
    set(&mut h, json!({"ruleBelow.color": "[Black]", "ruleBelow.tint": 0.5}));
    assert!(!tint_off(&h));
    for color in [designcraft_doc::TEXT_COLOR, "[None]", "[Paper]", "[Registration]"] {
        set(&mut h, json!({"ruleBelow.color": color}));
        assert!(tint_off(&h), "{color}");
    }
    assert_eq!(kit::draft(&h).fields["ruleBelow.tint"], json!(0.5));
    // A document of an earlier release draws the tint of [Paper] and [Registration] rules as it did.
    h.state_mut().run("doc.setCompositionRevision", json!({"revision": 1, "allowDowngrade": true})).unwrap();
    for (color, off) in [(designcraft_doc::TEXT_COLOR, true), ("[None]", true), ("[Paper]", false), ("[Registration]", false)] {
        set(&mut h, json!({"ruleBelow.color": color}));
        assert_eq!(tint_off(&h), off, "{color} at revision 1");
    }
}
