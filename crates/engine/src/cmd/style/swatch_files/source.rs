//! The swatches of a file, read without opening it: no document in the session, and no fonts, links or
//! other files.

use std::collections::{HashMap, HashSet};

use craft_file_formats::Format;
use designcraft_color::ase::{self, AseSkip};
use designcraft_color::swatch::MAX_TINT_DEPTH;
use designcraft_doc::{ColorGroup, Document, MAX_GROUP_NAME};

use super::{Result, Swatch, SwatchValue, Value, bad, json, str_param};
use crate::cmd::file::{DOCUMENT_SNIFF_BYTES, base64_decode, from_bytes, spots_of};

/// The longest swatch exchange file that is read.
const MAX_ASE_BYTES: u64 = 32 << 20;
/// The most pages of a PDF searched for spot colours.
const MAX_PDF_PAGES: usize = 32;
/// The most swatches taken from a document.
const MAX_SWATCHES: usize = ase::MAX_ENTRIES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    /// A swatch exchange file.
    Ase,
    Document,
    /// A PDF, which gives its spot colours. An `.ai` file is one when it was saved with PDF content.
    Graphics,
}

impl SourceKind {
    pub fn id(self) -> &'static str {
        match self {
            SourceKind::Ase => "ase",
            SourceKind::Document => "document",
            SourceKind::Graphics => "graphics",
        }
    }
}

/// The swatches and colour groups of a file. Every tint has its base among them and every gradient stop
/// its swatch, and names are unique.
#[derive(Clone, Debug)]
pub struct SwatchSource {
    pub kind: SourceKind,
    /// The file's name, empty when it isn't known.
    pub file: String,
    /// All of them, also the special and the unnamed ones that others are made from. The ones to choose
    /// from are [`SwatchSource::offered`].
    pub swatches: Vec<Swatch>,
    /// With the names of offered swatches, each in one group at most.
    pub groups: Vec<ColorGroup>,
    /// The colours that can't be read: name and reason.
    pub skipped: Vec<(String, &'static str)>,
    pub warnings: Vec<String>,
}

impl SwatchSource {
    /// The swatches that can be loaded, in the file's order.
    pub fn offered(&self) -> Vec<String> {
        self.swatches.iter().filter(|w| self.offers(w)).map(|w| w.name.clone()).collect()
    }

    fn offers(&self, w: &Swatch) -> bool {
        offers(self.kind, w)
    }

    pub(super) fn skipped_json(&self) -> Vec<Value> {
        self.skipped.iter().map(|(name, reason)| json!({"name": name, "reason": reason})).collect()
    }
}

fn offers(kind: SourceKind, w: &Swatch) -> bool {
    match kind {
        SourceKind::Ase | SourceKind::Graphics => true,
        SourceKind::Document => !w.hidden && !w.locked && !w.is_special(),
    }
}

/// Reads the file that the parameters of command `id` give: `path`, or `base64` with its `name`.
pub fn read_source(id: &str, p: &Value) -> Result<SwatchSource> {
    let given = |key: &str| p.get(key).filter(|v| !v.is_null());
    let (bytes, name) = match (given("path"), given("base64")) {
        (Some(Value::String(path)), None) => (read_path(path).map_err(|e| bad(id, e))?, path.as_str()),
        (None, Some(Value::String(b))) => (Some(base64_decode(b)), str_param(p, "name").unwrap_or_default()),
        (Some(_), Some(_)) => return Err(bad(id, "give `path` or `base64`, not both")),
        (None, None) => return Err(bad(id, "give `path` or `base64`")),
        _ => return Err(bad(id, "`path` and `base64` must be text")),
    };
    let file = file_name(name);
    let Some(bytes) = bytes.filter(|b| recognized(name, b)) else {
        let what = if file.is_empty() { "this".to_string() } else { format!("`{file}`") };
        return Err(bad(id, format!("{what} isn't a swatch file or a document DesignCraft can read")));
    };
    if bytes.starts_with(ase::SIGNATURE) {
        if bytes.len() as u64 > MAX_ASE_BYTES {
            return Err(bad(id, too_long()));
        }
        return from_ase(&bytes, file).map_err(|e| bad(id, e.to_string()));
    }
    if designcraft_render::is_pdf(&bytes) {
        return from_pdf(&bytes, file).map_err(|e| bad(id, e));
    }
    let doc = document(name, &bytes).map_err(|e| bad(id, e))?;
    Ok(from_document(&doc, file))
}

fn too_long() -> String {
    format!("the swatch exchange file is longer than {} MB", MAX_ASE_BYTES >> 20)
}

fn file_name(name: &str) -> String {
    std::path::Path::new(name).file_name().map_or_else(|| name.to_string(), |n| n.to_string_lossy().into_owned())
}

/// Whether the file, or the start of it, is of a kind that swatches are read from. The content decides,
/// and the name for content that says nothing.
fn recognized(name: &str, bytes: &[u8]) -> bool {
    bytes.starts_with(ase::SIGNATURE)
        || designcraft_render::is_pdf(bytes)
        || matches!(craft_file_formats::detect(name, bytes), Some(Format::DesignCraft | Format::DesignCraftJson | Format::Idml | Format::Indd))
}

/// The bytes of the file at `path`; `None` when its start shows that it is no source.
fn read_path(path: &str) -> std::result::Result<Option<Vec<u8>>, String> {
    let failed = |e: std::io::Error| format!("can't read `{path}`: {e}");
    let start = crate::io::read_capped(path, DOCUMENT_SNIFF_BYTES).map_err(failed)?;
    // What a zip package holds can be told from its end alone.
    let cut_zip = start.starts_with(b"PK") && start.len() as u64 > DOCUMENT_SNIFF_BYTES;
    if !recognized(path, &start) && !cut_zip {
        return Ok(None);
    }
    if start.starts_with(ase::SIGNATURE) {
        let bytes = crate::io::read_capped(path, MAX_ASE_BYTES).map_err(failed)?;
        return if bytes.len() as u64 > MAX_ASE_BYTES { Err(too_long()) } else { Ok(Some(bytes)) };
    }
    crate::io::read(path).map(Some).map_err(failed)
}

/// The document in `bytes`, as File > Open tells its kind.
fn document(name: &str, bytes: &[u8]) -> std::result::Result<Document, String> {
    let native = matches!(craft_file_formats::detect("", bytes), Some(Format::DesignCraft | Format::DesignCraftJson));
    match craft_file_formats::detect(name, bytes) {
        Some(Format::Idml) => from_idml(bytes),
        // A DesignCraft document can have the extension too.
        Some(Format::Indd) if !native => from_bytes(bytes).or_else(|_| {
            let converted = craft_indd::convert(bytes, &file_name(name)).map_err(|e| format!("can't convert the InDesign file: {e}"))?;
            from_idml(&converted.idml)
        }),
        _ => from_bytes(bytes).map_err(|e| e.to_string()),
    }
}

fn from_idml(bytes: &[u8]) -> std::result::Result<Document, String> {
    let read = designcraft_idml::import_idml_report_with_fonts(bytes, &|_| None, &HashMap::new(), &|_, _, _| None).map_err(|e| e.to_string())?;
    let unlisted: HashSet<String> = read.unlisted_swatches.into_iter().collect();
    let mut document = read.document;
    for w in document.swatches.iter_mut().filter(|w| unlisted.contains(&w.name)) {
        w.hidden = true;
    }
    Ok(document)
}

fn from_ase(bytes: &[u8], file: String) -> std::result::Result<SwatchSource, ase::AseError> {
    let read = ase::read(bytes)?;
    let mut names = Numbered::default();
    let mut group_names = Numbered::default();
    let mut swatches = read.loose;
    for w in &mut swatches {
        w.name = names.unique(std::mem::take(&mut w.name));
    }
    let mut groups = Vec::new();
    for mut g in read.groups {
        let name: String = g.name.chars().take(MAX_GROUP_NAME).collect();
        let name = if name.is_empty() { "Color Group".to_string() } else { name.trim_end().to_string() };
        for w in &mut g.swatches {
            w.name = names.unique(std::mem::take(&mut w.name));
        }
        groups.push(ColorGroup { name: group_names.unique(name), swatches: g.swatches.iter().map(|w| w.name.clone()).collect() });
        swatches.append(&mut g.swatches);
    }
    let reason = |r| match r {
        AseSkip::Model => "unsupported color model",
        AseSkip::Value => "invalid color value",
    };
    let skipped = read.skipped.into_iter().map(|s| (s.name, reason(s.reason))).collect();
    Ok(SwatchSource { kind: SourceKind::Ase, file, swatches, groups, skipped, warnings: Vec::new() })
}

/// The spot colours that the pages of a PDF paint with. The first page to use an ink defines it.
fn from_pdf(bytes: &[u8], file: String) -> std::result::Result<SwatchSource, String> {
    let Some(pages) = designcraft_render::pdf_page_count(bytes) else {
        let why = if designcraft_render::pdf_needs_password(bytes) { "it opens only with a password" } else { "the PDF is damaged" };
        return Err(format!("can't read `{file}`: {why}"));
    };
    let mut warnings: Vec<String> = Vec::new();
    let mut names = HashSet::new();
    let mut swatches = Vec::new();
    for page in 0..pages.min(MAX_PDF_PAGES) {
        let (spots, more) = spots_of(&file, bytes, u32::try_from(page).unwrap_or(u32::MAX));
        for w in more {
            if !warnings.contains(&w) {
                warnings.push(w);
            }
        }
        for spot in spots {
            if names.insert(spot.name.clone()) {
                let value = spot.color.swatch_value();
                swatches.push(Swatch {
                    name: spot.name,
                    value,
                    locked: false,
                    named: true,
                    hidden: false,
                    overprint: false,
                    imported: false,
                    mixed: None,
                });
            }
        }
    }
    if pages > MAX_PDF_PAGES {
        warnings.push(format!("only the first {MAX_PDF_PAGES} of the PDF's {pages} pages were searched for spot colors"));
    }
    if swatches.is_empty() {
        let none = std::iter::once("no spot colors in this file".to_string());
        return Err(none.chain(warnings).collect::<Vec<_>>().join("; "));
    }
    Ok(SwatchSource { kind: SourceKind::Graphics, file, swatches, groups: Vec::new(), skipped: Vec::new(), warnings })
}

/// The names one file has given. A name already given gets the first free number ("Red 2").
#[derive(Default)]
struct Numbered {
    taken: HashSet<String>,
    /// The last number tried for each repeated name.
    last: HashMap<String, usize>,
}

impl Numbered {
    fn unique(&mut self, base: String) -> String {
        if self.taken.insert(base.clone()) {
            return base;
        }
        // Each pass tries the next number, and only finitely many names are taken.
        let n = self.last.entry(base.clone()).or_insert(1);
        loop {
            *n += 1;
            let name = format!("{base} {n}");
            if self.taken.insert(name.clone()) {
                return name;
            }
        }
    }
}

fn from_document(d: &Document, file: String) -> SwatchSource {
    let kind = SourceKind::Document;
    let (mut swatches, skipped) = sound(&d.swatches);
    let mut warnings = Vec::new();
    let offered = swatches.iter().filter(|w| offers(kind, w)).count();
    if offered > MAX_SWATCHES {
        let mut seen = 0;
        // The rest stay as unnamed colours do: they come along where one of the first is made from them.
        for w in swatches.iter_mut().filter(|w| offers(kind, w)) {
            seen += 1;
            w.hidden = seen > MAX_SWATCHES;
        }
        warnings.push(format!("the document has {offered} swatches: only the first {MAX_SWATCHES} are read"));
    }
    let mut free: HashSet<&str> = swatches.iter().filter(|w| offers(kind, w)).map(|w| w.name.as_str()).collect();
    let mut groups = Vec::new();
    for g in &d.color_groups {
        let members: Vec<String> = g.swatches.iter().filter(|n| free.remove(n.as_str())).cloned().collect();
        if !members.is_empty() {
            groups.push(ColorGroup { name: g.name.clone(), swatches: members });
        }
    }
    SwatchSource { kind, file, swatches, groups, skipped, warnings }
}

/// The swatches of a document that another one can take, and the ones it can't, with the reason: a
/// damaged file can hold numbers no colour has, one name twice, and tints and stops of swatches that
/// aren't there.
fn sound(list: &[Swatch]) -> (Vec<Swatch>, Vec<(String, &'static str)>) {
    let mut skipped = Vec::new();
    let mut by_name: HashMap<&str, &Swatch> = HashMap::new();
    let mut unique = Vec::new();
    for w in list {
        let broken = match &w.value {
            SwatchValue::Color { color, .. } | SwatchValue::Paper { color } => !finite(color),
            SwatchValue::Tint { tint, .. } => !(0.0..=1.0).contains(tint),
            SwatchValue::Gradient { gradient } => {
                gradient.stops.len() < 2
                    || !gradient.stops.iter().all(|s| finite(&s.color) && s.offset.is_finite() && s.opacity.is_finite() && s.midpoint.is_finite())
            }
            SwatchValue::None | SwatchValue::Registration => false,
        };
        if w.name.is_empty() {
            skipped.push((String::new(), "it has no name"));
        } else if broken {
            skipped.push((w.name.clone(), "invalid color value"));
        } else if by_name.contains_key(w.name.as_str()) {
            skipped.push((w.name.clone(), "another swatch of the file has its name"));
        } else {
            by_name.insert(&w.name, w);
            unique.push(w);
        }
    }
    // The end of a tint's bases, when that is a colour.
    let colored = |name: &str| {
        let mut w = *by_name.get(name)?;
        for _ in 0..=MAX_TINT_DEPTH {
            match &w.value {
                SwatchValue::Tint { base, .. } => w = *by_name.get(base.as_str())?,
                SwatchValue::Gradient { .. } | SwatchValue::None => return None,
                SwatchValue::Color { .. } | SwatchValue::Paper { .. } | SwatchValue::Registration => return Some(()),
            }
        }
        None
    };
    let mut out = Vec::new();
    for w in unique {
        if matches!(w.value, SwatchValue::Tint { .. }) && colored(&w.name).is_none() {
            skipped.push((w.name.clone(), "the swatch it is a tint of is missing"));
            continue;
        }
        let mut w = w.clone();
        w.locked = w.is_special();
        // The graphic that defines it there isn't placed here.
        w.imported = false;
        let spot = |n: &str| by_name.get(n).is_some_and(|w| w.is_spot_color());
        if w.mixed.as_ref().is_some_and(|m| m.check(&spot).is_err()) {
            w.mixed = None;
        }
        if let SwatchValue::Gradient { gradient } = &mut w.value {
            for stop in &mut gradient.stops {
                stop.swatch = stop.swatch.take().filter(|n| colored(n).is_some());
            }
        }
        out.push(w);
    }
    (out, skipped)
}

fn finite(c: &designcraft_color::Color) -> bool {
    use designcraft_color::Color;
    match *c {
        Color::Cmyk { c, m, y, k } => [c, m, y, k].iter().all(|v| v.is_finite()),
        Color::Rgb { r, g, b } => [r, g, b].iter().all(|v| v.is_finite()),
        Color::Gray { k } => k.is_finite(),
        Color::Lab { l, a, b } => [l, a, b].iter().all(|v| v.is_finite()),
    }
}
