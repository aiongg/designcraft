//! Layout › Layout Adjustment…: the document's rules for how objects and ruler guides follow a change of the page. The
//! form edits a draft; OK runs `layout.adjustment` once with all of them, as one undo step.

use craft_ui_widgets::contract::{Props as _, ShowContainer as _};
use craft_ui_widgets::form::Field;
use craft_ui_widgets::layout_components::Stack;
use craft_ui_widgets::runtime::focus::{self, FocusTarget, Initial};
use designcraft_doc::LayoutAdjustment;
use egui::Ui;
use serde_json::{Value, json};

use super::Dialog;
use super::frame_forms::{check, message};
use super::framework::Form;
use super::layout_forms::checked_measure_field;
use crate::DesignApp;

/// The Layout Adjustment dialog's id.
pub(crate) const ID: &str = "layoutAdjustment";
/// Layout › Layout Adjustment…. The focus starts at the top, on Enable Layout Adjustment.
pub(crate) const FORM: Form = Form::new(form).initial_focus(Initial::First);

const SNAP_ZONE: &str = "snapZone";
/// Set while the Snap Zone field still has to take the keyboard after a refusal.
const FOCUS_SNAP_ZONE: &str = "_focusSnapZone";
const SNAP_ZONE_RANGE: &str = "Snap Zone takes a measure from 0 to 72 pt, such as 3 pt or 1 mm.";
const HINT: &str = "Takes effect when page size, orientation, margins or columns change, or a new parent is applied.";

/// Opens the dialog on the active document's rules.
pub(crate) fn open(app: &mut DesignApp) {
    super::end_open_dialog_preview(app);
    if app.session.active().is_none() {
        return;
    }
    let d = dialog(app, Value::Null);
    super::replace_dialog(app, d);
}

/// The dialog on the active document's rules, with the fields `given` (an object) over them.
pub(crate) fn dialog(app: &DesignApp, given: Value) -> Dialog {
    let rules = stored(app);
    let mut d = Dialog::new(ID, json!(rules));
    d.unit = super::doc_unit(app);
    d.set_measure(SNAP_ZONE, rules.snap_zone);
    d.fields.insert("uid".into(), json!(app.session.active().map(|doc| doc.identity_epoch)));
    if let Value::Object(given) = given {
        d.fields.extend(given);
    }
    d
}

/// The active document's rules, the snap zone as an adjustment reads it.
fn stored(app: &DesignApp) -> LayoutAdjustment {
    in_range(app.session.active().map(|doc| doc.doc.settings.layout_adjustment).unwrap_or_default())
}

fn in_range(rules: LayoutAdjustment) -> LayoutAdjustment {
    LayoutAdjustment { snap_zone: rules.zone(), ..rules }
}

/// The rules the draft holds; `None` when Snap Zone is not a measure or is negative.
fn drafted(d: &Dialog) -> Option<LayoutAdjustment> {
    let snap_zone = d.m(SNAP_ZONE).filter(|points| points.is_finite() && *points >= 0.0)?;
    Some(LayoutAdjustment {
        enabled: d.b("enabled"),
        snap_zone,
        allow_resize: d.b("allowResize"),
        allow_guides_move: d.b("allowGuidesMove"),
        ignore_guide_alignments: d.b("ignoreGuideAlignments"),
        ignore_locks: d.b("ignoreLocks"),
    })
}

/// OK. A refusal keeps the dialog open with its reason shown and announced; for Snap Zone the field takes the focus.
pub(crate) fn confirm(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    let opened_on = d.fields.get("uid").and_then(Value::as_u64);
    let result = if opened_on.is_some() && opened_on != app.session.active().map(|doc| doc.identity_epoch) {
        Err("The document the dialog opened on is no longer the active one".to_owned())
    } else if let Some(rules) = drafted(&d) {
        // Unchanged rules are read, not set: no undo step.
        let params = if in_range(rules) == stored(app) { json!({}) } else { json!(rules) };
        app.run("layout.adjustment", params)
    } else {
        d.fields.insert(FOCUS_SNAP_ZONE.into(), json!(true));
        Err(SNAP_ZONE_RANGE.to_owned())
    };
    if let Err(e) = &result {
        d.fields.insert("status".into(), json!(e));
        d.announce_status = true;
        app.ui.dialog = Some(d);
    }
    result
}

fn form(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    let tr = |s: &str| crate::i18n::tr(&lang, s).to_string();
    let status = d.s("status");
    let refused = if status == SNAP_ZONE_RANGE { tr(&status) } else { String::new() };
    let (text, points) = (d.s(SNAP_ZONE), d.m(SNAP_ZONE));
    Stack::new().id_salt("layout_adjustment").fill_width().show(ui, |ui, _| {
        check(ui, d, "enabled", &tr("Enable Layout Adjustment"), true);
        let label = tr("Snap Zone:");
        Field::new(label.clone()).id_salt("layout_adjustment_snap_zone").show(ui, |ui, _| {
            let field = checked_measure_field(ui, d, SNAP_ZONE, &label, &refused);
            // A measuring run moves no focus, so the request stays until a run takes it.
            if d.b(FOCUS_SNAP_ZONE) && field.is_some_and(|id| focus::request(ui.ctx(), FocusTarget::Id(id))) {
                d.fields.remove(FOCUS_SNAP_ZONE);
            }
        });
        for (key, caption) in [
            ("allowResize", "Allow Graphics and Groups to Resize"),
            ("allowGuidesMove", "Allow Ruler Guides to Move"),
            ("ignoreGuideAlignments", "Ignore Ruler Guide Alignments"),
            ("ignoreLocks", "Ignore Object and Layer Locks"),
        ] {
            check(ui, d, key, &tr(caption), true);
        }
        message(ui, &tr(HINT));
        if !status.is_empty() && refused.is_empty() {
            message(ui, &tr(&status));
        }
    });
    // Another measure withdraws the refusal; leaving the field only rewrites the same one ("-2" as "-2p0").
    let now = d.m(SNAP_ZONE);
    if !refused.is_empty() && d.s(SNAP_ZONE) != text && (now.is_none() || now != points) {
        d.fields.remove("status");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::table_layout_kit as kit;
    use super::*;
    use egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    const BUTTON: &[Role] = &[Role::Button];
    const CHECK: &[Role] = &[Role::CheckBox];

    fn opened() -> Harness<'static, DesignApp> {
        let mut app = kit::app(1, false);
        kit::open(&mut app, "layout.adjustment");
        kit::harness(app)
    }

    fn rules(h: &Harness<'_, DesignApp>) -> LayoutAdjustment {
        h.state().session.doc().unwrap().doc.settings.layout_adjustment
    }

    /// Guards OK on Layout Adjustment: nothing is set before it, it sets every rule in one undo step, the dialog opens
    /// on them again, and an OK that changes nothing makes no undo step.
    #[test]
    fn ok_saves_the_rules_in_one_undo_step_and_the_dialog_opens_on_them() {
        let mut h = opened();
        let undo = kit::undo_steps(&h);
        kit::click(&mut h, CHECK, "Enable Layout Adjustment", 0);
        kit::type_and_commit(&mut h, "Snap Zone:", 0, "6 pt");
        kit::click(&mut h, CHECK, "Allow Graphics and Groups to Resize", 0);
        kit::click(&mut h, CHECK, "Ignore Ruler Guide Alignments", 0);
        assert_eq!(rules(&h), LayoutAdjustment::default(), "nothing is set before OK");
        kit::click(&mut h, BUTTON, "OK", 0);
        assert!(h.state().ui.dialog.is_none());
        let want = LayoutAdjustment { enabled: true, snap_zone: 6.0, allow_resize: false, ignore_guide_alignments: true, ..Default::default() };
        assert_eq!(rules(&h), want);
        assert_eq!(kit::undo_steps(&h), undo + 1, "one OK is one undo step");

        kit::reopen(&mut h, "layout.adjustment");
        assert_eq!(drafted(kit::draft(&h)), Some(want));
        kit::click(&mut h, BUTTON, "OK", 0);
        assert!(h.state().ui.dialog.is_none());
        assert_eq!(kit::undo_steps(&h), undo + 1, "nothing changed");
        h.state_mut().run("edit.undo", json!({})).unwrap();
        assert_eq!(rules(&h), LayoutAdjustment::default());
    }

    /// Guards the refusal of a Snap Zone that is no measure or is negative: the dialog stays open with the reason, the
    /// field has the keyboard and the document is untouched. A measure past the widest zone is taken as the widest.
    #[test]
    fn a_snap_zone_that_cannot_be_used_keeps_the_dialog_open_and_takes_the_focus() {
        let mut h = opened();
        let before = h.state().session.doc().unwrap().doc.clone();
        for typed in ["abc", "-2"] {
            kit::type_into(&mut h, "Snap Zone:", 0, typed);
            assert!(kit::draft(&h).s("status").is_empty(), "{typed}: typing withdraws the last refusal");
            kit::click(&mut h, BUTTON, "OK", 0);
            assert!(h.state().ui.dialog.is_some(), "{typed}: the dialog stays open to be corrected");
            assert!(kit::shows(&h, SNAP_ZONE_RANGE), "{typed}: the reason shows");
            assert!(h.get_by_role_and_label(Role::TextInput, "Snap Zone:").is_focused(), "{typed}: the field takes the focus");
            assert_eq!(h.state().session.doc().unwrap().doc, before, "{typed}");
        }
        kit::type_into(&mut h, "Snap Zone:", 0, "100 pt");
        kit::click(&mut h, BUTTON, "OK", 0);
        assert!(h.state().ui.dialog.is_none());
        assert_eq!(rules(&h).snap_zone, LayoutAdjustment::MAX_SNAP_ZONE);
    }
}
