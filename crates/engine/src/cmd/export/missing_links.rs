//! Placed images whose linked file isn't found: what an export draws in their place, page by page.

use std::collections::{HashMap, HashSet};

use designcraft_doc::{Asset, AssetId, Content, Document, Proxy, Unavailable};
use designcraft_pdf::{PdfOptions, Place, PlacedImage};
use serde_json::{Value, json};

use super::Result;
use super::pdf::PrintPdf;

/// The longest file path a warning shows, in characters.
const MAX_SHOWN_PATH: usize = 260;

const PDF: &str = "application/pdf";

/// What an export draws for a missing image.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Used {
    Skipped,
    /// The preview the document keeps, of `pixels`, with its resolution at the placed size.
    Preview {
        pixels: (u32, u32),
        ppi: Option<f64>,
    },
}

/// An image whose linked file isn't found, on one page or parent.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MissingLink {
    asset: AssetId,
    name: String,
    path: Option<String>,
    /// `page 2`, `parent A-Parent`.
    place: String,
    /// The page's name, or `place` for a parent.
    page: String,
    used: Used,
}

impl MissingLink {
    pub(crate) fn asset(&self) -> AssetId {
        self.asset
    }

    /// The pixels of what is drawn in its place.
    pub(super) fn pixels(&self) -> Option<(u32, u32)> {
        match self.used {
            Used::Skipped => None,
            Used::Preview { pixels, .. } => Some(pixels),
        }
    }

    /// The page's name, or `parent A-Parent`.
    pub(super) fn page(&self) -> &str {
        &self.page
    }

    /// What the export says of it.
    pub(crate) fn warning(&self) -> String {
        let (name, place, path) = (&self.name, &self.place, shown_path(self.path.as_deref()));
        match self.used {
            Used::Skipped => format!("image `{name}` on {place} is missing{path} and was skipped."),
            Used::Preview { pixels: (w, h), ppi } => {
                let ppi = ppi.map(|ppi| format!(", about {ppi:.0} ppi at this size")).unwrap_or_default();
                format!("image `{name}` on {place}: the linked file was not found{path}; its preview was used ({w} x {h} px{ppi}).")
            }
        }
    }

    /// Its entry in a result's `missingLinks`: `{name, path, page, used, ppi?}`.
    pub(crate) fn value(&self) -> Value {
        let used = if self.used == Used::Skipped { "skipped" } else { "preview" };
        let mut out = json!({"name": self.name, "path": self.path, "page": self.page, "used": used});
        if let Used::Preview { ppi: Some(ppi), .. } = self.used
            && let Some(o) = out.as_object_mut()
        {
            o.insert("ppi".into(), json!(ppi.round()));
        }
        out
    }
}

/// ` (path)`, a long path cut to its end.
fn shown_path(path: Option<&str>) -> String {
    let Some(path) = path else { return String::new() };
    let long = path.chars().count().saturating_sub(MAX_SHOWN_PATH);
    if long == 0 { format!(" ({path})") } else { format!(" (…{})", path.chars().skip(long).collect::<String>()) }
}

/// Whether `a`'s file isn't where its link says or can't be opened, or the document never had its bytes. The file isn't
/// read.
fn not_found(a: &Asset) -> bool {
    match a.data.linked_source() {
        Some(source) => !crate::asset_io::candidates(source).iter().any(|path| crate::io::is_file(path) && crate::io::open(path).is_ok()),
        None => a.data.is_empty(),
    }
}

/// The preview that stands in for `a` when its file is missing. It shows every layer of a PDF, so a placement that chooses
/// layers has none.
fn stand_in(a: &Asset, layers_chosen: bool) -> Option<&Proxy> {
    a.proxy.as_ref().filter(|p| !p.data.is_empty() && !(layers_chosen && a.mime == PDF))
}

/// How many of a document's missing graphics an output draws, and from what ([`stand_ins`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StandIns {
    /// The document holds bytes for them: the file as it was placed, or the preview an imported document came with.
    pub kept: usize,
    /// Drawn from their preview.
    pub preview: usize,
    /// Drawn from their preview, except by PDF export and printing where a placement chooses layers.
    pub preview_without_layers: usize,
    /// Nothing to draw.
    pub skipped: usize,
}

/// What stands in for the graphics `missing` of `d`, whose linked files aren't found. No file is looked for, and nothing is
/// composed: it counts every graphic, also one outside the pages an output has.
pub fn stand_ins(d: &Document, missing: impl IntoIterator<Item = AssetId>) -> StandIns {
    let mut out = StandIns::default();
    let mut pdfs = HashSet::new();
    for a in missing.into_iter().filter_map(|id| d.assets.get(&id)) {
        if !a.data.is_linked() && !a.data.is_empty() {
            out.kept += 1;
        } else if stand_in(a, false).is_none() {
            out.skipped += 1;
        } else if a.mime == PDF {
            pdfs.insert(a.id);
        } else {
            out.preview += 1;
        }
    }
    if !pdfs.is_empty() {
        let layered = |it: &&designcraft_doc::Item| it.has_pdf_layer_override();
        let chosen: HashSet<AssetId> = d
            .placed_items()
            .into_iter()
            .filter(layered)
            .filter_map(|it| match &it.content {
                Content::Graphic(g) if pdfs.contains(&g.asset) => Some(g.asset),
                _ => None,
            })
            .collect();
        out.preview_without_layers = chosen.len();
        out.preview += pdfs.len() - chosen.len();
    }
    out
}

/// What the export draws for the missing `image`: nothing, or the preview.
fn used(a: &Asset, image: &PlacedImage) -> Used {
    let Some(proxy) = stand_in(a, image.layers_chosen) else { return Used::Skipped };
    // The preview is of the whole page of a PDF that is placed cropped.
    let [l, t, r, b] = a.shown_box().unwrap_or([0.0, 0.0, 1.0, 1.0]);
    let along = |pixels: u32, part: f64, points: f64| (points > 0.0).then(|| f64::from(pixels) * part * 72.0 / points);
    let ppi = along(proxy.pixels.0, r - l, image.size.0).zip(along(proxy.pixels.1, b - t, image.size.1)).map(|(x, y)| x.min(y));
    Used::Preview { pixels: proxy.pixels, ppi: ppi.filter(|p| p.is_finite()) }
}

/// The images that an export of `d` with `opts` draws without their file, page by page.
/// `known` are images found missing already; the files of the others it draws are looked for.
pub(crate) fn find(
    d: &Document,
    cache: &designcraft_compose::Cache,
    opts: &PdfOptions,
    known: &HashSet<AssetId>,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<MissingLink>> {
    // Embedded images need no file: most documents without links have nothing to walk for.
    if !d.assets.values().any(|a| known.contains(&a.id) || a.data.is_linked() || a.data.is_empty()) {
        return Ok(Vec::new());
    }
    Ok(among(d, &designcraft_pdf::placed_images(d, cache, opts, stop).map_err(super::pdf_job::failure)?, known))
}

/// Where an image is, as a message says it, and as a page's name.
pub(super) fn place(d: &Document, place: Place) -> (String, String) {
    match place {
        Place::Page(p) => (format!("page {}", d.page_name(p)), d.page_name(p)),
        Place::Parent(i) => {
            let label = d.parents.get(i).and_then(|sp| sp.parent.as_ref()).map(|p| p.label()).unwrap_or_default();
            (format!("parent {label}"), format!("parent {label}"))
        }
    }
}

/// The missing ones of `images`, which are drawn in `d`; `known` as in [`find`].
pub(super) fn among(d: &Document, images: &[PlacedImage], known: &HashSet<AssetId>) -> Vec<MissingLink> {
    let mut missing: HashMap<AssetId, bool> = HashMap::new();
    let of = |image: &PlacedImage| {
        let a = d.assets.get(&image.asset)?;
        if !*missing.entry(a.id).or_insert_with(|| known.contains(&a.id) || not_found(a)) {
            return None;
        }
        let (place, page) = place(d, image.place);
        Some(MissingLink { asset: a.id, name: a.name.clone(), path: a.link.clone(), place, page, used: used(a, image) })
    };
    images.iter().filter_map(of).collect()
}

/// How many images `missing` is about, wherever each shows.
pub(super) fn images(missing: &[MissingLink]) -> usize {
    missing.iter().map(|m| m.asset).collect::<HashSet<_>>().len()
}

/// Puts in `r`, made by an export of `d` with `opts`, its missing images, and in its warnings the
/// pages they are on. The writer warns once per file, and not at all for an image in an area that was
/// flattened or drawn as a picture.
pub(super) fn report(d: &Document, cache: &designcraft_compose::Cache, opts: &PdfOptions, r: &mut PrintPdf, stop: &dyn Fn() -> bool) -> Result<()> {
    let known: HashSet<AssetId> = r.not_found.iter().map(|(id, _)| *id).collect();
    let missing = find(d, cache, opts, &known, stop)?;
    if missing.is_empty() {
        return Ok(());
    }
    let listed: HashSet<AssetId> = missing.iter().map(|m| m.asset).collect();
    // By text, as images of one name share the writer's warning: whether every image it is about is listed.
    let mut replaced: HashMap<&str, bool> = HashMap::new();
    for (id, warning) in &r.not_found {
        *replaced.entry(warning).or_insert(true) &= listed.contains(id);
    }
    r.warnings.retain(|w| !replaced.get(w.as_str()).copied().unwrap_or(false));
    r.warnings.extend(missing.iter().map(MissingLink::warning));
    r.missing_links = missing;
    Ok(())
}

/// `missing` as a result's `missingLinks`.
pub(crate) fn values(missing: &[MissingLink]) -> Value {
    missing.iter().map(MissingLink::value).collect()
}

/// The used files `left_out`, which couldn't be copied out of `d`: a warning and a `missingLinks` entry for every page an
/// image is on, or one for a file no page shows (an image on the pasteboard or hidden, a video). What `drawn`, the
/// missing images of a PDF made beside the copies, says already isn't said again. `so`: what follows from it.
pub(crate) fn not_copied(
    d: &Document,
    cache: &designcraft_compose::Cache,
    left_out: &[(AssetId, Unavailable)],
    drawn: &[MissingLink],
    so: &str,
) -> Result<Vec<(String, Value)>> {
    if left_out.is_empty() {
        return Ok(Vec::new());
    }
    let images = designcraft_pdf::placed_images(d, cache, &PdfOptions::default(), &|| false).map_err(super::pdf_job::failure)?;
    let left_out: Vec<(&Asset, &str)> = left_out
        .iter()
        .filter_map(|(id, why)| {
            let why = match why {
                Unavailable::TooLarge => "the linked file is too large to read",
                _ => "the linked file was not found",
            };
            Some((&**d.assets.get(id)?, why))
        })
        .collect();
    let entry = |a: &Asset, page: Option<&str>| json!({"name": a.name, "path": a.link, "page": page, "used": "none"});
    // By file, as two assets can be of one (two pages of a PDF).
    let mut told: HashSet<(&str, Option<&str>, String)> = drawn.iter().map(|m| (m.name.as_str(), m.path.as_deref(), m.place.clone())).collect();
    let mut out = Vec::new();
    for &(a, why) in &left_out {
        for at in images.iter().filter(|i| i.asset == a.id).map(|i| i.place) {
            let (place, page) = place(d, at);
            if told.insert((a.name.as_str(), a.link.as_deref(), place.clone())) {
                let path = shown_path(a.link.as_deref());
                out.push((format!("image `{}` on {place}: {why}{path}, so {so}.", a.name), entry(a, Some(&page))));
            }
        }
    }
    for &(a, why) in &left_out {
        let (name, link) = (a.name.as_str(), a.link.as_deref());
        if !told.iter().any(|(n, l, _)| (*n, *l) == (name, link)) {
            told.insert((name, link, String::new()));
            out.push((format!("`{name}`: {why}{}, so {so}.", shown_path(link)), entry(a, None)));
        }
    }
    Ok(out)
}
