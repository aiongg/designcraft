//! Making the package on a thread of its own: the question before a folder is replaced, the progress with Cancel, and
//! what is said when it ends.
//!
//! The engine hands over a [`PackageJob`] that holds all it needs, so nothing done in the window meanwhile changes the
//! package. Closing its document or book cancels it. A step that has begun is finished first: the check of a document,
//! or writing the PDF, is not interrupted. Closing the app cancels it too, and the window closes once the
//! job has ended and deleted its staging folder ([`hold_quit`]).

use std::mem::Discriminant;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use designcraft_engine::cmd::{PackageJob, PackageProgress, PackageStep};
use egui::Ui;
use serde_json::{Value, json};

use super::{
    DOCUMENT_SETTINGS, PROGRESS, PUBLICATION, ask_again, bound, has_instructions, of_document, packaged, progress_title, refuse_second, same_target,
    tr, with_reason,
};
use crate::DesignApp;
use crate::dialogs::Dialog;

/// How long the app's exit waits for a cancelled package to delete its staging folder, when the window went without
/// asking ([`hold_quit`] waits for as long as it takes).
const LAST_WAIT: Duration = Duration::from_secs(10);
/// How often the progress is read again.
pub(super) const REFRESH: Duration = Duration::from_millis(100);

/// A package being made. Dropping it cancels the package.
pub(super) struct Job {
    progress: Arc<PackageProgress>,
    result: Receiver<Result<Value, String>>,
    /// The Package Publication dialog it was started from, which is shown again when it fails.
    from: Dialog,
    /// The document and step a screen reader was told of last.
    said: Option<(Option<String>, Discriminant<PackageStep>)>,
    /// The app was asked to close: it does once the job has ended.
    then_quit: bool,
}

impl Job {
    pub(super) fn cancel(&self) {
        self.progress.cancel();
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
        // The sender goes with the thread's work, after the staging folder.
        let _ = self.result.recv_timeout(LAST_WAIT);
    }
}

/// Package: starts making the package, once it is agreed that a folder that is in its place is replaced. What can't be
/// packaged keeps the dialog open with the reason.
pub(crate) fn confirm_publication(app: &mut DesignApp, d: Dialog) -> Result<Value, String> {
    package(app, d, None)
}

/// `agreed`: the folder that may be replaced.
fn package(app: &mut DesignApp, mut d: Dialog, agreed: Option<&Path>) -> Result<Value, String> {
    d.fields.remove("status");
    keep_choices(app, &d);
    let ready = same_target(app, &d).and_then(|()| refuse_second(app)).and_then(|()| params(app, &d)).and_then(|p| prepare(app, &d, p));
    match ready {
        Ok((job, false)) => start(app, job, d),
        Ok((job, true)) if agreed == Some(job.folder()) => start(app, job, d),
        Ok((job, true)) => ask_to_replace(app, d, job.folder().to_path_buf()),
        Err(why) => {
            ask_again(app, d, &why);
            Err(why)
        }
    }
}

/// Keeps what goes in for the next package.
fn keep_choices(app: &mut DesignApp, d: &Dialog) {
    app.ui.package = crate::PackageSettings {
        copy_fonts: d.b("copyFonts"),
        copy_links: d.b("copyLinks"),
        update_links: d.b("updateLinks"),
        include_hidden: d.b("includeHidden"),
        idml: d.b("idml"),
        pdf: d.b("pdf"),
        document_hyphenation: d.b("documentHyphenation"),
        view_report: d.b("viewReport"),
    };
}

/// The `pdf` of `file.package`: false, or the chosen PDF preset or stored settings.
fn pdf_param(d: &Dialog) -> Value {
    if !d.b("pdf") {
        return json!(false);
    }
    let preset = d.s("pdfPreset");
    if preset == DOCUMENT_SETTINGS { json!({"useDocumentSettings": true}) } else { json!({"preset": preset}) }
}

/// The parameters of `file.package` or `book.package` that Package Publication `d` stands for.
pub(super) fn params(app: &DesignApp, d: &Dialog) -> Result<Value, String> {
    let location = d.s("location");
    if !Path::new(&location).is_absolute() {
        return Err(tr(app, "Choose the folder to put the package in."));
    }
    let mut p = json!({
        "dir": location,
        "folderName": d.s("folder"),
        "copyFonts": d.b("copyFonts"),
        "copyLinks": d.b("copyLinks"),
        "updateLinks": d.b("copyLinks") && d.b("updateLinks"),
        "includeHidden": d.b("includeHidden"),
        "idml": d.b("idml"),
        "pdf": pdf_param(d),
        "documentHyphenationOnly": d.b("documentHyphenation"),
    });
    if has_instructions(d) {
        p["instructions"] = d.fields["instructions"].clone();
    }
    if d.s("scope") == "selected" {
        p["documents"] = d.fields.get("documents").cloned().unwrap_or_default();
    }
    if !of_document(d) && app.session.prefs.preflight.check_before_output {
        // A document's errors are asked about before this dialog; those of a book go into the report.
        p["preflight"] = json!("warn");
    }
    Ok(p)
}

/// The job for `p`, checked as far as it can be before anything is written, and whether it replaces a folder that has
/// something in it. The engine says so: it refuses the job without `overwrite` and takes it with it.
fn prepare(app: &mut DesignApp, d: &Dialog, mut p: Value) -> Result<(PackageJob, bool), String> {
    let id = if of_document(d) { "file.package" } else { "book.package" };
    if let Ok(job) = app.session.prepare_package(id, &p) {
        return Ok((job, false));
    }
    p["overwrite"] = json!(true);
    app.session.prepare_package(id, &p).map(|job| (job, true)).map_err(|e| e.to_string())
}

/// Asks before `folder` is replaced. The dialog stays open under the question, and Cancel changes nothing.
fn ask_to_replace(app: &mut DesignApp, d: Dialog, folder: PathBuf) -> Result<Value, String> {
    let shown = |part: Option<&std::ffi::OsStr>| part.map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let question = tr(app, "A folder named {name} already exists in {location}. Replacing it deletes everything in it.")
        .replace("{location}", &shown(folder.parent().map(Path::as_os_str)))
        .replace("{name}", &shown(folder.file_name()));
    let (title, accept, bound) = (tr(app, "Replace Folder?"), tr(app, "Replace"), bound(&d));
    app.ui.dialog = Some(d);
    app.ask_confirm(bound, &title, &question, &accept, None, move |app, _| {
        let Some(d) = app.ui.dialog.take_if(|d| d.id == PUBLICATION) else { return Ok(Value::Null) };
        package(app, d, Some(&folder))
    })
}

/// Starts `package`. Tests and `DESIGNCRAFT_SYNC_RENDER` make it here and now.
fn start(app: &mut DesignApp, mut package: PackageJob, from: Dialog) -> Result<Value, String> {
    let (tx, result) = channel();
    let background = crate::preflight_worker::background();
    #[cfg(test)]
    let gate = app.package.gate.take();
    #[cfg(test)]
    let background = background || gate.is_some();
    // On a thread of its own it asks what is open by the time it replaces a folder; [`poll`] answers.
    let progress = Arc::new(if background { PackageProgress::watched() } else { PackageProgress::default() });
    package.begin(&mut app.session, &progress);
    let (ctx, shared) = (app.egui_ctx.clone(), Arc::clone(&progress));
    let work = move || {
        #[cfg(test)]
        {
            if let Some(gate) = gate {
                let _ = gate.recv();
            }
        }
        let made = catch_unwind(AssertUnwindSafe(|| package.run(&shared)));
        let made = match made {
            Ok(made) => made.map_err(|e| e.to_string()),
            Err(panic) => Err(designcraft_engine::guard::panic_message(panic.as_ref())),
        };
        let _ = tx.send(made);
        if let Some(ctx) = ctx {
            ctx.request_repaint();
        }
    };
    app.ui.dialog = Some(progress_dialog(&from));
    app.package.job = Some(Job { progress, result, from, said: None, then_quit: false });
    if !background {
        work();
        poll(app);
        return Ok(Value::Null);
    }
    if let Err(e) = std::thread::Builder::new().name("designcraft-package".into()).spawn(work) {
        ended(app, Err(e.to_string()));
        return Err(e.to_string());
    }
    Ok(Value::Null)
}

fn progress_dialog(from: &Dialog) -> Dialog {
    Dialog::new(PROGRESS, json!({"name": from.s("name")}))
}

/// Whether what `from` is about was closed.
fn closed(app: &DesignApp, from: &Dialog) -> bool {
    if of_document(from) {
        let uid = from.fields.get("doc").and_then(Value::as_u64);
        !app.session.documents().iter().any(|st| Some(st.uid) == uid)
    } else {
        let path = from.fields.get("book").and_then(|book| book["path"].as_str());
        app.session.book.as_ref().map(|book| book.path.as_str()) != path
    }
}

/// Takes the end of the package, and keeps its progress shown until then.
pub(super) fn poll(app: &mut DesignApp) {
    let Some(job) = &app.package.job else { return };
    let result = match job.result.try_recv() {
        Ok(result) => result,
        Err(TryRecvError::Disconnected) => Err(tr(app, "Packaging stopped")),
        Err(TryRecvError::Empty) => {
            job.progress.exchange(&mut app.session);
            if let Some(ctx) = &app.egui_ctx {
                ctx.request_repaint_after(REFRESH);
            }
            if closed(app, &job.from) {
                job.cancel();
            }
            if app.ui.dialog.is_none() {
                app.ui.dialog = Some(progress_dialog(&job.from));
            }
            return;
        }
    };
    ended(app, result);
}

/// Says how the package ended. A failure or Cancel shows Package Publication again with its fields and the reason, after
/// any other dialog that is open by then.
fn ended(app: &mut DesignApp, result: Result<Value, String>) {
    let Some(job) = app.package.job.take() else { return };
    let (from, quit) = (job.from.clone(), job.then_quit);
    job.progress.end(&mut app.session);
    drop(job);
    let _ = app.ui.dialog.take_if(|d| d.id == PROGRESS);
    match result {
        Ok(made) => finished(app, &made, &from, quit),
        Err(why) => {
            // The engine's text for a cancelled package is one of the interface's; others stay as they are.
            let why = tr(app, &why);
            if quit || closed(app, &from) {
                app.status_announced(why);
            } else if app.ui.dialog.is_none() {
                ask_again(app, from, &why);
            } else {
                let uid = from.fields.get("doc").and_then(Value::as_u64).filter(|_| of_document(&from));
                let doc = app.session.documents().iter().find(|st| Some(st.uid) == uid).map(|st| (st.uid, st.identity_epoch));
                app.show_when_free(doc, with_reason(from, &why));
                app.status_announced(why);
            }
        }
    }
    if quit {
        app.request_quit();
    }
}

/// Says that the package was made, with its warnings in an alert, and opens its report when that was asked for. The alert
/// waits for a dialog that is open by then, and is left out when what was packaged is closed or the app closes.
fn finished(app: &mut DesignApp, made: &Value, from: &Dialog, quit: bool) {
    let report = Path::new(made["reportFile"].as_str().unwrap_or_default());
    let mut said = vec![packaged(&app.ui.language, made)];
    match made["warnings"].as_array().map(Vec::as_slice) {
        None | Some([]) => {}
        Some([warning]) => said.push(tr(app, "Warning: {warning}").replace("{warning}", warning.as_str().unwrap_or_default())),
        Some(warnings) => {
            let name = report.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            let text = tr(app, "{n} warnings are listed in {report}");
            said.push(text.replace("{n}", &warnings.len().to_string()).replace("{report}", &name));
        }
    }
    if from.b("viewReport") && has_instructions(from) {
        let opened = app.services.open_path.as_mut().is_some_and(|open| open(report, false).is_ok());
        if !opened {
            said.push(tr(app, "The package was made, but the report could not be opened"));
        }
    }
    if !quit
        && !closed(app, from)
        && let Some(alert) = app.warnings_alert("Package Warnings", &said[0], made)
    {
        app.show_when_free(None, alert);
    }
    app.status_announced(said.join(". "));
}

/// The app is asked to close: a package being made is cancelled first, and the app asked again once it has ended.
/// Whether there is one.
pub(crate) fn hold_quit(app: &mut DesignApp) -> bool {
    let Some(job) = app.package.job.as_mut() else { return false };
    job.cancel();
    job.then_quit = true;
    true
}

/// What the package is doing, in words, and whether it can still be cancelled.
fn step_words(app: &DesignApp, progress: &PackageProgress) -> (String, bool) {
    let (document, step) = progress.at();
    if progress.cancelled() && step != PackageStep::Placing {
        return (tr(app, "Cancelling…"), false);
    }
    let (words, at, of) = match step {
        PackageStep::Preparing | PackageStep::Preflight { .. } => ("Looking through the document", 0, 0),
        PackageStep::Document => ("Writing the document", 0, 0),
        PackageStep::Links { at, of } => ("Copying links {at} of {of}", at, of),
        PackageStep::Fonts { at, of } => ("Copying fonts {at} of {of}", at, of),
        PackageStep::Idml => ("Writing the IDML", 0, 0),
        PackageStep::Pdf => ("Writing the PDF", 0, 0),
        PackageStep::Report => ("Writing the report", 0, 0),
        PackageStep::Placing => ("Moving the package into place", 0, 0),
    };
    if let PackageStep::Preflight { at, of } = step {
        let words = tr(app, "Preflighting {n} of {total}: {file}").replace("{n}", &at.to_string()).replace("{total}", &of.to_string());
        return (words.replace("{file}", document.as_deref().unwrap_or_default()), true);
    }
    let words = tr(app, words).replace("{at}", &at.to_string()).replace("{of}", &of.to_string());
    (document.map_or_else(|| words.clone(), |name| format!("{name}: {words}")), step != PackageStep::Placing)
}

/// One frame of the progress: the step in words and Cancel, which is also Escape.
pub(crate) fn show_progress(app: &mut DesignApp, ctx: &egui::Context, enabled: bool) {
    let Some(d) = app.ui.dialog.clone().filter(|d| d.id == PROGRESS) else { return };
    let Some(progress) = app.package.job.as_ref().map(|job| Arc::clone(&job.progress)) else {
        app.ui.dialog = None;
        return;
    };
    let (words, can_cancel) = step_words(app, &progress);
    // The area only gives the dialog a parent: the framework mounts its own modal layer.
    let shown = egui::Area::new(egui::Id::unique("package_progress_host"))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| dialog(app, ui, &d, &words, enabled && can_cancel));
    let out = shown.inner;
    if enabled && can_cancel && (out.picked.is_some() || out.closed.is_some()) {
        crate::dialogs::cancel(app);
    }
    ctx.request_repaint_after(REFRESH);
}

fn dialog(app: &mut DesignApp, ui: &mut Ui, d: &Dialog, words: &str, can_cancel: bool) -> craft_ui_panels::dialog::DialogOutput {
    use craft_ui_panels::dialog::Dialog as FrameworkDialog;
    use craft_ui_panels::sections::{DialogRole, FooterButton};
    use craft_ui_widgets::contract::{Bind, LeastWidth, Props as _, Show as _, ShowContainer as _, Sizing};
    use craft_ui_widgets::display::Text;
    use craft_ui_widgets::runtime::focus::Initial;
    use craft_ui_widgets::runtime::overlay::Backdrop;

    // It stays open until the job has ended, whatever is pressed.
    let mut opened = true;
    let dialog = FrameworkDialog::new(progress_title(app, d))
        .id_salt("package_progress")
        .initial_focus(Initial::First)
        .opened(Bind::bound(&mut opened))
        .backdrop(Backdrop::None)
        .closable(false)
        .outer_gesture(false)
        .least_width(LeastWidth::Dialog)
        .buttons([FooterButton::new(tr(app, "Cancel"), DialogRole::Cancel).enabled(can_cancel).stays_open(true)]);
    crate::dialogs::framework::in_own_window(dialog, crate::dialogs::framework::own_windows(app), false)
        .show(ui, |ui, _| {
            announce(app, ui, words);
            Text::new(words.to_owned()).sizing(Sizing::FillWidth).show(ui);
        })
        .output
}

/// Tells a screen reader of each new step, but not of each file.
fn announce(app: &mut DesignApp, ui: &Ui, words: &str) {
    if ui.is_sizing_pass() || craft_ui_widgets::runtime::measure::active(ui.ctx()) {
        return;
    }
    let Some(job) = app.package.job.as_mut() else { return };
    let (document, step) = job.progress.at();
    let now = Some((document, std::mem::discriminant(&step)));
    if job.said != now {
        job.said = now;
        craft_ui_widgets::contract::announce(ui.ctx(), words, craft_ui_widgets::contract::Politeness::Polite);
    }
}
