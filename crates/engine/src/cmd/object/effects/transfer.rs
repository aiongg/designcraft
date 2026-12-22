//! `object.transferEffects`: one level's effects copied or moved to another level, or copied to
//! other objects, as dragging the fx icon does. And the two options of a group's transparency,
//! which two commands set.

use designcraft_doc::{Effects, Item, ItemId, Transparency};
use designcraft_geom::Rect;
use serde_json::{Value, json};

use super::{level_param, path_editable, write_levels};
use crate::cmd::{CommandSpec, bad, cmd, has_doc};
use crate::{Result, Session};

pub(crate) fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "object.transferEffects",
        "Transfer Effects",
        [],
        None,
        "{from: id of the object the effects come from, level: object|fill|stroke|text|graphic (its level), to?: [object id…] (default: the same object; a locked one, or one without the level, is skipped), toLevel?: object|fill|stroke|text|graphic (default: level), move?: bool (default false; the source level loses its effects; within one object only)} → {changed} — the effects replace the destination level's; its opacity and blend stay",
        has_doc,
        transfer_effects
    )]
}

/// Isolate Blending and Knockout Group: what a call sets of the two.
#[derive(Clone, Copy, Default)]
pub(in crate::cmd::object) struct GroupOptions {
    isolate: Option<bool>,
    knockout: Option<bool>,
}

impl GroupOptions {
    pub(in crate::cmd::object) fn read(p: &Value) -> Self {
        let flag = |key: &str| p.get(key).and_then(Value::as_bool);
        GroupOptions { isolate: flag("isolate"), knockout: flag("knockout") }
    }

    /// [`Self::read`], refusing a value that is neither true nor false.
    pub(super) fn checked(p: &Value, cmd: &str) -> Result<Self> {
        for key in ["isolate", "knockout"] {
            if p.get(key).is_some_and(|v| !v.is_null() && !v.is_boolean()) {
                return Err(bad(cmd, format!("{key} must be true or false")));
            }
        }
        Ok(Self::read(p))
    }

    pub(super) fn any(self) -> bool {
        self.isolate.is_some() || self.knockout.is_some()
    }

    /// Whether [`Self::apply`] would change `it`.
    pub(super) fn changes(self, it: &Item) -> bool {
        self.isolate.is_some_and(|v| v != it.isolate) || self.knockout.is_some_and(|v| v != it.knockout)
    }

    pub(in crate::cmd::object) fn apply(self, it: &mut Item) {
        if let Some(v) = self.isolate {
            it.isolate = v;
        }
        if let Some(v) = self.knockout {
            it.knockout = v;
        }
    }
}

fn transfer_effects(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "object.transferEffects";
    let object_id = |v: &Value| v.as_u64().map(ItemId);
    let from = p.get("from").and_then(object_id).ok_or_else(|| bad(ID, "from must be an object id"))?;
    let level = level_param(p, ID)?.ok_or_else(|| bad(ID, "level is required"))?;
    let to_level = match p.get("toLevel") {
        Some(v) => level_param(&json!({"level": v}), ID)?.unwrap_or(level),
        None => level,
    };
    let moves = match p.get("move") {
        None | Some(Value::Null) => false,
        Some(v) => v.as_bool().ok_or_else(|| bad(ID, "move must be true or false"))?,
    };
    let mut to = match p.get("to") {
        None | Some(Value::Null) => vec![from],
        Some(v) => v
            .as_array()
            .and_then(|a| a.iter().map(object_id).collect::<Option<Vec<_>>>())
            .ok_or_else(|| bad(ID, format!("to must be a list of object ids, not {v}")))?,
    };
    let mut seen = std::collections::HashSet::new();
    to.retain(|id| seen.insert(*id));
    if moves && to.iter().any(|id| *id != from) {
        return Err(bad(ID, "move works within one object"));
    }

    let d = &s.doc()?.doc;
    let source = d.item(from).and_then(|it| Some((it.transparency(level)?, it.feather_bounds())));
    let Some((source, source_box)) = source else {
        return Err(bad(ID, format!("item {} has no {} level", from.0, level.label())));
    };
    let mut changes = Vec::new();
    let (mut reached, mut locked) = (false, false);
    for id in &to {
        let it = d.item(*id).ok_or(designcraft_doc::DocError::NoItem(*id))?;
        let Some(was) = it.transparency(to_level) else { continue };
        if path_editable(d, *id, ID).is_err() {
            locked = true;
            continue;
        }
        reached = true;
        let effects = if *id == from { source.effects.clone() } else { on_box(source.effects.clone(), source_box, it.feather_bounds()) };
        let t = Transparency { effects, ..was.clone() };
        if t != was {
            changes.push((*id, to_level, t));
        }
    }
    if !reached && !to.is_empty() {
        let why = if locked { "the target objects are locked".to_string() } else { format!("no target has the {} level", to_level.label()) };
        return Err(bad(ID, why));
    }
    let mut changed = changes.len();
    if moves && reached && to_level != level && source.effects != Effects::default() {
        changes.push((from, level, Transparency { effects: Effects::default(), ..source }));
        // Both levels are the one object's.
        changed = 1;
    }
    write_levels(s, changes, changed)
}

/// `effects` of an object whose box is `from` for one whose box is `to`: a gradient feather dragged
/// with the tool keeps its place in the box. Its line is the one effect value in an object's own
/// coordinates; copied as it is, it can miss the other object.
fn on_box(mut effects: Effects, from: Rect, to: Rect) -> Effects {
    if let Some([x0, y0, x1, y1]) = &mut effects.gradient_feather.vector {
        let scale = |from: f64, to: f64| if from > 1e-9 && to > 1e-9 { to / from } else { 1.0 };
        let (kx, ky) = (scale(from.width(), to.width()), scale(from.height(), to.height()));
        for x in [x0, x1] {
            *x = to.x0 + (*x - from.x0) * kx;
        }
        for y in [y0, y1] {
            *y = to.y0 + (*y - from.y0) * ky;
        }
    }
    effects
}
