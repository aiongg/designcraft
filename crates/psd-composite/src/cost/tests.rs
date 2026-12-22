//! What each kind of work adds to the smallest limit that composites a file. Each row grows one
//! thing and states what one more of it must cost, so a step whose charge is gone, or charged at
//! another weight than stated, fails its row.

use craft_psd::{
    BlendMode, Compression, GroupSpec, LayerRecord, LayerSpec, MaskSpec, PixelData, PsdBuilder, PsdError, PsdFile, Rect, Source, TaggedBlock,
};

use super::*;
use crate::{Limits, Visibility, composite_within};

/// The smallest work limit within which the file composites.
fn needed(file: &PsdFile) -> u64 {
    let visibility = Visibility::saved(file);
    let enough = |work: u64| {
        let limits = Limits { work, ..Limits::default() };
        match composite_within(file, &visibility, limits) {
            Ok(_) => true,
            Err(PsdError::LimitExceeded(_)) => false,
            Err(e) => panic!("{e}"),
        }
    };
    let (mut low, mut high) = (0, Limits::default().work);
    assert!(enough(high));
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        if enough(middle) { high = middle } else { low = middle }
    }
    high
}

/// Width of the canvases that are as wide as their layers get.
const WIDE: u32 = 2_000;

fn builder(width: u32, height: u32) -> PsdBuilder {
    PsdBuilder::new(width, height).compression(Compression::Raw)
}

/// An RGB layer of `w` by `h` pixels of one alpha.
fn layer(w: u32, h: u32, alpha: u8) -> LayerSpec {
    LayerSpec::new("layer", 0, 0, w, h, PixelData::Rgba8([10, 20, 30, alpha].repeat((w * h) as usize)))
}

/// A file of one-row layers on a canvas they fit on.
fn file(layers: Vec<LayerSpec>) -> PsdFile {
    let mut b = builder(WIDE, 1);
    for layer in layers {
        b.push_layer(layer);
    }
    b.build().unwrap()
}

/// `layers` in a group of `mode` and `opacity`, with `clipped` clipped to it.
fn grouped(mode: BlendMode, opacity: u8, layers: Vec<LayerSpec>, clipped: Vec<LayerSpec>) -> PsdFile {
    let mut b = builder(WIDE, 1);
    b.begin_group(GroupSpec { blend_mode: mode, opacity, ..GroupSpec::new("group") });
    for layer in layers {
        b.push_layer(layer);
    }
    b.end_group().unwrap();
    for layer in clipped {
        b.push_layer(LayerSpec { clipping: true, ..layer });
    }
    b.build().unwrap()
}

/// A one-pixel canvas with one `w` pixel wide layer, changed by `change`.
fn on_one_pixel(w: u32, change: impl FnOnce(&mut LayerRecord)) -> PsdFile {
    let mut b = builder(1, 1);
    b.push_layer(layer(w, 1, 255));
    let mut file = b.build().unwrap();
    change(&mut file.layers_mut()[0]);
    file
}

/// A ZIP stream of `empty` blocks that hold nothing, then one that holds `data` as it is.
fn zip(data: &[u8], empty: usize) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    out.extend([0, 0, 0, 0xff, 0xff].repeat(empty));
    let len = u16::try_from(data.len()).unwrap();
    out.push(1);
    out.extend(len.to_le_bytes());
    out.extend((!len).to_le_bytes());
    out.extend(data);
    let (a, b) = data.iter().fold((1u32, 0u32), |(a, b), v| {
        let a = (a + u32::from(*v)) % 65_521;
        (a, (a + b) % 65_521)
    });
    out.extend((b << 16 | a).to_be_bytes());
    out
}

/// Stores the first colour channel as `data`.
fn store(rec: &mut LayerRecord, compression: Compression, data: Vec<u8>) {
    let channel = &mut rec.channels[1];
    (channel.compression, channel.data) = (Some(compression), data);
}

/// An RLE row of one sample after `n` packets that give none.
fn padded_rle(n: usize) -> PsdFile {
    on_one_pixel(1, |rec| {
        let mut row = vec![0x80; n];
        row.extend([0, 7]);
        let mut data = u16::try_from(row.len()).unwrap().to_be_bytes().to_vec();
        data.extend(row);
        store(rec, Compression::Rle, data);
    })
}

fn moded(mode: BlendMode, fill: u8) -> impl Fn(u32) -> PsdFile {
    move |w| file(vec![LayerSpec { blend_mode: mode, fill_opacity: Some(fill), ..layer(w, 1, 255) }])
}

fn typed(alpha: u8) -> impl Fn(u32) -> PsdFile {
    move |w| file(vec![LayerSpec { extra_blocks: vec![TaggedBlock::new(*b"TySh", Vec::new())], ..layer(w, 1, alpha) }])
}

/// A pixel of an 8-bit RGB layer read into a buffer of its own.
const RENDERED: u64 = 4 * (ROW_BYTE + SAMPLE) + 16 * FILLED_BYTE;
/// Drawing a one-pixel layer, from its record on.
const SMALL_LAYER: u64 = RECORD + 2 * BLOCK + 32 * SETTING_BYTE + VISIT + 4 * (OPEN + CHUNK + ROW) + BUFFER + RENDERED + COMPOSITED + ROW;

#[test]
fn every_kind_of_work_is_charged() {
    let half = |w: u32| LayerSpec { blend_mode: BlendMode::Multiply, ..layer(w, 1, 128) };
    type Row<'a> = (&'a str, [u32; 2], &'a dyn Fn(u32) -> PsdFile, u64);
    let rows: &[Row<'_>] = &[
        // Reading.
        ("RLE bytes that give nothing", [100, 900], &|n| padded_rle(n as usize), RLE_BYTE),
        ("ZIP blocks that hold nothing", [300, 500], &|n| on_one_pixel(1, |r| store(r, Compression::Zip, zip(&[7], n as usize))), 5 * ZIP_BYTE),
        ("raw samples beside the canvas", [100, 900], &|w| on_one_pixel(w, |_| {}), 4 * ROW_BYTE),
        (
            "ZIP samples beside the canvas",
            [2_000, 3_000],
            &|w| on_one_pixel(w, |r| store(r, Compression::Zip, zip(&vec![7; w as usize], 0))),
            4 * ROW_BYTE + ZIP_BYTE + INFLATED_BYTE,
        ),
        (
            "predicted samples beside the canvas",
            [2_000, 3_000],
            &|w| on_one_pixel(w, |r| store(r, Compression::ZipPrediction, zip(&vec![7; w as usize], 0))),
            4 * ROW_BYTE + ZIP_BYTE + INFLATED_BYTE + PREDICTED_BYTE,
        ),
        (
            "rows of a raw layer",
            [100, 300],
            &|h| {
                let mut b = builder(1, 300);
                b.push_layer(layer(1, h, 255));
                b.build().unwrap()
            },
            RENDERED + COMPOSITED + 5 * ROW,
        ),
        (
            // A row of one sample is stored in two bytes, and two for its length.
            "rows of an RLE layer",
            [100, 300],
            &|h| {
                let mut b = builder(1, 300).compression(Compression::Rle);
                b.push_layer(layer(1, h, 255));
                b.build().unwrap()
            },
            RENDERED + COMPOSITED + 5 * ROW + 4 * (TABLE_ROW + 4 * RLE_BYTE),
        ),
        ("channels", [1, 4], &|n| on_one_pixel(1, |r| r.channels.truncate(n as usize)), OPEN + CHUNK + ROW + ROW_BYTE + SAMPLE),
        // Drawing.
        (
            "the canvas",
            [100, 900],
            &|w| {
                let mut b = builder(w, 1);
                b.push_layer(layer(1, 1, 255));
                b.build().unwrap()
            },
            16 * FILLED_BYTE + 4 * FINISHED,
        ),
        ("a layer", [100, 900], &|w| file(vec![layer(w, 1, 255)]), RENDERED + COMPOSITED),
        (
            "a masked layer",
            [100, 900],
            &|w| {
                let mask = MaskSpec { rect: Rect::from_xywh(0, 0, w, 1), data: vec![9; w as usize], default_color: 0, disabled: false };
                file(vec![LayerSpec { mask: Some(mask), ..layer(w, 1, 255) }])
            },
            RENDERED + COMPOSITED + ROW_BYTE + SAMPLE + 4 * FILLED_BYTE + MASKED,
        ),
        ("a mode by channel", [100, 900], &moded(BlendMode::Multiply, 255), RENDERED + COMPOSITED + 3 * CHANNEL),
        ("a whole-colour mode", [100, 900], &moded(BlendMode::Hue, 255), RENDERED + COMPOSITED + WHOLE_COLOR),
        ("Fill in the blend", [100, 900], &moded(BlendMode::ColorBurn, 99), RENDERED + COMPOSITED + PARTIAL_FILL),
        ("Dissolve", [100, 900], &moded(BlendMode::Dissolve, 255), RENDERED + COMPOSITED + NOISE),
        ("type edges", [100, 900], &typed(128), RENDERED + COMPOSITED + TYPE_LOOK + 3 * TYPE_CHANNEL),
        ("covered type", [100, 900], &typed(255), RENDERED + COMPOSITED + TYPE_LOOK),
        ("room around type", [100, 900], &typed(0), RENDERED + COMPOSITED + TYPE_LOOK),
        (
            "an isolated group",
            [100, 900],
            &|w| grouped(BlendMode::Normal, 255, vec![layer(w, 1, 255)], vec![]),
            RENDERED + 2 * COMPOSITED + 16 * FILLED_BYTE,
        ),
        (
            "a pass-through group at half opacity",
            [100, 900],
            &|w| grouped(BlendMode::PassThrough, 128, vec![layer(w, 1, 255)], vec![]),
            RENDERED + COMPOSITED + 16 * FILLED_BYTE + COPIED + MIXED,
        ),
        (
            "a clipped run",
            [100, 900],
            &|w| file(vec![layer(w, 1, 255), LayerSpec { clipping: true, ..layer(w, 1, 255) }]),
            2 * (RENDERED + COMPOSITED),
        ),
        (
            // Decoded once and drawn twice: onto the canvas and onto the group by itself.
            "a clipped run on a group of another mode",
            [100, 900],
            &|w| grouped(BlendMode::PassThrough, 255, vec![half(w)], vec![layer(w, 1, 255)]),
            2 * (RENDERED + COMPOSITED) + COMPOSITED + 2 * 3 * CHANNEL + 3 * 16 * FILLED_BYTE + 2 * COPIED + MIXED + SHIFTED,
        ),
        // Looking at the file.
        ("small layers", [10, 40], &|n| file(vec![layer(1, 1, 255); n as usize]), SMALL_LAYER),
        (
            // A stream of 12 bytes could hold 1032 times as much, and may until that is known.
            "small ZIP layers",
            [10, 40],
            &|n| {
                let mut file = file(vec![layer(1, 1, 255); n as usize]);
                file.layers_mut().iter_mut().for_each(|r| store(r, Compression::Zip, zip(&[7], 0)));
                file
            },
            SMALL_LAYER + ZIP_OPEN + 12 * (ZIP_BYTE + 1032 * INFLATED_BYTE),
        ),
        (
            "hidden layers",
            [10, 40],
            &|n| {
                let mut layers = vec![LayerSpec { visible: false, ..layer(1, 1, 255) }; n as usize];
                layers.push(layer(1, 1, 255));
                file(layers)
            },
            RECORD + 2 * BLOCK,
        ),
        (
            "blocks",
            [10, 40],
            &|n| file(vec![LayerSpec { extra_blocks: vec![TaggedBlock::new(*b"cust", vec![0; 8]); n as usize], ..layer(1, 1, 255) }]),
            BLOCK,
        ),
        (
            "bytes of settings",
            [100, 900],
            &|n| file(vec![LayerSpec { extra_blocks: vec![TaggedBlock::new(*b"lfx2", vec![0; n as usize])], ..layer(1, 1, 255) }]),
            SETTING_BYTE,
        ),
    ];
    for (name, [few, many], file, each) in rows {
        let grown = needed(&file(*many)) - needed(&file(*few));
        assert_eq!(grown, u64::from(many - few) * each, "{name}");
    }
}

/// Channels left in their source cost what the same channels cost in memory.
#[test]
fn a_file_read_from_its_source_costs_the_same() {
    let bytes = padded_rle(900).to_bytes().unwrap();
    let (memory, source) = (PsdFile::from_bytes(&bytes).unwrap(), PsdFile::from_source(Source::new(bytes)).unwrap());
    assert!(source.layers()[0].channels.iter().any(|c| c.stored.is_some()));
    assert_eq!(needed(&source), needed(&memory));
}

/// A damaged layer makes everything be drawn a second time, with the same allowance again.
#[test]
fn the_second_drawing_has_its_own_allowance() {
    let healthy = file(vec![layer(WIDE, 1, 255); 2]);
    let mut damaged = healthy.clone();
    damaged.layers_mut()[1].channels[3].compression = Some(Compression::Unknown(9));
    assert!(needed(&damaged) <= needed(&healthy));
}

/// The file the default limit is chosen for: 300 layers with masks that each cover half of a
/// canvas of 40 megapixels, in 8-bit RGB, RLE compressed without gain.
#[test]
fn the_default_limit_allows_a_large_file() {
    const LAYERS: u64 = 300;
    const PIXELS: u64 = 20_000_000;
    let layer = RENDERED + 4 * RLE_BYTE + COMPOSITED + RLE_BYTE + ROW_BYTE + SAMPLE + 4 * FILLED_BYTE + MASKED;
    let canvas = 2 * (16 * FILLED_BYTE + 4 * FINISHED);
    // Rows, strips and visits are too few to matter: one percent.
    let work = PIXELS * (LAYERS * layer + canvas) / 100 * 101;
    assert!(work <= Limits::default().work, "{work}");
}
