//! What the Print dialog says of the printer, of a range without a page, and before the driver's own dialog opens.

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::json;

use super::super::table_layout_kit as kit;
use super::tests::{spooler, two_printers};
use super::setup_notice;
use crate::DesignApp;

const BUTTON: &[Role] = &[Role::Button];
const RADIO: &[Role] = &[Role::RadioButton];
const ROW: &[Role] = &[Role::ListItem, Role::ListBoxOption, Role::Row, Role::TreeItem];

/// The dialog open over a document of `pages` pages on the queue Office.
fn open(pages: u64) -> DesignApp {
    let mut app = kit::app(pages, false);
    app.print_dialog.spooler = spooler(two_printers);
    crate::dialogs::open_print(&mut app);
    let d = app.ui.dialog.as_mut().unwrap();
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

/// The driver stands under the Printer menu when it is known, in every section, and not for a file.
#[cfg(unix)]
#[test]
fn the_driver_of_the_printer_shows_once_it_is_known() {
    use crate::dialogs::print_controls::QueueDraft;
    use designcraft_engine::cmd::{PrinterAbout, PrinterDriverKind};

    let mut app = open(1);
    let about = PrinterAbout { description: "Second floor".into(), driver: PrinterDriverKind::Ppd, model: "Stub Laser 100".into() };
    app.ui.dialog.as_mut().unwrap().print_queue = QueueDraft::answered("Office", Vec::new()).with_about(about);
    let mut h = kit::harness(app);
    let shown = |h: &Harness<'_, DesignApp>| says(h, "Driver:") && says(h, "PPD description Stub Laser 100");
    assert!(shown(&h));
    kit::click(&mut h, ROW, "Advanced", 0);
    assert!(shown(&h));

    h.state_mut().ui.dialog.as_mut().unwrap().set_field("destination", json!("pdf"));
    kit::steps(&mut h, 3);
    assert!(!says(&h, "Driver:"), "a file has no driver");

    let d = h.state_mut().ui.dialog.as_mut().unwrap();
    d.set_field("destination", json!(null));
    d.print_queue = QueueDraft::answered("Office", Vec::new());
    kit::steps(&mut h, 3);
    assert!(!says(&h, "Driver:"), "nothing is known of it");
}

/// The notice before the driver's own dialog stands over Print until it is answered, and leaves the draft alone.
#[test]
fn the_notice_before_the_drivers_dialog_closes_with_ok_or_escape() {
    const NOTICE: &str = "can conflict with it";
    let mut h = kit::harness(open(1));
    for escape in [false, true] {
        setup_notice::ask(h.state_mut().ui.dialog.as_mut().unwrap());
        kit::steps(&mut h, 3);
        assert!(says(&h, NOTICE));
        if escape {
            kit::key(&mut h, egui::Key::Escape, egui::Modifiers::NONE);
        } else {
            kit::click(&mut h, BUTTON, "OK", 0);
        }
        kit::steps(&mut h, 3);
        assert!(!says(&h, NOTICE) && kit::draft(&h).s("printer") == "Office", "escape: {escape}");
    }
}
