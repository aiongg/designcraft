use craft_image_codecs::{ChannelLayout, EncodeOptions, Image};

use super::*;
use crate::colour::Builtin;

fn encoded(format: Format, layout: ChannelLayout, icc: Option<Vec<u8>>) -> Vec<u8> {
    let mut image = Image::from_u8(4, 2, layout, vec![90; 4 * 2 * layout.channels()]).unwrap();
    image.icc = icc;
    craft_image_codecs::encode(&image, format, &EncodeOptions::default()).unwrap()
}

/// A Photoshop document's head in colour mode `mode` with the image resources `resources`, and no
/// pixels.
fn psd(mode: u16, resources: &[(u16, &[u8])]) -> Vec<u8> {
    let mut b = b"8BPS\0\x01\0\0\0\0\0\0".to_vec();
    b.extend(4u16.to_be_bytes());
    b.extend([1u32, 1].iter().flat_map(|side| side.to_be_bytes()));
    b.extend([8, mode].iter().flat_map(|v: &u16| v.to_be_bytes()));
    b.extend(0u32.to_be_bytes());
    let mut section = Vec::new();
    for (id, data) in resources {
        section.extend(b"8BIM");
        section.extend(id.to_be_bytes());
        section.extend([0, 0]);
        section.extend((data.len() as u32).to_be_bytes());
        section.extend(*data);
        section.resize(section.len().next_multiple_of(2), 0);
    }
    b.extend((section.len() as u32).to_be_bytes());
    b.extend(section);
    b
}

fn xmp_packet(body: &str) -> String {
    format!(
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/">{body}</rdf:Description></rdf:RDF></x:xmpmeta>"#
    )
}

/// A little-endian TIFF directory of a 1 × 1 image without pixels and `tags`: number, type, and
/// data, in ascending order. The count is the data's length in elements of the type.
fn tiff_with(tags: &[(u16, u16, &[u8])]) -> Vec<u8> {
    let long = |v: u32| v.to_le_bytes();
    let size: [(u16, u16, [u8; 4]); 2] = [(256, 4, long(1)), (257, 4, long(1))];
    let mut all: Vec<(u16, u16, &[u8])> = size.iter().map(|(tag, ty, v)| (*tag, *ty, v.as_slice())).collect();
    all.extend_from_slice(tags);
    let mut head = b"II*\0\x08\0\0\0".to_vec();
    head.extend((all.len() as u16).to_le_bytes());
    let mut data = Vec::new();
    let data_at = head.len() + all.len() * 12 + 4;
    for (tag, ty, bytes) in all {
        head.extend(tag.to_le_bytes());
        head.extend(ty.to_le_bytes());
        head.extend(long(bytes.len() as u32 / if ty == 4 { 4 } else { 1 }));
        if bytes.len() <= 4 {
            head.extend(bytes);
            head.resize(head.len() + 4 - bytes.len(), 0);
        } else {
            head.extend(long((data_at + data.len()) as u32));
            data.extend(bytes);
            data.resize(data.len().next_multiple_of(2), 0);
        }
    }
    head.extend(long(0));
    head.extend(data);
    head
}

/// A JPEG with an XMP packet holding `body` after its start marker.
fn jpeg_with_xmp(body: &str) -> Vec<u8> {
    let mut segment = b"http://ns.adobe.com/xap/1.0/\0".to_vec();
    segment.extend(xmp_packet(body).as_bytes());
    let plain = encoded(Format::Jpeg, ChannelLayout::Rgb, None);
    let mut out = plain[..2].to_vec();
    out.extend([0xFF, 0xE1]);
    out.extend((segment.len() as u16 + 2).to_be_bytes());
    out.extend(segment);
    out.extend(&plain[2..]);
    out
}

/// The space is the one the file stores, whatever its pixels decode to, and the profile is
/// described also where it doesn't suit them. Cut anywhere, a file gives an answer or none.
#[test]
fn the_stored_space_and_profile_are_read_from_each_format() {
    let icc = Builtin::AdobeRgbCompat.profile().to_bytes().to_vec();
    let described = crate::colour::profile_name(&icc);
    assert!(described.is_some());
    let cases = [
        (encoded(Format::Png, ChannelLayout::Rgb, Some(icc.clone())), Some("RGB"), described.clone()),
        (encoded(Format::Png, ChannelLayout::Gray, None), Some("Gray"), None),
        (encoded(Format::Jpeg, ChannelLayout::Rgb, Some(icc.clone())), Some("RGB"), described.clone()),
        (encoded(Format::Tiff, ChannelLayout::Rgb, Some(icc.clone())), Some("RGB"), described.clone()),
        (encoded(Format::Tiff, ChannelLayout::Cmyk, None), Some("CMYK"), None),
        (encoded(Format::Gif, ChannelLayout::Rgb, None), Some("Indexed"), None),
        (psd(4, &[(1039, &icc)]), Some("CMYK"), described),
        (psd(8, &[]), Some("Gray"), None),
        (psd(9, &[]), Some("Lab"), None),
        (psd(7, &[]), None, None),
        (b"%PDF-1.4\n%%EOF".to_vec(), None, None),
        (br#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>"#.to_vec(), None, None),
        (b"%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 4 2\n%%EOF\n".to_vec(), None, None),
        (Vec::new(), None, None),
    ];
    for (bytes, space, profile) in &cases {
        let start = String::from_utf8_lossy(&bytes[..bytes.len().min(16)]).into_owned();
        assert_eq!(stored_colour_space(bytes), *space, "{start:?}");
        assert_eq!(embedded_profile_description(bytes), *profile, "{start:?}");
        for end in 0..bytes.len().min(700) {
            let cut = &bytes[..end];
            let _ = (stored_colour_space(cut), embedded_profile_description(cut), file_metadata(cut));
        }
    }
}

/// Metadata comes as titled rows from a JPEG's segments and a Photoshop document's resources. A
/// file without any gives no group, and one endless value is cut.
#[test]
fn metadata_is_grouped_from_every_block() {
    let title = |t: &str| format!(r#"<dc:title><rdf:Alt><rdf:li xml:lang="x-default">{t}</rdf:li></rdf:Alt></dc:title>"#);
    let value = |bytes: &[u8], group: &str, field: &str| {
        let groups = file_metadata(bytes);
        let rows = groups.iter().find(|g| g.title == group).map(|g| g.rows.clone()).unwrap_or_default();
        rows.into_iter().find(|(name, _)| name == field).map(|(_, value)| value)
    };
    let jpeg = jpeg_with_xmp(&title("Harbour"));
    assert_eq!(value(&jpeg, "Description", "Title").as_deref(), Some("Harbour"));
    assert_eq!(value(&jpeg, "XMP", "dc:title").as_deref(), Some("Harbour"));

    let exif = craft_metadata::write_exif(&craft_metadata::Metadata { make: Some("Maker".into()), ..Default::default() });
    assert_eq!(value(&psd(3, &[(1058, &exif)]), "TIFF", "Make").as_deref(), Some("Maker"));

    // A TIFF's own tags, its XMP, and IPTC records written as longs.
    let tiff =
        tiff_with(&[(271, 2, b"Maker\0"), (700, 1, xmp_packet(&title("Harbour")).as_bytes()), (33723, 4, b"\x1c\x02\x78\0\x07A quay.\0\0\0\0")]);
    assert_eq!(value(&tiff, "TIFF", "Make").as_deref(), Some("Maker"));
    assert_eq!(value(&tiff, "Description", "Title").as_deref(), Some("Harbour"));
    assert_eq!(value(&tiff, "Description", "Description").as_deref(), Some("A quay."));
    // The layers of a layered TIFF are one tag's value, which reading the tags would copy: past
    // the limit only the blocks are read. Pixels are no tag's value, however many there are.
    let xmp = xmp_packet(&title("Harbour"));
    let blocks: [(u16, u16, &[u8]); 2] = [(271, 2, b"Maker\0"), (700, 1, xmp.as_bytes())];
    let flat = [tiff_with(&blocks), vec![0; MAX_BLOCK_BYTES]].concat();
    let layers = vec![0; MAX_BLOCK_BYTES];
    let layered = tiff_with(&[blocks[0], blocks[1], (37724, 7, layers.as_slice())]);
    assert_eq!((value(&flat, "TIFF", "Make").as_deref(), value(&layered, "TIFF", "Make")), (Some("Maker"), None));
    for tiff in [&flat, &layered] {
        assert_eq!(value(tiff, "Description", "Title").as_deref(), Some("Harbour"));
    }
    // One tag that claims more than a packet ever holds isn't copied.
    let huge = " ".repeat(MAX_BLOCK_BYTES) + &xmp_packet(&title("Harbour"));
    assert_eq!(value(&tiff_with(&[(700, 1, huge.as_bytes())]), "Description", "Title"), None);

    assert!(file_metadata(&encoded(Format::Png, ChannelLayout::Rgb, None)).is_empty());
    let long = value(&jpeg_with_xmp(&title(&"a".repeat(20_000))), "Description", "Title").unwrap();
    assert!(long.len() < 2_000, "{} bytes", long.len());
}

/// Everything read from `bytes`, with the promised limits checked.
fn read_within_limits(bytes: &[u8], what: &str) -> Vec<MetadataGroup> {
    let _ = (stored_colour_space(bytes), embedded_profile_description(bytes));
    let groups = file_metadata(bytes);
    let rows: usize = groups.iter().map(|g| g.rows.len()).sum();
    assert!(rows <= MAX_ROWS, "{what}: {rows} rows");
    for (field, value) in groups.iter().flat_map(|g| &g.rows) {
        // The cut value ends in one more character, the ellipsis.
        assert!(!value.is_empty() && value.chars().count() <= MAX_VALUE_CHARS + 1, "{what}: {field} has {} characters", value.chars().count());
    }
    groups
}

fn value(groups: &[MetadataGroup], group: &str, field: &str) -> Option<String> {
    let group = groups.iter().find(|g| g.title == group)?;
    group.rows.iter().find(|(name, _)| name == field).map(|(_, value)| value.clone())
}

fn title(text: &str) -> String {
    format!(r#"<dc:title><rdf:Alt><rdf:li xml:lang="x-default">{text}</rdf:li></rdf:Alt></dc:title>"#)
}

/// An IPTC record of the application section.
fn iptc(dataset: u8, text: &str) -> Vec<u8> {
    let mut out = vec![0x1c, 2, dataset];
    out.extend((text.len() as u16).to_be_bytes());
    out.extend(text.as_bytes());
    out
}

/// Every length and offset of a file overwritten in turn, and the file cut at every byte.
#[test]
fn every_damaged_length_field_is_survived_within_the_limits() {
    let exif = craft_metadata::write_exif(&craft_metadata::Metadata { make: Some("Maker".into()), ..Default::default() });
    let xmp = xmp_packet(&title("Harbour"));
    let records = iptc(5, "Quay");
    let files = [
        ("jpeg", jpeg_with_xmp(&title("Harbour"))),
        ("psd", psd(3, &[(1058, &exif), (1060, xmp.as_bytes()), (1028, &records)])),
        ("tiff", tiff_with(&[(271, 2, b"Maker\0"), (700, 1, xmp.as_bytes()), (33723, 7, &records)])),
    ];
    for (name, file) in &files {
        assert!(!read_within_limits(file, name).is_empty(), "{name}: the whole file has metadata");
        for at in 0..file.len().min(400) {
            let _ = read_within_limits(&file[..at], name);
            for damage in [[0u8; 4], [0xFF; 4], [0x7F, 0xFF, 0xFF, 0xFF], [1, 0, 0, 0]] {
                let mut broken = file.clone();
                for (byte, new) in broken.iter_mut().skip(at).zip(damage) {
                    *byte = new;
                }
                let _ = read_within_limits(&broken, name);
            }
        }
    }
}

/// A small EXIF block whose tags all claim the same bytes would copy hundreds of megabytes; an XMP packet of thousands
/// of properties would fill the dialog.
#[test]
fn overlapping_tags_and_thousands_of_properties_stay_within_the_limits() {
    const TAGS: u16 = 3000;
    const CLAIMED: u32 = 200_000;
    let mut exif = b"II*\0\x08\0\0\0".to_vec();
    exif.extend(TAGS.to_le_bytes());
    let data_at = 8 + 2 + u32::from(TAGS) * 12 + 4;
    for tag in 0..TAGS {
        exif.extend((40_000 + tag).to_le_bytes());
        exif.extend(2u16.to_le_bytes());
        exif.extend(CLAIMED.to_le_bytes());
        exif.extend(data_at.to_le_bytes());
    }
    exif.extend(0u32.to_le_bytes());
    exif.extend(vec![b'a'; CLAIMED as usize]);
    let _ = read_within_limits(&psd(3, &[(1058, &exif)]), "overlapping tags");

    let many: String = (0..5000).map(|n| format!("<dc:p{n}>v{n}</dc:p{n}>")).collect();
    let packet = xmp_packet(&(title("Harbour") + &many));
    let groups = read_within_limits(&psd(3, &[(1060, packet.as_bytes())]), "properties");
    assert_eq!(groups.iter().map(|g| g.rows.len()).sum::<usize>(), MAX_ROWS);
    assert_eq!(value(&groups, "Description", "Title").as_deref(), Some("Harbour"), "what describes the picture comes first");
}

/// EXIF, then IPTC where EXIF says nothing, then XMP over both for what a person edits.
#[test]
fn exif_iptc_and_xmp_are_merged_in_their_order() {
    let exif = craft_metadata::write_exif(&craft_metadata::Metadata { artist: Some("From EXIF".into()), ..Default::default() });
    let records = [iptc(80, "From IPTC"), iptc(5, "IPTC title")].concat();
    let groups = file_metadata(&psd(3, &[(1058, &exif), (1028, &records)]));
    assert_eq!(value(&groups, "Description", "Creator").as_deref(), Some("From EXIF"));
    assert_eq!(value(&groups, "Description", "Title").as_deref(), Some("IPTC title"));
    let packet = xmp_packet(&title("XMP title"));
    let groups = file_metadata(&psd(3, &[(1058, &exif), (1028, &records), (1060, packet.as_bytes())]));
    assert_eq!(value(&groups, "Description", "Title").as_deref(), Some("XMP title"));
}
