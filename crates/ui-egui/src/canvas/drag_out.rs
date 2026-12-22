//! Objects dragged out of the window: past its edge a move with a selection tool becomes a file drag of the system, which
//! carries the selection as a snippet file. Where the system offers no such drag the move goes on inside the window.

use super::{DesignApp, Pos2};

/// How far past the window's edge the pointer goes before the move becomes a file drag, in points.
const EDGE: f32 = 16.0;

const UNSUPPORTED: &str = "This system can't drag files out of the window; use File › Export › Export Selection as Snippet";
#[cfg(not(target_arch = "wasm32"))]
const NO_FILE: &str = "Could not create the snippet file: {reason}";

/// Whether a selection tool is moving the selected objects now.
pub(crate) fn moving_objects(app: &DesignApp) -> bool {
    matches!(app.session.tool_id(), "selection" | "directSelection")
        && app.session.active().is_some_and(|st| {
            let selection = &st.selection;
            st.interaction.as_ref().is_some_and(|i| i.tool && i.label == "Move")
                && !selection.items.is_empty()
                && selection.text.is_none()
                && !selection.items.iter().all(|id| st.doc.is_locked(*id))
        })
}

/// Turns a move whose pointer `at` has left the window into a file drag → whether it did, so the press is over for the
/// canvas. Call it once the tool has seen the pointer there.
pub(super) fn take(app: &mut DesignApp, ctx: &egui::Context, at: Pos2) -> bool {
    if !at.is_finite() || ctx.content_rect().distance_to_pos(at) < EDGE || super::input::modal_open(app) {
        return false;
    }
    if !moving_objects(app) {
        return false;
    }
    if app.services.begin_file_drag.is_none() {
        // Said once: the objects go on moving.
        let told = egui::Id::unique("drag_out_unsupported_told");
        if !ctx.data_mut(|d| std::mem::replace(d.get_temp_mut_or_default::<bool>(told), true)) {
            app.status_announced(crate::i18n::tr(&app.ui.language, UNSUPPORTED));
        }
        return false;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        // The objects go back to where they were before they are written.
        app.session.abandon_gesture();
        if let Err(reason) = start(app) {
            app.status_announced(crate::i18n::tr(&app.ui.language, NO_FILE).replace("{reason}", &reason));
        }
        true
    }
    #[cfg(target_arch = "wasm32")]
    false
}

/// Hands the selection, as a snippet file, to the drag of the system.
#[cfg(not(target_arch = "wasm32"))]
fn start(app: &mut DesignApp) -> Result<(), String> {
    let written = app.session.execute("snippet.export", &serde_json::json!({"format": "idms"})).map_err(|e| e.to_string())?;
    let bytes = designcraft_engine::cmd::base64_decode(written["base64"].as_str().unwrap_or_default());
    let name = format!("{}.{}", designcraft_engine::cmd::snippet_name(&app.session), designcraft_engine::cmd::SNIPPET_EXTENSION);
    let begin = app.services.begin_file_drag.as_mut().ok_or("no file drag")?;
    begin(&name, bytes)
}
