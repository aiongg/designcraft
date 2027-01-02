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
        // What stands between the label and the field is part of the control: a measure's step arrows, a color's well, an
        // angle's dial, the
        // menu of a row's two controls.
        let control = nodes
            .iter()
            .filter(|(role, _, at)| {
                matches!(role, Role::Button | Role::ComboBox | Role::ColorWell | Role::Slider)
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
        // A sentence that says what follows it keeps its colon; a label has none.
        let sentence = text.text.contains(". ");
        // The framework draws the colon of the Color Picker's one-letter channels.
        let channel = text.text.chars().count() == 2;
        if !channel && text.text.ends_with([':', '：']) && !sentence {
            out.push(format!("{:?} ends in a colon", text.text));
        }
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

/// What breaks a rule of the button row in the dialog `h` shows, and whether it has Preview. Every button is inside the
/// window, and Preview stands on their line at the start, before the first of them.
fn button_row_faults(h: &Harness<'_, DesignApp>, lang: &str) -> (Vec<String>, bool) {
    let Some(d) = h.state().ui.dialog.as_ref() else { return (vec!["the dialog closed".to_owned()], false) };
    let tr = |key: &str| crate::i18n::tr(lang, key).trim().to_owned();
    let (ok, cancel) = super::footer_labels(d);
    let mut names = vec![tr(ok)];
    if super::has_cancel(d) {
        names.push(tr(cancel));
    }
    let extra = framework::form(d.id.as_str()).map_or(&[][..], |form| form.extra);
    names.extend(extra.iter().map(|(label, _)| tr(label)));
    let window = Rect::from_min_size(egui::Pos2::ZERO, h.ctx.content_rect().size());
    let (mut out, nodes) = (Vec::new(), nodes(h));
    let mut buttons = Vec::new();
    for name in names {
        // The button row is the last thing a dialog shows: a button of the same name in the form comes before it.
        match nodes.iter().rfind(|(role, text, _)| *role == Role::Button && *text == name) {
            Some((_, _, rect)) => buttons.push((name, *rect)),
            None => out.push(format!("there is no button {name:?}")),
        }
    }
    for (name, rect) in &buttons {
        if !window.expand(SLACK).contains_rect(*rect) {
            out.push(format!("the button {name:?} lies outside the window: {rect:?}"));
        }
    }
    let preview = nodes.iter().find(|(role, text, _)| *role == Role::CheckBox && *text == tr("Preview")).map(|(_, _, rect)| *rect);
    if let Some(preview) = preview {
        for (name, rect) in &buttons {
            let before = if crate::i18n::is_rtl(lang) { preview.min.x >= rect.max.x } else { preview.max.x <= rect.min.x };
            if !before || !rect.y_range().contains(preview.center().y) {
                out.push(format!("Preview at {preview:?} is not before the button {name:?} at {rect:?}"));
            }
        }
    }
    (out, preview.is_some())
}

/// The dialogs with pages: the draft's key for the page shown, and the pages.
const PAGES: &[(&str, &str, &[&str])] = &[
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
    ("paragraphLocal", "section", &["border", "shading"]),
    ("footnoteOptions", "tab", &["numbering", "layout"]),
    ("findChange", "mode", &["text", "glyph", "object"]),
    ("effects", "page", &["transparency", "dropShadow", "bevel", "gradientFeather"]),
    ("ruby", "section", &["cjk.rubyPlacement", "cjk.rubyFont", "cjk.rubyLonger", "cjk.rubyColor"]),
    ("package", "page", &["summary", "fonts", "links"]),
];

/// Every dialog with a form, each page of it on its own: the id and the draft it opens with.
fn dialogs() -> Vec<(&'static str, Value)> {
    let mut out = Vec::new();
    for (id, _) in framework::FORMS {
        match PAGES.iter().find(|(paged, _, _)| paged == id) {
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
    let (mut with_fields, mut with_preview) = (0, 0);
    for (id, draft) in dialogs() {
        h.state_mut().ui.dialog = Some(Dialog::new(id, draft.clone()));
        steps(&mut h, 4);
        with_fields += usize::from(fields(&h, crate::i18n::is_rtl(lang)).len() > 1);
        let mut found = faults(&h, crate::i18n::is_rtl(lang));
        // Preferences and Numbering & Section Options have buttons of their own.
        if framework::form(id).is_some() {
            let (buttons, preview) = button_row_faults(&h, lang);
            found.extend(buttons);
            with_preview += usize::from(preview);
        }
        out.extend(found.into_iter().map(|fault| format!("{lang} {id} {draft}: {fault}")));
        h.state_mut().ui.dialog = None;
        steps(&mut h, 2);
    }
    assert!(with_fields > 20, "the fields of the dialogs are found: {with_fields} dialogs have a column");
    assert!(with_preview > 8, "the dialogs with Preview are found: {with_preview}");
    out
}

#[test]
fn the_fields_of_every_dialog_start_on_one_line_and_no_label_is_cut() {
    let faults = all_faults("en", vec2(1400.0, 1000.0));
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// German has the long labels and Arabic runs from the right; both in the smallest window, and German also in what UI Size
/// 150% leaves of it.
#[test]
fn the_form_look_holds_for_long_labels_and_right_to_left_in_the_smallest_window() {
    let cases = [("de", SMALLEST), ("ar", SMALLEST), ("de", (SMALLEST / 1.5).floor())];
    let faults: Vec<String> = cases.into_iter().flat_map(|(lang, size)| all_faults(lang, size)).collect();
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// Every dialog with pages, opened on its first page and taken to each of the others and back, with what `check` finds on
/// each: the dialog's id, the page, whether the dialog has shown them all, and the harness.
fn each_page(size: egui::Vec2, mut check: impl FnMut(&str, &str, bool, &Harness<'_, DesignApp>) -> Option<String>) -> Vec<String> {
    let mut h = harness_sized(app(3, true), size);
    h.ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
    let mut out = Vec::new();
    for (id, key, pages) in PAGES {
        h.state_mut().ui.dialog = Some(Dialog::new(id, json!({*key: pages[0], "name": "[Basic Paragraph]"})));
        for round in 0..2 {
            for page in *pages {
                h.state_mut().ui.dialog.as_mut().expect("the dialog is open").fields.insert((*key).to_owned(), json!(page));
                steps(&mut h, 6);
                out.extend(check(id, page, round > 0, &h).map(|fault| format!("{id} {page}: {fault}")));
            }
        }
        h.state_mut().ui.dialog = None;
        steps(&mut h, 2);
    }
    out
}

/// A dialog grows to its largest page and then keeps that size: no page makes it smaller, and once it has shown all of them
/// nothing moves any more.
#[test]
fn a_dialog_keeps_one_size_over_its_pages() {
    for size in [vec2(1400.0, 1000.0), SMALLEST] {
        let mut before: Option<(String, egui::Vec2)> = None;
        let faults = each_page(size, |id, _, shown_all, h| {
            let (_, _, rect) = nodes(h).into_iter().find(|(role, _, _)| matches!(role, Role::Dialog | Role::AlertDialog))?;
            let held = before.replace((id.to_owned(), rect.size())).filter(|(last, _)| last == id)?.1;
            let (wider, higher) = (rect.width() - held.x, rect.height() - held.y);
            let moved = if shown_all { wider.abs() > SLACK || higher.abs() > SLACK } else { wider < -SLACK || higher < -SLACK };
            moved.then(|| format!("the dialog goes from {held:?} to {:?}", rect.size()))
        });
        assert!(faults.is_empty(), "{size:?}\n{}", faults.join("\n"));
    }
}

/// The page beside a list of pages has its name at the top, once.
#[test]
fn a_page_beside_a_list_of_pages_is_titled_with_its_name() {
    let mut titled = 0;
    let faults = each_page(vec2(1400.0, 1000.0), |_, _, _, h| {
        // The row of the list that is selected; a dialog with tabs at the top has none.
        let (name, row) = h.root().children_recursive().find_map(|node| {
            let node = node.accesskit_node();
            let at = node
                .bounding_box()
                .filter(|_| node.is_selected() == Some(true) && matches!(node.role(), Role::ListItem | Role::ListBoxOption | Role::Row))?;
            Some((node.label()?, Rect::from_min_max(egui::pos2(at.x0 as f32, at.y0 as f32), egui::pos2(at.x1 as f32, at.y1 as f32))))
        })?;
        titled += 1;
        let titles = painted(h).into_iter().filter(|text| text.text == name && text.rect.min.x > row.max.x).count();
        (titles != 1).then(|| format!("{name:?} is shown {titles} times beside the list"))
    });
    assert!(faults.is_empty(), "{}", faults.join("\n"));
    assert!(titled > 50, "the lists of pages are found: {titled}");
}

/// Two columns of fields stand side by side where the page has the room, and one below the other, in the page's label
/// column, where it has not.
#[test]
fn the_columns_of_paragraph_border_stand_one_below_the_other_in_a_narrow_page() {
    let weights = |size: egui::Vec2| {
        let mut start = app(3, true);
        start.ui.language = "de".to_owned();
        let mut h = harness_sized(start, size);
        h.state_mut().ui.dialog = Some(Dialog::new("paragraphStyleOptions", json!({"section": "border", "new": true})));
        steps(&mut h, 6);
        let fields = nodes(&h);
        let of = |key: &str| {
            let name = crate::i18n::tr("de", key);
            fields.iter().find(|(role, text, _)| *role == Role::SpinButton && text == name).map(|(_, _, rect)| *rect).expect("the field is shown")
        };
        (of("Top:"), of("Left:"))
    };
    let (top, left) = weights(vec2(1400.0, 1000.0));
    assert!(left.min.x > top.max.x && (left.min.y - top.min.y).abs() <= SLACK, "side by side: {top:?} {left:?}");
    let (top, left) = weights((SMALLEST / 1.5).floor());
    assert!(left.min.y > top.max.y && (left.min.x - top.min.x).abs() <= SLACK, "one below the other: {top:?} {left:?}");
}
