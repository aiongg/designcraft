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

/// An export as an options dialog hands it over.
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
}

impl DesignApp {
    /// Runs the export `request` describes. The file is the one the Export dialog chose
    /// ([`EXPORT_PATH`]) or, without one, the answer of a save dialog. Files the user has not been
    /// asked about are replaced only after a question. Cancel at any point writes nothing.
    #[track_caller]
    pub(crate) fn hand_over_export(&mut self, request: ExportRequest) -> Result<Value, String> {
        let chosen = request.dialog.as_ref().and_then(|d| d.fields.get(EXPORT_PATH)).and_then(Value::as_str).filter(|p| !p.is_empty());
        match chosen.map(str::to_owned) {
            Some(path) => self.replace_then_export(request, &path, false),
            None => {
                let name = self.export_file_name(request.extension).ok_or("no document")?;
                self.ask_save(&name, Bound::Document, move |app, path| app.replace_then_export(request, &path, true))
            }
        }
    }

    /// `asked`: a save dialog named `path`, and has asked about replacing it.
    fn replace_then_export(&mut self, request: ExportRequest, path: &str, asked: bool) -> Result<Value, String> {
        let params = with_path(&request.params, "path", path.to_owned());
        let mut files = request.files.map_or_else(|| vec![path.to_owned()], |files| files(self, &params));
        if asked {
            files.retain(|file| file != path);
        }
        self.ask_replace_files(Bound::Document, &files, move |app, _| app.start_export(request.command, params, request.dialog))
    }

    /// Runs the engine export `command` with `params`, which hold the `path`. Nothing is asked.
    pub(crate) fn start_export(&mut self, command: &'static str, params: Value, dialog: Option<Dialog>) -> Result<Value, String> {
        let result = self.run(command, params);
        if let (Err(e), Some(mut dialog)) = (&result, dialog) {
            dialog.fields.insert("status".into(), json!(e));
            dialog.announce_status = true;
            self.ui.dialog = Some(dialog);
        }
        result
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
