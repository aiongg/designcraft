//! Drawing the visible tree, bottom to top, onto a buffer.
//!
//! The layer order rules are PhotoCraft's (`photocraft-compose`'s `composite.rs`): an isolated
//! group and the base of a clipping group are rendered by themselves first, a pass-through group
//! draws its children onto what is below it, and a clipped layer blends as if its base were
//! opaque and leaves the base's alpha as it was.
//!
//! The layers clipped to a pass-through group need the group both on what is below it and by
//! itself. Its children are drawn once, onto a list of buffers, so that every layer is visited,
//! decoded and rendered once however such groups nest. What is done to all of the list is done to
//! a strip of every buffer at a time, so the number of steps doesn't grow with the list.

use std::collections::BTreeSet;

use craft_psd::layer::CHANNEL_TRANSPARENCY;
use craft_psd::{BlendMode, Header, Rect};

use crate::blend::{Paint, opaque, over, place};
use crate::buffer::{Budget, Buffer, Drawn, Fail, Plane, area, filled, index_in, intersect, release, strips, union};
use crate::scene::{Content, Node};

pub(crate) struct Canvas<'a> {
    pub(crate) header: &'a Header,
    pub(crate) budget: Budget<'a>,
    /// The layers whose data turned out to be damaged. What is drawn once there is one may hold a
    /// part of it, and is not the picture.
    pub(crate) damaged: BTreeSet<usize>,
}

impl Canvas<'_> {
    /// Draws one layer and what belongs to it by `draw`. Damaged data is recorded for the layer.
    fn visit<const N: usize>(&mut self, n: &Node<'_, N>, draw: impl FnOnce(&mut Self) -> Drawn<()>) -> Drawn<()> {
        self.budget.step()?;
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

/// A layer's own channels and its mask, open for reading.
struct Open<'a> {
    /// Each with the sample of a pixel it fills.
    planes: Vec<(usize, Plane<'a>)>,
    mask: Option<Plane<'a>>,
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
    let mask = match &n.mask {
        Some(m) if !intersect(m.rect, part).is_empty() => Some(Plane::open(m.channel, m.rect, cx.header, &mut cx.budget)?),
        _ => None,
    };
    Ok(Open { planes, mask })
}

impl Open<'_> {
    /// How much of each pixel of `strip` the mask of `n` shows, row by row.
    fn shown<const N: usize>(&self, n: &Node<'_, N>, strip: Rect, cx: &mut Canvas<'_>) -> Drawn<Vec<f32>> {
        let outside = n.mask.as_ref().map_or(1.0, |m| m.shown(m.outside));
        let mut shown = filled(area(strip), outside, &mut cx.budget)?;
        if let (Some(mask), Some(plane)) = (&n.mask, &self.mask) {
            plane.read(strip, &cx.budget, |i, v| {
                if let Some(k) = shown.get_mut(i) {
                    *k = mask.shown(v);
                }
            })?;
        }
        Ok(shown)
    }

    /// The layer alone over `strip`, which lies in its bounds, with its mask in the alpha.
    fn render<const N: usize>(&self, n: &Node<'_, N>, strip: Rect, cx: &mut Canvas<'_>) -> Drawn<Buffer<N>> {
        let blank = match n.content {
            Content::Solid(color) => color,
            // Opaque without a transparency channel. A missing colour channel is black, and no
            // ink in CMYK.
            _ => std::array::from_fn(|i| if i == N - 1 || N == 5 { 1.0 } else { 0.0 }),
        };
        let mut out = Buffer::new(strip, blank, &mut cx.budget)?;
        for (sample, plane) in &self.planes {
            plane.read(strip, &cx.budget, |i, v| {
                if let Some(p) = out.px.get_mut(i) {
                    p[*sample] = v;
                }
            })?;
        }
        if n.mask.is_some() {
            let shown = self.shown(n, strip, cx)?;
            out.mask(strip, &shown);
            release(shown, &mut cx.budget);
        }
        Ok(out)
    }

    fn close(self, cx: &mut Canvas<'_>) {
        for plane in self.planes.into_iter().map(|(_, plane)| plane).chain(self.mask) {
            plane.close(&mut cx.budget);
        }
    }
}

/// Calls `f` with each strip of `part` and how much of its pixels the mask of `n` shows.
fn masked_strips<const N: usize>(n: &Node<'_, N>, part: Rect, cx: &mut Canvas<'_>, mut f: impl FnMut(Rect, &[f32])) -> Drawn<()> {
    let open = open(n, part, cx)?;
    for strip in strips(part) {
        let shown = open.shown(n, strip, cx)?;
        cx.budget.step()?;
        f(strip, &shown);
        release(shown, &mut cx.budget);
    }
    open.close(cx);
    Ok(())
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
    let mut out = Buffer::new(part, [0.0; N], &mut cx.budget)?;
    if let Content::Group(children) = &n.content {
        stack(children, &mut [&mut out], cx)?;
        if n.mask.is_some() {
            masked_strips(n, part, cx, |strip, shown| out.mask(strip, shown))?;
        }
    } else {
        pieces(n, part, cx, &mut |piece, cx| composite(piece, &mut [&mut out], cx, |_, s, _, _| *s))?;
    }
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
    for strip in strips(part) {
        let piece = open.render(n, strip, cx)?;
        each(&piece, cx)?;
        piece.release(&mut cx.budget);
    }
    open.close(cx);
    Ok(())
}

/// Replaces the pixels of each of `outs` where `src` has one by `f(out's pixel, src's, x, y)`.
fn composite<const N: usize>(
    src: &Buffer<N>,
    outs: &mut [&mut Buffer<N>],
    cx: &mut Canvas<'_>,
    f: impl Fn(&[f32; N], &[f32; N], i32, i32) -> [f32; N],
) -> Drawn<()> {
    for strip in strips(src.rect) {
        cx.budget.step()?;
        for out in outs.iter_mut() {
            out.zip(src, strip, |b, s, x, y| *b = f(b, s, x, y));
        }
    }
    Ok(())
}

/// `src`, rendered from `n`, onto each of `outs` in `n`'s mode, at its opacity and Fill.
fn draw<const N: usize>(n: &Node<'_, N>, src: &Buffer<N>, outs: &mut [&mut Buffer<N>], cx: &mut Canvas<'_>) -> Drawn<()> {
    let paint = Paint { mode: n.mode, opacity: n.opacity, fill: n.fill, text: n.text };
    composite(src, outs, cx, |b, s, x, y| place(paint, b, s, x, y))
}

/// `src`, rendered from the clipped layer `n`, onto each of the base renderings `bases`: as if
/// they were opaque, and leaving their alpha as it is.
fn draw_atop<const N: usize>(n: &Node<'_, N>, src: &Buffer<N>, bases: &mut [&mut Buffer<N>], cx: &mut Canvas<'_>) -> Drawn<()> {
    // Fill only covers less here, in every mode.
    let paint = Paint { mode: n.mode, opacity: n.opacity * n.fill, fill: 1.0, text: n.text };
    composite(src, bases, cx, |b, s, x, y| {
        if b[N - 1] <= 0.0 {
            return *b;
        }
        let mut p = place(paint, &opaque(b), s, x, y);
        p[N - 1] = b[N - 1];
        p
    })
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

/// Brings `before` back into `outs` over `strip` as far as `n`'s opacity, Fill and mask, `shown`,
/// hide what was drawn over it.
fn hide<const N: usize>(n: &Node<'_, N>, strip: Rect, shown: &[f32], before: &[Buffer<N>], outs: &mut [&mut Buffer<N>]) {
    for (out, before) in outs.iter_mut().zip(before) {
        out.zip(before, strip, |p, b, x, y| {
            let mask = shown.get(index_in(strip, x, y)).copied().unwrap_or(1.0);
            let k = n.opacity * n.fill * mask;
            if k < 1.0 {
                *p = mix(b, p, k);
            }
        });
    }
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
    let before = Buffer::copies(outs, part, &mut cx.budget)?;
    if n.clipped.is_empty() {
        stack(children, outs, cx)?;
        masked_strips(n, part, cx, |strip, shown| hide(n, strip, shown, &before, outs))?;
    } else {
        // Layers clipped to the group sit on the group rendered by itself. What they change
        // there, over the original backdrop, is added. This is not exact: the children don't all
        // blend Normal, or the group would have been rendered by itself only.
        let mut alone = Buffer::new(part, [0.0; N], &mut cx.budget)?;
        let mut all: Vec<&mut Buffer<N>> = outs.iter_mut().map(|out| &mut **out).collect();
        all.push(&mut alone);
        stack(children, &mut all, cx)?;
        masked_strips(n, part, cx, |strip, shown| {
            hide(n, strip, shown, &before, outs);
            alone.mask(strip, shown);
        })?;
        let mut with = Buffer::new(part, [0.0; N], &mut cx.budget)?;
        composite(&alone, &mut [&mut with], cx, |_, s, _, _| *s)?;
        clip(&n.clipped, &mut [&mut with], cx)?;
        let paint = Paint { mode: BlendMode::Normal, opacity: n.opacity, fill: 1.0, text: false };
        for strip in strips(part) {
            cx.budget.step()?;
            for (out, before) in outs.iter_mut().zip(&before) {
                out.zip(before, strip, |p, b, x, y| {
                    let at = index_in(part, x, y);
                    if let (Some(alone), Some(with)) = (alone.px.get(at), with.px.get(at)) {
                        *p = shifted(p, &over(paint, b, alone), &over(paint, b, with));
                    }
                });
            }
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
    let before = Buffer::copies(outs, part, &mut cx.budget)?;
    clip(&n.clipped, outs, cx)?;
    masked_strips(n, part, cx, |strip, shown| hide(n, strip, shown, &before, outs))?;
    before.into_iter().for_each(|b| b.release(&mut cx.budget));
    Ok(())
}
