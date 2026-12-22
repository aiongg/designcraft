//! Object › Clipping Path: gives placed graphics a clipping path from a path or channel of their file or traced around
//! what they show, changes its options, reports it, and turns it into the frame's outline. The frame keeps its shape
//! until then.

use std::sync::Arc;

use designcraft_doc::{Asset, ClippingKind, ClippingPath, Content, Document, Fitting, Graphic, Item, ItemId, Shape};
use designcraft_geom::{PathData, Rect};
use designcraft_images::AlphaSource;
use serde_json::{Value, json};

use super::clip_planes::{Levels, plane};
use super::clip_source::{TRANSPARENCY, channel_name, saved_path, saved_paths};
use super::clip_trace::{Placing, inset, outline};
use super::file_kind::FileKind;
use super::outline_points::clip_xf;
use super::wrap_path::subpaths_json;
use super::{CommandSpec, bad, cmd, has_doc, has_selection, str_param, targets};
use crate::{Result, Session};

/// Why a frame has nothing to convert or change.
pub(crate) const NO_CLIP: &str = "no clipping path";
const NO_GRAPHIC: &str = "select a frame with a placed graphic";
const EDITED: &str = "The clipping path was edited by hand; pass replaceEdits to replace it";
const INVERTED: &str = "Turn off Invert first: an inverted clipping path can't become a frame outline";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "object.clippingPath",
            "Clipping Path…",
            ["Object", "Clipping Path"],
            None,
            "{type?: none|savedPath|alpha|edges (default: what the graphic's clipping path was made from, else alpha), path?: name|index (savedPath: of the paths saved in the file; default: the one it marks as its clipping path, else the first), alpha?: name|index|\"transparency\" (default: the transparency, else the first channel), threshold?: 0–255 (alpha: more opaque than this is inside; edges: darker than 255 − threshold; default 25), tolerance?: 0–10 px (higher: smoother, with fewer anchors; default 2), inset?: -1000–1000 pt (pulls the path in, negative pushes it out; default 0), invert?: bool (hide the inside), includeInsideEdges?: bool (alpha and edges: holes stay holes), restrictToFrame?: bool (edges: trace only what the frame shows), useHighResolution?: bool (edges; default true: a finer grid), replaceEdits?: bool (needed to make a path anew that was edited by hand), preview?: bool (change nothing, only answer), ids?} — gives each placed graphic a clipping path, which hides the part of the picture outside it; the frame keeps its shape (object.clippingPathToFrame makes the path its outline). Without `type`, `path` and `alpha` the options not given stay as the graphic's clipping path has them; with one, they are the defaults. → {changed, anchors, skipped?: [{id, reason}], warning?}, with preview {wouldChange, anchors, …}",
            has_selection,
            clipping_path
        ),
        cmd!(
            "object.clippingPathOptions",
            "Clipping Path Options…",
            ["Object", "Clipping Path"],
            None,
            "{type?: none, invert?: bool, includeInsideEdges?: bool, points?: bool (report the points too), ids?} — without type, invert or includeInsideEdges, reports each selected graphic's clipping path ({items: [{id, type: none|detectEdges|alphaChannel|photoshopPath|userModifiedPath, anchors, invert, includeInsideEdges, restrictToFrame, useHighResolution, threshold, tolerance, inset, sourceName, sourceIndex, madeFrom: edges|alpha|savedPath|null (what object.clippingPath makes it from anew), sources: {paths: [name], alphas: [{index, name}] (-1: the transparency), markedPath: index|null, problem?}, subpaths?: with points, [{closed, anchors: [{p, in, out}]}] (spread coords; indices as the anchor commands take them with `clip: true`)}]}); type none removes it, invert shows the graphic outside it instead of inside, includeInsideEdges makes a path traced from an alpha channel or edges anew → {changed, anchors, skipped?, warning?}",
            has_selection,
            clipping_path_options
        ),
        cmd!(
            "object.clippingPathToFrame",
            "Convert Clipping Path to Frame",
            ["Object", "Clipping Path"],
            None,
            "{ids?} — makes the clipping path of each placed graphic the outline of its frame and removes it from the graphic, which looks the same and stays where it is; Auto-Fit is turned off. An inverted clipping path is refused → {changed, skipped?: [{id, reason}]}",
            has_clip,
            clipping_path_to_frame
        ),
    ]
}

/// The clipping path of `g` that hides something.
fn clip_of(g: &Graphic) -> Option<&Arc<ClippingPath>> {
    g.clip.as_ref().filter(|clip| !clip.path.is_empty())
}

fn has_clip(s: &Session) -> std::result::Result<(), String> {
    has_doc(s)?;
    has_selection(s)?;
    let clipped = |st: &crate::DocState| st.selection.items.iter().any(|id| st.doc.item(*id).and_then(Item::graphic).and_then(clip_of).is_some());
    if s.active().is_some_and(clipped) { Ok(()) } else { Err(NO_CLIP.into()) }
}

/// Whether a placed picture is selected, for the menus. The file isn't read: one that can't be clipped is refused when
/// the command runs.
pub fn selection_has_picture(s: &Session) -> bool {
    s.active().is_some_and(|st| {
        let mime = |id: &ItemId| Some(st.doc.assets.get(&st.doc.item(*id)?.graphic()?.asset)?.mime.as_str());
        let plays = |mime: &str| mime.starts_with("video/") || mime.starts_with("audio/");
        st.selection.items.iter().filter_map(mime).any(|mime| !plays(mime))
    })
}

/// Which of a file's paths or channels.
#[derive(Clone, Debug, PartialEq)]
enum Pick {
    Name(String),
    Index(i64),
}

impl Pick {
    fn param(p: &Value, key: &str, command: &str) -> Result<Option<Self>> {
        match p.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(name)) => Ok(Some(Self::Name(name.clone()))),
            Some(v) => v.as_i64().map(|i| Some(Self::Index(i))).ok_or_else(|| bad(command, format!("`{key}` must be a name or an index"))),
        }
    }

    /// Its position among `names`.
    fn among(&self, names: &[String]) -> Option<usize> {
        match self {
            Self::Name(name) => names.iter().position(|n| n == name),
            Self::Index(i) => usize::try_from(*i).ok().filter(|i| *i < names.len()),
        }
    }
}

impl std::fmt::Display for Pick {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Name(name) => f.write_str(name),
            Self::Index(i) => write!(f, "{i}"),
        }
    }
}

/// The `type` asked for.
#[derive(Clone, Debug, PartialEq)]
enum Wanted {
    None,
    Path(Option<Pick>),
    Alpha(Option<Pick>),
    Edges,
}

/// What a clipping path is made from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Path(usize),
    Alpha(AlphaSource),
    Edges,
}

/// The changes a command asks for.
#[derive(Clone, Debug, Default)]
struct Changes {
    wanted: Option<Wanted>,
    threshold: Option<f64>,
    tolerance: Option<f64>,
    inset: Option<f64>,
    invert: Option<bool>,
    inside_edges: Option<bool>,
    restrict: Option<bool>,
    high_resolution: Option<bool>,
    replace_edits: bool,
}

fn flag(p: &Value, key: &str, command: &str) -> Result<Option<bool>> {
    let given = p.get(key).filter(|v| !v.is_null());
    given.map(|v| v.as_bool().ok_or_else(|| bad(command, format!("{key} must be true or false")))).transpose()
}

fn number(p: &Value, key: &str, range: std::ops::RangeInclusive<f64>, command: &str) -> Result<Option<f64>> {
    let given = p.get(key).filter(|v| !v.is_null());
    let refused = || bad(command, format!("{key} must be a number from {} to {}", range.start(), range.end()));
    given.map(|v| v.as_f64().filter(|v| range.contains(v)).ok_or_else(refused)).transpose()
}

impl Changes {
    fn parse(p: &Value, command: &str) -> Result<Self> {
        let (path, alpha) = (Pick::param(p, "path", command)?, Pick::param(p, "alpha", command)?);
        // The names object.clippingPathOptions reports count too.
        let wanted = match (str_param(p, "type"), path, alpha) {
            (None, None, None) => None,
            (Some("none"), None, None) => Some(Wanted::None),
            (None | Some("savedPath" | "photoshopPath"), path @ Some(_), None) | (Some("savedPath" | "photoshopPath"), path, None) => {
                Some(Wanted::Path(path))
            }
            (None | Some("alpha" | "alphaChannel"), None, alpha) => Some(Wanted::Alpha(alpha)),
            (Some("edges" | "detectEdges"), None, None) => Some(Wanted::Edges),
            (Some(t), _, _) if !["none", "savedPath", "photoshopPath", "alpha", "alphaChannel", "edges", "detectEdges"].contains(&t) => {
                return Err(bad(command, format!("unknown type `{t}` (none, savedPath, alpha, edges)")));
            }
            _ => return Err(bad(command, "`path` goes with type savedPath and `alpha` with type alpha")),
        };
        Ok(Self {
            wanted,
            threshold: number(p, "threshold", 0.0..=255.0, command)?,
            tolerance: number(p, "tolerance", 0.0..=10.0, command)?,
            inset: number(p, "inset", -1000.0..=1000.0, command)?,
            invert: flag(p, "invert", command)?,
            inside_edges: flag(p, "includeInsideEdges", command)?,
            restrict: flag(p, "restrictToFrame", command)?,
            high_resolution: flag(p, "useHighResolution", command)?,
            replace_edits: flag(p, "replaceEdits", command)?.unwrap_or(false),
        })
    }

    /// Whether they only turn Invert on or off, which leaves the outline as it is.
    fn only_inverts(&self) -> bool {
        let outline = self.wanted.is_some() || self.threshold.is_some() || self.tolerance.is_some() || self.inset.is_some() || self.replace_edits;
        self.invert.is_some() && !outline && self.inside_edges.is_none() && self.restrict.is_none() && self.high_resolution.is_none()
    }

    /// `clip` with these options, to be made from `source`.
    fn options(&self, mut clip: ClippingPath, source: Source) -> std::result::Result<ClippingPath, String> {
        let traced = !matches!(source, Source::Path(_));
        if self.inside_edges == Some(true) && !traced {
            return Err("Include Inside Edges applies to Alpha Channel and Detect Edges".into());
        }
        if self.restrict == Some(true) && source != Source::Edges {
            return Err("Restrict to Frame applies to Detect Edges".into());
        }
        clip.threshold = self.threshold.unwrap_or(clip.threshold);
        clip.tolerance = self.tolerance.unwrap_or(clip.tolerance);
        clip.inset = self.inset.unwrap_or(clip.inset);
        clip.invert = self.invert.unwrap_or(clip.invert);
        clip.include_inside_edges = self.inside_edges.unwrap_or(clip.include_inside_edges) && traced;
        clip.restrict_to_frame = self.restrict.unwrap_or(clip.restrict_to_frame) && source == Source::Edges;
        // Channels and paths are always read at their own resolution.
        clip.use_high_resolution = self.high_resolution.unwrap_or(clip.use_high_resolution) || source != Source::Edges;
        Ok(clip)
    }
}

/// The paths and channels of a picture's file.
#[derive(Debug, Default)]
struct Offered {
    paths: Vec<String>,
    marked: Option<usize>,
    channels: Vec<String>,
    /// Why the paths, and the channels, can't be read.
    path_problem: Option<String>,
    channel_problem: Option<String>,
}

impl Offered {
    fn of(bytes: &[u8]) -> Self {
        let mut offered = Self::default();
        match saved_paths(bytes) {
            Ok((paths, marked)) => (offered.paths, offered.marked) = (paths.into_iter().map(|path| path.name).collect(), marked),
            Err(e) => offered.path_problem = Some(e),
        }
        match designcraft_images::alpha_channels(bytes) {
            Ok(alpha) => offered.channels = alpha.channels,
            Err(e) => offered.channel_problem = Some(e),
        }
        offered
    }

    /// The source `wanted` names, without `Wanted::None`'s answer: `None` for no clipping path.
    fn pick(&self, wanted: &Wanted, has_transparency: impl Fn() -> bool) -> std::result::Result<Option<Source>, String> {
        let no_path = |what: String| self.path_problem.clone().unwrap_or(what);
        let no_channel = |what: String| self.channel_problem.clone().unwrap_or(what);
        Ok(Some(match wanted {
            Wanted::None => return Ok(None),
            Wanted::Edges => Source::Edges,
            Wanted::Path(None) if self.paths.is_empty() => return Err(no_path("the image has no saved path".into())),
            Wanted::Path(None) => Source::Path(self.marked.unwrap_or(0)),
            Wanted::Path(Some(pick)) => {
                Source::Path(pick.among(&self.paths).ok_or_else(|| no_path(format!("the image has no saved path named {pick}")))?)
            }
            Wanted::Alpha(None) if self.channels.is_empty() || has_transparency() => Source::Alpha(AlphaSource::Transparency),
            Wanted::Alpha(None) => Source::Alpha(AlphaSource::Channel(0)),
            Wanted::Alpha(Some(pick)) => match pick.among(&self.channels) {
                Some(i) => Source::Alpha(AlphaSource::Channel(i)),
                None if *pick == Pick::Index(-1) || matches!(pick, Pick::Name(n) if n.eq_ignore_ascii_case(TRANSPARENCY)) => {
                    Source::Alpha(AlphaSource::Transparency)
                }
                None => return Err(no_channel(format!("the image has no alpha channel named {pick}"))),
            },
        }))
    }

    /// What `clip` was made from, to make it anew. A path edited by hand keeps the name and index of its source: neither
    /// for edges, and a saved path goes before a channel of the same name and index.
    fn source_of(&self, clip: &ClippingPath) -> std::result::Result<Source, String> {
        let index = usize::try_from(clip.source_index).ok();
        let named = |names: &[String]| {
            let same = |name: &String| *name == clip.source_name;
            index.filter(|i| names.get(*i).is_some_and(same)).or_else(|| names.iter().position(same))
        };
        // The file may have changed the name since.
        let found = |names: &[String]| named(names).or_else(|| index.filter(|i| *i < names.len()));
        let gone = |what: &str| format!("the image has no {what} named {}", clip.source_name);
        let channel = |i: usize| Source::Alpha(AlphaSource::Channel(i));
        match clip.kind {
            ClippingKind::DetectEdges => Ok(Source::Edges),
            ClippingKind::PhotoshopPath => found(&self.paths).map(Source::Path).ok_or_else(|| gone("saved path")),
            ClippingKind::AlphaChannel if index.is_none() => Ok(Source::Alpha(AlphaSource::Transparency)),
            ClippingKind::AlphaChannel => found(&self.channels).map(channel).ok_or_else(|| gone("alpha channel")),
            ClippingKind::UserModifiedPath if index.is_none() && clip.source_name.is_empty() => Ok(Source::Edges),
            ClippingKind::UserModifiedPath if index.is_none() => Ok(Source::Alpha(AlphaSource::Transparency)),
            ClippingKind::UserModifiedPath => {
                named(&self.paths).map(Source::Path).or_else(|| named(&self.channels).map(channel)).ok_or_else(|| gone("saved path or alpha channel"))
            }
        }
    }
}

/// How the graphic of `it` lies in its frame.
fn placing(it: &Item, g: &Graphic) -> std::result::Result<Placing, String> {
    let size = g.size;
    if ![size.0, size.1].iter().all(|v| v.is_finite() && *v > 0.0) {
        return Err("The picture has no size.".into());
    }
    let area = g.xf.determinant().abs();
    let shown = (area > 0.0 && area.is_finite())
        .then(|| g.xf.inverse().transform_rect_bbox(it.inner_bounds()).intersect(Rect::new(0.0, 0.0, size.0, size.1)))
        .filter(|r| r.width() > 0.0 && r.height() > 0.0);
    Ok(Placing { size, scale: area.sqrt(), shown })
}

/// The clipping path with the `options` made from `source`, and a warning.
fn make(
    (asset, bytes): (&Asset, &[u8]),
    source: Source,
    options: ClippingPath,
    placing: &Placing,
) -> std::result::Result<(ClippingPath, Option<String>), String> {
    let (kind, name, index, levels) = match source {
        Source::Path(i) => {
            let saved = saved_path(bytes, placing.size, i)?;
            let path = inset(saved.path, placing, options.inset)?;
            return Ok((ClippingPath { path, kind: saved.kind, source_name: saved.source_name, source_index: saved.source_index, ..options }, None));
        }
        Source::Edges => (ClippingKind::DetectEdges, String::new(), None, Levels::Darkness),
        Source::Alpha(which) => {
            let (name, index) = match which {
                AlphaSource::Transparency => (TRANSPARENCY.to_string(), None),
                AlphaSource::Channel(i) => (channel_name(bytes, i)?, Some(i)),
            };
            (ClippingKind::AlphaChannel, name, index, Levels::Alpha(which))
        }
    };
    let plane = plane(asset, bytes, levels)?;
    let (path, warning) = outline(&plane, placing, &options)?;
    let source_index = index.and_then(|i| i32::try_from(i).ok()).unwrap_or(-1);
    Ok((ClippingPath { path, kind, source_name: name, source_index, ..options }, warning))
}

/// The clipping path the graphic of `it` gets by `changes`, and a warning. `Ok(None)` for none.
fn changed(d: &Document, it: &Item, changes: &Changes) -> std::result::Result<(Option<ClippingPath>, Option<String>), String> {
    let g = it.graphic().ok_or("no graphic")?;
    if changes.wanted == Some(Wanted::None) {
        return Ok((None, None));
    }
    let now = g.clip.as_deref();
    if let (Some(clip), Some(invert), true) = (now, changes.invert, changes.only_inverts()) {
        return Ok((Some(ClippingPath { invert, ..clip.clone() }), None));
    }
    if now.is_some_and(|clip| clip.kind == ClippingKind::UserModifiedPath) && !changes.replace_edits {
        return Err(EDITED.into());
    }
    let asset: &Asset = d.assets.get(&g.asset).ok_or("The picture is missing.")?;
    let bytes = asset.data.load().map_err(|e| e.to_string())?;
    let bytes: &[u8] = &bytes;
    if !FileKind::of(&asset.name, bytes).is_picture() {
        return Err("The placed file isn't a picture.".into());
    }
    let offered = Offered::of(bytes);
    let transparent = || plane(asset, bytes, Levels::Alpha(AlphaSource::Transparency)).is_ok();
    let fresh = || ClippingPath::new(ClippingKind::DetectEdges, PathData::default());
    let (source, base) = match (&changes.wanted, now) {
        (Some(wanted), _) => (offered.pick(wanted, transparent)?, fresh()),
        (None, Some(clip)) => (Some(offered.source_of(clip)?), clip.clone()),
        (None, None) => (offered.pick(&Wanted::Alpha(None), transparent)?, fresh()),
    };
    let Some(source) = source else { return Ok((None, None)) };
    let (clip, warning) = make((asset, bytes), source, changes.options(base, source)?, &placing(it, g)?)?;
    Ok((Some(clip), warning))
}

/// Why objects were left as they are.
#[derive(Debug, Default)]
struct Skipped(Vec<(ItemId, String)>);

const LOCKED: &str = "locked";

impl Skipped {
    /// The objects `ids` with a graphic that aren't locked; the others are skipped. Fails when none has a graphic.
    fn sort(d: &Document, mut ids: Vec<ItemId>, command: &str) -> Result<(Vec<ItemId>, Self)> {
        let mut seen = std::collections::HashSet::new();
        ids.retain(|id| seen.insert(*id));
        let mut skipped = Self::default();
        let mut graphics = false;
        ids.retain(|id| {
            let graphic = d.item(*id).and_then(Item::graphic).is_some();
            graphics |= graphic;
            let reason = if !graphic {
                "no graphic"
            } else if d.is_locked(*id) {
                LOCKED
            } else {
                return true;
            };
            skipped.0.push((*id, reason.into()));
            false
        });
        if graphics { Ok((ids, skipped)) } else { Err(bad(command, NO_GRAPHIC)) }
    }

    /// Fails with the first reason when nothing was done (`done`) and something other than a lock is why.
    fn check(&self, done: bool, command: &str) -> Result<()> {
        let why = self.0.iter().map(|(_, reason)| reason).find(|reason| ![LOCKED, "no graphic"].contains(&reason.as_str()));
        match why {
            Some(why) if !done => Err(bad(command, why.clone())),
            _ => Ok(()),
        }
    }

    fn report(&self, r: &mut Value) {
        if !self.0.is_empty() {
            r["skipped"] = self.0.iter().map(|(id, reason)| json!({"id": id.0, "reason": reason})).collect();
        }
    }
}

/// Gives the graphics `ids` the clipping paths `changes` ask for, in one edit; with `dry` it only says what it would do.
fn apply(s: &mut Session, ids: Vec<ItemId>, changes: &Changes, dry: bool, command: &str) -> Result<Value> {
    let d = &s.doc()?.doc;
    let (ids, mut skipped) = Skipped::sort(d, ids, command)?;
    let (mut edits, mut anchors, mut done) = (Vec::new(), 0usize, false);
    let mut warnings: Vec<String> = Vec::new();
    // Made before the edit: reading and tracing a picture is the slow part, and can fail.
    for id in ids {
        let Some(it) = d.item(id) else { continue };
        let (clip, warning) = match changed(d, it, changes) {
            Ok(made) => made,
            Err(reason) => {
                skipped.0.push((id, reason));
                continue;
            }
        };
        done = true;
        warnings.extend(warning.filter(|w| !warnings.contains(w)));
        anchors += clip.as_ref().map_or(0, |clip| clip.path.anchor_count());
        if it.graphic().and_then(|g| g.clip.as_deref()) != clip.as_ref() {
            edits.push((id, clip.map(Arc::new)));
        }
    }
    skipped.check(done, command)?;
    let n = edits.len();
    if n > 0 && !dry {
        s.edit(|d, sel| {
            for (id, clip) in edits {
                // Points selected on the path it had may name others now; Invert leaves them.
                let old = d.item(id).and_then(Item::graphic).and_then(|g| g.clip.as_ref());
                if !matches!((old, &clip), (Some(old), Some(new)) if old.path == new.path) {
                    sel.clip_anchors.retain(|a| a.0 != id);
                }
                if let Some(Content::Graphic(g)) = d.item_mut(id).map(|it| &mut it.content) {
                    g.clip = clip;
                }
            }
            Ok(())
        })?;
    }
    let mut r = json!({"anchors": anchors});
    r[if dry { "wouldChange" } else { "changed" }] = json!(n);
    skipped.report(&mut r);
    if !warnings.is_empty() {
        r["warning"] = json!(warnings.join(" "));
    }
    Ok(r)
}

fn clipping_path(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "object.clippingPath";
    let changes = Changes::parse(p, ID)?;
    let dry = flag(p, "preview", ID)?.unwrap_or(false);
    let ids = targets(s, p)?;
    apply(s, ids, &changes, dry, ID)
}

fn clipping_path_options(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "object.clippingPathOptions";
    let remove = match str_param(p, "type") {
        None => false,
        Some("none") => true,
        Some(t) => return Err(bad(ID, format!("type `{t}` can't be set here (only `none`); object.clippingPath makes a clipping path"))),
    };
    let (invert, inside_edges) = (flag(p, "invert", ID)?, flag(p, "includeInsideEdges", ID)?);
    let points = flag(p, "points", ID)?.unwrap_or(false);
    let mut ids = targets(s, p)?;
    let d = &s.doc()?.doc;
    if !remove && invert.is_none() && inside_edges.is_none() {
        let items: Vec<Value> = ids.iter().filter_map(|id| report(d, d.item(*id)?, points)).collect();
        return if items.is_empty() { Err(bad(ID, NO_GRAPHIC)) } else { Ok(json!({"items": items})) };
    }
    // A graphic without a clipping path gets none here.
    let clip = |id: &ItemId| d.item(*id).and_then(Item::graphic).map(|g| g.clip.is_some());
    if ids.iter().filter_map(clip).any(|clipped| clipped) {
        ids.retain(|id| clip(id) != Some(false));
    } else if ids.iter().filter_map(clip).count() > 0 {
        return Ok(json!({"changed": 0, "anchors": 0}));
    }
    let wanted = remove.then_some(Wanted::None);
    apply(s, ids, &Changes { wanted, invert, inside_edges, ..Changes::default() }, false, ID)
}

/// What `object.clippingPathOptions` says of the graphic of `it`; `None` without one.
fn report(d: &Document, it: &Item, points: bool) -> Option<Value> {
    let g = it.graphic()?;
    let picture = d.assets.get(&g.asset).and_then(|asset| Some((asset, asset.data.load().ok()?)));
    let picture = picture.filter(|(asset, bytes)| FileKind::of(&asset.name, bytes).is_picture());
    let offered = picture.as_ref().map(|(_, bytes)| Offered::of(bytes)).unwrap_or_default();
    let transparent = picture.as_ref().is_some_and(|(asset, bytes)| plane(asset, bytes, Levels::Alpha(AlphaSource::Transparency)).is_ok());
    let own = transparent.then(|| json!({"index": -1, "name": TRANSPARENCY}));
    let channels = offered.channels.iter().enumerate().map(|(index, name)| json!({"index": index, "name": name}));
    let mut sources = json!({
        "paths": offered.paths,
        "alphas": own.into_iter().chain(channels).collect::<Vec<Value>>(),
        "markedPath": offered.marked,
    });
    if let Some(problem) = offered.path_problem.as_ref().or(offered.channel_problem.as_ref()) {
        sources["problem"] = json!(problem);
    }
    let Some(c) = &g.clip else { return Some(json!({"id": it.id.0, "type": "none", "sources": sources})) };
    let made_from = picture.and_then(|_| offered.source_of(c).ok()).map(|source| match source {
        Source::Path(_) => "savedPath",
        Source::Alpha(_) => "alpha",
        Source::Edges => "edges",
    });
    let mut r = json!({
        "id": it.id.0,
        "type": serde_json::to_value(c.kind).ok(),
        "anchors": c.path.anchor_count(),
        "invert": c.invert,
        "includeInsideEdges": c.include_inside_edges,
        "restrictToFrame": c.restrict_to_frame,
        "useHighResolution": c.use_high_resolution,
        "threshold": c.threshold,
        "tolerance": c.tolerance,
        "inset": c.inset,
        "sourceName": c.source_name,
        "sourceIndex": c.source_index,
        "madeFrom": made_from,
        "sources": sources,
    });
    if points && let Some(m) = clip_xf(d, it.id) {
        r["subpaths"] = json!(subpaths_json(&c.path, m));
    }
    Some(r)
}

fn clipping_path_to_frame(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "object.clippingPathToFrame";
    let ids = targets(s, p)?;
    let d = &s.doc()?.doc;
    let (ids, mut skipped) = Skipped::sort(d, ids, ID)?;
    let mut outlines = Vec::new();
    for id in ids {
        let Some(g) = d.item(id).and_then(Item::graphic) else { continue };
        match clip_of(g) {
            None => skipped.0.push((id, NO_CLIP.into())),
            Some(clip) if clip.invert => skipped.0.push((id, INVERTED.into())),
            Some(clip) => outlines.push((id, clip.path.transformed(g.xf))),
        }
    }
    skipped.check(!outlines.is_empty(), ID)?;
    let mut r = json!({"changed": outlines.len()});
    skipped.report(&mut r);
    if outlines.is_empty() {
        return Ok(r);
    }
    s.edit(|d, sel| {
        for (id, outline) in outlines {
            sel.anchors.retain(|a| a.0 != id);
            sel.clip_anchors.retain(|a| a.0 != id);
            let Some(it) = d.item_mut(id) else { continue };
            it.path = outline;
            it.shape = Shape::Path;
            it.corners = Default::default();
            if let Content::Graphic(g) = &mut it.content {
                g.clip = None;
                g.auto_fit = Fitting::None;
                g.content_aware = false;
            }
        }
        Ok(())
    })?;
    Ok(r)
}

#[cfg(test)]
mod tests;
