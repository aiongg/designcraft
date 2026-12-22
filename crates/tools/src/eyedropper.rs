//! Eyedropper (I): click an object to apply its attributes to the selection, or a placed image to colour the selection
//! (text or objects) with the image's colour under the pointer.

use designcraft_doc::SpreadRef;
use designcraft_geom::Point;
use serde_json::json;

use crate::{Action, Cursor, Mods, PointerEvent, PointerKind, Tool, ToolContext};

/// The spread and spread point under `p` when a placed graphic (raster image, SVG, PDF or EPS)
/// shows there. Other graphic frames (media, missing or unrecognised assets) still block a graphic
/// behind them, but use attribute matching instead of pixel sampling.
fn image_under(cx: &ToolContext, p: Point) -> Option<(SpreadRef, Point)> {
    use designcraft_doc::{Content, Item};
    fn shows(d: &designcraft_doc::Document, it: &Item, outer: designcraft_geom::Affine, at: Point, depth: usize) -> Option<bool> {
        if it.hidden || depth > 64 {
            return None;
        }
        let xf = outer * it.xf;
        if let Content::Group { .. } = &it.content {
            // Only the shown children count: a multi-state object shows just its active state.
            let shown: Vec<&Item> = it.shown_children().map(|c| &**c).collect();
            return shown.into_iter().rev().find_map(|c| shows(d, c, xf, at, depth + 1));
        }
        let graphic = matches!(it.content, Content::Graphic(_));
        // Unfilled frames (a text frame over the photo) let the image show through.
        if !graphic && it.fill.is_none() {
            return None;
        }
        if !designcraft_doc::edit_hit(it, outer.inverse() * at, 0.0) {
            return None;
        }
        Some(match &it.content {
            Content::Graphic(g) => d.assets.get(&g.asset).is_some_and(|a| a.is_graphic()),
            _ => false,
        })
    }
    let (sr, at) = cx.layout.spread_at(p)?;
    let sp = cx.doc.spread(sr)?;
    let mut items: Vec<&Item> = sp.items.iter().map(|i| &**i).collect();
    items.sort_by_key(|i| cx.doc.layer_rank(i.layer));
    let image = items
        .into_iter()
        .rev()
        .filter(|it| cx.doc.layer(it.layer).is_none_or(|l| l.visible))
        .find_map(|it| shows(cx.doc, it, designcraft_geom::Affine::IDENTITY, at, 0))?;
    image.then_some((sr, at))
}

#[derive(Default)]
pub struct EyedropperTool;

impl Tool for EyedropperTool {
    fn id(&self) -> &'static str {
        "eyedropper"
    }
    fn pointer(&mut self, cx: &ToolContext, ev: &PointerEvent) -> Vec<Action> {
        if ev.kind != PointerKind::Down {
            return vec![];
        }
        let selected = !cx.selection.items.is_empty() || cx.selection.text.is_some() || cx.selection.cells.is_some();
        let hit = cx.hit(ev.pos);
        // A placed image under the pointer is sampled (its layer may be locked: sampling changes nothing).
        if selected && let Some((sr, at)) = image_under(cx, ev.pos) {
            // Where the image shows no opaque pixel, the engine matches the clicked object instead.
            let mut p = json!({"at": [at.x, at.y], "spread": sr});
            if let Some((_, id)) = hit {
                p["matchFrom"] = json!(id.0);
            }
            // To the fill or stroke in front in the toolbox, as in InDesign.
            if cx.stroke_in_front {
                p["target"] = json!("stroke");
            }
            return vec![Action::Exec("color.sample".into(), p)];
        }
        let Some((_, id)) = hit else { return vec![] };
        if !selected {
            return vec![Action::Exec("selection.set".into(), json!({"ids": [id.0]}))];
        }
        // With text selected, clicking text picks up its formatting (InDesign's Eyedropper).
        // A text frame inside a group counts too.
        if cx.selection.text.is_some()
            && let Some((fsr, frame)) = cx.hit_text_frame(ev.pos)
        {
            let p = cx.layout.to_spread(fsr, ev.pos);
            return vec![Action::Exec("type.pickUpFormat".into(), json!({"frame": frame.0, "point": [p.x, p.y]}))];
        }
        // With text selected, the text takes the object's fill colour, or its stroke colour when
        // the Stroke box is in front.
        // Over a group the colour comes from the frontmost shape under the pointer that has one.
        let stroke = cx.stroke_in_front;
        let mut from = id;
        if cx.selection.items.is_empty()
            && let Some(it) = cx.doc.item(id)
            && let Some((_, sp)) = cx.layout.spread_at(ev.pos)
        {
            let has_colour = |c: &designcraft_doc::Item| if stroke { !c.stroke.is_none() } else { !c.fill.is_none() };
            if let Some(found) = designcraft_doc::hit_descendant(it, sp, cx.tol(4.0), &|c| !c.is_group() && has_colour(c)) {
                from = found;
            }
        }
        let mut p = json!({"from": from.0});
        if stroke {
            p["target"] = json!("stroke");
        }
        vec![Action::Exec("object.matchAttributes".into(), p)]
    }
    fn cursor(&self, _cx: &ToolContext, _p: Point, _m: Mods) -> Cursor {
        Cursor::Eyedropper
    }
}
