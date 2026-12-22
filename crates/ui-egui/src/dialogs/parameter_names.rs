//! What the engine says, in the words of a dialog: the engine calls its parameters by their ids, in backquotes, the dialog by the
//! names of its rows. Print and Print Booklet show the engine's texts this way; their `names` modules say which parameter is
//! which row.

use craft_ui::patterns::form_dialogs::Param;

/// Before the name of the preset that a refused value comes from.
const FROM_PRESET: &str = " (from the print preset `";

/// The words the engine puts right before a quoted name or value that isn't a parameter: a layout, an ink, a printer, what was
/// typed. Such a word is the user's and may read like a parameter. A new text of the engine that quotes one after another word
/// adds that word here.
const BEFORE_VALUES: [&str; 20] = [
    "binding",
    "field",
    "into",
    "key",
    "layout",
    "named",
    "names",
    "option",
    "orientation",
    "page",
    "paper",
    "preset",
    "printer",
    "profile",
    "range",
    "set",
    "setting",
    "size",
    "type",
    "variant",
];

/// The engine's text `why` with each parameter it quotes under the name that `name` gives it. `plain` gives the text around the
/// quoted words. A quoted word stays as it is when it has no name, or when it is a value: after one of [`BEFORE_VALUES`], right
/// after another quoted word, or in double quotes.
pub(super) fn in_words(why: &str, name: impl Fn(&str) -> Option<String>, plain: impl Fn(&str) -> String) -> String {
    let (said, preset) = why.split_at(why.rfind(FROM_PRESET).unwrap_or(why.len()));
    let mut out = String::new();
    let mut left = said;
    let mut after_quoted = false;
    while let Some((before, rest)) = left.find(['`', '"']).map(|at| left.split_at(at))
        && let Some((quoted, after)) = quoted_word(rest)
    {
        out.push_str(&plain(before));
        let parameter = quoted.strip_prefix('`').and_then(|quoted| quoted.strip_suffix('`')).filter(|_| !is_value(before, after_quoted));
        // Also with the value it should have, as in `separateJobs: false`.
        let named = parameter.and_then(|parameter| {
            let (key, value) = parameter.split_at(parameter.find(": ").unwrap_or(parameter.len()));
            Some(name(key)? + value)
        });
        out.push_str(named.as_deref().unwrap_or(quoted));
        left = after;
        after_quoted = true;
    }
    out.push_str(&plain(left));
    out.push_str(preset);
    out
}

/// The quoted word that `text` starts with, and what follows it. Double quotes hold JSON, which may escape one.
fn quoted_word(text: &str) -> Option<(&str, &str)> {
    let quote = text.chars().next()?;
    let mut escaped = false;
    let (end, _) = text.char_indices().skip(1).find(|&(_, c)| {
        let ends = c == quote && !escaped;
        escaped = quote == '"' && c == '\\' && !escaped;
        ends
    })?;
    Some(text.split_at(end + quote.len_utf8()))
}

/// Whether the word quoted after the text `before` is a value; `after_quoted` when another quoted word stands before that text.
fn is_value(before: &str, after_quoted: bool) -> bool {
    let before = before.trim_end();
    let word = before.rsplit(|c: char| !c.is_alphanumeric()).next().unwrap_or_default();
    BEFORE_VALUES.contains(&word) || (after_quoted && before.is_empty())
}

/// The label of each of the `rows` that has one, by its key.
pub(super) fn of_rows(rows: impl IntoIterator<Item = Param>) -> Vec<(String, String)> {
    rows.into_iter().map(|row| (row.key, row.label.as_str().to_owned())).filter(|(_, label)| !label.is_empty()).collect()
}

/// The label of a row as a name within a sentence.
pub(super) fn without_colon(label: &str) -> String {
    label.trim_end_matches([':', '：']).trim_end().to_owned()
}
