use super::flatten::{
    Pictures, flatten, interactive_effects_kept, rasterize_effects, rasterize_effects_roughly, rasterize_layered, shadow_masks, transparent,
    undecodable_in_effects,
};
use super::marks_bleed::{bleed_param, marks_param, slug_param};
use super::missing_links::MissingLink;
use super::pdf_job::page_limit;
use super::pdf_options::{flag, number, text};
use super::simulate_overprint::{for_plates, into_pictures, simulates_overprint};
use super::{EngineError, PdfOptions, Result, Session, Standard, Value, bad, json};
use crate::cmd::output_scope;
use crate::cmd::print::graphics::{Fonts, SendData};
use crate::flattener::{FlattenJob, FlattenReason, FlattenerReport, SpreadFlattening};
use designcraft_doc::FlattenerSettings;
use designcraft_doc::page_range::{PageNumbering, resolve_page_range};
use designcraft_pdf::{Compatibility, CompressionSettings, ImageCodec, ImageCompression, MonoCompression, OutputSettings, ProfilePolicy};

/// The `pages` parameter: a range string of positions ("1-3,5"), a list or a number of 1-based
/// positions. A range of section page names is turned into positions before this, by
/// `pageNumbering` (see `settings::page_numbering`).
pub(crate) fn pages_param(id: &str, p: &Value, page_count: usize) -> Result<Option<Vec<usize>>> {
    Ok(match p.get("pages") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(resolve_page_range(None, s, page_count, PageNumbering::Absolute).map_err(|e| bad(id, e.to_string()))?),
        Some(Value::Array(a)) => {
            let mut v = Vec::new();
            let mut seen = vec![false; page_count];
            for x in a {
                let n = page_position(id, x, page_count)?;
                // A page named twice is one page, as `"2,2"` already is: the list says which
                // pages to export, not how many times. `[2, 2]` exported two copies of page 2
                // while `"2,2"` exported one.
                // `n` is in `1..=page_count`, checked above.
                if !std::mem::replace(&mut seen[n - 1], true) {
                    v.push(n - 1);
                }
            }
            Some(v)
        }
        Some(n @ Value::Number(_)) => Some(vec![page_position(id, n, page_count)? - 1]),
        Some(_) => return Err(bad(id, "`pages` must be a range as text, a list of page numbers or one number")),
    })
}

/// A page of `pages` as its position from 1; one the document doesn't have is an error naming it.
fn page_position(id: &str, v: &Value, page_count: usize) -> Result<usize> {
    let Value::Number(n) = v else { return Err(bad(id, "`pages`: each page is a whole number")) };
    n.as_u64().and_then(|n| usize::try_from(n).ok()).filter(|n| (1..=page_count).contains(n)).ok_or_else(|| {
        let has = if page_count == 1 { "1 page".to_owned() } else { format!("pages 1 to {page_count}") };
        bad(id, format!("`pages`: bad page {n}: the document has {has}"))
    })
}

/// `v` without its null members, at any depth: a null setting is one left out.
pub(crate) fn without_nulls(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(m.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), without_nulls(v))).collect()),
        v => v.clone(),
    }
}

/// The members of the settings type `T`, with their defaults.
pub(super) fn members_of<T: Default + serde::Serialize>() -> serde_json::Map<String, Value> {
    match serde_json::to_value(T::default()) {
        Ok(Value::Object(members)) => members,
        _ => serde_json::Map::new(),
    }
}

/// `v` (at `path`) deserialized as craft-pdf settings type `T`; an unknown key, an unknown choice
/// id or a value of the wrong type is an error naming its key and what it takes, not the value.
fn settings_object<T: Default + serde::Serialize + serde::de::DeserializeOwned>(id: &str, path: &str, v: &Value) -> Result<T> {
    let Value::Object(m) = v else { return Err(bad(id, format!("`{path}` must be an object"))) };
    let known = members_of::<T>();
    for (k, v) in m {
        if !known.contains_key(k) {
            let keys: Vec<&str> = known.keys().map(String::as_str).collect();
            return Err(bad(id, format!("unknown `{path}.{k}` (one of {})", keys.join(", "))));
        }
        if let Err(e) = serde_json::from_value::<T>(json!({ k: v })) {
            return Err(bad(id, format!("bad `{path}.{k}`{}", expected(&e))));
        }
    }
    serde_json::from_value(v.clone()).map_err(|e| bad(id, format!("bad `{path}`{}", expected(&e))))
}

/// What serde says it expected, without the value it was given.
fn expected(e: &serde_json::Error) -> String {
    let said = e.to_string();
    said.rsplit_once(", expected ").map(|(_, what)| format!(": expected {what}")).unwrap_or_default()
}

/// The `compression` parameter (Compression), craft-pdf's settings model. A class that gives
/// `ppi` but no `abovePpi` downsamples above 1.5 × `ppi`. With the legacy `compressImages`, a
/// colour or grey class whose codec is `auto` and which names a quality is JPEG at it (one that
/// names none is JPEG quality 90; see `PdfOptions::compress_images`).
fn compression_param(id: &str, p: &Value, legacy_jpeg: bool) -> Result<CompressionSettings> {
    let mut v = match p.get("compression") {
        None | Some(Value::Null) => return Ok(CompressionSettings::default()),
        Some(v @ Value::Object(_)) => without_nulls(v),
        Some(_) => return Err(bad(id, "`compression` must be an object with color, gray and mono classes")),
    };
    // Not of craft-pdf's model: see `crop_to_frames`.
    if let Some(o) = v.as_object_mut() {
        o.remove("cropToFrames");
    }
    for (class, c) in v.as_object().into_iter().flatten() {
        let path = format!("compression.{class}");
        match class.as_str() {
            "color" | "gray" => settings_object::<ImageCompression>(id, &path, c).map(drop)?,
            "mono" => settings_object::<MonoCompression>(id, &path, c).map(drop)?,
            _ => {}
        }
    }
    let mut settings: CompressionSettings = settings_object(id, "compression", &v)?;
    designcraft_pdf::check_compression(&settings).map_err(|e| bad(id, e.to_string()))?;
    designcraft_pdf::check_compression_values(&settings).map_err(|e| bad(id, e.to_string()))?;
    let given = |class: &str, key: &str| v.get(class).and_then(|c| c.get(key)).is_some();
    let derived_above = |class: &str, ppi: f64| (given(class, "ppi") && !given(class, "abovePpi")).then_some(ppi * 1.5);
    for (class, c) in [("color", &mut settings.color), ("gray", &mut settings.gray)] {
        if let Some(above) = derived_above(class, c.ppi) {
            c.above_ppi = above;
        }
        if legacy_jpeg && c.compression == ImageCodec::Auto && given(class, "quality") {
            c.compression = ImageCodec::Jpeg;
        }
    }
    if let Some(above) = derived_above("mono", settings.mono.ppi) {
        settings.mono.above_ppi = above;
    }
    Ok(settings)
}

/// Crop Image Data to Frames: `compression.cropToFrames`.
fn crop_to_frames(id: &str, p: &Value) -> Result<bool> {
    match p.get("compression").and_then(|c| c.get("cropToFrames")) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(on)) => Ok(*on),
        Some(_) => Err(bad(id, "`compression.cropToFrames` must be true or false")),
    }
}

/// The `output` parameter (Output), craft-pdf's settings model, as `designcraft_pdf::check_output`
/// takes it.
///
/// The destination is a CMYK profile the colour settings already know (built in, or loaded with
/// `color.loadProfile`), or sRGB, which writes every colour as RGB and no CMYK profile (placed
/// PDF and SVG content keeps its own colours, and any CMYK profile they need): reading the
/// options loads nothing.
pub(crate) fn output_param(id: &str, p: &Value) -> Result<OutputSettings> {
    let v = match p.get("output") {
        None | Some(Value::Null) => return Ok(OutputSettings::default()),
        // Its profile policies are more than craft-pdf's: see `profiles_param`.
        Some(v @ Value::Object(_)) => without_nulls(&crate::cmd::with_param(v, "profiles", Value::Null)),
        Some(_) => return Err(bad(id, "`output` must be an object with conversion and destination")),
    };
    let mut output: OutputSettings = settings_object(id, "output", &v)?;
    designcraft_pdf::check_output(&output).map_err(|e| bad(id, e.to_string()))?;
    let destination = output.destination.trim();
    if !destination.is_empty() && destination != designcraft_pdf::DOCUMENT_CMYK && destination != designcraft_color::cms::SRGB {
        let known =
            designcraft_color::cms::profiles().into_iter().any(|i| i.kind == designcraft_color::cms::ProfileKind::Cmyk && i.name == destination);
        if !known {
            return Err(bad(
                id,
                format!(
                    "`output.destination` `{destination}` is not sRGB or a CMYK profile the colour settings know (load it with color.loadProfile first)"
                ),
            ));
        }
    }
    output.destination = destination.to_string();
    Ok(output)
}

/// Profile Inclusion Policy: `output.profiles`, one that goes with the conversion.
fn profiles_param(id: &str, p: &Value, output: &OutputSettings) -> Result<Option<ProfilePolicy>> {
    let policy = match p.get("output").and_then(|o| o.get("profiles")) {
        None | Some(Value::Null) => return Ok(None),
        Some(v) => v
            .as_str()
            .and_then(ProfilePolicy::from_id)
            .ok_or_else(|| bad(id, format!("`output.profiles` must be one of {}", ProfilePolicy::ALL.map(ProfilePolicy::id).join(", "))))?,
    };
    designcraft_pdf::check_profiles(Some(policy), output.conversion).map_err(|e| bad(id, e.to_string()))?;
    Ok(Some(policy))
}

/// The `compatibility` parameter: the PDF version of the file, one `standard` can be. `None` is
/// the standard's own.
fn compatibility_param(id: &str, p: &Value, standard: Standard) -> Result<Option<Compatibility>> {
    let v = match p.get("compatibility") {
        None | Some(Value::Null) => return Ok(None),
        Some(v) => v,
    };
    let all = Standard::None.versions();
    let version = v.as_str().and_then(Compatibility::from_id).filter(|c| all.contains(c)).ok_or_else(|| {
        let ids: Vec<&str> = all.iter().map(|c| c.id()).collect();
        bad(id, format!("`compatibility` must be one of {} (as text)", ids.join(", ")))
    })?;
    standard.check_version(version).map_err(|e| bad(id, e))?;
    Ok(Some(version))
}

/// The `allSpotsToProcess` parameter: whether this job writes every spot ink but a varnish as
/// process colour; `None` leaves it to the document's Ink Manager.
pub(crate) fn all_spots_param(id: &str, p: &Value) -> Result<Option<bool>> {
    match p.get("allSpotsToProcess") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(all)) => Ok(Some(*all)),
        Some(_) => Err(bad(id, "`allSpotsToProcess` must be a boolean")),
    }
}

/// `doc` as job `p` of command `id` writes its inks: a copy with the Ink Manager's All Spots to
/// Process replaced when `allSpotsToProcess` differs from it. The copy shares `doc`'s stories,
/// spreads and styles, and no composition depends on inks, so both use one composition cache.
fn job_document<'a>(doc: &'a designcraft_doc::Document, id: &str, p: &Value) -> Result<std::borrow::Cow<'a, designcraft_doc::Document>> {
    Ok(match all_spots_param(id, p)? {
        Some(all) if all != doc.inks.all_to_process => {
            let mut copy = doc.clone();
            copy.inks.all_to_process = all;
            std::borrow::Cow::Owned(copy)
        }
        _ => std::borrow::Cow::Borrowed(doc),
    })
}

/// Keys that `file.print`, `book.print` and `file.printBooklet` give a meaning of their own, not the one of
/// `file.exportPdf`: how many pages on a sheet, how a composite shows overprint, whole fonts for the job, and the paper. And those that
/// mean the same but that a print draws by itself ([`PdfOptions::scope`], [`PdfOptions::guides`]): read as an export's too, they
/// would apply twice.
pub(super) const PRINTS_OTHERWISE: [&str; 7] = ["thumbnails", "simulateOverprint", "fonts", "media", "layers", "includeNonPrinting", "guides"];

/// Whether command `id` prints the PDF rather than writes it to a file.
fn prints(id: &str) -> bool {
    matches!(id, "file.print" | "book.print" | super::booklet::ID)
}

/// What of the params `p` of command `id` are options of `file.exportPdf`.
fn as_exported<'a>(id: &str, p: &'a Value) -> std::borrow::Cow<'a, Value> {
    if prints(id) { exported_part(p) } else { std::borrow::Cow::Borrowed(p) }
}

/// What of the params `p` of a print are options of `file.exportPdf`.
pub(crate) fn exported_part(p: &Value) -> std::borrow::Cow<'_, Value> {
    let mut out = std::borrow::Cow::Borrowed(p);
    if PRINTS_OTHERWISE.iter().any(|key| p.get(*key).is_some()) {
        out.to_mut().as_object_mut().into_iter().for_each(|o| o.retain(|key, _| !PRINTS_OTHERWISE.contains(&key.as_str())));
    }
    out
}

pub(crate) fn options(p: &Value, page_count: usize) -> Result<PdfOptions> {
    options_for("file.exportPdf", p, page_count)
}

/// [`options`], naming command `id` in what it refuses.
pub(crate) fn options_for(id: &str, p: &Value, page_count: usize) -> Result<PdfOptions> {
    // Before anything that quotes a value.
    crate::passwords::refuse_misplaced(id, p)?;
    // An export's layers, objects and guides are in its `PdfJob`, and it has no `fonts`.
    let (scope, guides, fonts) =
        if prints(id) { (output_scope::scope(id, p)?, output_scope::printed_guides(id, p)?, Fonts::parse(id, p)?) } else { Default::default() };
    let p = &*as_exported(id, p);
    let pages = pages_param(id, p, page_count)?;
    let (bleed, bleed_override) = bleed_param(id, p)?;
    let slug = slug_param(id, p)?;
    let marks = marks_param(id, p)?;
    // Read by the job, which has no command to refuse them.
    text(id, p, "path")?;
    let standard = super::pdf_rules::standard_of(id, p)?;
    let compatibility = compatibility_param(id, p, standard)?;
    let spot_overlaps_to_process = match p.get("spotOverlapsToProcess") {
        None | Some(Value::Null) => false,
        Some(v) => v.as_bool().ok_or_else(|| bad(id, "`spotOverlapsToProcess`: true or false"))?,
    };
    super::settings::ignore_spread_overrides(id, p)?;
    let created = match p.get("created") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_i64().ok_or_else(|| bad(id, "`created`: Unix seconds, an integer"))?),
    };
    let compress_images = flag(id, p, "compressImages", false)?;
    let compression = compression_param(id, p, compress_images)?;
    let output = output_param(id, p)?;
    // Refused here with the other options; `job_document` applies it.
    all_spots_param(id, p)?;
    let send = SendData::parse(id, p)?;
    let mut opts = PdfOptions {
        pages,
        spreads: flag(id, p, "spreads", false)?,
        bleed,
        bleed_override,
        slug,
        marks,
        standard,
        compatibility,
        spot_overlaps_to_process,
        compress_images,
        compress: compression.compress_text,
        placed_compression: send.placed_compression(&compression),
        placeholder_graphics: send == SendData::None,
        font_subset_percent: fonts.subset_percent(),
        compression,
        crop_to_frames: crop_to_frames(id, p)?,
        profiles: profiles_param(id, p, &output)?,
        output,
        title: text(id, p, "title")?.map(str::to_string),
        author: text(id, p, "author")?.map(str::to_string),
        tagged: flag(id, p, "tagged", false)?,
        media: flag(id, p, "media", false)?,
        created,
        scope,
        guides,
        ..PdfOptions::default()
    };
    super::pdf_options::apply(id, p, &mut opts)?;
    // Written into the finished file, by functions without a command to refuse them.
    view_options(id, p)?;
    number(id, p, "advanceSeconds")?;
    Ok(opts)
}

/// The refusal of an export whose pages are all on hidden spreads.
pub(crate) fn all_hidden() -> EngineError {
    EngineError::Other("export: every page of the range is on a hidden spread".into())
}

/// How many pages an export of `d` with `p` writes, and how many it leaves out on hidden spreads.
pub(crate) fn page_counts(d: &designcraft_doc::Document, p: &Value) -> Result<(usize, usize)> {
    let opts = options(p, d.page_count())?;
    let asked = opts.pages.as_ref().map_or(d.page_count(), Vec::len);
    if p.get("includeHiddenSpreads").and_then(Value::as_bool).unwrap_or(false) {
        return Ok((asked, 0));
    }
    let (_, skipped) = d.visible_pages(opts.pages.as_deref());
    Ok((asked.saturating_sub(skipped), skipped))
}

/// The options `p` asks for in an export of `d`, without the pages on hidden spreads unless
/// `includeHiddenSpreads` asks for them, and how many pages that left out. The range is resolved
/// first, so it always counts every page of the document.
pub(crate) fn document_options(d: &designcraft_doc::Document, p: &Value) -> Result<(PdfOptions, usize)> {
    document_options_for("file.exportPdf", d, p)
}

/// [`document_options`] of command `id`.
fn document_options_for(id: &str, d: &designcraft_doc::Document, p: &Value) -> Result<(PdfOptions, usize)> {
    let mut opts = options_for(id, p, d.page_count())?;
    let mut skipped = 0;
    if !p.get("includeHiddenSpreads").and_then(Value::as_bool).unwrap_or(false) {
        let (pages, hidden) = d.visible_pages(opts.pages.as_deref());
        if hidden > 0 {
            if pages.is_empty() {
                return Err(all_hidden());
            }
            opts.pages = Some(pages);
        }
        skipped = hidden;
    }
    super::pdf_options::check_spread_flattening(id, d, &as_exported(id, p), opts.pages.as_deref())?;
    Ok((opts, skipped))
}

/// Every page sharing a spread with one of `pages` (0-based), for an export that puts whole
/// spreads on a sheet. The pages come back in document order.
pub(crate) fn with_their_spreads(d: &designcraft_doc::Document, pages: &[usize]) -> Vec<usize> {
    let spreads: std::collections::BTreeSet<usize> = pages.iter().filter_map(|p| d.page_loc(*p)).map(|(si, _)| si).collect();
    if spreads.is_empty() {
        return pages.to_vec();
    }
    (0..d.page_count()).filter(|p| d.page_loc(*p).is_some_and(|(si, _)| spreads.contains(&si))).collect()
}

/// What the pages exported with options `p` lose or draw wrongly, as warnings: the text they have
/// no room for (#1465), the characters drawn as the font's missing-glyph box (#3339) and the objects
/// a white box can print around (transparency over spot colours).
///
/// Text the pages have no room for is not in the file: say so, as preflight does. A spread export puts the whole spread on the sheet, so choosing page 2
/// exports page 3 as well and page 3's overset is as absent from the file as page 2's would be.
/// The selection is widened to the spreads it touches before the warnings are collected (noted
/// in review).
pub(crate) fn content_warnings(d: &designcraft_doc::Document, cache: &designcraft_compose::Cache, p: &Value) -> Result<Vec<String>> {
    let white_box = crate::cmd::ink_notes::spot_warning(&export_guidance(d, cache, p)?);
    let include = super::pdf_options::PdfJob::parse("file.exportPdf", p)?.include;
    let include = super::include::Include { guides: false, ..include };
    let prepared = super::include::prepare(d, &include, &mut options(p, d.page_count())?);
    let mut out = text_warnings(&prepared, cache, p)?;
    out.extend(white_box);
    Ok(out)
}

/// [`content_warnings`] of a print with params `p`, without what its ink notes say.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn printed_content_warnings(d: &designcraft_doc::Document, cache: &designcraft_compose::Cache, p: &Value) -> Result<Vec<String>> {
    let scoped = output_scope::scope("file.print", p)?.document(d);
    text_warnings(&scoped, cache, &exported_part(p))
}

/// The text of `d` that an export with options `p` has no room or no characters for.
fn text_warnings(d: &designcraft_doc::Document, cache: &designcraft_compose::Cache, p: &Value) -> Result<Vec<String>> {
    let pages = warned_pages(d, p)?;
    let mut out = crate::cmd::preflight::overset_warnings_in(d, cache, pages.as_deref());
    // Characters drawn as the font's missing-glyph box are in the file as boxes (#3339).
    out.extend(crate::cmd::preflight::missing_glyph_warnings_in(d, cache, pages.as_deref()));
    Ok(out)
}

/// What there is to say of the inks an export of `d` with options `p` writes: nothing of the pictures Simulate Overprint
/// makes, which hold no spot inks.
pub(crate) fn export_guidance(
    d: &designcraft_doc::Document,
    cache: &designcraft_compose::Cache,
    p: &Value,
) -> Result<designcraft_pdf::OutputGuidance> {
    const ID: &str = "file.exportPdf";
    if simulates_overprint(ID, p)? {
        return Ok(Default::default());
    }
    let job = job_document(d, ID, p)?;
    let (mut opts, _) = document_options(d, p)?;
    let include = super::pdf_options::PdfJob::parse(ID, p)?.include;
    let prepared = super::include::prepare(&job, &include, &mut opts);
    crate::cmd::ink_notes::guidance(&prepared, cache, &opts)
}

/// The pages (0-based) whose problems an export with options `p` warns about, `None` for all:
/// the selection widened to the spreads it touches when the export puts whole spreads on a sheet.
fn warned_pages(d: &designcraft_doc::Document, p: &Value) -> Result<Option<Vec<usize>>> {
    let (opts, _) = document_options(d, p)?;
    Ok(opts.pages.as_deref().map(|pages| if opts.spreads { with_their_spreads(d, pages) } else { pages.to_vec() }))
}

/// One thing `file.exportPdf` can refuse in its params (`preset`, `useDocumentSettings` and `pageNumbering` applied) for a
/// document.
type Refusal = fn(&Session, &designcraft_doc::Document, &Value) -> Result<()>;

/// Everything an export refuses before it makes a page, with the id `file.exportCheck` gives it. The export stops at the
/// first; the check lists them all. A new refusal goes here, so that neither can miss it. Not here: what only a `path` or
/// making the file can tell.
pub(super) const REFUSALS: [(&str, Refusal); 5] = [
    ("output.flattener", |s, _, p| crate::flattener::resolve_preset(s, "file.exportPdf", p.get("flatten")).map(drop)),
    ("options", |_, d, p| document_options(d, p).map(drop)),
    ("options", |_, _, p| view_options("file.exportPdf", p).map(drop)),
    ("options", |_, _, p| super::settings::ignore_spread_overrides("file.exportPdf", p).map(drop)),
    ("pages.size", |_, d, p| page_limit("file.exportPdf", d, p).map(drop)),
];

pub(super) fn export_pdf(s: &mut Session, p: &Value) -> Result<Value> {
    let stored = super::settings::Stored::Document(s, &s.doc()?.doc);
    let resolved = super::settings::effective_params_with(stored, "file.exportPdf", designcraft_doc::OutputKind::PdfExport, p)?;
    let p = &resolved.params;
    for (_, refusal) in REFUSALS {
        refusal(s, &s.doc()?.doc, p)?;
    }
    let flatten = crate::flattener::resolve_preset(s, "file.exportPdf", p.get("flatten"))?;
    let warning = preflight_gate(s, p)?;
    let source = super::pdf_job::Source { doc: &s.doc()?.doc, cache: &s.cache, flatten: flatten.as_ref() };
    let mut result = super::pdf_job::run(&source, p, &mut super::jobs::pdf_progress, &super::jobs::cancelled)?;
    if let Some(preset) = resolved.preset {
        preset.report(&mut result);
    }
    if let (Some(warning), Some(warnings)) = (warning, result["warnings"].as_array_mut()) {
        warnings.insert(0, warning.into());
    }
    Ok(result)
}

/// What `preflight` asks of the export with `p` (its preset and stored settings applied): the
/// warning for its result, or the refusal. A dry run writes nothing and isn't checked. What the
/// export would refuse anyway is refused first.
fn preflight_gate(s: &mut Session, p: &Value) -> Result<Option<String>> {
    const ID: &str = "file.exportPdf";
    if crate::cmd::preflight::Gate::read(ID, p)? == crate::cmd::preflight::Gate::Off {
        return Ok(None);
    }
    let job = super::pdf_options::PdfJob::parse(ID, p)?;
    if job.dry_run {
        return Ok(None);
    }
    check_export_options(s, ID, p, s.doc()?.doc.page_count())?;
    crate::cmd::preflight::gate(s, ID, p)
}

/// [`preflight_gate`] of an export about to be queued, from the params as given: a job would only
/// fail after `{job}` was answered.
pub(super) fn queued_preflight_gate(s: &mut Session, p: &Value) -> Result<Option<String>> {
    if crate::cmd::preflight::Gate::read("file.exportPdf", p)? == crate::cmd::preflight::Gate::Off {
        return Ok(None);
    }
    let stored = super::settings::Stored::Document(s, &s.doc()?.doc);
    let resolved = super::settings::effective_params_with(stored, "file.exportPdf", designcraft_doc::OutputKind::PdfExport, p)?;
    for (_, refusal) in REFUSALS {
        refusal(s, &s.doc()?.doc, &resolved.params)?;
    }
    preflight_gate(s, &resolved.params)
}

/// The settings the `flatten` parameter of command `id` asks for ([`crate::flattener::resolve`]);
/// `None` keeps transparency live.
pub(crate) fn flatten_settings(s: &Session, id: &str, p: &Value) -> Result<Option<FlattenerSettings>> {
    Ok(crate::flattener::resolve(s, id, p.get("flatten"))?.map(|(_, settings)| settings))
}

/// How many placements of `d` that its export still draws have layer visibility overrides: on
/// document spreads, in groups, on the parent pages that show them, anchored in the stories of
/// text frames that print, in the cells and notes of those stories, and graphic cells. A parent
/// page's placement counts once for each page that shows it. Hidden and nonprinting items, the
/// stories only they use, and a story no frame draws any more (its frame replaced by an image,
/// as the transparency flattener and effect rasterization do) count nothing: nothing applies
/// their choice.
fn layer_overrides(d: &designcraft_doc::Document) -> usize {
    let mut seen = std::collections::HashSet::new();
    let mut n: usize = d.spreads.iter().flat_map(|sp| &sp.items).map(|it| placements(d, it, 0, &mut seen, &graphic_chosen)).sum();
    for (si, sp) in d.spreads.iter().enumerate() {
        for pi in 0..sp.pages.len() {
            for shown in d.shown_parent_items(designcraft_doc::SpreadRef::Doc(si), pi) {
                n += placements(d, shown.item, 0, &mut seen, &graphic_chosen);
            }
        }
    }
    n
}

/// Whether the transparency flattener's images show a placement with layer overrides: one of
/// the objects (or the parent items) they were rendered from has one. The renderer ignores the
/// choice, so each image shows the placed PDF at its default layers, whether or not the copy
/// still holds the placement (a threaded frame stays under its image, and so does everything the
/// image covers below the object it replaced).
fn flattened_overrides(d: &designcraft_doc::Document, regions: &[super::flatten::Covered]) -> bool {
    regions.iter().any(|c| picture_shows(d, c, c.reach, &graphic_chosen))
}

/// Whether picture `c` shows, within `area`, a placement `pick` holds for.
fn picture_shows(
    d: &designcraft_doc::Document,
    c: &super::flatten::Covered,
    area: designcraft_geom::Rect,
    pick: &dyn Fn(&designcraft_doc::Graphic) -> bool,
) -> bool {
    use designcraft_doc::SpreadRef;
    let Some(sp) = d.spreads.get(c.spread) else { return false };
    let reaches = |it: &designcraft_doc::Item, dx: f64| {
        let b = it.bounds();
        designcraft_geom::Rect::new(b.x0 + dx, b.y0, b.x1 + dx, b.y1).intersect(area).area() > 0.0
    };
    let mut seen = std::collections::HashSet::new();
    let shown = |it: &designcraft_doc::Item| !c.above.contains(&it.id);
    let own = sp.items.iter().any(|it| shown(it) && reaches(it, 0.0) && placements(d, it, 0, &mut seen, pick) > 0);
    own || (0..sp.pages.len()).any(|pi| {
        d.shown_parent_items(SpreadRef::Doc(c.spread), pi)
            .iter()
            .any(|s| shown(s.item) && reaches(s.item, s.dx) && placements(d, s.item, 0, &mut seen, pick) > 0)
    })
}

fn graphic_chosen(g: &designcraft_doc::Graphic) -> bool {
    g.layer_options.as_deref().is_some_and(designcraft_doc::GraphicLayerOptions::has_visibility_overrides)
}

/// How many placements `pick` holds for `it` draws, on itself, inside it and in its text.
fn placements(
    d: &designcraft_doc::Document,
    it: &designcraft_doc::Item,
    depth: usize,
    seen: &mut std::collections::HashSet<designcraft_doc::StoryId>,
    pick: &dyn Fn(&designcraft_doc::Graphic) -> bool,
) -> usize {
    if it.hidden || it.nonprinting || depth > MAX_OVERRIDE_DEPTH {
        return 0;
    }
    let own = usize::from(it.graphic().is_some_and(pick));
    let inside: usize = it.children().iter().map(|child| placements(d, child, depth + 1, seen, pick)).sum();
    let text = it.text_frame().map_or(0, |frame| {
        if !seen.insert(frame.story) {
            return 0;
        }
        d.story(frame.story).map_or(0, |st| story_placements(d, st, depth + 1, seen, pick))
    });
    own + inside + text
}

fn story_placements(
    d: &designcraft_doc::Document,
    st: &designcraft_doc::Story,
    depth: usize,
    seen: &mut std::collections::HashSet<designcraft_doc::StoryId>,
    pick: &dyn Fn(&designcraft_doc::Graphic) -> bool,
) -> usize {
    if depth > MAX_OVERRIDE_DEPTH {
        return 0;
    }
    let anchored: usize = st.objects.iter().map(|o| placements(d, &o.item, depth + 1, seen, pick)).sum();
    let cells: usize = st
        .tables
        .values()
        .flat_map(|t| &t.cells)
        .map(|c| usize::from(c.graphic.as_ref().is_some_and(pick)) + story_placements(d, &c.text, depth + 1, seen, pick))
        .sum();
    let notes: usize = st.notes.iter().chain(&st.endnotes).map(|n| story_placements(d, &n.text, depth + 1, seen, pick)).sum();
    anchored + cells + notes
}

const MAX_OVERRIDE_DEPTH: usize = 64;

/// A written PDF with its warnings and what the transparency flattener did.
#[derive(Debug, Default)]
pub(crate) struct PrintPdf {
    pub(crate) bytes: Vec<u8>,
    pub(crate) pages: usize,
    pub(crate) warnings: Vec<String>,
    /// See [`designcraft_pdf::ExportReport::standard_issues`].
    pub(crate) standard_issues: Vec<String>,
    /// See [`designcraft_pdf::ExportReport::not_found`].
    pub(crate) not_found: Vec<(designcraft_doc::AssetId, String)>,
    /// The images an export draws without their linked file, each a warning too.
    pub(crate) missing_links: Vec<MissingLink>,
    /// [`FlattenerReport::to_json`], with the preset an export names.
    pub(crate) flattening: Value,
    /// See [`designcraft_pdf::ExportReport::subset_fallbacks`].
    pub(crate) subset_fallbacks: Vec<String>,
}

/// [`print_pdf_with`], every spread flattened with the settings `flatten_with` (if any).
pub(crate) fn print_pdf(
    d: &designcraft_doc::Document,
    cache: &designcraft_compose::Cache,
    opts: &PdfOptions,
    flatten_with: Option<&FlattenerSettings>,
) -> Result<PrintPdf> {
    print_pdf_with(d, cache, opts, &FlattenJob::all(flatten_with), &mut |_| {}, &|| false)
}

/// The print PDF of `opts`' pages, with the transparency of `job`'s spreads flattened: placed
/// PDFs with hidden layers and soft effects as images, the PDF boxes of placed graphics, the PDF
/// itself and its transparency blend space. Export PDF and File › Print add their view options
/// to it ([`pdf_export`]); Separations Preview separates it as it is.
///
/// PDF 1.3 and the standards made from it ([`Standard::flattens`]) have no transparency: a spread
/// `job` leaves live is flattened with the High Resolution preset, and the export fails rather than
/// write a file with any left.
///
/// `progress` hears of the flattening, the soft effects and each sheet; `should_cancel` is asked
/// before each expensive step.
pub(crate) fn print_pdf_with(
    d: &designcraft_doc::Document,
    cache: &designcraft_compose::Cache,
    opts: &PdfOptions,
    job: &FlattenJob,
    progress: &mut dyn FnMut(designcraft_pdf::ExportProgress),
    should_cancel: &dyn Fn() -> bool,
) -> Result<PrintPdf> {
    // Before anything is rendered: text in a flattened region or an effects image is black too.
    if let Some(black) = opts.text_black {
        let (doc, cache) = designcraft_pdf::text_as_black(d, cache, black);
        return print_pdf_with(&doc, &cache, &PdfOptions { text_black: None, ..opts.clone() }, job, progress, should_cancel);
    }
    // Before anything looks at which objects print.
    if opts.scope != Default::default() {
        let scoped = opts.scope.document(d);
        return print_pdf_with(&scoped, cache, &PdfOptions { scope: Default::default(), ..opts.clone() }, job, progress, should_cancel);
    }
    // Before the passes below draw any graphic into an image.
    let placeholders = opts.placeholder_graphics.then(|| d.with_placeholder_graphics());
    let d = placeholders.as_ref().unwrap_or(d);
    let mut opts = opts.clone();
    let x1a = opts.standard.flattens();
    let pdf13 = opts.version() == Compatibility::Pdf13;
    let reason = match (x1a, pdf13) {
        (true, _) => FlattenReason::Standard,
        (_, true) => FlattenReason::Compatibility,
        _ if job.is_empty() => FlattenReason::None,
        _ => FlattenReason::Preset,
    };
    let always = crate::flattener::builtin("high").map(|(_, settings)| settings).filter(|_| x1a || pdf13);
    let sheets = designcraft_pdf::sheet_areas(d, &opts);
    // Only the spreads exported.
    let per_spread = sheets.iter().filter_map(|(si, _)| Some((*si, job.settings(*si).copied().or(always)?))).collect();
    let job = FlattenJob { default: None, per_spread, originals: job.originals.clone() };
    let in_inks = designcraft_pdf::print_color(d, &opts);
    let mut pictures = None;
    let mut r = if in_inks || job.is_empty() {
        if in_inks {
            opts.flatten = job.per_spread.clone();
        }
        write_print_pdf(d, cache, &opts, None, progress, should_cancel)?
    } else {
        progress(designcraft_pdf::ExportProgress::phase("flattening"));
        let mut plans = std::collections::BTreeMap::new();
        for (si, settings) in &job.per_spread {
            stop_if(should_cancel)?;
            plans.insert(*si, (crate::flattener::plan_spread(d, cache, &opts, *si)?, *settings));
        }
        stop_if(should_cancel)?;
        let pictures = pictures.insert(flatten(d, cache, &plans));
        write_print_pdf(d, cache, &opts, Some(pictures), progress, should_cancel)?
    };
    // For each PDF page of a flattened spread, whether it is opaque as it was written or, if the
    // PDF writer flattened it, by that.
    let opaque: Vec<bool> = match &pictures {
        Some(_) => sheets
            .iter()
            .enumerate()
            .map(|(i, (si, _))| job.settings(*si).is_none_or(|s| designcraft_pdf::analyze_page(&r.bytes, i, s).is_ok_and(|page| !page.transparent)))
            .collect(),
        None => r.flattened.iter().map(|page| !page.transparent).collect(),
    };
    if pdf13 && !x1a {
        r.bytes = designcraft_pdf::to_pdf13(r.bytes, &opaque)
            .map_err(|e| EngineError::Other(format!("PDF 1.3 has no transparency, and it could not all be flattened: {e}; nothing was written")))?;
    } else if pictures.is_some() && opaque.contains(&false) {
        let n = opaque.iter().filter(|opaque| !**opaque).count();
        r.warnings.push(format!("{n} page(s) still have transparency, or could not be checked for it, after flattening"));
    }
    let mut report = flattener_report(d, &opts, &job, reason, &sheets, &r.flattened, pictures.as_ref());
    if let Some(pictures) = &pictures {
        report.rgb_spots = pictured_spots(d, cache, &opts, &sheets, pictures);
        if pictures.interactive > 0 {
            r.warnings.push(format!("{} object(s) with buttons or form fields are part of a picture and no longer work", pictures.interactive));
        }
        // The PDF writer says it of the pages it flattens itself.
        let labels = designcraft_pdf::sheet_labels(d, &opts);
        let pages: Vec<&str> =
            unlayered(d, &r.bytes, &sheets, pictures).into_iter().filter_map(|page| labels.get(page)).map(String::as_str).collect();
        if !pages.is_empty() {
            r.warnings.push(designcraft_pdf::layers_warning(&pages.join(", "), false));
        }
    }
    report.restore_ids(&job.originals);
    r.warnings.extend(report.warnings());
    Ok(PrintPdf {
        bytes: r.bytes,
        pages: r.pages,
        warnings: r.warnings,
        standard_issues: r.standard_issues,
        not_found: r.not_found,
        missing_links: Vec::new(),
        flattening: report.to_json(),
        subset_fallbacks: r.subset_fallbacks,
    })
}

/// The spot inks the exported pages of `d` paint within `pictures`, which are RGB. Read from the
/// pages without flattening, so text, gradients and placed artwork count too.
fn pictured_spots(
    d: &designcraft_doc::Document,
    cache: &designcraft_compose::Cache,
    opts: &PdfOptions,
    sheets: &[(usize, designcraft_geom::Rect)],
    pictures: &Pictures,
) -> Vec<String> {
    // Only a spot swatch or placed artwork paints one.
    let spots = designcraft_pdf::inks::ink_set(d).iter().any(|(_, ink)| ink.is_spot());
    if pictures.regions.is_empty() || !(spots || d.assets.values().any(|a| a.mime.contains("pdf") || a.mime.contains("postscript"))) {
        return Vec::new();
    }
    let mut names = std::collections::BTreeSet::new();
    // The spots stay spots without the job's conversion, and a profile policy that needs one goes with it.
    let live = PdfOptions { compatibility: None, standard: Standard::None, output: Default::default(), profiles: None, ..opts.clone() };
    let spreads: std::collections::BTreeSet<usize> = pictures.regions.iter().map(|(si, _)| *si).collect();
    for si in spreads {
        let Ok(pdf) = pdf_to_analyze(d, cache, &live, si) else { continue };
        for (page, (_, area)) in sheets.iter().enumerate().filter(|(_, (s, _))| *s == si) {
            let origin = area.origin().to_vec2();
            let areas: Vec<_> = pictures.regions.iter().filter(|(s, _)| *s == si).map(|(_, r)| r.rect - origin).collect();
            names.extend(designcraft_pdf::spots_within(&pdf, page, &areas));
        }
    }
    names.into_iter().collect()
}

/// The pages (from 0) of the written file `pdf` where one of `pictures` shows something that would
/// switch with a layer the picture isn't on: an object of another document layer, when the file
/// has the document's layers, or a placed PDF with layers of its own.
fn unlayered(d: &designcraft_doc::Document, pdf: &[u8], sheets: &[(usize, designcraft_geom::Rect)], pictures: &Pictures) -> Vec<usize> {
    let mut asked = std::collections::HashMap::new();
    for asset in pictures.covered.first().into_iter().flat_map(|_| d.assets.values()) {
        let layered = asset.output_bytes().is_ok_and(|out| {
            designcraft_render::is_pdf(&out.bytes) && !designcraft_pdf::page_layers(out.bytes.to_vec(), asset.page as usize).is_empty()
        });
        asked.insert(asset.id, layered);
    }
    let layered = |g: &designcraft_doc::Graphic| asked.get(&g.asset) == Some(&true);
    let shown = |page: usize, si: usize, sheet: designcraft_geom::Rect| {
        let names = std::cell::OnceCell::new();
        // A picture is on its layer in the file, if the file has the document's layers.
        let on_layer = |own: &designcraft_doc::Layer| names.get_or_init(|| designcraft_pdf::page_layers(pdf.to_vec(), page)).contains(&own.name);
        pictures.covered.iter().filter(|c| c.spread == si).any(|c| {
            let area = c.reach.intersect(sheet);
            let mixed = || crate::flattener::draws_off_layer(d, si, area, c.layer, &c.above) && d.layer(c.layer).is_some_and(on_layer);
            area.area() > 0.0 && (picture_shows(d, c, area, &layered) || mixed())
        })
    };
    sheets.iter().enumerate().filter(|(page, (si, sheet))| shown(*page, *si, *sheet)).map(|(page, _)| page).collect()
}

/// What flattening did to the exported spreads: to the PDF pages `flattened`, which show `sheets`,
/// or as `pictures`.
fn flattener_report(
    d: &designcraft_doc::Document,
    opts: &PdfOptions,
    job: &FlattenJob,
    reason: FlattenReason,
    sheets: &[(usize, designcraft_geom::Rect)],
    flattened: &[designcraft_pdf::PageFlattening],
    pictures: Option<&Pictures>,
) -> FlattenerReport {
    let exported: Vec<usize> = opts.pages.clone().unwrap_or_else(|| (0..d.page_count()).collect());
    let exported = if opts.spreads { with_their_spreads(d, &exported) } else { exported };
    let mut order = Vec::new();
    for (si, _) in sheets {
        if !order.contains(si) {
            order.push(*si);
        }
    }
    let spreads = order.into_iter().map(|si| {
        let spread = SpreadFlattening {
            spread: si,
            pages: exported.iter().filter(|p| d.page_loc(**p).is_some_and(|(s, _)| s == si)).map(|p| p.saturating_add(1)).collect(),
            settings: job.settings(si).copied(),
            ..Default::default()
        };
        match pictures {
            Some(pictures) => {
                let regions = pictures.regions.iter().filter(|(s, _)| *s == si).map(|(_, r)| *r).collect();
                crate::flattener::rgb_regions(d, regions, spread)
            }
            None => {
                let pages: Vec<_> =
                    sheets.iter().zip(flattened).filter(|((s, _), _)| *s == si).map(|((_, area), page)| (*area, page.clone())).collect();
                crate::flattener::ink_flattening(d, &pages, spread)
            }
        }
    });
    FlattenerReport { reason, spreads: spreads.collect(), exact: true, rgb_spots: Vec::new() }
}

/// The error of a cancelled export, once `should_cancel` says so.
pub(super) fn stop_if(should_cancel: &dyn Fn() -> bool) -> Result<()> {
    if should_cancel() { Err(EngineError::Other(designcraft_pdf::PdfError::Cancelled.to_string())) } else { Ok(()) }
}

/// The PDF of `opts`' pages, whose transparent areas are `flattened` pictures (if any).
fn write_print_pdf(
    d: &designcraft_doc::Document,
    cache: &designcraft_compose::Cache,
    opts: &PdfOptions,
    flattened: Option<&Pictures>,
    progress: &mut dyn FnMut(designcraft_pdf::ExportProgress),
    should_cancel: &dyn Fn() -> bool,
) -> Result<designcraft_pdf::ExportReport> {
    // A cancel is honoured before each expensive stage, not only inside the sheet loop: on a
    // large document rasterizing takes long enough that the interface would otherwise keep the
    // document frozen for work the user has already stopped.
    stop_if(should_cancel)?;
    let x1a = opts.standard.flattens();
    let mut opts = opts.clone();
    let covered: &[super::flatten::Covered] = flattened.map_or(&[], |f| &f.covered);
    let base: &designcraft_doc::Document = flattened.map_or(d, |f| &f.doc);
    progress(designcraft_pdf::ExportProgress::phase("rasterizing"));
    let (layered, layer_count) = if opts.standard == Standard::PdfA2b { rasterize_layered(base)? } else { (None, 0) };
    stop_if(should_cancel)?;
    let base2: &designcraft_doc::Document = layered.as_ref().unwrap_or(base);
    let shadows = if x1a || opts.ink_shadows { shadow_masks(base2, cache, |si| shadow_ppi(&opts, si)) } else { Default::default() };
    stop_if(should_cancel)?;
    let (fx_doc, fx_count) = rasterize_effects(base2, cache, &shadows, opts.placed_compression.as_ref());
    let interactive_fx = interactive_effects_kept(base2, &shadows);
    let undecodable = if fx_count > 0 { undecodable_in_effects(base2, &shadows) } else { Vec::new() };
    opts.shadows = std::sync::Arc::new(shadows);
    let opts = &opts;
    let doc: &designcraft_doc::Document = fx_doc.as_ref().unwrap_or(base2);
    let boxed = crate::cmd::interchange::with_pdf_boxes(doc);
    let doc: &designcraft_doc::Document = &boxed;
    let mut r =
        designcraft_pdf::export_pdf_with_report_progress_cancel(doc, cache, opts, progress, should_cancel).map_err(super::pdf_job::failure)?;
    // Flattening and effect rasterization replace placements (and drop their layer choice), so
    // warn when the exported document has fewer placements with one than the source. A flattened
    // image also shows what it covers at the PDF's default layers, even where the copy keeps the
    // placement under it. Placed PDFs still drawn as vectors apply their choice or warn themselves.
    if (layer_overrides(d) > layer_overrides(doc) || flattened_overrides(d, covered))
        && !r.warnings.iter().any(|w| w == designcraft_doc::GRAPHIC_LAYER_RENDERING_WARNING)
    {
        r.warnings.push(designcraft_doc::GRAPHIC_LAYER_RENDERING_WARNING.into());
    }
    // Transparency Blend Space: the page group of pages with transparency. CMYK print output
    // gets its CMYK page groups from the writer.
    let spreads = designcraft_pdf::sheet_spreads(doc, opts);
    let blended: Vec<bool> = spreads.iter().map(|si| doc.spreads.get(*si).is_some_and(|sp| sp.items.iter().any(|it| transparent(it)))).collect();
    if !designcraft_pdf::print_color(doc, opts) && blended.iter().any(|b| *b) {
        // An RGB export (PDF/A, sRGB Output) blends in RGB whatever the document's blend space.
        let cmyk = doc.settings.blend_space == designcraft_doc::BlendSpace::Cmyk && !designcraft_pdf::rgb_output(opts);
        match designcraft_pdf::add_blend_space(&r.bytes, &blended, cmyk) {
            Some(b) => r.bytes = b,
            None => r.warnings.push("the transparency blend space couldn't be set".into()),
        }
    }
    if fx_count > 0 {
        // Those pictures come from the renderer; flattened, their colors are in inks.
        let inks = if r.flattened.iter().any(|p| p.transparent) { ", their colors converted from RGB" } else { "" };
        r.warnings.push(format!("{fx_count} object(s) with soft effects (shadows, glows, feathers, bevels) exported as images{inks}"));
        if opts.ink_shadows {
            r.warnings.push("Spot inks in the images of soft effects print as process colours, and nothing in them overprints".into());
        }
    }
    if interactive_fx > 0 {
        r.warnings.push(format!("{interactive_fx} object(s) with buttons or form fields exported without their soft effects"));
    }
    for name in undecodable {
        let w = format!("image `{name}` could not be decoded and was skipped");
        if !r.warnings.contains(&w) {
            r.warnings.push(w);
        }
    }
    if layer_count > 0 {
        r.warnings.push(format!("{layer_count} placed PDF(s) with hidden layers exported as images"));
    }
    Ok(r)
}

/// The resolution of the shadows drawn through masks on spread `si`: that of the pictures its
/// flattening makes of them.
fn shadow_ppi(opts: &PdfOptions, si: usize) -> f64 {
    opts.flatten.get(&si).map_or(f64::from(opts.flatten_dpi), |s| f64::from(s.gradient_ppi))
}

/// The file [`print_pdf`] makes of `opts`' pages before flattening, for a report without an
/// export: the soft effects of spread `si`'s objects are rough pictures of the right size.
pub(crate) fn pdf_to_analyze(d: &designcraft_doc::Document, cache: &designcraft_compose::Cache, opts: &PdfOptions, si: usize) -> Result<Vec<u8>> {
    let rough = rasterize_effects_roughly(d, cache, si);
    let boxed = crate::cmd::interchange::with_pdf_boxes(rough.as_ref().unwrap_or(d));
    designcraft_pdf::export_pdf(&boxed, cache, opts).map_err(|e| EngineError::Other(e.to_string()))
}

/// What `file.exportPdf` refuses in `p` for the active document before it writes anything: its
/// page range (in `pageNumbering`) and options, read as the command reads them. The Export PDF
/// dialog says it before asking where to save.
pub fn check_export_pdf(s: &Session, p: &Value) -> Result<()> {
    let p = super::settings::effective_params(s, "file.exportPdf", designcraft_doc::OutputKind::PdfExport, p)?;
    document_options(&s.doc()?.doc, &p)?;
    simulates_overprint("file.exportPdf", &p).map(drop)
}

/// The PDF that File › Export PDF writes for `p`, with its warnings: the print PDF
/// ([`print_pdf`]) with its view options, timings and transitions. File › Print prints one as
/// [`pdf_report_with`] makes it.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) fn pdf_export(s: &Session, p: &Value) -> Result<PrintPdf> {
    pdf_report(s, &s.doc()?.doc, &s.cache, p)
}

/// [`pdf_export`] of `doc`: `file.package` writes its PDF of the packaged copy with it. The saved
/// flattener presets `p` may name are `s`'s.
pub(crate) fn pdf_report(s: &Session, doc: &designcraft_doc::Document, cache: &designcraft_compose::Cache, p: &Value) -> Result<PrintPdf> {
    let preset = crate::flattener::resolve_preset(s, "file.exportPdf", p.get("flatten"))?;
    pdf_report_with_progress(doc, cache, p, preset.as_ref(), &mut |_| {}, &|| false)
}

/// [`pdf_report`] with the `flatten` parameter already resolved to `preset`, reporting progress as it writes.
pub(crate) fn pdf_report_with_progress(
    doc: &designcraft_doc::Document,
    cache: &designcraft_compose::Cache,
    p: &Value,
    preset: Option<&crate::flattener::Resolved>,
    progress: &mut dyn FnMut(designcraft_pdf::ExportProgress),
    should_cancel: &dyn Fn() -> bool,
) -> Result<PrintPdf> {
    const ID: &str = "file.exportPdf";
    let inked = job_document(doc, ID, p)?;
    let (opts, _) = document_options(&inked, p)?;
    write_report(&Request { id: ID, p, preset }, &inked, cache, opts, progress, should_cancel)
}

/// The PDF `file.print` sends for `p`: [`pdf_report`] with `adjust` applied to the options read from `p`, for what
/// Export PDF has no key for. `doc` already has the job's inks ([`job_document`]), so `allSpotsToProcess` isn't
/// read here. A print job settles its inks itself: composite CMYK converts every spot but a varnish.
pub(crate) fn pdf_report_with(
    s: &Session,
    doc: &designcraft_doc::Document,
    cache: &designcraft_compose::Cache,
    p: &Value,
    adjust: impl FnOnce(&mut PdfOptions),
) -> Result<PrintPdf> {
    const ID: &str = "file.print";
    let preset = crate::flattener::resolve_preset(s, ID, p.get("flatten"))?;
    let (mut opts, _) = document_options_for(ID, doc, p)?;
    adjust(&mut opts);
    write_report(&Request { id: ID, p, preset: preset.as_ref() }, doc, cache, opts, &mut |_| {}, &|| false)
}

/// What a command asks of [`write_report`].
struct Request<'a> {
    id: &'a str,
    p: &'a Value,
    /// Its `flatten` parameter, resolved.
    preset: Option<&'a crate::flattener::Resolved>,
}

/// The PDF of `doc`, which has the job's inks, for `request`, whose options are `opts`.
fn write_report(
    &Request { id, p, preset }: &Request<'_>,
    doc: &designcraft_doc::Document,
    cache: &designcraft_compose::Cache,
    mut opts: PdfOptions,
    progress: &mut dyn FnMut(designcraft_pdf::ExportProgress),
    should_cancel: &dyn Fn() -> bool,
) -> Result<PrintPdf> {
    let pictures = !prints(id) && simulates_overprint(id, p)?;
    let p = &*as_exported(id, p);
    let job = super::pdf_options::PdfJob::parse(id, p)?;
    // Everything from here on, the reports included, goes by the objects that print.
    let scoped = std::mem::take(&mut opts.scope).document(doc);
    let prepared = super::include::prepare(&scoped, &job.include, &mut opts);
    let doc: &designcraft_doc::Document = &prepared;
    let (cat, dest) = view_options(id, p)?;
    // Spreads can be output without their transparency or with flattener settings of their own.
    let ignore = super::settings::ignore_spread_overrides(id, p)?;
    let mut flattening = crate::flattener::job(doc, preset.map(|r| &r.settings), ignore);
    let exported = flattening.document(doc, cache)?;
    let mut r = if pictures {
        // As the PDF opens: a picture can't show a layer later.
        let opened = super::pdf_job::as_opened(&exported, &opts);
        let plates = for_plates(opts.clone());
        let mut r = print_pdf_with(&opened, cache, &plates, &flattening.job, progress, should_cancel)?;
        if !flattening.job.is_empty() && !designcraft_pdf::print_color(&opened, &plates) {
            r.warnings.push(crate::cmd::print::color::FLATTENED_INKS.into());
        }
        // The spots that print as process colours, as File › Print says it.
        if let Some(note) = designcraft_pdf::inks::simulate_note(doc, str::to_owned) {
            r.warnings.insert(0, note);
        }
        progress(designcraft_pdf::ExportProgress::phase("rasterizing"));
        into_pictures(id, &opened, &plates, opts.version(), r, should_cancel)?
    } else {
        print_pdf_with(&exported, cache, &opts, &flattening.job, progress, should_cancel)?
    };
    let checked = r.bytes.len();
    r.warnings.extend(flattening.kept_warning());
    let ignored = flattening.describe(&mut r.flattening);
    if ignored > 0 {
        r.warnings.push(format!("{ignored} spread flattening override(s) were ignored (Ignore Spread Overrides)"));
    }
    if let Some(preset) = preset {
        r.flattening["preset"] = json!({"name": preset.name, "source": preset.source});
    }
    super::missing_links::report(&exported, cache, &opts, &mut r, should_cancel)?;
    let spreads = designcraft_pdf::sheet_spreads(doc, &opts);
    let mut cat = cat;
    if let Some(dest) = dest
        && let Some(first) = designcraft_pdf::first_page_ref(&r.bytes)
    {
        cat.push_str(&format!("/OpenAction[{first} 0 R{dest}]"));
    }
    if !cat.is_empty() {
        match designcraft_pdf::add_catalog_entries(&r.bytes, &cat) {
            Some(b) => r.bytes = b,
            None => r.warnings.push("the PDF view options couldn't be set".into()),
        }
    }
    // Flip pages every N seconds (presentation).
    if let Some(secs) = p.get("advanceSeconds").and_then(Value::as_f64).filter(|s| *s > 0.0) {
        let dur: Vec<Option<String>> = (0..spreads.len()).map(|_| Some(format!("/Dur {secs:.2}"))).collect();
        match designcraft_pdf::add_page_entries(&r.bytes, &dur) {
            Some(b) => r.bytes = b,
            None => r.warnings.push("page timings couldn't be set".into()),
        }
    }
    // Page transitions (each spread's first page holds them).
    let trans: Vec<Option<designcraft_doc::PageTransition>> =
        spreads.into_iter().map(|si| doc.spreads.get(si).and_then(|sp| sp.pages.first()).and_then(|pg| pg.transition)).collect();
    if trans.iter().any(Option::is_some) {
        match designcraft_pdf::add_transitions(&r.bytes, &trans) {
            Some(b) => r.bytes = b,
            None => r.warnings.push("page transitions couldn't be added to this PDF".into()),
        }
    }
    super::pdf_job::finish(&exported, cache, &opts, &job, &mut r)?;
    // What was added since the writer checked the file can miss the standard too.
    if r.bytes.len() != checked {
        for issue in designcraft_pdf::standard_issues(opts.standard, &r.bytes) {
            if !r.standard_issues.contains(&issue) {
                r.warnings.push(format!("{}: {issue}", opts.standard.label()));
                r.standard_issues.push(issue);
            }
        }
    }
    Ok(r)
}

/// The catalog entries of the interactive view options in `p` (page mode and layout) and the
/// destination the first page opens at (`view`); unknown values are refused.
fn view_options(id: &str, p: &Value) -> Result<(String, Option<&'static str>)> {
    let mut cat = String::new();
    let bookmarks_panel = flag(id, p, "bookmarksPanel", false)?;
    if flag(id, p, "fullScreen", false)? {
        cat.push_str("/PageMode/FullScreen");
    } else if bookmarks_panel {
        cat.push_str("/PageMode/UseOutlines");
    }
    match text(id, p, "pageLayout")? {
        Some("single") => cat.push_str("/PageLayout/SinglePage"),
        Some("continuous") => cat.push_str("/PageLayout/OneColumn"),
        Some("twoUp") => cat.push_str("/PageLayout/TwoPageLeft"),
        Some("twoUpCover") => cat.push_str("/PageLayout/TwoPageRight"),
        Some("twoUpContinuous") => cat.push_str("/PageLayout/TwoColumnRight"),
        Some(_) => return Err(bad(id, "`pageLayout` must be one of single, continuous, twoUp, twoUpCover, twoUpContinuous")),
        None => {}
    }
    // The first page opens with this view (pages are objects in order, so refer by index 0).
    let dest = match text(id, p, "view")? {
        None => None,
        Some("fitPage") => Some("/Fit"),
        Some("fitWidth") => Some("/FitH null"),
        Some("actual") => Some("/XYZ null null 1"),
        Some(_) => return Err(bad(id, "`view` must be one of fitPage, fitWidth, actual")),
    };
    Ok((cat, dest))
}

/// Refuses PDF options `p` that [`pdf_report`] would refuse for a document of `pages` pages,
/// without exporting: `file.package` checks them before it writes anything. A refusal names command `id`.
pub(crate) fn check_pdf_options(s: &Session, id: &str, p: &Value, pages: usize) -> Result<()> {
    options_for(id, p, pages)?;
    flatten_settings(s, id, p)?;
    view_options(id, p)?;
    Ok(())
}

/// [`check_pdf_options`] with the options only an export has, not the PDF of a print job.
pub(crate) fn check_export_options(s: &Session, id: &str, p: &Value, pages: usize) -> Result<()> {
    check_pdf_options(s, id, p, pages)?;
    simulates_overprint(id, p).map(drop)
}

#[cfg(test)]
mod tagged_tests {
    use serde_json::json;

    use crate::Session;

    #[test]
    fn tagged_pdf_has_structure_and_alt_text() {
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        s.execute("frame.create", &json!({"rect": [72, 72, 400, 300], "content": "text", "text": "Hello"})).unwrap();
        let r = s.execute("frame.create", &json!({"rect": [72, 320, 200, 420]})).unwrap();
        s.execute("object.altText", &json!({"text": "A plain box", "ids": [r["id"]]})).unwrap();
        let pdf = |s: &mut Session, tagged: bool| {
            let b64 = s.execute("file.exportPdf", &json!({"tagged": tagged})).unwrap()["base64"].as_str().unwrap().to_string();
            String::from_utf8_lossy(&crate::cmd::file::base64_decode(&b64)).into_owned()
        };
        let t = pdf(&mut s, true);
        assert!(t.contains("/StructTreeRoot") && t.contains("/Figure") && t.contains("A plain box"), "tagged");
        assert!(t.contains("/P") && t.contains("/MarkInfo"));
        assert!(!pdf(&mut s, false).contains("/StructTreeRoot"));
    }
}

#[cfg(test)]
mod variable_font_tests {
    use serde_json::json;

    use crate::Session;

    #[test]
    fn variable_font_instance_exports_to_pdf() {
        let Ok(data) = std::fs::read("/System/Library/Fonts/Supplemental/Skia.ttf") else {
            return;
        };
        designcraft_fonts::FontDb::global().add_font(data);
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        let r = s.execute("frame.create", &json!({"rect": [72, 72, 400, 300], "content": "text", "text": "Variable"})).unwrap();
        s.execute("text.select", &json!({"story": r["story"], "anchor": 0, "focus": 8})).unwrap();
        s.execute("type.char", &json!({"fontFamily": "Skia", "fontStyle": "Black"})).unwrap();
        let out = s.execute("file.exportPdf", &json!({})).unwrap();
        assert!(out["bytes"].as_u64().unwrap() > 1000);
        let fonts = s.execute("font.list", &json!({})).unwrap();
        assert!(fonts.to_string().contains("Black"), "{fonts}");
    }
}

#[cfg(test)]
mod placed_pdf_print_tests {
    use serde_json::json;

    use crate::Session;
    use crate::cmd::{base64_decode, base64_encode};

    /// A one-page PDF 1.7 with a black box, as VectorCraft writes a logo.
    fn logo() -> Vec<u8> {
        let mut s = Session::new();
        s.execute("file.new", &json!({"width": 100, "height": 50})).unwrap();
        s.execute("frame.create", &json!({"rect": [10, 10, 90, 40]})).unwrap();
        s.execute("object.fill", &json!({"swatch": "[Black]"})).unwrap();
        let r = s.execute("file.exportPdf", &json!({})).unwrap();
        base64_decode(r["base64"].as_str().unwrap())
    }

    fn page_with(pdf: &[u8]) -> Session {
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        s.execute("file.place", &json!({"base64": base64_encode(pdf), "name": "logo.pdf", "x": 72, "y": 72})).unwrap();
        s
    }

    /// A placed PDF 1.7 failed the PDF/X-4 (PDF 1.6) export with
    /// "PDF writer error: Pdf(PdfDocument(PdfDocumentRepr { .. }), VersionMismatch(Pdf17), None)".
    #[test]
    fn pdf_17_placed_in_pdfx4() {
        let logo = logo();
        assert!(logo.starts_with(b"%PDF-1.7"));
        let mut s = page_with(&logo);
        let r = s.execute("file.exportPdf", &json!({"standard": "x4"})).unwrap();
        assert!(r["warnings"].to_string().contains("logo.pdf: a PDF 1.7 placed in a PDF 1.6 file"), "{}", r["warnings"]);
        assert!(base64_decode(r["base64"].as_str().unwrap()).starts_with(b"%PDF-1.6"));
        // PDF 2.0 can't simply be relabelled: the export fails and names the file.
        let mut v20 = logo.clone();
        v20[5..8].copy_from_slice(b"2.0");
        let mut s = page_with(&v20);
        let e = s.execute("file.exportPdf", &json!({"standard": "x4"})).unwrap_err().to_string();
        assert!(e.contains("logo.pdf is PDF 2.0") && e.contains("PDF 1.6"), "{e}");
    }

    /// A one-page PDF with a black box whose catalog says `/Version /1.7`, as TCPDF writes it.
    fn catalog_v17(header: &str) -> Vec<u8> {
        let content = "0 0 0 1 k 0 0 200 200 re f";
        let mut pdf = format!("{header}\n").into_bytes();
        let mut offsets = Vec::new();
        for body in [
            "<</Type/Catalog/Pages 2 0 R/Version /1.7>>".to_owned(),
            "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_owned(),
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]/Contents 4 0 R/Resources<<>>>>".to_owned(),
            format!("<</Length {}>>\nstream\n{content}\nendstream", content.len()),
        ] {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", offsets.len()).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f\r\n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n\r\n").as_bytes());
        }
        pdf.extend_from_slice(format!("trailer\n<</Size 5/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n").as_bytes());
        pdf
    }

    /// A placed PDF whose catalog `/Version /1.7` overrides its header failed the PDF/X-4 export
    /// with "logo.pdf is PDF 1.7", though a 1.7 header alone is relabelled (#907).
    #[test]
    fn catalog_version_17_placed_in_pdfx4() {
        for header in ["%PDF-1.7", "%PDF-1.4"] {
            let pdf = catalog_v17(header);
            assert_eq!(hayro_syntax::Pdf::new(pdf.clone()).unwrap().version(), hayro_syntax::PdfVersion::Pdf17);
            let mut s = page_with(&pdf);
            let r = s.execute("file.exportPdf", &json!({"standard": "x4"})).unwrap_or_else(|e| panic!("{header}: {e}"));
            assert!(r["warnings"].to_string().contains("logo.pdf: a PDF 1.7 placed in a PDF 1.6 file"), "{}", r["warnings"]);
            let out = base64_decode(r["base64"].as_str().unwrap());
            assert!(out.starts_with(b"%PDF-1.6"));
            assert_eq!(hayro_syntax::Pdf::new(out).unwrap().version(), hayro_syntax::PdfVersion::Pdf16);
        }
    }
}

#[cfg(test)]
mod print_group_tests {
    use serde_json::json;

    use crate::Session;
    use crate::cmd::{base64_decode, base64_encode};

    /// A one-page PDF 1.7 with a black box at 50 %, which has no transparency group of its own.
    fn logo() -> Vec<u8> {
        let content = "/G gs 0 0 0 1 k 10 10 80 30 re f";
        let objects = [
            "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
            "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_owned(),
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 50]/Contents 4 0 R/Resources<</ExtGState<</G<</ca 0.5>>>>>>>>".to_owned(),
            format!("<</Length {}>>\nstream\n{content}\nendstream", content.len()),
        ];
        let (mut out, mut xref) = ("%PDF-1.7\n".to_owned(), "xref\n0 5\n0000000000 65535 f \n".to_owned());
        for (i, body) in objects.iter().enumerate() {
            xref += &format!("{:010} 00000 n \n", out.len());
            out += &format!("{} 0 obj\n{body}\nendobj\n", i + 1);
        }
        let at = out.len();
        (out + &xref + &format!("trailer\n<</Size 5/Root 1 0 R>>\nstartxref\n{at}\n%%EOF\n")).into_bytes()
    }

    fn page_with(pdf: &[u8]) -> Session {
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        s.execute("file.place", &json!({"base64": base64_encode(pdf), "name": "logo.pdf", "x": 72, "y": 72})).unwrap();
        s
    }

    /// RGB exports (Output into sRGB, PDF/A) blend in RGB, also in a document that blends in CMYK.
    #[test]
    fn rgb_exports_blend_in_rgb() {
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        s.execute("edit.transparencyBlendSpace", &json!({"space": "cmyk"})).unwrap();
        s.execute("frame.create", &json!({"rect": [10, 10, 90, 40]})).unwrap();
        s.execute("object.fill", &json!({"swatch": "[Black]"})).unwrap();
        s.execute("object.opacity", &json!({"opacity": 0.5})).unwrap();
        let groups = |s: &mut Session, p: serde_json::Value| {
            let r = s.execute("file.exportPdf", &p).unwrap();
            let t = String::from_utf8_lossy(&base64_decode(r["base64"].as_str().unwrap())).into_owned();
            (t.contains("/S/Transparency/CS/DeviceCMYK"), t.contains("/S/Transparency/CS/DeviceRGB"))
        };
        assert!(groups(&mut s, json!({})).0, "print output blends in CMYK");
        let srgb = json!({"output": {"conversion": "destination", "destination": designcraft_color::cms::SRGB}});
        assert_eq!(groups(&mut s, srgb), (false, true), "sRGB: (CMYK group, RGB group)");
        assert_eq!(groups(&mut s, json!({"standard": "a2b"})), (false, true), "PDF/A: (CMYK group, RGB group)");
    }

    /// The transparency group of a placed PDF with transparency blends in CMYK in a print document
    /// and in RGB in a screen one.
    #[test]
    fn print_transparency_groups_blend_in_cmyk() {
        let mut s = page_with(&logo());
        let text = |s: &mut Session| {
            let r = s.execute("file.exportPdf", &json!({"compressImages": false})).unwrap();
            String::from_utf8_lossy(&base64_decode(r["base64"].as_str().unwrap())).into_owned()
        };
        let t = text(&mut s);
        // The placed page's group inherits the page group, which blends in CMYK.
        assert!(t.contains("/Group<</Type/Group/S/Transparency/I true>>"), "placed page group without a blending space");
        assert!(t.contains("/Group<</Type/Group/S/Transparency/CS/DeviceCMYK>>"), "CMYK page group");
        assert!(!t.contains("DeviceRGB"), "no RGB left");
        assert!(!designcraft_pdf::has_rgb_groups(t.as_bytes()));
        // The file still reads, with the same page.
        let r = s.execute("file.exportPdf", &json!({})).unwrap();
        let bytes = base64_decode(r["base64"].as_str().unwrap());
        assert_eq!(hayro_syntax::Pdf::new(bytes).unwrap().pages().len(), 1);
        // An RGB blend space keeps RGB groups.
        s.execute("edit.transparencyBlendSpace", &json!({"space": "rgb"})).unwrap();
        let t = text(&mut s);
        assert!(t.contains("/CS/DeviceRGB") && designcraft_pdf::has_rgb_groups(t.as_bytes()));
    }
}

#[cfg(test)]
mod page_list_tests {
    use serde_json::{Value, json};

    use crate::Session;

    fn doc(pages: u64) -> Session {
        let mut s = Session::new();
        s.execute("file.new", &json!({"width": 200, "height": 200, "pages": pages, "facingPages": false, "margins": 0})).unwrap();
        s
    }

    /// The same selection written two ways exported different files: `"2,2"` is one page, because
    /// the range reader keeps the first of a repeat, while `[2, 2]` was two copies of page 2.
    /// The list says which pages to export, not how many times.
    #[test]
    fn a_page_named_twice_is_exported_once_either_way() {
        // Other tests change the process-wide colour settings, and two exports have to be made with the same.
        let _settings = crate::colormgmt::lock_settings();
        let mut s = doc(4);
        for (pages, want) in [
            (json!("2,2"), 1),
            (json!([2, 2]), 1),
            (json!([2, 2, 2]), 1),
            (json!("2-2,2"), 1),
            (json!([1, 2, 1]), 2),
            (json!("1,2,1"), 2),
            (json!([4, 1]), 2),
            (json!("4,1"), 2),
            (json!("all"), 4),
        ] {
            let r = s.execute("file.exportPdf", &json!({"pages": pages.clone()})).unwrap();
            assert_eq!(r["pages"].as_u64(), Some(want), "pdf {pages}");
            let r = s.execute("file.exportPptx", &json!({"pages": pages.clone()})).unwrap();
            assert_eq!(r["slides"].as_u64(), Some(want), "pptx {pages}");
        }
        // The two forms now agree byte for byte, and the pages come out in the document's order
        // whichever order the list names them in (which is how the export already behaved).
        // A fixed creation time: exports a second apart would differ in their dates.
        let mut file = |pages: Value| {
            let r = s.execute("file.exportPdf", &json!({"pages": pages, "created": 0})).unwrap();
            r["base64"].as_str().unwrap_or_default().to_string()
        };
        assert_eq!(file(json!([4, 1])), file(json!("4,1")), "the array and the string agree");
        assert_eq!(file(json!([4, 1])), file(json!([1, 4])), "pages 1 and 4, in the document's order");
        assert_eq!(file(json!([2, 2])), file(json!("2")), "a repeat is the single page");
        // A page that does not exist is still refused, and an empty list still exports nothing.
        assert!(s.execute("file.exportPdf", &json!({"pages": [5]})).is_err());
        assert!(s.execute("file.exportPdf", &json!({"pages": []})).is_err());
    }

    /// A PDF leaves out the pages on hidden spreads, says how many, and is refused when no page is left.
    #[test]
    fn pages_on_hidden_spreads_stay_out_of_a_pdf() {
        let mut s = doc(3);
        let d = std::sync::Arc::make_mut(&mut s.active_mut().unwrap().doc);
        std::sync::Arc::make_mut(&mut d.spreads[1]).hidden = true;
        for (params, pages, skipped) in [
            (json!({}), 2, json!(1)),
            (json!({"pages": "1-2"}), 1, json!(1)),
            (json!({"pages": "3"}), 1, Value::Null),
            (json!({"includeHiddenSpreads": true}), 3, Value::Null),
        ] {
            let r = s.execute("file.exportPdf", &params).unwrap();
            assert_eq!((&r["pages"], &r["skippedHidden"]), (&json!(pages), &skipped), "{params}");
        }
        assert!(s.execute("file.exportPdf", &json!({"pages": "2"})).unwrap_err().to_string().contains("hidden spread"));
    }
}

#[cfg(test)]
mod overset_tests {
    use serde_json::json;

    use crate::Session;

    /// A page-based export leaves out the text its frames have no room for, and said nothing
    /// about it: an imported 58-page form lost whole sentences — a data-consent clause, a
    /// statutory rule, the last row of two tables — with `warnings` empty while preflight
    /// reported 19 overset stories (#1465).
    #[test]
    fn an_export_warns_about_the_text_the_pages_had_no_room_for() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"width": 300, "height": 200, "pages": 2, "facingPages": false, "margins": 0})).unwrap();
        let text = "First line is visible.\nSecond paragraph does not fit: this sentence carries the legal notice and must not vanish from the PDF without a warning.";
        let frame = s.execute("frame.create", &json!({"rect": [20, 20, 280, 60], "content": "text", "text": text})).unwrap();
        let (id, sid) = (frame["id"].as_u64().unwrap(), frame["story"].clone());

        // What preflight says about the same frame, for the warning to agree with.
        let issues = s.execute("preflight.run", &json!({})).unwrap();
        let overset = issues["issues"].as_array().unwrap().iter().find(|i| i["kind"] == "overset").expect("preflight reports it").clone();
        assert_eq!(overset["message"], "Overset text: 76 characters");

        for command in ["file.exportPdf", "file.exportPptx"] {
            let r = s.execute(command, &json!({})).unwrap();
            let warnings = r["warnings"].as_array().expect("warnings").clone();
            let about: Vec<&str> = warnings.iter().filter_map(|w| w.as_str()).filter(|w| w.contains("not in the export")).collect();
            assert_eq!(about.len(), 1, "{command}: {warnings:?}");
            let w = about[0];
            assert!(w.contains("page 1"), "{command}: the page it is on: {w}");
            assert!(w.contains("76 character"), "{command}: the count preflight gives: {w}");
            assert!(w.contains(&format!("frame {id}")), "{command}: the frame: {w}");
        }

        // The pages being exported are the ones reported on: page 2 has no overset frame.
        let r = s.execute("file.exportPdf", &json!({"pages": [2]})).unwrap();
        assert_eq!(r["warnings"], json!([]), "{r}");

        // A reflowable export carries the whole story, so it has nothing to report.
        let r = s.execute("file.exportHtml", &json!({})).unwrap();
        assert_eq!(r["warnings"], json!([]), "{r}");
        assert!(r["text"].as_str().unwrap().contains("must not vanish"), "the HTML has the text the PDF left out");

        // `overset` is the index where the text stops fitting; `oversetChars` is how much is left,
        // which is the number preflight reports. The two were read as the same thing.
        let story = s.execute("story.get", &json!({"story": sid})).unwrap();
        assert_eq!(story["overset"], json!(68), "{story}");
        assert_eq!(story["oversetChars"], json!(76), "{story}");

        // A frame the text fits: nothing about its pages is reported.
        let mut s = Session::new();
        s.execute("file.new", &json!({"width": 300, "height": 200, "pages": 1, "facingPages": false, "margins": 0})).unwrap();
        let frame = s.execute("frame.create", &json!({"rect": [20, 20, 280, 180], "content": "text", "text": "Short."})).unwrap();
        for command in ["file.exportPdf", "file.exportPptx"] {
            // Nothing overflows here, so nothing should be reported *about the pages*. The PPTX
            // export also says that fonts are not embedded (they are opt-in, as PowerPoint's own
            // default), which is a separate note: keep this assertion to the page reports.
            let r = s.execute(command, &json!({})).unwrap();
            let about: Vec<&serde_json::Value> =
                r["warnings"].as_array().unwrap().iter().filter(|w| w.as_str().is_some_and(|w| w.contains("not in the export"))).collect();
            assert!(about.is_empty(), "{command}: {r}");
        }
        let story = s.execute("story.get", &json!({"story": frame["story"].clone()})).unwrap();
        assert!(story["overset"].is_null() && story["oversetChars"].is_null(), "{story}");
    }

    /// A sheet draws its spread's items without asking which page each one sits on, so a frame
    /// straddling two pages is drawn, in part, on both. Choosing the page by the frame's centre
    /// alone meant a frame centred on a page the export leaves out had its warning dropped while
    /// the part on an exported page went into the file (#1493 review).
    #[test]
    fn an_export_warns_about_a_frame_that_only_crosses_into_one_of_its_pages() {
        let mut s = Session::new();
        // Facing pages, so pages 2 and 3 are one spread and a frame can straddle their boundary.
        s.execute("file.new", &json!({"width": 300, "height": 200, "pages": 4, "facingPages": true, "margins": 0})).unwrap();
        let text = "First line is visible.\nSecond paragraph does not fit: this sentence carries the legal notice and must not vanish from the PDF without a warning.";
        // Spread 1 is pages 2-3; its page 2 runs x 0..300 and page 3 runs x 300..600. The frame
        // is centred on page 3 and reaches back over the boundary into page 2.
        let frame = json!({"spread": 1, "rect": [260, 20, 420, 60], "content": "text", "text": text});
        let id = s.execute("frame.create", &frame).unwrap()["id"].as_u64().unwrap();

        let about = |s: &mut Session, pages: serde_json::Value| {
            let params = if pages.is_null() { json!({}) } else { json!({"pages": pages}) };
            let r = s.execute("file.exportPdf", &params).unwrap();
            let ws = r["warnings"].as_array().cloned().unwrap_or_default();
            ws.iter().filter_map(|w| w.as_str()).filter(|w| w.contains("not in the export")).map(str::to_owned).collect::<Vec<_>>()
        };

        // The whole document: reported once, at the page the frame is centred on.
        let all = about(&mut s, serde_json::Value::Null);
        assert_eq!(all.len(), 1, "{all:?}");
        assert!(all[0].contains("page 3") && all[0].contains(&format!("frame {id}")), "{}", all[0]);

        // Exporting page 3 alone: the centre page, reported as before.
        let three = about(&mut s, json!([3]));
        assert_eq!(three.len(), 1, "{three:?}");
        assert!(three[0].contains("page 3"), "{}", three[0]);

        // Exporting page 2 alone: the frame's centre is on page 3, which is not in the export --
        // but part of the frame is drawn on page 2, so it is still reported, and the page named is
        // one the export has.
        let two = about(&mut s, json!([2]));
        assert_eq!(two.len(), 1, "a frame crossing into page 2 is reported: {two:?}");
        assert!(two[0].contains("page 2"), "and the page it names is an exported one: {}", two[0]);
        assert!(two[0].contains(&format!("frame {id}")), "{}", two[0]);

        // A page the frame does not reach at all: nothing to say.
        assert_eq!(about(&mut s, json!([4])), Vec::<String>::new());
    }

    /// `overset` indexes `text` in UTF-8 bytes, not characters: a client that slices a JavaScript
    /// string at it cuts the wrong place once the text is not ASCII (noted in review).
    #[test]
    fn overset_is_a_byte_offset_into_the_text() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"width": 300, "height": 200, "pages": 1, "facingPages": false, "margins": 0})).unwrap();
        // Accented letters are two bytes each, so the byte offset runs ahead of the character index.
        let text = "Réservé à l'évaluation détaillée des éléments.\nCette phrase dépasse le cadre et n'est pas dans le PDF exporté du tout.";
        let frame = s.execute("frame.create", &json!({"rect": [20, 20, 280, 40], "content": "text", "text": text})).unwrap();
        let story = s.execute("story.get", &json!({"story": frame["story"].clone()})).unwrap();
        let at = story["overset"].as_u64().expect("it oversets") as usize;
        assert!(text.is_char_boundary(at), "a byte offset that splits no character: {at}");
        assert!(at > text[..at].chars().count(), "ahead of the character index: {at} bytes, {} characters", text[..at].chars().count());
        // And `oversetChars` counts characters, which is why the two numbers differ.
        assert_eq!(story["oversetChars"], json!(text[at..].chars().count()), "{story}");
    }

    /// A parent page's frame is composed once per page that shows it: its page number marker is
    /// that page's, so the same frame fits on page 1 and oversets on page 10 -- and a parent page
    /// no exported page uses puts nothing in the file to be missing. Composing it once with no
    /// page reported neither: every selection got the same unpaged warning (noted in review).
    #[test]
    fn a_parent_frame_is_checked_on_the_pages_that_show_it() {
        let about = |r: &serde_json::Value| -> Vec<String> {
            r["warnings"]
                .as_array()
                .map(|w| w.iter().filter_map(|w| w.as_str()).filter(|w| w.contains("not in the export")).map(str::to_string).collect())
                .unwrap_or_default()
        };

        // A parent page that only page 1 uses.
        let mut s = Session::new();
        s.execute("file.new", &json!({"width": 300, "height": 200, "pages": 2, "facingPages": false, "margins": 0})).unwrap();
        s.execute("layout.pages.applyParent", &json!({"pages": [1], "parent": null})).unwrap();
        let text = "First line is visible.\nSecond paragraph does not fit: this sentence carries the legal notice and must not vanish from the PDF without a warning.";
        let frame = s
            .execute("frame.create", &json!({"spread": {"kind": "parent", "index": 0}, "rect": [20, 20, 280, 60], "content": "text", "text": text}))
            .unwrap();
        let id = frame["id"].as_u64().unwrap();

        let w = about(&s.execute("file.exportPdf", &json!({"pages": [1]})).unwrap());
        assert_eq!(w.len(), 1, "page 1 shows the parent: {w:?}");
        assert!(w[0].contains("page 1") && w[0].contains(&format!("frame {id}")) && w[0].contains("76 character"), "{}", w[0]);

        // Page 2 has no parent, so nothing of that frame is in its export to be missing.
        let r = s.execute("file.exportPdf", &json!({"pages": [2]})).unwrap();
        assert!(about(&r).is_empty(), "page 2 does not use the parent: {r}");

        // Page-dependent text: the marker is one digit up to page 9 and two from page 10, and the
        // wider line no longer fits. 112 pt is the width where that is the only difference.
        let mut s = Session::new();
        s.execute("file.new", &json!({"width": 300, "height": 200, "pages": 12, "facingPages": false, "margins": 0})).unwrap();
        let text = format!("Continued on page {}", designcraft_doc::story::PAGE_NUMBER);
        s.execute("frame.create", &json!({"spread": {"kind": "parent", "index": 0}, "rect": [20, 20, 132, 36], "content": "text", "text": text}))
            .unwrap();

        for page in [1, 9] {
            let r = s.execute("file.exportPdf", &json!({"pages": [page]})).unwrap();
            assert!(about(&r).is_empty(), "page {page} fits one digit: {r}");
        }
        let w = about(&s.execute("file.exportPdf", &json!({"pages": [10]})).unwrap());
        assert_eq!(w.len(), 1, "two digits do not fit: {w:?}");
        assert!(w[0].contains("page 10"), "{}", w[0]);

        // The whole document: one line naming every page it happens on, not one line per page.
        let w = about(&s.execute("file.exportPdf", &json!({})).unwrap());
        assert_eq!(w.len(), 1, "one line for the story: {w:?}");
        assert!(w[0].starts_with("pages 10, 11, 12:"), "{}", w[0]);
    }

    /// A spread export puts the whole spread on the sheet, so choosing one page of it exports its
    /// partner too -- and that partner's overset is just as absent from the file. Reporting only
    /// the pages that were named left it unmentioned (noted in review of #1465).
    #[test]
    fn a_spread_export_warns_about_the_pages_it_takes_with_it() {
        let mut s = Session::new();
        // Facing pages: 2 and 3 share a spread, 1 is the cover on its own.
        s.execute("file.new", &json!({"width": 200, "height": 200, "pages": 4, "facingPages": true, "margins": 0})).unwrap();
        let text = "First line is visible.\nSecond paragraph does not fit: this sentence carries the legal notice and must not vanish from the PDF without a warning.";
        // A frame on page 3, whose text does not fit it. `frame.create` takes a spread and
        // spread coordinates, so page 3's own bounds say where to put it.
        let (si, b) = {
            let d = &s.active().expect("a document").doc;
            let (si, pi) = d.page_loc(2).expect("page 3 is there");
            (si, d.spreads[si].pages[pi].bounds())
        };
        let rect = json!([b.x0 + 20.0, b.y0 + 20.0, b.x0 + 180.0, b.y0 + 60.0]);
        let frame = s.execute("frame.create", &json!({"spread": si, "rect": rect, "content": "text", "text": text})).unwrap();
        let id = frame["id"].as_u64().unwrap();
        let about = |r: &serde_json::Value| -> Vec<String> {
            r["warnings"]
                .as_array()
                .map(|w| w.iter().filter_map(|w| w.as_str()).filter(|w| w.contains("not in the export")).map(str::to_string).collect())
                .unwrap_or_default()
        };

        // Page by page, choosing page 2 reports nothing: page 2 holds no overset frame.
        let r = s.execute("file.exportPdf", &json!({"pages": [2]})).unwrap();
        assert!(about(&r).is_empty(), "page 2 alone has nothing to report: {r}");

        // As spreads, choosing page 2 exports page 3 with it, so page 3's overset is reported.
        let r = s.execute("file.exportPdf", &json!({"pages": [2], "spreads": true})).unwrap();
        let w = about(&r);
        assert_eq!(w.len(), 1, "the page that came along is reported too: {r}");
        assert!(w[0].contains("page 3") && w[0].contains(&format!("frame {id}")), "{}", w[0]);

        // And a page on another spread entirely is still not reported.
        let r = s.execute("file.exportPdf", &json!({"pages": [1], "spreads": true})).unwrap();
        assert!(about(&r).is_empty(), "the cover's spread holds no overset frame: {r}");
    }

    /// Plain print exports attach `/DefaultCMYK` without `/OutputIntents`, PDF/X-4 keeps both
    /// cleanly, and PDF/X-1a omits `/DefaultCMYK`.
    #[test]
    fn export_pdf_command_attaches_default_cmyk_according_to_standard() {
        // PDF/X-1a takes the working CMYK space's profile only as ICC v2, which other tests' spaces aren't.
        let _settings = crate::colormgmt::lock_settings();
        let mut s = Session::new();
        s.execute("file.new", &json!({"intent": "print"})).unwrap();
        s.execute("frame.create", &json!({"rect": [36, 36, 200, 200]})).unwrap();
        s.execute("swatch.create", &json!({"name": "Slate", "color": {"c": 42.5, "m": 17.5, "y": 16.0, "k": 7.1}})).unwrap();
        s.execute("object.fill", &json!({"swatch": "Slate"})).unwrap();

        let export = |s: &mut Session, extra: serde_json::Value| {
            let res = s.execute("file.exportPdf", &extra).unwrap();
            let raw = crate::cmd::base64_decode(res["base64"].as_str().unwrap());
            (raw, res["warnings"].clone())
        };

        let (plain, plain_w) = export(&mut s, json!({"tagged": true}));
        assert_eq!(plain_w, json!([]), "plain export warnings: {plain_w}");
        let plain_text = String::from_utf8_lossy(&plain);
        assert!(plain_text.contains("/DefaultCMYK ["), "plain export must carry /DefaultCMYK");
        assert!(!plain_text.contains("/OutputIntents"), "plain export must not carry /OutputIntents");

        let (x4, x4_w) = export(&mut s, json!({"standard": "x4"}));
        assert_eq!(x4_w, json!([]), "PDF/X-4 warnings: {x4_w}");
        let x4_text = String::from_utf8_lossy(&x4);
        assert!(x4_text.contains("/DefaultCMYK ["), "PDF/X-4 export must carry /DefaultCMYK");
        assert!(x4_text.contains("/OutputIntents"), "PDF/X-4 export must keep /OutputIntents");

        let (x1a, _) = export(&mut s, json!({"standard": "x1a"}));
        let x1a_text = String::from_utf8_lossy(&x1a);
        assert!(!x1a_text.contains("/DefaultCMYK"), "PDF/X-1a must not carry ICCBased DefaultCMYK");
    }
}

#[cfg(test)]
mod missing_glyph_tests {
    use serde_json::json;

    use crate::Session;

    fn boxes(s: &mut Session, params: serde_json::Value) -> Vec<String> {
        let r = s.execute("file.exportPdf", &params).unwrap();
        let ws = r["warnings"].as_array().cloned().unwrap_or_default();
        ws.iter().filter_map(|w| w.as_str()).filter(|w| w.contains("missing-glyph")).map(str::to_owned).collect()
    }

    /// Hindi set in a font with no Devanagari exported as a page of boxes with `warnings` empty,
    /// so a script could not tell anything was wrong; preflight listed the same characters (#3339).
    #[test]
    fn an_export_warns_about_characters_drawn_as_missing_glyph_boxes() {
        // Some font has them, for when fallback fonts are on.
        designcraft_fonts::FontDb::global().add_font(designcraft_fonts::testing::font_with("DC Test Export Glyph Helper", &['न', 'म']).unwrap());
        let mut s = Session::new();
        s.execute("file.new", &json!({"width": 300, "height": 200, "pages": 2, "facingPages": false, "margins": 0})).unwrap();
        let id =
            s.execute("frame.create", &json!({"rect": [20, 20, 280, 180], "content": "text", "text": "Hello नमन"})).unwrap()["id"].as_u64().unwrap();

        let all = boxes(&mut s, json!({}));
        assert_eq!(all.len(), 1, "{all:?}");
        let w = &all[0];
        assert!(w.contains("page 1") && w.contains(&format!("frame {id}")), "where: {w}");
        assert!(w.contains('न') && w.contains('म') && !w.contains("Hello"), "which characters: {w}");

        // Page 2 has no boxes on it.
        assert!(boxes(&mut s, json!({"pages": [2]})).is_empty());

        // Drawn from a fallback font, they are not boxes.
        s.execute("document.preferences", &json!({"glyphFallback": true})).unwrap();
        assert!(boxes(&mut s, json!({})).is_empty());
    }

    /// A nonprinting frame is not in the PDF, so its boxes aren't either (#3935 review).
    #[test]
    fn a_frame_the_pdf_leaves_out_is_not_reported() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"width": 300, "height": 200, "pages": 1, "facingPages": false, "margins": 0})).unwrap();
        let id = s.execute("frame.create", &json!({"rect": [20, 20, 280, 180], "content": "text", "text": "नमन"})).unwrap()["id"].clone();
        assert_eq!(boxes(&mut s, json!({})).len(), 1, "drawn, so reported");
        s.execute("selection.set", &json!({"ids": [id]})).unwrap();
        s.execute("object.attributes", &json!({"nonprinting": true})).unwrap();
        let w = boxes(&mut s, json!({}));
        assert!(w.is_empty(), "nonprinting: not in the PDF: {w:?}");
    }

    /// A frame anchored in text is drawn where its host frame is; `Document::find` has no anchored
    /// frames, so its boxes went unreported (#3935 review).
    #[test]
    fn an_anchored_frame_is_reported_on_its_host_frames_page() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"width": 300, "height": 200, "pages": 2, "facingPages": false, "margins": 0})).unwrap();
        // Spread 1 is page 2: one page a spread.
        let host = s.execute("frame.create", &json!({"spread": 1, "rect": [20, 20, 280, 180], "content": "text", "text": "Before after."})).unwrap();
        let inner = s.execute("frame.create", &json!({"rect": [20, 20, 120, 60], "content": "text", "text": "नमन"})).unwrap()["id"].as_u64().unwrap();
        s.execute("anchored.insert", &json!({"ids": [inner], "story": host["story"], "pos": 7})).unwrap();
        let w = boxes(&mut s, json!({}));
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].contains("page 2") && w[0].contains(&format!("frame {inner}")), "{}", w[0]);
        assert!(boxes(&mut s, json!({"pages": [1]})).is_empty(), "page 1 has neither frame");
    }

    /// A parent frame's section marker is the section's text on each page that shows it. Checked
    /// once with no page, it was the Latin placeholder, and a Hindi marker went unreported (#3935
    /// review).
    #[test]
    fn a_parent_frame_is_checked_with_each_pages_text() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"width": 300, "height": 200, "pages": 2, "facingPages": false, "margins": 0})).unwrap();
        let marker = designcraft_doc::story::SECTION_MARKER.to_string();
        s.execute("frame.create", &json!({"spread": {"kind": "parent", "index": 0}, "rect": [20, 20, 280, 60], "content": "text", "text": marker}))
            .unwrap();
        s.execute("layout.section", &json!({"page": 2, "marker": "नमन"})).unwrap();
        let w = boxes(&mut s, json!({}));
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].contains("page 2") && !w[0].contains("page 1") && w[0].contains('न'), "only page 2's section is Hindi: {}", w[0]);

        // Page 2 hides its parent's items, so its marker is not in the PDF (#3935 review).
        std::sync::Arc::make_mut(&mut std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().doc).spreads[1]).pages[0].show_parent_items = false;
        let w = boxes(&mut s, json!({}));
        assert!(w.is_empty(), "{w:?}");
    }

    /// A frame anchored in a parent page's text is drawn on the pages that show that parent
    /// page; its host's position on the parent spread named no page (#3935 review).
    #[test]
    fn a_frame_anchored_on_a_parent_page_is_reported_on_the_pages_that_show_it() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"width": 300, "height": 200, "pages": 2, "facingPages": false, "margins": 0})).unwrap();
        let parent = json!({"kind": "parent", "index": 0});
        let host =
            s.execute("frame.create", &json!({"spread": parent, "rect": [20, 20, 280, 180], "content": "text", "text": "Before after."})).unwrap();
        let inner = s.execute("frame.create", &json!({"rect": [20, 20, 120, 60], "content": "text", "text": "नमन"})).unwrap()["id"].as_u64().unwrap();
        s.execute("anchored.insert", &json!({"ids": [inner], "story": host["story"], "pos": 7})).unwrap();
        let w = boxes(&mut s, json!({}));
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].contains("pages 1, 2") && w[0].contains(&format!("frame {inner}")), "{}", w[0]);
    }
}

#[cfg(test)]
mod compression_option_tests {
    use designcraft_pdf::{CompressionSettings, Downsample, ImageCodec, JpegQuality, MonoCodec};
    use serde_json::json;

    use super::options;

    /// `compression` per class through craft-pdf's model: a threshold of 1.5 × the target when
    /// only the target is given; bad values are errors that name their key.
    #[test]
    fn compression_parameter() {
        let o = options(&json!({}), 1).unwrap();
        assert_eq!(o.compression, CompressionSettings::default());
        assert!(o.compress, "content streams are compressed by default");
        let o = options(
            &json!({"compression": {
                "color": {"downsample": "bicubic", "ppi": 300, "abovePpi": 450, "compression": "jpeg", "quality": "high"},
                "gray": {"downsample": "average", "ppi": 150, "compression": "jpeg", "quality": "medium"},
                "mono": {"downsample": "subsample", "ppi": 1200, "abovePpi": 1800, "compression": "zip"},
                "compressText": false
            }}),
            1,
        )
        .unwrap();
        let c = &o.compression;
        assert_eq!((c.color.downsample, c.color.compression, c.color.quality), (Downsample::Bicubic, ImageCodec::Jpeg, JpegQuality::High));
        assert!(c.color.above_ppi > c.color.ppi);
        assert_eq!((c.gray.downsample, c.gray.quality), (Downsample::Average, JpegQuality::Medium));
        assert_eq!(c.gray.above_ppi, c.gray.ppi * 1.5, "no threshold: 1.5 × the target");
        assert_eq!((c.mono.downsample, c.mono.compression), (Downsample::Subsample, MonoCodec::Zip));
        assert!(!o.compress, "compressText: false leaves content streams uncompressed");
        // A null is a setting left out.
        let o = options(&json!({"compression": {"color": {"quality": null}, "gray": null}}), 1).unwrap();
        assert_eq!(o.compression, CompressionSettings::default());
        for (bad, key) in [
            (json!({"color": {"quality": "best"}}), "compression.color.quality"),
            (json!({"color": {"quality": 90}}), "compression.color.quality"),
            (json!({"color": {"downsample": "lanczos"}}), "compression.color.downsample"),
            (json!({"color": {"ppi": -300}}), "compression.color.ppi"),
            (json!({"gray": {"abovePpi": "450"}}), "compression.gray.abovePpi"),
            (json!({"mono": {"quality": "high"}}), "compression.mono.quality"),
            (json!({"color": {"qualty": "high"}}), "compression.color.qualty"),
            (json!({"color": 300}), "compression.color"),
            (json!({"compressText": "yes"}), "compression.compressText"),
            (json!([]), "compression"),
        ] {
            let e = options(&json!({"compression": bad}), 1).unwrap_err().to_string();
            assert!(e.contains(key), "{bad}: {e}");
        }
    }

    /// Codecs this writer can't produce are refused, naming the setting and what it takes,
    /// rather than written as something else.
    #[test]
    fn compression_refuses_codecs_it_cannot_write() {
        for (bad, key, supported) in [
            (json!({"color": {"compression": "jpeg2000"}}), "compression.color.compression", "jpeg"),
            (json!({"gray": {"compression": "none"}}), "compression.gray.compression", "zip"),
            (json!({"mono": {"compression": "none"}}), "compression.mono.compression", "zip"),
        ] {
            let e = options(&json!({"compression": bad}), 1).unwrap_err().to_string();
            assert!(e.contains(key) && e.contains(supported), "{bad}: {e}");
        }
        // The export refuses them too when the options come from elsewhere.
        let mut compression = CompressionSettings::default();
        compression.mono.compression = MonoCodec::None;
        let doc = designcraft_doc::Document::new(&designcraft_doc::build::NewDocument::default());
        let opts = designcraft_pdf::PdfOptions { compression, ..Default::default() };
        assert!(designcraft_pdf::export_pdf(&doc, &designcraft_compose::Cache::new(), &opts).is_err());
    }

    /// The legacy `compressImages` makes a class with codec `auto` JPEG; an explicit `zip` stays
    /// lossless, and a named quality is kept.
    #[test]
    fn legacy_compress_images_keeps_an_explicit_zip() {
        let o = options(&json!({"compressImages": true, "compression": {"color": {"compression": "zip"}, "gray": {"quality": "low"}}}), 1).unwrap();
        assert!(o.compress_images);
        assert_eq!(o.compression.color.compression, ImageCodec::Zip, "an explicit zip stays lossless");
        assert_eq!((o.compression.gray.compression, o.compression.gray.quality), (ImageCodec::Jpeg, JpegQuality::Low), "a named quality is kept");
        let o = options(&json!({"compression": {"gray": {"quality": "low"}}}), 1).unwrap();
        assert_eq!(o.compression.gray.compression, ImageCodec::Auto, "without compressImages the codec stays auto");
    }
}

#[cfg(test)]
mod output_option_tests {
    use designcraft_pdf::{ColorConversion, OutputSettings};
    use serde_json::json;

    use super::options;

    fn output(conversion: ColorConversion, destination: &str) -> OutputSettings {
        OutputSettings { conversion, destination: destination.into(), ..Default::default() }
    }

    /// `output`: the conversion by id and a destination the colour settings know; an unknown
    /// destination is an error and nothing is loaded.
    #[test]
    fn output_parameter() {
        assert_eq!(options(&json!({}), 1).unwrap().output, OutputSettings::default());
        let generic = designcraft_color::cms::GENERIC_CMYK;
        let o = options(&json!({"output": {"conversion": "preserveNumbers", "destination": generic}}), 1).unwrap();
        assert_eq!(o.output, output(ColorConversion::PreserveNumbers, generic));
        let o = options(&json!({"output": {"conversion": "destination"}}), 1).unwrap();
        assert_eq!(o.output, output(ColorConversion::Destination, ""));
        // Spaces around a name are not part of it.
        let o = options(&json!({"output": {"conversion": "destination", "destination": format!(" {generic} ")}}), 1).unwrap();
        assert_eq!(o.output.destination, generic);
        let srgb = designcraft_color::cms::SRGB;
        let o = options(&json!({"output": {"conversion": "destination", "destination": srgb}}), 1).unwrap();
        assert_eq!(o.output, output(ColorConversion::Destination, srgb));
        for bad in [
            json!({"destination": "Some CMYK profile that isn't loaded"}),
            json!({"conversion": "rgb"}),
            json!({"conversion": 1}),
            json!({"colorConversion": "destination"}),
            json!({"destination": "/tmp/some.icc"}),
            json!("destination"),
        ] {
            assert!(options(&json!({"output": bad}), 1).is_err(), "{bad}");
        }
    }

    /// Output settings the export doesn't honour are refused, naming the key, unless left at
    /// their defaults.
    #[test]
    fn unhonoured_output_settings_are_refused() {
        let defaults = json!({"conversion": "destination", "profiles": null, "outputIntent": "", "trapped": false});
        assert!(options(&json!({"output": defaults}), 1).is_ok());
        let long = "x".repeat(101);
        for (key, value) in [
            ("profiles", json!("destination")),
            ("outputIntent", json!("No Such Profile")),
            ("outputCondition", json!(long)),
            ("trapped", json!(true)),
        ] {
            let e = options(&json!({"standard": "x4", "output": {key: value}}), 1).unwrap_err().to_string();
            assert!(e.contains(&format!("output.{key}")), "{key}: {e}");
        }
    }
}
