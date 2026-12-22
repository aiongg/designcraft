//! `passThrough`: the printer gets the PDF as Export PDF makes it and does the colour work itself.

use serde_json::Value;

use super::bool_opt;
use crate::Result;
use crate::cmd::bad;

/// Whether a value of a setting makes DesignCraft change the pages.
type Changes = fn(&Value) -> bool;

fn on(v: &Value) -> bool {
    v.as_bool() == Some(true)
}

/// The settings that convert the pages' colours or draw the pages, by key (a member of an object after a dot), each with
/// the values that do. `passThrough` refuses them, in this order. A setting that shapes the PDF itself (marks, slug, the
/// standard, compression, fonts), chooses its pages or puts them on sheets (paper, scale, tiles, thumbnails) doesn't belong
/// here: the colours and vectors of the pages stay as they are.
const NEEDS_APP_PAGES: &[(&str, Changes)] = &[
    // Colour.
    ("colorMode", |v| v != "unchanged"),
    ("grayscale", on),
    ("colorManagement.handling", |v| v == "app"),
    ("colorManagement.source", |v| v == "proof"),
    ("colorManagement.profile", |v| v != ""),
    ("colorManagement.preserveRgb", on),
    ("colorManagement.preserveCmyk", on),
    ("output.conversion", |v| v != "none"),
    // Separations, inks and film.
    ("simulateOverprint", on),
    ("flip", |v| v != "none"),
    ("negative", on),
    ("inks", |v| v.as_array().is_some_and(|inks| !inks.is_empty())),
    ("allSpotsToProcess", on),
    ("trapping", |v| v != "off"),
    // Bitmaps.
    ("asBitmap", on),
];

/// The value at `key` of `p`, unless it is null.
fn at<'a>(p: &'a Value, key: &str) -> Option<&'a Value> {
    key.split('.').try_fold(p, |value, member| value.get(member)).filter(|value| !value.is_null())
}

/// `passThrough` of command `id`'s parameters. With it on, a setting that needs the pages changed is refused.
pub(super) fn parse(id: &str, p: &Value) -> Result<bool> {
    let pass_through = bool_opt(id, p, "passThrough", false)?;
    let conflict = NEEDS_APP_PAGES.iter().find(|(key, changes)| at(p, key).is_some_and(changes));
    match conflict {
        Some((key, _)) if pass_through => Err(bad(id, format!("`{key}` needs DesignCraft to change the pages; turn `passThrough` off"))),
        _ => Ok(pass_through),
    }
}

/// The parameters of `file.print` that a job with `passThrough` leaves out, for the Print dialog; one may come twice.
pub fn print_app_page_keys() -> impl Iterator<Item = &'static str> {
    NEEDS_APP_PAGES.iter().filter_map(|(key, _)| key.split('.').next())
}
