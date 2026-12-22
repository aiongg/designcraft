//! The last pass over an exported PDF, read back through craft-pdf's object layer.
use std::sync::Arc;

use craft_pdf::cos::{self, Auth, CosError, Dict, ImageBudget, Object, SaveOptions, Stream};
use designcraft_compose::Cache;
use designcraft_doc::{Asset, AssetId, Content, Document, Graphic, ImageColor, ImageProfile, Item, ItemId, Shape, SpreadRef, build::NewDocument};
use designcraft_geom::{Affine, Rect, shapes};
use designcraft_pdf::{
    Changes, Compatibility, Downsample, Finish, MonoCodec, PdfError, PdfOptions, Printing, Protection, SecuritySettings, Thumbnail,
    export_pdf_with_report, finish,
};

fn document(pages: usize) -> Document {
    Document::new(&NewDocument { pages, facing_pages: false, ..Default::default() })
}

fn export(d: &Document) -> Vec<u8> {
    export_pdf_with_report(d, &Cache::new(), &PdfOptions { created: Some(0), ..Default::default() }).unwrap().bytes
}

/// Places `picture` as a PNG, 100 pt wide, on page `page`.
fn place(d: &mut Document, page: usize, picture: impl Into<image::DynamicImage>) {
    let picture = picture.into();
    let mut png = Vec::new();
    picture.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    place_file(d, page, png, (picture.width(), picture.height()), None);
}

/// Places the picture file `data` of `pixels` 100 pt wide on page `page`.
fn place_file(d: &mut Document, page: usize, data: Vec<u8>, pixels: (u32, u32), color: Option<ImageColor>) {
    let asset = AssetId(d.alloc());
    d.assets.insert(
        asset,
        Arc::new(Asset {
            id: asset,
            name: "picture".into(),
            data: designcraft_doc::AssetData::embedded(data),
            pixels: Some(pixels),
            ..Default::default()
        }),
    );
    let id = ItemId(d.alloc());
    let mut item = Item::new(id, d.default_layer(), Shape::Rectangle, shapes::rectangle(Rect::new(36.0, 36.0, 136.0, 136.0)));
    item.content = Content::Graphic(Graphic {
        layer_options: None,
        asset,
        size: (100.0, 100.0),
        xf: Affine::translate((36.0, 36.0)),
        clip: None,
        auto_fit: Default::default(),
        fit_align: 4,
        crop: [0.0; 4],
        wrap: Default::default(),
        fill: Default::default(),
        transparency: Default::default(),
        color,
    });
    d.insert_item(SpreadRef::Doc(page), item, None).unwrap();
}

/// Black and white, with no symmetry and rows that don't end on a byte.
fn black_and_white(width: u32, height: u32) -> image::GrayImage {
    image::GrayImage::from_fn(width, height, |x, y| image::Luma([if (x * x + 3 * y) % 7 < 3 { 0 } else { 255 }]))
}

/// `picture`, black and white, as a TIFF of 1 bit a pixel.
fn one_bit(picture: &image::GrayImage) -> Vec<u8> {
    let (width, height) = picture.dimensions();
    let row = |row: &[u8]| row.chunks(8).map(|px| px.iter().enumerate().fold(0, |byte, (i, v)| byte | ((v >> 7) << (7 - i)))).collect::<Vec<u8>>();
    let data: Vec<u8> = picture.as_raw().chunks(width as usize).flat_map(row).collect();
    // Size, 1 bit, no compression, 0 is black, the strip right after the directory.
    let tags =
        [(256, width), (257, height), (258, 1), (259, 1), (262, 1), (273, 8 + 2 + 9 * 12 + 4), (277, 1), (278, height), (279, data.len() as u32)];
    let mut tiff = b"II*\0\x08\0\0\0".to_vec();
    tiff.extend((tags.len() as u16).to_le_bytes());
    for (tag, value) in tags {
        tiff.extend((tag as u16).to_le_bytes());
        tiff.extend([4, 0, 1, 0, 0, 0]);
        tiff.extend(u32::to_le_bytes(value));
    }
    tiff.extend([0; 4]);
    tiff.extend(data);
    tiff
}

fn open(pdf: &[u8], password: Option<&str>) -> Result<cos::Document, CosError> {
    cos::Document::open_with_password(Arc::new(pdf.to_vec()), password)
}

/// The page dictionaries in page-tree order.
fn pages(pdf: &cos::Document) -> Vec<Dict> {
    fn walk(pdf: &cos::Document, node: &Object, out: &mut Vec<Dict>) {
        let node = pdf.dict(node).unwrap();
        match node.get(b"Kids") {
            Some(kids) => pdf.resolve(kids).as_array().unwrap().iter().for_each(|kid| walk(pdf, kid, out)),
            None => out.push(node),
        }
    }
    let catalog = pdf.get(pdf.root().unwrap());
    let mut out = Vec::new();
    walk(pdf, catalog.as_dict().unwrap().get(b"Pages").unwrap(), &mut out);
    out
}

fn stream(pdf: &cos::Document, o: &Object) -> Stream {
    let Object::Stream(s) = (*pdf.resolve(o)).clone() else { panic!("not a stream: {o:?}") };
    s
}

/// Each page's content streams, decoded.
fn contents(pdf: &cos::Document) -> Vec<Vec<u8>> {
    let page = |page: &Dict| match &*pdf.resolve(page.get(b"Contents").unwrap()) {
        Object::Array(parts) => parts.iter().flat_map(|s| stream(pdf, s).decoded().unwrap()).collect(),
        s => stream(pdf, s).decoded().unwrap(),
    };
    pages(pdf).iter().map(page).collect()
}

/// The pixels of each page's thumbnail.
fn thumbnails(pdf: &cos::Document) -> Vec<Option<Vec<u8>>> {
    pages(pdf).iter().map(|p| p.get(b"Thumb").map(|t| stream(pdf, t).decoded().unwrap())).collect()
}

/// `n` thumbnails of different sizes and colours.
fn some_thumbnails(n: u8) -> Vec<Option<Thumbnail>> {
    let one = |i: u8| {
        let (width, height) = (3 + u32::from(i), 5);
        Some(Thumbnail { width, height, rgb: [i * 40, 200, 255 - i].repeat((width * height) as usize) })
    };
    (0..n).map(one).collect()
}

fn protection(compatibility: Compatibility, security: SecuritySettings) -> Option<Protection> {
    Some(Protection { security, compatibility, seed: [7; 32] })
}

fn passwords(open: &str, permissions: &str) -> SecuritySettings {
    SecuritySettings { open_password: open.into(), permissions_password: permissions.into(), ..Default::default() }
}

fn contains(pdf: &[u8], text: &[u8]) -> bool {
    pdf.windows(text.len()).any(|w| w == text)
}

#[test]
fn thumbnails_fast_web_view_and_encryption_go_into_one_file() {
    let mut d = document(3);
    (0..3).for_each(|page| place(&mut d, page, black_and_white(9 + page as u32, 5)));
    let plain = export(&d);
    let options = Finish {
        thumbnails: some_thumbnails(3),
        fast_web_view: true,
        protection: protection(Compatibility::Pdf17, passwords("reader", "editor")),
        ..Default::default()
    };
    let done = finish(plain.clone(), &options).unwrap();
    assert_eq!(done.warnings, Vec::<String>::new());

    let first = done.bytes.windows(6).position(|w| w == b"endobj").unwrap();
    assert!(contains(&done.bytes[..first], b"/Linearized"), "the first object is the linearization dictionary");
    assert_eq!(open(&done.bytes, None).unwrap_err(), CosError::NeedsPassword);
    assert_eq!(open(&done.bytes, Some("Reader")).unwrap_err(), CosError::WrongPassword);

    let before = open(&plain, None).unwrap();
    for (password, auth) in [("reader", Auth::User), ("editor", Auth::Owner)] {
        let after = open(&done.bytes, Some(password)).unwrap();
        assert_eq!(after.security().unwrap().auth(), auth);
        assert_eq!(after.repair_log(), before.repair_log());
        assert_eq!(contents(&after), contents(&before));
        let expected: Vec<_> = options.thumbnails.iter().map(|t| t.as_ref().map(|t| t.rgb.clone())).collect();
        assert_eq!(thumbnails(&after), expected);
    }
}

#[test]
fn permissions_and_metadata_are_protected_as_asked() {
    let plain = export(&document(1));
    assert!(contains(&plain, b"xmpmeta"));
    for (compatibility, revision) in [(Compatibility::Pdf16, 4), (Compatibility::Pdf17, 6)] {
        for plaintext_metadata in [true, false] {
            let security = SecuritySettings {
                printing: Printing::Low,
                changes: Changes::Forms,
                copy: false,
                screen_reader: true,
                plaintext_metadata,
                ..passwords("", "editor")
            };
            let done = finish(plain.clone(), &Finish { protection: protection(compatibility, security), ..Default::default() }).unwrap();
            assert_eq!(contains(&done.bytes, b"xmpmeta"), plaintext_metadata);
            assert_eq!(done.bytes[..8], plain[..8], "the header version stays");
            let reader = open(&done.bytes, None).unwrap();
            assert_eq!(reader.security().unwrap().dict().r, revision);
            let may = reader.permissions().unwrap();
            assert!(may.print() && may.fill_forms() && may.extract_for_accessibility(), "{may:?}");
            assert!(!may.print_high_quality() && !may.modify() && !may.annotate() && !may.assemble() && !may.copy(), "{may:?}");
            assert!(open(&done.bytes, Some("editor")).unwrap().permissions().unwrap().modify());
        }
        // Without a permissions password, the file still opens for nobody without the open one.
        let done = finish(plain.clone(), &Finish { protection: protection(compatibility, passwords("reader", "")), ..Default::default() }).unwrap();
        assert_eq!(open(&done.bytes, None).unwrap_err(), CosError::NeedsPassword);
        assert!(open(&done.bytes, Some("reader")).unwrap().permissions().unwrap().modify());
    }
}

#[test]
fn passwords_the_file_cannot_keep_apart_are_refused() {
    let plain = export(&document(1));
    let refusal = |compatibility, open: &str, permissions: &str| {
        let options = Finish { protection: protection(compatibility, passwords(open, permissions)), ..Default::default() };
        match finish(plain.clone(), &options) {
            Err(PdfError::Unsupported(message)) => message,
            other => panic!("{open:?} and {permissions:?} at {compatibility:?} gave {other:?}"),
        }
    };
    let same = refusal(Compatibility::Pdf17, "secret", "secret");
    assert_eq!(refusal(Compatibility::Pdf16, "secret", "secret"), same);
    // A no-break space and a space are one character to the file, a soft hyphen none.
    assert_eq!(refusal(Compatibility::Pdf17, "top secret", "top\u{a0}secret"), same);
    let nothing = refusal(Compatibility::Pdf17, "\u{ad}", "secret");
    assert!(nothing != same && !nothing.contains("secret"), "{nothing}");
    assert!(!refusal(Compatibility::Pdf15, "secret", "").contains("secret"));
}

#[test]
fn black_and_white_pictures_keep_their_pixels_in_every_codec() {
    let picture = black_and_white(21, 13);
    let wide = black_and_white(craft_pdf::filters::MAX_G4_COLUMNS + 1, 2);
    let grey = image::GrayImage::from_fn(17, 11, |x, y| image::Luma([(x * 9 + y) as u8]));
    // Black and white throughout, its soft mask as well.
    let masked = image::GrayAlphaImage::from_fn(19, 7, |x, y| image::LumaA([if x % 3 == 0 { 0 } else { 255 }, if y % 2 == 0 { 0 } else { 255 }]));
    let mut d = document(1);
    place(&mut d, 0, picture.clone());
    place(&mut d, 0, wide.clone());
    place(&mut d, 0, grey);
    place(&mut d, 0, masked);
    let plain = export(&d);

    /// The images by size: their dictionary, data and samples at 8 bits.
    fn images(pdf: &[u8]) -> std::collections::BTreeMap<(i64, bool), (Stream, Vec<u8>)> {
        let pdf = open(pdf, None).unwrap();
        let masks: Vec<u32> = pdf.scan_objects().filter_map(|(_, o)| Some(o.as_dict()?.reference(b"SMask")?.num)).collect();
        let mut out = std::collections::BTreeMap::new();
        for (r, o) in pdf.scan_objects() {
            let Object::Stream(s) = &*o else { continue };
            if s.dict.name(b"Subtype") != Some(b"Image".as_slice()) {
                continue;
            }
            let width = s.dict.int(b"Width").unwrap();
            let samples = ImageBudget::new(&pdf).decode(&pdf, s, 1 << 20).unwrap();
            let samples = match s.dict.int(b"BitsPerComponent").unwrap() {
                1 => {
                    let bit = |row: &[u8], x: usize| if row[x / 8] & (0x80 >> (x % 8)) == 0 { 0 } else { 255 };
                    let width = width as usize;
                    samples.chunks(width.div_ceil(8)).flat_map(|row| (0..width).map(move |x| bit(row, x))).collect()
                }
                _ => samples,
            };
            out.insert((width, masks.contains(&r.num)), (s.clone(), samples));
        }
        out
    }
    let before = images(&plain);
    assert_eq!(before.len(), 5, "four pictures and a soft mask");
    let bilevel = [(21, false), (i64::from(wide.width()), false)];
    assert_eq!(before[&bilevel[0]].1, picture.into_raw());
    assert_eq!(before[&bilevel[1]].1, wide.into_raw());

    for (codec, filter, coded) in [
        (MonoCodec::CcittG3, &b"CCITTFaxDecode"[..], &bilevel[..]),
        (MonoCodec::CcittG4, &b"CCITTFaxDecode"[..], &bilevel[..1]),
        (MonoCodec::RunLength, &b"RunLengthDecode"[..], &bilevel[..]),
    ] {
        let done = finish(plain.clone(), &Finish { mono: codec, ..Default::default() }).unwrap();
        assert_eq!(done.warnings.len(), bilevel.len() - coded.len(), "{:?}", done.warnings);
        let after = images(&done.bytes);
        assert_eq!(after.len(), before.len());
        for (key, (image, samples)) in &after {
            let (old, old_samples) = &before[key];
            assert_eq!(samples, old_samples, "{codec:?} {key:?}");
            if coded.contains(key) {
                assert_eq!(image.dict.name(b"Filter"), Some(filter));
                assert_eq!(image.dict.int(b"BitsPerComponent"), Some(1));
            } else {
                assert_eq!(image.raw, old.raw, "{codec:?} {key:?} stays as it was");
            }
        }
    }
    assert!(matches!(finish(plain, &Finish { mono: MonoCodec::None, ..Default::default() }), Err(PdfError::Unsupported(_))));
}

/// A black-and-white scan saved as RGB reaches the codec too, from an export that asks for it.
#[test]
fn a_black_and_white_picture_in_an_rgb_file_is_coded() {
    let mut d = document(1);
    place(&mut d, 0, image::DynamicImage::ImageLuma8(black_and_white(40, 40)).into_rgb8());
    for mono in [MonoCodec::CcittG4, MonoCodec::RunLength] {
        let mut opts = PdfOptions { created: Some(0), ..Default::default() };
        opts.compression.mono.compression = mono;
        let pdf = export_pdf_with_report(&d, &Cache::new(), &opts).unwrap().bytes;
        let done = finish(pdf, &Finish { mono, ..Default::default() }).unwrap();
        let filter = if mono == MonoCodec::CcittG4 { &b"CCITTFaxDecode"[..] } else { b"RunLengthDecode" };
        assert!(contains(&done.bytes, filter), "{mono:?}");
    }
}

/// Averaging makes a black-and-white picture grey, which the codec can't hold: the export says so,
/// whichever way the picture goes in.
#[test]
fn a_picture_that_downsampling_makes_grey_is_reported() {
    let picture = black_and_white(400, 400);
    let [mut gray, mut bitmap, mut own_profile] = [document(1), document(1), document(1)];
    place(&mut gray, 0, picture.clone());
    place_file(&mut bitmap, 0, one_bit(&picture), (400, 400), None);
    let mut rgb = Vec::new();
    image::DynamicImage::from(picture).to_rgb8().write_to(&mut std::io::Cursor::new(&mut rgb), image::ImageFormat::Png).unwrap();
    let color = ImageColor { profile: ImageProfile::Named(designcraft_color::cms::ADOBE_RGB.into()), intent: None };
    place_file(&mut own_profile, 0, rgb, (400, 400), Some(color));

    let warned = |d: &Document, downsample| {
        let mut opts = PdfOptions { created: Some(0), ..Default::default() };
        let mono = &mut opts.compression.mono;
        (mono.compression, mono.downsample, mono.ppi, mono.above_ppi) = (MonoCodec::CcittG4, downsample, 72.0, 72.0);
        export_pdf_with_report(d, &Cache::new(), &opts).unwrap().warnings.iter().any(|w| w.contains("ZIP"))
    };
    for (way, d) in [("gray", &gray), ("1 bit", &bitmap), ("a profile of its own", &own_profile)] {
        assert!(warned(d, Downsample::Average) && !warned(d, Downsample::Subsample), "{way}");
    }
}

#[test]
fn nothing_asked_changes_nothing_and_the_same_asked_gives_the_same_file() {
    let plain = export(&document(2));
    // The bytes aren't even read.
    for pdf in [plain.clone(), b"not a PDF".to_vec()] {
        assert_eq!(finish(pdf.clone(), &Finish::default()).unwrap().bytes, pdf);
        let unprotected = Finish { thumbnails: vec![None], protection: protection(Compatibility::Pdf14, passwords("", "")), ..Default::default() };
        assert_eq!(finish(pdf.clone(), &unprotected).unwrap().bytes, pdf);
    }
    let options = Finish { thumbnails: some_thumbnails(2), fast_web_view: true, ..Default::default() };
    let once = finish(plain.clone(), &options).unwrap().bytes;
    assert_ne!(once, plain);
    assert_eq!(finish(plain, &options).unwrap().bytes, once);
}

#[test]
fn a_nested_page_tree_with_a_page_listed_twice_gets_its_thumbnails_in_page_order() {
    let mut source = cos::Document::new_empty();
    let dict = |entries: Vec<(&str, Object)>| entries.into_iter().map(|(k, v)| (k.as_bytes().to_vec(), v)).collect::<Dict>();
    let page = |source: &mut cos::Document, n: i64| {
        let size = Object::Array(vec![0.into(), 0.into(), (100 + n).into(), 100.into()]);
        Object::Ref(source.add(dict(vec![("Type", Object::name("Page")), ("MediaBox", size)])))
    };
    let (a, b, c) = (page(&mut source, 0), page(&mut source, 1), page(&mut source, 2));
    let inner = source.add(dict(vec![("Type", Object::name("Pages")), ("Kids", vec![b, c].into()), ("Count", 2.into())]));
    let kids = vec![a.clone(), inner.into(), a];
    let top = source.add(dict(vec![("Type", Object::name("Pages")), ("Kids", kids.into()), ("Count", 4.into())]));
    source.update_dict(source.root().unwrap(), |c| c.set(b"Pages".to_vec(), top)).unwrap();
    let plain = cos::write_full(&source, &SaveOptions { object_streams: false, ..Default::default() }).unwrap();

    let options = Finish { thumbnails: some_thumbnails(4), fast_web_view: true, ..Default::default() };
    let done = finish(plain, &options).unwrap();
    assert_eq!(done.warnings.len(), 1, "a tree that can't be linearized is written all the same: {:?}", done.warnings);
    let rgb = |i: usize| options.thumbnails[i].as_ref().map(|t| t.rgb.clone());
    assert_eq!(thumbnails(&open(&done.bytes, None).unwrap()), [rgb(0), rgb(1), rgb(2), rgb(0)]);
}

#[test]
fn damaged_input_and_wrong_thumbnails_are_reported() {
    let plain = export(&document(3));
    let everything = Finish {
        thumbnails: some_thumbnails(3),
        mono: MonoCodec::CcittG4,
        fast_web_view: true,
        protection: protection(Compatibility::Pdf17, passwords("reader", "")),
    };
    // No way to its cross-reference table, though the marker that ends the file is there.
    let mut lost = plain.clone();
    let markers: Vec<usize> = plain.windows(9).enumerate().filter(|(_, w)| *w == b"startxref").map(|(at, _)| at).collect();
    markers.iter().for_each(|at| lost[*at..at + 9].fill(b' '));
    for damaged in
        [lost, Vec::new(), b"garbage".repeat(100), b"%PDF-1.7\n".to_vec(), plain[..plain.len() / 2].to_vec(), plain[..plain.len() - 40].to_vec()]
    {
        assert!(matches!(finish(damaged, &everything), Err(PdfError::Write(_))));
    }

    let wrong = |width, height, len| Some(Thumbnail { width, height, rgb: vec![9; len] });
    let good = wrong(2, 2, 12);
    for (thumbnails, embedded, warnings) in [
        (vec![good.clone(), wrong(2, 2, 11), wrong(u32::MAX, u32::MAX, 3)], 1, 1),
        (vec![good.clone(), wrong(0, 5, 0)], 1, 1),
        (vec![good.clone(), None, good.clone()], 2, 0),
        (vec![good; 5], 3, 1),
    ] {
        let done = finish(plain.clone(), &Finish { thumbnails, ..Default::default() }).unwrap();
        assert_eq!(self::thumbnails(&open(&done.bytes, None).unwrap()).iter().flatten().count(), embedded);
        assert_eq!(done.warnings.len(), warnings, "{:?}", done.warnings);
    }
}
