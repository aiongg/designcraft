//! What copies of linked content follow. A link names its parent by an id of the document it is in,
//! so a copy never keeps it as it is: it follows the copy of its parent when that was copied too,
//! else the same parent, by its document when the copy is in another one. Where the parent's
//! document can't be named (a snippet, a library item, a document that was never saved and has
//! closed) the copy comes without its link.

use std::collections::HashMap;
use std::sync::Arc;

use designcraft_doc::{ContentLink, ContentParent, DocRef, Document, Item, ItemId, LinkedObject, PartStamps, Story, StoryId};

use super::identity::same_path;
use super::stamp::{AssetHashes, part_stamps, whole};
use super::status::{children, link_of, parts_of};
use crate::cmd::object::CopySource;

/// The links of one copy operation, gathered across its calls: a later call can copy the parent of
/// what an earlier one copied.
#[derive(Default)]
pub(in crate::cmd) struct CopiedLinks {
    /// Whether the source holds linked content, once looked for.
    any: Option<bool>,
    items: HashMap<ItemId, ItemId>,
    stories: HashMap<StoryId, StoryId>,
    dropped: usize,
}

/// What a copy is linked to.
enum Follows {
    /// The parent's copy, in the same document.
    Copy(LinkedObject),
    /// The same parent, in the copy's document.
    Here,
    /// The same parent, in another document.
    There(DocRef),
    Nothing,
}

/// The sentence for `n` copies that lost their link; `None` for none.
pub(in crate::cmd) fn without_link(n: usize) -> Option<String> {
    match n {
        0 => None,
        1 => Some("1 linked object was placed without its link".into()),
        n => Some(format!("{n} linked objects were placed without their link")),
    }
}

/// What an export to a format without content links says of those of `d`.
pub(in crate::cmd) fn exported_without_link(d: &Document) -> Option<String> {
    match children(d).len() {
        0 => None,
        1 => Some("1 linked object was exported without its link".into()),
        n => Some(format!("{n} linked objects were exported without their link")),
    }
}

/// Takes the links out of `clip`, objects cut out of their document to be kept apart from it, that no
/// copy could follow: their parent is neither among the objects nor in a document that has a name.
/// Answers how many.
pub(in crate::cmd) fn drop_unfollowed(clip: &mut Document) -> usize {
    let linked = children(clip);
    if linked.is_empty() {
        return 0;
    }
    // As if everything in it had been copied, from a document that can't be named.
    let copied = CopiedLinks {
        items: clip.placed_items().into_iter().map(|it| (it.id, it.id)).collect(),
        stories: clip.stories.keys().map(|id| (*id, *id)).collect(),
        ..CopiedLinks::default()
    };
    let nameless = CopySource::OtherDocument { document: None, anchors: HashMap::new(), from_dir: None, to_doc: None, link: None };
    let unfollowed = |child: &LinkedObject| {
        link_of(clip, *child).is_some_and(|(link, _)| matches!(copied.follows(&link.parent, clip, &nameless), Follows::Nothing))
    };
    let dropped: Vec<LinkedObject> = linked.into_iter().filter(unfollowed).collect();
    for child in &dropped {
        write(clip, *child, None, None);
    }
    dropped.len()
}

impl CopiedLinks {
    /// How many copies lost their link.
    pub(in crate::cmd) fn dropped(&self) -> usize {
        self.dropped
    }

    /// Points the links of the copies made so far at what they follow. `items` and `stories` are the
    /// copies of one call, from ids of `src` to ids of `dst`. Each link is worked out again from the
    /// original's, so a later call can complete an earlier one's.
    pub(in crate::cmd) fn retarget(
        &mut self,
        dst: &mut Document,
        src: &Document,
        items: &HashMap<ItemId, ItemId>,
        stories: &HashMap<StoryId, StoryId>,
        source: &CopySource,
    ) {
        if !*self.any.get_or_insert_with(|| !children(src).is_empty()) {
            return;
        }
        self.items.extend(items.iter().map(|(old, new)| (*old, *new)));
        self.stories.extend(stories.iter().map(|(old, new)| (*old, *new)));
        self.dropped = 0;
        let mut hashes = AssetHashes::new();
        for old in children(src) {
            let (Some(new), Some((link, legacy))) = (self.copy_of(old), link_of(src, old)) else { continue };
            let revision = match old {
                LinkedObject::Story(id) => src.story(id).and_then(|st| st.link).map(|(_, rev)| rev),
                LinkedObject::Item(_) => None,
            };
            let follows = self.follows(&link.parent, dst, source);
            let original = link.parent.object;
            let Some(mut link) = pointed(link, &follows) else {
                self.dropped += 1;
                write(dst, new, None, None);
                continue;
            };
            let here = link.parent.doc.is_none();
            let step = match link.parent.object {
                LinkedObject::Story(parent) if here => Some((parent, revision.unwrap_or(0))),
                _ => None,
            };
            if legacy.is_some() && here {
                write(dst, new, None, step);
                continue;
            }
            // Copies have ids and field names of their own, so the stamps are taken from them: what
            // was up to date or edited in the original is so in the copy.
            if matches!(follows, Follows::Copy(_)) {
                let stamp = |d: &Document, o: LinkedObject, hashes: &mut AssetHashes| part_stamps(d, o, hashes).map(|parts| whole(o, &parts));
                // Behind its parent, it stays behind the copy.
                if stamp(src, original, &mut hashes).as_ref() == Some(&link.parent_stamp) {
                    link.parent_stamp = stamp(dst, link.parent.object, &mut hashes).unwrap_or_default();
                }
            }
            let before = part_stamps(src, old, &mut hashes).unwrap_or_default();
            let now = part_stamps(dst, new, &mut hashes).unwrap_or_default();
            restamp(&mut link.child_stamps, old, &before, &now, legacy.is_some());
            write(dst, new, Some(link), step);
        }
    }

    fn copy_of(&self, object: LinkedObject) -> Option<LinkedObject> {
        match object {
            LinkedObject::Item(id) => self.items.get(&id).copied().map(LinkedObject::Item),
            LinkedObject::Story(id) => self.stories.get(&id).copied().map(LinkedObject::Story),
        }
    }

    fn follows(&self, parent: &ContentParent, dst: &Document, source: &CopySource) -> Follows {
        if parent.doc.is_none()
            && let Some(copy) = self.copy_of(parent.object)
        {
            return Follows::Copy(copy);
        }
        match (&parent.doc, source) {
            (None, CopySource::SameDocument) => Follows::Here,
            (None, CopySource::OtherDocument { link: Some(r), .. }) => Follows::There(DocRef::clone(r)),
            (None, CopySource::OtherDocument { link: None, .. }) => Follows::Nothing,
            // Content of this document that was linked there comes home.
            (Some(r), CopySource::OtherDocument { to_doc, .. }) if is_document(r, dst, to_doc.as_deref()) => Follows::Here,
            (Some(r), _) => Follows::There(r.clone()),
        }
    }
}

/// Does `r` name `d`, whose file is `path`? A file copied by the system has the same id: its place
/// tells it apart.
fn is_document(r: &DocRef, d: &Document, path: Option<&str>) -> bool {
    let place = r.path.as_deref().zip(path).is_none_or(|(a, b)| same_path(a, b));
    !r.id.is_empty() && r.id == d.link_id && place
}

/// `link` pointed at what its copy follows.
fn pointed(mut link: ContentLink, follows: &Follows) -> Option<ContentLink> {
    match follows {
        Follows::Copy(copy) => {
            link.parent.doc = None;
            link.parent.object = *copy;
        }
        Follows::Here => link.parent.doc = None,
        Follows::There(r) => link.parent.doc = Some(r.clone()),
        Follows::Nothing => return None,
    }
    Some(link)
}

/// The recorded stamps `recorded` of the original `child`, for its copy: a part the original has
/// as recorded is recorded as the copy has it; one edited there stays edited. `before` and `now` are
/// the stamps of the original and of the copy.
fn restamp(recorded: &mut PartStamps, child: LinkedObject, before: &PartStamps, now: &PartStamps, fresh: bool) {
    for part in parts_of(child) {
        if fresh || recorded.of(*part) == before.of(*part) {
            recorded.of_mut(*part).clone_from(now.of(*part));
        }
    }
}

/// Gives the object or story `child` of `d` the link `link`, and a story the older record `step` of
/// one within the document.
pub(super) fn write(d: &mut Document, child: LinkedObject, link: Option<ContentLink>, step: Option<(StoryId, u64)>) {
    let link = link.map(Box::new);
    match child {
        LinkedObject::Story(id) => {
            if let Some(st) = d.story_mut(id) {
                st.content_link = link;
                st.link = step;
            }
        }
        LinkedObject::Item(id) => {
            d.update_placed_items(|it| it.id == id, |it| it.content_link.clone_from(&link));
        }
    }
}

/// Takes the links out of what the object `id` of `d` holds: its content follows the object's own
/// parent.
pub(super) fn unlink_inside(d: &mut Document, id: ItemId) {
    let mut held = Vec::new();
    if let Some(it) = d.item(id) {
        it.walk(&mut |i| {
            held.extend((i.id != id && i.content_link.is_some()).then_some(LinkedObject::Item(i.id)));
            held.extend(i.text_frame().map(|t| LinkedObject::Story(t.story)));
        });
    }
    held.retain(|o| link_of(d, *o).is_some());
    for object in held {
        write(d, object, None, None);
    }
}

/// Names the document of links within it, in text copied from it: `r` is that document. The
/// anchored objects of `slice` keep their parent wherever the text is pasted.
pub(in crate::cmd) fn name_source(slice: &mut Story, r: &DocRef) {
    each_link(slice, &mut |link| {
        if link.as_ref().is_some_and(|l| l.parent.doc.is_none())
            && let Some(l) = link
        {
            l.parent.doc = Some(r.clone());
        }
    });
}

/// Points the links of anchored objects in `slice`, text from the document `src` now being pasted
/// into `d`, at their parents: in `d` by their id, elsewhere by their document.
pub(in crate::cmd) fn settle_text(d: &mut Document, slice: &mut Story, src: &Document) {
    let own = d.link_id.clone();
    let same = own == src.link_id && (!own.is_empty() || d.created == src.created);
    let from = DocRef { id: src.link_id.clone(), name: src.title.clone(), path: None, path_relative: None };
    let mut settle = |link: &mut Option<Box<ContentLink>>| {
        let Some(l) = link else { return };
        match &l.parent.doc {
            Some(r) if !r.id.is_empty() && r.id == own => l.parent.doc = None,
            None if !same && from.id.is_empty() => *link = None,
            None if !same => l.parent.doc = Some(from.clone()),
            _ => {}
        }
    };
    each_link(slice, &mut settle);
    let shown: Vec<StoryId> = d.anchored_stories(slice).keys().copied().collect();
    for id in shown {
        let Some(st) = d.story_mut(id) else { continue };
        if !same {
            st.link = None;
        }
        settle(&mut st.content_link);
        each_link(st, &mut settle);
    }
}

/// Calls `f` with the link of every object anchored in `st`, its table cells and notes.
fn each_link(st: &mut Story, f: &mut impl FnMut(&mut Option<Box<ContentLink>>)) {
    fn item(it: &mut Item, f: &mut impl FnMut(&mut Option<Box<ContentLink>>), depth: usize) {
        f(&mut it.content_link);
        if depth < 64 {
            for child in it.children_mut().into_iter().flatten() {
                item(Arc::make_mut(child), f, depth + 1);
            }
        }
    }
    let mut each = |text: &mut Story| {
        for object in &mut text.objects {
            if holds_link(&object.item) {
                item(&mut Arc::make_mut(object).item, f, 0);
            }
        }
    };
    st.for_each_text_mut(&mut each);
    for note in &mut st.endnotes {
        if note.text.objects.iter().any(|o| holds_link(&o.item)) {
            Arc::make_mut(note).text.for_each_text_mut(&mut each);
        }
    }
}

fn holds_link(it: &Item) -> bool {
    let mut found = false;
    it.walk(&mut |i| found |= i.content_link.is_some());
    found
}
