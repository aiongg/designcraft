//! Making an alternate layout: the pages of a layout copied after the last page, as a layout of their own.

use std::collections::HashMap;
use std::sync::Arc;

use designcraft_doc::build::PRESETS;
use designcraft_doc::{Document, LayoutRange, LayoutText, LineFitting, LiquidRule, Orientation, Page, PageId, PageOwners, Section, SpreadRef, StoryId};
use designcraft_geom::Vec2;
use serde_json::{Value, json};

use super::layout_text;
use super::page_rule::rule_param;
use super::story_places::StoryPlaces;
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
    /// Whether the copied text uses copies of the text styles, in a style group named after the layout.
    pub copy_styles: bool,
    /// Whether forced line breaks, discretionary hyphens and manual kerning are taken out of the copied text.
    pub smart_reflow: bool,
}

const ID: &str = "layout.createAlternate";

/// The longest side of a page, in points.
const MAX_SIDE: f64 = 15_552.0;

/// `layout.createAlternate`.
pub(super) fn create(s: &mut Session, p: &Value) -> Result<Value> {
    let new = NewLayout {
        name: match given(p, "name") {
            None => "Alternate".to_string(),
            Some(v) => layout_name(ID, v.as_str().unwrap_or_default())?,
        },
        size: Some(oriented(size_param(p)?, orientation_param(p)?)),
        rule: rule_choice(p)?,
        link: flag(p, "linkStories", true)?,
        copy_styles: flag(p, "copyTextStyles", false)?,
        smart_reflow: flag(p, "smartTextReflow", false)?,
    };
    let from_name = str_param(p, "fromName").map(|v| layout_name(ID, v)).transpose()?;
    let from = match given(p, "from") {
        None => s.doc()?.doc.layouts().into_iter().next().ok_or_else(|| bad(ID, "no layout"))?,
        v => layout_param(ID, &s.doc()?.doc, v)?,
    };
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

/// The parameter `key`; `null` counts as not given.
fn given<'a>(p: &'a Value, key: &str) -> Option<&'a Value> {
    p.get(key).filter(|v| !v.is_null())
}

/// The page rule every copy gets; `None` when each keeps its page's.
fn rule_choice(p: &Value) -> Result<Option<LiquidRule>> {
    match given(p, "rule") {
        None => Ok(None),
        Some(v) if v == "preserve" => Ok(None),
        Some(_) => match rule_param(p, ID) {
            Ok(rule) => Ok(Some(rule)),
            Err(_) => Err(bad(ID, "`rule`: preserve|off|scale|reCenter|guideBased|objectBased|controlledByParent")),
        },
    }
}

/// `preset`, a name of the page size list, or else `width` and `height`.
fn size_param(p: &Value) -> Result<(f64, f64)> {
    if let Some(v) = given(p, "preset") {
        let name = v.as_str().ok_or_else(|| bad(ID, "`preset` is a name"))?;
        let preset = PRESETS.iter().find(|x| x.name.eq_ignore_ascii_case(name)).ok_or_else(|| bad(ID, format!("no preset `{name}`")))?;
        return Ok((preset.width, preset.height));
    }
    let side = |k: &str| {
        let points = p.get(k).and_then(Value::as_f64).filter(|v| v.is_finite());
        points.map(|v| v.clamp(1.0, MAX_SIDE)).ok_or_else(|| bad(ID, format!("`{k}` is a number")))
    };
    Ok((side("width")?, side("height")?))
}

/// Whether `orientation` asks for landscape; `None` when it isn't given.
fn orientation_param(p: &Value) -> Result<Option<bool>> {
    match given(p, "orientation").map(Value::as_str) {
        None => Ok(None),
        Some(Some("portrait")) => Ok(Some(false)),
        Some(Some("landscape")) => Ok(Some(true)),
        Some(_) => Err(bad(ID, "`orientation`: portrait|landscape")),
    }
}

/// The size turned to the orientation asked for. A square stays as it is.
fn oriented((width, height): (f64, f64), landscape: Option<bool>) -> (f64, f64) {
    match landscape {
        Some(true) if width < height => (height, width),
        Some(false) if width > height => (height, width),
        _ => (width, height),
    }
}

/// `layout.alternate.list`: the layouts in page order, the size being the first page's.
pub(super) fn list(d: &Document) -> Value {
    let layouts = d.layouts();
    let mut linked = vec![0_usize; layouts.len()];
    let places = StoryPlaces::new(d);
    for st in d.stories.values().filter(|st| st.link.is_some()) {
        if let Some(n) = places.page_of(d, st.id).and_then(|abs| linked.get_mut(d.layout_of(abs))) {
            *n += 1;
        }
    }
    let row = |(l, linked): (&LayoutRange, usize)| {
        let first = d.page(l.start);
        let mut rules = (l.start..l.end).filter_map(|abs| d.page(abs)).map(|page| page.liquid);
        let rule = rules.next().unwrap_or_default();
        json!({
            "name": l.name,
            "firstPage": l.start.saturating_add(1),
            "pages": l.end.saturating_sub(l.start),
            "width": first.map(|page| page.width),
            "height": first.map(|page| page.height),
            "rule": if rules.all(|other| other == rule) { json!(rule) } else { json!("mixed") },
            "linkedStories": linked,
        })
    };
    Value::Array(layouts.iter().zip(linked).map(row).collect())
}

/// The option `key`, `default` when it isn't given.
fn flag(p: &Value, key: &str, default: bool) -> Result<bool> {
    given(p, key).map_or(Ok(default), |v| v.as_bool().ok_or_else(|| bad(ID, format!("`{key}`: true or false"))))
}

/// Copy the pages of layout `from` after the last page as the layout `new`, in one operation: a story that runs over
/// several of them is one story that runs over the copies. → {layout, firstPage, pages, size, linked,
/// copiedStyles, reflowed}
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
    let (copied, reflowed) = set_up_text(id, d, from, &name, new, &stories)?;
    let first = copies.first().map_or(0, |copy| copy.at);
    if let Some((w, h)) = new.size {
        let pages: Vec<usize> = copies.iter().map(|copy| copy.at.saturating_add(1)).collect();
        crate::cmd::layout::resize_pages_owned(d, &owners, &pages, (Some(w), Some(h)), &mut rules);
    }
    let adapted = rules.finish(d);
    let size = d.page(first).map(|page| [page.width, page.height]);
    let out = json!({
        "layout": name,
        "firstPage": first.saturating_add(1),
        "pages": copies.len(),
        "size": size,
        "linked": linked,
        "copiedStyles": copied,
        "reflowed": reflowed,
    });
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
        layout_text: None,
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

/// Give the copied text the styles and the reflow that `new` asks for, and note them for Update Link on the section that
/// starts the new layout, `name`. → how many styles were copied, and what the reflow took out.
fn set_up_text(
    id: &str,
    d: &mut Document,
    from: &LayoutRange,
    name: &str,
    new: &NewLayout,
    stories: &HashMap<StoryId, StoryId>,
) -> Result<(usize, LineFitting)> {
    let mut settings = LayoutText { style_group: None, smart_reflow: new.smart_reflow };
    let mut copied = 0;
    if new.copy_styles {
        let (group, styles) = layout_text::new_group(id, d, name, from.start)?;
        (settings.style_group, copied) = (Some(group), styles);
    }
    let stories: Vec<StoryId> = stories.values().copied().collect();
    let (more, reflowed) = layout_text::apply(id, d, &stories, &settings)?;
    if new.link
        && settings != LayoutText::default()
        && let Some(sec) = d.sections.iter_mut().find(|sec| sec.layout.as_deref() == Some(name))
    {
        sec.layout_text = Some(settings);
    }
    Ok((copied.saturating_add(more), reflowed))
}
