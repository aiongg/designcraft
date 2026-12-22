//! The framework forms of Package and Printing Instructions. They edit the dialog's draft fields; Package… and Continue go through the
//! host to [`super::confirm`] and [`super::confirm_instructions`], which alone ask for a folder.

use super::{INSTRUCTION_FIELDS, PAGES, page_of, page_table, summary_lines};
use crate::DesignApp;
use crate::dialogs::Dialog;
use craft_behavior::{ColumnKey, ColumnWidth, DisplayOrder, ItemSource, Selection};
use craft_theme::variant::Tone;
use craft_ui_widgets::choice::Checkbox;
use craft_ui_widgets::contract::{
    Bind, ColumnSpec, Entry, Gap, Props as _, Scroll, SelectMode, Show as _, ShowCollection as _, ShowContainer as _, Sizing,
};
use craft_ui_widgets::display::{Divider, Elide, Text};
use craft_ui_widgets::form::{Field, FieldGroup};
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::list::{List, ListRow};
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::style::TypeRole;
use craft_ui_widgets::table::Table;
use craft_ui_widgets::text::TextField;
use egui::Ui;
use serde_json::{Value, json};

/// The columns of a page's list, in order.
const COLUMNS: [ColumnKey; 3] = [ColumnKey::new("name"), ColumnKey::new("second"), ColumnKey::new("status")];
/// How high a page's list may grow before it scrolls.
const LIST_ROOM: f32 = 220.0;

/// Rows shown by their first cell's text.
struct Texts(Vec<String>);

impl DisplayOrder<usize> for Texts {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn key(&self, at: usize) -> usize {
        at
    }
    fn index_of(&self, key: &usize) -> Option<usize> {
        (*key < self.0.len()).then_some(*key)
    }
    fn text(&self, at: usize) -> Option<std::borrow::Cow<'_, str>> {
        self.0.get(at).map(|text| std::borrow::Cow::Borrowed(text.as_str()))
    }
}
impl ItemSource<usize> for Texts {}

fn tr(app: &DesignApp, s: &str) -> String {
    crate::i18n::tr(&app.ui.language, s).to_owned()
}

/// A check box over the bool draft field `key`.
fn check(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, key: &str, label: &str) {
    let out = Checkbox::new(Bind::given(d.b(key))).id_salt(("package_check", key)).label(tr(app, label)).show(ui);
    if let Some(value) = out.events.committed() {
        d.fields.insert(key.into(), json!(value));
    }
}

/// The pages, one selected; picking one shows it.
fn pages(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, page: &str) {
    let labels = Texts(PAGES.iter().map(|(_, label)| tr(app, label)).collect());
    let at = PAGES.iter().position(|(key, _)| *key == page).unwrap_or(0);
    let mut selected = Selection::single(at);
    let _ = List::<usize>::new(tr(app, "Package"))
        .id_salt("package_pages")
        .select(SelectMode::Single)
        .arrows_select(true)
        .natural_height(true)
        .sizing(Sizing::FillWidth)
        .selection(Bind::bound(&mut selected))
        .show_items(ui, &labels, &mut |key, _| ListRow::new(labels.0.get(*key).cloned().unwrap_or_default()));
    if let Some((key, _)) = selected.items.first().and_then(|at| PAGES.get(*at))
        && *key != page
    {
        d.fields.insert("page".into(), json!(key));
    }
}

/// The list of a page: its header over its rows, scrolling past [`LIST_ROOM`].
fn list(ui: &mut Ui, id: &'static str, label: String, header: &[String], rows: &[(Vec<String>, Option<super::Level>)]) {
    let columns: Vec<ColumnSpec> = header.iter().zip(COLUMNS).map(|(title, key)| ColumnSpec::new(key, title.clone(), ColumnWidth::Content)).collect();
    let source = Texts(rows.iter().map(|(cells, _)| cells.first().cloned().unwrap_or_default()).collect());
    Stack::new().id_salt((id, "room")).fill_width().scroll(Scroll::vertical()).room_height(LIST_ROOM).show(ui, |ui, _| {
        let _ = Table::<usize>::new(label.clone(), columns.clone())
            .id_salt(id)
            .select(SelectMode::Single)
            .striped(true)
            .natural_height(true)
            .sizing(Sizing::FillWidth)
            .show_items(ui, &source, &mut |key, icx| {
                let cells = &rows[*key].0;
                let mut row = ListRow::new(cells.first().cloned().unwrap_or_default()).cells(icx.cells()).striped(icx.row.striped);
                for (column, text) in COLUMNS.iter().zip(cells).skip(1) {
                    row = row.cell(column.clone(), text.clone());
                }
                row
            });
    });
}

/// The Package dialog: the pages beside the page shown.
pub(super) fn package(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let page = page_of(d);
    // The document the dialog summarises and the active one: a change of either retires the old controls.
    let doc = d.fields.get("doc").and_then(Value::as_u64);
    let live = app.session.active().map(|st| (st.uid, st.identity_epoch));
    Row::new().id_salt(("package_form", doc, live)).fill_width().show(ui, |ui, _| {
        Stack::new().id_salt("package_pages_column").show(ui, |ui, _| pages(app, ui, d, &page));
        Divider::vertical().show(ui);
        Stack::new().id_salt("package_page").fill_width().show(ui, |ui, _| {
            let title = PAGES.iter().find(|p| p.0 == page).map_or("Summary", |p| p.1);
            Text::new(tr(app, title)).role(TypeRole::BodyStrong).show(ui);
            match page_table(&app.ui.language, d, &page) {
                Some(listed) => list(ui, listed.id, tr(app, title), &listed.header, &listed.rows),
                None => summary(app, ui, d),
            }
            if matches!(page.as_str(), "fonts" | "links") {
                check(app, ui, d, "problemsOnly", "Show Problems Only");
            }
        });
    });
    None
}

/// The Summary: the scope, the counts (a warning sign on those that need attention), what the package includes
/// and the PDF's preset.
fn summary(app: &DesignApp, ui: &mut Ui, d: &mut Dialog) {
    // Three blocks with the room of a section between them: the scope, the counts under it, and the choices.
    Stack::new().id_salt("package_summary_blocks").fill_width().gap(Gap::Section).show(ui, |ui, _| {
        Row::new().id_salt("package_scope").show(ui, |ui, _| {
            Text::new(tr(app, "Scope:")).show(ui);
            Text::new(tr(app, "Entire Publication")).show(ui);
        });
        // Each count is one whole line across the page, as InDesign's: it neither wraps at the dialog's paragraph
        // width nor is cut. A line that wrapped in the drawn run but not in the measuring one made the block taller
        // than it was measured, and cut its last line (Colors and Inks) off.
        Stack::new().id_salt("package_summary_counts").indent(2).fill_width().show(ui, |ui, _| {
            for (at, (line, warn)) in summary_lines(&app.ui.language, d).into_iter().enumerate() {
                Row::new().id_salt(("package_summary", at)).fill_width().show(ui, |ui, _| {
                    if warn {
                        Text::new("\u{26A0}").tone(Tone::Warn).show(ui);
                    }
                    // The line's own text is its sample, so its least width is the whole line: the dialog's frame
                    // is as wide as its content, and a line that may shrink to the other rows' width is cut there.
                    Text::new(line.clone()).sample(line.clone()).elide(Elide::End).sizing(Sizing::FillWidth).show(ui);
                });
            }
        });
        Stack::new().id_salt("package_summary_choices").fill_width().show(ui, |ui, _| {
            for (key, label) in [("instructions", "Create Printing Instructions"), ("idml", "Include IDML"), ("pdf", "Include PDF (Print)")] {
                check(app, ui, d, key, label);
            }
            // The PDF's preset, as InDesign's Select PDF Preset, under the check box of the PDF.
            Stack::new().id_salt("package_pdf_preset_row").indent(2).fill_width().show(ui, |ui, _| {
                let name = tr(app, "PDF Preset:");
                Field::new(name.clone()).id_salt("package_pdf_preset_field").enabled(d.b("pdf")).show(ui, |ui, _| {
                    let current = d.s("pdfPreset");
                    let entries: Vec<_> = crate::dialogs::pdf_presets().map(|p| Entry::new(p.to_string(), tr(app, p))).collect();
                    let out = Select::new(name.clone(), Bind::given(current), &entries).id_salt("package_pdf_preset").enabled(d.b("pdf")).show(ui);
                    if let Some(value) = out.events.committed() {
                        d.fields.insert("pdfPreset".into(), json!(value));
                    }
                });
            });
        });
    });
}

/// Printing Instructions: who to contact and what to do. Address and Instructions take several lines, and Enter
/// there makes a new line.
pub(super) fn instructions(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    // The opening document is part of the dialog: a refused change of the active document keeps the draft.
    let doc = d.fields.get("doc").and_then(Value::as_u64);
    let live = app.session.active().map(|st| (st.uid, st.identity_epoch));
    let status = d.fields.get("status").and_then(Value::as_str).map(str::to_owned);
    Stack::new().id_salt(("printing_instructions", doc, live)).fill_width().show(ui, |ui, _| {
        FieldGroup::new(tr(app, "Printing Instructions")).show(ui, |ui, _| {
            for (key, label, lines) in INSTRUCTION_FIELDS {
                let label = tr(app, label);
                Field::new(label.clone()).id_salt(("printing_instructions_field", key)).show(ui, |ui, _| {
                    let before = d.s(key);
                    let mut text = before.clone();
                    TextField::new(label.clone(), Bind::bound(&mut text))
                        .id_salt(key)
                        .lines(lines)
                        .limit(None::<usize>)
                        .sizing(Sizing::FillWidth)
                        .show(ui);
                    if text != before {
                        d.fields.insert(key.into(), json!(text));
                    }
                });
            }
        });
        if let Some(status) = &status {
            Text::new(status.clone()).tone(Tone::Bad).show(ui);
        }
    });
    None
}
