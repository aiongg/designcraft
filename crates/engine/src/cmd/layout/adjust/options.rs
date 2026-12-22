//! When a command adjusts the layout and by which rules: its parameters over the document's
//! Layout Adjustment settings, and what it reports.

use designcraft_doc::{Document, LayoutAdjustment};
use serde::Serialize;
use serde_json::{Value, json};

use super::PageBox;
use crate::cmd::layout::{Result, Session, bad};

/// Whether a command that changes pages adjusts the layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AdjustMode {
    Off,
    /// Layout Adjustment is enabled: pages with a page rule follow that instead.
    Automatic,
    /// Asked for with the command, on every page it changes.
    Asked,
}

/// Which change of the page text sizes follow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum FontBasis {
    #[default]
    PageSize,
    MarginBox,
}

impl FontBasis {
    /// The factor for text on a page: the root of the change in area.
    pub(super) fn scale(self, old: &PageBox, new: &PageBox) -> f64 {
        let (a, b) = match self {
            FontBasis::PageSize => (old.bounds, new.bounds),
            FontBasis::MarginBox => (old.margin, new.margin),
        };
        let ratio = |a: f64, b: f64| if a >= 1e-6 && b >= 1e-6 { b / a } else { 1.0 };
        (ratio(a.width(), b.width()) * ratio(a.height(), b.height())).sqrt()
    }
}

/// The rules of one adjustment.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AdjustOptions {
    pub adjust_font_size: bool,
    pub font_limits: Option<(f64, f64)>,
    pub font_basis: FontBasis,
    pub ignore_locks: bool,
    /// How near a line, in points, an edge must be to keep to it.
    pub snap_zone: f64,
    /// Objects other than text frames may change size.
    pub allow_resize: bool,
    pub allow_guides_move: bool,
    pub ignore_guide_alignments: bool,
}

impl From<&LayoutAdjustment> for AdjustOptions {
    fn from(rules: &LayoutAdjustment) -> Self {
        AdjustOptions {
            adjust_font_size: false,
            font_limits: None,
            font_basis: FontBasis::default(),
            ignore_locks: rules.ignore_locks,
            snap_zone: rules.zone(),
            allow_resize: rules.allow_resize,
            allow_guides_move: rules.allow_guides_move,
            ignore_guide_alignments: rules.ignore_guide_alignments,
        }
    }
}

/// What an adjustment did, as the document shows it: after auto-sized frames and flex layouts took
/// their own sizes again. An object counts once, as resized or as moved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Adjusted {
    /// Pages, parent pages included, whose lines changed.
    pub pages: usize,
    /// Objects at another place on their page, at the same size.
    pub moved: usize,
    pub resized: usize,
    /// Stories whose text changed size.
    pub scaled_text: usize,
    pub guides_moved: usize,
    /// Objects on those pages left alone, group members included.
    pub kept_locked: usize,
    pub kept_hidden: usize,
    /// Pasteboard objects moved off a page that reached them.
    pub pasteboard_cleared: usize,
}

/// The `adjustLayout` parameter; without it the document's setting decides.
pub(in crate::cmd::layout) fn adjust_mode(id: &str, p: &Value, d: &Document) -> Result<AdjustMode> {
    Ok(match parse_bool_param(id, p, "adjustLayout")? {
        Some(true) => AdjustMode::Asked,
        Some(false) => AdjustMode::Off,
        None if d.settings.layout_adjustment.enabled => AdjustMode::Automatic,
        None => AdjustMode::Off,
    })
}

/// The rules for a command: the document's, with the ones its parameters name in their place.
pub(in crate::cmd::layout) fn adjust_options(id: &str, p: &Value, d: &Document, font_basis: FontBasis) -> Result<AdjustOptions> {
    let rules = AdjustOptions::from(&d.settings.layout_adjustment);
    let adjust_font_size = parse_bool_param(id, p, "adjustFontSize")?.unwrap_or(false);
    let ignore_locks = parse_bool_param(id, p, "adjustLockedContent")?.unwrap_or(rules.ignore_locks);
    let min_font = parse_font_limit(id, p, "minFontSize", 6.0)?;
    let max_font = parse_font_limit(id, p, "maxFontSize", 324.0)?;
    let font_limits = parse_bool_param(id, p, "fontSizeLimits")?.unwrap_or_else(|| p.get("minFontSize").is_some() || p.get("maxFontSize").is_some());
    if font_limits && min_font > max_font {
        let sent = |key: &str| p.get(key).is_some();
        let msg = match (sent("minFontSize"), sent("maxFontSize")) {
            (false, true) => format!("maxFontSize {max_font} is below the default minFontSize {min_font}; send minFontSize as well"),
            (true, false) => format!("minFontSize {min_font} is above the default maxFontSize {max_font}; send maxFontSize as well"),
            _ => "minFontSize must not exceed maxFontSize".to_string(),
        };
        return Err(bad(id, msg));
    }
    Ok(AdjustOptions { adjust_font_size, font_limits: font_limits.then_some((min_font, max_font)), font_basis, ignore_locks, ..rules })
}

/// A command's result with what its adjustment did as `adjusted`. An automatic adjustment that
/// found no page changed says nothing.
pub(in crate::cmd::layout) fn with_report(result: Value, mode: AdjustMode, adjusted: Option<Adjusted>) -> Value {
    let Some(adjusted) = adjusted.filter(|a| mode == AdjustMode::Asked || a.pages > 0) else { return result };
    let mut out = if result.is_object() { result } else { json!({}) };
    out["adjusted"] = json!(adjusted);
    out
}

/// Layout › Layout Adjustment: reads the document's rules, or sets the ones given.
pub(in crate::cmd::layout) fn adjustment_command(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "layout.adjustment";
    let old = s.doc()?.doc.settings.layout_adjustment;
    let mut new = old;
    for (key, field) in [
        ("enabled", &mut new.enabled),
        ("allowResize", &mut new.allow_resize),
        ("allowGuidesMove", &mut new.allow_guides_move),
        ("ignoreGuideAlignments", &mut new.ignore_guide_alignments),
        ("ignoreLocks", &mut new.ignore_locks),
    ] {
        if let Some(v) = parse_bool_param(ID, p, key)? {
            *field = v;
        }
    }
    if let Some(v) = p.get("snapZone") {
        let zone = v.as_f64().filter(|z| z.is_finite() && *z >= 0.0).ok_or_else(|| bad(ID, "`snapZone` must be 0 to 72 pt"))?;
        new.snap_zone = zone.min(LayoutAdjustment::MAX_SNAP_ZONE);
    }
    if new != old {
        s.edit(|d, _| {
            d.settings.layout_adjustment = new;
            Ok(())
        })?;
    }
    Ok(json!({
        "enabled": new.enabled, "snapZone": new.zone(), "allowResize": new.allow_resize, "allowGuidesMove": new.allow_guides_move,
        "ignoreGuideAlignments": new.ignore_guide_alignments, "ignoreLocks": new.ignore_locks,
    }))
}

/// Parses an optional boolean parameter, refusing any other JSON type.
pub(in crate::cmd::layout) fn parse_bool_param(id: &str, p: &Value, key: &str) -> Result<Option<bool>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(bad(id, format!("{key}: true or false"))),
    }
}

/// Parses and validates a font-size limit parameter in points.
fn parse_font_limit(id: &str, p: &Value, key: &str, default: f64) -> Result<f64> {
    let Some(v) = p.get(key) else { return Ok(default) };
    v.as_f64()
        .filter(|x| x.is_finite() && (designcraft_doc::MIN_TYPE_SIZE..=designcraft_doc::MAX_TYPE_SIZE).contains(x))
        .ok_or_else(|| bad(id, format!("{key}: font size out of range ({}..={})", designcraft_doc::MIN_TYPE_SIZE, designcraft_doc::MAX_TYPE_SIZE)))
}
