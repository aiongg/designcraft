//! Float pixels over a part of the canvas, single channels read into them, and the budget both
//! are charged to.

use craft_psd::compression::MAX_DECODED_BYTES;
use craft_psd::header::{Header, row_bytes};
use craft_psd::{ChannelData, Compression, PsdError, Rect, RowDecoder};

use crate::Error;

/// Pixels handled between two asks of the stop check, or one row when it has more.
pub(crate) const STRIP_PIXELS: usize = 1 << 16;

/// Encoded rows are decoded about this many bytes at a time, with an ask before each.
const STRIP_BYTES: usize = 1 << 20;

/// The most bytes deflate gets out of one.
const MAX_ZIP_RATIO: u64 = 1032;

/// Bytes of memory a byte of settings can need while it is parsed: the smallest items of a
/// descriptor take five bytes and become a value of about eighty, in a list that doubles when it is
/// full and holds its old and new storage while it grows.
const PARSED_BYTES: u64 = 48;

/// Why drawing stopped.
pub(crate) enum Fail {
    /// The stored data of the layer being drawn is damaged. It costs that layer only.
    Damaged,
    /// There will be no picture.
    End(Error),
}

pub(crate) type Drawn<T> = Result<T, Fail>;

impl From<Error> for Fail {
    fn from(e: Error) -> Self {
        Fail::End(e)
    }
}

impl Fail {
    /// An error `craft_psd` returned for one layer's data. The limits it checks there are on what
    /// a layer may claim, so passing them is damage too.
    fn decoding(e: PsdError) -> Self {
        match e {
            PsdError::OutOfMemory(_) | PsdError::Read(_) => Fail::End(e.into()),
            _ => Fail::Damaged,
        }
    }

    pub(crate) fn into_error(self) -> Error {
        match self {
            Fail::Damaged => PsdError::Invalid("damaged layer data".into()).into(),
            Fail::End(e) => e,
        }
    }
}

/// What the caller still allows: bytes of memory, and going on at all.
pub(crate) struct Budget<'a> {
    memory: u64,
    stop: &'a dyn Fn() -> bool,
}

impl<'a> Budget<'a> {
    pub(crate) fn new(memory: u64, stop: &'a dyn Fn() -> bool) -> Self {
        Budget { memory, stop }
    }

    /// Asks the caller's stop check. Every step starts with it: a record, up to
    /// [`crate::scene::BLOCKS`] of its blocks, a layer or group, a block of settings, a channel, a
    /// strip of rows.
    pub(crate) fn step(&self) -> Result<(), Error> {
        if (self.stop)() { Err(Error::Stopped) } else { Ok(()) }
    }

    /// What `read` makes of a block of settings, after an ask and when the parsed form fits in what
    /// is left of the memory. All settings go through here. The parsed form must not outlive `read`:
    /// it is not taken from the budget, and nothing else is allocated meanwhile.
    pub(crate) fn parse<T>(&self, data: &[u8], read: impl FnOnce(&[u8]) -> T) -> Result<T, Error> {
        self.step()?;
        self.fits((data.len() as u64).saturating_mul(PARSED_BYTES))?;
        Ok(read(data))
    }

    /// Whether `bytes` more would fit, without taking them.
    pub(crate) fn fits(&self, bytes: u64) -> Result<(), Error> {
        if bytes <= self.memory { Ok(()) } else { Err(PsdError::LimitExceeded("compositing needs more memory than its limit").into()) }
    }

    pub(crate) fn take(&mut self, bytes: u64) -> Result<(), Error> {
        self.fits(bytes)?;
        self.memory -= bytes;
        Ok(())
    }

    pub(crate) fn memory(&self) -> u64 {
        self.memory
    }

    /// Back to what was left before a layer that failed, whose buffers are gone.
    pub(crate) fn restore(&mut self, memory: u64) {
        self.memory = memory;
    }

    pub(crate) fn give(&mut self, bytes: u64) {
        self.memory = self.memory.saturating_add(bytes);
    }
}

/// `part` a strip of whole rows at a time, top to bottom. Ask before working on each.
pub(crate) fn strips(part: Rect) -> impl Iterator<Item = Rect> {
    let rows = (STRIP_PIXELS / width(part).max(1)).max(1);
    (part.top..part.bottom).step_by(rows).map(move |top| Rect { top, bottom: top.saturating_add(rows as i32).min(part.bottom), ..part })
}

/// Room for `n` values, their bytes taken from `budget`.
fn reserved<T>(n: u64, budget: &mut Budget<'_>) -> Result<Vec<T>, Error> {
    budget.take(n.saturating_mul(size_of::<T>() as u64))?;
    let n = usize::try_from(n).map_err(|_| PsdError::LimitExceeded("compositing buffer exceeds the address space"))?;
    let mut out = Vec::new();
    out.try_reserve_exact(n).map_err(|_| PsdError::OutOfMemory("not enough memory to composite the layers"))?;
    Ok(out)
}

/// `n` copies of `value`, their bytes taken from `budget`.
pub(crate) fn filled<T: Copy>(n: u64, value: T, budget: &mut Budget<'_>) -> Result<Vec<T>, Error> {
    let mut out = reserved(n, budget)?;
    while (out.len() as u64) < n {
        budget.step()?;
        let more = (n - out.len() as u64).min(STRIP_PIXELS as u64) as usize;
        out.resize(out.len() + more, value);
    }
    Ok(out)
}

/// Gives the bytes of a buffer from [`filled`] back.
pub(crate) fn release<T>(buffer: Vec<T>, budget: &mut Budget<'_>) {
    budget.give((buffer.len() as u64).saturating_mul(size_of::<T>() as u64));
}

pub(crate) fn intersect(a: Rect, b: Rect) -> Rect {
    let r = Rect { top: a.top.max(b.top), left: a.left.max(b.left), bottom: a.bottom.min(b.bottom), right: a.right.min(b.right) };
    if r.is_empty() { Rect::default() } else { r }
}

pub(crate) fn union(a: Rect, b: Rect) -> Rect {
    if a.is_empty() {
        b
    } else if b.is_empty() {
        a
    } else {
        Rect { top: a.top.min(b.top), left: a.left.min(b.left), bottom: a.bottom.max(b.bottom), right: a.right.max(b.right) }
    }
}

fn width(r: Rect) -> usize {
    r.width().max(0) as usize
}

fn height(r: Rect) -> usize {
    r.height().max(0) as usize
}

pub(crate) fn area(r: Rect) -> u64 {
    (width(r) as u64).saturating_mul(height(r) as u64)
}

/// Straight-alpha pixels over `rect`, which lies in the canvas: `N - 1` colour samples as the
/// file stores them, in 0..1, then alpha.
pub(crate) struct Buffer<const N: usize> {
    pub(crate) rect: Rect,
    pub(crate) px: Vec<[f32; N]>,
}

impl<const N: usize> Buffer<N> {
    pub(crate) fn new(rect: Rect, value: [f32; N], budget: &mut Budget<'_>) -> Result<Self, Error> {
        Ok(Buffer { rect, px: filled(area(rect), value, budget)? })
    }

    /// What each of `bufs` has in `part`. They are copied together, a strip at a time.
    pub(crate) fn copies(bufs: &[&mut Buffer<N>], part: Rect, budget: &mut Budget<'_>) -> Result<Vec<Self>, Error> {
        let mut copies = Vec::with_capacity(bufs.len());
        for buf in bufs {
            let rect = intersect(part, buf.rect);
            copies.push(Buffer { rect, px: reserved(area(rect), budget)? });
        }
        for strip in strips(part) {
            budget.step()?;
            for (copy, buf) in copies.iter_mut().zip(bufs) {
                let both = intersect(strip, copy.rect);
                (both.top..both.bottom).for_each(|y| copy.px.extend_from_slice(buf.row(y, both.left, both.right)));
            }
        }
        Ok(copies)
    }

    pub(crate) fn release(self, budget: &mut Budget<'_>) {
        release(self.px, budget);
    }

    fn span(&self, y: i32, left: i32, right: i32) -> std::ops::Range<usize> {
        let r = self.rect;
        if y < r.top || y >= r.bottom || left < r.left || right > r.right || left > right {
            return 0..0;
        }
        let start = (y - r.top) as usize * width(r) + (left - r.left) as usize;
        start..start + (right - left) as usize
    }

    /// Pixels `left..right` of row `y`; empty when they aren't all in the buffer.
    fn row(&self, y: i32, left: i32, right: i32) -> &[[f32; N]] {
        self.px.get(self.span(y, left, right)).unwrap_or(&[])
    }

    fn row_mut(&mut self, y: i32, left: i32, right: i32) -> &mut [[f32; N]] {
        let span = self.span(y, left, right);
        self.px.get_mut(span).unwrap_or(&mut [])
    }

    /// Multiplies the alpha of each pixel of `strip`, which has whole rows of the buffer, by its
    /// value of `shown`.
    pub(crate) fn mask(&mut self, strip: Rect, shown: &[f32]) {
        let first = index_in(self.rect, strip.left, strip.top);
        for (p, k) in self.px.iter_mut().skip(first).zip(shown) {
            p[N - 1] *= k;
        }
    }

    /// Calls `f(own pixel, src's pixel, x, y)` wherever both buffers have one in `within`.
    pub(crate) fn zip(&mut self, src: &Buffer<N>, within: Rect, mut f: impl FnMut(&mut [f32; N], &[f32; N], i32, i32)) {
        let both = intersect(within, intersect(self.rect, src.rect));
        for y in both.top..both.bottom {
            let from = src.row(y, both.left, both.right);
            for ((x, d), s) in (both.left..).zip(self.row_mut(y, both.left, both.right)).zip(from) {
                f(d, s, x, y);
            }
        }
    }
}

/// Where the pixel at (`x`, `y`) of `part` is in a list of its pixels, row by row.
pub(crate) fn index_in(part: Rect, x: i32, y: i32) -> usize {
    (y - part.top) as usize * width(part) + (x - part.left) as usize
}

/// One stored channel, open for reading.
pub(crate) struct Plane<'a> {
    decoder: RowDecoder<'a>,
    rect: Rect,
    depth: u16,
    held: u64,
}

impl<'a> Plane<'a> {
    /// `rect` is the area the channel covers, as the file gives it: any size and place.
    pub(crate) fn open(channel: &'a ChannelData, rect: Rect, header: &Header, budget: &mut Budget<'_>) -> Drawn<Self> {
        budget.step()?;
        let (w, h) = rect.size().map_err(Fail::decoding)?;
        let encoded = channel.encoded_len();
        let held = match channel.compression {
            // The decoder inflates the whole plane, beside the encoded bytes.
            Some(Compression::Zip | Compression::ZipPrediction) => {
                let plane = (row_bytes(w, header.depth) as u64).saturating_mul(h as u64);
                // A claim the bytes can't fill is damage, not a large layer.
                if plane > encoded.saturating_mul(MAX_ZIP_RATIO) {
                    return Err(Fail::Damaged);
                }
                if plane > MAX_DECODED_BYTES {
                    return Err(Fail::End(PsdError::LimitExceeded("a layer's channel is larger than can be decoded").into()));
                }
                plane.saturating_add(encoded)
            }
            Some(Compression::Rle) => {
                // A table of row lengths and one of offsets, and rows read from a source.
                let rows = if channel.stored.is_some() { encoded } else { 0 };
                (h as u64).saturating_mul(16).saturating_add(rows)
            }
            _ => 0,
        };
        budget.take(held)?;
        let decoder = channel.row_decoder(w, h, header.depth, header.version).map_err(Fail::decoding)?;
        Ok(Plane { decoder, rect, depth: header.depth, held })
    }

    pub(crate) fn close(self, budget: &mut Budget<'_>) {
        budget.give(self.held);
    }

    /// Calls `f(index, sample)` for every sample inside `within`, with its row-major index there
    /// and its value in 0..1.
    pub(crate) fn read(&self, within: Rect, budget: &Budget<'_>, mut f: impl FnMut(usize, f32)) -> Drawn<()> {
        let part = intersect(within, self.rect);
        let stride = self.decoder.row_bytes();
        if part.is_empty() || stride == 0 {
            return Ok(());
        }
        let bytes = usize::from(self.depth / 8);
        // Offsets in 64 bits: a layer can start anywhere in the `i32` range.
        let first = (i64::from(part.top) - i64::from(self.rect.top)) as usize;
        let left = (i64::from(part.left) - i64::from(self.rect.left)) as usize * bytes;
        let (rows, columns) = (height(part), width(part) * bytes);
        let step = (STRIP_BYTES / stride).max(1);
        let mut done = 0;
        while done < rows {
            budget.step()?;
            let n = step.min(rows - done);
            let chunk = self.decoder.rows(first + done, first + done + n).map_err(Fail::decoding)?;
            for (k, row) in chunk.chunks_exact(stride).enumerate() {
                let Some(cells) = row.get(left..left + columns) else { break };
                let at = ((part.top - within.top) as usize + done + k) * width(within) + (part.left - within.left) as usize;
                match self.depth {
                    16 => cells.as_chunks::<2>().0.iter().enumerate().for_each(|(i, c)| f(at + i, f32::from(u16::from_be_bytes(*c)) / 65535.0)),
                    _ => cells.iter().enumerate().for_each(|(i, c)| f(at + i, f32::from(*c) / 255.0)),
                }
            }
            done += n;
        }
        Ok(())
    }
}
