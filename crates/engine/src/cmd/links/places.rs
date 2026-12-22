//! Where the graphics and text frames of a document show, worked out for all of them together:
//! one walk of the spreads and the stories, each story composed and searched at most once, and
//! each frame placed once. The document says what a story holds; composition says which frame
//! lays it out, and a frame that is itself anchored shows where its own host does.

use std::collections::HashMap;
use std::rc::Rc;

use designcraft_compose::Cache;
use designcraft_doc::{AssetId, Document, Graphic, Item, ItemId, LayerId, Spread, SpreadRef, StoryId};
use designcraft_geom::{Affine, Rect};

use super::in_text::{Held, InText, LaidOut, each_in, laid_out, preorder};

/// Anchoring can't loop; the limit only bounds a damaged document.
const MAX_HOSTS: usize = 64;

/// A graphic showing an asset, on a spread or in text.
#[derive(Clone)]
pub(super) struct Shown<'a> {
    pub graphic: &'a Graphic,
    /// `None` for the picture of a graphic cell, which is no item.
    pub item: Option<&'a Item>,
    /// That cell: its table, row and column.
    pub cell: Option<(u64, usize, usize)>,
    /// The layer it is on: the item's, or for a cell the frame's that shows it.
    pub layer: Option<LayerId>,
    pub page: Option<usize>,
    /// The space the graphic is placed in (its item's, or its cell's) → the spread. While no frame
    /// lays it out, only as far as the anchored object it is in: the size it would show at.
    pub xf: Affine,
    /// The story whose text it is in, if any.
    pub story: Option<StoryId>,
    /// The item on a spread that shows it: itself, or the frame of its text; `None` when overset.
    pub on_spread: Option<ItemId>,
    pub off_page: Option<OffPage>,
}

/// Where a placement on no document page is.
#[derive(Clone)]
pub(super) enum OffPage {
    /// Beside the pages of its spread; `page` is the nearest one.
    Pasteboard,
    /// On the parent spread of this name.
    Parent(String),
}

impl OffPage {
    /// Where what covers `bounds` on `sp` is, when that is on none of its document pages.
    fn of(sp: &Spread, bounds: Rect) -> Option<Self> {
        match &sp.parent {
            Some(parent) => Some(OffPage::Parent(parent.label())),
            None => (!sp.pages.iter().any(|page| page.bounds().overlaps(bounds))).then_some(OffPage::Pasteboard),
        }
    }
}

/// A text frame on a spread.
struct OnSpread<'a> {
    item: &'a Item,
    /// Its parent space → the spread.
    xf: Affine,
    spread: &'a Spread,
    /// The number of the spread's first page; `None` on a parent spread.
    first_page: Option<usize>,
}

/// A frame laying out graphics of its text.
#[derive(Clone)]
struct Host {
    /// The frame on a spread that shows it: itself, or the one it is anchored in.
    on_spread: ItemId,
    /// Its text → the spread.
    text: Affine,
    layer: LayerId,
    page: Option<usize>,
    off_page: Option<OffPage>,
}

/// See the module's description. Everything found in the walk is kept by what it is looked up by;
/// what needs composition is worked out when it is first asked for.
pub(super) struct Places<'a> {
    d: &'a Document,
    cache: &'a Cache,
    /// The graphics on spreads, in document order.
    graphics: HashMap<AssetId, Vec<Shown<'a>>>,
    /// The graphics in text, by story, each story's in the order [`each_in`] gives.
    in_text: HashMap<AssetId, Vec<(StoryId, InText<'a>)>>,
    frames: HashMap<ItemId, OnSpread<'a>>,
    /// The items in text with the stories holding each: more than one for a copy that kept its id.
    anchored: HashMap<ItemId, Vec<(StoryId, &'a Item)>>,
    laid_out: HashMap<StoryId, Rc<LaidOut>>,
    hosts: HashMap<ItemId, Option<Host>>,
}

impl<'a> Places<'a> {
    pub(super) fn of(d: &'a Document, cache: &'a Cache) -> Self {
        let mut graphics: HashMap<AssetId, Vec<Shown>> = HashMap::new();
        let mut frames = HashMap::new();
        let mut next_page = 0;
        for r in d.spread_refs() {
            let Some(spread) = d.spread(r) else { continue };
            let first_page = match r {
                SpreadRef::Doc(_) => {
                    let first = next_page;
                    next_page += spread.pages.len();
                    Some(first)
                }
                SpreadRef::Parent(_) => None,
            };
            for top in &spread.items {
                preorder(top, Affine::IDENTITY, |item, xf| {
                    if let Some(graphic) = item.graphic() {
                        // Spread space: a placement inside a moved group is on the page the group puts it on.
                        let bounds = item.transform_bounds_under(xf);
                        graphics.entry(graphic.asset).or_default().push(Shown {
                            graphic,
                            item: Some(item),
                            cell: None,
                            layer: Some(item.layer),
                            page: first_page.map(|first| first + spread.page_at_x(bounds.center().x).unwrap_or(0)),
                            xf: xf * item.xf,
                            story: None,
                            on_spread: Some(item.id),
                            off_page: OffPage::of(spread, bounds),
                        });
                    } else if item.text_frame().is_some() {
                        frames.entry(item.id).or_insert(OnSpread { item, xf, spread, first_page });
                    }
                });
            }
        }
        let mut in_text: HashMap<AssetId, Vec<(StoryId, InText)>> = HashMap::new();
        let mut anchored: HashMap<ItemId, Vec<(StoryId, &Item)>> = HashMap::new();
        for (story, st) in d.stories.iter() {
            each_in(st, |t| {
                if let Some(graphic) = t.graphic {
                    in_text.entry(graphic.asset).or_default().push((*story, t));
                }
                if let Some(item) = t.item {
                    anchored.entry(item.id).or_default().push((*story, item));
                }
            });
        }
        Places { d, cache, graphics, in_text, frames, anchored, laid_out: HashMap::new(), hosts: HashMap::new() }
    }

    /// Where the graphic `aid` shows: on spreads, then in the text of each story.
    pub(super) fn shown(&mut self, aid: AssetId) -> Vec<Shown<'a>> {
        let mut out = self.graphics.get(&aid).cloned().unwrap_or_default();
        for (story, t) in self.in_text.get(&aid).cloned().unwrap_or_default() {
            let Some(graphic) = t.graphic else { continue };
            let own = t.item.map_or(Affine::IDENTITY, |it| it.xf);
            // Overset, or in a frame that is: no page, and the size it would show at.
            let mut u = Shown {
                graphic,
                item: t.item,
                cell: match t.held {
                    Held::Picture(table, row, col) => Some((table, row, col)),
                    Held::Item(_) => None,
                },
                layer: t.item.map(|it| it.layer),
                page: None,
                xf: t.inside * own,
                story: Some(story),
                on_spread: None,
                off_page: None,
            };
            let at = self.laid_out(story).get(&t.held).copied();
            if let Some((frame, local)) = at
                && let Some(host) = self.host(frame)
            {
                u.on_spread = Some(host.on_spread);
                u.page = host.page;
                u.xf = host.text * local * own;
                u.layer = u.layer.or(Some(host.layer));
                u.off_page = host.off_page;
            }
            out.push(u);
        }
        out
    }

    /// The text frame `id` and, when it is anchored in text, the story holding it.
    pub(super) fn text_frame(&self, id: ItemId) -> Option<(&'a Item, Option<StoryId>)> {
        let on_spread = self.frames.get(&id).map(|f| (f.item, None));
        on_spread.or_else(|| self.anchored.get(&id)?.last().map(|(story, it)| (*it, Some(*story))))
    }

    /// The page text frame `id` shows on: its spread's page, or for one anchored in text the page
    /// of the frame laying it out, through any number of anchored hosts. `None` when one of them
    /// is overset.
    pub(super) fn page_of_frame(&mut self, id: ItemId) -> Option<usize> {
        self.host(id)?.page
    }

    /// The frame laying out item `id`, which is anchored in text or inside an object that is, and
    /// the map from the item's parent space into that frame's text; `None` for an item no story
    /// holds, and when it is overset.
    pub(super) fn host_of(&mut self, id: ItemId) -> Option<(ItemId, Affine)> {
        self.owners(id).into_iter().find_map(|story| self.laid_out(story).get(&Held::Item(id)).copied())
    }

    /// The stories holding item `id` in their text, the latest first.
    pub(super) fn owners(&self, id: ItemId) -> Vec<StoryId> {
        let mut owners: Vec<StoryId> = self.anchored.get(&id).into_iter().flatten().rev().map(|(story, _)| *story).collect();
        owners.dedup();
        owners
    }

    /// The frame on a spread that shows text frame `id`, itself or through any number of anchored
    /// hosts, and the map from the parent space of `id` to the spread. `None` when a host is
    /// overset.
    pub(super) fn on_spread(&mut self, id: ItemId) -> Option<(ItemId, Affine)> {
        let (mut id, mut xf) = (id, Affine::IDENTITY);
        for _ in 0..MAX_HOSTS {
            if let Some(f) = self.frames.get(&id) {
                return Some((id, f.xf * xf));
            }
            let (host, local) = self.host_of(id)?;
            let (frame, _) = self.text_frame(host)?;
            xf = self.d.text_xf(frame) * local * xf;
            id = host;
        }
        None
    }

    /// The last frame of `story` that shows on a spread, which its overset text would follow; for
    /// a story whose frames are themselves in overset text, one of the story that holds them.
    pub(super) fn story_frame(&mut self, story: StoryId) -> Option<ItemId> {
        let d = self.d;
        let mut sid = story;
        for _ in 0..MAX_HOSTS {
            let frames = &d.story(sid)?.frames;
            if let Some((frame, _)) = frames.iter().rev().find_map(|f| self.on_spread(*f)) {
                return Some(frame);
            }
            sid = *self.owners(*frames.last()?).first()?;
        }
        None
    }

    /// What `story` lays out, composed the first time it is asked for.
    fn laid_out(&mut self, story: StoryId) -> Rc<LaidOut> {
        let (d, cache) = (self.d, self.cache);
        Rc::clone(self.laid_out.entry(story).or_insert_with(|| Rc::new(laid_out(&cache.get(d, story, None)))))
    }

    /// Where text frame `id` puts its text; `None` when it is itself in overset text.
    fn host(&mut self, id: ItemId) -> Option<Host> {
        if let Some(host) = self.hosts.get(&id) {
            return host.clone();
        }
        let host = self.find_host(id);
        self.hosts.insert(id, host.clone());
        host
    }

    fn find_host(&mut self, id: ItemId) -> Option<Host> {
        let (on_spread, xf) = self.on_spread(id)?;
        let (item, _) = self.text_frame(id)?;
        let frame = self.frames.get(&on_spread)?;
        // Spread space: a frame inside a moved group is on the page the group puts it on.
        let bounds = frame.item.transform_bounds_under(frame.xf);
        Some(Host {
            on_spread,
            text: xf * self.d.text_xf(item),
            layer: item.layer,
            page: frame.first_page.map(|first| first + frame.spread.page_at_x(bounds.center().x).unwrap_or(0)),
            off_page: OffPage::of(frame.spread, bounds),
        })
    }
}
