//! Links Panel Options (`linksOptions`), from the Links panel's menu: the height of the rows, where thumbnails show and
//! which columns the list has. `links.panelOptions` with parameters sets the same without the dialog.
//!
//! They are preferences of the app, not of a document: neither way is an undo step, and both work without a document.

use super::Dialog;
use super::framework::{Form, body_room};
use crate::panels::properties::RowSize;
use crate::panels::properties::links_columns::{Column, layout, shown};
use crate::{DesignApp, UiState};
use craft_behavior::ColumnKey;
use craft_ui_panels::sections::GroupBox;
use craft_ui_widgets::choice::{Checkbox, Radio, RadioGroup};
use craft_ui_widgets::contract::{Bind, ColumnLayout, Props as _, Scroll, Show as _, ShowContainer as _, TooltipSpec};
use craft_ui_widgets::layout_components::{Row, Stack};
use egui::Ui;
use serde_json::{Map, Value, json};

/// The dialog's id.
pub(crate) const ID: &str = "linksOptions";
/// The dialog's title (an i18n key).
pub(crate) const TITLE: &str = "Links Panel Options";
/// The dialog's form. Reset sets the controls and keeps the dialog open.
pub(crate) const FORM: Form = Form { actions: &[("Reset", RESET)], ..Form::new(form).width(380.0) };

const CMD: &str = "links.panelOptions";

/// The draft fields, the first three named as the command's parameters.
const ROW_SIZE: &str = "rowSize";
const THUMB_NAME: &str = "thumbName";
const THUMB_INFO: &str = "thumbInfo";
/// Set by the Reset button; the form acts on it in its next pass.
const RESET: &str = "reset";

/// The columns stand in stacks of this many, side by side.
const COLUMNS_IN_STACK: usize = 5;

/// The draft field of `column`'s check.
fn column_field(column: Column) -> String {
    format!("column.{}", column.id())
}

/// What the dialog and the command set.
struct Options {
    row_size: RowSize,
    thumb_name: bool,
    thumb_info: bool,
    columns: ColumnLayout,
}

impl Options {
    fn of(ui: &UiState) -> Self {
        Options {
            row_size: ui.links_row_size,
            thumb_name: ui.links_thumb_name,
            thumb_info: ui.links_thumb_info,
            columns: layout(ui.links_columns.as_ref()),
        }
    }

    fn apply(self, ui: &mut UiState) {
        ui.links_views.drop_hidden_sorts(&self.columns);
        ui.links_row_size = self.row_size;
        ui.links_thumb_name = self.thumb_name;
        ui.links_thumb_info = self.thumb_info;
        ui.links_columns = (self.columns != layout(None)).then_some(self.columns);
    }

    /// The dialog's draft.
    fn fields(&self) -> Map<String, Value> {
        let mut fields = Map::new();
        fields.insert(ROW_SIZE.into(), json!(self.row_size.id()));
        fields.insert(THUMB_NAME.into(), json!(self.thumb_name));
        fields.insert(THUMB_INFO.into(), json!(self.thumb_info));
        for column in Column::ALL {
            fields.insert(column_field(column), json!(!self.columns.hidden.contains(&column.key())));
        }
        fields
    }
}

/// `links.panelOptions {rowSize?, thumbName?, thumbInfo?, columns?}`: opens the dialog when `p` names nothing, else sets
/// what it names, all of it or nothing.
pub(crate) fn run(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let given = match p {
        Value::Null => None,
        Value::Object(given) => Some(given).filter(|given| !given.is_empty()),
        _ => return Err(format!("{CMD}: the parameters must be an object")),
    };
    let mut options = Options::of(&app.ui);
    let Some(given) = given else {
        super::replace_dialog(app, Dialog::new(ID, Value::Object(options.fields())));
        return Ok(Value::Null);
    };
    let flag = |key: &str, value: &Value| value.as_bool().ok_or_else(|| format!("{CMD}: `{key}` must be true or false"));
    for (key, value) in given {
        match key.as_str() {
            ROW_SIZE => {
                let size = value.as_str().and_then(RowSize::parse);
                options.row_size = size.ok_or_else(|| format!("{CMD}: `{ROW_SIZE}` must be \"small\", \"regular\" or \"large\""))?;
            }
            THUMB_NAME => options.thumb_name = flag(key, value)?,
            THUMB_INFO => options.thumb_info = flag(key, value)?,
            "columns" => options.columns = arranged(&options.columns, value)?,
            _ => return Err(format!("{CMD}: unknown parameter `{key}`; the command takes: rowSize, thumbName, thumbInfo, columns")),
        }
    }
    let result = json!({
        "rowSize": options.row_size.id(),
        "thumbName": options.thumb_name,
        "thumbInfo": options.thumb_info,
        "columns": shown(&options.columns),
    });
    options.apply(&mut app.ui);
    Ok(result)
}

/// `current` showing the columns `ids` lists, in that order. The others are hidden behind them in the order they had,
/// and every width stays.
fn arranged(current: &ColumnLayout, ids: &Value) -> Result<ColumnLayout, String> {
    let list = || format!("{CMD}: `columns` must be a list of column ids");
    let mut order: Vec<ColumnKey> = Vec::new();
    for id in ids.as_array().ok_or_else(list)? {
        let id = id.as_str().ok_or_else(list)?;
        let Some(column) = Column::ALL.into_iter().find(|column| column.id() == id) else {
            let known = Column::ALL.map(Column::id).join(", ");
            return Err(format!("{CMD}: `columns` has no column `{id}`; the columns are: {known}"));
        };
        if order.contains(&column.key()) {
            return Err(format!("{CMD}: `columns` lists `{id}` twice"));
        }
        order.push(column.key());
    }
    if !order.contains(&Column::Name.key()) {
        return Err(format!("{CMD}: `columns` must list `name`: the Name column always shows"));
    }
    let hidden: Vec<ColumnKey> = current.order.iter().filter(|key| !order.contains(key)).cloned().collect();
    order.extend(hidden.iter().cloned());
    Ok(ColumnLayout { order, widths: current.widths.clone(), hidden })
}

/// Acts on a pressed Reset, then gives the draft the current value of every field it lacks (`ui.dialog.open` opens the
/// dialog without any).
fn settle(app: &DesignApp, d: &mut Dialog) {
    if d.fields.remove(RESET).is_some_and(|pressed| pressed == true) {
        d.fields.extend(Options::of(&UiState::default()).fields());
    }
    for (key, value) in Options::of(&app.ui).fields() {
        d.fields.entry(key).or_insert(value);
    }
}

/// OK: the columns keep the order and the widths the user gave them.
pub(crate) fn confirm(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    settle(app, &mut d);
    let mut options = Options::of(&app.ui);
    options.row_size = RowSize::parse(&d.s(ROW_SIZE)).unwrap_or(options.row_size);
    options.thumb_name = d.b(THUMB_NAME);
    options.thumb_info = d.b(THUMB_INFO);
    let hidden = |key: &&ColumnKey| Column::of(key).is_some_and(|column| column != Column::Name && !d.b(&column_field(column)));
    options.columns.hidden = options.columns.order.iter().filter(hidden).cloned().collect();
    options.apply(&mut app.ui);
    Ok(Value::Null)
}

/// A check box over the draft field `key`.
fn check(ui: &mut Ui, d: &mut Dialog, key: &str, label: String) {
    let mut on = d.b(key);
    let out = Checkbox::new(Bind::given(on)).label(label).id_salt(("links_options_check", key.to_owned())).show(ui);
    for event in out.events {
        event.apply(&mut on);
    }
    if on != d.b(key) {
        d.fields.insert(key.into(), json!(on));
    }
}

fn form(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    settle(app, d);
    let lang = app.ui.language.clone();
    let tr = |s: &str| crate::i18n::tr(&lang, s).to_owned();
    Stack::new().id_salt("links_options").fill_width().scroll(Scroll::vertical()).room_height(body_room(ui)).show(ui, |ui, _| {
        GroupBox::new(tr("Row Size"), None).id_salt("links_options_rows").show(ui, |ui, _| {
            let before = d.s(ROW_SIZE);
            let picked = RadioGroup::new(tr("Row Size"), Bind::given(before.clone())).id_salt("links_options_row_size").show(ui, |ui, _| {
                Row::new().id_salt("links_options_row_sizes").show(ui, |ui, _| {
                    for (size, caption) in [(RowSize::Small, "Small"), (RowSize::Regular, "Regular"), (RowSize::Large, "Large")] {
                        Radio::new(size.id().to_owned()).label(tr(caption)).show(ui);
                    }
                });
            });
            let mut next = before.clone();
            for event in picked.output.events {
                event.apply(&mut next);
            }
            if next != before {
                d.fields.insert(ROW_SIZE.into(), json!(next));
            }
        });
        check(ui, d, THUMB_NAME, tr("Show Thumbnail in Name Column"));
        check(ui, d, THUMB_INFO, tr("Show Thumbnail in Link Info Section"));
        GroupBox::new(tr("Show Column"), None).id_salt("links_options_columns").show(ui, |ui, _| {
            Row::new().id_salt("links_options_column_stacks").fill_width().show(ui, |ui, _| {
                for (at, stack) in Column::ALL.chunks(COLUMNS_IN_STACK).enumerate() {
                    Stack::new().id_salt(("links_options_column_stack", at)).show(ui, |ui, _| {
                        for column in stack {
                            // The table's headers use the same context.
                            let title = crate::i18n::tr_context(&lang, column.title(), "links").to_owned();
                            if *column == Column::Name {
                                let reason = tr("The Name column always shows");
                                Checkbox::new(Bind::given(true))
                                    .label(title.clone())
                                    .id_salt("links_options_name")
                                    .enabled(false)
                                    .tooltip(TooltipSpec::new(title).disabled_text(reason.clone()))
                                    .description(reason)
                                    .show(ui);
                            } else {
                                check(ui, d, &column_field(*column), title);
                            }
                        }
                    });
                }
            });
        });
    });
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With no document open: parameters apply all together or not at all, and never open the dialog.
    #[test]
    fn links_panel_options_apply_as_one_or_name_the_key_that_is_wrong() {
        let mut app = DesignApp::new_for_panel_tests(designcraft_engine::Session::new(), crate::Services::default());
        let mut own = layout(None);
        own.order.reverse();
        own.widths = vec![(Column::Name.key(), 140.0)];
        app.ui.links_columns = Some(own.clone());
        let state = |app: &DesignApp| {
            let ui = &app.ui;
            (ui.links_row_size, ui.links_thumb_name, ui.links_thumb_info, ui.links_columns.clone(), ui.dialog.is_some())
        };

        let before = state(&app);
        for (key, value) in [
            ("rowSize", json!("huge")),
            ("rowSize", json!(34)),
            ("rowSize", Value::Null),
            ("thumbName", json!("false")),
            ("thumbInfo", json!(0)),
            ("columns", json!("name")),
            ("columns", json!([])),
            ("columns", json!(["name", 3])),
            ("columns", json!(["name", "rating"])),
            ("columns", json!(["name", "page", "name"])),
            ("columns", json!(["page", "size"])),
            ("rowsize", json!("small")),
        ] {
            let mut params = json!({"rowSize": "small", "thumbName": false, "thumbInfo": false, "columns": ["name"]});
            params[key] = value;
            let error = app.run(CMD, params.clone()).expect_err(&params.to_string());
            assert!(error.contains(&format!("`{key}`")), "{params}: {error}");
            assert_eq!(state(&app), before, "{params}");
        }
        assert!(app.run(CMD, json!(["small"])).is_err());

        let result = app.run(CMD, json!({"rowSize": "small", "columns": ["size", "name"]})).unwrap();
        assert_eq!((app.ui.links_row_size, app.ui.links_thumb_name), (RowSize::Small, true), "only what was given changes");
        assert_eq!(result["columns"], json!(["size", "name"]));
        let now = layout(app.ui.links_columns.as_ref());
        assert_eq!(shown(&now), ["size", "name"]);
        assert_eq!(now.widths, own.widths);
        let rest = |of: &ColumnLayout| of.order.iter().filter(|key| !["size", "name"].map(Some).contains(&key.as_str())).cloned().collect::<Vec<_>>();
        assert_eq!(rest(&now), rest(&own), "the hidden columns keep their order");
        assert!(app.ui.dialog.is_none());
    }
}
