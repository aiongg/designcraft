//! What placing a graphic file says when it can't: which files are refused, and why.

use designcraft_render::{placeable_formats, placeable_size};

/// The start of a Windows program.
const PROGRAM: &[u8] = b"MZ\x90\0\x03\0\0\0\x04\0\0\0\xFF\xFF\0\0\xB8\0\0\0\0\0\0\0@\0\0\0\0\0\0\0";

/// A PCX the image codecs can decode: one 24-bit pixel.
fn pcx() -> Vec<u8> {
    let mut b = vec![0u8; 128];
    b[..4].copy_from_slice(&[0x0A, 5, 1, 8]);
    b[65] = 3;
    b[66] = 2;
    b[68] = 1;
    b.extend([0x10, 0, 0x20, 0, 0x30, 0]);
    b
}

#[test]
fn another_kind_of_file_is_refused_naming_the_formats() {
    for (name, bytes) in [("image.pcx", pcx()), ("setup.exe", PROGRAM.to_vec()), ("empty", Vec::new())] {
        let e = placeable_size(name, &bytes).unwrap_err();
        assert!(e.starts_with(&format!("{name}: DesignCraft can't place this kind of file.")), "{e}");
        for format in placeable_formats() {
            assert!(e.contains(format.label), "{} is missing: {e}", format.label);
        }
    }
}

#[test]
fn a_file_that_is_not_what_its_name_says_is_damaged() {
    for bytes in [PROGRAM, b""] {
        let e = placeable_size("x.png", bytes).unwrap_err();
        assert!(e.starts_with("x.png: ") && e.contains("damaged"), "{e}");
    }
}

/// A HEIC is known by its contents, so one saved as `.jpg` isn't called damaged.
#[test]
fn a_heic_is_refused_as_one_whatever_its_name() {
    let heic = b"\0\0\0\x18ftypheic\0\0\0\0mif1heic";
    let reason = designcraft_render::unreadable_reason(heic);
    assert!(reason.contains("HEIC/HEIF") && reason.contains("JPEG"), "{reason}");
    for name in ["x.jpg", "x.heic"] {
        assert_eq!(placeable_size(name, heic), Err(format!("{name}: {reason}")));
    }
    assert!(!placeable_formats().iter().any(|f| f.extensions.contains(&"heic")), "no picker offers it");
}
