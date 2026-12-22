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
