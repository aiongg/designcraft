//! The Print dialog, driven as a user drives it.

use super::super::table_layout_kit as kit;
use crate::DesignApp;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use serde_json::{Value, json};

const BUTTON: &[Role] = &[Role::Button];
const CHECK: &[Role] = &[Role::CheckBox];
const RADIO: &[Role] = &[Role::RadioButton];

/// Regression: Print keeps the printer, copies, page range, sequence, scaling, marks, bleed and output flags in the
/// draft, forwards them to `file.print`, and shows why a print failed.
#[test]
fn print_edits_the_draft_and_shows_a_refusal() {
    let mut app = kit::app(4, false);
    crate::dialogs::open_print(&mut app);
    let mut h = kit::harness(app);
    let _ = h.get_by_role_and_label(Role::Dialog, "Print");
    kit::type_and_commit(&mut h, "Copies", 0, "2");
    kit::click(&mut h, CHECK, "Grayscale", 0);
    kit::pick(&mut h, "Two-sided", "Short edge");
    kit::click(&mut h, RADIO, "Range:", 0);
    kit::type_and_commit(&mut h, "Pages:", 0, "1-3");
    kit::pick(&mut h, "Sequence:", "Odd Pages");
    kit::click(&mut h, CHECK, "Reverse Order", 0);
    kit::pick(&mut h, "Scaling:", "Actual Size");
    kit::click(&mut h, CHECK, "Include document bleed", 0);
    kit::click(&mut h, CHECK, "Crop Marks", 0);
    kit::click(&mut h, CHECK, "Page Information", 0);
    kit::type_and_commit(&mut h, "Weight:", 0, "0.5 pt");
    kit::type_and_commit(&mut h, "Offset:", 0, "8 pt");
    kit::pick(&mut h, "Standard:", "PDF/X-4");
    kit::pick(&mut h, "Transparency Flattener:", "Medium Resolution");
    kit::click(&mut h, CHECK, "Compress images", 0);

    let d = kit::draft(&h);
    assert_eq!(
        (d.s("copies"), d.s("range"), d.s("pages"), d.s("sequence"), d.b("reverseOrder"), d.s("scaling")),
        ("2".to_owned(), "range".to_owned(), "1-3".to_owned(), "odd".to_owned(), true, "exact".to_owned())
    );
    assert_eq!(d.s("duplex"), "shortEdge");
    assert!(d.b("grayscale"));
    assert_eq!(
        (d.b("bleed"), d.b("marksCrop"), d.b("marksBleed"), d.b("marksPageInfo"), d.s("standard"), d.s("flatten"), d.b("compressImages")),
        (true, true, false, true, "x4".to_owned(), "medium".to_owned(), true)
    );

    let params = crate::dialogs::print_params(d);
    assert_eq!(params["sequence"], "odd");
    assert_eq!(params["reverseOrder"], true);
    assert_eq!(params["scaling"], "exact");
    assert_eq!(params["duplex"], "shortEdge");
    assert_eq!(params["grayscale"], true);
    assert_eq!(params["marks"], json!({"crop": true, "bleed": false, "pageInfo": true, "weight": 0.5, "offset": 8.0}));
    assert_eq!(params["bleed"], true);
    assert_eq!(params["standard"], "x4");
    assert_eq!(params["flatten"], "medium");
    assert_eq!(params["compressImages"], true);

    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut dry_params = params;
        dry_params["dryRun"] = json!(true);
        let res = h.state_mut().session.execute("file.print", &dry_params).unwrap();
        assert_eq!(res["pages"], 2, "odd pages in 1-3 are pages 1 and 3");
        assert!(res["bytes"].as_u64().unwrap() > 500);
        let command: Vec<&str> = res["command"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert!(
            command.contains(&"fit-to-page=false") || command.contains(&"scaling=exact"),
            "Actual Size scaling must reach craft-print: {command:?}"
        );
        assert!(command.iter().any(|c| c.ends_with("two-sided-short-edge")), "the Two-sided choice must reach craft-print: {command:?}");
    }
    h.state_mut().ui.dialog.as_mut().unwrap().fields.insert("status".into(), json!("No printer is available"));
    kit::steps(&mut h, 3);
    let _ = h.get_by_label("No printer is available");
    kit::click(&mut h, BUTTON, "Cancel", 0);
    assert!(h.state().ui.dialog.is_none());
}

/// Regression: legacy `marks: true` still works on untouched automation drafts, and once shown
/// in the Print dialog it expands into the individual checkboxes so unchecking them sticks.
#[test]
fn print_legacy_marks_normalizes_in_ui_and_keeps_untouched_fallback() {
    let mut app = kit::app(1, false);
    crate::dialogs::open_print(&mut app);
    app.ui.dialog.as_mut().unwrap().fields.insert("marks".into(), json!(true));
    assert_eq!(
        crate::dialogs::print_params(app.ui.dialog.as_ref().unwrap())["marks"],
        json!({"crop": true, "bleed": true, "pageInfo": true, "weight": 0.25, "offset": 6.0})
    );

    let mut h = kit::harness(app);
    let _ = h.get_by_role_and_label(Role::Dialog, "Print");
    let d = kit::draft(&h);
    assert_eq!((d.b("marksCrop"), d.b("marksBleed"), d.b("marksPageInfo"), d.b("marks")), (true, true, true, false));

    kit::click(&mut h, CHECK, "Crop Marks", 0);
    kit::click(&mut h, CHECK, "Bleed Marks", 0);
    kit::click(&mut h, CHECK, "Page Information", 0);
    let marks = crate::dialogs::print_params(kit::draft(&h))["marks"].clone();
    assert_eq!(marks["crop"], false);
    assert_eq!(marks["bleed"], false);
    assert_eq!(marks["pageInfo"], false);
}

/// A draft's boolean or number reaches `file.print` as it is, and null or empty choices take the defaults.
#[test]
fn print_params_pass_non_string_choices_through() {
    let mut app = kit::app(1, false);
    crate::dialogs::open_print(&mut app);
    let d = app.ui.dialog.as_mut().unwrap();
    d.fields.insert("flatten".into(), json!(150));
    d.fields.insert("standard".into(), Value::Null);
    d.fields.insert("sequence".into(), json!(""));
    let params = crate::dialogs::print_params(app.ui.dialog.as_ref().unwrap());
    assert_eq!((&params["flatten"], &params["standard"], &params["sequence"]), (&json!(150), &json!("none"), &json!("all")));
    app.ui.dialog.as_mut().unwrap().fields.insert("flatten".into(), json!(false));
    assert_eq!(crate::dialogs::print_params(app.ui.dialog.as_ref().unwrap())["flatten"], json!(false));
}

/// Mark weight or offset text that is no measure keeps the Print dialog open with the reason.
#[test]
fn print_refuses_a_mark_weight_that_is_not_a_measure() {
    let mut app = kit::app(1, false);
    crate::dialogs::open_print(&mut app);
    let d = app.ui.dialog.as_mut().unwrap();
    d.fields.insert("marksCrop".into(), json!(true));
    d.fields.insert("marksWeight".into(), json!("abc"));
    assert!(crate::dialogs::confirm(&mut app).is_err());
    let d = app.ui.dialog.as_ref().expect("the dialog stays open");
    assert!(!d.s("status").is_empty());
}

/// Clicks the control named `label` of `role` and collects all live-region announcements emitted during the click
/// and its settle frames.
fn click_announcements(h: &mut egui_kittest::Harness<'_, DesignApp>, role: Role, label: &str) -> Vec<String> {
    let _ = craft_ui::runtime::frame::take_output(&h.ctx);
    let at = h.get_by_role_and_label(role, label).rect().center();
    let mut out = Vec::new();
    kit::event(h, egui::Event::PointerMoved(at));
    out.extend(craft_ui::runtime::frame::take_output(&h.ctx).announcements);
    for pressed in [true, false] {
        kit::event(h, egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
        out.extend(craft_ui::runtime::frame::take_output(&h.ctx).announcements);
    }
    for _ in 0..3 {
        kit::steps(h, 1);
        out.extend(craft_ui::runtime::frame::take_output(&h.ctx).announcements);
    }
    out
}

/// Regression (#4097): enabling Spreads disables Sequence, resets it to All with a live-region
/// announcement, and reports the printed sheet count rather than the underlying single-page count.
#[test]
fn print_spreads_disables_sequence_and_reports_sheet_count() {
    let mut app = kit::app(4, true);
    crate::dialogs::open_print(&mut app);
    // Even before the first UI pass, print_params keeps spreads consistent with sequence="all".
    {
        let d = app.ui.dialog.as_mut().unwrap();
        d.fields.insert("spreads".into(), json!(true));
        d.fields.insert("sequence".into(), json!("odd"));
        assert_eq!(crate::dialogs::print_params(d)["sequence"], "all");
        d.fields.insert("spreads".into(), json!(false));
        d.fields.insert("sequence".into(), json!("all"));
    }

    let mut h = kit::harness(app);
    let _ = h.get_by_role_and_label(Role::Dialog, "Print");
    assert!(!kit::disabled(&h, &[Role::ComboBox], "Sequence:", 0));
    kit::pick(&mut h, "Sequence:", "Odd Pages");
    assert_eq!(kit::draft(&h).s("sequence"), "odd");

    let announced = click_announcements(&mut h, Role::CheckBox, "Spreads");
    assert_eq!(announced, vec!["Sequence reset to All for spreads".to_owned()], "resetting Sequence away from focus must be announced once");
    kit::steps(&mut h, 1);
    assert!(craft_ui::runtime::frame::take_output(&h.ctx).announcements.is_empty(), "later renders must not re-announce");
    assert!(kit::disabled(&h, &[Role::ComboBox], "Sequence:", 0), "Sequence must be disabled while Spreads is on");
    assert_eq!(kit::draft(&h).s("sequence"), "all");
    let params = crate::dialogs::print_params(kit::draft(&h));
    assert_eq!((&params["spreads"], &params["sequence"]), (&json!(true), &json!("all")));

    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut dry_params = params;
        dry_params["dryRun"] = json!(true);
        let res = h.state_mut().session.execute("file.print", &dry_params).unwrap();
        assert_eq!(res["pages"], 3, "4 facing pages print as 3 spreads");
    }

    let uncheck_announced = click_announcements(&mut h, Role::CheckBox, "Spreads");
    assert!(uncheck_announced.is_empty(), "unchecking Spreads must not announce a reset");
    assert!(!kit::disabled(&h, &[Role::ComboBox], "Sequence:", 0), "Sequence is active again when Spreads is off");

    let noop_announced = click_announcements(&mut h, Role::CheckBox, "Spreads");
    assert!(noop_announced.is_empty(), "enabling Spreads when Sequence is already All must not announce a reset");
}
