//! Exports from the interface. An options dialog hands over the engine command and its params
//! ([`DesignApp::hand_over_export`]); this module asks for the file, asks before replacing one,
//! starts the export as a background job of the engine and reports how it ended. A format's dialog
//! never writes a file or starts a thread itself.
//!
//! The jobs are the engine's (`Session::export_jobs`). Kept here is what only the interface knows:
//! the dialog an export came from, for Try Again, and a quit that waits for exports.
//!
//! With Preferences › General › Export in the Background off, the job runs the same way under a
//! dialog that shows its progress and lets nothing else be done; it is not listed.

use std::collections::BTreeMap;

use craft_behavior::Selection;
use craft_ui::runtime::access::{Politeness, announce};
use craft_ui_widgets::runtime::toast;
use designcraft_engine::cmd::{JobInfo, JobState, JobWatch, export_formats};
use serde_json::{Value, json};

use crate::DesignApp;
use crate::app::file_dialogs::{Bound, with_path};
use crate::dialogs::Dialog;

/// The field of an options dialog that holds the file chosen in the Export dialog. A dialog
/// opened any other way has none, and its export asks for the file.
pub(crate) const EXPORT_PATH: &str = "exportPath";

/// The param with the files the user agreed to replace, also when an answer runs the export again.
const OVERWRITE: &str = "overwrite";

/// The files an export with these params (their `path` included) writes.
pub(crate) type FilesOf = fn(&DesignApp, &Value) -> Vec<String>;

/// An export as an options dialog hands it over. Its params and dialog may hold passwords, so it
/// has no `Debug` and is dropped once the export has ended.
#[derive(Clone)]
pub(crate) struct ExportRequest {
    /// The engine command that writes the files (`file.exportPdf`).
    pub command: &'static str,
    /// Its params, without `path`, `background` and `overwrite`.
    pub params: Value,
    /// The file extension, without its dot.
    pub extension: &'static str,
    /// The dialog that asked, as confirmed. It comes back with the reason when the export is
    /// refused, and the failure message can open it again.
    pub dialog: Option<Dialog>,
    /// For an export that writes several files: which. `None`: the path chosen.
    pub files: Option<FilesOf>,
    /// Runs on the interface thread once the export has ended, after its outcome was reported. It
    /// also runs when the document has been closed meanwhile; it does not run once the app quits.
    pub done: Option<fn(&mut DesignApp, ExportDone)>,
}

impl ExportRequest {
    /// The flattener preset `old` is named `new` now: run again, the export asks for it by that name.
    pub(crate) fn rename_flattener(&mut self, old: &str, new: &str) {
        if self.params["flatten"].as_str().is_some_and(|kept| designcraft_doc::presets::same_name(kept.trim(), old)) {
            self.params["flatten"] = json!(new);
        }
        crate::flattener_choice::rename_in_dialogs(self.dialog.as_mut(), old, new);
    }
}

/// An export that has ended, for [`ExportRequest::done`].
pub(crate) struct ExportDone {
    pub request: ExportRequest,
    /// The file chosen for it.
    pub path: String,
    /// The `DocState.uid` of the exported document, which may no longer be open or active.
    pub document: u64,
    pub end: ExportEnd,
}

/// How an export ended.
pub(crate) enum ExportEnd {
    /// The command's result: `path` or `files`, `warnings`. They have been shown.
    Written(Value),
    /// The command wrote nothing and wants an answer first (`needsDecision` in its result).
    /// Nothing has been shown. [`DesignApp::start_export`] runs the export again with the answer.
    NeedsDecision(Value),
    /// The export was refused or failed; the reason has been shown.
    Failed(String),
    Cancelled,
}

impl DesignApp {
    /// Runs the export `request` describes. The file is the one the Export dialog chose
    /// ([`EXPORT_PATH`]) or, without one, the answer of a save dialog. Files the user has not been
    /// asked about are replaced only after a question. Cancel at any point writes nothing.
    #[track_caller]
    pub(crate) fn hand_over_export(&mut self, request: ExportRequest) -> Result<Value, String> {
        let chosen = request.dialog.as_ref().and_then(|d| d.fields.get(EXPORT_PATH)).and_then(Value::as_str).filter(|p| !p.is_empty());
        match chosen.map(str::to_owned) {
            Some(path) => self.export_to(request, path),
            None => {
                // A title given to a PDF export names its file.
                let title = request.params["title"].as_str().filter(|title| !title.is_empty() && request.extension == "pdf");
                let title = title.map(|title| format!("{title}.pdf"));
                let name = title.or_else(|| self.export_file_name(request.extension)).ok_or("no document")?;
                let document = self.session.active().ok_or("no document")?.uid;
                self.ask_save(&name, Bound::Document, move |app, path| app.replace_then_export(request, path, document, true, None))
            }
        }
    }

    /// Runs an export that has no options dialog to `path`, asking before a file is replaced.
    pub(crate) fn export_to(&mut self, request: ExportRequest, path: String) -> Result<Value, String> {
        let document = self.session.active().ok_or("no document")?.uid;
        self.replace_then_export(request, path, document, false, None)
    }

    /// The folder File › Export proposes: the one the active document was exported to last, else the document's own, else
    /// the last file's, else the user's documents.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn export_folder(&self) -> String {
        let last = self.session.active().and_then(|st| self.exports.folders.get(&st.uid));
        let folder = last.cloned().or_else(|| {
            let beside = std::path::PathBuf::from(self.suggested_save_path("a"));
            beside.parent().filter(|f| !f.as_os_str().is_empty()).map(|f| f.to_string_lossy().into_owned())
        });
        folder.or_else(|| Some(std::env::home_dir()?.join("Documents").to_string_lossy().into_owned())).unwrap_or_default()
    }

    /// A browser download has no folder.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn export_folder(&self) -> String {
        String::new()
    }

    /// Exports document `document` (its uid) to `path` after a question about the files that would be replaced. Every
    /// export whose target the user has just named, or whose files may have appeared since, comes through here.
    /// `asked`: a save dialog named `path`, and has asked about replacing it. `again`: the failed export this one is run
    /// for, whose row goes once this one has started.
    fn replace_then_export(
        &mut self,
        mut request: ExportRequest,
        path: String,
        document: u64,
        asked: bool,
        again: Option<u64>,
    ) -> Result<Value, String> {
        // `files` and the question are about the active document. One that is gone is `start_export`'s to report.
        if let Some(at) = self.session.documents().iter().position(|st| st.uid == document) {
            if self.session.active_index() != Some(at) {
                self.run("file.activate", json!({"index": at}))?;
            }
        } else {
            return self.start_export(request, path, document);
        }
        if let Some(folder) = std::path::Path::new(&path).parent().filter(|f| !f.as_os_str().is_empty()) {
            self.exports.folders.insert(document, folder.to_string_lossy().into_owned());
        }
        // The name goes to the next export too, whether or not this one succeeds.
        self.remember_pdf_export_name(&path);
        let params = with_path(&request.params, "path", path.clone());
        let mut files = request.files.map_or_else(|| vec![path.clone()], |files| files(self, &params));
        // The files the user knows of. One that comes there later is not replaced.
        let there = self.files_there(&files);
        if let Some(params) = request.params.as_object_mut() {
            params.insert(OVERWRITE.into(), json!(there));
        }
        if asked {
            // The save dialog doesn't know what a waiting export is to write.
            files.retain(|file| *file != path || !crate::app::file_dialogs::file_on_disk(file));
        }
        self.ask_replace_files(Bound::Document, &files, move |app, _| {
            let started = app.start_export(request, path, document)?;
            if let Some(failed) = again {
                forget(app, &[failed]);
            }
            Ok(started)
        })
    }

    /// Exports document `document` (its uid) as it is now to `path`. Nothing is asked: `path` is one
    /// the user has agreed to for this export. Returns `{job}` for a background export, else what
    /// the command returned.
    pub(crate) fn start_export(&mut self, mut request: ExportRequest, path: String, document: u64) -> Result<Value, String> {
        let Some(at) = self.session.documents().iter().position(|st| st.uid == document) else {
            let gone = crate::i18n::tr(&self.ui.language, "The document is no longer open").to_string();
            return self.end_export(ExportDone { request, path, document, end: ExportEnd::Failed(gone) }, None);
        };
        if self.session.active_index() != Some(at) {
            self.run("file.activate", json!({"index": at}))?;
        }
        // The options were checked before the file had a name; one that makes a name too long goes back to be corrected.
        if crate::menus::is_image_command(request.command)
            && let Err(e) = designcraft_engine::cmd::image_files(&self.session, request.command, &with_path(&request.params, "path", path.clone()))
        {
            let refusal = crate::menus::refusal(e);
            if let Some(dialog) = request.dialog.as_mut() {
                crate::dialogs::image_export::mark_refused(dialog, &refusal);
            }
            return self.end_export(ExportDone { request, path, document, end: ExportEnd::Failed(refusal) }, None);
        }
        if self.services.download.is_some() {
            let end = self.download_export(&request, &path);
            return self.end_export(ExportDone { request, path, document, end }, None);
        }
        let mut params = with_path(&request.params, "path", path.clone());
        let files = request.files.map_or_else(|| vec![path.clone()], |files| files(self, &params));
        // An export onto the document's own file updates what the session knows of that file.
        let own = self.session.active().is_some_and(|st| st.path.as_deref() == Some(path.as_str()));
        if own || !export_formats().any(|f| f.command == request.command && !f.quick) {
            if let Some(params) = params.as_object_mut() {
                params.remove(OVERWRITE);
            }
            let end = ended(self.run(request.command, params));
            return self.end_export(ExportDone { request, path, document, end }, None);
        }
        params["background"] = json!(true);
        // Before the export takes the document: a preview in it is no part of it.
        let foreground = !in_background(self);
        if foreground && self.ui.dialog.is_some() {
            crate::dialogs::make_way(self);
        }
        let started = self.run(request.command, params);
        let Some(id) = started.as_ref().ok().and_then(|r| r["job"].as_u64()) else {
            return self.end_export(ExportDone { request, path, document, end: ended(started) }, None);
        };
        if foreground {
            self.exports.foreground = Some(id);
        }
        self.exports.runs.push(Run { id, request, path, document, files });
        self.keep_foreground_export();
        if let Some(watch) = self.session.watch_export(id) {
            self.exports.open.insert(id, watch);
        }
        Ok(json!({"job": id}))
    }

    /// An export where files are downloads (the web): the command returns the bytes.
    fn download_export(&mut self, request: &ExportRequest, path: &str) -> ExportEnd {
        if crate::menus::is_image_command(request.command) {
            let params = with_path(&request.params, "path", path.to_owned());
            return match self.download_images(request.command, &params) {
                Ok(result) => ExportEnd::Written(result),
                Err(e) => ExportEnd::Failed(e),
            };
        }
        let mut result = match self.run(request.command, request.params.clone()) {
            Ok(result) if result["needsDecision"] == true => return ExportEnd::NeedsDecision(result),
            Ok(result) => result,
            Err(e) => return ExportEnd::Failed(e),
        };
        let bytes = |v: &Value| match v["text"].as_str() {
            Some(text) => text.as_bytes().to_vec(),
            None => designcraft_engine::cmd::base64_decode(v["base64"].as_str().unwrap_or_default()),
        };
        let params = with_path(&request.params, "path", path.to_owned());
        let parts: Vec<Vec<u8>> =
            result["images"].as_array().or(result["files"].as_array()).map_or_else(|| vec![bytes(&result)], |all| all.iter().map(bytes).collect());
        let names = request.files.map_or_else(|| vec![path.to_owned()], |files| files(self, &params));
        if names.len() != parts.len() {
            return ExportEnd::Failed("the export returned another number of files than it has names for".into());
        }
        let Some(download) = self.services.download.as_mut() else { return ExportEnd::Failed("no download service".into()) };
        for (name, bytes) in names.iter().zip(&parts) {
            if let Err(e) = download(name, bytes) {
                return ExportEnd::Failed(e);
            }
        }
        if let Some(o) = result.as_object_mut() {
            for key in ["base64", "text", "images"] {
                o.remove(key);
            }
        }
        result["path"] = json!(path);
        ExportEnd::Written(result)
    }

    /// Downloads the images `command` makes with `params` (their `path` included), each made and
    /// handed over before the next: all at once they can be more than memory holds. An export the
    /// engine refuses downloads nothing; one that fails on the way says how many files it gave.
    pub(crate) fn download_images(&mut self, command: &'static str, params: &Value) -> Result<Value, String> {
        let split = designcraft_engine::cmd::image_export_parts(&self.session, command, params).map_err(crate::menus::refusal)?;
        // Its warnings are the whole export's: each image's own would repeat them page by page.
        let mut result = split.summary;
        let (mut files, mut pages) = (Vec::new(), 0);
        for (name, part) in split.parts {
            let made = self.run(command, part).and_then(|mut one| {
                let mut image = one["images"][0].take();
                let bytes = designcraft_engine::cmd::base64_decode(image["base64"].as_str().unwrap_or_default());
                self.services.download.as_mut().ok_or("no download service")?(&name, &bytes)?;
                if let Some(o) = image.as_object_mut() {
                    o.remove("base64");
                    o.insert("path".into(), name.into());
                }
                Ok((image, one))
            });
            match made {
                Ok((image, one)) => {
                    files.push(image);
                    pages += one["pages"].as_u64().unwrap_or(0);
                }
                Err(e) if files.is_empty() => return Err(e),
                Err(e) => return Err(format!("{e}; the {} file(s) before it were downloaded", files.len())),
            }
        }
        result["path"] = params["path"].clone();
        result["files"] = json!(files);
        result["pages"] = json!(pages);
        Ok(result)
    }

    /// Reports how an export ended, then runs its `done`. `job`: the background job it was.
    fn end_export(&mut self, ended: ExportDone, job: Option<&JobInfo>) -> Result<Value, String> {
        let shown = self.session.active().is_some_and(|st| st.uid == ended.document);
        let answer = match &ended.end {
            ExportEnd::Written(result) => {
                // A background export's warnings wait in Background Tasks: a dialog would interrupt.
                if job.is_none() {
                    let message = crate::i18n::tr(&self.ui.language, "Exported {file}").replace("{file}", &file_name(&ended.path));
                    self.status_announced(message);
                    self.show_warnings("Export Warnings", &file_name(&ended.path), result);
                }
                Ok(result.clone())
            }
            ExportEnd::NeedsDecision(result) => Ok(result.clone()),
            ExportEnd::Failed(e) => {
                // Only over the document it was opened for.
                if job.is_none()
                    && let Some(mut dialog) = ended.request.dialog.clone().filter(|_| shown)
                {
                    dialog.fields.insert("status".into(), json!(e));
                    dialog.announce_status = true;
                    crate::dialogs::pdf_export::ask_again_for_passwords(&mut dialog, &self.ui.language);
                    self.put_up(dialog);
                }
                Err(e.clone())
            }
            ExportEnd::Cancelled => Ok(json!({"cancelled": true})),
        };
        if let Some(done) = ended.request.done {
            done(self, ended);
        }
        answer
    }

    /// Each frame: reports the exports that have ended, keeps frames coming while one runs, and
    /// lets a quit that waited for them go on.
    pub(crate) fn poll_exports(&mut self, ctx: &egui::Context) {
        let last = self.session.last_export_job();
        while self.exports.last < last {
            self.exports.last += 1;
            let id = self.exports.last;
            // One a script started and dismissed since the last frame has nothing left to say.
            if let Some(watch) = self.session.watch_export(id) {
                self.exports.open.entry(id).or_insert(watch);
            }
        }
        self.show_export_toasts(ctx);
        // Don't Quit, or another dialog took the question's place.
        if matches!(self.exports.quit, Some(QuitWait::Asking)) && self.ui.dialog.as_ref().is_none_or(|d| d.id != crate::dialogs::export::QUIT) {
            self.stop_quit();
        }
        if self.exports.open.is_empty() && self.exports.quit.is_none() {
            return;
        }
        self.keep_foreground_export();
        for (id, watch) in self.exports.open.clone() {
            let job = watch.info();
            if job.state.finished() {
                self.exports.open.remove(&id);
                self.export_ended(ctx, job);
            }
        }
        if !self.exports.open.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }
        // The status bar was drawn earlier in this frame.
        ctx.request_repaint();
        match (&self.exports.quit, self.exports.failed_in_quit) {
            // There is no file, which the user would never hear.
            (Some(QuitWait::Waiting), Some(failed)) => {
                self.stop_quit();
                if self.ui.dialog.is_none()
                    && let Some(job) = self.session.export_job(failed)
                {
                    self.open_export_details(&job);
                }
            }
            (Some(QuitWait::Waiting | QuitWait::Cancelled), _) => {
                self.exports.quit = None;
                self.request_quit();
            }
            _ => {}
        }
    }

    fn stop_quit(&mut self) {
        self.exports.quit = None;
        self.exports.failed_in_quit = None;
        self.cancel_quit();
    }

    /// Opens `dialog`, ending the one that is open as its Cancel does.
    fn put_up(&mut self, dialog: Dialog) {
        if self.ui.dialog.is_some() {
            crate::dialogs::make_way(self);
        }
        self.ui.dialog = Some(dialog);
    }

    /// Shows the progress dialog of the foreground export whenever no other dialog is up: one that took its place says
    /// nothing about the export.
    fn keep_foreground_export(&mut self) {
        if self.ui.dialog.is_none()
            && let Some(id) = self.exports.foreground
        {
            let file = self.exports.runs.iter().find(|r| r.id == id).map(|r| file_name(&r.path)).unwrap_or_default();
            self.ui.dialog = Some(Dialog::new(crate::dialogs::export::PROGRESS, json!({"job": id, "file": file})));
        }
    }

    /// The user closed the progress dialog (its button, Escape).
    pub(crate) fn cancel_foreground_export(&mut self) {
        if let Some(id) = self.exports.foreground {
            // Refused once it is saving: it ends in a moment.
            let _ = self.session.execute("file.export.cancel", &json!({"id": id}));
        }
    }

    fn export_ended(&mut self, ctx: &egui::Context, job: JobInfo) {
        let id = job.id;
        let run = self.exports.runs.iter().position(|r| r.id == id).map(|at| self.exports.runs.remove(at));
        let foreground = self.exports.foreground == Some(id);
        if foreground {
            self.exports.foreground = None;
            if self.ui.dialog.as_ref().is_some_and(|d| d.id == crate::dialogs::export::PROGRESS) {
                self.ui.dialog = None;
            }
        }
        // A script may have dismissed it since: its row is gone, and what it did is still told.
        let listed = self.session.export_job(id).is_some();
        let result = job.result.clone().unwrap_or_default();
        let end = match job.state {
            JobState::Done => ExportEnd::Written(result),
            _ if job.needs_decision => ExportEnd::NeedsDecision(result),
            JobState::Cancelled => ExportEnd::Cancelled,
            _ => ExportEnd::Failed(job.error.clone().unwrap_or_default()),
        };
        // A question for the dialog that started it, not a result to list.
        let asks = job.needs_decision && run.is_some();
        if !asks {
            self.say_export_ended(ctx, &job);
        }
        // Its question, too, needs somebody to answer it.
        if job.state == JobState::Failed && self.exports.quit.is_some() {
            self.exports.failed_in_quit.get_or_insert(id);
        }
        if job.state == JobState::Failed && !asks {
            if let Some(run) = run.as_ref().filter(|_| listed) {
                self.exports.failed.push(FailedRun::of(run));
            }
            if foreground {
                self.open_export_details(&job);
            }
        }
        if listed && (asks || (foreground && job.state != JobState::Failed)) {
            let _ = self.session.execute("file.export.dismiss", &json!({"id": id}));
        }
        if let Some(run) = run {
            // Said already.
            let done = ExportDone { request: run.request, path: run.path, document: run.document, end };
            let _ = self.end_export(done, Some(&job));
        }
        if foreground && job.state == JobState::Done && !job.warnings.is_empty() && self.ui.dialog.is_none() {
            self.show_warnings("Export Warnings", &job.title, &json!({"warnings": job.warnings}));
        }
    }

    fn say_export_ended(&mut self, ctx: &egui::Context, job: &JobInfo) {
        let lang = self.ui.language.clone();
        let tr = |s: &str| crate::i18n::tr(&lang, s).replace("{file}", &job.title);
        let (text, politeness) = match job.state {
            JobState::Done if job.warnings.is_empty() => (tr("Exported {file}"), Politeness::Polite),
            JobState::Done => (tr("Exported {file} with {n} warnings").replace("{n}", &job.warnings.len().to_string()), Politeness::Polite),
            JobState::Cancelled => (tr("Export of {file} cancelled"), Politeness::Polite),
            _ => (tr("Export failed: {file}"), Politeness::Assertive),
        };
        self.status(text.clone());
        if job.state == JobState::Done && self.services.open_path.is_some() && crate::panel_docking::runtime_on(ctx) {
            // The toast announces itself.
            let card = toast::Toast::new(text).timeout(Some(6.0)).action(toast::ToastAction::new(tr("Show in Folder")));
            let card = toast::post(ctx, &toast_window(), card);
            self.exports.toasts.push((card, job.id));
        } else {
            announce(ctx, text, politeness);
        }
    }

    /// Runs Show in Folder of the toasts.
    fn show_export_toasts(&mut self, ctx: &egui::Context) {
        let mut shown = Vec::new();
        self.exports.toasts.retain(|(card, job)| match toast::end(ctx, *card) {
            None => true,
            Some(toast::ToastEnd::Action(_)) => {
                shown.push(*job);
                false
            }
            Some(_) => false,
        });
        for id in shown {
            if let Err(e) = command(self, "app.exportReveal", &json!({"id": id})) {
                self.status(e);
            }
        }
    }

    /// Quit goes no further while exports run: the first time it asks. Whether it was held.
    pub(crate) fn hold_quit_for_exports(&mut self, ctx: &egui::Context) -> bool {
        // One that has ended while Quit waits is reported first: it may have failed.
        let unreported = matches!(self.exports.quit, Some(QuitWait::Waiting)) && !self.exports.open.is_empty();
        if !self.session.exporting(None) && !unreported {
            self.exports.quit = None;
            return false;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        if self.exports.quit.is_none() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            let count = self.session.export_jobs().iter().filter(|j| !j.state.finished()).count();
            self.exports.quit = Some(QuitWait::Asking);
            self.exports.failed_in_quit = None;
            self.put_up(Dialog::new(crate::dialogs::export::QUIT, json!({"count": count, "cancelExports": false})));
        }
        true
    }

    /// The answer to that question: wait, or cancel the exports first. Both quit once none runs; Wait
    /// stays when one failed, and shows why.
    pub(crate) fn quit_after_exports(&mut self, cancel: bool) {
        if cancel {
            self.session.cancel_exports(None);
        }
        self.exports.quit = Some(if cancel { QuitWait::Cancelled } else { QuitWait::Waiting });
    }

    /// Opens what an ended export has to say: its warnings, or why it failed and what may help.
    fn open_export_details(&mut self, job: &JobInfo) {
        let again = self.exports.failed.iter().any(|f| f.id == job.id);
        let mut fields = serde_json::to_value(job).unwrap_or_default();
        fields["again"] = json!(again);
        fields["options"] = json!(self.exports.failed.iter().any(|f| f.id == job.id && f.request.dialog.is_some()));
        self.put_up(Dialog::new(crate::dialogs::export::DETAILS, fields));
    }

    /// The file name an export of the active document proposes: the document's name, or with Use
    /// Document Name as Output Filename off the name its last export was given.
    pub(crate) fn export_file_name(&self, extension: &str) -> Option<String> {
        let title = &self.session.active()?.doc.title;
        let given = (!self.ui.export_use_doc_name).then(|| self.pdf_export_name()).flatten();
        // The name of a PDF comes back as it was given, also without the extension. The name is one for all formats, so
        // one that ends as another format's files do gets the PDF's.
        let of_another = |name: &str| {
            let ends = std::path::Path::new(name).extension().map(|e| e.to_string_lossy().into_owned());
            ends.is_some_and(|e| !e.eq_ignore_ascii_case("pdf") && export_formats().any(|f| f.extensions.iter().any(|x| x.eq_ignore_ascii_case(&e))))
        };
        if extension == "pdf"
            && let Some(name) = given.filter(|name| !of_another(name))
        {
            return Some(name.to_owned());
        }
        let stem =
            given.and_then(|name| std::path::Path::new(name).file_stem()).map_or_else(|| title.clone(), |stem| stem.to_string_lossy().into_owned());
        Some(format!("{stem}.{extension}"))
    }
}

/// What the interface keeps about its exports.
#[derive(Default)]
pub(crate) struct Exports {
    /// The unfinished exports it started. Their requests may hold passwords.
    runs: Vec<Run>,
    /// The failed ones still listed, without passwords.
    failed: Vec<FailedRun>,
    /// The number of the last job seen.
    last: u64,
    /// The jobs not reported yet, also those scripts started.
    open: BTreeMap<u64, JobWatch>,
    /// The export whose progress dialog is up.
    pub(crate) foreground: Option<u64>,
    quit: Option<QuitWait>,
    /// The first export that failed, or had a question, since Quit asked.
    failed_in_quit: Option<u64>,
    toasts: Vec<(toast::ToastId, u64)>,
    /// The folder each document (its uid) was exported to last.
    folders: std::collections::HashMap<u64, String>,
    /// The rows picked in Background Tasks.
    pub(crate) selection: Selection<u64>,
}

impl Exports {
    /// Whether an unfinished export from a dialog is to write `path`.
    pub(crate) fn will_write(&self, path: &str) -> bool {
        self.runs.iter().any(|run| run.files.iter().any(|file| file == path))
    }

    /// [`ExportRequest::rename_flattener`] for the exports that run or have failed. One that runs has its settings
    /// already, but it can fail or ask something.
    pub(crate) fn rename_flattener(&mut self, old: &str, new: &str) {
        for request in self.runs.iter_mut().map(|r| &mut r.request).chain(self.failed.iter_mut().map(|f| &mut f.request)) {
            request.rename_flattener(old, new);
        }
    }

    /// Quit waits for an answer about the exports, or for them to end.
    pub(crate) fn holds_quit(&self) -> bool {
        self.quit.is_some()
    }
}

enum QuitWait {
    Asking,
    /// For the files.
    Waiting,
    /// For the exports that could no longer be cancelled, whatever becomes of them.
    Cancelled,
}

struct Run {
    id: u64,
    request: ExportRequest,
    path: String,
    document: u64,
    /// The files it is to write.
    files: Vec<String>,
}

/// A failed export, to run or change again.
struct FailedRun {
    id: u64,
    request: ExportRequest,
    path: String,
    document: u64,
    /// It had passwords, which have to be typed again.
    locked: bool,
}

impl FailedRun {
    fn of(run: &Run) -> FailedRun {
        let mut request = run.request.clone();
        request.params = designcraft_engine::without_passwords(&run.request.params);
        let locked = request.params != run.request.params;
        if let Some(dialog) = request.dialog.as_mut() {
            // Left out, not marked: a field shows what it holds, and these have to come back empty.
            dialog.fields.retain(|key, value| {
                let field = Value::Object([(key.clone(), value.clone())].into_iter().collect());
                designcraft_engine::without_passwords(&field) == field
            });
        }
        FailedRun { id: run.id, request, path: run.path.clone(), document: run.document, locked }
    }
}

fn ended(result: Result<Value, String>) -> ExportEnd {
    match result {
        Ok(result) if result["needsDecision"] == true => ExportEnd::NeedsDecision(result),
        Ok(result) => ExportEnd::Written(result),
        Err(e) => ExportEnd::Failed(e),
    }
}

fn in_background(app: &DesignApp) -> bool {
    app.session.prefs.export_in_background && std::env::var_os("DESIGNCRAFT_EXPORT_FOREGROUND").is_none_or(|v| v != "1")
}

pub(crate) fn file_name(path: &str) -> String {
    std::path::Path::new(path).file_name().map_or_else(|| path.to_owned(), |n| n.to_string_lossy().into_owned())
}

/// The window whose toast queue the exports post to.
pub(crate) fn toast_window() -> craft_ui_widgets::runtime::env::WindowKey {
    craft_ui_widgets::runtime::env::WindowKey::main()
}

/// The jobs Background Tasks lists, newest first: all but one shown in its own dialog.
pub(crate) fn listed(app: &DesignApp) -> Vec<JobInfo> {
    let mut jobs = app.session.export_jobs();
    jobs.retain(|j| app.exports.foreground != Some(j.id));
    jobs.reverse();
    jobs
}

/// The status bar's progress bar: how far the export that runs is, and its text.
pub(crate) fn indicator(app: &DesignApp) -> Option<(f32, String)> {
    if app.exports.open.is_empty() {
        return None;
    }
    let jobs = listed(app);
    let busy: Vec<&JobInfo> = jobs.iter().filter(|j| !j.state.finished()).collect();
    let job = busy.iter().find(|j| j.state != JobState::Queued).or(busy.first())?;
    let text = match busy.len() {
        1 => progress_text(&app.ui.language, job),
        n => crate::i18n::tr(&app.ui.language, "{count} exports").replace("{count}", &n.to_string()),
    };
    Some((fraction(job), text))
}

pub(crate) fn fraction(job: &JobInfo) -> f32 {
    if job.progress.total == 0 { 0.0 } else { job.progress.done as f32 / job.progress.total as f32 }
}

/// What a job is doing, or how it ended.
pub(crate) fn progress_text(lang: &str, job: &JobInfo) -> String {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    match job.state {
        JobState::Queued => tr("Waiting"),
        _ if job.cancelling => tr("Cancelling…"),
        JobState::Running if job.progress.total > 1 || job.progress.label.starts_with("Page") => tr("Page {n} of {total}")
            .replace("{n}", &(job.progress.done + 1).min(job.progress.total).to_string())
            .replace("{total}", &job.progress.total.to_string()),
        JobState::Running => tr(&job.progress.label),
        JobState::Saving => tr("Saving"),
        JobState::Done => tr("Exported"),
        JobState::Failed => tr("Failed"),
        JobState::Cancelled => tr("Cancelled"),
    }
}

/// Closing document `index` while it exports asks first. Whether it asked.
pub(crate) fn ask_before_closing(app: &mut DesignApp, index: usize) -> bool {
    let Some(st) = app.session.documents().get(index) else { return false };
    if !app.session.exporting(Some(st.uid)) {
        return false;
    }
    let fields = json!({"uid": st.uid, "title": st.title(), "cancelExport": false});
    app.put_up(Dialog::new(crate::dialogs::export::CLOSE, fields));
    true
}

/// The `app.export…` commands about one export, and the panel's.
pub(crate) fn command(app: &mut DesignApp, id: &str, p: &Value) -> Result<Value, String> {
    if id == "app.panel.backgroundTasks" {
        return app.run("window.panel", json!({"panel": "backgroundTasks"}));
    }
    let number = p.get("id").and_then(Value::as_u64).ok_or_else(|| format!("{id}: `id`: the number of an export"))?;
    let job = app.session.export_job(number).ok_or_else(|| format!("{id}: no such export job {number}"))?;
    match id {
        "app.exportDetails" => {
            app.open_export_details(&job);
            Ok(Value::Null)
        }
        "app.exportReveal" => {
            if job.state != JobState::Done {
                return Err(format!("{id}: export {number} wrote no file"));
            }
            // The first file of several.
            let first = job.result.as_ref().and_then(|r| r["files"][0]["path"].as_str().map(str::to_owned));
            let file = std::path::PathBuf::from(first.unwrap_or(job.path));
            designcraft_engine::file_access::check_read(&file)?;
            let open = app.services.open_path.as_mut().ok_or_else(|| format!("{id}: files can't be opened with the system's opener here"))?;
            open(&file, p.get("open") != Some(&json!(true)))?;
            Ok(json!({"path": file.to_string_lossy()}))
        }
        _ => {
            let at = app
                .exports
                .failed
                .iter()
                .position(|f| f.id == number)
                .ok_or_else(|| format!("{id}: export {number} was not started from a dialog or did not fail"))?;
            let failed = &app.exports.failed[at];
            let (request, path, document) = (failed.request.clone(), failed.path.clone(), failed.document);
            if id == "app.exportOptions" || failed.locked {
                let missing =
                    if failed.locked { "the export had a password, which is not kept: start it again" } else { "this export has no options dialog" };
                let mut dialog = request.dialog.ok_or_else(|| format!("{id}: {missing}"))?;
                let index = app.session.documents().iter().position(|st| st.uid == document);
                let index = index.ok_or_else(|| crate::i18n::tr(&app.ui.language, "The document is no longer open").to_string())?;
                app.run("file.activate", json!({"index": index}))?;
                dialog.fields.insert(EXPORT_PATH.into(), json!(path));
                dialog.fields.remove("status");
                crate::dialogs::pdf_export::ask_again_for_passwords(&mut dialog, &app.ui.language);
                app.put_up(dialog);
                return Ok(Value::Null);
            }
            let ask = crate::dialogs::Dialog::new(crate::preflight_output::RETRY, json!({"command": id, "id": number}));
            retry(app, ask)
        }
    }
}

/// Runs the failed export that `d`, a [`crate::preflight_output::RETRY`], names again: in its place, or in a file chosen
/// now (`app.exportElsewhere`). A PDF export is preflighted first, as it was from its dialog.
pub(crate) fn retry(app: &mut DesignApp, d: Dialog) -> Result<Value, String> {
    let (command, number) = (d.s("command"), d.fields.get("id").and_then(Value::as_u64));
    let failed = app.exports.failed.iter().find(|f| Some(f.id) == number);
    let Some(failed) = failed else { return Err(format!("{command}: the failed export is no longer listed")) };
    let (id, request, path, document) = (failed.id, failed.request.clone(), failed.path.clone(), failed.document);
    // The check is of the active document. One that is gone is `replace_then_export`'s to report.
    let at = app.session.documents().iter().position(|st| st.uid == document);
    if let Some(index) = at.filter(|_| request.command == "file.exportPdf") {
        app.run("file.activate", json!({"index": index}))?;
        let open = app.ui.dialog.take();
        match crate::preflight_output::hold(app, d) {
            Ok(_) => app.ui.dialog = open,
            Err(held) => {
                if let Some(open) = open {
                    let shown = app.ui.dialog.replace(open);
                    crate::dialogs::make_way(app);
                    app.ui.dialog = shown;
                }
                return held;
            }
        }
    }
    if command == "app.exportElsewhere" {
        return app.ask_save(&file_name(&path), Bound::App, move |app, path| app.replace_then_export(request, path, document, true, Some(id)));
    }
    app.replace_then_export(request, path, document, false, Some(id))
}

/// Dismisses finished exports.
pub(crate) fn forget(app: &mut DesignApp, ids: &[u64]) {
    if let Err(e) = app.session.execute("file.export.dismiss", &json!({"ids": ids})) {
        app.status(e.to_string());
    }
    let jobs = app.session.export_jobs();
    app.exports.failed.retain(|f| jobs.iter().any(|j| j.id == f.id));
}

#[cfg(test)]
mod tests;
