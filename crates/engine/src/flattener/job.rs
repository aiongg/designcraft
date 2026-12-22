//! [`FlattenJob`]: which settings each spread of an export is flattened with.

use std::collections::BTreeMap;

use designcraft_doc::FlattenerSettings;

/// The flattening an export or a preview asks for, spread by spread.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlattenJob {
    /// For the spreads without settings of their own; `None` leaves their transparency live.
    pub default: Option<FlattenerSettings>,
    /// The settings of single spreads, by index in [`designcraft_doc::Document::spreads`].
    pub per_spread: BTreeMap<usize, FlattenerSettings>,
}

impl FlattenJob {
    /// Every spread with `settings`, or none flattened.
    pub fn all(settings: Option<&FlattenerSettings>) -> Self {
        Self { default: settings.copied(), per_spread: BTreeMap::new() }
    }

    /// What spread `si` is flattened with; `None` leaves its transparency live.
    pub fn settings(&self, si: usize) -> Option<&FlattenerSettings> {
        self.per_spread.get(&si).or(self.default.as_ref())
    }

    /// Whether no spread is flattened.
    pub fn is_empty(&self) -> bool {
        self.default.is_none() && self.per_spread.is_empty()
    }
}
