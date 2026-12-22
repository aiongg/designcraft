//! A gradient tool's drag: a line in spread coordinates, laid across every object it is for as one gradient.

use std::collections::HashSet;

use designcraft_compose::Cache;
use designcraft_doc::{Document, Item, ItemId, SpreadRef, map_gradient_vector};
use designcraft_geom::{Affine, Point};
use serde_json::{Value, json};

use super::paint::Painted;
use super::{bad, point_param, spread_param, typed_param};
use crate::{EngineError, Result};

const ANCHORED: &str = "A gradient can't be positioned on an object in text. Use the Angle in the Gradient panel.";

/// The shortest line, in points, that places a gradient.
const SHORTEST: f64 = 1e-6;

/// Whether the `target` of `cmd`'s params is the stroke; the fill when it isn't given.
pub(crate) fn stroke_param(p: &Value, cmd: &str) -> Result<bool> {
    match typed_param(p, "target", cmd, "a string", Value::as_str)? {
        None | Some("fill") => Ok(false),
        Some("stroke") => Ok(true),
        Some(t) => Err(bad(cmd, format!("unknown target {t}"))),
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Drag {
    from: Point,
    to: Point,
    /// The spread it was made on, if the caller says so.
    spread: Option<SpreadRef>,
}

/// The objects a drag was for that it leaves as they are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Skipped {
    locked: usize,
    other_spread: usize,
}

impl Drag {
    /// The `from`, `to` and `spread` of `cmd`'s params; none when it has no points.
    pub(crate) fn param(p: &Value, cmd: &str) -> Result<Option<Drag>> {
        let point = |key: &str| typed_param(p, key, cmd, "[x, y]", |_| point_param(p, key));
        let (from, to) = match (point("from")?, point("to")?) {
            (Some(from), Some(to)) => (from, to),
            (None, None) => return Ok(None),
            _ => return Err(bad(cmd, "give `from` and `to` together")),
        };
        let spread = if p.get("spread").is_some_and(|v| !v.is_null()) { Some(spread_param(p, cmd)?) } else { None };
        Ok(Some(Drag { from, to, spread }))
    }

    pub(crate) fn is_point(&self) -> bool {
        (self.to - self.from).hypot() <= SHORTEST
    }

    /// The gradient's start and end in the space `xf` maps to the spread, where it is `linear` or radial. None when the
    /// drag is a point, or everything in that space is on one line of the spread.
    pub(crate) fn within(&self, xf: Affine, linear: bool) -> Option<[f64; 4]> {
        let det = xf.determinant();
        if self.is_point() || !det.is_finite() || det.abs() < 1e-12 {
            return None;
        }
        let v = map_gradient_vector([self.from.x, self.from.y, self.to.x, self.to.y], xf.inverse(), linear);
        (v.iter().all(|n| n.is_finite()) && (v[2] - v[0]).hypot(v[3] - v[1]) > SHORTEST).then_some(v)
    }

    /// Those of `objects` that the drag places its gradient on, each once: not the locked ones, nor the ones on another
    /// spread. With `leaves`, the objects in a group instead of the group, which has no paint.
    pub(crate) fn objects(&self, d: &Document, cache: &Cache, objects: &[Painted], leaves: bool) -> Result<(Vec<Painted>, Skipped)> {
        let (mut on, mut skipped, mut seen) = (Vec::new(), Skipped::default(), HashSet::new());
        for object in objects {
            if object.is_anchored(d) {
                return Err(EngineError::Other(ANCHORED.into()));
            }
            let Some((it, loc)) = object.item(d).zip(d.find(object.id())) else { continue };
            if self.spread.is_some_and(|spread| spread != loc.spread) {
                skipped.other_spread += 1;
            } else if super::anchored::paint_locked(d, cache, it.id) {
                skipped.locked += 1;
            } else if leaves {
                unlocked_leaves(d, it, &mut |leaf| match leaf {
                    Ok(id) if seen.insert(id) => on.push(Painted::Item(id)),
                    Ok(_) => {}
                    Err(()) => skipped.locked += 1,
                });
            } else if seen.insert(it.id) {
                on.push(*object);
            }
        }
        Ok((on, skipped))
    }
}

/// Calls `f` with `it`, or for a group with each object in it that is no group; `Err` for one that is locked.
fn unlocked_leaves(d: &Document, it: &Item, f: &mut impl FnMut(std::result::Result<ItemId, ()>)) {
    if it.locked || d.layer(it.layer).is_some_and(|l| l.locked) {
        f(Err(()));
    } else if it.is_group() {
        it.children().iter().for_each(|c| unlocked_leaves(d, c, f));
    } else {
        f(Ok(it.id));
    }
}

impl Skipped {
    /// `out`, what the command returns, with the numbers of objects left out.
    pub(crate) fn told(self, mut out: Value) -> Value {
        for (key, n) in [("locked", self.locked), ("otherSpread", self.other_spread)] {
            if n > 0 {
                out[key] = json!(n);
            }
        }
        out
    }
}
