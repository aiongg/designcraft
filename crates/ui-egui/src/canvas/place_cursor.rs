//! The loaded place cursor: what hangs from the pointer while files wait to be placed.

use designcraft_doc::{AssetId, Document};
use designcraft_engine::cmd::SnippetSource;
use designcraft_engine::{LoadedGraphic, LoadedPage, LoadedPlace, PlacedSnippet};
use designcraft_geom::Point;
use serde_json::json;

use super::page_decor::dashed;
use super::{Color32, Cursor, DesignApp, Pos2, Rect, Stroke, StrokeKind, Xf, marks, pos2, proxy_texture, vec2};

/// Longest side of the thumbnail, in points.
const THUMB: f32 = 128.0;

/// Draws the item a click at `p` places, while `cursor` is the loaded one. While Alt is held over a file of several pages, the badge is a stack and the
/// status line says what Alt-click does.
pub(super) fn draw(app: &mut DesignApp, ctx: &egui::Context, painter: &egui::Painter, xf: &Xf, p: Pos2, cursor: Cursor) {
    if !matches!(cursor, Cursor::LoadedGraphic | Cursor::LoadedText) {
        return;
    }
    if let Some(caption) = app.session.waiting_caption() {
        // The caption icon is the cursor's own badge (`draw_cursor_badge`); this names the picture beside it.
        let label = crate::i18n::tr(&app.ui.language, "Caption: {name}").replace("{name}", &caption.name);
        draw_text(painter, p + vec2(38.0, 20.0), label);
        return;
    }
    match app.session.loaded.clone() {
        Some(LoadedPlace::Graphic(graphic)) => {
            let all_pages = graphic.pages > 1 && ctx.input(|i| i.modifiers.alt);
            draw_graphic(app, painter, p, &graphic, all_pages);
            if all_pages {
                let hint = crate::i18n::tr(&app.ui.language, "Alt-click places all {pages} pages overlapped.")
                    .replace("{pages}", &graphic.pages.to_string());
                if app.ui.status != hint {
                    app.status_announced(hint);
                }
            }
        }
        Some(LoadedPlace::Page(page)) => draw_page(app, painter, p, &page),
        Some(LoadedPlace::Snippet(snippet)) => draw_snippet(app, painter, xf, p, &snippet, snippet_goes_home(app, ctx)),
        None => {}
    }
}

/// The page of a document a click places: a sheet of its proportions, at most [`THUMB`] on its longer side, and the
/// document's name; the name alone with Show Thumbnails on Place off.
fn draw_page(app: &DesignApp, painter: &egui::Painter, p: Pos2, page: &LoadedPage) {
    let pages = u32::try_from(page.source.page_count()).unwrap_or(u32::MAX);
    let waiting = loaded_label(app.session.loaded_queue.len().saturating_add(1), page.page, pages);
    let label = waiting.map_or_else(|| page.source.name().to_string(), |waiting| format!("{} {waiting}", page.source.name()));
    let (w, h) = (page.size.0 as f32, page.size.1 as f32);
    if !(app.ui.show_thumbnails_on_place && w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
        draw_text(painter, p + vec2(38.0, 20.0), label);
        return;
    }
    let k = THUMB / w.max(h);
    let sheet = Rect::from_min_size(p + vec2(2.0, 2.0), vec2(w * k, h * k));
    painter.rect_filled(sheet, 0.0, Color32::from_white_alpha(225));
    painter.rect_stroke(sheet, 0.0, Stroke::new(1.0, marks::MEASURE_TEXT), StrokeKind::Inside);
    draw_text(painter, sheet.min + vec2(6.0, 14.0), label);
}

/// Whether the next click puts the loaded snippet where its objects were: the preference, or the other way while Alt is
/// held.
fn snippet_goes_home(app: &DesignApp, ctx: &egui::Context) -> bool {
    app.session.prefs.snippet_import_original_location != ctx.input(|i| i.modifiers.alt)
}

/// What the next click does with the loaded snippet.
fn snippet_hint(lang: &str, name: &str, home: bool) -> String {
    let hint = if home { "{name} – Click to place at original location" } else { "{name} – Click to place at cursor" };
    crate::i18n::tr(lang, hint).replace("{name}", name)
}

/// The dashed outline of the objects a click at `p` places, where they land, and what it does with them (`home`: they go
/// where they were on their own spread).
fn draw_snippet(app: &DesignApp, painter: &egui::Painter, xf: &Xf, p: Pos2, snippet: &SnippetSource, home: bool) {
    let hint = snippet_hint(&app.ui.language, snippet.name(), home);
    let count = loaded_label(app.session.loaded_queue.len().saturating_add(1), 0, 1);
    let label = count.map_or_else(|| hint.clone(), |count| format!("{hint} {count}"));
    let Some(st) = app.session.active() else { return };
    let layout = st.canvas_layout();
    if let Some((spread, at)) = layout.spread_at(xf.to_canvas(p))
        && let Some(r) = snippet.landing(&st.doc, spread, (!home).then_some(at))
    {
        let corner = |x: f64, y: f64| xf.to_screen(layout.to_canvas(spread, Point::new(x, y)));
        let corners = [corner(r.x0, r.y0), corner(r.x1, r.y0), corner(r.x1, r.y1), corner(r.x0, r.y1)];
        for (from, to) in corners.iter().zip(corners.iter().cycle().skip(1)) {
            // White under navy, so the dashes read over any picture and page.
            dashed(painter, *from, *to, Stroke::new(3.0, Color32::WHITE), 6.0, 4.0);
            dashed(painter, *from, *to, Stroke::new(1.2, marks::MEASURE_TEXT), 6.0, 4.0);
        }
    }
    draw_text(painter, p + vec2(20.0, 24.0), label);
}

/// Says, in the status line and aloud, what the next click does with a loaded snippet: once for each, and again when Alt
/// changes it.
pub(super) fn announce_snippet(app: &mut DesignApp, ctx: &egui::Context) {
    let said = egui::Id::unique("place_snippet_announced");
    let hint = match &app.session.loaded {
        Some(LoadedPlace::Snippet(snippet)) if app.session.waiting_caption().is_none() => {
            let waiting = app.session.loaded_queue.len();
            Some((waiting, snippet_hint(&app.ui.language, snippet.name(), snippet_goes_home(app, ctx))))
        }
        _ => None,
    };
    let Some(hint) = hint else {
        ctx.data_mut(|d| d.remove::<(usize, String)>(said));
        return;
    };
    if ctx.data(|d| d.get_temp::<(usize, String)>(said)).as_ref() == Some(&hint) {
        return;
    }
    // What the click before this one did is still to be said.
    let text = match app.ui.status_announce.take() {
        Some(before) if !before.is_empty() => format!("{before} {}", hint.1),
        _ => hint.1.clone(),
    };
    ctx.data_mut(|d| d.insert_temp(said, hint));
    app.status_announced(text);
}

/// Places the loaded snippet with the keyboard: with its top left where the visible area begins, or where its objects
/// were, as the preference says, and the other way with Alt. `false` without a snippet.
pub(super) fn place_snippet_by_key(app: &mut DesignApp, alt: bool) -> bool {
    if !matches!(app.session.loaded, Some(LoadedPlace::Snippet(_))) || app.session.waiting_caption().is_some() {
        return false;
    }
    let Some((spread, at)) = app.canvas_rect.and_then(|rect| super::drop_point(app, Some(rect.min))) else { return false };
    let home = app.session.prefs.snippet_import_original_location != alt;
    let position = if home { "original" } else { "cursor" };
    if let Err(e) = app.run("place.drop", json!({"spread": spread, "x": at.x, "y": at.y, "position": position})) {
        app.status_announced(e);
    }
    true
}

/// What the status line says once a snippet is placed.
pub(crate) fn placed_message(lang: &str, placed: &PlacedSnippet) -> String {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let mut said = vec![tr("Placed snippet {name}: {n} objects").replace("{n}", &placed.items.to_string()).replace("{name}", &placed.name)];
    if placed.conflicts > 0 {
        said.push(tr("{n} styles or swatches use this document's definitions").replace("{n}", &placed.conflicts.to_string()));
    }
    if !placed.locked_layers.is_empty() {
        said.push(tr("Locked layers, whose objects are on the active layer: {names}").replace("{names}", &placed.locked_layers.join(", ")));
    }
    if !placed.missing_fonts.is_empty() {
        said.push(tr("Missing fonts: {names}").replace("{names}", &placed.missing_fonts.join(", ")));
    }
    said.extend(placed.warnings.iter().cloned());
    said.join(". ")
}

/// Says once, in the status line and aloud, that the next click places a caption.
pub(super) fn announce_caption(app: &mut DesignApp, ctx: &egui::Context) {
    let said = egui::Id::unique("place_caption_announced");
    let Some(caption) = app.session.waiting_caption() else {
        ctx.data_mut(|d| d.remove::<(u64, u64, String)>(said));
        return;
    };
    // The name too: another picture may go into the same frame within one frame of the window.
    let this = (caption.doc, caption.item.0, caption.name.clone());
    if ctx.data(|d| d.get_temp::<(u64, u64, String)>(said)).as_ref() == Some(&this) {
        return;
    }
    let text = crate::i18n::tr(&app.ui.language, "Click or drag to place the caption for {name}. Esc skips it.").replace("{name}", &caption.name);
    ctx.data_mut(|d| d.insert_temp(said, this));
    app.status_announced(text);
}

/// The graphic, at most [`THUMB`] on its longer side, hanging from the pointer, with an image badge in its corner and
/// how much waits beside it; the badge alone with Show Thumbnails on Place off.
fn draw_graphic(app: &DesignApp, painter: &egui::Painter, p: Pos2, graphic: &LoadedGraphic, all_pages: bool) {
    let Ok(st) = app.session.doc() else { return };
    if !app.ui.show_thumbnails_on_place {
        let badge = Rect::from_min_size(p + vec2(12.0, 12.0), vec2(16.0, 12.0));
        draw_image_badge(painter, badge, all_pages);
        draw_label(app, painter, badge, graphic);
        return;
    }
    let (w, h) = (graphic.size.0 as f32, graphic.size.1 as f32);
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
        return;
    }
    let k = THUMB / w.max(h);
    let r = Rect::from_min_size(p + vec2(2.0, 2.0), vec2(w * k, h * k));
    if let Some(tex) = thumb_texture(painter.ctx(), &st.doc, graphic.asset, graphic.size) {
        painter.image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::from_white_alpha(225));
    } else {
        // Not drawable here (an unreadable file): its frame only.
        painter.rect_stroke(r, 0.0, Stroke::new(1.0, marks::MEASURE_TEXT), StrokeKind::Inside);
    }
    let badge = Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(16.0, 12.0));
    draw_image_badge(painter, badge, all_pages);
    draw_label(app, painter, badge, graphic);
}

/// The image badge at `badge`; a stack of them for every page.
fn draw_image_badge(painter: &egui::Painter, badge: Rect, stack: bool) {
    let ink = Stroke::new(1.2, marks::MEASURE_TEXT);
    if stack {
        for back in [6.0, 3.0] {
            let sheet = badge.translate(vec2(back, back));
            painter.rect_filled(sheet, 2.0, marks::MEASURE_BG);
            painter.rect_stroke(sheet, 2.0, ink, StrokeKind::Inside);
        }
    }
    painter.rect_filled(badge, 2.0, marks::MEASURE_BG);
    let inner = badge.shrink2(vec2(3.0, 2.5));
    painter.rect_stroke(inner, 0.5, ink, StrokeKind::Middle);
    painter.add(egui::Shape::line(
        vec![pos2(inner.min.x, inner.max.y), pos2(inner.min.x + 3.5, inner.min.y + 2.5), pos2(inner.max.x, inner.max.y)],
        ink,
    ));
}

/// How many items wait and which page of how many this is, beside `badge`.
fn draw_label(app: &DesignApp, painter: &egui::Painter, badge: Rect, graphic: &LoadedGraphic) {
    let Some(label) = loaded_label(app.session.loaded_queue.len().saturating_add(1), graphic.page, graphic.pages) else { return };
    draw_text(painter, pos2(badge.max.x + 10.0, badge.center().y), label);
}

/// Navy with a white rim, so it reads over any picture and page.
fn draw_text(painter: &egui::Painter, at: Pos2, label: String) {
    let font = crate::theme::semibold(15.0);
    for d in [vec2(-1.0, 0.0), vec2(1.0, 0.0), vec2(0.0, -1.0), vec2(0.0, 1.0)] {
        painter.text(at + d, egui::Align2::LEFT_CENTER, &label, font.clone(), Color32::WHITE);
    }
    painter.text(at, egui::Align2::LEFT_CENTER, label, font, Color32::from_rgb(25, 35, 100));
}

/// "(6)" for several items waiting and "p 1/12" for a file of several pages; `None` for one item of one page.
fn loaded_label(count: usize, page: u32, pages: u32) -> Option<String> {
    let count = (count > 1).then(|| format!("({count})"));
    let page = (pages > 1).then(|| format!("p {}/{pages}", page.saturating_add(1)));
    match (count, page) {
        (Some(count), Some(page)) => Some(format!("{count} {page}")),
        (count, page) => count.or(page),
    }
}

/// The loaded graphic's thumbnail texture, cached per image data.
fn thumb_texture(ctx: &egui::Context, doc: &Document, asset: AssetId, size: (f64, f64)) -> Option<egui::TextureHandle> {
    let a = doc.assets.get(&asset)?;
    // Twice the thumbnail's size in pixels, for high-density screens.
    let scale = (2.0 * f64::from(THUMB) / size.0.max(size.1)).min(1.0);
    proxy_texture(ctx, "loaded_thumb", a, size.0, scale, 1024)
}

#[cfg(test)]
mod tests {
    /// The count shows only while more than one item waits, the page only for a file of several.
    #[test]
    fn the_loaded_cursor_says_what_waits() {
        assert_eq!(super::loaded_label(1, 0, 1), None);
        assert_eq!(super::loaded_label(6, 0, 1).as_deref(), Some("(6)"));
        assert_eq!(super::loaded_label(1, 2, 12).as_deref(), Some("p 3/12"));
        assert_eq!(super::loaded_label(2, 0, 3).as_deref(), Some("(2) p 1/3"));
    }
}
