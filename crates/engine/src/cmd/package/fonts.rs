//! The fonts of a package: what is known of each, whether its file may be passed on, and the
//! copies in `Document Fonts`.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use designcraft_compose::Cache;
use designcraft_doc::Document;
use designcraft_fonts::{FaceRef, FontDb, FontFace, FontSource};
use serde_json::{Value, json};

use super::content::{Used, drawn_faces};
use super::names::{Taken, font_file_name, safe_file_name, unique_name};
use super::output::OutputRoot;
use crate::Result;
use crate::cmd::fonts::describe_fonts;
use crate::cmd::links::facts::FileFacts;

/// What the licence bits of a font's OS/2 table say about passing its file on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Licence {
    Ok,
    Restricted,
    BitmapOnly,
    /// The font has no OS/2 table.
    NotStated,
    /// The font is missing.
    Unknown,
}

impl Licence {
    fn of(face: &FontFace) -> Self {
        if face.fs_type().is_none() {
            Licence::NotStated
        } else if face.restricted_licence() {
            Licence::Restricted
        } else if face.bitmap_only() {
            Licence::BitmapOnly
        } else {
            Licence::Ok
        }
    }

    fn id(self) -> &'static str {
        match self {
            Licence::Ok => "ok",
            Licence::Restricted => "restricted",
            Licence::BitmapOnly => "bitmapOnly",
            Licence::NotStated => "notStated",
            Licence::Unknown => "unknown",
        }
    }
}

/// What becomes of a font's file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Copied {
    Yes,
    Bundled,
    Restricted,
    BitmapOnly,
    NoFile,
    Missing,
    /// Why it was not.
    No(String),
    /// Copy Fonts is off.
    Off,
}

impl Copied {
    fn id(&self) -> &'static str {
        match self {
            Copied::Yes => "copied",
            Copied::Bundled => "bundled",
            Copied::Restricted => "restricted",
            Copied::BitmapOnly => "bitmapOnly",
            Copied::NoFile => "noFile",
            Copied::Missing => "missing",
            Copied::No(_) => "notCopied",
            Copied::Off => "off",
        }
    }

    /// What the report says after the font's name.
    pub(super) fn words(&self) -> String {
        match self {
            Copied::Yes => "copied".into(),
            Copied::Bundled => "included with DesignCraft".into(),
            Copied::Restricted => "not copied: its licence doesn't allow it".into(),
            Copied::BitmapOnly => "not copied: its licence allows bitmaps only".into(),
            Copied::NoFile => "not copied: no font file".into(),
            Copied::Missing => "MISSING".into(),
            Copied::No(why) => format!("not copied: {why}"),
            Copied::Off => "not copied: Copy Fonts is off".into(),
        }
    }

    /// Whether the package lacks a font it was to hold.
    fn lacks(&self) -> bool {
        !matches!(self, Copied::Yes | Copied::Bundled | Copied::Off)
    }
}

/// A face that draws text: one found by name, or one a composed line holds.
#[derive(Clone)]
pub(super) enum Face {
    Named(Arc<FontFace>),
    Drawn(FaceRef),
}

impl std::ops::Deref for Face {
    type Target = FontFace;
    fn deref(&self) -> &FontFace {
        match self {
            Face::Named(face) => face,
            Face::Drawn(face) => face,
        }
    }
}

/// A font of a document's inventory.
#[derive(Clone)]
pub(super) struct FontRow {
    pub(super) family: String,
    pub(super) style: String,
    status: &'static str,
    source: Option<&'static str>,
    uses: BTreeSet<&'static str>,
    pub(super) licence: Licence,
    pub(super) copied: Copied,
    /// The style that stands in for one the family lacks.
    instead: Option<String>,
    /// The face that draws the text; `None` for a missing font and one a placed PDF names.
    face: Option<Face>,
}

impl FontRow {
    fn of(family: &str, style: &str, face: Face, copy: bool) -> Self {
        let licence = Licence::of(&face);
        // Checked here, and once more when it is copied: an agent's folders can change.
        let refused = match &face.source {
            FontSource::Document(from) => crate::file_access::check_read(from).err(),
            _ => None,
        };
        let copied = match (&face.source, licence) {
            (FontSource::Bundled, _) => Copied::Bundled,
            (FontSource::Memory, _) => Copied::NoFile,
            (_, Licence::Restricted) => Copied::Restricted,
            (_, Licence::BitmapOnly) => Copied::BitmapOnly,
            _ if !copy => Copied::Off,
            _ => refused.map_or(Copied::Yes, Copied::No),
        };
        let status = match copied {
            Copied::Restricted | Copied::BitmapOnly => "protected",
            Copied::NoFile => "incomplete",
            _ => "ok",
        };
        let source = match face.source {
            FontSource::Bundled => "bundled",
            FontSource::Installed(_) => "installed",
            FontSource::Document(_) | FontSource::DocumentContents(_) => "document",
            FontSource::Memory => "added",
        };
        // The fonts of the application come with it, whatever their bits say.
        let licence = if matches!(face.source, FontSource::Bundled) { Licence::Ok } else { licence };
        FontRow {
            family: family.to_owned(),
            style: style.to_owned(),
            status,
            source: Some(source),
            uses: BTreeSet::new(),
            licence,
            copied,
            instead: None,
            face: Some(face),
        }
    }

    pub(super) fn is_fallback(&self) -> bool {
        self.uses.contains("fallback")
    }

    pub(super) fn is_in_placed_pdf(&self) -> bool {
        self.uses.contains("placedPdf")
    }

    /// Whether it is set in text; the others only draw characters another font lacks, or are
    /// named in a placed file.
    pub(super) fn is_named(&self) -> bool {
        !self.is_fallback() && !self.is_in_placed_pdf()
    }

    pub(super) fn json(&self) -> Value {
        json!({
            "family": self.family, "style": self.style, "status": self.status, "source": self.source, "uses": self.uses,
            "licence": self.licence.id(), "copy": self.copied.id(), "problem": self.status != "ok", "instead": self.instead,
        })
    }

    /// Its line in the report, without the indent.
    pub(super) fn line(&self) -> String {
        let mut line = format!("{} {}", self.family, self.style).trim_end().to_owned();
        if let Some(instead) = &self.instead {
            line += &format!(" — its style is missing, {instead} is used");
        }
        if self.is_in_placed_pdf() {
            return line + if self.status == "missing" { " — MISSING" } else { " — installed; not copied" };
        }
        line += &format!(" — {}", self.copied.words());
        if self.licence == Licence::NotStated {
            line += "; licence not stated";
        }
        line
    }

    /// The warning about it when the package lacks it.
    pub(super) fn warning(&self) -> Option<String> {
        if self.is_in_placed_pdf() {
            return None;
        }
        self.copied.lacks().then(|| match &self.copied {
            Copied::Missing => format!("the font {} {} is missing", self.family, self.style),
            other => format!("the font {} {} was {}", self.family, self.style, other.words()),
        })
    }

    /// What the font file's copy is told by ([`FontCopies::holds`]) and its size, when it is to be
    /// copied.
    pub(super) fn to_copy(&self) -> Option<(String, u64)> {
        let face = self.face.as_ref().filter(|_| self.copied == Copied::Yes)?;
        Some((crate::asset_io::content_hash(face.data()), face.data().len() as u64))
    }

    /// The file it comes from.
    pub(super) fn file(&self) -> Option<&Path> {
        match &self.face.as_ref()?.source {
            FontSource::Installed(p) | FontSource::Document(p) => Some(p),
            _ => None,
        }
    }
}

/// The fonts of `d`: those its text in `used` is set in (missing ones first), those that draw
/// characters these lack, and those the placed PDFs of `placed` name but do not hold.
pub(super) fn rows(d: &Document, cache: &Cache, used: &Used, placed: &[Arc<FileFacts>], copy: bool) -> Vec<FontRow> {
    let db = FontDb::global().scoped(d.font_scope);
    let (tally, uses) = used.fonts(d, cache);
    let mut rows = Vec::new();
    let mut named = Vec::new();
    for font in describe_fonts(d, tally) {
        let (family, style) = (font.family.as_str(), font.style.as_str());
        let face = db.face(family, style);
        // A missing font's text is drawn in its substitute, which isn't a fallback font.
        named.push(face.id());
        let mut row = if font.missing {
            FontRow {
                family: family.to_owned(),
                style: style.to_owned(),
                status: "missing",
                source: None,
                uses: BTreeSet::new(),
                licence: Licence::Unknown,
                copied: Copied::Missing,
                instead: None,
                face: None,
            }
        } else {
            FontRow::of(family, style, Face::Named(Arc::clone(&face)), copy)
        };
        if font.style_missing {
            row.status = "substituted";
            row.instead = Some(face.style.clone());
        }
        row.uses = uses.get(&(font.family.clone(), font.style.clone())).into_iter().flatten().map(|u| u.id()).collect();
        rows.push(row);
    }
    let mut drawn: Vec<FaceRef> = Vec::new();
    for id in &used.stories {
        drawn_faces(&cache.get(d, *id, None), 0, &mut drawn);
    }
    drawn.retain(|f| !named.contains(&f.id()));
    drawn.sort_by(|a, b| (&a.family, &a.style).cmp(&(&b.family, &b.style)));
    for face in drawn {
        let mut row = FontRow::of(&face.family, &face.style, Face::Drawn(face), copy);
        row.uses.insert("fallback");
        rows.push(row);
    }
    let names: BTreeSet<&String> = placed.iter().flat_map(|f| &f.fonts).collect();
    for name in names {
        let found = db.postscript_face(name);
        rows.push(FontRow {
            family: name.clone(),
            style: String::new(),
            status: if found.is_some() { "ok" } else { "missing" },
            source: None,
            uses: BTreeSet::from(["placedPdf"]),
            licence: Licence::Unknown,
            copied: if found.is_some() { Copied::No("it belongs to a placed PDF".into()) } else { Copied::Missing },
            instead: None,
            face: None,
        });
    }
    rows
}

/// The font files copied so far into the `Document Fonts` folder at `dir`.
pub(super) struct FontCopies {
    dir: PathBuf,
    taken: Taken,
    /// By what they hold: a font two documents bring is copied once.
    copied: HashSet<String>,
    pub(super) files: Vec<PathBuf>,
}

impl FontCopies {
    pub(super) fn new(dir: PathBuf) -> Self {
        FontCopies { dir, taken: Taken::default(), copied: HashSet::new(), files: Vec::new() }
    }

    /// Whether a file with this content was copied.
    pub(super) fn holds(&self, content: &str) -> bool {
        self.copied.contains(content)
    }

    /// Copies the file of `row`'s font when it is to be copied, and records what became of it. A
    /// font that may not be read any more is left out; a copy that can't be written is an error.
    pub(super) fn copy_row(&mut self, root: &OutputRoot, row: &mut FontRow) -> Result<()> {
        if row.copied == Copied::Yes
            && let Some(face) = row.face.clone()
        {
            row.copied = self.copy(root, &face)?;
        }
        Ok(())
    }

    /// Copies the file of `face`, made when it was loaded, unless it is there already.
    pub(super) fn copy(&mut self, root: &OutputRoot, face: &FontFace) -> Result<Copied> {
        let from = match &face.source {
            FontSource::Bundled => return Ok(Copied::Bundled),
            FontSource::Memory => return Ok(Copied::NoFile),
            FontSource::Installed(p) | FontSource::Document(p) => p.clone(),
            // Named by its path in what was handed over: a file name here, not a file to read.
            FontSource::DocumentContents(name) => PathBuf::from(name),
        };
        let hash = crate::asset_io::content_hash(face.data());
        if self.copied.contains(&hash) {
            return Ok(Copied::Yes);
        }
        // A document's font file is read under the automation roots in force now; installed fonts
        // are the system's, outside any root.
        if matches!(face.source, FontSource::Document(_))
            && let Err(e) = crate::file_access::check_read(&from)
        {
            return Ok(Copied::No(e));
        }
        let name = font_file_name(safe_file_name(&from.file_name().map(|n| n.to_string_lossy()).unwrap_or_default(), "font"), face.data());
        let to = self.dir.join(unique_name(name, &mut self.taken));
        root.validate_directory(&self.dir)?;
        match &face.source {
            FontSource::DocumentContents(_) => root.write(&to, face.data())?,
            // A copied file keeps its permissions.
            _ => root.copy(&from, face.data(), &to)?,
        }
        self.copied.insert(hash);
        self.files.push(to);
        Ok(Copied::Yes)
    }
}
