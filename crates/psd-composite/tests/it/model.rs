//! Random layer trees, composited by the crate and by a small model that works out one pixel at a
//! time in premultiplied `f64`, with no buffers, bounds or shared code.

use craft_psd::{
    BlendMode, ChannelData, ColorMode, Compression, GroupSpec, LayerMask, LayerSpec, MaskData, MaskSpec, PixelData, PsdBuilder, PsdFile, Rect,
    TaggedBlock,
};
use designcraft_psd_composite::{Reason, Samples, Visibility, composite};

const W: i32 = 7;
const H: i32 = 5;

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) % n
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
    /// A sample, often one of the extremes.
    fn sample(&mut self) -> u8 {
        match self.below(4) {
            0 => 0,
            1 => 255,
            _ => self.below(256) as u8,
        }
    }
    /// A small rectangle around the canvas, partly or wholly outside it at times.
    fn rect(&mut self) -> Rect {
        let (left, top) = (self.below(12) as i32 - 4, self.below(10) as i32 - 4);
        Rect::from_xywh(left, top, 1 + self.below(9) as u32, 1 + self.below(7) as u32)
    }
}

#[derive(Clone)]
struct Mask {
    rect: Rect,
    data: Vec<u8>,
    outside: u8,
    disabled: bool,
}

enum Content {
    /// RGBA samples over a rectangle.
    Pixels(Rect, Vec<[u8; 4]>),
    Group(Vec<Item>),
}

struct Item {
    content: Content,
    mode: BlendMode,
    opacity: u8,
    fill: u8,
    visible: bool,
    clipped: bool,
    mask: Option<Mask>,
}

fn random_mask(r: &mut Rng) -> Option<Mask> {
    if !r.chance(35) {
        return None;
    }
    let rect = r.rect();
    let data = (0..rect.width() * rect.height()).map(|_| r.sample()).collect();
    Some(Mask { rect, data, outside: if r.chance(50) { 255 } else { 0 }, disabled: r.chance(20) })
}

/// `normal`: only layers and groups that mix in Normal mode, so that a pass-through group of them
/// is the same picture when it is rendered by itself.
fn random_stack(r: &mut Rng, depth: u32, normal: bool) -> Vec<Item> {
    const MODES: [BlendMode; 6] =
        [BlendMode::Normal, BlendMode::Multiply, BlendMode::Screen, BlendMode::Darken, BlendMode::Difference, BlendMode::HardLight];
    let mut items: Vec<Item> = Vec::new();
    for _ in 0..1 + r.below(4) {
        let group = depth < 3 && r.chance(35);
        let passes = group && r.chance(60);
        let mode = match (passes, normal) {
            (true, _) => BlendMode::PassThrough,
            (_, true) => BlendMode::Normal,
            _ => MODES[r.below(6) as usize],
        };
        // Isolated groups may hold anything: only what they are mixed with counts.
        let inside = (passes && normal) || r.chance(40);
        let content = if group {
            Content::Group(random_stack(r, depth + 1, inside))
        } else {
            let rect = r.rect();
            let opaque = r.chance(40);
            let count = rect.width() * rect.height();
            Content::Pixels(rect, (0..count).map(|_| [r.sample(), r.sample(), r.sample(), if opaque { 255 } else { r.sample() }]).collect())
        };
        // Fill is part of the blend in Difference, which the model leaves to other tests.
        let fill = if mode == BlendMode::Difference || r.chance(60) { 255 } else { r.sample() };
        let clipped = r.chance(35);
        let opacity = if r.chance(50) { 255 } else { r.sample() };
        items.push(Item { content, mode, opacity, fill, visible: r.chance(80), clipped, mask: random_mask(r) });
    }
    items
}

/// Layers, then a visible pass-through group with layers clipped to it, often inside another one.
fn clipped_group(r: &mut Rng, depth: u32) -> Vec<Item> {
    let mut items = random_stack(r, 3, false);
    let children = if depth < 2 && r.chance(50) { clipped_group(r, depth + 1) } else { random_stack(r, 2, false) };
    let opacity = if r.chance(50) { 255 } else { r.sample() };
    items.push(Item {
        content: Content::Group(children),
        mode: BlendMode::PassThrough,
        opacity,
        fill: 255,
        visible: true,
        clipped: false,
        mask: random_mask(r),
    });
    items.extend(random_stack(r, 2, false).into_iter().take(2).map(|c| Item { clipped: true, ..c }));
    items
}

// The model.

/// Premultiplied colour and alpha.
type Pixel = ([f64; 3], f64);

const CLEAR: Pixel = ([0.0; 3], 0.0);

fn blend(mode: BlendMode, b: f64, s: f64) -> f64 {
    match mode {
        BlendMode::Multiply => b * s,
        BlendMode::Screen => 1.0 - (1.0 - b) * (1.0 - s),
        BlendMode::Darken => b.min(s),
        BlendMode::Difference => (b - s).abs(),
        BlendMode::HardLight if s <= 0.5 => 2.0 * b * s,
        BlendMode::HardLight => 1.0 - 2.0 * (1.0 - b) * (1.0 - s),
        _ => s,
    }
}

fn at(rect: Rect, x: i32, y: i32) -> Option<usize> {
    let inside = x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom;
    inside.then(|| (y - rect.top) as usize * rect.width() as usize + (x - rect.left) as usize)
}

/// How much of the item shows at a pixel: its mask, opacity and Fill.
fn shown(item: &Item, x: i32, y: i32) -> f64 {
    let mask = match &item.mask {
        Some(m) if !m.disabled => f64::from(at(m.rect, x, y).map_or(m.outside, |i| m.data[i])) / 255.0,
        _ => 1.0,
    };
    mask * f64::from(item.opacity) / 255.0 * f64::from(item.fill) / 255.0
}

/// The item alone, before its mask and opacity.
fn alone(item: &Item, x: i32, y: i32) -> Pixel {
    match &item.content {
        Content::Pixels(rect, data) => at(*rect, x, y).map_or(CLEAR, |i| {
            let [r, g, b, a] = data[i].map(|v| f64::from(v) / 255.0);
            ([r * a, g * a, b * a], a)
        }),
        Content::Group(items) => flatten(items, x, y, CLEAR),
    }
}

fn straight((colour, alpha): Pixel) -> [f64; 3] {
    colour.map(|v| if alpha > 0.0 { v / alpha } else { 0.0 })
}

fn over(mode: BlendMode, below: Pixel, colour: [f64; 3], alpha: f64) -> Pixel {
    let b = straight(below);
    let mixed =
        std::array::from_fn(|i| below.0[i] * (1.0 - alpha) + colour[i] * alpha * (1.0 - below.1) + alpha * below.1 * blend(mode, b[i], colour[i]));
    (mixed, below.1 + alpha - below.1 * alpha)
}

/// The colour of `base` under the layers clipped to it.
fn clip(base: Pixel, clipped: &[&Item], x: i32, y: i32) -> [f64; 3] {
    clipped.iter().fold(straight(base), |colour, c| {
        let own = alone(c, x, y);
        over(c.mode, (colour, 1.0), straight(own), own.1 * shown(c, x, y)).0
    })
}

/// `mixed`, a pass-through group drawn over `below`, with the layers clipped to the group: what they
/// change on the group by itself, over `below`, is added.
fn with_clipped(group: &Item, clipped: &[&Item], (x, y): (i32, i32), below: Pixel, mixed: Pixel) -> Pixel {
    let base = alone(group, x, y);
    let alpha = base.1 * shown(group, x, y);
    let from = over(BlendMode::Normal, below, straight(base), alpha);
    let to = over(BlendMode::Normal, below, clip(base, clipped, x, y), alpha);
    let alpha = (mixed.1 + to.1 - from.1).clamp(0.0, 1.0);
    if alpha > 0.0 { (std::array::from_fn(|c| ((mixed.0[c] + to.0[c] - from.0[c]) / alpha).clamp(0.0, 1.0) * alpha), alpha) } else { CLEAR }
}

fn flatten(items: &[Item], x: i32, y: i32, mut below: Pixel) -> Pixel {
    for (i, item) in items.iter().enumerate() {
        // A clipped layer is drawn with its base; without one anywhere below it stands alone.
        let has_base = item.clipped && items[..i].iter().any(|b| !b.clipped);
        if !item.visible || has_base {
            continue;
        }
        let k = shown(item, x, y);
        let clipped: Vec<&Item> = items[i + 1..].iter().take_while(|c| c.clipped && !item.clipped).filter(|c| c.visible).collect();
        // A Fill below 100% makes a pass-through group an isolated one.
        if let (Content::Group(children), BlendMode::PassThrough, 255) = (&item.content, item.mode, item.fill) {
            let drawn = flatten(children, x, y, below);
            let mixed: Pixel = (std::array::from_fn(|c| below.0[c] * (1.0 - k) + drawn.0[c] * k), below.1 * (1.0 - k) + drawn.1 * k);
            below = if clipped.is_empty() { mixed } else { with_clipped(item, &clipped, (x, y), below, mixed) };
            continue;
        }
        let base = alone(item, x, y);
        below = over(item.mode, below, clip(base, &clipped, x, y), base.1 * k);
    }
    below
}

// The same tree as a file.

struct Format {
    mode: ColorMode,
    depth: u16,
    compression: Compression,
}

/// `pixels` in the file's format: gray takes the red sample, CMYK adds it as the black.
fn stored(format: &Format, pixels: &[[u8; 4]]) -> PixelData {
    let samples: Vec<u8> = pixels
        .iter()
        .flat_map(|&[r, g, b, a]| match format.mode {
            ColorMode::Grayscale => vec![r, a],
            // The builder takes inks, the inverse of what it stores.
            ColorMode::Cmyk => vec![255 - r, 255 - g, 255 - b, 255 - r, a],
            _ => vec![r, g, b, a],
        })
        .collect();
    let wide: Vec<u16> = samples.iter().map(|v| u16::from(*v) * 257).collect();
    match (format.mode, format.depth) {
        (ColorMode::Grayscale, 8) => PixelData::GrayA8(samples),
        (ColorMode::Grayscale, _) => PixelData::GrayA16(wide),
        (ColorMode::Cmyk, 8) => PixelData::Cmyka8(samples),
        (ColorMode::Cmyk, _) => PixelData::Cmyka16(wide),
        (_, 8) => PixelData::Rgba8(samples),
        _ => PixelData::Rgba16(wide),
    }
}

/// Adds `items` to the builder. `groups` collects each group's record index, to give it what the
/// builder has no field for.
fn push<'a>(b: &mut PsdBuilder, items: &'a [Item], format: &Format, records: &mut usize, groups: &mut Vec<(usize, &'a Item)>) {
    for item in items {
        // The layer, or the divider below a group.
        *records += 1;
        match &item.content {
            Content::Pixels(rect, data) => {
                let (w, h) = (rect.width() as u32, rect.height() as u32);
                let mut spec = LayerSpec::new("layer", rect.left, rect.top, w, h, stored(format, data));
                spec.blend_mode = item.mode;
                spec.opacity = item.opacity;
                spec.fill_opacity = Some(item.fill);
                spec.visible = item.visible;
                spec.clipping = item.clipped;
                spec.mask = item.mask.clone().map(|m| MaskSpec { rect: m.rect, data: m.data, default_color: m.outside, disabled: m.disabled });
                b.push_layer(spec);
            }
            Content::Group(children) => {
                b.begin_group(GroupSpec { blend_mode: item.mode, opacity: item.opacity, visible: item.visible, ..GroupSpec::new("group") });
                push(b, children, format, records, groups);
                b.end_group().unwrap();
                groups.push((*records, item));
                *records += 1;
            }
        }
    }
}

fn build(items: &[Item], format: &Format) -> PsdFile {
    let mut b = PsdBuilder::new(W as u32, H as u32).color_mode(format.mode).depth(format.depth).compression(format.compression);
    let mut groups = Vec::new();
    push(&mut b, items, format, &mut 0, &mut groups);
    let mut file = b.build().unwrap();
    let version = file.header.version;
    for (index, item) in groups {
        let rec = &mut file.layers_mut()[index];
        assert!(rec.section_type().is_folder());
        rec.clipping = u8::from(item.clipped);
        rec.blocks.push(TaggedBlock::fill_opacity(item.fill));
        if let Some(m) = &item.mask {
            let plane = m.data.iter().flat_map(|v| vec![*v; usize::from(format.depth / 8)]).collect::<Vec<u8>>();
            let (w, h) = m.rect.size().unwrap();
            rec.channels.push(ChannelData::encode(-2, format.compression, &plane, w, h, format.depth, version).unwrap());
            rec.mask = MaskData::Mask(LayerMask::new(m.rect, m.outside, if m.disabled { LayerMask::FLAG_DISABLED } else { 0 }));
        }
    }
    PsdFile::from_bytes(&file.to_bytes().unwrap()).unwrap()
}

/// Composites `items` in the format of `case` and compares every pixel with the model. Gives back how
/// many groups were drawn both by themselves and onto what is below them.
fn check(case: usize, items: &[Item]) -> usize {
    let formats = [
        Format { mode: ColorMode::Rgb, depth: 8, compression: Compression::Rle },
        Format { mode: ColorMode::Rgb, depth: 16, compression: Compression::ZipPrediction },
        Format { mode: ColorMode::Grayscale, depth: 8, compression: Compression::Raw },
        Format { mode: ColorMode::Grayscale, depth: 16, compression: Compression::Rle },
        Format { mode: ColorMode::Cmyk, depth: 8, compression: Compression::Zip },
        Format { mode: ColorMode::Cmyk, depth: 16, compression: Compression::Raw },
    ];
    let format = &formats[case % formats.len()];
    let file = build(items, format);
    let picture = composite(&file, &Visibility::saved(&file)).unwrap();
    // Only pass-through groups with layers clipped to them, which the model draws the same way.
    assert!(picture.approximated.iter().all(|a| a.reasons == [Reason::BlendMode]), "case {case}: {:?}", picture.approximated);
    // In 8-bit levels at both depths.
    let samples: Vec<f64> = match &picture.samples {
        Samples::U8(v) => v.iter().map(|v| f64::from(*v)).collect(),
        Samples::U16(v) => v.iter().map(|v| f64::from(*v) / 257.0).collect(),
        other => panic!("unexpected samples {other:?}"),
    };
    let channels: &[usize] = match format.mode {
        ColorMode::Grayscale => &[0],
        ColorMode::Cmyk => &[0, 1, 2, 0],
        _ => &[0, 1, 2],
    };
    assert_eq!(samples.len(), (W * H) as usize * (channels.len() + 1));
    for (i, got) in samples.chunks_exact(channels.len() + 1).enumerate() {
        let (x, y) = (i as i32 % W, i as i32 / W);
        let want = flatten(items, x, y, CLEAR);
        let (alpha, colour) = got.split_last().unwrap();
        assert!((alpha - want.1 * 255.0).abs() < 0.51, "case {case} ({x}, {y}): alpha {alpha}, model {}", want.1 * 255.0);
        // Below one 8-bit level of alpha there is no colour to compare.
        if *alpha >= 1.0 {
            let want = straight(want).map(|v| v * 255.0);
            for (got, c) in colour.iter().zip(channels) {
                assert!((got - want[*c]).abs() < 0.6, "case {case} ({x}, {y}) {:?}: {got}, model {}", format.mode, want[*c]);
            }
        }
    }
    picture.approximated.len()
}

#[test]
fn random_trees_match_the_model() {
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    for case in 0..600 {
        check(case, &random_stack(&mut r, 0, false));
    }
}

/// Layers clipped to pass-through groups of any mode, which few of the general trees have.
#[test]
fn layers_clipped_to_groups_match_the_model() {
    const TREES: usize = 300;
    let mut r = Rng(0x2545_f491_4f6c_dd1d);
    let both_ways: usize = (0..TREES).map(|case| check(case, &clipped_group(&mut r, 0))).sum();
    assert!(4 * both_ways > TREES, "{both_ways} groups in {TREES} trees are drawn both ways");
}
