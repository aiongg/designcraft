//! What a row of `links.list` says about a graphic beyond its link: the format, the file's size
//! and time, how a placement shows it, and (`details`) what the file's bytes say.

use std::collections::HashMap;
use std::path::Path;

use designcraft_doc::{Asset, AssetId, Document, LayerId, SourceKey, StoryId, is_story_marker};
use designcraft_geom::Affine;
use serde_json::{Value, json};

use super::UNVERIFIED_MTIME;
use super::places::{OffPage, Shown};

/// What a graphic's bytes say, remembered for the bytes it was read from
/// ([`super::LinkListChecks`]). The key of the bytes changes with every relink or update and is
/// never reused, so an entry can't describe other bytes.
pub(super) type DetailChecks = HashMap<(AssetId, SourceKey), Details>;

#[derive(Clone)]
pub(super) struct Details {
    colour_space: Option<&'static str>,
    profile: Option<String>,
    actual_ppi: Option<[f64; 2]>,
}

impl Details {
    fn read(bytes: &[u8]) -> Self {
        let resolution = designcraft_images::raster_resolution(bytes).map(|(x, y)| [hundredths(x), hundredths(y)]);
        Details {
            colour_space: designcraft_images::stored_colour_space(bytes),
            profile: designcraft_images::embedded_profile_description(bytes),
            actual_ppi: resolution.filter(|ppi| ppi.iter().all(|v| v.is_finite() && *v > 0.0)),
        }
    }
}

/// A resolution kept per metre (PNG, BMP) comes back as 299.9994 for 300 ppi.
fn hundredths(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Whether the graphic has no pixels to give a resolution: a placed PDF or SVG, or the artwork of an
/// EPS.
fn vector(a: &Asset) -> bool {
    a.mime == "application/pdf" || a.mime == "image/svg+xml" || crate::cmd::eps::is_vector(a)
}

/// Add what the bytes of `a` say to its row, for bytes the document or the session holds: a
/// linked file is never read for it. While the bytes aren't in memory the keys are left out,
/// which tells "not known yet" from a file that records none (null).
pub(super) fn add_details(row: &mut Value, a: &Asset, document: Option<&Path>, memo: &mut DetailChecks) {
    row["createdAt"] = json!(created_at(a, document));
    let key = (a.id, a.data.key());
    let details = match memo.get(&key) {
        Some(details) => details.clone(),
        None => {
            let Some(bytes) = a.data.resident().filter(|b| !b.is_empty()) else { return };
            let details = Details::read(&bytes);
            memo.insert(key, details.clone());
            details
        }
    };
    row["colorSpace"] = json!(details.colour_space);
    row["profile"] = json!(details.profile);
    row["actualPpi"] = json!(details.actual_ppi.filter(|_| !vector(a)));
}

/// When the file behind `a` was created, where the file system says; `None` for a copy the
/// document keeps without following a file, and for a file that is missing or may not be read.
fn created_at(a: &Asset, document: Option<&Path>) -> Option<u64> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if super::embedded_copy(a) {
            return None;
        }
        let meta = match designcraft_doc::LinkedSource::of(a, document) {
            Some(source) => crate::asset_io::candidates(&source).iter().find_map(crate::io::file_metadata),
            None => crate::io::document_path(a.link.as_deref()?, document).ok().and_then(crate::io::file_metadata),
        }?;
        created_ms(&meta)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (a, document);
        None
    }
}

/// When the linked text file at `path` was created ([`created_at`]).
pub(super) fn text_created_at(path: &str, document: Option<&Path>) -> Option<u64> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        created_ms(&crate::io::file_metadata(crate::io::document_path(path, document).ok()?)?)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (path, document);
        None
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn created_ms(meta: &crate::io::Metadata) -> Option<u64> {
    let since = meta.created().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    u64::try_from(since.as_millis()).ok()
}

/// A recorded modification time (whole seconds) in milliseconds; `None` for the values that
/// stand for no time: 0, and [`UNVERIFIED_MTIME`].
pub(super) fn modified_ms(mtime: i64) -> Option<i64> {
    if mtime == 0 || mtime == UNVERIFIED_MTIME { None } else { mtime.checked_mul(1000) }
}

/// The short name of a graphic's format; the extension in capitals for a type without one here.
pub(super) fn short_type(a: &Asset) -> String {
    let name = match a.mime.as_str() {
        "image/png" => "PNG",
        "image/jpeg" => "JPEG",
        "image/tiff" => "TIFF",
        "image/gif" => "GIF",
        "image/bmp" => "BMP",
        "image/webp" => "WebP",
        "image/heic" | "image/heif" => "HEIC",
        "image/vnd.adobe.photoshop" => "PSD",
        "application/pdf" => "PDF",
        "image/svg+xml" => "SVG",
        "application/postscript" => "EPS",
        _ => return Path::new(&a.name).extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default(),
    };
    name.to_string()
}

/// How far `xf` stretches the x and y axes. Measured along the axes themselves, turning or
/// flipping the graphic changes neither; `None` when an axis is flattened or isn't finite.
fn axes(xf: Affine) -> Option<[f64; 2]> {
    let [xx, yx, xy, yy, _, _] = xf.as_coeffs();
    let axes = [xx.hypot(yx), xy.hypot(yy)];
    axes.iter().all(|v| v.is_finite() && *v > 0.0).then_some(axes)
}

/// The effective resolution of `u` along the image's own axes: its pixels over the size they are
/// shown at. `None` for vector content.
fn effective_ppi(a: &Asset, u: &Shown) -> Option<[f64; 2]> {
    if vector(a) {
        return None;
    }
    let g = u.graphic;
    let (pw, ph) = a.pixels?;
    let [sx, sy] = axes(u.xf * g.xf)?;
    let ppi = [f64::from(pw) / (g.size.0 * sx / 72.0), f64::from(ph) / (g.size.1 * sy / 72.0)].map(f64::round);
    ppi.iter().all(|v| v.is_finite() && *v >= 0.0).then_some(ppi)
}

/// One entry of a graphic row's `uses`.
pub(super) fn use_row(d: &Document, a: &Asset, u: &Shown) -> Value {
    let ppi = effective_ppi(a, u);
    let mut out = json!({"id": u.item.map(|it| it.id.0), "page": u.page.map(|p| d.page_name(p)), "pageIndex": u.page, "ppi": ppi.map(|[x, _]| x)});
    if let Some([x, y]) = ppi
        && (x - y).abs() > 1.0
    {
        out["ppiY"] = json!(y);
    }
    out["scale"] = json!(axes(u.xf * u.graphic.xf));
    match &u.off_page {
        Some(OffPage::Pasteboard) => out["pasteboard"] = Value::Bool(true),
        Some(OffPage::Parent(name)) => out["parent"] = json!(name),
        None => {}
    }
    describe(&mut out, d, u.item.map_or("", |it| it.name.as_str()), u.layer, u.story);
    if let (Some(story), Some((table, row, col))) = (u.story, u.cell) {
        out["cell"] = json!({"story": story.0, "table": table, "row": row, "col": col});
    }
    // Object Layer Options, when this placement overrides the file's layer visibility: each layer,
    // as listed, and whether the placement shows it.
    if let Some(o) = u.graphic.layer_options.as_ref().filter(|o| o.has_visibility_overrides()) {
        let layers: Vec<Value> = o
            .layers
            .iter()
            .map(|l| {
                let name = l.get("Name").map(|n| n.strip_prefix("$ID/").unwrap_or(n)).unwrap_or("");
                json!({"name": name, "visible": l.get("CurrentVisibility").or_else(|| l.get("OriginalVisibility")).is_none_or(|v| v == "true")})
            })
            .collect();
        out["layers"] = Value::Array(layers);
    }
    out
}

/// What a use says about its object: the name it was given, its layer, and the story whose text
/// it is in, if any.
pub(super) fn describe(out: &mut Value, d: &Document, name: &str, layer: Option<LayerId>, anchored_in: Option<StoryId>) {
    out["name"] = json!(name);
    out["layer"] = json!(layer.and_then(|id| d.layer(id)).map_or("", |l| l.name.as_str()));
    out["anchored"] = Value::Bool(anchored_in.is_some());
    if let Some(st) = anchored_in.and_then(|sid| d.story(sid)) {
        out["anchoredIn"] = Value::String(first_words(&st.text));
    }
}

/// The first whole words of `text`, at most 40 characters; the start of a longer first word.
fn first_words(text: &str) -> String {
    const MAX: usize = 40;
    let mut out = String::new();
    let mut len = 0;
    for word in text.split(|c: char| c.is_whitespace() || c.is_control() || is_story_marker(c)).filter(|w| !w.is_empty()) {
        // Counted no further than it matters: a story may be one endless word.
        let n = word.chars().take(MAX + 1).count() + usize::from(len > 0);
        if len + n > MAX {
            if len == 0 {
                out.extend(word.chars().take(MAX));
            }
            break;
        }
        if len > 0 {
            out.push(' ');
        }
        out.push_str(word);
        len += n;
    }
    out
}
