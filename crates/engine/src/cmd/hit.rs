//! `document.hit`: what a colour dropped at a point would land on, for scripts and tests without a
//! window.

use serde_json::{Value, json};

use super::{CommandSpec, bad, cmd, has_doc, paint, spread_param};
use crate::paint_target::{EDGE_PX, PaintHit, PaintProbe, paint_target};
use crate::{Result, Session};

const ID: &str = "document.hit";

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "document.hit",
        "Find Drop Target",
        [],
        None,
        "{at: [x, y] (spread coords), spread?: index | {kind: doc|parent, index} (default 0), tolerance?: points an edge reaches past the outline or stroke (default 4), printing?: bool (only what prints is shown, as in Preview)} → {target: id | {story, index, id, table, row, col | note} (an object anchored in text; as `to` of object.applyPaint), id, slot: fill|stroke, anchored: bool}, {target: null} over no object, or {target: null, refused: \"locked\", id} over a locked one — the object a colour dropped at the point would change",
        has_doc,
        hit
    )]
}

fn hit(s: &mut Session, p: &Value) -> Result<Value> {
    let finite = |v: &Value| v.as_f64().filter(|v| v.is_finite());
    let at = match p.get("at").and_then(Value::as_array).map(Vec::as_slice) {
        Some([x, y]) => finite(x).zip(finite(y)),
        _ => None,
    };
    let at = at.ok_or_else(|| bad(ID, "`at` must be [x, y] in spread coordinates"))?;
    let tol = match p.get("tolerance") {
        None | Some(Value::Null) => EDGE_PX,
        Some(v) => finite(v).filter(|t| *t >= 0.0).ok_or_else(|| bad(ID, "`tolerance` must be a number of points, 0 or more"))?,
    };
    let printing = match p.get("printing") {
        None | Some(Value::Null) => false,
        Some(v) => v.as_bool().ok_or_else(|| bad(ID, "`printing` must be true or false"))?,
    };
    let spread = spread_param(p, ID)?;
    let doc = &s.doc()?.doc;
    if doc.spread(spread).is_none() {
        return Err(bad(ID, "no such spread"));
    }
    Ok(match paint_target(doc, &s.cache, PaintProbe { spread, at: at.into(), tol, printing }) {
        PaintHit::Empty => json!({"target": null}),
        PaintHit::Locked(id) => json!({"target": null, "refused": "locked", "id": id.0}),
        PaintHit::Target(t) => json!({
            "target": paint::target_ref(t.id, t.anchored),
            "id": t.id.0,
            "slot": if t.stroke { "stroke" } else { "fill" },
            "anchored": doc.find(t.id).is_none(),
        }),
    })
}
