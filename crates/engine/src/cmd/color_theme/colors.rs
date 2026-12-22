//! Themes made from colours: variations of a theme and the harmony rules. All of it works on the colours of the screen
//! (encoded sRGB) through hue, saturation and brightness.

use craft_color_ui::harmony::Harmony;
use craft_theme::Srgba;
use designcraft_color::Color;

use crate::cmd::style::ScreenColor;

/// Below this saturation a colour is neutral: more saturation would give a grey a hue it doesn't show.
const NEUTRAL: f32 = 0.05;

/// A change made to every colour of a theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeVariation {
    Colorful,
    Bright,
    Dark,
    Deep,
    Muted,
}

impl ThemeVariation {
    /// In the panel's order.
    pub const ALL: [ThemeVariation; 5] =
        [ThemeVariation::Colorful, ThemeVariation::Bright, ThemeVariation::Dark, ThemeVariation::Deep, ThemeVariation::Muted];

    pub fn id(self) -> &'static str {
        match self {
            ThemeVariation::Colorful => "colorful",
            ThemeVariation::Bright => "bright",
            ThemeVariation::Dark => "dark",
            ThemeVariation::Deep => "deep",
            ThemeVariation::Muted => "muted",
        }
    }

    /// Its name, a translation key.
    pub fn label(self) -> &'static str {
        match self {
            ThemeVariation::Colorful => "Colorful",
            ThemeVariation::Bright => "Bright",
            ThemeVariation::Dark => "Dark",
            ThemeVariation::Deep => "Deep",
            ThemeVariation::Muted => "Muted",
        }
    }

    pub(super) fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.id() == id)
    }

    /// `color` changed. Its hue stays, and a neutral colour keeps its saturation.
    pub(super) fn of(self, color: ScreenColor) -> ScreenColor {
        let [h, s, v] = Color::hsb_of(color.0.map(|c| f32::from(c) / 255.0));
        let towards = |x: f32, share: f32| x + (1.0 - x) * share;
        let (s2, v2) = match self {
            ThemeVariation::Colorful => (towards(s, 0.5), v),
            ThemeVariation::Bright => (towards(s, 0.2), towards(v, 0.5)),
            ThemeVariation::Dark => (s, v * 0.5),
            ThemeVariation::Deep => (towards(s, 0.4), v * 0.7),
            ThemeVariation::Muted => (s * 0.5, towards(v, 0.1)),
        };
        match Color::from_hsb(h, if s < NEUTRAL { s } else { s2 }, v2) {
            Color::Rgb { r, g, b } => screen([r, g, b]),
            _ => color,
        }
    }
}

/// The rules the panel offers, in its order; the commands take every one of [`Harmony::ALL`].
pub const THEME_RULES: [Harmony; 6] =
    [Harmony::Analogous, Harmony::Monochromatic, Harmony::Triad, Harmony::Complementary, Harmony::Compound, Harmony::Shades];

/// The rule with this id.
pub(super) fn rule(id: &str) -> Option<Harmony> {
    Harmony::ALL.into_iter().find(|r| r.id() == id)
}

/// A rule's name, a translation key: its id in words ("splitComplementary" is Split Complementary, "triad2" Triad 2).
pub fn rule_label(rule: Harmony) -> String {
    let mut label = String::new();
    for c in rule.id().chars() {
        if label.is_empty() {
            label.push(c.to_ascii_uppercase());
            continue;
        }
        if c.is_ascii_uppercase() || c.is_ascii_digit() {
            label.push(' ');
        }
        label.push(c);
    }
    label
}

/// The five colours of `rule` for `base`, `base` first.
pub(super) fn rule_theme(rule: Harmony, base: ScreenColor) -> Vec<ScreenColor> {
    let [r, g, b] = base.0.map(|c| f32::from(c) / 255.0);
    rule.theme(Srgba::rgb(r, g, b)).into_iter().map(|c| screen([c.r, c.g, c.b])).collect()
}

fn screen(rgb: [f32; 3]) -> ScreenColor {
    ScreenColor(rgb.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hsb(c: ScreenColor) -> [f32; 3] {
        Color::hsb_of(c.0.map(|v| f32::from(v) / 255.0))
    }

    /// How far two hues are apart on the wheel.
    fn apart(a: f32, b: f32) -> f32 {
        let d = (a - b).rem_euclid(360.0);
        d.min(360.0 - d)
    }

    /// Every variation over a grid of colours: the hue stays as well as eight bits keep it, a neutral colour gets no more
    /// saturation, and each moves saturation and brightness the way its name says.
    #[test]
    fn variations_keep_the_hue_and_leave_neutrals_neutral() {
        let steps: &[u8] = &[0, 7, 51, 102, 128, 200, 250, 255];
        for (r, g, b) in steps.iter().flat_map(|r| steps.iter().flat_map(move |g| steps.iter().map(move |b| (*r, *g, *b)))) {
            let from = ScreenColor([r, g, b]);
            let [h, s, v] = hsb(from);
            for variation in ThemeVariation::ALL {
                let to = variation.of(from);
                let [h2, s2, v2] = hsb(to);
                let (max, min) = (to.0.iter().max().unwrap(), to.0.iter().min().unwrap());
                let at = format!("{variation:?} of {from:?} is {to:?}");
                if s < NEUTRAL {
                    assert!(max - min <= from.0.iter().max().unwrap() - from.0.iter().min().unwrap() + 1, "{at}");
                } else if max - min > 0 {
                    // One step of a channel turns the hue by this much.
                    assert!(apart(h, h2) <= 61.0 / f32::from(max - min) + 0.01, "{at}");
                }
                // One step of a channel is this much saturation.
                let step = 2.0 / f32::from(*max).max(1.0);
                let more = |a: f32, b: f32, by: f32| a >= b - by;
                let (vivid, lighter) = match variation {
                    ThemeVariation::Colorful => (true, None),
                    ThemeVariation::Bright => (true, Some(true)),
                    ThemeVariation::Dark => (true, Some(false)),
                    ThemeVariation::Deep => (true, Some(false)),
                    ThemeVariation::Muted => (false, Some(true)),
                };
                if s >= NEUTRAL {
                    assert!(if vivid { more(s2, s, step) } else { more(s, s2, step) }, "{at}");
                }
                match lighter {
                    Some(true) => assert!(more(v2, v, 0.01), "{at}"),
                    Some(false) => assert!(more(v, v2, 0.01), "{at}"),
                    None => assert!((v2 - v).abs() < 0.01, "{at}"),
                }
            }
        }
    }

    /// The named geometry of the rules the panel offers, over bases all round the wheel.
    #[test]
    fn rules_give_five_colours_at_their_turns_from_the_base() {
        for hue in (0..360).step_by(24) {
            let base = match Color::from_hsb(hue as f32, 1.0, 1.0) {
                Color::Rgb { r, g, b } => screen([r, g, b]),
                other => panic!("{other:?}"),
            };
            let from = hsb(base)[0];
            for rule in THEME_RULES {
                let theme = rule_theme(rule, base);
                assert_eq!((theme.len(), theme[0]), (5, base), "{rule:?}");
                let turns: &[f32] = match rule {
                    Harmony::Triad => &[0.0, 120.0, 240.0],
                    Harmony::Complementary => &[0.0, 180.0],
                    Harmony::Monochromatic | Harmony::Shades => &[0.0],
                    Harmony::Analogous => &[0.0, 30.0, 330.0],
                    _ => &[0.0, 40.0, 160.0, 200.0],
                };
                let turned: Vec<f32> = theme.iter().map(|c| (hsb(*c)[0] - from).rem_euclid(360.0)).collect();
                assert!(turned.iter().all(|t| turns.iter().any(|want| apart(*t, *want) < 3.0)), "{rule:?} of {base:?}: {turned:?}");
                assert!(turns.iter().all(|want| turned.iter().any(|t| apart(*t, *want) < 3.0)), "{rule:?} of {base:?}: {turned:?}");
            }
        }
    }
}
