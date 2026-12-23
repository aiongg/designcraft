//! Type › Insert Break Character: `text.insertBreak`.

use designcraft_doc::CellAddr;
use designcraft_doc::story::{
    COLUMN_BREAK, DISCRETIONARY_LINE_BREAK, EVEN_PAGE_BREAK, FORCED_LINE_BREAK, FRAME_BREAK, ODD_PAGE_BREAK, PAGE_BREAK, is_break_char,
};

use super::{Result, Session, Value, bad, edit, json, str_param};
use crate::EngineError;

/// The break characters, in the order of the Insert Break Character menu: the `kind`
/// `text.insertBreak` takes, the character and its English name.
pub const BREAKS: [(&str, char, &str); 8] = [
    ("column", COLUMN_BREAK, "Column Break"),
    ("frame", FRAME_BREAK, "Frame Break"),
    ("page", PAGE_BREAK, "Page Break"),
    ("oddPage", ODD_PAGE_BREAK, "Odd Page Break"),
    ("evenPage", EVEN_PAGE_BREAK, "Even Page Break"),
    ("paragraph", '\n', "Paragraph Return"),
    ("forcedLine", FORCED_LINE_BREAK, "Forced Line Break"),
    ("discretionaryLine", DISCRETIONARY_LINE_BREAK, "Discretionary Line Break"),
];

/// Why a break is refused: a column, frame or page break where text doesn't flow through frames, any in the endnote frame.
pub const NO_BREAK_HERE: &str = "A break character can't be inserted here.";

/// The `notApplied` reason of a column break in a footnote.
pub const FOOTNOTE_NOT_SPLIT: &str = "footnotes do not split";

/// Whether the text at the caret takes the break `ch`. The endnote frame takes none: its text is
/// made from the endnotes again after each edit. A column, frame or page break needs a place where
/// it has an effect: in a story's own text it moves the text after it on, in a body cell of a table
/// there it sets the row's Start Row. Text on paths alone, header and footer rows and nested tables have
/// none. A footnote takes the column break alone, which says where the footnote splits.
fn takes_break(s: &Session, ch: char) -> Result<bool> {
    let st = s.doc()?;
    // Without an insertion point the insertion itself says what is missing.
    let Some(t) = st.selection.text else { return Ok(true) };
    if st.doc.endnote_story == Some(t.story) {
        return Ok(false);
    }
    if !is_break_char(ch) {
        return Ok(true);
    }
    if in_footnote(t.cell) {
        return Ok(ch == COLUMN_BREAK);
    }
    Ok(!crate::cmd::edit::story_on_path(&st.doc, t.story) && (t.cell.is_none() || crate::cmd::table::caret_row_takes_start(s)))
}

fn in_footnote(cell: Option<CellAddr>) -> bool {
    cell.is_some_and(|c| c.footnote_id().is_some())
}

pub(super) fn insert_break(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "text.insertBreak";
    let kind = str_param(p, "kind").ok_or_else(|| bad(CMD, "missing kind"))?;
    let &(_, ch, name) = BREAKS.iter().find(|(k, ..)| *k == kind).ok_or_else(|| bad(CMD, format!("unknown break kind `{kind}`")))?;
    if !takes_break(s, ch)? {
        return Err(EngineError::Other(NO_BREAK_HERE.into()));
    }
    let done = edit::insert(s, &json!({"text": ch.to_string(), "raw": true}))?;
    // A table row's Start Row was set; nothing went into the text.
    if done.get("startRow").is_some() {
        return Ok(done);
    }
    let st = s.doc()?;
    // The insertion can add a return before or after the character; the caret is past both.
    let offset = st.selection.text.and_then(|t| st.doc.text_story(t.story, t.cell)?.text.get(..t.focus)?.rfind(ch));
    let mut out = json!({"inserted": name, "offset": offset});
    if ch == DISCRETIONARY_LINE_BREAK && st.doc.composition_revision() < 2 {
        out["notApplied"] = json!([{"reason": "composition revision 1"}]);
    }
    // Composition sets a footnote whole in its reference's column.
    if ch == COLUMN_BREAK && in_footnote(st.selection.text.and_then(|t| t.cell)) {
        out["notApplied"] = json!([{"reason": FOOTNOTE_NOT_SPLIT}]);
    }
    Ok(out)
}
