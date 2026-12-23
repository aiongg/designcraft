//! What a job takes of the settings chosen in a Windows driver's own dialog. The Print dialog shows the grey and two-sided
//! choices of those in its own controls; one of them that the job leaves open has been taken back there since, so the queue's
//! own setting counts again.

use craft_print::rgb::DevMode;
use craft_print::{DriverSettings, Job};

/// Where the length of a DEVMODEW's public part stands (`dmSize`), and the bits for the fields it sets (`dmFields`).
const SIZE_AT: usize = 68;
const FIELDS_AT: usize = 72;

/// A two-byte public field.
struct Field {
    /// Its bit in `dmFields`.
    bit: u32,
    at: usize,
}

const COLOR: Field = Field { bit: 0x800, at: 92 };
const DUPLEX: Field = Field { bit: 0x1000, at: 94 };

/// `settings` for `job`, without the choices taken back in the Print dialog.
#[cfg(windows)]
pub fn settled_driver_settings(job: &Job, settings: DriverSettings) -> DriverSettings {
    let queue = settings.printer().to_owned();
    settle(job, settings, || craft_print::rgb::default_settings(&queue).ok())
}

/// `settings` with the queue's own value, as `default` reads it, for each choice that `job` leaves open.
fn settle(job: &Job, settings: DriverSettings, default: impl FnOnce() -> Option<DevMode>) -> DriverSettings {
    let choices = settings.choices();
    let mut taken_back = Vec::new();
    // The Print dialog has no control that shows a driver set to colour, so that one stays.
    if choices.grayscale == Some(true) && job.output_color().is_none() {
        taken_back.push(COLOR);
    }
    if choices.duplex.is_some() && job.duplex.is_none() {
        taken_back.push(DUPLEX);
    }
    if taken_back.is_empty() {
        return settings;
    }
    let mut bytes = settings.dev_mode().as_bytes().to_vec();
    let default = default();
    for field in &taken_back {
        put(&mut bytes, field, default.as_ref().and_then(|mode| value(mode.as_bytes(), field)));
    }
    match DevMode::from_bytes(bytes) {
        Ok(mode) => DriverSettings::new(settings.printer(), mode),
        Err(_) => settings,
    }
}

fn fields(mode: &[u8]) -> u32 {
    mode.get(FIELDS_AT..FIELDS_AT + 4).and_then(|bits| bits.try_into().ok()).map_or(0, u32::from_le_bytes)
}

/// The value `mode` sets `field` to, when it does. A field past the public part isn't there: the driver's private data is.
fn value(mode: &[u8], field: &Field) -> Option<[u8; 2]> {
    let size = usize::from(u16::from_le_bytes(mode.get(SIZE_AT..SIZE_AT + 2)?.try_into().ok()?));
    if fields(mode) & field.bit == 0 || field.at + 2 > size {
        return None;
    }
    mode.get(field.at..field.at + 2)?.try_into().ok()
}

/// Sets `field` to `value`, or leaves it to the driver.
fn put(mode: &mut [u8], field: &Field, value: Option<[u8; 2]>) {
    let bits = if value.is_some() { fields(mode) | field.bit } else { fields(mode) & !field.bit };
    if let Some(place) = mode.get_mut(FIELDS_AT..FIELDS_AT + 4) {
        place.copy_from_slice(&bits.to_le_bytes());
    }
    if let (Some(value), Some(place)) = (value, mode.get_mut(field.at..field.at + 2)) {
        place.copy_from_slice(&value);
    }
}

#[cfg(test)]
mod tests {
    use craft_print::{Duplex, OutputColor};

    use super::*;

    /// Settings with these values of `dmColor` and `dmDuplex`, and four bytes of the driver's own.
    fn mode(color: Option<u16>, duplex: Option<u16>) -> DevMode {
        let mut bytes = vec![0; 224];
        bytes[68..70].copy_from_slice(&220u16.to_le_bytes());
        bytes[70..72].copy_from_slice(&4u16.to_le_bytes());
        bytes[220..].copy_from_slice(&[1, 2, 3, 4]);
        for (field, value) in [(COLOR, color), (DUPLEX, duplex)] {
            put(&mut bytes, &field, value.map(u16::to_le_bytes));
        }
        DevMode::from_bytes(bytes).unwrap()
    }

    /// Every choice of the driver's dialog against every setting of the job and every default of the queue: a grey or two-sided
    /// choice the job leaves open gives way to the queue's own, and everything else stays as the driver returned it.
    #[test]
    fn a_choice_taken_back_is_the_queues_own_again() {
        let sides = |value: Option<u16>| value.map(|value| [Duplex::Off, Duplex::LongEdge, Duplex::ShortEdge][usize::from(value) - 1]);
        let grey = |value: Option<u16>| value.map(|value| value == 1);
        let (colors, duplexes) = ([None, Some(1), Some(2)], [None, Some(1), Some(2), Some(3)]);
        let modes: Vec<_> = colors.iter().flat_map(|color| duplexes.iter().map(move |duplex| (*color, *duplex))).collect();
        for &(color, duplex) in &modes {
            for queue in modes.iter().copied().map(Some).chain([None]) {
                for asked in [None, Some(OutputColor::Color), Some(OutputColor::Monochrome)] {
                    for on_sides in [None, Some(Duplex::Off), Some(Duplex::LongEdge)] {
                        let mut job = Job { duplex: on_sides, ..Job::default() };
                        job.set_output_color(asked);
                        let settled = settle(&job, DriverSettings::new("Office", mode(color, duplex)), || queue.map(|(color, duplex)| mode(color, duplex)));
                        let (own_color, own_duplex) = queue.unwrap_or_default();
                        let color_left = if color == Some(1) && asked.is_none() { own_color } else { color };
                        let duplex_left = if on_sides.is_none() && duplex.is_some() { own_duplex } else { duplex };
                        let context = format!("{color:?} {duplex:?} for {asked:?} {on_sides:?} on {queue:?}");
                        assert_eq!(settled.choices().grayscale, grey(color_left), "{context}");
                        assert_eq!(settled.choices().duplex, sides(duplex_left), "{context}");
                        assert!(settled.printer() == "Office" && settled.dev_mode().as_bytes().ends_with(&[1, 2, 3, 4]), "{context}");
                    }
                }
            }
        }
    }
}
