//! Float pixels over a part of the canvas, single channels read into them, and the budget both
//! are charged to.

use craft_psd::header::{Header, row_bytes};
use craft_psd::{ChannelData, Compression, PsdError, Rect, Result, RowDecoder};

use crate::{Limits, cost};

/// The most bytes deflate gets out of one.
const MAX_ZIP_RATIO: u64 = 1032;

/// How far past its plane a ZIP channel may inflate before `craft_psd` refuses it.
const ZIP_PADDING: u64 = 1 << 20;

/// Encoded rows are decoded about this many bytes at a time.
const CHUNK_BYTES: usize = 1 << 20;

/// Why drawing stopped.
pub(crate) enum Fail {
    /// The stored data of the layer being drawn is damaged. It costs that layer only.
    Damaged,
    /// The picture can't be finished: past a limit, out of memory or the source can't be read.
    Stop(PsdError),
}

pub(crate) type Drawn<T> = std::result::Result<T, Fail>;

impl From<PsdError> for Fail {
    /// An error of this crate's own: a limit or the memory. What decoding a layer returns goes
    /// through [`Fail::decoding`].
    fn from(e: PsdError) -> Self {
        Fail::Stop(e)
    }
}

impl Fail {
    /// An error `craft_psd` returned for one layer's data. The limits it checks there are on what
    /// a layer may claim, so passing them is damage too.
    fn decoding(e: PsdError) -> Self {
        match e {
            PsdError::OutOfMemory(_) | PsdError::Read(_) => Fail::Stop(e),
            _ => Fail::Damaged,
        }
    }

    pub(crate) fn into_error(self) -> PsdError {
        match self {
            Fail::Damaged => PsdError::Invalid("damaged layer data".into()),
            Fail::Stop(e) => e,
        }
    }
}

/// What is left of the caller's [`Limits`].
pub(crate) struct Budget {
    memory: u64,
    work: u64,
}

impl Budget {
    pub(crate) fn new(limits: &Limits) -> Self {
        Budget { memory: limits.memory, work: limits.work }
    }

    /// A new allowance of work, for drawing everything once more.
    pub(crate) fn renew(&mut self, work: u64) {
        self.work = work;
    }

    /// Whether `bytes` more would fit, without taking them.
    pub(crate) fn fits(&self, bytes: u64) -> Result<()> {
        if bytes <= self.memory { Ok(()) } else { Err(PsdError::LimitExceeded("compositing needs more memory than its limit")) }
    }

    pub(crate) fn take(&mut self, bytes: u64) -> Result<()> {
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

    /// Charges `count` steps of `weight` each ([`cost`]). Called before they are done.
    pub(crate) fn work(&mut self, count: u64, weight: u64) -> Result<()> {
        self.work =
            self.work.checked_sub(count.saturating_mul(weight)).ok_or(PsdError::LimitExceeded("compositing needs more work than its limit"))?;
        Ok(())
    }
}

/// `n` copies of `value`, their bytes taken from `budget`.
pub(crate) fn filled<T: Clone>(n: u64, value: T, budget: &mut Budget) -> Result<Vec<T>> {
    let bytes = n.saturating_mul(size_of::<T>() as u64);
    budget.take(bytes)?;
    budget.work(1, cost::BUFFER)?;
    budget.work(bytes, cost::FILLED_BYTE)?;
    let n = usize::try_from(n).map_err(|_| PsdError::LimitExceeded("compositing buffer exceeds the address space"))?;
    let mut out = Vec::new();
    out.try_reserve_exact(n).map_err(|_| PsdError::OutOfMemory("not enough memory to composite the layers"))?;
    out.resize(n, value);
    Ok(out)
}

/// Gives the bytes of a buffer from [`filled`] back.
pub(crate) fn release<T>(buffer: Vec<T>, budget: &mut Budget) {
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

pub(crate) fn width(r: Rect) -> usize {
    r.width().max(0) as usize
}

pub(crate) fn height(r: Rect) -> usize {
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
    pub(crate) fn new(rect: Rect, value: [f32; N], budget: &mut Budget) -> Result<Self> {
        Ok(Buffer { rect, px: filled(area(rect), value, budget)? })
    }

    /// The part of `self` over `rect`.
    pub(crate) fn copy(&self, rect: Rect, budget: &mut Budget) -> Result<Self> {
        let mut out = Buffer::new(rect, [0.0; N], budget)?;
        out.zip(self, cost::COPIED, budget, |d, s, _, _| *d = *s)?;
        Ok(out)
    }

    pub(crate) fn release(self, budget: &mut Budget) {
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
    pub(crate) fn row(&self, y: i32, left: i32, right: i32) -> &[[f32; N]] {
        self.px.get(self.span(y, left, right)).unwrap_or(&[])
    }

    pub(crate) fn row_mut(&mut self, y: i32, left: i32, right: i32) -> &mut [[f32; N]] {
        let span = self.span(y, left, right);
        self.px.get_mut(span).unwrap_or(&mut [])
    }

    /// Multiplies each pixel's alpha by its value of `shown`, row by row.
    pub(crate) fn mask(&mut self, shown: &[f32], budget: &mut Budget) -> Result<()> {
        budget.work(self.px.len() as u64, cost::MASKED)?;
        for (p, k) in self.px.iter_mut().zip(shown) {
            p[N - 1] *= k;
        }
        Ok(())
    }

    /// Calls `f(own pixel, src's pixel, x, y)` wherever both buffers have one, at `weight` each.
    pub(crate) fn zip(
        &mut self,
        src: &Buffer<N>,
        weight: u64,
        budget: &mut Budget,
        mut f: impl FnMut(&mut [f32; N], &[f32; N], i32, i32),
    ) -> Result<()> {
        let both = intersect(self.rect, src.rect);
        budget.work(area(both), weight)?;
        budget.work(height(both) as u64, cost::ROW)?;
        for y in both.top..both.bottom {
            let from = src.row(y, both.left, both.right);
            for ((x, d), s) in (both.left..).zip(self.row_mut(y, both.left, both.right)).zip(from) {
                f(d, s, x, y);
            }
        }
        Ok(())
    }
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
    pub(crate) fn open(channel: &'a ChannelData, rect: Rect, header: &Header, budget: &mut Budget) -> Drawn<Self> {
        budget.work(1, cost::OPEN)?;
        let (w, h) = rect.size().map_err(Fail::decoding)?;
        let encoded = channel.encoded_len();
        // Every encoded byte is charged here: a row can hold any number that give no samples, and
        // which rows do shows only when they are read. The planes are read once per opening.
        let held = match channel.compression {
            // The decoder inflates the whole plane, beside the encoded bytes.
            Some(Compression::Zip | Compression::ZipPrediction) => {
                let plane = (row_bytes(w, header.depth) as u64).saturating_mul(h as u64);
                // A claim the bytes can't fill is damage, not a large layer.
                let most = encoded.saturating_mul(MAX_ZIP_RATIO);
                if plane > most {
                    return Err(Fail::Damaged);
                }
                budget.work(1, cost::ZIP_OPEN)?;
                budget.work(encoded, cost::ZIP_BYTE)?;
                budget.work(most.min(plane.saturating_add(ZIP_PADDING)), cost::INFLATED_BYTE)?;
                if channel.compression == Some(Compression::ZipPrediction) {
                    budget.work(plane, cost::PREDICTED_BYTE)?;
                }
                plane.saturating_add(encoded)
            }
            Some(Compression::Rle) => {
                budget.work(h as u64, cost::TABLE_ROW)?;
                budget.work(encoded, cost::RLE_BYTE)?;
                // A table of row lengths and one of offsets, and rows read from a source.
                let rows = if channel.stored.is_some() { encoded } else { 0 };
                (h as u64).saturating_mul(16).saturating_add(rows)
            }
            // Raw rows are charged as they are read, like the decoded rows of the others.
            _ => 0,
        };
        budget.take(held)?;
        let decoder = channel.row_decoder(w, h, header.depth, header.version).map_err(Fail::decoding)?;
        Ok(Plane { decoder, rect, depth: header.depth, held })
    }

    pub(crate) fn close(self, budget: &mut Budget) {
        budget.give(self.held);
    }

    /// Calls `f(index, sample)` for every sample inside `within`, with its row-major index there
    /// and its value in 0..1.
    pub(crate) fn read(&self, within: Rect, budget: &mut Budget, mut f: impl FnMut(usize, f32)) -> Drawn<()> {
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
        budget.work((stride as u64).saturating_mul(rows as u64), cost::ROW_BYTE)?;
        budget.work(area(part), cost::SAMPLE)?;
        budget.work(rows as u64, cost::ROW)?;
        let step = (CHUNK_BYTES / stride).max(1);
        let mut done = 0;
        while done < rows {
            budget.work(1, cost::CHUNK)?;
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
