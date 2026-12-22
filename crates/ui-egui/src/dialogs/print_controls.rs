//! What the Print dialog keeps of the chosen printer outside its fields: the answers of a CUPS queue, and the settings of
//! a Windows driver.

use designcraft_engine::cmd::PrintPaper;
#[cfg(any(unix, windows))]
use designcraft_engine::cmd::PrinterAbout;

use super::Dialog;
#[cfg(windows)]
use super::print_dialog::{copy_back, host::NOTICE, print_params};
#[cfg(windows)]
use crate::DesignApp;
#[cfg(windows)]
use designcraft_engine::cmd::{PrintStage, describe_print_failure};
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

/// The paper the draft `d` prints on, as far as the chosen printer has said.
pub(super) fn paper(d: &Dialog) -> PaperDraft {
    #[cfg(unix)]
    {
        d.print_queue.paper(&d.s("media"))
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

/// What the dialog knows of the chosen printer itself.
#[cfg(any(unix, windows))]
#[derive(Debug, Default)]
pub(super) struct PrinterFacts<'a> {
    pub(super) about: Option<&'a PrinterAbout>,
    /// How many options its driver has for a job, in how many groups; `None` when they aren't known.
    pub(super) options: Option<(usize, usize)>,
    /// How many paper sizes it has; 0 when they aren't known.
    pub(super) papers: usize,
    /// It has yet to answer.
    pub(super) waiting: bool,
}

/// What the printer of the draft `d` has said about itself so far.
#[cfg(any(unix, windows))]
pub(super) fn printer_facts(d: &Dialog) -> PrinterFacts<'_> {
    #[cfg(unix)]
    {
        d.print_queue.facts()
    }
    #[cfg(windows)]
    {
        d.print_driver.facts()
    }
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

    fn answer(&self) -> Option<&T> {
        if let Self::Answered(answer) = self { Some(answer) } else { None }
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

    /// The paper with the key `media`, or the default one when that is empty, and its key. Its margins are not known here.
    fn chosen(&self, media: &str) -> Option<(&str, PrintPaper)> {
        let key = if media.is_empty() { self.default.as_deref()? } else { media };
        let ((key, label), (width, height)) = self.names.iter().zip(&self.sizes).find(|((name, _), _)| name == key)?;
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
    /// The options of its driver that no other setting of the dialog is for, or why they can't be read.
    options: Lookup<Result<Vec<craft_print::PrinterOption>, String>>,
    about: Lookup<PrinterAbout>,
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
            self.papers = Lookup::start(ctx, printer, Papers::of);
        }
        if matches!(self.options, Lookup::NotAsked) {
            let ask = |printer: &str| designcraft_engine::cmd::read_printer_options(printer).map_err(|error| error.to_string());
            self.options = Lookup::start(ctx, printer, ask);
        }
        if matches!(self.about, Lookup::NotAsked) {
            self.about = Lookup::start(ctx, printer, PrinterAbout::of);
        }
        if matches!(self.pdf, Lookup::NotAsked) {
            self.pdf = Lookup::start(ctx, printer, designcraft_engine::cmd::printer_accepts_pdf);
        }
        self.papers.poll();
        self.options.poll();
        self.about.poll();
        self.pdf.poll();
    }

    /// Asks for the margins of the paper `media` (empty: the queue's default one) once the queue has named its papers, and
    /// takes the answer when it has come.
    pub(super) fn poll_margins(&mut self, ctx: &egui::Context, media: &str) {
        let (Some(printer), Lookup::Answered(papers)) = (&self.printer, &self.papers) else { return };
        let Some((key, paper)) = papers.chosen(media) else { return };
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

    /// The paper `media`, or the queue's default one when that is empty, as far as the queue has answered.
    fn paper(&self, media: &str) -> PaperDraft {
        let papers = match &self.papers {
            Lookup::Answered(papers) => papers,
            Lookup::Waiting(_) => return PaperDraft { paper: None, waiting: true },
            Lookup::NotAsked | Lookup::Failed => return PaperDraft::default(),
        };
        let Some((key, paper)) = papers.chosen(media) else { return PaperDraft::default() };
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
            Lookup::Answered(Ok(options)) => options,
            _ => &[],
        }
    }

    fn facts(&self) -> PrinterFacts<'_> {
        let options = self.options.answer().and_then(|options| options.as_ref().ok());
        PrinterFacts {
            about: self.about.answer(),
            options: options.map(|options| (options.len(), designcraft_engine::cmd::printer_option_groups(options))),
            papers: self.papers().len(),
            waiting: matches!(self.about, Lookup::Waiting(_)) || self.options_loading() || matches!(self.papers, Lookup::Waiting(_)),
        }
    }

    pub(super) fn options_loading(&self) -> bool {
        matches!(self.options, Lookup::Waiting(_))
    }

    pub(super) fn options_failed(&self) -> bool {
        matches!(self.options, Lookup::Failed | Lookup::Answered(Err(_)))
    }

    /// The system's words for why the options can't be read, when it gave any.
    pub(super) fn options_error(&self) -> Option<&str> {
        self.options.answer()?.as_ref().err().map(String::as_str)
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
        let papers = Lookup::Answered(Papers::default());
        Self {
            printer: Some(printer.to_owned()),
            papers,
            margins: None,
            options: Lookup::Answered(Ok(designcraft_engine::cmd::own_printer_options(options))),
            about: Lookup::Answered(PrinterAbout::default()),
            pdf: Lookup::Answered(None),
        }
    }

    /// These answers, with what the system says `about` the queue.
    #[cfg(test)]
    pub(super) fn with_about(self, about: PrinterAbout) -> Self {
        Self { about: Lookup::Answered(about), ..self }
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

/// Native driver data may contain private options. It stays out of dialog JSON and Debug text.
#[cfg(windows)]
#[derive(Clone, Default)]
pub(super) struct DriverDraft {
    requested: bool,
    pub(super) settings: Option<craft_print::DriverSettings>,
    pub(super) error: Option<String>,
    /// The default paper of the queue of this name.
    paper: Option<(String, Lookup<Option<PrintPaper>>)>,
    /// What the system says about that queue, and how many paper sizes it has.
    about: Lookup<(PrinterAbout, usize)>,
}

#[cfg(windows)]
impl DriverDraft {
    /// Asks about `printer` and its default paper when it isn't the queue asked about, and takes the answers that have come.
    pub(super) fn poll(&mut self, ctx: &egui::Context, printer: &str) {
        // The system's default queue, chosen by no name, can't be asked.
        if printer.is_empty() {
            self.paper = None;
            self.about = Lookup::NotAsked;
            return;
        }
        if self.paper.as_ref().is_none_or(|(asked, _)| asked != printer) {
            self.paper = Some((printer.to_owned(), Lookup::start(ctx, printer, PrintPaper::default_of)));
            self.about = Lookup::start(ctx, printer, |printer| (PrinterAbout::of(printer), craft_print::printer_papers(printer).len()));
        }
        self.about.poll();
        if let Some((_, paper)) = &mut self.paper {
            paper.poll();
        }
    }

    /// The queue's default paper, as far as the driver has answered. A paper chosen in the driver's own dialog doesn't count:
    /// craft-print leaves it out of the job (`craft_print::Job::driver_settings`).
    fn paper(&self) -> PaperDraft {
        match &self.paper {
            Some((_, Lookup::Answered(paper))) => PaperDraft { paper: paper.clone(), waiting: false },
            Some((_, Lookup::Waiting(_))) => PaperDraft { paper: None, waiting: true },
            _ => PaperDraft::default(),
        }
    }

    fn facts(&self) -> PrinterFacts<'_> {
        let (about, papers) = self.about.answer().map_or((None, 0), |(about, papers)| (Some(about), *papers));
        PrinterFacts { about, options: None, papers, waiting: matches!(self.about, Lookup::Waiting(_)) }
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
    let lang = app.ui.language.clone();
    let Some(dialog) = app.ui.dialog.as_mut().filter(|dialog| dialog.id == super::print_dialog::ID) else { return };
    if !std::mem::take(&mut dialog.print_driver.requested) {
        return;
    }
    if let Err(error) = apply_driver_properties(dialog, &lang, |job| craft_print::driver_settings_dialog_choices(job, parent)) {
        dialog.fields.insert("status".into(), json!(error));
        dialog.announce_status = true;
        app.status(error);
    }
}

#[cfg(windows)]
fn apply_driver_properties(
    dialog: &mut Dialog,
    lang: &str,
    properties: impl FnOnce(&mut craft_print::Job) -> Result<Option<craft_print::DriverChoices>, craft_print::Error>,
) -> Result<(), String> {
    let mut job = designcraft_engine::cmd::print_job_options(&print_params(dialog)).map_err(|error| error.to_string())?;
    let Some(printer) = job.printer.as_deref() else { return Ok(()) };
    job.driver_settings = dialog.print_driver.settings.clone().filter(|settings| settings.printer() == printer);
    match properties(&mut job) {
        Ok(Some(choices)) => {
            match copy_back(lang, dialog, choices) {
                Some(said) => dialog.fields.insert(NOTICE.into(), json!(said)),
                None => dialog.fields.remove(NOTICE),
            };
            dialog.print_driver.settings = job.driver_settings;
            dialog.print_driver.error = None;
            dialog.fields.remove("status");
            Ok(())
        }
        Ok(None) => Ok(()),
        Err(error) => {
            let error = describe_print_failure(PrintStage::DriverSettings, job.printer.as_deref(), &error.to_string());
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
        apply_driver_properties(&mut d, "en", |job| {
            assert_eq!(job.printer.as_deref(), Some("Office"));
            job.driver_settings = Some(accepted.clone());
            Ok(Some(DriverChoices { grayscale: Some(true), duplex: Some(craft_print::Duplex::ShortEdge) }))
        })
        .unwrap();
        apply_driver_properties(&mut d, "en", |job| {
            assert!(job.grayscale);
            assert_eq!(job.duplex, Some(craft_print::Duplex::ShortEdge));
            assert_eq!(job.driver_settings, Some(accepted.clone()));
            Ok(None)
        })
        .unwrap();
        assert_eq!(d.print_driver.settings, Some(accepted));
        assert_eq!(d.s("duplex"), "shortEdge");
        assert!(d.s(NOTICE).contains("Two-sided is now Short edge"), "{}", d.s(NOTICE));
        assert_eq!(d.s("colorMode"), "gray");
        d.set_field("printer", json!("Second"));
        assert!(d.print_driver.settings.is_none());
    }

    #[test]
    fn driver_properties_refusal_keeps_print_open_until_retry_or_queue_switch() {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        let mut d = Dialog::new("print", json!({"printer":"Office","pages":"1-2"}));
        let fail = |_: &mut craft_print::Job| Err(craft_print::Error::Spool("driver settings unavailable".into()));
        let why = apply_driver_properties(&mut d, "en", fail).unwrap_err();
        apply_driver_properties(&mut d, "en", |_| Ok(None)).unwrap();
        app.ui.dialog = Some(d);
        assert_eq!(crate::dialogs::confirm(&mut app).unwrap_err(), why);
        let d = app.ui.dialog.as_mut().unwrap();
        assert_eq!(d.s("pages"), "1-2");
        assert_eq!(d.s("status"), why);
        apply_driver_properties(d, "en", |job| {
            job.driver_settings = Some(DriverSettings::new("Office", mode()));
            Ok(Some(DriverChoices::default()))
        })
        .unwrap();
        assert!(d.print_driver.error.is_none());
        assert_eq!(d.print_driver.settings.as_ref().unwrap().printer(), "Office");
        assert!(apply_driver_properties(d, "en", fail).is_err());
        d.set_field("printer", json!("Second"));
        assert!(d.print_driver.error.is_none() && d.print_driver.settings.is_none());
    }
}
