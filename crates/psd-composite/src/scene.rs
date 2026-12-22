//! What there is to draw: the visible part of the file's layer tree, with what each layer needs
//! that this crate does not draw.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use craft_psd::adjust;
use craft_psd::descriptor::{Descriptor, ParseLimits, Value, VersionedDescriptor};
use craft_psd::layer::{CHANNEL_REAL_USER_MASK, CHANNEL_TRANSPARENCY, CHANNEL_USER_MASK};
use craft_psd::path::VectorMaskBlock;
use craft_psd::tagged::channel_restrictions;
use craft_psd::text::TypeLayerPrefix;
use craft_psd::{
    BlendMode, BlockData, ChannelData, LayerMask, LayerNode, LayerRecord, MaskData, PsdError, PsdFile, Rect, SectionDivider, SectionType, TaggedBlock,
};

use crate::blend::{fill_mode, mixes_channels};
use crate::buffer::{Budget, intersect, union};
use crate::{Approximated, Error, MAX_GROUP_DEPTH, Reason, Visibility};

/// Blocks of a record looked at between two asks of the stop check.
pub(crate) const BLOCKS: usize = 1 << 12;

/// Mask flag bit 3: the mask channel was rendered from other data, the vector mask.
const MASK_RENDERED: u8 = 1 << 3;

const ADJUSTMENTS: [[u8; 4]; 18] = [
    *b"levl", *b"curv", *b"hue2", *b"hue ", *b"brit", *b"CgEd", *b"nvrt", *b"thrs", *b"post", *b"expA", *b"vibA", *b"blnc", *b"mixr", *b"grdm",
    *b"phfl", *b"selc", *b"blwh", *b"clrL",
];
const FILLS: [[u8; 4]; 3] = [*b"SoCo", *b"GdFl", *b"PtFl"];
const VECTOR_MASKS: [[u8; 4]; 2] = [*b"vsms", *b"vmsk"];
const SMART_OBJECTS: [[u8; 4]; 3] = [*b"SoLd", *b"SoLE", *b"PlLd"];
const ARTBOARDS: [[u8; 4]; 3] = [*b"artb", *b"artd", *b"abdd"];

/// A layer record and, by key, the first of its blocks with that key.
struct Layer<'a> {
    record: &'a LayerRecord,
    blocks: HashMap<[u8; 4], &'a TaggedBlock>,
}

impl<'a> Layer<'a> {
    fn new(record: &'a LayerRecord, budget: &Budget<'_>) -> Result<Self, Error> {
        let mut blocks = HashMap::new();
        for some in record.blocks.chunks(BLOCKS) {
            budget.step()?;
            for block in some {
                blocks.entry(block.key).or_insert(block);
            }
        }
        Ok(Layer { record, blocks })
    }

    fn block(&self, key: &[u8; 4]) -> Option<&'a TaggedBlock> {
        self.blocks.get(key).copied()
    }

    /// The block with the first of `keys` that the layer has.
    fn first(&self, keys: &[[u8; 4]]) -> Option<&'a TaggedBlock> {
        keys.iter().find_map(|k| self.block(k))
    }

    /// What `read` says of the block with the first of `keys` that the layer has; `false` without one.
    fn says(&self, keys: &[[u8; 4]], budget: &Budget<'_>, read: impl FnOnce(&[u8]) -> bool) -> Result<bool, Error> {
        match self.first(keys) {
            Some(block) => budget.parse(&block.data, read),
            None => Ok(false),
        }
    }

    /// A setting in the first few bytes of a block. Blocks read whole go through [`Budget::parse`].
    fn parsed(&self, key: &[u8; 4]) -> Option<BlockData<'a>> {
        self.block(key)?.parsed()?.ok()
    }

    /// The first byte of the block `key`: how the one-switch blocks store their setting.
    fn switch(&self, key: &[u8; 4]) -> Option<u8> {
        self.block(key)?.data.first().copied()
    }

    /// What makes the record a group or the end of one.
    fn divider(&self) -> Option<SectionDivider> {
        [b"lsct", b"lsdk"].into_iter().find_map(|key| match self.parsed(key) {
            Some(BlockData::SectionDivider(d)) => Some(d),
            _ => None,
        })
    }

    fn section(&self) -> SectionType {
        self.divider().map_or(SectionType::Other, |d| d.kind)
    }

    fn fill(&self) -> f32 {
        match self.parsed(b"iOpa") {
            Some(BlockData::FillOpacity(v)) => f32::from(v) / 255.0,
            _ => 1.0,
        }
    }

    fn kind(&self) -> Kind {
        let vector = self.first(&VECTOR_MASKS).is_some();
        let fill = self.first(&FILLS);
        let own_content = self.block(b"vscg").is_some();
        let stroke = self.block(b"vstk").is_some();
        if self.section().is_folder() {
            Kind::Group
        } else if self.first(&ADJUSTMENTS).is_some() {
            Kind::Adjustment
        } else if self.block(b"TySh").is_some() {
            Kind::Text
        } else if self.first(&SMART_OBJECTS).is_some() {
            Kind::Smart
        } else if vector && !own_content && !stroke && fill.is_some_and(|f| &f.key == b"PtFl") {
            // A shape that only a pattern fills is a pattern layer seen through its vector mask.
            Kind::Fill
        } else if own_content || (vector && (fill.is_some() || stroke)) {
            Kind::Shape
        } else if fill.is_some() {
            Kind::Fill
        } else {
            Kind::Raster
        }
    }
}

/// A layer's mask: `outside` beyond `rect`, the channel's samples inside, all pulled towards
/// white by a `density` below 1.
pub(crate) struct Mask<'a> {
    pub(crate) channel: &'a ChannelData,
    pub(crate) rect: Rect,
    pub(crate) outside: f32,
    pub(crate) density: f32,
}

impl Mask<'_> {
    /// The coverage a stored sample stands for.
    pub(crate) fn shown(&self, v: f32) -> f32 {
        1.0 - self.density * (1.0 - v)
    }
}

pub(crate) enum Content<'a, const N: usize> {
    /// The record's own channels, over its rectangle.
    Pixels,
    /// One colour over the canvas.
    Solid([f32; N]),
    Group(Vec<Node<'a, N>>),
    /// An adjustment layer: nothing of its own, but layers can be clipped to it.
    Nothing,
}

/// A visible layer or group.
pub(crate) struct Node<'a, const N: usize> {
    /// Its index among the file's layer records.
    pub(crate) index: usize,
    pub(crate) record: &'a LayerRecord,
    pub(crate) content: Content<'a, N>,
    /// The visible layers clipped to this one, bottom to top.
    pub(crate) clipped: Vec<Node<'a, N>>,
    pub(crate) mask: Option<Mask<'a>>,
    /// Where it can draw, inside the canvas.
    pub(crate) bounds: Rect,
    /// `PassThrough` only for a group whose children go straight onto what is below it.
    pub(crate) mode: BlendMode,
    pub(crate) opacity: f32,
    pub(crate) fill: f32,
    pub(crate) text: bool,
    /// Whether what it puts onto the layers below is its own rendering, mixed in Normal mode: the
    /// same picture results when it is rendered by itself first.
    pub(crate) plain: bool,
}

/// What kind of layer a record is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Group,
    Adjustment,
    Text,
    Smart,
    /// A fill seen through its vector path, which its stored pixels include.
    Shape,
    Fill,
    Raster,
}

struct Reader<'a, 'v, const N: usize> {
    layers: &'v [Layer<'a>],
    visibility: &'v Visibility,
    damaged: &'v BTreeSet<usize>,
    canvas: Rect,
    budget: &'v Budget<'v>,
    reasons: BTreeMap<usize, Vec<Reason>>,
}

/// The visible tree of `file`, bottom to top, and the layers in it that will not be exact. The
/// `damaged` layers are left out as if they were hidden, and reported.
pub(crate) fn read<'a, const N: usize>(
    file: &'a PsdFile,
    visibility: &Visibility,
    damaged: &BTreeSet<usize>,
    canvas: Rect,
    budget: &Budget<'_>,
) -> Result<(Vec<Node<'a, N>>, Vec<Approximated>), Error> {
    let mut layers = Vec::with_capacity(file.layers().len());
    for record in file.layers() {
        budget.step()?;
        layers.push(Layer::new(record, budget)?);
    }
    let tree = tree(&layers, budget)?;
    let mut reader = Reader::<N> { layers: &layers, visibility, damaged, canvas, budget, reasons: BTreeMap::new() };
    let nodes = reader.stack(&tree)?;
    let approximated = reader.reasons.into_iter().map(|(layer, reasons)| Approximated { layer, reasons }).collect();
    Ok((nodes, approximated))
}

/// The tree [`PsdFile::layer_tree`] gives, with an ask before each record and an error for a layer
/// inside more than [`MAX_GROUP_DEPTH`] groups.
fn tree(layers: &[Layer<'_>], budget: &Budget<'_>) -> Result<Vec<LayerNode>, Error> {
    // The file's own level, then the groups begun and not yet ended: the nodes of each and how many
    // groups deep they go.
    let mut open: Vec<(Vec<LayerNode>, usize)> = vec![(Vec::new(), 0)];
    for (index, layer) in layers.iter().enumerate() {
        budget.step()?;
        let (node, depth) = match layer.section() {
            SectionType::BoundingDivider => {
                open.push((Vec::new(), 0));
                continue;
            }
            SectionType::OpenFolder | SectionType::ClosedFolder => {
                let (children, inside) = if open.len() > 1 { open.pop().unwrap_or_default() } else { (Vec::new(), 0) };
                let depth = if children.is_empty() { 0 } else { inside + 1 };
                if depth > MAX_GROUP_DEPTH {
                    return Err(PsdError::LimitExceeded("layer groups are nested too deep to composite").into());
                }
                (LayerNode::Group { index, divider: None, children }, depth)
            }
            _ => (LayerNode::Layer { index }, 0),
        };
        if let Some((nodes, deepest)) = open.last_mut() {
            nodes.push(node);
            *deepest = depth.max(*deepest);
        }
    }
    // What was begun and never ended is no group: its layers belong to the level around it.
    Ok(open.into_iter().flat_map(|(nodes, _)| nodes).collect())
}

impl<'a, const N: usize> Reader<'a, '_, N> {
    fn report(&mut self, layer: usize, reason: Reason) {
        let reasons = self.reasons.entry(layer).or_default();
        if !reasons.contains(&reason) {
            reasons.push(reason);
        }
    }

    fn is_clipped(&self, node: &LayerNode) -> bool {
        self.layers.get(node.index()).is_some_and(|l| l.record.clipping != 0)
    }

    fn is_damaged(&self, node: &LayerNode) -> bool {
        // Without a channel there is no mask to misplace, whatever the record says.
        let unreadable_mask = |r: &LayerRecord| {
            matches!(r.mask, MaskData::Raw(_)) && r.channels.iter().any(|c| [CHANNEL_USER_MASK, CHANNEL_REAL_USER_MASK].contains(&c.id))
        };
        self.damaged.contains(&node.index()) || self.layers.get(node.index()).is_some_and(|l| unreadable_mask(l.record))
    }

    /// Whether the layer is switched on and can be read.
    fn is_shown(&self, node: &LayerNode) -> bool {
        self.visibility.get(node.index()) == Some(true) && !self.is_damaged(node)
    }

    /// Sibling layers: each base with the clipped layers above it. A hidden base hides the
    /// layers clipped to it.
    fn stack(&mut self, siblings: &[LayerNode]) -> Result<Vec<Node<'a, N>>, Error> {
        let mut out = Vec::new();
        let mut rest = siblings;
        while let Some((base, above)) = rest.split_first() {
            // With nothing below to be clipped to, a clipped layer stands alone.
            let clipped = if self.is_clipped(base) { 0 } else { above.iter().take_while(|n| self.is_clipped(n)).count() };
            let (group, next) = above.split_at(clipped);
            rest = next;
            let Some(mut node) = self.node(base)? else { continue };
            for n in group {
                let Some(clipped) = self.node(n)?.filter(|c| !matches!(c.content, Content::Nothing)) else { continue };
                // Drawn as PhotoCraft does, as if Fill covered less in these modes too. No measured
                // value shows that.
                if clipped.fill < 1.0 && fill_mode(clipped.mode).is_some() {
                    self.report(n.index(), Reason::BlendMode);
                }
                node.clipped.push(clipped);
            }
            if matches!(node.content, Content::Nothing) {
                let reach = node.clipped.iter().fold(Rect::default(), |r, c| union(r, c.bounds));
                node.bounds = intersect(node.bounds, reach);
                if node.bounds.is_empty() {
                    continue;
                }
            }
            if !group.is_empty() {
                self.settle_base(base, group, &mut node)?;
            }
            out.push(node);
        }
        Ok(out)
    }

    /// What changes for `node`, read from `base`, because `group` is clipped to it.
    fn settle_base(&mut self, base: &LayerNode, group: &[LayerNode], node: &mut Node<'a, N>) -> Result<(), Error> {
        // The layers clipped to a pass-through group need the group rendered by itself. That is all
        // that is drawn when it gives the same picture, and when the group holds an adjustment
        // layer: that is how the reference editor draws such a group.
        if node.mode == BlendMode::PassThrough && group.iter().any(|n| self.is_shown(n)) {
            let adjusts = |n: &LayerNode| self.is_shown(n) && self.layers.get(n.index()).is_some_and(|l| l.kind() == Kind::Adjustment);
            if node.plain || base.children().iter().any(adjusts) {
                node.mode = BlendMode::Normal;
                node.plain = true;
            } else if !node.clipped.is_empty() {
                self.report(base.index(), Reason::BlendMode);
            }
        }
        if let Some(layer) = self.layers.get(base.index()).filter(|_| !node.clipped.is_empty()) {
            if layer.switch(b"clbl") == Some(0) {
                self.report(base.index(), Reason::AdvancedBlending);
            }
            if matches!(node.content, Content::Pixels) && layer.kind() == Kind::Shape && has_stroke(layer, self.budget)? {
                self.report(base.index(), Reason::Stroke);
            }
        }
        Ok(())
    }

    /// The layer or group with its children, or `None` when it draws nothing.
    fn node(&mut self, node: &LayerNode) -> Result<Option<Node<'a, N>>, Error> {
        self.budget.step()?;
        let index = node.index();
        let Some(layer) = self.layers.get(index) else { return Ok(None) };
        let record = layer.record;
        if self.visibility.get(index) != Some(true) || record.opacity == 0 {
            return Ok(None);
        }
        if self.is_damaged(node) {
            self.report(index, Reason::Damaged);
            return Ok(None);
        }
        let kind = layer.kind();
        let mut reasons = Vec::new();
        let effects = has_effects(layer, self.budget)?;
        if effects {
            reasons.push(Reason::Effects);
        }
        let (content, mut bounds) = match node {
            LayerNode::Group { children, .. } => {
                let children = self.stack(children)?;
                let bounds = children.iter().fold(Rect::default(), |r, c| union(r, c.bounds));
                (Some(Content::Group(children)), bounds)
            }
            LayerNode::Layer { .. } => {
                let content = layer_content(layer, kind, self.budget, &mut reasons)?;
                let bounds = match &content {
                    Some(Content::Pixels) => intersect(record.rect, self.canvas),
                    Some(_) => self.canvas,
                    None => Rect::default(),
                };
                (content, bounds)
            }
        };
        if matches!(content, Some(Content::Pixels)) && !bounds.is_empty() && (0..N as i16 - 1).any(|id| record.channel(id).is_none()) {
            reasons.push(Reason::MissingPixels);
        }
        let mask = mask(layer, kind, self.budget, &mut reasons)?;
        advanced(layer, kind, self.budget, &mut reasons)?;
        let fill = layer.fill();
        let passes = kind == Kind::Group && fill >= 1.0 && !effects;
        let mode = blend_mode(layer, kind, passes, &mut reasons);
        if N == 5 && mixes_channels(mode) {
            reasons.push(Reason::BlendMode);
        }
        // What draws straight onto the layers below is undone by the mask afterwards, wherever it
        // drew, so only a layer rendered by itself can be cut to its mask.
        let by_itself = mode != BlendMode::PassThrough && !matches!(content, Some(Content::Nothing));
        if let Some(m) = &mask
            && by_itself
            && m.shown(m.outside) <= 0.0
        {
            bounds = intersect(bounds, m.rect);
        }
        for reason in reasons {
            // Where the layer itself draws nothing, only what it would have added matters.
            if !bounds.is_empty() || matches!(reason, Reason::Effects | Reason::Adjustment | Reason::MissingPixels | Reason::Board) {
                self.report(index, reason);
            }
        }
        let Some(content) = content.filter(|_| !bounds.is_empty()) else { return Ok(None) };
        let opacity = f32::from(record.opacity) / 255.0;
        let text = kind == Kind::Text;
        let plain = match &content {
            // Layers clipped to it show only where something is below.
            Content::Nothing => false,
            Content::Group(children) if mode == BlendMode::PassThrough => children.iter().all(|c| c.plain),
            _ => mode == BlendMode::Normal && !text,
        };
        Ok(Some(Node { index, record, content, clipped: Vec::new(), mask, bounds, mode, opacity, fill, text, plain }))
    }
}

/// What a layer that is not a group draws; `None` for nothing.
fn layer_content<'a, const N: usize>(
    layer: &Layer<'_>,
    kind: Kind,
    budget: &Budget<'_>,
    reasons: &mut Vec<Reason>,
) -> Result<Option<Content<'a, N>>, Error> {
    if kind == Kind::Adjustment {
        reasons.push(Reason::Adjustment);
        return Ok(Some(Content::Nothing));
    }
    let rec = layer.record;
    if kind == Kind::Smart && has_smart_filters(layer, budget)? {
        reasons.push(Reason::SmartFilters);
    }
    let colors = 0..N as i16 - 1;
    if !rec.rect.is_empty() && rec.channels.iter().any(|c| c.id == CHANNEL_TRANSPARENCY || colors.contains(&c.id)) {
        return Ok(Some(Content::Pixels));
    }
    if kind == Kind::Fill
        && let Some(block) = layer.block(b"SoCo")
        && let Some(color) = budget.parse(&block.data, solid_color)?
    {
        return Ok(Some(Content::Solid(color)));
    }
    let missing = match kind {
        Kind::Text => layer.says(&[*b"TySh"], budget, |data| !is_empty_text(data))?,
        Kind::Smart | Kind::Shape | Kind::Fill => true,
        _ => !rec.rect.is_empty(),
    };
    if missing {
        reasons.push(Reason::MissingPixels);
    } else if kind == Kind::Raster && rec.flags.bit4_useful() && rec.flags.pixel_data_irrelevant() {
        // Only adjustment layers are stored like this: one whose key is not known here.
        reasons.push(Reason::Adjustment);
    }
    Ok(None)
}

/// Whether a type layer has no text. Its text engine data stays unparsed: parsed, it can take over
/// 70 times its length, more than [`Budget::parse`] counts.
fn is_empty_text(data: &[u8]) -> bool {
    TypeLayerPrefix::from_bytes_with_limits(data, ParseLimits::default())
        .is_ok_and(|t| t.descriptor.get_text("Txt ").unwrap_or_default().trim().is_empty())
}

/// The mode a layer is drawn in. `passes`: a pass-through group may draw its children straight
/// onto what is below it; one with a Fill or effects of its own is rendered by itself first.
fn blend_mode(layer: &Layer<'_>, kind: Kind, passes: bool, reasons: &mut Vec<Reason>) -> BlendMode {
    let stored = layer.divider().and_then(|s| s.blend_mode).filter(|_| kind == Kind::Group).unwrap_or(layer.record.blend_mode);
    let mode = match stored {
        BlendMode::PassThrough if !passes => BlendMode::Normal,
        BlendMode::Unknown(_) => {
            reasons.push(Reason::BlendMode);
            BlendMode::Normal
        }
        mode => mode,
    };
    // Dissolve picks the pixels it shows by noise of its own, not the reference editor's.
    if mode == BlendMode::Dissolve {
        reasons.push(Reason::BlendMode);
    }
    if layer.switch(b"tsly") == Some(0) && fill_mode(mode).is_some() {
        reasons.push(Reason::AdvancedBlending);
    }
    mode
}

/// The mask that applies to a layer.
///
/// With a vector mask the file holds both masks rendered into one channel, and the user's own
/// mask in another when there is one. That rendering is used: paths are not rasterised here.
fn mask<'a>(layer: &Layer<'a>, kind: Kind, budget: &Budget<'_>, reasons: &mut Vec<Reason>) -> Result<Option<Mask<'a>>, Error> {
    let rec = layer.record;
    let vector = layer.first(&VECTOR_MASKS);
    let vector_on =
        layer.says(&VECTOR_MASKS, budget, |data| !VectorMaskBlock::from_bytes(data).is_ok_and(|v| v.flags & VectorMaskBlock::FLAG_DISABLED != 0))?;
    let m = rec.layer_mask();
    if matches!(rec.mask, MaskData::Raw(_)) {
        reasons.push(Reason::Mask);
    }
    let params = m.and_then(|m| m.parameters).unwrap_or_default();
    let feathered = |f: Option<f64>| f.is_some_and(|f| f > 0.0);
    let soft_vector = params.vector_density.is_some_and(|d| d < 255) || feathered(params.vector_feather);
    let channel = m.zip(rec.channel(CHANNEL_USER_MASK));
    let real = m.and_then(|m| m.real).zip(rec.channel(CHANNEL_REAL_USER_MASK));
    let rendered = m.is_some_and(|m| m.flags & MASK_RENDERED != 0);
    // The vector mask alone, already in the layer's pixels.
    let in_pixels = rendered && matches!(kind, Kind::Shape | Kind::Text | Kind::Smart);
    if vector_on && kind == Kind::Shape && soft_vector {
        // The stored pixels hold the shape alone, without the fill that shows around it.
        reasons.push(Reason::VectorMask);
    }
    if vector_on && kind != Kind::Shape {
        match channel {
            Some((m, channel)) if !m.disabled() && (rendered || real.is_some()) => {
                if soft_vector {
                    reasons.push(Reason::VectorMask);
                }
                if real.is_some() && (params.user_density.is_some_and(|d| d < 255) || feathered(params.user_feather)) {
                    reasons.push(Reason::Mask);
                }
                return Ok(Some(Mask { channel, rect: m.rect, outside: f32::from(m.default_color) / 255.0, density: 1.0 }));
            }
            _ => reasons.push(Reason::VectorMask),
        }
    }
    let (channel, rect, outside, flags) = match (real, channel) {
        (Some((real, channel)), _) => (channel, real.rect, real.background, real.flags),
        // The vector mask alone, in the pixels or switched off.
        (None, Some(_)) if in_pixels || (rendered && vector.is_some()) => return Ok(None),
        (None, Some((m, channel))) => (channel, m.rect, m.default_color, m.flags),
        (None, None) => {
            // A record that would hide something describes a channel the layer lacks.
            let hides = m.is_some_and(|m| !m.disabled() && (!m.rect.is_empty() || m.default_color < 255));
            if hides && vector.is_none() && !in_pixels {
                reasons.push(Reason::Mask);
            }
            return Ok(None);
        }
    };
    if flags & LayerMask::FLAG_DISABLED != 0 {
        return Ok(None);
    }
    if feathered(params.user_feather) {
        reasons.push(Reason::Mask);
    }
    let density = params.user_density.map_or(1.0, |d| f32::from(d) / 255.0);
    Ok(Some(Mask { channel, rect, outside: f32::from(outside) / 255.0, density }))
}

/// Reports the blending options that are read but not applied.
fn advanced(layer: &Layer<'_>, kind: Kind, budget: &Budget<'_>, reasons: &mut Vec<Reason>) -> Result<(), Error> {
    const FULL: [u8; 4] = [0, 0, 255, 255];
    let ranges = &layer.record.blending_ranges;
    if budget.parse(&ranges.data, |_| ranges.ranges().iter().any(|r| r.source != FULL || r.dest != FULL))? {
        reasons.push(Reason::BlendRanges);
    }
    let knockout = matches!(layer.parsed(b"knko"), Some(BlockData::Knockout(k)) if k != 0);
    let restricted = layer.says(&[*b"brst"], budget, |data| channel_restrictions(data) != 0)?;
    if knockout || restricted {
        reasons.push(Reason::AdvancedBlending);
    }
    if kind == Kind::Group && (layer.first(&ARTBOARDS).is_some() || layer.block(b"pcFr").is_some() || has_stroke(layer, budget)?) {
        reasons.push(Reason::Board);
    }
    Ok(())
}

/// Whether a shape or a frame has its vector stroke switched on. An unreadable block counts.
fn has_stroke(layer: &Layer<'_>, budget: &Budget<'_>) -> Result<bool, Error> {
    layer.says(&[*b"vstk"], budget, |data| {
        let Ok((stroke, _)) = VersionedDescriptor::parse_prefix(data) else { return true };
        stroke.descriptor.get_bool("strokeEnabled") == Some(true)
    })
}

/// Whether an effect or filter object is switched on: it is unless it says otherwise.
fn enabled(d: &Descriptor) -> bool {
    d.get_bool("enab") != Some(false)
}

/// The effects a layer can have several of, and the list that then holds them. A file with the list
/// may keep one of them beside it for older readers.
const EFFECT_LISTS: [(&str, &str); 5] =
    [("DrSh", "dropShadowMulti"), ("IrSh", "innerShadowMulti"), ("SoFi", "solidFillMulti"), ("GrFl", "gradientFillMulti"), ("FrFX", "frameFXMulti")];

/// Whether an effects descriptor has an effect that is there and switched on.
fn shows_effects(effects: &Descriptor) -> bool {
    let shows = |d: &Descriptor| d.get_bool("present") != Some(false) && enabled(d);
    let listed = EFFECT_LISTS.map(|(one, list)| (one, matches!(effects.get(list), Some(Value::List(_)))));
    effects.items.iter().any(|(key, value)| match value {
        Value::Descriptor(d) | Value::GlobalObject(d) => shows(d) && !listed.iter().any(|(one, listed)| *listed && key.is(one)),
        Value::List(items) => items.iter().any(|i| matches!(i, Value::Descriptor(d) if shows(d))),
        _ => false,
    })
}

/// Whether the layer has an effect that shows. Unreadable effects count.
fn has_effects(layer: &Layer<'_>, budget: &Budget<'_>) -> Result<bool, Error> {
    const EFFECTS: [[u8; 4]; 3] = [*b"lmfx", *b"lfx2", *b"lfxs"];
    if layer.first(&EFFECTS).is_some() {
        return layer.says(&EFFECTS, budget, |data| {
            let Ok(d) = adjust::effects(data) else { return true };
            d.get_bool("masterFXSwitch") != Some(false) && shows_effects(&d)
        });
    }
    // The first form of the effects block, which groups ignore.
    Ok(!layer.section().is_folder() && layer.says(&[*b"lrFX"], budget, |data| legacy_effects(data).unwrap_or(true))?)
}

/// Whether an effect in an `lrFX` block is switched on; `None` for a damaged block.
fn legacy_effects(data: &[u8]) -> Option<bool> {
    let count = u16::from_be_bytes(data.get(2..4)?.try_into().ok()?);
    let mut rest = data.get(4..)?;
    for _ in 0..count {
        let (head, body) = rest.split_at_checked(12)?;
        let size = u32::from_be_bytes(head.get(8..12)?.try_into().ok()?);
        let (effect, next) = body.split_at_checked(usize::try_from(size).ok()?)?;
        // Where each kind keeps its switch.
        let at = match head.get(4..8)? {
            b"dsdw" | b"isdw" => Some(38),
            b"oglw" | b"iglw" => Some(30),
            b"bevl" => Some(55),
            b"sofi" => Some(23),
            _ => None,
        };
        if let Some(at) = at
            && *effect.get(at)? != 0
        {
            return Some(true);
        }
        rest = next;
    }
    Some(false)
}

/// Whether a smart object has filters switched on. An unreadable block counts.
fn has_smart_filters(layer: &Layer<'_>, budget: &Budget<'_>) -> Result<bool, Error> {
    layer.says(&[*b"SoLd", *b"SoLE"], budget, |data| {
        // The block's own kind and version, then the descriptor.
        let Some(Ok((placed, _))) = data.get(8..).map(VersionedDescriptor::parse_prefix) else { return true };
        placed.descriptor.get_object("filterFX").is_some_and(|stack| {
            let filters = match stack.get("filterFXList") {
                Some(Value::List(filters)) => filters.as_slice(),
                _ => &[],
            };
            enabled(stack) && filters.iter().any(|f| matches!(f, Value::Descriptor(d) if enabled(d)))
        })
    })
}

/// The colour of a solid colour fill when it is given in the file's own colour mode, opaque.
fn solid_color<const N: usize>(block: &[u8]) -> Option<[f32; N]> {
    let (fill, _) = VersionedDescriptor::parse_prefix(block).ok()?;
    let color = fill.descriptor.get_object("Clr ")?;
    let percent = |keys: &[&str]| keys.iter().map(|k| color.get_number(k).map(|v| 1.0 - v / 100.0)).collect::<Option<Vec<f64>>>();
    let samples = match N {
        2 => percent(&["Gry "]),
        4 if color.class_id.is("RGBC") => fill.descriptor.get_color("Clr ").map(|c| c.to_vec()),
        5 => percent(&["Cyn ", "Mgnt", "Ylw ", "Blck"]),
        _ => None,
    }?;
    if samples.len() != N - 1 || samples.iter().any(|v| !v.is_finite()) {
        return None;
    }
    Some(std::array::from_fn(|i| samples.get(i).map_or(1.0, |v| v.clamp(0.0, 1.0) as f32)))
}
