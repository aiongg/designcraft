//! Pages on hidden spreads, which exports that write page by page or spread by spread leave out.

use super::{Result, Value, bad, json};

/// Why an export of pages that are all on hidden spreads is refused.
pub(crate) const ONLY_HIDDEN: &str = "every page of the range is on a hidden spread";

/// `pages` (0-based; every page of `d` without a list) for a path that writes them: without those
/// on hidden spreads, and how many that leaves out. Command `id` refuses when it leaves none.
pub(super) fn without_hidden(id: &str, d: &designcraft_doc::Document, pages: Option<Vec<usize>>) -> Result<(Option<Vec<usize>>, usize)> {
    match d.visible_pages(pages.as_deref()) {
        (_, 0) => Ok((pages, 0)),
        (kept, _) if kept.is_empty() => Err(bad(id, ONLY_HIDDEN)),
        (kept, skipped) => Ok((Some(kept), skipped)),
    }
}

/// `result` of an export, saying how many pages on hidden spreads were left out, if any.
pub(crate) fn with_skipped(mut result: Value, skipped: usize) -> Value {
    if skipped > 0 {
        result["skippedHidden"] = json!(skipped);
    }
    result
}
