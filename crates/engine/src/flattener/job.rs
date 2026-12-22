//! [`FlattenJob`]: which settings each spread of an export is flattened with, and [`job`], the one
//! that follows the spreads' own flattening (Spread Flattening in the Pages panel).

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use designcraft_compose::Cache;
use designcraft_doc::{Document, FlattenerSettings, ItemId, SpreadFlatten};
use serde_json::{Value, json};

use super::opaque::without_transparency;
use crate::Result;

/// The flattening an export or a preview asks for, spread by spread.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlattenJob {
    /// For the spreads without settings of their own; `None` leaves their transparency live.
    pub default: Option<FlattenerSettings>,
    /// The settings of single spreads, by index in [`designcraft_doc::Document::spreads`].
    pub per_spread: BTreeMap<usize, FlattenerSettings>,
}

impl FlattenJob {
    /// Every spread with `settings`, or none flattened.
    pub fn all(settings: Option<&FlattenerSettings>) -> Self {
        Self { default: settings.copied(), per_spread: BTreeMap::new() }
    }

    /// What spread `si` is flattened with; `None` leaves its transparency live.
    pub fn settings(&self, si: usize) -> Option<&FlattenerSettings> {
        self.per_spread.get(&si).or(self.default.as_ref())
    }

    /// Whether no spread is flattened.
    pub fn is_empty(&self) -> bool {
        self.default.is_none() && self.per_spread.is_empty()
    }
}

/// The id of a spread's flattening in command parameters and results.
pub fn override_id(flatten: Option<SpreadFlatten>) -> &'static str {
    flatten.map_or("default", SpreadFlatten::id)
}

/// The flattening of a document whose spreads can have settings of their own.
#[derive(Clone, Debug, Default)]
pub struct SpreadJob {
    /// The spreads set to None are in it under the default settings: a placed file on one can have
    /// transparency of its own.
    pub job: FlattenJob,
    /// The spreads whose objects are output without transparency.
    opaque: BTreeSet<usize>,
    /// The spreads whose override the job doesn't follow.
    ignored: BTreeSet<usize>,
    /// The parent item each item of a parent copied by [`Self::document`] stands for.
    originals: HashMap<ItemId, ItemId>,
    /// What [`Self::document`] could not make opaque ([`super::opaque::Opaque::kept`]).
    kept: BTreeSet<ItemId>,
}

/// The flattening of `doc` with `default` for the spreads without an override, or for all of them
/// with `ignore_overrides`.
pub fn job(doc: &Document, default: Option<&FlattenerSettings>, ignore_overrides: bool) -> SpreadJob {
    let mut out = SpreadJob { job: FlattenJob::all(default), ..Default::default() };
    for (si, flatten) in doc.spreads.iter().enumerate().filter_map(|(si, sp)| Some((si, sp.flatten?))) {
        match flatten {
            _ if ignore_overrides => {
                out.ignored.insert(si);
            }
            SpreadFlatten::None => {
                out.opaque.insert(si);
            }
            SpreadFlatten::Custom { settings } => {
                out.job.per_spread.insert(si, settings);
            }
        }
    }
    out
}

impl SpreadJob {
    /// The document to output: `doc`, or a copy in which the spreads set to None are opaque.
    pub fn document<'a>(&mut self, doc: &'a Document, cache: &Cache) -> Result<Cow<'a, Document>> {
        if self.opaque.is_empty() {
            return Ok(Cow::Borrowed(doc));
        }
        Ok(match without_transparency(doc, cache, &self.opaque)? {
            Some(copy) => {
                self.originals = copy.originals;
                self.kept = copy.kept;
                Cow::Owned(copy.doc)
            }
            None => Cow::Borrowed(doc),
        })
    }

    /// What to tell the user when a spread set to None still has transparency.
    pub fn kept_warning(&self) -> Option<String> {
        let ids: Vec<String> = self.kept.iter().map(|id| id.0.to_string()).collect();
        (!ids.is_empty()).then(|| {
            format!(
                "{} object(s) keep their transparency on a spread that ignores transparency, because the table header or footer they are in repeats on other spreads: ids {}",
                ids.len(),
                ids.join(", ")
            )
        })
    }

    /// Adds to a report's JSON ([`FlattenerReport::to_json`](super::FlattenerReport::to_json)) the `override` that applied to
    /// each spread and `ignoredOverrides`, how many spreads have one that didn't, which it returns. Items
    /// of the parents [`Self::document`] copied get the ids they have in the document.
    pub fn describe(&self, report: &mut Value) -> usize {
        let mut ignored = 0_usize;
        for entry in report.get_mut("spreads").and_then(Value::as_array_mut).into_iter().flatten() {
            let Some(si) = entry.get("spread").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()) else { continue };
            ignored = ignored.saturating_add(usize::from(self.ignored.contains(&si)));
            let flatten = if self.opaque.contains(&si) {
                Some(SpreadFlatten::None)
            } else {
                self.job.per_spread.get(&si).map(|settings| SpreadFlatten::Custom { settings: *settings })
            };
            entry["override"] = json!(override_id(flatten));
            for key in ["transparent", "affected"] {
                for id in entry.get_mut(key).and_then(Value::as_array_mut).into_iter().flatten() {
                    self.restore(id);
                }
            }
            for item in entry.get_mut("items").and_then(Value::as_array_mut).into_iter().flatten() {
                if let Some(id) = item.get_mut("id") {
                    self.restore(id);
                }
            }
        }
        report["ignoredOverrides"] = json!(ignored);
        ignored
    }

    fn restore(&self, id: &mut Value) {
        if let Some(original) = id.as_u64().and_then(|n| self.originals.get(&ItemId(n))) {
            *id = json!(original.0);
        }
    }
}
