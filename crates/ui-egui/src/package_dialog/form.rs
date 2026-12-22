//! The framework forms of Package, Printing Instructions and Package Publication. They edit the dialog's draft fields;
//! the footer's buttons go through the host to [`super::confirm`], [`super::confirm_instructions`] and
//! [`super::confirm_publication`].

use std::collections::HashMap;

use super::lists::{self, Listed, page_table};
use super::repair::{self, PICKED, Repair};
use super::{DOCUMENT_SETTINGS, INSTRUCTION_FIELDS, PAGES, has_instructions, of_document, page_of, tr};
use crate::DesignApp;
use crate::dialogs::Dialog;
use craft_behavior::{ColumnKey, ColumnWidth, DisplayOrder, ItemSource, Selection};
use craft_theme::variant::Tone;
use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::choice::Checkbox;
use craft_ui_widgets::contract::{
    Bind, ColumnSpec, Entry, Gap, Props as _, Scroll, SelectMode, Show as _, ShowCollection as _, ShowContainer as _, Sizing,
};
use craft_ui_widgets::display::{Divider, Elide, Text};
use craft_ui_widgets::form::{Field, FieldGroup};
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::list::ListRow;
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::runtime::focus::{self, FocusTarget};
use craft_ui_widgets::style::TypeRole;
use craft_ui_widgets::table::Table;
use craft_ui_widgets::text::{SelectableText, TextField};
use egui::Ui;
use serde_json::{Value, json};

/// In how many passes of Package Publication its message still asks for the focus: a dialog that opens gives the
/// focus to its first field at the end of its first pass.
pub(super) const FOCUS_STATUS: &str = "focusStatus";
/// How many times Choose… set the location of Package Publication.
pub(super) const CHOSEN: &str = "chosen";

/// The columns of a page's list, in order.
const COLUMNS: [ColumnKey; 6] = [
    ColumnKey::new("name"),
    ColumnKey::new("second"),
    ColumnKey::new("third"),
    ColumnKey::new("fourth"),
    ColumnKey::new("fifth"),
    ColumnKey::new("sixth"),
];
/// How high a page's list may grow before it scrolls.
const LIST_ROOM: f32 = 220.0;
/// How high the Summary's list of a book's documents may grow before it scrolls.
const DOCUMENTS_ROOM: f32 = 120.0;

/// The rows of a page's list, and where the row of each key is.
struct Source<'a> {
    rows: &'a [lists::Row],
    at: HashMap<&'a str, usize>,
}

impl<'a> Source<'a> {
    fn of(rows: &'a [lists::Row]) -> Self {
        Source { rows, at: rows.iter().enumerate().map(|(at, row)| (row.key.as_str(), at)).collect() }
    }
}

impl DisplayOrder<String> for Source<'_> {
    fn len(&self) -> usize {
        self.rows.len()
    }
    fn key(&self, at: usize) -> String {
        self.rows.get(at).map(|row| row.key.clone()).unwrap_or_default()
    }
    fn index_of(&self, key: &String) -> Option<usize> {
        self.at.get(key.as_str()).copied()
    }
    fn text(&self, at: usize) -> Option<std::borrow::Cow<'_, str>> {
        self.rows.get(at)?.cells.first().map(|text| std::borrow::Cow::Borrowed(text.as_str()))
    }
}
impl ItemSource<String> for Source<'_> {}

/// A check box over the bool draft field `key`. Disabled, it shows off and keeps what the field holds.
fn check(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, key: &str, label: &str, enabled: bool) {
    let shown = enabled && d.b(key);
    let out = Checkbox::new(Bind::given(shown)).id_salt(("package_check", key)).label(tr(app, label)).enabled(enabled).show(ui);
    if let Some(value) = out.events.committed().filter(|_| enabled) {
        d.fields.insert(key.into(), json!(value));
    }
}

/// The text field `label` over the draft field `key`, `lines` high.
fn text_field(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, key: &str, label: &str, lines: usize) {
    let label = tr(app, label);
    let chosen = d.fields.get(CHOSEN).and_then(Value::as_u64);
    Field::new(label.clone()).id_salt(("package_field", key.to_owned())).show(ui, |ui, _| {
        let before = d.s(key);
        let mut text = before.clone();
        TextField::new(label.clone(), Bind::bound(&mut text))
            .id_salt(key.to_owned())
            .lines(lines)
            .limit(None::<usize>)
            // A folder chosen in the picker takes the place of what is being typed.
            .edit_target(chosen)
            .sizing(Sizing::FillWidth)
            .show(ui);
        if text != before {
            d.fields.insert(key.into(), json!(text));
        }
    });
}

/// The pages, one selected; picking one shows it.
fn pages(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, page: &str) {
    let labels = PAGES.map(|(key, label)| (key, tr(app, label)));
    if let Some(picked) = crate::dialogs::framework::section_list(ui, "package_pages", tr(app, "Package"), &labels, page) {
        d.fields.insert("page".into(), json!(picked));
        d.fields.remove("status");
    }
}

/// A page's list, scrolling past [`LIST_ROOM`]. That of the links takes several selected rows, kept in [`PICKED`].
fn list(ui: &mut Ui, d: &mut Dialog, label: &str, listed: &Listed) {
    let columns: Vec<ColumnSpec> =
        listed.header.iter().zip(COLUMNS).map(|(title, key)| ColumnSpec::new(key, title.clone(), ColumnWidth::Content)).collect();
    let source = Source::of(&listed.rows);
    let links = page_of(d) == "links";
    let mut selection = if links { selection(d, &source) } else { Selection::default() };
    let before = selection.clone();
    Stack::new().id_salt((listed.id, "room")).fill_width().scroll(Scroll::vertical()).room_height(LIST_ROOM).show(ui, |ui, _| {
        let table = Table::<String>::new(label.to_owned(), columns.clone())
            .id_salt(listed.id)
            .select(if links { SelectMode::Multi } else { SelectMode::Single })
            .striped(true)
            .natural_height(true)
            .sizing(Sizing::FillWidth);
        let table = if links { table.selection(Bind::bound(&mut selection)) } else { table };
        let _ = table.show_items(ui, &source, &mut |_, icx| {
            let Some(row) = listed.rows.get(icx.at) else { return ListRow::spacer() };
            let mut shown = ListRow::new(row.cells.first().cloned().unwrap_or_default())
                .accessible_name(row.spoken.clone())
                .cells(icx.cells())
                .striped(icx.row.striped);
            for (column, text) in COLUMNS.iter().zip(&row.cells).skip(1) {
                shown = shown.cell(column.clone(), text.clone());
            }
            match &row.note {
                Some(note) => shown.detail(note.clone()),
                None => shown,
            }
        });
    });
    if selection != before {
        let kept = json!({"items": selection.items, "lead": selection.lead, "anchor": selection.anchor});
        d.fields.insert(PICKED.into(), kept);
    }
}

/// The links selected in the draft that `source` lists.
fn selection(d: &Dialog, source: &Source<'_>) -> Selection<String> {
    let Some(kept) = d.fields.get(PICKED) else { return Selection::default() };
    let listed = |key: &Value| key.as_str().map(str::to_owned).filter(|key| source.index_of(key).is_some());
    let items = kept["items"].as_array().into_iter().flatten().filter_map(listed).collect();
    Selection::new(items, listed(&kept["lead"]), listed(&kept["anchor"]))
}

/// The repairs of the Links and Images page; the one pressed.
fn repairs(app: &DesignApp, ui: &mut Ui, d: &Dialog) -> Option<Repair> {
    let mut buttons = vec![(Repair::Update, "Update"), (Repair::Relink, "Relink…"), (Repair::All, "Repair All")];
    if !of_document(d) {
        buttons.push((Repair::Open, "Open"));
    }
    let mut pressed = None;
    Row::new().id_salt("package_repairs").wrap(true).show(ui, |ui, _| {
        for (repair, label) in &buttons {
            let button = Button::new(tr(app, label)).id_salt(("package_repair", *label)).enabled(repair::enabled(d, *repair));
            if button.show(ui).clicked() {
                pressed = Some(*repair);
            }
        }
    });
    pressed
}

/// The Package dialog: the pages beside the page shown.
pub(super) fn package(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    lists::follow_active(app, d);
    let page = page_of(d);
    let mut pressed = None;
    // What the dialog summarises and, for a document, the active one: a change of either retires the old controls.
    let target = d.fields.get("doc").and_then(Value::as_u64);
    let live = app.session.active().filter(|_| of_document(d)).map(|st| (st.uid, st.identity_epoch));
    Row::new().id_salt(("package_form", target, live)).fill_width().show(ui, |ui, _| {
        Stack::new().id_salt("package_pages_column").show(ui, |ui, _| pages(app, ui, d, &page));
        Divider::vertical().show(ui);
        Stack::new().id_salt("package_page").fill_width().show(ui, |ui, _| {
            let title = tr(app, PAGES.iter().find(|p| p.0 == page).map_or("Summary", |p| p.1));
            Text::new(title.clone()).role(TypeRole::BodyStrong).show(ui);
            if let Some(words) = super::reading_words(app, d) {
                Text::new(words).sizing(Sizing::FillWidth).show(ui);
            }
            match page_table(&app.ui.language, d, &page) {
                Some(listed) => list(ui, d, &title, &listed),
                None => summary(app, ui, d),
            }
            if matches!(page.as_str(), "fonts" | "links") {
                check(app, ui, d, "problemsOnly", "Show Problems Only", true);
            }
            if page == "links" {
                pressed = repairs(app, ui, d).or(pressed);
            }
            let status = d.s("status");
            if !status.is_empty() {
                Text::new(status).sizing(Sizing::FillWidth).show(ui);
            }
        });
    });
    if let Some(repair) = pressed {
        // A repair works on the open dialog, and this draft is what the host opens again.
        app.ui.dialog = Some(d.clone());
        repair::run(app, repair);
        if let Some(repaired) = app.ui.dialog.take_if(|now| now.id == super::ID) {
            *d = repaired;
        }
    }
    None
}

/// Lines of text, each with a warning sign when it warns.
fn lines(ui: &mut Ui, salt: &'static str, lines: Vec<(String, bool)>) {
    for (at, (line, warn)) in lines.into_iter().enumerate() {
        Row::new().id_salt((salt, at)).fill_width().show(ui, |ui, _| {
            if warn {
                Text::new("\u{26A0}").tone(Tone::Warn).show(ui);
            }
            // The line's own text is its sample, so its least width is the whole line: the dialog's frame is as wide
            // as its content, and a line that may shrink to the other rows' width is cut there.
            Text::new(line.clone()).sample(line.clone()).elide(Elide::End).sizing(Sizing::FillWidth).show(ui);
        });
    }
}

/// The Summary: the scope, the counts (a warning sign on those that need attention), each document of a book, and
/// Create Printing Instructions.
fn summary(app: &DesignApp, ui: &mut Ui, d: &mut Dialog) {
    let lang = &app.ui.language;
    // Blocks with the room of a section between them.
    Stack::new().id_salt("package_summary_blocks").fill_width().gap(Gap::Section).show(ui, |ui, _| {
        Row::new().id_salt("package_scope").show(ui, |ui, _| {
            Text::new(tr(app, "Scope:")).show(ui);
            Text::new(lists::scope(lang, d)).show(ui);
        });
        // Each count is one whole line across the page: it neither wraps at the dialog's paragraph width nor is cut. A
        // line that wrapped in the drawn run but not in the measuring one made the block taller than it was measured,
        // and cut its last line off.
        Stack::new().id_salt("package_summary_counts").indent(2).fill_width().show(ui, |ui, _| {
            // Before it is read there is nothing to count.
            if lists::is_read(d) {
                lines(ui, "package_summary", lists::summary_lines(lang, d));
            }
        });
        let documents = lists::document_lines(lang, d);
        if !documents.is_empty() {
            let room = Stack::new().id_salt("package_summary_documents").indent(2).fill_width();
            room.scroll(Scroll::vertical()).room_height(DOCUMENTS_ROOM).show(ui, |ui, _| {
                lines(ui, "package_summary_document", documents.clone());
            });
        }
        check(app, ui, d, "instructions", "Create Printing Instructions", true);
    });
}

/// Printing Instructions: who to contact and what to do. Enter in a field of several lines makes a new line.
pub(super) fn instructions(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    // The opening document is part of the dialog: a refused change of the active document keeps the draft.
    let doc = d.fields.get("doc").and_then(Value::as_u64);
    let live = app.session.active().map(|st| (st.uid, st.identity_epoch));
    Stack::new().id_salt(("printing_instructions", doc, live)).fill_width().show(ui, |ui, _| {
        FieldGroup::new(tr(app, "Printing Instructions")).show(ui, |ui, _| {
            for (key, label, lines) in INSTRUCTION_FIELDS {
                text_field(app, ui, d, key, label, lines);
            }
        });
        status(app, ui, d);
    });
    None
}

/// Package Publication: where the package goes and what goes in.
pub(super) fn publication(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let mut choose_location = false;
    Stack::new().id_salt("package_publication").fill_width().show(ui, |ui, _| {
        text_field(app, ui, d, "location", "Location:", 1);
        choose_location |= Button::new(tr(app, "Choose…")).id_salt("package_choose_location").show(ui).clicked();
        text_field(app, ui, d, "folder", "Folder Name:", 1);
        check(app, ui, d, "copyFonts", "Copy Fonts", true);
        check(app, ui, d, "copyLinks", "Copy Linked Graphics", true);
        let copies = d.b("copyLinks");
        check(app, ui, d, "updateLinks", "Update Graphic Links In Package", copies);
        check(app, ui, d, "includeHidden", "Include Fonts and Links From Hidden and Non-Printing Content", true);
        check(app, ui, d, "idml", "Include IDML", true);
        check(app, ui, d, "pdf", "Include PDF (Print)", true);
        // The PDF's preset, under the check box of the PDF.
        Stack::new().id_salt("package_pdf_preset_row").indent(2).fill_width().show(ui, |ui, _| pdf_preset(app, ui, d));
        check(app, ui, d, "documentHyphenation", "Use Document Hyphenation Exceptions Only", true);
        let report = has_instructions(d);
        check(app, ui, d, "viewReport", "View Report", report);
        status(app, ui, d);
    });
    if choose_location {
        super::choose_location(app, d);
    }
    None
}

fn pdf_preset(app: &DesignApp, ui: &mut Ui, d: &mut Dialog) {
    let (name, on) = (tr(app, "PDF Preset:"), d.b("pdf"));
    let mut picked = None;
    Field::new(name.clone()).id_salt("package_pdf_preset_field").enabled(on).show(ui, |ui, _| {
        let stored = of_document(d) && app.session.active().is_some_and(|st| st.doc.settings.output.pdf_export.is_some());
        let document = stored.then(|| Entry::new(DOCUMENT_SETTINGS.to_owned(), tr(app, DOCUMENT_SETTINGS)));
        let presets = crate::pdf_presets::listed(app).into_iter().map(|p| Entry::new(p.name.clone(), crate::pdf_presets::label(app, &p)));
        let entries: Vec<_> = document.into_iter().chain(presets).collect();
        let out = Select::new(name.clone(), Bind::given(d.s("pdfPreset")), &entries).id_salt("package_pdf_preset").enabled(on).show(ui);
        picked = out.events.committed().cloned().or(picked.take());
    });
    if let Some(preset) = picked {
        d.fields.insert("pdfPreset".into(), json!(preset));
    }
}

/// Why the dialog was refused or the package not made. It takes the focus when [`FOCUS_STATUS`] asks for it.
fn status(app: &DesignApp, ui: &mut Ui, d: &mut Dialog) {
    let status = d.s("status");
    if status.is_empty() {
        return;
    }
    let shown =
        SelectableText::new(tr(app, "Status"), &status).multiline().tone(Tone::Bad).sizing(Sizing::FillWidth).id_salt("package_status").show(ui);
    // A measuring run moves no focus, so the request waits for the run that is shown.
    let left = d.fields.get(FOCUS_STATUS).and_then(Value::as_u64).unwrap_or(0);
    if left > 0 && focus::request(ui.ctx(), FocusTarget::Id(shown.id)) {
        d.fields.insert(FOCUS_STATUS.into(), json!(left - 1));
        ui.ctx().request_repaint();
    }
}
