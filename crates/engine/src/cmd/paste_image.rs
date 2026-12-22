//! Paste a picture from the system clipboard as a placed graphic. A bitmap, PDF or EPS (a
//! screenshot, an image copied in a web browser or an image editor) has no file, so it is embedded
//! in the document, and a save and reopen or an IDML export keeps it. Files copied in a file
//! manager are placed as File › Place places them, linked.

use std::path::Path;

use designcraft_doc::{Content, ItemId, Selection, SpreadRef};
use designcraft_geom::Point;
use serde_json::{Value, json};

use super::{CommandSpec, EngineError, Result, Session, bad, cmd, has_doc, spread_param};

const ID: &str = "edit.pasteImage";

/// The most pixels a pasted image may have (8,000 × 8,000).
pub const MAX_PASTED_PIXELS: u64 = 64_000_000;

/// The largest pasted image, PDF or EPS file, in bytes.
pub const MAX_PASTED_BYTES: usize = 256 << 20;

/// The extensions a pasted image's name may end in.
pub const IMAGE_EXTENSIONS: [&str; 8] = ["png", "jpg", "jpeg", "gif", "webp", "tif", "tiff", "bmp"];

/// The extensions a pasted vector graphic's name may end in (a PDF page or an EPS).
pub const VECTOR_EXTENSIONS: [&str; 2] = ["pdf", "eps"];

/// The extensions of HEIC/HEIF photos: pictures, though Paste can only say that it doesn't take them.
const HEIF_EXTENSIONS: [&str; 3] = ["heic", "heif", "hif"];

/// The name a pasted bitmap gets in the Links panel when it comes with none.
pub const PASTED_IMAGE_NAME: &str = "Pasted image.png";

/// The most files one paste places.
pub const MAX_PASTED_FILES: usize = 1000;

/// Why a pasted file that holds no picture is refused (`refused` of [`edit.pasteImage`](specs)).
pub const NOT_AN_IMAGE: &str = "not an image";

/// How many refused files a message names before it counts the rest.
pub const NAMED_REFUSALS: usize = 5;

/// How far each of several pasted files is moved right and down from the one before it, in points.
const FILE_OFFSET: f64 = 12.0;

/// Which of a PDF (or EPS) and a bitmap on the clipboard Paste takes when it holds both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PastePrefer {
    #[default]
    Pdf,
    Bitmap,
}

impl PastePrefer {
    /// The `prefer` param of [`edit.pasteImage`](specs); `None` when it isn't given.
    pub fn from_params(p: &Value) -> std::result::Result<Option<Self>, String> {
        match p.get("prefer") {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) if s == "pdf" => Ok(Some(PastePrefer::Pdf)),
            Some(Value::String(s)) if s == "bitmap" => Ok(Some(PastePrefer::Bitmap)),
            Some(_) => Err("`prefer` must be \"pdf\" or \"bitmap\"".into()),
        }
    }
}

/// Whether a file's name says it is a picture: one Paste places, or a HEIC/HEIF photo, which it refuses with the reason.
pub fn is_image_file(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    HEIF_EXTENSIONS.contains(&ext.as_str()) || designcraft_render::placeable_by_name(&path.to_string_lossy()).is_some()
}

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "edit.pasteImage",
        "Paste Image",
        [],
        None,
        "{base64?: an image file (PNG/JPEG/GIF/WebP/TIFF/BMP) or a PDF or EPS as base64, name?: its name in the Links panel ending in an image extension (.pdf or .eps for a PDF or EPS; default \"Pasted image.png\"), files?: [paths of 1 to 1000 image files, instead of base64], prefer?: pdf|bitmap (in an application window, with neither base64 nor files, the picture is read from the clipboard; this says which to take when it holds both a PDF or EPS and a bitmap; default pdf), spread?, at?: [x, y] (spread coords of the image's center; default the first page's center)} → {id, asset} — embedded; a selected empty frame takes the image, otherwise a new frame holds it at the size File › Place gives it (the resolution stored in the file, or one point per pixel when the file stores none) and at most 60% of the page width. With `files` → {ids, refused?: [{name, reason}]} — each file is placed as File › Place places it (linked) at its actual size, the first centered at `at` and each later one 12 points right and down of the one before, all in one undo step; one image file fills a selected empty frame. A file that isn't an image, or is over 256 MB or 64 million pixels, is refused by name; the command fails when every file is",
        has_doc,
        paste_image
    )]
}

/// Whether a `width × height` bitmap is small enough to paste; the error says why not.
pub fn check_pasted_size(width: u32, height: u32) -> std::result::Result<(), String> {
    if width == 0 || height == 0 {
        return Err("the image on the clipboard has no pixels".into());
    }
    if u64::from(width) * u64::from(height) > MAX_PASTED_PIXELS {
        return Err(format!(
            "the image on the clipboard is {width} × {height} pixels; images of up to 64 million pixels can be pasted (save it and use File › Place)"
        ));
    }
    Ok(())
}

/// Whether an image file given as base64 is small enough to paste, checked before it is
/// decoded; the error says why not.
pub fn check_pasted_base64(b64: &str) -> std::result::Result<(), String> {
    check_pasted_base64_len(b64.len())
}

fn check_pasted_base64_len(len: usize) -> std::result::Result<(), String> {
    if len / 4 * 3 > MAX_PASTED_BYTES {
        return Err(format!("the image is larger than {} MB", MAX_PASTED_BYTES >> 20));
    }
    Ok(())
}

/// Unpremultiplied RGBA pixels from the clipboard, rows top to bottom, as a PNG file for
/// [`edit.pasteImage`](specs).
pub fn pasted_png(width: u32, height: u32, rgba: Vec<u8>) -> std::result::Result<Vec<u8>, String> {
    check_pasted_size(width, height)?;
    if (rgba.len() as u64) != u64::from(width) * u64::from(height) * 4 {
        return Err("the image on the clipboard has the wrong number of pixels".into());
    }
    designcraft_images::png_from_rgba(width, height, rgba).ok_or_else(|| "the image on the clipboard can't be stored".to_string())
}

/// Whether [`edit.pasteImage`](specs) can place `bytes` as a vector graphic: a PDF or an EPS whose
/// page size it reads. A clipboard read uses it to take the bitmap beside a PDF or EPS it can't.
pub fn is_readable_vector(bytes: &[u8]) -> bool {
    (designcraft_images::is_pdf(bytes) || designcraft_images::is_eps(bytes)) && designcraft_render::natural_size(bytes, 0).is_some()
}

/// An image file's pixels: (width, height, unpremultiplied RGBA). `None` when it is not a raster
/// DesignCraft reads or has more pixels than [`MAX_PASTED_PIXELS`].
pub fn pasted_pixels(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let (w, h) = raster_size(bytes)?;
    check_pasted_size(w, h).ok()?;
    let img = designcraft_images::decode_rgba(bytes)?;
    Some((img.width(), img.height(), img.into_raw()))
}

/// A raster's pixel size; `None` for vector formats (PDF, SVG, EPS) and unreadable data.
fn raster_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if designcraft_images::is_pdf(bytes) || designcraft_images::is_svg(bytes) || designcraft_images::is_eps(bytes) {
        return None;
    }
    designcraft_images::pixel_size(bytes)
}

fn paste_image(s: &mut Session, p: &Value) -> Result<Value> {
    PastePrefer::from_params(p).map_err(|e| bad(ID, e))?;
    if let Some(files) = p.get("files").filter(|v| !v.is_null()) {
        return paste_files(s, p, files);
    }
    let b64 = match p.get("base64") {
        Some(Value::String(b)) if !b.is_empty() => b,
        Some(_) => return Err(bad(ID, "`base64` must be a non-empty string")),
        None => return Err(bad(ID, "missing base64")),
    };
    check_pasted_base64(b64).map_err(|e| bad(ID, e))?;
    let name = match p.get("name") {
        None | Some(Value::Null) => PASTED_IMAGE_NAME,
        Some(Value::String(n)) if !n.trim().is_empty() => n.as_str(),
        Some(_) => return Err(bad(ID, "`name` must be a non-empty string")),
    };
    let bytes = super::base64_decode(b64);
    if let Some(reason) = designcraft_images::heif_refusal(&bytes) {
        return Err(bad(ID, format!("{name}: {reason}")));
    }
    // File › Place picks text and layout import by the name's extension: keep it a graphic's.
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    if !IMAGE_EXTENSIONS.contains(&ext.as_str()) && !VECTOR_EXTENSIONS.contains(&ext.as_str()) {
        return Err(bad(
            ID,
            format!(
                "`name` must end in an image extension ({}) or a vector graphic's ({})",
                IMAGE_EXTENSIONS.join(", "),
                VECTOR_EXTENSIONS.join(", ")
            ),
        ));
    }
    let vector = designcraft_images::is_pdf(&bytes) || designcraft_images::is_eps(&bytes);
    if vector != VECTOR_EXTENSIONS.contains(&ext.as_str()) {
        return Err(bad(ID, "`name`'s extension doesn't match the file's type"));
    }
    // A raster's pixel size; a PDF page or an EPS has its natural size in points.
    let (pw, ph) = if vector {
        (0, 0)
    } else {
        let (pw, ph) = raster_size(&bytes).ok_or_else(|| bad(ID, "the clipboard doesn't hold an image DesignCraft can read"))?;
        check_pasted_size(pw, ph).map_err(|e| bad(ID, e))?;
        // The header can be whole while the pixels after it are cut off: decode the whole raster so
        // a damaged image is refused instead of stored.
        if designcraft_images::decode_rgba(&bytes).is_none() {
            return Err(bad(ID, "the image on the clipboard is damaged and can't be read"));
        }
        (pw, ph)
    };
    let (sr, at) = (spread_param(p, ID)?, at_param(p)?);
    if let Some(frame) = empty_frame(s)? {
        return place(s, &json!({"base64": b64, "name": name, "frame": frame}));
    }
    let center = paste_center(s, sr, at)?;
    let d = &s.doc()?.doc;
    // The size File › Place gives it (`designcraft_render::natural_size`): a PDF page's or an EPS's
    // size in points, the resolution stored in a raster, or one point per pixel when it stores none,
    // at most 60% of the page width.
    let natural = designcraft_render::natural_size(&bytes, 0);
    let (nw, nh) = match natural {
        Some(size) => size,
        None if vector && designcraft_render::pdf_needs_password(&bytes) => return Err(bad(ID, designcraft_render::PASSWORD_PROTECTED)),
        None if vector => return Err(bad(ID, "the clipboard doesn't hold a graphic DesignCraft can read")),
        None => (f64::from(pw), f64::from(ph)),
    };
    let w = nw.min(d.settings.page_width * 0.6);
    let h = nh * w / nw;
    let spread = p.get("spread").cloned().unwrap_or(Value::Null);
    place(s, &json!({"base64": b64, "name": name, "spread": spread, "x": center.x - w / 2.0, "y": center.y - h / 2.0}))
}

/// The `at` param: where the picture's center goes.
fn at_param(p: &Value) -> Result<Option<Point>> {
    if p.get("at").is_none_or(Value::is_null) {
        return Ok(None);
    }
    let at = super::point_param(p, "at").ok_or_else(|| bad(ID, "`at` must be [x, y]"))?;
    if !(at.x.is_finite() && at.y.is_finite()) {
        return Err(bad(ID, "`at` must be finite"));
    }
    Ok(Some(at))
}

/// The selected empty frame, which takes the picture as File › Place fills it.
fn empty_frame(s: &Session) -> Result<Option<u64>> {
    let st = s.doc()?;
    Ok(match st.selection.items.as_slice() {
        [only] if st.doc.item(*only).is_some_and(|it| !it.locked && it.path.encloses_area() && matches!(it.content, Content::Unassigned)) => {
            Some(only.0)
        }
        _ => None,
    })
}

/// Where a picture pasted on spread `sr` is centered: `at`, else the first page's center.
fn paste_center(s: &Session, sr: SpreadRef, at: Option<Point>) -> Result<Point> {
    let sp = s.doc()?.doc.spread(sr).ok_or_else(|| bad(ID, "no such spread"))?;
    Ok(at.unwrap_or_else(|| sp.pages.first().map_or(Point::ZERO, |pg| pg.bounds().center())))
}

/// `edit.pasteImage {files}`: each image file placed through `file.place {path}`, one undo step
/// named as File › Place's.
fn paste_files(s: &mut Session, p: &Value, files: &Value) -> Result<Value> {
    if ["base64", "name"].iter().any(|key| p.get(*key).is_some_and(|v| !v.is_null())) {
        return Err(bad(ID, "give `files` or `base64`, not both"));
    }
    let paths = files
        .as_array()
        .and_then(|list| list.iter().map(|v| v.as_str().filter(|path| !path.is_empty())).collect::<Option<Vec<&str>>>())
        .ok_or_else(|| bad(ID, "`files` must be a list of file paths"))?;
    if paths.is_empty() || paths.len() > MAX_PASTED_FILES {
        return Err(bad(ID, format!("paste between 1 and {MAX_PASTED_FILES} files at a time")));
    }
    if cfg!(target_arch = "wasm32") {
        return Err(bad(ID, "the web version can't read copied files; use File › Place"));
    }
    let (sr, at) = (spread_param(p, ID)?, at_param(p)?);
    let center = paste_center(s, sr, at)?;
    let mut refused: Vec<(String, String)> = Vec::new();
    let mut images: Vec<(&str, (f64, f64))> = Vec::new();
    for path in paths {
        match file_size(path) {
            Ok(size) => images.push((path, size)),
            Err(reason) => refused.push((file_name(path), reason)),
        }
    }
    let frame = if images.len() == 1 { empty_frame(s)? } else { None };
    let spread = p.get("spread").cloned().unwrap_or(Value::Null);
    let mut corner = None;
    let mut ids: Vec<ItemId> = Vec::new();
    for (path, (w, h)) in images {
        // Aligned by their top left corners, each shows a strip of the one below it whatever their sizes.
        let (x, y) = corner.unwrap_or((center.x - w / 2.0, center.y - h / 2.0));
        let placed = match frame {
            Some(frame) => place(s, &json!({"path": path, "frame": frame})),
            None => place(s, &json!({"path": path, "spread": spread, "x": x, "y": y, "width": w})),
        };
        match placed {
            Ok(r) => {
                corner = Some((x + FILE_OFFSET, y + FILE_OFFSET));
                ids.extend(r.get("id").and_then(Value::as_u64).map(ItemId));
            }
            Err(e) => refused.push((file_name(path), reason(e))),
        }
    }
    if ids.is_empty() {
        let mut list: Vec<String> = refused.iter().take(NAMED_REFUSALS).map(|(name, reason)| format!("{name}: {reason}")).collect();
        if refused.len() > NAMED_REFUSALS {
            list.push(format!("and {} more", refused.len() - NAMED_REFUSALS));
        }
        return Err(bad(ID, list.join("; ")));
    }
    s.doc_mut()?.selection = Selection::items(ids.clone());
    s.step_label = Some("Place");
    let mut out = json!({"ids": ids.iter().map(|id| id.0).collect::<Vec<_>>()});
    if !refused.is_empty() {
        out["refused"] = refused.iter().map(|(name, reason)| json!({"name": name, "reason": reason})).collect();
    }
    Ok(out)
}

/// The size in points of the picture in the file at `path`, or why it can't be pasted. The file is
/// known by its contents and read within the limits a pasted picture has.
fn file_size(path: &str) -> std::result::Result<(f64, f64), String> {
    let meta = crate::io::metadata(path).map_err(|e| e.to_string())?;
    if !crate::io::is_file(path) {
        return Err(NOT_AN_IMAGE.into());
    }
    let too_large = || format!("larger than {} MB; use File › Place", MAX_PASTED_BYTES >> 20);
    if meta.len() > MAX_PASTED_BYTES as u64 {
        return Err(too_large());
    }
    let name = file_name(path);
    // File › Place flows text files and plays media, whatever they hold.
    if designcraft_textimport::is_text_file(&name) || designcraft_doc::media_mime(&name).is_some() {
        return Err(NOT_AN_IMAGE.into());
    }
    let bytes = crate::io::read_capped(path, MAX_PASTED_BYTES as u64).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_PASTED_BYTES {
        return Err(too_large());
    }
    if let Some(reason) = designcraft_render::heif_refusal(&bytes) {
        return Err(reason.into());
    }
    let Some((w, h)) = designcraft_render::image_size(&bytes) else {
        // A damaged or protected picture says so; anything else is no picture.
        return Err(if is_image_file(Path::new(path)) { designcraft_render::unreadable_reason(&bytes) } else { NOT_AN_IMAGE }.into());
    };
    if designcraft_images::placeable_by_content(&bytes).is_none() {
        return Err("DesignCraft can't place this kind of file".into());
    }
    if raster_size(&bytes).is_some() && u64::from(w) * u64::from(h) > MAX_PASTED_PIXELS {
        return Err(format!("{w} × {h} pixels, over the 64 million that can be pasted; use File › Place"));
    }
    Ok(designcraft_render::natural_size(&bytes, 0).unwrap_or((f64::from(w), f64::from(h))))
}

fn file_name(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

/// `e` without the name of the command it came from.
fn reason(e: EngineError) -> String {
    match e {
        EngineError::BadParams { msg, .. } => msg,
        e => e.to_string(),
    }
}

/// Runs `file.place` inside this command. Only `edit.pasteImage` stays in the journal, so a
/// replay of the journal places the image once.
fn place(s: &mut Session, params: &Value) -> Result<Value> {
    let journal = s.journal.len();
    let r = s.execute("file.place", params);
    s.journal.truncate(journal);
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cmd::{base64_decode, base64_encode};

    /// A `w × h` PNG whose pixels count up, so a changed pixel shows.
    fn png(w: u32, h: u32) -> Vec<u8> {
        let rgba: Vec<u8> = (0..w * h * 4).map(|i| (i % 251) as u8).collect();
        pasted_png(w, h, rgba).unwrap()
    }

    fn doc() -> Session {
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        s
    }

    fn placed_png(s: &Session, id: ItemId) -> Vec<u8> {
        let d = &s.doc().unwrap().doc;
        let Content::Graphic(g) = &d.item(id).unwrap().content else { panic!("not a graphic") };
        let a = &d.assets[&g.asset];
        assert_eq!(a.link, None, "embedded, not linked");
        a.data.load().unwrap().to_vec()
    }

    #[test]
    fn a_pasted_bitmap_is_embedded_at_the_center_and_kept_by_save_and_idml() {
        let mut s = doc();
        let png = png(40, 30);
        let undo = s.doc().unwrap().history.undo.len();
        let r = s.execute(ID, &json!({"base64": base64_encode(&png), "at": [300, 400]})).unwrap();
        assert_eq!(s.doc().unwrap().history.undo.len(), undo + 1, "one undo step");
        let id = ItemId(r["id"].as_u64().unwrap());
        let st = s.doc().unwrap();
        assert_eq!(st.selection.items, [id], "the pasted image is selected");
        let b = st.doc.item(id).unwrap().bounds();
        assert!(
            (b.x0 - 280.0).abs() < 1e-9 && (b.y0 - 385.0).abs() < 1e-9 && (b.width() - 40.0).abs() < 1e-9 && (b.height() - 30.0).abs() < 1e-9,
            "{b:?}"
        );
        assert_eq!(placed_png(&s, id), png);
        assert_eq!(s.doc().unwrap().doc.assets[&designcraft_doc::AssetId(r["asset"].as_u64().unwrap())].name, PASTED_IMAGE_NAME);

        let saved = s.execute("file.serialize", &json!({})).unwrap();
        let mut t = Session::new();
        t.execute("file.openBytes", &json!({"name": "a.designcraft", "base64": saved["base64"]})).unwrap();
        assert_eq!(placed_png(&t, id), png, "saved with the document");

        let idml = s.execute("file.exportIdml", &json!({})).unwrap();
        let imported = designcraft_idml::import_idml(&base64_decode(idml["base64"].as_str().unwrap())).unwrap();
        assert!(imported.assets.values().any(|a| **a.data.embedded_bytes().unwrap() == png), "the IDML package carries the pixels");
    }

    #[test]
    fn without_a_point_the_image_lands_in_the_middle_of_the_first_page_and_shrinks_to_the_page() {
        let mut s = doc();
        let r = s.execute(ID, &json!({"base64": base64_encode(&png(1000, 10))})).unwrap();
        let d = &s.doc().unwrap().doc;
        let b = d.item(ItemId(r["id"].as_u64().unwrap())).unwrap().bounds();
        let page = d.spread(SpreadRef::Doc(0)).unwrap().pages[0].bounds();
        let w = d.settings.page_width * 0.6;
        assert!((b.width() - w).abs() < 1e-9 && (b.height() - w / 100.0).abs() < 1e-9, "{b:?}");
        assert!((b.center().x - page.center().x).abs() < 1e-9 && (b.center().y - page.center().y).abs() < 1e-9, "{b:?}");
    }

    /// A one-page PDF of a `w × h` pt page.
    fn pdf(w: u32, h: u32) -> Vec<u8> {
        let mut s = doc();
        s.execute("layout.pageSize", &json!({"pages": [1], "width": w, "height": h})).unwrap();
        base64_decode(s.execute("file.exportPdf", &json!({})).unwrap()["base64"].as_str().unwrap())
    }

    #[test]
    fn a_pasted_pdf_is_placed_at_its_page_size_around_the_point() {
        let mut s = doc();
        let r = s.execute(ID, &json!({"base64": base64_encode(&pdf(144, 72)), "name": "Pasted graphic.pdf", "at": [300, 400]})).unwrap();
        let b = s.doc().unwrap().doc.item(ItemId(r["id"].as_u64().unwrap())).unwrap().bounds();
        assert!(
            (b.x0 - 228.0).abs() < 1e-6 && (b.y0 - 364.0).abs() < 1e-6 && (b.width() - 144.0).abs() < 1e-6 && (b.height() - 72.0).abs() < 1e-6,
            "{b:?}"
        );
        // The name's extension must say what the bytes are.
        assert!(s.execute(ID, &json!({"base64": base64_encode(&pdf(144, 72)), "name": "a.png"})).is_err());
        assert!(s.execute(ID, &json!({"base64": base64_encode(&png(4, 4)), "name": "a.pdf"})).is_err());
    }

    /// `png` with a pHYs chunk after IHDR giving `ppm` pixels per meter on both axes.
    fn png_with_phys(png: &[u8], ppm: u32) -> Vec<u8> {
        let mut data = ppm.to_be_bytes().repeat(2);
        data.push(1);
        let mut kind_and_data = b"pHYs".to_vec();
        kind_and_data.extend_from_slice(&data);
        let mut crc = 0xFFFF_FFFFu32;
        for &b in &kind_and_data {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 == 1 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
            }
        }
        // Signature (8) + IHDR chunk (length 4 + type 4 + data 13 + CRC 4).
        let mut out = png[..33].to_vec();
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(&kind_and_data);
        out.extend_from_slice(&(!crc).to_be_bytes());
        out.extend_from_slice(&png[33..]);
        out
    }

    #[test]
    fn a_pasted_image_file_comes_in_at_its_stored_resolution() {
        let mut s = doc();
        // 5669 pixels per meter is 144 ppi: 40 × 30 pixels place 20 × 15 points.
        let png = png_with_phys(&png(40, 30), 5669);
        let r = s.execute(ID, &json!({"base64": base64_encode(&png), "at": [300, 400]})).unwrap();
        let b = s.doc().unwrap().doc.item(ItemId(r["id"].as_u64().unwrap())).unwrap().bounds();
        assert!((b.width() - 20.0).abs() < 0.01 && (b.height() - 15.0).abs() < 0.01, "{b:?}");
        assert!((b.center().x - 300.0).abs() < 1e-9 && (b.center().y - 400.0).abs() < 1e-9, "{b:?}");
    }

    #[test]
    fn a_selected_empty_frame_takes_the_image() {
        let mut s = doc();
        let frame = s.execute("frame.create", &json!({"rect": [100, 100, 200, 300]})).unwrap()["id"].as_u64().unwrap();
        s.execute("selection.set", &json!({"ids": [frame]})).unwrap();
        let items = s.doc().unwrap().doc.spreads[0].items.len();
        let r = s.execute(ID, &json!({"base64": base64_encode(&png(10, 10)), "at": [500, 500]})).unwrap();
        assert_eq!(r["id"].as_u64(), Some(frame));
        assert_eq!(s.doc().unwrap().doc.spreads[0].items.len(), items, "no new frame");
        // A frame that already holds a graphic gets a new frame beside it instead.
        let r = s.execute(ID, &json!({"base64": base64_encode(&png(10, 10)), "at": [500, 500]})).unwrap();
        assert_ne!(r["id"].as_u64(), Some(frame));
        assert_eq!(s.doc().unwrap().doc.spreads[0].items.len(), items + 1);
    }

    #[test]
    fn bad_input_is_refused_and_leaves_no_undo_step() {
        let mut s = doc();
        let ok = base64_encode(&png(2, 2));
        let undo = s.doc().unwrap().history.undo.len();
        for (p, want) in [
            (json!({}), "missing base64"),
            (json!({"base64": 5}), "`base64` must be a non-empty string"),
            (json!({"base64": ""}), "`base64` must be a non-empty string"),
            (json!({"base64": base64_encode(b"just text")}), "doesn't hold an image"),
            (json!({"base64": base64_encode(b"<svg xmlns='http://www.w3.org/2000/svg'/>")}), "doesn't hold an image"),
            (json!({"base64": ok, "name": ""}), "`name` must be a non-empty string"),
            (json!({"base64": ok, "name": 3}), "`name` must be a non-empty string"),
            (json!({"base64": ok, "name": "notes.txt"}), "`name` must end in an image extension"),
            (json!({"base64": ok, "name": "page.idml"}), "`name` must end in an image extension"),
            (json!({"base64": ok, "name": "png"}), "`name` must end in an image extension"),
            (json!({"base64": ok, "at": [1]}), "`at` must be [x, y]"),
            (json!({"base64": ok, "spread": 9}), "no such spread"),
            (json!({"base64": ok, "prefer": "svg"}), "`prefer` must be"),
            (json!({"files": []}), "between 1 and 1000 files"),
            (json!({"files": ["a.png", 3]}), "`files` must be a list of file paths"),
            (json!({"files": ["a.png"], "base64": ok}), "not both"),
        ] {
            let e = s.execute(ID, &p).unwrap_err().to_string();
            assert!(e.contains(want), "{p}: {e}");
        }
        assert_eq!(s.doc().unwrap().history.undo.len(), undo, "nothing changed");
    }

    #[test]
    fn pasted_files_are_placed_as_links_in_one_step_and_the_others_are_named() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
        std::fs::write(path("small.png"), png(40, 30)).unwrap();
        std::fs::write(path("wide.png"), png(900, 20)).unwrap();
        std::fs::write(path("notes.txt"), "words").unwrap();
        std::fs::write(path("cut.png"), b"\x89PNG\r\n").unwrap();
        std::fs::create_dir(path("folder.png")).unwrap();
        let mut s = doc();
        let undo = s.doc().unwrap().history.undo.len();
        let files = ["small.png", "notes.txt", "wide.png", "folder.png", "gone.png", "cut.png"].map(path);
        let r = s.execute(ID, &json!({"files": files, "at": [300, 400]})).unwrap();
        let st = s.doc().unwrap();
        assert_eq!(st.history.undo.len(), undo + 1, "one undo step");
        assert_eq!(st.history.undo.last().unwrap().label, "Place");
        let ids: Vec<ItemId> = r["ids"].as_array().unwrap().iter().map(|id| ItemId(id.as_u64().unwrap())).collect();
        assert_eq!(st.selection.items, ids);
        let [small, wide] = [ids[0], ids[1]].map(|id| st.doc.item(id).unwrap());
        for (item, name, width) in [(small, "small.png", 40.0), (wide, "wide.png", 900.0)] {
            let Content::Graphic(g) = &item.content else { panic!("a graphic") };
            assert_eq!(st.doc.assets[&g.asset].link.as_deref(), Some(path(name).as_str()));
            assert!((item.bounds().width() - width).abs() < 1e-6, "{name} at its actual size: {:?}", item.bounds());
        }
        assert!((small.bounds().center().x - 300.0).abs() < 1e-6 && (small.bounds().center().y - 400.0).abs() < 1e-6);
        assert!(wide.bounds().x0 > small.bounds().x0 && wide.bounds().y0 > small.bounds().y0, "the lower one still shows");
        let refused = r["refused"].as_array().unwrap();
        assert_eq!(refused.iter().map(|f| f["name"].as_str().unwrap()).collect::<Vec<_>>(), ["notes.txt", "folder.png", "gone.png", "cut.png"]);
        assert_eq!((refused[0]["reason"].as_str(), refused[1]["reason"].as_str()), (Some(NOT_AN_IMAGE), Some(NOT_AN_IMAGE)));

        // Nothing but refusals is an error, and leaves no step.
        let e = s.execute(ID, &json!({"files": [path("notes.txt")]})).unwrap_err().to_string();
        assert!(e.contains("notes.txt: not an image"), "{e}");
        assert_eq!(s.doc().unwrap().history.undo.len(), undo + 1);
    }

    #[test]
    fn base64_past_the_file_limit_is_refused_by_its_length() {
        let limit = MAX_PASTED_BYTES / 3 * 4;
        assert!(check_pasted_base64_len(limit).is_ok());
        let e = check_pasted_base64_len(limit + 4).unwrap_err();
        assert!(e.contains("larger than 256 MB"), "{e}");
    }

    #[test]
    fn a_damaged_image_with_a_whole_header_is_refused() {
        let mut s = doc();
        let whole = png(40, 30);
        let cut = &whole[..whole.len() / 2];
        assert_eq!(raster_size(cut), Some((40, 30)), "the header still reads");
        let (undo, assets) = (s.doc().unwrap().history.undo.len(), s.doc().unwrap().doc.assets.len());
        let e = s.execute(ID, &json!({"base64": base64_encode(cut)})).unwrap_err().to_string();
        assert!(e.contains("damaged"), "{e}");
        let st = s.doc().unwrap();
        assert_eq!((st.history.undo.len(), st.doc.assets.len()), (undo, assets), "nothing stored");
    }

    #[test]
    fn each_paste_is_one_journal_entry_and_replays_once() {
        let mut s = doc();
        let frame = s.execute("frame.create", &json!({"rect": [100, 100, 200, 300]})).unwrap()["id"].as_u64().unwrap();
        s.execute("selection.set", &json!({"ids": [frame]})).unwrap();
        let start = s.journal.len();
        let b64 = base64_encode(&png(10, 10));
        s.execute(ID, &json!({"base64": b64, "at": [500, 500]})).unwrap();
        s.execute(ID, &json!({"base64": b64, "at": [500, 500]})).unwrap();
        let entries = s.journal[start..].to_vec();
        assert_eq!(entries.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), [ID, ID], "the frame and the new-frame paths");
        let items = |s: &Session| s.doc().unwrap().doc.spreads[0].items.len();
        let mut t = doc();
        t.execute("frame.create", &json!({"rect": [100, 100, 200, 300]})).unwrap();
        t.execute("selection.set", &json!({"ids": [frame]})).unwrap();
        for (id, p) in &entries {
            t.execute(id, p).unwrap();
        }
        assert_eq!(items(&t), items(&s), "the replay places each image once");
    }

    #[test]
    fn images_beyond_the_pixel_limit_are_refused_before_they_are_encoded() {
        let e = pasted_png(9000, 8000, Vec::new()).unwrap_err();
        assert!(e.contains("9000 × 8000 pixels") && e.contains("64 million"), "{e}");
        assert!(pasted_png(0, 5, Vec::new()).is_err());
        assert!(pasted_png(2, 2, vec![0; 15]).unwrap_err().contains("wrong number of pixels"));
        assert_eq!(pasted_pixels(&png(3, 2)).map(|(w, h, px)| (w, h, px.len())), Some((3, 2, 24)));
        assert_eq!(pasted_pixels(b"%PDF-1.4"), None, "vector files are not pasted as pixels");
    }
}
