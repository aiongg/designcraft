//! The monochrome image codecs. The exporter writes a black-and-white picture as grey samples with
//! Flate; here it becomes 1 bit a pixel in the codec chosen, pixel for pixel the same.

use std::collections::HashSet;

use craft_pdf::cos::{Dict, Document, ImageBudget, MAX_DECODED, Object, Stream};
use craft_pdf::filters::{self, Filter, Params};

use super::count;
use crate::{MonoCodec, PdfError, Result};

/// 1-bit samples encoded for a stream: its `/Filter`, `/DecodeParms` and data.
pub(super) struct Coded {
    filter: &'static str,
    parms: Option<Dict>,
    data: Vec<u8>,
}

/// Encodes rows of 1-bit samples (0 black), each row starting on a new byte, given their width and
/// height. `None` when the codec can't hold them.
pub(super) type Coder = fn(&[u8], u32, u32) -> Option<Coded>;

/// The encoder of `codec`; `None` for ZIP, which leaves the images as the exporter wrote them.
pub(super) fn coder(codec: MonoCodec) -> Result<Option<Coder>> {
    match codec {
        MonoCodec::Zip => Ok(None),
        MonoCodec::CcittG3 => Ok(Some(group3)),
        MonoCodec::CcittG4 => Ok(Some(group4)),
        MonoCodec::RunLength => Ok(Some(run_length)),
        MonoCodec::None => Err(PdfError::Unsupported(format!(
            "compression.mono.compression `{}` can't be written: use zip, ccittG3, ccittG4 or runLength",
            codec.id()
        ))),
    }
}

fn group3(samples: &[u8], width: u32, height: u32) -> Option<Coded> {
    Some(fax(filters::encode_g3(samples, width, height).ok()?, 0, width, height))
}

fn group4(samples: &[u8], width: u32, height: u32) -> Option<Coded> {
    Some(fax(filters::encode_g4(samples, width, height).ok()?, -1, width, height))
}

/// Fax data with the `/K` that names its scheme.
fn fax(data: Vec<u8>, k: i64, width: u32, height: u32) -> Coded {
    let mut parms = Dict::new();
    parms.set(b"K".to_vec(), k);
    parms.set(b"Columns".to_vec(), i64::from(width));
    parms.set(b"Rows".to_vec(), i64::from(height));
    Coded { filter: "CCITTFaxDecode", parms: Some(parms), data }
}

fn run_length(samples: &[u8], _width: u32, _height: u32) -> Option<Coded> {
    let data = filters::encode(&Filter::RunLength, &Params::default(), samples).ok()?;
    Some(Coded { filter: "RunLengthDecode", parms: None, data })
}

/// What becomes of an image.
enum Outcome {
    Coded(Stream),
    /// Not a black-and-white picture, or one that can't be read here: none of the codec's business.
    Kept,
    /// Black and white, but the codec can't hold it.
    Refused,
    /// Too many samples to decode.
    TooLarge,
}

/// Stores the black-and-white pictures of `doc` with `coder`, the encoder of `codec`.
pub(super) fn recode(doc: &mut Document, codec: MonoCodec, coder: Coder, warnings: &mut Vec<String>) {
    let mut budget = ImageBudget::new(doc);
    let (mut refused, mut unchecked) = (0, 0);
    for (r, object) in doc.scan_objects_subset(pictures(doc)) {
        let Ok(object) = object else { continue };
        let Object::Stream(image) = &*object else { continue };
        match recoded(doc, image, &mut budget, coder) {
            Outcome::Coded(image) => doc.set(r, image),
            Outcome::Kept => {}
            Outcome::Refused => refused += 1,
            Outcome::TooLarge => unchecked += 1,
        }
    }
    unchecked += budget.refused();
    if refused > 0 {
        let images = count(refused, "black-and-white image");
        warnings.push(format!("{images} couldn't be stored as {} and kept the original compression", codec.label()));
    }
    if unchecked > 0 {
        let images = count(unchecked, "image");
        warnings.push(format!("{images} had too many pixels to check for black and white and kept the original compression"));
    }
}

/// The numbers of the image XObjects a monochrome codec may apply to. An image with a mask isn't
/// opaque, so not monochrome by the exporter's classes, and the masks themselves (soft masks are
/// grey images too) and thumbnails aren't pictures of the page.
fn pictures(doc: &Document) -> Vec<u32> {
    let mut images = Vec::new();
    let mut others = HashSet::new();
    for (r, object) in doc.scan_objects() {
        let Some(dict) = object.as_dict() else { continue };
        others.extend([&b"SMask"[..], b"Mask", b"Thumb"].into_iter().filter_map(|key| dict.reference(key)).map(|r| r.num));
        let plain = |key: &&[u8]| !dict.contains(key);
        if matches!(&*object, Object::Stream(_))
            && dict.name(b"Subtype").is_some_and(|name| name == b"Image")
            && [&b"SMask"[..], b"Mask", b"SMaskInData", b"Decode"].iter().all(plain)
            && !dict.get(b"ImageMask").is_some_and(|v| matches!(&*doc.resolve(v), Object::Bool(true)))
        {
            images.push(r.num);
        }
    }
    images.retain(|num| !others.contains(num));
    images
}

fn recoded(doc: &Document, image: &Stream, budget: &mut ImageBudget, coder: Coder) -> Outcome {
    let int = |key: &[u8]| image.dict.get(key).and_then(|v| doc.resolve(v).as_int());
    let side = |key: &[u8]| int(key).and_then(|v| u32::try_from(v).ok()).filter(|v| *v > 0);
    let (Some(width), Some(height)) = (side(b"Width"), side(b"Height")) else { return Outcome::Kept };
    let bits = match int(b"BitsPerComponent") {
        Some(1) => 1,
        Some(8) => 8,
        Some(16) => 16,
        _ => return Outcome::Kept,
    };
    // Images already in an image codec (JPEG, fax, JBIG2) keep it.
    if !image.filters().iter().all(|(filter, _)| filter.is_decodable()) || !image.dict.get(b"ColorSpace").is_some_and(|cs| is_grey(doc, cs)) {
        return Outcome::Kept;
    }
    let row = usize::try_from(width).ok().and_then(|w| w.checked_mul(bits)).map(|b| b.div_ceil(8));
    let size = row.zip(usize::try_from(height).ok()).and_then(|(row, rows)| Some((row, row.checked_mul(rows)?)));
    let Some((row, size)) = size.filter(|(_, size)| *size <= MAX_DECODED) else { return Outcome::TooLarge };
    // Every filter stage is held to this: room for a predictor's row tags and an ASCII filter.
    let Ok(samples) = budget.decode(doc, image, size.saturating_mul(2).saturating_add(4096)) else { return Outcome::Kept };
    let Some(packed) = samples.get(..size).and_then(|samples| pack(samples, row, bits)) else { return Outcome::Kept };
    let Some(coded) = coder(&packed, width, height) else { return Outcome::Refused };
    let mut dict = image.dict.clone();
    dict.set(b"BitsPerComponent".to_vec(), 1);
    dict.set(b"Filter".to_vec(), Object::name(coded.filter));
    match coded.parms {
        Some(parms) => dict.set(b"DecodeParms".to_vec(), parms),
        None => {
            dict.remove(b"DecodeParms");
        }
    }
    Outcome::Coded(Stream::from_raw(dict, coded.data))
}

/// Whether `space` is a grey space of one component.
fn is_grey(doc: &Document, space: &Object) -> bool {
    match &*doc.resolve(space) {
        Object::Name(name) => name == b"DeviceGray",
        Object::Array(space) => {
            let family = space.first().map(|name| doc.resolve(name));
            match family.as_deref().and_then(Object::as_name) {
                Some(b"DeviceGray" | b"CalGray") => true,
                Some(b"ICCBased") => {
                    let profile = space.get(1).and_then(|p| doc.dict(p));
                    profile.and_then(|p| doc.resolve(p.get(b"N")?).as_int()) == Some(1)
                }
                _ => false,
            }
        }
        _ => false,
    }
}

/// `samples`, rows of `row` bytes with `bits` (1, 8 or 16) a sample, at 1 bit a sample; `None` when
/// one is neither black nor white.
fn pack(samples: &[u8], row: usize, bits: usize) -> Option<Vec<u8>> {
    if bits == 1 {
        return Some(samples.to_vec());
    }
    let mut packed = Vec::with_capacity(samples.len().div_ceil(bits));
    for row in samples.chunks_exact(row) {
        // Eight samples take `bits` bytes.
        for eight in row.chunks(bits) {
            let mut byte = 0u8;
            for (i, sample) in eight.chunks(bits / 8).enumerate() {
                if sample.iter().all(|b| *b == 0xFF) {
                    byte |= 0x80u8 >> i;
                } else if sample.iter().any(|b| *b != 0) {
                    return None;
                }
            }
            packed.push(byte);
        }
    }
    Some(packed)
}
