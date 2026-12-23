//! Print presets: `file.print`'s settings under a name, kept by `preset.*` as the kind `print` and used with the
//! parameter `preset`.
//!
//! A preset holds the keys a document stores for print jobs, and the printer with the paper of its own. An option this build doesn't
//! know, or refuses, stays in the preset: reading one refuses only what is chosen per job. A job leaves an unknown option
//! out and names it, and is refused for a value the command can't use.

use designcraft_doc::OutputKind;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::color::ColorMode;
use super::graphics::SendData;
use super::groups::check_print_parts;
use super::summary;
use crate::cmd::export::{self, PER_JOB_KEYS, PRINT_KEYS, QUEUE_KEYS, Unknown, options_for, pdf_preset, pdf_presets};
use crate::cmd::{bad, str_param};
use crate::presets::{self, PresetKind, Source};
use crate::{EngineError, Result, Session};

/// The name Print Booklet gives the settings stored with the document, which no preset takes.
pub const DOCUMENT_SETTINGS: &str = "Current Document Settings";
/// The preset every option of which is at its default, until a user preset takes the name.
pub const DEFAULT_PRESET: &str = "[Default]";

const ID: &str = "print";

/// The settings of a print preset, by the key of their `file.print` parameter.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PrintOutput(pub Map<String, Value>);

impl PresetKind for PrintOutput {
    const ID: &'static str = ID;
    const LABEL: &'static str = "Print Presets";
    const MAX_USER: usize = 100;
    const BUILTIN_OVERRIDE: bool = true;
    const IMPORTED_WORD: &'static str = "(imported)";

    fn builtins() -> Vec<(String, Self)> {
        vec![(DEFAULT_PRESET.to_owned(), Self::default())]
    }

    fn check(&mut self) -> std::result::Result<(), String> {
        let per_job = |key: &str| PER_JOB_KEYS.contains(&key) && !QUEUE_KEYS.contains(&key);
        if let Some(key) = self.0.keys().find(|key| per_job(key)) {
            return Err(format!("`{key}` is chosen per job and isn't stored"));
        }
        if let Value::Object(settings) = export::without_nulls(&Value::Object(std::mem::take(&mut self.0))) {
            self.0 = settings;
        }
        Ok(())
    }

    fn check_name(name: &str) -> std::result::Result<(), String> {
        if pdf_preset(name).is_some() {
            return Err(format!("`{name}` is a PDF preset name"));
        }
        if name.eq_ignore_ascii_case(DOCUMENT_SETTINGS) {
            return Err(format!("`{name}` stands for the settings stored with the document"));
        }
        Ok(())
    }

    fn check_saved(&self, s: &Session) -> std::result::Result<(), String> {
        let (printer, settings) = export::split_printer(self.0.clone());
        export::check_printer("preset.save", &printer).map_err(message)?;
        let settings = export::from_params(s, OutputKind::Print, "preset.save", &Value::Object(settings), Unknown::Refuse).map_err(message)?;
        // Each is one that `file.print` takes; it must take them together too.
        check_print_parts(&Value::Object(settings.0)).map_err(message)
    }

    fn summary(&self) -> Vec<(&'static str, String)> {
        if self.0.is_empty() {
            return vec![("Options", "All options at their defaults".to_owned())];
        }
        let settings = Value::Object(self.0.clone());
        let has = |key: &str| self.0.contains_key(key);
        let mut lines = Vec::new();
        if let Some(printer) = settings["printer"].as_str() {
            lines.push(("Printer", printer.to_owned()));
        }
        if let Some(copies) = settings["copies"].as_f64() {
            lines.push(("Copies", if copies == 1.0 { "1 copy".to_owned() } else { format!("{copies} copies") }));
        }
        if has("marks")
            && let Ok(opts) = options_for("file.print", &json!({"marks": settings["marks"]}), 1)
        {
            let marks = summary::mark_names(&opts);
            lines.push(("Marks", if marks.is_empty() { "No marks".to_owned() } else { marks.join(", ") }));
        }
        if (has("colorMode") || has("grayscale"))
            && let Ok(mode) = ColorMode::resolve("file.print", &settings)
        {
            lines.push(("Color", summary::color_name(mode).to_owned()));
        }
        if has("sendData")
            && let Ok(send) = SendData::parse("file.print", &settings)
        {
            lines.push(("Send Data", send.label().to_owned()));
        }
        lines.push(("Options", if self.0.len() == 1 { "1 option".to_owned() } else { format!("{} options", self.0.len()) }));
        lines
    }
}

/// The message of a refusal without the command that gave it.
fn message(e: EngineError) -> String {
    match e {
        EngineError::BadParams { msg, .. } => msg,
        e => e.to_string(),
    }
}

/// A print preset a job names.
#[derive(Clone, Debug)]
pub(crate) struct Named {
    /// Its name as it is stored.
    pub(crate) name: String,
    source: Source,
    /// The options a job can have.
    pub(crate) settings: Map<String, Value>,
    /// The keys this build doesn't know, which the job leaves out.
    ignored: Vec<String>,
}

impl Named {
    /// The user preset `name`, else the built-in one.
    fn find(s: &Session, name: &str) -> Option<Self> {
        let found = presets::kind(ID)?.get(s, "file.print", name, None).ok()?;
        let Some(Value::Object(mut settings)) = found.settings else { return None };
        let ignored: Vec<String> = unknown_options(&settings).cloned().collect();
        settings.retain(|key, _| !ignored.contains(key));
        Some(Self { name: found.name, source: found.source, settings, ignored })
    }

    /// The preset `name` for command `id`, or a refusal that lists what `preset` takes.
    pub(crate) fn get(s: &Session, id: &str, name: &str) -> Result<Self> {
        Self::find(s, name).ok_or_else(|| {
            let print: Vec<String> = preset_names(s);
            let pdf: Vec<&str> = pdf_presets().into_iter().map(|(name, _)| name).collect();
            bad(id, format!("unknown print preset `{}` (print presets: {}; PDF presets: {})", name.trim(), print.join(", "), pdf.join(", ")))
        })
    }

    /// The print preset the parameters `given` name; `None` without one, and for a built-in PDF preset.
    pub(crate) fn of(s: &Session, given: &Value) -> Option<Self> {
        str_param(given, "preset").filter(|name| pdf_preset(name).is_none()).and_then(|name| Self::find(s, name))
    }

    /// The preset as the result of a job names it.
    pub(super) fn report(&self) -> Value {
        json!({"name": self.name, "source": self.source, "ignored": self.ignored})
    }

    /// One warning for each option the job left out.
    pub(crate) fn warnings(&self) -> impl Iterator<Item = String> + '_ {
        self.ignored.iter().map(|key| unknown_warning(key))
    }

    /// Puts [`Self::report`] and [`Self::warnings`] into the result `out` of a command.
    pub(super) fn tell(&self, out: &mut Value) {
        out["preset"] = self.report();
        let mut warnings: Vec<Value> = self.warnings().map(Value::from).collect();
        if let Some(list) = out["warnings"].as_array_mut() {
            list.append(&mut warnings);
        }
    }
}

/// The options of a preset's `settings` that this build doesn't know.
fn unknown_options(settings: &Map<String, Value>) -> impl Iterator<Item = &String> {
    settings.keys().filter(|key| !PRINT_KEYS.contains(&key.as_str()) && !QUEUE_KEYS.contains(&key.as_str()))
}

fn unknown_warning(key: &str) -> String {
    format!("preset option `{key}` isn't available in this version")
}

/// What a job that names a preset with these `settings` warns of: one text for each option this build doesn't know.
pub fn unknown_option_warnings(settings: &Map<String, Value>) -> Vec<String> {
    unknown_options(settings).map(|key| unknown_warning(key)).collect()
}

/// The names of the print presets in the order menus list them: the default one, then the user's sorted ignoring case.
pub fn preset_names(s: &Session) -> Vec<String> {
    let listed = presets::names::<PrintOutput>(s);
    let users = listed.into_iter().filter(|preset| preset.source == Source::User && !preset.name.eq_ignore_ascii_case(DEFAULT_PRESET));
    std::iter::once(DEFAULT_PRESET.to_owned()).chain(users.map(|preset| preset.name)).collect()
}
