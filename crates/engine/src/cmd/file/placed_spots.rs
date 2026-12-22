//! The spot inks of a placed file, ready to become swatches.

use std::collections::HashSet;

use designcraft_color::Color;
use designcraft_color::cms::Lab;
use designcraft_doc::{PlacedSpot, SpotColor};

/// Most spot inks taken from one file.
const MAX_SPOTS: usize = 64;
/// An ink name has fewer bytes than this.
const MAX_NAME: usize = 128;
/// Characters of a name, and names, that a warning shows.
const SHOWN_CHARS: usize = 40;
const SHOWN_NAMES: usize = 5;

/// The spot inks the file `name` paints with (`page`, 0-based, of a PDF), and warnings about what
/// couldn't be read or used. Formats that carry no spots give neither.
pub(crate) fn spots_of(name: &str, bytes: &[u8], page: u32) -> (Vec<PlacedSpot>, Vec<String>) {
    let mut warnings = Vec::new();
    let found = match designcraft_render::image_mime(bytes) {
        "application/pdf" => match designcraft_render::pdf_page_spots(bytes, page as usize) {
            Ok(found) => {
                if !found.complete {
                    warnings.push(format!("`{name}`: only the first part of the page was searched for spot inks"));
                }
                found.spots
            }
            Err(e) => {
                warnings.push(format!("`{name}`: its spot inks could not be read: {e}"));
                Vec::new()
            }
        },
        "image/vnd.adobe.photoshop" | "image/tiff" => {
            let found = designcraft_images::spot_channels(bytes);
            if let Some(e) = found.damage {
                warnings.push(format!("`{name}`: its spot channels could not be read completely: {e}"));
            }
            match found.unnamed {
                0 => {}
                1 => warnings.push(format!("`{name}`: 1 extra channel has no ink name; no spot swatches were added")),
                n => warnings.push(format!("`{name}`: {n} extra channels have no ink names; no spot swatches were added")),
            }
            if !found.unreadable.is_empty() {
                warnings.push(format!("`{name}`: spot inks skipped because their colour can't be read: {}", listed(&found.unreadable)));
            }
            found.spots.into_iter().map(|(name, color)| PlacedSpot { name, color: stored(color) }).collect()
        }
        _ => return Default::default(),
    };
    let (spots, more) = usable(name, found);
    warnings.extend(more);
    (spots, warnings)
}

fn stored(color: Color) -> SpotColor {
    match color {
        Color::Cmyk { c, m, y, k } => SpotColor::Cmyk([c, m, y, k]),
        other => {
            let Lab { l, a, b } = other.to_lab();
            SpotColor::Lab([l, a, b])
        }
    }
}

/// The inks of `found` that can become swatches, each name once, and warnings about the others.
fn usable(file: &str, found: Vec<PlacedSpot>) -> (Vec<PlacedSpot>, Vec<String>) {
    let (mut spots, mut refused, mut over) = (Vec::new(), Vec::new(), 0usize);
    let mut seen = HashSet::new();
    for spot in found {
        let name = spot.name.trim();
        if is_not_a_spot(name) {
            continue;
        }
        let Some(color) = in_range(spot.color) else { continue };
        if !seen.insert(name.to_string()) {
            continue;
        }
        if name.len() >= MAX_NAME || name.contains(|c: char| c.is_control() || c == char::REPLACEMENT_CHARACTER) {
            refused.push(name.to_string());
        } else if spots.len() >= MAX_SPOTS {
            over += 1;
        } else {
            spots.push(PlacedSpot { name: name.to_string(), color });
        }
    }
    let mut warnings = Vec::new();
    if !refused.is_empty() {
        warnings.push(format!("`{file}`: spot inks skipped because their names can't be used: {}", listed(&refused)));
    }
    match over {
        0 => {}
        1 => warnings.push(format!("`{file}`: 1 spot ink was not added")),
        n => warnings.push(format!("`{file}`: {n} spot inks were not added")),
    }
    (spots, warnings)
}

/// Whether `name` is no ink of its own: empty, a PDF colorant for every ink or none, a process
/// ink, or one of the special swatches.
fn is_not_a_spot(name: &str) -> bool {
    matches!(name, "" | "All" | "None")
        || ["Cyan", "Magenta", "Yellow", "Black", "[None]", "[Registration]", "[Paper]", "[Black]"].iter().any(|n| name.eq_ignore_ascii_case(n))
}

fn in_range(color: SpotColor) -> Option<SpotColor> {
    match color {
        SpotColor::Cmyk(v) => v.iter().all(|c| c.is_finite()).then(|| SpotColor::Cmyk(v.map(|c| c.clamp(0.0, 1.0)))),
        SpotColor::Lab([l, a, b]) => [l, a, b].iter().all(|c| c.is_finite()).then(|| {
            let Lab { l, a, b } = Lab::stored(l, a, b);
            SpotColor::Lab([l, a, b])
        }),
    }
}

/// `names` for a warning: the first few, cut short, without characters that could disturb the text.
fn listed(names: &[String]) -> String {
    let safe = |name: &String| {
        // The second range holds the characters that reorder text.
        let plain = name.chars().filter(|c| !c.is_control() && !matches!(c, '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}'));
        let mut shown: String = plain.clone().take(SHOWN_CHARS).collect();
        if plain.count() > SHOWN_CHARS {
            shown.push('…');
        }
        format!("“{shown}”")
    };
    let mut out = names.iter().take(SHOWN_NAMES).map(safe).collect::<Vec<_>>().join(", ");
    if names.len() > SHOWN_NAMES {
        out.push_str(&format!(" and {} more", names.len() - SHOWN_NAMES));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odd_names_are_refused_and_the_number_of_inks_is_limited() {
        let ink = |name: &str| PlacedSpot { name: name.into(), color: SpotColor::Cmyk([0.0, 2.0, 1.0, 0.0]) };
        let mut found: Vec<_> = (0..100).map(|i| ink(&format!("Ink {i}"))).collect();
        found.extend([ink("cyan"), ink("All"), ink(" "), ink("[Paper]"), ink(" Ink 1 "), ink("Bad\u{7}Name"), ink(&"x".repeat(200))]);
        found.push(PlacedSpot { name: "Not a number".into(), color: SpotColor::Lab([f32::NAN, 0.0, 0.0]) });
        let (spots, warnings) = usable("a.pdf", found);
        assert_eq!(spots.len(), MAX_SPOTS);
        assert!(spots.iter().all(|s| s.name.starts_with("Ink ") && matches!(s.color, SpotColor::Cmyk(v) if v.iter().all(|c| *c <= 1.0))));
        assert!(warnings.iter().any(|w| w.contains("36 spot inks were not added")), "{warnings:?}");
        let names = warnings.iter().find(|w| w.contains("BadName")).unwrap();
        assert!(!names.contains('\u{7}') && !names.contains(&"x".repeat(200)), "{names}");
    }

    #[test]
    fn a_file_that_cannot_be_read_gives_a_warning_and_no_spots() {
        let cases: [(&[u8], bool); 5] =
            [(b"%PDF-1.7\ngarbage", true), (b"8BPS\0\x01", true), (b"II*\0\x08\0\0\0", false), (b"\xFF\xD8\xFF\xE0", false), (b"", false)];
        for (bytes, warns) in cases {
            let (spots, warnings) = spots_of("a", bytes, 0);
            assert!(spots.is_empty() && warnings.is_empty() != warns, "{bytes:?}: {warnings:?}");
        }
    }
}
