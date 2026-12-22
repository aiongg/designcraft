//! What a story's text holds and what composition lays out of it: objects anchored in the story,
//! its table cells and its notes, at any depth, and the pictures of graphic cells.

use std::collections::{HashMap, VecDeque};

use designcraft_compose::{ComposedStory, FrameText};
use designcraft_doc::{Graphic, Item, ItemId, Story, TABLE_LOOKUP_DEPTH};
use designcraft_geom::Affine;

/// Names something a story's text holds.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Held {
    /// An anchored object, or an item inside one.
    Item(ItemId),
    /// The picture of a graphic cell: table, row and column.
    Picture(u64, usize, usize),
}

/// Something a story's text holds, as the document has it.
#[derive(Clone, Copy)]
pub(super) struct InText<'a> {
    pub held: Held,
    /// `None` for the picture of a graphic cell, which is no item.
    pub item: Option<&'a Item>,
    /// `None` for an item that shows no graphic.
    pub graphic: Option<&'a Graphic>,
    /// The space the item is placed in → that of the anchored object it is in; the identity for
    /// the object itself and for a picture.
    pub inside: Affine,
}

/// Gives `visit` every item and cell picture in the text of `st`: its own, then those of its
/// cells, footnotes and endnotes, and so on inwards.
pub(super) fn each_in<'a>(st: &'a Story, mut visit: impl FnMut(InText<'a>)) {
    let mut texts = VecDeque::from([(st, 0)]);
    while let Some((st, depth)) = texts.pop_front() {
        for o in &st.objects {
            preorder(&o.item, Affine::IDENTITY, |it, inside| {
                visit(InText { held: Held::Item(it.id), item: Some(it), graphic: it.graphic(), inside });
            });
        }
        for (table, t) in &st.tables {
            let columns = t.ncols().max(1);
            for (i, c) in t.cells.iter().enumerate() {
                if let Some(graphic) = &c.graphic {
                    let held = Held::Picture(*table, i / columns, i % columns);
                    visit(InText { held, item: None, graphic: Some(graphic), inside: Affine::IDENTITY });
                }
            }
        }
        if depth < TABLE_LOOKUP_DEPTH {
            let cells = st.tables.values().flat_map(|t| &t.cells).map(|c| &c.text);
            let notes = st.notes.iter().chain(&st.endnotes).map(|n| &n.text);
            let holds = |t: &&Story| !(t.objects.is_empty() && t.tables.is_empty() && t.notes.is_empty() && t.endnotes.is_empty());
            texts.extend(cells.chain(notes).filter(holds).map(|t| (t, depth + 1)));
        }
    }
}

/// Pre-order over `root` and its descendants with an explicit stack (a deep group tree must not
/// exhaust the call stack); `visit` gets each item and its parent's transform.
pub(super) fn preorder<'a>(root: &'a Item, xf: Affine, mut visit: impl FnMut(&'a Item, Affine)) {
    visit(root, xf);
    let mut stack = vec![(root.children().iter(), xf * root.xf)];
    while let Some((kids, xf)) = stack.last_mut() {
        let Some(it) = kids.next() else {
            stack.pop();
            continue;
        };
        let xf = *xf;
        visit(it, xf);
        stack.push((it.children().iter(), xf * it.xf));
    }
}

/// Where a story's text lays out what it holds: the frame, and the map from the thing's parent
/// space into that frame's text. What is overset isn't in it.
pub(super) type LaidOut = HashMap<Held, (ItemId, Affine)>;

/// [`LaidOut`] for everything `cs` lays out.
pub(super) fn laid_out(cs: &ComposedStory) -> LaidOut {
    let mut found: HashMap<Held, (ItemId, Affine, bool)> = HashMap::new();
    for ft in &cs.frames {
        walk(ft, Affine::IDENTITY, false, 0, &mut |held, xf, repeated| {
            // A repeated header or footer row shows copies: the row itself says where it is.
            if found.get(&held).is_none_or(|(.., copy)| *copy && !repeated) {
                found.insert(held, (ft.frame, xf, repeated));
            }
        });
    }
    found.into_iter().map(|(held, (frame, xf, _))| (held, (frame, xf))).collect()
}

/// What `ft` lays out, with the map from its parent space into the outermost frame's text (`xf`
/// maps `ft`'s there) and whether it is in a repeated row.
fn walk(ft: &FrameText, xf: Affine, repeated: bool, depth: usize, visit: &mut dyn FnMut(Held, Affine, bool)) {
    for o in &ft.objects {
        preorder(&o.object.item, xf * Affine::translate(o.origin.to_vec2()), |it, xf| visit(Held::Item(it.id), xf, repeated));
    }
    if depth >= TABLE_LOOKUP_DEPTH {
        return;
    }
    for n in &ft.notes {
        if let Some(inner) = n.text.frames.first() {
            walk(inner, xf * Affine::translate(n.origin.to_vec2()), repeated, depth + 1, visit);
        }
    }
    for (table, c) in ft.tables.iter().flat_map(|t| t.cells.iter().map(|c| (t.table, c))) {
        let repeated = repeated || c.repeated;
        if c.graphic.is_some() {
            // The picture hides its cell's text.
            visit(Held::Picture(table, c.row, c.col), xf * Affine::translate((c.clip.x0, c.clip.y0)), repeated);
        } else if let Some(inner) = c.text.frames.first() {
            walk(inner, xf * c.text_xf(), repeated, depth + 1, visit);
        }
    }
}
