//! The layers of a placed Photoshop document (PSD or PSB), and its picture with another choice of
//! visible ones.
//!
//! The picture for a choice is a flat file of the same kind: colour mode, depth, size, resolution
//! and ICC profile of the original, and no layers. Everything that reads a placed document's
//! merged picture reads that copy the same way.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use craft_psd::compression::packbits;
use craft_psd::resources::ids;
use craft_psd::{ColorMode, HeadView, LayerNode, PsdError, PsdFile, Source, Version};
use designcraft_psd_composite::{
    Approximated, Composite, Error, LayerComp, LayerComps, Limits, MAX_GROUP_DEPTH, Reason, Samples, Visibility, approximations, composite_within,
};

use crate::psd::MAX_RGBA_BYTES;

/// The most bytes the keys of a file's layers take together. A key holds the names of the groups
/// around the layer, so nested groups with long names need far more than the file's size.
const MAX_KEY_BYTES: usize = 8 << 20;

/// The largest canvas, in pixels, whose layers are drawn in a browser, where drawing holds up the
/// page.
const MAX_BROWSER_PIXELS: u64 = 2_000_000;

/// The largest canvas side of a PSD; a larger one is a PSB.
const MAX_PSD_SIDE: u32 = 30_000;

/// Image resource with the list of layer comps.
const COMP_LIST: u16 = 1065;
/// The longest list of comps, and the longest comp settings of one layer, that are read. Parsed they
/// can take 48 times as much.
const MAX_COMP_BLOCK: usize = 1 << 20;
/// The most bytes of comp settings parsed: those of all layers, once for each comp.
const MAX_COMP_BYTES: usize = 32 << 20;
/// The most layers and settings blocks looked at: those of the file, once for each comp.
const MAX_COMP_STEPS: usize = 16_000_000;
/// The most answers of [`LayeredPicture::comps`]: one for each layer and comp.
const MAX_COMP_ANSWERS: usize = 1_000_000;

/// A layer or group of a placed document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PictureLayer {
    /// Names it among the file's layers: its groups' names and its own, joined by `/`. `\`, `/` and
    /// `#` in a name are written with a `\` before them. The second, third… of the layers with one
    /// name in one group, counted from the top, has `#2`, `#3`… after its name.
    pub key: String,
    pub name: String,
    /// How many groups it is in.
    pub depth: usize,
    /// Its own switch as the file saves it, whatever its groups say.
    pub visible: bool,
}

/// A layer comp: for each of the layers, whether it shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PictureComp {
    pub name: String,
    pub shows: Vec<bool>,
}

/// Why a document's layers can't be listed, or not be chosen: the picture saved in the file shows, or,
/// when there is no file to read, its preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayerProblem {
    /// Its colour mode or bit depth isn't drawn from layers.
    Unsupported,
    TooLarge,
    /// Larger than what a browser draws without freezing the page.
    TooLargeHere,
    /// Drawing was stopped.
    TooLong,
    Damaged,
    /// The linked file can't be had.
    Missing,
    /// The linked file isn't the one that was placed.
    Changed,
}

impl LayerProblem {
    /// The reason in English, which is also the key of its translations.
    pub fn text(self) -> &'static str {
        match self {
            Self::Unsupported => "Layers can't be chosen in a file of this color mode or bit depth. The picture saved in the file is shown.",
            Self::TooLarge => "The file is too large to choose its layers. The picture saved in the file is shown.",
            Self::TooLargeHere => "The file is too large to choose its layers in a browser. The picture saved in the file is shown.",
            Self::TooLong => "Drawing the chosen layers takes too long. The picture saved in the file is shown.",
            Self::Damaged => "The layers of the file can't be read. The picture saved in the file is shown.",
            Self::Missing => "The linked file is missing, so its layers can't be drawn as chosen. Its preview is shown.",
            Self::Changed => "The linked file has changed, so its layers can't be drawn as chosen until the link is updated. Its preview is shown.",
        }
    }
}

impl From<PsdError> for LayerProblem {
    fn from(e: PsdError) -> Self {
        match e {
            PsdError::LimitExceeded(_) | PsdError::OutOfMemory(_) => Self::TooLarge,
            PsdError::Unsupported(_) => Self::Unsupported,
            _ => Self::Damaged,
        }
    }
}

impl From<Error> for LayerProblem {
    fn from(e: Error) -> Self {
        match e {
            Error::Stopped => Self::TooLong,
            Error::Psd(e) => e.into(),
            _ => Self::Damaged,
        }
    }
}

/// The document with a choice of layers, flattened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlatPicture {
    /// A PSD or PSB file without layers.
    pub psd: Vec<u8>,
    /// How many visible layers are not drawn exactly.
    pub approximated: usize,
    /// How many visible layers are left out because they are damaged. They don't count as
    /// approximated.
    pub unreadable: usize,
}

/// A parsed document and its layers, top first, each group before what it holds.
pub struct LayeredPicture {
    file: PsdFile,
    layers: Vec<PictureLayer>,
    /// For each of `layers`, its index in the file's records.
    records: Vec<usize>,
}

impl LayeredPicture {
    /// [`Self::read_shared`] of a copy of `bytes`, which is made only for a file with layers.
    pub fn read(bytes: &[u8]) -> Result<Option<Self>, LayerProblem> {
        if !may_have_layers(bytes) {
            return Ok(None);
        }
        let mut copy = Vec::new();
        copy.try_reserve_exact(bytes.len()).map_err(|_| LayerProblem::TooLarge)?;
        copy.extend_from_slice(bytes);
        Self::read_shared(Arc::new(copy))
    }

    /// The document in `bytes`, which are kept: pixels stay in them until they are drawn. `None`: not
    /// a PSD, or one without layers. Layers that can't be read are an error, though the merged
    /// picture may be sound. A damaged merged picture isn't noticed: the layers can be drawn without
    /// it.
    pub fn read_shared(bytes: Arc<Vec<u8>>) -> Result<Option<Self>, LayerProblem> {
        if !may_have_layers(&bytes) {
            return Ok(None);
        }
        // Drawing needs no global block but the one that can hold the layers. Others can be most of
        // the file (embedded smart objects), so they aren't read into memory.
        let defer = |key: &[u8; 4], _| !matches!(key, b"Layr" | b"Lr16" | b"Lr32");
        let (file, _) = PsdFile::from_source_deferring(Source::new(bytes), defer, |_| Ok(false), |_| false)?;
        if file.unreadable_layer_block().is_some() {
            return Err(LayerProblem::Damaged);
        }
        let (layers, records) = rows(&file)?;
        Ok((!layers.is_empty()).then_some(LayeredPicture { file, layers, records }))
    }

    pub fn layers(&self) -> &[PictureLayer] {
        &self.layers
    }

    /// The comps that record which layers are visible, in file order.
    ///
    /// Reading them parses every layer's settings once for each comp, without a way to stop. So the
    /// work is checked first, and [`LayerProblem::TooLarge`] beyond: a list of comps or one layer's
    /// settings over 1 MiB (48 MiB while parsed), settings of all layers times comps over 32 MiB,
    /// layers with their blocks times comps over 16 million, or layers times comps over a million.
    /// That is well under a second of work.
    pub fn comps(&self) -> Result<Vec<PictureComp>, LayerProblem> {
        let Some(list) = self.file.resource(COMP_LIST) else { return Ok(Vec::new()) };
        if list.data.len() > MAX_COMP_BLOCK {
            return Err(LayerProblem::TooLarge);
        }
        let comps: Vec<LayerComp> = LayerComps::read(&self.file)?.comps.into_iter().filter(|c| c.captures_visibility).collect();
        if comps.is_empty() {
            return Ok(Vec::new());
        }
        if self.layers.len().saturating_mul(comps.len()) > MAX_COMP_ANSWERS {
            return Err(LayerProblem::TooLarge);
        }
        let (mut settings, mut steps) = (0usize, 0usize);
        for record in self.file.layers() {
            let len = record.block(b"shmd").map_or(0, |b| b.data.len());
            if len > MAX_COMP_BLOCK {
                return Err(LayerProblem::TooLarge);
            }
            settings = settings.saturating_add(len);
            steps = steps.saturating_add(record.blocks.len()).saturating_add(1);
        }
        if settings.saturating_mul(comps.len()) > MAX_COMP_BYTES || steps.saturating_mul(comps.len()) > MAX_COMP_STEPS {
            return Err(LayerProblem::TooLarge);
        }
        let comp = |comp: LayerComp| {
            let shown = comp.visibility(&self.file).visibility;
            PictureComp { name: comp.name, shows: self.records.iter().map(|record| shown.get(*record).unwrap_or(false)).collect() }
        };
        Ok(comps.into_iter().map(comp).collect())
    }

    /// Why its layers can be listed and not chosen, by its header alone.
    pub fn problem(&self) -> Option<LayerProblem> {
        let header = &self.file.header;
        let drawn = matches!(header.color_mode, ColorMode::Rgb | ColorMode::Grayscale | ColorMode::Cmyk) && matches!(header.depth, 8 | 16);
        let pixels = u64::from(header.width).saturating_mul(u64::from(header.height));
        if !drawn {
            Some(LayerProblem::Unsupported)
        } else if pixels.saturating_mul(4) > MAX_RGBA_BYTES {
            // The copy could be drawn and not be read back.
            Some(LayerProblem::TooLarge)
        } else if cfg!(target_arch = "wasm32") && pixels > MAX_BROWSER_PIXELS {
            Some(LayerProblem::TooLargeHere)
        } else {
            None
        }
    }

    /// Whether hiding the layers whose keys are in `hidden` and showing the others is what the file
    /// shows. Keys of no layer don't count.
    pub fn is_as_saved(&self, hidden: &[String]) -> bool {
        let hidden = set(hidden);
        self.layers.iter().all(|l| l.visible != hidden.contains(l.key.as_str()))
    }

    /// How many visible layers can't be drawn exactly with `hidden` hidden and the others shown; 0
    /// when [`Self::is_as_saved`]. `None`: `stop` said to stop, or it isn't to be told. Layers whose
    /// pixels are damaged show only in [`Self::draw`].
    pub fn approximated(&self, hidden: &[String], stop: &dyn Fn() -> bool) -> Option<usize> {
        if self.is_as_saved(hidden) {
            return Some(0);
        }
        if self.problem().is_some() {
            return None;
        }
        let approximated = approximations(&self.file, &self.visibility(hidden), Limits::default(), stop).ok()?;
        Some(approximated.iter().filter(|a| !is_damaged(a)).count())
    }

    /// The document with `hidden` hidden and the other layers shown; `None` when
    /// [`Self::is_as_saved`]: the picture saved in the file is better. It can go on for a while after
    /// `stop` has said `true` ([`composite_within`]) and may take up to 4 GiB, 1 GiB on 32-bit.
    pub fn draw(&self, hidden: &[String], stop: &dyn Fn() -> bool) -> Result<Option<FlatPicture>, LayerProblem> {
        if self.is_as_saved(hidden) {
            return Ok(None);
        }
        if let Some(problem) = self.problem() {
            return Err(problem);
        }
        let picture = composite_within(&self.file, &self.visibility(hidden), Limits::default(), stop)?;
        if stop() {
            return Err(LayerProblem::TooLong);
        }
        let unreadable = picture.approximated.iter().filter(|a| is_damaged(a)).count();
        let approximated = picture.approximated.len().saturating_sub(unreadable);
        Ok(Some(FlatPicture { psd: flat(&self.file, &picture)?, approximated, unreadable }))
    }

    fn visibility(&self, hidden: &[String]) -> Visibility {
        let hidden = set(hidden);
        let mut visibility = Visibility::saved(&self.file);
        for (layer, record) in self.layers.iter().zip(&self.records) {
            visibility.set(*record, !hidden.contains(layer.key.as_str()));
        }
        visibility
    }
}

fn set(keys: &[String]) -> HashSet<&str> {
    keys.iter().map(String::as_str).collect()
}

fn is_damaged(layer: &Approximated) -> bool {
    layer.reasons.contains(&Reason::Damaged)
}

/// Whether `bytes` are a PSD whose layer section isn't empty, or can't be found.
fn may_have_layers(bytes: &[u8]) -> bool {
    if !crate::is_psd(bytes) {
        return false;
    }
    let Ok(head) = HeadView::from_bytes(bytes) else { return true };
    let field = if head.header.version.is_psb() { 8 } else { 4 };
    let length = usize::try_from(head.layer_section_offset).ok().and_then(|at| bytes.get(at..at.checked_add(field)?));
    length.is_none_or(|length| length.iter().any(|b| *b != 0))
}

/// A layer's own part of its key: `name`, escaped, and which of the siblings of that name it is.
fn key_part(name: &str, occurrence: usize) -> String {
    let mut part = String::with_capacity(name.len());
    for c in name.chars() {
        if matches!(c, '\\' | '/' | '#') {
            part.push('\\');
        }
        part.push(c);
    }
    if occurrence > 1 {
        part.push('#');
        part.push_str(&occurrence.to_string());
    }
    part
}

/// The layers of `file`, top first, and their records. The records that only end a group have none.
fn rows(file: &PsdFile) -> Result<(Vec<PictureLayer>, Vec<usize>), LayerProblem> {
    struct Level<'a> {
        nodes: std::iter::Rev<std::slice::Iter<'a, LayerNode>>,
        /// What the keys here begin with.
        prefix: String,
        /// How often each name has come up.
        names: HashMap<String, usize>,
    }
    impl<'a> Level<'a> {
        fn new(nodes: &'a [LayerNode], prefix: String) -> Self {
            Level { nodes: nodes.iter().rev(), prefix, names: HashMap::new() }
        }
    }
    // A level more than can be drawn, so that a file with one is noticed.
    let tree = file.layer_tree_max_depth(MAX_GROUP_DEPTH + 1);
    let (mut layers, mut records) = (Vec::new(), Vec::new());
    let mut key_bytes = 0usize;
    let mut open = vec![Level::new(&tree, String::new())];
    loop {
        let depth = open.len().saturating_sub(1);
        let Some(level) = open.last_mut() else { break };
        let Some(node) = level.nodes.next() else {
            open.pop();
            continue;
        };
        if depth > MAX_GROUP_DEPTH {
            return Err(LayerProblem::TooLarge);
        }
        let Some(record) = file.layers().get(node.index()) else { continue };
        let name = record.name();
        let occurrence = level.names.entry(name.clone()).or_insert(0);
        *occurrence += 1;
        let part = key_part(&name, *occurrence);
        key_bytes = key_bytes.saturating_add(level.prefix.len()).saturating_add(part.len());
        if key_bytes > MAX_KEY_BYTES {
            return Err(LayerProblem::TooLarge);
        }
        let key = format!("{}{part}", level.prefix);
        if node.is_group() {
            let prefix = format!("{key}/");
            open.push(Level::new(node.children(), prefix));
        }
        layers.push(PictureLayer { key, name, depth, visible: record.is_visible() });
        records.push(node.index());
    }
    Ok((layers, records))
}

/// `picture`, drawn from the layers of `file`, as a file of its own that reads back as the
/// picture's colours and alpha.
///
/// The readers of a merged picture differ. In RGB and grey, transparent colour is stored on white, as
/// the format has it, and `craft_psd`'s `composite_rgba8` takes the white off again. The readers
/// of CMYK ([`crate::decode_cmyk_psd`], for the canvas and for PDF export) take the inks as they are
/// stored, next to the alpha, so here they are stored without paper.
///
/// An opaque picture has no alpha channel, as a file with a background has none: that a swatch can
/// colour a grey picture depends on it. A file without layers that names no channels has its extra
/// channel read as transparency.
fn flat(file: &PsdFile, picture: &Composite) -> Result<Vec<u8>, LayerProblem> {
    let colours: usize = match picture.color_mode {
        ColorMode::Grayscale => 1,
        ColorMode::Rgb => 3,
        ColorMode::Cmyk => 4,
        _ => return Err(LayerProblem::Unsupported),
    };
    let samples = colours + 1;
    let (depth, opaque) = match &picture.samples {
        Samples::U8(v) => (8u16, v.chunks_exact(samples).all(|p| p.last() == Some(&u8::MAX))),
        Samples::U16(v) => (16, v.chunks_exact(samples).all(|p| p.last() == Some(&u16::MAX))),
        _ => return Err(LayerProblem::Unsupported),
    };
    let channels = if opaque { colours } else { samples };
    // Which of a pixel's samples are stored on white.
    let on_white = if opaque || picture.color_mode == ColorMode::Cmyk { 0 } else { colours };
    let version = if file.header.version.is_psb() || picture.width.max(picture.height) > MAX_PSD_SIDE { Version::Psb } else { Version::Psd };

    let mut out = Vec::new();
    out.extend_from_slice(b"8BPS");
    out.extend_from_slice(&version.as_u16().to_be_bytes());
    out.extend_from_slice(&[0; 6]);
    out.extend_from_slice(&(channels as u16).to_be_bytes());
    out.extend_from_slice(&picture.height.to_be_bytes());
    out.extend_from_slice(&picture.width.to_be_bytes());
    out.extend_from_slice(&depth.to_be_bytes());
    out.extend_from_slice(&picture.color_mode.as_u16().to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());
    resources(file, &mut out)?;
    // No layer section: its length field.
    out.extend_from_slice(if version.is_psb() { &[0; 8] } else { &[0; 4] });

    let planes = Planes { samples, channels, on_white, width: picture.width as usize, height: picture.height as usize };
    match &picture.samples {
        Samples::U8(v) => planes.packed(v, version, &mut out)?,
        Samples::U16(v) => planes.raw(v, &mut out)?,
        _ => return Err(LayerProblem::Unsupported),
    }
    out.shrink_to_fit();
    Ok(out)
}

/// How interleaved samples are written as the planes of a merged picture.
struct Planes {
    /// Samples of a pixel, the alpha included.
    samples: usize,
    /// How many of them are written.
    channels: usize,
    /// How many of them are stored on white, the first ones.
    on_white: usize,
    width: usize,
    height: usize,
}

impl Planes {
    /// 8-bit samples in PackBits: the length of every row of every channel, then the rows.
    fn packed(&self, v: &[u8], version: Version, out: &mut Vec<u8>) -> Result<(), LayerProblem> {
        out.extend_from_slice(&1u16.to_be_bytes());
        let field = if version.is_psb() { 4 } else { 2 };
        let table = self.channels.checked_mul(self.height).and_then(|n| n.checked_mul(field)).ok_or(LayerProblem::TooLarge)?;
        let row_samples = self.width.checked_mul(self.samples).filter(|n| *n > 0).ok_or(LayerProblem::TooLarge)?;
        reserve(out, table)?;
        let mut at = out.len();
        out.resize(at.saturating_add(table), 0);
        let mut row = Vec::with_capacity(self.width);
        for channel in 0..self.channels {
            for pixels in v.chunks_exact(row_samples) {
                row.clear();
                row.extend(pixels.chunks_exact(self.samples).map(|p| match (p.get(channel), p.last()) {
                    (Some(&c), Some(&a)) if channel < self.on_white => on_white_u8(c, a),
                    (c, _) => c.copied().unwrap_or(0),
                }));
                // At worst a byte more for every 128.
                reserve(out, self.width.saturating_add(self.width / 128).saturating_add(2))?;
                let start = out.len();
                packbits::encode(&row, out);
                let len = u32::try_from(out.len().saturating_sub(start)).map_err(|_| LayerProblem::TooLarge)?.to_be_bytes();
                if let (Some(to), Some(from)) = (out.get_mut(at..at.saturating_add(field)), len.get(len.len() - field..)) {
                    to.copy_from_slice(from);
                }
                at = at.saturating_add(field);
            }
        }
        Ok(())
    }

    /// 16-bit samples as they are.
    fn raw(&self, v: &[u16], out: &mut Vec<u8>) -> Result<(), LayerProblem> {
        out.extend_from_slice(&0u16.to_be_bytes());
        let bytes = self.channels.checked_mul(self.width).and_then(|n| n.checked_mul(self.height)).and_then(|n| n.checked_mul(2));
        reserve(out, bytes.ok_or(LayerProblem::TooLarge)?)?;
        for channel in 0..self.channels {
            for p in v.chunks_exact(self.samples) {
                let stored = match (p.get(channel), p.last()) {
                    (Some(&c), Some(&a)) if channel < self.on_white => on_white_u16(c, a),
                    (c, _) => c.copied().unwrap_or(0),
                };
                out.extend_from_slice(&stored.to_be_bytes());
            }
        }
        Ok(())
    }
}

fn reserve(out: &mut Vec<u8>, bytes: usize) -> Result<(), LayerProblem> {
    out.try_reserve(bytes).map_err(|_| LayerProblem::TooLarge)
}

/// The resource section: the resolution and the ICC profile of `file`, byte for byte.
fn resources(file: &PsdFile, out: &mut Vec<u8>) -> Result<(), LayerProblem> {
    let mut section = Vec::new();
    for resource in [ids::RESOLUTION_INFO, ids::ICC_PROFILE].into_iter().filter_map(|id| file.resource(id)) {
        section.extend_from_slice(b"8BIM");
        section.extend_from_slice(&resource.id.to_be_bytes());
        // No name.
        section.extend_from_slice(&[0; 2]);
        section.extend_from_slice(&u32::try_from(resource.data.len()).map_err(|_| LayerProblem::TooLarge)?.to_be_bytes());
        section.extend_from_slice(&resource.data);
        if !resource.data.len().is_multiple_of(2) {
            section.push(0);
        }
    }
    out.extend_from_slice(&u32::try_from(section.len()).map_err(|_| LayerProblem::TooLarge)?.to_be_bytes());
    out.extend_from_slice(&section);
    Ok(())
}

/// Colour `c` at alpha `a` on white, rounded as `craft_psd` stores it.
fn on_white_u8(c: u8, a: u8) -> u8 {
    let (c, a) = (u32::from(c), u32::from(a));
    ((c * a + 127) / 255 + 255 - a) as u8
}

/// [`on_white_u8`] at 16 bits.
fn on_white_u16(c: u16, a: u16) -> u16 {
    let (c, a) = (u32::from(c), u32::from(a));
    ((c * a + 32_767) / 65_535 + 65_535 - a) as u16
}

#[cfg(test)]
mod tests;
