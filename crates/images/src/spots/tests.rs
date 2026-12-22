//! Each test file is built here from its channels.

use craft_psd::channel_resources::{DisplayInfo, pascal_names};

use super::*;

/// An extra channel as the image resources describe it.
#[derive(Clone, Copy)]
struct Channel {
    name: &'static str,
    id: u32,
    kind: u8,
    space: u16,
    components: [u16; 4],
}

const fn channel(name: &'static str, id: u32, kind: u8, space: u16, components: [u16; 4]) -> Channel {
    Channel { name, id, kind, space, components }
}

const TRANSPARENCY: Channel = channel("Transparency", 0, 0, 0, [0; 4]);
const MATTE: Channel = channel("Matte", 3, 1, 0, [65535, 0, 0, 0]);
/// CMYK 0 30 100 0.
const GOLD: Channel = channel("Gold", 4, SPOT, 2, [65535, 45875, 0, 65535]);
/// Lab 70 -1 2.5.
const SILVER: Channel = channel("Silver", 5, SPOT, 7, [7000, (-100i16).cast_unsigned(), 250, 0]);

fn gold_and_silver() -> [(&'static str, Color); 2] {
    [("Gold", Color::cmyk(0.0, 0.3, 1.0, 0.0)), ("Silver", Color::lab(70.0, -1.0, 2.5))]
}

/// The DisplayInfo records of `channels`, each followed by `pad`.
fn display_records(channels: &[Channel], pad: &[u8]) -> Vec<u8> {
    let record = |c: &Channel| DisplayInfo { space: c.space, components: c.components, opacity: 100, kind: c.kind }.to_bytes();
    channels.iter().flat_map(|c| [record(c).as_slice(), pad].concat()).collect()
}

/// The resources of `channels`, whose identifier list is `ids`. Every spot has an Alternate Spot Colors record.
fn resources(channels: &[Channel], ids: &[u32]) -> Vec<ImageResource> {
    let spots: Vec<&Channel> = channels.iter().filter(|c| c.kind == SPOT).collect();
    let mut alternates = vec![0, 1];
    alternates.extend((spots.len() as u16).to_be_bytes());
    for c in spots {
        alternates.extend(c.id.to_be_bytes());
        alternates.extend([c.space].iter().chain(&c.components).flat_map(|v| v.to_be_bytes()));
    }
    let info = [[0, 0, 0, 1].as_slice(), &display_records(channels, &[])].concat();
    vec![
        ImageResource::new(PASCAL_NAMES, pascal_names(channels.iter().map(|c| c.name))),
        ImageResource::new(DISPLAY_INFO, info),
        ImageResource::new(UNICODE_NAMES, craft_psd::unicode_names::write(channels.iter().map(|c| c.name))),
        ImageResource::new(ALPHA_IDENTIFIERS, ids.iter().flat_map(|id| id.to_be_bytes()).collect()),
        ImageResource::new(ALTERNATE_SPOT_COLORS, alternates),
    ]
}

fn block(resources: &[ImageResource]) -> Vec<u8> {
    craft_psd::tiff::resources_to_bytes(resources).unwrap()
}

/// A Photoshop document up to the end of its image resources.
fn psd(block: &[u8]) -> Vec<u8> {
    let mut out = b"8BPS\0\x01\0\0\0\0\0\0\0\x03".to_vec();
    out.extend([0, 0, 0, 1, 0, 0, 0, 1, 0, 8, 0, 3]); // 1 × 1 pixel, 8 bits, RGB
    out.extend([0; 4]); // no colour mode data
    out.extend((block.len() as u32).to_be_bytes());
    out.extend(block);
    out
}

fn shorts(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn long(value: usize) -> Vec<u8> {
    (value as u32).to_le_bytes().to_vec()
}

/// A TIFF of one 8-bit pixel: RGB (`photometric` 2) or CMYK (5) with the `extra` samples, and `block` as its image
/// resources.
fn tiff(photometric: u16, extra: &[u16], block: Option<&[u8]>) -> Vec<u8> {
    const PIXEL_AT: usize = 8;
    const IFD_AT: usize = 16;
    let samples = extra.len() + if photometric == 5 { 4 } else { 3 };
    // Tag, type, count, value.
    let mut entries = vec![
        (256, 4, 1, long(1)),
        (257, 4, 1, long(1)),
        (258, 3, samples, shorts(&vec![8; samples])),
        (259, 3, 1, shorts(&[1])),
        (262, 3, 1, shorts(&[photometric])),
        (273, 4, 1, long(PIXEL_AT)),
        (277, 3, 1, shorts(&[samples as u16])),
        (278, 4, 1, long(1)),
        (279, 4, 1, long(samples)),
    ];
    if !extra.is_empty() {
        entries.push((338, 3, extra.len(), shorts(extra)));
    }
    if let Some(block) = block {
        entries.push((34377, 1, block.len(), block.to_vec()));
    }
    let mut out = [b"II*\0".as_slice(), &long(IFD_AT), &[0; IFD_AT - PIXEL_AT], &shorts(&[entries.len() as u16])].concat();
    let values_at = IFD_AT + 2 + entries.len() * 12 + 4;
    let mut values = Vec::new();
    for (tag, kind, count, mut value) in entries {
        out.extend(shorts(&[tag, kind]));
        out.extend(long(count));
        if value.len() <= 4 {
            value.resize(4, 0);
            out.extend(value);
        } else {
            out.extend(long(values_at + values.len()));
            values.extend(value);
            values.resize(values.len().next_multiple_of(2), 0);
        }
    }
    out.extend([0; 4]); // no further directory
    out.extend(values);
    out
}

type Wrap = fn(&[u8]) -> Vec<u8>;

/// The files that carry a resource block. The TIFF's extra samples are of an unspecified kind, as spot channels are.
const FILES: [(&str, Wrap); 2] = [("PSD", psd), ("TIFF", |block| tiff(2, &[0, 0, 0], Some(block)))];

fn close(a: Color, b: Color) -> bool {
    let pairs = match (a, b) {
        (Color::Cmyk { c, m, y, k }, Color::Cmyk { c: c2, m: m2, y: y2, k: k2 }) => vec![(c, c2), (m, m2), (y, y2), (k, k2)],
        (Color::Lab { l, a, b }, Color::Lab { l: l2, a: a2, b: b2 }) => vec![(l, l2), (a, a2), (b, b2)],
        _ => return false,
    };
    pairs.iter().all(|(a, b)| (a - b).abs() < 1e-4)
}

#[test]
fn spot_channels_keep_their_names_and_colours_whether_the_merged_transparency_is_listed() {
    let old = |channels: &[Channel]| {
        let names = pascal_names(channels.iter().map(|c| c.name));
        vec![ImageResource::new(PASCAL_NAMES, names), ImageResource::new(DISPLAY_INFO_OLD, display_records(channels, &[0]))]
    };
    let (without, with) = ([MATTE, GOLD, SILVER], [TRANSPARENCY, MATTE, GOLD, SILVER]);
    for (case, resources) in [
        ("no transparency", resources(&without, &[3, 4, 5])),
        ("transparency listed", resources(&with, &[0, 3, 4, 5])),
        ("transparency only among the identifiers", resources(&without, &[0, 3, 4, 5])),
        ("resources of older versions", old(&without)),
        ("resources of older versions, transparency listed", old(&with)),
    ] {
        for (kind, file) in FILES {
            let found = spot_channels(&file(&block(&resources)));
            let same = found.spots.len() == 2 && found.spots.iter().zip(gold_and_silver()).all(|(f, w)| f.0 == w.0 && close(f.1, w.1));
            assert!(same, "{kind}, {case}: {found:?}");
            assert_eq!((found.unreadable.len(), found.unnamed, found.damage), (0, 0, None), "{kind}, {case}");
        }
    }
}

/// The more exact colour of the Alternate Spot Colors record wins, and it is the channel's own.
#[test]
fn a_channel_takes_the_alternate_colour_with_its_identifier() {
    let rough = |c: Channel| Channel { space: 0, components: [40000; 4], ..c };
    let exact = resources(&[MATTE, GOLD, SILVER], &[]);
    for ids in [[3, 4, 5].as_slice(), &[0, 3, 4, 5]] {
        let mut all = resources(&[MATTE, rough(GOLD), rough(SILVER)], ids);
        all.retain(|r| r.id != ALTERNATE_SPOT_COLORS);
        all.extend(exact.iter().filter(|r| r.id == ALTERNATE_SPOT_COLORS).cloned());
        let found = spot_channels(&psd(&block(&all))).spots;
        assert!(found.len() == 2 && found.iter().zip(gold_and_silver()).all(|(f, w)| close(f.1, w.1)), "{ids:?}: {found:?}");
    }
}

#[test]
fn a_tiff_without_names_counts_its_extra_samples_that_are_not_alpha() {
    let cases: [(u16, &[u16], usize); 7] = [(2, &[], 0), (2, &[0], 1), (2, &[1], 0), (2, &[2], 0), (2, &[2, 0], 1), (5, &[0, 0], 2), (5, &[2], 0)];
    for (photometric, extra, unnamed) in cases {
        let found = spot_channels(&tiff(photometric, extra, None));
        assert_eq!(found, SpotChannels { unnamed, ..Default::default() }, "photometric {photometric}, extra samples {extra:?}");
    }
}

#[test]
fn colour_structures_are_read_in_their_own_space() {
    let read = |space: u16, components: [u16; 4]| {
        let ink = channel("Ink", 3, SPOT, space, components);
        spot_channels(&psd(&block(&resources(&[ink], &[3]))))
    };
    let color = |space, components| read(space, components).spots[0].1;
    // CMYK is stored inverted: 0 is full ink.
    assert!(close(color(2, [0, 65535, 65535, 65535]), Color::cmyk(1.0, 0.0, 0.0, 0.0)));
    assert!(close(color(2, [65535, 65535, 65535, 0]), Color::cmyk(0.0, 0.0, 0.0, 1.0)));
    let (a, b) = ((-12800i16).cast_unsigned(), 12700);
    assert!(close(color(7, [10000, a, b, 0]), Color::lab(100.0, -128.0, 127.0)));
    let lab = |space, components| match color(space, components) {
        Color::Lab { l, a, b } => (l, a, b),
        other => panic!("{other:?} is not Lab"),
    };
    // Grey is stored as ink: more is darker.
    let [none, half, full] = [0, 5000, 10000].map(|ink| lab(8, [ink, 0, 0, 0]));
    assert!(none.0 > half.0 && half.0 > full.0, "{none:?} {half:?} {full:?}");
    assert!([none, half, full].iter().all(|(_, a, b)| a.abs() < 0.1 && b.abs() < 0.1), "grey is neutral");
    let (red, blue) = (lab(0, [65535, 0, 0, 0]), lab(0, [0, 0, 65535, 0]));
    assert!(red.1 > 0.0 && red.2 > 0.0 && blue.2 < 0.0, "{red:?} {blue:?}");
    // A colour book's space.
    let unread = read(3, [1, 2, 3, 4]);
    assert_eq!((unread.spots.len(), unread.unreadable), (0, vec!["Ink".to_string()]));
}

#[test]
fn a_block_or_file_cut_anywhere_gives_no_wrong_ink() {
    let block = block(&resources(&[MATTE, GOLD, SILVER], &[0, 3, 4, 5]));
    for (kind, file) in FILES {
        let whole = file(&block);
        let all = spot_channels(&whole).spots;
        assert_eq!(all.len(), 2, "{kind}");
        let check = |what: &str, n: usize, bytes: &[u8]| {
            let found = spot_channels(bytes).spots;
            assert!(all.starts_with(&found), "{kind} with its {what} cut at {n}: {found:?}");
        };
        for n in 0..block.len() {
            check("resource block", n, &file(&block[..n]));
        }
        for n in 0..whole.len() {
            check("bytes", n, &whole[..n]);
        }
    }
}

/// Identifiers one more than the names mean a merged transparency only when it is there.
#[test]
fn a_name_list_that_ends_early_gives_no_ink_the_colour_of_the_next() {
    let whole = resources(&[MATTE, GOLD, SILVER], &[3, 4, 5]);
    let all = spot_channels(&psd(&block(&whole))).spots;
    let names = whole.iter().position(|r| r.id == UNICODE_NAMES).unwrap();
    for n in 0..whole[names].data.len() {
        let mut cut = whole.clone();
        cut[names].data.truncate(n);
        let found = spot_channels(&psd(&block(&cut))).spots;
        assert!(all.starts_with(&found), "names cut at {n}: {found:?}");
    }
}
