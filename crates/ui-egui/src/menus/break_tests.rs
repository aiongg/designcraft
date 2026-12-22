//! The keys of Type › Insert Break Character.

use egui::{Key, Modifiers};
use serde_json::json;

use super::tests::{native_frame, story_text};

/// A key the user gave another command before the breaks had keys stays that command's, with the caret in text too, and
/// the break's menu row shows none.
#[test]
fn a_stored_custom_key_wins_over_a_breaks_default() {
    let mut app = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    app.ui = crate::UiState::from_preferences_json(br#"{"shortcuts": {"app.preferences": "Cmd+Alt+Return"}}"#).unwrap();
    let ctx = crate::test_window::context();
    app.run("file.new", json!({})).unwrap();
    let frame = app.run("frame.create", json!({"rect": [36, 36, 300, 200], "content": "text", "text": "ab"})).unwrap();
    app.select_tool("type");
    app.run("text.select", json!({"story": frame["story"], "anchor": 1})).unwrap();
    native_frame(&mut app, &ctx, vec![], None);
    assert_eq!(super::shortcut_of(&app, "app.insertColumnBreak"), None);
    assert!(super::shortcut_of(&app, "app.insertFrameBreak").is_some(), "the other breaks keep theirs");
    let press =
        egui::Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND | Modifiers::ALT };
    native_frame(&mut app, &ctx, vec![press], None);
    assert_eq!(app.ui.dialog.as_ref().map(|d| d.id.as_str()), Some("preferences"));
    assert_eq!(story_text(&app, &frame["story"]), "ab");
}

/// Each key puts its own break in the text being edited, once however long it is held, and does nothing with a frame
/// selected. Cmd+Return stays Quick Apply's.
#[test]
fn break_keys_work_in_text_only_and_leave_quick_apply_its_key() {
    let mut app = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
    let ctx = crate::test_window::context();
    app.run("file.new", json!({})).unwrap();
    let frame = app.run("frame.create", json!({"rect": [36, 36, 300, 200], "content": "text", "text": "ab", "caret": false})).unwrap();
    let story = &frame["story"];
    // A press with no release before it is the key held down.
    let key = |pressed, modifiers| vec![egui::Event::Key { key: Key::Enter, physical_key: None, pressed, repeat: false, modifiers }];
    let cmd = Modifiers::COMMAND;
    for (modifiers, ch) in [
        (cmd | Modifiers::SHIFT, designcraft_doc::PAGE_BREAK),
        (cmd | Modifiers::ALT, designcraft_doc::COLUMN_BREAK),
        (cmd | Modifiers::ALT | Modifiers::SHIFT, designcraft_doc::FRAME_BREAK),
    ] {
        app.select_tool("selection");
        app.run("selection.set", json!({"ids": [frame["id"]]})).unwrap();
        assert!(crate::keys::TEXT_ONLY_COMMANDS.iter().all(|id| !super::enabled(&app, id)), "automation reads them as disabled too");
        native_frame(&mut app, &ctx, key(true, modifiers), None);
        native_frame(&mut app, &ctx, key(false, modifiers), None);
        assert_eq!(story_text(&app, story), "ab", "{ch:?} with the frame selected");

        app.select_tool("type");
        app.run("text.select", json!({"story": story, "anchor": 1})).unwrap();
        assert!(crate::keys::TEXT_ONLY_COMMANDS.iter().all(|id| super::enabled(&app, id)));
        native_frame(&mut app, &ctx, vec![], None);
        native_frame(&mut app, &ctx, key(true, modifiers), None);
        native_frame(&mut app, &ctx, key(true, modifiers), None);
        native_frame(&mut app, &ctx, key(false, modifiers), None);
        assert_eq!(story_text(&app, story), format!("a{ch}\nb"));
        app.run("edit.undo", json!({})).unwrap();
        assert_eq!(story_text(&app, story), "ab");
    }
    app.run("text.select", json!({"story": story, "anchor": 1})).unwrap();
    native_frame(&mut app, &ctx, key(true, cmd), None);
    assert!(app.ui.palette.is_some(), "Quick Apply opens");
    assert_eq!(story_text(&app, story), "ab");
}
