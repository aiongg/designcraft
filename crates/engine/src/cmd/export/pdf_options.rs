//! The keys of `file.exportPdf` for the job around the writer: separate files, layers and what is
//! included, page size, protection and the last pass over the file.

use designcraft_pdf::{Changes, PdfOptions, Printing, SecuritySettings};

use super::include::{ExportLayers, Include, ShownGuides};
use super::pdf_rules::{self, PdfState};
use super::{EngineError, Result, Value, bad};

/// The longest custom suffix, in characters.
pub(super) const MAX_SUFFIX: usize = 40;

/// What an export does with a file that misses its standard (`onStandardFailure`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum OnStandardFailure {
    /// Write it, with a warning for each problem.
    #[default]
    Warn,
    /// Write nothing and fail.
    Cancel,
    /// Write nothing and answer with the problems: the window asks.
    Ask,
}

/// The job options of one export.
#[derive(Clone, Debug)]
pub(crate) struct PdfJob {
    pub on_failure: OnStandardFailure,
    /// The file name pattern of Create Separate PDF Files (see [`super::file_names`]); `None`
    /// writes one file.
    pub separate: Option<String>,
    /// The files that are there it may replace; `None`: any. Separate files, whose names the caller may not know, replace
    /// none unless `overwrite` says so.
    pub overwrite: Option<Vec<std::path::PathBuf>>,
    pub dry_run: bool,
    pub include: Include,
    pub thumbnails: bool,
    pub fast_web_view: bool,
    pub security: SecuritySettings,
    /// A password was given with no text, and no other: the file is written open.
    pub empty_password: bool,
}

/// The boolean `key` of `p`; `default` when it is absent or null.
pub(super) fn flag(id: &str, p: &Value, key: &str, default: bool) -> Result<bool> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(bad(id, format!("`{key}` must be true or false"))),
    }
}

/// The text `key` of `p`; `None` when it is absent or null.
pub(super) fn text<'a>(id: &str, p: &'a Value, key: &str) -> Result<Option<&'a str>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(bad(id, format!("`{key}` must be text"))),
    }
}

/// The number `key` of `p`; `None` when it is absent or null.
pub(super) fn number(id: &str, p: &Value, key: &str) -> Result<Option<f64>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_f64().map(Some).ok_or_else(|| bad(id, format!("`{key}` must be a number"))),
    }
}

/// The choice `key` of `p` among `choices`; `None` when it is absent or null.
fn choice<T: Copy>(id: &str, p: &Value, key: &str, choices: &[(&str, T)]) -> Result<Option<T>> {
    let refuse = || bad(id, format!("`{key}` must be one of {}", choices.iter().map(|c| c.0).collect::<Vec<_>>().join(", ")));
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(v)) => choices.iter().find(|c| c.0 == v).map(|c| Some(c.1)).ok_or_else(refuse),
        Some(_) => Err(refuse()),
    }
}

impl PdfJob {
    /// The job options in `p`, refused as command `id`. Values only: what a standard or version rules
    /// out is [`apply`]'s to refuse.
    pub(crate) fn parse(id: &str, p: &Value) -> Result<Self> {
        crate::passwords::refuse_misplaced(id, p)?;
        let on_failure = choice(
            id,
            p,
            "onStandardFailure",
            &[("warn", OnStandardFailure::Warn), ("cancel", OnStandardFailure::Cancel), ("ask", OnStandardFailure::Ask)],
        )?;
        let pattern = suffix_pattern(id, p)?;
        // The value alone: `pdf_rules` refuses the option itself.
        flag(id, p, "simulateOverprint", false)?;
        let guides = guides(id, p)?;
        let security = security(id, p)?;
        let given = |key: &str| p.get("security").and_then(|s| s.get(key)).is_some_and(Value::is_string);
        let separate = flag(id, p, "separateFiles", false)?.then_some(pattern);
        Ok(Self {
            empty_password: !security.protected() && (given("openPassword") || given("permissionsPassword")),
            on_failure: on_failure.unwrap_or_default(),
            overwrite: super::jobs::overwrite_param(id, p, separate.is_some())?,
            separate,
            dry_run: flag(id, p, "dryRun", false)?,
            include: Include {
                export_layers: choice(id, p, "exportLayers", &ExportLayers::IDS)?.unwrap_or_default(),
                create_layers: flag(id, p, "createLayers", false)?,
                non_printing: flag(id, p, "includeNonPrinting", false)?,
                guides: guides.is_some(),
                shown: guides.unwrap_or_default(),
            },
            thumbnails: flag(id, p, "thumbnails", false)?,
            fast_web_view: flag(id, p, "fastWebView", false)?,
            security,
        })
    }

    /// What the file doesn't do although the options ask for it.
    pub(crate) fn warnings(&self) -> Vec<String> {
        let s = &self.security;
        let mut out = Vec::new();
        if self.empty_password {
            out.push("The password is empty: the file isn't protected.".to_owned());
        }
        if s.permissions_password.is_empty() && s.restricts() {
            out.push("Permissions need a password; none were applied.".to_owned());
        }
        if !s.protected() && !s.plaintext_metadata {
            out.push("The metadata is encrypted only in a file with a password.".to_owned());
        }
        out
    }
}

/// A flattened area is one picture, on one layer, of everything under it.
const FLATTENED_HIDDEN_LAYERS: &str = "`createLayers` with `exportLayers` all can't be flattened: hidden layers would show in the flattened areas";

/// Refuses hidden layers in the file, as [`apply`] does with a flattener preset, when one of the exported `pages` (`None`:
/// all) of `d` is on a spread with flattener settings of its own that the export follows.
pub(super) fn check_spread_flattening(id: &str, d: &designcraft_doc::Document, p: &Value, pages: Option<&[usize]>) -> Result<()> {
    if !PdfJob::parse(id, p)?.include.hides_layers() || super::settings::ignore_spread_overrides(id, p)? {
        return Ok(());
    }
    let flattened = |sp: &designcraft_doc::Spread| matches!(sp.flatten, Some(designcraft_doc::SpreadFlatten::Custom { .. }));
    let hit = match pages {
        Some(pages) => pages.iter().filter_map(|p| d.page_loc(*p)).any(|(si, _)| d.spreads.get(si).is_some_and(|sp| flattened(sp))),
        None => d.spreads.iter().any(|sp| flattened(sp)),
    };
    if hit {
        return Err(bad(
            id,
            format!("{FLATTENED_HIDDEN_LAYERS}; a spread of the range has flattener settings of its own (`ignoreSpreadOverrides` leaves them out)"),
        ));
    }
    Ok(())
}

/// Reads the writer's own new options in `p` into `opts`, and refuses what its standard, version and
/// colour conversion rule out. `opts` holds the standard, version, tagging and Output settings.
pub(super) fn apply(id: &str, p: &Value, opts: &mut PdfOptions) -> Result<()> {
    let job = PdfJob::parse(id, p)?;
    opts.bookmarks = flag(id, p, "bookmarks", true)?;
    opts.hyperlinks = flag(id, p, "hyperlinks", true)?;
    flag(id, p, "includeHiddenSpreads", false)?;
    if let Some(v) = p.get("fontSubsetPercent").filter(|v| !v.is_null()) {
        opts.font_subset_percent =
            v.as_f64().filter(|v| (0.0..=100.0).contains(v)).ok_or_else(|| bad(id, "`fontSubsetPercent` must be a number from 0 to 100"))?;
    }
    if opts.standard.is_pdfx() {
        output_intent(id, &opts.output.output_intent)?;
    }
    opts.crop_oversized = choice(id, p, "oversized", &[("refuse", false), ("crop", true)])?.unwrap_or(false);
    let version = opts.version();
    let conversion = opts.output.conversion;
    let srgb = pdf_rules::srgb_output(conversion, &opts.output.destination);
    pdf_rules::check(id, p, &PdfState { standard: opts.standard, version, conversion, tagged: opts.tagged, srgb })?;
    // The `permissions` alias asks for the same.
    if opts.tagged && !job.security.screen_reader {
        return Err(bad(id, "Screen reader access can't be turned off for a tagged PDF."));
    }
    if job.include.hides_layers() && p.get("flatten").is_some_and(|f| !f.is_null() && *f != Value::Bool(false)) {
        return Err(bad(id, FLATTENED_HIDDEN_LAYERS));
    }
    if job.security.protected() {
        designcraft_pdf::check_security(&job.security, version).map_err(|e| bad(id, e.to_string()))?;
    }
    Ok(())
}

/// Refuses an output intent profile the colour settings don't know as a CMYK profile.
fn output_intent(id: &str, name: &str) -> Result<()> {
    use designcraft_color::cms::{ProfileKind, profiles};
    let name = name.trim();
    if name.is_empty() || name == designcraft_pdf::DOCUMENT_CMYK || profiles().iter().any(|p| p.kind == ProfileKind::Cmyk && p.name == name) {
        return Ok(());
    }
    Err(bad(id, format!("`output.outputIntent` `{name}` is not a CMYK profile the colour settings know (load it with color.loadProfile first)")))
}

/// Visible Guides and Grids: `true` draws what a new window shows, an object says which of them the
/// layout shows. `None` draws none.
fn guides(id: &str, p: &Value) -> Result<Option<ShownGuides>> {
    match p.get("guides") {
        None | Some(Value::Null | Value::Bool(false)) => Ok(None),
        Some(Value::Bool(true)) => Ok(Some(ShownGuides::default())),
        Some(v @ Value::Object(m)) => {
            const KEYS: [&str; 3] = ["guides", "baselineGrid", "documentGrid"];
            if let Some(k) = m.keys().find(|k| !KEYS.contains(&k.as_str())) {
                return Err(bad(id, format!("unknown `guides.{k}` (one of {})", KEYS.join(", "))));
            }
            let shown = ShownGuides {
                guides: flag(id, v, "guides", false)?,
                baseline_grid: flag(id, v, "baselineGrid", false)?,
                document_grid: flag(id, v, "documentGrid", false)?,
            };
            Ok(Some(shown))
        }
        Some(_) => Err(bad(id, "`guides` must be true, false or {guides, baselineGrid, documentGrid}")),
    }
}

/// The name pattern `fileSuffix` asks for: `pageNumber` (the default) puts `_` and the page after the
/// file name, any other text goes there instead of the `_`.
fn suffix_pattern(id: &str, p: &Value) -> Result<String> {
    let suffix = match p.get("fileSuffix") {
        None | Some(Value::Null) => "pageNumber",
        Some(Value::String(s)) => s.as_str(),
        Some(_) => return Err(bad(id, "`fileSuffix` must be pageNumber or text")),
    };
    if suffix == "pageNumber" {
        return Ok("_^P".to_owned());
    }
    if suffix.chars().count() > MAX_SUFFIX {
        return Err(bad(id, format!("`fileSuffix` can have up to {MAX_SUFFIX} characters")));
    }
    if suffix.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')) {
        return Err(bad(id, "`fileSuffix` can't have characters a file name can't: / \\ : * ? \" < > | or control characters"));
    }
    // A caret is the pattern's own sign: doubled, it is text.
    Ok(format!("{}^P", suffix.replace('^', "^^")))
}

/// The `security` object, and `permissions {screenReader, copyContent}`, which sets the same two
/// permissions. A refusal never quotes a value: it could be a password.
fn security(id: &str, p: &Value) -> Result<SecuritySettings> {
    let mut out = SecuritySettings::default();
    match p.get("security") {
        None | Some(Value::Null) => {}
        Some(v @ Value::Object(m)) => {
            const KEYS: [&str; 7] = ["openPassword", "permissionsPassword", "printing", "changes", "copy", "screenReader", "plaintextMetadata"];
            if let Some(k) = m.keys().find(|k| !KEYS.contains(&k.as_str())) {
                return Err(bad(id, format!("unknown `security.{k}` (one of {})", KEYS.join(", "))));
            }
            let password = |key: &str| match v.get(key) {
                None | Some(Value::Null) => Ok(String::new()),
                Some(Value::String(s)) => Ok(s.clone()),
                Some(_) => Err(bad(id, format!("`security.{key}` must be text"))),
            };
            out.open_password = password("openPassword")?;
            out.permissions_password = password("permissionsPassword")?;
            let prefixed = |e| match e {
                EngineError::BadParams { cmd, msg } => EngineError::BadParams { cmd, msg: msg.replacen('`', "`security.", 1) },
                e => e,
            };
            let printing = [("none", Printing::None), ("low", Printing::Low), ("high", Printing::High)];
            let changes = [
                ("none", Changes::None),
                ("pages", Changes::Pages),
                ("forms", Changes::Forms),
                ("comments", Changes::Comments),
                ("any", Changes::Any),
            ];
            out.printing = choice(id, v, "printing", &printing).map_err(prefixed)?.unwrap_or_default();
            out.changes = choice(id, v, "changes", &changes).map_err(prefixed)?.unwrap_or_default();
            out.copy = flag(id, v, "copy", true).map_err(prefixed)?;
            out.screen_reader = flag(id, v, "screenReader", true).map_err(prefixed)?;
            out.plaintext_metadata = flag(id, v, "plaintextMetadata", true).map_err(prefixed)?;
        }
        Some(_) => return Err(bad(id, "`security` must be an object")),
    }
    match p.get("permissions") {
        None | Some(Value::Null) => {}
        Some(v @ Value::Object(m)) => {
            if let Some(k) = m.keys().find(|k| !["screenReader", "copyContent"].contains(&k.as_str())) {
                return Err(bad(id, format!("unknown `permissions.{k}` (one of screenReader, copyContent)")));
            }
            for (key, name, value) in [("screenReader", "screenReader", &mut out.screen_reader), ("copyContent", "copy", &mut out.copy)] {
                if v.get(key).is_none_or(Value::is_null) {
                    continue;
                }
                let given = flag(id, v, key, true)?;
                let same = p.get("security").and_then(|s| s.get(name)).and_then(Value::as_bool);
                if same.is_some_and(|s| s != given) {
                    return Err(bad(id, format!("`permissions.{key}` and `security.{name}` are one permission: give one of them")));
                }
                *value = given;
            }
        }
        Some(_) => return Err(bad(id, "`permissions` must be an object")),
    }
    Ok(out)
}

/// Options of `file.exportPdf` for the file on disk: protection, several files, the answer to a missed standard and
/// what only a viewer shows. A preset used for printing goes without them.
pub(super) const NOT_PRINTED: [&str; 8] =
    ["security", "permissions", "separateFiles", "fileSuffix", "overwrite", "onStandardFailure", "thumbnails", "fastWebView"];

/// Refuses in the params `p` of command `id`, which prints the PDF, what makes no sense on paper or no printer can
/// open: an encrypted file above all. A key that is null or false asks for nothing. Of `thumbnails` only `true` is an
/// option of file.exportPdf.
pub(crate) fn refuse_for_print(id: &str, p: &Value) -> Result<()> {
    crate::passwords::refuse_misplaced(id, p)?;
    let asked = |key: &str, v: &Value| if key == "thumbnails" { *v == Value::Bool(true) } else { !v.is_null() && *v != Value::Bool(false) };
    match NOT_PRINTED.iter().find(|k| p.get(**k).is_some_and(|v| asked(k, v))) {
        Some(key) => Err(bad(id, format!("`{key}` is an option of file.exportPdf that printing doesn't take"))),
        None => Ok(()),
    }
}

/// Refuses the job options a command that writes its own file (`file.package`, `book.exportPdf`)
/// doesn't carry out.
pub(crate) fn refuse_file_export_only(id: &str, p: &Value) -> Result<()> {
    let job = PdfJob::parse(id, p)?;
    let asked =
        [("separateFiles", job.separate.is_some()), ("dryRun", job.dry_run), ("onStandardFailure", job.on_failure != OnStandardFailure::Warn)];
    match asked.iter().find(|a| a.1) {
        Some((key, _)) => Err(bad(id, format!("`{key}` is an option of file.exportPdf only"))),
        None => Ok(()),
    }
}
