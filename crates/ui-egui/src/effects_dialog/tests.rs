use super::*;

#[test]
fn setting_an_empty_path_changes_nothing() {
    let mut d = Dialog::new(ID, json!({"fx": {"dropShadow": {"distance": 7.0}}}));
    set(&mut d, &[], json!(1));
    assert_eq!(d.fields.get("fx"), Some(&json!({"dropShadow": {"distance": 7.0}})));
    set(&mut d, &["dropShadow", "size"], json!(3.0));
    assert_eq!(num(&d, &["dropShadow", "size"]), 3.0);
}

/// Every control of a page writes a setting its effect has: the document ignores a key it does not know, so a control
/// with a wrong one would edit the draft and change nothing.
#[test]
fn every_control_writes_a_setting_of_its_effect() {
    // Every key present: the ones left out at their defaults are given other values.
    let mut e = designcraft_doc::Effects::default();
    for noise in [
        &mut e.drop_shadow.noise,
        &mut e.inner_shadow.noise,
        &mut e.outer_glow.noise,
        &mut e.inner_glow.noise,
        &mut e.feather_options.noise,
        &mut e.directional_feather.noise,
    ] {
        *noise = 1.0;
    }
    (e.drop_shadow.global_light, e.inner_shadow.global_light) = (true, true);
    (e.drop_shadow.knockout, e.drop_shadow.honors_effects) = (true, true);
    e.outer_glow.technique = designcraft_doc::GlowTechnique::Precise;
    (e.bevel.style, e.bevel.direction, e.bevel.soften) = (designcraft_doc::BevelStyle::Emboss, designcraft_doc::BevelDirection::Down, 1.0);
    e.satin.mode = designcraft_color::BlendMode::Normal;
    let df = &mut e.directional_feather;
    (df.choke, df.shape, df.angle) = (1.0, designcraft_doc::DirectionalShape::AllEdges, 1.0);
    e.gradient_feather.stops = vec![designcraft_doc::FeatherStop::default(); 2];
    let fx = effects_json(&e);
    for (page, _) in PAGES.iter().skip(1) {
        let paths: Vec<_> = form::controls_of(page).into_iter().filter_map(|c| c.writes(page)).collect();
        assert!(!paths.is_empty(), "{page} has settings");
        for path in paths {
            let at = path.iter().fold(&fx, |v, k| &v[*k]);
            assert!(!at.is_null(), "{page}: no {path:?}");
        }
    }
}

/// The global light changed in the dialog reaches the document only while an effect in the draft uses it: switched to a
/// light of its own, or off, the bevel no longer changes every other one.
#[test]
fn the_global_light_is_sent_while_a_draft_effect_uses_it() {
    let (mut app, _) = app_with_frame();
    open(&mut app, "bevel").unwrap();
    let d = app.ui.dialog.as_mut().unwrap();
    d.fields.insert(GLOBAL_LIGHT.into(), json!(45.0));
    d.fields.insert(GLOBAL_ALTITUDE.into(), json!(60.0));
    let sent = |d: &Dialog| [GLOBAL_LIGHT, GLOBAL_ALTITUDE].map(|key| params(d).get(key).is_some());
    set(d, &["bevel", "globalLight"], json!(true));
    assert_eq!(sent(d), [true, true]);
    set(d, &["bevel", "globalLight"], json!(false));
    assert_eq!(sent(d), [false, false], "the bevel has its own light");
    // A shadow has a direction and no altitude. The one on another level counts too.
    show_level(d, "stroke");
    turn_on(d.fields.get_mut("fx").unwrap(), "dropShadow");
    set(d, &["dropShadow", "globalLight"], json!(true));
    show_level(d, "object");
    assert_eq!(sent(d), [true, false]);
    set(d, &["bevel", "globalLight"], json!(true));
    switch(d.fields.get_mut("fx").unwrap(), "bevel", false);
    assert_eq!(sent(d), [true, false], "the bevel is off");
}

/// Across a selection whose first object already has an effect on, turning that effect on in the
/// dialog still sends it as on, so the other objects get it.
#[test]
fn turning_on_an_effect_the_first_object_has_is_still_sent() {
    let fill = json!({"opacity": 1.0, "blend": "Normal", "fx": {"dropShadow": {"on": true, "distance": 7.0}}});
    let mut d = Dialog::new(ID, json!({"ids": [1, 2], "level": "fill", "levels": {}, "opacity": 1.0, "blend": "Normal", "fx": fill["fx"]}));
    d.fields.insert(OPENED.into(), json!({ "fill": fill }));
    assert!(!changes(&params(&d)), "an untouched draft changes nothing");
    mark_switched(&mut d, "dropShadow");
    assert_eq!(params(&d)["levels"]["fill"]["effects"], json!({"dropShadow": {"on": true}}));
}

/// Opened with no page, the dialog shows the first object's first effect; leaving it untouched
/// sends nothing, so the other objects don't get that effect.
#[test]
fn the_page_shown_by_default_is_not_sent_as_turned_on() {
    let (mut app, a) = app_with_frame();
    let b = app.run("frame.create", json!({"rect": [400, 100, 500, 200]})).unwrap()["id"].as_u64().unwrap();
    app.run("object.dropShadow", json!({"ids": [a], "on": true})).unwrap();
    app.run("selection.set", json!({"ids": [a, b]})).unwrap();
    open_at(&mut app, None, Level::Object).unwrap();
    let d = app.ui.dialog.as_ref().unwrap();
    assert_eq!(d.fields["page"], json!("dropShadow"), "the dialog shows the first object's shadow");
    assert!(!changes(&params(d)), "an untouched draft changes nothing: {}", params(d));
}

fn app_with_frame() -> (DesignApp, u64) {
    let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({})).unwrap();
    app.run("document.preferences", json!({"horizontalUnits": "inches", "verticalUnits": "inches"})).unwrap();
    let id = app.run("frame.create", json!({"rect": [100, 100, 300, 300]})).unwrap()["id"].as_u64().unwrap();
    app.run("object.fill", json!({"swatch": "[Paper]"})).unwrap();
    app.run("selection.set", json!({"ids": [id]})).unwrap();
    (app, id)
}

#[test]
fn set_makes_the_path_and_ignores_an_empty_one() {
    let mut d = Dialog::new(ID, json!({"fx": {}}));
    set(&mut d, &["featherOptions", "choke"], json!(20));
    assert_eq!(d.fields["fx"]["featherOptions"]["choke"], json!(20));
    let before = d.fields.clone();
    set(&mut d, &[], json!(1));
    assert_eq!(d.fields, before, "an empty path changes nothing (and doesn't panic)");
}

/// Across a selection the dialog opens on the first object's values: a level sends only what
/// was edited on it, so the other objects keep their own opacity and effect settings.
#[test]
fn a_level_sends_only_the_settings_edited_on_it() {
    let fill = json!({"opacity": 0.4, "blend": "Normal", "fx": {"dropShadow": {"on": false, "distance": 7.0}}});
    let mut d = Dialog::new(ID, json!({"ids": [1, 2], "level": "fill", "levels": {}, "opacity": 0.4, "blend": "Normal", "fx": fill["fx"]}));
    d.fields.insert(OPENED.into(), json!({ "fill": fill }));
    d.fields.insert("blend".into(), json!("Multiply"));
    set(&mut d, &["dropShadow", "on"], json!(true));
    let sent = &params(&d)["levels"]["fill"];
    assert_eq!(sent["blend"], "Multiply", "{sent}");
    assert_eq!(sent["effects"], json!({"dropShadow": {"on": true}}), "{sent}");
    assert!(sent.get("opacity").is_none(), "{sent}");
}

/// Across a selection at 100 % and 50 %, Opacity edited away and back to the first object's 100 %
/// is still sent, so the second object gets it too; so is an effect turned on and off again that
/// the first object has off.
#[test]
fn a_setting_edited_back_to_the_first_objects_value_is_still_sent() {
    let (mut app, a) = app_with_frame();
    let b = app.run("frame.create", json!({"rect": [400, 100, 500, 200]})).unwrap()["id"].as_u64().unwrap();
    app.run("object.opacity", json!({"ids": [b], "level": "fill", "opacity": 0.5})).unwrap();
    app.run("selection.set", json!({"ids": [a, b]})).unwrap();
    open_at(&mut app, Some("transparency"), Level::Fill).unwrap();
    let d = app.ui.dialog.as_mut().unwrap();
    assert_eq!(d.fields["level"], json!("fill"));
    assert_eq!(d.fields["opacity"].as_f64(), Some(1.0), "the dialog shows the first object's opacity");
    assert!(!changes(&params(d)), "an untouched draft changes nothing");
    for o in [0.5, 1.0] {
        d.fields.insert("opacity".into(), json!(o));
        mark_edited(d, &["opacity"]);
    }
    for on in [true, false] {
        set(d, &["dropShadow", "on"], json!(on));
    }
    let sent = &params(d)["levels"]["fill"];
    assert_eq!(sent["opacity"].as_f64(), Some(1.0), "{sent}");
    assert_eq!(sent["effects"], json!({"dropShadow": {"on": false}}), "{sent}");
    assert!(sent.get("blend").is_none(), "{sent}");
    let d = d.clone();
    confirm(&mut app, &d).unwrap();
    let opacity = |app: &DesignApp, id: u64| {
        app.session.active().unwrap().doc.item(designcraft_doc::ItemId(id)).unwrap().transparency(Level::Fill).unwrap().opacity
    };
    assert!(opacity(&app, b) > 0.99, "OK sets the second object's fill level to 100 %");
}

#[test]
fn offsets_follow_distance_and_angle_as_in_indesign() {
    let (mut app, _) = app_with_frame();
    open(&mut app, "dropShadow").unwrap();
    let d = app.ui.dialog.as_mut().unwrap();
    set(d, &["dropShadow", "distance"], json!(7.0));
    set(d, &["dropShadow", "angle"], json!(120.0));
    // InDesign shows 7 pt at 120° as X 0.0486 in, Y 0.0842 in.
    let a = 120f64.to_radians();
    assert!(((-7.0 * a.cos()) / 72.0 - 0.0486).abs() < 1e-4 && ((7.0 * a.sin()) / 72.0 - 0.0842).abs() < 1e-4);
    let p = params(d);
    assert_eq!(p["levels"]["object"]["effects"]["dropShadow"]["on"], true, "chosen from the menu: on");
    assert_eq!(summary("en", d), "OBJECT: Normal 100%; Drop Shadow");
}

/// `effects.dialog` opens the dialog at the level asked for, among the levels every selected object has: a level they lack,
/// or no level at all, is an error and opens nothing.
#[test]
fn the_dialog_offers_the_selections_levels_and_opens_at_the_one_asked_for() {
    let (mut app, rect) = app_with_frame();
    let mut frame = |p: Value| app.run("frame.create", p).unwrap()["id"].as_u64().unwrap();
    let text = frame(json!({"rect": [320, 100, 420, 200], "content": "text", "text": "Levels", "caret": false}));
    let image = frame(json!({"rect": [320, 220, 420, 270]}));
    let (a, b) = (frame(json!({"rect": [100, 320, 140, 360]})), frame(json!({"rect": [160, 320, 200, 360]})));
    let png = designcraft_render::Rendered { width: 8, height: 4, pixels: vec![200; 8 * 4 * 4] }.to_png();
    app.run("file.place", json!({"base64": designcraft_engine::cmd::base64_encode(&png), "name": "levels.png", "frame": image})).unwrap();
    let group = app.run("object.group", json!({"ids": [a, b]})).unwrap()["id"].as_u64().unwrap();
    let all = [Level::Object, Level::Stroke, Level::Fill, Level::Text];
    for (ids, content, offered) in [
        (vec![rect], false, &all[..3]),
        (vec![text], false, &all[..]),
        (vec![rect, text], false, &all[..3]),
        (vec![group], false, &all[..1]),
        (vec![image], true, &[Level::Graphic][..]),
    ] {
        app.run("selection.set", json!({"ids": ids, "content": content})).unwrap();
        for level in Level::ALL {
            app.ui.dialog = None;
            let opened = app.run("effects.dialog", json!({"page": "transparency", "level": level.id()}));
            assert_eq!(opened.is_ok(), offered.contains(&level), "{ids:?} {level:?}: {opened:?}");
            let Some(d) = &app.ui.dialog else {
                assert!(opened.is_err(), "{ids:?} {level:?}: an opened dialog");
                continue;
            };
            assert_eq!(d.fields["level"], json!(level.id()));
            let listed: Vec<Level> = Level::ALL.into_iter().filter(|l| d.fields["levels"].get(l.id()).is_some()).collect();
            assert_eq!(listed, offered, "{ids:?}");
        }
        app.ui.dialog = None;
        assert!(app.run("effects.dialog", json!({"level": "border"})).is_err() && app.ui.dialog.is_none(), "an unknown level");
    }
}

/// The caution under a blend mode looks at every object OK would set, each with the draft's edits: a mode an object
/// has of its own counts, a mode the draft sets counts on the objects that use a spot color, and a locked object not.
#[test]
fn cautions_follow_the_draft_on_every_object_it_sets() {
    let (mut app, process) = app_with_frame();
    for name in ["Brand Gold", "Brand Blue"] {
        app.run("swatch.create", json!({"name": name, "spot": true, "color": {"c": 10, "m": 40, "y": 80, "k": 10}})).unwrap();
    }
    let gold = app.run("frame.create", json!({"rect": [400, 100, 500, 200]})).unwrap()["id"].as_u64().unwrap();
    app.run("object.fill", json!({"ids": [gold], "swatch": "Brand Gold"})).unwrap();
    app.run("object.dropShadow", json!({"ids": [gold], "on": true, "mode": "hue"})).unwrap();
    let locked = app.run("frame.create", json!({"rect": [400, 300, 500, 400]})).unwrap()["id"].as_u64().unwrap();
    app.run("object.fill", json!({"ids": [locked], "swatch": "Brand Blue"})).unwrap();
    app.run("selection.set", json!({"ids": [process, gold]})).unwrap();
    open_at(&mut app, Some("transparency"), Level::Object).unwrap();
    let mut d = app.ui.dialog.take().unwrap();
    d.fields.insert("ids".into(), json!([process, gold, locked]));
    app.run("object.lock", json!({"ids": [locked]})).unwrap();
    let found = |d: &mut Dialog| {
        caution::refresh(&app, d);
        d.fields["_cautions"].clone()
    };
    let own = json!({"effect": "dropShadow", "mode": "Hue", "spots": ["Brand Gold"]});
    assert_eq!(found(&mut d), json!([own]), "the second object's own shadow, which the draft leaves");
    d.fields.insert("blend".into(), json!("Difference"));
    mark_edited(&mut d, &["blend"]);
    let drafted = json!({"effect": null, "mode": "Difference", "spots": ["Brand Gold"]});
    assert_eq!(found(&mut d), json!([drafted, own]));
    set(&mut d, &["dropShadow", "mode"], json!("Multiply"));
    assert_eq!(found(&mut d), json!([drafted]), "the draft's shadow mode replaces the second object's");
}

/// The dialog's caution reads, in English, as the `message` of the command results, however many spot colors it names.
#[test]
fn a_caution_reads_as_the_commands_do() {
    let spots: Vec<String> = ["Gold", "Blue", "Mint", "Rust", "Plum"].map(String::from).to_vec();
    for n in 1..=spots.len() {
        let mode = designcraft_color::BlendMode::Hue;
        let c = designcraft_engine::cmd::BlendCaution {
            item: designcraft_doc::ItemId(1),
            level: Level::Fill,
            effect: None,
            mode,
            spots: spots[..n].to_vec(),
        };
        assert_eq!(caution::text("en", mode, &spots[..n]), c.message());
    }
}

/// The Effects dialog under the framework's dialog host, driven with real pointer and key events: its
/// controls edit the draft only, Preview shows it on the page, OK applies it as one undo step and Cancel
/// takes the preview away.
mod framework_form {
    use super::*;
    use egui::accesskit::{Role, TreeUpdate};
    use egui::{Event, Key, Modifiers, PointerButton};

    struct Window {
        app: DesignApp,
        ctx: egui::Context,
        ax: Option<TreeUpdate>,
        time: f64,
    }

    impl Window {
        fn new(mut app: DesignApp) -> Self {
            app.ui.language = "en".into();
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            app.install_framework(&ctx);
            app.raw_input_hook(&ctx, &mut egui::RawInput::default());
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 1100.0))),
                    max_texture_side: Some(8192),
                    ..Default::default()
                },
                |ui| {
                    crate::theme::install_fonts(ui.ctx(), "");
                },
            );
            out.drop_without_applying_deltas();
            let mut w = Window { app, ctx, ax: None, time: 1.0 };
            w.idle();
            w
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.time += 0.05;
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 1100.0))),
                max_texture_side: Some(8192),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            self.app.raw_input_hook(&self.ctx, &mut input);
            let ctx = self.ctx.clone();
            let mut out = ctx.run_ui(input, |ui| crate::dialogs::show(&mut self.app, ui.ctx()));
            self.ax = out.platform_output.accesskit_update.take();
            out.drop_without_applying_deltas();
        }

        fn idle(&mut self) {
            for _ in 0..8 {
                self.frame(Vec::new());
            }
        }

        fn key_with(&mut self, key: Key, modifiers: Modifiers) {
            for pressed in [true, false] {
                self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
            }
            self.frame(Vec::new());
        }

        /// The one accessibility node of `role` named `name`, and its bounds.
        fn control(&self, role: Role, name: &str) -> egui::Rect {
            let matches: Vec<_> = self.ax.as_ref().unwrap().nodes.iter().filter(|(_, n)| n.role() == role && n.label() == Some(name)).collect();
            assert_eq!(matches.len(), 1, "exactly one {role:?} named {name}");
            let b = matches[0].1.bounds().unwrap();
            egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32))
        }

        fn click(&mut self, role: Role, name: &str) {
            let at = self.control(role, name).center();
            self.frame(vec![Event::PointerMoved(at)]);
            for pressed in [true, false] {
                self.frame(vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
            }
            self.idle();
        }

        /// Whether the effect list's row named `name` is selected.
        fn selected(&self, name: &str) -> bool {
            let ax = self.ax.as_ref().unwrap();
            ax.nodes.iter().any(|(_, n)| n.role() == Role::ListItem && n.label() == Some(name) && n.is_selected() == Some(true))
        }

        /// Whether some text of the window is `text`.
        fn shows(&self, text: &str) -> bool {
            self.ax.as_ref().unwrap().nodes.iter().any(|(_, n)| n.label() == Some(text) || n.value() == Some(text))
        }

        fn draft(&self, path: &[&str]) -> Value {
            let mut v = self.app.ui.dialog.as_ref().unwrap().fields.get("fx").cloned().unwrap_or(Value::Null);
            for k in path {
                v = v[*k].clone();
            }
            v
        }
    }

    fn undo(app: &DesignApp) -> usize {
        app.session.doc().unwrap().history.undo.len()
    }

    fn effects(app: &DesignApp, id: u64) -> designcraft_doc::Effects {
        app.session.doc().unwrap().doc.item(designcraft_doc::ItemId(id)).unwrap().effects.clone()
    }

    fn window() -> (Window, u64) {
        let mut app = DesignApp::new_for_panel_tests(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({})).unwrap();
        app.run("document.preferences", json!({"horizontalUnits": "inches", "verticalUnits": "inches"})).unwrap();
        let id = app.run("frame.create", json!({"rect": [100, 100, 300, 300]})).unwrap()["id"].as_u64().unwrap();
        app.run("object.fill", json!({"swatch": "[Paper]"})).unwrap();
        app.run("selection.set", json!({"ids": [id]})).unwrap();
        (Window::new(app), id)
    }

    /// Lock is on for equal widths and sets all four at once; off, or with widths that differ when the dialog opens, a
    /// field sets its own side.
    #[test]
    fn lock_sets_the_four_directional_widths_together() {
        let (mut w, id) = window();
        let open_and_type = |w: &mut Window, unlock: bool, field: &str, points: &str| {
            crate::menus::activate(&mut w.app, "object.directionalFeather", &Value::Null);
            w.idle();
            if unlock {
                w.click(Role::CheckBox, "Lock");
            }
            w.click(Role::TextInput, field);
            w.key_with(Key::A, Modifiers::COMMAND);
            w.frame(vec![Event::Text(format!("{points} pt"))]);
            w.key_with(Key::Tab, Modifiers::NONE);
            w.idle();
            w.click(Role::Button, "OK");
            effects(&w.app, id).directional_feather.widths.map(|v| (v * 1000.0).round() / 1000.0)
        };
        assert_eq!(open_and_type(&mut w, false, "Top:", "24"), [24.0; 4]);
        assert_eq!(open_and_type(&mut w, true, "Left:", "6"), [24.0, 6.0, 24.0, 24.0]);
        assert_eq!(open_and_type(&mut w, false, "Bottom:", "12"), [24.0, 6.0, 12.0, 24.0], "opened on unequal widths, it is off");
    }

    #[test]
    fn the_framework_form_edits_the_draft_previews_and_applies_once() {
        let (mut w, id) = window();
        let u0 = undo(&w.app);
        crate::menus::activate(&mut w.app, "object.dropShadow", &Value::Null);
        w.idle();
        for (role, name) in [
            (Role::ComboBox, "Mode:"),
            (Role::ComboBox, "Color:"),
            (Role::TextInput, "Distance:"),
            (Role::CheckBox, "Use Global Light"),
            (Role::CheckBox, "Object Knocks Out Shadow"),
            (Role::CheckBox, "Shadow Honors Other Effects"),
            // The effects are the list's rows (each with its on box), no longer radio buttons.
            (Role::ListItem, "Drop Shadow"),
            (Role::CheckBox, "Drop Shadow"),
            (Role::CheckBox, "Preview"),
            (Role::Button, "OK"),
            (Role::Button, "Cancel"),
        ] {
            w.control(role, name);
        }
        // Preview: the shadow is on the page while the dialog is open, without an undo step.
        assert!(effects(&w.app, id).drop_shadow.on);
        assert_eq!(undo(&w.app), u0);

        // A typed size, in any unit, goes into the draft in points once the field is left.
        w.click(Role::TextInput, "Size:");
        w.key_with(Key::A, Modifiers::COMMAND);
        w.frame(vec![Event::Text("9 pt".into())]);
        w.key_with(Key::Tab, Modifiers::NONE);
        w.idle();
        assert_eq!(w.draft(&["dropShadow", "size"]), json!(9.0));
        let global = w.draft(&["dropShadow", "globalLight"]).as_bool().unwrap_or(false);
        w.click(Role::CheckBox, "Use Global Light");
        assert_eq!(w.draft(&["dropShadow", "globalLight"]), json!(!global));
        assert_eq!(undo(&w.app), u0, "the controls edit the draft and the preview only");
        assert_eq!(effects(&w.app, id).drop_shadow.size, 9.0, "the preview follows the draft");

        // OK: the draft is applied once, as one undo step.
        w.click(Role::Button, "OK");
        assert!(w.app.ui.dialog.is_none());
        let applied = effects(&w.app, id);
        assert!(applied.drop_shadow.on && applied.drop_shadow.size == 9.0 && applied.drop_shadow.global_light == !global);
        assert_eq!(undo(&w.app), u0 + 1, "one undo step");
        w.app.run("edit.undo", json!({})).unwrap();
        assert!(!effects(&w.app, id).drop_shadow.on);

        // Cancel: the preview goes and nothing is applied.
        crate::menus::activate(&mut w.app, "object.innerShadow", &Value::Null);
        w.idle();
        assert!(effects(&w.app, id).inner_shadow.on);
        w.click(Role::Button, "Cancel");
        assert!(w.app.ui.dialog.is_none());
        assert!(!effects(&w.app, id).inner_shadow.on);
        assert_eq!(undo(&w.app), u0);
    }

    /// While a tool's drag is open Effects does not open, no preview starts, and the reason is
    /// returned.
    #[test]
    fn the_dialog_does_not_open_while_a_tool_drag_is_open() {
        use designcraft_tools::{PointerEvent, PointerKind};
        let (mut w, id) = window();
        let v = designcraft_engine::ViewInfo::at_zoom(1.0);
        w.app.session.set_tool("rectangle");
        w.app.session.pointer(&PointerEvent::new(PointerKind::Down, 400.0, 400.0), v).unwrap();
        w.app.session.pointer(&PointerEvent::new(PointerKind::Drag, 450.0, 450.0), v).unwrap();
        let label = w.app.session.doc().unwrap().interaction.as_ref().map(|it| it.label.clone()).expect("the drag is open");
        crate::menus::activate(&mut w.app, "object.dropShadow", &Value::Null);
        w.idle();
        assert!(w.app.ui.dialog.is_none(), "the dialog does not open");
        assert_eq!(open(&mut w.app, "dropShadow"), Err(FINISH_INTERACTION.to_string()));
        assert_eq!(w.app.session.doc().unwrap().interaction.as_ref().map(|it| it.label.clone()), Some(label), "the drag stays open");
        assert!(!effects(&w.app, id).drop_shadow.on);
    }

    /// Choosing an effect's name in the list shows its page and turns it on; its box turns it off again,
    /// in the draft alone.
    #[test]
    fn the_effect_list_shows_a_page_and_its_box_turns_the_effect_off() {
        let (mut w, _) = window();
        crate::menus::activate(&mut w.app, "object.dropShadow", &Value::Null);
        w.idle();
        let u0 = undo(&w.app);
        assert!(w.selected("Drop Shadow"), "the effect the dialog opened on is the selected row");
        // The effects are the list's rows, no longer radio buttons: a click on a name shows its page.
        w.click(Role::ListItem, "Outer Glow");
        assert_eq!(w.app.ui.dialog.as_ref().unwrap().s("page"), "outerGlow");
        assert!(w.selected("Outer Glow") && !w.selected("Drop Shadow"), "the shown effect is the one selected row");
        assert_eq!(w.draft(&["outerGlow", "on"]), json!(true));
        w.control(Role::ComboBox, "Mode:");
        w.click(Role::CheckBox, "Outer Glow");
        assert_eq!(w.draft(&["outerGlow", "on"]), json!(false));
        assert_eq!(w.draft(&["dropShadow", "on"]), json!(true), "the other effects stay as they were");
        assert_eq!(undo(&w.app), u0);
        w.click(Role::Button, "Cancel");
        assert!(w.app.ui.dialog.is_none());
    }

    /// An open path has no inside for an inner shadow, inner glow, bevel or satin, and draws none: their pages say so,
    /// unless one of the objects is closed.
    #[test]
    fn the_pages_of_inner_effects_say_they_need_a_closed_shape() {
        let (mut w, frame) = window();
        let line = w.app.run("line.create", json!({"a": [100, 400], "b": [300, 400]})).unwrap()["id"].as_u64().unwrap();
        w.app.run("selection.set", json!({"ids": [line]})).unwrap();
        crate::menus::activate(&mut w.app, "object.bevel", &Value::Null);
        w.idle();
        assert!(w.shows(CLOSED_SHAPE_NOTE), "Bevel and Emboss");
        for page in ["Inner Shadow", "Inner Glow", "Satin"] {
            w.click(Role::ListItem, page);
            assert!(w.shows(CLOSED_SHAPE_NOTE), "{page}");
        }
        w.click(Role::ListItem, "Drop Shadow");
        assert!(!w.shows(CLOSED_SHAPE_NOTE), "an open path casts a shadow");
        w.click(Role::Button, "Cancel");
        w.app.run("selection.set", json!({"ids": [line, frame]})).unwrap();
        crate::menus::activate(&mut w.app, "object.bevel", &Value::Null);
        w.idle();
        assert!(!w.shows(CLOSED_SHAPE_NOTE), "the frame takes the bevel");
    }

    /// The status line of the open dialog, if it has one.
    fn status(w: &Window) -> Option<Value> {
        w.app.ui.dialog.as_ref().and_then(|d| d.fields.get("status")).cloned()
    }

    /// Sets the draft's Preview box as a click on it would.
    fn set_preview(w: &mut Window, on: bool) {
        if let Some(d) = w.app.ui.dialog.as_mut() {
            d.fields.insert("preview".into(), json!(on));
        }
    }

    /// Undo while the preview is shown acts on the document without the preview. The dialog's ids
    /// may then name other objects, so Preview and OK do nothing with the reason on the status
    /// line, and Cancel leaves the undone document as it is.
    #[test]
    fn undo_ends_the_effects_preview_and_cancel_keeps_the_undo() {
        let (mut w, id) = window();
        let item = |app: &DesignApp| app.session.doc().unwrap().doc.item(designcraft_doc::ItemId(id)).unwrap().clone();
        let filled = item(&w.app).fill.clone();
        crate::menus::activate(&mut w.app, "object.innerShadow", &Value::Null);
        w.idle();
        assert!(item(&w.app).effects.inner_shadow.on, "previewed");
        // Undo takes back the fill, not the preview.
        w.app.run("edit.undo", json!({})).unwrap();
        assert_ne!(item(&w.app).fill, filled, "the fill is undone");
        w.idle();
        assert!(!item(&w.app).effects.inner_shadow.on, "no preview on the changed document");
        assert!(w.app.session.active().unwrap().interaction.is_none());
        assert_eq!(status(&w), Some(json!(DOCUMENT_CHANGED)));
        assert_eq!(crate::dialogs::confirm(&mut w.app), Err(DOCUMENT_CHANGED.to_string()));
        assert!(!item(&w.app).effects.inner_shadow.on, "OK applies nothing");
        crate::dialogs::cancel(&mut w.app);
        assert!(w.app.session.active().unwrap().interaction.is_none());
        let it = item(&w.app);
        assert!(!it.effects.inner_shadow.on, "Cancel takes the preview away");
        assert_ne!(it.fill, filled, "Cancel keeps the Undo");
        // Redo brings the fill back once, with no preview in it.
        w.app.run("edit.redo", json!({})).unwrap();
        let it = item(&w.app);
        assert_eq!(it.fill, filled);
        assert!(!it.effects.inner_shadow.on, "the redone document holds no preview");
    }

    /// A gesture that replaced the preview stays open: the preview is not written into it, OK
    /// waits for it with the reason on the status line, and Cancel leaves it open.
    #[test]
    fn a_gesture_that_replaced_the_effects_preview_stays() {
        let (mut w, id) = window();
        let size = |app: &DesignApp| effects(app, id).inner_shadow.size;
        crate::menus::activate(&mut w.app, "object.innerShadow", &Value::Null);
        w.idle();
        assert!(w.app.session.active().unwrap().interaction.is_some(), "previewed");
        let previewed = size(&w.app);
        assert_ne!(previewed, 9.0);
        // An open interaction refuses another, so the preview's ends before the gesture begins.
        w.app.session.cancel_interaction();
        w.app.session.begin_interaction("Move").unwrap();
        let previewed = size(&w.app);
        let moving = w.app.session.active().unwrap().interaction.as_ref().unwrap().id;
        if let Some(d) = w.app.ui.dialog.as_mut() {
            set(d, &["innerShadow", "size"], json!(9.0));
        }
        w.idle();
        assert_eq!(w.app.session.active().unwrap().interaction.as_ref().map(|it| it.id), Some(moving), "the gesture stays open");
        assert_eq!(size(&w.app), previewed, "the new size is not written into the gesture");
        assert!(crate::dialogs::confirm(&mut w.app).is_err(), "OK waits for the gesture");
        assert_eq!(w.app.ui.dialog.as_ref().map(|d| d.id.as_str()), Some(ID), "the dialog stays open");
        assert_eq!(w.app.session.active().unwrap().interaction.as_ref().map(|it| it.id), Some(moving));
        crate::dialogs::cancel(&mut w.app);
        assert_eq!(w.app.session.active().unwrap().interaction.as_ref().map(|it| it.id), Some(moving), "Cancel leaves the gesture open");
    }

    /// A second document with a frame of the same id as the first document's frame.
    fn second_document(app: &mut DesignApp, id: u64) {
        app.run("file.new", json!({})).unwrap();
        let other = app.run("frame.create", json!({"rect": [100, 100, 300, 300]})).unwrap()["id"].as_u64().unwrap();
        assert_eq!(other, id, "the second document's frame has the same id");
    }

    /// OK while another document is active applies nothing there (the dialog's ids are its own
    /// document's objects): the dialog stays open with the reason, and Preview turned on there
    /// shows nothing. Back in its document, OK applies the effects as one undo step.
    #[test]
    fn ok_in_another_document_does_not_apply_the_effects_there() {
        let (mut w, id) = window();
        let shadow = |app: &DesignApp, doc: usize| app.session.documents()[doc].doc.item(designcraft_doc::ItemId(id)).unwrap().effects.drop_shadow.on;
        crate::menus::activate(&mut w.app, "object.dropShadow", &Value::Null);
        set_preview(&mut w, false);
        w.idle();
        second_document(&mut w.app, id);
        let second = w.app.session.active().unwrap().doc.clone();
        w.idle();
        assert_eq!(status(&w), Some(json!(OTHER_DOCUMENT)), "the reason shows with Preview off");
        // Preview on with the second document active.
        set_preview(&mut w, true);
        w.idle();
        assert!(w.app.session.active().unwrap().interaction.is_none(), "no preview in the second document");
        assert_eq!(w.app.session.active().unwrap().doc, second);
        assert_eq!(status(&w), Some(json!(OTHER_DOCUMENT)));
        assert_eq!(crate::dialogs::confirm(&mut w.app), Err(OTHER_DOCUMENT.to_string()));
        assert_eq!(w.app.ui.dialog.as_ref().map(|d| d.id.as_str()), Some(ID), "the dialog stays open");
        assert_eq!(w.app.session.active().unwrap().doc, second, "nothing changes in the second document");
        assert!(!shadow(&w.app, 0));
        // Back in the first document: the preview shows, the reason goes, and OK applies there.
        w.app.session.set_active(0);
        w.idle();
        assert!(shadow(&w.app, 0), "previewed");
        assert_eq!(status(&w), None);
        let undo = w.app.session.active().unwrap().history.undo.len();
        crate::dialogs::confirm(&mut w.app).unwrap();
        assert!(shadow(&w.app, 0));
        assert_eq!(w.app.session.active().unwrap().history.undo.len(), undo + 1, "one undo step");
        assert!(!shadow(&w.app, 1));
        assert_eq!(w.app.session.documents()[1].doc, second);
    }

    /// With the preview shown in its document, OK in another document applies nothing there and
    /// leaves the preview; once the dialog's document is closed, OK and Preview do nothing.
    #[test]
    fn the_effects_preview_and_ok_stay_with_the_dialogs_document() {
        let (mut w, id) = window();
        crate::menus::activate(&mut w.app, "object.dropShadow", &Value::Null);
        w.idle();
        let previewed = w.app.session.active().unwrap().doc.clone();
        second_document(&mut w.app, id);
        let second = w.app.session.active().unwrap().doc.clone();
        if let Some(d) = w.app.ui.dialog.as_mut() {
            set(d, &["dropShadow", "size"], json!(9.0));
        }
        w.idle();
        assert!(crate::dialogs::confirm(&mut w.app).is_err());
        assert_eq!(w.app.session.active().unwrap().doc, second, "nothing changes in the second document");
        assert!(w.app.session.active().unwrap().interaction.is_none());
        assert_eq!(w.app.session.documents()[0].doc, previewed, "the preview stays in its document");
        // The dialog's document closes: nothing is previewed or applied in the open one.
        w.app.session.close_document(0);
        // The first preview update after the close shows the reason.
        let mut d = w.app.ui.dialog.take().unwrap();
        preview(&mut w.app, &mut d);
        assert_eq!(d.fields.get("status"), Some(&json!(DOCUMENT_CLOSED)), "the reason shows at once");
        w.app.ui.dialog = Some(d);
        w.idle();
        assert!(w.app.session.active().unwrap().interaction.is_none(), "no preview in the open document");
        assert_eq!(status(&w), Some(json!(DOCUMENT_CLOSED)), "the reason shows before OK");
        assert_eq!(crate::dialogs::confirm(&mut w.app), Err(DOCUMENT_CLOSED.to_string()));
        assert_eq!(w.app.session.active().unwrap().doc, second);
        crate::dialogs::cancel(&mut w.app);
        assert!(w.app.ui.dialog.is_none());
        assert_eq!(w.app.session.active().unwrap().doc, second);
    }

    /// A number typed while another document is active is read in the unit of the dialog's
    /// document (inches), not in the active document's (points).
    #[test]
    fn typed_values_use_the_dialogs_document_unit() {
        let (mut w, id) = window();
        crate::menus::activate(&mut w.app, "object.dropShadow", &Value::Null);
        set_preview(&mut w, false);
        w.idle();
        second_document(&mut w.app, id);
        w.idle();
        w.click(Role::TextInput, "Size:");
        w.key_with(Key::A, Modifiers::COMMAND);
        w.frame(vec![Event::Text("1".into())]);
        w.key_with(Key::Tab, Modifiers::NONE);
        w.idle();
        assert_eq!(w.draft(&["dropShadow", "size"]), json!(72.0), "1 in");
    }

    /// Effects does not open while a gesture is open: once the gesture is canceled, nothing
    /// from it can be applied by the dialog.
    #[test]
    fn effects_does_not_open_during_a_gesture() {
        let (mut w, id) = window();
        w.app.session.begin_interaction("Move").unwrap();
        crate::menus::activate(&mut w.app, "object.dropShadow", &Value::Null);
        assert!(w.app.ui.dialog.is_none(), "the dialog does not open");
        assert_eq!(open(&mut w.app, "dropShadow"), Err(FINISH_INTERACTION.to_string()), "a script is told why");
        w.app.session.cancel_interaction();
        assert!(!effects(&w.app, id).drop_shadow.on);
        crate::menus::activate(&mut w.app, "object.dropShadow", &Value::Null);
        assert_eq!(w.app.ui.dialog.as_ref().map(|d| d.id.as_str()), Some(ID), "it opens once the gesture ends");
    }

    /// Opens the dialog with Preview off on a new frame made after `window`'s, and returns that
    /// frame's id.
    fn dialog_on_a_new_frame(w: &mut Window) -> u64 {
        let id = w.app.run("frame.create", json!({"rect": [320, 320, 400, 400]})).unwrap()["id"].as_u64().unwrap();
        w.app.run("selection.set", json!({"ids": [id]})).unwrap();
        crate::menus::activate(&mut w.app, "object.dropShadow", &Value::Null);
        set_preview(w, false);
        w.idle();
        id
    }

    /// After Undo takes the dialog's frame away, a new frame gets an id of its own: OK and
    /// Preview leave the new frame alone and the status line says why.
    #[test]
    fn after_undo_a_new_frame_is_left_alone() {
        let (mut w, _) = window();
        let id = dialog_on_a_new_frame(&mut w);
        w.app.run("edit.undo", json!({})).unwrap();
        let new = w.app.run("frame.create", json!({"rect": [20, 20, 60, 60]})).unwrap()["id"].as_u64().unwrap();
        assert_ne!(new, id, "the new frame doesn't take the undone frame's id");
        let doc = w.app.session.active().unwrap().doc.clone();
        set_preview(&mut w, true);
        w.idle();
        assert!(w.app.session.active().unwrap().interaction.is_none(), "no preview");
        assert_eq!(status(&w), Some(json!(DOCUMENT_CHANGED)));
        assert_eq!(crate::dialogs::confirm(&mut w.app), Err(DOCUMENT_CHANGED.to_string()));
        assert_eq!(w.app.session.active().unwrap().doc, doc, "the new frame keeps no shadow");
    }

    /// A selection change while the dialog is open leaves its objects as they were: OK still
    /// applies the effects to them.
    #[test]
    fn a_selection_change_leaves_the_dialog_working() {
        let (mut w, first) = window();
        let id = dialog_on_a_new_frame(&mut w);
        w.app.run("selection.set", json!({"ids": [first]})).unwrap();
        w.idle();
        assert_eq!(status(&w), None);
        crate::dialogs::confirm(&mut w.app).unwrap();
        let doc = &w.app.session.active().unwrap().doc;
        assert!(doc.item(designcraft_doc::ItemId(id)).unwrap().effects.drop_shadow.on);
        assert!(!doc.item(designcraft_doc::ItemId(first)).unwrap().effects.drop_shadow.on);
    }

    /// A change to the dialog's object stops Preview and OK with the reason on the status line;
    /// once Undo puts the object back as it was, the reason goes and OK applies the effects.
    #[test]
    fn the_changed_reason_goes_when_undo_puts_the_object_back() {
        let (mut w, _) = window();
        let id = dialog_on_a_new_frame(&mut w);
        // The selection is still the dialog's frame.
        w.app.run("object.fill", json!({"swatch": "[Black]"})).unwrap();
        w.idle();
        assert_eq!(status(&w), Some(json!(DOCUMENT_CHANGED)));
        w.app.run("edit.undo", json!({})).unwrap();
        w.idle();
        assert_eq!(status(&w), None, "the reason goes");
        crate::dialogs::confirm(&mut w.app).unwrap();
        assert!(effects(&w.app, id).drop_shadow.on);
    }

    /// File › Revert keeps the document's uid but replaces it: a frame made after Revert gets an
    /// id of its own, and OK leaves the reverted document alone.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn after_revert_ok_leaves_the_reverted_document_alone() {
        let (mut w, _) = window();
        let dir = tempfile::tempdir().unwrap();
        w.app.run("file.saveAs", json!({"path": dir.path().join("revert.designcraft")})).unwrap();
        let uid = w.app.session.active().unwrap().uid;
        let id = dialog_on_a_new_frame(&mut w);
        w.app.run("file.revert", json!({})).unwrap();
        assert_eq!(w.app.session.active().unwrap().uid, uid, "Revert keeps the uid");
        let new = w.app.run("frame.create", json!({"rect": [20, 20, 60, 60]})).unwrap()["id"].as_u64().unwrap();
        assert_ne!(new, id, "the new frame doesn't take the dialog's id");
        let doc = w.app.session.active().unwrap().doc.clone();
        w.idle();
        assert_eq!(status(&w), Some(json!(DOCUMENT_CHANGED)));
        assert_eq!(crate::dialogs::confirm(&mut w.app), Err(DOCUMENT_CHANGED.to_string()));
        assert_eq!(w.app.session.active().unwrap().doc, doc, "nothing changes in the reverted document");
    }
}
