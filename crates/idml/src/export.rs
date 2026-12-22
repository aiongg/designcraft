//! Document → IDML package.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use designcraft_color::{Color, ColorType, GradientKind, SwatchValue, swatch};
use designcraft_doc::{
    CharAttrs, CharFormat, ColumnsKind, Content, Document, Item, ListType, PageSide, ParaAttrs, ParaFormat, Rule, Shape, SpanColumns, Spread, Story,
    TextFrameOptions, story as st,
};
use designcraft_geom::{Affine, PathData};

use crate::base64_encode;
use crate::names::{self, CHAR_BUILTINS, OBJECT_BUILTINS, PARA_BUILTINS, escape_id, num, pt};
use crate::version::{ExportVersion, VersionReport, designmap_xml_for, for_version};
use crate::xml::{El, Node, document};

mod common;
mod designmap;
mod fonts_prefs;
mod graphics;
mod item;
mod missing_styles;
mod mixed_inks;
mod overprint;
mod spread;
mod story;
mod styles;
mod table;
mod text_attrs;
mod tints;

use common::{Tints, color_percent, pkg_root, tint_bases};
pub(crate) use common::{tint_value, uid};
use designmap::{CONTAINER, metadata_xmp};
pub(crate) use graphics::STROKE_STYLES;
pub(crate) use item::corner_names;
#[cfg(test)]
pub(crate) use item::path_to_uri;
pub(crate) use mixed_inks::Mixes;
pub(crate) use story::{range_attrs, range_overlays};
pub(crate) use styles::partly_visible;

const NO_PARA_ID: &str = "ParagraphStyle/$ID/[No paragraph style]";
/// The default TOC style, written for the first table of contents that has no saved TOC style of
/// its own; an import keeps it as that table's settings, not as a saved style.
const TOC_STYLE_ID: &str = "TOCStyle/$ID/DefaultTOCStyleName";
const TOC_STYLE_NAME: &str = "$ID/DefaultTOCStyleName";
const NO_CHAR_ID: &str = "CharacterStyle/$ID/[No character style]";

/// Export options.
#[derive(Clone, Debug)]
pub struct ExportOptions {
    /// Embed image data in the package (`<Contents>`). When false, images with a known link path
    /// are written as links only.
    pub embed_images: bool,
    /// Resolved neutral densities by ink name (`Cyan`, a spot swatch's name). An ink without an
    /// entry gets its typed density, else its default.
    pub ink_densities: BTreeMap<String, f32>,
    /// The IDML version to write. What an older one lacks is left out, and named in the warnings;
    /// a document with content that can't be left out is written for a later version than asked.
    pub version: ExportVersion,
}

/// A written package.
#[derive(Clone, Debug, Default)]
pub struct Exported {
    pub bytes: Vec<u8>,
    /// What is missing from it.
    pub warnings: Vec<String>,
    /// Those of `warnings` that only say what [`unwritten`](crate::unwritten) counts.
    pub counted: Vec<String>,
    /// The version it is for.
    pub version: ExportVersion,
}

impl Exported {
    /// The warnings for a report that lists the losses of [`unwritten`](crate::unwritten) too, so it says each once.
    pub fn warnings_beside_losses(&self) -> Vec<String> {
        self.warnings.iter().filter(|w| !self.counted.contains(w)).cloned().collect()
    }
}

impl Default for ExportOptions {
    fn default() -> Self {
        ExportOptions { embed_images: true, ink_densities: BTreeMap::new(), version: ExportVersion::default() }
    }
}

/// Export a document as an IDML package (ZIP bytes).
///
/// IDML has one sort key per index topic path. If native references disagree, the first
/// reference serialized for that path supplies its key, including an empty/default key.
/// Later references cannot overwrite it; no synthetic topic names or sort keys are created.
/// Consistent references retain their keys. Conflicting per-reference keys cannot all survive
/// this topic-level representation. This policy also applies to [`export_idml_with`].
pub fn export_idml(doc: &Document) -> Vec<u8> {
    export_idml_with(doc, &ExportOptions::default())
}

/// Export with options, using the index sort-key conflict policy of [`export_idml`].
pub fn export_idml_with(doc: &Document, opts: &ExportOptions) -> Vec<u8> {
    export_idml_report(doc, opts).0
}

/// [`export_idml_with`] and its warnings: an image written as a link only because the export's
/// embedded-image limit was reached is named in one, and so are the document's hyphenation
/// exceptions and embedded presets (not written to IDML), so the package is not silently incomplete.
/// Swatches that overprint by default are named too: IDML gets the attribute on what uses them.
pub fn export_idml_report(doc: &Document, opts: &ExportOptions) -> (Vec<u8>, Vec<String>) {
    export_with_limit(doc, opts, MAX_EMBEDDED_BYTES)
}

/// [`export_idml_report`] that can be watched and stopped: `step(number, of)` is called before
/// each story, parent spread and spread is written, and `false` stops the export, which then
/// returns nothing.
pub fn export_idml_steps(doc: &Document, opts: &ExportOptions, step: &mut dyn FnMut(usize, usize) -> bool) -> Option<Exported> {
    export_steps(doc, opts, MAX_EMBEDDED_BYTES, step)
}

pub(crate) fn export_with_limit(doc: &Document, opts: &ExportOptions, embed_limit: usize) -> (Vec<u8>, Vec<String>) {
    let written = export_steps(doc, opts, embed_limit, &mut |_, _| true).unwrap_or_default();
    (written.bytes, written.warnings)
}

fn export_steps(doc: &Document, opts: &ExportOptions, embed_limit: usize, step: &mut dyn FnMut(usize, usize) -> bool) -> Option<Exported> {
    let baked = overprint::with_defaults_on_objects(doc);
    let mut ex = Ex::new(baked.as_ref().unwrap_or(doc), opts);
    ex.embed_limit = embed_limit;
    ex.swatches_overprint = baked.is_some();
    let parts = ex.build(step)?;
    let defaults = overprint::default_count(doc);
    if defaults > 0 {
        ex.warnings.push(format!("{defaults} swatch overprint default(s) were written on the objects that use them"));
    }
    let exceptions = doc.hyphenation_exceptions.len();
    if exceptions > 0 {
        ex.counted.push(format!("{exceptions} hyphenation exception(s) are not written to IDML: the words they cover can break differently"));
    }
    let presets: usize = doc.presets.0.values().map(Vec::len).sum();
    if presets > 0 {
        ex.counted.push(format!("{presets} embedded preset(s) are not written to IDML"));
    }
    if crate::unwritten_trap_assignments(doc) > 0 {
        ex.counted.push("trap preset assignments are not written to IDML".into());
    }
    if ex.own_dashes.get() {
        ex.warnings.push("dashes and stripes that are no stroke style are not written to IDML: those strokes become dashed or solid ones".into());
    }
    let counted = ex.counted;
    let mut warnings = counted.clone();
    warnings.extend(ex.warnings);
    warnings.extend(ex.styles.warning());
    let (parts, version) = lowered(parts, opts.version, &mut warnings);
    Some(Exported { bytes: zip_parts(&parts), warnings, counted, version })
}

const DESIGNMAP: &str = "designmap.xml";

/// `parts` for `target`, what that leaves out added to `warnings`, and the version they are for.
fn lowered(parts: Vec<(String, Vec<u8>)>, target: ExportVersion, warnings: &mut Vec<String>) -> (Vec<(String, Vec<u8>)>, ExportVersion) {
    if target == ExportVersion::default() {
        return (parts, target);
    }
    // As the importer reads them, with the marks of the text and the images' data as written.
    let read = craft_xml::Options { pis: true, cdata: true, drop_blank_text: true, ..craft_xml::Options::default() };
    let read = read.strict().with_limits(craft_idml::xml_limits());
    let mut trees = Vec::with_capacity(parts.len());
    for (name, bytes) in &parts {
        match read.parse(bytes) {
            Ok(root) => trees.push((name.clone(), root)),
            Err(e) => {
                // The writer's own XML: only a part over the reader's limits comes here.
                let current = ExportVersion::default();
                warnings.push(format!("written for version {current}, not {target}: {name} can't be changed for an older version ({e})"));
                return (parts, current);
            }
        }
    }
    let (trees, report) = for_version(trees, target);
    version_warnings(&report, warnings);
    let written = report.written;
    let parts = trees
        .into_iter()
        .map(|(name, root)| {
            let bytes = if name == DESIGNMAP { designmap_xml_for(&root, written) } else { craft_idml::part_xml(&root) };
            (name, bytes)
        })
        .collect();
    (parts, written)
}

/// What the document used and the file for an older version lacks: a line for each feature.
/// Settings the document only states as off are left out without a word.
fn version_warnings(report: &VersionReport, warnings: &mut Vec<String>) {
    let written = report.written;
    for r in &report.raised {
        warnings.push(format!("Version raised to {written} because of {}: leaving it out would lose text", r.feature.label));
    }
    for d in report.dropped.iter().filter(|d| d.used > 0) {
        let also = if d.names.contains("ObjectExportOption") { ", and the alternative text in them" } else { "" };
        let kept = if d.names.contains("TopLeftCornerRadius") { "; corners of one shape keep it, with one radius for all" } else { "" };
        let places = if d.used == 1 { "place" } else { "places" };
        warnings.push(format!("Version {written} has no {}{also}: left out in {} {places}{kept}", d.feature.label, d.used));
    }
    let links = report.orphaned.get("Hyperlink").copied().unwrap_or(0);
    if links > 0 {
        warnings.push(format!("{links} hyperlink(s) from or to something left out were left out with it"));
    }
}

fn zip_parts(parts: &[(String, Vec<u8>)]) -> Vec<u8> {
    craft_idml::write_package(parts).unwrap_or_default()
}

struct Ex<'a> {
    d: &'a Document,
    opts: &'a ExportOptions,
    next: u64,
    swatch_ids: HashMap<String, String>,
    tints: Tints,
    mixes: Mixes<'a>,
    fonts: BTreeMap<String, BTreeSet<String>>,
    /// Item id → (prev frame, next frame) for threaded text frames.
    threads: HashMap<u64, (Option<u64>, Option<u64>)>,
    /// Cross-reference sources written so far: (Self, target anchor).
    xref_sources: Vec<(String, u64)>,
    /// `HyperlinkTextSource`s written into the stories: (Self, index in `Document::hyperlinks`).
    /// A link whose text crosses a paragraph gets one source per paragraph, since the element
    /// nests inside a `ParagraphStyleRange` (#1446).
    link_text_sources: Vec<(String, usize)>,
    /// Index topic path → first serialized sort key; See / See also cross-references.
    index_topics: BTreeMap<Vec<String>, String>,
    index_xrefs: Vec<(Vec<String>, &'static str, String)>,
    /// Bytes of image data written into `<Contents>` so far (see [`MAX_EMBEDDED_BYTES`]).
    embedded: usize,
    embed_limit: usize,
    /// A swatch of the document overprints by default (see [`overprint`]).
    swatches_overprint: bool,
    /// Images written as links because the embed limit was reached (one line per placement).
    warnings: Vec<String>,
    /// See [`Exported::counted`].
    counted: Vec<String>,
    /// Object style name → whether its chain or `[None]` sets corners, found once per style.
    style_corners: HashMap<String, bool>,
    /// The TOC styles to write, with the stories generated from each.
    toc_styles: Vec<styles::TocOut>,
    styles: missing_styles::StyleIds,
    /// A stroke with dashes or stripes of its own was written as a built-in type.
    own_dashes: std::cell::Cell<bool>,
}

/// Image bytes one export embeds, counting each placement (IDML holds a copy per placement): past
/// it a graphic that has a link of its own is written as that link without its contents (an
/// image with no link is always embedded: it has nowhere else to live).
const MAX_EMBEDDED_BYTES: usize = 512 * 1024 * 1024;

impl<'a> Ex<'a> {
    fn new(d: &'a Document, opts: &'a ExportOptions) -> Self {
        let mut ex = Ex {
            d,
            opts,
            next: d.next_id.saturating_add(0x100),
            swatch_ids: HashMap::new(),
            tints: tint_bases(d),
            mixes: Mixes::of(d),
            fonts: BTreeMap::new(),
            threads: HashMap::new(),
            xref_sources: Vec::new(),
            link_text_sources: Vec::new(),
            index_topics: BTreeMap::new(),
            index_xrefs: Vec::new(),
            embedded: 0,
            embed_limit: MAX_EMBEDDED_BYTES,
            swatches_overprint: false,
            warnings: Vec::new(),
            counted: Vec::new(),
            style_corners: HashMap::new(),
            toc_styles: styles::toc_styles_out(d),
            styles: missing_styles::StyleIds::of(d),
            own_dashes: std::cell::Cell::new(false),
        };
        ex.assign_swatch_ids();
        for s in d.stories.values() {
            for (i, f) in s.frames.iter().enumerate() {
                let prev = if i > 0 { Some(s.frames[i - 1].0) } else { None };
                let next = s.frames.get(i + 1).map(|f| f.0);
                ex.threads.insert(f.0, (prev, next));
            }
        }
        ex
    }

    fn fresh(&mut self) -> String {
        self.next += 1;
        uid(self.next)
    }

    fn assign_swatch_ids(&mut self) {
        let mut used: HashSet<String> = ["Swatch/None", "Color/Paper", "Color/Black", "Color/Registration"].iter().map(ToString::to_string).collect();
        self.swatch_ids.insert(swatch::NONE.into(), "Swatch/None".into());
        self.swatch_ids.insert(swatch::PAPER.into(), "Color/Paper".into());
        self.swatch_ids.insert(swatch::BLACK.into(), "Color/Black".into());
        self.swatch_ids.insert(swatch::REGISTRATION.into(), "Color/Registration".into());
        for s in &self.d.swatches {
            if self.swatch_ids.contains_key(&s.name) {
                continue;
            }
            let kind = match s.value {
                SwatchValue::Tint { .. } => "Tint",
                SwatchValue::Gradient { .. } => "Gradient",
                SwatchValue::None => "Swatch",
                _ if s.mixed.is_some() && self.mixes.writes(&s.name) => "MixedInk",
                _ => "Color",
            };
            let base = format!("{kind}/{}", escape_id(&s.name));
            let mut id = base.clone();
            let mut n = 2;
            while used.contains(&id) {
                id = format!("{base} {n}");
                n += 1;
            }
            used.insert(id.clone());
            self.swatch_ids.insert(s.name.clone(), id);
        }
    }

    /// The type of a stroke; `shows`: whether there is a stroke, whose own dashes would be missed.
    fn stroke_type(&self, kind: &designcraft_doc::StrokeType, shows: bool) -> String {
        names::stroke_type_out(kind, || {
            if shows {
                self.own_dashes.set(true);
            }
        })
    }

    /// The ids of the swatches the Swatches panel doesn't list. A spot ink is always listed: its name is its plate.
    fn unlisted_ids(&self) -> HashSet<String> {
        self.d.swatches.iter().filter(|w| w.hidden && !w.is_special() && !w.is_spot_color()).map(|w| self.sw(&w.name)).collect()
    }

    fn sw(&self, name: &str) -> String {
        self.swatch_ids.get(name).cloned().unwrap_or_else(|| "Swatch/None".into())
    }

    /// The overprint attribute of a paint in swatch `name` that has no such attribute in
    /// DesignCraft; `None` leaves it out, when no swatch of the document overprints by default. Off
    /// is written too, so the paint doesn't inherit the attribute of a style in another swatch.
    fn swatch_overprint(&self, name: &str) -> Option<&'static str> {
        self.swatches_overprint.then(|| common::bool_s(self.d.set_to_overprint(name, false)))
    }

    /// A swatch and a tint for an attribute that only takes a percentage: a tint swatch as its base colour.
    fn flat_paint(&self, swatch: &str, tint: f32) -> (String, f64) {
        match self.tints.get(swatch) {
            Some(Some((base, share))) => (self.sw(base), color_percent((share * tint).clamp(0.0, 1.0))),
            _ => (self.sw(swatch), color_percent(tint)),
        }
    }

    /// The package's parts, or nothing when `step` stopped the export.
    fn build(&mut self, step: &mut dyn FnMut(usize, usize) -> bool) -> Option<Vec<(String, Vec<u8>)>> {
        let d = self.d;
        let of = d.stories.values().len() + d.parents.len() + d.spreads.len();
        let mut number = 0;
        let mut next = || {
            number += 1;
            step(number, of).then_some(())
        };
        let mut parts = Vec::new();
        // Stories first (they register fonts).
        let mut story_parts = Vec::new();
        // With tint swatches the stories wait for the styles, which their colours and tints are checked against.
        let mut unchecked = Vec::new();
        for s in d.stories.values() {
            next()?;
            let name = format!("Stories/Story_{}.xml", uid(s.id.0));
            let el = self.story_el(s);
            let root = pkg_root("Story").child(self.styles.settle(el));
            if self.tints.is_empty() {
                story_parts.push((name, document(&root)));
            } else {
                unchecked.push((name, root));
            }
        }
        let mut styles = self.styles_part();
        let tint_check = self.tint_check(&mut styles);
        let checked = |mut root: El| {
            if let Some(check) = &tint_check {
                check.part(&mut root);
            }
            document(&root)
        };
        story_parts.extend(unchecked.into_iter().map(|(name, root)| (name, checked(root))));
        let styles = document(&styles);
        let mut masters = Vec::new();
        for sp in &d.parents {
            next()?;
            let name = format!("MasterSpreads/MasterSpread_{}.xml", uid(sp.id.0));
            let el = self.spread_el(sp, true);
            let el = self.styles.settle(el);
            masters.push((name, checked(pkg_root("MasterSpread").child(el))));
        }
        let mut spreads = Vec::new();
        for (si, sp) in d.spreads.iter().enumerate() {
            next()?;
            let name = format!("Spreads/Spread_{}.xml", uid(sp.id.0));
            let el = self.spread_el_doc(sp, si);
            let el = self.styles.settle(el);
            spreads.push((name, checked(pkg_root("Spread").child(el))));
        }
        let graphic = self.graphic_part();
        let fonts = self.fonts_part();
        let prefs = self.prefs_part();
        let designmap = self.designmap(&masters, &spreads, &story_parts);

        parts.push(("META-INF/container.xml".to_string(), CONTAINER.as_bytes().to_vec()));
        parts.push(("META-INF/metadata.xml".to_string(), metadata_xmp(d).into_bytes()));
        parts.push((DESIGNMAP.to_string(), designmap));
        parts.push(("Resources/Graphic.xml".to_string(), graphic));
        parts.push(("Resources/Fonts.xml".to_string(), fonts));
        parts.push(("Resources/Styles.xml".to_string(), styles));
        parts.push(("Resources/Preferences.xml".to_string(), prefs));
        parts.extend(masters);
        parts.extend(spreads);
        parts.extend(story_parts);
        Some(parts)
    }
}
