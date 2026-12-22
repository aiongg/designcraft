//! What a snippet file holds: the objects of a selection with the layers, styles and swatches they use. Reading one,
//! writing one, and the rules by which its objects join another document.
//!
//! There are two forms. The snippet file (`.idms`) is what other layout applications exchange; the DesignCraft form is a
//! `.designcraft` document whose first spread has the objects, which libraries and the conveyor keep.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use designcraft_doc::{Document, Item, ItemId, LayerId, SpreadRef, StoryId, StrokeType, StyleKind};
use designcraft_geom::{Point, Rect, Vec2};

use super::load_styles::{
    Asked, Conflict, Conflicts, cell_stroke_styles, compare, load_styles, named_stroke, no_style, para_stroke_styles, table_stroke_styles,
};
use super::{interchange, native_links};
use crate::Result;

/// What every message about a file that can't be read as a snippet starts with.
const NOT_A_SNIPPET: &str = "Not a snippet file";

/// The reason in `error`, one of [`SnippetSource::read`], without what such messages start with.
pub(crate) fn refused_for(error: &str) -> &str {
    error.strip_prefix(NOT_A_SNIPPET).map_or(error, |reason| reason.trim_start_matches([':', ' ']))
}
const EMPTY: &str = "the snippet is empty";

/// The extension of a snippet file.
pub const SNIPPET_EXTENSION: &str = "idms";
/// The extension of the older snippet form, which isn't read.
const OLD_EXTENSION: &str = "inds";

/// How far into a file its root element is looked for.
const SNIFF_BYTES: usize = 4096;

/// How deep into groups the layers of a snippet's objects are followed, as in every other walk that changes them.
const MAX_DEPTH: usize = 64;

/// A snippet read from its bytes, ready to be placed any number of times. Nothing of it is in a document yet.
pub struct SnippetSource {
    name: String,
    path: Option<String>,
    document: Arc<Document>,
    used: Used,
    /// The objects' union on their spread.
    bounds: Rect,
    /// The objects are measured from the origin of a spread in IDML, not from its top left.
    from_origin: bool,
    /// The file says which layers its objects are on.
    layered: bool,
    /// Read from IDML elements, so its definitions are what those keep.
    idml: bool,
    warnings: Vec<String>,
}

impl std::fmt::Debug for SnippetSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SnippetSource").field("name", &self.name).field("objects", &self.objects().len()).finish()
    }
}

impl SnippetSource {
    /// Reads the snippet `bytes`, called `name`, of either form. `path` is the file they were read from, which its links
    /// are looked for beside. The error says in English why it can't be placed.
    pub(crate) fn read(name: &str, bytes: &[u8], path: Option<&str>) -> std::result::Result<Self, String> {
        crate::asset_io::install();
        let file = path.map(Path::new);
        let refused = |reason: String| format!("{NOT_A_SNIPPET}: {reason}");
        if let Some(reason) = refusal(name, bytes) {
            return Err(refused(reason.into()));
        }
        let idml = designcraft_idml::snippet::is_snippet(bytes) || is_markup(bytes);
        let (document, from_origin, layered, warnings) = if idml {
            let read = interchange::read_snippet_file(bytes, file).map_err(refused)?;
            (read.document, read.from_origin, read.layered, read.warnings)
        } else {
            let mut document = super::from_bytes(bytes).map_err(|e| refused(e.to_string()))?;
            native_links::resolve(&mut document, file, false);
            (document, false, true, Vec::new())
        };
        let items = document.spreads.first().map(|spread| spread.items.iter().map(|it| it.bounds()));
        let bounds = items.and_then(|bounds| bounds.reduce(|a, b| a.union(b))).ok_or(EMPTY)?;
        let used = Used::of(&document).map_err(|e| refused(e.to_string()))?;
        let (name, path) = (name.to_string(), path.map(str::to_string));
        Ok(SnippetSource { name, path, document: Arc::new(document), used, bounds, from_origin, layered, idml, warnings })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The file it was read from.
    pub(crate) fn path(&self) -> Option<&str> {
        self.path.as_deref()
    }

    /// The width and height of the objects' union, in points.
    pub fn size(&self) -> (f64, f64) {
        (self.bounds.width(), self.bounds.height())
    }

    /// The objects' union where the snippet has them.
    pub(crate) fn bounds(&self) -> Rect {
        self.bounds
    }

    /// How far the objects move on spread `spread` of `d` when the top left of their union goes to `at`, or, without it,
    /// when they go where they were on their own spread. `None` when `d` has no such spread.
    pub(crate) fn offset(&self, d: &Document, spread: SpreadRef, at: Option<Point>) -> Option<Vec2> {
        let target = d.spread(spread)?;
        Some(match at {
            Some(at) => at - self.bounds.origin(),
            None if self.from_origin => Vec2::from(designcraft_idml::spread_origin(target, d.settings.facing_pages)),
            None => Vec2::ZERO,
        })
    }

    /// The part of spread `spread` of `d` the objects cover once placed there ([`Self::offset`]'s `at`).
    pub fn landing(&self, d: &Document, spread: SpreadRef, at: Option<Point>) -> Option<Rect> {
        self.offset(d, spread, at).map(|off| self.bounds + off)
    }

    pub(crate) fn document(&self) -> &Arc<Document> {
        &self.document
    }

    /// The objects, in the order they are stacked.
    pub(crate) fn objects(&self) -> Vec<ItemId> {
        objects(&self.document)
    }

    /// What the file lost when it was read, in English.
    pub(crate) fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// The names of the styles and swatches the objects use that `d` defines in another way: the objects take `d`'s.
    pub(crate) fn conflicts(&self, d: &Document) -> Vec<String> {
        let found = self.used.differing(d, &self.document);
        if found.is_empty() || !self.idml {
            return found;
        }
        // A snippet file keeps less of a definition than a document does. What this document's own definitions would be in
        // one is what the file's are compared with, so a snippet placed back where it came from has no conflicts.
        match carried(d) {
            Some(d) => self.used.differing(&d, &self.document),
            None => found,
        }
    }

    /// Gives `d`, which got copies of the objects of `src` (this snippet's document), what they use and `d` still lacks:
    /// styles, with the ones those name, and stroke styles.
    pub(crate) fn complete(&self, d: &mut Document, src: &Document) -> Result<()> {
        let mut asked = Asked::none();
        for kind in StyleKind::ALL {
            let missing = self.used.styles.iter().filter(|(k, name)| *k == kind && !d.styles.has(kind, name) && src.styles.has(kind, name));
            asked = asked.with(kind, Some(missing.map(|(_, name)| name.clone()).collect()));
        }
        load_styles(d, src, &asked, &Conflicts::all(Conflict::UseExisting))?;
        for style in &src.stroke_styles {
            if self.used.stroke_styles.contains(&style.name) && !d.stroke_styles.iter().any(|s| s.name == style.name) {
                d.stroke_styles.push(style.clone());
            }
        }
        Ok(())
    }

    /// Points the objects of `src` (this snippet's document) at layers of `d`: the one of the same name, else a new one
    /// at the top, and the `active` one where that layer is locked or the snippet names none.
    pub(crate) fn give_layers(&self, d: &mut Document, src: &mut Document, active: LayerId) -> Layers {
        let mut given = Layers::default();
        let mut map: Vec<(LayerId, LayerId)> = Vec::new();
        let mut new = Vec::new();
        let used = used_layers(src);
        for layer in src.layers.iter().filter(|layer| self.layered && used.contains(&layer.id)) {
            let to = match d.layers.iter().find(|here| here.name == layer.name) {
                Some(here) if here.locked => {
                    given.locked.push(layer.name.clone());
                    active
                }
                Some(here) => here.id,
                None => {
                    let id = LayerId(d.alloc());
                    // What was locked where it came from can still be moved here.
                    new.push(designcraft_doc::Layer { id, locked: false, ..layer.clone() });
                    given.created.push(layer.name.clone());
                    id
                }
            };
            map.push((layer.id, to));
        }
        d.layers.splice(0..0, new);
        let to = |from: LayerId| map.iter().find(|(id, _)| *id == from).map_or(active, |(_, to)| *to);
        each_item_mut(src, &mut |it| it.layer = to(it.layer));
        given
    }
}

/// What became of the layers a snippet names.
#[derive(Debug, Default)]
pub(crate) struct Layers {
    pub created: Vec<String>,
    /// Layers locked in the document, whose objects went to the active one.
    pub locked: Vec<String>,
}

/// Why the file is refused before it is read as a snippet, with the way to place it where there is one.
fn refusal(name: &str, bytes: &[u8]) -> Option<&'static str> {
    let extension = name.rsplit_once('.').map(|(_, extension)| extension);
    let head = bytes.get(..bytes.len().min(SNIFF_BYTES)).unwrap_or_default();
    let old_root = is_markup(head) && String::from_utf8_lossy(head).contains("<SnippetRoot");
    if designcraft_idml::is_idml(bytes) {
        Some("it is an IDML package. Name it .idml and choose File › Place as a layout page")
    } else if old_root || extension.is_some_and(|e| e.eq_ignore_ascii_case(OLD_EXTENSION)) {
        Some("it is in the older snippet format. Save it again as .idms in the application it comes from")
    } else if !designcraft_idml::snippet::is_snippet(bytes) && designcraft_idml::is_icml(bytes) {
        Some("it holds the text of a story (ICML), not objects")
    } else {
        None
    }
}

/// Whether the file `bytes`, called `name`, is a snippet or says it is one. A DesignCraft document isn't, though its first
/// spread can be placed as one.
pub(crate) fn is_snippet_file(name: &str, bytes: &[u8]) -> bool {
    let named = name.rsplit_once('.').is_some_and(|(_, e)| e.eq_ignore_ascii_case(SNIPPET_EXTENSION) || e.eq_ignore_ascii_case(OLD_EXTENSION));
    named || designcraft_idml::snippet::is_snippet(bytes)
}

/// Whether `bytes` start as an XML document does.
fn is_markup(bytes: &[u8]) -> bool {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    bytes.starts_with(&[0xFE, 0xFF]) || bytes.starts_with(&[0xFF, 0xFE]) || bytes.trim_ascii_start().starts_with(b"<")
}

/// The snippet file of the objects on the first spread of `clip`, a document made for them, and what it doesn't keep.
pub(crate) fn snippet_file(clip: Document) -> Result<(Vec<u8>, Vec<String>)> {
    let used = Used::of(&clip)?;
    let clip = only_used(clip, &used);
    let (mut notes, mut endnotes) = (0usize, 0usize);
    for story in clip.stories.values() {
        notes = notes.saturating_add(story.editorial.len());
        endnotes = endnotes.saturating_add(story.endnotes.len());
    }
    let (bytes, mut warnings) = interchange::snippet_file_bytes(&clip)?;
    if notes > 0 {
        warnings.push(format!("editorial notes are not written to a snippet: {notes}"));
    }
    if endnotes > 0 {
        warnings.push(format!("endnotes are not written to a snippet: {endnotes}"));
    }
    Ok((bytes, warnings))
}

/// `clip` with only the layers, styles and swatches its objects use, and without what belongs to its document.
fn only_used(mut clip: Document, used: &Used) -> Document {
    let layers = used_layers(&clip);
    if clip.layers.iter().any(|layer| layers.contains(&layer.id)) {
        clip.layers.retain(|layer| layers.contains(&layer.id));
    }
    let styles = clip.styles_mut();
    let keep = |kind: StyleKind, name: &str| kind.is_builtin(name) || used.has_style(kind, name);
    styles.paragraph.retain(|s| keep(StyleKind::Paragraph, &s.name));
    styles.character.retain(|s| keep(StyleKind::Character, &s.name));
    styles.object.retain(|s| keep(StyleKind::Object, &s.name));
    styles.cell.retain(|s| keep(StyleKind::Cell, &s.name));
    styles.table.retain(|s| keep(StyleKind::Table, &s.name));
    styles.groups = Default::default();
    clip.swatches.retain(|s| s.name.starts_with('[') || used.swatches.contains(&s.name));
    clip.stroke_styles.retain(|s| used.stroke_styles.contains(&s.name));
    clip.conditions.retain(|c| used.conditions.contains(&c.name));
    clip.inks.inks.retain(|ink| designcraft_doc::is_process_ink(&ink.name) || used.swatches.contains(&ink.name));
    clip.color_profiles = Default::default();
    clip.color_groups.clear();
    clip.articles.clear();
    clip.tocs.clear();
    clip.toc_styles.clear();
    clip.hyphenation_exceptions.clear();
    clip
}

/// The styles and swatches of `d` as a snippet file keeps them. `None` when they can't be written.
fn carried(d: &Document) -> Option<Document> {
    let mut bare = d.clone();
    bare.stories.clear();
    bare.assets.clear();
    bare.hyperlinks.clear();
    bare.bookmarks.clear();
    bare.articles.clear();
    bare.tocs.clear();
    bare.endnote_story = None;
    bare.settings.primary_story = None;
    for spread in bare.spreads.iter_mut().chain(&mut bare.parents) {
        Arc::make_mut(spread).items.clear();
    }
    let (bytes, _) = designcraft_idml::snippet::snippet_from_items(&bare, &Default::default()).ok()?;
    interchange::read_snippet_file(&bytes, None).ok().map(|read| read.document)
}

/// The names of what the objects of a snippet use.
#[derive(Debug, Default)]
struct Used {
    styles: Vec<(StyleKind, String)>,
    swatches: BTreeSet<String>,
    stroke_styles: BTreeSet<String>,
    conditions: BTreeSet<String>,
}

impl Used {
    /// What the objects on the first spread of `d` use, with their text and what the styles are built from.
    fn of(d: &Document) -> Result<Used> {
        let ids = objects(d);
        // What copying the objects into a document without any styles and swatches brings there.
        let mut bare = d.clone();
        let styles = bare.styles_mut();
        styles.paragraph.retain(|s| s.name == no_style(StyleKind::Paragraph));
        styles.character.retain(|s| s.name == no_style(StyleKind::Character));
        styles.object.retain(|s| s.name == no_style(StyleKind::Object));
        styles.cell.retain(|s| s.name == no_style(StyleKind::Cell));
        styles.table.retain(|s| s.name == no_style(StyleKind::Table));
        bare.swatches.clear();
        bare.stroke_styles.clear();
        bare.conditions.clear();
        super::layout::adopt_styles(&mut bare, d, &ids)?;
        bare.adopt_styles_and_swatches(d, &ids);
        let mut styles = Vec::new();
        for kind in StyleKind::ALL {
            styles.extend(bare.styles.names(kind).into_iter().filter(|name| *name != no_style(kind)).map(|name| (kind, name.to_string())));
        }
        let mut stroke_styles: BTreeSet<String> = bare.stroke_styles.iter().map(|s| s.name.clone()).collect();
        stroke_styles.extend(strokes_of_objects(d));
        stroke_styles.extend(strokes_of_styles(&bare));
        let swatches = bare.swatches.iter().map(|s| s.name.clone()).collect();
        let conditions = bare.conditions.iter().map(|c| c.name.clone()).collect();
        Ok(Used { styles, swatches, stroke_styles, conditions })
    }

    fn has_style(&self, kind: StyleKind, name: &str) -> bool {
        self.styles.iter().any(|(k, n)| *k == kind && n == name)
    }

    /// The names among these that `mine` and `theirs` both define, in different ways. A hidden swatch comes in under
    /// another name, so it is none of them.
    fn differing(&self, mine: &Document, theirs: &Document) -> Vec<String> {
        let mut out = Vec::new();
        for name in &self.swatches {
            if let (Some(here), Some(there)) = (mine.swatch(name), theirs.swatch(name))
                && !there.hidden
                && here.value != there.value
            {
                out.push(name.clone());
            }
        }
        for (kind, name) in &self.styles {
            let same = compare(&mine.styles, &theirs.styles, *kind, name).and_then(|(same, _)| same);
            if same == Some(false) && !out.contains(name) {
                out.push(name.clone());
            }
        }
        out
    }
}

fn objects(d: &Document) -> Vec<ItemId> {
    d.spreads.first().map(|spread| spread.items.iter().map(|it| it.id).collect()).unwrap_or_default()
}

/// The stroke styles named by the objects of the snippet `d`, by their text and its tables.
fn strokes_of_objects(d: &Document) -> BTreeSet<String> {
    let mut kinds: Vec<&StrokeType> = Vec::new();
    let mut names: BTreeSet<String> = BTreeSet::new();
    for it in d.spreads.iter().take(1).flat_map(|spread| &spread.items) {
        it.walk(&mut |i| kinds.push(&i.stroke.kind));
    }
    for (_, it) in d.anchored_items() {
        kinds.push(&it.stroke.kind);
    }
    super::fonts::for_each_story(d, &mut |story| {
        names.extend(story.paras.iter().flat_map(|p| para_stroke_styles(&p.para)).cloned());
        for table in story.tables.values() {
            let options = &table.options;
            let edges = table.cells.iter().flat_map(|cell| &cell.strokes).chain(options.borders.iter().flatten()).chain([&options.border]);
            let between = options.row_strokes.iter().chain(&options.column_strokes).flat_map(|s| [&s.first_stroke, &s.next_stroke]);
            names.extend(edges.chain(between).filter_map(|edge| named_stroke(&edge.kind)).cloned());
        }
    });
    names.extend(kinds.into_iter().filter_map(named_stroke).cloned());
    names
}

/// The stroke styles the object, cell and table styles of `d` name.
fn strokes_of_styles(d: &Document) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = BTreeSet::new();
    let styles = &d.styles;
    names.extend(styles.object.iter().filter_map(|s| named_stroke(&s.stroke.as_ref()?.kind)).cloned());
    names.extend(styles.cell.iter().flat_map(cell_stroke_styles).cloned());
    names.extend(styles.table.iter().flat_map(table_stroke_styles).cloned());
    names
}

/// The layers the objects of the snippet `d` are on, those anchored in text included.
fn used_layers(d: &Document) -> Vec<LayerId> {
    let mut layers = Vec::new();
    let mut add = |id: LayerId| {
        if !layers.contains(&id) {
            layers.push(id);
        }
    };
    for it in d.spreads.iter().take(1).flat_map(|spread| &spread.items) {
        it.walk(&mut |i| add(i.layer));
    }
    for (_, it) in d.anchored_items() {
        add(it.layer);
    }
    layers
}

/// Changes every object of the snippet `d`: those on its first spread, those anchored in text, and the members of groups.
fn each_item_mut(d: &mut Document, f: &mut impl FnMut(&mut Item)) {
    fn walk(it: &mut Item, f: &mut impl FnMut(&mut Item), depth: usize) {
        f(it);
        if depth < MAX_DEPTH
            && let Some(kids) = it.children_mut()
        {
            for kid in kids {
                walk(Arc::make_mut(kid), f, depth + 1);
            }
        }
    }
    if let Some(spread) = d.spreads.first_mut() {
        for it in &mut Arc::make_mut(spread).items {
            walk(Arc::make_mut(it), f, 0);
        }
    }
    let stories: Vec<StoryId> = d.stories.keys().copied().collect();
    for id in stories {
        let Some(story) = d.story_mut(id) else { continue };
        let mut anchored = |text: &mut designcraft_doc::Story| {
            for object in &mut text.objects {
                walk(&mut Arc::make_mut(object).item, f, 0);
            }
        };
        story.for_each_text_mut(&mut anchored);
        for note in &mut story.endnotes {
            Arc::make_mut(note).text.for_each_text_mut(&mut anchored);
        }
    }
}

/// The name a snippet file of the selected objects gets unless the user gives another: the first object's, else "Snippet".
pub fn default_name(s: &crate::Session) -> String {
    let first = s.active().and_then(|st| st.doc.item(*st.selection.items.first()?));
    let name = first.map(|it| it.name.trim()).filter(|name| !name.is_empty());
    // A name with a separator in it would be a path.
    let clean = |name: &str| name.chars().map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { '-' } else { c }).take(80).collect::<String>();
    name.map(clean).map(|name| name.trim_matches(['.', ' ']).to_string()).filter(|name| !name.is_empty()).unwrap_or_else(|| "Snippet".into())
}

/// The font families the text of `stories` is set in that aren't installed.
pub(crate) fn missing_fonts(d: &Document, stories: impl Iterator<Item = StoryId>) -> Vec<String> {
    let mut used = super::fonts::FontTally::new();
    for story in stories.filter_map(|id| d.story(id)) {
        story.for_each_text(&mut |text| super::fonts::tally_range(d, text, 0..text.text.len(), &mut used));
    }
    let db = designcraft_fonts::FontDb::global().scoped(d.font_scope);
    let mut missing: Vec<String> = Vec::new();
    for (family, _) in used.keys() {
        if !db.has_family(family) && !missing.contains(family) {
            missing.push(family.clone());
        }
    }
    missing
}
