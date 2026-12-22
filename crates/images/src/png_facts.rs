//! What a PNG says about its own transparency, background and gamma, for the import options.
//! Only the chunks ahead of the image data are read; no pixel is decoded.

/// The bytes every PNG starts with.
const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
/// Chunks read ahead of the image data; a file with more is read no further.
const MAX_CHUNKS: usize = 4096;

/// The facts of a PNG file its import options depend on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PngFacts {
    /// It has an alpha channel, a palette with see-through entries or a colour that stands for
    /// transparent.
    pub transparency: bool,
    /// The background colour it names (`bKGD`), in the file's own colour values.
    pub background: Option<[u8; 3]>,
    /// Its encoding gamma (`gAMA`), as stored: 0.45455 for a picture made for a 2.2 display.
    pub gamma: Option<f64>,
    /// It says what its colours mean (`sRGB`, `iCCP` or `cICP`), which overrules its gamma.
    pub colour_managed: bool,
}

/// Whether `bytes` start as a PNG does.
pub(crate) fn is_png(bytes: &[u8]) -> bool {
    bytes.starts_with(SIGNATURE)
}

/// The facts of the PNG `bytes`; `None` when they are no PNG. A chunk that is damaged, or whose
/// length passes the end of the file, counts as absent.
pub fn png_facts(bytes: &[u8]) -> Option<PngFacts> {
    let mut chunks = Chunks { rest: bytes.strip_prefix(SIGNATURE)? }.take(MAX_CHUNKS);
    let header = match chunks.next()? {
        (b"IHDR", h) if h.len() == 13 => h,
        _ => return None,
    };
    let (depth, colour) = (*header.get(8)?, *header.get(9)?);
    let mut facts = PngFacts { transparency: matches!(colour, 4 | 6), background: None, gamma: None, colour_managed: false };
    let (mut palette, mut background): (&[u8], &[u8]) = (&[], &[]);
    for (kind, data) in chunks {
        match kind {
            b"IDAT" | b"IEND" => break,
            b"PLTE" if data.len() % 3 == 0 && data.len() <= 768 => palette = data,
            b"tRNS" => {
                facts.transparency |= match colour {
                    0 => data.len() == 2,
                    2 => data.len() == 6,
                    // An alpha for each palette entry, the first ones only when the rest are opaque.
                    3 => data.len() <= 256 && data.iter().any(|a| *a < 255),
                    _ => false,
                }
            }
            b"bKGD" => background = data,
            b"gAMA" => {
                if let Ok(gamma) = <[u8; 4]>::try_from(data).map(u32::from_be_bytes)
                    && (1..=i32::MAX as u32).contains(&gamma)
                {
                    facts.gamma = Some(f64::from(gamma) / 100_000.0);
                }
            }
            b"sRGB" => facts.colour_managed |= matches!(data, [0..=3]),
            b"cICP" => facts.colour_managed |= data.len() == 4,
            b"iCCP" => facts.colour_managed |= names_profile(data),
            _ => {}
        }
    }
    facts.background = background_colour(colour, depth, background, palette);
    Some(facts)
}

/// An `iCCP` chunk: a name of 1 to 79 bytes, a zero, the compression method (0) and the profile.
fn names_profile(data: &[u8]) -> bool {
    let name = data.iter().take(80).position(|b| *b == 0).unwrap_or(0);
    name > 0 && matches!(data.get(name..), Some([0, 0, _, ..]))
}

/// The colour a `bKGD` chunk holding `data` names in a picture of colour type `colour` and
/// `depth` bits a sample.
fn background_colour(colour: u8, depth: u8, data: &[u8], palette: &[u8]) -> Option<[u8; 3]> {
    // Two bytes a sample at every depth; below 16 bits only the sample's own low bits count.
    let sample = |hi: u8, lo: u8| -> Option<u8> {
        let max = match depth {
            1 | 2 | 4 | 8 | 16 => u32::MAX >> (32 - u32::from(depth)),
            _ => return None,
        };
        let v = u32::from(u16::from_be_bytes([hi, lo])) & max;
        u8::try_from((v * 255 + max / 2) / max).ok()
    };
    match (colour, data) {
        (0 | 4, &[hi, lo]) => sample(hi, lo).map(|v| [v; 3]),
        (2 | 6, &[r1, r0, g1, g0, b1, b0]) => Some([sample(r1, r0)?, sample(g1, g0)?, sample(b1, b0)?]),
        (3, &[index]) => palette.as_chunks::<3>().0.get(usize::from(index)).copied(),
        _ => None,
    }
}

/// The chunks of a PNG after its signature: each one's type and data. Ends at the first chunk
/// that isn't whole.
struct Chunks<'a> {
    rest: &'a [u8],
}

impl<'a> Iterator for Chunks<'a> {
    type Item = (&'a [u8; 4], &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let (length, rest) = self.rest.split_first_chunk::<4>()?;
        let (kind, rest) = rest.split_first_chunk::<4>()?;
        let (data, rest) = rest.split_at_checked(usize::try_from(u32::from_be_bytes(*length)).ok()?)?;
        // The checksum isn't checked: at worst a control is offered for a damaged file.
        self.rest = rest.get(4..)?;
        Some((kind, data))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        [&(data.len() as u32).to_be_bytes()[..], kind, data, &[0; 4]].concat()
    }

    /// A PNG of `colour` type and `depth` with `chunks` before its image data.
    fn png(colour: u8, depth: u8, chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let mut out = [SIGNATURE, &chunk(b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, depth, colour, 0, 0, 0])].concat();
        for (kind, data) in chunks {
            out.extend(chunk(kind, data));
        }
        out.extend(chunk(b"IDAT", &[0]));
        out
    }

    fn facts(colour: u8, depth: u8, chunks: &[(&[u8; 4], &[u8])]) -> PngFacts {
        png_facts(&png(colour, depth, chunks)).unwrap()
    }

    #[test]
    fn chunks_say_what_the_options_need() {
        let cases: [(u8, bool, &[u8], &[u8]); 5] = [
            (0, false, &[0, 1], &[1]),
            (2, false, &[0, 1, 0, 1, 0, 1], &[0, 1]),
            (3, false, &[255, 0], &[255, 255]),
            (4, true, &[0, 1], &[]),
            (6, true, &[0, 1, 0, 1, 0, 1], &[]),
        ];
        for (colour, own, trns, bad) in cases {
            assert_eq!(facts(colour, 8, &[]).transparency, own, "colour type {colour}");
            assert!(facts(colour, 8, &[(b"tRNS", trns)]).transparency, "colour type {colour}");
            assert_eq!(facts(colour, 8, &[(b"tRNS", bad)]).transparency, own, "colour type {colour}, an unusable tRNS");
        }

        let ground = |colour, depth, data: &[u8]| facts(colour, depth, &[(b"PLTE", &[1, 2, 3, 40, 50, 60]), (b"bKGD", data)]).background;
        assert_eq!(ground(0, 8, &[0, 9]), Some([9; 3]));
        assert_eq!(ground(0, 1, &[0, 1]), Some([255; 3]), "1 bit: white");
        assert_eq!(ground(4, 16, &[255, 255]), Some([255; 3]));
        assert_eq!(ground(2, 8, &[0, 9, 0, 8, 0, 7]), Some([9, 8, 7]));
        assert_eq!(ground(6, 16, &[255, 255, 0, 0, 0, 0]), Some([255, 0, 0]));
        assert_eq!(ground(3, 8, &[1]), Some([40, 50, 60]));
        let unusable: [(u8, &[u8]); 5] = [(3, &[2]), (3, &[]), (2, &[0, 1]), (0, &[1, 2, 3]), (6, &[0; 7])];
        for (colour, data) in unusable {
            assert_eq!(ground(colour, 8, data), None, "colour type {colour}, bKGD {data:?}");
        }

        let gamma = |data: &[u8]| facts(2, 8, &[(b"gAMA", data)]).gamma;
        assert!(gamma(&45_455u32.to_be_bytes()).is_some_and(|g| (g - 0.45455).abs() < 1e-9));
        assert_eq!([gamma(&[0; 4]), gamma(&[0; 3]), gamma(&[255; 4])], [None; 3]);

        let managed = |kind, data: &[u8]| facts(2, 8, &[(kind, data)]).colour_managed;
        assert!(managed(b"sRGB", &[0]) && managed(b"cICP", &[1, 13, 0, 1]) && managed(b"iCCP", b"name\0\0data"));
        assert!(!managed(b"sRGB", &[]) && !managed(b"cICP", &[1]) && !managed(b"iCCP", b"\0\0data") && !managed(b"iCCP", b"no end"));
    }

    /// A damaged file is read up to the damage, and what comes after the image data isn't read.
    #[test]
    fn hostile_files_end_the_reading() {
        assert_eq!(png_facts(b""), None);
        assert_eq!(png_facts(b"\xff\xd8\xff\xe0 not a PNG"), None);
        let whole = png(3, 8, &[(b"gAMA", &45_455u32.to_be_bytes()), (b"PLTE", &[1, 2, 3]), (b"tRNS", &[0]), (b"bKGD", &[0])]);
        for cut in 0..whole.len() {
            // Every prefix is answered.
            let _ = png_facts(&whole[..cut]);
        }
        // A length past the end of the file, on the chunk after gAMA.
        let mut long = png(3, 8, &[(b"gAMA", &45_455u32.to_be_bytes()), (b"tRNS", &[0])]);
        let at = long.windows(4).position(|w| w == b"tRNS").unwrap() - 4;
        long[at..at + 4].copy_from_slice(&[255; 4]);
        let read = png_facts(&long).unwrap();
        assert!(read.gamma.is_some() && !read.transparency);

        let mut late = png(2, 8, &[]);
        late.extend(chunk(b"tRNS", &[0; 6]));
        assert!(!png_facts(&late).unwrap().transparency, "a chunk after the image data");

        let mut many = [SIGNATURE, &chunk(b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0])].concat();
        many.extend(chunk(b"teXt", &[]).repeat(1_000_000));
        many.extend(chunk(b"tRNS", &[0; 6]));
        assert!(!png_facts(&many).unwrap().transparency, "reading stops long before a million chunks");
    }
}
