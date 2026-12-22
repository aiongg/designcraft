//! The alpha channels saved in a picture: its own transparency (of a PSD, a TIFF or a PNG), and the
//! extra channels a PSD (or PSB) or a TIFF keeps beside its colours. Listing them reads the headers only.

use craft_image_codecs::{ChannelLayout, DecodeWarning, ExtraSampleKind, Image, TiffBands};
use craft_psd::{ColorMode, Compression, Header, ImageData, ImageResource, LayerInfoPlacement, PsdError, PsdFile, Version};

/// The alpha channels of a picture.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AlphaChannels {
    /// The picture has transparency of its own (it is what the picture is drawn with).
    pub transparency: bool,
    /// The names of the other extra channels, spot channels among them, in file order: the
    /// position is what [`AlphaSource::Channel`] takes. "Alpha 1", "Alpha 2"… (by position) for
    /// those the file doesn't name.
    pub channels: Vec<String>,
}

/// Which alpha channel [`alpha_plane`] reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlphaSource {
    /// The picture's own transparency.
    Transparency,
    /// An extra channel, by its position in [`AlphaChannels::channels`].
    Channel(usize),
}

/// One channel's values, 0 (outside) to 255 (inside), row by row, turned upright as the decoded
/// picture is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlphaPlane {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// What a PSD's list of channel names calls the merged transparency.
const TRANSPARENCY_NAME: &str = "Transparency";

/// The alpha channels of a PSD, PSB, TIFF or PNG; other formats have none here. An error (in English)
/// when the file is too damaged to tell.
pub fn alpha_channels(bytes: &[u8]) -> Result<AlphaChannels, String> {
    if crate::is_psd(bytes) {
        psd_channels(bytes)
    } else if crate::tiff_reduced::is_tiff(bytes) {
        tiff_channels(bytes)
    } else {
        Ok(AlphaChannels { transparency: clear_png(bytes), channels: Vec::new() })
    }
}

/// Whether `bytes` are a PNG with transparency.
fn clear_png(bytes: &[u8]) -> bool {
    crate::png_facts(bytes).is_some_and(|png| png.transparency)
}

/// The values of one alpha channel, 8 bits each (deeper channels are scaled down). An error (in
/// English) when the picture has no such channel, is damaged, or is past the size pictures are
/// decoded at.
pub fn alpha_plane(bytes: &[u8], which: AlphaSource) -> Result<AlphaPlane, String> {
    if crate::is_psd(bytes) {
        psd_plane(bytes, which)
    } else if crate::tiff_reduced::is_tiff(bytes) {
        tiff_plane(bytes, which)
    } else if which == AlphaSource::Transparency && clear_png(bytes) {
        let picture = crate::decode_rgba(bytes).ok_or("The picture is damaged or too large to read.")?;
        let (width, height) = picture.dimensions();
        Ok(AlphaPlane { width, height, data: picture.pixels().map(|p| p.0[3]).collect() })
    } else {
        Err(missing(which))
    }
}

fn missing(which: AlphaSource) -> String {
    match which {
        AlphaSource::Transparency => "The picture has no transparency.".into(),
        AlphaSource::Channel(i) => format!("The picture has no alpha channel at index {i}."),
    }
}

fn unreadable(e: impl std::fmt::Display) -> String {
    format!("The picture's channels can't be read: {e}.")
}

/// The names of `kept` of a file's `own` extra channels (the transparency not counted), from the
/// list `names` the file saves.
///
/// The list pairs with the samples past the colours in file order. It includes the transparency
/// when it has an entry for each of those samples; some writers leave the transparency out, and
/// then it has one entry fewer. `transparency` is that sample's position among them. A list of any
/// other length includes it when it starts with the name the transparency is given.
fn own_names(mut names: Vec<String>, own: usize, kept: usize, transparency: Option<usize>) -> Vec<String> {
    if let Some(at) = transparency
        && at < names.len()
        && names.len() != own
        && (names.len() == own.saturating_add(1) || names.first().is_some_and(|n| n == TRANSPARENCY_NAME))
    {
        names.remove(at);
    }
    (0..kept)
        .map(|i| names.get(i).filter(|n| !n.trim().is_empty()).cloned().unwrap_or_else(|| format!("Alpha {}", i.saturating_add(1))))
        .collect()
}

// ---------- PSD ----------

/// The colour channels of `file`'s merged image and its alpha channels. In the merged image the
/// colours come first, then the transparency, then the other channels. `None` for a multichannel
/// document, whose channels are all inks.
fn describe_psd(file: &PsdFile) -> Option<(usize, AlphaChannels)> {
    let colours = file.header.color_mode.color_channels()?;
    let extra = usize::from(file.header.channels.saturating_sub(colours));
    let transparency = file.merged_has_alpha();
    let own = extra.saturating_sub(usize::from(transparency));
    let channels = own_names(file.alpha_channel_names(), own, own, transparency.then_some(0));
    Some((usize::from(colours), AlphaChannels { transparency, channels }))
}

fn psd_channels(bytes: &[u8]) -> Result<AlphaChannels, String> {
    let header = Header::from_bytes(bytes).map_err(unreadable)?;
    if header.color_mode.color_channels().is_none_or(|colours| header.channels <= colours) {
        return Ok(AlphaChannels::default());
    }
    // The layer section says whether the first extra channel is the transparency. Refusing the
    // file in the preflight ends the read there, before the merged image.
    let mut found = None;
    let _ = PsdFile::from_bytes_and_merged_preflight(
        bytes,
        |file| {
            found = describe_psd(file);
            Err(PsdError::Unsupported("only the headers are read".into()))
        },
        |_| false,
    );
    if let Some((_, channels)) = found {
        return Ok(channels);
    }
    // A damaged layer section: the picture is drawn from the merged image alone.
    let (file, _) = PsdFile::from_bytes_salvaging(bytes).map_err(unreadable)?;
    Ok(describe_psd(&file).map(|(_, channels)| channels).unwrap_or_default())
}

fn psd_plane(bytes: &[u8], which: AlphaSource) -> Result<AlphaPlane, String> {
    let (file, _) = crate::psd::open(bytes).ok_or("The picture is damaged or too large to read.")?;
    let (colours, found) = describe_psd(&file).ok_or_else(|| missing(which))?;
    let plane = match which {
        AlphaSource::Transparency if found.transparency => colours,
        AlphaSource::Channel(i) if i < found.channels.len() => colours.saturating_add(usize::from(found.transparency)).saturating_add(i),
        _ => return Err(missing(which)),
    };
    let header = &file.header;
    let rows = usize::try_from(header.height).map_err(unreadable)?;
    // The merged image's planes lie one after another.
    let first = plane.saturating_mul(rows);
    let stored = file.image_data.row_decoder(header).and_then(|d| d.rows(first, first.saturating_add(rows))).map_err(unreadable)?;
    let data = match header.depth {
        8 => stored,
        16 => stored.as_chunks::<2>().0.iter().map(|b| ((u32::from(u16::from_be_bytes(*b)) * 255 + 32_767) / 65_535) as u8).collect(),
        32 => stored.as_chunks::<4>().0.iter().map(|b| to_u8(f32::from_be_bytes(*b))).collect(),
        depth => return Err(unreadable(format!("{depth} bits per channel"))),
    };
    Ok(AlphaPlane { width: header.width, height: header.height, data })
}

/// A sample from 0 to 1 as 0 to 255; one that isn't a number is 0.
fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

// ---------- TIFF ----------

fn tiff_channels(bytes: &[u8]) -> Result<AlphaChannels, String> {
    let page = crate::default_tiff_page(bytes).ok_or_else(|| unreadable("no image directory"))?;
    // The decoder's own reading of the directory, so that the channels listed are the ones it
    // hands back.
    let bands = TiffBands::open(bytes, None, &crate::decode_options().limits).map_err(unreadable)?;
    let layout = bands.layout();
    let transparency = layout.has_alpha();
    // A palette index is one sample, though it decodes to three colours.
    let colours = if page.photometric == Some(3) { 1 } else { layout.color_channels() };
    let samples = usize::from(page.samples_per_pixel);
    let own = samples.saturating_sub(colours).saturating_sub(usize::from(transparency));
    let alpha_at = transparency.then(|| {
        page.extra_samples
            .iter()
            .position(|k| matches!(k, ExtraSampleKind::AssociatedAlpha | ExtraSampleKind::UnassociatedAlpha))
            .filter(|at| colours.saturating_add(*at) < samples)
            .unwrap_or(0)
    });
    // Damaged names leave the channels to be told apart by their numbers.
    let names = bands
        .meta
        .photoshop_resources
        .as_deref()
        .and_then(|tag| craft_psd::tiff::resources_from_bytes(tag).ok())
        .map(|(resources, _)| listed_names(resources))
        .unwrap_or_default();
    Ok(AlphaChannels { transparency, channels: own_names(names, own, own.min(bands.extra_samples()), alpha_at) })
}

/// The channel names saved in `resources`, read as a PSD's are.
fn listed_names(resources: Vec<ImageResource>) -> Vec<String> {
    PsdFile {
        header: Header::new(Version::Psd, 1, 1, 1, 8, ColorMode::Grayscale),
        color_mode_data: Vec::new(),
        resources,
        layer_info: None,
        layer_info_placement: LayerInfoPlacement::Section,
        global_layer_mask: None,
        global_blocks: Vec::new(),
        layer_mask_trailing: Vec::new(),
        image_data: ImageData::new(Compression::Raw, Vec::new()),
        write_as_psb: false,
    }
    .alpha_channel_names()
}

fn tiff_plane(bytes: &[u8], which: AlphaSource) -> Result<AlphaPlane, String> {
    const TOO_LARGE: &str = "The picture is too large to read its channels.";
    if crate::too_large_to_decode(bytes) {
        return Err(TOO_LARGE.into());
    }
    let mut image = craft_image_codecs::decode_with(bytes, &crate::decode_options()).map_err(unreadable)?;
    let layout = image.layout();
    let i = match which {
        AlphaSource::Transparency if layout.has_alpha() => return Ok(plane_of(&image, layout.color_channels())),
        AlphaSource::Transparency => return Err(missing(which)),
        AlphaSource::Channel(i) => i,
    };
    let (width, height) = image.dimensions();
    let Some(extra) = image.meta.extra_samples.get_mut(i) else {
        // The decoder leaves the extra samples out when they don't fit its memory limit.
        let dropped = image.warnings.iter().any(|w| matches!(w, DecodeWarning::ExtraSamplesDropped { .. }));
        return Err(if dropped { TOO_LARGE.into() } else { missing(which) });
    };
    let samples = std::mem::take(&mut extra.data);
    let plane = Image::from_raw(width, height, ChannelLayout::Gray, image.sample_type(), samples).map_err(unreadable)?;
    Ok(plane_of(&plane, 0))
}

/// Channel `channel` of `image`, 8 bits a pixel.
fn plane_of(image: &Image, channel: usize) -> AlphaPlane {
    let (width, height) = image.dimensions();
    let channels = image.layout().channels();
    let data = (0..image.pixel_count()).map(|p| to_u8(image.sample_normalized(p * channels + channel))).collect();
    AlphaPlane { width, height, data }
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft_psd::{LayerSpec, PixelData, PsdBuilder};

    const W: u32 = 12;
    const H: u32 = 8;

    /// A plane holding `value` where `on(x, y)` and 0 elsewhere.
    fn mask(value: u8, on: impl Fn(u32, u32) -> bool) -> Vec<u8> {
        (0..W * H).map(|i| if on(i % W, i / W) { value } else { 0 }).collect()
    }

    /// Three planes no two of which could be taken for each other: the transparency, "Left" and
    /// "Base".
    fn masks() -> [Vec<u8>; 3] {
        [mask(255, |x, y| x + y > 2), mask(200, |x, _| x < 4), mask(130, |_, y| y > 5)]
    }

    fn pascal(names: &[&str]) -> ImageResource {
        ImageResource::new(1006, names.iter().flat_map(|n| std::iter::once(n.len() as u8).chain(n.bytes())).collect())
    }

    /// An RGB PSD whose merged image holds `extra` after its colours. With a layer, `transparency`
    /// marks the first of them as the merged transparency; a flat file has nothing but its names.
    fn psd(version: Version, depth: u16, layered: bool, transparency: bool, names: &[&str], extra: &[&Vec<u8>]) -> Vec<u8> {
        let mut builder = PsdBuilder::new(W, H).version(version).depth(depth).resource(pascal(names));
        if layered {
            builder.push_layer(LayerSpec::new("Layer", 0, 0, W, H, PixelData::Rgba8(vec![90; (W * H * 4) as usize])));
        }
        let mut file = builder.build().unwrap();
        if let Some(info) = &mut file.layer_info {
            info.merged_alpha = transparency;
        }
        file.header.channels = 3 + extra.len() as u16;
        let colour = vec![77; (W * H) as usize];
        let planes: Vec<u8> = [&colour, &colour, &colour]
            .into_iter()
            .chain(extra.iter().copied())
            .flatten()
            .flat_map(|&v| std::iter::repeat_n(v, usize::from(depth / 8)))
            .collect();
        file.image_data = ImageData::encode(Compression::Rle, &planes, &file.header).unwrap();
        file.to_bytes().unwrap()
    }

    /// An 8-bit RGB TIFF with `extra` samples of the given ExtraSamples kinds after its colours,
    /// pixel by pixel or plane by plane.
    fn tiff(planar: bool, extra: &[(u16, &Vec<u8>)], names: &[&str]) -> Vec<u8> {
        const BYTE: u16 = 1;
        const SHORT: u16 = 3;
        const LONG: u16 = 4;
        let colour = vec![77; (W * H) as usize];
        let planes: Vec<&Vec<u8>> = [&colour, &colour, &colour].into_iter().chain(extra.iter().map(|(_, p)| *p)).collect();
        let strips: Vec<Vec<u8>> = if planar {
            planes.iter().map(|p| p.to_vec()).collect()
        } else {
            vec![(0..(W * H) as usize).flat_map(|i| planes.iter().map(move |p| p[i])).collect()]
        };
        let mut out = b"II*\0\0\0\0\0".to_vec();
        let mut offsets = Vec::new();
        for s in &strips {
            offsets.push(out.len() as u32);
            out.extend(s);
        }
        let resources: Vec<u32> = craft_psd::tiff::resources_to_bytes(&[pascal(names)]).unwrap().into_iter().map(u32::from).collect();
        let fields: Vec<(u16, u16, Vec<u32>)> = vec![
            (256, LONG, vec![W]),
            (257, LONG, vec![H]),
            (258, SHORT, vec![8; planes.len()]),
            (259, SHORT, vec![1]),
            (262, SHORT, vec![2]),
            (273, LONG, offsets),
            (277, SHORT, vec![planes.len() as u32]),
            (278, LONG, vec![H]),
            (279, LONG, strips.iter().map(|s| s.len() as u32).collect()),
            (284, SHORT, vec![if planar { 2 } else { 1 }]),
            (338, SHORT, extra.iter().map(|(kind, _)| u32::from(*kind)).collect()),
            (34377, BYTE, resources),
        ];
        let mut directory = (fields.len() as u16).to_le_bytes().to_vec();
        for (tag, kind, values) in fields {
            let size = match kind {
                BYTE => 1,
                SHORT => 2,
                _ => 4,
            };
            let mut data: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes().into_iter().take(size)).collect();
            if data.len() > 4 {
                let at = out.len() as u32;
                out.extend(&data);
                data = at.to_le_bytes().to_vec();
            }
            data.resize(4, 0);
            directory.extend(tag.to_le_bytes());
            directory.extend(kind.to_le_bytes());
            directory.extend((values.len() as u32).to_le_bytes());
            directory.extend(data);
        }
        directory.extend([0; 4]);
        let at = out.len() as u32;
        out[4..8].copy_from_slice(&at.to_le_bytes());
        out.extend(directory);
        out
    }

    /// Checks that `file` lists `names` and that each name's plane, and the transparency's, is the
    /// mask saved for it.
    fn check(case: &str, file: &[u8], transparency: Option<&Vec<u8>>, channels: &[(&str, &Vec<u8>)]) {
        let found = alpha_channels(file).unwrap();
        assert_eq!(found.transparency, transparency.is_some(), "{case}");
        assert_eq!(found.channels, channels.iter().map(|(name, _)| *name).collect::<Vec<_>>(), "{case}");
        let read = |which| alpha_plane(file, which).map(|p| (p.width, p.height, p.data));
        assert_eq!(read(AlphaSource::Transparency).ok(), transparency.map(|t| (W, H, t.clone())), "{case}: transparency");
        for (i, (name, mask)) in channels.iter().enumerate() {
            assert_eq!(read(AlphaSource::Channel(i)), Ok((W, H, mask.to_vec())), "{case}: {name}");
        }
        assert!(read(AlphaSource::Channel(channels.len())).is_err(), "{case}");
    }

    /// Each name goes with the mask saved under it, whether or not the picture has transparency
    /// and whether or not the list of names counts it.
    #[test]
    fn psd_channel_names_go_with_their_planes() {
        let [t, left, base] = masks();
        let both = [("Left", &left), ("Base", &base)];
        let all: [&Vec<u8>; 3] = [&t, &left, &base];
        check("transparency named", &psd(Version::Psd, 8, true, true, &["Transparency", "Left", "Base"], &all), Some(&t), &both);
        check("transparency left out", &psd(Version::Psd, 8, true, true, &["Left", "Base"], &all), Some(&t), &both);
        check("flat, 16 bits", &psd(Version::Psb, 16, false, true, &["Transparency", "Left", "Base"], &all), Some(&t), &both);
        check("layers, no transparency", &psd(Version::Psd, 8, true, false, &["Left", "Base"], &all[1..]), None, &both);
        check("flat, no transparency", &psd(Version::Psb, 16, false, false, &["Left", "Base"], &all[1..]), None, &both);
        check("unnamed", &psd(Version::Psd, 8, true, true, &[], &all), Some(&t), &[("Alpha 1", &left), ("Alpha 2", &base)]);
    }

    /// As in a PSD, in either sample order. The transparency is the first sample marked as alpha,
    /// wherever it stands.
    #[test]
    fn tiff_channel_names_go_with_their_samples() {
        let [t, left, base] = masks();
        let both = [("Left", &left), ("Base", &base)];
        for planar in [false, true] {
            let case = |name: &str| format!("{name}, planar {planar}");
            let named = ["Transparency", "Left", "Base"];
            check(&case("alpha first"), &tiff(planar, &[(1, &t), (0, &left), (2, &base)], &named), Some(&t), &both);
            check(&case("alpha left out"), &tiff(planar, &[(1, &t), (0, &left), (0, &base)], &named[1..]), Some(&t), &both);
            check(&case("alpha second"), &tiff(planar, &[(0, &left), (2, &t), (0, &base)], &["Left", "Own", "Base"]), Some(&t), &both);
            check(&case("no alpha"), &tiff(planar, &[(0, &left), (0, &base)], &named[1..]), None, &both);
        }
    }

    /// Cut, corrupted and overstated files are read or refused, never a panic, and a plane that is
    /// read is as large as it says.
    #[test]
    fn hostile_files_are_read_or_refused() {
        let [t, left, base] = masks();
        let names = ["Transparency", "Left", "Base"];
        let psd = psd(Version::Psd, 8, true, true, &names, &[&t, &left, &base]);
        let mut counted = psd.clone();
        counted[13] = 56; // more channels than the merged image holds
        let files = [psd, counted, tiff(false, &[(1, &t), (0, &left), (0, &base)], &names), tiff(true, &[(0, &left), (0, &base)], &names[1..])];
        let read = |file: &[u8]| {
            let last = alpha_channels(file).map_or(0, |c| c.channels.len()).saturating_sub(1);
            for which in [AlphaSource::Transparency, AlphaSource::Channel(0), AlphaSource::Channel(last), AlphaSource::Channel(99)] {
                if let Ok(p) = alpha_plane(file, which) {
                    assert_eq!(p.data.len() as u64, u64::from(p.width) * u64::from(p.height));
                }
            }
        };
        assert!(alpha_plane(&files[1], AlphaSource::Channel(50)).is_err());
        for file in &files {
            for cut in 0..file.len() {
                read(&file[..cut]);
                let mut bad = file.clone();
                bad[cut] = 0xFF;
                read(&bad);
            }
        }
        assert_eq!(alpha_channels(b"\x89PNG\r\n\x1a\n"), Ok(AlphaChannels::default()));
    }
}
