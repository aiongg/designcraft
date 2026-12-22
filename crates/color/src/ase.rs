//! Swatch exchange files (`.ase`): the colour swatches and colour groups of one, read and written, so
//! they can move between documents and applications. Big-endian: a signature, version 1.0, a block
//! count, then blocks: group starts, group ends and colours (a UTF-16 name, a colour model, f32
//! values, a colour type). Writing is `craft_cms`'s. Its reader isn't used: it numbers a colour named
//! like its group and reads NaN as 0 without saying so.

use craft_cms::palette::{Palette, PaletteColor, PaletteFormat, PaletteGroup, PaletteSwatch, write_palette};

use crate::Color;
use crate::swatch::{ColorType, Swatch, SwatchValue, value_name};

/// What a swatch exchange file holds. Names are as the file has them, without control characters and
/// spaces around them: they can repeat, and a group's can be empty.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AseFile {
    /// The colours in no group.
    pub loose: Vec<Swatch>,
    pub groups: Vec<AseGroup>,
    /// Colours left out.
    pub skipped: Vec<AseSkipped>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AseGroup {
    pub name: String,
    pub swatches: Vec<Swatch>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AseSkipped {
    pub name: String,
    pub reason: AseSkip,
}

/// Why a colour of a file was left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AseSkip {
    /// Its colour model isn't CMYK, RGB, Lab or grey.
    Model,
    /// A component is NaN or infinite.
    Value,
}

#[derive(Clone, Copy, Debug, thiserror::Error, PartialEq, Eq)]
pub enum AseError {
    #[error("not a swatch exchange file")]
    Signature,
    #[error("the swatch exchange file is cut short")]
    Truncated,
    #[error("swatch exchange version {0} isn't supported (only 1)")]
    Version(u16),
    #[error("the swatch exchange file holds more than {MAX_ENTRIES} colors and groups")]
    TooManyEntries,
}

pub const SIGNATURE: &[u8] = b"ASEF";
/// The most colours and groups together that a file is read with; writing has the same limit.
pub const MAX_ENTRIES: usize = 100_000;
/// The longest name read and written, in UTF-16 units. A longer one is cut.
pub const MAX_NAME: usize = 1024;

const GROUP_START: u16 = 0xC001;
const GROUP_END: u16 = 0xC002;
const COLOR: u16 = 0x0001;

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], AseError> {
        let (head, rest) = self.0.split_at_checked(n).ok_or(AseError::Truncated)?;
        self.0 = rest;
        Ok(head)
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N], AseError> {
        let (head, rest) = self.0.split_first_chunk::<N>().ok_or(AseError::Truncated)?;
        self.0 = rest;
        Ok(*head)
    }
    fn u16(&mut self) -> Result<u16, AseError> {
        self.array().map(u16::from_be_bytes)
    }
    fn u32(&mut self) -> Result<u32, AseError> {
        self.array().map(u32::from_be_bytes)
    }
    fn floats<const N: usize>(&mut self) -> Result<[f32; N], AseError> {
        let mut out = [0.0; N];
        for v in &mut out {
            *v = f32::from_be_bytes(self.array()?);
        }
        Ok(out)
    }
    fn name(&mut self) -> Result<String, AseError> {
        let count = usize::from(self.u16()?);
        let (units, _) = self.take(count * 2)?.as_chunks::<2>();
        let units: Vec<u16> = units.iter().take(MAX_NAME).map(|u| u16::from_be_bytes(*u)).take_while(|u| *u != 0).collect();
        let name: String = String::from_utf16_lossy(&units).chars().filter(|c| !c.is_control()).collect();
        Ok(name.trim().to_string())
    }
}

/// The colours and groups in the bytes of an `.ase` file. Groups are one level deep: a group that
/// starts inside another is a group of its own, and what follows its end is in no group.
pub fn read(bytes: &[u8]) -> Result<AseFile, AseError> {
    let mut data = Bytes(bytes.strip_prefix(SIGNATURE).ok_or(AseError::Signature)?);
    let (major, _minor) = (data.u16()?, data.u16()?);
    if major != 1 {
        return Err(AseError::Version(major));
    }
    let blocks = data.u32()?;
    let mut file = AseFile::default();
    let (mut entries, mut in_group) = (0usize, false);
    for _ in 0..blocks {
        let kind = data.u16()?;
        let length = usize::try_from(data.u32()?).map_err(|_| AseError::Truncated)?;
        let mut body = Bytes(data.take(length)?);
        if matches!(kind, GROUP_START | COLOR) {
            entries += 1;
            if entries > MAX_ENTRIES {
                return Err(AseError::TooManyEntries);
            }
        }
        match kind {
            GROUP_START => {
                let name = if body.0.is_empty() { String::new() } else { body.name()? };
                file.groups.push(AseGroup { name, swatches: Vec::new() });
                in_group = true;
            }
            GROUP_END => in_group = false,
            COLOR => match read_color(&mut body)? {
                Ok(w) => match file.groups.last_mut().filter(|_| in_group) {
                    Some(group) => group.swatches.push(w),
                    None => file.loose.push(w),
                },
                Err(skipped) => file.skipped.push(skipped),
            },
            _ => {}
        }
    }
    Ok(file)
}

/// The swatch of a colour block, or that it is left out.
fn read_color(body: &mut Bytes) -> Result<Result<Swatch, AseSkipped>, AseError> {
    let name = body.name()?;
    let color = match &body.array::<4>()? {
        b"CMYK" => finite(body.floats::<4>()?).map(|v| v.map(unit)).map(|[c, m, y, k]| Color::Cmyk { c, m, y, k }),
        b"RGB " => finite(body.floats::<3>()?).map(|v| v.map(unit)).map(|[r, g, b]| Color::Rgb { r, g, b }),
        b"LAB " => finite(body.floats::<3>()?).map(|[l, a, b]| Color::Lab { l: lightness(l), a: a.clamp(-128.0, 127.0), b: b.clamp(-128.0, 127.0) }),
        b"Gray" => finite(body.floats::<1>()?).map(|[v]| Color::Gray { k: ink(v) }),
        _ => return Ok(Err(AseSkipped { name, reason: AseSkip::Model })),
    };
    let Some(color) = color else { return Ok(Err(AseSkipped { name, reason: AseSkip::Value })) };
    // Some writers leave the colour type out.
    let color_type = if body.0.len() >= 2 && body.u16()? == 1 { ColorType::Spot } else { ColorType::Process };
    let named = !name.is_empty();
    let name = if named { name } else { value_name(color) };
    Ok(Ok(Swatch {
        name,
        value: SwatchValue::Color { color, color_type },
        locked: false,
        named,
        hidden: false,
        overprint: false,
        imported: false,
        mixed: None,
    }))
}

fn finite<const N: usize>(v: [f32; N]) -> Option<[f32; N]> {
    v.iter().all(|x| x.is_finite()).then_some(v)
}

fn unit(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

/// L* of a stored lightness: a fraction, rounded so that an L divided by 100 comes back, or from a few
/// writers L* itself, which only shows above 1.
fn lightness(v: f32) -> f32 {
    if v > 1.0 { v.min(100.0) } else { ((f64::from(v.max(0.0)) * 1e6).round() / 1e4) as f32 }
}

/// The black ink of a stored grey, which is how light it is.
fn ink(v: f32) -> f32 {
    1.0 - unit(v)
}

/// `color` as [`read`] gives it back once [`write`] has stored it: grey and L* are stored as other
/// numbers, so their last digits can differ.
pub fn as_stored(color: Color) -> Color {
    match color {
        Color::Gray { k } => Color::Gray { k: ink(1.0 - unit(k)) },
        Color::Lab { l, a, b } => Color::Lab { l: lightness(unit(l / 100.0)), a, b },
        other => other,
    }
}

/// The bytes of an `.ase` file of the colour swatches in `file`: the ones in no group, then each group
/// with its own. Swatches that aren't colours are left out. Fails for more than [`MAX_ENTRIES`].
pub fn write(file: &AseFile) -> Result<Vec<u8>, String> {
    let palette = Palette {
        name: String::new(),
        swatches: colors(&file.loose),
        groups: file.groups.iter().map(|g| PaletteGroup { name: g.name.clone(), swatches: colors(&g.swatches) }).collect(),
    };
    write_palette(&palette, PaletteFormat::Ase)
}

fn colors(list: &[Swatch]) -> Vec<PaletteSwatch> {
    list.iter()
        .filter_map(|w| {
            let SwatchValue::Color { color, color_type } = &w.value else { return None };
            let color = match *color {
                Color::Cmyk { c, m, y, k } => PaletteColor::cmyk(c, m, y, k),
                Color::Rgb { r, g, b } => PaletteColor::rgb(r, g, b),
                Color::Gray { k } => PaletteColor::gray(k),
                Color::Lab { l, a, b } => PaletteColor::lab(l, a, b),
            };
            Some(PaletteSwatch { name: w.name.clone(), color, global: false, spot: *color_type == ColorType::Spot })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// A colour block with `name`, any model and values, and a colour type.
    fn color_block(name: &str, model: &[u8; 4], values: &[f32], kind: u16) -> Vec<u8> {
        let mut body = name_bytes(name);
        body.extend(model);
        body.extend(values.iter().flat_map(|v| v.to_be_bytes()));
        body.extend(kind.to_be_bytes());
        block(COLOR, &body)
    }

    fn name_bytes(name: &str) -> Vec<u8> {
        let units: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let count = u16::try_from(units.len()).unwrap();
        count.to_be_bytes().into_iter().chain(units.into_iter().flat_map(u16::to_be_bytes)).collect()
    }

    fn block(kind: u16, body: &[u8]) -> Vec<u8> {
        let length = u32::try_from(body.len()).unwrap();
        [&kind.to_be_bytes()[..], &length.to_be_bytes(), body].concat()
    }

    fn file(blocks: &[Vec<u8>]) -> Vec<u8> {
        let count = u32::try_from(blocks.len()).unwrap();
        [SIGNATURE, &[0, 1, 0, 0], &count.to_be_bytes(), &blocks.concat()].concat()
    }

    fn color_of(w: &Swatch) -> Color {
        let SwatchValue::Color { color, .. } = w.value else { panic!("{w:?}") };
        color
    }

    fn swatch() -> impl Strategy<Value = Swatch> {
        let color = (0u8..4, prop::array::uniform4(0.0f32..=1.0)).prop_map(|(model, [a, b, c, d])| match model {
            0 => Color::Cmyk { c: a, m: b, y: c, k: d },
            1 => Color::Rgb { r: a, g: b, b: c },
            2 => Color::Gray { k: a },
            _ => Color::Lab { l: a * 100.0, a: b * 255.0 - 128.0, b: c * 255.0 - 128.0 },
        });
        ("[ a-cé😀]{0,3}[a-c]", color, any::<bool>()).prop_map(|(name, color, spot)| Swatch {
            name: name.trim().to_string(),
            value: SwatchValue::Color { color, color_type: if spot { ColorType::Spot } else { ColorType::Process } },
            locked: false,
            named: true,
            hidden: false,
            overprint: false,
            imported: false,
            mixed: None,
        })
    }

    fn ase_file() -> impl Strategy<Value = AseFile> {
        let list = || prop::collection::vec(swatch(), 0..4);
        let group = ("[a-c]{0,2}", list()).prop_map(|(name, swatches)| AseGroup { name, swatches });
        (list(), prop::collection::vec(group, 0..4)).prop_map(|(loose, groups)| AseFile { loose, groups, skipped: Vec::new() })
    }

    proptest! {
        /// A written file reads back with its names (repeated ones too), kinds, models, values and
        /// groups, and cut anywhere it is refused.
        #[test]
        fn a_written_file_reads_back(mut made in ase_file(), cut in any::<prop::sample::Index>()) {
            let bytes = write(&made).unwrap();
            for w in made.loose.iter_mut().chain(made.groups.iter_mut().flat_map(|g| &mut g.swatches)) {
                if let SwatchValue::Color { color, .. } = &mut w.value {
                    *color = as_stored(*color);
                }
            }
            prop_assert_eq!(read(&bytes), Ok(made));
            prop_assert!(read(&bytes[..cut.index(bytes.len())]).is_err());
        }

        /// A damaged file is read or refused, and what is read is a colour a document can hold.
        #[test]
        fn a_damaged_file_never_gives_a_broken_color(made in ase_file(), hits in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..6)) {
            let mut bytes = write(&made).unwrap();
            for (at, value) in hits {
                let at = at.index(bytes.len());
                bytes[at] = value;
            }
            for w in read(&bytes).into_iter().flat_map(|f| f.loose.into_iter().chain(f.groups.into_iter().flat_map(|g| g.swatches))) {
                let in_range = match color_of(&w) {
                    Color::Cmyk { c, m, y, k } => [c, m, y, k].iter().all(|v| (0.0..=1.0).contains(v)),
                    Color::Rgb { r, g, b } => [r, g, b].iter().all(|v| (0.0..=1.0).contains(v)),
                    Color::Gray { k } => (0.0..=1.0).contains(&k),
                    Color::Lab { l, a, b } => (0.0..=100.0).contains(&l) && [a, b].iter().all(|v| (-128.0..=127.0).contains(v)),
                };
                prop_assert!(in_range && !w.name.is_empty(), "{w:?}");
            }
        }
    }

    #[test]
    fn unreadable_colors_are_reported_and_the_rest_is_kept() {
        let bytes = file(&[
            color_block("Ok", b"RGB ", &[0.1, 0.2, 0.3], 2),
            color_block("Odd", b"XYZ ", &[0.1, 0.2, 0.3], 2),
            color_block("NaN", b"CMYK", &[0.0, 0.0, 0.0, f32::NAN], 2),
            color_block("Endless", b"LAB ", &[f32::INFINITY, 0.0, 0.0], 1),
            color_block("Wide", b"RGB ", &[5.0, -2.0, 0.5], 2),
            block(0x7777, b"something else"),
        ]);
        let read = read(&bytes).unwrap();
        let names: Vec<&str> = read.loose.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["Ok", "Wide"]);
        assert_eq!(color_of(&read.loose[1]), Color::Rgb { r: 1.0, g: 0.0, b: 0.5 }, "clamped");
        let skipped: Vec<(&str, AseSkip)> = read.skipped.iter().map(|s| (s.name.as_str(), s.reason)).collect();
        assert_eq!(skipped, [("Odd", AseSkip::Model), ("NaN", AseSkip::Value), ("Endless", AseSkip::Value)]);
    }

    #[test]
    fn groups_out_of_balance_are_one_level_deep() {
        let gray = |name: &str| color_block(name, b"Gray", &[0.5], 2);
        let start = |name: &str| block(GROUP_START, &name_bytes(name));
        let end = || block(GROUP_END, &[]);
        let bytes =
            file(&[end(), gray("a"), start("Outer"), gray("b"), start("Inner"), gray("c"), end(), gray("d"), end(), start("Open"), gray("e")]);
        let read = read(&bytes).unwrap();
        let names = |list: &[Swatch]| list.iter().map(|w| w.name.clone()).collect::<Vec<_>>().join(" ");
        assert_eq!(names(&read.loose), "a d");
        let groups: Vec<(&str, String)> = read.groups.iter().map(|g| (g.name.as_str(), names(&g.swatches))).collect();
        assert_eq!(groups, [("Outer", "b".into()), ("Inner", "c".into()), ("Open", "e".into())]);
    }

    /// More entries than a file may hold, and a block count no file could have, are refused.
    #[test]
    fn the_entry_limit_counts_groups_and_colors() {
        let gray = color_block("G", b"Gray", &[0.5], 2);
        let mut blocks = vec![gray; MAX_ENTRIES - 1];
        blocks.push(block(GROUP_START, &name_bytes("Last")));
        assert_eq!(read(&file(&blocks)).map(|f| (f.loose.len(), f.groups.len())), Ok((MAX_ENTRIES - 1, 1)), "up to the limit");
        blocks.push(block(GROUP_START, &name_bytes("One more")));
        assert_eq!(read(&file(&blocks)), Err(AseError::TooManyEntries));

        let mut endless = file(&blocks[..1]);
        endless[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(read(&endless), Err(AseError::Truncated));
    }

    #[test]
    fn a_long_name_is_cut_and_an_unnamed_color_is_named_by_its_value() {
        let long = "x".repeat(60_000);
        let read = read(&file(&[color_block(&long, b"Gray", &[0.5], 2), color_block("", b"CMYK", &[0.1, 0.2, 0.3, 0.4], 2)])).unwrap();
        assert!(read.loose[0].name.len() < long.len() && long.starts_with(&read.loose[0].name));
        assert_eq!((read.loose[1].name.as_str(), read.loose[1].named), ("C=10 M=20 Y=30 K=40", false));
    }
}
