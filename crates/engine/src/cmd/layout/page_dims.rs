//! The page sizes the layout commands take, and the warning for very large ones.

use designcraft_doc::{LARGE_PAGE_SIDE, MAX_PAGE_SIDE};

use super::{Result, Value, bad, json};

/// The code in `warnings` for a page over 200 in on a side.
const OVER_200_IN: &str = "pageSizeOver200in";

/// Parses a page `width` or `height` parameter in points.
pub(super) fn parse_page_dim(id: &str, p: &Value, key: &str) -> Result<Option<f64>> {
    let Some(v) = p.get(key) else { return Ok(None) };
    let x = v
        .as_f64()
        .filter(|x| *x > 0.0 && *x <= MAX_PAGE_SIDE)
        .ok_or_else(|| bad(id, format!("{key}: page size out of range (0 < size ≤ 216 in)")))?;
    Ok(Some(x))
}

/// `result` with the `warnings` for giving pages the size `w` × `h`; a side not given is not judged.
pub(super) fn with_size_warnings(result: Value, w: Option<f64>, h: Option<f64>) -> Value {
    let mut out = if result.is_object() { result } else { json!({}) };
    let large = [w, h].into_iter().flatten().any(|side| side > LARGE_PAGE_SIDE);
    out["warnings"] = if large { json!([OVER_200_IN]) } else { json!([]) };
    out
}
