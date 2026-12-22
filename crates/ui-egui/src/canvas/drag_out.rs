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

/// Writes the selection as a snippet file of its own and hands it to the system's drag, after which it is removed.
#[cfg(not(target_arch = "wasm32"))]
fn start(app: &mut DesignApp) -> Result<(), String> {
    let written = app.session.execute("snippet.export", &serde_json::json!({"format": "idms"})).map_err(|e| e.to_string())?;
    let bytes = designcraft_engine::cmd::base64_decode(written["base64"].as_str().unwrap_or_default());
    let folder = std::env::temp_dir().join("designcraft-snippets");
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    remove_leftovers(&folder);
    let path = write_new(&folder, &designcraft_engine::cmd::snippet_name(&app.session), &bytes).map_err(|e| e.to_string())?;
    let begin = app.services.begin_file_drag.as_mut().ok_or("no file drag")?;
    let file = path.clone();
    let remove = move || drop(std::fs::remove_file(&file));
    begin(&path, Box::new(remove)).inspect_err(|_| drop(std::fs::remove_file(&path)))
}

/// Writes `bytes` to `name`.idms in `folder`, or to the first free `name 2.idms`, `name 3.idms`….
#[cfg(not(target_arch = "wasm32"))]
fn write_new(folder: &std::path::Path, name: &str, bytes: &[u8]) -> std::io::Result<std::path::PathBuf> {
    use std::io::Write;
    let extension = designcraft_engine::cmd::SNIPPET_EXTENSION;
    let mut n = 1u32;
    loop {
        let path = folder.join(if n == 1 { format!("{name}.{extension}") } else { format!("{name} {n}.{extension}") });
        match std::fs::File::create_new(&path) {
            Ok(mut file) => return file.write_all(bytes).map(|()| path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 10_000 => n += 1,
            Err(e) => return Err(e),
        }
    }
}

/// Removes the files a drag of an earlier run left in `folder`. One of today may still be carried by another window.
#[cfg(not(target_arch = "wasm32"))]
fn remove_leftovers(folder: &std::path::Path) {
    const DAY: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let old = entry.metadata().and_then(|m| m.modified()).ok().and_then(|at| at.elapsed().ok()).is_some_and(|age| age > DAY);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}
