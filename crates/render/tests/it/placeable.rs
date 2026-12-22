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

/// Every raster format the decoder reads is listed, and a file of each is taken and drawn: detection, size and pixels
/// have to agree about it.
#[test]
fn every_format_the_decoder_reads_is_listed_places_and_draws() {
    use craft_image_codecs::{ChannelLayout, Format, Image, encode};
    let picture = Image::from_u8(8, 8, ChannelLayout::Rgb, [200, 60, 30].repeat(64)).unwrap();
    let xpm = b"/* XPM */\nstatic char *x[] = {\n\"1 1 1 1\",\n\"a c #C83C1E\",\n\"a\"\n};\n".to_vec();
    let mut drawn = 0;
    for format in Format::ALL.into_iter().filter(|f| *f != Format::Heif && f.caps().read) {
        let listed = placeable_formats().iter().find(|f| f.label == format.name()).unwrap_or_else(|| panic!("{format:?} is not listed"));
        let (bytes, size) = match format {
            Format::Pcx => (pcx(), (1, 1)),
            Format::Xpm => (xpm.clone(), (1, 1)),
            f if f.caps().write => (encode(&picture, f, &Default::default()).unwrap_or_else(|e| panic!("{f:?}: {e}")), (8, 8)),
            // Read-only, and too long to write out here (JPEG 2000, DICOM).
            _ => continue,
        };
        let name = format!("x.{}", listed.extensions[0]);
        assert_eq!(placeable_size(&name, &bytes), Ok(size), "{name}");
        let shown = designcraft_render::decode_pixmap(&bytes).unwrap_or_else(|| panic!("{name} is not drawn"));
        assert_eq!((u32::from(shown.width()), u32::from(shown.height())), size, "{name}");
        drawn += 1;
    }
    assert!(drawn > 10, "{drawn} formats tried");
}

#[test]
fn another_kind_of_file_is_refused_naming_the_formats() {
    for (name, bytes) in [("setup.exe", PROGRAM.to_vec()), ("empty", Vec::new())] {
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
