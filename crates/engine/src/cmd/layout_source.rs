//! Another layout document read for its pages: File › Place puts them on the page, Import Options shows them and
//! `import.inspect` lists them.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::Arc;

use designcraft_compose::Cache;
use designcraft_doc::{Document, ItemId, ListType, SpreadRef, Storage, Story};
use designcraft_geom::Point;
use designcraft_render::{RenderOptions, Rendered, Renderer};

use super::export::{choices_shown, with_pictures_of};
use super::file_kind::FileKind;
use super::interchange::{LinkedFiles, ReadLayout, StoryWarnings, read_layout};
use super::native_links;
use crate::{EngineError, Result};

/// The largest side of a preview, in pixels.
const MAX_PREVIEW_SIDE: u32 = 4096;

/// A DesignCraft, IDML or INDD document read from its bytes without opening it. It stays as it was read, whatever becomes
/// of its file, and can be handed to another thread.
pub struct LayoutSource {
    name: String,
    path: Option<String>,
    document: Arc<Document>,
    warnings: Vec<String>,
    story_warnings: StoryWarnings,
    /// The composed text, for the previews and for the text each page shows.
    cache: Cache,
}

impl std::fmt::Debug for LayoutSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LayoutSource").field("name", &self.name).field("pages", &self.page_count()).finish()
    }
}

impl LayoutSource {
    /// Reads the document `bytes`, called `name`. `path` is the file they were read from, which its links are looked for
    /// beside; without one (bytes in a browser) its links stay as it records them.
    pub fn read(name: &str, bytes: &[u8], path: Option<&str>) -> Result<Self> {
        Self::read_with(name, bytes, path, LinkedFiles::Linked)
    }

    pub(crate) fn read_with(name: &str, bytes: &[u8], path: Option<&str>, files: LinkedFiles) -> Result<Self> {
        crate::asset_io::install();
        let file = path.map(Path::new);
        let native = match FileKind::of(name, bytes) {
            FileKind::DesignCraft => Some(super::from_bytes(bytes)?),
            // File › Open also takes a DesignCraft document whose name says INDD.
            FileKind::Indd => super::from_bytes(bytes).ok(),
            _ => None,
        };
        let ReadLayout { document, warnings, story_warnings } = match native {
            Some(document) => native_layout(document, file, files),
            None => read_layout(name, bytes, file, files)?,
        };
        if document.page_count() == 0 {
            return Err(EngineError::Other("the document has no pages".into()));
        }
        let (name, path) = (name.to_string(), path.map(str::to_string));
        Ok(LayoutSource { name, path, document: Arc::new(document), warnings, story_warnings, cache: Cache::new() })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The file it was read from.
    pub fn path(&self) -> Option<&str> {
        self.path.as_deref()
    }

    pub(crate) fn document(&self) -> &Document {
        &self.document
    }

    pub fn page_count(&self) -> usize {
        self.document.page_count()
    }

    /// The width and height of each page, in points.
    pub fn page_sizes(&self) -> Vec<(f64, f64)> {
        self.document.pages().map(|(_, _, page)| (page.width, page.height)).collect()
    }

    /// What the file as a whole lost when it was read, in English.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// Page `page` (from 0) as it is placed, on white, at most `max_side` pixels on its longer side. Linked pictures show
    /// their proxies where those are large enough. The layers chosen for a PSD are drawn for it, which can take long: call
    /// it on a thread of its own, and have `stop` say when the picture isn't wanted any more. A browser has no such
    /// thread and doesn't draw them. The error says in English why there is no preview.
    pub fn preview(&self, page: u32, max_side: u32, stop: &dyn Fn() -> bool) -> std::result::Result<Rendered, String> {
        let gone = || "the document has no such page".to_string();
        let index = page as usize;
        let (si, pi) = self.document.page_loc(index).ok_or_else(gone)?;
        let mut d = Document::clone(&self.document);
        let spread = d.spread_mut(SpreadRef::Doc(si)).ok_or_else(gone)?;
        let shown: HashSet<ItemId> = self.objects(page).into_iter().collect();
        // Hidden and not taken out: the text of the page's own frames is composed with the frames before them.
        let hidden = spread.items.iter().map(|it| it.id).filter(|id| !shown.contains(id)).collect();
        let sheet = spread.pages.get_mut(pi).ok_or_else(gone)?;
        // The parent page's objects aren't placed.
        sheet.parent = None;
        let side = sheet.width.max(sheet.height);
        if !(sheet.width > 0.0 && sheet.height > 0.0 && side.is_finite()) {
            return Err("the page has no size".into());
        }
        let scale = f64::from(max_side.clamp(1, MAX_PREVIEW_SIDE)) / side;
        let options = RenderOptions { hidden, proxies: true, ..Default::default() };
        // What doesn't print is placed too, so the preview shows it.
        let pictured = if cfg!(target_arch = "wasm32") {
            Cow::Borrowed(&d)
        } else {
            with_pictures_of(&d, &choices_shown(&d, Some(&[index]), false), stop).0
        };
        if stop() {
            return Err("the preview isn't wanted any more".into());
        }
        Renderer::new().render_page(&pictured, &self.cache, index, scale, false, &options).ok_or_else(|| "the page can't be drawn".into())
    }

    /// Where the top left of page `page` (from 0) is on its spread.
    pub(crate) fn origin(&self, page: u32) -> Option<Point> {
        self.document.page(page as usize).map(|page| page.bounds().origin())
    }

    /// The objects of page `page` (from 0) that are placed: those that show and have their centre over it. What lies wholly
    /// on the pasteboard belongs to no page.
    pub(crate) fn objects(&self, page: u32) -> Vec<ItemId> {
        let d = &self.document;
        let Some((si, pi)) = d.page_loc(page as usize) else { return Vec::new() };
        let Some(spread) = d.spreads.get(si) else { return Vec::new() };
        let Some(area) = spread.pages.get(pi).map(|page| page.bounds()) else { return Vec::new() };
        let mut out = Vec::new();
        for it in &spread.items {
            let b = it.bounds();
            let touches = b.x0 <= area.x1 && b.x1 >= area.x0 && b.y0 <= area.y1 && b.y1 >= area.y0;
            let shows = !it.hidden && d.layer(it.layer).is_none_or(|layer| layer.visible);
            if shows && touches && spread.page_at_x(b.center().x) == Some(pi) {
                out.push(it.id);
            }
        }
        out
    }

    /// What was lost of the text in the objects `ids`, in English.
    pub(crate) fn warnings_of(&self, ids: &[ItemId]) -> Vec<String> {
        if self.story_warnings.is_empty() {
            return Vec::new();
        }
        let d = &self.document;
        let mut stories = BTreeSet::new();
        for it in ids.iter().filter_map(|id| d.item(*id)) {
            it.walk(&mut |i| stories.extend(i.text_frame().map(|frame| frame.story)));
        }
        let anchored: Vec<_> = stories.iter().filter_map(|id| d.story(*id)).flat_map(|story| d.anchored_stories(story).into_keys()).collect();
        stories.extend(anchored);
        stories.iter().filter_map(|id| self.story_warnings.get(id)).flatten().cloned().collect()
    }

    /// The document to copy the objects `ids` of one page from. Of text that also runs through other frames it holds what
    /// the frames among `ids` show, so that each page brings its own part and not the start of the story.
    pub(crate) fn for_objects(&self, ids: &[ItemId]) -> Arc<Document> {
        let (mut frames, mut stories) = (HashSet::new(), BTreeSet::new());
        for it in ids.iter().filter_map(|id| self.document.item(*id)) {
            it.walk(&mut |i| {
                if let Some(frame) = i.text_frame() {
                    frames.insert(i.id);
                    stories.insert(frame.story);
                }
            });
        }
        let threaded = stories.iter().filter_map(|id| self.document.story(*id)).filter(|story| !story.frames.iter().all(|f| frames.contains(f)));
        let parts: Vec<Story> = threaded.map(|story| self.part(story, &frames)).collect();
        if parts.is_empty() {
            return Arc::clone(&self.document);
        }
        let mut out = Document::clone(&self.document);
        for part in parts {
            out.stories.insert(part.id, Arc::new(part));
        }
        Arc::new(out)
    }

    /// `story` with only the text that `frames` show.
    fn part(&self, story: &Story, frames: &HashSet<ItemId>) -> Story {
        let set = self.cache.get(&self.document, story.id, None);
        let shown = set.frames.iter().filter(|f| frames.contains(&f.frame) && !f.range.is_empty()).map(|f| f.range.clone());
        // Frames that show nothing come after the text, or before the part of it that fits nowhere.
        let rest = set.overset_at.unwrap_or(story.len());
        let mut range = shown.reduce(|a, b| a.start.min(b.start)..a.end.max(b.end)).unwrap_or(rest..rest);
        let ends_with_return = |end: usize| story.text.get(..end).is_some_and(|text| text.ends_with('\n'));
        if story.frames.last().is_some_and(|frame| frames.contains(frame)) {
            // Overset text stays with the end of the thread.
            range.end = story.len();
        } else if range.end > range.start && ends_with_return(range.end) {
            // The return before the next frame's text would leave an empty line here.
            range.end -= 1;
        }
        let continued = range.start > 0 && !ends_with_return(range.start);
        let mut part = story.extract(range);
        if continued {
            // The paragraph began in an earlier frame, and so did its indent, drop cap and bullet or number.
            part.format_para(0, |p| {
                p.para.first_line_indent = Some(0.0);
                p.para.drop_cap_lines = Some(0);
                p.para.list_type = Some(ListType::None);
            });
        }
        Story {
            id: story.id,
            frames: story.frames.clone(),
            vertical: story.vertical,
            optical_margin: story.optical_margin,
            frame_grid: story.frame_grid,
            rev: story.rev,
            ..part
        }
    }
}

/// The DesignCraft document `d`, read from `file`, with its links pointed at their files.
fn native_layout(mut d: Document, file: Option<&Path>, files: LinkedFiles) -> ReadLayout {
    let mut warnings = Vec::new();
    native_links::absolute_links(&mut d, file);
    if files != LinkedFiles::Unread {
        #[cfg(not(target_arch = "wasm32"))]
        super::interchange::resolve_packaged_links(&mut d, file);
        // The check of what the files hold is for the document the pages go into.
        native_links::resolve(&mut d, file, false);
    }
    if files == LinkedFiles::Embedded {
        for id in d.used_assets() {
            let Some(asset) = d.assets.get_mut(&id).filter(|asset| asset.storage == Storage::Linked) else { continue };
            match asset.data.load() {
                Ok(bytes) => native_links::embed(asset, bytes),
                Err(e) => warnings.push(format!("{}: {e}", asset.name)),
            }
        }
    }
    ReadLayout { document: d, warnings, story_warnings: StoryWarnings::new() }
}

#[cfg(test)]
mod tests {
    /// The interface reads a document and draws its previews on another thread.
    #[test]
    fn a_layout_can_be_handed_to_another_thread() {
        fn check<T: Send + Sync>() {}
        check::<super::LayoutSource>();
    }
}
