//! Drawing the visible tree, bottom to top, onto a buffer.
//!
//! The layer order rules are PhotoCraft's (`photocraft-compose`'s `composite.rs`): an isolated
//! group and the base of a clipping group are rendered by themselves first, a pass-through group
//! draws its children onto what is below it, and a clipped layer blends as if its base were
//! opaque and leaves the base's alpha as it was.
//!
//! The layers clipped to a pass-through group need the group both on what is below it and by
//! itself. Its children are drawn once, onto a list of buffers, so that every layer is visited,
//! decoded and rendered once however such groups nest.

use std::collections::BTreeSet;

use craft_psd::layer::CHANNEL_TRANSPARENCY;
use craft_psd::{BlendMode, Header, Rect};

use crate::blend::{Paint, dissolve_noise, over};
use crate::buffer::{Budget, Buffer, Drawn, Fail, Plane, area, filled, height, intersect, release, union, width};
use crate::cost;
use crate::scene::{Content, Mask, Node};

/// Pixels of a layer that are decoded and drawn at a time, when it needs no buffer of its own.
const STRIP_PIXELS: usize = 1 << 18;

pub(crate) struct Canvas<'a> {
    pub(crate) header: &'a Header,
    pub(crate) budget: Budget,
    /// The layers whose data turned out to be damaged. What is drawn once there is one may hold a
    /// part of it, and is not the picture.
    pub(crate) damaged: BTreeSet<usize>,
}

impl Canvas<'_> {
    /// Draws one layer and what belongs to it by `draw`. Damaged data is recorded for the layer.
    fn visit<const N: usize>(&mut self, n: &Node<'_, N>, draw: impl FnOnce(&mut Self) -> Drawn<()>) -> Drawn<()> {
        self.budget.work(1, cost::VISIT)?;
        let memory = self.budget.memory();
        match draw(self) {
            Err(Fail::Damaged) => {
                self.budget.restore(memory);
                self.damaged.insert(n.index);
                Ok(())
            }
            drawn => drawn,
        }
    }
}

/// A layer's channels, open for reading.
struct Open<'a> {
    /// Each with the sample of a pixel it fills.
    planes: Vec<(usize, Plane<'a>)>,
    mask: Option<Plane<'a>>,
}

fn open_mask<'a>(mask: Option<&Mask<'a>>, bounds: Rect, cx: &mut Canvas<'_>) -> Drawn<Option<Plane<'a>>> {
    match mask {
        Some(m) if !intersect(m.rect, bounds).is_empty() => Plane::open(m.channel, m.rect, cx.header, &mut cx.budget).map(Some),
        _ => Ok(None),
    }
}

fn open<'a, const N: usize>(n: &Node<'a, N>, part: Rect, cx: &mut Canvas<'_>) -> Drawn<Open<'a>> {
    let mut planes = Vec::new();
    if matches!(n.content, Content::Pixels) {
        for sample in 0..N {
            let id = if sample == N - 1 { CHANNEL_TRANSPARENCY } else { sample as i16 };
            if let Some(channel) = n.record.channel(id) {
                planes.push((sample, Plane::open(channel, n.record.rect, cx.header, &mut cx.budget)?));
            }
        }
    }
    Ok(Open { planes, mask: open_mask(n.mask.as_ref(), part, cx)? })
}

impl Open<'_> {
    /// The layer alone over `part`, which lies in its bounds, with its mask in the alpha.
    fn render<const N: usize>(&self, n: &Node<'_, N>, part: Rect, cx: &mut Canvas<'_>) -> Drawn<Buffer<N>> {
        let blank = match n.content {
            Content::Solid(color) => color,
            // Opaque without a transparency channel. A missing colour channel is black, and no
            // ink in CMYK.
            _ => std::array::from_fn(|i| if i == N - 1 || N == 5 { 1.0 } else { 0.0 }),
        };
        let mut out = Buffer::new(part, blank, &mut cx.budget)?;
        for (sample, plane) in &self.planes {
            plane.read(part, &mut cx.budget, |i, v| {
                if let Some(p) = out.px.get_mut(i) {
                    p[*sample] = v;
                }
            })?;
        }
        if let Some(mask) = &n.mask {
            let shown = mask_values(mask, self.mask.as_ref(), part, cx)?;
            out.mask(&shown, &mut cx.budget)?;
            release(shown, &mut cx.budget);
        }
        Ok(out)
    }

    fn close(self, cx: &mut Canvas<'_>) {
        for (_, plane) in self.planes {
            plane.close(&mut cx.budget);
        }
        if let Some(mask) = self.mask {
            mask.close(&mut cx.budget);
        }
    }
}

/// How much of each pixel of `part` the mask shows, row by row.
fn mask_values(mask: &Mask<'_>, plane: Option<&Plane<'_>>, part: Rect, cx: &mut Canvas<'_>) -> Drawn<Vec<f32>> {
    let mut values = filled(area(part), mask.shown(mask.outside), &mut cx.budget)?;
    if let Some(plane) = plane {
        plane.read(part, &mut cx.budget, |i, v| {
            if let Some(k) = values.get_mut(i) {
                *k = mask.shown(v);
            }
        })?;
    }
    Ok(values)
}

/// [`mask_values`] of a group or an adjustment layer; nothing without a mask.
fn own_mask_values<const N: usize>(n: &Node<'_, N>, part: Rect, cx: &mut Canvas<'_>) -> Drawn<Option<Vec<f32>>> {
    let Some(mask) = &n.mask else { return Ok(None) };
    let plane = open_mask(Some(mask), part, cx)?;
    let values = mask_values(mask, plane.as_ref(), part, cx)?;
    if let Some(plane) = plane {
        plane.close(&mut cx.budget);
    }
    Ok(Some(values))
}

/// The part of `bounds` that some of `outs` have.
fn reach<const N: usize>(bounds: Rect, outs: &[&mut Buffer<N>]) -> Rect {
    outs.iter().fold(Rect::default(), |r, out| union(r, intersect(bounds, out.rect)))
}

/// Draws sibling layers, bottom to top, onto each of `outs`.
pub(crate) fn stack<const N: usize>(nodes: &[Node<'_, N>], outs: &mut [&mut Buffer<N>], cx: &mut Canvas<'_>) -> Drawn<()> {
    for n in nodes {
        cx.visit(n, |cx| layer(n, outs, cx))?;
    }
    Ok(())
}

/// Draws one layer or group, with the layers clipped to it, onto each of `outs`.
fn layer<const N: usize>(n: &Node<'_, N>, outs: &mut [&mut Buffer<N>], cx: &mut Canvas<'_>) -> Drawn<()> {
    let part = reach(n.bounds, outs);
    if part.is_empty() {
        return Ok(());
    }
    match &n.content {
        Content::Nothing => clipped_to_adjustment(n, part, outs, cx),
        Content::Group(children) if n.mode == BlendMode::PassThrough => pass_through(n, children, part, outs, cx),
        _ if n.clipped.is_empty() => pieces(n, part, cx, &mut |src, cx| draw(n, src, outs, cx)),
        _ => {
            let mut base = whole(n, part, cx)?;
            clip(&n.clipped, &mut [&mut base], cx)?;
            draw(n, &base, outs, cx)?;
            base.release(&mut cx.budget);
            Ok(())
        }
    }
}

/// The layer, or the group rendered by itself, over `part`, without the layers clipped to it.
fn whole<const N: usize>(n: &Node<'_, N>, part: Rect, cx: &mut Canvas<'_>) -> Drawn<Buffer<N>> {
    if let Content::Group(children) = &n.content {
        let mut out = Buffer::new(part, [0.0; N], &mut cx.budget)?;
        stack(children, &mut [&mut out], cx)?;
        if let Some(shown) = own_mask_values(n, part, cx)? {
            out.mask(&shown, &mut cx.budget)?;
            release(shown, &mut cx.budget);
        }
        return Ok(out);
    }
    let open = open(n, part, cx)?;
    let out = open.render(n, part, cx)?;
    open.close(cx);
    Ok(out)
}

/// What [`pieces`] hands each rendered piece to.
type Each<'e, const N: usize> = &'e mut dyn FnMut(&Buffer<N>, &mut Canvas<'_>) -> Drawn<()>;

/// Hands `n`'s own pixels over `part` to `each`: a layer a strip at a time, a group at once.
fn pieces<const N: usize>(n: &Node<'_, N>, part: Rect, cx: &mut Canvas<'_>, each: Each<'_, N>) -> Drawn<()> {
    if matches!(n.content, Content::Group(_)) {
        let group = whole(n, part, cx)?;
        each(&group, cx)?;
        group.release(&mut cx.budget);
        return Ok(());
    }
    let open = open(n, part, cx)?;
    let rows = (STRIP_PIXELS / width(part).max(1)).clamp(1, height(part).max(1)) as i32;
    let mut top = part.top;
    while top < part.bottom {
        let strip = Rect { top, bottom: top.saturating_add(rows).min(part.bottom), ..part };
        let piece = open.render(n, strip, cx)?;
        each(&piece, cx)?;
        piece.release(&mut cx.budget);
        top = strip.bottom;
    }
    open.close(cx);
    Ok(())
}

/// Composites `src` onto each of `outs` by `f(paint, out's pixel, src's pixel)`, at the cost of
/// `paint`. How many pixels need the costly mix of type is counted first.
fn composite<const N: usize>(
    paint: Paint,
    src: &Buffer<N>,
    outs: &mut [&mut Buffer<N>],
    cx: &mut Canvas<'_>,
    f: impl Fn(&[f32; N], &[f32; N]) -> [f32; N],
) -> Drawn<()> {
    let colors = N as u64 - 1;
    let mut typed = 0;
    if paint.text {
        cx.budget.work(area(src.rect), cost::TYPE_LOOK)?;
        typed = src.px.iter().filter(|p| paint.mixes_type(p[N - 1])).count() as u64;
    }
    for out in outs {
        cx.budget.work(typed, cost::TYPE_CHANNEL * colors)?;
        out.zip(src, paint.weight(colors), &mut cx.budget, |b, s, _, _| *b = f(b, s))?;
    }
    Ok(())
}

/// `src`, rendered from `n`, onto each of `outs` in `n`'s mode, at its opacity and Fill.
fn draw<const N: usize>(n: &Node<'_, N>, src: &Buffer<N>, outs: &mut [&mut Buffer<N>], cx: &mut Canvas<'_>) -> Drawn<()> {
    if n.mode == BlendMode::Dissolve {
        let shown = n.opacity * n.fill;
        for out in outs {
            out.zip(src, cost::COMPOSITED + cost::NOISE, &mut cx.budget, |b, s, x, y| {
                if dissolve_noise(x, y) < s[N - 1] * shown {
                    *b = opaque(s);
                }
            })?;
        }
        return Ok(());
    }
    let paint = Paint { mode: n.mode, opacity: n.opacity, fill: n.fill, text: n.text };
    composite(paint, src, outs, cx, |b, s| over(paint, b, s))
}

fn opaque<const N: usize>(p: &[f32; N]) -> [f32; N] {
    let mut p = *p;
    p[N - 1] = 1.0;
    p
}

/// `src`, rendered from the clipped layer `n`, onto each of the base renderings `bases`: as if
/// they were opaque, and leaving their alpha as it is.
fn draw_atop<const N: usize>(n: &Node<'_, N>, src: &Buffer<N>, bases: &mut [&mut Buffer<N>], cx: &mut Canvas<'_>) -> Drawn<()> {
    // Fill only covers less here, in every mode.
    let shown = n.opacity * n.fill;
    let keep = |mut p: [f32; N], alpha: f32| {
        p[N - 1] = alpha;
        p
    };
    if n.mode == BlendMode::Dissolve {
        for base in bases {
            base.zip(src, cost::COMPOSITED + cost::NOISE, &mut cx.budget, |b, s, x, y| {
                if b[N - 1] > 0.0 && dissolve_noise(x, y) < s[N - 1] * shown {
                    *b = keep(*s, b[N - 1]);
                }
            })?;
        }
        return Ok(());
    }
    let paint = Paint { mode: n.mode, opacity: shown, fill: 1.0, text: n.text };
    composite(paint, src, bases, cx, |b, s| if b[N - 1] > 0.0 { keep(over(paint, &opaque(b), s), b[N - 1]) } else { *b })
}

/// Draws clipped layers onto each of their base's renderings, bottom to top.
fn clip<const N: usize>(clipped: &[Node<'_, N>], bases: &mut [&mut Buffer<N>], cx: &mut Canvas<'_>) -> Drawn<()> {
    for n in clipped {
        cx.visit(n, |cx| {
            let part = reach(n.bounds, bases);
            if part.is_empty() {
                return Ok(());
            }
            pieces(n, part, cx, &mut |src, cx| draw_atop(n, src, bases, cx))
        })?;
    }
    Ok(())
}

/// The premultiplied mix of `a` and `b`, `k` of the way from `a`.
fn mix<const N: usize>(a: &[f32; N], b: &[f32; N], k: f32) -> [f32; N] {
    let (wa, wb) = (a[N - 1] * (1.0 - k), b[N - 1] * k);
    let alpha = wa + wb;
    if alpha <= 0.0 {
        return [0.0; N];
    }
    std::array::from_fn(|i| if i == N - 1 { alpha } else { (a[i] * wa + b[i] * wb) / alpha })
}

/// Where the pixel at (`x`, `y`) of `part` is in a list of its pixels.
fn index_in(part: Rect, x: i32, y: i32) -> usize {
    (y - part.top) as usize * width(part) + (x - part.left) as usize
}

/// A copy of what each of `outs` has in `part`.
fn copies<const N: usize>(part: Rect, outs: &[&mut Buffer<N>], cx: &mut Canvas<'_>) -> Drawn<Vec<Buffer<N>>> {
    let mut before = Vec::with_capacity(outs.len());
    for out in outs {
        before.push(out.copy(intersect(part, out.rect), &mut cx.budget)?);
    }
    Ok(before)
}

/// Brings `before` back into `outs` as far as `n`'s opacity, Fill and mask, `shown` over `part`,
/// hide what was drawn over it.
fn hide<const N: usize>(
    n: &Node<'_, N>,
    (part, shown): (Rect, Option<&[f32]>),
    before: &[Buffer<N>],
    outs: &mut [&mut Buffer<N>],
    cx: &mut Canvas<'_>,
) -> Drawn<()> {
    for (out, before) in outs.iter_mut().zip(before) {
        out.zip(before, cost::MIXED, &mut cx.budget, |p, b, x, y| {
            let mask = shown.and_then(|v| v.get(index_in(part, x, y))).copied().unwrap_or(1.0);
            let k = n.opacity * n.fill * mask;
            if k < 1.0 {
                *p = mix(b, p, k);
            }
        })?;
    }
    Ok(())
}

/// A pass-through group: its children draw onto `outs` themselves, then its opacity and mask
/// bring back what was there.
fn pass_through<const N: usize>(
    n: &Node<'_, N>,
    children: &[Node<'_, N>],
    part: Rect,
    outs: &mut [&mut Buffer<N>],
    cx: &mut Canvas<'_>,
) -> Drawn<()> {
    if n.opacity >= 1.0 && n.mask.is_none() && n.clipped.is_empty() {
        return stack(children, outs, cx);
    }
    let before = copies(part, outs, cx)?;
    if n.clipped.is_empty() {
        stack(children, outs, cx)?;
        let shown = own_mask_values(n, part, cx)?;
        hide(n, (part, shown.as_deref()), &before, outs, cx)?;
        release(shown.unwrap_or_default(), &mut cx.budget);
    } else {
        // Layers clipped to the group sit on the group rendered by itself. What they change
        // there, over the original backdrop, is added. This is not exact: the children don't all
        // blend Normal, or the group would have been rendered by itself only.
        let mut alone = Buffer::new(part, [0.0; N], &mut cx.budget)?;
        let mut all: Vec<&mut Buffer<N>> = outs.iter_mut().map(|out| &mut **out).collect();
        all.push(&mut alone);
        stack(children, &mut all, cx)?;
        let shown = own_mask_values(n, part, cx)?;
        hide(n, (part, shown.as_deref()), &before, outs, cx)?;
        if let Some(shown) = shown {
            alone.mask(&shown, &mut cx.budget)?;
            release(shown, &mut cx.budget);
        }
        let mut with = alone.copy(part, &mut cx.budget)?;
        clip(&n.clipped, &mut [&mut with], cx)?;
        let paint = Paint { mode: BlendMode::Normal, opacity: n.opacity, fill: 1.0, text: false };
        for (out, before) in outs.iter_mut().zip(&before) {
            out.zip(before, cost::SHIFTED, &mut cx.budget, |p, b, x, y| {
                let at = index_in(part, x, y);
                if let (Some(alone), Some(with)) = (alone.px.get(at), with.px.get(at)) {
                    *p = shifted(p, &over(paint, b, alone), &over(paint, b, with));
                }
            })?;
        }
        alone.release(&mut cx.budget);
        with.release(&mut cx.budget);
    }
    before.into_iter().for_each(|b| b.release(&mut cx.budget));
    Ok(())
}

/// `p` changed by what `to` has more than `from`, worked out on premultiplied colour.
fn shifted<const N: usize>(p: &[f32; N], from: &[f32; N], to: &[f32; N]) -> [f32; N] {
    let a = N - 1;
    let alpha = (p[a] + to[a] - from[a]).clamp(0.0, 1.0);
    if alpha <= 0.0 {
        return [0.0; N];
    }
    std::array::from_fn(|i| if i == a { alpha } else { ((p[i] * p[a] + to[i] * to[a] - from[i] * from[a]) / alpha).clamp(0.0, 1.0) })
}

/// Layers clipped to an adjustment layer, which changes nothing itself here: they draw onto what
/// is below it, and its opacity and mask decide how much of that shows.
fn clipped_to_adjustment<const N: usize>(n: &Node<'_, N>, part: Rect, outs: &mut [&mut Buffer<N>], cx: &mut Canvas<'_>) -> Drawn<()> {
    let before = copies(part, outs, cx)?;
    clip(&n.clipped, outs, cx)?;
    let shown = own_mask_values(n, part, cx)?;
    hide(n, (part, shown.as_deref()), &before, outs, cx)?;
    release(shown.unwrap_or_default(), &mut cx.budget);
    before.into_iter().for_each(|b| b.release(&mut cx.budget));
    Ok(())
}
