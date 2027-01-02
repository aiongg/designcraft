//! Table › Cell Options on the craft framework's dialog host: one dialog (`cellOptions`) with the Text, Graphics,
//! Strokes and Fills, Rows and Columns and Diagonal Lines tabs. Every tab edits the one `Dialog` draft that
//! `cell_options_dialog` seeds, so OK applies the changes of all tabs as one `table.setCell` (`confirm_cell_options`).

use super::Dialog;
use super::framework::Form;
use super::text_forms::{field, measure_edit, message, select_at, tabs, toggle};
use crate::DesignApp;
use crate::dialogs::form_look::{FormPage, columns, fields, group, labelled, with_fields};
use crate::panels::cell_stroke::{self, framework as stroke};
use craft_behavior::Mixed;
use craft_ui_widgets::choice::Segmented;
use craft_ui_widgets::contract::{Bind, Entry, Pages, Props as _, Show as _, ShowContainer as _};
use craft_ui_widgets::layout_components::Row;
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::primitives::{Glyph, IconSpec};
use craft_ui_widgets::style::UiTokens;
use craft_ui_widgets::text::link_toggle;
use egui::{Color32, Rect, Ui};
use serde_json::{Map, Value, json};

pub(crate) const FORM: Form = Form::new(show);
/// The size of its pages.
const PAGE_SIZE: super::framework::PageSize = super::framework::PageSize { width: 440.0, height: 478.0 };

/// The tabs, in `CELL_OPTIONS_TABS` order. The pages keep the size of the largest from the first frame, so a tab switch
/// moves neither OK nor Cancel.
const PAGES: [&str; 5] = ["text", "graphics", "strokesFills", "rowsColumns", "diagonalLines"];

/// The largest inset, and the largest row height and column width, the fields take, in points.
const MAX_INSET: f64 = 8640.0;
const MAX_TRACK: f64 = 10000.0;

fn show(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    let tr = |s: &str| crate::i18n::tr(&lang, s).to_string();
    let tab = PAGES.iter().copied().find(|id| *id == d.s("tab")).unwrap_or("text");
    let tab_list: Vec<(&str, String)> = super::CELL_OPTIONS_TABS.iter().map(|(id, caption)| (*id, tr(caption))).collect();
    let overset = d.fields.get("_overset").and_then(Value::as_u64).unwrap_or(0);
    FormPage::new().id_salt("cell_options").show(ui, |ui, _| {
        if let Some(next) = tabs(ui, "cell_options", &tr("Cell Options"), tab, &tab_list) {
            d.fields.insert("tab".into(), json!(next));
        }
        // The text form of the canvas's overset mark.
        if overset > 0 {
            message(ui, &tr("Some selected cells are overset: their contents do not fit."), true);
        }
        super::framework::tab_page(ui, "cell_options_page", tab, PAGE_SIZE, |ui| {
            Pages::new("cell_options_pages", &PAGES, &tab).show(ui, |ui, page| match *page {
                "text" => text_tab(&lang, ui, d),
                "graphics" => graphics_tab(&lang, ui, d),
                "rowsColumns" => rows_columns_tab(&lang, ui, d),
                "diagonalLines" => diagonal_lines(app, ui, d),
                _ => strokes_fills(app, ui, d),
            });
        });
    });
    None
}

// ---------------------------------------------------------------------------------------------------------------------
// Controls over the draft: each shows `d.fields[key]` (null shows mixed) and writes an edit back to it.

/// Whether two draft values are the same, a number by its value (`90` and `90.0`).
fn same(a: &Value, b: &Value) -> bool {
    a == b || a.as_f64().is_some_and(|x| b.as_f64() == Some(x))
}

/// A measure field in the document's unit over the points of `key`, kept inside `range`: the points typed.
fn measure(ui: &mut Ui, d: &mut Dialog, key: &str, label: &str, range: (f64, f64), enabled: bool) -> Option<f64> {
    let shown = d.fields.get(key).and_then(Value::as_f64).filter(|v| v.is_finite());
    let points = measure_edit(ui, &format!("cell_options_{key}"), label, shown, d.unit, range, enabled)?;
    d.fields.insert(key.into(), json!(points));
    Some(points)
}

/// A select over `options` as (value, caption) for `key`.
fn select(ui: &mut Ui, d: &mut Dialog, key: &str, label: &str, options: &[(Value, String)], enabled: bool) {
    let current = d.fields.get(key).cloned().unwrap_or(Value::Null);
    let at = options.iter().position(|(value, _)| same(value, &current));
    let captions: Vec<String> = options.iter().map(|(_, caption)| caption.clone()).collect();
    if let Some((value, _)) = select_at(ui, &format!("cell_options_{key}"), label, &captions, at, None, enabled).and_then(|i| options.get(i)) {
        d.fields.insert(key.into(), value.clone());
    }
}

/// A tri-state check box over the flag `key`.
fn check(ui: &mut Ui, d: &mut Dialog, key: &str, label: &str) {
    let value = d.fields.get(key).and_then(Value::as_bool);
    if let Some(on) = toggle(ui, &format!("cell_options_{key}"), label, value, true) {
        d.fields.insert(key.into(), json!(on));
    }
}

/// `options` as (stored value, caption in the interface language).
fn captioned(lang: &str, options: &[(Value, &str)]) -> Vec<(Value, String)> {
    options.iter().map(|(value, caption)| (value.clone(), crate::i18n::tr(lang, caption).to_string())).collect()
}

/// The draft keys of the cell insets (Text) or the graphic insets (Graphics), in top, left, bottom, right order.
fn sides(graphic: bool) -> [&'static str; 4] {
    super::CELL_INSET_SIDES.map(|(_, text, image)| if graphic { image } else { text })
}

/// The four inset fields of `sides`: Top and Bottom, then Left and Right. With `link` (the draft key of "Make all
/// settings the same"), the link stands after them, and a side typed while it is on sets all four.
fn inset_fields(lang: &str, ui: &mut Ui, d: &mut Dialog, salt: &str, sides: [&str; 4], link: Option<&str>) {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_string();
    let mut typed = None;
    columns(ui, (salt.to_owned(), "grid"), |ui, beside| {
        fields(tr("Cell Insets")).id_salt((salt, "vertical")).column(beside, 0).show(ui, |ui, _| {
            for (caption, key) in [("Top", sides[0]), ("Bottom", sides[2])] {
                field(ui, &tr(caption), key, |ui| typed = measure(ui, d, key, &tr(caption), (0.0, MAX_INSET), true).or(typed));
            }
        });
        fields(tr("Cell Insets")).id_salt((salt, "horizontal")).column(beside, 1).show(ui, |ui, _| {
            for (caption, key) in [("Left", sides[1]), ("Right", sides[3])] {
                field(ui, &tr(caption), key, |ui| typed = measure(ui, d, key, &tr(caption), (0.0, MAX_INSET), true).or(typed));
            }
        });
        let Some(link) = link else { return };
        let out = link_toggle(tr("Make all settings the same"), Bind::given(d.b(link))).id_salt((salt, "link")).show(ui);
        if let Some(linked) = out.events.committed().copied() {
            d.fields.insert(link.into(), json!(linked));
        }
    });
    if let (Some(points), Some(link)) = (typed, link)
        && d.b(link)
    {
        for key in sides {
            d.fields.insert(key.into(), json!(points));
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Tabs

/// Text: Cell Insets, Vertical Justification, First Baseline, Clipping and Text Rotation.
fn text_tab(lang: &str, ui: &mut Ui, d: &mut Dialog) {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_string();
    let aligns = captioned(lang, &[(json!("top"), "Top"), (json!("center"), "Center"), (json!("bottom"), "Bottom"), (json!("justify"), "Justify")]);
    let baselines = captioned(
        lang,
        &[
            (json!("ascent"), "Ascent"),
            (json!("capHeight"), "Cap Height"),
            (json!("leading"), "Leading"),
            (json!("xHeight"), "x Height"),
            (json!("fixed"), "Fixed"),
            (json!("emboxHeight"), "Em Box Height"),
        ],
    );
    let rotations = captioned(lang, &[(json!(0.0), "0°"), (json!(90.0), "90°"), (json!(180.0), "180°"), (json!(270.0), "270°")]);
    FormPage::new().id_salt("cell_options_text").show(ui, |ui, _| {
        group(tr("Cell Insets")).id_salt("cell_options_text_insets").show(ui, |ui, _| {
            inset_fields(lang, ui, d, "cell_options_text_insets", sides(false), Some("insetLinked"));
        });
        group(tr("Vertical Justification")).id_salt("cell_options_vj_box").show(ui, |ui, _| {
            fields(tr("Vertical Justification")).id_salt("cell_options_vj").show(ui, |ui, _| {
                field(ui, &tr("Align"), "vj", |ui| select(ui, d, "vj", &tr("Align"), &aligns, true));
                // The limit is what Justify adds between paragraphs; the other alignments add nothing.
                let justify = d.s("vj") == "justify";
                field(ui, &tr("Paragraph Spacing Limit"), "paragraphSpacingLimit", |ui| {
                    measure(ui, d, "paragraphSpacingLimit", &tr("Paragraph Spacing Limit"), (0.0, MAX_INSET), justify);
                });
            });
        });
        group(tr("First Baseline")).id_salt("cell_options_baseline_box").show(ui, |ui, _| {
            fields(tr("First Baseline")).id_salt("cell_options_baseline").show(ui, |ui, _| {
                field(ui, &tr("Offset"), "firstBaseline", |ui| select(ui, d, "firstBaseline", &tr("Offset"), &baselines, true));
                field(ui, &tr("Min"), "firstBaselineMin", |ui| {
                    measure(ui, d, "firstBaselineMin", &tr("Min"), (0.0, MAX_INSET), true);
                });
            });
        });
        group(tr("Clipping")).id_salt("cell_options_text_clip").show(ui, |ui, _| {
            check(ui, d, "clipText", &tr("Clip Contents to Cell"));
        });
        group(tr("Text Rotation")).id_salt("cell_options_rotation_box").show(ui, |ui, _| {
            fields(tr("Text Rotation")).id_salt("cell_options_rotation").show(ui, |ui, _| {
                field(ui, &tr("Rotation"), "rotation", |ui| select(ui, d, "rotation", &tr("Rotation"), &rotations, true));
            });
        });
    });
}

/// Graphics: the graphic cells' insets and Clipping. Without graphic cells the fields stay enabled: the settings apply
/// once a cell becomes a graphic cell.
fn graphics_tab(lang: &str, ui: &mut Ui, d: &mut Dialog) {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_string();
    let none = d.fields.get("_graphicCells").and_then(Value::as_u64) == Some(0);
    FormPage::new().id_salt("cell_options_graphics").show(ui, |ui, _| {
        if none {
            message(ui, &tr("No graphic cells are selected; these settings apply when a cell is converted to a graphic cell."), false);
        }
        group(tr("Cell Insets")).id_salt("cell_options_graphic_insets").show(ui, |ui, _| {
            inset_fields(lang, ui, d, "cell_options_graphic_insets", sides(true), None);
        });
        group(tr("Clipping")).id_salt("cell_options_graphic_clip").show(ui, |ui, _| {
            check(ui, d, "clipGraphic", &tr("Clip Contents to Cell"));
        });
    });
}

/// Rows and Columns: the row height and its kind, the maximum of a growing row, the column width and Keep Options.
fn rows_columns_tab(lang: &str, ui: &mut Ui, d: &mut Dialog) {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_string();
    let modes = captioned(lang, &[(json!("atLeast"), "At Least"), (json!("exactly"), "Exactly")]);
    let starts = captioned(
        lang,
        &[
            (json!("anywhere"), "Anywhere"),
            (json!("nextColumn"), "In Next Column"),
            (json!("nextFrame"), "In Next Frame"),
            (json!("nextPage"), "On Next Page"),
            (json!("nextOddPage"), "On Next Odd Page"),
            (json!("nextEvenPage"), "On Next Even Page"),
        ],
    );
    FormPage::new().id_salt("cell_options_rows").show(ui, |ui, _| {
        group(tr("Rows and Columns")).id_salt("cell_options_rows_box").show(ui, |ui, _| {
            fields(tr("Rows and Columns")).id_salt("cell_options_rows_fields").show(ui, |ui, _| {
                field(ui, &tr("Row Height"), "rowHeight", |ui| {
                    Row::new().id_salt("cell_options_row_height").show(ui, |ui, _| {
                        select(ui, d, "rowMode", &tr("Row Height Mode"), &modes, true);
                        measure(ui, d, "rowHeight", &tr("Row Height"), (0.0, MAX_TRACK), true);
                    });
                });
                // Only a row that grows stops at a maximum; an Exactly row keeps the value it has.
                let grows = d.s("rowMode") != "exactly";
                field(ui, &tr("Maximum"), "maxHeight", |ui| {
                    measure(ui, d, "maxHeight", &tr("Maximum"), (0.0, MAX_TRACK), grows);
                });
                field(ui, &tr("Column Width"), "columnWidth", |ui| {
                    measure(ui, d, "columnWidth", &tr("Column Width"), (3.0, MAX_TRACK), true);
                });
            });
        });
        group(tr("Keep Options")).id_salt("cell_options_keep_box").show(ui, |ui, _| {
            fields(tr("Keep Options")).id_salt("cell_options_keep").show(ui, |ui, _| {
                // A table nested in a cell takes no Start Row (`_startRow`).
                let start_row = d.fields.get("_startRow").and_then(Value::as_bool).unwrap_or(true);
                field(ui, &tr("Start Row"), "start", |ui| select(ui, d, "start", &tr("Start Row"), &starts, start_row));
            });
            with_fields(ui, |ui| {
                check(ui, d, "keepWithNext", &tr("Keep with Next Row"));
            });
        });
    });
}

/// Strokes and Fills: the edge proxy and the stroke fields in Cell Stroke (with Overprint Stroke and Overprint Gap),
/// then the cell fill and Overprint Fill.
fn strokes_fills(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) {
    let lang = app.ui.language.clone();
    let tr = |s: &'static str| crate::i18n::tr(&lang, s);
    FormPage::new().id_salt("cell_options_form").show(ui, |ui, _| {
        group(tr("Cell Stroke")).id_salt("cell_options_stroke").show(ui, |ui, _| {
            let mut edges = cell_stroke::edges_from(d.fields.get("edges").unwrap_or(&Value::Null));
            if stroke::edge_proxy(ui, "cell_options", &mut edges, &lang) {
                super::cell_options_edges_changed(app, d, &edges);
            }
            // The draft holds `overprint`, so the stroke fields show Overprint Stroke and Overprint Gap.
            let values = Value::Object(d.fields.clone());
            if let Some((k, v)) = with_fields(ui, |ui| stroke::stroke_fields(app, ui, "cell_options", &values, edges.iter().any(|on| *on), None)) {
                d.fields.insert(k.into(), v);
            }
        });
        group(tr("Cell Fill")).id_salt("cell_options_fill").show(ui, |ui, _| {
            fields(tr("Cell Fill")).id_salt("cell_fill_fields").show(ui, |ui, _| {
                labelled(ui, tr("Color")).id_salt("cell_fill_color_field").show(ui, |ui, _| {
                    let current = d.fields.get("fill").and_then(Value::as_str).map(str::to_owned);
                    if let Some(name) = stroke::swatch_select(app, ui, "cell_fill_color", tr("Color"), current.as_deref()) {
                        d.fields.insert("fill".into(), json!(name));
                    }
                });
                labelled(ui, tr("Tint")).id_salt("cell_fill_tint_field").show(ui, |ui, _| {
                    let tint = d.fields.get("fillTint").and_then(Value::as_f64);
                    if let Some(t) = stroke::percent_field(ui, "cell_fill_tint", tr("Tint"), tint) {
                        d.fields.insert("fillTint".into(), json!(t / 100.0));
                    }
                });
            });
            with_fields(ui, |ui| {
                check(ui, d, "fillOverprint", tr("Overprint Fill"));
            });
        });
    });
}

/// The cell and diagonal a Diagonal Lines segment shows, by its `diagonal.lines` name.
#[derive(craft_ui::contract::MemoProps)]
struct DiagonalGlyph(&'static str);

impl Glyph for DiagonalGlyph {
    fn paint(&self, painter: &egui::Painter, tokens: &UiTokens, rect: Rect, color: Color32, _mirrored: bool) {
        let ink = egui::Stroke::new(tokens.stroke.thin, color);
        painter.rect_stroke(rect, 0.0, ink, egui::StrokeKind::Inside);
        if matches!(self.0, "topLeft" | "crossed") {
            painter.line_segment([rect.left_top(), rect.right_bottom()], ink);
        }
        if matches!(self.0, "topRight" | "crossed") {
            painter.line_segment([rect.right_top(), rect.left_bottom()], ink);
        }
    }
}

/// The glyphs of the line segments, in `DIAGONAL_LINES` order.
static DIAGONALS: [DiagonalGlyph; 4] = [DiagonalGlyph("none"), DiagonalGlyph("topLeft"), DiagonalGlyph("topRight"), DiagonalGlyph("crossed")];

/// Diagonal Lines: the four line choices, the Line Stroke fields (with Overprint Stroke and Overprint Gap) and Draw,
/// over the draft's `diagonal` object.
fn diagonal_lines(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) {
    let lang = app.ui.language.clone();
    let tr = |s: &'static str| crate::i18n::tr(&lang, s);
    let mut diagonal: Map<String, Value> = d.fields.get("diagonal").and_then(Value::as_object).cloned().unwrap_or_default();
    let before = diagonal.clone();
    FormPage::new().id_salt("diagonal_lines_form").show(ui, |ui, _| {
        let entries: Vec<Entry<&'static str>> = super::DIAGONAL_LINES
            .iter()
            .zip(&DIAGONALS)
            .map(|(&(name, label), glyph)| Entry::new(name, tr(label).to_owned()).icon(IconSpec::glyph(glyph)))
            .collect();
        let held = diagonal
            .get("lines")
            .and_then(Value::as_str)
            .and_then(|held| super::DIAGONAL_LINES.iter().map(|(name, _)| *name).find(|name| *name == held));
        let lines = Segmented::new(tr("Diagonal Lines"), Bind::given(held.map_or(Mixed::Mixed, Mixed::Same)), &entries)
            .id_salt("diagonal_lines_kind")
            .show(ui);
        if let Some(name) = lines.events.committed() {
            diagonal.insert("lines".into(), json!(name));
        }
        group(tr("Line Stroke")).id_salt("diagonal_line_stroke").show(ui, |ui, _| {
            let values = Value::Object(diagonal.clone());
            if let Some((k, v)) = with_fields(ui, |ui| stroke::stroke_fields(app, ui, "diagonal_lines", &values, true, None)) {
                diagonal.insert(k.into(), v);
            }
        });
        fields(tr("Draw")).id_salt("diagonal_draw_fields").show(ui, |ui, _| {
            // The field names its select with its label and adds the colon itself.
            labelled(ui, tr("Draw")).id_salt("diagonal_draw_field").show(ui, |ui, _| {
                let orders = [Entry::new(true, tr("Diagonal In Front").to_owned()), Entry::new(false, tr("Content In Front").to_owned())];
                let front = diagonal.get("inFront").and_then(Value::as_bool).map_or(Mixed::Mixed, Mixed::Same);
                let order = Select::new(tr("Draw"), Bind::given(front), &orders).id_salt("diagonal_draw_order").show(ui);
                if let Some(front) = order.events.committed() {
                    diagonal.insert("inFront".into(), json!(front));
                }
            });
        });
    });
    if diagonal != before {
        d.fields.insert("diagonal".into(), Value::Object(diagonal));
    }
}

#[cfg(test)]
mod tests {
    use super::super::table_layout_kit as kit;
    use crate::DesignApp;
    use egui::accesskit::Role;
    use egui::{Event, Key, Modifiers};
    use egui_kittest::Harness;
    use serde_json::json;

    /// Types `text` into the measure field named `label` and leaves it with Tab, so it commits.
    fn type_measure(h: &mut Harness<'_, DesignApp>, label: &str, text: &str) {
        kit::click(h, &[Role::TextInput], label, 0);
        kit::key(h, Key::A, Modifiers::COMMAND);
        kit::event(h, Event::Text(text.to_owned()));
        kit::steps(h, 3);
        kit::key(h, Key::Tab, Modifiers::NONE);
    }

    /// OK applies the edits of every tab together: a Top inset typed on Text and a row height typed on Rows and Columns
    /// reach the selected cells and their row, and nothing else, in one undo step.
    #[test]
    fn cell_options_ok_applies_edits_from_two_tabs_in_one_step() {
        let mut app = kit::app(1, false);
        app.run("frame.create", json!({"rect": [72, 72, 400, 400], "content": "text", "caret": true})).unwrap();
        let tid = app.run("table.insert", json!({"rows": 2, "cols": 2})).unwrap()["table"].as_u64().unwrap();
        app.run("table.select", json!({"rows": [0, 0], "cols": [0, 1]})).unwrap();
        let table = |h: &Harness<'_, DesignApp>| {
            h.state().session.active().unwrap().doc.stories.values().find_map(|s| s.tables.get(&tid)).map(|t| (**t).clone()).unwrap()
        };
        app.run("app.cellOptionsDialog", json!({})).unwrap();
        let mut h = kit::harness(app);
        let before = table(&h);
        let undo = kit::undo_steps(&h);
        kit::click_first(&mut h, "Text");
        type_measure(&mut h, "Top", "20 pt");
        kit::click_first(&mut h, "Rows and Columns");
        type_measure(&mut h, "Row Height", "50 pt");
        assert!(table(&h) == before, "nothing is applied before OK");
        kit::click(&mut h, &[Role::Button], "OK", 0);
        assert!(h.state().ui.dialog.is_none());
        let after = table(&h);
        let top = |t: &designcraft_doc::Table, r: usize, c: usize| t.cell(r, c).unwrap().insets[0];
        assert!((0..2).all(|c| top(&after, 0, c) > top(&before, 0, c)), "the Text tab's inset reaches the selected cells");
        assert_eq!(top(&after, 1, 0), top(&before, 1, 0), "a cell outside the selection keeps its inset");
        assert!(after.rows[0].height > before.rows[0].height, "the Rows and Columns tab's height reaches the selected row");
        assert_eq!(after.rows[1].height, before.rows[1].height, "a row outside the selection keeps its height");
        assert_eq!(kit::undo_steps(&h), undo + 1, "one OK is one undo step");
    }
}
