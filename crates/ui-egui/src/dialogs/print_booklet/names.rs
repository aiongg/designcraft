//! What the engine says about a booklet, in the words of the dialog: the engine calls its parameters and the booklet types by
//! their ids, the dialog by the names of its rows.

use super::{KINDS, setup};
use crate::DesignApp;
use crate::dialogs::Dialog;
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

/// Before the name of the preset that a refused value comes from, which is the user's and may read like a parameter.
const FROM_PRESET: &str = " (from the print preset `";

/// The engine's text `why` with each parameter it quotes, and each booklet type, under its name in the dialog of the draft `d`, in
/// the interface language. A quoted word that nothing in the dialog is named for stays as it is.
pub(super) fn in_words(app: &DesignApp, d: &Dialog, why: &str) -> String {
    let lang = app.ui.language.as_str();
    let (said, preset) = why.split_at(why.rfind(FROM_PRESET).unwrap_or(why.len()));
    let rows = if said.contains('`') { setup::row_names(app, d) } else { Vec::new() };
    let name = |key: &str| {
        let of_row = rows.iter().find(|(row, _)| row == key).map(|(_, name)| name.as_str());
        let name = of_row.or_else(|| SETTINGS.iter().find(|(setting, _)| *setting == key).map(|(_, name)| tr(lang, name)))?;
        Some(name.trim_end_matches([':', '：']).trim_end().to_owned())
    };
    let types = |text: &str| KINDS.iter().fold(text.to_owned(), |text, (id, _)| text.replace(id, &setup::kind_name(lang, id)));
    let mut out = String::new();
    let mut left = said;
    while let Some((before, rest)) = left.split_once('`')
        && let Some((quoted, after)) = rest.split_once('`')
    {
        out.push_str(&types(before));
        out.push_str(&name(quoted).unwrap_or_else(|| format!("`{quoted}`")));
        left = after;
    }
    out.push_str(&types(left));
    out.push_str(preset);
    out
}
