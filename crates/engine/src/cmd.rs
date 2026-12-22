//! The command registry. Ids follow InDesign's menu structure.

pub(crate) mod alpha_wrap;
mod anchored;
pub mod anchors;
mod articles;
pub mod book;
mod buttons;
pub(crate) mod captions;
pub(crate) mod changes;
pub mod color_theme;
mod colorsettings;
mod composition;
pub(crate) mod imagecolor;
pub use imagecolor::selection_has_raster;
mod conditions;
mod datamerge;
mod edit;
mod editorial;
mod endnotes;
mod export;
pub(crate) use export::jobs as export_jobs;
#[cfg(any(test, feature = "testing"))]
pub use export::jobs::{Step as ExportStep, gate as export_gate};
pub use export::missing_links::{StandIns, stand_ins};
pub use export::{
    DEFAULT_MARK_OFFSET, DEFAULT_MARK_WEIGHT, DEFAULT_PRESET as DEFAULT_PDF_PRESET, MAX_MARK_OFFSET, MAX_MARK_WEIGHT, MAX_OWN_EDGE,
    Unknown as UnknownOutputSetting, check_export_pdf, check_pdf_preset, find_pdf_preset, from_params as output_settings_from_params,
    image_export_parts, image_export_size, image_files, known_print_members, pdf_preset, pdf_preset_description, pdf_presets, print_stored_keys,
    unusable_pdf_settings,
};
pub use export::{ExportCheck, ExportCheckEnd, pdf_preset_workflow};
pub use export::{ExportErrorKind, ExportFormat, JobInfo, JobProgress, JobState, JobWatch, export_formats, export_hints, valid_file_name};
pub use export::{PdfState, Unavailable, export_pdf_files, oversized_pages, pdf_unavailable, srgb_output};
pub(crate) use export::{PrintPdf, drawn_as_effects_image, effects_reach, pdf_to_analyze, print_pdf, printed_reach};
pub use export::{booklet_range_refusal, booklet_settings, is_booklet_job_setting};
pub mod export_batch;
pub mod eyedropper;
mod file;
mod file_info;
pub(crate) mod find;
pub(crate) mod history;
mod hit;
pub(crate) use edit::spread_png;
pub use edit::{ClipboardFormats, CopiedObjects, CopiedTable, copied_objects, copied_table};
pub use find::{color_uses, same_find_domain};
pub(crate) mod flex;
mod fonts;
pub(crate) mod gradient_drag;
pub(crate) mod guides;
mod index;
mod ink_notes;
pub use ink_notes::{InkNotes, PAPER_NOTE, export_ink_notes};
mod inspect;
mod interactive;
pub mod interchange;
mod layout;
pub mod library;
mod linked;
mod links;
pub mod native_links;
pub use links::{
    FILES_PER_ROOT, LinkListChecks, MissingLink, MissingSearch, default_search_roots, list_document_links, preview_document_links,
    remember_link_files, search_missing,
};
mod liquid;
mod lists;
mod load_styles;
mod marks;
mod mathexpr;
mod media;
mod notes;
mod object;
pub use object::text_frame_options_frames;
pub(crate) use object::{MAX_FRAME_COLUMNS, duplicate_from_with_story_map};
mod output_scope;
mod overrides;
mod package;
pub mod paint;
pub mod params;
mod paste_image;
mod paste_svg;
pub(crate) mod paste_swatches;
mod placed_spots;
pub use placed_spots::{Formula, formula};
pub(crate) use placed_spots::{SpotReport, read_spots};
mod path_type;
pub(crate) mod paths;
mod pdflayers;
mod place_text;
pub mod preflight;
pub mod prefs;
mod prepress;
pub use prepress::PlacedFiles;
mod presets;
mod print;
mod proof;
/// The name an `output.destination` or a printer profile gives the document's own CMYK.
pub use designcraft_pdf::DOCUMENT_CMYK;
pub use designcraft_pdf::inks::{SIMULATE_NOTE, SIMULATE_NOTE_MORE, SIMULATE_NOTE_VARNISHES, simulate_note};
pub use print::bitmap::{BITMAP_RESOLUTIONS as PRINT_BITMAP_RESOLUTIONS, DEFAULT_BITMAP_RESOLUTION as DEFAULT_PRINT_BITMAP_RESOLUTION};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use print::book::BookPages;
#[cfg(not(target_arch = "wasm32"))]
pub use print::book::{book_print_drawn_document, book_print_revision};
pub use print::color::proof::{
    CMYK_NUMBERS as PRINT_PROOF_CMYK_NUMBERS, DEFAULT_PROOF_RESOLUTION as DEFAULT_PRINT_PROOF_RESOLUTION, PICTURES as PRINT_PROOF_PICTURES,
    PROOF_RESOLUTIONS as PRINT_PROOF_RESOLUTIONS, RGB_NUMBERS as PRINT_PROOF_RGB_NUMBERS,
};
pub use print::color::{
    DOUBLE_CONVERSION as PRINT_DOUBLE_CONVERSION, PageColors as PrintPageColors, Pictures as PrintPictures, SentColors as PrintSentColors,
    check_print_colors, print_sent_colors,
};
pub use print::graphics::{
    DEFAULT_OUTPUT_RESOLUTION as DEFAULT_PRINT_OUTPUT_RESOLUTION, OUTPUT_RESOLUTIONS as PRINT_OUTPUT_RESOLUTIONS, check_print_graphics,
};
pub use print::groups::{PAGES_PER_JOB as PRINT_PAGES_PER_JOB, check_print_parts};
pub use print::ink_notes::print_ink_notes;
#[cfg(not(target_arch = "wasm32"))]
pub use print::job_options as print_job_options;
#[cfg(windows)]
pub use print::layout::windows_margins as print_windows_margins;
pub use print::layout::{OVERFLOW_WARNINGS as PRINT_OVERFLOW_WARNINGS, PrintPaper, drawn_document as print_drawn_document};
pub use print::paper::{
    MARGINS_UNKNOWN as PRINT_MARGINS_UNKNOWN, PAPER_SIDES as PRINT_PAPER_SIDES, PER_SHEET as PRINT_THUMBNAILS_PER_SHEET,
    SCALE_PERCENT as PRINT_SCALE_PERCENT, check_print_paper, paper_names as print_paper_sizes, paper_size as print_paper_size,
    tile_zero_point as print_tile_zero_point,
};
pub use print::presets::{
    DEFAULT_PRESET as DEFAULT_PRINT_PRESET, DOCUMENT_SETTINGS as DOCUMENT_PRINT_SETTINGS, PrintOutput, preset_names as print_preset_names,
};
pub use print::selection::{PageSize, page_sizes, print_range};
pub use print::separation::{
    DEFAULT_PLATE_RESOLUTION as DEFAULT_PRINT_PLATE_RESOLUTION, PLATE_RESOLUTIONS as PRINT_PLATE_RESOLUTIONS,
    SCREEN_FREQUENCIES as PRINT_SCREEN_FREQUENCIES, SCREEN_PRESETS as PRINT_SCREEN_PRESETS, check_print_separations,
};
pub use print::{
    PRINTER_KEYS as PRINT_PRINTER_KEYS, check_print_compression, file_params as print_file_params, print_app_page_keys, printer_accepts_pdf,
};
pub use print::{
    PrintFailure, PrinterAbout, PrinterDriverKind, is_sequence_refusal as is_print_sequence_refusal, option_groups as printer_option_groups,
    own_options as own_printer_options, read_own_options as read_printer_options,
};
#[cfg(not(target_arch = "wasm32"))]
pub use print::{PrintStage, describe_failure as describe_print_failure};
pub use proof::{PROOF_KEYS, PROOF_NEEDS_COLOR_MANAGEMENT, proof_condition, proof_json};
pub use style::{edit_swatches, swatch_files};
mod qr;
pub mod reference;
mod rulers;
mod scripts;
mod select;
pub mod spelling;
mod states;
mod strokes;
mod style;
pub mod table;
pub mod tabs;
pub mod text;
mod thread;
pub(crate) mod toc;
mod transitions;
mod trapping;
mod variables;
mod wrap_path;
mod xml;
mod xref;

use designcraft_doc::{ItemId, SpreadRef};
use designcraft_geom::{Point, Rect};
use serde::Serialize;
use serde_json::Value;

use crate::{EngineError, Result, Session};

pub type Run = fn(&mut Session, &Value) -> Result<Value>;
pub type Enabled = fn(&Session) -> std::result::Result<(), String>;

/// Internal success-postpass policy; no command-info/serialized API change.
#[derive(Clone, Copy)]
pub(crate) enum SuccessPasses {
    Always,
    IfDocumentChanged(fn(&Session, &Value) -> Option<Value>),
}

pub struct CommandSpec {
    pub id: &'static str,
    pub label: &'static str,
    /// Menu placement, e.g. `["Object", "Arrange"]`. Empty = not in menus.
    pub menu: &'static [&'static str],
    pub shortcut: Option<&'static str>,
    pub params: &'static str,
    pub enabled: Enabled,
    pub run: Run,
    pub journal: bool,
    /// Record an undo step when the document changes.
    pub undoable: bool,
    /// Opt-in only: an unchanged handler must not trigger unrelated pending layout work.
    pub(crate) success_passes: SuccessPasses,
}

#[derive(Clone, Debug, Serialize)]
pub struct CommandInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub menu: Vec<&'static str>,
    pub shortcut: Option<&'static str>,
    pub params: &'static str,
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled_reason: Option<String>,
}

impl CommandSpec {
    pub fn info(&self, s: &Session) -> CommandInfo {
        let e = (self.enabled)(s);
        CommandInfo {
            id: self.id,
            label: self.label,
            menu: self.menu.to_vec(),
            shortcut: self.shortcut,
            params: self.params,
            enabled: e.is_ok(),
            disabled_reason: e.err(),
        }
    }
}

pub fn always(_: &Session) -> std::result::Result<(), String> {
    Ok(())
}
pub fn has_doc(s: &Session) -> std::result::Result<(), String> {
    s.active().map(|_| ()).ok_or_else(|| "no document open".into())
}
/// Why [`has_selection`] disables a command. A command that documents `ids` still runs when the
/// call names its objects (see [`named_targets`]).
pub const NOTHING_SELECTED: &str = "nothing selected";
/// Why Object › Group is disabled for a selection it can't group. Like [`NOTHING_SELECTED`], a
/// call that names its objects still runs, and the command checks those instead.
pub const CANT_GROUP_SELECTION: &str = "select two or more objects on one spread, all top-level or all in the same group";

/// Whether `reason` only concerns the selection, so a call that names its objects runs anyway.
pub(crate) fn selection_reason(reason: &str) -> bool {
    reason == NOTHING_SELECTED || reason == CANT_GROUP_SELECTION
}
pub fn has_selection(s: &Session) -> std::result::Result<(), String> {
    has_doc(s)?;
    if s.active().is_some_and(|d| !d.selection.items.is_empty()) { Ok(()) } else { Err(NOTHING_SELECTED.into()) }
}
/// Objects or ruler guides: Step and Repeat copies either, so a page with only a guide selected
/// keeps the command awake.
pub fn has_selection_or_guides(s: &Session) -> std::result::Result<(), String> {
    has_doc(s)?;
    if s.active().is_some_and(|d| !d.selection.items.is_empty() || !d.selection.guides.is_empty()) { Ok(()) } else { Err(NOTHING_SELECTED.into()) }
}
pub fn has_text(s: &Session) -> std::result::Result<(), String> {
    has_doc(s)?;
    if s.active().is_some_and(|d| d.selection.text.is_some()) { Ok(()) } else { Err("no text insertion point".into()) }
}
/// Selected text or table cells, else selected objects.
pub fn has_text_or_selection(s: &Session) -> std::result::Result<(), String> {
    has_doc(s)?;
    if s.active().is_some_and(|d| d.selection.text.is_some() || d.selection.cells.is_some()) { Ok(()) } else { has_selection(s) }
}
pub fn has_text_or_frames(s: &Session) -> std::result::Result<(), String> {
    has_doc(s)?;
    if s.active().is_some_and(|d| d.selection.text.is_some() || d.selection.items.iter().any(|i| d.doc.item(*i).is_some_and(|x| x.is_text_frame()))) {
        Ok(())
    } else {
        Err("select text or a text frame".into())
    }
}

macro_rules! cmd {
    (on_document_change($noop:expr) $id:literal, $label:literal, [$($m:literal),*], $sc:expr, $params:literal, $en:expr, $run:expr) => {
        $crate::cmd::CommandSpec {
            success_passes: $crate::cmd::SuccessPasses::IfDocumentChanged($noop),
            ..$crate::cmd::cmd!($id, $label, [$($m),*], $sc, $params, $en, $run)
        }
    };
    ($id:literal, $label:literal, [$($m:literal),*], $sc:expr, $params:literal, $en:expr, $run:expr) => {
        $crate::cmd::CommandSpec { id: $id, label: $label, menu: &[$($m),*], shortcut: $sc, params: $params, enabled: $en, run: $run, journal: true, undoable: true, success_passes: $crate::cmd::SuccessPasses::Always }
    };
    (query $id:literal, $label:literal, [$($m:literal),*], $sc:expr, $params:literal, $en:expr, $run:expr) => {
        $crate::cmd::CommandSpec { id: $id, label: $label, menu: &[$($m),*], shortcut: $sc, params: $params, enabled: $en, run: $run, journal: false, undoable: false, success_passes: $crate::cmd::SuccessPasses::Always }
    };
    (noundo $id:literal, $label:literal, [$($m:literal),*], $sc:expr, $params:literal, $en:expr, $run:expr) => {
        $crate::cmd::CommandSpec { id: $id, label: $label, menu: &[$($m),*], shortcut: $sc, params: $params, enabled: $en, run: $run, journal: true, undoable: false, success_passes: $crate::cmd::SuccessPasses::Always }
    };
}
pub(crate) use cmd;

/// `specs` for commands that can succeed without an edit: they keep user presets, find nothing to
/// change or only look. The passes after a command (Smart Text Reflow, live captions, the undo
/// step) then run only when the document changed; else they would settle work that was waiting in
/// the open document and record it as this command's step.
fn settle_only_edits(mut specs: Vec<CommandSpec>) -> Vec<CommandSpec> {
    for spec in specs.iter_mut().filter(|spec| spec.undoable) {
        if matches!(spec.success_passes, SuccessPasses::Always) {
            spec.success_passes = SuccessPasses::IfDocumentChanged(|_, _| None);
        }
    }
    specs
}

pub fn command_specs() -> &'static [CommandSpec] {
    static SPECS: std::sync::OnceLock<Vec<CommandSpec>> = std::sync::OnceLock::new();
    SPECS.get_or_init(|| {
        let mut v = Vec::new();
        v.extend(file::specs());
        v.extend(file_info::specs());
        v.extend(composition::specs());
        v.extend(interchange::specs());
        v.extend(export::specs());
        v.extend(export_batch::specs());
        v.extend(eyedropper::specs());
        v.extend(settle_only_edits(presets::specs()));
        v.extend(edit::specs());
        v.extend(history::specs());
        v.extend(paste_image::specs());
        v.extend(paste_svg::specs());
        v.extend(endnotes::specs());
        v.extend(editorial::specs());
        v.extend(object::specs());
        v.extend(paint::specs());
        v.extend(hit::specs());
        v.extend(object::effects::specs());
        v.extend(anchors::specs());
        v.extend(wrap_path::specs());
        v.extend(articles::specs());
        v.extend(paths::specs());
        v.extend(flex::specs());
        v.extend(book::specs());
        v.extend(buttons::specs());
        v.extend(captions::specs());
        v.extend(colorsettings::specs());
        v.extend(proof::specs());
        v.extend(imagecolor::specs());
        v.extend(color_theme::specs());
        v.extend(changes::specs());
        v.extend(conditions::specs());
        v.extend(library::specs());
        v.extend(lists::specs());
        v.extend(linked::specs());
        v.extend(native_links::specs());
        v.extend(marks::specs());
        v.extend(mathexpr::specs());
        v.extend(media::specs());
        v.extend(pdflayers::specs());
        v.extend(liquid::specs());
        v.extend(xml::specs());
        v.extend(strokes::specs());
        v.extend(scripts::specs());
        v.extend(states::specs());
        v.extend(transitions::specs());
        v.extend(path_type::specs());
        v.extend(qr::specs());
        v.extend(select::specs());
        v.extend(package::specs());
        v.extend(print::specs());
        v.extend(text::specs());
        v.extend(thread::specs());
        v.extend(tabs::specs());
        v.extend(style::specs());
        v.extend(placed_spots::specs());
        v.extend(ink_notes::specs());
        v.extend(style::swatch_list::specs());
        v.extend(style::swatch_files::specs());
        v.extend(prepress::specs());
        v.extend(settle_only_edits(trapping::specs()));
        v.extend(settle_only_edits(trapping::assign::specs()));
        v.extend(trapping::check::specs());
        v.extend(load_styles::specs());
        v.extend(table::specs());
        v.extend(layout::specs());
        v.extend(overrides::specs());
        v.extend(prefs::specs());
        v.extend(inspect::specs());
        v.extend(find::specs());
        v.extend(variables::specs());
        v.extend(toc::specs());
        v.extend(notes::specs());
        v.extend(xref::specs());
        v.extend(index::specs());
        v.extend(anchored::specs());
        v.extend(guides::specs());
        v.extend(rulers::specs());
        v.extend(links::specs());
        v.extend(fonts::specs());
        v.extend(spelling::specs());
        v.extend(datamerge::specs());
        v.extend(interactive::specs());
        v.extend(settle_only_edits(preflight::specs()));
        #[cfg(test)]
        v.extend(test_support::specs());
        v
    })
}

pub fn find_command(id: &str) -> Option<&'static CommandSpec> {
    command_specs().iter().find(|c| c.id == id)
}

// ---------- param helpers ----------

pub(crate) fn bad(cmd: &str, msg: impl Into<String>) -> EngineError {
    EngineError::BadParams { cmd: cmd.into(), msg: msg.into() }
}

/// The bytes of `asset`, or why `cmd` can't have them.
pub(crate) fn asset_bytes(cmd: &str, asset: &designcraft_doc::Asset) -> Result<std::sync::Arc<Vec<u8>>> {
    asset.data.load().map_err(|e| bad(cmd, format!("{}: {e}", asset.name)))
}
/// `p` with `key` set to `v`. Parameters come from callers (control channel, MCP, scripts) and
/// may not be an object: `p[key] = v` panics on an array or a string, so start from `{}` then.
pub(crate) fn with_param(p: &Value, key: &str, v: Value) -> Value {
    let mut m = p.as_object().cloned().unwrap_or_default();
    m.insert(key.to_string(), v);
    Value::Object(m)
}
pub(crate) fn f64_or(p: &Value, key: &str, default: f64) -> f64 {
    p.get(key).and_then(Value::as_f64).unwrap_or(default)
}
pub(crate) fn bool_or(p: &Value, key: &str, default: bool) -> bool {
    p.get(key).and_then(Value::as_bool).unwrap_or(default)
}
pub(crate) fn str_param<'a>(p: &'a Value, key: &str) -> Option<&'a str> {
    p.get(key).and_then(Value::as_str)
}
/// Parameter `key` of `cmd` as `read` takes it; absent and null are the same. A value `read` doesn't
/// take is refused: it must be `what`.
pub(crate) fn typed_param<'a, T>(p: &'a Value, key: &str, cmd: &str, what: &str, read: impl FnOnce(&'a Value) -> Option<T>) -> Result<Option<T>> {
    let given = p.get(key).filter(|v| !v.is_null());
    given.map(|v| read(v).ok_or_else(|| bad(cmd, format!("{key} must be {what}")))).transpose()
}
/// Plain text from a parameter, with CR LF and lone CR (classic Mac and InDesign line ends) as
/// `\n`, the paragraph separator, as edit.paste and text import already do. Kept as they were,
/// the CRs joined the paragraphs into one. A vertical tab (Word's and PowerPoint's Shift+Enter,
/// Chr(11)) is a forced line break: kept, it was drawn as a missing-glyph box.
pub(crate) fn text_param(p: &Value, key: &str) -> String {
    str_param(p, key)
        .unwrap_or("")
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\u{B}', designcraft_doc::story::FORCED_LINE_BREAK.encode_utf8(&mut [0; 4]))
}
pub(crate) fn id_param(p: &Value, key: &str) -> Option<ItemId> {
    p.get(key).and_then(Value::as_u64).map(ItemId)
}
pub(crate) fn ids_param(p: &Value, key: &str) -> Option<Vec<ItemId>> {
    p.get(key).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_u64).map(ItemId).collect())
}
pub(crate) fn point_param(p: &Value, key: &str) -> Option<Point> {
    let a = p.get(key)?.as_array()?;
    Some(Point::new(a.first()?.as_f64()?, a.get(1)?.as_f64()?))
}
/// `r`, computed from coordinate params, or an error when a value overflowed to infinity or NaN:
/// a document holding one can't be saved (#1050).
pub(crate) fn finite_rect(command: &str, r: Rect) -> Result<Rect> {
    if [r.x0, r.y0, r.x1, r.y1].iter().all(|v| v.is_finite()) { Ok(r) } else { Err(bad(command, "the position and size must stay finite numbers")) }
}

pub(crate) fn rect_param(p: &Value, key: &str) -> Option<Rect> {
    let a = p.get(key)?.as_array()?;
    let f = |i: usize| a.get(i).and_then(Value::as_f64);
    Some(Rect::new(f(0)?, f(1)?, f(2)?, f(3)?))
}
/// The `spread` param: a body spread index (`0`), a spread reference (`{"kind":"doc"|"parent","index":0}`)
/// or absent or null (= spread 0; commands that forward an optional `spread` pass null). Anything else is an error: read as spread 0, a script aiming at a parent
/// spread got its items on the first page without a word.
pub(crate) fn spread_param(p: &Value, command: &str) -> Result<SpreadRef> {
    let index = |v: &Value, key: &str| {
        v.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or_else(|| bad(command, format!("`{key}` must be a non-negative integer")))
    };
    let Some(value) = p.get("spread").filter(|v| !v.is_null()) else { return Ok(SpreadRef::Doc(0)) };
    if value.is_number() {
        return Ok(SpreadRef::Doc(index(value, "spread")?));
    }
    let object = value.as_object().ok_or_else(|| bad(command, "`spread` must be a non-negative integer or {kind: doc|parent, index}"))?;
    let i = index(object.get("index").ok_or_else(|| bad(command, "missing `spread.index`"))?, "spread.index")?;
    match object.get("kind").and_then(Value::as_str) {
        Some("doc") => Ok(SpreadRef::Doc(i)),
        Some("parent") => Ok(SpreadRef::Parent(i)),
        _ => Err(bad(command, "`spread.kind` must be `doc` or `parent`")),
    }
}

/// The objects a call names with a non-empty `ids` or an `id`, for a command whose params
/// document `ids` (it acts on [`targets`]). `None` when the call names none.
pub(crate) fn named_targets(spec: &CommandSpec, p: &Value) -> Option<Vec<ItemId>> {
    if !spec.params.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "ids") {
        return None;
    }
    // As `targets` reads them: `ids`, when given, wins over `id` (an empty list names nothing).
    if let Some(ids) = ids_param(p, "ids") {
        return (!ids.is_empty()).then_some(ids);
    }
    id_param(p, "id").map(|i| vec![i])
}

/// Whether the command's params document `table?`, so a call can name the table it acts on.
pub(crate) fn takes_table(spec: &CommandSpec) -> bool {
    spec.params.split(|c: char| !c.is_ascii_alphanumeric() && c != '?').any(|w| w == "table?")
}

/// The table a call names with `table`, for a command whose params document an optional `table`.
/// `None` when the call names no table. A `table` that is present but not a non-negative integer,
/// `null` included, is an error. [`table_story`] reads the `story` that goes with it.
pub(crate) fn named_table(spec: &CommandSpec, p: &Value, cmd: &str) -> Result<Option<u64>> {
    if !takes_table(spec) {
        return Ok(None);
    }
    match p.get("table") {
        None => Ok(None),
        Some(v) => v.as_u64().map(Some).ok_or_else(|| bad(cmd, "`table` must be a nonnegative integer")),
    }
}

/// The `story` a table command's call names alongside `table`, or `None` when the call has no
/// `story`. A `story` that is present but not a non-negative integer, `null` included, is an error.
pub(crate) fn table_story(p: &Value, cmd: &str) -> Result<Option<u64>> {
    match p.get("story") {
        None => Ok(None),
        Some(v) => v.as_u64().map(Some).ok_or_else(|| bad(cmd, "`story` must be a non-negative integer")),
    }
}

/// Targets: `ids` / `id` params or the selection.
pub(crate) fn targets(s: &Session, p: &Value) -> Result<Vec<ItemId>> {
    if let Some(ids) = ids_param(p, "ids") {
        return Ok(ids);
    }
    if let Some(id) = id_param(p, "id") {
        return Ok(vec![id]);
    }
    Ok(s.doc()?.selection.items.clone())
}

pub(crate) fn ok() -> Result<Value> {
    Ok(Value::Null)
}

pub fn file_bytes(d: &designcraft_doc::Document) -> Result<Vec<u8>> {
    file::to_bytes(d)
}
pub fn file_from(b: &[u8]) -> Result<designcraft_doc::Document> {
    file::from_bytes(b)
}
pub(crate) use datamerge::sync_placeholders;
pub(crate) use file::load_document_fonts;
pub use file::{
    DOCUMENT_SNIFF_BYTES, RecentPreview, base64_decode, base64_encode, from_bytes, is_document, is_zipped_package, recent_preview, to_bytes,
    with_document_extension,
};
#[cfg(not(target_arch = "wasm32"))]
pub use file::{ReadDocument, read_document};
pub use layout::{chapter_numbering, flattening_spreads};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use package::Deferred as DeferredPackage;
#[cfg(not(target_arch = "wasm32"))]
pub use package::{
    CANCELLED as PACKAGE_CANCELLED, InventoryJob as PackageInventoryJob, PackageJob, Progress as PackageProgress, Step as PackageStep,
};
pub use paste_image::{
    IMAGE_EXTENSIONS, MAX_PASTED_BYTES, MAX_PASTED_PIXELS, PASTED_IMAGE_NAME, VECTOR_EXTENSIONS, check_pasted_base64, check_pasted_size,
    is_readable_vector, pasted_pixels, pasted_png,
};
pub use paste_svg::is_svg_markup;
pub(crate) use place_text::autoflow as place_text_autoflow;

/// Test-only commands: scaffolding the engine's own tests need, never in a shipped build or in another
/// crate's tests (this module is `#[cfg(test)]`, and `cfg(test)` is not set for a dependency build).
#[cfg(test)]
mod test_support {
    use serde_json::json;

    use super::*;

    pub(super) fn specs() -> Vec<CommandSpec> {
        vec![
            // Takes a password, to see what the journal keeps of it.
            cmd!(noundo "test.protect", "Protect", [], None, "{openPassword?, printing?}", always, |_, _| ok()),
            // Changes the document and then fails, which no shipping command does any more: the engine
            // checks what a failed command leaves behind (one undo step with its own label).
            cmd!(
                "test.nestedFailure",
                "Nested Failure",
                [],
                None,
                "{ids} — turns the frames into text frames, then fails",
                has_selection,
                |s, p| {
                    s.execute("object.content", &with_param(p, "type", json!("text")))?;
                    Err(bad("test.nestedFailure", "it fails after the command it ran"))
                }
            ),
        ]
    }
}
