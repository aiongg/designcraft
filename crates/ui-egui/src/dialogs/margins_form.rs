//! Layout › Margins and Columns: which pages it applies to, the values they share, and what OK sends.

use craft_behavior::Mixed;
use craft_ui_panels::sections::GroupBox;
use craft_ui_widgets::choice::Segmented;
use craft_ui_widgets::contract::{Bind, Entry, Props as _, Show as _, ShowContainer as _};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::form::{Field, FieldGroup};
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::text::link_toggle;
use designcraft_doc::page_range::format_page_range;
use designcraft_doc::{Document, Page};
use designcraft_geom::{Unit, format_measure};
use egui::Ui;
use serde_json::{Map, Value, json};

use super::framework::Form;
use super::layout_forms::{checkbox, measure_field_showing, preview_and_status, text_field_showing};
use super::{Dialog, adjust_options, doc_unit, end_open_dialog_preview, replace_dialog, typed_page_numbering};
use crate::DesignApp;
use crate::i18n::tr;

pub(crate) const FORM: Form = Form::new(form);

/// The margin fields: (key, side in the command, label on a facing page, label on a single one).
const MARGIN_FIELDS: [(&str, &str, &str, &str); 4] = [
    ("marginTop", "top", "Top:", "Top:"),
    ("marginBottom", "bottom", "Bottom:", "Bottom:"),
    ("marginInside", "inside", "Inside:", "Left:"),
    ("marginOutside", "outside", "Outside:", "Right:"),
];

/// Two measures nearer than this, in points, are the same.
const TOLERANCE: f64 = 1e-4;

/// Draft fields: for each choice of Apply to, its pages, what the line under it says and the values the pages share;
/// the values shown when nothing is edited; and the choice they are for.
const TARGETS: &str = "targets";
const SHOWN: &str = "shown";
const SHOWN_FOR: &str = "_shownFor";

/// Opens the dialog for the pages selected in the Pages panel, else the spread in view (while parents are edited, the
/// parent spread in view). Measures are shown and typed in the document's ruler unit.
pub fn open(app: &mut DesignApp) {
    open_on(app, None);
}

/// [`open`] for the page in view alone; a parent spread is still changed as a whole.
pub fn open_on_page(app: &mut DesignApp) {
    open_on(app, Some("page"));
}

fn open_on(app: &mut DesignApp, target: Option<&str>) {
    end_open_dialog_preview(app);
    let unit = doc_unit(app);
    let parent = crate::canvas::current_parent_page(app);
    let cur = crate::canvas::current_page(app).unwrap_or(0);
    let Some(st) = app.session.active() else { return };
    let rules = &st.doc.settings.layout_adjustment;
    let mut fields = json!({
        "adjustLayout": rules.enabled, "layoutAdjustment": rules.enabled, "adjustLockedContent": rules.ignore_locks,
        "adjustFontSize": false, "fontSizeLimits": false, "minFontSize": 6.0, "maxFontSize": 324.0,
    });
    let choices = match parent {
        Some((parent, page)) => {
            fields["parent"] = json!(parent);
            parent_choices(app, &st.doc, parent, page)
        }
        None => page_choices(app, &st.doc, cur),
    };
    let targets: Map<String, Value> = choices.iter().filter(|c| !c.sheets.is_empty()).map(|c| (c.key.to_owned(), c.seed(unit))).collect();
    let first = if targets.contains_key("selected") { "selected" } else { "spread" };
    fields["target"] = json!(target.filter(|_| parent.is_none()).unwrap_or(first));
    fields[TARGETS] = Value::Object(targets);
    let mut d = Dialog::new("marginsAndColumns", fields);
    d.unit = unit;
    follow_target(&mut d);
    replace_dialog(app, d);
}

/// One choice of Apply to.
struct Choice<'a> {
    key: &'static str,
    pages: Vec<usize>,
    sheets: Vec<&'a Page>,
    /// The line that says which pages those are.
    line: String,
}

impl Choice<'_> {
    /// The choice as the draft keeps it: its values are read once, before a preview changes the pages.
    fn seed(&self, unit: Unit) -> Value {
        // `null` where the pages differ.
        let common = |value: fn(&Page) -> f64| {
            let first = self.sheets.first().map(|pg| value(pg))?;
            self.sheets.iter().all(|pg| (value(pg) - first).abs() <= TOLERANCE).then_some(first)
        };
        let measure = |value: fn(&Page) -> f64| json!(common(value).map(|points| format_measure(points, unit)));
        json!({
            // Every page needs no list, which can be long.
            "pages": if self.key == "all" { Value::Null } else { json!(self.pages) }, "line": self.line,
            "values": {
                "marginTop": measure(|pg| pg.margins.top), "marginBottom": measure(|pg| pg.margins.bottom),
                "marginInside": measure(|pg| pg.margins.inside), "marginOutside": measure(|pg| pg.margins.outside),
                "gutter": measure(|pg| pg.columns.gutter),
                "columns": common(|pg| f64::from(pg.columns.count)).map(|n| format!("{n}")),
                "columnDirection": common(|pg| f64::from(u8::from(pg.columns.vertical))).map(|v| if v > 0.5 { "vertical" } else { "horizontal" }),
            },
        })
    }
}

/// The choices for document pages, with page `cur` in view.
fn page_choices<'a>(app: &DesignApp, d: &'a Document, cur: usize) -> Vec<Choice<'a>> {
    let spread = d.page_loc(cur).map_or_else(Vec::new, |(si, _)| {
        let first = d.first_page_of_spread(si);
        (first..first + d.spreads.get(si).map_or(0, |sp| sp.pages.len())).collect()
    });
    let selected = crate::panels::pages::explicit_selection(app, d).unwrap_or_default();
    let choice = |(key, pages): (&'static str, Vec<usize>)| {
        let names = format_page_range(d, &pages, typed_page_numbering(app));
        let line = tr(&app.ui.language, if pages.len() == 1 { "Applies to page {pages}" } else { "Applies to pages {pages}" });
        Choice { key, sheets: pages.iter().filter_map(|&abs| d.page(abs)).collect(), pages, line: line.replace("{pages}", &names) }
    };
    [("selected", selected), ("page", vec![cur]), ("spread", spread), ("all", (0..d.page_count()).collect())].map(choice).into()
}

/// The choices while parent spread `parent` is edited, with its page `page` in view.
fn parent_choices<'a>(app: &DesignApp, d: &'a Document, parent: usize, page: usize) -> Vec<Choice<'a>> {
    let Some(sp) = d.parents.get(parent) else { return Vec::new() };
    let label = sp.parent.as_ref().map(|i| i.label()).unwrap_or_default();
    let choice = |key, pages: Vec<usize>, line: &str| {
        let line = tr(&app.ui.language, line).replace("{page}", &(page + 1).to_string()).replace("{parent}", &label);
        Choice { key, sheets: pages.iter().filter_map(|&at| sp.pages.get(at)).collect(), pages, line }
    };
    vec![
        choice("page", vec![page], "Applies to page {page} of parent {parent}"),
        choice("spread", (0..sp.pages.len()).collect(), "Applies to every page of parent {parent}"),
    ]
}

fn seeded<'a>(d: &'a Dialog, key: &str) -> Option<&'a Value> {
    d.fields.get(TARGETS)?.get(d.s("target"))?.get(key)
}

/// Whether the field `key` holds something else than the pages do.
fn edited(d: &Dialog, key: &str) -> bool {
    d.fields.get(SHOWN).and_then(|shown| shown.get(key)).is_none_or(|shown| d.fields.get(key) != Some(shown))
}

/// Shows the values of the pages Apply to names in the fields nobody edited. A field whose pages differ is empty.
fn follow_target(d: &mut Dialog) {
    let target = d.s("target");
    if d.s(SHOWN_FOR) == target {
        return;
    }
    let Some(values) = seeded(d, "values").and_then(Value::as_object).cloned() else { return };
    let mut shown = Map::new();
    for (key, value) in values {
        let value = if value.is_null() { json!("") } else { value };
        if !d.fields.contains_key(&key) || !edited(d, &key) {
            d.fields.insert(key.clone(), value.clone());
        }
        shown.insert(key, value);
    }
    d.fields.insert(SHOWN.into(), Value::Object(shown));
    d.fields.insert(SHOWN_FOR.into(), json!(target));
    // Linked where the four margins are equal; pages that differ keep their other sides when one is typed.
    let first = d.s("marginTop");
    let same = !first.is_empty() && MARGIN_FIELDS.iter().all(|(key, ..)| d.s(key) == first);
    d.fields.insert("link".into(), json!(same));
    d.fields.remove("_margins");
}

/// Linked margins: a margin changed since the dialog last looked (typed, or set over the control
/// channel) is all four.
fn link_margins(d: &mut Dialog) {
    let mut now: Vec<String> = MARGIN_FIELDS.iter().map(|(key, ..)| d.s(key)).collect();
    let seen: Vec<String> = d.fields.get("_margins").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_else(|| now.clone());
    if d.b("link")
        && let Some(margin) = now.iter().zip(&seen).find(|(a, b)| a != b).map(|(margin, _)| margin.clone())
    {
        for (key, ..) in &MARGIN_FIELDS {
            d.fields.insert((*key).into(), json!(margin));
        }
        now = vec![margin; MARGIN_FIELDS.len()];
    }
    d.fields.insert("_margins".into(), json!(now));
}

/// The command's params: the fields that were edited, so each page keeps its own value of the others. A text that is
/// no measure is an error to show, never a silent 0.
pub(super) fn params(lang: &str, d: &Dialog) -> Result<Value, String> {
    let measure =
        |key: &str, what: &str| d.m(key).filter(|x| x.is_finite() && *x >= 0.0).ok_or_else(|| format!("Enter a valid {what}, e.g. 12 or 12 mm."));
    let mut p = json!({});
    let mut margins = Map::new();
    for (key, side, ..) in MARGIN_FIELDS.iter().filter(|(key, ..)| edited(d, key)) {
        margins.insert((*side).into(), json!(measure(key, &format!("{side} value"))?));
    }
    if !margins.is_empty() {
        p["margins"] = Value::Object(margins);
    }
    if edited(d, "columns") {
        p["columns"] = json!(d.n("columns").filter(|n| n.is_finite()).ok_or("Enter a valid number of columns.")?);
    }
    if edited(d, "gutter") {
        p["gutter"] = json!(measure("gutter", "gutter value")?);
    }
    if edited(d, "columnDirection") {
        p["columnDirection"] = json!(d.s("columnDirection"));
    }
    // Left on where Layout Adjustment is enabled, the box asks for nothing more than that: pages with a page rule keep to it.
    let adjust = d.b("adjustLayout");
    if !(adjust && d.b("layoutAdjustment")) {
        p["adjustLayout"] = json!(adjust);
    }
    if adjust {
        adjust_options::add(&mut p, &adjust_options::params(lang, d)?);
    }
    if let Some(parent) = d.fields.get("parent") {
        p["parent"] = parent.clone();
    }
    // Without `pages` the command covers every page.
    if d.s("target") != "all" {
        p["pages"] = seeded(d, "pages").cloned().unwrap_or(json!([0]));
    }
    Ok(p)
}

/// Margins (Top and Bottom, Inside and Outside, with the link between them), Columns (Number, Gutter, Direction), Adjust Layout with
/// its text and lock options, what the change applies to, and Preview beside the options. Measures are in the ruler unit
/// and take arithmetic ("0.4375 in*2").
fn form(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    let facing = app.session.active().is_none_or(|s| s.doc.settings.facing_pages);
    follow_target(d);
    link_margins(d);
    Stack::new().id_salt("margins_form").fill_width().show(ui, |ui, _| {
        Row::new().id_salt("margins_body").fill_width().show(ui, |ui, _| {
            Stack::new().id_salt("margins_options").show(ui, |ui, _| {
                margins_group(ui, d, &lang, facing);
                columns_group(ui, d, &lang);
                checkbox(ui, d, "adjustLayout", tr(&lang, "Adjust Layout"));
                let adjusts = d.b("adjustLayout");
                adjust_options::controls(ui, d, &lang, "Scale text with the margins", adjusts);
                target_row(ui, d, &lang);
            });
            checkbox(ui, d, "preview", tr(&lang, "Preview"));
        });
        preview_and_status(app, ui, d, "layout.marginsAndColumns", "Margins and Columns");
    });
    None
}

/// What an empty field of pages that differ says.
fn mixed(d: &Dialog, key: &str, lang: &str) -> Option<String> {
    let differ = seeded(d, "values").and_then(|values| values.get(key)).is_some_and(Value::is_null);
    differ.then(|| tr(lang, "Mixed").to_owned())
}

fn margins_group(ui: &mut Ui, d: &mut Dialog, lang: &str, facing: bool) {
    let caption = tr(lang, "Margins").to_owned();
    let side = |ui: &mut Ui, d: &mut Dialog, (key, _, facing_label, single_label): (&'static str, &str, &'static str, &'static str)| {
        let label = tr(lang, if facing { facing_label } else { single_label }).to_owned();
        let placeholder = mixed(d, key, lang);
        Field::new(label.clone()).id_salt(("margin_field", key)).show(ui, |ui, _| {
            measure_field_showing(ui, d, key, &label, "", placeholder.clone());
        });
    };
    let [top, bottom, inside, outside] = MARGIN_FIELDS;
    GroupBox::new(caption.clone(), None).id_salt("margins_group").show(ui, |ui, _| {
        Row::new().id_salt("margins_sides").fill_width().show(ui, |ui, _| {
            FieldGroup::new(caption.clone()).id_salt("margins_vertical").show(ui, |ui, _| {
                side(ui, d, top);
                side(ui, d, bottom);
            });
            let linked = d.b("link");
            let out = link_toggle(tr(lang, "Make all settings the same").to_owned(), Bind::given(linked)).id_salt("margins_link").show(ui);
            if let Some(next) = out.events.landed().copied().filter(|next| *next != linked) {
                d.fields.insert("link".into(), json!(next));
            }
            FieldGroup::new(caption.clone()).id_salt("margins_horizontal").show(ui, |ui, _| {
                side(ui, d, inside);
                side(ui, d, outside);
            });
        });
    });
}

fn columns_group(ui: &mut Ui, d: &mut Dialog, lang: &str) {
    GroupBox::new(tr(lang, "Columns").to_owned(), None).id_salt("columns_group").show(ui, |ui, _| {
        Row::new().id_salt("columns_fields").fill_width().show(ui, |ui, _| {
            let number = crate::i18n::tr_context(lang, "Number:", "count").to_owned();
            let placeholder = mixed(d, "columns", lang);
            Field::new(number.clone()).id_salt("columns_number_field").show(ui, |ui, _| {
                text_field_showing(ui, d, "columns", &number, placeholder.clone());
            });
            let gutter = tr(lang, "Gutter:").to_owned();
            let placeholder = mixed(d, "gutter", lang);
            Field::new(gutter.clone()).id_salt("columns_gutter_field").show(ui, |ui, _| {
                measure_field_showing(ui, d, "gutter", &gutter, "", placeholder.clone());
            });
        });
        let direction = tr(lang, "Column Direction:").to_owned();
        Field::new(direction.clone()).id_salt("columns_direction_field").show(ui, |ui, _| {
            let entries = [Entry::new("horizontal".to_owned(), tr(lang, "Horizontal")), Entry::new("vertical".to_owned(), tr(lang, "Vertical"))];
            // Neither is on where the pages differ.
            let current = d.s("columnDirection");
            let held = if current.is_empty() { Mixed::Mixed } else { Mixed::Same(current.clone()) };
            let out = Segmented::new(direction.clone(), Bind::given(held), &entries).id_salt("columns_direction").show(ui);
            if let Some(next) = out.events.committed().filter(|next| **next != current) {
                d.fields.insert("columnDirection".into(), json!(next));
            }
        });
    });
}

/// Apply to: the pages selected in the Pages panel, the page or spread in view, or every page, with the pages named under it
/// so a wrong target is visible before the dialog is confirmed.
fn target_row(ui: &mut Ui, d: &mut Dialog, lang: &str) {
    let parent = d.fields.contains_key("parent");
    let selected = d.fields.get(TARGETS).and_then(|t| t.get("selected")).and_then(|t| t.get("pages")).and_then(Value::as_array).map(Vec::len);
    let mut entries = Vec::new();
    if let Some(n) = selected {
        entries.push(Entry::new("selected".to_owned(), tr(lang, "Selected pages ({n})").replace("{n}", &n.to_string())));
    }
    let spread = if parent { "Both pages of the parent spread" } else { "Both pages of the spread" };
    entries.push(Entry::new("page".to_owned(), tr(lang, "This page").to_owned()));
    entries.push(Entry::new("spread".to_owned(), tr(lang, spread).to_owned()));
    if !parent {
        entries.push(Entry::new("all".to_owned(), tr(lang, "All pages").to_owned()));
    }
    let label = tr(lang, "Apply to:").to_owned();
    let current = d.s("target");
    Field::new(label.clone()).id_salt("layout_target_field").show(ui, |ui, _| {
        let out = Select::new(label.clone(), Bind::given(current.clone()), &entries).id_salt("layout_target").show(ui);
        if let Some(next) = out.events.landed().filter(|next| **next != current) {
            d.fields.insert("target".into(), json!(next));
        }
    });
    if let Some(line) = seeded(d, "line").and_then(Value::as_str) {
        Text::new(line.to_owned()).shade(Shade::Muted).show(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::super::table_layout_kit as kit;
    use super::*;
    use egui::accesskit::Role;

    const CHECK: &[Role] = &[Role::CheckBox];
    const OK: &[Role] = &[Role::Button];

    /// Six facing pages with margins of 36 pt, page 5 with 50 pt, and `selected` picked in the Pages panel.
    fn picked(selected: &[usize]) -> DesignApp {
        let mut app = kit::app(6, true);
        app.run("layout.marginsAndColumns", json!({"margins": 36})).unwrap();
        app.run("layout.marginsAndColumns", json!({"pages": [4], "margins": 50})).unwrap();
        let st = app.session.active().unwrap();
        let pages = selected.iter().map(|&abs| st.doc.page(abs).unwrap().id).collect();
        app.ui.pages_selection = Some(crate::state::PagesSelection {
            uid: st.uid,
            identity_epoch: st.identity_epoch,
            removal_seq: st.page_removal_seq,
            checked_revision: st.revision,
            pages,
            anchor: None,
        });
        app
    }

    fn margins(h: &egui_kittest::Harness<'_, DesignApp>) -> Vec<designcraft_doc::Margins> {
        let doc = &h.state().session.doc().unwrap().doc;
        (0..doc.page_count()).map(|abs| doc.page(abs).unwrap().margins).collect()
    }

    /// The pages picked in the Pages panel are the ones that change, and a side nobody typed stays each page's own.
    #[test]
    fn the_selected_pages_take_the_edited_side_alone() {
        let mut app = picked(&[2, 4]);
        open(&mut app);
        let mut h = kit::harness(app);
        let before = margins(&h);
        assert_eq!(kit::draft(&h).s("target"), "selected");
        assert!(kit::shows(&h, "Applies to pages 3, 5"));
        assert_eq!(kit::draft(&h).s("marginInside"), "", "the two pages differ");
        kit::type_and_commit(&mut h, "Top:", 0, "60 pt");
        kit::click(&mut h, OK, "OK", 0);
        assert!(h.state().ui.dialog.is_none());
        let mut expected = before.clone();
        for abs in [2, 4] {
            expected[abs].top = 60.0;
        }
        assert_eq!(margins(&h), expected);
        h.state_mut().run("edit.undo", json!({})).unwrap();
        assert_eq!(margins(&h), before);
    }

    /// Another choice of Apply to shows that choice's values, and keeps what was typed.
    #[test]
    fn apply_to_shows_the_values_of_its_pages_and_keeps_typed_ones() {
        let mut app = picked(&[]);
        crate::canvas::go_to_page(&mut app, 4);
        open(&mut app);
        let mut h = kit::harness(app);
        assert_eq!((kit::draft(&h).s("target").as_str(), kit::draft(&h).s("marginTop").as_str()), ("spread", ""), "pages 4 and 5 differ");
        kit::type_and_commit(&mut h, "Gutter:", 0, "20 pt");
        kit::click(&mut h, &[Role::RadioButton], "Vertical", 0);
        kit::pick(&mut h, "Apply to:", "This page");
        let d = kit::draft(&h);
        assert_eq!((d.m("marginTop"), d.m("gutter")), (Some(50.0), Some(20.0)));
        assert!(d.b("link"), "four equal margins");
        kit::pick(&mut h, "Apply to:", "All pages");
        assert_eq!(kit::draft(&h).s("marginTop"), "");
        kit::click(&mut h, OK, "OK", 0);
        let sent = kit::journal(&h, "layout.marginsAndColumns").pop().unwrap().1;
        assert_eq!((sent.get("pages"), sent.get("margins"), &sent["gutter"]), (None, None, &json!(20.0)));
        assert_eq!(sent["columnDirection"], "vertical");
    }

    /// The text and lock options need Adjust Layout, and go to the command with it; margins without room keep the dialog
    /// open with the reason.
    #[test]
    fn adjust_layout_turns_its_options_on_and_a_misfit_keeps_the_dialog() {
        let mut app = kit::app(1, false);
        open(&mut app);
        let mut h = kit::harness(app);
        for option in ["Scale text with the margins", "Include locked objects and guides"] {
            assert!(kit::disabled(&h, CHECK, option, 0), "{option}");
        }
        kit::click(&mut h, CHECK, "Adjust Layout", 0);
        kit::click(&mut h, CHECK, "Scale text with the margins", 0);
        kit::click(&mut h, CHECK, "Limit scaled text sizes", 0);
        kit::type_and_commit(&mut h, "Max:", 0, "14");
        kit::type_and_commit(&mut h, "Top:", 0, "10000 pt");
        let steps = kit::undo_steps(&h);
        kit::click(&mut h, OK, "OK", 0);
        assert!(kit::draft(&h).s("status").contains("page 1"), "{}", kit::draft(&h).s("status"));
        assert_eq!(kit::undo_steps(&h), steps);
        kit::type_and_commit(&mut h, "Top:", 0, "20 pt");
        kit::click(&mut h, OK, "OK", 0);
        assert!(h.state().ui.dialog.is_none());
        let sent = kit::journal(&h, "layout.marginsAndColumns").pop().unwrap().1;
        assert_eq!((&sent["adjustLayout"], &sent["adjustFontSize"], &sent["maxFontSize"]), (&json!(true), &json!(true), &json!(14.0)));
    }
}
