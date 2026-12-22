//! Island spreads: spreads of several pages that don't shuffle, whose labels stand in brackets.

use std::ops::Range;

use designcraft_doc::{Document, Spread};

use super::spread_label;
use crate::DesignApp;

pub(super) fn is_island(sp: &Spread) -> bool {
    !sp.allow_shuffle && sp.pages.len() > 1
}

/// A document spread's label as the panel shows it.
pub(super) struct ShownLabel {
    pub text: String,
    /// The characters of `text` that stand for the targeted page.
    pub target: Option<Range<usize>>,
    /// Its accessible name, when that is not `text`.
    pub spoken: Option<String>,
}

/// The label of spread `si`, with the page `target` marked in it ([`spread_label`]).
pub(super) fn shown_label(app: &DesignApp, doc: &Document, si: usize, target: Option<usize>) -> ShownLabel {
    let sp = doc.spreads.get(si);
    let (text, target) = spread_label(app, doc, (doc.first_page_of_spread(si), sp.map_or(0, |sp| sp.pages.len())), target);
    if sp.is_none_or(|sp| !is_island(sp)) {
        return ShownLabel { text, target, spoken: None };
    }
    let spoken = crate::i18n::tr(&app.ui.language, "Island spread, pages {labels}").replace("{labels}", &text);
    // The bracket before them moves the characters on by one.
    let target = target.map(|chars| chars.start.saturating_add(1)..chars.end.saturating_add(1));
    ShownLabel { text: format!("[{text}]"), target, spoken: Some(spoken) }
}
