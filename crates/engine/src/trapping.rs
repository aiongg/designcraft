//! Trap presets: how wide the overlaps between touching inks are, how their corners and ends look,
//! and which colour changes get one. Presets are a kind of named preset (`trap`) kept in the
//! document; the panel and the `trap.*` commands work on the document's entries and the built-ins.
//!
//! Nothing traps yet: [`AVAILABLE`] is false, and whatever saves a preset says so
//! ([`UNAVAILABLE`]).
//!
//! What a trapping engine reads is [`settings`]: the preset of a name as one document defines it.
//! A user preset outside the document never changes that document's output.

use std::sync::Arc;

use designcraft_doc::page_range::{PageNumbering, resolve_page_range};
use designcraft_doc::presets::{PresetEntry, same_name};
use designcraft_doc::{DocSettings, Document, Page, Spread};
use designcraft_geom::Rect;
use serde::{Deserialize, Serialize};

use crate::presets::{PresetKind, decode};

/// Whether this build traps separated output.
pub const AVAILABLE: bool = false;
/// The warning commands give, while nothing traps, when they save trap presets.
pub const UNAVAILABLE: &str = "trapping isn't built into this version yet: presets change no output";

/// The same for commands that assign them to pages.
pub const ASSIGNED_UNAVAILABLE: &str = "trapping isn't built into this version yet: assignments change no output";

/// The built-in preset of pages without an assignment. A document may hold its own settings for it.
pub const DEFAULT: &str = "[Default]";
/// The built-in preset that means a page isn't trapped, whatever its settings say.
pub const NO_TRAP: &str = "[No Trap Preset]";

/// The widest trap width, in points.
pub const MAX_WIDTH: f64 = 100.0;
/// The least ink density that can count as black.
pub const MIN_DENSITY: f64 = 0.001;
/// The greatest ink density that can count as black.
pub const MAX_DENSITY: f64 = 10.0;

/// The corners of a trap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JoinStyle {
    #[default]
    Miter,
    Round,
    Bevel,
}

/// Where three traps meet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EndStyle {
    /// The end is shaped to stay clear of the crossing object.
    #[default]
    Miter,
    /// The trap of the lightest colour wraps around the meeting point.
    Overlap,
}

/// Where the trap between an object and an image goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Placement {
    /// Half on each side of the edge.
    #[default]
    Center,
    /// The object spreads into the image.
    Choke,
    /// The image spreads into the object.
    Spread,
    /// By the inks' neutral densities, as between two objects.
    NeutralDensity,
}

impl JoinStyle {
    pub const ALL: [Self; 3] = [Self::Miter, Self::Round, Self::Bevel];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Miter => "Miter",
            Self::Round => "Round",
            Self::Bevel => "Bevel",
        }
    }
}

impl EndStyle {
    pub const ALL: [Self; 2] = [Self::Miter, Self::Overlap];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Miter => "Miter",
            Self::Overlap => "Overlap",
        }
    }
}

impl Placement {
    pub const ALL: [Self; 4] = [Self::Center, Self::Choke, Self::Spread, Self::NeutralDensity];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Center => "Center",
            Self::Choke => "Choke",
            Self::Spread => "Spread",
            Self::NeutralDensity => "Neutral Density",
        }
    }
}

/// The settings of a trap preset. Widths are in points, percentages 0 to 100.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TrapSettings {
    /// The width of traps that don't involve black; 0 makes none.
    pub width_default: f64,
    /// How far other inks spread into black, and how far the inks under a rich black stay from its
    /// edge; 0 makes no such trap.
    pub width_black: f64,
    pub join_style: JoinStyle,
    pub end_style: EndStyle,
    /// Where traps between objects and images go.
    pub placement: Placement,
    pub objects_to_images: bool,
    pub images_to_images: bool,
    /// Traps inside an image, between its own colours.
    pub images_internally: bool,
    /// Traps between 1-bit images and what touches them.
    pub one_bit_images: bool,
    /// How much an ink must differ across an edge before the edge is trapped, in percent.
    pub step: f64,
    /// The least amount of a black ink that counts as black, in percent.
    pub black_color: f64,
    /// The neutral density from which an ink counts as black.
    pub black_density: f64,
    /// The density of the lighter side, in percent of the darker side's, above which the trap moves
    /// towards the centre of the edge; 100 keeps every trap on one side.
    pub sliding_trap: f64,
    /// How much of the touching colours' inks a trap keeps, in percent; at 0 it is no denser than the
    /// darker side.
    pub color_reduction: f64,
}

impl Default for TrapSettings {
    fn default() -> Self {
        TrapSettings {
            width_default: 0.25,
            width_black: 0.5,
            join_style: JoinStyle::Miter,
            end_style: EndStyle::Miter,
            placement: Placement::Center,
            objects_to_images: true,
            images_to_images: true,
            images_internally: false,
            one_bit_images: true,
            step: 10.0,
            black_color: 100.0,
            black_density: 1.6,
            sliding_trap: 70.0,
            color_reduction: 100.0,
        }
    }
}

/// `v` when it lies in `min..=max`, rounded to `decimals`; the bounds must have no more decimals.
fn in_range(field: &str, v: f64, (min, max): (f64, f64), decimals: i32) -> std::result::Result<f64, String> {
    // NaN is in no range.
    if !(min..=max).contains(&v) {
        return Err(format!("{field} must be {min} to {max}"));
    }
    let unit = 10f64.powi(decimals);
    // Adding 0 turns -0 into 0, so equal settings are also written alike.
    Ok((v * unit).round() / unit + 0.0)
}

impl PresetKind for TrapSettings {
    const ID: &'static str = "trap";
    const LABEL: &'static str = "Trap Presets";
    const MAX_USER: usize = 100;
    const TRAVELS: bool = true;

    fn builtins() -> Vec<(String, Self)> {
        vec![(DEFAULT.to_owned(), TrapSettings::default()), (NO_TRAP.to_owned(), TrapSettings::default())]
    }

    fn document_override(name: &str) -> bool {
        same_name(name, DEFAULT)
    }

    fn check(&mut self) -> std::result::Result<(), String> {
        const PERCENT: (f64, f64) = (0.0, 100.0);
        const PERCENT_FROM_1: (f64, f64) = (1.0, 100.0);
        self.width_default = in_range("widthDefault", self.width_default, (0.0, MAX_WIDTH), 3)?;
        self.width_black = in_range("widthBlack", self.width_black, (0.0, MAX_WIDTH), 3)?;
        self.step = in_range("step", self.step, PERCENT_FROM_1, 1)?;
        self.black_color = in_range("blackColor", self.black_color, PERCENT_FROM_1, 1)?;
        self.black_density = in_range("blackDensity", self.black_density, (MIN_DENSITY, MAX_DENSITY), 3)?;
        self.sliding_trap = in_range("slidingTrap", self.sliding_trap, PERCENT, 1)?;
        self.color_reduction = in_range("colorReduction", self.color_reduction, PERCENT, 1)?;
        Ok(())
    }

    fn summary(&self) -> Vec<(&'static str, String)> {
        vec![
            ("Trap width", format!("{} pt, black {} pt", self.width_default, self.width_black)),
            ("Join", format!("{}, end: {}", self.join_style.label(), self.end_style.label())),
            ("Placement", self.placement.label().to_owned()),
            ("Thresholds", format!("step {}%, black {}% at density {}", self.step, self.black_color, self.black_density)),
            ("Sliding", format!("{}%, color reduction {}%", self.sliding_trap, self.color_reduction)),
        ]
    }

    fn no_effect() -> Option<&'static str> {
        (!AVAILABLE).then_some(UNAVAILABLE)
    }

    fn document_delete_refusal(doc: &Document, name: &str) -> Option<String> {
        // Pages that name a built-in don't use what a damaged file stores under its name.
        let pages = if is_builtin(name) { Vec::new() } else { assigned_pages(doc, name) };
        (!pages.is_empty()).then(|| format!("{}; trap.presetDelete deletes it and takes a replacement", in_use(name, &pages)))
    }

    fn renamed_in_document(doc: &mut Document, from: &str, to: &str) {
        // As above: those pages keep the built-in.
        if !is_builtin(from) {
            rename_assigned(doc, from, to);
        }
    }
}

// ---------- the document's presets ----------

/// A preset of the document's list.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub name: String,
    /// [`DEFAULT`] and [`NO_TRAP`].
    pub built_in: bool,
    /// The settings are the document's own for a built-in ([`DEFAULT`]).
    pub overridden: bool,
    /// The document has an entry for a built-in that this build can't read: the settings are the
    /// built-in's.
    pub unreadable: bool,
    pub settings: TrapSettings,
}

fn entries(doc: &Document) -> &[PresetEntry] {
    doc.presets.get(TrapSettings::ID)
}

/// The document's entry of that name, readable or not.
pub fn entry<'a>(doc: &'a Document, name: &str) -> Option<&'a PresetEntry> {
    entries(doc).iter().find(|e| same_name(&e.name, name.trim()))
}

/// The settings of preset `name` in `doc`: the document's entry, else the built-in. `None` for a
/// name neither has, and for an entry this build can't read. [`NO_TRAP`] has settings too; what it
/// says is that nothing is trapped.
pub fn settings(doc: &Document, name: &str) -> Option<TrapSettings> {
    if same_name(name.trim(), NO_TRAP) {
        return Some(TrapSettings::default());
    }
    let own = entry(doc, name).and_then(|e| decode::<TrapSettings>(&e.settings));
    own.or_else(|| is_builtin(name).then(TrapSettings::default))
}

/// Whether `name` is [`DEFAULT`] or [`NO_TRAP`].
pub fn is_builtin(name: &str) -> bool {
    let name = name.trim();
    same_name(name, DEFAULT) || same_name(name, NO_TRAP)
}

/// The presets of `doc` as lists show them: the two built-ins, then the document's own in stored
/// order. Of these an entry this build can't read is left out.
pub fn rows(doc: &Document) -> Vec<Row> {
    let builtin = |name: &str| {
        let own = entry(doc, name).filter(|_| same_name(name, DEFAULT)).map(|e| decode::<TrapSettings>(&e.settings));
        Row {
            name: name.to_owned(),
            built_in: true,
            overridden: matches!(own, Some(Some(_))),
            unreadable: matches!(own, Some(None)),
            settings: own.flatten().unwrap_or_default(),
        }
    };
    let mut rows = vec![builtin(DEFAULT), builtin(NO_TRAP)];
    let mut seen = std::collections::HashSet::new();
    for e in entries(doc).iter().filter(|e| !is_builtin(&e.name)) {
        // Lookups by name find the first of two entries that share one.
        if seen.insert(e.name.to_lowercase())
            && let Some(settings) = decode::<TrapSettings>(&e.settings)
        {
            rows.push(Row { name: e.name.clone(), built_in: false, overridden: false, unreadable: false, settings });
        }
    }
    rows
}

/// How many presets of `doc` [`rows`] leaves out because this build can't read them.
pub fn unreadable(doc: &Document) -> usize {
    entries(doc).iter().filter(|e| !is_builtin(&e.name) && decode::<TrapSettings>(&e.settings).is_none()).count()
}

/// The presets of `doc` that no page uses, built-ins left out, in list order.
pub fn unused(doc: &Document) -> Vec<String> {
    rows(doc).into_iter().filter(|r| !r.built_in && assigned_pages(doc, &r.name).is_empty()).map(|r| r.name).collect()
}

/// The name a new preset of `doc` gets unless the user names it: `Trap Preset 1`, or the first
/// number after it that is free.
pub fn new_name(doc: &Document) -> String {
    let name = |n: usize| format!("Trap Preset {n}");
    // One more number than there are entries, so one is always free.
    let last = entries(doc).len() + 1;
    (1..last).map(name).find(|n| entry(doc, n).is_none()).unwrap_or_else(|| name(last))
}

// ---------- pages ----------

/// The trap preset name stored on `page`: `None` without an assignment. A stored [`DEFAULT`] or
/// blank name says no more than no assignment.
pub fn assigned(page: &Page) -> Option<&str> {
    page.trap_preset.as_deref().map(str::trim).filter(|name| !name.is_empty() && !same_name(name, DEFAULT))
}

/// What a page assigned preset `name` stores: nothing for [`DEFAULT`].
pub fn stored_name(name: &str) -> Option<&str> {
    if same_name(name, DEFAULT) {
        None
    } else if same_name(name, NO_TRAP) {
        Some(NO_TRAP)
    } else {
        Some(name)
    }
}

/// Assigns preset `name` to `page`; [`DEFAULT`] takes the page's assignment away. The caller has
/// checked that the document has the preset. Returns whether the page changed.
pub fn assign(page: &mut Page, name: &str) -> bool {
    let to = stored_name(name);
    let changed = page.trap_preset.as_deref() != to;
    if changed {
        page.trap_preset = to.map(str::to_owned);
    }
    changed
}

/// Why a page isn't trapped with the preset it names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The document has no preset of that name.
    Missing,
    /// The document's entry can't be read by this build.
    Unreadable,
}

/// What a page is trapped with.
#[derive(Clone, Debug, PartialEq)]
pub struct Effective {
    /// The preset used: the document's spelling, [`DEFAULT`] or [`NO_TRAP`].
    pub preset: String,
    /// Its settings; `None` when the page isn't trapped.
    pub settings: Option<TrapSettings>,
    /// Why the preset the page names isn't used; [`DEFAULT`] is instead.
    pub fault: Option<Fault>,
}

impl Effective {
    pub fn trapped(&self) -> bool {
        self.settings.is_some()
    }
}

/// What `page`, a document page of `doc`, is trapped with.
pub fn effective(doc: &Document, page: &Page) -> Effective {
    let default = |fault| Effective { preset: DEFAULT.to_owned(), settings: Some(settings(doc, DEFAULT).unwrap_or_default()), fault };
    match assigned(page) {
        None => default(None),
        Some(name) if same_name(name, NO_TRAP) => Effective { preset: NO_TRAP.to_owned(), settings: None, fault: None },
        Some(name) => match (entry(doc, name), settings(doc, name)) {
            (Some(e), Some(settings)) => Effective { preset: e.name.clone(), settings: Some(settings), fault: None },
            (Some(_), None) => default(Some(Fault::Unreadable)),
            (None, _) => default(Some(Fault::Missing)),
        },
    }
}

/// The warning for `page`, at 1-based `position`, when the preset it names can't be used.
pub fn warning(position: usize, page: &Page, effective: &Effective) -> Option<String> {
    let why = match effective.fault? {
        Fault::Missing => "this document lacks",
        Fault::Unreadable => "this version can't read",
    };
    Some(format!("page {position} names trap preset \"{}\", which {why}; using {DEFAULT}", assigned(page)?))
}

/// The [`warning`]s of the pages of `doc`, in page order.
pub fn warnings(doc: &Document) -> Vec<String> {
    doc.pages().filter_map(|(abs, _, page)| warning(abs + 1, page, &effective(doc, page))).collect()
}

/// The refusal of a page range that names nothing.
pub const NO_RANGE: &str = "type a page range, or choose All";

/// The 0-based pages the typed range `text` names in `doc`, ascending, each once; or why it names
/// none. Blank text is refused: the range reader takes it for every page.
pub fn named_pages(doc: &Document, text: &str, numbering: PageNumbering) -> std::result::Result<Vec<usize>, String> {
    if text.trim().is_empty() {
        return Err(NO_RANGE.to_owned());
    }
    let mut pages = resolve_page_range(Some(doc), text, doc.page_count(), numbering).map_err(|e| e.to_string())?;
    if pages.is_empty() {
        return Err(NO_RANGE.to_owned());
    }
    pages.sort_unstable();
    Ok(pages)
}

/// How many pages of `doc` have no preset assigned and so use [`DEFAULT`].
pub fn unassigned_pages(doc: &Document) -> usize {
    doc.pages().filter(|(_, _, page)| assigned(page).is_none()).count()
}

/// The 1-based positions of the document pages that preset `name` is assigned to, ascending. A page
/// without an assignment uses [`DEFAULT`] but isn't assigned to it, so that name has none.
pub fn assigned_pages(doc: &Document, name: &str) -> Vec<usize> {
    let name = name.trim();
    doc.pages().filter(|(_, _, page)| assigned(page).is_some_and(|n| same_name(n, name))).map(|(abs, _, _)| abs + 1).collect()
}

/// Pages assigned preset `from` are assigned `to` from now on: after a rename, or when `from` is
/// deleted and `to` replaces it. Returns how many pages changed.
pub fn rename_assigned(doc: &mut Document, from: &str, to: &str) -> usize {
    let (from, to) = (from.trim(), to.trim());
    let names_from = |page: &Page| assigned(page).is_some_and(|n| same_name(n, from));
    let mut changed = 0;
    // Spreads without such a page stay shared with the undo history.
    for spread in doc.spreads.iter_mut().filter(|s| s.pages.iter().any(names_from)) {
        for page in Arc::make_mut(spread).pages.iter_mut().filter(|p| names_from(p)) {
            changed += usize::from(assign(page, to));
        }
    }
    changed
}

/// Copies into `doc` the presets that pages coming from `src` name and `doc` lacks. A preset `doc`
/// has under the same name stays as it is.
pub fn adopt_presets(doc: &mut Document, src: &Document, pages: &[usize]) {
    for name in pages.iter().filter_map(|&abs| assigned(src.page(abs)?)) {
        if !is_builtin(name)
            && entry(doc, name).is_none()
            && let Some(e) = entry(src, name)
        {
            doc.presets.put(TrapSettings::ID, e.clone());
        }
    }
}

/// The part of a spread's sheet that one page's preset governs.
#[derive(Clone, Debug, PartialEq)]
pub struct SheetArea {
    /// The page's 1-based position in the document.
    pub page: usize,
    /// In spread coordinates, in points.
    pub rect: Rect,
    pub effective: Effective,
}

/// Spread `si` of `doc` cut into the parts its pages govern, left to right: together they are
/// [`sheet_rect`], without gaps or overlaps. Neighbours meet at the spine, or halfway between their
/// facing edges when these don't touch, so each part reaches over the bleed and the slug above,
/// below and beside its page. Anything farther out, such as printer's marks, goes with the nearest
/// part. Pages that lie on top of each other, as a damaged file may have them, can get a part
/// without width. Empty for a spread that doesn't exist or has no pages.
pub fn sheet_areas(doc: &Document, si: usize) -> Vec<SheetArea> {
    let Some(spread) = doc.spreads.get(si) else { return Vec::new() };
    let sheet = sheet_rect(&doc.settings, spread);
    let first = doc.first_page_of_spread(si);
    // A right-to-left bound spread lists its right page first.
    let mut pages: Vec<(usize, &Page)> = spread.pages.iter().enumerate().collect();
    pages.sort_by(|(_, a), (_, b)| a.x.total_cmp(&b.x));
    let mut x0 = sheet.x0;
    let mut areas = Vec::with_capacity(pages.len());
    for (i, &(index, page)) in pages.iter().enumerate() {
        let x1 = match pages.get(i + 1) {
            Some((_, next)) => ((page.bounds().x1 + next.x) / 2.0).max(x0).min(sheet.x1),
            None => sheet.x1,
        };
        let rect = Rect::new(x0, sheet.y0, x1, sheet.y1);
        areas.push(SheetArea { page: first + index + 1, rect, effective: effective(doc, page) });
        x0 = x1;
    }
    areas
}

/// A spread's sheet: its pages with the document's bleed and slug, whichever reaches farther on
/// each side, in spread coordinates.
pub fn sheet_rect(settings: &DocSettings, spread: &Spread) -> Rect {
    // A negative outset would take the sheet inside the trim.
    let outset = |v: [f64; 4]| spread.outset_rect(v.map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 }));
    [outset(settings.bleed), outset(settings.slug)].into_iter().flatten().fold(spread.bounds(), |sheet, r| sheet.union(r))
}

/// That preset `name` is assigned to `pages`, so it can't be deleted without a replacement.
pub fn in_use(name: &str, pages: &[usize]) -> String {
    format!("preset \"{}\" is used by pages {}", name.trim(), page_list(pages))
}

/// `3, 5-6` for the ascending positions 3, 5 and 6.
fn page_list(pages: &[usize]) -> String {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for &p in pages {
        match runs.last_mut() {
            Some((_, last)) if *last + 1 == p => *last = p,
            _ => runs.push((p, p)),
        }
    }
    let shown: Vec<String> = runs.iter().map(|&(a, b)| if a == b { a.to_string() } else { format!("{a}-{b}") }).collect();
    shown.join(", ")
}
