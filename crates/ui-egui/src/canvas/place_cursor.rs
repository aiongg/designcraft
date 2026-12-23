//! The loaded place cursor: its item count, the badge and preview of loaded text, and what the status
//! line, the live region and `ui.inspect` say about it.

use craft_ui::runtime::access::{Politeness, announce};
use designcraft_engine::LoadedTextLook;
use designcraft_tools::FlowMode;

use super::marks::{MEASURE_BG, MEASURE_TEXT};
use super::{Color32, Cursor, DesignApp, Pos2, Rect, Stroke, StrokeKind, Tokens, pos2, vec2};

/// Longest side of a loaded place cursor preview card, in points.
const TEXT_PREVIEW_SIZE: egui::Vec2 = vec2(128.0, 88.0);

/// Several items loaded: how many, beside the preview's badge ("(6)"), navy with a white rim so
/// it reads over any picture or page.
pub(super) fn draw_loaded_count(app: &DesignApp, painter: &egui::Painter, badge: Rect) {
    let loaded = app.session.loaded.is_some().then(|| app.session.loaded_queue.len().saturating_add(1));
    let Some(label) = loaded_count_label(loaded) else { return };
    let at: Pos2 = pos2(badge.max.x + 6.0, badge.center().y);
    let font = crate::theme::semibold(15.0);
    for d in [vec2(-1.0, 0.0), vec2(1.0, 0.0), vec2(0.0, -1.0), vec2(0.0, 1.0)] {
        painter.text(at + d, egui::Align2::LEFT_CENTER, &label, font.clone(), Color32::WHITE);
    }
    painter.text(at, egui::Align2::LEFT_CENTER, label, font, Color32::from_rgb(25, 35, 100));
}

/// The badge of the loaded text cursor: what a click does with the text there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct TextBadge {
    /// A click puts the text in the frame under the pointer.
    in_frame: bool,
    mode: FlowMode,
    look: LoadedTextLook,
}

impl TextBadge {
    /// The badge for cursor `c` at `p` (canvas) with the modifier keys held now.
    pub(super) fn at(app: &mut DesignApp, ctx: &egui::Context, p: designcraft_geom::Point, c: Cursor) -> Self {
        if !matches!(c, Cursor::LoadedText | Cursor::LoadedTextInFrame) {
            return Self::default();
        }
        let view = app.view_info();
        TextBadge { in_frame: c == Cursor::LoadedTextInFrame, mode: held_mode(ctx), look: app.session.loaded_text_look(p, view) }
    }
}

/// The flow mode the modifier keys held now choose.
fn held_mode(ctx: &egui::Context) -> FlowMode {
    FlowMode::of(ctx.input(|i| super::scroll::mods(i, false)))
}

/// The badge in `r`: the sign of the flow mode ([`draw_flow_sign`]), between parentheses over a frame
/// that takes the text, and light with dark ink where a click snaps to a guide.
pub(super) fn draw_text_badge(painter: &egui::Painter, r: Rect, badge: TextBadge) {
    let TextBadge { in_frame, mode, look } = badge;
    let (plate, ink) = if look.snaps { (MEASURE_TEXT, MEASURE_BG.to_opaque()) } else { (MEASURE_BG, MEASURE_TEXT) };
    let r = if in_frame { Rect::from_min_size(r.min, r.size() + vec2(IN_FRAME_ROOM, 0.0)) } else { r };
    painter.rect_filled(r, 3.0, plate);
    if look.snaps {
        painter.rect_stroke(r, 3.0, Stroke::new(1.0, ink), StrokeKind::Inside);
    }
    let ink = Stroke::new(1.5, ink);
    let c = r.center();
    draw_flow_sign(painter, c, mode, look, ink);
    if in_frame {
        for side in [-1.0, 1.0] {
            let at = |x: f32, y: f32| pos2(c.x + side * x, c.y + y);
            painter.add(egui::Shape::line(vec![at(8.5, -6.0), at(11.0, -3.0), at(11.8, 0.0), at(11.0, 3.0), at(8.5, 6.0)], ink));
        }
    }
}

/// The room the parentheses take in the badge.
const IN_FRAME_ROOM: f32 = 10.0;

/// The sign of flow mode `mode` round `c`. One frame: lines of text. Semi-autoflow: a path through the
/// columns that ends in an arrow, solid through the first and dotted from there on. Autoflow: the same
/// path, solid. Fixed-page autoflow: one arrow down. All of them run as the loaded text will: down the
/// badge for vertical text, starting at the right for right-to-left text.
fn draw_flow_sign(painter: &egui::Painter, c: Pos2, mode: FlowMode, look: LoadedTextLook, ink: Stroke) {
    let mirror = |x: f32| if look.right_to_left || look.vertical { c.x - x } else { c.x + x };
    // A place `along` the lines of text and `down` across them.
    let at = |(along, down): (f32, f32)| {
        if look.vertical { pos2(mirror(down), c.y + along * 5.0 / 6.0) } else { pos2(mirror(along), c.y + down) }
    };
    let line = |points: &[(f32, f32)]| egui::Shape::line(points.iter().copied().map(at).collect(), ink);
    // The arrow's column.
    let end = match mode {
        FlowMode::Manual => {
            // The last line is short.
            for (down, end) in [(-4.0, 6.0), (0.0, 6.0), (4.0, 1.5)] {
                painter.line_segment([at((-6.0, down)), at((end, down))], ink);
            }
            return;
        }
        FlowMode::Semi | FlowMode::Auto => {
            const COLUMN: f32 = 4.5;
            // Half a turn from one column into the next, at the bottom (`side` 1) or the top (-1).
            let turn = |from: f32, side: f32| {
                (0..=8_u8).map(move |i| {
                    let (sin, cos) = (std::f32::consts::PI * f32::from(i) / 8.0).sin_cos();
                    (from + COLUMN / 2.0 * (1.0 - cos), side * (3.0 + COLUMN / 2.0 * sin))
                })
            };
            let first: Vec<_> = [(-COLUMN, -5.5)].into_iter().chain(turn(-COLUMN, 1.0)).collect();
            let rest: Vec<_> = [(0.0, 3.0)].into_iter().chain(turn(0.0, -1.0)).chain([(COLUMN, 3.0)]).collect();
            painter.add(line(&first));
            if mode == FlowMode::Semi {
                let dots: Vec<Pos2> = rest.into_iter().map(at).collect();
                painter.extend(egui::Shape::dotted_line(&dots, ink.color, 3.0, 0.85));
            } else {
                painter.add(line(&rest));
            }
            COLUMN
        }
        FlowMode::Fixed => {
            painter.add(line(&[(0.0, -5.5), (0.0, 3.0)]));
            0.0
        }
    };
    let head = [(end - 2.5, 2.5), (end + 2.5, 2.5), (end, 6.0)].map(at);
    painter.add(egui::Shape::convex_polygon(head.to_vec(), ink.color, Stroke::NONE));
}

/// The loaded place cursor's text preview card: an opaque panel card hanging from the pointer with
/// a corner text badge ([`draw_text_badge`]), an optional item count "(N)", and the clipped snippet of the loaded text.
///
/// The card itself is a non-focusable pointer-following painter overlay; its accessible name and
/// queue state are exposed on the canvas AccessKit node in [`super::show`] and announced via the
/// polite live region on `place.cycle`, `place.skip`, and `place.cancel`.
pub(super) fn draw_loaded_text_preview(app: &DesignApp, painter: &egui::Painter, p: Pos2, preview: &str, text_badge: TextBadge, t: &Tokens) {
    let r = Rect::from_min_size(p + vec2(2.0, 2.0), TEXT_PREVIEW_SIZE);
    painter.rect_filled(r, 2.0, t.panel);
    painter.rect_stroke(r, 2.0, Stroke::new(1.0, t.text_dim), StrokeKind::Inside);

    let badge = Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(20.0, 16.0));
    draw_text_badge(painter, badge, text_badge);
    let parentheses = if text_badge.in_frame { IN_FRAME_ROOM } else { 0.0 };
    draw_loaded_count(app, painter, Rect::from_min_size(badge.min, badge.size() + vec2(parentheses, 0.0)));

    if !preview.is_empty() {
        let text_rect = Rect::from_min_max(pos2(r.min.x + 6.0, badge.max.y + 5.0), r.max - vec2(6.0, 6.0));
        if text_rect.is_positive() {
            let galley = painter.fonts_mut(|f| f.layout(preview.to_owned(), egui::FontId::proportional(10.0), t.text, text_rect.width().max(1.0)));
            painter.with_clip_rect(text_rect).galley(text_rect.min, galley, t.text);
        }
    }
}

/// Accessible label and queue position of what the pointer holds to place, if anything: for text
/// with the flow mode the modifier keys choose.
pub(super) fn loaded_cursor_status(app: &DesignApp, ctx: &egui::Context) -> Option<String> {
    use crate::i18n::tr;
    let lang = &app.ui.language;
    if let Some(text) = app.session.loaded_text() {
        let label = format!("{}, {}", tr(lang, "Loaded text"), tr(lang, held_mode(ctx).label()));
        return Some(match text.name {
            Some(name) => format!("{label}: {name} (1/{})", text.items),
            None => label,
        });
    }
    let loaded = app.session.loaded.as_ref()?;
    let remaining = app.session.loaded_queue.len().saturating_add(1);
    let name = app.session.active().map(|st| loaded.name(&st.doc)).unwrap_or("");
    let label = if name.is_empty() { tr(lang, "Image") } else { name };
    Some(format!("{}: {label} (1/{remaining})", tr(lang, "Loaded for placement")))
}

/// Announce the active place-cursor item (or cancellation when emptied) through the polite live region.
pub(crate) fn announce_loaded_cursor(app: &DesignApp) {
    let Some(ctx) = &app.egui_ctx else { return };
    let message = loaded_cursor_status(app, ctx).unwrap_or_else(|| crate::i18n::tr(&app.ui.language, "Placement cancelled").to_string());
    announce(ctx, message, Politeness::Polite);
}

/// The status line's hint while text is loaded: the flow mode and what the keys do.
fn flow_hint(lang: &str, mode: FlowMode) -> String {
    let keys = if cfg!(target_os = "macos") {
        "Click or drag to place text. Option: place one frame and reload. Shift: add pages. Shift+Option: add frames, no pages."
    } else {
        "Click or drag to place text. Alt: place one frame and reload. Shift: add pages. Shift+Alt: add frames, no pages."
    };
    format!("{}. {}", crate::i18n::tr(lang, mode.label()), crate::i18n::tr(lang, keys))
}

/// While text is loaded, the status line says how to place it, and the live region says the flow
/// mode when the text is loaded and each time the modifier keys change it. What the last click
/// placed stays on the status line until a mode key goes down.
pub(super) fn flow_mode_notice(app: &mut DesignApp, ctx: &egui::Context) {
    if !super::input::keyboard_pane(app) {
        return;
    }
    let id = egui::Id::unique("loaded_text_mode");
    let now = app.session.loaded_text().map(|_| held_mode(ctx));
    let before = ctx.data(|d| d.get_temp::<Option<FlowMode>>(id)).flatten();
    if now == before {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(id, now));
    // The status bar of this frame is drawn already: without a frame more it would name the mode before.
    ctx.request_repaint();
    let lang = app.ui.language.clone();
    let hinting = app.ui.status.is_empty() || before.is_some_and(|m| app.ui.status == flow_hint(&lang, m));
    let Some(mode) = now else {
        if hinting {
            app.ui.status.clear();
        }
        return;
    };
    if before.is_none() || hinting || mode != FlowMode::Manual {
        app.status(flow_hint(&lang, mode));
    }
    let label = crate::i18n::tr(&lang, mode.label());
    let said = if before.is_none() { format!("{}, {label}", crate::i18n::tr(&lang, "Loaded text")) } else { label.to_owned() };
    announce(ctx, said, Politeness::Polite);
}

/// What a click or drag with loaded text placed, as sentences for the status line and the live region.
pub(crate) fn text_placed_message(lang: &str, frames: usize, pages: usize, left: usize, from_first_frame: bool) -> String {
    use crate::i18n::tr;
    let counted = |one: &'static str, many: &'static str, n: usize| {
        if n == 1 { tr(lang, one).to_owned() } else { tr(lang, many).replace("{n}", &n.to_string()) }
    };
    let mut said = Vec::new();
    if from_first_frame {
        said.push(tr(lang, "Placed from the first frame of the thread.").to_owned());
    }
    said.push(counted("Placed 1 frame.", "Placed {n} frames.", frames));
    said.push(counted("1 page added.", "{n} pages added.", pages));
    if left > 0 {
        said.push(counted("Text left over: 1 character did not fit.", "Text left over: {n} characters did not fit.", left));
    }
    said.join(" ")
}

/// `ui.inspect`'s `placeCursor`.
pub(crate) fn inspect_place_cursor(app: &DesignApp, ctx: &egui::Context) -> serde_json::Value {
    use serde_json::{Value, json};
    if let Some(text) = app.session.loaded_text() {
        let from = if text.name.is_some() { "file" } else { "port" };
        return json!({"kind": "text", "from": from, "name": text.name, "left": text.items, "flow": held_mode(ctx).name()});
    }
    let Some((item, st)) = app.session.loaded.as_ref().zip(app.session.active()) else { return Value::Null };
    json!({"kind": "image", "name": item.name(&st.doc), "left": app.session.loaded_queue.len().saturating_add(1)})
}

/// The count the loaded place cursor shows, as InDesign's "(6)": only when more than one item
/// is loaded.
pub(super) fn loaded_count_label(loaded: Option<usize>) -> Option<String> {
    loaded.filter(|n| *n > 1).map(|n| format!("({n})"))
}

#[cfg(test)]
mod tests {
    use crate::theme::{Brightness, Tokens};
    use serde_json::json;

    fn composite_over(fg: egui::Color32, bg: egui::Color32) -> egui::Color32 {
        let a = fg.a() as f32 / 255.0;
        let mix = |f: u8, b: u8| ((f as f32) * a + (b as f32) * (1.0 - a)).round().clamp(0.0, 255.0) as u8;
        egui::Color32::from_rgb(mix(fg.r(), bg.r()), mix(fg.g(), bg.g()), mix(fg.b(), bg.b()))
    }

    fn luminance(c: egui::Color32) -> f32 {
        let lin = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
    }

    fn contrast(a: egui::Color32, b: egui::Color32) -> f32 {
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    fn collect_texts(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
            egui::Shape::Vec(v) => {
                for s in v {
                    collect_texts(s, out);
                }
            }
            _ => {}
        }
    }

    /// The loaded cursor counts the items as InDesign's "(6)", and shows no count for the last
    /// one or with nothing loaded.
    #[test]
    fn the_loaded_cursor_counts_several_images() {
        assert_eq!(super::loaded_count_label(Some(6)).as_deref(), Some("(6)"));
        assert_eq!(super::loaded_count_label(Some(1)), None);
        assert_eq!(super::loaded_count_label(None), None);
    }

    /// The loaded text preview card meets contrast targets across all UI brightness themes.
    #[test]
    fn loaded_text_preview_meets_contrast_in_every_brightness() {
        for b in Brightness::ALL {
            let t = Tokens::for_brightness(b);
            assert!(contrast(t.text, t.panel) >= 4.5, "{b:?}: text on panel");
            assert!(contrast(t.text_dim, t.panel) >= 3.0, "{b:?}: card border on panel");
            let badge_bg = composite_over(super::super::marks::MEASURE_BG, t.panel);
            assert!(contrast(super::super::marks::MEASURE_TEXT, badge_bg) >= 4.5, "{b:?}: badge ink on badge bg");
        }
    }

    /// Rendering the loaded text preview draws the preview snippet and the "(2)" count badge.
    #[test]
    fn loaded_text_preview_renders_snippet_and_count_badge() {
        let mut app = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({})).unwrap();
        let files = json!([
            {"base64": designcraft_engine::cmd::base64_encode(b"First paragraph snippet"), "name": "one.txt"},
            {"base64": designcraft_engine::cmd::base64_encode(b"Second story"), "name": "two.txt"}
        ]);
        app.run("place.load", json!({"files": files})).unwrap();
        let Some(designcraft_engine::LoadedPlace::Text(lt)) = app.session.loaded.clone() else {
            panic!("expected loaded text");
        };
        let t = Tokens::for_brightness(Brightness::MediumDark);
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            super::draw_loaded_text_preview(&app, ui.painter(), super::pos2(40.0, 40.0), &lt.preview, Default::default(), &t);
        });
        output.textures_delta.clear();
        let mut texts = Vec::new();
        for clipped in &output.shapes {
            collect_texts(&clipped.shape, &mut texts);
        }
        assert!(texts.iter().any(|s| s.contains("First paragraph snippet")), "{texts:?}");
        assert!(texts.iter().any(|s| s == "(2)"), "{texts:?}");
    }

    /// The badge is one plate, wider for the parentheses, whatever the mode: its sign stands on it in
    /// place of the lines of text, and each mode has a sign of its own.
    #[test]
    fn the_flow_modes_sign_stands_on_the_badge_in_place_of_the_lines() {
        use designcraft_tools::FlowMode;
        let plate = egui::Rect::from_min_size(egui::pos2(40.0, 40.0), egui::vec2(20.0, 16.0));
        let ctx = egui::Context::default();
        for (in_frame, vertical, right_to_left) in [(false, false, false), (true, false, true), (false, true, false)] {
            let look = designcraft_engine::LoadedTextLook { vertical, right_to_left, snaps: false };
            let mut signs = Vec::new();
            for mode in [FlowMode::Manual, FlowMode::Semi, FlowMode::Auto, FlowMode::Fixed] {
                let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                    super::draw_text_badge(ui.painter(), plate, super::TextBadge { in_frame, mode, look });
                });
                output.textures_delta.clear();
                let drawn = output.shapes.iter().map(|s| s.shape.visual_bounding_rect()).filter(|r| r.is_positive());
                let bounds = drawn.fold(egui::Rect::NOTHING, |all, r| all.union(r));
                let room = if in_frame { super::IN_FRAME_ROOM } else { 0.0 };
                let whole = egui::Rect::from_min_size(plate.min, plate.size() + egui::vec2(room, 0.0));
                assert!(whole.expand(0.1).contains_rect(bounds), "{mode:?}, {look:?}: {bounds:?} outside {whole:?}");
                signs.push(output.shapes.into_iter().map(|s| s.shape).collect::<Vec<_>>());
            }
            for (i, sign) in signs.iter().enumerate() {
                assert!(!signs[..i].contains(sign), "{look:?}: two modes look the same");
            }
        }
    }

    /// Cycling and skipping loaded text announce the current file and remaining count through the
    /// live region, and expose the active item on the canvas AccessKit node.
    #[test]
    fn place_cycle_and_skip_announce_loaded_text_and_update_canvas_label() {
        let mut app = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({})).unwrap();
        let files = json!([
            {"base64": designcraft_engine::cmd::base64_encode(b"Alpha"), "name": "alpha.txt"},
            {"base64": designcraft_engine::cmd::base64_encode(b"Beta"), "name": "beta.txt"}
        ]);
        app.run("place.load", json!({"files": files})).unwrap();

        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        app.egui_ctx = Some(ctx.clone());

        let run_canvas = |app: &mut crate::DesignApp, events: Vec<egui::Event>| {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| crate::canvas::show(app, ui));
                crate::canvas::take_key_focus(app, ui.ctx());
            });
            out.textures_delta.clear();
            let announcements = craft_ui::runtime::frame::take_output(&ctx).announcements;
            let labels: Vec<String> =
                out.platform_output.accesskit_update.into_iter().flat_map(|u| u.nodes).filter_map(|(_, n)| n.label().map(str::to_string)).collect();
            (announcements, labels)
        };

        // Initial pass exposes the loaded item on the canvas AccessKit node and focuses the canvas.
        let (announced, labels) = run_canvas(&mut app, vec![]);
        assert!(labels.iter().any(|l| l.contains("alpha.txt") && l.contains("1/2")), "{labels:?}");
        assert!(announced.iter().any(|a| a.contains("Manual")), "{announced:?}");

        // The keys held choose the flow mode, which the live region, the label and the status line name.
        ctx.input_mut(|i| i.modifiers.shift = true);
        super::flow_mode_notice(&mut app, &ctx);
        let announced = craft_ui::runtime::frame::take_output(&ctx).announcements;
        assert_eq!(announced, ["Autoflow"]);
        assert!(super::loaded_cursor_status(&app, &ctx).unwrap().contains("Autoflow") && app.ui.status.starts_with("Autoflow"));
        ctx.input_mut(|i| i.modifiers.shift = false);

        // ArrowRight cycles to beta.txt and announces it via the live region.
        let (announced, labels) = run_canvas(
            &mut app,
            vec![egui::Event::Key { key: egui::Key::ArrowRight, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
        );
        assert!(announced.iter().any(|a| a.contains("beta.txt") && a.contains("1/2")), "{announced:?}");
        assert!(labels.iter().any(|l| l.contains("beta.txt") && l.contains("1/2")), "{labels:?}");

        // Escape skips beta.txt, advancing to alpha.txt (1/1), and announces it.
        let (announced, labels) = run_canvas(
            &mut app,
            vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
        );
        assert!(announced.iter().any(|a| a.contains("alpha.txt") && a.contains("1/1")), "{announced:?}");
        assert!(labels.iter().any(|l| l.contains("alpha.txt") && l.contains("1/1")), "{labels:?}");

        // Direct command place.skip on the last item announces cancellation.
        app.run("place.skip", json!({})).unwrap();
        let announced = craft_ui::runtime::frame::take_output(&ctx).announcements;
        assert!(announced.iter().any(|a| a == "Placement cancelled"), "{announced:?}");
    }

    /// Tab steps to a place on the page, where it otherwise hides the panels, and Enter puts the
    /// text there as the keys held say. Escape ends it, so the keyboard is free again.
    #[test]
    fn loaded_text_is_placed_from_the_keyboard() {
        use egui::{Key, Modifiers};
        let mut app = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({"pages": 1, "columns": 2})).unwrap();
        let text = designcraft_engine::cmd::base64_encode("Words for a frame. ".repeat(800).as_bytes());
        app.run("place.load", json!({"files": [{"base64": text, "name": "a.txt"}, {"base64": text, "name": "b.txt"}]})).unwrap();
        let ctx = egui::Context::default();
        app.egui_ctx = Some(ctx.clone());
        let press = |app: &mut crate::DesignApp, key: Option<Key>, modifiers: Modifiers| {
            // With its release: egui counts a second press of a key still down as a repeat.
            let event = |key| [true, false].map(|pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0))),
                events: [egui::Event::ModifiersChanged(modifiers)].into_iter().chain(key.into_iter().flat_map(event)).collect(),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                crate::menus::shortcuts(app, ui.ctx());
                egui::CentralPanel::default().show(ui, |ui| crate::canvas::show(app, ui));
                crate::canvas::take_key_focus(app, ui.ctx());
            });
            out.textures_delta.clear();
        };
        press(&mut app, None, Modifiers::NONE);
        press(&mut app, Some(Key::Tab), Modifiers::NONE);
        let first = app.ui.status.clone();
        press(&mut app, Some(Key::Tab), Modifiers::NONE);
        assert_ne!(app.ui.status, first, "the status line names the place");
        assert_eq!(app.ui.hidden_panels, 0);

        press(&mut app, Some(Key::Enter), Modifiers::ALT);
        let st = app.session.active().unwrap();
        let columns = st.doc.page(0).unwrap().column_rects();
        let frame = st.doc.item(st.selection.items[0]).unwrap().bounds();
        assert!(frame.x0 >= columns[1].x0 - 1.0 && frame.x1 <= columns[1].x1 + 1.0, "in the second column: {frame:?}");
        assert_eq!(app.session.loaded_text().unwrap().items, 2, "Alt loads the rest again");

        press(&mut app, Some(Key::Escape), Modifiers::NONE);
        assert_eq!(app.session.loaded_text().unwrap().name.as_deref(), Some("b.txt"), "one item at a time");
        press(&mut app, Some(Key::Escape), Modifiers::NONE);
        assert!(app.session.loaded_text().is_none());
        press(&mut app, Some(Key::Tab), Modifiers::NONE);
        assert_ne!(app.ui.hidden_panels, 0);
    }
}
