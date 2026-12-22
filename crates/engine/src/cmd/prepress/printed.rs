//! The page items that print, as PDF export draws them.

use std::collections::HashSet;
use std::sync::Arc;

use designcraft_compose::Cache;
use designcraft_doc::{AnchoredObject, Content, Document, Graphic, Item, SpreadRef};
use designcraft_geom::Affine;
use designcraft_pdf::{drawn_children, item_exported, layer_exported, shown_parent_items};

use crate::cmd::preflight::page_of;
use crate::separations::sheet_area;

/// An item of a page or in a group or frame, or one anchored in text.
enum Node {
    Item(Arc<Item>),
    Anchored(Arc<AnchoredObject>),
}

impl Node {
    fn item(&self) -> &Item {
        match self {
            Node::Item(it) => it,
            Node::Anchored(o) => &o.item,
        }
    }
}

/// What [`each_printed`] finds.
pub(super) enum Printed<'a> {
    /// A page item. `top`: it stands on the spread or the parent page itself, not inside another.
    Item { it: &'a Item, top: bool },
    /// The graphic of a table cell.
    CellGraphic(&'a Graphic),
}

/// Calls `each` once for every item that prints, with the page it is on (from 0): the items of
/// visible, printable layers that reach a page or its bleed, the parent items its pages show (on
/// the first page that shows them), and what is inside or anchored in either. Hidden and
/// nonprinting items are left out with everything in them. A table cell's graphic comes once for
/// each time the cell is drawn.
pub(super) fn each_printed(d: &Document, cache: &Cache, each: &mut dyn FnMut(Printed<'_>, usize)) {
    // Also stops an anchored object that would contain its own frame.
    let mut seen = HashSet::new();
    for (si, sp) in d.spreads.iter().enumerate() {
        let first = d.first_page_of_spread(si);
        // Each with its page and the page its text is composed for (a parent item's, per page).
        let mut stack: Vec<(Node, usize, Option<usize>, bool)> = Vec::new();
        for pi in 0..sp.pages.len() {
            let page = first + pi;
            stack.extend(shown_parent_items(d, si, pi).into_iter().map(|(_, it)| (Node::Item(it.clone()), page, Some(page), true)));
        }
        let area = sheet_area(d, si);
        for it in sp.items.iter().filter(|it| d.layer(it.layer).is_some_and(layer_exported)) {
            let b = it.bounds();
            if area.is_some_and(|a| b.x1 >= a.x0 && b.x0 <= a.x1 && b.y1 >= a.y0 && b.y0 <= a.y1) {
                let page = page_of(d, SpreadRef::Doc(si), it, Affine::IDENTITY).unwrap_or(first);
                stack.push((Node::Item(it.clone()), page, None, true));
            }
        }
        // Items are taken from the end: turned round, the first page's come first.
        stack.reverse();
        while let Some((node, page, composed, top)) = stack.pop() {
            let it = node.item();
            if !item_exported(it) || !seen.insert(it.id) {
                continue;
            }
            each(Printed::Item { it, top }, page);
            stack.extend(drawn_children(it).map(|child| (Node::Item(child.clone()), page, composed, false)));
            let Content::Text(tf) = &it.content else { continue };
            let story = cache.get(d, tf.story, composed);
            let mut frames: Vec<_> = story.frame(it.id).into_iter().collect();
            while let Some(frame) = frames.pop() {
                stack.extend(frame.objects.iter().map(|o| (Node::Anchored(o.object.clone()), page, composed, false)));
                frames.extend(frame.notes.iter().filter_map(|n| n.text.frames.first()));
                for cell in frame.tables.iter().flat_map(|t| &t.cells) {
                    if let Some(g) = &cell.graphic {
                        each(Printed::CellGraphic(g), page);
                    }
                    frames.extend(cell.text.frames.first());
                }
            }
        }
    }
}
