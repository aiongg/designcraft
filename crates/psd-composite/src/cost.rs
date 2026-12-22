//! What compositing costs, in tenths of a nanosecond of one core of a present desktop processor.
//!
//! The rule: every byte read and every sample computed is charged to [`Limits::work`] before it
//! is done, at a weight close to its real cost. So the limit bounds the time a file can take,
//! whatever it is made of. The weights are estimates from what each step does, not measurements.
//!
//! [`Limits::work`]: crate::Limits::work

// Looking at the file.

/// A layer record: its place in the tree, its section divider, its flags. Hidden ones too.
pub(crate) const RECORD: u64 = 1_000;
/// A block of a record, passed over by every lookup of a key.
pub(crate) const BLOCK: u64 = 300;
/// A byte of the settings that are parsed for a visible layer: descriptors, paths, ranges.
pub(crate) const SETTING_BYTE: u64 = 80;

// Reading channels.

/// Opening a channel.
pub(crate) const OPEN: u64 = 20_000;
/// Setting up to inflate one, on top of [`OPEN`].
pub(crate) const ZIP_OPEN: u64 = 50_000;
/// An entry of the table of row lengths of an RLE channel.
pub(crate) const TABLE_ROW: u64 = 30;
/// An encoded byte of an RLE channel, whether it gives samples or nothing.
pub(crate) const RLE_BYTE: u64 = 10;
/// An encoded byte of a ZIP channel, whether it gives samples or nothing.
pub(crate) const ZIP_BYTE: u64 = 30;
/// A byte inflated from a ZIP channel.
pub(crate) const INFLATED_BYTE: u64 = 20;
/// A byte whose prediction is undone.
pub(crate) const PREDICTED_BYTE: u64 = 10;
/// Asking the decoder for some rows.
pub(crate) const CHUNK: u64 = 10_000;
/// A row of any loop over a rectangle.
pub(crate) const ROW: u64 = 100;
/// A byte of a decoded row, on the canvas or beside it.
pub(crate) const ROW_BYTE: u64 = 3;
/// A sample on the canvas, turned into a float and put into its pixel.
pub(crate) const SAMPLE: u64 = 15;

// Drawing.

/// Drawing a layer or group, whatever its size.
pub(crate) const VISIT: u64 = 10_000;
/// Allocating a buffer.
pub(crate) const BUFFER: u64 = 1_000;
/// A byte of a buffer, filled when it is allocated.
pub(crate) const FILLED_BYTE: u64 = 2;
/// A pixel copied to another buffer.
pub(crate) const COPIED: u64 = 20;
/// A pixel whose alpha is multiplied by its mask.
pub(crate) const MASKED: u64 = 10;
/// A pixel composited in Normal mode, and the part every mode shares.
pub(crate) const COMPOSITED: u64 = 50;
/// Besides, for each colour channel of a mode that works channel by channel.
pub(crate) const CHANNEL: u64 = 15;
/// Besides, in a mode that works on the colour as a whole.
pub(crate) const WHOLE_COLOR: u64 = 250;
/// Besides, where Fill is part of the blend: once, and once more for the black of CMYK.
pub(crate) const PARTIAL_FILL: u64 = 300;
/// Besides, in Dissolve.
pub(crate) const NOISE: u64 = 40;
/// A pixel of type, looked at to see whether it needs [`TYPE_CHANNEL`].
pub(crate) const TYPE_LOOK: u64 = 10;
/// Besides, for each colour channel of a pixel mixed in the text blending space: eight powers.
pub(crate) const TYPE_CHANNEL: u64 = 640;
/// A pixel mixed back towards what was there.
pub(crate) const MIXED: u64 = 60;
/// A pixel moved by the difference of two others, each composited first.
pub(crate) const SHIFTED: u64 = 200;
/// A finished sample.
pub(crate) const FINISHED: u64 = 15;

#[cfg(test)]
mod tests;
