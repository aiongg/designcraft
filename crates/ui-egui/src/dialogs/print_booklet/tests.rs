use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

use super::plan::{Plan, State};
use super::preview::View;
use super::*;
use crate::dialogs::table_layout_kit as kit;

const BUTTON: &[Role] = &[Role::Button];
const CHECK: &[Role] = &[Role::CheckBox];

/// An app with a document of `pages` pages of 200 x 300 pt, measured in points.
fn app(pages: usize) -> DesignApp {
    let mut app = kit::app(1, false);
    app.run("file.new", json!({"width": 200, "height": 300, "pages": pages, "facingPages": false, "margins": 0})).unwrap();
    app.run("document.preferences", json!({"horizontalUnits": "points", "verticalUnits": "points"})).unwrap();
    app
}

fn draft_of(app: &DesignApp) -> &Dialog {
    app.ui.dialog.as_ref().expect("the dialog is open")
}

/// Opens the dialog and sets `fields` as the control channel does.
fn opened(app: &mut DesignApp, fields: Value) {
    open(app, &json!({})).unwrap();
    set(app, fields);
}

fn set(app: &mut DesignApp, fields: Value) {
    for (key, value) in fields.as_object().unwrap() {
        app.ui.dialog.as_mut().unwrap().set_field(key, value.clone());
    }
}

/// The parameters the draft sends, for a print job with `print`.
fn sent(app: &mut DesignApp, print: bool) -> Value {
    let mut d = draft_of(app).clone();
    settle(&mut d);
    let sources = sources(app, &d);
    let settings = settings_of(app, &d, &sources);
    params(app, &d, &settings, print)
}

/// The state after the draft was planned.
fn planned(app: &mut DesignApp) -> State {
    let mut state = State::default();
    let d = draft_of(app).clone();
    state.bring_up_to_date(app, &d);
    state
}

/// The dialog in a window that shows all of it.
fn window(app: DesignApp) -> egui_kittest::Harness<'static, DesignApp> {
    kit::harness_sized(app, egui::vec2(1400.0, 1400.0))
}

/// Lets the pause after a change pass.
fn wait(h: &mut egui_kittest::Harness<'_, DesignApp>) {
    kit::steps(h, 40);
}

/// Whether a node has `text` in its name or its value, as read-only text reports it.
fn says(h: &egui_kittest::Harness<'_, DesignApp>, text: &str) -> bool {
    let has = |node: &egui_kittest::Node<'_>| {
        let node = node.accesskit_node();
        node.label().is_some_and(|name| name.contains(text)) || node.value().is_some_and(|value| value.contains(text))
    };
    h.query_all(egui_kittest::kittest::By::new()).any(|node| has(&node))
}

/// Every booklet type sends the options it has and no others, whatever the fields hold, and the engine takes them; coming
/// back to a type finds its values.
#[test]
fn each_type_sends_its_own_options() {
    let mut app = app(12);
    opened(&mut app, json!({"spaceBetween": "20", "bleedBetween": "5", "creep": "-4", "signatureSize": "8", "printBlankSpreads": false}));
    let all = ["spaceBetween", "bleedBetween", "creep", "signatureSize", "printBlankSpreads"];
    for (kind, has) in [
        ("saddleStitch", &["creep", "printBlankSpreads"][..]),
        ("perfectBound", &all[..]),
        ("twoUpConsecutive", &["spaceBetween"][..]),
        ("threeUpConsecutive", &["spaceBetween"][..]),
        ("fourUpConsecutive", &["spaceBetween"][..]),
    ] {
        set(&mut app, json!({"type": kind}));
        let params = sent(&mut app, false);
        let given: Vec<&str> = all.into_iter().filter(|key| params.get(*key).is_some()).collect();
        assert_eq!(given, has.to_vec(), "{kind}");
        assert_eq!(params["type"], kind);
        app.session.execute("file.bookletPlan", &params).unwrap_or_else(|why| panic!("{kind}: {why}"));
        assert!(setup::errors("en", draft_of(&app)).is_empty(), "{kind}");
    }
    set(&mut app, json!({"type": "perfectBound"}));
    let params = sent(&mut app, false);
    assert_eq!((&params["bleedBetween"], &params["signatureSize"]), (&json!(5.0), &json!(8)));
}

/// The rows of the options a type doesn't have are disabled, and only those.
#[test]
fn options_follow_the_booklet_type() {
    let mut app = app(8);
    opened(&mut app, json!({}));
    let mut h = window(app);
    let disabled = |h: &egui_kittest::Harness<'_, DesignApp>, label: &str| kit::disabled_named_like(h, kit::FIELD, label, 0);
    for (name, enabled) in
        [("2-up Perfect Bound", [true, true, true]), ("Consecutive 3-up", [true, false, false]), ("2-up Saddle Stitch", [false, false, true])]
    {
        kit::pick_named_like(&mut h, "Booklet Type", 0, name);
        let rows = ["Space Between Pages", "Bleed Between Pages", "Creep"].map(|label| !disabled(&h, label));
        assert_eq!(rows, enabled, "{name}");
    }
}

/// A field that can't be read or is out of range stops both ways out and keeps the last plan; Copies stops the printing only.
#[test]
fn a_wrong_field_is_named_and_keeps_the_last_plan() {
    let mut app = app(8);
    opened(&mut app, json!({"printer": "Office"}));
    let mut state = planned(&mut app);
    let spreads = state.planned().unwrap().plan.spreads.len();
    for (fields, wrong) in [
        (json!({"autoMargins": false, "marginLeft": "-3"}), "marginLeft"),
        (json!({"autoMargins": false, "marginLeft": "abc"}), "marginLeft"),
        (json!({"autoMargins": false, "marginLeft": "400 in"}), "marginLeft"),
        (json!({"autoMargins": true, "marginLeft": "12", "creep": "wide"}), "creep"),
        (json!({"creep": "0", "type": "perfectBound", "signatureSize": "6"}), "signatureSize"),
        (json!({"signatureSize": "8", "spaceBetween": "10", "bleedBetween": "6"}), "bleedBetween"),
        (json!({"bleedBetween": "5", "paper": "custom", "paperWidth": "", "paperHeight": "300"}), "paperWidth"),
        (json!({"paper": "Foolscap"}), "paper"),
        (json!({"paper": "A4", "orientation": "sideways"}), "orientation"),
        (json!({"orientation": "", "type": "zigzag"}), "type"),
        (json!({"type": "saddleStitch", "pages": "40"}), "pages"),
        (json!({"pages": "7-3"}), "pages"),
    ] {
        set(&mut app, fields.clone());
        let d = draft_of(&app).clone();
        state.bring_up_to_date(&mut app, &d);
        let faults: Vec<String> = setup::errors("en", &d).into_iter().chain(state.faults().0.iter().cloned()).map(|(key, _)| key).collect();
        assert_eq!(faults, [wrong], "{fields}");
        assert!([true, false].into_iter().all(|print| state.objection(&app, &d, print).is_some()), "{fields}");
        assert!(!state.is_current(), "{fields}");
        assert_eq!(state.planned().unwrap().plan.spreads.len(), spreads, "{fields}");
    }
    set(&mut app, json!({"pages": " 1-4 ", "copies": 0}));
    let d = draft_of(&app).clone();
    state.bring_up_to_date(&mut app, &d);
    assert!(state.is_current() && state.planned().unwrap().plan.spreads.len() == 2);
    assert!(state.objection(&app, &d, true).is_some_and(|why| why.contains("Copies")));
    assert_eq!(state.objection(&app, &d, false), None);
    // The confirm says the same and keeps the dialog open.
    set(&mut app, json!({"pages": "40"}));
    assert!(crate::dialogs::confirm(&mut app).is_err());
    assert!(!draft_of(&app).s("status").is_empty() && draft_of(&app).announce_status);
}

/// The plan names the least gap a creep needs, on the field to change; one sheet needs none.
#[test]
fn a_gap_below_the_creep_is_a_problem_of_its_field() {
    let mut app = app(16);
    opened(&mut app, json!({"type": "perfectBound", "creep": "-10", "spaceBetween": "5"}));
    let state = planned(&mut app);
    let (field, why) = &state.faults().0[0];
    assert!(field == "spaceBetween" && why.contains("at least 10 pt"), "{field}: {why}");
    assert_eq!(state.error_count(), 1);
    set(&mut app, json!({"spaceBetween": "10"}));
    assert!(planned(&mut app).objection(&app, draft_of(&app), false).is_none());
    set(&mut app, json!({"spaceBetween": "5", "signatureSize": "4"}));
    assert!(planned(&mut app).objection(&app, draft_of(&app), false).is_none());
}

/// The dialog says what is wrong by the names of its rows, in the interface language; the command names its parameters.
#[test]
fn a_problem_names_the_rows_of_the_dialog() {
    let mut app = app(16);
    opened(&mut app, json!({"type": "perfectBound", "creep": "-10", "spaceBetween": "5"}));
    let said = "with negative Creep on 2-up Perfect Bound, Space Between Pages must be at least 10 pt";
    let state = planned(&mut app);
    assert_eq!(state.faults().0, [("spaceBetween".to_owned(), said.to_owned())]);
    assert_eq!(state.conflicts().iter().map(|conflict| conflict.message.as_str()).collect::<Vec<_>>(), [said]);
    assert_eq!(state.objection(&app, draft_of(&app), false).as_deref(), Some(said));
    let params = sent(&mut app, false);
    let plan = app.session.execute("file.bookletPlan", &params).unwrap();
    assert!(plan["conflicts"][0]["message"].as_str().is_some_and(|why| why.contains("`spaceBetween`")), "{plan}");

    for (why, said) in [
        ("`spaceBetween` has no effect on saddleStitch", "Space Between Pages has no effect on 2-up Saddle Stitch"),
        ("no printer spreads match `sequence`", "no printer spreads match Sequence"),
        ("`pages`, `paper` and `scaling` don't apply", "Range, Paper Size and `scaling` don't apply"),
        ("preset option `fromLater` isn't available", "preset option `fromLater` isn't available"),
        ("`marks` is wrong (from the print preset `creep`)", "Marks is wrong (from the print preset `creep`)"),
        ("one ` alone", "one ` alone"),
    ] {
        assert_eq!(names::in_words(&app, draft_of(&app), why), said);
    }
    app.ui.language = "ja".to_owned();
    assert_eq!(names::in_words(&app, draft_of(&app), "`copies`"), "部数");
}

/// Automatic margins show what the plan used; the user's own start from those, exactly, and are kept while the margins are
/// automatic again.
#[test]
fn manual_margins_start_from_the_automatic_ones() {
    let mut app = app(8);
    opened(&mut app, json!({"settingsFrom": "custom", "staged": {"marks": {"crop": true}}}));
    let state = planned(&mut app);
    let used = state.planned().unwrap().plan.margins();
    assert!(used.iter().all(|margin| *margin > 0.0), "{used:?}");
    let mut d = draft_of(&app).clone();
    d.fields.insert("autoMargins".into(), json!(false));
    setup::start_margins(&mut d, &state);
    app.ui.dialog = Some(d);
    let margins = |app: &mut DesignApp| -> Vec<f64> { sent(app, false)["margins"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect() };
    assert_eq!(margins(&mut app), used.to_vec());
    let sheet = |app: &mut DesignApp| planned(app).planned().unwrap().plan.parts[0].sheet_size[0];
    let before = sheet(&mut app);
    set(&mut app, json!({"marginLeft": format!("{} pt", used[2] + 30.0)}));
    assert!((sheet(&mut app) - before - 30.0).abs() < 0.01);
    set(&mut app, json!({"autoMargins": true}));
    assert!(sent(&mut app, false).get("margins").is_none());
    set(&mut app, json!({"autoMargins": false}));
    let mut d = draft_of(&app).clone();
    setup::start_margins(&mut d, &state);
    assert!((length(&d, "marginLeft").unwrap() - used[2] - 30.0).abs() < 0.01, "the user's own come back");
    // Too small for the marks: said, not refused.
    set(&mut app, json!({"marginRight": "2"}));
    let state = planned(&mut app);
    assert!(state.conflicts().iter().any(|conflict| conflict.code == "marksClipped") && state.objection(&app, draft_of(&app), false).is_none());
}

/// Margins of a spread scaled down to the paper are given in the spread's own size, so making them the user's own changes
/// nothing.
#[test]
fn margins_taken_over_from_a_scaled_spread_leave_it_as_it_is() {
    let mut app = app(8);
    opened(&mut app, json!({"settingsFrom": "custom", "staged": {"marks": true}, "paper": "custom", "paperWidth": "200", "paperHeight": "200"}));
    let state = planned(&mut app);
    let before = state.planned().unwrap().plan.parts[0].clone();
    assert!(before.scale < 1.0);
    let mut d = draft_of(&app).clone();
    d.fields.insert("autoMargins".into(), json!(false));
    setup::start_margins(&mut d, &state);
    app.ui.dialog = Some(d);
    let after = planned(&mut app).planned().unwrap().plan.parts[0].clone();
    assert!((before.scale - after.scale).abs() < 1e-6);
    assert!(before.margin_box.iter().zip(after.margin_box).all(|(a, b)| (a - b).abs() < 0.01));
}

/// Many edits in a row make one plan, after a pause, of the last of them; an answer never stands for a draft that has moved on.
#[test]
fn a_change_is_planned_once_it_rests() {
    let mut app = app(8);
    opened(&mut app, json!({}));
    let mut state = State::default();
    let mut follow = |app: &mut DesignApp, now: f64| {
        let d = draft_of(app).clone();
        let (answered, wait) = state.follow(app, &d, now);
        (answered, wait.is_some(), state.planned().map(|planned| (state.made, planned.plan.spreads.len())))
    };
    assert_eq!(follow(&mut app, 0.0), (true, false, Some((1, 4))), "the first one at once");
    for (at, pages) in ["1", "1-", "1-6"].into_iter().enumerate() {
        set(&mut app, json!({"pages": pages}));
        assert_eq!(follow(&mut app, 1.0 + at as f64 * 0.1), (false, true, Some((1, 4))), "{pages}");
    }
    assert_eq!(follow(&mut app, 1.3), (false, true, Some((1, 4))), "0.1 s after the last edit");
    assert_eq!(follow(&mut app, 1.4), (true, false, Some((2, 4))));
    assert_eq!(follow(&mut app, 9.0), (false, false, Some((2, 4))), "nothing changed");
    set(&mut app, json!({"pages": "1-2"}));
    follow(&mut app, 9.0);
    set(&mut app, json!({"pages": "1-6"}));
    assert_eq!(follow(&mut app, 9.2), (false, false, Some((2, 4))), "back to what is planned");
    app.run("layout.pages.insert", json!({"count": 1})).unwrap();
    follow(&mut app, 10.0);
    assert!(follow(&mut app, 10.2).0, "an edit of the document is planned too");
}

/// For every type, paper and creep, the preview has the plan's pages where the plan puts them, cut at the paper's edge, a
/// blank for every other cell, and marks what is beyond the paper.
#[test]
fn the_preview_draws_the_plan() {
    let mut app = app(7);
    let mut overflowing = 0;
    for kind in KINDS.map(|(id, _)| id) {
        for (paper, scale) in [(Value::Null, true), (json!([300, 260]), true), (json!([300, 260]), false), (json!([1000, 200]), false)] {
            for creep in [0, -20].into_iter().filter(|creep| *creep == 0 || offers(kind).folds) {
                let mut params = json!({"type": kind, "paper": paper, "scaleToFit": scale, "marks": true});
                if creep != 0 {
                    params["creep"] = json!(creep);
                    if kind == "perfectBound" {
                        params["spaceBetween"] = json!(30);
                    }
                }
                let plan: Plan = serde_json::from_value(app.session.execute("file.bookletPlan", &params).unwrap()).unwrap();
                for (index, spread) in plan.spreads.iter().enumerate() {
                    let view = View::new("en", &plan, &Map::new(), index, |page| page.to_string()).unwrap();
                    let context = format!("{params}, spread {index}");
                    let near = |a: f32, b: f64| (f64::from(a) - b).abs() < 0.01;
                    for (cell, at) in spread.cells.iter().zip(&spread.rects).filter_map(|(page, at)| Some(((*page)?, at))) {
                        let on_sheet = at[0] < f64::from(view.sheet.max.x) && at[0] + at[2] > 0.0;
                        let drawn = view.cells.iter().find(|drawn| drawn.page + 1 == cell);
                        assert_eq!(drawn.is_some(), on_sheet, "{context}: page {cell}");
                        let Some(drawn) = drawn else { continue };
                        assert!(near(drawn.at.min.x, at[0]) && near(drawn.at.width(), at[2]), "{context}");
                        assert!(view.sheet.expand(0.01).contains_rect(drawn.drawn) && drawn.at.expand(0.01).contains_rect(drawn.drawn), "{context}");
                    }
                    assert!(view.blank.len() <= spread.cells.iter().filter(|page| page.is_none()).count(), "{context}");
                    assert_eq!(view.overflow.is_empty(), view.canvas == view.sheet, "{context}");
                    assert!(view.overflow.iter().all(|area| view.canvas.expand(0.01).contains_rect(*area)), "{context}");
                    overflowing += usize::from(!view.overflow.is_empty());
                    assert!(!scale || view.overflow.is_empty(), "{context}");
                }
                assert!(View::new("en", &plan, &Map::new(), plan.spreads.len(), |page| page.to_string()).is_none());
            }
        }
    }
    assert!(overflowing > 0);
}

/// The bleed of the print settings is outlined around the spread, only as far as the margins let it print.
#[test]
fn the_preview_outlines_the_bleed_that_prints() {
    let mut app = app(8);
    let mut bleed = |params: Value| {
        let plan: Plan = serde_json::from_value(app.session.execute("file.bookletPlan", &params).unwrap()).unwrap();
        View::new("en", &plan, &Map::new(), 0, |page| page.to_string()).unwrap().bleed.map(|bleed| bleed.size())
    };
    assert_eq!(bleed(json!({"marks": true})), None);
    let near = |size: Option<egui::Vec2>, expected: egui::Vec2| size.is_some_and(|size| (size - expected).length() < 0.1);
    // The spread is 400 x 300 pt.
    assert!(near(bleed(json!({"bleed": 9})), egui::vec2(418.0, 318.0)));
    assert!(near(bleed(json!({"bleed": 9, "autoMargins": false, "margins": [9, 9, 9, 2]})), egui::vec2(411.0, 318.0)));
}

/// The spreads are stepped through with the keys on the preview and with the buttons; the image's name follows.
#[test]
fn the_preview_steps_through_the_spreads() {
    let mut app = app(16);
    opened(&mut app, json!({}));
    let mut h = window(app);
    let at = |h: &egui_kittest::Harness<'_, DesignApp>| kit::draft(h).n(SPREAD).unwrap();
    let image = h.get_by_label("Preview, printer spread 1 of 8, pages 16 and 1");
    assert_eq!(image.accesskit_node().role(), Role::Image);
    let centre = image.rect().center();
    assert!(kit::disabled(&h, BUTTON, "Previous Spread", 0));
    kit::click_at(&mut h, centre);
    for _ in 0..3 {
        kit::key(&mut h, Key::ArrowRight, Modifiers::NONE);
    }
    assert_eq!(at(&h), 4.0);
    for (key, then) in [(Key::End, 8.0), (Key::ArrowRight, 8.0), (Key::PageUp, 7.0), (Key::Home, 1.0), (Key::PageDown, 2.0)] {
        kit::key(&mut h, key, Modifiers::NONE);
        assert_eq!(at(&h), then, "{key:?}");
    }
    assert!(says(&h, "Preview, printer spread 2 of 8, pages 2 and 15"));
    assert!(says(&h, "Spread 2 of 8 · Sheet 1 back · Pages 2, 15"));
    kit::click(&mut h, BUTTON, "Next Spread", 0);
    kit::click(&mut h, BUTTON, "Next Spread", 0);
    kit::click(&mut h, BUTTON, "Previous Spread", 0);
    assert_eq!(at(&h), 3.0);
    // Fewer spreads: the nearest one.
    kit::type_and_commit_named_like(&mut h, "Range", 0, "1-4");
    wait(&mut h);
    assert_eq!(at(&h), 2.0);
}

/// What doesn't fit the paper is said in words, in the preview and in the Summary; an error disables both ways out and says
/// where to look.
#[test]
fn conflicts_are_listed_and_errors_stop_the_booklet() {
    let mut app = app(8);
    opened(&mut app, json!({"paper": "custom", "paperWidth": "300", "paperHeight": "200", "scaleToFit": false}));
    let mut h = window(app);
    assert!(says(&h, "Part of this spread doesn't fit the paper"));
    assert!(!kit::disabled(&h, BUTTON, "Export…", 0));
    kit::click_first(&mut h, "Summary");
    assert!(says(&h, "Conflicts and warnings (1)") && says(&h, "Warning: Printer spreads are larger than the paper"));
    h.state_mut().run("layout.pageSize", json!({"pages": [5], "width": 300, "height": 300})).unwrap();
    wait(&mut h);
    assert!(says(&h, "Fix 1 problem listed in the Summary") && says(&h, "Error: Pages must be one size"));
    assert!(kit::disabled(&h, BUTTON, "Export…", 0));
    kit::type_and_commit_named_like(&mut h, "Range", 0, "1-4");
    kit::click(&mut h, CHECK, "Scale To Fit Paper", 0);
    wait(&mut h);
    assert!(!kit::disabled(&h, BUTTON, "Export…", 0) && !says(&h, "Fix 1 problem listed in the Summary"));
}

/// The Summary's rows come from the plan and both dialogs' settings, without rows of options the type doesn't have.
#[test]
fn the_summary_lists_the_plan_and_the_print_settings() {
    let mut app = app(20);
    opened(
        &mut app,
        json!({"type": "perfectBound", "signatureSize": "8", "creep": "-4", "spaceBetween": "6", "printer": "Office", "copies": 2,
            "settingsFrom": "custom", "staged": {"marks": {"crop": true}, "sequence": "all", "colorMode": "gray"}}),
    );
    let lines = |app: &mut DesignApp| -> Vec<(String, String)> {
        let state = planned(app);
        summary::groups(app, draft_of(app), state.planned().unwrap()).into_iter().flat_map(|(_, rows)| rows).collect()
    };
    let value = |lines: &[(String, String)], label: &str| lines.iter().find(|(name, _)| name == label).map(|(_, value)| value.clone());
    let rows = lines(&mut app);
    for (label, expected) in [
        ("Booklet Type:", "2-up Perfect Bound"),
        ("Signature Size:", "8"),
        ("Signatures:", "3"),
        ("Blank pages added:", "4"),
        ("Space Between Pages:", "6 pt"),
        ("Creep:", "-4 pt"),
        ("Marks:", "Crop Marks"),
        ("Color:", "Composite Gray"),
        ("Printer:", "Office"),
        ("Copies:", "2"),
    ] {
        assert_eq!(value(&rows, label).as_deref(), Some(expected), "{label}");
    }
    assert!(value(&rows, "Margins:").unwrap().contains("automatic"));
    set(&mut app, json!({"type": "twoUpConsecutive", "route": "export", "pages": "1-4; 5-8"}));
    let rows = lines(&mut app);
    for label in ["Signature Size:", "Creep:", "Bleed Between Pages:", "Printer:", "Copies:"] {
        assert_eq!(value(&rows, label), None, "{label}");
    }
    assert_eq!(value(&rows, "Pages imposed:").as_deref(), Some("8 in 2 parts"));
    assert_eq!(value(&rows, "Color:").as_deref(), Some("Unchanged"), "only a print job is gray");
}

/// Stored print settings a booklet has no use for are named; so is one this build can't use, and the rest still apply. The
/// document keeps them all.
#[test]
fn stored_print_settings_apply_and_the_others_are_named() {
    let mut app = app(8);
    app.run("document.outputSettings", json!({"kind": "print", "settings": {"marks": {"crop": true}, "scaling": "exact", "copies": 3}})).unwrap();
    opened(&mut app, json!({}));
    let state = planned(&mut app);
    assert_eq!(state.planned().unwrap().settings.settings["marks"]["crop"], true);
    assert!(state.planned().unwrap().plan.margins().iter().all(|margin| *margin > 0.0), "the marks have room");
    // Nobody chose them for this booklet: a note, no conflict.
    assert!(state.notes().iter().any(|note| note.message.contains("scaling")) && state.conflicts().is_empty(), "{:?}", state.conflicts());

    let refused = print_settings::Stored {
        settings: Map::from_iter([("marks".to_owned(), json!({"crop": true}))]),
        unused: vec!["scaling".to_owned()],
        refused: vec!["`inks` (from a later version)".to_owned()],
    };
    let settings = settings_of(&app, draft_of(&app), &Sources { document: refused.clone(), preset: None });
    assert_eq!(settings.params, refused.settings, "asked for one by one, as the document's own set would be refused");
    let said: Vec<&str> = settings.notes.iter().map(|(_, text)| text.as_str()).collect();
    assert!(said.iter().any(|text| text.contains("inks")) && said.iter().any(|text| text.contains("scaling")), "{said:?}");
    assert_eq!(settings.notes.iter().map(|(level, _)| *level).collect::<Vec<_>>(), [plan::Level::Warning, plan::Level::Info]);

    let stored = app.run("document.outputSettings", json!({"kind": "print"})).unwrap();
    assert_eq!(stored["settings"]["scaling"], "exact");
}

/// Of settings this build can't use, only those a booklet would use are refused; it leaves the others out with those it has no
/// use for. Marks with one this build doesn't know keep the known ones.
#[test]
fn only_the_settings_a_booklet_uses_are_refused() {
    let mut app = app(2);
    let settings = json!({"marks": {"crop": true, "fromLater": 1}, "bleed": "yes", "standard": "x9", "scaling": "exact"});
    let sorted = print_settings::of_preset(&app, settings.as_object().unwrap());
    assert_eq!(sorted.settings.keys().collect::<Vec<_>>(), ["marks"]);
    assert!(sorted.refused.len() == 2 && sorted.refused.iter().any(|why| why.contains("`bleed`")), "{sorted:?}");
    assert!(sorted.unused.len() == 2 && ["standard", "scaling"].iter().all(|key| sorted.unused.iter().any(|name| name == key)), "{sorted:?}");
    // What is left is asked for by itself, and the engine takes it.
    opened(&mut app, json!({}));
    let settings = settings_of(&app, draft_of(&app), &Sources { document: sorted, preset: None });
    let params = params(&app, draft_of(&app), &settings, false);
    app.session.execute("file.bookletPlan", &params).unwrap();
}

/// The menu lists the print presets. One sets the marks and the margins and is named in the Summary, with a warning for an option
/// that doesn't apply; Current Document Settings brings the document's back. Define… comes back to the dialog as it was, and a
/// preset deleted there stops the booklet.
#[test]
fn the_menu_chooses_a_print_preset() {
    let mut app = app(8);
    app.run("document.outputSettings", json!({"kind": "print", "settings": {"marks": {"crop": false}, "scaling": "exact"}})).unwrap();
    for (name, settings) in [("Crop marks", json!({"marks": {"crop": true}, "bleed": 9})), ("Exact", json!({"scaling": "exact"}))] {
        app.run("preset.save", json!({"kind": "print", "name": name, "settings": settings})).unwrap();
    }
    opened(&mut app, json!({"pages": "1-4", "pane": "summary"}));
    let mut h = window(app);
    let choose = |h: &mut egui_kittest::Harness<'_, DesignApp>, name: &str| {
        kit::pick_named_like(h, "Print Preset", 0, name);
        wait(h);
    };
    let summary = |h: &mut egui_kittest::Harness<'_, DesignApp>, label: &str| {
        let state = planned(h.state_mut());
        let rows = summary::groups(h.state(), draft_of(h.state()), state.planned().unwrap());
        rows.into_iter().flat_map(|(_, rows)| rows).find(|(name, _)| name == label).map(|(_, value)| value).unwrap()
    };
    let margins = |h: &mut egui_kittest::Harness<'_, DesignApp>| planned(h.state_mut()).planned().unwrap().plan.margins();
    assert!(kit::picker_shows(&h, "Print Preset", "Current Document Settings"));
    assert_eq!((margins(&mut h), summary(&mut h, "Marks:").as_str()), ([0.0; 4], "None"));
    // What the document's settings leave out is no conflict.
    assert!(says(&h, "No conflicts") && says(&h, "Note: Left out of the booklet: `scaling`"));

    choose(&mut h, "Crop marks");
    assert!(kit::picker_shows(&h, "Print Preset", "Crop marks"));
    assert_eq!((summary(&mut h, "Print Preset:").as_str(), summary(&mut h, "Marks:").as_str()), ("Crop marks", "Crop Marks"));
    assert_ne!(summary(&mut h, "Bleed:"), "None");
    assert!(margins(&mut h).iter().all(|margin| *margin > 0.0));
    choose(&mut h, "Current Document Settings");
    assert_eq!((margins(&mut h), summary(&mut h, "Marks:").as_str()), ([0.0; 4], "None"));
    choose(&mut h, "[Default]");
    assert!(says(&h, "No conflicts") && !says(&h, "Left out of the booklet"));
    choose(&mut h, "Exact");
    assert!(says(&h, "Conflicts and warnings (1)") && says(&h, "Warning: 1 preset option doesn't apply to a booklet: `scaling`"));

    kit::pick_named_like(&mut h, "Print Preset", 0, "Define…");
    kit::steps(&mut h, 2);
    assert_eq!(kit::draft(&h).id, crate::presets_dialog::ID);
    h.state_mut().run("preset.delete", json!({"kind": "print", "names": ["Exact"]})).unwrap();
    crate::dialogs::confirm(h.state_mut()).unwrap();
    wait(&mut h);
    let d = kit::draft(&h);
    assert_eq!((d.id.as_str(), d.s("pages").as_str(), d.s("preset").as_str()), (ID, "1-4", "Exact"));
    assert!(says(&h, "There is no print preset named Exact") && kit::disabled(&h, BUTTON, "Export…", 0));
}

/// The guides are those the canvas shows when the booklet is made, whatever the settings were taken from. Print Settings… keeps
/// its box ticked while they are hidden.
#[test]
fn a_booklet_prints_the_guides_the_canvas_shows() {
    let mut app = app(4);
    app.run("preset.save", json!({"kind": "print", "name": "Guides", "settings": {"guides": true, "printer": "Press"}})).unwrap();
    opened(&mut app, json!({"settingsFrom": "preset", "preset": "Guides"}));
    let d = draft_of(&app).clone();
    app.ui.baseline_grid = false;
    for rulers in [true, false] {
        app.ui.guides = rulers;
        let sources = sources(&mut app, &d);
        assert!(sources.preset.as_ref().is_some_and(|preset| preset.unused.is_empty() && preset.refused.is_empty()), "a printer is no setting");
        let settings = settings_of(&app, &d, &sources);
        assert_eq!(params(&app, &d, &settings, true)["guides"], json!({"rulers": rulers, "baselineGrid": false}));
        let mut child = print_settings::open(&app, &Map::new(), "");
        child.set_field("guidesOn", json!(true));
        let kept = print_settings::settings(&child);
        assert!(print_settings::open(&app, &kept, "").b("guidesOn"), "guides {rulers}");
    }
}

/// The settings of a preset are asked for by its name; a preset that is gone stops the booklet instead of printing with
/// something else.
#[test]
fn a_print_preset_is_asked_for_by_name() {
    let mut app = app(8);
    opened(&mut app, json!({"settingsFrom": "preset", "preset": "Crop marks"}));
    let of_preset = print_settings::Stored { settings: Map::from_iter([("marks".to_owned(), json!({"crop": true}))]), ..Default::default() };
    let settings = settings_of(&app, draft_of(&app), &Sources { preset: Some(of_preset.clone()), ..Sources::default() });
    assert_eq!(settings.params, Map::from_iter([("preset".to_owned(), json!("Crop marks"))]));
    assert_eq!(settings.settings, of_preset.settings);
    let gone = settings_of(&app, draft_of(&app), &Sources::default());
    assert!(gone.notes.iter().any(|(level, why)| *level == plan::Level::Error && why.contains("Crop marks")), "{:?}", gone.notes);
}

/// A setting of the print job goes with a job only: exported, the same draft is taken by the engine too.
#[test]
fn settings_of_the_job_stay_out_of_an_export() {
    let mut app = app(8);
    opened(&mut app, json!({"printer": "Office", "settingsFrom": "custom", "staged": {"colorMode": "gray", "collate": false, "sequence": "odd"}}));
    for print in [true, false] {
        let params = sent(&mut app, print);
        assert_eq!(params["sequence"], "odd");
        assert!(["colorMode", "collate", "printer", "copies", "duplex", "print"].iter().all(|key| params.get(*key).is_some() == print), "{params}");
        app.session.execute("file.bookletPlan", &params).unwrap();
    }
    // A job alone that is refused leaves the export.
    set(&mut app, json!({"staged": {"colorMode": "cmyk"}}));
    let state = planned(&mut app);
    assert!(state.objection(&app, draft_of(&app), true).is_some() && state.objection(&app, draft_of(&app), false).is_none());
}

/// Print Settings… shows only what a booklet has a use for. OK makes the changes the booklet's own, OK without a change and
/// Cancel leave the choice as it was.
#[test]
fn print_settings_is_a_dialog_of_the_booklet() {
    let mut app = app(8);
    app.run("document.outputSettings", json!({"kind": "print", "settings": {"marks": {"crop": true}}})).unwrap();
    opened(&mut app, json!({"pages": "1-4"}));
    let mut h = window(app);
    let open_child = |h: &mut egui_kittest::Harness<'_, DesignApp>| {
        kit::click(h, BUTTON, "Print Settings…", 0);
        assert_eq!(kit::draft(h).id, SETTINGS_ID);
    };
    open_child(&mut h);
    assert!(kit::draft(&h).b("marksCrop"), "it starts from the document's");
    for absent in ["Printer:", "Copies:", "Scaling:", "Setup", "Graphics", "Spreads", "Summary", "Range:"] {
        assert!(h.query_by_label(absent).is_none(), "{absent}");
    }
    kit::click(&mut h, BUTTON, "OK", 0);
    assert_eq!((kit::draft(&h).id.as_str(), kit::draft(&h).s("settingsFrom").as_str()), (ID, "document"));
    assert_eq!(kit::draft(&h).s("pages"), "1-4", "the booklet's own fields are as they were");

    open_child(&mut h);
    kit::pick_named_like(&mut h, "Sequence", 0, "Odd Pages");
    kit::click(&mut h, BUTTON, "Cancel", 0);
    assert_eq!((kit::draft(&h).id.as_str(), kit::draft(&h).s("settingsFrom").as_str()), (ID, "document"));

    open_child(&mut h);
    kit::pick_named_like(&mut h, "Sequence", 0, "Odd Pages");
    kit::click(&mut h, BUTTON, "OK", 0);
    let d = kit::draft(&h);
    assert_eq!((d.s("settingsFrom").as_str(), &d.fields["staged"]["sequence"]), (CUSTOM, &json!("odd")));
    assert_eq!(d.fields["staged"]["marks"]["crop"], true, "with the settings it started from");
    wait(&mut h);
    let plan = h.state().print_booklet.state.planned().unwrap();
    assert_eq!(plan.plan.spreads.len(), 1, "the odd one of two printer spreads");
    // Escape in the child closes only the child.
    open_child(&mut h);
    kit::key(&mut h, Key::Escape, Modifiers::NONE);
    assert_eq!(kit::draft(&h).id, ID);
}

/// Export… writes the file the same command writes, the dialog closes, and the document is untouched. A cancelled save dialog
/// leaves the dialog open.
#[test]
fn export_writes_the_booklet() {
    let mut app = app(8);
    let writes: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
    let sink = writes.clone();
    app.services.write = Some(Box::new(move |_: &str, bytes: &[u8]| {
        sink.lock().unwrap().push(bytes.to_vec());
        Ok(())
    }));
    let before = app.session.doc().unwrap().doc.clone();
    let steps = app.session.doc().unwrap().history.undo.len();
    opened(&mut app, json!({"type": "perfectBound", "signatureSize": "8", "paper": "custom", "paperWidth": "500", "paperHeight": "400"}));
    app.answer_dialogs(crate::app::file_dialogs::testing::answer_with(None));
    let _ = crate::dialogs::confirm(&mut app);
    app.settle_dialogs();
    assert_eq!(draft_of(&app).id, ID, "a cancelled save dialog comes back to it");
    assert!(writes.lock().unwrap().is_empty());
    app.answer_dialogs(crate::app::file_dialogs::testing::answer_with(Some("booklet.pdf".to_owned())));
    let _ = crate::dialogs::confirm(&mut app);
    app.settle_dialogs();
    assert!(app.ui.dialog.as_ref().is_none_or(|d| d.id != ID));
    let written = writes.lock().unwrap();
    let sizes = designcraft_render::pdf_page_sizes(&written[0]).unwrap();
    assert!(written.len() == 1 && sizes.len() == 4);
    assert!(sizes.iter().all(|(width, height)| (width - 500.0).abs() < 0.5 && (height - 400.0).abs() < 0.5), "{sizes:?}");
    assert_eq!(app.session.doc().unwrap().doc, before);
    assert_eq!(app.session.doc().unwrap().history.undo.len(), steps);
}

/// A job the printer refuses leaves the dialog open with the reason, and Export… still works; one that went out is said with its
/// warnings and leaves no dialog. The printer that failed is not the one to start from next time.
#[test]
fn a_failed_job_keeps_the_dialog_open() {
    let mut app = app(8);
    opened(&mut app, json!({"printer": "Office", "copies": 2}));
    let before = app.session.doc().unwrap().doc.clone();
    let printer = app.ui.print_printer.clone();
    let d = app.ui.dialog.take().unwrap();
    assert!(finish(&mut app, d, Err("the printer is on fire".into())).is_err());
    assert!(draft_of(&app).s("status").contains("on fire") && draft_of(&app).announce_status);
    assert_eq!((draft_of(&app).s("copies").as_str(), &app.ui.print_printer), ("2", &printer));
    assert_eq!(planned(&mut app).objection(&app, draft_of(&app), false), None);

    let d = app.ui.dialog.take().unwrap();
    finish(&mut app, d, Ok(json!({"printer": "Office", "sheets": 4, "warnings": ["the paper is the printer's own"]}))).unwrap();
    let said = app.ui.status_announce.clone().unwrap();
    assert!(said.contains("Sent to Office: 4 printer spreads") && said.contains("the printer's own"), "{said}");
    assert!(app.ui.dialog.as_ref().is_none_or(|d| d.id != ID));
    assert_eq!(app.ui.print_printer, "Office");
    assert_eq!(app.session.doc().unwrap().doc, before);
}

/// Print sends the draft's printer, copies and two-sided setting; another document in front refuses both ways out, and the
/// dialog stays for its own.
#[test]
fn a_draft_belongs_to_its_document() {
    let mut app = app(8);
    opened(&mut app, json!({"printer": "Office", "copies": 2, "duplex": "shortEdge"}));
    let mut dry = sent(&mut app, true);
    dry["dryRun"] = json!(true);
    let command = app.session.execute("file.printBooklet", &dry).unwrap()["command"].to_string();
    assert!(command.contains("Office") && command.contains("short-edge"), "{command}");
    app.run("file.new", json!({"pages": 2})).unwrap();
    for action in [PRINT, EXPORT] {
        app.ui.dialog.as_mut().unwrap().fields.insert(ACTION.into(), json!(action));
        let why = crate::dialogs::confirm(&mut app).unwrap_err();
        assert!(why.contains("active document changed") && draft_of(&app).id == ID, "{why}");
    }
    app.run("file.activate", json!({"index": 1})).unwrap();
    assert_eq!(planned(&mut app).objection(&app, draft_of(&app), true), None);
}

/// The choices come back in the next dialog, also after a restart, but for the range and the options of one printer. What
/// can't be read, or was never kept, is at its default.
#[test]
fn the_choices_are_remembered() {
    let mut app = app(8);
    opened(
        &mut app,
        json!({"type": "perfectBound", "signatureSize": "12", "creep": "-6", "autoMargins": false, "marginTop": "9", "pages": "1-2", "pane": "summary",
            "spaceBetween": "wide", "settingsFrom": "custom", "staged": {"sequence": "odd", "driverOptions": {"Tray": "Two"}}}),
    );
    let kept: Value = serde_json::from_str(&remembered(draft_of(&app)).to_string()).unwrap();
    app.run("document.preferences", json!({"horizontalUnits": "millimeters"})).unwrap();
    app.ui.print_booklet = kept;
    open(&mut app, &json!({})).unwrap();
    let d = draft_of(&app);
    assert_eq!((d.s("type").as_str(), d.s("signatureSize").as_str(), d.s("pane").as_str()), ("perfectBound", "12", "summary"));
    assert!((length(d, "creep").unwrap() + 6.0).abs() < 1e-9 && d.s("creep").contains("mm"), "in the ruler unit: {}", d.s("creep"));
    assert!(!d.b("autoMargins") && (length(d, "marginTop").unwrap() - 9.0).abs() < 1e-9);
    assert_eq!(d.fields["staged"], json!({"sequence": "odd"}));
    assert_eq!((d.s("pages").as_str(), length(d, "spaceBetween")), ("", Some(0.0)));

    for kept in [Value::Null, json!([1]), json!({"type": "zigzag", "creep": "wide", "copies": -1, "staged": 3, "autoMargins": "no", "later": 1})] {
        app.ui.print_booklet = kept.clone();
        open(&mut app, &json!({})).unwrap();
        let d = draft_of(&app);
        assert_eq!((d.s("type").as_str(), d.s("copies").as_str(), length(d, "creep")), ("saddleStitch", "1", Some(0.0)), "{kept}");
        assert_eq!((d.b("autoMargins"), &d.fields["staged"]), (true, &json!({})), "{kept}");
    }
    let old: crate::state::UiState = serde_json::from_value(json!({"printPrinter": "Office"})).unwrap();
    assert!(old.print_booklet.is_null());
}

/// Typing a measure changes its field only, and its text stays as typed until the edit ends.
#[test]
fn typing_a_measure_leaves_the_other_fields_alone() {
    let mut app = app(8);
    app.run("document.preferences", json!({"horizontalUnits": "millimeters"})).unwrap();
    opened(&mut app, json!({"type": "perfectBound", "creep": "-1 pt", "paper": "custom", "paperWidth": "12 in", "paperHeight": "abc"}));
    let mut h = window(app);
    let others = |h: &egui_kittest::Harness<'_, DesignApp>| {
        let mut fields = kit::draft(h).fields.clone();
        fields.retain(|key, _| !key.contains("spaceBetween") && key != "status");
        fields
    };
    let before = others(&h);
    kit::type_into_named_like(&mut h, "Space Between Pages", 0, "3");
    kit::type_text(&mut h, "6 pt");
    assert_eq!(kit::draft(&h).s("spaceBetween"), "36 pt", "the text stays as typed");
    assert_eq!(others(&h), before);
    kit::key(&mut h, Key::Tab, Modifiers::NONE);
    let d = kit::draft(&h);
    assert!(d.s("spaceBetween").contains("mm") && (length(d, "spaceBetween").unwrap() - 36.0).abs() < 1e-6, "{}", d.s("spaceBetween"));
    assert_eq!(others(&h), before);
}

/// The dialog shows each time it is opened, however it was closed before.
#[test]
fn the_dialog_shows_again_after_cancel_and_escape() {
    let mut app = app(4);
    opened(&mut app, json!({}));
    let mut h = window(app);
    for round in ["Cancel", "Escape", "Cancel"] {
        assert!(kit::picker_shows(&h, "Booklet Type", "2-up Saddle Stitch"), "before {round}");
        if round == "Cancel" {
            kit::click(&mut h, BUTTON, "Cancel", 0);
        } else {
            kit::key(&mut h, Key::Escape, Modifiers::NONE);
        }
        assert!(h.state().ui.dialog.is_none(), "{round} closes it");
        open(h.state_mut(), &json!({})).unwrap();
        kit::steps(&mut h, 6);
    }
    assert!(kit::picker_shows(&h, "Booklet Type", "2-up Saddle Stitch"));
}

/// A script's options fill the fields; a paper the menu doesn't list is a custom size of it, and an option without a field, or
/// one that can't be read, is refused, not dropped.
#[test]
fn a_script_opens_the_dialog_with_options() {
    let mut empty = DesignApp::new_for_panel_tests(designcraft_engine::Session::new(), crate::Services::default());
    assert_eq!(open(&mut empty, &json!({})).unwrap_err(), "no document");
    assert!(empty.ui.dialog.is_none());

    let mut app = app(8);
    app.run("app.printBooklet", json!({"path": null, "type": "twoUp", "orientation": null, "paper": "letter - half", "margins": [1, 2, 3, 4]}))
        .unwrap();
    let d = draft_of(&app);
    assert_eq!((d.s("type").as_str(), d.s("paper").as_str()), ("twoUpConsecutive", CUSTOM));
    assert_eq!((length(d, "paperWidth"), length(d, "paperHeight"), length(d, "marginRight")), (Some(396.0), Some(612.0), Some(4.0)));
    app.run("app.printBooklet", json!({"path": null, "paper": "a4", "sequence": "odd", "spaceBetween": "10 mm", "signatureSize": 8})).unwrap();
    let params = sent(&mut app, false);
    assert_eq!((&params["paper"], &params["sequence"]), (&json!("A4"), &json!("odd")));
    assert_eq!(draft_of(&app).s("spaceBetween"), "10 mm");
    app.ui.dialog = None;
    for bad in [
        json!({"paper": [500]}),
        json!({"paper": "Foolscap"}),
        json!({"paper": true}),
        json!({"type": "zigzag"}),
        json!({"orientation": 1}),
        json!({"spaceBetween": "wide"}),
        json!({"creep": [1]}),
        json!({"margins": {"top": "wide"}}),
        json!({"signatureSize": 7.5}),
        json!({"pages": [1, 2]}),
        json!({"binding": "left"}),
        json!({"path": 42}),
        json!({"copies": 2}),
        json!({"colour": true}),
    ] {
        let key = bad.as_object().unwrap().keys().next().unwrap().clone();
        let why = app.run("app.printBooklet", bad.clone()).unwrap_err();
        assert!(why.contains(&key) && app.ui.dialog.is_none(), "{bad}: {why}");
    }
    let why = app.run("app.printBooklet", json!({"path": "booklet.pdf", "print": true, "dryRun": true})).unwrap_err();
    assert!(why.contains("can't be combined"), "{why}");
    app.run("app.printBooklet", json!({"print": true, "dryRun": true, "printer": "Office", "colorMode": "gray"})).unwrap();
}

/// A bare number is in the ruler unit, also one the control channel sets; an empty measure is 0.
#[test]
fn bare_numbers_are_in_the_ruler_unit() {
    let mut app = app(8);
    app.run("document.preferences", json!({"horizontalUnits": "millimeters"})).unwrap();
    app.ui.dialog = Some(draft(
        &app,
        json!({"type": "twoUpConsecutive", "paper": "custom", "paperWidth": 210, "paperHeight": "297", "orientation": "portrait", "spaceBetween": "10"}),
    ));
    let params = sent(&mut app, false);
    let near = |value: &Value, points: f64| (value.as_f64().unwrap() - points).abs() < 0.5;
    assert!(near(&params["paper"][0], 595.3) && near(&params["paper"][1], 841.9) && near(&params["spaceBetween"], 28.35), "{params}");
    set(&mut app, json!({"spaceBetween": 20}));
    assert!(near(&sent(&mut app, false)["spaceBetween"], 56.7));
    set(&mut app, json!({"spaceBetween": ""}));
    assert_eq!(sent(&mut app, false)["spaceBetween"], json!(0.0));
}

/// Until the user picks one, the orientation is the printer spread's, whatever it becomes.
#[test]
fn the_orientation_is_the_printer_spreads_until_one_is_picked() {
    let mut app = kit::app(1, false);
    app.run("file.new", json!({"width": 100, "height": 300, "pages": 4, "facingPages": false})).unwrap();
    opened(&mut app, json!({"paper": "A4", "type": "twoUpConsecutive"}));
    assert_eq!(sent(&mut app, false).get("orientation"), None);
    let mut h = window(app);
    assert!(kit::picker_shows(&h, "Orientation", "Portrait"), "a 200 x 300 pt spread is portrait");
    kit::type_and_commit_named_like(&mut h, "Space Between Pages", 0, "150 pt");
    wait(&mut h);
    assert!(kit::picker_shows(&h, "Orientation", "Landscape"));
    kit::pick_named_like(&mut h, "Orientation", 0, "Portrait");
    kit::type_and_commit_named_like(&mut h, "Space Between Pages", 0, "200 pt");
    wait(&mut h);
    assert!(kit::picker_shows(&h, "Orientation", "Portrait"));
    assert_eq!(sent(h.state_mut(), false)["orientation"], "portrait");
}

/// Opening the dialog over a Style Options dialog with a preview ends the preview, as that dialog's Cancel does.
#[test]
fn replacing_a_style_preview_restores_the_document() {
    let mut app = app(4);
    let before = app.session.doc().unwrap().doc.clone();
    app.session.begin_interaction("Style Options").unwrap();
    app.session.preview("style.paragraph.edit", json!({"name": designcraft_doc::BASIC_PARAGRAPH, "chars": {"size": 24}})).unwrap();
    let mut d = Dialog::new(
        "paragraphStyleOptions",
        json!({"name": designcraft_doc::BASIC_PARAGRAPH, "preview": true, "_previewed": {"chars": {"size": 24}}}),
    );
    crate::dialogs::record_preview_owner(&app, &mut d);
    app.ui.dialog = Some(d);
    assert_ne!(app.session.doc().unwrap().doc, before);
    app.run("app.printBooklet", json!({"path": null})).unwrap();
    assert_eq!(draft_of(&app).id, ID);
    assert_eq!(app.session.doc().unwrap().doc, before);
    assert!(app.session.doc().unwrap().interaction.is_none());
}
