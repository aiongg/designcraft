//! What flattening would do to one spread, its override included: what Flattener Preview highlights.

use std::collections::{BTreeSet, HashSet};
use std::sync::atomic::AtomicBool;

use designcraft_compose::Cache;
use designcraft_doc::{Document, FlattenerSettings, ItemId, SpreadFlatten, SpreadRef};
use designcraft_geom::Rect;
use serde_json::{Value, json};

use super::opaque::without_transparency;
use super::report::drawn;
use super::{SpreadFlattening, override_id, painted, report_spread};
use crate::{EngineError, Result};

/// The preview of one document spread.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PreviewedSpread {
    pub flattening: SpreadFlattening,
    /// The spread's own flattening, where the preview follows it.
    pub flatten: Option<SpreadFlatten>,
    /// The spread has a flattening of its own that the preview doesn't follow.
    pub ignored: bool,
    /// The transparent objects and what they paint, in spread coordinates: those flattening changes,
    /// or all of them where the spread's transparency is ignored or stays live.
    pub transparent: Vec<(ItemId, Rect)>,
}

impl PreviewedSpread {
    /// The entry of `file.flattenerPreview`'s `spreads`.
    pub fn to_json(&self) -> Value {
        let mut out = self.flattening.to_json();
        out["override"] = json!(override_id(self.flatten));
        out["ignored"] = json!(self.ignored);
        let mut seen = HashSet::new();
        out["transparent"] = self.transparent.iter().map(|(id, _)| id.0).filter(|id| seen.insert(*id)).collect();
        out
    }
}

/// What flattening does to document spread `si` with `default` (`None`: transparency stays live),
/// unless the spread has a flattening of its own and `ignore_overrides` is off. `None` when `cancel`
/// was set.
pub fn preview(
    doc: &Document,
    cache: &Cache,
    si: usize,
    default: Option<&FlattenerSettings>,
    ignore_overrides: bool,
    cancel: &AtomicBool,
) -> Result<Option<PreviewedSpread>> {
    let sp = doc.spreads.get(si).ok_or_else(|| EngineError::Other(format!("spread {si} does not exist")))?;
    let flatten = sp.flatten.filter(|_| !ignore_overrides);
    let settings = match &flatten {
        Some(SpreadFlatten::Custom { settings }) => Some(settings),
        Some(SpreadFlatten::None) | None => default,
    };
    let opaque = match flatten {
        Some(SpreadFlatten::None) => without_transparency(doc, cache, &BTreeSet::from([si]))?,
        _ => None,
    };
    let mut flattening = match settings {
        Some(settings) => {
            let doc = opaque.as_ref().map_or(doc, |o| &o.doc);
            let Some(report) = report_spread(doc, cache, si, settings, cancel)? else { return Ok(None) };
            report
        }
        None => {
            let first = doc.first_page_of_spread(si);
            SpreadFlattening { spread: si, pages: (1..=sp.pages.len()).map(|i| first.saturating_add(i)).collect(), ..Default::default() }
        }
    };
    if let Some(o) = &opaque {
        for it in &mut flattening.affected {
            it.id = o.originals.get(&it.id).copied().unwrap_or(it.id);
        }
    }
    let transparent = if settings.is_none() || flatten == Some(SpreadFlatten::None) {
        transparent_objects(doc, SpreadRef::Doc(si))
    } else {
        flattening.affected.iter().filter(|a| a.transparent).map(|a| (a.id, a.rect)).collect()
    };
    Ok(Some(PreviewedSpread { flattening, flatten, ignored: ignore_overrides && sp.flatten.is_some(), transparent }))
}

/// The objects spread `sr` draws that involve transparency, and what they paint in spread
/// coordinates: on a document spread those its export draws, parent items included, on a parent
/// spread its own that aren't hidden.
pub fn transparent_objects(doc: &Document, sr: SpreadRef) -> Vec<(ItemId, Rect)> {
    match sr {
        SpreadRef::Doc(si) => drawn(doc, si).into_iter().filter(|s| s.item.involves_transparency()).map(|s| (s.item.id, s.rect)).collect(),
        SpreadRef::Parent(pi) => doc
            .parents
            .get(pi)
            .into_iter()
            .flat_map(|sp| &sp.items)
            .filter(|it| !it.hidden && it.involves_transparency())
            .map(|it| (it.id, painted(it, 0.0)))
            .collect(),
    }
}
