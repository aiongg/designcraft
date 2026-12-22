//! Making an alternate layout: the pages of a layout copied after the last page, as a layout of their own.

use std::collections::HashMap;
use std::sync::Arc;

use designcraft_doc::{Document, LayoutRange, LiquidRule, Orientation, Page, PageId, PageOwners, Section, SpreadRef, StoryId};
use designcraft_geom::Vec2;
use serde_json::{Value, json};

use super::page_rule::rule_param;
use super::{Adaptation, layout_name, layout_param, section_at, unique_layout_name};
use crate::cmd::object::{CopiedFieldNames, duplicate_from_other_with_story_map};
use crate::cmd::{bad, str_param};
use crate::{Result, Session};

/// The layout to make.
pub(super) struct NewLayout {
    pub name: String,
    /// The size its pages get; `None` keeps each page's.
    pub size: Option<(f64, f64)>,
    /// The page rule its pages get before they are resized; `None` keeps each page's.
    pub rule: Option<LiquidRule>,
    /// Whether the copied stories are linked to the ones they copy.
    pub link: bool,
}

/// `layout.createAlternate`.
pub(super) fn create(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "layout.createAlternate";
    let name = layout_name(ID, str_param(p, "name").unwrap_or("Alternate"))?;
    let size = |k: &str| p.get(k).and_then(Value::as_f64).filter(|v| v.is_finite()).ok_or_else(|| bad(ID, format!("`{k}` is a number")));
    let size = (size("width")?.clamp(1.0, 15_552.0), size("height")?.clamp(1.0, 15_552.0));
    let rule = p.get("rule").map(|_| rule_param(p, ID)).transpose()?;
    let link = flag(ID, p, "linkStories", true)?;
    let from_name = str_param(p, "fromName").map(|v| layout_name(ID, v)).transpose()?;
    let from = match p.get("from") {
        None | Some(Value::Null) => s.doc()?.doc.layouts().into_iter().next().ok_or_else(|| bad(ID, "no layout"))?,
        v => layout_param(ID, &s.doc()?.doc, v)?,
    };
    let new = NewLayout { name, size: Some(size), rule, link };
    let rules = Adaptation::new(s.prefs.scale_strokes);
    s.edit(|d, _| {
        if let Some(name) = from_name {
            let index = d.layouts().iter().position(|l| l.start == from.start);
            let name = unique_layout_name(d, &name, index);
            if let Some(sec) = section_at(d, from.start) {
                sec.layout = Some(name);
            }
        }
        copy_layout(ID, d, &from, &new, rules)
    })
}

/// The option `key`, `default` when it isn't given.
fn flag(id: &str, p: &Value, key: &str, default: bool) -> Result<bool> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v.as_bool().ok_or_else(|| bad(id, format!("`{key}`: true or false"))),
    }
}

/// Copy the pages of layout `from` after the last page as the layout `new`, in one operation: a story that runs over
/// several of them is one story that runs over the copies. → {layout, firstPage, pages, linked}
pub(super) fn copy_layout(id: &str, d: &mut Document, from: &LayoutRange, new: &NewLayout, mut rules: Adaptation) -> Result<Value> {
    if from.start >= from.end || from.end > d.page_count() {
        return Err(bad(id, format!("layout {} has no pages", from.name)));
    }
    let src = d.clone();
    let mut owners = d.page_owners();
    let name = unique_layout_name(d, &new.name, None);
    let copies = insert_copies(d, &src, &owners, from, &name)?;
    // Every page has its size and place before the first object is placed on one.
    set_up_pages(d, &src, &copies, new.rule);
    let stories = copy_objects(d, &src, &copies, &mut owners)?;
    let linked = link_copies(d, &src, &stories, new.link);
    let first = copies.first().map_or(0, |copy| copy.at);
    if let Some((w, h)) = new.size {
        let pages: Vec<usize> = copies.iter().map(|copy| copy.at.saturating_add(1)).collect();
        crate::cmd::layout::resize_pages_owned(d, &owners, &pages, (Some(w), Some(h)), &mut rules);
    }
    let adapted = rules.finish(d);
    let out = json!({"layout": name, "firstPage": first.saturating_add(1), "pages": copies.len(), "linked": linked});
    Ok(crate::cmd::layout::with_adapted(out, adapted))
}

/// A page of the new layout.
struct CopiedPage {
    /// The page it copies, in the source document.
    source: usize,
    /// Where it is now.
    at: usize,
    id: PageId,
}

/// New pages after the last one for the pages of layout `from`, grouped and hidden as those are, with a section of their
/// own that starts layout `name`.
fn insert_copies(d: &mut Document, src: &Document, owners: &PageOwners, from: &LayoutRange, name: &str) -> Result<Vec<CopiedPage>> {
    let last = d.page_count().checked_sub(1);
    let parent = last.and_then(|abs| src.page(abs)).and_then(|page| page.parent);
    let sources = from.start..from.end;
    let ids = d.insert_pages_owned(owners, last, sources.len(), parent)?;
    let pairs: Vec<(usize, PageId)> = sources.clone().zip(ids.iter().copied()).collect();
    d.group_copies(owners, &src.copy_groups(&pairs));
    let first = d.page_positions(&ids).first().copied().unwrap_or_else(|| src.page_count());
    // The new layout starts numbering at 1 and a spread of its own.
    d.sections.retain(|x| x.start != first);
    d.sections.push(Section {
        start: first,
        start_number: Some(1),
        style: Default::default(),
        prefix: String::new(),
        marker: name.to_string(),
        include_prefix: false,
        layout: Some(name.to_string()),
    });
    d.sections.sort_by_key(|x| x.start);
    d.repaginate_owned(owners);
    // The copies of pages on hidden spreads are hidden too.
    let hidden = src.hidden_pages().into_iter().filter(|p| sources.contains(p));
    d.hide_pages(owners, &hidden.map(|p| first.saturating_add(p.saturating_sub(from.start))).collect::<Vec<_>>());
    let at = d.page_positions(&ids);
    Ok(pairs.into_iter().zip(at).map(|((source, id), at)| CopiedPage { source, at, id }).collect())
}

/// Each copy takes everything set on the page it copies, and `rule` when there is one.
fn set_up_pages(d: &mut Document, src: &Document, copies: &[CopiedPage], rule: Option<LiquidRule>) {
    let mut changed = Vec::new();
    for copy in copies {
        let (Some(from), Some((si, pi))) = (src.page(copy.source), d.page_loc(copy.at)) else { continue };
        let Some(page) = d.spreads.get_mut(si).and_then(|sp| Arc::make_mut(sp).pages.get_mut(pi)) else { continue };
        // A copy on the other side of the spine has its dragged columns mirrored.
        let columns = page.columns_from(from);
        *page = Page {
            id: page.id,
            x: page.x,
            side: page.side,
            columns,
            liquid: rule.unwrap_or(from.liquid),
            guides: Vec::new(),
            ..from.clone()
        };
        if changed.last() != Some(&si) {
            changed.push(si);
        }
    }
    for si in changed {
        if let Some(sp) = d.spreads.get_mut(si) {
            Arc::make_mut(sp).relayout();
        }
    }
    // The guides go by where the pages are now.
    for copy in copies {
        let (Some(from), Some((si, pi))) = (src.page(copy.source), d.page_loc(copy.at)) else { continue };
        let Some(page) = d.spreads.get_mut(si).and_then(|sp| Arc::make_mut(sp).pages.get_mut(pi)) else { continue };
        let dx = page.x - from.x;
        page.guides = from.guides.clone();
        for g in page.guides.iter_mut().filter(|g| g.orientation == Orientation::Vertical) {
            g.position += dx;
        }
    }
}

/// Copy the objects of the copied pages, in their stacking order. → each copied story with its copy.
fn copy_objects(d: &mut Document, src: &Document, copies: &[CopiedPage], owners: &mut PageOwners) -> Result<HashMap<StoryId, StoryId>> {
    // For each page of a source spread: the spread of its copy, how far the copy is from it, and the copy.
    let mut targets: HashMap<usize, HashMap<usize, (SpreadRef, Vec2, PageId)>> = HashMap::new();
    let mut spreads = Vec::new();
    for copy in copies {
        let (Some(from), Some((si, pi))) = (src.page(copy.source), src.page_loc(copy.source)) else { continue };
        let (Some(page), Some((to, _))) = (d.page(copy.at), d.page_loc(copy.at)) else { continue };
        if spreads.last() != Some(&si) {
            spreads.push(si);
        }
        targets.entry(si).or_default().insert(pi, (SpreadRef::Doc(to), Vec2::new(page.x - from.x, 0.0), copy.id));
    }
    let (mut placed, mut pages) = (Vec::new(), Vec::new());
    for si in spreads {
        let (Some(sp), Some(targets)) = (src.spreads.get(si), targets.get(&si)) else { continue };
        for it in &sp.items {
            let Some((to, off, page)) = owners.page_on(sp, it).and_then(|pi| targets.get(&pi)) else { continue };
            placed.push((it.id, *to, *off));
            pages.push(*page);
        }
    }
    let (new, stories) = duplicate_from_other_with_story_map(d, src, &placed, &mut CopiedFieldNames::default())?;
    for (id, page) in new.into_iter().zip(pages) {
        owners.record(id, page);
    }
    Ok(stories)
}

/// Link each copied story to the one it copies (Links panel: out of date when that changes), or to none. → how many are
/// linked.
fn link_copies(d: &mut Document, src: &Document, stories: &HashMap<StoryId, StoryId>, link: bool) -> usize {
    let mut linked = 0;
    for (old, new) in stories {
        let to = src.story(*old).filter(|_| link).map(|st| (*old, st.rev));
        if let Some(st) = d.story_mut(*new) {
            st.link = to;
            linked += usize::from(to.is_some());
        }
    }
    linked
}
