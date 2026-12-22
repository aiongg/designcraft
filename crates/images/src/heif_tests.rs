//! HEIC/HEIF photos through this crate's raster functions (feature `heif`). The files are
//! `craft_heif::testdata`'s synthetic ones.

use craft_heif::testdata::{Prop, Spec, build};

use super::*;

/// The size a file declares decides, before any pixel is decoded: this one holds two 32-pixel tiles.
#[test]
fn a_huge_declared_size_is_refused_without_decoding() {
    let mut bytes = build(&Spec::new(64, 32, &|_, _| [128, 128, 128]));
    assert_eq!(heif_size(&bytes), Ok((64, 32)));
    let declared = [b"ispe".as_slice(), &[0; 4], &64u32.to_be_bytes(), &32u32.to_be_bytes()].concat();
    let at = bytes.windows(declared.len()).position(|w| w == declared).unwrap() + 8;
    bytes[at..at + 8].copy_from_slice(&[20_000u32.to_be_bytes(), 20_000u32.to_be_bytes()].concat());
    assert_eq!(heif_size(&bytes), Err(HeifError::TooLarge(20_000, 20_000)));
    assert!(too_large_to_decode(&bytes));
    assert!(decode_rgba(&bytes).is_none());
    assert!(embedded_icc(&bytes).is_none());
}

/// A photo without an ICC profile names its colour space by code points in the container.
#[test]
fn colours_described_without_a_profile_are_converted() {
    let (srgb, display_p3) = (1, 12);
    let middle = |primaries: u16| {
        let props = vec![Prop::Nclx(primaries, 13, 6, true)];
        let bytes = build(&Spec { props, ..Spec::new(32, 32, &|_, _| [120, 110, 170]) });
        decode_rgba(&bytes).unwrap().get_pixel(16, 16).0
    };
    let (narrow, wide) = (middle(srgb), middle(display_p3));
    assert!(narrow[0] > narrow[1], "a red: {narrow:?}");
    assert!(wide[0] > narrow[0] && wide[1] < narrow[1], "the same numbers are a stronger red in P3: {wide:?}, {narrow:?}");
}
