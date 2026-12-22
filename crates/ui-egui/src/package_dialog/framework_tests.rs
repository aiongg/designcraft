use super::*;
use egui::{Event, Key, Modifiers, PointerButton, accesskit::Role};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

type History = Vec<(String, Arc<designcraft_doc::Document>, designcraft_doc::Selection)>;
#[derive(Clone)]
struct QuietDoc {
    uid: u64,
    epoch: u64,
    revision: u64,
    saved_revision: u64,
    history_limit: usize,
    document: Arc<designcraft_doc::Document>,
    saved: Arc<designcraft_doc::Document>,
    undo: History,
    redo: History,
    selection: designcraft_doc::Selection,
    dirty: bool,
}
#[derive(Clone)]
struct Quiet {
    documents: Vec<QuietDoc>,
    active: Option<u64>,
    journal: Vec<(String, Value)>,
}
fn snapshot(app: &DesignApp) -> Quiet {
    let history = |entries: &[designcraft_engine::HistoryEntry]| -> History {
        entries.iter().map(|e| (e.label.clone(), e.doc.clone(), e.selection.clone())).collect()
    };
    Quiet {
        documents: app
            .session
            .documents()
            .iter()
            .map(|st| QuietDoc {
                uid: st.uid,
                epoch: st.identity_epoch,
                revision: st.revision,
                saved_revision: st.saved_revision,
                history_limit: st.history.limit,
                document: st.doc.clone(),
                saved: st.saved_doc.clone(),
                undo: history(&st.history.undo),
                redo: history(&st.history.redo),
                selection: st.selection.clone(),
                dirty: st.is_dirty(),
            })
            .collect(),
        active: app.session.active().map(|st| st.uid),
        journal: app.session.journal.clone(),
    }
}
fn assert_quiet(h: &Harness<'_, DesignApp>, before: &Quiet) {
    let now = snapshot(h.state());
    assert_eq!(now.active, before.active);
    assert_eq!(now.journal, before.journal, "navigation, canceled folders and draft editing execute no commands");
    assert_eq!(now.documents.len(), before.documents.len());
    for (now, before) in now.documents.iter().zip(&before.documents) {
        assert_eq!(
            (now.uid, now.epoch, now.revision, now.saved_revision, now.history_limit, now.dirty),
            (before.uid, before.epoch, before.revision, before.saved_revision, before.history_limit, before.dirty)
        );
        assert_eq!(now.document.as_ref(), before.document.as_ref());
        assert_eq!(now.saved.as_ref(), before.saved.as_ref());
        assert_eq!(now.selection, before.selection);
        assert_eq!(now.undo, before.undo);
        assert_eq!(now.redo, before.redo);
        assert!(Arc::ptr_eq(&now.document, &before.document), "even the live allocation is unchanged for every document");
        assert!(Arc::ptr_eq(&now.saved, &before.saved));
    }
}
fn app() -> DesignApp {
    let mut app = DesignApp::new_for_panel_tests(designcraft_engine::Session::new(), crate::Services::default());
    app.ui.language = "en".into();
    app.run("file.new", json!({"title": "Package fixture"})).unwrap();
    open(&mut app).unwrap();
    app
}
fn instructions_fixture() -> DesignApp {
    let mut app = app();
    let doc = app.session.active().unwrap().uid;
    // Explicit second-stage DTO fixture; the full journey below reaches this stage via Package….
    app.ui.dialog = Some(Dialog::new(INSTRUCTIONS, json!({"doc": doc, "idml": true, "pdf": false})));
    app
}
fn cancelled_folders(app: &mut DesignApp) -> Arc<AtomicUsize> {
    let requests = Arc::new(AtomicUsize::new(0));
    let observed = requests.clone();
    let mut answer = crate::app::file_dialogs::testing::answer_with(None);
    app.answer_dialogs(move |request| {
        if matches!(request, craft_dialogs::Request::File(_)) {
            observed.fetch_add(1, Ordering::SeqCst);
        }
        answer(request)
    });
    requests
}
fn harness(app: DesignApp) -> Harness<'static, DesignApp> {
    let normal_ui = app.ui.dialog.as_ref().is_some_and(|d| d.id == INSTRUCTIONS);
    harness_stage(app, normal_ui, false)
}
fn normal_harness(app: DesignApp) -> Harness<'static, DesignApp> {
    harness_stage(app, true, false)
}
fn harness_stage(mut app: DesignApp, normal_ui: bool, disabled: bool) -> Harness<'static, DesignApp> {
    let ctx = egui::Context::default();
    app.install_framework(&ctx);
    app.raw_input_hook(&ctx, &mut egui::RawInput::default());
    let mut ready = false;
    let mut h = Harness::builder().with_context(ctx).with_size(egui::vec2(1100.0, 1000.0)).build_ui_state(
        move |ui, app: &mut DesignApp| {
            if normal_ui {
                if disabled {
                    ui.disable();
                }
                app.ui(ui);
                return;
            }
            if !ready {
                crate::theme::install_fonts(ui.ctx(), &app.ui.language);
                crate::theme::apply(ui.ctx(), &crate::theme::default_tokens());
                ready = true;
                return;
            }
            crate::dialogs::show(app, ui.ctx());
        },
        app,
    );
    h.input_mut().max_texture_side = Some(8192);
    idle(&mut h, 3);
    h
}
fn event(h: &mut Harness<'_, DesignApp>, event: Event) {
    h.input_mut().events.push(event);
    idle(h, 1);
}
fn idle(h: &mut Harness<'_, DesignApp>, frames: usize) {
    for _ in 0..frames {
        let mut raw = std::mem::take(h.input_mut());
        let ctx = h.ctx.clone();
        h.state_mut().raw_input_hook(&ctx, &mut raw);
        *h.input_mut() = raw;
        h.step();
    }
}
fn key(h: &mut Harness<'_, DesignApp>, key: Key, modifiers: Modifiers) {
    for pressed in [true, false] {
        event(h, Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
    }
    event(h, Event::ModifiersChanged(Modifiers::NONE));
    idle(h, 3);
}
fn click_at(h: &mut Harness<'_, DesignApp>, pos: egui::Pos2) {
    event(h, Event::PointerMoved(pos));
    for pressed in [true, false] {
        event(h, Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
    }
    idle(h, 3);
}
fn click(h: &mut Harness<'_, DesignApp>, role: Role, name: &str) {
    let pos = h.get_by_role_and_label(role, name).rect().center();
    click_at(h, pos);
}
fn page(h: &mut Harness<'_, DesignApp>, name: &str) {
    click(h, Role::ListItem, name);
}
#[track_caller]
fn draft<'a>(h: &'a Harness<'_, DesignApp>) -> &'a Dialog {
    h.state().ui.dialog.as_ref().unwrap()
}
fn field_role(label: &str) -> Role {
    match label {
        "Address:" | "Instructions:" => Role::MultilineTextInput,
        _ => Role::TextInput,
    }
}
fn type_field(h: &mut Harness<'_, DesignApp>, label: &str, text: &str) {
    click(h, field_role(label), label);
    key(h, Key::A, Modifiers::COMMAND);
    event(h, Event::Text(text.into()));
    idle(h, 3);
}
fn pick_pdf(h: &mut Harness<'_, DesignApp>, preset: &str) {
    click(h, Role::ComboBox, "PDF Preset:");
    let pos = h.get_by_label(preset).rect().center();
    click_at(h, pos);
    assert_eq!(draft(h).s("pdfPreset"), preset);
}
fn diagnostic_fixture(app: &mut DesignApp) {
    // Synthetic display fixture, NOT a genuine missing-link/font or packaging-I/O proof.
    app.ui.dialog.as_mut().unwrap().fields.extend(
        json!({
            "fonts": [
                {"name":"Fixture Installed Font", "source":"installed", "status":"ok"},
                {"name":"Fixture Missing Font", "source":"document", "status":"missing"},
                {"name":"Fixture Substituted Font", "source":"bundled", "status":"substituted"}
            ],
            "links": [
                {"name":"fixture-ok.png", "page":"1", "status":"ok"},
                {"name":"fixture-missing.png", "page":"2", "status":"missing"},
                {"name":"fixture-modified.png", "page":"3", "status":"modified"},
                {"name":"fixture-embedded.png", "page":"4", "status":"embedded"}
            ],
            "spot": ["Fixture Spot Blue", "Fixture Spot Orange"]
        })
        .as_object()
        .unwrap()
        .clone(),
    );
}

#[test]
fn sdk_package_diagnostic_pages_and_problem_filters_are_draft_only() {
    let mut app = app();
    diagnostic_fixture(&mut app);
    let before = snapshot(&app);
    let mut h = harness(app);
    let expected = vec![
        ("Fonts: 3 in use, 1 unavailable".to_owned(), true),
        ("Links and Images: 4 linked, 1 changed, 1 not found".to_owned(), true),
        ("Embedded images: 1".to_owned(), false),
        ("Colors and Inks: 4 process, 2 spot".to_owned(), false),
    ];
    assert_eq!(summary_lines("en", draft(&h)), expected);
    for (line, _) in &expected {
        assert!(h.get_by_label(line).rect().is_positive());
    }
    // A table row is a list item; its first cell carries the same name.
    page(&mut h, "Fonts");
    assert_eq!(draft(&h).s("page"), "fonts");
    assert!(h.query_by_role_and_label(Role::ListItem, "Fixture Installed Font").is_some());
    click(&mut h, Role::CheckBox, "Show Problems Only");
    assert!(draft(&h).b("problemsOnly"));
    assert!(h.query_by_role_and_label(Role::ListItem, "Fixture Installed Font").is_none());
    for label in ["Fixture Missing Font", "Fixture Substituted Font"] {
        assert!(h.get_by_role_and_label(Role::ListItem, label).rect().is_positive());
    }
    page(&mut h, "Links and Images");
    for label in ["fixture-ok.png", "fixture-embedded.png"] {
        assert!(h.query_by_role_and_label(Role::ListItem, label).is_none());
    }
    for label in ["fixture-missing.png", "fixture-modified.png"] {
        assert!(h.get_by_role_and_label(Role::ListItem, label).rect().is_positive());
    }
    click(&mut h, Role::CheckBox, "Show Problems Only");
    for label in ["fixture-ok.png", "fixture-embedded.png"] {
        assert!(h.get_by_role_and_label(Role::ListItem, label).rect().is_positive());
    }
    page(&mut h, "Colors and Inks");
    for label in ["Process Cyan", "Process Magenta", "Process Yellow", "Process Black", "Fixture Spot Blue", "Fixture Spot Orange"] {
        assert!(h.get_by_role_and_label(Role::ListItem, label).rect().is_positive());
    }
    page(&mut h, "Summary");
    assert_eq!(draft(&h).s("page"), "summary");
    assert_quiet(&h, &before);
    click(&mut h, Role::Button, "Cancel");
    assert!(h.state().ui.dialog.is_none());
    assert_quiet(&h, &before);
}

#[test]
fn sdk_package_inclusion_flags_and_pdf_preset_preserve_draft_mapping() {
    let app = app();
    let before = snapshot(&app);
    let mut h = harness(app);
    assert!(draft(&h).b("idml"));
    assert!(!draft(&h).b("pdf"));
    let initial = draft(&h).s("pdfPreset");
    assert!(h.get_by_role_and_label(Role::ComboBox, "PDF Preset:").accesskit_node().is_disabled());
    click(&mut h, Role::ComboBox, "PDF Preset:");
    assert_eq!(draft(&h).s("pdfPreset"), initial);
    assert!(h.query_by_role_and_label(Role::ListBox, "PDF Preset:").is_none());
    click(&mut h, Role::CheckBox, "Include IDML");
    click(&mut h, Role::CheckBox, "Create Printing Instructions");
    assert!(!draft(&h).b("idml"));
    assert!(draft(&h).b("instructions"));
    click(&mut h, Role::CheckBox, "Include PDF (Print)");
    assert!(!h.get_by_role_and_label(Role::ComboBox, "PDF Preset:").accesskit_node().is_disabled());
    pick_pdf(&mut h, "PDF/X-4");
    assert_eq!(pdf_param(draft(&h)), crate::dialogs::pdf_preset_params("PDF/X-4"));
    assert_eq!(pdf_param(draft(&h))["standard"], "x4");
    click(&mut h, Role::CheckBox, "Include PDF (Print)");
    assert_eq!(draft(&h).s("pdfPreset"), "PDF/X-4");
    assert_eq!(pdf_param(draft(&h)), json!(false));
    click(&mut h, Role::Button, "Cancel");
    assert!(h.state().ui.dialog.is_none());
    assert_quiet(&h, &before);
}

#[test]
fn sdk_package_two_stage_all_seven_fields_continue_to_actual_cancelled_folder() {
    let mut app = app();
    let requests = cancelled_folders(&mut app);
    let before = snapshot(&app);
    let uid = app.session.active().unwrap().uid;
    let mut h = normal_harness(app);
    click(&mut h, Role::CheckBox, "Create Printing Instructions");
    click(&mut h, Role::CheckBox, "Include IDML");
    click(&mut h, Role::CheckBox, "Include PDF (Print)");
    pick_pdf(&mut h, "PDF/X-4");
    click(&mut h, Role::Button, "Package…");
    assert_eq!(draft(&h).id, INSTRUCTIONS);
    assert_eq!(draft(&h).fields["doc"], uid);
    assert!(!draft(&h).b("idml"));
    assert_eq!(draft(&h).fields["pdf"], crate::dialogs::pdf_preset_params("PDF/X-4"));
    assert_eq!(requests.load(Ordering::SeqCst), 0, "stage one asks no folder when instructions were requested");
    for (key_name, label, text) in [
        ("contact", "Contact:", "Dana"),
        ("company", "Company:", "Print Lab"),
        ("address", "Address:", "1 Studio Lane\nTown"),
        ("phone", "Phone:", "+1 408 0100"),
        ("fax", "Fax:", "+1 408 0101"),
        ("email", "Email:", "press@example.test"),
        ("instructions", "Instructions:", "Keep plates separate.\nCall first."),
    ] {
        type_field(&mut h, label, text);
        assert_eq!(draft(&h).s(key_name), text);
        assert_eq!(h.get_by_role_and_label(field_role(label), label).value().as_deref(), Some(text));
    }
    assert_eq!(
        instructions_text(draft(&h)),
        "Contact: Dana\nCompany: Print Lab\nAddress: 1 Studio Lane\n  Town\nPhone: +1 408 0100\nFax: +1 408 0101\nEmail: press@example.test\n\nKeep plates separate.\nCall first.\n"
    );
    assert_quiet(&h, &before);
    click(&mut h, Role::Button, "Continue");
    h.state_mut().settle_dialogs();
    idle(&mut h, 3);
    assert_eq!(requests.load(Ordering::SeqCst), 1);
    assert!(h.state().ui.dialog.is_none());
    assert_quiet(&h, &before);
    h.state_mut().settle_dialogs();
    idle(&mut h, 3);
    assert_eq!(requests.load(Ordering::SeqCst), 1, "no idle folder or package replay");
    assert_quiet(&h, &before);
}

#[test]
fn sdk_package_direct_folder_cancel_is_once_and_never_packages() {
    let mut app = app();
    let requests = cancelled_folders(&mut app);
    let before = snapshot(&app);
    let mut h = harness(app);
    assert!(!draft(&h).b("instructions"));
    click(&mut h, Role::Button, "Package…");
    h.state_mut().settle_dialogs();
    idle(&mut h, 3);
    assert_eq!(requests.load(Ordering::SeqCst), 1);
    assert!(h.state().ui.dialog.is_none());
    assert_quiet(&h, &before);
    h.state_mut().settle_dialogs();
    idle(&mut h, 3);
    assert_eq!(requests.load(Ordering::SeqCst), 1);
    assert_quiet(&h, &before);
}

#[test]
fn sdk_package_both_stages_reject_stale_document_without_folder_or_write() {
    for second_stage in [false, true] {
        let mut app = app();
        let stale = app.ui.dialog.take().unwrap();
        let old_uid = app.session.active().unwrap().uid;
        app.run("file.new", json!({"title":"Other document"})).unwrap();
        assert_ne!(app.session.active().unwrap().uid, old_uid);
        // Explicit stale pending-dialog fixture; actual footer and unchanged validator must refuse it.
        let pending = if second_stage {
            Dialog::new(INSTRUCTIONS, json!({"doc": old_uid, "idml": true, "pdf": false, "contact":"Retain me", "instructions":"Do not package"}))
        } else {
            stale
        };
        let fields = pending.fields.clone();
        app.ui.dialog = Some(pending);
        let requests = cancelled_folders(&mut app);
        let before = snapshot(&app);
        let mut h = harness(app);
        click(&mut h, Role::Button, if second_stage { "Continue" } else { "Package…" });
        assert_eq!(draft(&h).fields, fields, "refusal retains all draft fields");
        assert_eq!(h.state().ui.status, "the active document changed after the Package dialog opened");
        h.state_mut().settle_dialogs();
        idle(&mut h, 3);
        assert_eq!(requests.load(Ordering::SeqCst), 0);
        assert_quiet(&h, &before);
        click(&mut h, Role::Button, "Cancel");
        assert!(h.state().ui.dialog.is_none());
        assert_quiet(&h, &before);
    }
}

#[test]
fn sdk_package_natural_tab_and_multiline_enter_do_not_continue() {
    let mut app = instructions_fixture();
    let requests = cancelled_folders(&mut app);
    let before = snapshot(&app);
    let mut h = harness(app);
    click(&mut h, Role::TextInput, "Contact:");
    assert!(h.get_by_role_and_label(Role::TextInput, "Contact:").is_focused());
    key(&mut h, Key::Tab, Modifiers::NONE);
    assert!(h.get_by_role_and_label(Role::TextInput, "Company:").is_focused());
    event(&mut h, Event::Text("Keyboard company".into()));
    key(&mut h, Key::Tab, Modifiers::NONE);
    assert!(h.get_by_role_and_label(Role::MultilineTextInput, "Address:").is_focused());
    event(&mut h, Event::Text("Line one".into()));
    key(&mut h, Key::Enter, Modifiers::NONE);
    event(&mut h, Event::Text("Line two".into()));
    idle(&mut h, 3);
    assert_eq!(draft(&h).s("company"), "Keyboard company");
    assert_eq!(draft(&h).s("address"), "Line one\nLine two");
    assert_eq!(draft(&h).id, INSTRUCTIONS);
    type_field(&mut h, "Instructions:", "Proof");
    key(&mut h, Key::Enter, Modifiers::NONE);
    assert_eq!(draft(&h).s("instructions"), "Proof\n");
    assert_eq!(draft(&h).id, INSTRUCTIONS);
    h.state_mut().settle_dialogs();
    assert_eq!(requests.load(Ordering::SeqCst), 0, "real multiline Enter is local, never Continue");
    assert_quiet(&h, &before);
    click(&mut h, Role::Button, "Cancel");
    assert!(h.state().ui.dialog.is_none());
    assert_quiet(&h, &before);
    // No host-Escape assertion: the shared footer/key adapter is outside this file's lease.
}

#[test]
fn sdk_package_long_contact_company_and_instructions_retain_exact_text() {
    let mut app = instructions_fixture();
    let requests = cancelled_folders(&mut app);
    let before = snapshot(&app);
    let mut h = harness(app);
    let contact = "C".repeat(1300);
    let company = "D".repeat(1500);
    let instructions = format!("{}\nThen call.", "Keep inks separate. ".repeat(80));
    for (key_name, label, text) in
        [("contact", "Contact:", &contact), ("company", "Company:", &company), ("instructions", "Instructions:", &instructions)]
    {
        assert!(text.chars().count() > 1024);
        type_field(&mut h, label, text);
        assert_eq!(draft(&h).s(key_name), *text);
        assert_eq!(h.get_by_role_and_label(field_role(label), label).value().as_deref(), Some(text.as_str()));
    }
    assert_eq!(instructions_text(draft(&h)), format!("Contact: {contact}\nCompany: {company}\n\n{instructions}\n"));
    click(&mut h, Role::Button, "Cancel");
    assert!(h.state().ui.dialog.is_none());
    h.state_mut().settle_dialogs();
    assert_eq!(requests.load(Ordering::SeqCst), 0);
    assert_quiet(&h, &before);
}

#[test]
fn sdk_package_normal_single_line_enter_continues_once_to_cancelled_folder() {
    let mut app = instructions_fixture();
    let requests = cancelled_folders(&mut app);
    let before = snapshot(&app);
    let mut h = normal_harness(app);
    click(&mut h, Role::TextInput, "Company:");
    assert!(h.get_by_role_and_label(Role::TextInput, "Company:").is_focused());
    event(&mut h, Event::Text("Keyboard company".into()));
    assert_eq!(draft(&h).s("company"), "Keyboard company");
    key(&mut h, Key::Enter, Modifiers::NONE);
    h.state_mut().settle_dialogs();
    idle(&mut h, 3);
    assert_eq!(requests.load(Ordering::SeqCst), 1, "untaken single-line Submit takes the real default Continue once");
    assert!(h.state().ui.dialog.is_none());
    assert_quiet(&h, &before);
    h.state_mut().settle_dialogs();
    idle(&mut h, 3);
    assert_eq!(requests.load(Ordering::SeqCst), 1, "released/idle input never requests a second folder");
    assert_quiet(&h, &before);
}

#[test]
fn sdk_package_normal_pointer_cancel_and_quiet_escape_are_no_io() {
    for pointer_cancel in [true, false] {
        let mut app = instructions_fixture();
        let requests = cancelled_folders(&mut app);
        let before = snapshot(&app);
        let mut h = normal_harness(app);
        if pointer_cancel {
            click(&mut h, Role::Button, "Cancel");
        } else {
            // Leave every clean field by natural Tab. Either footer button may be first
            // in the platform's display order; neither owns a text-edit Escape.
            click(&mut h, Role::TextInput, "Contact:");
            assert!(h.get_by_role_and_label(Role::TextInput, "Contact:").is_focused());
            for _ in 0..7 {
                key(&mut h, Key::Tab, Modifiers::NONE);
            }
            assert!(
                h.get_by_role_and_label(Role::Button, "Continue").is_focused() || h.get_by_role_and_label(Role::Button, "Cancel").is_focused(),
                "quiet Escape starts on a real footer button, outside a text editor"
            );
            key(&mut h, Key::Escape, Modifiers::NONE);
        }
        assert!(h.state().ui.dialog.is_none());
        h.state_mut().settle_dialogs();
        idle(&mut h, 3);
        assert_eq!(requests.load(Ordering::SeqCst), 0);
        assert_quiet(&h, &before);
    }
}

#[test]
fn sdk_package_normal_disabled_instructions_cannot_continue_or_write() {
    let mut app = instructions_fixture();
    let requests = cancelled_folders(&mut app);
    let fields = app.ui.dialog.as_ref().unwrap().fields.clone();
    let before = snapshot(&app);
    let mut h = harness_stage(app, true, true);
    for (_, label, _) in INSTRUCTION_FIELDS {
        assert!(h.get_by_role_and_label(field_role(label), label).accesskit_node().is_disabled());
    }
    for label in ["Continue", "Cancel"] {
        assert!(h.get_by_role_and_label(Role::Button, label).accesskit_node().is_disabled());
    }
    click(&mut h, Role::Button, "Continue");
    assert_eq!(draft(&h).fields, fields, "disabled pointer activation keeps the complete draft");
    assert_eq!(requests.load(Ordering::SeqCst), 0);
    assert_quiet(&h, &before);
    key(&mut h, Key::Enter, Modifiers::NONE);
    assert_eq!(draft(&h).fields, fields, "disabled Enter keeps the complete draft before settlement");
    assert_eq!(requests.load(Ordering::SeqCst), 0);
    assert_quiet(&h, &before);
    h.state_mut().settle_dialogs();
    idle(&mut h, 3);
    assert_eq!(draft(&h).fields, fields);
    assert_eq!(requests.load(Ordering::SeqCst), 0);
    assert_quiet(&h, &before);
}

#[test]
fn sdk_package_normal_held_enter_does_not_replay_across_instructions_transition() {
    let mut app = app();
    // A valid Main-stage draft, without leaving a checkbox as the Enter owner.
    app.ui.dialog.as_mut().unwrap().fields.insert("instructions".into(), json!(true));
    let requests = cancelled_folders(&mut app);
    let before = snapshot(&app);
    let mut h = normal_harness(app);
    assert!(draft(&h).b("instructions"));
    event(&mut h, Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
    assert_eq!(draft(&h).id, INSTRUCTIONS, "stage one enters Instructions, not the folder picker");
    assert_eq!(requests.load(Ordering::SeqCst), 0);
    idle(&mut h, 2);
    for _ in 0..3 {
        event(&mut h, Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: true, modifiers: Modifiers::NONE });
        assert_eq!(draft(&h).id, INSTRUCTIONS, "the held transition key is not a new Continue");
        assert_eq!(requests.load(Ordering::SeqCst), 0);
    }
    event(&mut h, Event::Key { key: Key::Enter, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE });
    idle(&mut h, 3);
    assert_eq!(draft(&h).id, INSTRUCTIONS);
    assert_eq!(requests.load(Ordering::SeqCst), 0);
    assert_quiet(&h, &before);
    click(&mut h, Role::Button, "Cancel");
    assert!(h.state().ui.dialog.is_none());
    assert_quiet(&h, &before);
}

#[test]
fn sdk_package_normal_composition_enter_does_not_activate_continue() {
    let mut app = instructions_fixture();
    let requests = cancelled_folders(&mut app);
    let before = snapshot(&app);
    let mut h = normal_harness(app);
    click(&mut h, Role::TextInput, "Company:");
    assert!(h.get_by_role_and_label(Role::TextInput, "Company:").is_focused());
    // A composition is the marked text: a non-empty preedit opens it (egui's deprecated `ImeEvent::Enabled` and
    // `Disabled` carry nothing).
    event(&mut h, Event::Ime(egui::ImeEvent::Preedit { text: "Composing company".into(), active_range_chars: None }));
    key(&mut h, Key::Enter, Modifiers::NONE);
    assert_eq!(draft(&h).id, INSTRUCTIONS);
    assert_eq!(requests.load(Ordering::SeqCst), 0, "composition owns Enter, not the default footer");
    assert_quiet(&h, &before);
    event(&mut h, Event::Ime(egui::ImeEvent::Commit("Composed company".into())));
    // An empty preedit dismisses the composition, as `ImeEvent::Disabled` used to say.
    event(&mut h, Event::Ime(egui::ImeEvent::Preedit { text: String::new(), active_range_chars: None }));
    idle(&mut h, 3);
    assert_eq!(draft(&h).s("company"), "Composed company");
    assert_eq!(h.get_by_role_and_label(Role::TextInput, "Company:").value().as_deref(), Some("Composed company"));
    assert_eq!(requests.load(Ordering::SeqCst), 0);
    click(&mut h, Role::Button, "Cancel");
    assert!(h.state().ui.dialog.is_none());
    assert_quiet(&h, &before);
}

#[test]
fn sdk_package_normal_refusal_retains_long_draft_options_status_and_dialog_scope() {
    let mut app = instructions_fixture();
    let mut pending = app.ui.dialog.take().unwrap();
    pending.fields.insert("idml".into(), json!(false));
    pending.fields.insert("pdf".into(), crate::dialogs::pdf_preset_params("PDF/X-4"));
    // Same explicit stale-document fixture as the existing both-stage validator journey.
    app.run("file.new", json!({"title":"Other document"})).unwrap();
    app.ui.dialog = Some(pending);
    let requests = cancelled_folders(&mut app);
    let before = snapshot(&app);
    let mut h = normal_harness(app);
    let long_contact = format!("Contact {}", "C".repeat(2300));
    let long_company = format!("Company {}", "O".repeat(2400));
    let long_instructions = format!("Proof {}\nCall first.", "I".repeat(2600));
    for (label, text) in [("Contact:", &long_contact), ("Company:", &long_company), ("Instructions:", &long_instructions)] {
        type_field(&mut h, label, text);
        assert_eq!(h.get_by_role_and_label(field_role(label), label).value().as_deref(), Some(text.as_str()));
    }
    let fields = draft(&h).fields.clone();
    let modal_id = h.get_by_role_and_label(Role::Dialog, "Printing Instructions").accesskit_node().id();
    let accept_id = h.get_by_role_and_label(Role::Button, "Continue").accesskit_node().id();
    let assert_refusal = |h: &Harness<'_, DesignApp>| {
        assert_eq!(draft(h).fields, fields, "refusal keeps every unsaved field and option");
        assert_eq!(h.state().ui.status, "the active document changed after the Package dialog opened");
        assert_eq!(
            h.get_by_role_and_label(Role::Dialog, "Printing Instructions").accesskit_node().id(),
            modal_id,
            "refusal never closes/reopens the dialog"
        );
        assert_eq!(h.get_by_role_and_label(Role::Button, "Continue").accesskit_node().id(), accept_id);
        assert_eq!(requests.load(Ordering::SeqCst), 0);
        assert_quiet(h, &before);
    };
    let modal_focus = |h: &Harness<'_, DesignApp>| {
        let modal = h.get_by_role_and_label(Role::Dialog, "Printing Instructions");
        modal.query_all_by(|node| node.is_focused()).map(|node| node.accesskit_node().id()).collect::<Vec<_>>()
    };

    // A press on a footer button keeps a dialog's focus inside it: the focused text field keeps it (next's press
    // rule in a trapping scope). Keep its genuine refusal, draft/status/identity/domain/IO coverage; do not count the
    // outer Window as modal focus.
    for _ in 0..2 {
        h.state_mut().ui.status = "pointer refusal invocation sentinel".into();
        click(&mut h, Role::Button, "Continue");
        assert_refusal(&h);
        h.state_mut().settle_dialogs();
        idle(&mut h, 3);
        assert_refusal(&h);
    }

    // Before ANY Tab after the pointer path, a fresh ordinary Enter must still reach
    // this existing modal's default/refusal route. A stale status cannot prove that call.
    // The pointer path left focus in the Instructions field, where Enter is a new line, as typed text: the Enter goes
    // from a single-line field, which the pointer puts focus in, as a person clicks back into the form.
    click(&mut h, Role::TextInput, "Contact:");
    assert!(h.get_by_role_and_label(Role::TextInput, "Contact:").is_focused());
    assert_refusal(&h);
    h.state_mut().ui.status = "modal default routing invocation sentinel".into();
    key(&mut h, Key::Enter, Modifiers::NONE);
    assert_refusal(&h);
    h.state_mut().settle_dialogs();
    idle(&mut h, 3);
    assert_refusal(&h);

    // Natural navigation, never a focus request. Every Tab must land on a real modal
    // descendant, not an outside stop or the Window-root fallback. Bound the whole cycle.
    for _ in 0..INSTRUCTION_FIELDS.len() + 2 {
        if h.get_by_role_and_label(Role::Button, "Continue").is_focused() {
            break;
        }
        key(&mut h, Key::Tab, Modifiers::NONE);
        let focus = modal_focus(&h);
        assert_eq!(focus.len(), 1, "Tab stays on a real stop inside the existing modal");
        let all_focus: Vec<_> = h.query_all_by(|node| node.is_focused()).map(|node| node.accesskit_node().id()).collect();
        assert_eq!(all_focus, focus, "Tab must never escape to an outside control");
    }
    assert!(h.get_by_role_and_label(Role::Button, "Continue").is_focused(), "natural Tab reaches Continue within one modal cycle");
    // An already naturally focused Continue is a Keep target for pointer activation;
    // Enter on that same real stop is the separate keyboard-retention journey.
    for pointer in [true, false] {
        let retained_focus = modal_focus(&h);
        assert_eq!(retained_focus.len(), 1, "refusal starts with one real focused modal descendant");
        assert_eq!(retained_focus, vec![accept_id], "capture the actual focused Continue identity BEFORE either refusal");
        for _ in 0..2 {
            h.state_mut().ui.status = "focused refusal invocation sentinel".into();
            if pointer {
                click(&mut h, Role::Button, "Continue");
            } else {
                key(&mut h, Key::Enter, Modifiers::NONE);
            }
            assert_refusal(&h);
            let focus = modal_focus(&h);
            assert_eq!(focus.len(), 1, "the refused dialog retains real keyboard focus");
            assert_eq!(focus, retained_focus, "a repeated refusal keeps the existing focus, not a reopened scope");
            let all_focus: Vec<_> = h.query_all_by(|node| node.is_focused()).map(|node| node.accesskit_node().id()).collect();
            assert_eq!(all_focus, focus, "the retained keyboard stop is inside the modal, never outside");
            h.state_mut().settle_dialogs();
            idle(&mut h, 3);
            assert_refusal(&h);
            assert_eq!(modal_focus(&h), retained_focus, "settlement and idle preserve that same real modal stop");
        }
    }
    click(&mut h, Role::Button, "Cancel");
    assert!(h.state().ui.dialog.is_none());
    assert_eq!(requests.load(Ordering::SeqCst), 0);
    assert_quiet(&h, &before);
}
