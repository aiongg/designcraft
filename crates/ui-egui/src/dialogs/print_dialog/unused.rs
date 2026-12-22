//! Rows the job has no use for: they keep their values and stand disabled, with the reason.

use craft_ui::patterns::form_dialogs::Param;

/// `rows` with those whose key is `unused` disabled. `why`, in the interface language, is their hover text and stands as a
/// line under each run of them; the lines' keys start with `id`.
pub(super) fn dim(rows: Vec<Param>, id: &str, why: &str, unused: impl Fn(&str) -> bool) -> Vec<Param> {
    let mut out: Vec<Param> = Vec::with_capacity(rows.len() + 2);
    let mut after_unused = false;
    for row in rows {
        let off = unused(&row.key);
        if after_unused && !off {
            out.push(Param::content_line(format!("{id}{}", out.len()), why.to_owned()));
        }
        after_unused = off;
        out.push(if off { row.disabled().tooltip(why.to_owned()) } else { row });
    }
    if after_unused {
        out.push(Param::content_line(format!("{id}{}", out.len()), why.to_owned()));
    }
    out
}
