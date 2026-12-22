//! Output settings in stored form ([`OutputParams`]): the keys of `file.exportPdf`'s and
//! `file.print`'s parameters that a document or preset keeps, and [`effective_params`], the one
//! step that turns `pageNumbering`, `preset` and `useDocumentSettings` into the parameters a
//! command runs with.
//!
//! The stored form is the parameter model itself: what [`options_for`](super::pdf::options_for)
//! accepts for a stored key is valid here. An option added to the model adds its key to the list
//! of each kind that keeps it.

use designcraft_doc::page_range::{PageNumbering, resolve_page_range};
use designcraft_doc::{Document, FlattenerSettings, OutputKind, OutputParams};
use designcraft_pdf::{CompressionSettings, ImageCompression, MonoCompression, OutputSettings};
use serde_json::{Map, Value};

use super::marks_bleed::MARK_MEMBERS;
use super::pdf::{PRINTS_OTHERWISE, check_export_options, check_pdf_options, exported_part, members_of, without_nulls};
use super::presets::{DESCRIPTION, find, not_available, pdf_preset, unknown_preset};
use super::{EngineError, Result, Session, bad};
use crate::cmd::book::unmergeable;
use crate::cmd::output_scope;
use crate::cmd::print::presets::Named;
use crate::cmd::print::{color, paper, separation};
use crate::presets::Source;

/// The `file.exportPdf` keys a document or preset keeps.
pub const PDF_KEYS: &[&str] = &[
    "spreads",
    "bleed",
    "slug",
    "marks",
    "standard",
    "compatibility",
    "compressImages",
    "compression",
    "output",
    "allSpotsToProcess",
    "simulateOverprint",
    "flatten",
    "ignoreSpreadOverrides",
    "spotOverlapsToProcess",
    "tagged",
    "media",
    "fullScreen",
    "bookmarksPanel",
    "pageLayout",
    "view",
    "thumbnails",
    "fastWebView",
    "createLayers",
    "layers",
    "bookmarks",
    "hyperlinks",
    "guides",
    "includeNonPrinting",
    "includeHiddenSpreads",
    "fontSubsetPercent",
];

/// The `file.print` keys a document or preset keeps: the PDF keys that print (no interactive
/// view options or media) and the job's own.
pub const PRINT_KEYS: &[&str] = &[
    "spreads",
    "bleed",
    "slug",
    "marks",
    "standard",
    "compatibility",
    "compressImages",
    "compression",
    "output",
    "allSpotsToProcess",
    "flatten",
    "ignoreSpreadOverrides",
    "spotOverlapsToProcess",
    "tagged",
    "copies",
    "collate",
    "duplex",
    "scaling",
    "colorMode",
    "textAsBlack",
    "colorManagement",
    "proofResolution",
    "grayscale",
    "sequence",
    "reverseOrder",
    "sendData",
    "outputResolution",
    "fonts",
    "asBitmap",
    "bitmapResolution",
    "pagesPerJob",
    "layers",
    "includeNonPrinting",
    "printBlankPages",
    "guides",
    "inks",
    "flip",
    "negative",
    "plateResolution",
    "dotShape",
    "separationsOutput",
    "trapping",
    "simulateOverprint",
    "paper",
    "orientation",
    "position",
    "scale",
    "tile",
    "thumbnails",
];

/// Keys chosen for one job or one machine, never stored. `media` is `file.print`'s paper key;
/// `file.exportPdf`'s interactive-media flag of the same name is in [`PDF_KEYS`].
pub(crate) const PER_JOB_KEYS: &[&str] = &[
    "path",
    "parentPages",
    "separateSizes",
    "passThrough",
    "tileZeroPoint",
    "paperSize",
    "imageable",
    "placedInks",
    "pages",
    "pageNumbering",
    "layouts",
    "separateJobs",
    "dryRun",
    "title",
    "author",
    "created",
    "advanceSeconds",
    "printer",
    "media",
    "driverOptions",
    "preset",
    "useDocumentSettings",
    "separateFiles",
    "fileSuffix",
    "overwrite",
    "oversized",
    "onStandardFailure",
    "security",
    "permissions",
    "preflight",
];

/// Whether `key` is chosen for one job of `kind`, so nothing stores it.
pub(super) fn per_job(kind: OutputKind, key: &str) -> bool {
    PER_JOB_KEYS.contains(&key) && !keys(kind).contains(&key)
}

/// The keys of `file.print` a document or preset keeps ([`PRINT_KEYS`]): what a dialog or a preset store takes of a job's
/// parameters.
pub fn print_stored_keys() -> &'static [&'static str] {
    PRINT_KEYS
}

/// `value` of the stored `file.print` setting `key` without the members this build doesn't know, at any depth: those of a
/// later version, for which the command refuses the setting. A value without members is returned as it is.
pub fn known_print_members(key: &str, value: &Value) -> Value {
    fn keep(value: Option<&mut Value>, known: impl Fn(&str) -> bool) {
        if let Some(Value::Object(members)) = value {
            members.retain(|member, _| known(member));
        }
    }
    fn one_of(known: &'static [&'static str]) -> impl Fn(&str) -> bool {
        move |member| known.contains(&member)
    }
    let mut out = value.clone();
    match key {
        "marks" => keep(Some(&mut out), one_of(&MARK_MEMBERS)),
        "flatten" => keep(Some(&mut out), |member| members_of::<FlattenerSettings>().contains_key(member)),
        "output" => keep(Some(&mut out), |member| member == "profiles" || members_of::<OutputSettings>().contains_key(member)),
        "compression" => {
            keep(Some(&mut out), |member| member == "cropToFrames" || members_of::<CompressionSettings>().contains_key(member));
            for class in ["color", "gray"] {
                keep(out.get_mut(class), |member| members_of::<ImageCompression>().contains_key(member));
            }
            keep(out.get_mut("mono"), |member| members_of::<MonoCompression>().contains_key(member));
        }
        "guides" => keep(Some(&mut out), one_of(&output_scope::GUIDE_MEMBERS)),
        "colorManagement" => {
            keep(Some(&mut out), one_of(&color::MANAGEMENT_MEMBERS));
            keep(out.get_mut("proof"), one_of(&crate::cmd::PROOF_KEYS));
        }
        "inks" => out.as_array_mut().into_iter().flatten().for_each(|entry| keep(Some(entry), one_of(&separation::INK_MEMBERS))),
        "paper" => keep(Some(&mut out), one_of(&paper::PAPER_MEMBERS)),
        "scale" => keep(Some(&mut out), one_of(&paper::SCALE_MEMBERS)),
        "tile" => keep(Some(&mut out), one_of(&paper::TILE_MEMBERS)),
        "thumbnails" => keep(Some(&mut out), one_of(&paper::THUMBNAIL_MEMBERS)),
        _ => {}
    }
    out
}

/// The keys `kind` keeps.
pub fn keys(kind: OutputKind) -> &'static [&'static str] {
    match kind {
        OutputKind::PdfExport => PDF_KEYS,
        OutputKind::Print => PRINT_KEYS,
    }
}

/// `ignoreSpreadOverrides` of command `id`: whether the spreads' own flattening
/// ([`Spread::flatten`](designcraft_doc::Spread::flatten)) gives way to `flatten`. Off when left out.
pub(crate) fn ignore_spread_overrides(id: &str, p: &Value) -> Result<bool> {
    match p.get("ignoreSpreadOverrides") {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(on)) => Ok(*on),
        Some(_) => Err(bad(id, "`ignoreSpreadOverrides`: true or false")),
    }
}

/// What [`from_params`] does with a key that is neither stored nor chosen per job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unknown {
    /// Drop it: a preset written by a later version keeps the settings this one knows.
    Keep,
    /// Refuse the settings.
    Refuse,
}

/// `v` as the stored settings of `kind`, refused as command `id`: an object of `kind`'s keys
/// (null members dropped at any depth), each value one the command accepts; the flattener presets
/// it names are `s`'s. Values are kept as given, so the stored form runs exactly as the parameters
/// did. A per-job key is refused; any other key `kind` doesn't keep is refused or left out, as
/// `unknown` says.
pub fn from_params(s: &Session, kind: OutputKind, id: &str, v: &Value, unknown: Unknown) -> Result<OutputParams> {
    let Value::Object(mut m) = without_nulls(v) else { return Err(bad(id, "settings must be an object")) };
    let allowed = keys(kind);
    let mut dropped = Vec::new();
    for k in m.keys() {
        if allowed.contains(&k.as_str()) {
            continue;
        }
        if per_job(kind, k) {
            return Err(bad(id, format!("`{k}` is chosen per job and isn't stored")));
        }
        if unknown == Unknown::Keep {
            dropped.push(k.clone());
            continue;
        }
        if let Some(why) = output_scope::misnamed(k, allowed) {
            return Err(bad(id, why));
        }
        return Err(bad(id, format!("unknown setting `{k}` for {} (one of {})", kind.id(), allowed.join(", "))));
    }
    for k in dropped {
        m.remove(&k);
    }
    let mut obj = Value::Object(m.clone());
    if kind == OutputKind::Print {
        obj = crate::cmd::print::color::ColorPlan::parse(id, &obj)?.apply(&obj);
    }
    if kind == OutputKind::PdfExport {
        check_export_options(s, id, &obj, 1)?;
    } else {
        check_pdf_options(s, id, &exported_part(&obj), 1)?;
        output_scope::scope(id, &obj)?;
        output_scope::printed_guides(id, &obj)?;
        crate::cmd::print::graphics::Fonts::parse(id, &obj)?;
        let spreads = obj.get("spreads").and_then(Value::as_bool).unwrap_or(false);
        crate::cmd::print::PageOrder::parse(id, &obj, spreads)?;
        crate::cmd::print::bool_opt(id, &obj, "printBlankPages", true)?;
        crate::cmd::print::bitmap::resolution(id, &obj)?;
        crate::cmd::print::groups::pages_per_job(id, &obj)?;
        crate::cmd::print::separation::Separation::parse(id, &obj)?;
        crate::cmd::print::paper::SheetKeys::parse(id, &obj)?;
        crate::cmd::print::build_job(id, &obj, String::new(), None)?;
    }
    Ok(OutputParams(m))
}

/// Where `useDocumentSettings` takes its settings from, and section page names from.
#[derive(Clone, Copy)]
pub(crate) enum Stored<'a> {
    /// The document being output, with its stored settings and sections, and the session whose
    /// saved presets those settings may name.
    Document(&'a Session, &'a Document),
    /// A book, which has no single document's settings, and the session with the saved presets.
    Book(&'a Session),
}

impl<'a> Stored<'a> {
    fn session(self) -> &'a Session {
        match self {
            Stored::Document(s, _) | Stored::Book(s) => s,
        }
    }
}

/// The PDF preset a command ran with.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PresetUse {
    pub name: String,
    pub source: Source,
    /// The preset's options that this build doesn't have.
    pub ignored: Vec<String>,
    /// The preset's options that merged pages of several chapters can't keep.
    pub unmerged: Vec<&'static str>,
}

impl PresetUse {
    /// Says in the command's `result` which preset it ran with, with a warning for each option it
    /// passed over.
    pub(crate) fn report(&self, result: &mut Value) {
        let Some(result) = result.as_object_mut() else { return };
        result.insert("preset".into(), self.value());
        if self.warnings().next().is_none() {
            return;
        }
        if let Value::Array(warnings) = result.entry("warnings").or_insert_with(|| Value::Array(Vec::new())) {
            warnings.extend(self.warnings().map(Value::String));
        }
    }

    /// `{name, source, ignored}`.
    pub(crate) fn value(&self) -> Value {
        serde_json::json!({"name": self.name, "source": self.source, "ignored": self.ignored})
    }

    pub(crate) fn warnings(&self) -> impl Iterator<Item = String> + '_ {
        let ignored = self.ignored.iter().map(|k| format!("preset option `{k}` isn't available in this version"));
        let unmerged = self.unmerged.iter().map(|k| format!("preset option `{k}` was left out: pages merged from several chapters can't keep it"));
        ignored.chain(unmerged)
    }
}

/// The parameters a command runs with, and the preset they came from.
pub(crate) struct Resolved {
    pub params: Value,
    pub preset: Option<PresetUse>,
}

/// The parameters command `id` runs with for `p`: the active document's sections with
/// `pageNumbering` and its stored settings with `useDocumentSettings`, see
/// [`effective_params_with`].
pub(crate) fn effective_params(s: &Session, id: &str, kind: OutputKind, p: &Value) -> Result<Value> {
    effective_params_with(Stored::Document(s, &s.doc()?.doc), id, kind, p).map(|r| r.params)
}

/// The parameters command `id` runs with for `p`, in order:
/// 1. `pageNumbering`, see [`page_numbering`];
/// 2. `preset`: the PDF preset of that name, matched without case, without its description and the
///    options this build doesn't have; a built-in, or for an export one of the user's (see
///    [`find`]) and for a print the print preset of that name. No print preset has a built-in PDF
///    preset's name, so the order hides none;
/// 3. `useDocumentSettings: true`: the settings of `kind` in `stored` (none stored: nothing);
/// 4. the explicit keys of `p` over that base: an object merges into the base's object of the
///    same key member by member, at any depth; another value replaces; `null` removes the key,
///    which then takes the command's default;
/// 5. `preset` and `useDocumentSettings` removed.
///
/// Without `pageNumbering`, `preset` and `useDocumentSettings` the result is `p`, so every command
/// behaves as it did before the stored form existed.
pub(crate) fn effective_params_with(stored: Stored<'_>, id: &str, kind: OutputKind, p: &Value) -> Result<Resolved> {
    let numbered = match stored {
        Stored::Document(_, doc) => page_numbering_in(doc, id, p)?,
        Stored::Book(_) => {
            book_page_numbering(id, p)?;
            p.clone()
        }
    };
    resolve(stored, id, kind, &numbered, |_, _| Ok(()))
}

/// The page numbering `p` asks for: `pageNumbering`, absolute when left out.
pub(crate) fn numbering(id: &str, p: &Value) -> Result<PageNumbering> {
    match p.get("pageNumbering") {
        None | Some(Value::Null) => Ok(PageNumbering::Absolute),
        Some(Value::String(v)) if v == "absolute" => Ok(PageNumbering::Absolute),
        Some(Value::String(v)) if v == "section" => Ok(PageNumbering::Section),
        Some(_) => Err(bad(id, "`pageNumbering`: absolute or section")),
    }
}

/// A book's `pageNumbering`: positions only, as a book has no single set of sections.
pub(crate) fn book_page_numbering(id: &str, p: &Value) -> Result<()> {
    match numbering(id, p)? {
        PageNumbering::Absolute => Ok(()),
        PageNumbering::Section => Err(bad(id, "book page ranges are positions; `pageNumbering` section isn't available")),
    }
}

/// `p` with `pageNumbering` applied against the active document, for a command without stored
/// settings (`file.exportPng`, `file.exportJpeg`, `file.exportPptx`): see [`page_numbering_in`].
pub(crate) fn page_numbering(s: &Session, id: &str, p: &Value) -> Result<Value> {
    if p.get("pageNumbering").is_none() {
        return Ok(p.clone());
    }
    page_numbering_in(&s.doc()?.doc, id, p)
}

/// `p` with `pageNumbering` applied: with `section`, a string `pages` is read as the page box names
/// `doc`'s pages and replaced by the 1-based positions it names, so the command reads positions as
/// before; `pageNumbering` itself is removed. With `absolute` the command reads `pages` itself.
fn page_numbering_in(doc: &Document, id: &str, p: &Value) -> Result<Value> {
    let numbering = numbering(id, p)?;
    let Value::Object(given) = p else { return Ok(p.clone()) };
    if !given.contains_key("pageNumbering") {
        return Ok(p.clone());
    }
    let mut out = given.clone();
    out.remove("pageNumbering");
    if numbering == PageNumbering::Section
        && let Some(Value::String(text)) = out.get("pages")
    {
        let pages = resolve_page_range(Some(doc), text, doc.page_count(), PageNumbering::Section).map_err(|e| bad(id, e.to_string()))?;
        out.insert("pages".into(), Value::Array(pages.into_iter().map(|p| Value::from(p + 1)).collect()));
    }
    Ok(Value::Object(out))
}

/// `book.exportPdf`'s parameters for `p`, see [`effective_params_with`]. When its pages merge several chapters
/// (`merges`), a preset's options that a merged file can't keep ([`unmergeable`]) are left out, with a warning unless `p`
/// gives the key itself, and a preset that sets a standard is refused unless `p` gives `standard`. Keys `p` gives are left
/// to the merge refusal.
pub(crate) fn book_params(s: &Session, p: &Value, merges: bool) -> Result<Resolved> {
    const ID: &str = "book.exportPdf";
    resolve(Stored::Book(s), ID, OutputKind::PdfExport, p, |preset, base| {
        if !merges {
            return Ok(());
        }
        let mut lost = unmergeable(&Value::Object(base.clone()));
        if lost.contains(&"standard") && p.get("standard").is_none() {
            let standard = base.get("standard").and_then(Value::as_str).unwrap_or_default();
            return Err(bad(
                ID,
                format!(
                    "preset `{}` sets standard `{standard}`, which pages merged from several chapters can't keep: export pages of one chapter, or give `standard: \"none\"`",
                    preset.name
                ),
            ));
        }
        // Without PDF layers to hide them in, hidden layers would show on the pages.
        if lost.contains(&"createLayers") && base.get("layers").and_then(Value::as_str) == Some("all") {
            lost.push("layers");
        }
        // `p` gives a standard of its own, which the merge refusal judges.
        lost.retain(|key| *key != "standard");
        for key in &lost {
            base.remove(*key);
        }
        lost.retain(|key| p.get(key).is_none());
        preset.unmerged = lost;
        Ok(())
    })
}

/// `book.print`'s parameters for `p`, see [`effective_params_with`]. A preset's `tagged` is left out: pages merged from
/// several documents keep no tags.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn book_print_params(s: &Session, p: &Value) -> Result<Value> {
    const ID: &str = "book.print";
    book_page_numbering(ID, p)?;
    let resolved = resolve(Stored::Book(s), ID, OutputKind::Print, p, |_, base| {
        base.remove("tagged");
        Ok(())
    })?;
    Ok(resolved.params)
}

/// [`effective_params_with`], with `adjust` applied to a preset's settings before `p`'s keys merge over them.
fn resolve(
    stored: Stored<'_>,
    id: &str,
    kind: OutputKind,
    p: &Value,
    adjust: impl FnOnce(&mut PresetUse, &mut Map<String, Value>) -> Result<()>,
) -> Result<Resolved> {
    output_scope::refuse_misnamed(id, p, keys(kind))?;
    let as_given = || Ok(Resolved { params: p.clone(), preset: None });
    let Value::Object(given) = p else { return as_given() };
    if !given.contains_key("preset") && !given.contains_key("useDocumentSettings") {
        return as_given();
    }
    let own;
    let given = match kind {
        OutputKind::Print => {
            own = crate::cmd::print::color::without_blank_destination(given);
            &own
        }
        OutputKind::PdfExport => given,
    };
    let preset = match given.get("preset") {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) => Some(preset_settings(stored.session(), id, kind, name)?),
        Some(_) => return Err(bad(id, "`preset` must be a preset name")),
    };
    let use_document = match given.get("useDocumentSettings") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(bad(id, "`useDocumentSettings` must be a boolean")),
    };
    let mut used = None;
    let mut merged = match (preset, use_document) {
        (Some(_), true) => return Err(bad(id, "choose `preset` or `useDocumentSettings`, not both")),
        (Some((mut preset, settings)), false) => {
            let mut base = match preset.source {
                Source::BuiltIn => settings,
                _ => {
                    let what = match kind {
                        OutputKind::PdfExport => "PDF",
                        OutputKind::Print => "print",
                    };
                    stored_base(stored.session(), kind, id, &settings, given, &format!("the {what} preset `{}`", preset.name))?
                }
            };
            adjust(&mut preset, &mut base)?;
            used = Some(preset);
            base
        }
        (None, true) => match stored {
            Stored::Book(_) => return Err(bad(id, "useDocumentSettings needs one document; a book has several")),
            Stored::Document(s, doc) => match doc.settings.output.get(kind) {
                Some(settings) => stored_base(s, kind, id, &settings.0, given, &format!("the document's stored {} settings", kind.id()))?,
                None => Map::new(),
            },
        },
        (None, false) => Map::new(),
    };
    settle(kind, id, &mut merged, given)?;
    for (k, v) in given {
        if k != "preset" && k != "useDocumentSettings" {
            merge_setting(&mut merged, k, v);
        }
    }
    Ok(Resolved { params: Value::Object(merged), preset: used })
}

/// The preset `name` of command `id`, and its settings of `kind` that this build has. A print takes
/// a built-in PDF preset or a print preset; the user's PDF presets hold options it doesn't take.
fn preset_settings(s: &Session, id: &str, kind: OutputKind, name: &str) -> Result<(PresetUse, Map<String, Value>)> {
    if kind == OutputKind::Print {
        let Some(mut settings) = pdf_preset(name) else {
            let Named { name, source, settings, ignored } = Named::get(s, id, name)?;
            return Ok((PresetUse { name, source, ignored, unmerged: Vec::new() }, settings));
        };
        settings.0.retain(|k, _| !super::pdf_options::NOT_PRINTED.contains(&k.as_str()) && !PRINTS_OTHERWISE.contains(&k.as_str()));
        return Ok((PresetUse { name: name.to_owned(), source: Source::BuiltIn, ignored: Vec::new(), unmerged: Vec::new() }, settings.0));
    }
    let (name, source, mut settings) = find(s, name).ok_or_else(|| bad(id, unknown_preset(s, name)))?;
    settings.0.remove(DESCRIPTION);
    let ignored = not_available(&settings.0);
    settings.0.retain(|k, _| !ignored.contains(k));
    Ok((PresetUse { name, source, ignored, unmerged: Vec::new() }, settings.0))
}

/// The settings `stored` in `origin`, as the base `given`'s keys merge over. They are checked as the command their kind
/// is stored for reads them, whichever command `id` uses them. A booklet takes fewer of them and leaves the others out
/// itself, so they can't stop it. A stored value
/// this build refuses (a profile that isn't installed, say) is refused only while it stays in
/// effect: when `given`'s keys of `kind` replace or remove it, the stored settings are the base as
/// they are, and the later merge of `given` leaves the result valid.
fn stored_base(
    s: &Session,
    kind: OutputKind,
    id: &str,
    stored: &Map<String, Value>,
    given: &Map<String, Value>,
    origin: &str,
) -> Result<Map<String, Value>> {
    let command = match kind {
        OutputKind::PdfExport => "file.exportPdf",
        OutputKind::Print => "file.print",
    };
    let err = match from_params(s, kind, command, &Value::Object(stored.clone()), Unknown::Refuse) {
        Ok(settings) => return Ok(settings.0),
        Err(e) => e,
    };
    // Only `given`'s keys of `kind` merge here: its per-job keys aren't settings, and a stored key
    // this build doesn't know stays in the trial so it is still refused.
    let mut trial = stored.clone();
    settle(kind, id, &mut trial, given)?;
    for (k, v) in given {
        if k != "preset" && k != "useDocumentSettings" && keys(kind).contains(&k.as_str()) {
            merge_setting(&mut trial, k, v);
        }
    }
    if id == super::booklet::ID {
        let print = given.get("print") == Some(&Value::Bool(true));
        trial.retain(|k, _| super::booklet::uses(k, print));
    }
    match from_params(s, kind, command, &Value::Object(trial), Unknown::Refuse) {
        Ok(_) => Ok(stored.clone()),
        Err(_) => Err(from_origin(err, id, origin)),
    }
}

/// Takes out of the stored settings `base` of `kind` what `given` chooses another way. Only printing
/// has settings that say one thing in two keys; to another command its keys mean nothing.
fn settle(kind: OutputKind, id: &str, base: &mut Map<String, Value>, given: &Map<String, Value>) -> Result<()> {
    match kind {
        OutputKind::Print => {
            crate::cmd::print::color::settle_stored(id, base, given)?;
            crate::cmd::print::paper::settle_stored(base, given);
            Ok(())
        }
        OutputKind::PdfExport => Ok(()),
    }
}

/// The explicit setting `v` at `key` over `base`, as [`merge`] does, with two forms the command reads alike made one
/// first: `marks: true` is all three marks, so an object merges into them; a compression class given `ppi` without
/// `abovePpi` takes the command's threshold for that `ppi`, not the base's.
fn merge_setting(base: &mut Map<String, Value>, key: &str, v: &Value) {
    match (key, base.get_mut(key), v) {
        ("marks", Some(marks @ Value::Bool(_)), Value::Object(_)) => {
            let on = marks.as_bool().unwrap_or(false);
            *marks = serde_json::json!({"crop": on, "bleed": on, "pageInfo": on});
        }
        ("compression", Some(Value::Object(classes)), Value::Object(over)) => {
            for (class, given) in over {
                if given.get("ppi").is_some_and(|ppi| !ppi.is_null())
                    && given.get("abovePpi").is_none()
                    && let Some(Value::Object(c)) = classes.get_mut(class)
                {
                    c.remove("abovePpi");
                }
            }
        }
        _ => {}
    }
    merge(base, key, v);
}

/// `v` at `key` of `base`: an object merges into an object member by member, `null` removes the
/// key, anything else replaces it. Recursion follows the base, whose depth the stored keys bound.
fn merge(base: &mut Map<String, Value>, key: &str, v: &Value) {
    if v.is_null() {
        base.remove(key);
        return;
    }
    if let (Some(Value::Object(inner)), Value::Object(over)) = (base.get_mut(key), v) {
        for (k, v) in over {
            merge(inner, k, v);
        }
        return;
    }
    base.insert(key.to_string(), v.clone());
}

/// Refusal `e` of stored settings by command `id`, saying where the value came from.
fn from_origin(e: EngineError, id: &str, origin: &str) -> EngineError {
    let note = format!(" (from {origin})");
    match e {
        EngineError::BadParams { msg, .. } => EngineError::BadParams { cmd: id.into(), msg: msg + &note },
        e => EngineError::Other(format!("{e}{note}")),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// `ignoreSpreadOverrides` stored with a document comes back with `useDocumentSettings`, for export and print alike;
    /// a value given with it wins, and anything but a boolean is refused when stored and when run.
    #[test]
    fn stored_ignore_spread_overrides_reaches_the_command() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 1})).unwrap();
        let runs = [
            (OutputKind::PdfExport, "file.exportPdf", json!({"useDocumentSettings": true})),
            (OutputKind::Print, "file.print", json!({"useDocumentSettings": true, "dryRun": true})),
        ];
        for (kind, id, p) in runs {
            let ignored = |s: &Session, p: &Value| ignore_spread_overrides(id, &effective_params(s, id, kind, p).unwrap()).unwrap();
            assert!(!ignored(&s, &p), "{id}: off unless stored");
            let store = |on: Value| json!({"kind": kind.id(), "settings": {"ignoreSpreadOverrides": on}});
            assert!(s.execute("document.outputSettings", &store(json!("yes"))).is_err(), "{id}");
            s.execute("document.outputSettings", &store(json!(true))).unwrap();
            assert!(ignored(&s, &p), "{id}");
            let mut p = p;
            p["ignoreSpreadOverrides"] = json!(false);
            assert!(!ignored(&s, &p), "{id}: a given value wins");
            p["ignoreSpreadOverrides"] = json!(1);
            let refused = s.execute(id, &p).unwrap_err().to_string();
            assert!(refused.contains("ignoreSpreadOverrides"), "{id}: {refused}");
        }
    }
}
