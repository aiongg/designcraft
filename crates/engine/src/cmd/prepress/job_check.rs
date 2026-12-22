//! `prepress.separationCheck`: what to look at in a document before its plates are made. The notes
//! change nothing and stop nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use craft_prepress::MAX_SPOT_INKS;
use designcraft_color::{Color, ColorType, Swatch, SwatchValue};
use designcraft_compose::Cache;
use designcraft_doc::{Asset, AssetId, Content, Document, Item, StrokeType, media_kind};
use designcraft_images::colour::PlacedSpace;
use designcraft_pdf::Standard;
use designcraft_pdf::inks::{DocInk, InkKind, ink_list};
use serde_json::{Value, json};

use super::printed::{Printed, each_printed};
use crate::cmd::preflight::ink_limit;
use crate::cmd::print::color::with_all_spots;
use crate::cmd::print::separation::placed;
use crate::cmd::{CommandSpec, LinkListChecks, bad, cmd, has_doc};
use crate::{Result, Session, trapping};

const ID: &str = "prepress.separationCheck";
/// How many colours, inks, graphics or areas a note names; its count says how many there are.
const MAX_ITEMS: usize = 10;

pub(super) fn spec() -> CommandSpec {
    cmd!(query "prepress.separationCheck", "Check Job for Separations", [], None,
        "{inkLimit?: percent (total ink; separates every spread, as preflight.run), flatten?: high|medium|low|ppi and standard? (what the job names, as file.exportPdf), allSpotsToProcess?: bool (the job's; default the Ink Manager's), placed?: true (false leaves out the notes about placed graphics, which take reading each file)} → {notes: [{kind, severity: warning|info, message, count?, items?: the first 10}]} — what to look at before separating the document; each kind once, warnings first, and nothing changes. It looks at what is on visible, printable layers of the document's pages, whatever `layers`, `nonPrinting` or `parentPages` a job has, and at the spots in use. Kinds: rgbColor (count = swatches + unnamed + locked; items {swatch}), rgbImage, unreadableGraphic, labImage, grayImage and unknownImageMode (placed graphics by the colour space of their file; items {name, page: from 1}), spotDuplicate (count of inks, pairs: count of pairs; items {inks: [a, b]}), spotLimit, inkLimit (items {message, page: from 1}), flattener, spotConverted (items {ink, target: an ink or \"process\"}), overprint (count of objects), trapping (whether plates are trapped; count of trap presets in the document)",
        has_doc, check)
}

/// The notes so far, warnings apart from the rest.
#[derive(Default)]
struct Notes {
    warnings: Vec<Value>,
    info: Vec<Value>,
}

impl Notes {
    fn warn(&mut self, kind: &str, message: impl Into<String>) -> &mut Value {
        push(&mut self.warnings, kind, "warning", message.into())
    }

    fn info(&mut self, kind: &str, message: impl Into<String>) -> &mut Value {
        push(&mut self.info, kind, "info", message.into())
    }
}

fn push<'a>(list: &'a mut Vec<Value>, kind: &str, severity: &str, message: String) -> &'a mut Value {
    list.push(json!({"kind": kind, "severity": severity, "message": message}));
    let last = list.len() - 1;
    &mut list[last]
}

/// "1 object", "3 objects".
fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// `values`, as far as a note lists them.
fn listed(values: impl IntoIterator<Item = Value>) -> Value {
    values.into_iter().take(MAX_ITEMS).collect()
}

fn check(s: &mut Session, p: &Value) -> Result<Value> {
    let limit = match p.get("inkLimit") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_f64().filter(|v| v.is_finite() && *v >= 0.0).ok_or_else(|| bad(ID, "`inkLimit`: a percentage"))? as f32),
    };
    let flattens = crate::cmd::export::flatten_settings(s, ID, p)?.is_some();
    let standard = match crate::cmd::str_param(p, "standard") {
        Some(name) => Standard::parse(name).ok_or_else(|| bad(ID, format!("unknown standard `{name}`")))?,
        None => Standard::None,
    };
    let all_spots = match p.get("allSpotsToProcess") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_bool().ok_or_else(|| bad(ID, "`allSpotsToProcess` must be true or false"))?),
    };
    let placed = match p.get("placed") {
        None | Some(Value::Null | Value::Bool(true)) => placed_graphics(s)?,
        Some(Value::Bool(false)) => Vec::new(),
        Some(_) => return Err(bad(ID, "`placed` must be true or false")),
    };
    let st = s.doc()?;
    let d = &with_all_spots(&st.doc, all_spots.unwrap_or(st.doc.inks.all_to_process));
    let cache = &s.cache;
    let mut overprinting = 0;
    let mut top: Vec<Item> = Vec::new();
    each_printed(d, cache, &mut |printed, _| {
        let Printed::Item { it, top: on_page } = printed else { return };
        overprinting += usize::from(overprints(d, it));
        if on_page {
            top.push(it.clone());
        }
    });
    let mut inks = ink_list(d);
    drop_unused(d, &mut inks);
    let mut notes = Notes::default();
    rgb_colors(d, &top, &mut notes);
    image_modes(&placed, &mut notes);
    spot_duplicates(&inks, &mut notes);
    spot_limit(&inks, &mut notes);
    if let Some(limit) = limit {
        ink_over(d, cache, limit, &mut notes)?;
    }
    spots_converted(&inks, &mut notes);
    if overprinting > 0 {
        let verb = if overprinting == 1 { "overprints" } else { "overprint" };
        let objects = counted(overprinting, "object", "objects");
        notes.info("overprint", format!("{objects} {verb} what is beneath. Overprint is kept on the plates."))["count"] = json!(overprinting);
    }
    let presets = trapping::stored(d);
    if trapping::AVAILABLE {
        let text = "Plates are trapped only when Trapping is Application Built-In in the Output section of Print, each page with its trap preset.";
        notes.info("trapping", text)["count"] = json!(presets);
    } else {
        let unused = match presets {
            0 => String::new(),
            n => format!(" The {} of this document {} no effect.", counted(n, "trap preset", "trap presets"), if n == 1 { "has" } else { "have" }),
        };
        notes.info("trapping", format!("The web version does not print, so it makes no traps.{unused}"))["count"] = json!(presets);
    }
    flattener(flattens, standard, &mut notes);
    let Notes { mut warnings, info } = notes;
    warnings.extend(info);
    Ok(json!({"notes": warnings}))
}

/// What becomes of transparent areas, as `file.print` makes the plates.
fn flattener(named: bool, standard: Standard, notes: &mut Notes) {
    if standard == Standard::PdfA2b {
        notes.warn("flattener", "PDF/A pages are written in RGB: every spot ink prints as process colors, and nothing overprints.");
    } else if standard == Standard::PdfX1a {
        notes.info("flattener", "PDF/X-1a flattens transparency in its inks: spot inks and overprinting in transparent areas are kept.");
    } else if named {
        let lost = "The transparency flattener makes pictures of transparent areas: spot inks in them print as process colors, and overprinting there is lost.";
        notes.warn("flattener", lost);
    } else {
        let kept = "Transparency is separated without a flattener. Opacity, gradient feathers and a drop shadow on its own print in their inks; objects with other soft effects, such as glows, print as pictures in process colors.";
        notes.info("flattener", kept);
    }
}

/// Whether the fill, stroke or stroke gap `it` paints is set to overprint, by itself or by its swatch.
fn overprints(d: &Document, it: &Item) -> bool {
    let (fill, st) = (&it.fill, &it.stroke);
    let stroked = !st.is_none() && st.weight > 0.0;
    (!fill.is_none() && d.set_to_overprint(&fill.swatch, fill.overprint))
        || (stroked && d.set_to_overprint(&st.swatch, st.overprint))
        // The gap shows between dashes, dots and stripes only.
        || (stroked
            && st.gap_swatch != designcraft_color::swatch::NONE
            && !matches!(d.stroke_kind(&st.kind), StrokeType::Solid)
            && d.set_to_overprint(&st.gap_swatch, st.gap_overprint))
}

/// The RGB value of a process swatch.
fn is_rgb(w: &Swatch) -> bool {
    matches!(w.value, SwatchValue::Color { color: Color::Rgb { .. }, color_type: ColorType::Process })
}

/// The gradient stops of `w` in an RGB colour of their own: without a swatch, or with one that is gone.
fn rgb_stops(d: &Document, w: &Swatch) -> usize {
    let SwatchValue::Gradient { gradient } = &w.value else { return 0 };
    let own = |name: Option<&str>| name.is_none_or(|name| d.swatch(name).is_none());
    gradient.stops.iter().filter(|stop| matches!(stop.color, Color::Rgb { .. }) && own(stop.swatch.as_deref())).count()
}

/// The swatches that `items` or a style name, and those they are made from.
fn used_swatches(d: &Document, items: &[Item]) -> BTreeSet<String> {
    let mut used = d.swatches_named_by(items);
    // The rule above footnotes is the document's, not an object's.
    let rule = &d.footnote_options.rule;
    if rule.on && d.stories.values().any(|story| !story.notes.is_empty()) {
        used.insert(rule.color.clone());
    }
    let names: Vec<String> = d.swatches.iter().map(|w| w.name.clone()).collect();
    used.extend(d.swatch_usages(&names).into_iter().filter(|usage| usage.styles > 0).map(|usage| usage.name));
    let mut todo: Vec<String> = used.iter().cloned().collect();
    while let Some(name) = todo.pop() {
        let made_from = d.swatch(&name).map(Swatch::references).unwrap_or_default();
        todo.extend(made_from.into_iter().filter(|name| used.insert(name.clone())));
    }
    used
}

/// The RGB swatches of the document, and the RGB colours without one that print. The special
/// swatches can't be edited, so a locked one counts only where it prints.
fn rgb_colors(d: &Document, items: &[Item], notes: &mut Notes) {
    let mut names: Vec<&str> = d.swatches.iter().filter(|w| is_rgb(w) && !w.hidden && !w.locked).map(|w| w.name.as_str()).collect();
    let swatches = names.len();
    let (mut unnamed, mut locked) = (0, 0);
    if d.swatches.iter().any(|w| rgb_stops(d, w) > 0 || is_rgb(w) && (w.hidden || w.locked)) {
        let used = used_swatches(d, items);
        for w in d.swatches.iter().filter(|w| used.contains(&w.name)) {
            unnamed += rgb_stops(d, w);
            if is_rgb(w) && w.locked {
                locked += 1;
                names.push(&w.name);
            } else if is_rgb(w) && w.hidden {
                unnamed += 1;
            }
        }
    }
    let count = swatches + unnamed + locked;
    if count == 0 {
        return;
    }
    let colors = counted(count, "RGB color", "RGB colors");
    let note = notes.warn("rgbColor", format!("{colors} will be converted to CMYK through the press profile when separating."));
    (note["count"], note["swatches"], note["unnamed"], note["locked"]) = (json!(count), json!(swatches), json!(unnamed), json!(locked));
    note["items"] = listed(names.into_iter().map(|name| json!({"swatch": name})));
}

/// A placed file that prints on a page.
pub(super) struct PlacedGraphic {
    pub(super) name: String,
    /// From 0.
    page: usize,
    /// `None` when the file can't be read.
    pub(super) space: Option<PlacedSpace>,
}

/// The placed files of a document. Finding them reads no file; what they say does, so an interface
/// reads them on another thread.
#[derive(Clone)]
pub struct PlacedFiles {
    /// Those that print, each once for a page, in page order.
    printed: Vec<(usize, Arc<Asset>)>,
    /// The PDFs in use, on any layer: a job chooses its layers, and each PDF can bring inks.
    pdfs: Vec<Arc<Asset>>,
}

impl PlacedFiles {
    /// Those of the active document.
    pub fn of(s: &Session) -> Result<Self> {
        let d = &s.doc()?.doc;
        let mut on_pages: BTreeSet<(usize, AssetId)> = BTreeSet::new();
        each_printed(d, &s.cache, &mut |printed, page| match printed {
            Printed::Item { it, .. } => {
                if let Content::Graphic(g) = &it.content {
                    on_pages.insert((page, g.asset));
                }
            }
            Printed::CellGraphic(g) => {
                on_pages.insert((page, g.asset));
            }
        });
        let files = on_pages.into_iter().filter_map(|(page, id)| Some((page, Arc::clone(d.assets.get(&id)?))));
        // A movie or a sound prints its poster, if anything.
        let printed = files.filter(|(_, a)| media_kind(&a.mime).is_none()).collect();
        Ok(PlacedFiles { printed, pdfs: placed::pdfs(d).cloned().collect() })
    }

    pub fn is_empty(&self) -> bool {
        self.printed.is_empty() && self.pdfs.is_empty()
    }

    /// Which files these are: the same until one is placed, moved to another page, linked anew or
    /// updated.
    pub fn key(&self) -> Value {
        let file = |a: &Asset| json!([a.name, a.data.key().0, a.link]);
        let printed: Vec<Value> = self.printed.iter().map(|(page, a)| json!([page, file(a)])).collect();
        json!([printed, self.pdfs.iter().map(|a| json!([a.page, file(a)])).collect::<Vec<_>>()])
    }

    pub(super) fn read(&self, checks: &mut LinkListChecks) -> Vec<PlacedGraphic> {
        let mut spaces: BTreeMap<AssetId, Option<PlacedSpace>> = BTreeMap::new();
        let mut graphic = |(page, a): &(usize, Arc<Asset>)| {
            let space = *spaces.entry(a.id).or_insert_with(|| space(checks, a));
            PlacedGraphic { name: a.name.clone(), page: *page, space }
        };
        self.printed.iter().map(&mut graphic).collect()
    }

    /// The notes of `prepress.separationCheck` about them. Reads every file `checks` doesn't know.
    pub fn notes(&self, checks: &mut LinkListChecks) -> Vec<Value> {
        let mut notes = Notes::default();
        image_modes(&self.read(checks), &mut notes);
        notes.warnings.into_iter().chain(notes.info).collect()
    }

    /// Finds the spot inks of the placed PDFs, which `placedInks: "known"` then lists. Reads every PDF not
    /// looked at before.
    pub fn find_inks(&self) {
        placed::look_at(&self.pdfs);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn space(checks: &mut LinkListChecks, a: &Asset) -> Option<PlacedSpace> {
    checks.facts(a).map(|facts| facts.space)
}

#[cfg(target_arch = "wasm32")]
fn space(_: &mut LinkListChecks, a: &Asset) -> Option<PlacedSpace> {
    a.data.load().ok().map(|bytes| designcraft_images::colour::raster_space(&bytes).unwrap_or_default())
}

/// [`PlacedFiles::read`] with what the session remembers of files.
pub(super) fn placed_graphics(s: &mut Session) -> Result<Vec<PlacedGraphic>> {
    let files = PlacedFiles::of(s)?;
    Ok(files.read(&mut s.link_checks))
}

/// The placed graphics that don't come in CMYK.
fn image_modes(placed: &[PlacedGraphic], notes: &mut Notes) {
    let of = |spaces: &[PlacedSpace]| placed.iter().filter(|g| g.space.is_some_and(|space| spaces.contains(&space))).collect::<Vec<_>>();
    let unread: Vec<&PlacedGraphic> = placed.iter().filter(|g| g.space.is_none()).collect();
    let mut tell = |graphics: Vec<&PlacedGraphic>, kind: &str, warns: bool, one: &str, many: &str| {
        if graphics.is_empty() {
            return;
        }
        let message = counted(graphics.len(), one, many);
        let note = if warns { notes.warn(kind, message) } else { notes.info(kind, message) };
        note["count"] = json!(graphics.len());
        note["items"] = listed(graphics.into_iter().map(|g| json!({"name": g.name, "page": g.page + 1})));
    };
    tell(
        of(&[PlacedSpace::Rgb]),
        "rgbImage",
        true,
        "placed graphic is in RGB. It is separated through the press profile.",
        "placed graphics are in RGB. They are separated through the press profile.",
    );
    tell(
        unread,
        "unreadableGraphic",
        true,
        "placed file can't be read, so its color mode isn't known.",
        "placed files can't be read, so their color modes aren't known.",
    );
    tell(
        of(&[PlacedSpace::Lab]),
        "labImage",
        false,
        "placed graphic is in Lab. It is separated through the press profile.",
        "placed graphics are in Lab. They are separated through the press profile.",
    );
    tell(
        of(&[PlacedSpace::Gray]),
        "grayImage",
        false,
        "placed graphic is in grayscale and prints on the Black plate, or in the swatch it is colored with.",
        "placed graphics are in grayscale and print on the Black plate, or in the swatch they are colored with.",
    );
    tell(
        of(&[PlacedSpace::Other, PlacedSpace::Unknown]),
        "unknownImageMode",
        false,
        "placed graphic is in a color mode this check can't tell. Look at its plates in Separations Preview.",
        "placed graphics are in a color mode this check can't tell. Look at their plates in Separations Preview.",
    );
}

fn spot_duplicates(inks: &[DocInk], notes: &mut Notes) {
    // Each pair is listed with both of its inks: once here, by the first.
    let mut told: BTreeSet<&str> = BTreeSet::new();
    let mut pairs: Vec<(&str, &str)> = Vec::new();
    for ink in inks {
        told.insert(&ink.name);
        pairs.extend(ink.duplicates.iter().filter(|other| !told.contains(other.name.as_str())).map(|other| (ink.name.as_str(), other.name.as_str())));
    }
    let count = inks.iter().filter(|ink| !ink.duplicates.is_empty()).count();
    let message = match pairs[..] {
        [] => return,
        [(a, b)] => format!("{a} and {b} print on separate plates."),
        _ => format!("{count} spot inks print the same ink as another on separate plates."),
    };
    let note = notes.warn("spotDuplicate", message);
    note["count"] = json!(count);
    note["pairs"] = json!(pairs.len());
    note["items"] = listed(pairs.into_iter().map(|(a, b)| json!({"inks": [a, b]})));
}

/// Takes the spots nothing uses out of `inks`, also as duplicates: a swatch library is no output. One
/// that a used ink is aliased to stays, as its plate is made.
fn drop_unused(d: &Document, inks: &mut Vec<DocInk>) {
    if !inks.iter().any(|ink| ink.kind == InkKind::Spot) {
        return;
    }
    let mut unused: BTreeSet<String> = d.unused_swatches().into_iter().collect();
    let plates: Vec<String> = inks.iter().filter(|ink| !unused.contains(&ink.name)).filter_map(|ink| ink.plate.clone()).collect();
    for plate in &plates {
        unused.remove(plate);
    }
    inks.retain(|ink| ink.kind != InkKind::Spot || !unused.contains(&ink.name));
    for ink in inks {
        ink.duplicates.retain(|other| !unused.contains(&other.name));
    }
}

/// Spots over the number a page separates into.
fn spot_limit(inks: &[DocInk], notes: &mut Notes) {
    let count = inks.iter().filter(|ink| !matches!(ink.kind, InkKind::Process(_)) && ink.own_plate()).count();
    if count > MAX_SPOT_INKS {
        let message =
            format!("This document uses {count} spot inks. A page separates into {MAX_SPOT_INKS} at most; the inks over that are not separated.");
        notes.warn("spotLimit", message)["count"] = json!(count);
    }
}

fn ink_over(d: &Document, cache: &Cache, limit: f32, notes: &mut Notes) -> Result<()> {
    let over = ink_limit::check(d, cache, limit)?;
    if !over.is_empty() {
        let areas = counted(over.len(), "area has", "areas have");
        let note = notes.warn("inkLimit", format!("{areas} more than {limit:.0}% ink in all."));
        note["count"] = json!(over.len());
        note["items"] = listed(over.into_iter().map(|issue| json!({"message": issue.message, "page": issue.page.map(|page| page + 1)})));
    }
    Ok(())
}

/// The spots without a plate of their own: aliased, or printed as process colour.
fn spots_converted(inks: &[DocInk], notes: &mut Notes) {
    let gone: Vec<&DocInk> = inks.iter().filter(|ink| !matches!(ink.kind, InkKind::Process(_)) && !ink.own_plate()).collect();
    let message = match gone[..] {
        [] => return,
        [ink] => match &ink.plate {
            Some(plate) => format!("{} prints on the {plate} plate.", ink.name),
            None => format!("{} prints as process color.", ink.name),
        },
        _ => format!("{} spot inks have no plate of their own: they print on another plate or as process color.", gone.len()),
    };
    let note = notes.info("spotConverted", message);
    note["count"] = json!(gone.len());
    note["items"] = listed(gone.into_iter().map(|ink| json!({"ink": ink.name, "target": ink.plate.as_deref().unwrap_or("process")})));
}
