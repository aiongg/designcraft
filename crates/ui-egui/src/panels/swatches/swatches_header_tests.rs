use egui::vec2;
use egui_kittest::{Harness, kittest::Queryable};
use serde_json::json;

use super::list::{picked_swatch, set_tint};
use super::{names_swatch, show};
use crate::DesignApp;

fn harness(app: DesignApp) -> Harness<'static, DesignApp> {
    crate::test_window::builder().with_size(vec2(300.0, 520.0)).build_ui_state(
        |ui, app: &mut DesignApp| {
            let id = egui::Id::unique("test_fonts");
            if ui.data(|d| d.get_temp::<bool>(id)).is_none() {
                crate::theme::install_fonts(ui.ctx(), "");
                ui.data_mut(|d| d.insert_temp(id, true));
                return;
            }
            show(app, ui);
        },
        app,
    )
}

fn items(app: &DesignApp) -> Vec<designcraft_doc::Item> {
    let st = app.session.doc().unwrap();
    st.selection.items.iter().map(|id| st.doc.item(*id).unwrap().clone()).collect()
}

#[test]
fn swatches_go_to_the_fill_or_stroke_in_front_and_the_bottom_row_deletes_the_one_clicked() {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({})).unwrap();
    app.run("frame.create", json!({"rect": [36, 36, 200, 200], "content": "unassigned"})).unwrap();
    app.run("swatch.create", json!({"name": "Brand", "color": "#108080"})).unwrap();
    let mut h = harness(app);
    h.run_steps(3);
    // Fill in front: a swatch is the fill.
    h.get_by(|n| n.label().is_some_and(|l| crate::panels::swatches::names_swatch(&l, "C=0 M=100 Y=0 K=0"))).click();
    h.run_steps(2);
    assert_eq!(items(h.state())[0].fill.swatch, "C=0 M=100 Y=0 K=0");
    // A click on the Stroke box brings it to the front; the next swatch is the stroke.
    h.get_by_label("Stroke").click();
    h.run_steps(2);
    assert!(h.state().ui.stroke_front);
    h.get_by(|n| n.label().is_some_and(|l| crate::panels::swatches::names_swatch(&l, "C=100 M=0 Y=0 K=0"))).click();
    h.run_steps(2);
    let it = &items(h.state())[0];
    assert_eq!((it.fill.swatch.as_str(), it.stroke.swatch.as_str()), ("C=0 M=100 Y=0 K=0", "C=100 M=0 Y=0 K=0"));
    // Formatting affects text, from the panel, for a text frame.
    let frame = h.state().session.doc().unwrap().selection.items.clone();
    h.state_mut().run("frame.create", json!({"rect": [220, 36, 380, 200], "content": "text", "text": "One"})).unwrap();
    let text = h.state().session.doc().unwrap().doc.spreads[0].items.last().unwrap().id;
    h.state_mut().run("selection.set", json!({"ids": [text.0]})).unwrap();
    h.run_steps(2);
    h.get_by_label("Formatting affects text (J)").click();
    h.run_steps(2);
    assert!(h.state().ui.formatting_affects_text);
    h.get_by_label("Formatting affects container (J)").click();
    h.run_steps(2);
    assert!(!h.state().ui.formatting_affects_text);
    h.state_mut().run("selection.set", json!({"ids": [frame[0].0]})).unwrap();
    h.run_steps(2);
    // Delete Swatch removes the swatch last clicked.
    h.get_by(|n| n.label().is_some_and(|l| crate::panels::swatches::names_swatch(&l, "Brand"))).click();
    h.run_steps(2);
    // The click made it the stroke; a swatch in use would ask what replaces it.
    h.state_mut().run("object.stroke", json!({"swatch": "[Black]"})).unwrap();
    h.run_steps(2);
    h.get_by_label("Delete Swatch").click();
    h.run_steps(2);
    assert!(h.state().session.doc().unwrap().doc.swatch("Brand").is_none());
}

/// The course's chapter 23: a swatch added as "C=14 M=8 Y=95 K=0" is renamed in the panel by
/// clicking it, then clicking its name again: the name becomes a field, and Enter renames the
/// swatch (and what uses it). A double-click still opens Swatch Options, Escape keeps the name,
/// and [Black] can't be renamed.
#[test]
fn a_second_click_on_the_picked_swatch_renames_it_in_place() {
    use egui::accesskit::Role;
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({})).unwrap();
    app.run("frame.create", json!({"rect": [36, 36, 200, 200], "content": "unassigned"})).unwrap();
    let added = app.run("swatch.create", json!({"color": {"c": 14, "m": 8, "y": 95, "k": 0}})).unwrap()["name"].as_str().unwrap().to_string();
    assert_eq!(added, "C=14 M=8 Y=95 K=0");
    // Frames 50 ms apart: the double-click time is six of them.
    let mut h = crate::test_window::builder().with_size(vec2(300.0, 520.0)).with_step_dt(0.05).build_ui_state(
        |ui, app: &mut DesignApp| {
            let id = egui::Id::unique("test_fonts");
            if ui.data(|d| d.get_temp::<bool>(id)).is_none() {
                crate::theme::install_fonts(ui.ctx(), "");
                ui.data_mut(|d| d.insert_temp(id, true));
                return;
            }
            show(app, ui);
        },
        app,
    );
    h.run_steps(3);
    // The panel's own fields (Tint); renaming adds one.
    let fields = h.query_all_by_role(Role::TextInput).count();
    let field = |h: &Harness<'_, DesignApp>| h.query_all_by_role(Role::TextInput).count() > fields;
    let has = |h: &Harness<'_, DesignApp>, n: &str| h.state().session.doc().unwrap().doc.swatch(n).is_some();
    let name_at = |h: &Harness<'_, DesignApp>, name: &str| {
        let row = h.query_all_by(|n| n.label().is_some_and(|l| names_swatch(&l, name))).next().expect("the swatch's row");
        row.rect().left_center() + vec2(40.0, 0.0)
    };
    let click = |h: &mut Harness<'_, DesignApp>, at: egui::Pos2| {
        h.hover_at(at);
        h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE });
        h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE });
        h.step();
    };
    // A click on the name: applied, and picked.
    let at = name_at(&h, &added);
    click(&mut h, at);
    h.run_steps(10);
    assert_eq!(items(h.state())[0].fill.swatch, added);
    assert!(!field(&h));
    // Again, after the double-click time: the name is a field, with the name selected.
    click(&mut h, at);
    h.run_steps(10);
    assert!(field(&h), "the name is a field");
    h.event(egui::Event::Text("Lemon Yellow Sun".into()));
    h.step();
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(has(&h, "Lemon Yellow Sun") && !has(&h, &added));
    assert_eq!(items(h.state())[0].fill.swatch, "Lemon Yellow Sun", "what uses it follows");
    // Escape keeps the name.
    let at = name_at(&h, "Lemon Yellow Sun");
    h.run_steps(10);
    click(&mut h, at);
    h.run_steps(10);
    assert!(field(&h));
    h.event(egui::Event::Text("Sour".into()));
    h.step();
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(has(&h, "Lemon Yellow Sun") && !field(&h));
    // A double-click on it opens Swatch Options, and doesn't rename.
    h.run_steps(20);
    click(&mut h, at);
    click(&mut h, at);
    h.run_steps(10);
    assert_eq!(h.state().ui.dialog.as_ref().map(|d| d.id.as_str()), Some("swatchOptions"));
    assert!(!field(&h), "no rename");
    // [Black] keeps its name.
    h.state_mut().ui.dialog = None;
    h.run_steps(20);
    let at = name_at(&h, "[Black]");
    click(&mut h, at);
    h.run_steps(10);
    click(&mut h, at);
    h.run_steps(10);
    assert!(!field(&h));
    // A click on another swatch while the rename waits: that one is picked, and nothing
    // renames.
    let picked = |h: &Harness<'_, DesignApp>| picked_swatch(h.state());
    let (lemon, paper) = (name_at(&h, "Lemon Yellow Sun"), name_at(&h, "[Paper]"));
    h.run_steps(20);
    click(&mut h, lemon);
    h.run_steps(10);
    click(&mut h, lemon);
    click(&mut h, paper);
    h.run_steps(10);
    assert!(!field(&h), "the waiting rename is cancelled");
    assert_eq!(picked(&h).as_deref(), Some("[Paper]"));
    // Renaming, a click on another swatch renames, and picks that one (for Delete Swatch).
    click(&mut h, lemon);
    h.run_steps(10);
    click(&mut h, lemon);
    h.run_steps(10);
    assert!(field(&h));
    h.event(egui::Event::Text("Lemon".into()));
    h.step();
    click(&mut h, paper);
    h.run_steps(5);
    assert!(has(&h, "Lemon") && !field(&h));
    assert_eq!(picked(&h).as_deref(), Some("[Paper]"), "the swatch clicked stays picked");
}

#[test]
fn container_mode_sends_a_swatch_to_the_selected_cells() {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({})).unwrap();
    app.run("frame.create", json!({"rect": [72, 72, 400, 400], "content": "text", "caret": true})).unwrap();
    let made = app.run("table.insert", json!({"rows": 2, "cols": 2})).unwrap();
    for c in 0..2 {
        app.run("table.setCell", json!({"row": 0, "col": c, "text": "ab"})).unwrap();
    }
    app.run("table.select", json!({"story": made["story"], "table": made["table"], "rows": [0, 0], "cols": [0, 1]})).unwrap();
    let cell_fills = |app: &DesignApp| {
        let st = app.session.doc().unwrap();
        let t = &st.doc.story(designcraft_doc::StoryId(made["story"].as_u64().unwrap())).unwrap().tables[&made["table"].as_u64().unwrap()];
        [(0, 0), (0, 1), (1, 0)].map(|(r, c)| t.cell(r, c).unwrap().fill.clone())
    };
    let text_fill = |app: &mut DesignApp| crate::panels::text_attrs(app).unwrap()["chars"]["fill"].clone();
    let (magenta, cyan) = ("C=0 M=100 Y=0 K=0", "C=100 M=0 Y=0 K=0");
    let text_before = text_fill(&mut app);
    let mut h = harness(app);
    h.run_steps(3);
    // Formatting affects container: the swatch fills the selected cells, not their text or the others.
    h.get_by(|n| n.label().is_some_and(|l| crate::panels::swatches::names_swatch(&l, magenta))).click();
    h.run_steps(2);
    let [a, b, other] = cell_fills(h.state());
    assert!(a == magenta && b == magenta && other != magenta, "selected cells filled: {a} {b}, other {other}");
    assert_eq!(text_fill(h.state_mut()), text_before, "the text keeps its colour");
    // Formatting affects text: the next swatch colours the cells' text and leaves their fill.
    h.get_by_label("Formatting affects text (J)").click();
    h.run_steps(2);
    h.get_by(|n| n.label().is_some_and(|l| crate::panels::swatches::names_swatch(&l, cyan))).click();
    h.run_steps(2);
    assert_eq!(cell_fills(h.state())[..2], [magenta, magenta], "the fill is unchanged");
    assert_eq!(text_fill(h.state_mut()), json!(cyan));
}

#[test]
fn the_tint_field_keeps_each_objects_own_swatch() {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({})).unwrap();
    let a = app.run("frame.create", json!({"rect": [36, 36, 100, 100], "content": "unassigned"})).unwrap()["id"].as_u64().unwrap();
    let b = app.run("frame.create", json!({"rect": [136, 36, 200, 100], "content": "unassigned"})).unwrap()["id"].as_u64().unwrap();
    app.run("object.fill", json!({"ids": [a], "swatch": "C=100 M=0 Y=0 K=0"})).unwrap();
    app.run("object.fill", json!({"ids": [b], "swatch": "C=0 M=100 Y=0 K=0"})).unwrap();
    app.run("object.stroke", json!({"ids": [a, b], "swatch": "[Black]"})).unwrap();
    app.run("selection.set", json!({"ids": [a, b]})).unwrap();
    let mut h = harness(app);
    h.run_steps(3);
    // The field shows the first selected object's fill tint.
    assert!(h.query_all_by_value("100").next().is_some());
    set_tint(h.state_mut(), 40.0).unwrap();
    h.run_steps(2);
    assert!(h.query_all_by_value("40").next().is_some(), "the field follows");
    // The stroke in front: the strokes' tints.
    h.state_mut().ui.stroke_front = true;
    set_tint(h.state_mut(), 70.0).unwrap();
    assert!(items(h.state()).iter().all(|i| i.stroke.tint == 0.7));
    let it = items(h.state());
    assert_eq!((it[0].fill.swatch.as_str(), it[0].fill.tint), ("C=100 M=0 Y=0 K=0", 0.4));
    assert_eq!((it[1].fill.swatch.as_str(), it[1].fill.tint), ("C=0 M=100 Y=0 K=0", 0.4));
}
