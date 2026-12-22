//! What the Print dialog says of the printer and of a print that fails.

use designcraft_engine::cmd::PrintFailure;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::NodeT as _;
use serde_json::json;

use super::super::table_layout_kit as kit;
use super::{failed, print_params};
use crate::DesignApp;

const BUTTON: &[Role] = &[Role::Button];
const RADIO: &[Role] = &[Role::RadioButton];
const ROW: &[Role] = &[Role::ListItem, Role::ListBoxOption, Role::Row, Role::TreeItem];

/// The dialog open over a document of `pages` pages on the queue Office.
fn open(pages: u64) -> DesignApp {
    let mut app = kit::app(pages, false);
    crate::dialogs::open_print(&mut app);
    let d = app.ui.dialog.as_mut().unwrap();
    d.fields.insert("printers".into(), json!(["Office"]));
    d.set_field("printer", json!("Office"));
    #[cfg(unix)]
    {
        d.print_queue = crate::dialogs::print_controls::QueueDraft::answered("Office", Vec::new());
    }
    app
}

fn says(h: &Harness<'_, DesignApp>, text: &str) -> bool {
    h.query_all(egui_kittest::kittest::By::new()).any(|node| {
        let node = node.accesskit_node();
        node.label().is_some_and(|name| name.contains(text)) || node.value().is_some_and(|value| value.contains(text))
    })
}

/// Sequence says that it leaves no page as soon as it doesn't, until the range has one; Print is refused with the same words on
/// General.
#[test]
fn a_sequence_without_a_page_says_so_under_it() {
    const WHY: &str = "Odd pages only leaves no page: the selected pages (2) contain no odd page.";
    let mut h = kit::harness(open(6));
    kit::click(&mut h, RADIO, "Range:", 0);
    kit::type_and_commit_named_like(&mut h, "Pages", 0, "2");
    assert!(!says(&h, "leaves no page"));
    kit::pick_named_like(&mut h, "Sequence", 0, "Odd Pages");
    kit::steps(&mut h, 2);
    assert!(says(&h, &format!("Error: {WHY}")));

    kit::click(&mut h, ROW, "Setup", 0);
    let app = h.state_mut();
    assert_eq!(crate::dialogs::confirm(app).unwrap_err(), WHY);
    let d = app.ui.dialog.as_ref().expect("the dialog stays open");
    assert_eq!((d.s("section"), d.s("status")), ("general".to_owned(), WHY.to_owned()));

    kit::steps(&mut h, 2);
    kit::type_and_commit_named_like(&mut h, "Pages", 0, "1-3");
    kit::steps(&mut h, 2);
    assert!(!says(&h, "leaves no page"));
}

/// A job the queue refused keeps its message with two ways on, until something changes: copying the details keeps the message,
/// and Save as PDF turns to the file with the settings as they were.
#[test]
fn a_job_the_queue_refused_can_be_reported_or_saved() {
    let mut app = open(2);
    let message = "The printer Office did not accept the job.";
    let d = app.ui.dialog.as_mut().unwrap();
    failed::note(d, Some(PrintFailure { message: message.into(), details: "Step: Sending to the printer".into() }));
    d.fields.insert("status".into(), json!(message));
    d.fields.insert("marksCrop".into(), json!(true));
    let mut h = kit::harness(app);
    assert!(says(&h, &format!("Error: {message}")));

    let mut copied = Vec::new();
    let at = {
        let mut found = h.query_all_by_label("Copy details").filter(|node| node.accesskit_node().role() == Role::Button);
        found.next().expect("the Copy details button").rect().center()
    };
    kit::event(&mut h, egui::Event::PointerMoved(at));
    for pressed in [true, false] {
        kit::event(&mut h, egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
        copied.extend(h.output().platform_output.commands.iter().filter_map(|command| match command {
            egui::OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        }));
    }
    assert_eq!(copied, ["Step: Sending to the printer"]);
    kit::steps(&mut h, 2);
    assert!(says(&h, message));

    kit::click(&mut h, BUTTON, "Save as PDF\u{2026}", 0);
    kit::steps(&mut h, 2);
    assert!(!says(&h, message) && !kit::shows(&h, "Copy details"));
    let d = kit::draft(&h);
    assert_eq!(d.s("destination"), "pdf");
    assert_eq!(print_params(d)["marks"]["crop"], true);
}

/// A refusal that came before the queue was asked has nothing to report, also right after a job that had.
#[test]
fn only_a_job_the_queue_refused_has_details() {
    let mut app = open(2);
    let d = app.ui.dialog.as_mut().unwrap();
    failed::note(d, Some(PrintFailure { message: "Refused by the queue".into(), details: "Step".into() }));
    d.fields.insert("status".into(), json!("Copies must be a whole number from 1 to 999."));
    let h = kit::harness(app);
    assert!(says(&h, "Copies must be") && !kit::shows(&h, "Copy details"));
}

/// The Printer group says what the queue has answered, what isn't known, and what to do without a printer.
#[cfg(unix)]
#[test]
fn the_printer_group_describes_the_queue() {
    use crate::dialogs::print_controls::QueueDraft;
    use designcraft_engine::cmd::{PrinterAbout, PrinterDriverKind};

    let option = |key: &str, group: &str| craft_print::PrinterOption {
        key: key.into(),
        label: key.into(),
        group: group.into(),
        choices: vec![("Draft".into(), "Draft".into())],
        default: "Draft".into(),
    };
    let mut app = open(1);
    let about = PrinterAbout { description: "Second floor".into(), driver: PrinterDriverKind::Ppd, model: "Stub Laser 100".into() };
    let options = vec![option("OutputMode", "Quality"), option("InputSlot", "Paper"), option("Duplex", "Paper"), option("Tone", "Quality")];
    let d = app.ui.dialog.as_mut().unwrap();
    d.print_queue = QueueDraft::answered("Office", options).with_about(about).offering("A4", (595.0, 842.0), [0.0; 4]);
    d.fields.insert("section".into(), json!("advanced"));
    let mut h = kit::harness(app);
    for text in ["Office (Second floor)", "System driver, PPD description Stub Laser 100", "3 options in 2 groups", "1 paper size"] {
        assert!(says(&h, text), "{text}");
    }
    assert!(says(&h, "use the system's printer settings"));

    let d = h.state_mut().ui.dialog.as_mut().unwrap();
    d.print_queue = QueueDraft::answered("Office", Vec::new());
    kit::steps(&mut h, 3);
    assert!(says(&h, "Not known") && says(&h, "Printer default") && !says(&h, "Second floor"));

    let d = h.state_mut().ui.dialog.as_mut().unwrap();
    d.fields.insert("printers".into(), json!([]));
    kit::steps(&mut h, 3);
    assert!(says(&h, "then choose Refresh") && !says(&h, "To change the driver"));
}
