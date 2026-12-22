//! A placed PNG's import options: what they do to its pixels, at every depth and colour type.
use designcraft_doc::{ImportOptions, PngBackground};
use designcraft_images::colour::ReadAs;
use designcraft_images::{PngRead, Tone, decode_rgba_as, is_bitmap, tone, tone_as};
use std::io::Write;

/// A PNG of one row: colour type, bits a sample, chunks before the image data, the row's bytes.
fn png(width: u32, colour: u8, depth: u8, chunks: &[(&[u8; 4], &[u8])], row: &[u8]) -> Vec<u8> {
    let chunk = |out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]| {
        out.extend(u32::try_from(data.len()).unwrap().to_be_bytes());
        out.extend(kind);
        out.extend(data);
        let mut crc = flate2::Crc::new();
        crc.update(kind);
        crc.update(data);
        out.extend(crc.sum().to_be_bytes());
    };
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut out, b"IHDR", &[&width.to_be_bytes()[..], &1u32.to_be_bytes(), &[depth, colour, 0, 0, 0]].concat());
    for (kind, data) in chunks {
        chunk(&mut out, kind, data);
    }
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    z.write_all(&[0]).unwrap();
    z.write_all(row).unwrap();
    chunk(&mut out, b"IDAT", &z.finish().unwrap());
    chunk(&mut out, b"IEND", &[]);
    out
}

fn read(bytes: &[u8], options: &ImportOptions) -> Vec<[u8; 4]> {
    decode_rgba_as(bytes, &ReadAs::imported(options)).unwrap().pixels().map(|p| p.0).collect()
}

/// Every fixture holds an opaque, a clear and a half-clear pixel of one colour, in that order
/// (the colour-key ones no half-clear one), and names a background.
fn fixtures() -> Vec<(&'static str, Vec<u8>, [u8; 3])> {
    let red = |deep: bool| if deep { [255u8, 255, 0, 0, 0, 0] } else { [0u8, 255, 0, 0, 0, 0] };
    let deep = |row: &[u8]| row.iter().flat_map(|v| [*v, *v]).collect::<Vec<u8>>();
    let rgba = [200u8, 90, 30, 255, 200, 90, 30, 0, 200, 90, 30, 128];
    let grey = [100u8, 255, 100, 0, 100, 128];
    vec![
        ("RGBA 8", png(3, 6, 8, &[(b"bKGD", &red(false))], &rgba), [255, 0, 0]),
        ("RGBA 16", png(3, 6, 16, &[(b"bKGD", &red(true))], &deep(&rgba)), [255, 0, 0]),
        ("grey 8", png(3, 4, 8, &[(b"bKGD", &[0, 0])], &grey), [0; 3]),
        ("grey 16", png(3, 4, 16, &[(b"bKGD", &[0, 0])], &deep(&grey)), [0; 3]),
        (
            "palette",
            png(3, 3, 8, &[(b"PLTE", &[200, 90, 30, 200, 90, 30, 200, 90, 30, 0, 0, 255]), (b"tRNS", &[255, 0, 128]), (b"bKGD", &[3])], &[0, 1, 2]),
            [0, 0, 255],
        ),
    ]
}

#[test]
fn options_change_transparency_background_and_gamma() {
    let with = |change: &dyn Fn(&mut ImportOptions)| {
        let mut options = ImportOptions::STORED;
        change(&mut options);
        options
    };
    for (name, bytes, file_background) in fixtures() {
        let stored = read(&bytes, &ImportOptions::STORED);
        assert_eq!(stored.iter().map(|p| p[3]).collect::<Vec<_>>(), [255, 0, 128], "{name}");
        let colour = |p: &[u8; 4]| [p[0], p[1], p[2]];

        let opaque = read(&bytes, &with(&|o| o.png_transparency = false));
        for (o, s) in opaque.iter().zip(&stored) {
            assert_eq!((colour(o), o[3]), (colour(s), 255), "{name}: the colours stored show");
        }

        for (kind, background) in [(PngBackground::White, [255; 3]), (PngBackground::File, file_background)] {
            let on = read(&bytes, &with(&|o| o.png_background = kind));
            assert!(on.iter().all(|p| p[3] == 255), "{name}: opaque on {kind:?}");
            assert_eq!(colour(&on[0]), colour(&stored[0]), "{name}: an opaque pixel stays, on {kind:?}");
            assert_eq!(colour(&on[1]), background, "{name}: a clear pixel shows {kind:?}");
            for c in 0..3 {
                let (lo, hi) = (stored[2][c].min(background[c]), stored[2][c].max(background[c]));
                assert!(lo < on[2][c] && on[2][c] < hi, "{name}: half of each on {kind:?}, channel {c}: {} in {lo}..{hi}", on[2][c]);
            }
        }

        assert_eq!(read(&bytes, &with(&|o| o.png_gamma = Some(2.2))), stored, "{name}: 2.2 changes nothing");
        let bright = read(&bytes, &with(&|o| o.png_gamma = Some(1.0)));
        for (b, s) in bright.iter().zip(&stored) {
            assert!((0..3).all(|c| b[c] > s[c]) && b[3] == s[3], "{name}: 1.0 is brighter and keeps the alpha: {b:?}, {s:?}");
        }

        // An export writes a file that shows the same pixels, and takes a swatch as the canvas does.
        for options in [with(&|o| o.png_background = PngBackground::White), with(&|o| o.png_gamma = Some(1.0))] {
            let written = PngRead::of(&options).unwrap().reencoded(&bytes).unwrap();
            assert_eq!(read(&written, &ImportOptions::STORED), read(&bytes, &options), "{name}: as written");
            assert_eq!(tone(&written), tone_as(&bytes, &ReadAs::imported(&options)), "{name}");
        }
    }
}

/// Options a file gives nothing to change leave its bytes alone, so an export passes them on.
#[test]
fn options_that_change_nothing_keep_the_file() {
    let white = PngRead::of(&ImportOptions { png_background: PngBackground::White, ..ImportOptions::STORED }).unwrap();
    let file = PngRead::of(&ImportOptions { png_background: PngBackground::File, ..ImportOptions::STORED }).unwrap();
    let bright = PngRead::of(&ImportOptions { png_gamma: Some(1.0), ..ImportOptions::STORED }).unwrap();
    let opaque = png(1, 2, 8, &[], &[9, 90, 200]);
    assert!(!white.changes(&opaque) && bright.changes(&opaque));
    let no_background = png(1, 6, 8, &[], &[9, 90, 200, 0]);
    assert!(!file.changes(&no_background) && white.changes(&no_background));
    let mut jpeg = Vec::new();
    image::RgbImage::from_pixel(8, 8, image::Rgb([9, 90, 200])).write_to(&mut std::io::Cursor::new(&mut jpeg), image::ImageFormat::Jpeg).unwrap();
    assert!(!white.changes(&jpeg) && !bright.changes(&jpeg), "only a PNG has these options");
    let brighter = ImportOptions { png_gamma: Some(1.0), ..ImportOptions::STORED };
    assert_eq!(read(&jpeg, &brighter), read(&jpeg, &ImportOptions::STORED));

    // A bitmap's white is see-through until its options make the picture opaque.
    let bitmap = png(8, 0, 1, &[], &[0b1010_1010]);
    assert!(is_bitmap(&bitmap) && !bright.changes(&bitmap));
    let on_white = ImportOptions { png_background: PngBackground::White, ..ImportOptions::STORED };
    assert_eq!(tone_as(&bitmap, &ReadAs::imported(&on_white)), Some(Tone::Gray));
    assert_eq!(tone(&white.reencoded(&bitmap).unwrap()), Some(Tone::Gray));
}
