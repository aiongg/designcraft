//! `links.info`: everything the Links panel shows about one row.

use serde_json::Value;

use super::{LinkSelector, asset_row, graphic_asset, item_asset, link_selector, linked_story, story_row, with_session_checks};
use crate::{Result, Session};

const ID: &str = "links.info";

/// The row `links.list` with `details` gives for one graphic or text file; for an item, with the
/// use that is its own. Only that link's file is looked at.
pub(super) fn info(s: &mut Session, p: &Value) -> Result<Value> {
    let selector = link_selector(p, ID)?;
    with_session_checks(s, |of, checks| match selector {
        LinkSelector::Asset(id) => Ok(asset_row(of, graphic_asset(of.d, id, ID)?, Some(checks), true)),
        LinkSelector::Item(id) => {
            let mut row = asset_row(of, item_asset(of.d, id, ID)?, Some(checks), true);
            if let Some(uses) = row.get_mut("uses").and_then(Value::as_array_mut) {
                uses.retain(|u| u.get("id").and_then(Value::as_u64) == Some(id.0));
            }
            Ok(row)
        }
        LinkSelector::Story(id) => {
            let (st, link) = linked_story(of.d, id, ID)?;
            Ok(story_row(of, st, link, Some(checks), true))
        }
    })
}
