//! View › Display Performance and Object › Display Performance: the quality a view draws placed graphics at, and the
//! display settings graphics have of their own.

use designcraft_doc::ObjectDisplay;
use designcraft_render::DisplayQuality;
use serde_json::{Value, json};

use crate::DesignApp;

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

/// Fast, Typical or High Quality Display chosen for the view. The graphics' own display settings stay.
pub(crate) fn choose(app: &mut DesignApp, quality: DisplayQuality) -> Value {
    app.ui.display_quality = quality;
    // Redraw everything at the new quality.
    app.canvas.shown = None;
    Value::Null
}

/// Preferences › Display Performance › Default View set to `name`, where the view has another quality.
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

    /// Neither a view quality nor a new Default View touches the graphics' own settings, whatever Preserve says.
    #[test]
    fn a_view_quality_keeps_the_settings_of_single_graphics() {
        let (mut app, [a, _]) = two_pictures();
        let steps = app.session.doc().unwrap().history.undo.len();
        for preserve in [false, true] {
            app.run("view.typicalDisplay", json!({})).unwrap();
            assert_eq!((view_quality(&app), setting(&app, a)), (DisplayQuality::Typical, ObjectDisplay::High));
            app.run("app.preferences", json!({"section": "display"})).unwrap();
            let d = app.ui.dialog.as_mut().unwrap();
            d.fields.insert("displayQuality".into(), json!("fast"));
            d.fields.insert("preserveObjectDisplay".into(), json!(preserve));
            crate::dialogs::confirm(&mut app).unwrap();
            assert_eq!((view_quality(&app), setting(&app, a)), (DisplayQuality::Fast, ObjectDisplay::High));
            assert_eq!(app.session.prefs.preserve_object_display, preserve);
        }
        assert_eq!(app.session.doc().unwrap().history.undo.len(), steps);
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
