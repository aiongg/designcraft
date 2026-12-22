//! Which pages share a spread.

use super::super::{CommandSpec, Result, Value, bad, cmd, has_doc, json, ok};

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "layout.pages.toSpread",
            "Add Page to Spread",
            ["Layout", "Pages"],
            None,
            "{page (1-based), spread (0-based)} — the page joins that spread (up to 10 pages; the spread stops shuffling)",
            has_doc,
            |s, p| {
                let page =
                    p.get("page").and_then(Value::as_u64).filter(|n| *n >= 1).ok_or_else(|| bad("layout.pages.toSpread", "missing page"))? as usize;
                let spread = p.get("spread").and_then(Value::as_u64).ok_or_else(|| bad("layout.pages.toSpread", "missing spread"))? as usize;
                s.edit(|d, _| {
                    d.page_to_spread(page - 1, spread)?;
                    Ok(json!({"spreads": d.spreads.len()}))
                })
            }
        ),
        cmd!(
            "layout.pages.splitSpread",
            "Split Spread into Single Pages",
            ["Layout", "Pages"],
            None,
            "{spread?: 0-based, page?: 1-based page (its spread, instead of `spread`)} → {spreads} — every page of the spread becomes a spread of its own, keeping its side, margins, objects and ruler guides; facing pages stay on, and the new spreads stop shuffling. PDF export of pages then has the bleed on all four sides",
            has_doc,
            |s, p| {
                // Absent or null is no selector; a value that isn't a whole number is refused, not ignored.
                let index = |key: &str| -> Result<Option<usize>> {
                    match p.get(key) {
                        None | Some(Value::Null) => Ok(None),
                        Some(v) => v
                            .as_u64()
                            .and_then(|n| usize::try_from(n).ok())
                            .map(Some)
                            .ok_or_else(|| bad("layout.pages.splitSpread", format!("{key} must be a whole number in range"))),
                    }
                };
                let page = index("page")?;
                if page == Some(0) {
                    return Err(bad("layout.pages.splitSpread", "page is 1-based"));
                }
                let spread = index("spread")?;
                s.edit(|d, _| {
                    let si = match (page, spread) {
                        (Some(n), _) => d.page_loc(n - 1).ok_or_else(|| bad("layout.pages.splitSpread", "no such page"))?.0,
                        (None, Some(si)) => si,
                        (None, None) => return Err(bad("layout.pages.splitSpread", "missing spread or page")),
                    };
                    d.split_spread(si).map_err(|e| bad("layout.pages.splitSpread", e.to_string()))?;
                    Ok(json!({"spreads": d.spreads.len()}))
                })
            }
        ),
        cmd!(
            "layout.spreadShuffle",
            "Allow Selected Spread to Shuffle",
            ["Layout", "Pages"],
            None,
            "{spread (0-based), allow: bool} — off keeps the spread's pages together when pages are added or removed",
            has_doc,
            |s, p| {
                let si = p.get("spread").and_then(Value::as_u64).unwrap_or(0) as usize;
                let allow = p.get("allow").and_then(Value::as_bool).unwrap_or(true);
                s.edit(|d, _| {
                    let sp = d.spreads.get_mut(si).ok_or_else(|| bad("layout.spreadShuffle", "no such spread"))?;
                    std::sync::Arc::make_mut(sp).allow_shuffle = allow;
                    if allow {
                        d.repaginate();
                    }
                    ok()
                })
            }
        ),
    ]
}
