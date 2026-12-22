//! Edit › Place and Link: a story that copies another (the parent) and can be updated when the
//! parent changes (Links panel: out of date).

use designcraft_doc::{Document, ParaFormat, Selection, StoryId};
use serde_json::{Value, json};

use super::liquid::layout_text;
use super::liquid::story_places::StoryPlaces;
use super::object::copy_story_into;
use super::{CommandSpec, bad, cmd, has_doc, rect_param, spread_param};
use crate::Result;

/// `child` re-made from `parent`'s content (keeping the child's id and frames), and linked to it. The text of the objects
/// anchored in it is copied too, each story linked to the one it copies. → the stories made or re-made.
fn copy_into(d: &mut Document, parent: StoryId, child: StoryId) -> Result<Vec<StoryId>> {
    let src = d.clone();
    let of = |sid: StoryId| src.story(sid).ok_or_else(|| bad("story.link", format!("no story {}", sid.0)));
    let (_, old) = (of(parent)?, of(child)?);
    let stories = copy_story_into(d, &src, parent, child)?;
    for (from, to) in &stories {
        let (Some(from), Some(st)) = (src.story(*from), d.story_mut(*to)) else { continue };
        st.link = Some((from.id, from.rev));
        if *to == child {
            st.rev = old.rev.wrapping_add(1);
            st.file_link.clone_from(&old.file_link);
        }
    }
    d.prune_story_text_ranges(child);
    // The objects that were anchored in it take the stories only they showed with them.
    let mut anchored = false;
    old.for_each_text(&mut |t| anchored |= !t.objects.is_empty());
    if anchored {
        d.fix_anchored_text_frames();
    }
    Ok(stories.into_values().collect())
}

/// Update Link for each `(child, parent)`. → how many were updated.
fn update(d: &mut Document, todo: &[(StoryId, StoryId)]) -> Result<usize> {
    let places = d.sections.iter().any(|sec| sec.layout_text.is_some()).then(|| StoryPlaces::new(d));
    let mut updated = 0;
    for (child, parent) in todo {
        // The text of an object anchored in a story that was updated before it is new already.
        if d.story(*child).is_none() {
            continue;
        }
        let stories = copy_into(d, *parent, *child)?;
        let page = places.as_ref().and_then(|places| places.page_of(d, *child));
        if let Some(settings) = page.and_then(|abs| layout_text::of_page(d, abs)) {
            layout_text::apply("story.updateLink", d, &stories, &settings)?;
        }
        updated += 1;
    }
    Ok(updated)
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "story.placeAndLink",
            "Place and Link",
            ["Edit"],
            None,
            "{story (parent), rect, spread?} — a new frame whose story copies the parent and stays linked → {id, story}",
            has_doc,
            |s, p| {
                let parent = StoryId(p.get("story").and_then(Value::as_u64).ok_or_else(|| bad("story.placeAndLink", "missing story"))?);
                let rect = rect_param(p, "rect").ok_or_else(|| bad("story.placeAndLink", "missing rect"))?;
                let sr = spread_param(p, "story.placeAndLink")?;
                let layer = s.doc()?.active_layer;
                s.edit(|d, sel| {
                    if d.story(parent).is_none() {
                        return Err(bad("story.placeAndLink", format!("no story {}", parent.0)));
                    }
                    let (fid, sid) = d.add_text_frame(sr, rect, layer, "", ParaFormat::default())?;
                    copy_into(d, parent, sid)?;
                    *sel = Selection::items(vec![fid]);
                    Ok(json!({"id": fid.0, "story": sid.0}))
                })
            }
        ),
        cmd!(query "story.links", "Linked Stories", [], None, "{} → [{story, parent, outOfDate}]", has_doc, |s, _| {
            let d = &s.doc()?.doc;
            let out: Vec<Value> = d
                .stories
                .values()
                .filter_map(|st| st.link.map(|(parent, rev)| json!({"story": st.id.0, "parent": parent.0, "outOfDate": d.story(parent).is_none_or(|ps| ps.rev != rev)})))
                .collect();
            Ok(Value::Array(out))
        }),
        cmd!(
            "story.updateLink",
            "Update Link",
            [],
            None,
            "{story? (default: every out-of-date linked story)} — the child takes the parent's current content (its own edits are replaced); in an alternate layout made with copyTextStyles or smartTextReflow the text gets that layout's styles, and its reflow, again → {updated: how many}",
            has_doc,
            |s, p| {
                let only = p.get("story").and_then(Value::as_u64).map(StoryId);
                s.edit(|d, _| {
                    let todo: Vec<(StoryId, StoryId)> = d
                        .stories
                        .values()
                        .filter(|st| only.is_none_or(|o| o == st.id))
                        .filter_map(|st| {
                            st.link.and_then(|(parent, rev)| {
                                (only.is_some() || d.story(parent).is_some_and(|ps| ps.rev != rev)).then_some((st.id, parent))
                            })
                        })
                        .collect();
                    Ok(json!({"updated": update(d, &todo)?}))
                })
            }
        ),
        cmd!("story.unlink", "Unlink", [], None, "{story}", has_doc, |s, p| {
            let sid = StoryId(p.get("story").and_then(Value::as_u64).ok_or_else(|| bad("story.unlink", "missing story"))?);
            s.edit(|d, _| {
                let st = d.story_mut(sid).ok_or_else(|| bad("story.unlink", "no such story"))?;
                st.link = None;
                Ok(Value::Null)
            })
        }),
    ]
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::Session;

    #[test]
    fn linked_story_update_wraps_the_child_revision() {
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        let p = s.execute("frame.create", &json!({"rect": [0, 0, 100, 100], "content": "text", "text": "Original"})).unwrap();
        let c = s.execute("story.placeAndLink", &json!({"story": p["story"], "rect": [100, 0, 200, 100]})).unwrap();
        let child = designcraft_doc::StoryId(c["story"].as_u64().unwrap());
        std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().doc).story_mut(child).unwrap().rev = u64::MAX;
        s.execute("story.setText", &json!({"story": p["story"], "text": "Revised"})).unwrap();
        s.execute("story.updateLink", &json!({"story": c["story"]})).unwrap();
        let st = s.doc().unwrap().doc.story(child).unwrap();
        assert_eq!(st.text, "Revised");
        assert_eq!(st.rev, 0);
        assert_eq!(s.execute("story.links", &json!({})).unwrap()[0]["outOfDate"], false);
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(s.doc().unwrap().doc.story(child).unwrap().text, "Original");
        s.execute("edit.redo", &json!({})).unwrap();
        assert_eq!(s.doc().unwrap().doc.story(child).unwrap().text, "Revised");
    }

    #[test]
    fn linked_story_goes_out_of_date_and_updates() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 2})).unwrap();
        let p = s.execute("frame.create", &json!({"rect": [72, 72, 300, 200], "content": "text", "text": "Original"})).unwrap();
        let c = s.execute("story.placeAndLink", &json!({"story": p["story"], "rect": [72, 72, 300, 200], "spread": 1})).unwrap();
        let child = designcraft_doc::StoryId(c["story"].as_u64().unwrap());
        assert_eq!(s.doc().unwrap().doc.stories[&child].text, "Original");
        assert_eq!(s.execute("story.links", &json!({})).unwrap()[0]["outOfDate"], false);
        s.execute("story.setText", &json!({"story": p["story"], "text": "Revised"})).unwrap();
        assert_eq!(s.execute("story.links", &json!({})).unwrap()[0]["outOfDate"], true);
        assert_eq!(s.execute("story.updateLink", &json!({})).unwrap()["updated"], 1);
        let d = &s.doc().unwrap().doc;
        assert_eq!(d.stories[&child].text, "Revised");
        assert!(!d.stories[&child].frames.is_empty(), "keeps its frame");
        assert_eq!(s.execute("story.links", &json!({})).unwrap()[0]["outOfDate"], false);
    }
}
