//! Layout › Layout Adjustment: how objects and ruler guides follow a change of the page.

use serde::{Deserialize, Serialize};

/// The document's Layout Adjustment rules. Every adjustment follows them; `enabled` only makes
/// page size, margin, column, facing-page and parent changes adjust without being asked.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LayoutAdjustment {
    pub enabled: bool,
    /// How near, in points, an object's edge must be to a line to keep to it. Read it through
    /// [`LayoutAdjustment::zone`]: a file can hold any number.
    pub snap_zone: f64,
    /// Allow Graphics and Groups to Resize. Text frames always do.
    pub allow_resize: bool,
    /// Allow Ruler Guides to Move.
    pub allow_guides_move: bool,
    /// Ignore Ruler Guide Alignments.
    pub ignore_guide_alignments: bool,
    /// Ignore Object and Layer Locks.
    pub ignore_locks: bool,
}

impl Default for LayoutAdjustment {
    fn default() -> Self {
        LayoutAdjustment {
            enabled: false,
            snap_zone: 3.0,
            allow_resize: true,
            allow_guides_move: true,
            ignore_guide_alignments: false,
            ignore_locks: false,
        }
    }
}

impl LayoutAdjustment {
    /// The widest snap zone, in points.
    pub const MAX_SNAP_ZONE: f64 = 72.0;

    /// The snap zone, within 0 to [`Self::MAX_SNAP_ZONE`].
    pub fn zone(&self) -> f64 {
        if self.snap_zone.is_nan() { 0.0 } else { self.snap_zone.clamp(0.0, Self::MAX_SNAP_ZONE) }
    }

    pub fn is_default(&self) -> bool {
        *self == LayoutAdjustment::default()
    }
}

#[cfg(test)]
mod tests {
    use crate::{DocSettings, LayoutAdjustment};

    #[test]
    fn settings_without_the_rules_read_the_defaults_and_hostile_zones_stay_in_range() {
        let old: DocSettings = serde_json::from_str("{}").unwrap();
        assert!(old.layout_adjustment.is_default() && !old.layout_adjustment.enabled);
        assert!(!serde_json::to_string(&old).unwrap().contains("layoutAdjustment"), "a document that never set them stores no key");
        for zone in [-5.0, 1e300, f64::NAN, f64::INFINITY] {
            let z = LayoutAdjustment { snap_zone: zone, ..Default::default() }.zone();
            assert!((0.0..=LayoutAdjustment::MAX_SNAP_ZONE).contains(&z), "{zone} reads as {z}");
        }
    }
}
