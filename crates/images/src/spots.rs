//! The spot channels of a Photoshop document or a TIFF, read from its image resources. No pixels
//! are decoded.

use craft_image_codecs::{ExtraSampleKind, InkSet};
use craft_psd::channel_resources::{AlternateSpotColor, alternate_spot_colors, display_info};
use craft_psd::resources::{ImageResource, decode_resource_name};
use designcraft_color::Color;
use designcraft_color::cms::lab::srgb_to_lab;

const PASCAL_NAMES: u16 = 1006;
const DISPLAY_INFO_OLD: u16 = 1007;
const UNICODE_NAMES: u16 = 1045;
const ALPHA_IDENTIFIERS: u16 = 1053;
const ALTERNATE_SPOT_COLORS: u16 = 1067;
const DISPLAY_INFO: u16 = 1077;
const WANTED: [u16; 6] = [PASCAL_NAMES, DISPLAY_INFO_OLD, UNICODE_NAMES, ALPHA_IDENTIFIERS, ALTERNATE_SPOT_COLORS, DISPLAY_INFO];

/// The DisplayInfo kind of a spot channel.
const SPOT: u8 = 2;

/// Most resource records looked at in a Photoshop document.
const MAX_RECORDS: usize = 4096;
/// Most bytes kept of one resource.
const MAX_RESOURCE: usize = 1 << 20;
/// Largest resource block read from a TIFF, whose reader copies every record.
const MAX_TIFF_BLOCK: usize = 16 << 20;
/// Most extra channels looked at; a Photoshop document has at most 56 channels.
const MAX_CHANNELS: usize = 1024;

/// What [`spot_channels`] found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpotChannels {
    /// Each spot channel's name as stored and its ink's colour at 100 % ([`Color::Cmyk`] or
    /// [`Color::Lab`]), in channel order.
    pub spots: Vec<(String, Color)>,
    /// The names of spot channels whose colour is in a colour space that isn't read.
    pub unreadable: Vec<String>,
    /// Extra samples of a TIFF that are not alpha, when the file names no channel.
    pub unnamed: usize,
    /// Why the image resources couldn't be read, or not to their end.
    pub damage: Option<String>,
}

/// The spot channels of a Photoshop document or TIFF; nothing for other formats.
pub fn spot_channels(bytes: &[u8]) -> SpotChannels {
    let is_tiff = crate::tiff_reduced::is_tiff(bytes);
    let (resources, damage) = if crate::is_psd(bytes) {
        psd_resources(bytes)
    } else if is_tiff {
        tiff_resources(bytes)
    } else {
        return SpotChannels::default();
    };
    let names = channel_names(&resources);
    let unnamed = if is_tiff && names.is_empty() && damage.is_none() { unnamed_samples(bytes) } else { 0 };
    let (spots, unreadable) = paired(&resources, names);
    SpotChannels { spots, unreadable, unnamed, damage }
}

fn psd_resources(bytes: &[u8]) -> (Vec<ImageResource>, Option<String>) {
    let head = match craft_psd::HeadView::from_bytes(bytes) {
        Ok(head) => head,
        Err(e) => return (Vec::new(), Some(e.to_string())),
    };
    let mut out: Vec<ImageResource> = Vec::new();
    for r in head.resources_limited(MAX_RECORDS) {
        match r {
            Ok(r) if WANTED.contains(&r.id) && !out.iter().any(|o| o.id == r.id) => {
                let data = r.data.get(..MAX_RESOURCE).unwrap_or(r.data).to_vec();
                out.push(ImageResource { signature: r.signature, id: r.id, name: Vec::new(), data });
            }
            Ok(_) => {}
            Err(e) => return (out, Some(e.to_string())),
        }
    }
    (out, None)
}

fn tiff_resources(bytes: &[u8]) -> (Vec<ImageResource>, Option<String>) {
    let (Some(block), _) = craft_image_codecs::tiff_photoshop_tags(bytes) else { return (Vec::new(), None) };
    if block.len() > MAX_TIFF_BLOCK {
        return (Vec::new(), Some("the image resources are too large".into()));
    }
    match craft_psd::tiff::resources_from_bytes(block) {
        Ok((mut resources, _)) => {
            resources.retain(|r| WANTED.contains(&r.id));
            resources.iter_mut().for_each(|r| r.data.truncate(MAX_RESOURCE));
            (resources, None)
        }
        Err(e) => (Vec::new(), Some(e.to_string())),
    }
}

fn data(resources: &[ImageResource], id: u16) -> &[u8] {
    resources.iter().find(|r| r.id == id).map(|r| r.data.as_slice()).unwrap_or_default()
}

/// The names of the extra channels: the Unicode ones, else the Pascal strings older files store.
fn channel_names(resources: &[ImageResource]) -> Vec<String> {
    let names: Vec<String> = craft_psd::unicode_names::records(data(resources, UNICODE_NAMES))
        .take(MAX_CHANNELS)
        .map(|record| {
            let units: Vec<u16> = record.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect();
            String::from_utf16_lossy(&units).trim_end_matches('\0').to_string()
        })
        .collect();
    if !names.is_empty() {
        return names;
    }
    let mut rest = data(resources, PASCAL_NAMES);
    let mut names = Vec::new();
    while names.len() < MAX_CHANNELS
        && let Some((len, tail)) = rest.split_first()
        && let Some((name, tail)) = tail.split_at_checked(usize::from(*len))
    {
        names.push(decode_resource_name(name));
        rest = tail;
    }
    names
}

/// The spot channels among `names`, which run beside the DisplayInfo records (the merged
/// transparency, when it is listed, is the first of both), and the names of those without a
/// readable colour.
fn paired(resources: &[ImageResource], names: Vec<String>) -> (Vec<(String, Color)>, Vec<String>) {
    let modern = resources.iter().any(|r| r.id == DISPLAY_INFO);
    let info = data(resources, if modern { DISPLAY_INFO } else { DISPLAY_INFO_OLD });
    let ids: Vec<u32> = data(resources, ALPHA_IDENTIFIERS).as_chunks::<4>().0.iter().take(MAX_CHANNELS + 1).map(|c| u32::from_be_bytes(*c)).collect();
    // The identifiers list the merged transparency even where the names and records leave it out.
    let ahead = usize::from(ids.len() == display_info(info, modern).len() + 1);
    let alternates: Vec<AlternateSpotColor> = alternate_spot_colors(data(resources, ALTERNATE_SPOT_COLORS)).collect();
    let (mut spots, mut unreadable) = (Vec::new(), Vec::new());
    for (k, (name, record)) in names.into_iter().zip(display_info(info, modern)).enumerate() {
        if record.kind != SPOT {
            continue;
        }
        let alternate = ids.get(k + ahead).and_then(|id| alternates.iter().find(|a| a.id == *id));
        match alternate.and_then(|a| ink_color(a.space, a.components)).or_else(|| ink_color(record.space, record.components)) {
            Some(color) => spots.push((name, color)),
            None => unreadable.push(name),
        }
    }
    (spots, unreadable)
}

/// A Photoshop colour structure as CMYK or Lab; `None` for a colour space that isn't read.
fn ink_color(space: u16, c: [u16; 4]) -> Option<Color> {
    let unit = |v: u16| f32::from(v) / 65535.0;
    let from_srgb = |rgb: [f32; 3]| {
        let lab = srgb_to_lab(rgb);
        Color::lab(lab.l, lab.a, lab.b)
    };
    Some(match space {
        0 => from_srgb([unit(c[0]), unit(c[1]), unit(c[2])]),
        // Stored inverted: 65535 is no ink.
        2 => Color::cmyk(1.0 - unit(c[0]), 1.0 - unit(c[1]), 1.0 - unit(c[2]), 1.0 - unit(c[3])),
        7 => Color::lab(f32::from(c[0].min(10000)) / 100.0, f32::from(c[1] as i16) / 100.0, f32::from(c[2] as i16) / 100.0),
        8 => from_srgb([1.0 - f32::from(c[0].min(10000)) / 10000.0; 3]),
        _ => return None,
    })
}

/// The samples of a TIFF's pixels past its colour ones that are not alpha.
fn unnamed_samples(bytes: &[u8]) -> usize {
    let Some(page) = crate::default_tiff_page(bytes) else { return 0 };
    if !page.extra_samples.is_empty() {
        return page.extra_samples.iter().filter(|s| !matches!(s, ExtraSampleKind::AssociatedAlpha | ExtraSampleKind::UnassociatedAlpha)).count();
    }
    let color = match page.photometric {
        Some(5) if page.ink_set.is_some_and(|set| set != InkSet::Cmyk) => return 0,
        Some(5) => 4,
        Some(0 | 1 | 3 | 4) => 1,
        _ => 3,
    };
    // Without the ExtraSamples tag, one sample more than the colour ones is alpha.
    usize::from(page.samples_per_pixel).saturating_sub(color + 1)
}

#[cfg(test)]
mod tests;
