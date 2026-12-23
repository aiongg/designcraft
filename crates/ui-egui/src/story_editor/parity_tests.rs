//! The Story Editor's windows, the text it shows for markers and footnotes, and the selection it shares with the
//! document, driven by key events in the body of its first window.

use designcraft_doc::{CellAddr, Condition, FOOTNOTE_REF, Hyperlink, HyperlinkDest, HyperlinkSource, StoryId, TextSel};
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable};
use serde_json::json;

use crate::DesignApp;

type Window = Harness<'static, DesignApp>;

/// An app with a document and a text frame for each of `texts`, and their stories.
fn app(texts: &[&str]) -> (DesignApp, Vec<u64>) {
    let mut app = DesignApp::new_for_panel_tests(designcraft_engine::Session::new(), crate::Services::default());
    app.ui.language = "en".to_owned();
    app.run("file.new", json!({})).unwrap();
    let frame = |app: &mut DesignApp, text: &&str| {
        let r = app.run("frame.create", json!({"rect": [72, 72, 372, 672], "content": "text", "text": text, "caret": false})).unwrap();
        r["story"].as_u64().unwrap()
    };
    let stories = texts.iter().map(|text| frame(&mut app, text)).collect();
    (app, stories)
}

/// The body of `app`'s first editor window alone in a panel, after the focus reached its text.
fn harness(mut app: DesignApp) -> Window {
    let ctx = egui::Context::default();
    app.install_framework(&ctx);
    let mut ready = false;
    let mut h = Harness::builder().with_context(ctx).with_size(vec2(560.0, 520.0)).with_step_dt(0.05).build_ui_state(
        move |ui, app: &mut DesignApp| {
            if !ready {
                crate::theme::install_fonts(ui.ctx(), &app.ui.language);
                crate::theme::apply(ui.ctx(), &crate::theme::default_tokens());
                ready = true;
                return;
            }
            super::body(app, ui, super::PANEL);
        },
        app,
    );
    h.input_mut().max_texture_side = Some(8192);
    steps(&mut h, 6);
    h
}

fn steps(h: &mut Window, count: usize) {
    for _ in 0..count {
        let mut raw = std::mem::take(h.input_mut());
        let ctx = h.ctx.clone();
        h.state_mut().raw_input_hook(&ctx, &mut raw);
        *h.input_mut() = raw;
        h.step();
    }
}

fn press(h: &mut Window, key: Key, modifiers: Modifiers) {
    for pressed in [true, false] {
        h.input_mut().events.push(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
        steps(h, 1);
    }
    steps(h, 4);
}

fn type_text(h: &mut Window, text: &str) {
    h.input_mut().events.push(Event::Text(text.to_owned()));
    steps(h, 3);
}

/// The document's text selection: its cell, anchor and focus.
fn selection(h: &Window) -> Option<(Option<CellAddr>, usize, usize)> {
    h.state().session.active().unwrap().selection.text.map(|t| (t.cell, t.anchor, t.focus))
}

fn text_of(h: &Window, story: u64, cell: Option<CellAddr>) -> String {
    h.state().session.active().unwrap().doc.text_story(StoryId(story), cell).unwrap().text.clone()
}

/// Frames of two stories, one of them twice, open a window for each story; a story with a window gets no second one;
/// more windows than there are panels are refused as a whole; and the command run in the focused window hides it and
/// keeps it open.
#[test]
fn each_story_opens_one_window_up_to_the_limit() {
    let texts: Vec<String> = (0..super::PANELS.len() + 1).map(|k| format!("Story {k}")).collect();
    let (mut app, stories) = app(&texts.iter().map(String::as_str).collect::<Vec<_>>());
    let open = |app: &DesignApp| app.story_editors.iter().map(|w| w.target.story.0).collect::<Vec<_>>();
    app.run("edit.deselectAll", json!({})).unwrap();
    app.ui.status.clear();
    crate::menus::activate(&mut app, "app.storyEditor", &serde_json::Value::Null);
    assert!(!app.ui.status.is_empty() && app.ui.status_announce.is_some(), "with nothing selected the menu says why no window opens");
    assert!(open(&app).is_empty());
    let on_screen = |app: &DesignApp| crate::panel_docking::floating_panels(app).iter().filter(|p| super::is_panel(p)).count();
    app.run("app.storyEditor", json!({"stories": [stories[0], stories[1], stories[0]]})).unwrap();
    assert_eq!(open(&app), stories[..2]);
    assert_eq!(on_screen(&app), 2);
    app.run("app.storyEditor", json!({"story": stories[1]})).unwrap();
    assert_eq!(open(&app), stories[..2], "the story's window comes to the front");
    app.run("app.storyEditor", json!({"story": stories[1]})).unwrap();
    assert_eq!((open(&app).len(), on_screen(&app)), (2, 1), "in the focused window the command hides it");
    let refused = app.run("app.storyEditor", json!({"stories": stories}));
    assert!(refused.unwrap_err().contains("Close a Story Editor window"));
    assert_eq!(open(&app).len(), 2, "and opens none of them");
    app.run("app.storyEditor", json!({"stories": stories[..super::PANELS.len()]})).unwrap();
    assert_eq!(open(&app).len(), super::PANELS.len());
    let steps = app.session.active().unwrap().history.undo.len();
    app.run("app.storyEditorWindow", json!({"n": 2})).unwrap();
    assert_eq!(app.session.active().unwrap().history.undo.len(), steps, "windows add no undo step");
}

/// Windows opened by separate commands lie as far apart as those of one command, and a title names the document as its
/// tab does and the start of the story, on one line and cut where that goes on.
#[test]
fn no_window_opens_exactly_on_another() {
    let (mut app, stories) = app(&["One\nTwo\t\n three", "\n\nSecond", "Shared story in two windows"]);
    app.canvas_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1400.0, 900.0)));
    let corners = |app: &DesignApp| -> Vec<egui::Pos2> {
        app.story_editors.iter().map(|w| crate::panel_docking::floating_rect(app, w.panel()).expect("a floating window").min).collect()
    };
    let apart = |app: &DesignApp, count: usize| {
        let at = corners(app);
        assert_eq!(at.len(), count);
        for (k, a) in at.iter().enumerate() {
            assert!(at[..k].iter().all(|b| (*a - *b).length() > 10.0), "{at:?}");
        }
    };
    app.run("app.storyEditor", json!({"story": stories[0]})).unwrap();
    app.run("app.storyEditor", json!({"story": stories[1]})).unwrap();
    apart(&app, 2);
    app.run("app.storyEditorNewWindow", json!({"n": 1})).unwrap();
    apart(&app, 3);
    app.run("app.storyEditor", json!({"story": stories[2]})).unwrap();
    apart(&app, 4);
    let file = app.session.active().unwrap().title();
    let titles: Vec<String> = app.story_editors.iter().filter_map(|w| super::title(&app, w.panel())).collect();
    let expected = ["One Two three : 1", "Second", "One Two three : 3", "Shared story in two…"].map(|story| format!("{file}: {story}"));
    assert_eq!(titles, expected);
    app.session.doc_mut().unwrap().path = Some("/tmp/Brochure.designcraft".to_owned());
    assert_eq!(super::title(&app, super::PANEL).unwrap(), "Brochure.designcraft: One Two three : 1", "a saved document's file name");
}

/// A selection made with the keys in the editor is the document's; one made elsewhere moves the editor's, so that what
/// is typed replaces it; and Edit in Layout leaves it as it is.
#[test]
fn the_editor_and_the_document_share_one_selection() {
    let (mut app, stories) = app(&["one two three"]);
    app.run("text.select", json!({"story": stories[0], "anchor": 7, "focus": 7})).unwrap();
    app.run("app.storyEditor", json!({})).unwrap();
    let mut h = harness(app);
    assert_eq!(selection(&h), Some((None, 7, 7)), "the window opens at the document's caret");
    press(&mut h, Key::ArrowLeft, Modifiers::SHIFT);
    press(&mut h, Key::ArrowLeft, Modifiers::SHIFT);
    assert_eq!(selection(&h), Some((None, 7, 5)), "keys in the editor move the document's selection");
    h.state_mut().run("text.select", json!({"story": stories[0], "anchor": 0, "focus": 3})).unwrap();
    steps(&mut h, 6);
    assert_eq!(selection(&h), Some((None, 0, 3)), "the editor takes a selection made elsewhere over");
    type_text(&mut h, "X");
    assert_eq!(text_of(&h, stories[0], None), "X two three", "typing replaces it");
    let before = selection(&h);
    assert_eq!(before, Some((None, 1, 1)));
    h.state_mut().run("app.editInLayout", json!({})).unwrap();
    assert_eq!(selection(&h), before);
    assert!(!h.state().story_editors[0].shown, "the window is hidden, not closed");
}

/// A footnote's reference is one caret stop, one Backspace deletes it with its footnote, and Undo brings both back; the
/// label the editor shows for it never gets into the story.
#[test]
fn a_marker_is_deleted_whole_and_undone_whole() {
    let (mut app, stories) = app(&["ab"]);
    app.run("text.select", json!({"story": stories[0], "anchor": 1, "focus": 1})).unwrap();
    app.run("footnote.insert", json!({"text": "The note"})).unwrap();
    let text = format!("a{FOOTNOTE_REF}b");
    let mark = 1 + FOOTNOTE_REF.len_utf8();
    app.run("text.select", json!({"story": stories[0], "anchor": 1, "focus": 1})).unwrap();
    app.run("app.storyEditor", json!({})).unwrap();
    let mut h = harness(app);
    let notes = |h: &Window| h.state().session.active().unwrap().doc.story(StoryId(stories[0])).unwrap().notes.len();
    assert_eq!((text_of(&h, stories[0], None), notes(&h)), (text.clone(), 1), "the fixture has one footnote");
    assert!(h.query_by(|n| n.role() == Role::Label && n.label().as_deref() == Some("Footnote 1")).is_some(), "its reference is named");
    press(&mut h, Key::ArrowRight, Modifiers::NONE);
    assert_eq!(selection(&h), Some((None, mark, mark)), "one arrow key steps over it");
    press(&mut h, Key::Backspace, Modifiers::NONE);
    assert_eq!((text_of(&h, stories[0], None).as_str(), notes(&h)), ("ab", 0));
    assert_eq!(selection(&h), Some((None, 1, 1)));
    press(&mut h, Key::Z, Modifiers::COMMAND);
    assert_eq!((text_of(&h, stories[0], None), notes(&h)), (text, 1));
}

/// An expanded footnote is edited in its own field: the text goes to the footnote in one undo step and the story's text
/// stays. Collapsing it while its field has the focus takes the caret back to its reference.
#[test]
fn an_expanded_footnote_is_edited_inline() {
    let (mut app, stories) = app(&["ab\ncd"]);
    app.run("text.select", json!({"story": stories[0], "anchor": 1, "focus": 1})).unwrap();
    app.run("footnote.insert", json!({"text": "Note"})).unwrap();
    let id = app.session.active().unwrap().doc.story(StoryId(stories[0])).unwrap().notes[0].id;
    let note = CellAddr::footnote(id);
    app.session.doc_mut().unwrap().selection =
        designcraft_doc::Selection::text(TextSel { cell: Some(note), ..TextSel::caret(StoryId(stories[0]), 0) });
    app.run("view.storyEditorFootnotes", json!({"expanded": true})).unwrap();
    app.run("app.storyEditor", json!({})).unwrap();
    let mut h = harness(app);
    let story = text_of(&h, stories[0], None);
    let steps_before = h.state().session.active().unwrap().history.undo.len();
    let before = text_of(&h, stories[0], Some(note));
    assert!(h.query_by(|n| n.role() == Role::TreeItem && n.label().as_deref() == Some("Footnote 1")).is_some());
    type_text(&mut h, "X");
    assert_eq!(text_of(&h, stories[0], Some(note)), format!("X{before}"));
    assert_eq!(text_of(&h, stories[0], None), story);
    assert_eq!(h.state().session.active().unwrap().history.undo.len(), steps_before + 1);
    h.state_mut().run("view.storyEditorFootnotes", json!({"id": id, "expanded": false})).unwrap();
    steps(&mut h, 8);
    let at = story.find(FOOTNOTE_REF).unwrap();
    assert!(selection(&h).is_some_and(|(cell, _, focus)| cell.is_none() && (at..=at + FOOTNOTE_REF.len_utf8()).contains(&focus)));
}

/// The caret goes where an edit ends also when that is in another block, and what is typed in the next pass goes there:
/// Enter at the end of a paragraph with an expanded footnote starts the paragraph after the footnote's block. Deleting
/// the footnote joins the blocks again and keeps the keyboard in the text.
#[test]
fn typing_goes_on_where_an_edit_ends_in_another_block() {
    let (mut app, stories) = app(&["ab\ncd"]);
    app.run("text.select", json!({"story": stories[0], "anchor": 2, "focus": 2})).unwrap();
    app.run("footnote.insert", json!({"text": "Note"})).unwrap();
    app.run("view.storyEditorFootnotes", json!({"expanded": true})).unwrap();
    let end = 2 + FOOTNOTE_REF.len_utf8();
    app.run("text.select", json!({"story": stories[0], "anchor": end, "focus": end})).unwrap();
    app.run("app.storyEditor", json!({})).unwrap();
    let mut h = harness(app);
    h.input_mut().events.push(Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
    steps(&mut h, 2);
    type_text(&mut h, "X");
    type_text(&mut h, "Y");
    assert_eq!(text_of(&h, stories[0], None), format!("ab{FOOTNOTE_REF}\nXY\ncd"));
    // The footnote goes with its reference, and its block with it: the story is one field again.
    h.state_mut().run("text.select", json!({"story": stories[0], "anchor": end, "focus": end})).unwrap();
    steps(&mut h, 6);
    press(&mut h, Key::Backspace, Modifiers::NONE);
    type_text(&mut h, "Z");
    assert_eq!(text_of(&h, stories[0], None), "abZ\nXY\ncd");
}

/// Issue 3531: with paragraph marks shown, typing a first right-to-left letter does not move the text of the other
/// paragraphs.
#[test]
fn typing_a_right_to_left_letter_keeps_the_text_column() {
    fn origin(shape: &egui::Shape) -> Option<f32> {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().find_map(origin),
            egui::Shape::PaintChunk(chunk) => chunk.iter().find_map(|s| origin(&s.shape)),
            egui::Shape::Text(t) if t.galley.text().contains("two") => Some(t.pos.x),
            _ => None,
        }
    }
    let (mut app, stories) = app(&["one\ntwo\nthree"]);
    app.run("view.storyEditorParagraphMarks", json!({})).unwrap();
    app.run("app.storyEditor", json!({"story": stories[0]})).unwrap();
    let mut h = harness(app);
    let left = |h: &Window| h.output().shapes.iter().find_map(|s| origin(&s.shape)).expect("the story's text is painted");
    let before = left(&h);
    type_text(&mut h, "א");
    assert!(text_of(&h, stories[0], None).starts_with('א'));
    assert_eq!(left(&h), before);
}

/// In the whole window, where the dock runs a panel's body more than once in a pass: the editor opens at the document's
/// caret also with a footnote open, and counts the selection. A press on the canvas takes the focus from it, so that the
/// command brings the window up and does not hide it. The Window menu lists it.
#[test]
fn the_window_in_the_dock_keeps_its_caret_and_gives_the_focus_to_the_canvas() {
    let (mut app, stories) = app(&["one two\nthree"]);
    app.run("text.select", json!({"story": stories[0], "anchor": 7, "focus": 7})).unwrap();
    app.run("footnote.insert", json!({"text": "Note"})).unwrap();
    app.run("view.storyEditorFootnotes", json!({"expanded": true})).unwrap();
    app.run("text.select", json!({"story": stories[0], "anchor": 1, "focus": 1})).unwrap();
    app.run("app.storyEditor", json!({})).unwrap();
    let mut h = crate::test_window::open(app, vec2(1440.0, 900.0));
    h.run_steps(8);
    for pressed in [true, false] {
        h.event(Event::Key { key: Key::ArrowRight, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE });
        h.run_steps(2);
    }
    let caret = h.state().app.session.active().unwrap().selection.text.map(|t| t.focus);
    assert_eq!(caret, Some(2), "the arrow key goes on from the document's caret");
    h.state_mut().app.run("text.select", json!({"story": stories[0], "anchor": 0, "focus": 3})).unwrap();
    h.run_steps(6);
    let counted = |n: &egui_kittest::Node<'_>| n.accesskit_node().value().is_some_and(|text| text.starts_with("Selection: 1 words"));
    assert!(h.root().children_recursive().any(|n| counted(&n)), "the footer counts the selection");

    let click = |h: &mut Harness<'static, crate::test_window::Window>, at: egui::Pos2| {
        h.hover_at(at);
        h.drag_at(at);
        h.drop_at(at);
        h.run_steps(4);
    };
    let canvas = h.state().app.canvas_rect.unwrap();
    click(&mut h, canvas.right_top() + vec2(-40.0, 40.0));
    assert!(!super::windows::has_focus(&h.state().app), "a press on the canvas takes the focus");
    h.state_mut().app.run("app.storyEditor", json!({"story": stories[0]})).unwrap();
    h.run_steps(4);
    assert!(h.state().app.story_editors[0].shown, "the window comes up again");

    let title = h.get_by(|n| n.role() == Role::MenuItem && n.label().as_deref() == Some("Window")).rect().center();
    click(&mut h, title);
    let listed = super::title(&h.state().app, super::PANEL).unwrap();
    let row = h.query_by(|n| matches!(n.role(), Role::MenuItem | Role::MenuItemCheckBox) && n.label().as_deref() == Some(listed.as_str()));
    assert!(row.is_some(), "the menu lists the window");
}

/// A Shift-click in another block takes the selection to the edge of its own block and leaves the keyboard there.
#[test]
fn a_shift_click_in_another_block_selects_to_the_blocks_edge() {
    let (mut app, stories) = app(&["ab\ncd"]);
    app.run("text.select", json!({"story": stories[0], "anchor": 2, "focus": 2})).unwrap();
    app.run("footnote.insert", json!({"text": "Note"})).unwrap();
    app.run("view.storyEditorFootnotes", json!({"expanded": true})).unwrap();
    let end = 2 + FOOTNOTE_REF.len_utf8();
    app.run("text.select", json!({"story": stories[0], "anchor": 1, "focus": 1})).unwrap();
    app.run("app.storyEditor", json!({})).unwrap();
    let mut h = harness(app);
    let field = h.query_all_by(|n| n.role() == Role::MultilineTextInput && n.value().as_deref() == Some("cd")).next();
    let at = field.expect("the second paragraph has a field").rect().center();
    h.input_mut().events.extend([Event::ModifiersChanged(Modifiers::SHIFT), Event::PointerMoved(at)]);
    steps(&mut h, 1);
    for pressed in [true, false] {
        h.input_mut().events.push(Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::SHIFT });
        steps(&mut h, 2);
    }
    h.input_mut().events.push(Event::ModifiersChanged(Modifiers::NONE));
    steps(&mut h, 6);
    assert_eq!(selection(&h), Some((None, 1, end)));
    assert!(h.state().ui.status_announce.is_some() || !h.state().ui.status.is_empty(), "the status line says why");
    type_text(&mut h, "X");
    assert_eq!(text_of(&h, stories[0], None), "aX\ncd", "typing replaces the selection");
}

/// What the window's one text field shows, its fixed spaces as plain ones.
fn shown(h: &Window) -> String {
    let field = h.get_by(|n| n.role() == Role::MultilineTextInput && !n.is_hidden());
    field.value().unwrap_or_default().replace('\u{A0}', " ")
}

fn named(h: &Window, name: &str) -> bool {
    h.query_all_by(|n| n.role() == Role::Label && !n.is_hidden() && n.label().as_deref() == Some(name)).next().is_some()
}

/// Hidden text shows as one mark, returns included: the caret steps over it, the text around it is edited as ever, and
/// what is typed right after it shows and is not hidden with it.
#[test]
fn hidden_text_is_one_mark_and_typing_beside_it_shows() {
    let (mut app, stories) = app(&["one two\nthree"]);
    app.session
        .edit(|doc, _| {
            doc.conditions.push(Condition { name: "Draft".into(), color: [0, 0, 0], visible: false });
            doc.story_mut(StoryId(stories[0])).unwrap().format_chars(4..10, |f| f.over.conditions = Some(vec!["Draft".into()]));
            Ok(())
        })
        .unwrap();
    app.run("text.select", json!({"story": stories[0], "anchor": 10, "focus": 10})).unwrap();
    app.run("app.storyEditor", json!({})).unwrap();
    let mut h = harness(app);
    let value = shown(&h);
    assert!(value.starts_with("one ") && value.ends_with("ree") && !value.contains("two") && !value.contains('\n'), "{value:?}");
    assert!(named(&h, "Hidden text: Draft"));
    press(&mut h, Key::ArrowLeft, Modifiers::NONE);
    assert_eq!(selection(&h), Some((None, 4, 4)), "one arrow key steps over it");
    press(&mut h, Key::ArrowRight, Modifiers::NONE);
    type_text(&mut h, "X");
    assert_eq!(text_of(&h, stories[0], None), "one two\nthXree");
    assert!(shown(&h).ends_with("Xree"), "{:?}", shown(&h));
}

/// A hyperlink's source has a mark at each end, a link in another one inside its marks, and none of it is in the story.
#[test]
fn a_hyperlink_has_a_mark_at_each_end() {
    let (mut app, stories) = app(&["one two three"]);
    app.session
        .edit(|doc, _| {
            for (id, start, end, to) in [(9001, 4, 7, "inner"), (9002, 0, 7, "outer")] {
                let source = HyperlinkSource::Text { story: StoryId(stories[0]), start, end };
                doc.hyperlinks.push(Hyperlink { id, name: to.into(), source, dest: HyperlinkDest::Url(to.into()), visible: false });
            }
            Ok(())
        })
        .unwrap();
    app.run("text.select", json!({"story": stories[0], "anchor": 13, "focus": 13})).unwrap();
    app.run("app.storyEditor", json!({})).unwrap();
    let mut h = harness(app);
    assert_eq!(shown(&h), " H one  H two H  H  three");
    for name in ["Hyperlink to outer", "Hyperlink to inner", "End of hyperlink to inner", "End of hyperlink to outer"] {
        assert!(named(&h, name), "{name}");
    }
    type_text(&mut h, "!");
    assert_eq!(text_of(&h, stories[0], None), "one two three!");
}

/// A variable shows its name; its result is in its accessible name.
#[test]
fn a_variable_shows_its_name() {
    let (mut app, stories) = app(&["ab"]);
    app.run("variables.define", json!({"name": "Motto", "type": "custom", "text": "two words"})).unwrap();
    app.run("text.select", json!({"story": stories[0], "anchor": 1, "focus": 1})).unwrap();
    app.run("variables.insert", json!({"name": "Motto"})).unwrap();
    app.run("app.storyEditor", json!({"story": stories[0]})).unwrap();
    let h = harness(app);
    assert_eq!(shown(&h), "a Motto b");
    assert!(named(&h, "Variable Motto: two words"));
}

/// The style name column shows a list paragraph's number before the style's name, counted as the page counts it.
#[test]
fn a_list_paragraphs_number_is_in_the_style_column() {
    let (mut app, stories) = app(&["one\ntwo\nthree"]);
    app.run("text.select", json!({"story": stories[0], "anchor": 0, "focus": 7})).unwrap();
    app.run("type.para", json!({"attrs": {"listType": "numbers"}})).unwrap();
    app.run("app.storyEditor", json!({"story": stories[0]})).unwrap();
    let h = harness(app);
    let labels = |start: &str| h.query_all_by(|n| n.role() == Role::Label && n.label().is_some_and(|label| label.starts_with(start))).count();
    assert_eq!((labels("1. "), labels("2. "), labels("3. ")), (1, 1, 0));
}
