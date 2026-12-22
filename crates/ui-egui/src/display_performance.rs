//! View › Display Performance and Object › Display Performance: the quality a view draws placed graphics at, and the
//! display settings graphics have of their own.

use designcraft_doc::ObjectDisplay;
use designcraft_render::DisplayQuality;
use serde_json::{Value, json};

use crate::DesignApp;

const CLEAR: &str = "object.clearDisplayQuality";

/// The quality the active view draws at. Whatever draws a view, or shows how one is drawn, asks here.
pub(crate) fn view_quality(app: &DesignApp) -> DisplayQuality {
    app.ui.display_quality
}

/// The name of `quality` in Preferences and in commands.
pub(crate) fn quality_name(quality: DisplayQuality) -> &'static str {
    match quality {
        DisplayQuality::Fast => "fast",
        DisplayQuality::Typical => "typical",
        DisplayQuality::High => "high",
    }
}

/// Fast, Typical or High Quality Display chosen for the view: the graphics' own display settings go first, in an undo
/// step of their own, unless Preserve Object-Level Display Settings keeps them.
pub(crate) fn choose(app: &mut DesignApp, quality: DisplayQuality) -> Result<Value, String> {
    if !app.ui.preserve_object_display && app.session.active().is_some() {
        app.run(CLEAR, json!({}))?;
    }
    app.ui.display_quality = quality;
    // Redraw everything at the new quality.
    app.canvas.shown = None;
    Ok(Value::Null)
}

/// Preferences › Display Performance › Default View set to `name`. A view that has that quality already is left alone:
/// choosing it again would clear the graphics' own display settings.
pub(crate) fn set_default_view(app: &mut DesignApp, name: &str) -> Result<(), String> {
    if name.is_empty() || name == quality_name(view_quality(app)) {
        return Ok(());
    }
    let command = match name {
        "fast" => "view.fastDisplay",
        "typical" => "view.typicalDisplay",
        _ => "view.highQualityDisplay",
    };
    app.run(command, json!({})).map(|_| ())
}

/// View › Display Performance › Allow Object-Level Display Settings: `on`, or the other way without it.
pub(crate) fn allow(app: &mut DesignApp, on: Option<bool>) -> Value {
    app.ui.allow_object_display = on.unwrap_or(!app.ui.allow_object_display);
    app.canvas.shown = None;
    json!(app.ui.allow_object_display)
}

/// Whether Object › Display Performance marks the row that sets `mode`: every selected graphic has that setting.
pub(crate) fn is_set(app: &DesignApp, mode: &str) -> bool {
    let mut settings = crate::fitting::selected(app).into_iter().filter_map(|it| it.graphic()).map(|g| g.display);
    let Some(first) = settings.next() else { return false };
    let name = match first {
        ObjectDisplay::UseView => "view",
        ObjectDisplay::Fast => "fast",
        ObjectDisplay::Typical => "typical",
        ObjectDisplay::High => "high",
    };
    name == mode && settings.all(|other| other == first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use designcraft_doc::ItemId;

    /// Two frames with a picture each, both selected, the first with a display setting of its own.
    fn two_pictures() -> (DesignApp, [u64; 2]) {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({})).unwrap();
        let png = designcraft_render::Rendered { width: 40, height: 20, pixels: vec![200; 40 * 20 * 4] }.to_png();
        let ids = [100, 300].map(|y| {
            let id = app.run("frame.create", json!({"rect": [100, y, 200, y + 100]})).unwrap()["id"].as_u64().unwrap();
            app.run("file.place", json!({"base64": designcraft_engine::cmd::base64_encode(&png), "name": "a.png", "frame": id})).unwrap();
            id
        });
        app.run("object.displayQuality", json!({"mode": "high", "ids": [ids[0]]})).unwrap();
        app.run("selection.set", json!({"ids": ids})).unwrap();
        (app, ids)
    }

    fn setting(app: &DesignApp, id: u64) -> ObjectDisplay {
        app.session.doc().unwrap().doc.item(ItemId(id)).unwrap().graphic().unwrap().display
    }

    /// Choosing a view quality clears the graphics' own settings in one undo step, or keeps them with Preserve on.
    #[test]
    fn a_view_quality_clears_or_keeps_the_settings_of_single_graphics() {
        let (mut app, [a, _]) = two_pictures();
        app.run("view.typicalDisplay", json!({})).unwrap();
        assert_eq!((view_quality(&app), setting(&app, a)), (DisplayQuality::Typical, ObjectDisplay::UseView));
        app.run("edit.undo", json!({})).unwrap();
        assert_eq!(setting(&app, a), ObjectDisplay::High, "one step brings them back");
        app.run("window.preferences", json!({"preserveObjectDisplay": true})).unwrap();
        app.run("view.fastDisplay", json!({})).unwrap();
        assert_eq!((view_quality(&app), setting(&app, a)), (DisplayQuality::Fast, ObjectDisplay::High));
    }

    /// OK in Preferences with the Default View as it was leaves the graphics' own settings alone.
    #[test]
    fn preferences_ok_without_a_new_default_view_keeps_the_settings_of_single_graphics() {
        let (mut app, [a, _]) = two_pictures();
        app.run("app.preferences", json!({"section": "display"})).unwrap();
        crate::dialogs::confirm(&mut app).unwrap();
        assert_eq!(setting(&app, a), ObjectDisplay::High);
        app.run("app.preferences", json!({"section": "display"})).unwrap();
        app.ui.dialog.as_mut().unwrap().fields.insert("displayQuality".into(), json!("fast"));
        crate::dialogs::confirm(&mut app).unwrap();
        assert_eq!((view_quality(&app), setting(&app, a)), (DisplayQuality::Fast, ObjectDisplay::UseView));
    }

    /// The Object menu marks the setting the whole selection has, and none for a mixed one.
    #[test]
    fn the_object_menu_marks_the_setting_every_selected_graphic_has() {
        let (mut app, [a, b]) = two_pictures();
        let marked = |app: &DesignApp| ["view", "fast", "typical", "high"].into_iter().filter(|m| is_set(app, m)).collect::<Vec<_>>();
        assert!(marked(&app).is_empty(), "mixed");
        app.run("selection.set", json!({"ids": [a]})).unwrap();
        assert_eq!(marked(&app), ["high"]);
        app.run("selection.set", json!({"ids": [b]})).unwrap();
        assert_eq!(marked(&app), ["view"]);
    }
}
