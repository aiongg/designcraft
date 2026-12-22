//! Fonts embedded whole rather than as subsets ([`crate::PdfOptions::font_subset_percent`] and
//! [`crate::PdfOptions::font_subset_threshold`]).
//!
//! krilla embeds the glyphs that were drawn, numbered in the order it first saw them. So a font is
//! embedded whole by drawing its other glyphs too, once every page is drawn, into a stream that no
//! page shows: the font program then holds every glyph, in both outline formats and for one instance
//! of a variable font or one face of a collection, with its widths and the characters its glyphs
//! stand for, and what is already on the pages keeps its glyph numbers. [`drop_subset_tags`] then
//! takes the subset tag off those fonts' names.
//!
//! The program has the font's outlines, metrics, hinting, names and licence bits. It has none of the
//! tables a PDF reader ignores in an embedded font (`cmap`, `GSUB`, `GPOS`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use craft_pdf::cos;
use craft_pdf::write::{self, Metadata, Writer, backend as krilla};
use designcraft_fonts::{FaceRef, FontFace};
use krilla::geom::Point;
use krilla::surface::Surface;
use krilla::text::{Font, GlyphId, KrillaGlyph};

use crate::PdfOptions;
use crate::export::Exporter;
use crate::transitions::{Xref, find, object};

/// The faces an export set real text in, and what it embeds whole.
#[derive(Default)]
pub(crate) struct FontUse {
    faces: BTreeMap<u32, UsedFace>,
    /// Every face text was set in, by id, for messages.
    named: BTreeMap<u32, FaceRef>,
    whole: Vec<WholeFont>,
    /// The faces asked for whole that stay subsets.
    subsets: Vec<String>,
}

struct UsedFace {
    face: FaceRef,
    /// The glyphs drawn, by spelling mode: All Caps text has a font object of its own.
    glyphs: BTreeMap<bool, HashSet<u32>>,
}

/// A font that holds all its glyphs, as the file names it (without a subset tag).
#[derive(PartialEq, Eq)]
struct WholeFont {
    name: Vec<u8>,
    glyphs: u32,
}

impl FontUse {
    /// Text in `face` drew `glyphs`.
    pub(crate) fn add(&mut self, face: FaceRef, all_caps: bool, glyphs: impl Iterator<Item = u32>) {
        self.named.insert(face.id(), face);
        self.faces.entry(face.id()).or_insert_with(|| UsedFace { face, glyphs: BTreeMap::new() }).glyphs.entry(all_caps).or_default().extend(glyphs);
    }
}

impl FontUse {
    /// The faces the options asked for whole that the file holds as subsets, each once.
    pub(crate) fn take_subsets(&mut self) -> Vec<String> {
        std::mem::take(&mut self.subsets)
    }

    /// The family and style of the face with `id`.
    pub(crate) fn name(&self, id: u32) -> Option<String> {
        self.named.get(&id).map(|face| format!("{} {}", face.family, face.style))
    }

    /// The warning that `pages`, which the transparency flattener wrote again, have subsets in place of
    /// the fonts embedded whole.
    pub(crate) fn lost_on(&self, pages: &[&str]) -> Option<String> {
        if pages.is_empty() || self.whole.is_empty() {
            return None;
        }
        let fonts: Vec<_> = self.whole.iter().map(|f| String::from_utf8_lossy(&f.name)).collect();
        Some(format!(
            "transparency flattened: page(s) {} hold a subset with the glyphs they show, not the whole font ({})",
            pages.join(", "),
            fonts.join(", ")
        ))
    }
}

impl UsedFace {
    /// How many of the face's glyphs are drawn. `.notdef` doesn't count: it stands for no
    /// character, and every font has it.
    fn drawn(&self) -> usize {
        self.glyphs.values().flatten().filter(|&&g| g != 0).collect::<HashSet<_>>().len()
    }
}

/// Whether the options can ask for a whole font.
fn asks_for_whole_fonts(opts: &PdfOptions) -> bool {
    opts.font_subset_percent < 100.0 || opts.font_subset_threshold > 0
}

/// Whether the options ask for a font of `total` glyphs whole when `drawn` of them, `.notdef`
/// aside, are used. At 100 % none is: a font used completely has every glyph in its subset.
fn asked_whole(opts: &PdfOptions, drawn: usize, total: u32) -> bool {
    let share = drawn as f64 * 100.0 / f64::from(total.saturating_sub(1).max(1));
    total <= opts.font_subset_threshold || (opts.font_subset_percent < 100.0 && share >= opts.font_subset_percent)
}

/// How many glyphs `face` has, `.notdef` included.
fn glyph_count(face: &FontFace) -> Option<u32> {
    use skrifa::raw::TableProvider;
    Some(u32::from(face.skrifa()?.maxp().ok()?.num_glyphs()))
}

/// Whether krilla writes each of `face`'s `total` glyphs from its outlines. It draws colour and
/// bitmap glyphs as Type 3 fonts, which aren't the font, and any glyph of a font with an `SVG ` table.
fn all_outlines(face: &FontFace, total: u32) -> bool {
    use skrifa::MetadataProvider;
    use skrifa::bitmap::BitmapData;
    use skrifa::raw::TableProvider;
    let Some(font) = face.skrifa() else { return false };
    if font.svg().is_ok() || (font.glyf().is_err() && font.cff().is_err() && font.cff2().is_err()) {
        return false;
    }
    let (colour, bitmaps) = (font.color_glyphs(), font.bitmap_strikes());
    (0..total).map(skrifa::GlyphId::new).all(|g| {
        colour.get(g).is_none()
            && !bitmaps.glyph_for_size(skrifa::instance::Size::unscaled(), g).is_some_and(|b| matches!(b.data, BitmapData::Png(_)))
    })
}

/// Draw `glyphs` of `font` where no page shows them, each standing for its character in `chars`.
fn draw_aside(s: &mut Surface, font: Font, glyphs: impl Iterator<Item = u32>, chars: &HashMap<u32, char>) {
    let mut text = String::new();
    let run: Vec<KrillaGlyph> = glyphs
        .map(|g| {
            let start = text.len();
            text.extend(chars.get(&g).filter(|c| !c.is_control() && !matches!(**c, '\u{FEFF}' | '\u{FFFE}')));
            KrillaGlyph::new(GlyphId::new(g), 0.0, 0.0, 0.0, 0.0, start..text.len(), None)
        })
        .collect();
    let mut stream = s.stream_builder();
    let mut aside = stream.surface();
    aside.draw_glyphs(Point::from_xy(0.0, 0.0), &run, font, &text, 1.0, false);
    aside.finish();
}

/// `font` with all its `total` glyphs in a file of its own. `None` when it can't be embedded so: a
/// damaged glyph the pages don't use would otherwise fail the whole export.
fn tried_whole(font: Font, total: u32, chars: &HashMap<u32, char>) -> Option<WholeFont> {
    let pdf = write::guard(|| -> Result<Vec<u8>, write::WriteError> {
        let mut writer = Writer::new(krilla::SerializeSettings::default(), Metadata::default());
        let mut page = writer.document_mut().start_page();
        let mut s = page.surface();
        draw_aside(&mut s, font, 1..total, chars);
        s.finish();
        page.finish();
        writer.finish()
    })
    .ok()?;
    embedded_subsets(&Arc::new(pdf))?.into_iter().map(|f| f.font).find(|f| f.glyphs == total)
}

impl Exporter<'_> {
    /// Add the glyphs that aren't drawn to each font that goes in whole: those the options ask for,
    /// and those whose licence forbids subsetting. A font that can't is left a subset, with a warning, and
    /// so is every one in a file of a standard that flattens. In other files only the pages with transparency are
    /// written again ([`FontUse::lost_on`]).
    /// `s` is a page's surface, all its text drawn; it is done on the last page (`pages_left` 0), once
    /// every glyph the export uses is known.
    pub(crate) fn complete_fonts(&mut self, s: &mut Surface, pages_left: usize) {
        if pages_left > 0 {
            return;
        }
        for used in std::mem::take(&mut self.font_use.faces).into_values() {
            let face = used.face;
            let Some(total) = glyph_count(&face) else { continue };
            let asked = asked_whole(self.opts, used.drawn(), total);
            // OS/2 `fsType` bit 8, No subsetting.
            let no_subsetting = face.fs_type().is_some_and(|t| t & 0x0100 != 0);
            if !asked && !no_subsetting {
                continue;
            }
            if face.restricted_licence() || face.bitmap_only() {
                if asked {
                    self.keep_subset(&face, asked, "its licence doesn't allow embedding it whole");
                }
                continue;
            }
            // The flattener writes the pages again, with the glyphs they show.
            if self.opts.standard.flattens() {
                let why = format!("a {} file holds only the glyphs its pages show", self.opts.standard.label());
                self.keep_subset(&face, asked, &why);
                continue;
            }
            if !all_outlines(&face, total) {
                self.keep_subset(&face, asked, "whole embedding isn't available for this font format");
                continue;
            }
            let chars = self.reverse_cmap(&face);
            let fonts: Vec<(Font, HashSet<u32>)> =
                used.glyphs.into_iter().filter_map(|(all_caps, drawn)| Some((self.font(&face, all_caps)?, drawn))).collect();
            // Text in a font krilla doesn't take is drawn as outlines, with a warning of its own.
            let Some((first, _)) = fonts.first() else { continue };
            let Some(whole) = tried_whole(first.clone(), total, &chars) else {
                self.keep_subset(&face, asked, "a glyph this document doesn't use can't be embedded");
                continue;
            };
            for (font, drawn) in fonts {
                draw_aside(s, font, (1..total).filter(|g| !drawn.contains(g)), &chars);
            }
            if !self.font_use.whole.contains(&whole) {
                self.font_use.whole.push(whole);
            }
        }
    }

    /// Warns that `face` stays a subset, and names it in the report when the options `asked` for it whole.
    fn keep_subset(&mut self, face: &FontFace, asked: bool, why: &str) {
        let name = format!("{} {}", face.family, face.style);
        self.warn(format!("`{name}` was embedded as a subset: {why}"));
        if asked && !self.font_use.subsets.contains(&name) {
            self.font_use.subsets.push(name);
        }
    }

    /// The text of a placed SVG goes in through krilla's SVG writer, which always subsets: say so
    /// when the options ask for whole fonts. Compressed SVG counts as having text.
    pub(crate) fn warn_svg_fonts(&mut self, name: &str, svg: &[u8]) {
        if asks_for_whole_fonts(self.opts) && (svg.starts_with(&[0x1F, 0x8B]) || find(svg, b"<text", 0).is_some()) {
            self.warn(format!("{name}: the fonts of its text are embedded as subsets (whole embedding covers the document's own text)"));
        }
    }
}

/// A Type 0 font of a file whose name has a subset tag, with the numbers of the objects that name it.
struct EmbeddedSubset {
    type0: u32,
    cid_font: u32,
    descriptor: u32,
    /// Its untagged name, and the glyphs its `CIDSet` says it holds.
    font: WholeFont,
}

/// `name` without the subset tag it starts with (`ABCDEF+`); `None` when it has none.
fn untagged(name: &[u8]) -> Option<&[u8]> {
    let (tag, rest) = name.split_first_chunk::<7>()?;
    let [letters @ .., b'+'] = tag else { return None };
    (letters.iter().all(u8::is_ascii_uppercase) && !rest.is_empty()).then_some(rest)
}

fn embedded_subsets(pdf: &Arc<Vec<u8>>) -> Option<Vec<EmbeddedSubset>> {
    /// One bit for each of the 65,536 glyph numbers.
    const MAX_CID_SET: usize = 8192;
    let doc = cos::Document::open(pdf.clone()).ok()?;
    let read = |r: cos::ObjRef, found: &cos::Object| {
        let type0 = found.as_dict().filter(|d| d.name(b"Subtype") == Some(b"Type0".as_slice()))?;
        let cid_ref = type0.get(b"DescendantFonts")?.as_array()?.first()?.as_ref()?;
        let cid_font = doc.get(cid_ref);
        let descriptor_ref = cid_font.as_dict()?.reference(b"FontDescriptor")?;
        let descriptor = doc.get(descriptor_ref);
        let descriptor = descriptor.as_dict()?;
        let name = untagged(descriptor.name(b"FontName")?)?.to_vec();
        let cid_set = doc.get(descriptor.reference(b"CIDSet")?);
        let cos::Object::Stream(cid_set) = &*cid_set else { return None };
        let glyphs = cid_set.decoded_within(MAX_CID_SET).ok()?.iter().map(|b| b.count_ones()).sum();
        Some(EmbeddedSubset { type0: r.num, cid_font: cid_ref.num, descriptor: descriptor_ref.num, font: WholeFont { name, glyphs } })
    };
    Some(doc.scan_objects().filter_map(|(r, found)| read(r, &found)).collect())
}

/// `pdf` as krilla wrote it, with no subset tag on the names of the fonts that hold all their glyphs,
/// and no `CIDSet`, which only a subset has. The names change in place, padded with spaces, so the
/// cross-reference table still fits.
pub(crate) fn drop_subset_tags(pdf: Vec<u8>, font_use: &FontUse, warnings: &mut Vec<String>) -> Vec<u8> {
    if font_use.whole.is_empty() {
        return pdf;
    }
    let pdf = Arc::new(pdf);
    let edits = (|| {
        let xref = Xref::read(&pdf)?;
        let mut edits = Vec::new();
        for f in embedded_subsets(&pdf)?.iter().filter(|f| font_use.whole.contains(&f.font)) {
            edits.push(untag_edit(&pdf, &xref, f.type0, b"/BaseFont")?);
            edits.push(untag_edit(&pdf, &xref, f.cid_font, b"/BaseFont")?);
            edits.push(untag_edit(&pdf, &xref, f.descriptor, b"/FontName")?);
            edits.push(cid_set_edit(&pdf, &xref, f.descriptor)?);
        }
        Some(edits)
    })();
    let mut out = Arc::unwrap_or_clone(pdf);
    match edits {
        Some(edits) if !edits.is_empty() => {
            for (range, bytes) in edits {
                if let Some(at) = out.get_mut(range).filter(|at| at.len() == bytes.len()) {
                    at.copy_from_slice(&bytes);
                }
            }
        }
        _ => warnings.push("the fonts embedded whole keep a subset tag in their names: the file's font objects couldn't be read".into()),
    }
    out
}

/// The bytes to write over the name after `key` in object `id` to take its subset tag off.
fn untag_edit(pdf: &[u8], xref: &Xref, id: u32, key: &[u8]) -> Option<(Range<usize>, Vec<u8>)> {
    let body = object(pdf, xref, usize::try_from(id).ok()?)?;
    let after = find(pdf.get(..body.end)?, key, body.start)? + key.len();
    let slash = after + pdf.get(after..body.end)?.iter().position(|b| !b.is_ascii_whitespace())?;
    let (b'/', name) = pdf.get(slash..body.end)?.split_first()? else { return None };
    let len = name.iter().position(|b| b.is_ascii_whitespace() || b"()<>[]{}/%".contains(b))?;
    let mut bytes = untagged(name.get(..len)?)?.to_vec();
    bytes.resize(len, b' ');
    Some((slash + 1..slash + 1 + len, bytes))
}

/// The spaces to write over the `CIDSet` entry of font descriptor `id`.
fn cid_set_edit(pdf: &[u8], xref: &Xref, id: u32) -> Option<(Range<usize>, Vec<u8>)> {
    let key = b"/CIDSet";
    let body = object(pdf, xref, usize::try_from(id).ok()?)?;
    let start = find(pdf.get(..body.end)?, key, body.start)?;
    let entry = pdf.get(start + key.len()..body.end)?;
    // A reference: `12 0 R`.
    let len = key.len() + entry.iter().position(|b| *b == b'R')? + 1;
    Some((start..start + len, vec![b' '; len]))
}
