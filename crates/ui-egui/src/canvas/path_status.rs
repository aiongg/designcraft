//! What the accessibility tree says about the type on a path that is selected or has the caret.

use crate::DesignApp;

/// Where the type on a path starts and ends, and how many of its story's characters are shown; `None`
/// when no single type on a path is selected and the caret is in none.
pub(super) fn description(app: &DesignApp) -> Option<String> {
    let st = app.session.active()?;
    let id = match st.selection.items[..] {
        [id] => id,
        [] => designcraft_tools::caret_frame(&st.doc, &app.session.cache, &st.selection)?,
        _ => return None,
    };
    let it = st.doc.item(id)?;
    let (_, covered) = st.doc.path_type_stretch(it)?;
    let story = it.text_frame()?.story;
    let text = &st.doc.story(story)?.text;
    let shown = app.session.cache.get(&st.doc, story, None).overset_at.and_then(|at| text.get(..at)).unwrap_or(text);
    let measure = |v: f64| designcraft_geom::format_measure(v, st.doc.settings.horizontal_units);
    let said = crate::i18n::tr(&app.ui.language, "Type on a path, start {start}, end {end}, {shown} of {all} characters fit");
    Some(
        said.replace("{start}", &measure(covered.start))
            .replace("{end}", &measure(covered.end))
            .replace("{shown}", &shown.chars().count().to_string())
            .replace("{all}", &text.chars().count().to_string()),
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn app_with_line() -> (DesignApp, u64) {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({})).unwrap();
        let id = app.run("line.create", json!({"a": [100, 300], "b": [500, 300]})).unwrap()["id"].as_u64().unwrap();
        app.run("selection.set", json!({"ids": [id]})).unwrap();
        (app, id)
    }

    /// The keyboard's way to type on a path: the menu puts it on the one selected path that takes it,
    /// the Type tool goes on in it, and the canvas says how much of the text shows.
    #[test]
    fn the_menu_puts_type_on_the_selected_path() {
        let (mut app, id) = app_with_line();
        assert_eq!(description(&app), None);
        assert!(crate::menus::menu_enabled(&app, "type.onPath"));
        crate::menus::activate(&mut app, "type.onPath", &serde_json::Value::Null);
        assert_eq!(app.session.tool_id(), "type");
        app.run("text.insert", json!({"text": "Along"})).unwrap();
        let whole = description(&app).expect("the caret is in the type");
        assert!(whole.contains("5 of 5"), "{whole}");
        app.run("type.pathOptions", json!({"id": id, "end": 0})).unwrap();
        let none = description(&app).unwrap();
        assert!(none.contains("0 of 5"), "{none}");
        app.run("selection.set", json!({"ids": [id]})).unwrap();
        assert!(!crate::menus::menu_enabled(&app, "type.onPath"), "it holds type already");
    }

    /// A path left without a fill and a stroke is invisible: the message names the key that shows it.
    #[test]
    fn deleting_type_from_an_invisible_path_says_how_to_show_it() {
        for invisible in [false, true] {
            let (mut app, id) = app_with_line();
            if invisible {
                app.run("object.stroke", json!({"ids": [id], "swatch": "[None]"})).unwrap();
            }
            app.run("type.onPath", json!({"id": id, "text": "Along"})).unwrap();
            app.run("type.pathOptions", json!({"id": id, "delete": true})).unwrap();
            assert_eq!(app.ui.status.contains("no fill or stroke"), invisible, "{}", app.ui.status);
        }
    }
}
