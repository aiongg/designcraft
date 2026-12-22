//! File › Place of a page of another layout document.

use designcraft_doc::{ItemId, Selection};
use serde_json::{Value, json};

use super::bytes::from_bytes;
use super::place::document_of;
use super::{bad, str_param};
use crate::{Result, Session};

/// File › Place of an IDML or DesignCraft document: the objects of one `page` (1-based) grouped,
/// top-left at x/y (default: the source position on the first page).
pub(super) fn place_layout_page(s: &mut Session, p: &Value, page: u64, bytes: &[u8], format: Option<craft_file_formats::Format>) -> Result<Value> {
    const ID: &str = "file.place";
    // The page's graphics link to the files the package names unless `embed`.
    let embed = p.get("embed").and_then(Value::as_bool) == Some(true);
    let (src, story_warnings) = if format == Some(craft_file_formats::Format::Idml) && embed {
        crate::cmd::interchange::import_idml_confined_report(bytes, str_param(p, "path").map(std::path::Path::new), 0)
            .map_err(|e| bad(ID, e.to_string()))?
    } else if format == Some(craft_file_formats::Format::Idml) {
        let (mut src, story_warnings) = crate::cmd::interchange::import_idml_linking(bytes, str_param(p, "path").map(std::path::Path::new))
            .map_err(|e| bad(ID, e.to_string()))?;
        let dst_doc = document_of(s);
        for asset in src.assets.values_mut() {
            if asset.storage == designcraft_doc::Storage::Linked {
                let a = std::sync::Arc::make_mut(asset);
                a.link_relative = a
                    .link
                    .as_deref()
                    .and_then(|link| dst_doc.as_deref().and_then(|d| crate::cmd::native_links::relative_to(d, std::path::Path::new(link))));
                if let Some(source) = designcraft_doc::LinkedSource::of(a, dst_doc.as_deref()) {
                    a.data = designcraft_doc::AssetData::linked_under(a.data.key(), source);
                }
            }
        }
        (src, story_warnings)
    } else {
        (from_bytes(bytes)?, Default::default())
    };
    let n = src.page_count();
    let page = usize::try_from(page).unwrap_or(usize::MAX);
    if page == 0 || page > n {
        return Err(bad(ID, format!("the document has {n} page(s)")));
    }
    let (si, pi) = src.page_loc(page - 1).ok_or_else(|| bad(ID, "no such page"))?;
    let sp = &src.spreads[si];
    let pr = sp.pages[pi].bounds();
    let ids: Vec<ItemId> = sp.items.iter().filter(|it| !it.hidden && sp.page_at_x(it.bounds().center().x) == Some(pi)).map(|it| it.id).collect();
    if ids.is_empty() {
        return Err(bad(ID, format!("page {page} has no objects")));
    }
    let to = crate::cmd::spread_param(p, ID)?;
    let off = match (p.get("x").and_then(Value::as_f64), p.get("y").and_then(Value::as_f64)) {
        (Some(x), Some(y)) => designcraft_geom::Vec2::new(x - pr.x0, y - pr.y0),
        _ => designcraft_geom::Vec2::new(-pr.x0, -pr.y0),
    };
    // Button actions of the placed objects keep only targets placed with them.
    let source = crate::cmd::object::CopySource::other(&src, str_param(p, "path"), s.doc()?.path.as_deref());
    let mut op = crate::cmd::object::CopiedFieldNames::from_source(source);
    let (placed, warnings) = s.edit(|d, sel| {
        for sw in &src.swatches {
            if d.swatch(&sw.name).is_none() {
                d.swatches.push(sw.clone());
            }
        }
        let missing_p: Vec<_> = src.styles.paragraph.iter().filter(|ps| d.styles.para(&ps.name).is_none()).cloned().collect();
        let missing_c: Vec<_> = src.styles.character.iter().filter(|cs| d.styles.char_style(&cs.name).is_none()).cloned().collect();
        if !missing_p.is_empty() || !missing_c.is_empty() {
            let st = d.styles_mut();
            st.paragraph.extend(missing_p);
            st.character.extend(missing_c);
        }
        let entries: Vec<_> = ids.iter().map(|&id| (id, to, off)).collect();
        let (new, story_map) = crate::cmd::object::duplicate_from_other_with_story_map(d, &src, &entries, &mut op)?;
        if format == Some(craft_file_formats::Format::DesignCraft) {
            // Reconnect stories imported together without changing their copied revisions.
            for new_story in story_map.values() {
                if let Some(story) = d.story_mut(*new_story)
                    && let Some((parent, copied_rev)) = story.link
                    && let Some(new_parent) = story_map.get(&parent)
                {
                    story.link = Some((*new_parent, copied_rev));
                }
            }
        }
        *sel = Selection::items(new.clone());
        // What the import said about the stories placed (tables set as text on a path), not the rest.
        let mut placed_stories: Vec<_> = story_map.keys().copied().collect();
        placed_stories.sort_by_key(|sid| sid.0);
        let warnings: Vec<String> = placed_stories.iter().filter_map(|sid| story_warnings.get(sid)).flatten().cloned().collect();
        Ok((new, warnings))
    })?;
    let mut out = if placed.len() > 1 {
        let g = s.execute("object.group", &json!({"ids": placed.iter().map(|i| i.0).collect::<Vec<_>>()}))?;
        crate::cmd::object::with_dropped_actions(json!({"id": g["id"], "items": placed.len()}), &op)
    } else {
        crate::cmd::object::with_dropped_actions(json!({"id": placed[0].0, "items": 1}), &op)
    };
    if !warnings.is_empty() {
        out["warnings"] = json!(warnings);
    }
    Ok(out)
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
        assert_eq!(asset.link_relative.as_deref(), Some("../pkg/Links/photo.png"), "relative link must be rebased to dst");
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
