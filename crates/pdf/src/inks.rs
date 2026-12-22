//! The document's inks as a [`craft_prepress::InkSet`]: the four process inks, each spot swatch
//! with its color as the alternate, and the Ink Manager settings (aliases, spots to process).
//!
//! The document saves the Ink Manager by swatch name ([`designcraft_doc::InkManager`]); the set
//! is built from it whenever output needs it, so renaming or editing a swatch never leaves a
//! stale copy.
//!
//! [`ink_list`] resolves every ink the Ink Manager shows: its kind, print flag, neutral
//! density with its default, trapping type and sequence, screen, the plate it prints on, and
//! spot inks that would print as duplicate plates (#2949).

use std::collections::HashSet;

use craft_prepress::{Alternate, CmsConversion, Ink, InkId, InkSet, Process, Spot, neutral_density_from_l, normalize_name};
use designcraft_color::Color;
use designcraft_color::swatch::{ColorType, Swatch, SwatchValue};
use designcraft_doc::inks::{InkType, TrapSlot, cmyk_equivalent, trap_sequence};
use designcraft_doc::{Asset, Document, InkSettings, PlacedSpot, is_process_ink};

fn is_spot(w: &Swatch) -> bool {
    matches!(w.value, SwatchValue::Color { color_type: ColorType::Spot, .. })
}

/// The inks of `doc` with its Ink Manager settings applied. An alias whose target is neither a
/// process ink nor a spot swatch, or that would make a loop, is left out: that spot prints on
/// its own plate. So is every alias while [`designcraft_doc::InkManager::uses_aliases`] says no.
/// A varnish always prints on its own plate: it takes no alias and nothing converts it to
/// process, but other spots can be aliased to it.
pub fn ink_set(doc: &Document) -> InkSet {
    let mut set = spot_set(doc);
    if doc.inks.uses_aliases() {
        add_aliases(doc, &mut set);
    }
    if doc.inks.all_to_process {
        // Ink by ink, not `set_all_to_process`, which would convert the varnishes too.
        let varnishes = varnish_ids(doc, &set);
        let spots: Vec<InkId> = set.spots().map(|(id, _)| id).filter(|id| !varnishes.contains(id)).collect();
        for id in spots {
            set.set_to_process(id, true);
        }
    }
    set
}

/// The inks of `doc` with the aliases it stores, whether or not output uses them: what a new
/// alias must not make a loop with.
pub fn aliased_set(doc: &Document) -> InkSet {
    let mut set = spot_set(doc);
    add_aliases(doc, &mut set);
    set
}

/// The spot swatches of `doc` flagged as varnish.
pub fn varnishes(doc: &Document) -> impl Iterator<Item = &str> {
    doc.inks.inks.iter().map(|s| s.name.as_str()).filter(move |name| doc.is_varnish(name))
}

fn varnish_ids(doc: &Document, set: &InkSet) -> HashSet<InkId> {
    varnishes(doc).filter_map(|name| set.lookup(name)).collect()
}

/// The process inks and the spot swatches, each converted to process as its own setting says.
fn spot_set(doc: &Document) -> InkSet {
    let mut set = InkSet::new();
    for w in doc.swatches.iter().filter(|w| is_spot(w)) {
        let SwatchValue::Color { color, .. } = w.value else { continue };
        let alternate = match doc.inks.spot_color(color) {
            Color::Cmyk { c, m, y, k } => Alternate::Cmyk([c, m, y, k]),
            other => {
                let lab = other.to_lab();
                Alternate::Lab([lab.l, lab.a, lab.b])
            }
        };
        set.add(Ink::Spot(Spot { name: w.name.clone(), alternate, solidity: None }));
    }
    let varnishes = varnish_ids(doc, &set);
    for name in &doc.inks.to_process {
        if let Some(id) = spot_id(doc, &set, name).filter(|id| !varnishes.contains(id)) {
            set.set_to_process(id, true);
        }
    }
    set
}

fn spot_id(doc: &Document, set: &InkSet, name: &str) -> Option<InkId> {
    doc.swatch(name).filter(|w| is_spot(w)).and_then(|_| set.lookup(name))
}

fn add_aliases(doc: &Document, set: &mut InkSet) {
    let varnishes = varnish_ids(doc, set);
    for (from, to) in &doc.inks.aliases {
        add_alias(doc, set, &varnishes, from, to);
    }
}

/// Aliases spot `from` to ink `to` in `set`; `false` when that would make a loop. An alias of one of the `varnishes`,
/// or of or to an ink that is gone, does nothing.
fn add_alias(doc: &Document, set: &mut InkSet, varnishes: &HashSet<InkId>, from: &str, to: &str) -> bool {
    let target = Process::from_name(to).map(InkId::process).or_else(|| spot_id(doc, set, to));
    match (spot_id(doc, set, from), target) {
        // A swatch named as a process ink is that ink, which has no alias.
        (Some(from), Some(to)) if matches!(set.get(from), Some(Ink::Spot(_))) && !varnishes.contains(&from) => set.alias(from, to),
        _ => true,
    }
}

/// Takes out the stored aliases that close a loop. No output follows them ([`ink_set`]) and [`ink_list`] doesn't show
/// them, but each would take effect once another alias of its loop goes.
pub fn drop_alias_loops(doc: &mut Document) {
    let mut set = spot_set(doc);
    let varnishes = varnish_ids(doc, &set);
    let kept: Vec<bool> = doc.inks.aliases.iter().map(|(from, to)| add_alias(doc, &mut set, &varnishes, from, to)).collect();
    let mut kept = kept.into_iter();
    doc.inks.aliases.retain(|_| kept.next().unwrap_or(true));
}

/// How spot swatch `name` prints: the ink whose plate (or, converted, whose color) it takes
/// after aliases, and whether it prints as process color. That ink is a spot swatch, or a
/// process ink by name ([`process_alias`]). A name the set doesn't hold prints as itself on its
/// own plate.
pub fn spot_output<'a>(doc: &'a Document, set: &InkSet, name: &'a str) -> (&'a str, bool) {
    let Some(id) = set.lookup(name) else { return (name, false) };
    let end = set.alias_end(id).unwrap_or(id);
    let target = match set.get(end) {
        _ if end == id => name,
        Some(Ink::Process(p)) => p.name(),
        _ => swatch_of(doc, set, end).unwrap_or(name),
    };
    (target, set.plate_of(id).is_none())
}

/// Whether spot ink `name` of a placed PDF, which always prints on a plate of its own name, prints
/// otherwise than `doc` prints that ink itself: the swatch of that exact name is a process colour,
/// or its ink (without such a swatch, every spot) is converted to process or aliased to another
/// plate. A varnish never differs. `set` is `doc`'s [`ink_set`].
pub(crate) fn placed_ink_differs(doc: &Document, set: &InkSet, name: &str) -> bool {
    match doc.swatch(name).map(|w| &w.value) {
        Some(SwatchValue::Color { color_type: ColorType::Spot, .. }) => {
            let (ink, process) = spot_output(doc, set, name);
            process || ink != name
        }
        Some(SwatchValue::Color { .. }) => true,
        _ => doc.inks.all_to_process,
    }
}

/// The process ink whose plate spot swatch `name` prints on through its alias.
pub fn process_alias(set: &InkSet, name: &str) -> Option<Process> {
    let id = set.lookup(name)?;
    match set.get(set.alias_end(id).filter(|end| *end != id)?)? {
        Ink::Process(p) => Some(*p),
        Ink::Spot(_) => None,
    }
}

/// `tint` of process ink `p` alone, as CMYK.
pub(crate) fn process_tint(p: Process, tint: f32) -> Color {
    let mut inks = [0.0f32; 4];
    if let Some(v) = inks.get_mut(p.index()) {
        *v = if tint.is_finite() { tint.clamp(0.0, 1.0) } else { 1.0 };
    }
    let [c, m, y, k] = inks;
    Color::cmyk(c, m, y, k)
}

/// `inks`, a page's inks as separated from its PDF, with the Lab values of the document's Lab spots
/// as their alternates when Use Standard Lab Values For Spots is on. Every ink keeps its id.
pub fn with_lab_spots(doc: &Document, inks: InkSet) -> InkSet {
    if !doc.inks.use_lab_for_spots {
        return inks;
    }
    let mut out = InkSet::new();
    for (_, spot) in inks.spots() {
        let lab = doc.swatches.iter().filter(|w| is_spot(w) && w.name == spot.name).find_map(|w| match w.value {
            SwatchValue::Color { color: Color::Lab { l, a, b }, .. } => Some(Alternate::Lab([l, a, b])),
            _ => None,
        });
        // The set holds decoded names and `add` decodes what it gets: written out as a PDF name, each comes back as it was.
        let name = format!("/{}", spot.name.replace('#', "#23"));
        out.add(Ink::Spot(Spot { name, alternate: lab.unwrap_or(spot.alternate), solidity: spot.solidity }));
    }
    if out.len() == inks.len() { out } else { inks }
}

/// The first spot swatch that is ink `id`.
fn swatch_of<'a>(doc: &'a Document, set: &InkSet, id: InkId) -> Option<&'a str> {
    doc.swatches.iter().filter(|w| is_spot(w)).find(|w| set.lookup(&w.name) == Some(id)).map(|w| w.name.as_str())
}

/// What an ink of [`ink_list`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InkKind {
    Process(Process),
    /// A spot colour swatch.
    Spot,
    /// Neither a process ink nor a spot swatch: a placed graphic's spot ink, or another name with
    /// ink settings.
    Other,
}

/// Why two spot inks count as one ink printed on two plates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DuplicateReason {
    /// The names differ only in case or surrounding whitespace.
    SameName,
    /// The colours are equal in the same colour model.
    SameColor,
}

/// Another spot ink that prints the same ink on a plate of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Duplicate {
    pub name: String,
    pub reason: DuplicateReason,
}

/// One ink as the Ink Manager lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct DocInk {
    pub name: String,
    pub kind: InkKind,
    /// The Ink Manager's print setting ([`designcraft_doc::InkManager::prints`]): whether separated
    /// output makes a plate for this ink. Composite PDF and Separations Preview still show it.
    pub print: bool,
    /// The typed neutral density, else the default; `None` only for an [`InkKind::Other`]
    /// ink without a typed value.
    pub neutral_density: Option<f32>,
    pub default_neutral_density: Option<f32>,
    /// The ink whose plate it prints on: itself or the end of its alias chain. `None` when it
    /// prints as process colour.
    pub plate: Option<String>,
    /// Its own Ink Alias setting, whether or not output uses aliases now. `None` for one no output
    /// can follow: of a varnish, to an ink that is gone, or closing a loop.
    pub alias: Option<String>,
    /// Its own Convert to Process setting (All Spots to Process is the document's). A varnish
    /// keeps the setting but doesn't follow it.
    pub to_process: bool,
    /// A varnish: it prints on its own plate, and composites draw it clear.
    pub varnish: bool,
    /// Spot inks printing the same ink on plates of their own, the first
    /// [`MAX_DUPLICATES_LISTED`] in Swatches panel order. Empty for an ink that doesn't print.
    pub duplicates: Vec<Duplicate>,
    /// How many more such inks there are beyond `duplicates`.
    pub more_duplicates: usize,
    /// How trapping treats it: the chosen type, else the default.
    pub ink_type: InkType,
    pub default_ink_type: InkType,
    /// Its number in the trapping sequence, from 1. `None` without a plate of its own.
    pub sequence: Option<u32>,
    /// The value the sequence sorts it by when the user moved it ([`TrapSlot`]).
    pub stored_sequence: Option<u32>,
    /// Screen angle in degrees: the typed one, else the default.
    pub angle: f32,
    pub default_angle: f32,
    /// Screen frequency in lines per inch. `None` leaves the screen to the output device.
    pub frequency: Option<f32>,
}

impl DocInk {
    /// Whether it prints on a plate of its own.
    pub fn own_plate(&self) -> bool {
        self.plate.as_deref() == Some(self.name.as_str())
    }
}

/// An ink's place in the Ink Manager and the plate it prints on, before its settings are read.
struct Row<'a> {
    name: &'a str,
    kind: InkKind,
    /// A spot swatch's ink and colour.
    spot: Option<(InkId, Color)>,
    /// As [`DocInk::plate`].
    plate: Option<String>,
}

/// The rows of [`ink_list`], in its order.
fn rows<'a>(doc: &'a Document, set: &InkSet) -> Vec<Row<'a>> {
    let mut out: Vec<Row<'a>> =
        Process::ALL.into_iter().map(|p| Row { name: p.name(), kind: InkKind::Process(p), spot: None, plate: Some(p.name().into()) }).collect();
    let mut seen = HashSet::new();
    for w in doc.swatches.iter().filter(|w| is_spot(w)) {
        let SwatchValue::Color { color, .. } = w.value else { continue };
        let Some(id) = set.lookup(&w.name) else { continue };
        if matches!(set.get(id), Some(Ink::Process(_))) || !seen.insert(id.index()) {
            continue;
        }
        let (target, converted) = spot_output(doc, set, &w.name);
        out.push(Row { name: &w.name, kind: InkKind::Spot, spot: Some((id, color)), plate: (!converted).then(|| target.to_string()) });
    }
    let with_settings = doc.inks.inks.iter().filter(|s| !is_process_ink(&s.name) && s.has_plate_settings()).map(|s| s.name.as_str());
    // A placed ink that a spot swatch stands for is that swatch's row.
    let placed = placed_inks(doc).into_iter().filter(|name| set.lookup(name).is_none());
    for name in with_settings.chain(placed) {
        if out.iter().any(|i| i.name == name) {
            continue;
        }
        // A placed page goes in as it is: no setting converts or moves its inks.
        out.push(Row { name, kind: InkKind::Other, spot: None, plate: Some(name.to_string()) });
    }
    out
}

/// The spot inks `asset` prints on plates of its own: a placed PDF's. An image's spot channels aren't printed.
fn plate_inks(asset: &Asset) -> impl Iterator<Item = &str> {
    let spots: &[PlacedSpot] = if asset.mime == "application/pdf" { &asset.spots } else { &[] };
    spots.iter().map(|s| s.name.as_str())
}

/// The spot inks that placed graphics in use print on plates of their own, by name.
fn placed_inks(doc: &Document) -> std::collections::BTreeSet<&str> {
    if doc.assets.values().all(|a| a.spots.is_empty()) {
        return Default::default();
    }
    let used = doc.used_assets();
    used.iter().filter_map(|id| doc.assets.get(id)).flat_map(|a| plate_inks(a)).collect()
}

/// What [`simulate_note`] says of the spot inks in `{spots}` that aren't varnishes.
pub const SIMULATE_NOTE: &str = "Spot colors ({spots}) print as process colors. Do not use this for separations or final production.";
/// What it says of the varnishes in `{spots}`.
pub const SIMULATE_NOTE_VARNISHES: &str = "Varnishes ({spots}) are clear, so this print doesn't show them.";
/// The inks of either sentence when there are more than it names.
pub const SIMULATE_NOTE_MORE: &str = "{names} and {count} more";
/// How many inks either sentence names.
const SIMULATE_NOTE_NAMES: usize = 5;

/// What the user should know of Simulate Overprint for `doc`: every ink prints as process colour, so
/// the spot inks with a plate of their own don't stay spots, and the varnishes among them don't show.
/// `None` when `doc` has none. `tr` translates [`SIMULATE_NOTE`], [`SIMULATE_NOTE_VARNISHES`] and
/// [`SIMULATE_NOTE_MORE`].
pub fn simulate_note(doc: &Document, tr: impl Fn(&str) -> String) -> Option<String> {
    let rows = rows(doc, &ink_set(doc));
    let own_plate = |row: &&Row<'_>| !matches!(row.kind, InkKind::Process(_)) && row.plate.as_deref() == Some(row.name);
    let (varnishes, spots): (Vec<&str>, Vec<&str>) = rows.iter().filter(own_plate).map(|row| row.name).partition(|name| doc.is_varnish(name));
    let sentence = |text: &str, inks: &[&str]| {
        let (named, more) = inks.split_at(inks.len().min(SIMULATE_NOTE_NAMES));
        let names = match (named, more.len()) {
            ([], _) => return None,
            (_, 0) => named.join(", "),
            (_, count) => tr(SIMULATE_NOTE_MORE).replace("{count}", &count.to_string()).replace("{names}", &named.join(", ")),
        };
        Some(tr(text).replace("{spots}", &names))
    };
    let sentences: Vec<String> = [sentence(SIMULATE_NOTE, &spots), sentence(SIMULATE_NOTE_VARNISHES, &varnishes)].into_iter().flatten().collect();
    (!sentences.is_empty()).then(|| sentences.join(" "))
}

/// Every ink of [`ink_list`] by name, with what the trapping sequence needs of it.
pub fn trap_slots(doc: &Document) -> Vec<(String, TrapSlot)> {
    let rows = rows(doc, &ink_set(doc));
    rows.into_iter().map(|r| (r.name.to_string(), slot(doc, &r))).collect()
}

fn slot(doc: &Document, row: &Row<'_>) -> TrapSlot {
    TrapSlot { own_plate: row.plate.as_deref() == Some(row.name), stored: doc.inks.settings(row.name).and_then(|s| s.trap_sequence) }
}

/// An ink's screen, as printing separations applies it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    /// Degrees, 0 up to 360.
    pub angle: f32,
    /// Lines per inch. `None` leaves the screen to the output device.
    pub frequency: Option<f32>,
}

/// Every ink of `doc`: the four process inks, the spot swatches in Swatches panel order, then
/// the names that are neither ([`InkKind::Other`]): those with ink settings in the order they were
/// set, and the other spot inks of placed graphics. A spot swatch named exactly as a process ink is
/// that process ink and has no row.
pub fn ink_list(doc: &Document) -> Vec<DocInk> {
    let set = ink_set(doc);
    let aliases = aliased_set(doc);
    let rows = rows(doc, &set);
    let slots: Vec<TrapSlot> = rows.iter().map(|r| slot(doc, r)).collect();
    let mut cms: Option<CmsConversion> = None;
    // Each spot row's colour, for duplicate detection.
    let mut colors: Vec<(usize, Color)> = Vec::new();
    let mut out: Vec<DocInk> = Vec::with_capacity(rows.len());
    for (row, (slot, sequence)) in rows.into_iter().zip(slots.iter().zip(trap_sequence(&slots))) {
        let settings = doc.ink_settings(row.name);
        let default = match (row.kind, row.spot) {
            (InkKind::Process(p), _) => Some(p.neutral_density()),
            (_, Some((id, color))) => Some(spot_density(&set, id, color, cms.get_or_insert_with(printing_cms))),
            _ => None,
        };
        if let Some((_, color)) = row.spot {
            colors.push((out.len(), color));
        }
        out.push(DocInk {
            name: row.name.to_string(),
            kind: row.kind,
            print: settings.print,
            neutral_density: settings.neutral_density.or(default),
            default_neutral_density: default,
            plate: row.plate,
            alias: row.spot.and_then(|(id, _)| alias_name(doc, &aliases, id)),
            to_process: row.spot.is_some() && doc.inks.to_process.iter().any(|n| n == row.name),
            varnish: row.spot.is_some() && settings.varnish,
            duplicates: Vec::new(),
            more_duplicates: 0,
            ink_type: settings.resolved_ink_type(),
            default_ink_type: settings.default_ink_type(),
            sequence,
            stored_sequence: slot.stored,
            angle: settings.resolved_angle(),
            default_angle: settings.default_angle(),
            frequency: settings.resolved_frequency(),
        });
    }
    mark_duplicates(&mut out, &colors);
    out
}

/// The ink that ink `id` is aliased to, by name.
fn alias_name(doc: &Document, set: &InkSet, id: InkId) -> Option<String> {
    let to = set.alias_of(id)?;
    match set.get(to)? {
        Ink::Process(p) => Some(p.name().to_string()),
        Ink::Spot(_) => swatch_of(doc, set, to).map(str::to_string),
    }
}

/// The settings of the ink output calls `name`, a plate name as [`craft_prepress::Plates`] lists
/// it: process names as [`designcraft_doc::InkManager::prints`] matches them, spot names compared
/// after [`normalize_name`].
fn plate_settings<'a>(doc: &'a Document, name: &str) -> Option<&'a InkSettings> {
    let name = normalize_name(name);
    if is_process_ink(&name) {
        return doc.inks.settings(&name);
    }
    doc.inks.inks.iter().find(|s| !is_process_ink(&s.name) && normalize_name(&s.name) == name)
}

/// Whether output makes a plate for ink `name`, matched as `plate_settings` does.
pub fn prints(doc: &Document, name: &str) -> bool {
    plate_settings(doc, name).is_none_or(|s| s.print)
}

/// The screen the document gives ink `name`, a plate name matched as [`prints`] does.
pub fn screen(doc: &Document, name: &str) -> Screen {
    match plate_settings(doc, name) {
        Some(s) => Screen { angle: s.resolved_angle(), frequency: s.resolved_frequency() },
        None => Screen { angle: designcraft_doc::inks::default_angle(&normalize_name(name)), frequency: None },
    }
}

/// The working CMYK space as output converts to it, built as the Separations Preview builds
/// its printing condition; FOGRA39 when the output intent can't be read.
fn printing_cms() -> CmsConversion {
    designcraft_color::cms::active()
        .output_intent()
        .ok()
        .and_then(|intent| CmsConversion::new(&intent.icc).ok())
        .unwrap_or_else(CmsConversion::fogra39)
}

/// A spot ink's default neutral density: from the L\* of the CMYK it prints as when converted
/// to process colour, or of its swatch colour when that conversion fails.
fn spot_density(set: &InkSet, id: InkId, color: Color, cms: &CmsConversion) -> f32 {
    // The same whichever values a Lab spot shows with.
    if matches!(color, Color::Lab { .. }) {
        return neutral_density_from_l(cmyk_equivalent(color).to_lab().l);
    }
    let lab = match set.spot_cmyk(id, cms) {
        Some([c, m, y, k]) => Color::Cmyk { c, m, y, k }.to_lab(),
        None => color.to_lab(),
    };
    neutral_density_from_l(lab.l)
}

/// How many duplicates a row of [`ink_list`] names; [`DocInk::more_duplicates`] counts the rest, so a
/// palette of many same-colour spots doesn't list every pair.
pub const MAX_DUPLICATES_LISTED: usize = 8;

/// Fills `duplicates` among the spot rows `colors` names (row index and swatch colour) that
/// print, on their own plate: an ink output makes no plate for duplicates nothing.
fn mark_duplicates(out: &mut [DocInk], colors: &[(usize, Color)]) {
    let key = |name: &str| name.trim().to_lowercase();
    // Row, colour, name compared case- and space-blind, and the name itself.
    let own: Vec<(usize, Color, String, String)> = colors
        .iter()
        .filter_map(|&(i, c)| {
            let ink = out.get(i).filter(|ink| ink.print && ink.plate.as_deref() == Some(ink.name.as_str()))?;
            Some((i, c, key(&ink.name), ink.name.clone()))
        })
        .collect();
    for (n, (a, ca, ka, na)) in own.iter().enumerate() {
        for (b, cb, kb, nb) in &own[n + 1..] {
            // A varnish's colour only marks it on screen, so an equal one says nothing about the ink.
            let varnish = [a, b].into_iter().any(|row| out.get(*row).is_some_and(|ink| ink.varnish));
            let reason = if ka == kb {
                DuplicateReason::SameName
            } else if !varnish && same_color(*ca, *cb) {
                DuplicateReason::SameColor
            } else {
                continue;
            };
            note_duplicate(out, *a, nb, reason);
            note_duplicate(out, *b, na, reason);
        }
    }
}

/// Adds `name` to row `row`'s duplicates, or counts it once the row names
/// [`MAX_DUPLICATES_LISTED`].
fn note_duplicate(out: &mut [DocInk], row: usize, name: &str, reason: DuplicateReason) {
    let Some(ink) = out.get_mut(row) else { return };
    if ink.duplicates.len() < MAX_DUPLICATES_LISTED {
        ink.duplicates.push(Duplicate { name: name.to_string(), reason });
    } else {
        ink.more_duplicates += 1;
    }
}

/// Same colour model with every component equal to 0.1 percent.
fn same_color(a: Color, b: Color) -> bool {
    let q = |v: f32| (v * 1000.0).round() as i64;
    match (a, b) {
        (Color::Cmyk { c, m, y, k }, Color::Cmyk { c: c2, m: m2, y: y2, k: k2 }) => [c, m, y, k].map(q) == [c2, m2, y2, k2].map(q),
        (Color::Rgb { r, g, b }, Color::Rgb { r: r2, g: g2, b: b2 }) => [r, g, b].map(q) == [r2, g2, b2].map(q),
        (Color::Gray { k }, Color::Gray { k: k2 }) => q(k) == q(k2),
        // In percent of L's range.
        (Color::Lab { l, a, b }, Color::Lab { l: l2, a: a2, b: b2 }) => [l, a, b].map(|v| q(v / 100.0)) == [l2, a2, b2].map(|v| q(v / 100.0)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use designcraft_color::Color;
    use designcraft_doc::build::NewDocument;

    fn spot(d: &mut Document, name: &str, color: Color) {
        d.swatches.push(Swatch {
            name: name.into(),
            value: SwatchValue::Color { color, color_type: ColorType::Spot },
            locked: false,
            named: true,
            hidden: false,
            overprint: false,
            imported: false,
        });
    }

    /// The note names the spots that lose a plate of their own, at most five of them, and apart from them the varnishes,
    /// which print as nothing.
    #[test]
    fn the_simulate_overprint_note_names_the_spots_with_a_plate() {
        let mut d = Document::new(&NewDocument::default());
        let note = |d: &Document| simulate_note(d, str::to_owned).unwrap_or_default();
        assert_eq!(note(&d), "");
        for name in ["Gold", "Navy", "Converted", "Aliased", "On Black"] {
            spot(&mut d, name, Color::Cmyk { c: 0.0, m: 0.2, y: 0.8, k: 0.1 });
        }
        d.inks.to_process = vec!["Converted".into()];
        d.inks.aliases = vec![("Aliased".into(), "Navy".into()), ("On Black".into(), "Black".into())];
        assert!(note(&d).starts_with("Spot colors (Gold, Navy) print as process colors."), "{}", note(&d));
        for name in ["A", "B", "C", "D"] {
            spot(&mut d, name, Color::Cmyk { c: 0.5, m: 0.0, y: 0.0, k: 0.0 });
        }
        assert!(note(&d).contains("(Gold, Navy, A, B, C and 1 more)"), "{}", note(&d));
        d.inks.set("Navy", |ink| ink.varnish = true);
        let both = note(&d);
        assert!(both.contains("(Gold, A, B, C, D) print as process") && both.contains("Varnishes (Navy) are clear"), "{both}");
        d.inks.all_to_process = true;
        assert!(note(&d).starts_with("Varnishes (Navy)"), "{}", note(&d));
        d.inks.set("Navy", |ink| ink.varnish = false);
        assert_eq!(note(&d), "");
    }

    #[test]
    fn aliases_follow_chains_and_converted_inks_print_as_process() {
        let mut d = Document::new(&NewDocument::default());
        spot(&mut d, "Gold", Color::Cmyk { c: 0.0, m: 0.2, y: 0.8, k: 0.1 });
        spot(&mut d, "Bronze", Color::Rgb { r: 0.6, g: 0.4, b: 0.2 });
        spot(&mut d, "Copper", Color::Cmyk { c: 0.0, m: 0.5, y: 0.6, k: 0.2 });
        d.inks.aliases = vec![("Gold".into(), "Bronze".into()), ("Bronze".into(), "Copper".into()), ("Copper".into(), "Gold".into())];
        d.inks.to_process = vec!["Copper".into()];
        let set = ink_set(&d);
        assert_eq!(set.spots().map(|(_, s)| s.name.as_str()).collect::<Vec<_>>(), ["Gold", "Bronze", "Copper"]);
        // The loop-closing alias is refused, so Gold → Bronze → Copper, which is converted.
        assert_eq!(spot_output(&d, &set, "Gold"), ("Copper", true));
        assert_eq!(spot_output(&d, &set, "Copper"), ("Copper", true));
        d.inks.to_process.clear();
        let set = ink_set(&d);
        assert_eq!(spot_output(&d, &set, "Bronze"), ("Copper", false));
        assert_eq!(spot_output(&d, &set, "Unknown"), ("Unknown", false));
        d.inks.all_to_process = true;
        assert!(spot_output(&d, &ink_set(&d), "Gold").1);
    }

    #[test]
    fn a_varnish_keeps_its_own_plate_whatever_converts_or_aliases_spots() {
        let mut d = Document::new(&NewDocument::default());
        let color = Color::Cmyk { c: 0.0, m: 0.0, y: 0.0, k: 0.1 };
        for name in ["Gloss", "Gold", "Silver"] {
            spot(&mut d, name, color);
        }
        d.inks.set("Gloss", |s| s.varnish = true);
        // The varnish's own alias and conversion don't count. Silver prints on the varnish's plate while aliases are used.
        d.inks.aliases = vec![("Gloss".into(), "Gold".into()), ("Silver".into(), "Gloss".into())];
        for (all, own) in [(false, true), (true, false), (true, true)] {
            d.inks.all_to_process = all;
            d.inks.to_process = if own { vec!["Gloss".into(), "Gold".into()] } else { Vec::new() };
            let set = ink_set(&d);
            assert_eq!(spot_output(&d, &set, "Gloss"), ("Gloss", false), "all {all}, own {own}");
            assert_eq!(spot_output(&d, &set, "Silver"), if all { ("Silver", true) } else { ("Gloss", false) }, "all {all}, own {own}");
            assert!(spot_output(&d, &set, "Gold").1, "all {all}, own {own}");
        }
    }

    /// Every way three spots can be aliased (to nothing, each other, Cyan, a missing ink) and converted, under both
    /// document switches, against the rules written out plainly: the first alias of a loop holds, an alias is followed
    /// before the conversion of the ink it ends at, and a switch that leaves aliases unused leaves them all unused.
    #[test]
    fn plates_follow_the_rules_for_every_mix_of_aliases_and_conversions() {
        const SPOTS: [&str; 3] = ["A", "B", "C"];
        const TARGETS: [Option<&str>; 6] = [None, Some("A"), Some("B"), Some("C"), Some("Cyan"), Some("Missing")];
        /// The ink `name` ends on along `aliases`.
        fn end<'a>(aliases: &[(&'a str, &'a str)], name: &'a str) -> &'a str {
            aliases.iter().find(|(from, _)| *from == name).map_or(name, |(_, to)| end(aliases, to))
        }
        let mut d = Document::new(&NewDocument::default());
        for (i, name) in SPOTS.into_iter().enumerate() {
            spot(&mut d, name, Color::Cmyk { c: 0.2 * i as f32, m: 0.2, y: 0.8, k: 0.1 });
        }
        for case in 0..6 * 6 * 6 * 8 * 4 {
            let digit = |place: usize, base: usize| case / place % base;
            let wanted = [TARGETS[digit(1, 6)], TARGETS[digit(6, 6)], TARGETS[digit(36, 6)]];
            let converted: Vec<&str> = SPOTS.into_iter().enumerate().filter(|(i, _)| (digit(216, 8) >> i) & 1 == 1).map(|(_, n)| n).collect();
            d.inks.aliases = SPOTS.iter().zip(wanted).filter_map(|(from, to)| Some((from.to_string(), to?.to_string()))).collect();
            d.inks.to_process = converted.iter().map(|n| n.to_string()).collect();
            d.inks.all_to_process = digit(1728, 2) == 1;
            d.inks.disable_aliases = digit(3456, 2) == 1;

            let mut stored: Vec<(&str, &str)> = Vec::new();
            for (from, to) in SPOTS.into_iter().zip(wanted) {
                if let Some(to) = to.filter(|to| *to != "Missing" && end(&stored, to) != from) {
                    stored.push((from, to));
                }
            }
            let used: &[(&str, &str)] = if d.inks.all_to_process || d.inks.disable_aliases { &[] } else { &stored };
            let plate = |name: &'static str| {
                let end = end(used, name);
                (end == "Cyan" || !(d.inks.all_to_process || converted.contains(&end))).then(|| end.to_string())
            };
            let rows = rows(&d, &ink_set(&d));
            let got: Vec<Option<String>> = rows.iter().filter(|r| r.kind == InkKind::Spot).map(|r| r.plate.clone()).collect();
            assert_eq!(got, SPOTS.map(plate), "{:?}", d.inks);
            let aliases = aliased_set(&d);
            let kept = SPOTS.map(|n| aliases.lookup(n).and_then(|id| alias_name(&d, &aliases, id)));
            assert_eq!(kept, SPOTS.map(|n| stored.iter().find(|(from, _)| *from == n).map(|(_, to)| to.to_string())), "{:?}", d.inks);
        }
    }

    #[test]
    fn spots_differing_in_case_are_duplicates_until_aliased() {
        let mut d = Document::new(&NewDocument::default());
        spot(&mut d, "Metallic Gold", Color::Cmyk { c: 0.0, m: 0.2, y: 0.8, k: 0.1 });
        spot(&mut d, "METALLIC GOLD", Color::Cmyk { c: 0.0, m: 0.25, y: 0.7, k: 0.1 });
        spot(&mut d, "Navy", Color::Cmyk { c: 1.0, m: 0.8, y: 0.0, k: 0.4 });
        let dups = |d: &Document, name: &str| {
            let list = ink_list(d);
            let ink = list.iter().find(|i| i.name == name).cloned();
            ink.map(|i| (i.plate, i.duplicates)).unwrap_or_default()
        };
        let (plate, of_mixed) = dups(&d, "Metallic Gold");
        assert_eq!(plate.as_deref(), Some("Metallic Gold"), "each prints on its own plate");
        assert_eq!(of_mixed, [Duplicate { name: "METALLIC GOLD".into(), reason: DuplicateReason::SameName }]);
        let (plate, of_upper) = dups(&d, "METALLIC GOLD");
        assert_eq!(plate.as_deref(), Some("METALLIC GOLD"));
        assert_eq!(of_upper, [Duplicate { name: "Metallic Gold".into(), reason: DuplicateReason::SameName }]);
        assert!(dups(&d, "Navy").1.is_empty());
        d.inks.aliases.push(("METALLIC GOLD".into(), "Metallic Gold".into()));
        assert!(dups(&d, "Metallic Gold").1.is_empty() && dups(&d, "METALLIC GOLD").1.is_empty(), "the alias clears both");
    }

    #[test]
    fn a_spot_that_does_not_print_duplicates_nothing() {
        let mut d = Document::new(&NewDocument::default());
        let gold = Color::Cmyk { c: 0.0, m: 0.2, y: 0.8, k: 0.1 };
        spot(&mut d, "Gold", gold);
        spot(&mut d, "Gold 2", gold);
        let dups = |d: &Document, name: &str| ink_list(d).into_iter().find(|i| i.name == name).map(|i| i.duplicates).unwrap_or_default();
        assert!(!dups(&d, "Gold").is_empty(), "the same colour on two plates");
        d.inks.set("Gold 2", |s| s.print = false);
        assert!(dups(&d, "Gold").is_empty() && dups(&d, "Gold 2").is_empty(), "output makes one plate");
    }

    #[test]
    fn darker_spots_default_to_higher_densities_within_range() {
        let mut d = Document::new(&NewDocument::default());
        spot(&mut d, "Gold", Color::Cmyk { c: 0.0, m: 0.1, y: 0.5, k: 0.0 });
        spot(&mut d, "Navy", Color::Rgb { r: 0.05, g: 0.08, b: 0.3 });
        let list = ink_list(&d);
        let density = |name: &str| list.iter().find(|i| i.name == name).and_then(|i| i.default_neutral_density);
        let (Some(gold), Some(navy)) = (density("Gold"), density("Navy")) else { panic!("spot defaults: {list:?}") };
        assert!(navy > gold, "Navy {navy} is darker than Gold {gold}");
        let range = craft_prepress::MIN_NEUTRAL_DENSITY..=craft_prepress::MAX_NEUTRAL_DENSITY;
        assert!(range.contains(&gold) && range.contains(&navy), "{gold} {navy}");
    }
}
