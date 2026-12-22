//! Items in spread space: an item inside groups is where the transforms of all of them put it.

use designcraft_geom::{Affine, Rect};

use crate::page::Spread;
use crate::{Document, Item, ItemId, ItemLoc, SpreadRef};

impl Spread {
    /// Visit every item of the spread, members of groups included (pre-order, as
    /// [`Item::walk`]), each with the transform of all groups around it. The item's bounds on the
    /// spread are its [`Item::bounds_under`] that transform.
    pub fn walk_placed<'a>(&'a self, f: &mut impl FnMut(&'a Item, Affine)) {
        let mut stack: Vec<(&Item, Affine)> = self.items.iter().rev().map(|it| (it.as_ref(), Affine::IDENTITY)).collect();
        while let Some((it, around)) = stack.pop() {
            f(it, around);
            let inside = around * it.xf;
            stack.extend(it.children().iter().rev().map(|c| (c.as_ref(), inside)));
        }
    }
}

impl Document {
    /// The bounding box on its spread of the item at `loc`, with the transforms of all groups
    /// around it.
    pub fn spread_bounds(&self, loc: &ItemLoc) -> Option<Rect> {
        self.item_at(loc)?.bounds_under(self.parent_xf(loc))
    }

    /// Absolute page an item sits on: the page under its centre, or the nearest one on the
    /// pasteboard. None on parent spreads.
    pub fn page_of_item(&self, id: ItemId) -> Option<usize> {
        let loc = self.find(id)?;
        let SpreadRef::Doc(si) = loc.spread else { return None };
        let x = self.spread_bounds(&loc).unwrap_or(Rect::ZERO).center().x;
        Some(self.first_page_of_spread(si) + self.spread(loc.spread)?.page_at_x(x).unwrap_or(0))
    }
}
