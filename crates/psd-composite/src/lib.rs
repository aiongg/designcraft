//! # designcraft-psd-composite
//!
//! Flattens the layers of a PSD or PSB file that [`craft_psd`] parsed, for any choice of visible
//! layers, and reads the choices the file's layer comps hold.
//!
//! A file stores its flattened picture ([`PsdFile::decode_merged`]) only for the visibility it
//! was saved with. Show that one while [`Visibility::saved`] is what the user wants: it is what
//! the program that saved the file rendered. For another choice, [`composite`] works the picture
//! out from the layers.
//!
//! ```
//! use craft_psd::{LayerSpec, PixelData, PsdBuilder};
//! use designcraft_psd_composite::{Samples, Visibility, composite};
//!
//! let mut b = PsdBuilder::new(1, 1);
//! b.push_layer(LayerSpec::new("Red", 0, 0, 1, 1, PixelData::Rgba8(vec![255, 0, 0, 255])));
//! b.push_layer(LayerSpec::new("Blue", 0, 0, 1, 1, PixelData::Rgba8(vec![0, 0, 255, 255])));
//! let file = b.build()?;
//!
//! let mut visibility = Visibility::saved(&file);
//! visibility.set(1, false);
//! let picture = composite(&file, &visibility)?;
//! assert_eq!(picture.samples, Samples::U8(vec![255, 0, 0, 255]));
//! assert!(picture.approximated.is_empty());
//! # Ok::<(), designcraft_psd_composite::Error>(())
//! ```
//!
//! ## What is drawn
//!
//! RGB, grayscale and CMYK files at 8 and 16 bits per channel, blended in the file's own colour
//! mode without a colour conversion. Other colour modes and depths are
//! [`PsdError::Unsupported`].
//!
//! * Layer pixels at their offsets, and solid colour fills stored without pixels when their
//!   colour is in the file's colour mode. Type, shapes, other fills and smart objects draw the
//!   pixels the file stores for them.
//! * Opacity, Fill opacity and every known blend mode, six of them only closely in CMYK
//!   ([`Reason::BlendMode`]).
//! * Layer and group masks: the value outside their rectangle, density, disabled masks. Vector
//!   masks where the file stores them rendered.
//! * Clipping groups, isolated and pass-through groups, and files with or without a background.
//!
//! ## What is not
//!
//! Layer effects, adjustment layers, smart filter masks, feathered masks, Blend If, knockouts
//! and the other cases of [`Reason`] are left out. [`Composite::approximated`] names every
//! visible layer that has one of them, so that a program can tell its user. [`approximations`]
//! names them without drawing, except for damage that shows only when pixels are decoded.
//!
//! Type edges are mixed at the reference editor's default text blending gamma. It is a setting of
//! that program, which files don't record.
//!
//! ## How long it takes
//!
//! As long as the file asks for: the work grows with the number of layers times the size of the
//! canvas, and a small file can claim a lot of both. A program that can't wait for the end calls
//! [`composite_within`] with a stop check, which is asked between small steps.

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod blend;
mod buffer;
mod comps;
mod draw;
mod scene;

pub use comps::{CompVisibility, LayerComp, LayerComps};

use std::collections::{BTreeSet, HashMap};

use craft_psd::float::DECODE_BUDGET;
use craft_psd::{ColorMode, LayerRecord, PsdError, PsdFile, Rect};

use buffer::{Budget, Buffer, Fail, STRIP_PIXELS};

/// The most groups a layer can be inside. A file that nests deeper is refused.
pub const MAX_GROUP_DEPTH: usize = 100;

/// Which layers of a file are visible, one choice per record of [`PsdFile::layers`].
///
/// A layer is named by its index there, as everywhere in `craft_psd`: names repeat, and ids may
/// be missing. A group's choice hides what is in it without changing the choices inside. Records
/// that only mark where a group ends are ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Visibility {
    visible: Vec<bool>,
}

impl Visibility {
    /// The visibility the file was saved with.
    pub fn saved(file: &PsdFile) -> Self {
        Visibility { visible: file.layers().iter().map(LayerRecord::is_visible).collect() }
    }

    /// The choice for layer `index`, whatever its groups say; `None` when there is no such layer.
    pub fn get(&self, index: usize) -> Option<bool> {
        self.visible.get(index).copied()
    }

    /// Shows or hides layer `index`. `false` when there is no such layer.
    pub fn set(&mut self, index: usize, visible: bool) -> bool {
        let Some(slot) = self.visible.get_mut(index) else { return false };
        *slot = visible;
        true
    }

    /// Shows or hides the first layer of `file` whose [`LayerRecord::layer_id`] is `id`: the way
    /// to carry a choice over to a later version of the file, where the index can differ.
    /// `false` when the file has no such layer.
    pub fn set_by_id(&mut self, file: &PsdFile, id: u32, visible: bool) -> bool {
        file.layers().iter().position(|rec| rec.layer_id() == Some(id)).is_some_and(|index| self.set(index, visible))
    }

    /// [`Self::set_by_id`] for many layers, looking through the file once. Gives back the ids
    /// that no layer has, in the order given.
    pub fn set_many_by_id(&mut self, file: &PsdFile, choices: impl IntoIterator<Item = (u32, bool)>) -> Vec<u32> {
        let mut layers = HashMap::new();
        for (index, rec) in file.layers().iter().enumerate() {
            if let Some(id) = rec.layer_id() {
                layers.entry(id).or_insert(index);
            }
        }
        let mut missing = Vec::new();
        for (id, visible) in choices {
            if !layers.get(&id).is_some_and(|index| self.set(*index, visible)) {
                missing.push(id);
            }
        }
        missing
    }
}

/// Why there is no picture.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The stop check of [`composite_within`] said to stop. This says nothing about the file.
    #[error("compositing was stopped")]
    Stopped,
    /// The file can't be composited, or not within the limits: [`composite_within`] lists the
    /// cases.
    #[error(transparent)]
    Psd(#[from] PsdError),
}

/// What compositing may use before it gives up with [`PsdError::LimitExceeded`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Limits {
    /// Bytes held at once: the canvas in floating point, the finished samples, the buffers of
    /// groups, clipping groups and masks, and opened channels: a ZIP compressed one with its
    /// encoded and its decoded bytes. A block of a layer's settings counts with 48 times its
    /// length while it is parsed, about the most its parsed form can take. Not counted is what
    /// stays small or within the size of the file: the layer tree, a list of each layer's blocks,
    /// and the rows being decoded, about 1 MiB or one row at a time.
    pub memory: u64,
}

impl Default for Limits {
    /// The memory `craft_psd` allows one decode ([`DECODE_BUDGET`]).
    fn default() -> Self {
        Limits { memory: DECODE_BUDGET }
    }
}

/// Why a layer could not be drawn as the file describes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Reason {
    /// It has layer effects, which are not drawn.
    Effects,
    /// It is an adjustment layer, which is not applied. Layers clipped to it are drawn onto what is
    /// below it.
    Adjustment,
    /// It is a smart object with filters switched on. The pixels stored for it are drawn, which
    /// show the filters without the filters' mask. Always reported, also when there is no mask to
    /// miss and the pixels are right.
    SmartFilters,
    /// Its blend mode is unknown and drawn as Normal, is Dissolve, whose pattern of pixels
    /// differs, or in a CMYK file is Hue, Saturation, Color, Luminosity, Darker Color or Lighter
    /// Color, whose result on inks is only close. For a layer clipped to another: its Fill is
    /// below 100% in one of the eight modes in which Fill is part of the blend, and only covers
    /// less here. For a pass-through group with layers clipped to it: it is not the same picture
    /// when it is rendered by itself, because it holds type, a layer in another mode than Normal
    /// or, in a group inside it, an adjustment layer with layers clipped to it. A group that holds
    /// an adjustment layer directly is rendered by itself in the reference editor too.
    BlendMode,
    /// Its vector mask is not stored rendered, or has a density or feather.
    VectorMask,
    /// Its mask has a feather, which is not applied, or the file describes a mask and lacks its
    /// pixels.
    Mask,
    /// Its pixels or its mask can't be read. The layer is left out, with the layers clipped to
    /// it, or for a group with what is in it: the picture is the one with that layer hidden.
    Damaged,
    /// The file stores no pixels for it, or not every colour channel. A missing channel is drawn
    /// as black, in CMYK as no ink.
    MissingPixels,
    /// It shows only over some tones (Blend If), which is not applied.
    BlendRanges,
    /// It has a knockout, leaves out colour channels, blends the layers clipped to it one by one
    /// or keeps its transparency out of the blend. None of these is applied.
    AdvancedBlending,
    /// It is a shape with a stroke and has layers clipped to it. The stroke, stored in one
    /// picture with the fill, belongs above them and is drawn below.
    Stroke,
    /// It is an artboard, whose background and edges are not drawn, or a frame, whose stroke is
    /// not.
    Board,
}

/// A visible layer that could not be drawn as the file describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Approximated {
    /// Its index in [`PsdFile::layers`].
    pub layer: usize,
    /// Why, each reason once.
    pub reasons: Vec<Reason>,
}

/// The samples of a [`Composite`], at the file's depth.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Samples {
    /// 8 bits per channel.
    U8(Vec<u8>),
    /// 16 bits per channel.
    U16(Vec<u16>),
}

/// The flattened layers.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Composite {
    /// Width of the canvas in pixels.
    pub width: u32,
    /// Height of the canvas in pixels.
    pub height: u32,
    /// The file's colour mode, which the samples are in. Its profile, if any, is
    /// [`PsdFile::icc_profile`].
    pub color_mode: ColorMode,
    /// Row by row, for each pixel its colour channels, then its alpha. The colour is not
    /// multiplied by the alpha or matted, and is as the file stores it: in CMYK the maximum is
    /// no ink. A fully transparent pixel is white. The document's spot and alpha channels are not
    /// here: they are separate planes of the merged image.
    pub samples: Samples,
    /// The visible layers that could not be drawn as the file describes them, in file order.
    /// Empty when nothing was left out.
    pub approximated: Vec<Approximated>,
}

/// Flattens the layers of `file` that `visibility` shows, within the default [`Limits`] and
/// however long it takes. The errors are those of [`composite_within`], without
/// [`Error::Stopped`].
pub fn composite(file: &PsdFile, visibility: &Visibility) -> Result<Composite, Error> {
    composite_within(file, visibility, Limits::default(), &|| false)
}

/// [`composite`] within `limits`, and only until `stop` says `true`: because the user cancelled, or
/// too much time has passed. This crate reads no clock.
///
/// ```
/// use std::time::{Duration, Instant};
///
/// use craft_psd::{LayerSpec, PixelData, PsdBuilder};
/// use designcraft_psd_composite::{Error, Limits, Visibility, composite_within};
///
/// let mut b = PsdBuilder::new(1, 1);
/// b.push_layer(LayerSpec::new("Red", 0, 0, 1, 1, PixelData::Rgba8(vec![255, 0, 0, 255])));
/// let file = b.build()?;
///
/// let start = Instant::now();
/// let late = || start.elapsed() > Duration::from_secs(20);
/// match composite_within(&file, &Visibility::saved(&file), Limits::default(), &late) {
///     Ok(picture) => assert_eq!(picture.width, 1),
///     Err(Error::Stopped) => println!("This layer choice takes too long to show."),
///     Err(e) => return Err(e),
/// }
/// # Ok::<(), Error>(())
/// ```
///
/// `stop` is asked before every step, and not again once it has said `true`: the call then ends
/// with [`Error::Stopped`]. One step is one of these:
///
/// * a layer record, or 4096 blocks of one that has more;
/// * looking at one layer or group;
/// * parsing one block of a visible layer's settings;
/// * opening one channel of a layer or mask;
/// * decoding about 1 MiB of a channel's rows, or one row when it is longer;
/// * drawing, copying or finishing a strip of about 65,000 pixels, or one row when it is longer. A
///   strip of a layer is drawn onto every buffer that needs it: the canvas and at most one for each
///   group around the layer.
///
/// Their number grows with the layers times the strips of the canvas and of their channels, however
/// groups are nested. It doubles when a layer turns out to be damaged, because the picture is then
/// drawn a second time.
///
/// What `craft_psd` does in one call can't be interrupted. The longest is opening a ZIP compressed
/// channel, which inflates all of it: bounded by the channel's bytes in the file and by its decoded
/// size, which must fit [`Limits::memory`] together. Decoding RLE rows is bounded by their bytes in
/// the file, and parsing a block of settings by its own, 48 times which must fit.
///
/// So the call can go on for a while after `stop` has said `true`. Don't wait for it: leave it to its
/// thread and drop the result when it comes. Until then it holds its memory, so don't start another
/// drawing of the same file meanwhile.
///
/// # Errors
///
/// [`Error::Stopped`] when `stop` says so. Otherwise [`Error::Psd`]:
///
/// * [`PsdError::LimitExceeded`] and [`PsdError::OutOfMemory`] when it takes too much memory. The
///   first also for groups nested deeper than [`MAX_GROUP_DEPTH`] and for a channel larger than
///   `craft_psd` decodes;
/// * [`PsdError::Unsupported`] for a colour mode or depth that isn't drawn;
/// * [`PsdError::Invalid`] for a file without layers or a `visibility` for another number of layers;
/// * [`PsdError::Read`] when the file's source fails or changes meanwhile.
///
/// A damaged layer is not an error: it is left out and reported as [`Reason::Damaged`].
pub fn composite_within(file: &PsdFile, visibility: &Visibility, limits: Limits, stop: &dyn Fn() -> bool) -> Result<Composite, Error> {
    check(file, visibility)?;
    let budget = Budget::new(limits.memory, stop);
    match file.header.color_mode {
        ColorMode::Grayscale => flatten::<2>(file, visibility, budget),
        ColorMode::Rgb => flatten::<4>(file, visibility, budget),
        ColorMode::Cmyk => flatten::<5>(file, visibility, budget),
        mode => Err(unsupported(mode)),
    }
}

/// The layers [`composite_within`] would report in [`Composite::approximated`], found from the
/// layers' settings without decoding a pixel, so it takes a fraction of the time and memory.
///
/// Pixels and masks that can't be decoded are found only by drawing: a layer that looks sound here
/// can still be reported as [`Reason::Damaged`] there.
///
/// `stop` is asked as in [`composite_within`], before each layer record, layer and block of settings.
/// The errors are the same too, except that no canvas has to fit into the memory.
pub fn approximations(file: &PsdFile, visibility: &Visibility, limits: Limits, stop: &dyn Fn() -> bool) -> Result<Vec<Approximated>, Error> {
    check(file, visibility)?;
    let budget = Budget::new(limits.memory, stop);
    match file.header.color_mode {
        ColorMode::Grayscale => report::<2>(file, visibility, &budget),
        ColorMode::Rgb => report::<4>(file, visibility, &budget),
        ColorMode::Cmyk => report::<5>(file, visibility, &budget),
        mode => Err(unsupported(mode)),
    }
}

/// Whether `file` has layers of a depth that is drawn, and `visibility` is for them.
fn check(file: &PsdFile, visibility: &Visibility) -> Result<(), Error> {
    let header = &file.header;
    header.validate()?;
    if !matches!(header.depth, 8 | 16) {
        return Err(PsdError::Unsupported(format!("compositing layers of {} bits per channel", header.depth)).into());
    }
    if file.layers().is_empty() {
        return Err(PsdError::Invalid("the file has no layers to composite".into()).into());
    }
    if visibility.visible.len() != file.layers().len() {
        return Err(PsdError::Invalid("the visibility is for a file with another number of layers".into()).into());
    }
    Ok(())
}

fn unsupported(mode: ColorMode) -> Error {
    PsdError::Unsupported(format!("compositing layers in color mode {mode:?}")).into()
}

/// [`approximations`] with `N` samples per pixel, the alpha included.
fn report<const N: usize>(file: &PsdFile, visibility: &Visibility, budget: &Budget<'_>) -> Result<Vec<Approximated>, Error> {
    let canvas = Rect::from_xywh(0, 0, file.header.width, file.header.height);
    scene::read::<N>(file, visibility, &BTreeSet::new(), canvas, budget).map(|(_, approximated)| approximated)
}

/// [`composite_within`] with `N` samples per pixel, the alpha included.
fn flatten<const N: usize>(file: &PsdFile, visibility: &Visibility, budget: Budget<'_>) -> Result<Composite, Error> {
    let header = &file.header;
    let canvas = Rect::from_xywh(0, 0, header.width, header.height);
    let mut cx = draw::Canvas { header, budget, damaged: BTreeSet::new() };
    // The canvas and the finished samples are held together: both must fit before either exists.
    let samples = buffer::area(canvas).saturating_mul(N as u64);
    let finished = samples.saturating_mul(u64::from(header.depth / 8));
    cx.budget.fits(finished.saturating_add(samples.saturating_mul(size_of::<f32>() as u64)))?;
    cx.budget.take(finished)?;
    // Damage shows only when a layer is decoded, which can be after a part of it was drawn. The
    // picture is then drawn once more without the damaged layers, which reads nothing new.
    let (out, approximated) = loop {
        let known = cx.damaged.len();
        let (nodes, approximated) = scene::read::<N>(file, visibility, &cx.damaged, canvas, &cx.budget)?;
        let mut out = Buffer::new(canvas, [0.0; N], &mut cx.budget)?;
        draw::stack(&nodes, &mut [&mut out], &mut cx).map_err(Fail::into_error)?;
        if cx.damaged.len() == known {
            break (out, approximated);
        }
        if known > 0 {
            return Err(PsdError::Read("the file changed while its layers were read".into()).into());
        }
        out.release(&mut cx.budget);
    };
    let samples = if header.depth == 16 {
        Samples::U16(quantized(&out.px, 65535.0, |v| v as u16, &cx.budget)?)
    } else {
        Samples::U8(quantized(&out.px, 255.0, |v| v as u8, &cx.budget)?)
    };
    Ok(Composite { width: header.width, height: header.height, color_mode: header.color_mode, samples, approximated })
}

/// The pixels as whole samples of 0 to `max`, rounded. Their memory is already taken.
fn quantized<T, const N: usize>(px: &[[f32; N]], max: f32, sample: impl Fn(f32) -> T, budget: &Budget<'_>) -> Result<Vec<T>, Error> {
    let mut out = Vec::new();
    out.try_reserve_exact(px.len().saturating_mul(N)).map_err(|_| PsdError::OutOfMemory("not enough memory for the composited picture"))?;
    for strip in px.chunks(STRIP_PIXELS) {
        budget.step()?;
        for p in strip {
            let transparent = (p[N - 1] * max).round() <= 0.0;
            for (i, v) in p.iter().enumerate() {
                out.push(sample(if transparent && i < N - 1 { max } else { (v.clamp(0.0, 1.0) * max).round() }));
            }
        }
    }
    Ok(out)
}
