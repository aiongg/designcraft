//! How an export leaves its options dialog: the dialog hands over the engine command and its
//! params, and this module asks for the file, asks before replacing one, runs the export and
//! reports what it wrote.
//!
//! A format's dialog never writes a file or starts a thread itself. Its OK calls
//! [`DesignApp::hand_over_export`].

use serde_json::{Value, json};

use crate::DesignApp;
use crate::app::file_dialogs::{Bound, with_path};
use crate::dialogs::Dialog;

/// The field of an options dialog that holds the file chosen in the Export dialog. A dialog
/// opened any other way has none, and its export asks for the file.
pub(crate) const EXPORT_PATH: &str = "exportPath";

/// The files an export with these params (their `path` included) writes.
pub(crate) type FilesOf = fn(&DesignApp, &Value) -> Vec<String>;

/// An export as an options dialog hands it over. Its params and dialog may hold passwords, so it
/// has no `Debug` and is dropped once the export has ended.
#[derive(Clone)]
pub(crate) struct ExportRequest {
    /// The engine command that writes the files (`file.exportPdf`).
    pub command: &'static str,
    /// Its params, without `path` and `background`.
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
            Some(path) => self.replace_then_export(request, path, false),
            None => {
                // A title given to the export names its file.
                let title = request.params["title"].as_str().filter(|title| !title.is_empty()).map(|title| format!("{title}.{}", request.extension));
                let name = title.or_else(|| self.export_file_name(request.extension)).ok_or("no document")?;
                self.ask_save(&name, Bound::Document, move |app, path| app.replace_then_export(request, path, true))
            }
        }
    }

    /// `asked`: a save dialog named `path`, and has asked about replacing it.
    fn replace_then_export(&mut self, request: ExportRequest, path: String, asked: bool) -> Result<Value, String> {
        let document = self.session.active().ok_or("no document")?.uid;
        let params = with_path(&request.params, "path", path.clone());
        let mut files = request.files.map_or_else(|| vec![path.clone()], |files| files(self, &params));
        if asked {
            files.retain(|file| *file != path);
        }
        self.ask_replace_files(Bound::Document, &files, move |app, _| app.start_export(request, path, document))
    }

    /// Exports document `document` (its uid) as it is now to `path`. Nothing is asked.
    pub(crate) fn start_export(&mut self, request: ExportRequest, path: String, document: u64) -> Result<Value, String> {
        let end = if self.session.active().is_some_and(|st| st.uid == document) {
            match self.run(request.command, with_path(&request.params, "path", path.clone())) {
                Ok(result) if result["needsDecision"] == true => ExportEnd::NeedsDecision(result),
                Ok(result) => ExportEnd::Written(result),
                Err(e) => ExportEnd::Failed(e),
            }
        } else {
            ExportEnd::Failed(crate::i18n::tr(&self.ui.language, "The document is no longer open").to_string())
        };
        self.end_export(ExportDone { request, path, document, end })
    }

    /// Reports how an export ended, then runs its `done`.
    fn end_export(&mut self, ended: ExportDone) -> Result<Value, String> {
        let answer = match &ended.end {
            ExportEnd::Written(result) => {
                let file = std::path::Path::new(&ended.path).file_name().map_or_else(|| ended.path.clone(), |n| n.to_string_lossy().into_owned());
                self.show_warnings("Export Warnings", &file, result);
                Ok(result.clone())
            }
            ExportEnd::NeedsDecision(result) => Ok(result.clone()),
            ExportEnd::Failed(e) => {
                // Only over the document it was opened for.
                let shown = self.session.active().is_some_and(|st| st.uid == ended.document);
                if let Some(mut dialog) = ended.request.dialog.clone().filter(|_| shown) {
                    dialog.fields.insert("status".into(), json!(e));
                    dialog.announce_status = true;
                    self.ui.dialog = Some(dialog);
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

    /// The file name an export of the active document proposes: the document's name, or with Use
    /// Document Name as Output Filename off the name its last export was given.
    pub(crate) fn export_file_name(&self, extension: &str) -> Option<String> {
        let title = &self.session.active()?.doc.title;
        let given = (!self.ui.export_use_doc_name).then(|| self.pdf_export_name()).flatten();
        let stem =
            given.and_then(|name| std::path::Path::new(name).file_stem()).map_or_else(|| title.clone(), |stem| stem.to_string_lossy().into_owned());
        Some(format!("{stem}.{extension}"))
    }
}
