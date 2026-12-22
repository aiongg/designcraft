//! The parameters `file.package`, `book.package` and `package.inventory` share.

use serde_json::{Map, Value};

use crate::Result;
use crate::cmd::bad;

/// The lines the Printing Instructions dialog asks for, as `instructions` takes them, with their
/// label in the report. The file name is apart: `filename`.
pub(in crate::cmd) const INSTRUCTIONS: [(&str, &str); 8] = [
    ("contact", "Contact"),
    ("company", "Company"),
    ("address", "Address"),
    ("phone", "Phone"),
    ("fax", "Fax"),
    ("email", "Email"),
    ("projectDetails", "Project Details"),
    ("instructions", "Instructions"),
];

/// What goes into a package.
#[derive(Clone, Copy, Debug)]
pub(in crate::cmd) struct Contents {
    pub(in crate::cmd) copy_fonts: bool,
    pub(in crate::cmd) copy_links: bool,
    /// Only with `copy_links`.
    pub(in crate::cmd) update_links: bool,
    pub(in crate::cmd) include_hidden: bool,
}

impl Contents {
    pub(in crate::cmd) fn read(cmd: &str, p: &Value) -> Result<Self> {
        let copy_links = flag(cmd, p, "copyLinks", true)?;
        Ok(Contents {
            copy_fonts: flag(cmd, p, "copyFonts", true)?,
            copy_links,
            update_links: flag(cmd, p, "updateLinks", true)? && copy_links,
            include_hidden: flag(cmd, p, "includeHidden", true)?,
        })
    }
}

#[derive(Clone, Debug)]
pub(in crate::cmd) struct Options {
    pub(in crate::cmd) contents: Contents,
    pub(in crate::cmd) idml: bool,
    /// The options of `file.exportPdf` as given; `None`: no PDF.
    pub(in crate::cmd) pdf: Option<Value>,
    pub(in crate::cmd) document_hyphenation: bool,
    /// (label, text) of what was filled in.
    pub(in crate::cmd) instructions: Vec<(&'static str, String)>,
    pub(in crate::cmd) report_name: String,
    pub(in crate::cmd) overwrite: bool,
    pub(in crate::cmd) folder: Option<String>,
    /// What the report says for when it was made.
    pub(in crate::cmd) created: Option<String>,
}

/// The bool parameter `key`, `default` when it is left out.
fn flag(cmd: &str, p: &Value, key: &str, default: bool) -> Result<bool> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        Some(v) => Err(bad(cmd, format!("`{key}` is true or false, not {v}"))),
    }
}

/// The text parameter `key`.
fn text(cmd: &str, p: &Value, key: &str) -> Result<Option<String>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(v) => Err(bad(cmd, format!("`{key}` is a text, not {v}"))),
    }
}

/// `instructions`: one text, or the fields of the dialog, and the file name among them.
fn instructions(cmd: &str, p: &Value) -> Result<(Vec<(&'static str, String)>, Option<String>)> {
    let filled = |s: &String| !s.trim().is_empty();
    let fields: &Map<String, Value> = match p.get("instructions") {
        None | Some(Value::Null) => return Ok((Vec::new(), None)),
        Some(Value::String(s)) => return Ok((Some(("Instructions", s.clone())).filter(|(_, s)| filled(s)).into_iter().collect(), None)),
        Some(Value::Object(fields)) => fields,
        Some(v) => return Err(bad(cmd, format!("`instructions` is a text or an object of texts, not {v}"))),
    };
    if let Some(unknown) = fields.keys().find(|k| *k != "filename" && !INSTRUCTIONS.iter().any(|(key, _)| key == k)) {
        let known: Vec<&str> = INSTRUCTIONS.iter().map(|(key, _)| *key).collect();
        return Err(bad(cmd, format!("`instructions` has no `{unknown}`; it takes filename, {}", known.join(", "))));
    }
    let given = p.get("instructions").unwrap_or(&Value::Null);
    let mut out = Vec::new();
    for (key, label) in INSTRUCTIONS {
        out.extend(text(cmd, given, key)?.filter(filled).map(|text| (label, text)));
    }
    Ok((out, text(cmd, given, "filename")?.filter(filled)))
}

impl Options {
    pub(in crate::cmd) fn read(cmd: &str, p: &Value) -> Result<Self> {
        let pdf = match p.get("pdf") {
            None | Some(Value::Null | Value::Bool(false)) => None,
            Some(Value::Bool(true)) => Some(Value::Object(Map::new())),
            Some(o @ Value::Object(fields)) => {
                if fields.get("preflight").is_some_and(|v| !v.is_null()) {
                    return Err(bad(cmd, "`preflight` goes beside `pdf`, not in it: it is about the whole package"));
                }
                Some(o.clone())
            }
            // Its value may hold a password.
            Some(_) => return Err(bad(cmd, "`pdf` is true, false or PDF export options")),
        };
        let (instructions, filename) = instructions(cmd, p)?;
        let report_name = text(cmd, p, "reportName")?.or(filename).unwrap_or_default();
        Ok(Options {
            contents: Contents::read(cmd, p)?,
            idml: flag(cmd, p, "idml", true)?,
            pdf,
            document_hyphenation: flag(cmd, p, "documentHyphenationOnly", false)?,
            instructions,
            report_name: super::names::report_name(&report_name),
            overwrite: flag(cmd, p, "overwrite", false)?,
            folder: text(cmd, p, "folderName")?,
            created: text(cmd, p, "created")?,
        })
    }
}
