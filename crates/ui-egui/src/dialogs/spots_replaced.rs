//! Spot colors replaced: the alert naming the document's swatches that took the colour of a placed graphic's spot ink of
//! the same name (Preferences › General, off by default).

use super::Dialog;
use super::framework::Form;
use crate::DesignApp;
use crate::i18n::tr;
use craft_ui_widgets::contract::{Props as _, Show as _, ShowContainer as _};
use craft_ui_widgets::display::Text;
use craft_ui_widgets::layout_components::Stack;
use craft_ui_widgets::runtime::focus::Initial;
use egui::Ui;
use serde_json::{Value, json};

pub(crate) const ID: &str = "spotColorsReplaced";
/// A translation key.
pub(crate) const TITLE: &str = "Spot colors replaced";

/// The draft: `names`, the swatches.
pub(crate) const FORM: Form = Form::new(form).width(440.0).initial_focus(Initial::Default).fixed_size();

/// The most swatches the alert names; it counts the rest.
const MOST_NAMES: usize = 12;
/// The most characters of a name it shows: the names come from placed files.
const MOST_CHARS: usize = 60;

/// The swatches `result`, a command's, says were replaced.
pub(crate) fn replaced(result: &Value) -> Vec<String> {
    let names = result.get("spots").and_then(|spots| spots.get("replaced")).and_then(Value::as_array);
    names.into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// The alert for `names`, which it announces as it opens.
pub(crate) fn dialog(lang: &str, names: &[String]) -> Dialog {
    let mut d = Dialog::new(ID, json!({}));
    add(lang, &mut d, names);
    d
}

/// Adds `names` to the alert `d`, which hasn't opened yet.
pub(crate) fn add(lang: &str, d: &mut Dialog, names: &[String]) {
    let mut all = held(d);
    for name in names {
        if !all.contains(name) {
            all.push(name.clone());
        }
    }
    d.fields.insert("status".into(), json!(format!("{}: {}", tr(lang, TITLE), lines(lang, &all).join(", "))));
    d.fields.insert("names".into(), json!(all));
    d.announce_status = true;
}

fn held(d: &Dialog) -> Vec<String> {
    d.fields.get("names").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// `names` a line each, up to [`MOST_NAMES`], then how many more there are.
fn lines(lang: &str, names: &[String]) -> Vec<String> {
    let more = names.len().saturating_sub(MOST_NAMES);
    let more = (more > 0).then(|| tr(lang, "and {n} more").replace("{n}", &more.to_string()));
    names.iter().take(MOST_NAMES).map(|name| one_line(name)).chain(more).collect()
}

/// `name` on one line, cut to [`MOST_CHARS`].
fn one_line(name: &str) -> String {
    let spaced: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let line = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut cut: String = line.chars().take(MOST_CHARS).collect();
    if cut.len() < line.len() {
        cut.push('…');
    }
    crate::rtl::isolate(&cut)
}

fn form(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    Stack::new().id_salt("spots_replaced").fill_width().show(ui, |ui, _| {
        for line in lines(&app.ui.language, &held(d)) {
            Text::new(line).show(ui);
        }
    });
    None
}
