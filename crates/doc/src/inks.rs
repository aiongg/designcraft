//! What the Ink Manager keeps per ink for trapping and screens ([`crate::InkSettings`]): the values, their defaults and
//! ranges, and the trapping sequence.

use designcraft_color::Color;
use serde::{Deserialize, Serialize};

use crate::InkSettings;

/// How trapping treats an ink.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InkType {
    /// Process inks and most spot inks.
    #[default]
    Normal,
    /// Clear inks, such as varnishes and die lines: what is under them still traps.
    Transparent,
    /// Stops trapping of the colours under it and traps along its own edges.
    Opaque,
    /// Stops trapping of the colours under it and along its own edges.
    OpaqueIgnore,
}

impl InkType {
    pub const ALL: [Self; 4] = [Self::Normal, Self::Transparent, Self::Opaque, Self::OpaqueIgnore];

    /// The name commands and saved documents use.
    pub fn key(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Transparent => "transparent",
            Self::Opaque => "opaque",
            Self::OpaqueIgnore => "opaqueIgnore",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.key() == key)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Transparent => "Transparent",
            Self::Opaque => "Opaque",
            Self::OpaqueIgnore => "Opaque Ignore",
        }
    }

    /// Whether it stops trapping of the colours under it.
    pub fn is_opaque(self) -> bool {
        matches!(self, Self::Opaque | Self::OpaqueIgnore)
    }
}

/// The screen frequencies an ink takes, in lines per inch.
pub const FREQUENCY_RANGE: std::ops::RangeInclusive<f64> = 10.0..=400.0;

/// The largest angle taken before it is reduced to one turn: beyond it the thousandths an angle keeps are lost.
const MAX_ANGLE: f64 = 1.0e6;

/// A screen angle as an ink keeps it: degrees from 0 up to 360, to three decimals. `None` for a value that is no angle.
pub fn checked_angle(v: f64) -> Option<f32> {
    if !v.is_finite() || v.abs() > MAX_ANGLE {
        return None;
    }
    let turned = (v.rem_euclid(360.0) * 1000.0).round() / 1000.0;
    // 359.9996 rounds up to the full turn.
    Some(if turned > 0.0 && turned < 360.0 { turned as f32 } else { 0.0 })
}

/// A screen frequency as an ink keeps it: one decimal, within [`FREQUENCY_RANGE`].
pub fn checked_frequency(v: f64) -> Option<f32> {
    let v = (v * 10.0).round() / 10.0;
    FREQUENCY_RANGE.contains(&v).then_some(v as f32)
}

/// The default screen angle of ink `name`.
pub fn default_angle(name: &str) -> f32 {
    match name {
        "Cyan" => 105.0,
        "Magenta" => 75.0,
        "Yellow" => 90.0,
        _ => 45.0,
    }
}

/// A Lab colour as the working CMYK space prints it, with the colour settings' intent, as PDF output converts it. Any
/// other colour is itself.
pub fn cmyk_equivalent(color: Color) -> Color {
    if !matches!(color, Color::Lab { .. }) {
        return color;
    }
    let cms = designcraft_color::cms::active();
    let [c, m, y, k] = cms.to_cmyk(&color, cms.settings().intent);
    Color::cmyk(c, m, y, k)
}

impl InkSettings {
    /// The settings of an ink that has none stored.
    pub fn named(name: &str) -> Self {
        InkSettings { name: name.to_string(), ..Self::default() }
    }

    /// The type an ink has until one is chosen: a varnish is clear, any other ink [`InkType::Normal`]. Read it from
    /// [`crate::Document::ink_settings`], which drops a varnish flag that doesn't count.
    pub fn default_ink_type(&self) -> InkType {
        if self.varnish { InkType::Transparent } else { InkType::Normal }
    }

    /// The chosen type, else the default.
    pub fn resolved_ink_type(&self) -> InkType {
        self.ink_type.unwrap_or_else(|| self.default_ink_type())
    }

    pub fn default_angle(&self) -> f32 {
        default_angle(&self.name)
    }

    /// The typed angle, else the default.
    pub fn resolved_angle(&self) -> f32 {
        self.angle.and_then(|v| checked_angle(f64::from(v))).unwrap_or_else(|| self.default_angle())
    }

    /// The typed frequency; `None` leaves the screen to the output device.
    pub fn resolved_frequency(&self) -> Option<f32> {
        self.frequency.and_then(|v| checked_frequency(f64::from(v)))
    }

    /// Clears what equals its default, so an ink set back to its defaults keeps nothing.
    pub(crate) fn drop_defaults(&mut self) {
        self.ink_type = self.ink_type.filter(|t| *t != self.default_ink_type());
        self.angle = self.angle.filter(|a| *a != self.default_angle());
    }
}

/// An ink in the trapping sequence, in Ink Manager order.
///
/// The sequence sorts inks by their stored value, or their place in this list (from 1) without one, equal values by
/// place. Places count the inks without a plate too, so converting or aliasing an ink never reorders the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrapSlot {
    /// It prints on a plate of its own. Only those have a number in the sequence.
    pub own_plate: bool,
    /// [`InkSettings::trap_sequence`].
    pub stored: Option<u32>,
}

/// The inks with plates of their own, by index, in trapping order.
fn trap_order(inks: &[TrapSlot]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..inks.len()).filter(|i| inks[*i].own_plate).collect();
    order.sort_by_key(|i| (inks[*i].stored.unwrap_or(place(*i)), *i));
    order
}

fn place(index: usize) -> u32 {
    u32::try_from(index).unwrap_or(u32::MAX).saturating_add(1)
}

/// Each ink's number in the trapping sequence, from 1; `None` for one without a plate of its own.
pub fn trap_sequence(inks: &[TrapSlot]) -> Vec<Option<u32>> {
    let mut out = vec![None; inks.len()];
    for (n, i) in trap_order(inks).into_iter().enumerate() {
        out[i] = Some(place(n));
    }
    out
}

/// Moves ink `at` to number `to` of the trapping sequence; the others keep their order. An ink left at its own place
/// stores nothing. Returns `false`, changing nothing, when the ink has no plate of its own or the sequence no such
/// number.
pub fn move_in_trap_sequence(inks: &mut [TrapSlot], at: usize, to: u32) -> bool {
    let mut order = trap_order(inks);
    let Some(from) = order.iter().position(|i| *i == at) else { return false };
    let Some(to) = (to as usize).checked_sub(1).filter(|to| *to < order.len()) else { return false };
    order.remove(from);
    order.insert(to, at);
    let mut places = order.clone();
    places.sort_unstable();
    for (ink, own) in order.into_iter().zip(places) {
        inks[ink].stored = (ink != own).then(|| place(own));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// The inks with plates, by index, as `trap_sequence` numbers them.
    fn numbered(inks: &[TrapSlot]) -> Vec<usize> {
        let numbers = trap_sequence(inks);
        let mut order: Vec<(u32, usize)> = numbers.iter().enumerate().filter_map(|(i, n)| n.map(|n| (n, i))).collect();
        order.sort_unstable();
        assert!(order.iter().enumerate().all(|(k, (n, _))| *n as usize == k + 1), "numbers run from 1 without gaps: {numbers:?}");
        order.into_iter().map(|(_, i)| i).collect()
    }

    proptest! {
        /// Against a plain list of inks: a move takes an ink out and puts it back at its number, and turning an ink's
        /// plate off and on again leaves every other ink where it was.
        #[test]
        fn the_sequence_follows_moves_and_ignores_conversions(
            count in 1usize..9,
            steps in prop::collection::vec((0usize..9, 0u32..11, any::<bool>()), 0..25),
        ) {
            let mut inks = vec![TrapSlot { own_plate: true, stored: None }; count];
            let mut model: Vec<usize> = (0..count).collect();
            for (ink, to, convert) in steps {
                let ink = ink % count;
                if convert {
                    inks[ink].own_plate = !inks[ink].own_plate;
                    let others: Vec<usize> = model.iter().copied().filter(|i| *i != ink).collect();
                    model = numbered(&inks);
                    let kept: Vec<usize> = model.iter().copied().filter(|i| *i != ink).collect();
                    prop_assert_eq!(kept, others);
                    continue;
                }
                let before = inks.clone();
                let from = model.iter().position(|i| *i == ink);
                let moved = move_in_trap_sequence(&mut inks, ink, to);
                match from {
                    Some(from) if (1..=model.len()).contains(&(to as usize)) => {
                        prop_assert!(moved);
                        model.remove(from);
                        model.insert(to as usize - 1, ink);
                    }
                    _ => prop_assert!(!moved && inks == before),
                }
                prop_assert_eq!(&numbered(&inks), &model);
            }
            // Back to list order: nothing is stored.
            inks.iter_mut().for_each(|i| i.own_plate = true);
            for i in 0..count {
                move_in_trap_sequence(&mut inks, i, place(i));
            }
            prop_assert!(inks.iter().all(|i| i.stored.is_none()), "{:?}", inks);
        }

        #[test]
        fn angles_reduce_to_one_turn(v in prop_oneof![-2.0e6f64..2.0e6, prop::num::f64::ANY]) {
            match checked_angle(v) {
                Some(a) => {
                    prop_assert!((0.0..360.0).contains(&a), "{v} became {a}");
                    let apart = (f64::from(a) - v).rem_euclid(360.0);
                    prop_assert!(apart.min(360.0 - apart) < 0.001, "{v} became {a}");
                }
                None => prop_assert!(!v.is_finite() || v.abs() > MAX_ANGLE),
            }
        }
    }
}
