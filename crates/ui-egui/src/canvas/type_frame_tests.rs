//! The canvas's part in the Type tool's frame gestures and in Show Text Threads.

use egui_kittest::Harness;

use super::threads::draw_threads;
use super::*;

const CMD: egui::Modifiers = egui::Modifiers { command: true, mac_cmd: true, ..egui::Modifiers::NONE };

fn frame(app: &mut DesignApp, rect: [f64; 4], text: &str) -> u64 {
    app.run("frame.create", json!({"rect": rect, "content": "text", "text": text})).unwrap()["id"].as_u64().unwrap()
}

/// A window with a text frame at (100, 100)–(300, 200), the Type tool and the caret in the frame.
fn typing() -> Harness<'static, DesignApp> {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({})).unwrap();
    let id = frame(&mut app, [100.0, 100.0, 300.0, 200.0], "Words");
    app.run("tool.select", json!({"tool": "type"})).unwrap();
    app.run("text.placeCaret", json!({"frame": id, "point": [110, 108]})).unwrap();
    let mut h = crate::test_window::builder::<DesignApp>().with_size(vec2(1440.0, 900.0)).with_step_dt(0.25).build_ui_state(
        |ui, app: &mut DesignApp| {
            let ctx = ui.ctx().clone();
            app.logic(&ctx);
            app.ui(ui);
        },
        app,
    );
    h.run_steps(4);
    h
}

fn screen_of(h: &Harness<'_, DesignApp>, x: f64, y: f64) -> Pos2 {
    let app = h.state();
    let xf = Xf::new(app.canvas_rect.unwrap(), app.view().unwrap());
    xf.to_screen(app.session.layout().to_canvas(SpreadRef::Doc(0), Point::new(x, y)))
}

fn button(h: &mut Harness<'_, DesignApp>, pos: Pos2, pressed: bool, modifiers: egui::Modifiers) {
    h.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers });
    h.step();
}

/// The canvas passes on when the button went down and when the pointer moved: a handle dragged after a
/// second of holding still resizes the frame at once, one dragged sooner at the release.
#[test]
fn a_handle_held_for_a_second_resizes_the_frame_while_it_is_dragged() {
    for (passes, live) in [(1, false), (6, true)] {
        let mut h = typing();
        let (handle, to) = (screen_of(&h, 300.0, 200.0), screen_of(&h, 220.0, 160.0));
        let before = h.state().session.doc().unwrap().doc.clone();
        h.event(egui::Event::ModifiersChanged(CMD));
        h.hover_at(handle);
        h.step();
        button(&mut h, handle, true, CMD);
        h.run_steps(passes);
        h.hover_at(to);
        h.run_steps(1);
        assert_eq!(h.state().session.doc().unwrap().doc != before, live, "{passes} passes of 0.25 s");
        button(&mut h, to, false, CMD);
        assert!(h.state().session.doc().unwrap().doc != before);
    }
}

/// Alt pressed in text gives the Hand tool; with Cmd too the press is the Type tool's.
#[test]
fn a_cmd_alt_drag_with_a_caret_copies_the_frame_and_leaves_the_view() {
    let mut h = typing();
    let mods = egui::Modifiers { alt: true, ..CMD };
    let (from, to) = (screen_of(&h, 200.0, 150.0), screen_of(&h, 200.0, 350.0));
    let before = *h.state().view().unwrap();
    h.event(egui::Event::ModifiersChanged(mods));
    h.hover_at(from);
    h.step();
    button(&mut h, from, true, mods);
    h.hover_at(to);
    h.run_steps(2);
    button(&mut h, to, false, mods);
    let app = h.state();
    assert_eq!(app.session.doc().unwrap().doc.spreads[0].items.len(), 2);
    assert_eq!(app.view().unwrap().origin, before.origin);
}

/// How many thread lines and arrowheads the canvas draws, by line width.
fn threads(app: &DesignApp) -> (Vec<f32>, usize) {
    let st = app.session.active().unwrap();
    let layout = st.canvas_layout();
    let xf = Xf { min: pos2(0.0, 0.0), origin: Point::ZERO, zoom: 1.0, rot: 0, pivot: pos2(0.0, 0.0) };
    let ctx = crate::test_window::context();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| draw_threads(app, ui.painter(), &xf, &st.doc, &layout, &st.selection));
    output.textures_delta.clear();
    let (mut lines, mut arrows) = (vec![], 0);
    for s in output.shapes {
        match s.shape {
            egui::Shape::LineSegment { stroke, .. } => lines.push(stroke.width),
            egui::Shape::Path(_) => arrows += 1,
            _ => {}
        }
    }
    lines.sort_by(f32::total_cmp);
    (lines, arrows)
}

#[test]
fn show_text_threads_draws_every_shown_thread_and_the_selected_one_thicker() {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({})).unwrap();
    // A story through three frames and one through two.
    let story = |app: &mut DesignApp, x: f64, n: usize| -> Vec<u64> {
        let ids: Vec<u64> = (0..n).map(|i| frame(app, [x, 60.0 + 150.0 * i as f64, x + 100.0, 120.0 + 150.0 * i as f64], "")).collect();
        for pair in ids.windows(2) {
            app.run("text.thread", json!({"from": pair[0], "to": pair[1]})).unwrap();
        }
        ids
    };
    let a = story(&mut app, 60.0, 3);
    story(&mut app, 300.0, 2);
    app.run("selection.set", json!({"ids": []})).unwrap();
    assert_eq!(threads(&app), (vec![], 0));
    app.ui.text_threads = true;
    let (lines, arrows) = threads(&app);
    assert_eq!((lines.len(), arrows), (3, 3), "each line has an arrowhead");
    app.run("selection.set", json!({"ids": [a[1]]})).unwrap();
    let (lines, _) = threads(&app);
    assert!(lines.len() == 3 && lines[0] < lines[1] && lines[1] == lines[2], "both lines of the selected story: {lines:?}");
    app.ui.screen_mode = ScreenMode::Preview;
    assert_eq!(threads(&app).0.len(), 0);
    app.ui.screen_mode = ScreenMode::Normal;
    app.ui.text_threads = false;
    assert_eq!(threads(&app).0.len(), 2, "only the selected story's");
    // A hidden frame has no line to it or from it.
    app.ui.text_threads = true;
    app.run("object.hide", json!({"ids": [a[1]]})).unwrap();
    assert_eq!(threads(&app).0.len(), 1);
}
