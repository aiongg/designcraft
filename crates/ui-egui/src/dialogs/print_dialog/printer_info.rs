//! Print › Driver: the driver of the chosen printer, under the Printer menu, as far as the system says which it is.

use craft_ui::patterns::form_dialogs::Param;

use crate::dialogs::Dialog;

/// The row, for a job that goes to a printer whose driver is known.
#[cfg(any(unix, windows))]
pub(super) fn row(lang: &str, d: &Dialog) -> Option<Param> {
    use crate::i18n::tr;
    use designcraft_engine::cmd::PrinterDriverKind;

    if super::destination::to_file(d) {
        return None;
    }
    let about = crate::dialogs::print_controls::printer_about(d)?;
    let model = about.model.trim();
    let named = match about.driver {
        PrinterDriverKind::Ppd if model.is_empty() => "System driver, PPD description",
        PrinterDriverKind::Ppd => "System driver, PPD description {model}",
        PrinterDriverKind::Driverless => "Driverless (the printer describes itself)",
        PrinterDriverKind::Xps => "XPS driver",
        PrinterDriverKind::Gdi => "GDI driver",
        PrinterDriverKind::Unknown => return None,
    };
    Some(Param::read_only_text("printerDriver", tr(lang, "Driver:").to_owned(), tr(lang, named).replace("{model}", model)))
}

/// The web build has no printers to describe.
#[cfg(not(any(unix, windows)))]
pub(super) fn row(_: &str, _: &Dialog) -> Option<Param> {
    None
}
