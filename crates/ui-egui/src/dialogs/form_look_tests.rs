//! The layout rules of `form_look`, over every dialog with a form and every page of the dialogs with pages.

use super::table_layout_kit::{app, harness_sized, steps};
use super::{Dialog, framework};
use crate::DesignApp;
use egui::{Rect, accesskit::Role, vec2};
use egui_kittest::{Harness, kittest::NodeT};
use serde_json::{Value, json};

/// The smallest window the app opens (`window::MIN_SIZE`).
const SMALLEST: egui::Vec2 = vec2(900.0, 560.0);

/// A point of slack: positions round to pixels.
const SLACK: f32 = 1.0;

/// A labelled control: its name, where its label is painted, and where the control starts and ends.
#[derive(Debug)]
struct Field {
    name: String,
    label: Rect,
    control: Rect,
}

/// A text as the dialog painted it: the text, where, the part of the window it may show in, and whether it was cut.
struct Painted {
    text: String,
    rect: Rect,
    clip: Rect,
    cut: bool,
}

fn painted(h: &Harness<'_, DesignApp>) -> Vec<Painted> {
    fn walk(shape: &egui::Shape, clip: Rect, out: &mut Vec<Painted>) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| walk(shape, clip, out)),
            egui::Shape::Text(text) => {
                let rect = text.galley.rect.translate(text.pos.to_vec2());
                if rect.is_finite() {
                    out.push(Painted { text: text.galley.text().to_owned(), rect, clip, cut: text.galley.elided });
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    h.output().shapes.iter().for_each(|clipped| walk(&clipped.shape, clipped.clip_rect, &mut out));
    out
}

/// The role, the name and the place of every node that has one, in points (the harness draws one pixel to the point).
fn nodes(h: &Harness<'_, DesignApp>) -> Vec<(Role, String, Rect)> {
    h.root()
        .children_recursive()
        .filter_map(|node| {
            let node = node.accesskit_node();
            let at = node.bounding_box()?;
            let rect = Rect::from_min_max(egui::pos2(at.x0 as f32, at.y0 as f32), egui::pos2(at.x1 as f32, at.y1 as f32));
            rect.is_positive().then(|| (node.role(), node.label().unwrap_or_default(), rect))
        })
        .collect()
}

/// The dialog's fields whose label stands beside them, in the reading direction.
fn fields(h: &Harness<'_, DesignApp>, rtl: bool) -> Vec<Field> {
    let texts = painted(h);
    let nodes = nodes(h);
    let bare = |text: &str| text.trim().trim_end_matches([':', '：']).trim().to_owned();
    let mut out = Vec::new();
    for (role, name, rect) in &nodes {
        if !matches!(role, Role::TextInput | Role::SpinButton | Role::ComboBox) || name.is_empty() {
            continue;
        }
        let before = |label: &Rect| if rtl { label.min.x >= rect.max.x - SLACK } else { label.max.x <= rect.min.x + SLACK };
        let label = texts
            .iter()
            .filter(|text| bare(&text.text) == bare(name) && text.rect.y_range().intersects(rect.y_range()) && before(&text.rect))
            .min_by(|a, b| (a.rect.center().x - rect.center().x).abs().total_cmp(&(b.rect.center().x - rect.center().x).abs()));
        let Some(label) = label else { continue };
        // A field behind a check box or a radio button follows that text, not the label column.
        if nodes.iter().any(|(role, text, at)| {
            matches!(role, Role::CheckBox | Role::RadioButton) && bare(text) == bare(name) && at.y_range().intersects(rect.y_range())
        }) {
            continue;
        }
        // What stands between the label and the field is part of the control: a measure's step arrows, a color's well, the
        // menu of a row's two controls.
        let control = nodes
            .iter()
            .filter(|(role, _, at)| {
                matches!(role, Role::Button | Role::ComboBox | Role::ColorWell)
                    && at.y_range().intersects(rect.shrink(SLACK).y_range())
                    && if rtl {
                        at.min.x >= rect.max.x - SLACK && at.max.x <= label.rect.min.x
                    } else {
                        at.max.x <= rect.min.x + SLACK && at.min.x >= label.rect.max.x
                    }
            })
            .fold(*rect, |control, (_, _, at)| control.union(*at));
        out.push(Field { name: name.clone(), label: label.rect, control });
    }
    out
}

/// What breaks a rule of the form look in the dialog `h` shows.
fn faults(h: &Harness<'_, DesignApp>, rtl: bool) -> Vec<String> {
    let mut out = Vec::new();
    let window = Rect::from_min_size(egui::Pos2::ZERO, h.ctx.content_rect().size());
    let start = |rect: &Rect| if rtl { -rect.max.x } else { rect.min.x };
    let fields = fields(h, rtl);
    for (at, field) in fields.iter().enumerate() {
        // Labels that start on one line are one column.
        if let Some(first) = fields[..at].iter().find(|other| (start(&other.label) - start(&field.label)).abs() <= SLACK)
            && (start(&first.control) - start(&field.control)).abs() > SLACK
        {
            out.push(format!(
                "the field {:?} starts at {}, {:?} of the same column at {}",
                field.name,
                start(&field.control),
                first.name,
                start(&first.control)
            ));
        }
        if field.label.intersects(field.control.shrink(SLACK)) {
            out.push(format!("the label {:?} lies over its field", field.name));
        }
    }
    for text in painted(h) {
        let is_label = fields.iter().any(|field| field.label == text.rect);
        // A right-aligned text is moved to the next pixel, past a clip as wide as it is: a point at either end is no cut.
        let shown = text.rect.x_range().intersection(text.clip.x_range()).span();
        if is_label && (text.cut || shown < text.rect.width() - 2.0 * SLACK) {
            out.push(format!("the label {:?} is cut off", text.text));
        }
    }
    for (role, name, rect) in nodes(h) {
        let outside = if matches!(role, Role::Dialog | Role::AlertDialog) {
            !window.expand(SLACK).contains_rect(rect)
        } else {
            rect.min.x < window.min.x - SLACK || rect.max.x > window.max.x + SLACK
        };
        if outside {
            out.push(format!("{role:?} {name:?} lies outside the window: {rect:?}"));
        }
    }
    out
}

/// Every dialog with a form, each page of it on its own: the id and the draft it opens with.
fn dialogs() -> Vec<(&'static str, Value)> {
    let pages: &[(&str, &str, &[&str])] = &[
        ("cellOptions", "tab", &["text", "graphics", "strokesFills", "rowsColumns", "diagonalLines"]),
        ("textFrameOptions", "section", &["general", "rules", "baseline", "autosize"]),
        ("tableOptions", "section", &["setup", "rowStrokes", "columnStrokes", "fills", "headers", "caption"]),
        (
            "paragraphStyleOptions",
            "section",
            &[
                "general",
                "chars",
                "advanced",
                "indents",
                "tabs",
                "rules",
                "border",
                "shading",
                "keep",
                "hyph",
                "justify",
                "span",
                "nested",
                "grep",
                "bullets",
                "color",
                "openType",
                "underline",
                "strikethrough",
                "export",
            ],
        ),
        ("characterStyleOptions", "section", &["general", "chars", "advanced", "color", "openType", "underline", "strikethrough"]),
    ];
    let mut out = Vec::new();
    for (id, _) in framework::FORMS {
        match pages.iter().find(|(paged, _, _)| paged == id) {
            Some((_, key, pages)) => out.extend(pages.iter().map(|page| (*id, json!({*key: *page, "new": true})))),
            None => out.push((*id, json!({}))),
        }
    }
    out.push(("numberingSection", json!({"page": 2, "startSection": true})));
    for section in super::preferences::SECTIONS {
        out.push(("preferences", json!({"section": section.id})));
    }
    out
}

/// The faults of every dialog in the interface language `lang`, in a window of `size`.
fn all_faults(lang: &str, size: egui::Vec2) -> Vec<String> {
    let mut start = app(3, true);
    start.ui.language = lang.to_owned();
    let mut h = harness_sized(start, size);
    // The rules are about places, not glyphs: a machine without a font for a script measures its boxes.
    h.ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
    let mut out = Vec::new();
    let mut with_fields = 0;
    for (id, draft) in dialogs() {
        h.state_mut().ui.dialog = Some(Dialog::new(id, draft.clone()));
        steps(&mut h, 4);
        with_fields += usize::from(fields(&h, crate::i18n::is_rtl(lang)).len() > 1);
        out.extend(faults(&h, crate::i18n::is_rtl(lang)).into_iter().map(|fault| format!("{lang} {id} {draft}: {fault}")));
        h.state_mut().ui.dialog = None;
        steps(&mut h, 2);
    }
    assert!(with_fields > 20, "the fields of the dialogs are found: {with_fields} dialogs have a column");
    out
}

#[test]
fn the_fields_of_every_dialog_start_on_one_line_and_no_label_is_cut() {
    let faults = all_faults("en", vec2(1400.0, 1000.0));
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// German has the long labels and Arabic runs from the right; both in the smallest window.
#[test]
fn the_form_look_holds_for_long_labels_and_right_to_left_in_the_smallest_window() {
    let faults: Vec<String> = ["de", "ar"].into_iter().flat_map(|lang| all_faults(lang, SMALLEST)).collect();
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}
