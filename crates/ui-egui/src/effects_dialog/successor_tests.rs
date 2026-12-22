//! Successors, on the framework form, of the native Effects dialog tests the wave 4 cleanup parked: Use Global Light and the angle, the
//! dialog opening on the chosen effect with its preview, the angle dial and Blending's Mode. They run the real dialog host over an
//! installed framework (`table_layout_kit`).

use super::*;
use crate::dialogs::table_layout_kit as kit;
use designcraft_doc::{FeatherStop, GradientFeather};
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, vec2};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::{Value, json};

fn app_with_frame() -> (DesignApp, u64) {
    let mut app = kit::app(1, false);
    app.run("document.preferences", json!({"horizontalUnits": "inches", "verticalUnits": "inches"})).unwrap();
    let id = app.run("frame.create", json!({"rect": [100, 100, 300, 300]})).unwrap()["id"].as_u64().unwrap();
    app.run("object.fill", json!({"swatch": "[Paper]"})).unwrap();
    app.run("selection.set", json!({"ids": [id]})).unwrap();
    (app, id)
}

fn st<'a>(h: &'a mut egui_kittest::Harness<'static, DesignApp>) -> &'a mut DesignApp {
    h.state_mut()
}

fn fx(h: &egui_kittest::Harness<'static, DesignApp>, id: u64) -> designcraft_doc::Effects {
    h.state().session.doc().unwrap().doc.item(designcraft_doc::ItemId(id)).unwrap().effects.clone()
}

/// The effects dialog the menu command `command` opens, in the real host.
fn dialog(command: &str) -> (egui_kittest::Harness<'static, DesignApp>, u64) {
    let (mut app, id) = app_with_frame();
    crate::menus::activate(&mut app, command, &Value::Null);
    assert_eq!(app.ui.dialog.as_ref().map(|d| d.id.as_str()), Some(ID));
    (kit::harness_sized(app, vec2(1400.0, 1000.0)), id)
}

/// Successor of `the_angle_with_global_light_sets_the_global_light`: with Use Global Light on, the Angle is the document's global
/// light and stays editable: a change there is applied to the document with the effects.
#[test]
fn effects_form_angle_with_global_light_sets_the_global_light() {
    let (mut h, _) = dialog("object.dropShadow");
    set(st(&mut h).ui.dialog.as_mut().unwrap(), &["dropShadow", "globalLight"], json!(true));
    kit::steps(&mut h, 4);
    // The Angle field is named by its caption, "Angle:".
    let angle =
        h.query_all_by_label_contains("Angle").find(|n| kit::FIELD.contains(&n.accesskit_node().role())).unwrap_or_else(|| panic!("no Angle field"));
    assert!(!angle.accesskit_node().is_disabled(), "the Angle stays editable with Use Global Light");
    let d = st(&mut h).ui.dialog.as_mut().unwrap();
    d.fields.insert(GLOBAL_LIGHT.into(), json!(15.0));
    kit::steps(&mut h, 2);
    kit::click(&mut h, &[Role::Button], "OK", 0);
    assert!(h.state().ui.dialog.is_none());
    assert_eq!(h.state().session.doc().unwrap().doc.settings.global_light, 15.0);
}

/// Successor of `the_effects_dialog_opens_on_the_chosen_effect_previews_and_applies_once`: Object > Effects > Inner Shadow opens the
/// dialog on that page, its controls are named as InDesign's, the shadow is on the page while the dialog is open without an undo step,
/// Cancel takes it away, and a change then OK is one undo step.
#[test]
fn effects_form_opens_on_the_chosen_effect_previews_and_applies_once() {
    let (mut h, id) = dialog("object.innerShadow");
    let undo = |h: &egui_kittest::Harness<'static, DesignApp>| h.state().session.doc().unwrap().history.undo.len();
    let u0 = undo(&h);
    for t in [
        "Settings for:",
        "Transparency",
        "Inner Shadow",
        "Drop Shadow",
        "Blending",
        "Position",
        "Distance:",
        "Angle:",
        "Use Global Light",
        "Options",
        "Size:",
        "Choke:",
        "Preview",
    ] {
        assert!(kit::shows(&h, t) || h.query_all_by_label_contains(t).next().is_some(), "{t}");
    }
    let distance =
        h.query_all_by_role(Role::TextInput).chain(h.query_all_by_role(Role::SpinButton)).filter_map(|n| n.value()).any(|v| v.contains("0.0972 in"));
    assert!(distance, "the distance is in inches");
    // Preview: the shadow is on the page while the dialog is open, without an undo step.
    kit::steps(&mut h, 3);
    assert!(fx(&h, id).inner_shadow.on);
    assert_eq!(undo(&h), u0);
    // Cancel: as before.
    kit::click(&mut h, &[Role::Button], "Cancel", 0);
    assert!(!fx(&h, id).inner_shadow.on);
    assert_eq!(undo(&h), u0);
    // Again, with a change, then OK: one undo step.
    crate::menus::activate(st(&mut h), "object.innerShadow", &Value::Null);
    kit::steps(&mut h, 3);
    let d = st(&mut h).ui.dialog.as_mut().unwrap();
    set(d, &["innerShadow", "size"], json!(9.0));
    d.fields.insert("opacity".into(), json!(0.8));
    kit::steps(&mut h, 3);
    kit::click(&mut h, &[Role::Button], "OK", 0);
    assert!(h.state().ui.dialog.is_none());
    let e = fx(&h, id);
    assert!(e.inner_shadow.on && e.inner_shadow.size == 9.0);
    assert_eq!(undo(&h), u0 + 1, "one undo step");
    assert!((h.state().session.doc().unwrap().doc.item(designcraft_doc::ItemId(id)).unwrap().opacity - 0.8).abs() < 1e-6);
    st(&mut h).run("edit.undo", json!({})).unwrap();
    assert!(!fx(&h, id).inner_shadow.on);
}

/// Successor of `shadows_and_glows_have_a_blend_mode`: Drop Shadow and Outer Glow have InDesign's Mode under Blending (Multiply and
/// Screen to start); a mode picked there is what OK applies.
#[test]
fn effects_form_shadows_and_glows_have_a_blend_mode() {
    let (mut h, id) = dialog("object.dropShadow");
    assert!(kit::shows(&h, "Mode:") || h.query_all_by_label_contains("Mode").next().is_some());
    assert!(h.query_all_by_value("Multiply").next().is_some() || kit::shows(&h, "Multiply"), "Multiply to start");
    kit::click(&mut h, &[Role::Button], "Cancel", 0);
    open(st(&mut h), "outerGlow").unwrap();
    kit::steps(&mut h, 4);
    assert!(h.query_all_by_value("Screen").next().is_some() || kit::shows(&h, "Screen"), "Screen to start");
    set(st(&mut h).ui.dialog.as_mut().unwrap(), &["outerGlow", "mode"], json!("Normal"));
    kit::steps(&mut h, 3);
    kit::click(&mut h, &[Role::Button], "OK", 0);
    assert!(h.state().ui.dialog.is_none());
    let e = fx(&h, id);
    assert!(e.outer_glow.on);
    assert_eq!(e.outer_glow.mode, designcraft_color::BlendMode::Normal);
}

/// The angle control of the open dialog: the node named like `Angle` that can be turned (a slider or a spin button).
fn angle_node(h: &egui_kittest::Harness<'static, DesignApp>) -> egui::Rect {
    h.query_all_by_label_contains("Angle")
        .find(|n| matches!(n.accesskit_node().role(), Role::Slider | Role::SpinButton | Role::Unknown))
        .unwrap_or_else(|| panic!("no angle control"))
        .rect()
}

/// Successor of `the_angle_dial_points_at_the_pointer` (the dial's own geometry is the framework component's; here the dialog): a click
/// at the left edge of the Angle dial makes it 180 and one above it 90, as InDesign's.
#[test]
fn effects_form_angle_dial_points_at_the_pointer() {
    let (mut h, _) = dialog("object.dropShadow");
    let rect = angle_node(&h);
    let c = rect.center();
    let r = rect.width().min(rect.height()) / 2.0 - 2.0;
    for (at, want) in [(egui::pos2(c.x - r, c.y), 180.0), (egui::pos2(c.x, c.y - r), 90.0), (egui::pos2(c.x + r, c.y), 0.0)] {
        kit::click_at(&mut h, at);
        let got = kit::draft(&h).fields["fx"]["dropShadow"]["angle"].as_f64().unwrap_or(f64::NAN);
        assert!((got - want).abs() <= 2.0, "a click at {at:?} sets {want}: {got}");
    }
}

/// Successor of `the_angle_dial_turns_with_the_keyboard`: with the Angle dial focused the arrows turn it by one degree (Shift: ten),
/// coming round at 180.
#[test]
fn effects_form_angle_dial_turns_with_the_keyboard() {
    let (mut h, _) = dialog("object.dropShadow");
    set(st(&mut h).ui.dialog.as_mut().unwrap(), &["dropShadow", "angle"], json!(175.0));
    kit::steps(&mut h, 3);
    let at = angle_node(&h).center();
    kit::click_at(&mut h, at);
    set(st(&mut h).ui.dialog.as_mut().unwrap(), &["dropShadow", "angle"], json!(175.0));
    kit::steps(&mut h, 3);
    let angle = |h: &egui_kittest::Harness<'static, DesignApp>| kit::draft(h).fields["fx"]["dropShadow"]["angle"].as_f64().unwrap();
    kit::key(&mut h, Key::ArrowRight, Modifiers::NONE);
    assert_eq!(angle(&h), 176.0);
    kit::key(&mut h, Key::ArrowUp, Modifiers::SHIFT);
    assert_eq!(angle(&h), -174.0, "past 180 it comes round to -174");
    kit::key(&mut h, Key::ArrowLeft, Modifiers::SHIFT);
    kit::key(&mut h, Key::ArrowDown, Modifiers::NONE);
    assert_eq!(angle(&h), 175.0);
    assert_eq!(wrap_angle(-180.0), 180.0);
    assert_eq!(wrap_angle(540.0), 180.0);
}

/// For a group the Transparency page has Isolate Blending and Knockout Group, which OK sets with the other edits in one undo
/// step; for an object that is no group it has neither.
#[test]
fn effects_form_sets_a_groups_options_with_its_other_edits() {
    let (mut app, a) = app_with_frame();
    let b = app.run("frame.create", json!({"rect": [400, 100, 500, 200]})).unwrap()["id"].as_u64().unwrap();
    let group = app.run("object.group", json!({"ids": [a, b]})).unwrap()["id"].as_u64().unwrap();
    app.run("selection.set", json!({"ids": [group]})).unwrap();
    open(&mut app, "transparency").unwrap();
    let mut h = kit::harness_sized(app, vec2(1400.0, 1000.0));
    let u0 = kit::undo_steps(&h);
    for option in ["Isolate Blending", "Knockout Group"] {
        kit::click(&mut h, &[Role::CheckBox], option, 0);
    }
    kit::type_and_commit(&mut h, "Opacity:", 0, "40");
    kit::click(&mut h, &[Role::Button], "OK", 0);
    assert!(h.state().ui.dialog.is_none());
    let it = h.state().session.doc().unwrap().doc.item(designcraft_doc::ItemId(group)).unwrap().clone();
    assert!(it.isolate && it.knockout && it.opacity < 0.5, "{} {} {}", it.isolate, it.knockout, it.opacity);
    assert_eq!(kit::undo_steps(&h), u0 + 1, "one undo step");
    st(&mut h).run("selection.set", json!({"ids": [a]})).unwrap();
    open(st(&mut h), "transparency").unwrap();
    kit::steps(&mut h, 4);
    assert!(h.query_all_by_label_contains("Knockout Group").next().is_none(), "a frame has no group options");
}

/// The notes the dialog shows under a blend mode: the caution for a spot color, and the advice about the blend space.
fn blend_notes(h: &egui_kittest::Harness<'static, DesignApp>) -> (Option<String>, bool) {
    let caution = h
        .query_all_by_label_contains("unwanted colors")
        .next()
        .and_then(|n| n.accesskit_node().label().map(|l| l.to_string()).or_else(|| n.value().map(|v| v.to_string())));
    (caution, h.query_all_by_label_contains("blend space changes").next().is_some())
}

/// What is said aloud over a few frames.
fn said(h: &mut egui_kittest::Harness<'static, DesignApp>) -> Vec<String> {
    let mut said = Vec::new();
    for _ in 0..4 {
        kit::steps(h, 1);
        said.extend(craft_ui::runtime::frame::take_output(&h.ctx).announcements);
    }
    said
}

/// A blend mode that can add unwanted colors to a spot color has a caution under it, said aloud when an edit brings it;
/// Difference and Exclusion have the blend space advice, with or without a spot color. A spot color converted to process
/// has no caution.
#[test]
fn effects_form_cautions_a_blend_mode_on_a_spot_color() {
    let (mut app, id) = app_with_frame();
    app.run("swatch.create", json!({"name": "Brand Gold", "spot": true, "color": {"c": 0, "m": 40, "y": 80, "k": 10}})).unwrap();
    app.run("object.fill", json!({"swatch": "Brand Gold"})).unwrap();
    open(&mut app, "transparency").unwrap();
    let mut h = kit::harness_sized(app, vec2(1400.0, 1000.0));
    for (mode, cautioned, advised) in
        [("Difference", true, true), ("Multiply", false, false), ("Luminosity", true, false), ("Normal", false, false), ("Exclusion", true, true)]
    {
        let _ = said(&mut h);
        let d = st(&mut h).ui.dialog.as_mut().unwrap();
        d.fields.insert("blend".into(), json!(mode));
        mark_edited(d, &["blend"]);
        let heard: Vec<String> = said(&mut h).into_iter().filter(|s| s.starts_with("Caution:")).collect();
        let (caution, advice) = blend_notes(&h);
        assert_eq!((caution.is_some(), advice), (cautioned, advised), "{mode}: {caution:?}");
        assert_eq!(heard.len(), usize::from(cautioned), "{mode}: {heard:?}");
        assert!(caution.is_none_or(|c| c.starts_with(mode) && c.contains("Brand Gold") && heard[0].contains(&c)), "{mode}: {heard:?}");
    }
    kit::click(&mut h, &[Role::Button], "OK", 0);
    let blend = h.state().session.doc().unwrap().doc.item(designcraft_doc::ItemId(id)).unwrap().blend;
    assert_eq!(blend, designcraft_color::BlendMode::Exclusion, "a caution never refuses the mode");
    // The mode stands as the dialog opens: the caution is shown, and not said as if an edit had brought it.
    open(st(&mut h), "transparency").unwrap();
    let heard = said(&mut h);
    assert!(blend_notes(&h).0.is_some() && !heard.iter().any(|s| s.starts_with("Caution:")), "{heard:?}");
    kit::click(&mut h, &[Role::Button], "Cancel", 0);
    st(&mut h).run("ink.options", json!({"ink": "Brand Gold", "toProcess": true})).unwrap();
    open(st(&mut h), "transparency").unwrap();
    kit::steps(&mut h, 4);
    assert_eq!(blend_notes(&h), (None, true), "converted to process");
}

/// An effect's own Mode has the caution on its own page only, while the effect is on; OK sets it all the same.
#[test]
fn effects_form_cautions_an_effects_mode_on_its_page() {
    let (mut app, id) = app_with_frame();
    app.run("swatch.create", json!({"name": "Brand Gold", "spot": true, "color": {"c": 0, "m": 40, "y": 80, "k": 10}})).unwrap();
    app.run("object.fill", json!({"swatch": "Brand Gold"})).unwrap();
    open(&mut app, "dropShadow").unwrap();
    let mut h = kit::harness_sized(app, vec2(1400.0, 1000.0));
    assert_eq!(blend_notes(&h), (None, false), "a shadow starts in Multiply");
    set(st(&mut h).ui.dialog.as_mut().unwrap(), &["dropShadow", "mode"], json!("Exclusion"));
    kit::steps(&mut h, 4);
    let (caution, advice) = blend_notes(&h);
    assert!(advice && caution.is_some_and(|c| c.starts_with("Exclusion") && c.contains("Brand Gold")));
    for (page, on, noted) in [("transparency", true, false), ("dropShadow", false, false), ("dropShadow", true, true)] {
        let d = st(&mut h).ui.dialog.as_mut().unwrap();
        d.fields.insert("page".into(), json!(page));
        set(d, &["dropShadow", "on"], json!(on));
        kit::steps(&mut h, 4);
        let (caution, advice) = blend_notes(&h);
        assert_eq!((caution.is_some(), advice), (noted, noted), "{page}, shadow on: {on}");
    }
    kit::click(&mut h, &[Role::Button], "OK", 0);
    assert_eq!(fx(&h, id).drop_shadow.mode, designcraft_color::BlendMode::Exclusion);
}

/// Sends `events` one a frame: what is said aloud meanwhile and just after.
fn send(h: &mut egui_kittest::Harness<'static, DesignApp>, events: &[Event]) -> Vec<String> {
    let mut heard = Vec::new();
    for event in events {
        kit::event(h, event.clone());
        heard.extend(craft_ui::runtime::frame::take_output(&h.ctx).announcements);
    }
    heard.extend(said(h));
    heard
}

fn press(h: &mut egui_kittest::Harness<'static, DesignApp>, key: Key, modifiers: Modifiers) -> Vec<String> {
    let [down, up] = [true, false].map(|pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
    send(h, &[down, up, Event::ModifiersChanged(Modifiers::NONE)])
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

/// A drag from `from` to `to`, up to its release.
fn held(from: Pos2, to: Pos2) -> Vec<Event> {
    let moves = (1..=8).map(|step| Event::PointerMoved(from.lerp(to, step as f32 / 8.0)));
    [Event::PointerMoved(from), button(from, true)].into_iter().chain(moves).collect()
}

fn drag(h: &mut egui_kittest::Harness<'static, DesignApp>, from: Pos2, to: Pos2) -> Vec<String> {
    let mut events = held(from, to);
    events.push(button(to, false));
    send(h, &events)
}

/// The middle of the stop, midpoint or control named `name`.
fn at(h: &egui_kittest::Harness<'static, DesignApp>, name: &str) -> Pos2 {
    h.query_all_by_label(name).next().unwrap_or_else(|| panic!("no {name}")).rect().center()
}

/// The name of what holds the keyboard.
fn focused(h: &egui_kittest::Harness<'static, DesignApp>) -> String {
    let root = h.queryable_node();
    root.children_recursive()
        .find(|node| node.accesskit_node().is_focused())
        .and_then(|node| node.accesskit_node().label().map(|label| label.to_string()))
        .unwrap_or_default()
}

/// The gradient feather stops of the open dialog's draft.
fn drafted_stops(h: &egui_kittest::Harness<'static, DesignApp>) -> Vec<FeatherStop> {
    serde_json::from_value::<GradientFeather>(kit::draft(h).fields["fx"]["gradientFeather"].clone()).unwrap().opacity_stops()
}

fn alike(stops: &[FeatherStop], want: &[(f32, f32, f32)]) -> bool {
    let near = |s: &FeatherStop, w: &(f32, f32, f32)| (s.location - w.0).abs() + (s.opacity - w.1).abs() + (s.midpoint - w.2).abs() < 1e-3;
    stops.len() == want.len() && stops.iter().zip(want).all(|(s, w)| near(s, w))
}

/// Whether the page has the line that says why a stop stayed; the same words said aloud are another node.
fn says_two_stops(h: &egui_kittest::Harness<'static, DesignApp>) -> bool {
    h.query_all_by_label(form::stops::TWO_STOPS).any(|node| node.accesskit_node().role() == Role::Label)
}

/// The gradient feather's stops by pointer: a click below the ramp adds one where the gradient is, its fields and the
/// diamonds change it, and dragged off the ramp it goes, except one of the last two, which stays and says why.
#[test]
fn effects_form_gradient_stops_are_added_changed_and_removed_by_pointer() {
    let (mut h, id) = dialog("object.gradientFeather");
    let u0 = kit::undo_steps(&h);
    let (first, last) = (at(&h, "Opacity stop 1 of 2"), at(&h, "Opacity stop 2 of 2"));
    let heard =
        send(&mut h, &[Event::PointerMoved(first.lerp(last, 0.5)), button(first.lerp(last, 0.5), true), button(first.lerp(last, 0.5), false)]);
    let added = drafted_stops(&h);
    assert!(heard.iter().any(|s| s == "Stop added"), "{heard:?}");
    assert!(added.len() == 3 && added[0].opacity > added[1].opacity && added[1].opacity > added[2].opacity, "{added:?}");

    // The new stop is selected, so the fields are its.
    kit::type_and_commit(&mut h, "Opacity", 0, "90");
    kit::type_and_commit(&mut h, "Location", 0, "20");
    let diamond = at(&h, "Opacity midpoint 2");
    drag(&mut h, diamond, diamond - vec2((last.x - first.x) * 0.2, 0.0));
    let shaped = drafted_stops(&h);
    assert!(alike(&shaped[..1], &[(0.0, 1.0, 0.5)]) && (shaped[1].location, shaped[1].opacity) == (0.2, 0.9), "{shaped:?}");
    assert!(shaped[1].midpoint < 0.5 && fx(&h, id).gradient_feather.opacity_stops() == shaped, "the preview has them: {shaped:?}");

    let off = vec2(0.0, 200.0);
    let middle = at(&h, "Opacity stop 2 of 3");
    let heard = drag(&mut h, middle, middle + off);
    let left = drafted_stops(&h);
    assert!(heard.iter().any(|s| s == "Stop removed") && left.len() == 2, "{heard:?} {left:?}");
    assert!(!says_two_stops(&h));
    let end = at(&h, "Opacity stop 2 of 2");
    let heard = drag(&mut h, end, end + off);
    assert_eq!(heard.iter().filter(|s| *s == form::stops::TWO_STOPS).count(), 1, "{heard:?}");
    assert!(says_two_stops(&h) && drafted_stops(&h) == left);
    kit::click(&mut h, &[Role::Button], "Reverse Gradient", 0);
    assert!(!says_two_stops(&h), "until the next edit");

    assert_eq!(kit::undo_steps(&h), u0, "the document waits for OK");
    kit::click(&mut h, &[Role::Button], "Cancel", 0);
    assert!(!fx(&h, id).gradient_feather.on);
}

/// A drag of a stop shows on the page as it goes and is one change of the draft, at its end. Escape in the middle of it
/// ends the drag, not the dialog, and leaves nothing edited.
#[test]
fn effects_form_a_drag_of_a_stop_is_one_edit() {
    let (mut h, id) = dialog("object.gradientFeather");
    kit::steps(&mut h, 3);
    let u0 = kit::undo_steps(&h);
    let place = |h: &egui_kittest::Harness<'static, DesignApp>| fx(h, id).gradient_feather.opacity_stops()[0].location;
    let from = at(&h, "Opacity stop 1 of 2");
    let to = from.lerp(at(&h, "Opacity stop 2 of 2"), 0.4);
    let before = kit::draft(&h).fields["fx"].clone();
    let sent = params(kit::draft(&h));

    send(&mut h, &held(from, to));
    assert!(place(&h) > 0.0, "the page follows the drag");
    assert_eq!(kit::draft(&h).fields["fx"], before, "the draft waits for its end");
    press(&mut h, Key::Escape, Modifiers::NONE);
    send(&mut h, &[button(to, false)]);
    assert_eq!(params(kit::draft(&h)), sent, "a cancelled drag is no edit");
    assert_eq!(place(&h), 0.0);

    let mut drafts = vec![before];
    for event in held(from, to).into_iter().chain([button(to, false)]) {
        send(&mut h, &[event]);
        let now = &kit::draft(&h).fields["fx"];
        if drafts.last() != Some(now) {
            drafts.push(now.clone());
        }
    }
    assert_eq!(drafts.len(), 2, "one change");
    assert_eq!(kit::undo_steps(&h), u0);
    kit::click(&mut h, &[Role::Button], "OK", 0);
    assert!(place(&h) > 0.0);
    assert_eq!(kit::undo_steps(&h), u0 + 1, "one undo step");
}

/// The stop editor by keyboard alone: Tab reaches it as one stop, its keys add, move, pick and remove, Enter goes to a
/// stop's fields and Tab on to Reverse Gradient, and Escape cancels the dialog.
#[test]
fn effects_form_gradient_stops_are_edited_by_keyboard() {
    let (mut h, id) = dialog("object.gradientFeather");
    let u0 = kit::undo_steps(&h);
    let tab_to = |h: &mut egui_kittest::Harness<'static, DesignApp>, name: &str| {
        for _ in 0..60 {
            if focused(h) == name {
                return;
            }
            press(h, Key::Tab, Modifiers::NONE);
        }
        panic!("Tab does not reach {name}");
    };
    tab_to(&mut h, "Opacity stop 1 of 2");
    let heard = press(&mut h, Key::Insert, Modifiers::NONE);
    assert!(heard.iter().any(|s| s == "Stop added"), "{heard:?}");
    assert_eq!(focused(&h), "Opacity stop 2 of 3");
    let start = drafted_stops(&h)[1].location;
    press(&mut h, Key::ArrowRight, Modifiers::NONE);
    let near = drafted_stops(&h)[1].location;
    press(&mut h, Key::ArrowRight, Modifiers::SHIFT);
    let far = drafted_stops(&h)[1].location;
    assert!(near > start && far - near > near - start, "{start} {near} {far}");
    press(&mut h, Key::Plus, Modifiers::NONE);
    assert_eq!(focused(&h), "Opacity midpoint 2");
    press(&mut h, Key::ArrowLeft, Modifiers::NONE);
    assert!(drafted_stops(&h)[1].midpoint < 0.5);
    press(&mut h, Key::Minus, Modifiers::NONE);

    let heard = press(&mut h, Key::Delete, Modifiers::NONE);
    let left = drafted_stops(&h);
    assert!(heard.iter().any(|s| s == "Stop removed") && left.len() == 2, "{heard:?} {left:?}");
    let heard = press(&mut h, Key::Delete, Modifiers::NONE);
    assert!(heard.iter().any(|s| s == form::stops::TWO_STOPS) && says_two_stops(&h), "{heard:?}");
    assert_eq!(drafted_stops(&h), left);

    press(&mut h, Key::Enter, Modifiers::NONE);
    assert_eq!(focused(&h), "Opacity");
    tab_to(&mut h, "Location");
    tab_to(&mut h, "Reverse Gradient");
    press(&mut h, Key::Space, Modifiers::NONE);
    assert!(drafted_stops(&h)[0].opacity < left[0].opacity, "Space presses it");
    press(&mut h, Key::Escape, Modifiers::NONE);
    assert!(h.state().ui.dialog.is_none());
    assert!(!fx(&h, id).gradient_feather.on && kit::undo_steps(&h) == u0);
}

/// Over objects with different stops the editor shows the first one's. Another setting leaves each object its own
/// stops; Reverse Gradient, an edit of the stops, gives them all the first one's, mirrored with their midpoints. A
/// radial gradient has no Angle.
#[test]
fn effects_form_sets_gradient_stops_on_every_object_only_once_edited() {
    let (mut app, a) = app_with_frame();
    let b = app.run("frame.create", json!({"rect": [400, 100, 500, 200]})).unwrap()["id"].as_u64().unwrap();
    let three = json!([{"location": 0, "opacity": 100}, {"location": 70, "opacity": 30, "midpoint": 30}, {"location": 100, "opacity": 0}]);
    app.run("object.gradientFeather", json!({"ids": [a], "stops": three})).unwrap();
    app.run("object.gradientFeather", json!({"ids": [b], "start": 20, "end": 80})).unwrap();
    app.run("selection.set", json!({"ids": [a, b]})).unwrap();
    crate::menus::activate(&mut app, "object.gradientFeather", &Value::Null);
    let mut h = kit::harness_sized(app, vec2(1400.0, 1000.0));
    let stops = |h: &egui_kittest::Harness<'static, DesignApp>, id: u64| fx(h, id).gradient_feather.opacity_stops();
    let (of_a, of_b) = ([(0.0, 1.0, 0.5), (0.7, 0.3, 0.3), (1.0, 0.0, 0.5)], [(0.0, 0.2, 0.5), (1.0, 0.8, 0.5)]);

    at(&h, "Opacity stop 3 of 3");
    assert!(h.query_all_by_label_contains("Angle").next().is_some());
    kit::pick(&mut h, "Type:", "Radial");
    assert!(h.query_all_by_label_contains("Angle").next().is_none(), "a radial gradient has no angle");
    kit::click(&mut h, &[Role::Button], "OK", 0);
    assert!(fx(&h, a).gradient_feather.radial && fx(&h, b).gradient_feather.radial);
    assert!(alike(&stops(&h, a), &of_a) && alike(&stops(&h, b), &of_b), "{:?} {:?}", stops(&h, a), stops(&h, b));

    crate::menus::activate(st(&mut h), "object.gradientFeather", &Value::Null);
    kit::steps(&mut h, 4);
    kit::click(&mut h, &[Role::Button], "Reverse Gradient", 0);
    kit::click(&mut h, &[Role::Button], "OK", 0);
    let mirrored = [(0.0, 0.0, 0.7), (0.3, 0.3, 0.5), (1.0, 1.0, 0.5)];
    assert!(alike(&stops(&h, a), &mirrored) && alike(&stops(&h, b), &mirrored), "{:?} {:?}", stops(&h, a), stops(&h, b));
    st(&mut h).run("edit.undo", json!({})).unwrap();
    assert!(alike(&stops(&h, a), &of_a) && alike(&stops(&h, b), &of_b), "one undo step");
}

/// Object Style Options has the same stop editor, and OK gives the style its stops.
#[test]
fn object_style_options_edit_a_gradient_feathers_stops() {
    let (mut app, _) = app_with_frame();
    app.run("style.object.create", json!({"name": "Faded", "fromSelection": false, "effects": {"gradientFeather": {"on": true}}})).unwrap();
    crate::object_style_dialog::open_edit(&mut app, "Faded").unwrap();
    app.ui.dialog.as_mut().unwrap().fields.insert("page".into(), json!("gradientFeather"));
    let mut h = kit::harness_sized(app, vec2(1400.0, 1000.0));
    let (first, last) = (at(&h, "Opacity stop 1 of 2"), at(&h, "Opacity stop 2 of 2"));
    kit::click_at(&mut h, first.lerp(last, 0.5));
    kit::click(&mut h, &[Role::Button], "Reverse Gradient", 0);
    kit::click(&mut h, &[Role::Button], "OK", 0);
    assert!(h.state().ui.dialog.is_none());
    let styles = &h.state().session.doc().unwrap().doc.styles;
    let stops = styles.object_style("Faded").unwrap().effects.as_ref().unwrap().gradient_feather.opacity_stops();
    assert!(stops.len() == 3 && stops[0].opacity < stops[1].opacity && stops[1].opacity < stops[2].opacity, "{stops:?}");
}

/// At the most stops a gradient feather has, the page says why a click on the ramp and Insert add none.
#[test]
fn effects_form_says_when_no_stop_can_be_added() {
    let (mut app, id) = app_with_frame();
    let most = *designcraft_doc::FEATHER_STOPS.end();
    // One less, bunched up at the left so that the right half of the ramp is free.
    let stops: Vec<Value> = (0..most - 1).map(|i| json!({"location": i, "opacity": 50})).collect();
    app.run("object.gradientFeather", json!({"ids": [id], "stops": stops})).unwrap();
    crate::menus::activate(&mut app, "object.gradientFeather", &Value::Null);
    let mut h = kit::harness_sized(app, vec2(1400.0, 1000.0));
    let says = |h: &egui_kittest::Harness<'static, DesignApp>| {
        h.query_all_by_label(form::stops::FULL).any(|node| node.accesskit_node().role() == Role::Label)
    };
    assert!(!says(&h));
    // The page shows the first stop at 0 % and the last at `most - 2` %.
    let (first, last) = (at(&h, &format!("Opacity stop 1 of {}", most - 1)), at(&h, &format!("Opacity stop {0} of {0}", most - 1)));
    let free = first.lerp(last, 80.0 / (most - 2) as f32);
    let heard = send(&mut h, &[Event::PointerMoved(free), button(free, true), button(free, false)]);
    assert!(drafted_stops(&h).len() == most && heard.iter().any(|s| s == form::stops::FULL), "{heard:?}");
    assert!(says(&h));
    press(&mut h, Key::Insert, Modifiers::NONE);
    assert!(drafted_stops(&h).len() == most && says(&h), "Insert adds none, and the page still says why");
    press(&mut h, Key::Delete, Modifiers::NONE);
    assert!(drafted_stops(&h).len() == most - 1 && !says(&h));
}

/// The Angle of a gradient feather whose line was drawn with the tool turns it: in the Effects dialog and in Object
/// Style Options, which gives the style all its effects at once.
#[test]
fn an_angle_replaces_the_line_of_a_gradient_feather_in_both_dialogs() {
    let (mut app, id) = app_with_frame();
    app.run("object.gradientFeather", json!({"ids": [id], "from": [100, 100], "to": [300, 100]})).unwrap();
    app.run("style.object.create", json!({"name": "Drawn"})).unwrap();
    crate::menus::activate(&mut app, "object.gradientFeather", &Value::Null);
    let mut h = kit::harness_sized(app, vec2(1400.0, 1000.0));
    kit::type_and_commit(&mut h, "Angle:", 0, "45");
    kit::click(&mut h, &[Role::Button], "OK", 0);
    let turned = fx(&h, id).gradient_feather;
    assert!(turned.vector.is_none() && turned.angle == 45.0, "{turned:?}");

    let style = |h: &egui_kittest::Harness<'static, DesignApp>| {
        h.state().session.doc().unwrap().doc.styles.object_style("Drawn").unwrap().effects.clone().unwrap().gradient_feather
    };
    assert!(style(&h).vector.is_some());
    crate::object_style_dialog::open_edit(st(&mut h), "Drawn").unwrap();
    st(&mut h).ui.dialog.as_mut().unwrap().fields.insert("page".into(), json!("gradientFeather"));
    kit::steps(&mut h, 4);
    kit::type_and_commit(&mut h, "Angle:", 0, "45");
    kit::click(&mut h, &[Role::Button], "OK", 0);
    assert!(style(&h).vector.is_none() && style(&h).angle == 45.0, "{:?}", style(&h));
}
