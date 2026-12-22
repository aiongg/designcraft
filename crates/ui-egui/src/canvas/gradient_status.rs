//! What the status line says of a gradient tool's drag: its angle and length while it goes on, then what it left undone.

use designcraft_engine::ViewInfo;
use designcraft_tools::{Overlay, OverlayRole};
use serde_json::Value;

use super::PointerKind;
use crate::DesignApp;
use crate::i18n::tr;

/// After a pointer event of `kind` that a tool took.
pub(super) fn after_pointer(app: &mut DesignApp, kind: PointerKind, vi: ViewInfo) {
    match kind {
        PointerKind::Drag if matches!(app.session.tool_id(), "gradientSwatch" | "gradientFeather") => {
            if let Some(text) = axis(app, vi) {
                app.status(text);
            }
        }
        PointerKind::Up => {
            if let Some((command, result)) = app.session.committed_result.take() {
                let text = left_undone(&app.ui.language, &command, &result, app.ui.stroke_front);
                if !text.is_empty() {
                    app.status_announced(text);
                }
            }
        }
        _ => {}
    }
}

/// The angle and the length of the line being dragged.
fn axis(app: &mut DesignApp, vi: ViewInfo) -> Option<String> {
    let line = app.session.overlays(vi).into_iter().find_map(|o| match o {
        Overlay::Line { a, b, role: OverlayRole::GradientAxis, .. } => Some(b - a),
        _ => None,
    })?;
    let angle = (-line.y).atan2(line.x).to_degrees().round();
    // Not "-0".
    let angle = if angle == 0.0 { 0.0 } else { angle };
    let length = designcraft_geom::format_measure(line.hypot(), vi.unit);
    Some(tr(&app.ui.language, "{angle} degrees, {length}").replace("{angle}", &angle.to_string()).replace("{length}", &length))
}

/// The sentences for what `command` returned as `result`.
fn left_undone(lang: &str, command: &str, result: &Value, stroke_front: bool) -> String {
    let feather = command == "object.gradientFeather";
    if !feather && !matches!(command, "object.gradient" | "type.gradient") {
        return String::new();
    }
    let count = |key: &str| result[key].as_u64().unwrap_or(0);
    let counted = |n: u64, one: &str, many: &str| match n {
        0 => None,
        1 => Some(tr(lang, one).to_owned()),
        n => Some(tr(lang, many).replace("{n}", &n.to_string())),
    };
    let said = |when: bool, text: &str| when.then(|| tr(lang, text).to_owned());
    let refusal = result["refusal"].as_str();
    [
        said(feather && stroke_front, "Gradient Feather applies to the whole object."),
        counted(count("locked"), "1 locked object not changed", "{n} locked objects not changed"),
        counted(count("otherSpread"), "1 object on another spread not changed", "{n} objects on another spread not changed"),
        said(count("weightless") > 0, "The stroke has no weight, so the gradient is not visible."),
        said(refusal.is_some(), refusal.unwrap_or_default()),
    ]
    .into_iter()
    .flatten()
    .map(|s| if s.ends_with('.') { s } else { s + "." })
    .collect::<Vec<_>>()
    .join(" ")
}
