//! Building a placed picture's clipping path from its file: from a path saved in it, or from the
//! outline of its transparency or of one of its alpha channels. File › Place and a relink call it;
//! Object › Clipping Path ([`super::clipping`]) shares its parts.

use std::sync::Arc;

use designcraft_doc::{ClippingKind, ClippingPath, MAX_CLIP_ANCHORS};
use designcraft_geom::{Affine, Anchor, PathData, Point, SubPath};
use designcraft_images::AlphaSource;
use serde_json::Value;

use super::bad;
use super::clip_trace::{Placing, outline};
use super::file_kind::FileKind;

/// What `source_name` calls the picture's own transparency.
pub(super) const TRANSPARENCY: &str = "Transparency";

/// What to build a placed picture's clipping path from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClipChoice {
    /// The path the file marks as its clipping path; none without one.
    #[default]
    Auto,
    /// No clipping path.
    None,
    /// A path saved in the file, by its position among them ([`designcraft_images::saved_paths`]).
    SavedPath(usize),
    /// An alpha channel, by its position in [`designcraft_images::AlphaChannels::channels`].
    Alpha(usize),
    /// The picture's own transparency.
    Transparency,
}

impl ClipChoice {
    /// Reads the `clip` parameter of `command`: `"auto"`, `"none"`, `{savedPath: n}` or
    /// `{alphaChannel: n | "transparency"}`.
    pub fn parse(v: &Value, command: &str) -> crate::Result<Self> {
        let refused = || bad(command, format!(r#"clip must be auto, none, {{savedPath: n}} or {{alphaChannel: n|"transparency"}}, not {v}"#));
        match v.as_str() {
            Some("auto") => return Ok(Self::Auto),
            Some("none") => return Ok(Self::None),
            _ => {}
        }
        let index = |n: &Value| n.as_u64().and_then(|n| usize::try_from(n).ok());
        let Some(source) = v.as_object().filter(|o| o.len() == 1) else { return Err(refused()) };
        let choice = match (source.get("savedPath"), source.get("alphaChannel")) {
            (Some(n), _) => index(n).map(Self::SavedPath),
            (None, Some(n)) if n.as_str() == Some("transparency") => Some(Self::Transparency),
            (None, Some(n)) => index(n).map(Self::Alpha),
            (None, None) => None,
        };
        choice.ok_or_else(refused)
    }

    /// The `clip` of the parameters `p` of `command`; `None` without one.
    pub(super) fn param(p: &Value, command: &str) -> crate::Result<Option<Self>> {
        p.get("clip").filter(|v| !v.is_null()).map(|v| Self::parse(v, command)).transpose()
    }

    /// Refuses a path or channel asked for of a file of `kind` that isn't placed as a picture.
    pub(super) fn check(choice: Option<Self>, kind: FileKind, command: &str) -> crate::Result<()> {
        match choice {
            None | Some(Self::Auto | Self::None) => Ok(()),
            Some(_) if kind.is_picture() => Ok(()),
            Some(_) => Err(bad(command, format!("`clip` doesn't apply to {}", kind.noun()))),
        }
    }
}

/// What [`build`] made.
#[derive(Clone, Debug, Default)]
pub struct Built {
    pub clip: Option<ClippingPath>,
    /// What had to be done differently, for the result.
    pub warning: Option<String>,
}

/// The clipping path `choice` gives the picture in `bytes`, in the space of a placed graphic of
/// natural `size`, where the picture is drawn upright. No clip for [`ClipChoice::None`], and for
/// [`ClipChoice::Auto`] when the file marks none of its paths. The error says in English why the
/// picture can't have that clip.
pub fn build(bytes: &[u8], size: (f64, f64), choice: ClipChoice) -> Result<Built, String> {
    let choice = match choice {
        ClipChoice::Auto => {
            let (_, marked) = saved_paths(bytes)?;
            marked.map_or(ClipChoice::None, ClipChoice::SavedPath)
        }
        choice => choice,
    };
    let (clip, warning) = match choice {
        ClipChoice::None | ClipChoice::Auto => return Ok(Built::default()),
        _ if ![size.0, size.1].iter().all(|v| v.is_finite() && *v > 0.0) => return Err("The picture has no size.".into()),
        ClipChoice::SavedPath(i) => (saved_path(bytes, size, i)?, None),
        ClipChoice::Alpha(i) => alpha_outline(bytes, size, AlphaSource::Channel(i))?,
        ClipChoice::Transparency => alpha_outline(bytes, size, AlphaSource::Transparency)?,
    };
    Ok(Built { clip: Some(clip), warning })
}

/// [`build`] for a placement, which an unreadable path or channel never stops: the clip, and what to say about it.
pub(crate) fn build_or_warn(bytes: &[u8], size: (f64, f64), choice: ClipChoice) -> (Option<Arc<ClippingPath>>, Option<String>) {
    match build(bytes, size, choice) {
        Ok(built) => (built.clip.map(Arc::new), built.warning),
        Err(reason) => (None, Some(reason)),
    }
}

/// [`designcraft_images::saved_paths`], with the error as a sentence.
pub(super) fn saved_paths(bytes: &[u8]) -> Result<(Vec<designcraft_images::SavedPath>, Option<usize>), String> {
    designcraft_images::saved_paths(bytes).map_err(|e| format!("The saved path could not be read: {e}"))
}

/// The clip of the saved path at `index`: its closed subpaths, each in the direction it was drawn.
/// A clip is filled non-zero, so a subpath drawn against the one around it is a hole.
pub(super) fn saved_path(bytes: &[u8], size: (f64, f64), index: usize) -> Result<ClippingPath, String> {
    let (mut paths, _) = saved_paths(bytes)?;
    if paths.is_empty() {
        return Err("The file has no saved paths.".into());
    }
    if index >= paths.len() {
        return Err(format!("The file has no saved path at index {index}; it has {}.", paths.len()));
    }
    let path = paths.swap_remove(index);
    let closed = || path.subpaths.iter().filter(|s| s.closed);
    if closed().map(|s| s.knots.len()).sum::<usize>() > MAX_CLIP_ANCHORS {
        return Err(format!("The path “{}” has more than {MAX_CLIP_ANCHORS} points.", path.name));
    }
    // Knots are fractions of the picture as it is stored.
    let to_graphic = Affine::scale_non_uniform(size.0, size.1) * upright(designcraft_images::orientation(bytes));
    let at = |(x, y): (f64, f64)| to_graphic * Point::new(x, y);
    let placing = Placing::natural(size);
    let subpaths: Vec<SubPath> = closed()
        .map(|s| SubPath::new(s.knots.iter().map(|k| Anchor::with_handles(at(k.anchor), at(k.pre), at(k.post))).collect(), true))
        .filter(|s| placing.encloses(s))
        .collect();
    if subpaths.is_empty() {
        return Err(format!("The path “{}” has no closed outline.", path.name));
    }
    let mut clip = ClippingPath::new(ClippingKind::PhotoshopPath, PathData::new(subpaths));
    clip.source_name = path.name;
    clip.source_index = i32::try_from(index).unwrap_or(-1);
    Ok(clip)
}

/// The clip around the part of an alpha channel (or of the transparency) more opaque than the
/// default threshold, with the default options, and the warning of [`outline`].
fn alpha_outline(bytes: &[u8], size: (f64, f64), source: AlphaSource) -> Result<(ClippingPath, Option<String>), String> {
    let (name, index, what) = match source {
        AlphaSource::Transparency => (TRANSPARENCY.to_owned(), -1, "The picture's transparency".to_owned()),
        AlphaSource::Channel(i) => {
            let name = channel_name(bytes, i)?;
            let what = format!("The channel “{name}”");
            (name, i32::try_from(i).unwrap_or(-1), what)
        }
    };
    let plane = designcraft_images::alpha_plane(bytes, source)?;
    let mut clip = ClippingPath::new(ClippingKind::AlphaChannel, PathData::default());
    let opaque = |a: &u8| f64::from(*a) > clip.threshold;
    if !plane.data.iter().any(opaque) {
        return Err(format!("{what} is empty."));
    }
    if plane.data.iter().all(opaque) {
        return Err(format!("{what} covers the whole picture."));
    }
    let (path, warning) = outline(&plane, &Placing::natural(size), &clip).map_err(|_| format!("{what} has no area large enough to trace."))?;
    clip.path = path;
    clip.source_name = name;
    clip.source_index = index;
    Ok((clip, warning))
}

/// The name of the alpha channel at `index` in `bytes`.
pub(super) fn channel_name(bytes: &[u8], index: usize) -> Result<String, String> {
    let channels = designcraft_images::alpha_channels(bytes)?.channels;
    channels.get(index).cloned().ok_or_else(|| format!("The file has no alpha channel at index {index}; it has {}.", channels.len()))
}

/// Where a point of a picture stored under EXIF/TIFF orientation `o` lies once the picture is
/// turned upright, both as fractions of the picture's sides.
fn upright(o: u16) -> Affine {
    match o {
        2 => Affine::new([-1.0, 0.0, 0.0, 1.0, 1.0, 0.0]),
        3 => Affine::new([-1.0, 0.0, 0.0, -1.0, 1.0, 1.0]),
        4 => Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, 1.0]),
        5 => Affine::new([0.0, 1.0, 1.0, 0.0, 0.0, 0.0]),
        6 => Affine::new([0.0, 1.0, -1.0, 0.0, 1.0, 0.0]),
        7 => Affine::new([0.0, -1.0, -1.0, 0.0, 1.0, 1.0]),
        8 => Affine::new([0.0, -1.0, 1.0, 0.0, 0.0, 1.0]),
        _ => Affine::IDENTITY,
    }
}

#[cfg(test)]
pub(in crate::cmd) mod tests {
    use super::*;
    use designcraft_geom::{Rect, Shape};
    use serde_json::json;

    pub(in crate::cmd) const W: u32 = 64;
    pub(in crate::cmd) const H: u32 = 32;

    /// A 64 × 32 plane, 255 inside the pixels of `r` (`[x0, y0, x1, y1]`) and 0 elsewhere.
    pub(in crate::cmd) fn plane(r: [u32; 4]) -> Vec<u8> {
        (0..W * H).map(|i| (i % W, i / W)).map(|(x, y)| if x >= r[0] && y >= r[1] && x < r[2] && y < r[3] { 255 } else { 0 }).collect()
    }

    /// A saved path: whether each subpath is closed, and its rectangle in pixels, drawn from
    /// (x0, y0) to (x1, y0), so that x0 > x1 draws it the other way round. `bulge` moves the
    /// control points off the anchors.
    pub(in crate::cmd) fn path_records(subpaths: &[(bool, [u32; 4])], bulge: f64) -> Vec<u8> {
        let mut out = Vec::new();
        for (closed, [x0, y0, x1, y1]) in subpaths {
            let mut length = vec![0u8, if *closed { 0 } else { 3 }, 0, 4];
            length.resize(26, 0);
            out.extend(length);
            for (x, y) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
                out.extend([0u8, if *closed { 2 } else { 5 }]);
                for shift in [-bulge, 0.0, bulge] {
                    for v in [f64::from(*y) / f64::from(H), f64::from(*x) / f64::from(W) + shift] {
                        out.extend(((v * 16_777_216.0) as i32).to_be_bytes());
                    }
                }
            }
        }
        out
    }

    pub(in crate::cmd) fn resource(id: u16, name: &str, data: &[u8]) -> Vec<u8> {
        let mut out = b"8BIM".to_vec();
        out.extend(id.to_be_bytes());
        out.push(name.len() as u8);
        out.extend(name.as_bytes());
        out.resize(out.len().next_multiple_of(2), 0);
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(data);
        out.resize(out.len().next_multiple_of(2), 0);
        out
    }

    /// A grey 64 × 32 TIFF with `extra` samples of the given ExtraSamples kinds after the grey
    /// one, image resources, and an Orientation.
    pub(in crate::cmd) fn tiff(extra: &[(u16, Vec<u8>)], resources: &[Vec<u8>], orientation: u16) -> Vec<u8> {
        const BYTE: u16 = 1;
        const SHORT: u16 = 3;
        const LONG: u16 = 4;
        let mut out = b"II*\0\0\0\0\0".to_vec();
        for i in 0..(W * H) as usize {
            out.push(90);
            out.extend(extra.iter().map(|(_, p)| p[i]));
        }
        let samples = extra.len() as u32 + 1;
        let fields: Vec<(u16, u16, Vec<u32>)> = vec![
            (256, LONG, vec![W]),
            (257, LONG, vec![H]),
            (258, SHORT, vec![8; samples as usize]),
            (259, SHORT, vec![1]),
            (262, SHORT, vec![1]),
            (273, LONG, vec![8]),
            (274, SHORT, vec![u32::from(orientation)]),
            (277, SHORT, vec![samples]),
            (278, LONG, vec![H]),
            (279, LONG, vec![W * H * samples]),
            (338, SHORT, extra.iter().map(|(kind, _)| u32::from(*kind)).collect()),
            (34377, BYTE, resources.concat().into_iter().map(u32::from).collect()),
        ];
        let fields: Vec<_> = fields.into_iter().filter(|(_, _, values)| !values.is_empty()).collect();
        let mut directory = (fields.len() as u16).to_le_bytes().to_vec();
        for (tag, kind, values) in fields {
            let size = match kind {
                BYTE => 1,
                SHORT => 2,
                _ => 4,
            };
            let mut data: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes().into_iter().take(size)).collect();
            if data.len() > 4 {
                let at = out.len() as u32;
                out.extend(&data);
                data = at.to_le_bytes().to_vec();
            }
            data.resize(4, 0);
            directory.extend(tag.to_le_bytes());
            directory.extend(kind.to_le_bytes());
            directory.extend((values.len() as u32).to_le_bytes());
            directory.extend(data);
        }
        directory.extend([0; 4]);
        let at = out.len() as u32;
        out[4..8].copy_from_slice(&at.to_le_bytes());
        out.extend(directory);
        out
    }

    pub(in crate::cmd) fn names(names: &[&str]) -> Vec<u8> {
        resource(1006, "", &names.iter().flat_map(|n| std::iter::once(n.len() as u8).chain(n.bytes())).collect::<Vec<u8>>())
    }

    fn clip(file: &[u8], size: (f64, f64), choice: ClipChoice) -> ClippingPath {
        build(file, size, choice).unwrap().clip.unwrap()
    }

    fn near(a: Rect, b: Rect) -> bool {
        [a.x0 - b.x0, a.y0 - b.y0, a.x1 - b.x1, a.y1 - b.y1].iter().all(|d| d.abs() < 1e-3)
    }

    /// A ring saved in the file clips to the ring: its middle stays a hole, its curves stay
    /// curves, and it lies inside the picture whatever size that is placed at.
    #[test]
    fn a_saved_ring_keeps_its_hole() {
        let ring = path_records(&[(true, [8, 4, 56, 28]), (true, [40, 10, 24, 22]), (false, [0, 0, 64, 32])], 0.01);
        let line = path_records(&[(false, [0, 0, 64, 32]), (true, [9, 9, 9, 20])], 0.0);
        let file = tiff(&[], &[resource(2000, "Line", &line), resource(2001, "Ring", &ring)], 1);
        let c = clip(&file, (128.0, 96.0), ClipChoice::SavedPath(1));
        assert_eq!((c.kind, c.source_name.as_str(), c.source_index), (ClippingKind::PhotoshopPath, "Ring", 1));
        let path = c.path.to_bezpath();
        assert_eq!(path.winding(Point::new(64.0, 48.0)), 0, "the middle is a hole");
        assert_ne!(path.winding(Point::new(30.0, 48.0)), 0, "the band around it shows");
        let b = c.path.bounds().unwrap();
        assert!(b.x0 > 0.0 && b.y0 > 0.0 && b.x1 < 128.0 && b.y1 < 96.0, "the open subpath is left out: {b:?}");
        assert!(c.path.anchors().all(|(_, _, a)| a.has_in() && a.has_out()));
        let why = |choice| build(&file, (128.0, 96.0), choice).unwrap_err();
        assert!(why(ClipChoice::SavedPath(0)).contains("Line"), "nothing closed encloses an area");
        assert!(why(ClipChoice::SavedPath(2)).contains('2'));
    }

    /// Whatever Orientation the file has, a saved path and a channel holding the same rectangle
    /// give the same clip, in the space the upright picture is drawn in.
    #[test]
    fn a_saved_path_turns_with_the_picture() {
        let r = [6, 3, 30, 12];
        let file = |o| tiff(&[(2, plane(r))], &[resource(2000, "Box", &path_records(&[(true, r)], 0.0))], o);
        let mut seen: Vec<Rect> = Vec::new();
        for o in 1..=8 {
            let size = if o >= 5 { (32.0, 64.0) } else { (64.0, 32.0) };
            let path = clip(&file(o), size, ClipChoice::SavedPath(0)).path.bounds().unwrap();
            let alpha = clip(&file(o), size, ClipChoice::Transparency).path.bounds().unwrap();
            assert!(near(path, alpha), "orientation {o}: {path:?}, {alpha:?}");
            assert!(seen.iter().all(|s| !near(*s, path)), "orientation {o} moves the rectangle");
            seen.push(path);
        }
    }

    /// Each channel clips to its own shape, holes filled; one with nothing to clip to says why.
    #[test]
    fn channels_clip_to_their_own_masks() {
        let mut left = plane([4, 4, 28, 28]);
        for row in 12..20 {
            left[(row * W + 10) as usize..][..10].fill(0);
        }
        let extra = vec![(2, plane([0, 0, 40, 32])), (0, left), (0, plane([32, 8, 60, 16])), (0, plane([0; 4])), (0, plane([0, 0, W, H]))];
        let file = tiff(&extra, &[names(&["Transparency", "Left", "Right", "Nothing", "Everything"])], 1);
        // Placed at half its pixel size.
        let size = (32.0, 16.0);
        let bounds = |choice| clip(&file, size, choice).path.bounds().unwrap();
        let first = clip(&file, size, ClipChoice::Alpha(0));
        assert_eq!((first.kind, first.source_name.as_str(), first.source_index), (ClippingKind::AlphaChannel, "Left", 0));
        assert!(near(bounds(ClipChoice::Alpha(0)), Rect::new(2.0, 2.0, 14.0, 14.0)));
        assert_ne!(first.path.to_bezpath().winding(Point::new(7.5, 8.0)), 0, "the hole is filled");
        assert!(near(bounds(ClipChoice::Alpha(1)), Rect::new(16.0, 4.0, 30.0, 8.0)));
        let own = clip(&file, size, ClipChoice::Transparency);
        assert_eq!((own.source_name.as_str(), own.source_index), ("Transparency", -1));
        assert!(near(bounds(ClipChoice::Transparency), Rect::new(0.0, 0.0, 20.0, 16.0)));
        let why = |i| build(&file, size, ClipChoice::Alpha(i)).unwrap_err();
        assert!(why(2).contains("“Nothing” is empty"), "{}", why(2));
        assert!(why(3).contains("“Everything” covers"), "{}", why(3));
        assert!(why(4).contains('4'));
    }

    #[test]
    fn the_clip_parameter_takes_one_source() {
        let parse = |v: Value| ClipChoice::parse(&v, "file.place");
        assert_eq!(parse(json!("auto")).unwrap(), ClipChoice::Auto);
        assert_eq!(parse(json!("none")).unwrap(), ClipChoice::None);
        assert_eq!(parse(json!({"savedPath": 2})).unwrap(), ClipChoice::SavedPath(2));
        assert_eq!(parse(json!({"alphaChannel": 1})).unwrap(), ClipChoice::Alpha(1));
        assert_eq!(parse(json!({"alphaChannel": "transparency"})).unwrap(), ClipChoice::Transparency);
        let both = json!({"savedPath": 0, "alphaChannel": 0});
        for v in [json!(null), json!("sideways"), json!({}), json!({"savedPath": -1}), json!({"alphaChannel": "Mask"}), both] {
            let e = parse(v.clone()).unwrap_err().to_string();
            assert!(e.contains(&v.to_string()), "{e}");
        }
    }
}
