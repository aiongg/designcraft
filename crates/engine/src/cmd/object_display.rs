//! Object › Display Performance: a placed graphic's own display quality, which replaces the view's
//! on screen. Print and export never read it.

use std::collections::BTreeSet;

use designcraft_doc::{AssetId, Graphic, ObjectDisplay};
use serde_json::{Value, json};

use super::fitting::{self, Change, Skip, change_each, places};
use super::{CommandSpec, bad, cmd, has_doc, str_param};
use crate::{Result, Session};

const SET: &str = "object.displayQuality";
const CLEAR: &str = "object.clearDisplayQuality";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "object.displayQuality",
            "Object Display Performance",
            ["Object", "Display Performance"],
            None,
            "{mode: view (as the view draws every graphic)|fast (a grey box)|typical (at 72 ppi)|high (in full), ids? (default: the selection, or the selected anchored graphic)} — how the screen draws the placed graphics while View › Display Performance › Allow Object-Level Display Settings is on; print and export always draw them in full → {changed, skipped: [{id, reason}]} (locked, layer locked, no graphic)",
            fitting::enabled,
            set
        ),
        cmd!(
            "object.clearDisplayQuality",
            "Clear Object-Level Display Settings",
            ["View", "Display Performance"],
            None,
            "{} — every graphic of the document is drawn as the view says, on parent pages, in groups, in text and on locked layers too → {cleared: how many had a setting of their own}",
            has_doc,
            |s, _| clear(s)
        ),
    ]
}

fn set(s: &mut Session, p: &Value) -> Result<Value> {
    let display = match str_param(p, "mode") {
        Some("view") => ObjectDisplay::UseView,
        Some("fast") => ObjectDisplay::Fast,
        Some("typical") => ObjectDisplay::Typical,
        Some("high") => ObjectDisplay::High,
        _ => return Err(bad(SET, "mode must be view, fast, typical or high")),
    };
    let places = places(s, p, SET)?;
    let out = change_each(s, &places, false, |_, it| {
        let Some(g) = it.graphic() else { return Ok(Err(Skip::NoGraphic)) };
        Ok(Ok((g.display != display).then(|| Change::Graphic(Box::new(Graphic { display, ..g.clone() })))))
    })?;
    Ok(out.json())
}

fn clear(s: &mut Session) -> Result<Value> {
    let mut next = (*s.doc()?.doc).clone();
    let assets: BTreeSet<AssetId> = next.assets.keys().copied().collect();
    let mut cleared = 0;
    let reached = next.graphics_of_mut(&assets, &mut |g, _| {
        if g.display != ObjectDisplay::UseView {
            g.display = ObjectDisplay::UseView;
            cleared += 1;
        }
    });
    if !reached {
        return Err(bad(CLEAR, "the document nests too deeply to reach every graphic"));
    }
    if cleared > 0 {
        s.edit(|d, _| {
            *d = next;
            Ok(())
        })?;
    }
    Ok(json!({ "cleared": cleared }))
}
