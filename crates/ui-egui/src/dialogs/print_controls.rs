//! What the Print dialog keeps of the chosen printer outside its fields: the answers of a CUPS queue, and the settings of
//! a Windows driver.

#[cfg(windows)]
use super::{Dialog, print_dialog::print_params};
#[cfg(windows)]
use crate::DesignApp;
#[cfg(windows)]
use serde_json::json;

/// One lookup about a queue, made on a thread of its own: it may wait for a printer on the network.
#[cfg(unix)]
#[derive(Clone, Debug, Default)]
pub(super) enum Lookup<T> {
    #[default]
    NotAsked,
    Waiting(std::sync::Arc<std::sync::Mutex<std::sync::mpsc::Receiver<T>>>),
    Answered(T),
    /// The lookup ended without an answer.
    Failed,
}

#[cfg(unix)]
impl<T: Send + 'static> Lookup<T> {
    /// Asks `ask` about `printer`; the answer wakes the window.
    fn start(ctx: &egui::Context, printer: &str, ask: fn(&str) -> T) -> Self {
        let (send, receive) = std::sync::mpsc::channel();
        let (repaint, printer) = (ctx.clone(), printer.to_owned());
        let started = std::thread::Builder::new().name("print-queue".into()).spawn(move || {
            let _ = send.send(ask(&printer));
            repaint.request_repaint();
        });
        if started.is_ok() { Self::Waiting(std::sync::Arc::new(std::sync::Mutex::new(receive))) } else { Self::Failed }
    }

    fn poll(&mut self) {
        let Self::Waiting(response) = self else { return };
        let answer = response.lock().map_or(Err(std::sync::mpsc::TryRecvError::Disconnected), |response| response.try_recv());
        match answer {
            Ok(answer) => *self = Self::Answered(answer),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => *self = Self::Failed,
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
    }
}

/// What the chosen CUPS queue offers. The answers belong to one queue and may outlive the frame that asked for them.
#[cfg(unix)]
#[derive(Clone, Debug, Default)]
pub(super) struct QueueDraft {
    /// The queue the lookups are about; `None` before the first one.
    printer: Option<String>,
    /// Its paper sizes as (key, label).
    papers: Lookup<Vec<(String, String)>>,
    /// The options of its driver that no other setting of the dialog is for.
    options: Lookup<Vec<craft_print::PrinterOption>>,
    /// Whether it takes a PDF as it is, when that is known.
    pdf: Lookup<Option<bool>>,
}

#[cfg(unix)]
impl QueueDraft {
    /// Takes the answers that have come, and asks about `printer` when it isn't the queue asked about.
    pub(super) fn poll(&mut self, ctx: &egui::Context, printer: &str) {
        if self.printer.as_deref() != Some(printer) {
            *self = Self { printer: Some(printer.to_owned()), ..Self::default() };
        }
        // The system's default queue, chosen by no name, can't be asked.
        if printer.is_empty() {
            return;
        }
        if matches!(self.papers, Lookup::NotAsked) {
            self.papers = Lookup::start(ctx, printer, |printer| {
                craft_print::cups::media_catalog(printer).sizes.into_iter().map(|size| (size.key, size.label)).collect()
            });
        }
        if matches!(self.options, Lookup::NotAsked) {
            self.options = Lookup::start(ctx, printer, |printer| own_options(craft_print::printer_options(printer)));
        }
        if matches!(self.pdf, Lookup::NotAsked) {
            self.pdf = Lookup::start(ctx, printer, designcraft_engine::cmd::printer_accepts_pdf);
        }
        self.papers.poll();
        self.options.poll();
        self.pdf.poll();
    }

    /// The driver options of the queue, none before it has answered.
    pub(super) fn options(&self) -> &[craft_print::PrinterOption] {
        match &self.options {
            Lookup::Answered(options) => options,
            _ => &[],
        }
    }

    pub(super) fn options_loading(&self) -> bool {
        matches!(self.options, Lookup::Waiting(_))
    }

    pub(super) fn options_failed(&self) -> bool {
        matches!(self.options, Lookup::Failed)
    }

    /// Whether the queue takes a PDF as it is; `None` while or when that isn't known.
    pub(super) fn takes_pdf(&self) -> Option<bool> {
        if let Lookup::Answered(pdf) = &self.pdf { *pdf } else { None }
    }

    pub(super) fn takes_pdf_loading(&self) -> bool {
        matches!(self.pdf, Lookup::Waiting(_))
    }

    pub(super) fn ask_options_again(&mut self) {
        self.options = Lookup::NotAsked;
    }

    /// These answers, with whether the queue takes a PDF.
    #[cfg(test)]
    pub(super) fn with_pdf(self, pdf: Option<bool>) -> Self {
        Self { pdf: Lookup::Answered(pdf), ..self }
    }

    /// The answers of the queue `printer`: its driver's `options`, no papers, and nothing about PDF.
    #[cfg(test)]
    pub(super) fn answered(printer: &str, options: Vec<craft_print::PrinterOption>) -> Self {
        Self {
            printer: Some(printer.to_owned()),
            papers: Lookup::Answered(Vec::new()),
            options: Lookup::Answered(own_options(options)),
            pdf: Lookup::Answered(None),
        }
    }

    /// Asks again at the next [`poll`](Self::poll).
    pub(super) fn forget(&mut self) {
        *self = Self::default();
    }

    pub(super) fn papers(&self) -> &[(String, String)] {
        match &self.papers {
            Lookup::Answered(papers) => papers,
            _ => &[],
        }
    }
}

/// The driver options that are choices of their own: the ones with a setting elsewhere in the dialog (paper, two-sided,
/// collation, scaling) are left to it, as `file.print` refuses them in `driverOptions`.
#[cfg(unix)]
fn own_options(options: Vec<craft_print::PrinterOption>) -> Vec<craft_print::PrinterOption> {
    let elsewhere =
        |key: &str| key.eq_ignore_ascii_case("media") || craft_print::HANDLED_OPTIONS.iter().any(|handled| handled.eq_ignore_ascii_case(key));
    options.into_iter().filter(|option| !option.choices.is_empty() && !elsewhere(&option.key)).collect()
}

/// Native driver data may contain private options. It stays out of dialog JSON and Debug text.
#[cfg(windows)]
#[derive(Clone, Default)]
pub(super) struct DriverDraft {
    requested: bool,
    pub(super) settings: Option<craft_print::DriverSettings>,
    pub(super) error: Option<String>,
}

#[cfg(windows)]
impl std::fmt::Debug for DriverDraft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DriverDraft").field("configured", &self.settings.is_some()).finish_non_exhaustive()
    }
}

/// Open the dialog outside the egui layout pass, owned by the native window.
#[cfg(windows)]
pub(crate) fn show_driver_dialog(app: &mut DesignApp, parent: Option<isize>) {
    let Some(dialog) = app.ui.dialog.as_mut().filter(|dialog| dialog.id == super::print_dialog::ID) else { return };
    if !std::mem::take(&mut dialog.print_driver.requested) {
        return;
    }
    if let Err(error) = apply_driver_properties(dialog, |job| craft_print::driver_settings_dialog_choices(job, parent)) {
        dialog.fields.insert("status".into(), json!(error));
        dialog.announce_status = true;
        app.status(error);
    }
}

#[cfg(windows)]
fn apply_driver_properties(
    dialog: &mut Dialog,
    properties: impl FnOnce(&mut craft_print::Job) -> Result<Option<craft_print::DriverChoices>, craft_print::Error>,
) -> Result<(), String> {
    let mut job = designcraft_engine::cmd::print_job_options(&print_params(dialog)).map_err(|error| error.to_string())?;
    let Some(printer) = job.printer.as_deref() else { return Ok(()) };
    job.driver_settings = dialog.print_driver.settings.clone().filter(|settings| settings.printer() == printer);
    match properties(&mut job) {
        Ok(Some(choices)) => {
            if let Some(grayscale) = choices.grayscale {
                // A driver set to colour only takes grey away: it doesn't choose between RGB and CMYK.
                if grayscale {
                    dialog.fields.insert("colorMode".into(), json!("gray"));
                } else if dialog.s("colorMode") == "gray" {
                    dialog.fields.insert("colorMode".into(), json!("unchanged"));
                }
            }
            if let Some(binding) = choices.duplex {
                let value = match binding {
                    craft_print::Duplex::Off => "off",
                    craft_print::Duplex::LongEdge => "longEdge",
                    craft_print::Duplex::ShortEdge => "shortEdge",
                };
                dialog.fields.insert("duplex".into(), json!(value));
            }
            dialog.print_driver.settings = job.driver_settings;
            dialog.print_driver.error = None;
            dialog.fields.remove("status");
            Ok(())
        }
        Ok(None) => Ok(()),
        Err(error) => {
            let error = error.to_string();
            dialog.fields.insert("status".into(), json!(error));
            dialog.print_driver.error = Some(error.clone());
            Err(error)
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use craft_print::{DriverChoices, DriverSettings};

    fn mode() -> craft_print::rgb::DevMode {
        let mut bytes = vec![0; 224];
        bytes[68..70].copy_from_slice(&220u16.to_le_bytes());
        bytes[70..72].copy_from_slice(&4u16.to_le_bytes());
        bytes[220..].copy_from_slice(&[1, 2, 3, 4]);
        craft_print::rgb::DevMode::from_bytes(bytes).unwrap()
    }

    #[test]
    fn driver_properties_keep_choices_and_private_settings_on_the_selected_job() {
        let mut d = Dialog::new("print", json!({"printer":"Office","duplex":"longEdge","colorMode":"unchanged"}));
        let accepted = DriverSettings::new("Office", mode());
        apply_driver_properties(&mut d, |job| {
            assert_eq!(job.printer.as_deref(), Some("Office"));
            job.driver_settings = Some(accepted.clone());
            Ok(Some(DriverChoices { grayscale: Some(true), duplex: Some(craft_print::Duplex::ShortEdge) }))
        })
        .unwrap();
        apply_driver_properties(&mut d, |job| {
            assert!(job.grayscale);
            assert_eq!(job.duplex, Some(craft_print::Duplex::ShortEdge));
            assert_eq!(job.driver_settings, Some(accepted.clone()));
            Ok(None)
        })
        .unwrap();
        assert_eq!(d.print_driver.settings, Some(accepted));
        assert_eq!(d.s("duplex"), "shortEdge");
        assert_eq!(d.s("colorMode"), "gray");
        d.set_field("printer", json!("Second"));
        assert!(d.print_driver.settings.is_none());
    }

    #[test]
    fn driver_properties_refusal_keeps_print_open_until_retry_or_queue_switch() {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        let mut d = Dialog::new("print", json!({"printer":"Office","pages":"1-2"}));
        let fail = |_: &mut craft_print::Job| Err(craft_print::Error::Spool("driver settings unavailable".into()));
        let why = apply_driver_properties(&mut d, fail).unwrap_err();
        apply_driver_properties(&mut d, |_| Ok(None)).unwrap();
        app.ui.dialog = Some(d);
        assert_eq!(crate::dialogs::confirm(&mut app).unwrap_err(), why);
        let d = app.ui.dialog.as_mut().unwrap();
        assert_eq!(d.s("pages"), "1-2");
        assert_eq!(d.s("status"), why);
        apply_driver_properties(d, |job| {
            job.driver_settings = Some(DriverSettings::new("Office", mode()));
            Ok(Some(DriverChoices::default()))
        })
        .unwrap();
        assert!(d.print_driver.error.is_none());
        assert_eq!(d.print_driver.settings.as_ref().unwrap().printer(), "Office");
        assert!(apply_driver_properties(d, fail).is_err());
        d.set_field("printer", json!("Second"));
        assert!(d.print_driver.error.is_none() && d.print_driver.settings.is_none());
    }
}
