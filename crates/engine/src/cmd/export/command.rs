//! `file.export`: every export format through one command, and the list File › Export shows.

use serde_json::{Map, Value, json};

use super::{bad, str_param};
use crate::cmd::find_command;
use crate::{Result, Session};

/// A format of File › Export.
#[derive(Debug)]
pub struct ExportFormat {
    pub id: &'static str,
    pub label: &'static str,
    /// Without dots, the usual one first. Empty: the export is a folder.
    pub extensions: &'static [&'static str],
    /// The command that writes it.
    pub command: &'static str,
    /// Params of `command` that make it this format, unless the caller gives them.
    params: &'static [(&'static str, Param)],
    /// The export can be limited to some pages.
    pub paged: bool,
    /// Written at once, so the interface doesn't make a background job of it.
    pub quick: bool,
}

#[derive(Debug)]
enum Param {
    Bool(bool),
    Text(&'static str),
}

impl ExportFormat {
    pub fn is_pdf(&self) -> bool {
        self.command == "file.exportPdf"
    }

    /// Why the format can't be exported now.
    pub fn unavailable(&self, s: &Session) -> Option<&'static str> {
        if s.active().is_none() {
            return Some("Open a document");
        }
        let ready = find_command(self.command).is_some_and(|c| (c.enabled)(s).is_ok());
        (!ready).then_some(if self.id == "text" { "Select a text frame or put the caret in a story" } else { "Not available for this document" })
    }

    /// The command's params: `options` over this format's own.
    pub fn params(&self, options: Map<String, Value>) -> Map<String, Value> {
        let mut all: Map<String, Value> = self
            .params
            .iter()
            .map(|(k, v)| {
                let v = match v {
                    Param::Bool(b) => json!(b),
                    Param::Text(t) => json!(t),
                };
                ((*k).to_owned(), v)
            })
            .collect();
        all.extend(options);
        all
    }

    /// Whether `path` has an extension that belongs to another kind of file.
    fn misnamed(&self, path: &str) -> bool {
        let extension = std::path::Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase());
        !self.extensions.is_empty() && extension.is_some_and(|e| !self.extensions.contains(&e.as_str()))
    }
}

/// An interactive PDF as File › Export makes it.
const INTERACTIVE: &[(&str, Param)] = &[
    ("pageLayout", Param::Text("single")),
    ("view", Param::Text("fitPage")),
    ("bookmarksPanel", Param::Bool(true)),
    ("media", Param::Bool(true)),
    ("flatten", Param::Bool(false)),
];

const fn format(id: &'static str, label: &'static str, extensions: &'static [&'static str], command: &'static str) -> ExportFormat {
    ExportFormat { id, label, extensions, command, params: &[], paged: false, quick: false }
}

/// In the order the Export dialog lists them.
static FORMATS: &[ExportFormat] = &[
    ExportFormat { paged: true, ..format("pdf", "PDF (Print)", &["pdf"], "file.exportPdf") },
    ExportFormat { paged: true, params: INTERACTIVE, ..format("pdfInteractive", "PDF (Interactive)", &["pdf"], "file.exportPdf") },
    format("epub", "EPUB (Reflowable)", &["epub"], "file.exportEpub"),
    format("epubFixed", "EPUB (Fixed Layout)", &["epub"], "file.exportFixedEpub"),
    format("html5", "HTML5 Package", &[], "file.exportHtml5"),
    ExportFormat { quick: true, ..format("html", "HTML (single page)", &["html", "htm"], "file.exportHtml") },
    ExportFormat { paged: true, ..format("jpeg", "JPEG", &["jpg", "jpeg"], "file.exportJpeg") },
    ExportFormat { paged: true, ..format("png", "PNG", &["png"], "file.exportPng") },
    ExportFormat { paged: true, ..format("tiff", "TIFF", &["tif", "tiff"], "file.exportTiff") },
    format("idml", "IDML", &["idml"], "file.exportIdml"),
    ExportFormat { quick: true, ..format("text", "Text", &["txt", "rtf", "docx", "tag"], "file.exportText") },
    ExportFormat { paged: true, ..format("pptx", "Presentation (PPTX)", &["pptx"], "file.exportPptx") },
    ExportFormat { quick: true, ..format("xml", "XML", &["xml"], "file.exportXml") },
];

/// The formats this build can write.
pub fn export_formats() -> impl Iterator<Item = &'static ExportFormat> {
    FORMATS.iter().filter(|f| find_command(f.command).is_some())
}

pub(super) fn by_id(id: &str) -> Option<&'static ExportFormat> {
    export_formats().find(|f| f.id == id)
}

/// The format the export command `id` writes with `params`.
pub(super) fn by_command(id: &str, params: &Value) -> Option<&'static ExportFormat> {
    if id == "file.exportPdf" && params["media"] == true {
        return by_id("pdfInteractive");
    }
    FORMATS.iter().find(|f| f.command == id)
}

pub(super) fn export_cmd(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "file.export";
    let id = str_param(p, "format").unwrap_or_default();
    let format = by_id(id).ok_or_else(|| {
        let ids: Vec<&str> = export_formats().map(|f| f.id).collect();
        bad(ID, format!("unknown format {id:?}; formats are {}", ids.join(", ")))
    })?;
    let options = match p.get("options") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(o)) => o.clone(),
        Some(_) => return Err(bad(ID, format!("`options`: the params of {}", format.command))),
    };
    if let Some(key) = ["path", "background", "overwrite"].into_iter().find(|k| options.contains_key(*k)) {
        return Err(bad(ID, format!("give `{key}` beside `options`")));
    }
    let mut params = format.params(options);
    if let Some(path) = str_param(p, "path") {
        if format.misnamed(path) {
            return Err(bad(ID, format!("{path}: a file of {} ends in .{}", format.label, format.extensions.join(" or ."))));
        }
        params.insert("path".into(), json!(path));
    }
    if p.get("background").and_then(Value::as_bool) == Some(true) {
        params.insert("background".into(), json!(true));
    }
    if let Some(files) = p.get("overwrite") {
        params.insert("overwrite".into(), files.clone());
    }
    // The callers check the keys of `file.export`, not of the command its options are for.
    let params = Value::Object(params);
    crate::check_params(format.command, &params)?;
    s.execute(format.command, &params)
}

pub(super) fn formats_cmd(s: &mut Session, _: &Value) -> Result<Value> {
    let formats: Vec<Value> = export_formats()
        .map(|f| {
            let reason = f.unavailable(s);
            let mut v = json!({"id": f.id, "label": f.label, "extension": f.extensions.first(), "command": f.command, "enabled": reason.is_none()});
            if let Some(reason) = reason {
                v["reason"] = json!(reason);
            }
            v
        })
        .collect();
    Ok(json!({"formats": formats}))
}
