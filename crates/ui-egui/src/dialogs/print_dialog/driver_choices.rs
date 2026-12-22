//! What the Print dialog takes over from the Windows driver's own dialog when that closes with OK. It is the latest choice,
//! so it replaces the dialog's values; what is changed in the Print dialog afterwards wins over it again.

use craft_print::{DriverChoices, Duplex};
use serde_json::json;

use super::color::{MODES, mode};
use crate::dialogs::Dialog;
use crate::i18n::tr;

/// Puts the driver's `choices` into the draft and returns what to say about it: the settings that changed, or that a grey
/// setting has no use. A choice the driver left open changes nothing.
pub(in crate::dialogs) fn copy_back(lang: &str, d: &mut Dialog, choices: DriverChoices) -> Option<String> {
    let mut changes = Vec::new();
    let mut said = Vec::new();
    if let Some(duplex) = choices.duplex {
        let (value, name) = match duplex {
            Duplex::Off => ("off", "One-sided"),
            Duplex::LongEdge => ("longEdge", "Long edge"),
            Duplex::ShortEdge => ("shortEdge", "Short edge"),
        };
        if d.s("duplex") != value {
            d.fields.insert("duplex".into(), json!(value));
            changes.push(tr(lang, "Two-sided is now {choice}").replace("{choice}", tr(lang, name)));
        }
    }
    let color = mode(d);
    let named = |id: &str| tr(lang, MODES.iter().find(|(mode, _)| *mode == id).map_or("", |(_, name)| *name));
    // A driver set to colour only takes grey away: it doesn't choose between the colour modes.
    let next = match (choices.grayscale, color.as_str()) {
        (Some(true), "unchanged") => Some("gray"),
        (Some(false), "gray") => Some("unchanged"),
        _ => None,
    };
    if let Some(next) = next {
        d.fields.insert("colorMode".into(), json!(next));
        changes.push(tr(lang, "Color is now {choice}").replace("{choice}", named(next)));
    }
    if !changes.is_empty() {
        said.push(tr(lang, "Printer settings applied: {changes}").replace("{changes}", &changes.join(", ")));
    }
    if choices.grayscale == Some(true) && !matches!(color.as_str(), "unchanged" | "gray") {
        said.push(tr(lang, "The printer's grey setting is ignored with {mode}").replace("{mode}", named(&color)));
    }
    (!said.is_empty()).then(|| said.join(". "))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every choice of the driver's dialog over every setting of the Print dialog: the driver's two-sided choice counts, its
    /// grey only while no colour mode is chosen, and whatever changes is said.
    #[test]
    fn the_drivers_choices_replace_the_dialogs() {
        let sides = [
            (None, None),
            (Some(Duplex::Off), Some("off")),
            (Some(Duplex::LongEdge), Some("longEdge")),
            (Some(Duplex::ShortEdge), Some("shortEdge")),
        ];
        for (duplex, chosen) in sides {
            for before in ["default", "off", "longEdge", "shortEdge"] {
                for grayscale in [None, Some(true), Some(false)] {
                    for color in ["unchanged", "gray", "rgb", "cmyk", "separations"] {
                        let mut d = Dialog::new("print", json!({"duplex": before, "colorMode": color}));
                        let said = copy_back("en", &mut d, DriverChoices { grayscale, duplex }).unwrap_or_default();
                        let context = format!("{duplex:?} {grayscale:?} over {before} {color}: {said}");
                        assert_eq!(d.s("duplex"), chosen.unwrap_or(before), "{context}");
                        let printed = match (color, grayscale) {
                            ("unchanged" | "gray", Some(grey)) => {
                                if grey {
                                    "gray"
                                } else {
                                    "unchanged"
                                }
                            }
                            _ => color,
                        };
                        assert_eq!(d.s("colorMode"), printed, "{context}");
                        assert_eq!(said.contains("Two-sided is now"), d.s("duplex") != before, "{context}");
                        assert_eq!(said.contains("Color is now"), printed != color, "{context}");
                        assert_eq!(said.contains("is ignored with"), grayscale == Some(true) && printed != "gray", "{context}");
                    }
                }
            }
        }
    }
}
