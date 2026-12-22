//! What the Print dialog keeps of the chosen printer outside its fields: the answers of a CUPS queue, and the settings of
//! a Windows driver.

use designcraft_engine::cmd::{PrintPaper, print_paper_size};

use super::Dialog;
use super::print_dialog::setup::{PaperChoice, paper_choice};
#[cfg(windows)]
use super::print_dialog::print_params;
#[cfg(windows)]
use crate::DesignApp;
#[cfg(windows)]
use serde_json::json;

/// What the dialog knows of the paper the job prints on.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct PaperDraft {
    /// `None`: not known, or not yet. Its margins are `None` in the same two cases.
    pub(super) paper: Option<PrintPaper>,
    /// The printer has yet to answer about the paper or its margins.
    pub(super) waiting: bool,
}

/// The paper the draft `d` prints on, as far as the chosen printer has said. A custom size has none here: it depends on the
/// pages, and `file.printLayout` works it out.
pub(super) fn paper(d: &Dialog) -> PaperDraft {
    let choice = paper_choice(d);
    match &choice {
        PaperChoice::Custom => return PaperDraft::default(),
        PaperChoice::Named(id) => return named_paper(d, id),
        PaperChoice::Printer | PaperChoice::Media(_) => {}
    }
    #[cfg(unix)]
    {
        d.print_queue.paper(&choice)
    }
    #[cfg(windows)]
    {
        d.print_driver.paper()
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = d;
        PaperDraft::default()
    }
}

/// The named size `id`, with the margins the printer says it has on it.
fn named_paper(d: &Dialog, id: &str) -> PaperDraft {
    let Some((name, width, height)) = print_paper_size(id) else { return PaperDraft::default() };
    #[cfg(unix)]
    let known = d.print_queue.paper(&PaperChoice::Named(id.to_owned()));
    #[cfg(not(unix))]
    let known = {
        let _ = d;
        PaperDraft::default()
    };
    let margins = known.paper.and_then(|paper| paper.margins);
    PaperDraft { paper: Some(PrintPaper { width, height, label: Some(name.to_owned()), margins }), waiting: known.waiting }
}

/// One lookup about a queue, made on a thread of its own: it may wait for a printer on the network.
#[cfg(any(unix, windows))]
#[derive(Clone, Debug, Default)]
pub(super) enum Lookup<T> {
    #[default]
    NotAsked,
    Waiting(std::sync::Arc<std::sync::Mutex<std::sync::mpsc::Receiver<T>>>),
    Answered(T),
    /// The lookup ended without an answer.
    Failed,
}

#[cfg(any(unix, windows))]
impl<T: Send + 'static> Lookup<T> {
    /// Asks `ask` about `printer`; the answer wakes the window.
    fn start(ctx: &egui::Context, printer: &str, ask: impl FnOnce(&str) -> T + Send + 'static) -> Self {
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

/// The papers of a CUPS queue.
#[cfg(unix)]
#[derive(Clone, Debug, Default)]
struct Papers {
    /// (key, label) of each.
    names: Vec<(String, String)>,
    /// Width and height of each in points, in the same order.
    sizes: Vec<(f64, f64)>,
    /// The key of the queue's default one.
    default: Option<String>,
}

#[cfg(unix)]
impl Papers {
    fn of(printer: &str) -> Self {
        let catalog = craft_print::cups::media_catalog(printer);
        let sizes = catalog.sizes.iter().map(|size| (size.width, size.height)).collect();
        Self { names: catalog.sizes.into_iter().map(|size| (size.key, size.label)).collect(), sizes, default: catalog.default }
    }

    /// The paper `choice` names, or the default one, and its key; none for a size the queue doesn't have. Its margins are not
    /// known here.
    fn chosen(&self, choice: &PaperChoice) -> Option<(&str, PrintPaper)> {
        let mut papers = self.names.iter().zip(&self.sizes);
        let ((key, label), (width, height)) = match choice {
            PaperChoice::Printer => papers.find(|((name, _), _)| Some(name) == self.default.as_ref())?,
            PaperChoice::Media(key) => papers.find(|((name, _), _)| name == key)?,
            PaperChoice::Named(id) => {
                let (name, width, height) = print_paper_size(id)?;
                let near = |size: &(f64, f64)| (size.0 - width).abs() <= 1.0 && (size.1 - height).abs() <= 1.0;
                let mut same = papers.filter(|(_, size)| near(size)).peekable();
                let first = same.peek().copied();
                same.find(|((key, label), _)| key.eq_ignore_ascii_case(name) || label.eq_ignore_ascii_case(name)).or(first)?
            }
            PaperChoice::Custom => return None,
        };
        Some((key.as_str(), PrintPaper { width: *width, height: *height, label: Some(label.clone()), margins: None }))
    }
}

/// What the chosen CUPS queue offers. The answers belong to one queue and may outlive the frame that asked for them.
#[cfg(unix)]
#[derive(Clone, Debug, Default)]
pub(super) struct QueueDraft {
    /// The queue the lookups are about; `None` before the first one.
    printer: Option<String>,
    papers: Lookup<Papers>,
    /// The unprintable margins (left, top, right, bottom; points) of the paper with this key, `None` when the queue doesn't
    /// say.
    margins: Option<(String, Lookup<Option<[f64; 4]>>)>,
    /// The options of its driver that no other setting of the dialog is for.
    options: Lookup<Vec<craft_print::PrinterOption>>,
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
            self.papers = Lookup::start(ctx, printer, Papers::of);
        }
        if matches!(self.options, Lookup::NotAsked) {
            self.options = Lookup::start(ctx, printer, |printer| own_options(craft_print::printer_options(printer)));
        }
        self.papers.poll();
        self.options.poll();
    }

    /// Asks for the margins of the paper `choice` names once the queue has named its papers, and takes the answer when it has
    /// come.
    pub(super) fn poll_margins(&mut self, ctx: &egui::Context, choice: &PaperChoice) {
        let (Some(printer), Lookup::Answered(papers)) = (&self.printer, &self.papers) else { return };
        let Some((key, paper)) = papers.chosen(choice) else { return };
        if self.margins.as_ref().is_none_or(|(asked, _)| asked != key) {
            let media = key.to_owned();
            let ask = move |printer: &str| {
                let margins = craft_print::cups::paper_margins(printer, &media, paper.width, paper.height);
                margins.map(|[left, bottom, right, top]| [left, top, right, bottom])
            };
            self.margins = Some((key.to_owned(), Lookup::start(ctx, printer, ask)));
        }
        if let Some((_, margins)) = &mut self.margins {
            margins.poll();
        }
    }

    /// The queue's paper that `choice` names, as far as the queue has answered.
    fn paper(&self, choice: &PaperChoice) -> PaperDraft {
        let papers = match &self.papers {
            Lookup::Answered(papers) => papers,
            Lookup::Waiting(_) => return PaperDraft { paper: None, waiting: true },
            Lookup::NotAsked | Lookup::Failed => return PaperDraft::default(),
        };
        let Some((key, paper)) = papers.chosen(choice) else { return PaperDraft::default() };
        let (margins, waiting) = match self.margins.as_ref().filter(|(asked, _)| asked == key) {
            Some((_, Lookup::Answered(margins))) => (*margins, false),
            Some((_, Lookup::Failed)) => (None, false),
            _ => (None, true),
        };
        PaperDraft { paper: Some(PrintPaper { margins, ..paper }), waiting }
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

    pub(super) fn ask_options_again(&mut self) {
        self.options = Lookup::NotAsked;
    }

    /// The answers of the queue `printer`: its driver's `options`, no papers.
    #[cfg(test)]
    pub(super) fn answered(printer: &str, options: Vec<craft_print::PrinterOption>) -> Self {
        let papers = Lookup::Answered(Papers::default());
        Self { printer: Some(printer.to_owned()), papers, margins: None, options: Lookup::Answered(own_options(options)) }
    }

    /// The queue offering one more paper, `width` × `height` points with `margins`; the first one is its default.
    #[cfg(test)]
    pub(super) fn offering(mut self, key: &str, (width, height): (f64, f64), margins: [f64; 4]) -> Self {
        if let Lookup::Answered(papers) = &mut self.papers {
            papers.names.push((key.to_owned(), key.to_owned()));
            papers.sizes.push((width, height));
            papers.default.get_or_insert_with(|| key.to_owned());
        }
        self.margins = Some((key.to_owned(), Lookup::Answered(Some(margins))));
        self
    }

    /// Asks again at the next [`poll`](Self::poll).
    pub(super) fn forget(&mut self) {
        *self = Self::default();
    }

    pub(super) fn papers(&self) -> &[(String, String)] {
        match &self.papers {
            Lookup::Answered(papers) => &papers.names,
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
    /// The default paper of the queue of this name.
    paper: Option<(String, Lookup<Option<PrintPaper>>)>,
}

#[cfg(windows)]
impl DriverDraft {
    /// Asks about the default paper of `printer` when it isn't the queue asked about, and takes the answer when it has come.
    pub(super) fn poll_paper(&mut self, ctx: &egui::Context, printer: &str) {
        // The system's default queue, chosen by no name, can't be asked.
        if printer.is_empty() {
            self.paper = None;
            return;
        }
        if self.paper.as_ref().is_none_or(|(asked, _)| asked != printer) {
            self.paper = Some((printer.to_owned(), Lookup::start(ctx, printer, PrintPaper::default_of)));
        }
        if let Some((_, paper)) = &mut self.paper {
            paper.poll();
        }
    }

    /// The queue's default paper, as far as the driver has answered. Settings accepted in the driver's own dialog may name
    /// another paper, which is not read from them: then it is not known.
    fn paper(&self) -> PaperDraft {
        match &self.paper {
            Some((_, Lookup::Answered(paper))) if self.settings.is_none() => PaperDraft { paper: paper.clone(), waiting: false },
            Some((_, Lookup::Waiting(_))) if self.settings.is_none() => PaperDraft { paper: None, waiting: true },
            _ => PaperDraft::default(),
        }
    }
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
