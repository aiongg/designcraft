//! File › Place of pages of other layout documents: each lands as a group of the objects on it, at its own size, at once
//! or from the place cursor.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

use designcraft_doc::{PlacedPage, Selection, SpreadRef};
use designcraft_geom::{Affine, Point, Rect, Vec2};
use serde_json::{Value, json};

use super::place::{
    Source, advance_place_cursor, cell_target, check_cursor_room, fill_cursor, loaded_count, switch, validate_placement, with_warnings,
};
use super::place_captions::Caption;
use super::{bad, f64_or, str_param};
use crate::cmd::file_kind::FileKind;
use crate::cmd::import_param::ImportParam;
use crate::cmd::interchange::LinkedFiles;
use crate::cmd::layout_source::LayoutSource;
use crate::cmd::object::{CopiedFieldNames, CopySource, Scaling};
use crate::cmd::{bool_or, id_param, rect_param, spread_param};
use crate::{LoadedPage, LoadedPlace, Result, Session, WhenScaling};

const NOT_IN_A_FRAME: &str = "A page of a document isn't placed into a frame.";
const NO_CAPTION: &str = "A page of a document gets no caption.";

/// The pages of one document to place, none of them empty.
pub(super) struct Pages {
    pub pages: Vec<LoadedPage>,
    /// The pages asked for that have no objects, from 1.
    skipped: Vec<u32>,
    /// What the document and the pages lost, and the pages skipped.
    pub warnings: Vec<String>,
}

impl Pages {
    /// The place cursor's entries for them.
    pub(super) fn entries(self) -> impl Iterator<Item = LoadedPlace> {
        self.pages.into_iter().map(LoadedPlace::Page)
    }
}

/// `file.place` of the document `bytes`, called `name`: one page at once, or the pages `import` lists into the place
/// cursor.
pub(super) fn place_document(s: &mut Session, p: &Value, import: Option<&ImportParam>, name: &str, bytes: &[u8]) -> Result<Value> {
    const ID: &str = "file.place";
    let given = |key: &str| p.get(key).is_some_and(|v| !v.is_null());
    let layout = open(s, name, bytes, str_param(p, "path"), bool_or(p, "embed", false), ID)?;
    let listed = listed(&layout, import, p.get("layoutPage").and_then(Value::as_u64), ID)?;
    let framed = id_param(p, "frame").is_some();
    let to_cursor = framed || bool_or(p, "loadCursor", false);
    if listed.len() > 1 {
        if let Some(key) = crate::cmd::place_target::named_place(p) {
            return Err(bad(ID, format!("several pages wait in the place cursor, so `{key}` doesn't apply; place.drop says where each goes")));
        }
        if !to_cursor {
            return Err(bad(ID, "several pages of a document wait in the place cursor: give `loadCursor: true`"));
        }
    }
    let pages = choose(&layout, &listed, ID)?;
    if framed || to_cursor && !given("x") && !given("y") {
        let mut r = load(s, &layout, pages, bool_or(p, "append", false), ID)?;
        if framed {
            r["note"] = json!(NOT_IN_A_FRAME);
        }
        return Ok(r);
    }
    let spread = spread_param(p, ID)?;
    let at = match (p.get("x").and_then(Value::as_f64), p.get("y").and_then(Value::as_f64)) {
        (Some(x), Some(y)) => Point::new(x, y),
        _ => Point::ORIGIN,
    };
    let Pages { pages, mut warnings, .. } = pages;
    let page = pages.first().ok_or_else(|| bad(ID, "no page to place"))?;
    let (mut r, more) = place_page(s, page, spread, at, 1.0, ID)?;
    r["documentPages"] = json!(layout.page_count());
    s.end_caption();
    warnings.extend(more);
    Ok(with_warnings(r, &warnings))
}

/// `place.load` of the one document `source`.
pub(super) fn load_document(s: &mut Session, p: &Value, import: Option<&ImportParam>, source: &Source) -> Result<Value> {
    const ID: &str = "place.load";
    if let Some(import) = import {
        import.check(FileKind::of(&source.name, &source.bytes), ID)?;
    }
    let layout = open(s, &source.name, &source.bytes, str_param(p, "path"), source.embed, ID)?;
    let pages = choose(&layout, &listed(&layout, import, None, ID)?, ID)?;
    load(s, &layout, pages, bool_or(p, "append", false), ID)
}

/// The pages of the document `source`, one of several files of `command`. The outer error is a mistake in `import`, the
/// inner one says why this file can't be placed.
pub(super) fn entry(s: &Session, path: Option<&str>, import: Option<&ImportParam>, source: &Source, command: &str) -> Result<Result<Pages>> {
    if let Some(import) = import {
        import.check(FileKind::of(&source.name, &source.bytes), command)?;
    }
    match open(s, &source.name, &source.bytes, path, source.embed, command) {
        Ok(layout) => Ok(choose(&layout, &listed(&layout, import, None, command)?, command)),
        Err(e) => Ok(Err(e)),
    }
}

/// Reads the document `bytes`, called `name`, from the file `path`. The active document is refused before it is parsed.
fn open(s: &Session, name: &str, bytes: &[u8], path: Option<&str>, embed: bool, command: &str) -> Result<Arc<LayoutSource>> {
    if let (Some(path), Some(here)) = (path, s.doc()?.path.as_deref())
        && crate::io::same_file(path, here)
    {
        return Err(bad(command, "A document can't be placed into itself."));
    }
    let files = if embed { LinkedFiles::Embedded } else { LinkedFiles::Linked };
    LayoutSource::read_with(name, bytes, path, files).map(Arc::new).map_err(|e| bad(command, format!("{name}: {e}")))
}

/// The pages of `layout` to place, from 0: those `import` lists, else `layoutPage` (from 1), else the first.
fn listed(layout: &LayoutSource, import: Option<&ImportParam>, layout_page: Option<u64>, command: &str) -> Result<Vec<u32>> {
    let count = layout.page_count();
    if let Some(pages) = import.map(|import| import.page_list(count, false)).transpose()?.flatten() {
        return Ok(pages);
    }
    let page = layout_page.unwrap_or(1);
    let index = usize::try_from(page).ok().filter(|n| *n <= count).and_then(|n| n.checked_sub(1)).and_then(|n| u32::try_from(n).ok());
    index.map(|page| vec![page]).ok_or_else(|| bad(command, format!("the document has {count} page(s)")))
}

/// The pages `listed` (from 0) of `layout`, in that order, without the empty ones. Refused when all of them are empty.
fn choose(layout: &Arc<LayoutSource>, listed: &[u32], command: &str) -> Result<Pages> {
    let sizes = layout.page_sizes();
    let mut warnings = layout.warnings().to_vec();
    // A page listed twice is looked at once.
    let mut read: HashMap<u32, Option<LoadedPage>> = HashMap::new();
    let mut pages = Vec::with_capacity(listed.len());
    let mut skipped = BTreeSet::new();
    for page in listed {
        let loaded = match read.get(page) {
            Some(loaded) => loaded.clone(),
            None => {
                let size = *sizes.get(*page as usize).ok_or_else(|| bad(command, "no such page"))?;
                let objects = layout.objects(*page);
                let loaded = (!objects.is_empty()).then(|| LoadedPage {
                    source: Arc::clone(layout),
                    page: *page,
                    size,
                    warnings: layout.warnings_of(&objects),
                });
                if let Some(loaded) = &loaded {
                    validate_placement(size, Rect::new(0.0, 0.0, size.0, size.1), Affine::IDENTITY, command)?;
                    warnings.extend(loaded.warnings.iter().cloned());
                }
                read.insert(*page, loaded.clone());
                loaded
            }
        };
        match loaded {
            Some(loaded) => pages.push(loaded),
            None => {
                skipped.insert(page.saturating_add(1));
            }
        }
    }
    let skipped: Vec<u32> = skipped.into_iter().collect();
    if pages.is_empty() {
        return Err(bad(
            command,
            match skipped.as_slice() {
                [page] => format!("page {page} has no objects"),
                pages => format!("pages {} have no objects", joined(pages)),
            },
        ));
    }
    if !skipped.is_empty() {
        warnings.push(format!("Pages without objects were skipped: {}.", joined(&skipped)));
    }
    // One loss can show on several pages of a story.
    let mut said = BTreeSet::new();
    warnings.retain(|warning| said.insert(warning.clone()));
    Ok(Pages { pages, skipped, warnings })
}

fn joined(pages: &[u32]) -> String {
    pages.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")
}

/// Puts the `file`'s pages into the place cursor, which changes nothing in the document.
fn load(s: &mut Session, layout: &LayoutSource, file: Pages, append: bool, command: &str) -> Result<Value> {
    let count = file.pages.len();
    check_cursor_room(s, count, append, command)?;
    let (skipped, warnings) = (file.skipped.clone(), file.warnings.clone());
    fill_cursor(s, file.entries().collect(), append);
    let mut r = json!({"pages": count, "loaded": true, "remaining": loaded_count(s), "name": layout.name(), "documentPages": layout.page_count()});
    if !skipped.is_empty() {
        r["skipped"] = json!(skipped);
    }
    Ok(with_warnings(r, &warnings))
}

/// `place.drop` of the page in the place cursor: at its own size with its top left at x/y, or scaled to fit `rect`.
pub(super) fn drop_page(s: &mut Session, p: &Value, page: &LoadedPage) -> Result<Value> {
    const ID: &str = "place.drop";
    if switch(p, "allPages", false, ID)? {
        return Err(bad(ID, "this file has one page"));
    }
    if cell_target(p)?.is_some() {
        return Err(bad(ID, "A page of a document isn't placed into a table cell."));
    }
    if id_param(p, "frame").is_some() {
        return Err(bad(ID, NOT_IN_A_FRAME));
    }
    let captioned = Caption::param(s, p, Caption::None, ID)?.wanted();
    let spread = spread_param(p, ID)?;
    let (w, h) = page.size;
    let (at, scale) = match rect_param(p, "rect") {
        Some(r) if r.width() > designcraft_tools::PLACE_DRAG_MIN && r.height() > designcraft_tools::PLACE_DRAG_MIN => {
            (r.origin(), (r.width() / w).min(r.height() / h))
        }
        _ => (Point::new(f64_or(p, "x", 0.0), f64_or(p, "y", 0.0)), 1.0),
    };
    let (r, more) = place_page(s, page, spread, at, scale, ID)?;
    s.pending_caption = None;
    advance_place_cursor(s);
    let mut r = with_warnings(r, &[page.warnings.as_slice(), more.as_slice()].concat());
    if captioned {
        s.place_note = Some(NO_CAPTION);
        r["note"] = json!(NO_CAPTION);
    }
    Ok(r)
}

/// Copies the objects of `page` to `spread` of the active document, on its active layer, with the page's top left at `at`
/// and `scale` times their size: several as one group. One edit; what it made is selected. The result, and what the copies
/// lost.
fn place_page(s: &mut Session, page: &LoadedPage, spread: SpreadRef, at: Point, scale: f64, command: &str) -> Result<(Value, Vec<String>)> {
    let source = &page.source;
    let place = Affine::translate(at.to_vec2()) * Affine::scale(scale);
    let (w, h) = page.size;
    validate_placement(page.size, Rect::new(at.x, at.y, at.x + w * scale, at.y + h * scale), place, command)?;
    let st = s.doc()?;
    if st.doc.spread(spread).is_none() {
        return Err(bad(command, "no such spread"));
    }
    let layer = st.active_layer;
    // Button actions of the placed objects keep only targets placed with them.
    let copied = CopySource::other(source.document(), source.path(), st.path.as_deref());
    let mut op = CopiedFieldNames::from_source(copied);
    let origin = source.origin(page.page).ok_or_else(|| bad(command, "no such page"))?;
    let objects = source.objects(page.page);
    let src = crate::cmd::native_links::for_paste(s, source.for_objects(&objects), source.path().map(Path::new));
    let src = src.as_ref();
    let entries: Vec<_> = objects.iter().map(|&id| (id, spread, Vec2::new(at.x - origin.x, at.y - origin.y))).collect();
    let (id, count, lost) = s.edit(|d, sel| {
        let (new, stories) = crate::cmd::object::duplicate_from_other_with_story_map(d, src, &entries, &mut op)?;
        let lost = crate::cmd::layout::adopt_styles(d, src, &new)?;
        for swatch in &src.swatches {
            if d.swatch(&swatch.name).is_none() {
                d.swatches.push(swatch.clone());
            }
        }
        let paragraph: Vec<_> = src.styles.paragraph.iter().filter(|style| d.styles.para(&style.name).is_none()).cloned().collect();
        let character: Vec<_> = src.styles.character.iter().filter(|style| d.styles.char_style(&style.name).is_none()).cloned().collect();
        if !paragraph.is_empty() || !character.is_empty() {
            let styles = d.styles_mut();
            styles.paragraph.extend(paragraph);
            styles.character.extend(character);
        }
        for copy in stories.values() {
            let Some(story) = d.story_mut(*copy) else { continue };
            story.for_each_text_mut(&mut |text| {
                for object in &mut text.objects {
                    crate::cmd::object::set_layer_deep(&mut Arc::make_mut(object).item, layer, 0);
                }
            });
        }
        for id in &new {
            if let Some(it) = d.item_mut(*id) {
                crate::cmd::object::set_layer_deep(it, layer, 0);
                // What was locked on its page can still be moved here.
                it.locked = false;
            }
        }
        let id = match new.as_slice() {
            [] => return Err(bad(command, "the page's objects are gone")),
            [one] => *one,
            _ => crate::cmd::object::group_items(d, &new)?,
        };
        if scale != 1.0 {
            // The page's content takes the size it is placed at, whatever When Scaling says.
            let applied = Scaling { strokes: true, when: WhenScaling::ApplyToContent };
            crate::cmd::object::scale_object(d, id, place * Affine::translate(-at.to_vec2()), scale, applied);
        }
        if let Some(path) = source.path()
            && let Some(it) = d.item_mut(id)
        {
            let path = std::path::absolute(path).map_or_else(|_| path.to_string(), |p| p.to_string_lossy().into_owned());
            it.placed_page = Some(Box::new(PlacedPage { name: source.name().to_string(), path, path_relative: None, page: page.page }));
        }
        *sel = Selection::items(vec![id]);
        Ok((id, new.len(), lost))
    })?;
    Ok((crate::cmd::object::with_dropped_actions(json!({"id": id.0, "items": count}), &op), lost))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::Session;

    #[test]
    fn place_a_page_of_an_idml_file_as_a_group() {
        let mut a = Session::new();
        a.execute("file.new", &json!({"pages": 2})).unwrap();
        a.execute("frame.create", &json!({"rect": [100, 100, 200, 150], "content": "text", "text": "From page one", "caret": false})).unwrap();
        a.execute("frame.create", &json!({"rect": [300, 400, 350, 450]})).unwrap();
        let idml = designcraft_idml::export_idml(&a.doc().unwrap().doc);
        let b64 = crate::cmd::base64_encode(&idml);
        let mut b = Session::new();
        b.execute("file.new", &json!({})).unwrap();
        let r = b.execute("file.place", &json!({"base64": b64, "name": "src.idml", "layoutPage": 1, "x": 0, "y": 0})).unwrap();
        assert_eq!(r["items"], 2);
        let d = &b.doc().unwrap().doc;
        let g = d.item(designcraft_doc::ItemId(r["id"].as_u64().unwrap())).unwrap();
        assert_eq!(g.children().len(), 2, "one group");
        let bb = g.bounds();
        assert!((bb.x0 - 100.0).abs() < 1e-6 && (bb.y0 - 100.0).abs() < 1e-6, "page top-left at 0,0: {bb:?}");
        assert!(d.stories.values().any(|st| st.text == "From page one"), "stories come along");
        assert!(b.execute("file.place", &json!({"base64": b64, "name": "src.idml", "layoutPage": 2})).is_err(), "page 2 is empty");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn place_an_idml_page_with_a_linked_graphic_adopts_the_link() {
        let dir = tempfile::TempDir::new().unwrap();
        let (pkg_dir, dst_dir) = (dir.path().join("pkg"), dir.path().join("dst"));
        std::fs::create_dir_all(pkg_dir.join("Links")).unwrap();
        std::fs::create_dir_all(dst_dir.join("Links")).unwrap();
        let red_png = designcraft_render::Rendered { width: 20, height: 20, pixels: [210, 20, 20, 255].repeat(400) }.to_png();
        let blue_png = designcraft_render::Rendered { width: 20, height: 20, pixels: [20, 20, 210, 255].repeat(400) }.to_png();
        let photo = pkg_dir.join("Links").join("photo.png");
        std::fs::write(&photo, &red_png).unwrap();
        std::fs::write(dst_dir.join("Links").join("photo.png"), &blue_png).unwrap();

        let mut src = Session::new();
        src.execute("file.new", &json!({})).unwrap();
        src.execute("file.place", &json!({"path": photo, "width": 40, "x": 10, "y": 10})).unwrap();
        let idml = designcraft_idml::export_idml_with(
            &src.doc().unwrap().doc,
            &designcraft_idml::ExportOptions { embed_images: false, ..Default::default() },
        );
        let idml_path = pkg_dir.join("src.idml");
        std::fs::write(&idml_path, idml).unwrap();

        let mut dst = Session::new();
        dst.execute("file.new", &json!({})).unwrap();
        let dst_path = dst_dir.join("out.designcraft");
        dst.execute("file.saveAs", &json!({"path": dst_path})).unwrap();
        let placed = dst.execute("file.place", &json!({"path": idml_path, "layoutPage": 1, "x": 50, "y": 50})).unwrap();
        assert_eq!(placed["items"], 1);

        let d = dst.doc().unwrap().doc.clone();
        assert_eq!(d.assets.len(), 1);
        let asset = d.assets.values().next().unwrap();
        assert_eq!(asset.storage, designcraft_doc::Storage::Linked);
        assert!(asset.data.embedded_bytes().is_none());
        let expected_photo = std::path::absolute(&photo).unwrap();
        assert_eq!(asset.link.as_deref(), expected_photo.to_str());
        dst.execute("file.save", &json!({})).unwrap();
        let stored = designcraft_format::load(&std::fs::read(&dst_path).unwrap()).unwrap();
        let relative = stored.assets.values().next().unwrap().link_relative.as_deref();
        assert_eq!(relative, Some("../pkg/Links/photo.png"), "the path is from the folder of the document it is in");
        let list = dst.execute("links.list", &json!({})).unwrap();
        assert_eq!(list[0]["storage"], "linked");
        assert_eq!(list[0]["status"], "ok");

        let mut renderer = designcraft_render::Renderer::new();
        renderer.threads = 0;
        let img = renderer.render_page(&d, &dst.cache, 0, 1.0, false, &Default::default()).unwrap();
        let px = img.pixel(65, 65);
        assert!(px[0] > 150 && px[2] < 80, "expected red linked graphic, got {px:?}");
    }

    #[test]
    fn place_an_idml_page_with_embed_keeps_its_graphics_embedded() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join("Links")).unwrap();
        let png = designcraft_render::Rendered { width: 20, height: 20, pixels: [210, 20, 20, 255].repeat(400) }.to_png();
        let photo = dir.path().join("Links").join("photo.png");
        std::fs::write(&photo, &png).unwrap();

        let mut src = Session::new();
        src.execute("file.new", &json!({})).unwrap();
        src.execute("file.place", &json!({"path": photo, "width": 40, "x": 10, "y": 10})).unwrap();
        let idml = designcraft_idml::export_idml_with(
            &src.doc().unwrap().doc,
            &designcraft_idml::ExportOptions { embed_images: false, ..Default::default() },
        );
        let idml_path = dir.path().join("src.idml");
        std::fs::write(&idml_path, idml).unwrap();

        let mut dst = Session::new();
        dst.execute("file.new", &json!({})).unwrap();
        let placed = dst.execute("file.place", &json!({"path": idml_path, "layoutPage": 1, "x": 50, "y": 50, "embed": true})).unwrap();
        assert_eq!(placed["items"], 1);

        let d = &dst.doc().unwrap().doc;
        assert_eq!(d.assets.len(), 1);
        let asset = d.assets.values().next().unwrap();
        assert_eq!(asset.storage, designcraft_doc::Storage::Embedded, "embed: true keeps the page's graphic in the document");
        assert_eq!(asset.data.embedded_bytes().map(|b| b.as_slice()), Some(png.as_slice()), "the file's bytes are embedded");
    }
}
