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

/// The role, the name and the place of every node that has one, in points (the harness draws one pixel to the point). Of a
/// dialog over another only those of the one on top.
fn nodes(h: &Harness<'_, DesignApp>) -> Vec<(Role, String, Rect)> {
    let root = h.root();
    let top = root.children_recursive().filter(|node| matches!(node.accesskit_node().role(), Role::Dialog | Role::AlertDialog)).last();
    top.into_iter()
        .chain(top.unwrap_or(root).children_recursive())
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
        let channel = text.text.chars().count() <= 2;
        if !channel && text.text.ends_with([':', '：']) && !sentence {
            out.push(format!("{:?} ends in a colon", text.text));
        }
        if is_label && (text.cut || shown < text.rect.width() - 2.0 * SLACK) {
            out.push(format!("the label {:?} is cut off", text.text));
        }
    }
    for (role, name, rect) in nodes(h) {
        if matches!(role, Role::Dialog | Role::AlertDialog) && !window.expand(SLACK).contains_rect(rect) {
            out.push(format!("{role:?} {name:?} lies outside the window: {rect:?}"));
        }
    }
    out.extend(beyond_the_edge(h));
    out
}

/// What lies beyond the edge of the page, or of the dialog's body, that holds it, at either side: of everything laid out, in
/// view or scrolled out of it. Accessibility nodes can't tell: theirs are cut to the part in view.
fn beyond_the_edge(h: &Harness<'_, DesignApp>) -> Vec<String> {
    let places: std::collections::HashMap<egui::Id, Rect> = framework::PLACES.with_borrow(|places| places.iter().copied().collect());
    let names: std::collections::HashMap<u64, String> = h
        .root()
        .children_recursive()
        // A dialog's own frame and handles, and the mark of a color field, which stands on its edge, have no role.
        .filter(|node| !matches!(node.accesskit_node().role(), Role::Dialog | Role::AlertDialog | Role::Unknown | Role::GenericContainer))
        .map(|node| (node.accesskit_node().locate().0.0, format!("{:?} {:?}", node.accesskit_node().role(), node.accesskit_node().label())))
        .collect();
    // A dialog with a window of its own, outside the framework of the forms, tells no places: its body is its padded inside.
    let padding = framework::dialog_padding(&h.ctx) / 2.0;
    let dialog = nodes(h).into_iter().find(|(role, _, _)| matches!(role, Role::Dialog | Role::AlertDialog)).map(|(_, _, rect)| rect);
    let inside = dialog.filter(|_| places.is_empty()).map_or(egui::Rangef::EVERYTHING, |rect| rect.shrink(padding).x_range());
    h.ctx.viewport(|viewport| {
        let widgets = &viewport.prev_pass.widgets;
        let mut out = Vec::new();
        for widget in widgets.layers().filter(|(layer, _)| layer.order != egui::Order::Background).flat_map(|(_, widgets)| widgets) {
            let mut above = widget.parent_id;
            let place = loop {
                if let Some(place) = places.get(&above) {
                    break place.x_range();
                }
                match widgets.get(above) {
                    Some(parent) if parent.parent_id != above => above = parent.parent_id,
                    _ => break inside,
                }
            };
            let at = widget.rect.x_range();
            let Some(name) = names.get(&widget.id.value()) else { continue };
            if widget.visible && widget.rect.is_positive() && (at.min < place.min - SLACK || at.max > place.max + SLACK) {
                out.push(format!("{name} at {at:?}, y {} lies beyond the edge of its page, {place:?}", widget.rect.min.y));
            }
        }
        out
    })
}

/// What breaks a rule of the button row in the dialog `h` shows, and whether it has Preview. Every button is inside the
/// window, they stand on one line under everything else, and Preview is on that line at the start, before the first of them.
fn button_row_faults(h: &Harness<'_, DesignApp>, lang: &str) -> (Vec<String>, bool) {
    let Some(d) = h.state().ui.dialog.as_ref() else { return (vec!["the dialog closed".to_owned()], false) };
    let tr = |key: &str| crate::i18n::tr(lang, key).trim().to_owned();
    let (ok, cancel) = super::footer_labels(d);
    let mut names = vec![ok];
    if super::has_cancel(d) {
        names.push(cancel);
    }
    let extra = framework::form(d.id.as_str()).map_or(&[][..], |form| form.extra);
    names.extend(extra.iter().map(|(label, _)| *label));
    let window = Rect::from_min_size(egui::Pos2::ZERO, h.ctx.content_rect().size());
    let (mut out, nodes) = (Vec::new(), nodes(h));
    let mut buttons = Vec::new();
    for key in names {
        let name = tr(key);
        // The button row is the last thing a dialog shows: a button of the same name in the form comes before it. A name
        // without a translation shows in English.
        match nodes.iter().rfind(|(role, text, _)| *role == Role::Button && (*text == name || text == key.trim())) {
            Some((_, _, rect)) => buttons.push((name, *rect)),
            None => {
                let shown: Vec<_> = nodes.iter().filter(|(role, _, _)| *role == Role::Button).map(|(_, name, _)| name).collect();
                out.push(format!("there is no button {name:?} among {shown:?}"));
            }
        }
    }
    for (name, rect) in &buttons {
        if !window.expand(SLACK).contains_rect(*rect) {
            out.push(format!("the button {name:?} lies outside the window: {rect:?}"));
        }
    }
    if let Some((first, row)) = buttons.first() {
        out.extend(
            buttons
                .iter()
                .filter(|(_, rect)| (rect.center().y - row.center().y).abs() > SLACK)
                .map(|(name, _)| format!("{name:?} is not on the line of {first:?}")),
        );
        let under = painted(h).into_iter().filter(|text| {
            let seen = text.rect.intersect(text.clip);
            seen.is_positive() && seen.center().y > row.max.y
        });
        out.extend(under.map(|text| format!("{:?} is under the button {first:?}", text.text)));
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

const EFFECTS: [&str; 9] =
    ["dropShadow", "innerShadow", "outerGlow", "innerGlow", "bevel", "satin", "feather", "directionalFeather", "gradientFeather"];

/// A dialog with pages: its id, the draft's key for the page shown, its pages, and the rest of the draft.
struct Paged {
    id: &'static str,
    key: &'static str,
    pages: Vec<&'static str>,
    draft: Value,
}

impl Paged {
    fn new(id: &'static str, key: &'static str, pages: &[&'static str]) -> Self {
        Paged { id, key, pages: pages.to_vec(), draft: json!({"new": true, "name": "[Basic Paragraph]"}) }
    }

    /// A dialog over Find/Change, whose draft is under `edit` in the draft of Find/Change.
    fn over_find(mode: &str, edit: &'static str, pages: &[&'static str]) -> Self {
        let mut draft = json!({"mode": mode});
        draft[edit] = json!({"for": "find"});
        Paged { id: "findChange", key: edit, pages: pages.to_vec(), draft }
    }

    /// Shows `page` in the draft `fields`, as a script does.
    fn turn(&self, fields: &mut serde_json::Map<String, Value>, page: &str) {
        match fields.get_mut(self.key) {
            Some(Value::Object(over)) => over.insert("section".to_owned(), json!(page)),
            _ => fields.insert(self.key.to_owned(), json!(page)),
        };
    }

    /// The draft the dialog opens with, on `page`.
    fn on(&self, page: &str) -> Value {
        let mut draft = self.draft.clone();
        self.turn(draft.as_object_mut().expect("a draft"), page);
        draft
    }
}

fn paged() -> Vec<Paged> {
    vec![
        Paged::new("cellOptions", "tab", &["text", "graphics", "strokesFills", "rowsColumns", "diagonalLines"]),
        Paged::new("textFrameOptions", "section", &["general", "rules", "baseline", "autosize"]),
        Paged::new("tableOptions", "section", &["setup", "rowStrokes", "columnStrokes", "fills", "headers", "caption"]),
        Paged::new(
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
                "cjk.kenten",
                "cjk.composition",
            ],
        ),
        Paged::new("characterStyleOptions", "section", &["general", "chars", "advanced", "color", "openType", "underline", "strikethrough"]),
        Paged::new("paragraphLocal", "section", &["border", "shading"]),
        // Custom marks make the larger page.
        Paged { draft: json!({"style": super::CUSTOM_MARKS}), ..Paged::new("footnoteOptions", "tab", &["numbering", "layout"]) },
        Paged::new("findChange", "mode", &["text", "grep", "glyph", "object"]),
        Paged::over_find("text", super::FORMAT_EDIT, &["style", "chars", "advanced", "color", "openType", "underline", "strikethrough"]),
        Paged::over_find(
            "object",
            super::object_format::EDIT,
            &[
                "fill",
                "stroke",
                "strokeOptions",
                "corners",
                "wrap",
                "transparency",
                "dropShadow",
                "bevel",
                "basicFeather",
                "gradientFeather",
                "general",
            ],
        ),
        Paged::new("effects", "page", &[&["transparency"], &EFFECTS[..]].concat()),
        Paged::new(
            crate::object_style_dialog::ID,
            "page",
            &[&["general", "fill", "stroke", "corners", "paragraph", "textFrame"], &EFFECTS[..]].concat(),
        ),
        Paged::new("ruby", "section", &["cjk.rubyPlacement", "cjk.rubyFont", "cjk.rubyLonger", "cjk.rubyColor"]),
        Paged::new("package", "page", &["summary", "fonts", "links", "inks"]),
    ]
}

/// Every dialog with a form, each page of it on its own: the id and the draft it opens with.
fn dialogs() -> Vec<(&'static str, Value)> {
    let mut out = Vec::new();
    let paged = paged();
    for dialog in &paged {
        out.extend(dialog.pages.iter().map(|page| (dialog.id, dialog.on(page))));
    }
    out.extend(framework::FORMS.iter().filter(|(id, _)| paged.iter().all(|dialog| dialog.id != *id)).map(|(id, _)| (*id, json!({}))));
    out.push(("numberingSection", json!({"page": 2, "startSection": true})));
    for section in super::preferences::SECTIONS {
        out.push(("preferences", json!({"section": section.id})));
    }
    out.extend(super::print_dialog::PRINT_SECTIONS.iter().map(|section| (super::print_dialog::ID, json!({"section": section.id}))));
    out.extend([crate::export_batch_dialog::ID, crate::ink_manager::ID].map(|id| (id, json!({}))));
    out.extend(filled());
    out
}

/// A name as long as users give, for the styles whose names the menus of the dialogs hold.
const LONG_NAME: &str = "Chapter opening, first paragraph after a picture";

/// The pages whose rows come from what the draft holds: those of a list with entries in it, and of an option turned on.
fn filled() -> Vec<(&'static str, Value)> {
    let settings = json!([{"key": "size", "value": 30}, {"key": "leading", "value": 14}]);
    let style = |section: &str, more: Value| {
        let mut draft = json!({"section": section, "new": true, "name": "Body"});
        draft.as_object_mut().expect("a draft").extend(more.as_object().expect("fields").clone());
        ("paragraphStyleOptions", draft)
    };
    let nested = json!({"style": LONG_NAME, "through": true, "count": 1, "until": {"kind": "chars", "chars": ":"}});
    let mut out = vec![
        style("nested", json!({"p.nestedStyles": [nested], "p.nestedLineStyles": [{"style": LONG_NAME, "lines": 2}]})),
        style("grep", json!({"p.grepStyles": [{"style": LONG_NAME, "pattern": "\\d+"}]})),
        style("bullets", json!({"p.listType": "bullets", "p.listTab": 18.0, "bulletGlyphs": true})),
        style("bullets", json!({"p.listType": "numbers", "p.listTab": 18.0, "p.listLevel": 3})),
        style("rules", json!({"p.ruleAbove.on": true})),
        style("border", json!({"p.borderOn": true})),
        style("cjk.kentenColor", json!({})),
        style("cjk.grid", json!({})),
        (
            super::TOC,
            json!({"included": [{"style": LONG_NAME, "level": 1, "pageNumber": "after", "separator": "^t", "sort": false}], "selected": 0, "moreOptions": true, "styles": ["Body", LONG_NAME], "charStyles": [LONG_NAME]}),
        ),
        (
            "loadStyles",
            json!({
                "path": "/home/someone/Documents/book.designcraft",
                "paragraph": [{"name": LONG_NAME, "on": true, "conflict": true, "incoming": settings, "existing": settings}],
                "conflicts": "redefine",
                "focus": {"kind": "paragraph", "at": 0},
            }),
        ),
        (super::trap_assign_form::ID, json!({"pages": "range"})),
        ("footnoteOptions", json!({"tab": "numbering"})),
    ];
    let sizes = json!({"document": {"pageSize": {"on": true, "sizes": [{"width": 595.276, "height": 841.89}]}}});
    let groups = designcraft_engine::preflight_profile::GROUPS.iter();
    out.extend(groups.map(|(group, _)| (crate::preflight_profile_dialog::ID, json!({"group": group, "settings": sizes}))));
    out
}

/// Shows the dialog `id` with `draft`, as the command that opens it does where its draft has more than a page.
fn show_dialog(app: &mut DesignApp, id: &str, draft: &Value) {
    match id {
        super::print_dialog::ID => super::print_dialog::open_print(app),
        crate::export_batch_dialog::ID => crate::export_batch_dialog::open(app, None, None),
        _ => {
            app.ui.dialog = Some(Dialog::new(id, draft.clone()));
            return;
        }
    }
    let opened = app.ui.dialog.as_mut().expect("the dialog is open");
    opened.fields.extend(draft.as_object().expect("a draft").clone());
}

/// The faults of every dialog in the interface language `lang`, in a window of `size`, and the dialogs and pages that stack
/// columns.
fn all_faults(lang: &str, size: egui::Vec2) -> (Vec<String>, Vec<String>) {
    faults_in(app(3, true), lang, size)
}

/// [`all_faults`] in the app `start`.
fn faults_in(mut start: DesignApp, lang: &str, size: egui::Vec2) -> (Vec<String>, Vec<String>) {
    start.run("style.paragraph.create", json!({"name": LONG_NAME})).expect("the style is made");
    start.run("style.character.create", json!({"name": LONG_NAME})).expect("the style is made");
    start.run("hyphenation.addException", json!({"word": "Donau~dampf~schiff~fahrt"})).expect("the word is added");
    start.ui.language = lang.to_owned();
    let mut h = harness_sized(start, size);
    // The rules are about places, not glyphs: a machine without a font for a script measures its boxes.
    h.ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
    let (mut out, mut stacked) = (Vec::new(), Vec::new());
    let (mut with_fields, mut with_preview) = (0, 0);
    for (id, draft) in dialogs() {
        super::form_look::STACKED.set(0);
        show_dialog(h.state_mut(), id, &draft);
        steps(&mut h, 3);
        framework::PLACES.take();
        steps(&mut h, 1);
        if super::form_look::STACKED.get() > 0 {
            let page = ["section", "page", "tab"].iter().find_map(|key| draft[*key].as_str()).unwrap_or_default();
            stacked.push(format!("{id} {page}"));
        }
        with_fields += usize::from(fields(&h, crate::i18n::is_rtl(lang)).len() > 1);
        // The Print dialog has a look of its own, and keeps the rule of the page's edge as the others do.
        let form = id != super::print_dialog::ID;
        let mut found = if form { faults(&h, crate::i18n::is_rtl(lang)) } else { beyond_the_edge(&h) };
        // Some dialogs have a button row of their own, and Find/Change is under the dialog over it.
        let covered = h.state().ui.dialog.as_ref().is_some_and(|d| d.fields.contains_key(super::FORMAT_EDIT) || d.fields.contains_key("objEdit"));
        let own_buttons = ["preferences", super::print_dialog::ID, crate::export_batch_dialog::ID, crate::ink_manager::ID].contains(&id);
        if !own_buttons && !covered {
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
    (out, stacked)
}

#[test]
fn the_fields_of_every_dialog_start_on_one_line_and_no_label_is_cut() {
    let (faults, mut stacked) = all_faults("en", vec2(1400.0, 1000.0));
    assert!(faults.is_empty(), "{}", faults.join("\n"));
    stacked.sort();
    stacked.dedup();
    // Two columns of a corner's size and shape are wider than a page gets, and so is a GREP style with a style's long name.
    let wide = [
        "paragraphLocal border",
        "paragraphLocal shading",
        "paragraphStyleOptions border",
        "paragraphStyleOptions grep",
        "paragraphStyleOptions shading",
    ];
    assert_eq!(stacked, wide, "what belongs beside each other stands so where the page has room");
}

/// The interface languages in the parts that run beside each other: those with the longest labels, those from right to left
/// and in Cyrillic, and the others.
const LANGUAGE_PARTS: [&[&str]; 4] =
    [&["hu", "ka", "de"], &["ar", "he", "ru", "uk"], &["", "fr", "es", "it", "pt-br"], &["ja", "zh", "cs", "pl", "sv"]];

/// Checks the rules of the form look in the languages of `part`, in what UI Size 150% leaves of the smallest window.
fn holds_in_the_smallest_window(part: usize) {
    let faults: Vec<String> = LANGUAGE_PARTS[part].iter().flat_map(|lang| all_faults(lang, (SMALLEST / 1.5).floor()).0).collect();
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

#[test]
fn the_form_look_holds_in_the_smallest_window_for_long_labels() {
    holds_in_the_smallest_window(0);
    let (faults, _) = all_faults("de", SMALLEST);
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// Dialogs inside the main window, as in the web build and while something drives the window from outside.
#[test]
fn the_form_look_holds_for_dialogs_inside_the_smallest_window() {
    for lang in ["hu", "ka", "ar"] {
        let (_requests, rx) = std::sync::mpsc::channel();
        let (faults, _) = faults_in(app(3, true).with_control(rx), lang, (SMALLEST / 1.5).floor());
        assert!(faults.is_empty(), "{}", faults.join("\n"));
    }
}

#[test]
fn the_form_look_holds_in_the_smallest_window_from_right_to_left_and_in_cyrillic() {
    holds_in_the_smallest_window(1);
}

#[test]
fn the_form_look_holds_in_the_smallest_window_in_western_languages() {
    holds_in_the_smallest_window(2);
}

#[test]
fn the_form_look_holds_in_the_smallest_window_in_the_other_languages() {
    holds_in_the_smallest_window(3);
    let missing: Vec<_> = crate::i18n::LANGUAGES.iter().filter(|(code, _)| !LANGUAGE_PARTS.concat().contains(code)).collect();
    assert!(missing.is_empty(), "no part has {missing:?}");
}

/// Every dialog with pages in the language `lang`, opened on its first page and taken to each of the others and back, with
/// what `check` finds on each: the dialog, the page, and the harness.
fn each_page(lang: &str, size: egui::Vec2, mut check: impl FnMut(&Paged, &str, &mut Harness<'_, DesignApp>) -> Option<String>) -> Vec<String> {
    let mut start = app(3, true);
    start.ui.language = lang.to_owned();
    let mut h = harness_sized(start, size);
    h.ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
    let mut out = Vec::new();
    for dialog in paged() {
        h.state_mut().ui.dialog = Some(Dialog::new(dialog.id, dialog.on(dialog.pages[0])));
        for page in dialog.pages.iter().chain(&dialog.pages[..1]) {
            dialog.turn(&mut h.state_mut().ui.dialog.as_mut().expect("the dialog is open").fields, page);
            steps(&mut h, 4);
            out.extend(check(&dialog, page, &mut h).map(|fault| format!("{lang} {size:?} {} {} {page}: {fault}", dialog.id, dialog.key)));
        }
        h.state_mut().ui.dialog = None;
        steps(&mut h, 2);
    }
    out
}

/// The size of a dialog with pages is there from its opening on, and no page changes it, in the longer languages too.
#[test]
fn a_dialog_has_one_size_over_its_pages() {
    for (lang, size) in [("en", vec2(1400.0, 1000.0)), ("en", SMALLEST), ("ka", vec2(1400.0, 1000.0)), ("fr", (SMALLEST / 1.5).floor())] {
        let mut first: Option<((&'static str, &'static str), egui::Vec2)> = None;
        let faults = each_page(lang, size, |dialog, _, h| {
            let (_, _, rect) = nodes(h).into_iter().rfind(|(role, _, _)| matches!(role, Role::Dialog | Role::AlertDialog))?;
            let name = (dialog.id, dialog.key);
            let Some((_, held)) = first.filter(|(last, _)| *last == name) else {
                first = Some((name, rect.size()));
                return None;
            };
            let moved = (rect.size() - held).abs().max_elem() > SLACK;
            moved.then(|| format!("the dialog goes from {held:?} to {:?}", rect.size()))
        });
        assert!(faults.is_empty(), "{}", faults.join("\n"));
    }
}

/// The height a dialog states for its pages is what the largest of them takes in English, or the most a page gets.
#[test]
fn the_stated_page_height_is_that_of_the_largest_page() {
    let mut tallest: Vec<(String, f32, f32)> = Vec::new();
    each_page("en", vec2(1400.0, 1000.0), |dialog, _, _| {
        let shown = framework::PAGES_SHOWN.get().expect("the dialog has pages");
        let name = format!("{} {}", dialog.id, dialog.key);
        let high = shown.page.max(shown.list);
        match tallest.iter_mut().find(|(known, ..)| *known == name) {
            Some((_, most, _)) => *most = most.max(high),
            None => tallest.push((name, high, shown.size.height)),
        }
        None
    });
    let most = framework::MOST_PAGE_HEIGHT;
    let wrong: Vec<_> = tallest.iter().filter(|(_, high, stated)| *stated > most || !(stated - 4.0..=*stated).contains(&high.min(most))).collect();
    assert!(wrong.is_empty(), "(dialog, its largest page, what it states): {wrong:?}");
    assert!(tallest.len() > 12, "the dialogs with pages are found: {tallest:?}");
}

/// Turns the wheel over the page of the dialog until it is at its end.
fn scroll_to_the_end(h: &mut Harness<'_, DesignApp>) {
    let page = nodes(h).into_iter().rfind(|(role, _, _)| matches!(role, Role::Dialog | Role::AlertDialog)).expect("the dialog is open").2;
    super::table_layout_kit::event(h, egui::Event::PointerMoved(page.center() + vec2(page.width() / 4.0, 0.0)));
    super::table_layout_kit::event(
        h,
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -2000.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        },
    );
    steps(h, 20);
}

/// A page scrolls as far as its own content goes: at its end the last control or text is at the bottom of the page.
#[test]
fn a_page_scrolls_no_further_than_its_content() {
    let mut scrolled = 0;
    let faults = each_page("en", (SMALLEST / 1.5).floor(), |_, _, h| {
        scroll_to_the_end(h);
        if framework::PAGES_SHOWN.get()?.scrolled == 0.0 {
            return None;
        }
        scrolled += 1;
        // The page is after the list, where there is one; the container it scrolls in is wider, by the scroll bar.
        let page = framework::PLACES.with_borrow(|places| places.last().copied())?.1;
        let place = framework::PAGES_PLACE.get();
        let (top, bottom) = (place.min.y, place.max.y);
        let last = nodes(h)
            .into_iter()
            .map(|(_, _, rect)| rect)
            .filter(|rect| page.x_range().contains(rect.center().x) && rect.max.x <= page.max.x + SLACK && rect.max.y <= bottom + SLACK)
            .map(|rect| rect.max.y)
            .fold(top, f32::max);
        (bottom - last > 24.0).then(|| format!("the page ends at {bottom}, the last thing on it at {last}"))
    });
    assert!(faults.is_empty(), "{}", faults.join("\n"));
    assert!(scrolled > 40, "pages are scrolled: {scrolled}");
}

/// Another page starts at its top, however far the one before was scrolled, and so does one the dialog comes back to.
#[test]
fn another_page_starts_at_its_top() {
    let mut scrolled = 0;
    let faults = each_page("en", SMALLEST, |_, _, h| {
        let at_top = framework::PAGES_SHOWN.get()?.scrolled == 0.0;
        scroll_to_the_end(h);
        scrolled += usize::from(framework::PAGES_SHOWN.get()?.scrolled > 0.0);
        (!at_top).then(|| "the page is scrolled when it opens".to_owned())
    });
    assert!(faults.is_empty(), "{}", faults.join("\n"));
    assert!(scrolled > 20, "pages are scrolled before they change: {scrolled}");
}

/// A page that stands still is laid out once a frame, a scrolled one and one with a scroll bar too: nothing asks for the frame
/// again. A dialog with Preview beside its buttons is left out: the framework measures that row twice with two results.
#[test]
fn a_page_at_rest_asks_for_no_second_pass() {
    for size in [vec2(1400.0, 1000.0), SMALLEST] {
        let faults = each_page("en", size, |_, _, h| {
            steps(h, 6);
            if nodes(h).iter().any(|(role, name, _)| *role == Role::CheckBox && name == "Preview") {
                return None;
            }
            let passes = h.output().platform_output.num_completed_passes;
            (passes != 1).then(|| format!("{passes} passes"))
        });
        assert!(faults.is_empty(), "{}", faults.join("\n"));
    }
}

/// A dialog with pages stays inside a window that gets smaller, and at a larger UI Size, and its page takes less room there;
/// with the room back, and opened again, it has the size it had.
#[test]
fn a_dialog_with_pages_follows_its_window() {
    let mut h = harness_sized(app(3, true), vec2(1400.0, 1000.0));
    let open = |h: &mut Harness<'_, DesignApp>| {
        h.state_mut().ui.dialog = Some(Dialog::new("paragraphStyleOptions", json!({"section": "border", "new": true, "name": "Body"})));
        steps(h, 4);
    };
    let dialog = |h: &Harness<'_, DesignApp>| nodes(h).into_iter().find(|(role, _, _)| *role == Role::Dialog).expect("the dialog is open").2;
    open(&mut h);
    let first = dialog(&h).size();
    for (size, zoom) in [(SMALLEST, 1.0), (vec2(1400.0, 1000.0), 1.5), (vec2(1400.0, 1000.0), 1.0)] {
        h.set_size(size);
        h.ctx.set_zoom_factor(zoom);
        steps(&mut h, 6);
        let (buttons, _) = button_row_faults(&h, "en");
        assert!(buttons.is_empty(), "{size:?} at {zoom}: {buttons:?}");
        assert!(zoom == 1.0 && size != SMALLEST || dialog(&h).height() < first.y, "{size:?} at {zoom}");
    }
    assert!((dialog(&h).size() - first).abs().max_elem() <= SLACK);
    h.state_mut().ui.dialog = None;
    steps(&mut h, 2);
    open(&mut h);
    assert!((dialog(&h).size() - first).abs().max_elem() <= SLACK);
}

/// The arrow keys take a dialog through its pages, each from its top, and the list shows the row of the page.
#[test]
fn the_arrow_keys_turn_the_pages_and_the_list_follows() {
    let mut h = harness_sized(app(3, true), SMALLEST);
    h.ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
    h.state_mut().ui.dialog = Some(Dialog::new("paragraphStyleOptions", json!({"section": "general", "new": true, "name": "Body"})));
    steps(&mut h, 4);
    let row = |h: &Harness<'_, DesignApp>| {
        let row = h.root().children_recursive().find(|node| {
            let node = node.accesskit_node();
            node.is_selected() == Some(true) && matches!(node.role(), Role::ListItem | Role::ListBoxOption | Role::Row)
        });
        row.map(|node| node.rect()).expect("a row is selected")
    };
    let first = row(&h);
    super::table_layout_kit::click_at(&mut h, first.center());
    let down = |h: &mut Harness<'_, DesignApp>, page: &str| {
        for _ in 0..19 {
            if super::table_layout_kit::draft(h).s("section") == page {
                return;
            }
            super::table_layout_kit::key(h, egui::Key::ArrowDown, egui::Modifiers::NONE);
        }
        assert_eq!(super::table_layout_kit::draft(h).s("section"), page);
    };
    let scrolled = || framework::PAGES_SHOWN.get().map(|shown| shown.scrolled);
    down(&mut h, "border");
    scroll_to_the_end(&mut h);
    assert!(scrolled() > Some(0.0), "Paragraph Border scrolls");
    down(&mut h, "shading");
    steps(&mut h, 20);
    assert_eq!(scrolled(), Some(0.0), "Paragraph Shading, which scrolls too, starts at its top");
    scroll_to_the_end(&mut h);
    assert!(scrolled() > Some(0.0), "Paragraph Shading scrolls");
    down(&mut h, "export");
    steps(&mut h, 20);
    let buttons = nodes(&h).into_iter().rfind(|(role, name, _)| *role == Role::Button && name == "Create").expect("the button is shown").2;
    let last = row(&h);
    assert!(last.min.y >= first.min.y - SLACK && last.max.y < buttons.min.y, "the row of Export Tagging at {last:?} is in view");
}

/// The page beside a list of pages has its name at the top, once.
#[test]
fn a_page_beside_a_list_of_pages_is_titled_with_its_name() {
    let mut titled = 0;
    let faults = each_page("en", vec2(1400.0, 1000.0), |_, _, h| {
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

/// How a page is picked: with a click, or by assistive technology, which presses nothing, so no press takes the keyboard from
/// the field first.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pick {
    Click,
    Assistive,
}

/// Opens `dialog` on `page` and types `text` into the page's first field of `role`: its name, and whether the draft changes
/// before the field is left. `None` when the page has no such field.
fn type_on_page(h: &mut Harness<'_, DesignApp>, dialog: &Paged, page: &str, role: Role, text: &str) -> Option<(String, bool)> {
    use super::table_layout_kit as kit;
    h.state_mut().ui.dialog = None;
    steps(h, 2);
    h.state_mut().ui.dialog = Some(Dialog::new(dialog.id, dialog.on(page)));
    steps(h, 4);
    let (name, id) = {
        let root = h.root();
        let node = root
            .children_recursive()
            // What stands above the list or the tabs of the pages stays when the page changes.
            .skip_while(|node| !matches!(node.accesskit_node().role(), Role::ListItem | Role::RadioButton))
            .find(|node| {
                let node = node.accesskit_node();
                node.role() == role && !node.is_disabled() && !node.label().unwrap_or_default().is_empty()
            })?;
        node.scroll_to_me();
        (node.accesskit_node().label().unwrap_or_default(), node.accesskit_node().id())
    };
    steps(h, 2);
    let at = h.root().children_recursive().find(|node| node.accesskit_node().id() == id)?.rect().center();
    kit::click_at(h, at);
    kit::key(h, egui::Key::A, egui::Modifiers::COMMAND);
    let before = kit::draft(h).fields.clone();
    kit::type_text(h, text);
    Some((name, kit::draft(h).fields != before))
}

/// Picks another page than `page` in the list or the tabs of `dialog`; the draft then.
fn pick_another(h: &mut Harness<'_, DesignApp>, dialog: &Paged, page: &str, pick: Pick) -> serde_json::Map<String, Value> {
    use super::table_layout_kit as kit;
    let other = usize::from(page == dialog.pages[0]);
    let at = {
        let root = h.root();
        let of = |role: Role| root.children_recursive().filter(move |node| node.accesskit_node().role() == role).nth(other);
        let row = of(Role::ListItem).or_else(|| of(Role::RadioButton)).expect("the dialog has a row or a tab for each page");
        if pick == Pick::Assistive {
            row.click_accesskit();
        }
        row.rect().center()
    };
    if pick == Pick::Click {
        kit::click_at(h, at);
    }
    steps(h, 3);
    kit::draft(h).fields.clone()
}

/// What is typed in a field and not entered yet is taken as with Tab when another page is picked: in two fields of each dialog
/// with pages that report their value only when they are left.
#[test]
fn typed_text_is_taken_when_the_page_changes() {
    use super::table_layout_kit as kit;
    let mut h = harness_sized(app(3, true), vec2(1400.0, 1000.0));
    let (mut lost, mut tried) = (Vec::new(), Vec::new());
    for dialog in paged() {
        let fields = dialog.pages.iter().flat_map(|page| [Role::TextInput, Role::SpinButton].map(|role| (*page, role)));
        let mut left = 2;
        for (page, role) in fields {
            if left == 0 {
                break;
            }
            let Some((name, false)) = type_on_page(&mut h, &dialog, page, role, "7") else { continue };
            let typed = kit::draft(&h).fields.clone();
            kit::key(&mut h, egui::Key::Tab, egui::Modifiers::NONE);
            // A field that refuses the text, or holds it already, has nothing to lose.
            if kit::draft(&h).fields == typed {
                continue;
            }
            let with_tab = pick_another(&mut h, &dialog, page, Pick::Click);
            left -= 1;
            for pick in [Pick::Click, Pick::Assistive] {
                type_on_page(&mut h, &dialog, page, role, "7").expect("the field is there again");
                let case = format!("{} {} {page} {name:?} {pick:?}", dialog.id, dialog.key);
                if pick_another(&mut h, &dialog, page, pick) != with_tab {
                    lost.push(case.clone());
                }
                tried.push(case);
            }
        }
    }
    assert!(lost.is_empty(), "the typed text is lost in {lost:?}");
    assert!(tried.len() > 20, "the fields are found: {tried:?}");
}

/// A field keeps the text typed in it, the cursor and the keyboard when the window is made smaller or larger under it, so that
/// the columns of its page go one below the other or stand beside each other again: what is typed after that goes on where
/// the cursor was, and Tab enters it, as with no change of the window.
#[test]
fn typed_text_cursor_and_focus_outlast_columns_that_change_places() {
    use super::table_layout_kit as kit;
    let (wide, narrow) = (vec2(1400.0, 1000.0), (SMALLEST / 1.5).floor());
    let style = |section: &str, on: &str| ("paragraphStyleOptions", json!({"section": section, "new": true, "name": "Body", on: true}));
    // The dialog and its page, two fields beside each other in the wide window, and whether the first takes typed text.
    let cases = [
        (("cellOptions", json!({"tab": "text"})), ["Top", "Left"], true),
        (style("rules", "p.ruleAbove.on"), ["Left Indent:", "Right Indent:"], true),
        (style("border", "p.borderOn"), ["Top:", "Left:"], true),
        (("effects", json!({"page": "transparency"})), ["Mode:", "Opacity:"], false),
    ];
    let bare = |text: &str| text.trim().trim_end_matches(':').trim().to_owned();
    let field = |h: &Harness<'_, DesignApp>, key: &str| {
        let name = bare(crate::i18n::tr("fr", key));
        let root = h.root();
        let node = root.children_recursive().find(|node| {
            let node = node.accesskit_node();
            matches!(node.role(), Role::SpinButton | Role::TextInput | Role::ComboBox) && bare(&node.label().unwrap_or_default()) == name
        });
        let node = node.unwrap_or_else(|| panic!("no field {name:?}"));
        node.scroll_to_me();
        node.accesskit_node().locate().0.0
    };
    // The widget of a node: a field scrolled out of view has no place in the tree, and one in egui's list.
    let rect = |h: &Harness<'_, DesignApp>, id: u64| {
        h.ctx.viewport(|view| {
            view.prev_pass.widgets.layers().flat_map(|(_, widgets)| widgets).find(|widget| widget.id.value() == id).map(|widget| widget.rect)
        })
    };
    let mut lost = Vec::new();
    for ((id, draft), pair, first_too) in &cases {
        for name in pair.iter().skip(usize::from(!first_too)) {
            for (from, to) in [(wide, narrow), (narrow, wide)] {
                let entered = |to: egui::Vec2| {
                    let mut start = app(3, true);
                    start.ui.language = "fr".to_owned();
                    let mut h = harness_sized(start, from);
                    h.ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
                    h.state_mut().ui.dialog = Some(Dialog::new(id, draft.clone()));
                    steps(&mut h, 4);
                    let typed_in = field(&h, name);
                    steps(&mut h, 4);
                    let at = rect(&h, typed_in).expect("the field is shown").center();
                    kit::click_at(&mut h, at);
                    kit::key(&mut h, egui::Key::A, egui::Modifiers::COMMAND);
                    kit::type_text(&mut h, "7");
                    kit::key(&mut h, egui::Key::Home, egui::Modifiers::NONE);
                    h.set_size(to);
                    steps(&mut h, 6);
                    kit::type_text(&mut h, "1");
                    let [a, b] = pair.map(|name| rect(&h, field(&h, name)).expect("the field is laid out"));
                    let beside = a.y_range().intersects(b.y_range());
                    kit::key(&mut h, egui::Key::Tab, egui::Modifiers::NONE);
                    let mut fields = kit::draft(&h).fields.clone();
                    // The identity of the document, which each run makes anew.
                    fields.remove("_docChecked");
                    (fields, beside)
                };
                let (still, resized) = (entered(from), entered(to));
                assert_ne!(still.1, resized.1, "{id} {pair:?}: the two fields stand beside each other in the wide window only");
                if still.0 != resized.0 {
                    lost.push(format!("{id} {name:?} from {from:?} to {to:?}"));
                }
            }
        }
    }
    assert!(lost.is_empty(), "the text typed is not entered as without the resize in {lost:?}");
}
