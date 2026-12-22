//! How many columns a text frame holds when its columns have a width (Fixed Width, Flexible
//! Width). The count is stored in [`TextFrameOptions::columns`], which everything else reads.

use super::{ColumnsKind, Item, TextFrameOptions};
use crate::page::MAX_COLUMNS;

/// How far a frame may fall short of its columns and still hold them (points): a frame set to
/// exactly n columns, or to that width as a panel rounds it, keeps all n.
const TOLERANCE: f64 = 0.01;
/// Longer than any frame (points): lengths a file gives beyond it count as this long.
const FAR: f64 = 1e9;

impl TextFrameOptions {
    /// The number of columns in a text area `measure` long across its columns, or `None` when the
    /// count is the user's own: Fixed Number, and a column width (Fixed Width) or a maximum
    /// (Flexible Width) that isn't set.
    ///
    /// Fixed Width: as many whole columns as fit. Flexible Width: the fewest columns that are no
    /// wider than the maximum; where those would be narrower than the column width, the most that
    /// are no narrower than it, even if they are then wider than the maximum. Never fewer than one.
    pub fn column_count_for(&self, measure: f64) -> Option<u32> {
        let positive = |v: f64| if v.is_finite() { v.clamp(0.0, FAR) } else { 0.0 };
        let (width, maximum, gutter) = (positive(self.column_width), positive(self.column_max_width), positive(self.gutter));
        let length = positive(measure) + gutter;
        let limit = f64::from(MAX_COLUMNS);
        // Narrow columns without a gutter divide by next to nothing: the clamp takes an infinity too.
        let most = ((length + TOLERANCE) / (width + gutter)).floor().clamp(1.0, limit);
        let count = match self.columns_kind {
            ColumnsKind::FixedNumber => return None,
            ColumnsKind::FixedWidth if width > 0.0 => most,
            ColumnsKind::FlexibleWidth if maximum > 0.0 => {
                let fewest = ((length - TOLERANCE) / (maximum + gutter)).ceil().clamp(1.0, limit);
                fewest.min(most)
            }
            ColumnsKind::FixedWidth | ColumnsKind::FlexibleWidth => return None,
        };
        Some(count as u32)
    }

    /// Whether the columns of `self` and `other` have the same kind, widths and gutter, so that
    /// frames of one size hold the same number of them. False for a count that is the user's own.
    pub fn counts_columns_as(&self, other: &TextFrameOptions) -> bool {
        self.column_count_for(0.0).is_some()
            && self.columns_kind == other.columns_kind
            && self.column_width == other.column_width
            && self.column_max_width == other.column_max_width
            && self.gutter == other.gutter
    }

    /// The width of each of the columns in a text area `measure` long across them.
    pub fn column_width_in(&self, measure: f64) -> f64 {
        if self.columns_kind == ColumnsKind::FixedWidth && self.column_width > 0.0 {
            return self.column_width;
        }
        let n = f64::from(self.columns.clamp(1, MAX_COLUMNS));
        ((measure - self.gutter * (n - 1.0)) / n).max(0.0)
    }
}

impl Item {
    /// How long the text area is across the columns: its width, or in `vertical` text, whose
    /// columns are stacked, its height.
    pub fn column_measure(&self, vertical: bool) -> f64 {
        let area = self.text_area();
        if vertical { area.height() } else { area.width() }
    }

    /// Stores the column count the frame's size gives (see [`TextFrameOptions::column_count_for`]).
    /// Type on a path has no columns. Returns whether the count changed.
    pub fn count_columns(&mut self, vertical: bool) -> bool {
        let measure = self.column_measure(vertical);
        let Some(tf) = self.text_frame_mut().filter(|tf| tf.options.path.is_none()) else { return false };
        match tf.options.column_count_for(measure) {
            Some(n) if n != tf.options.columns => {
                tf.options.columns = n;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(kind: ColumnsKind, width: f64, maximum: f64, gutter: f64) -> TextFrameOptions {
        TextFrameOptions { columns_kind: kind, column_width: width, column_max_width: maximum, gutter, ..Default::default() }
    }

    /// The small generator the check draws its values from (a fixed seed, so a failure repeats).
    struct Draw(u64);

    impl Draw {
        fn between(&mut self, lo: f64, hi: f64) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            lo + (hi - lo) * ((self.0 >> 11) as f64 / (1u64 << 53) as f64)
        }
    }

    /// An independent model: try every count and keep the one the rules name.
    fn model(kind: ColumnsKind, measure: f64, width: f64, maximum: f64, gutter: f64) -> u32 {
        let each = |n: u32| (measure - gutter * f64::from(n - 1)) / f64::from(n);
        let fits = |n: &u32| width * f64::from(*n) + gutter * f64::from(*n - 1) <= measure + 0.02;
        match kind {
            ColumnsKind::FlexibleWidth => {
                let wanted = (1..=MAX_COLUMNS).find(|n| each(*n) <= maximum).unwrap_or(MAX_COLUMNS);
                if fits(&wanted) { wanted } else { (1..wanted).rev().find(fits).unwrap_or(1) }
            }
            _ => (1..=MAX_COLUMNS).rev().find(fits).unwrap_or(1),
        }
    }

    #[test]
    fn column_counts_match_a_search_over_every_count() {
        let mut draw = Draw(0x9E37_79B9_7F4A_7C15);
        for case in 0..4000 {
            let width = draw.between(5.0, 200.0);
            let maximum = width + draw.between(0.0, 250.0);
            let gutter = if case % 5 == 0 { 0.0 } else { draw.between(0.0, 40.0) };
            let measure = draw.between(0.0, 2500.0);
            for kind in [ColumnsKind::FixedWidth, ColumnsKind::FlexibleWidth] {
                let got = options(kind, width, maximum, gutter).column_count_for(measure).unwrap();
                let want = model(kind, measure, width, maximum, gutter);
                // At a width where a column is about to come or go, the tolerances may differ.
                let near = [-0.03, 0.03].iter().any(|d| model(kind, measure + d, width, maximum, gutter) == got);
                assert!(got == want || near, "{kind:?} {measure} in {width}..{maximum}, gutter {gutter}: {got}, not {want}");
            }
            assert_eq!(options(ColumnsKind::FixedNumber, width, maximum, gutter).column_count_for(measure), None);
        }
    }

    #[test]
    fn a_frame_set_to_n_fixed_columns_holds_n() {
        let mut draw = Draw(7);
        for n in 1..=MAX_COLUMNS {
            let (width, gutter) = (draw.between(1.0, 100.0), draw.between(0.0, 20.0));
            let o = options(ColumnsKind::FixedWidth, width, 0.0, gutter);
            // Added up column by column, so the sum carries the rounding of a real frame's edges.
            let measure = (1..n).fold(width, |sum, _| sum + gutter + width);
            assert_eq!(o.column_count_for(measure), Some(n));
        }
    }

    #[test]
    fn hostile_widths_keep_the_count_within_its_limits() {
        for kind in [ColumnsKind::FixedWidth, ColumnsKind::FlexibleWidth] {
            for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -50.0, 0.0, 1e-300, 1e300] {
                for o in
                    [options(kind, bad, 100.0, 10.0), options(kind, 100.0, bad, 10.0), options(kind, 100.0, 200.0, bad), options(kind, bad, bad, bad)]
                {
                    for measure in [300.0, bad] {
                        assert!(o.column_count_for(measure).is_none_or(|n| (1..=MAX_COLUMNS).contains(&n)), "{o:?} in {measure}");
                    }
                }
            }
        }
    }
}
