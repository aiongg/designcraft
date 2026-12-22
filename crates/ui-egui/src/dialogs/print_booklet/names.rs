//! What the engine says about a booklet, in the words of the dialog: the engine calls its parameters and the booklet types by
//! their ids, the dialog by the names of its rows.

use super::{KINDS, setup};
use crate::DesignApp;
use crate::dialogs::{Dialog, parameter_names};
use crate::i18n::tr;

/// The parameters without a row of their own in the dialog, by the names the Summary and "Print Settings…" have for them.
const SETTINGS: [(&str, &str); 12] = [
    ("margins", "Margins"),
    ("marks", "Marks:"),
    ("bleed", "Bleed:"),
    ("colorMode", "Color:"),
    ("grayscale", "Color:"),
    ("collate", "Collate"),
    ("sequence", "Sequence:"),
    ("reverseOrder", "Reverse Order"),
    ("printBlankPages", "Print Blank Pages"),
    ("layers", "Print Layers:"),
    ("nonPrinting", "Print Non-printing Objects"),
    ("guides", "Print Visible Guides and Baseline Grids"),
];

/// The engine's text `why` with each parameter it quotes, and each booklet type, under its name in the dialog of the draft `d`, in
/// the interface language. A quoted word that nothing in the dialog is named for stays as it is.
pub(super) fn in_words(app: &DesignApp, d: &Dialog, why: &str) -> String {
    let lang = app.ui.language.as_str();
    let rows = if why.contains('`') { setup::row_names(app, d) } else { Vec::new() };
    let name = |key: &str| {
        let of_row = rows.iter().find(|(row, _)| row == key).map(|(_, name)| name.as_str());
        let name = of_row.or_else(|| SETTINGS.iter().find(|(setting, _)| *setting == key).map(|(_, name)| tr(lang, name)))?;
        Some(parameter_names::without_colon(name))
    };
    let types = |text: &str| KINDS.iter().fold(text.to_owned(), |text, (id, _)| text.replace(id, &setup::kind_name(lang, id)));
    parameter_names::in_words(why, name, types)
}
