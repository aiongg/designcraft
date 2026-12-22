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

/// A JPEG with an XMP packet holding `body` after its start marker.
fn jpeg_with_xmp(body: &str) -> Vec<u8> {
    let packet = format!(
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/">{body}</rdf:Description></rdf:RDF></x:xmpmeta>"#
    );
    let mut segment = b"http://ns.adobe.com/xap/1.0/\0".to_vec();
    segment.extend(packet.as_bytes());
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

    assert!(file_metadata(&encoded(Format::Png, ChannelLayout::Rgb, None)).is_empty());
    let long = value(&jpeg_with_xmp(&title(&"a".repeat(20_000))), "Description", "Title").unwrap();
    assert!(long.len() < 2_000, "{} bytes", long.len());
}
