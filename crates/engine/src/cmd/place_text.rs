//! File › Place of text files (plain text, Word, RTF): into the text insertion point, the
//! selected frame, or a new frame on the page; with autoflow, pages and threaded frames are added
//! until the whole story fits (InDesign's Shift-click with a loaded text cursor).

use std::collections::HashMap;

use designcraft_doc::{
    CharacterStyle, Content, Document, PageId, PageSide, ParaFormat, ParagraphStyle, SpreadRef, StartParagraph, Story, StoryId, TextDirection,
    TextFileLink, TextSel,
};
use designcraft_geom::Rect;
use serde_json::{Value, json};

use super::bad;
use super::flow::{AddPages, FlowFrames, FlowMode, FlowOptions, MAX_PAGES, characters_left};
use crate::{Result, Session};

mod cell;
mod refresh;
mod sheet;

/// Add the imported styles the document doesn't have yet (existing styles win, as in InDesign's
/// default style-conflict option).
/// How imported styles that share a name with the document's are handled (Word Import Options).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Conflict {
    /// Use the document's definition.
    UseExisting,
    /// The imported definition replaces the document's.
    Redefine,
    /// Import under a new name (`Name_wrd_1`).
    AutoRename,
}

impl Conflict {
    fn parse(c: &str, command: &str) -> Result<Self> {
        match c {
            "useExisting" | "" => Ok(Conflict::UseExisting),
            "redefine" => Ok(Conflict::Redefine),
            "autoRename" => Ok(Conflict::AutoRename),
            c => Err(bad(command, format!("unknown styleConflicts `{c}` (useExisting, redefine, autoRename)"))),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Conflict::UseExisting => "useExisting",
            Conflict::Redefine => "redefine",
            Conflict::AutoRename => "autoRename",
        }
    }
}

/// Map imported style names (`styleMap`) and resolve name clashes in the import before it lands.
/// Paragraph and character mappings are each validated against their own destination namespace so a
/// deleted style in one namespace cannot fall through to a same-named style in the other.
/// Returns `(para_map, char_map)` with the active mappings and the names Auto Rename chose.
fn map_styles(
    d: &Document,
    imp: &mut designcraft_textimport::Imported,
    para_in: &std::collections::HashMap<String, String>,
    char_in: &std::collections::HashMap<String, String>,
    separated: bool,
    conflict: Conflict,
) -> (std::collections::HashMap<String, String>, std::collections::HashMap<String, String>) {
    let st = &d.styles;
    let para_map: std::collections::HashMap<String, String> =
        para_in.iter().filter(|(_, to)| st.para(to).is_some()).map(|(k, v)| (k.clone(), v.clone())).collect();
    let char_map: std::collections::HashMap<String, String> =
        char_in.iter().filter(|(_, to)| st.char_style(to).is_some()).map(|(k, v)| (k.clone(), v.clone())).collect();
    let mut para_rename = para_map.clone();
    let mut char_rename = char_map.clone();
    if conflict == Conflict::AutoRename {
        for s in imp.para_styles.iter().filter(|s| !para_map.contains_key(&s.name) && st.para(&s.name).is_some()) {
            if let Some(n) = (1..=st.paragraph.len() + 1).map(|i| format!("{}_wrd_{i}", s.name)).find(|n| st.para(n).is_none()) {
                para_rename.insert(s.name.clone(), n);
            }
        }
        for s in imp.char_styles.iter().filter(|s| !char_map.contains_key(&s.name) && st.char_style(&s.name).is_some()) {
            if let Some(n) = (1..=st.character.len() + 1).map(|i| format!("{}_wrd_{i}", s.name)).find(|n| st.char_style(n).is_none()) {
                char_rename.insert(s.name.clone(), n);
            }
        }
    }
    if para_rename.is_empty() && char_rename.is_empty() {
        return (std::collections::HashMap::new(), std::collections::HashMap::new());
    }
    let mut para_names: std::collections::HashSet<String> = imp.para_styles.iter().map(|s| s.name.clone()).collect();
    let mut char_names: std::collections::HashSet<String> = imp.char_styles.iter().map(|s| s.name.clone()).collect();
    // Mapped styles aren't imported; renamed ones come in under their new name.
    imp.para_styles.retain(|s| !para_map.contains_key(&s.name));
    imp.char_styles.retain(|s| !char_map.contains_key(&s.name));
    for s in &mut imp.para_styles {
        if let Some(n) = para_rename.get(&s.name) {
            s.name = n.clone();
        }
        if let Some(b) = s.based_on.as_ref().and_then(|b| para_rename.get(b)) {
            s.based_on = Some(b.clone());
        }
    }
    for s in &mut imp.char_styles {
        if let Some(n) = char_rename.get(&s.name) {
            s.name = n.clone();
        }
        if let Some(b) = s.based_on.as_ref().and_then(|b| char_rename.get(b)) {
            s.based_on = Some(b.clone());
        }
    }
    // The story and every text inside it (table cells, footnotes).
    imp.story.for_each_text_mut(&mut |s| {
        let n = s.len();
        s.format_paras(0..n, |p| {
            para_names.insert(p.style.clone());
            if let Some(m) = para_rename.get(&p.style) {
                p.style = m.clone();
            }
        });
        s.format_chars(0..n, |f| {
            if !f.style.is_empty() {
                char_names.insert(f.style.clone());
            }
            if let Some(m) = char_rename.get(&f.style) {
                f.style = m.clone();
            }
        });
    });
    if separated {
        return (para_rename, char_rename);
    }
    let para_out = para_rename.into_iter().filter(|(k, _)| para_names.contains(k) || !char_names.contains(k)).collect();
    let char_out = char_rename.into_iter().filter(|(k, _)| char_names.contains(k) || !para_names.contains(k)).collect();
    (para_out, char_out)
}

fn add_styles(d: &mut Document, imp: &designcraft_textimport::Imported, conflict: Conflict) {
    let st = d.styles_mut();
    if conflict == Conflict::Redefine {
        for s in &imp.para_styles {
            if let Some(ps) = st.paragraph.iter_mut().find(|p| p.name == s.name) {
                (ps.para, ps.chars) = (s.para.clone(), s.chars.clone());
            }
        }
        for s in &imp.char_styles {
            if let Some(cs) = st.character.iter_mut().find(|c| c.name == s.name) {
                cs.chars = s.chars.clone();
            }
        }
    }
    for s in &imp.para_styles {
        if st.para(&s.name).is_none() {
            st.paragraph.push(ParagraphStyle {
                name: s.name.clone(),
                based_on: s.based_on.clone().or_else(|| Some(designcraft_doc::story::BASIC_PARAGRAPH.into())),
                next_style: None,
                para: s.para.clone(),
                chars: s.chars.clone(),
                shortcut: String::new(),
            });
        }
    }
    for s in &imp.char_styles {
        if !st.character.iter().any(|c| c.name == s.name) {
            st.character.push(CharacterStyle { name: s.name.clone(), based_on: s.based_on.clone(), chars: s.chars.clone(), shortcut: String::new() });
        }
    }
}

/// Does `story` hold a footnote, in its text or in a table cell?
fn holds_notes(story: &Story) -> bool {
    !story.notes.is_empty() || story.tables.values().any(|t| t.cells.iter().any(|c| holds_notes(&c.text)))
}

/// The paragraph styles of `story`'s own text and its table cells' (not its footnotes').
fn body_styles(story: &Story, into: &mut std::collections::HashSet<String>) {
    into.extend(story.paras.iter().map(|p| p.style.clone()));
    for cell in story.tables.values().flat_map(|t| &t.cells) {
        body_styles(&cell.text, into);
    }
}

/// The first footnote paragraph style that is a footnote style, in `story`'s footnotes and then
/// its table cells': not [Basic Paragraph], not one of `body`'s, not the file's default (`skip`),
/// and one the document has.
fn first_note_style(d: &Document, story: &Story, body: &std::collections::HashSet<String>, skip: Option<&str>) -> Option<String> {
    use designcraft_doc::story::BASIC_PARAGRAPH;
    story
        .notes
        .iter()
        .flat_map(|n| &n.text.paras)
        .map(|p| &p.style)
        .find(|s| *s != BASIC_PARAGRAPH && !body.contains(*s) && skip != Some(s.as_str()) && d.styles.para(s).is_some())
        .cloned()
        .or_else(|| story.tables.values().flat_map(|t| &t.cells).find_map(|c| first_note_style(d, &c.text, body, skip)))
}

/// The first footnote paragraph with a footnote style, when the document has no footnote
/// paragraph style set yet (it is [Basic Paragraph]): the Footnote Options use it from then on,
/// so one style controls the book's footnotes. A document that already has one keeps it, and a
/// style the imported body text uses (a footnote without a style of its own takes the default
/// one) is not a footnote style. Nor is the file's default paragraph style (`default_para`, as
/// placed), which a footnote takes when it names none even if no body paragraph is left in it.
/// A footnote that names that style itself is skipped too: the file doesn't tell them apart.
fn adopt_note_style(d: &mut Document, text: &Story, default_para: Option<&str>) {
    use designcraft_doc::story::BASIC_PARAGRAPH;
    if d.footnote_options.para_style != BASIC_PARAGRAPH {
        return;
    }
    let mut body = Default::default();
    body_styles(text, &mut body);
    if let Some(style) = first_note_style(d, text, &body, default_para) {
        d.footnote_options.para_style = style;
    }
}

/// "Remove styles and formatting": every paragraph [Basic Paragraph], no local formatting, in the
/// footnotes and table cells too.
fn strip(story: &mut Story) {
    story.for_each_text_mut(&mut |s| {
        let n = s.len();
        s.format_paras(0..n, |p| *p = ParaFormat { table: p.table, ..Default::default() });
        s.format_chars(0..n, |f| *f = Default::default());
    });
}

/// The story's whole text replaced by the import's (its frames stay).
fn fill(story: &mut Story, from: &Story) {
    let n = story.len();
    story.delete(0..n);
    story.insert_story(0, from);
    if let (Some(first), Some(p0)) = (from.paras.first(), story.paras.first_mut()) {
        *p0 = ParaFormat { table: p0.table, ..first.clone() };
    }
}

/// The link a story placed from `path` keeps (Create Links When Placing Text and Spreadsheet Files).
/// `before`: the file's size and time before `bytes` were read (its time is kept only when the
/// size matches what was read and it can be trusted, see [`super::links::settled`]).
fn text_link(
    path: &str,
    bytes: &[u8],
    before: Option<designcraft_doc::Fingerprint>,
    (para_map, char_map): (std::collections::HashMap<String, String>, std::collections::HashMap<String, String>),
    conflict: Conflict,
    remove: bool,
    story: &Story,
) -> TextFileLink {
    TextFileLink {
        path: path.to_string(),
        size: bytes.len() as u64,
        hash: super::links::fnv_hex(bytes),
        mtime: before.filter(|f| f.size == bytes.len() as u64 && super::links::settled(f)).map_or(0, |f| f.mtime),
        style_map: para_map.into_iter().collect(),
        char_style_map: Some(char_map.into_iter().collect()),
        style_conflicts: conflict.name().into(),
        remove_styles: remove,
        story_hash: super::links::story_hash(story),
        sheet: None,
        table: None,
    }
}

/// Update Link of a linked text file: `bytes` (read from `path`) imported again into the story
/// with the import options it was placed with, keeping its frames. Returns the import's warnings,
/// and whether the update replaced what the story held: a spreadsheet placed Formatted on First
/// Import keeps its formatting and has only its table's cell texts replaced, so it replaces only
/// when a text it held changed or a row or column went. A file that no longer has the linked worksheet or range
/// name fails with the import error before anything changes.
pub(crate) fn reimport(
    d: &mut Document,
    sid: StoryId,
    path: &str,
    bytes: &[u8],
    before: Option<designcraft_doc::Fingerprint>,
) -> Result<(Vec<String>, bool)> {
    let link =
        d.story(sid).and_then(|s| s.file_link.clone()).ok_or_else(|| bad("links.update", format!("story {} isn't linked to a file", sid.0)))?;
    let name = std::path::Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().to_string());
    let options = link.sheet.as_deref().cloned().unwrap_or_default();
    let mut imp = designcraft_textimport::import_with(&name, bytes, &options).map_err(|e| bad("links.update", format!("{name}: {e}")))?;
    let spreadsheet = designcraft_textimport::is_spreadsheet(&name, bytes);
    if link.remove_styles {
        strip(&mut imp.story);
        imp.para_styles.clear();
        imp.char_styles.clear();
    }
    let conflict = Conflict::parse(&link.style_conflicts, "links.update")?;
    let separated = link.char_style_map.is_some();
    let para_in: std::collections::HashMap<String, String> = link.style_map.into_iter().collect();
    let char_in: std::collections::HashMap<String, String> = link.char_style_map.map(|m| m.into_iter().collect()).unwrap_or_else(|| para_in.clone());
    let maps = map_styles(d, &mut imp, &para_in, &char_in, separated, conflict);
    add_styles(d, &imp, conflict);
    if spreadsheet {
        sheet::quotes(d, &mut imp.story, &options);
    }
    // Text on a path holds no tables, on update as on the first placement.
    let on_path = crate::cmd::edit::story_on_path(d, sid);
    let n = crate::cmd::edit::slice_for_story(d, sid, &mut imp.story);
    if n > 0 {
        imp.warnings.push(crate::cmd::edit::tables_as_text_warning(n));
    }
    let once = spreadsheet && !on_path && options.table == designcraft_doc::SheetTable::FormattedOnce;
    // A story without the linked table to refresh is rebuilt.
    let linked = d.story(sid).filter(|_| once).and_then(|story| refresh::linked_table(story, link.table));
    let styles = std::sync::Arc::clone(&d.styles);
    let refreshed = match (d.story_mut(sid), linked) {
        (Some(story), Some(id)) => refresh::refresh(&styles, story, id, &imp.story),
        _ => None,
    };
    let replaced = refreshed.as_ref().is_none_or(|(_, changed)| *changed);
    let kept = refreshed.as_ref().and(linked);
    if let Some((more, _)) = refreshed {
        imp.warnings.extend(more);
    } else {
        if spreadsheet {
            let more = sheet::adopt(d, &mut imp, &options, sheet::MissingStyle::Warn)?;
            imp.warnings.extend(more);
        }
        let story = d.story_mut(sid).ok_or(designcraft_doc::DocError::NoStory(sid))?;
        fill(story, &imp.story);
    }
    let story = d.story_mut(sid).ok_or(designcraft_doc::DocError::NoStory(sid))?;
    // A rebuilt story holds only the import, so its first table is the spreadsheet's.
    let table = kept.or_else(|| spreadsheet.then(|| refresh::first_table(story)).flatten());
    let sheet = spreadsheet.then(|| Box::new(options));
    story.file_link = Some(TextFileLink { sheet, table, ..text_link(path, bytes, before, maps, conflict, link.remove_styles, story) });
    Ok((imp.warnings, replaced))
}

/// Is the story overset in its frames, how much text do its full frames hold (bytes, frames), and
/// how many frames does the overset text start on its own (breaks, Start Paragraph options)?
/// Last, how many table rows are set: they move on while the story stays cut at their table.
/// A frame a column, frame or page break ends early is left out: it says nothing about how much
/// a frame holds. So is one a Start Paragraph option ends early (#1209).
fn fit(d: &Document, sid: StoryId) -> (Option<usize>, usize, usize, usize, usize) {
    let cs = designcraft_compose::compose_story(d, sid, &Default::default());
    let Some(story) = d.story(sid) else { return (cs.overset_at, 0, 0, 0, 0) };
    let text = story.text.as_str();
    let ranges = story.para_ranges();
    let deleted = designcraft_compose::deleted_paras(story, &ranges);
    let placed = |p: usize| !deleted.get(p).copied().unwrap_or(false);
    let starts = |p: usize| placed(p) && story.paras.get(p).is_some_and(|pf| d.styles.resolve_para(pf).0.start_paragraph != StartParagraph::Anywhere);
    // A frame's range stops before the paragraph's return; composing skips deleted paragraphs.
    let moved_on = |end: usize| {
        let next = if text.as_bytes().get(end) == Some(&b'\n') { end.saturating_add(1) } else { end };
        next.checked_sub(1).is_some_and(|i| text.as_bytes().get(i) == Some(&b'\n'))
            && (story.para_at(next)..story.paras.len()).find(|&p| placed(p)).is_some_and(starts)
    };
    let (mut held, mut full) = (0, 0);
    for f in &cs.frames {
        let Some(shown) = text.get(f.range.clone()) else { continue };
        if !shown.is_empty() && !shown.chars().any(designcraft_doc::is_break_char) && !moved_on(f.range.end) {
            held += shown.len();
            full += 1;
        }
    }
    let forced = cs.overset_at.map_or(0, |at| {
        let first = story.para_at(at);
        // The paragraph the overset text starts with counts when it starts there.
        let from = if at.checked_sub(1).is_none_or(|i| text.as_bytes().get(i) == Some(&b'\n')) { first } else { first.saturating_add(1) };
        // Once per paragraph: after a break, its start option only fixes odd or even page parity.
        let sent = (from..ranges.len())
            .filter(|&p| starts(p) || (placed(p) && designcraft_compose::previous_visible_break(d, story, &ranges, &deleted, p).is_some()))
            .count();
        // A break inside a paragraph moves the rest of it.
        let inside: usize = (first..ranges.len())
            .filter(|&p| placed(p))
            .filter_map(|p| Some((p, ranges.get(p)?.clone())))
            .map(|(p, r)| {
                let Some(t) = text.get(r.clone()) else { return 0 };
                let last = t.char_indices().next_back().map(|(i, _)| i);
                t.char_indices()
                    .filter(|&(i, c)| {
                        designcraft_doc::is_break_char(c)
                            && Some(i) != last
                            && r.start.saturating_add(i) >= at
                            && designcraft_compose::visible_break(d, story, p, r.start.saturating_add(i)).is_some()
                    })
                    .count()
            })
            .sum();
        sent.saturating_add(inside)
    });
    let rows = cs.frames.iter().flat_map(|f| &f.tables).map(|t| t.rows.len()).sum();
    (cs.overset_at, held, full, forced, rows)
}

/// The frames autoflow sets on a page: one per column inside the margins, in the order a story
/// of direction `dir` runs through them. A vertical story gets one frame on the live area.
fn flow_rects(d: &Document, dir: TextDirection, vertical: bool, page: usize) -> Vec<Rect> {
    let Some(p) = d.page(page) else { return Vec::new() };
    if vertical {
        return vec![p.margin_rect()];
    }
    let mut cols = p.column_rects();
    if dir == TextDirection::RightToLeft {
        cols.reverse();
    }
    cols
}

fn same_rect(a: Rect, b: Rect) -> bool {
    [a.x0 - b.x0, a.y0 - b.y0, a.x1 - b.x1, a.y1 - b.y1].iter().all(|v| v.abs() < 0.01)
}

/// Thread new frames until the story fits: first into the columns after the last frame's column
/// on its page (when it sits in one), then one frame per column on each page that follows it,
/// whatever else the page holds, and on each page it adds. `opts` says which of those pages it
/// uses, where it adds pages and which frames it sets on them. From a frame that overrides a
/// parent's text frame, a command's autoflow goes on in overrides of the parent's frames, and in
/// columns only on pages that show none.
/// Empty frames it made at the end of the thread are removed again; a page it added that holds
/// only such a frame goes with it. Returns pages added.
/// Text no page can hold (a table row or inline graphic taller than the column, or any text when
/// the default text frame style leaves the new frames no column with width) stays overset.
/// A story on a parent spread doesn't autoflow: its frames thread only on that parent. Errors
/// name `cmd`, the command that autoflows.
pub(crate) fn autoflow(d: &mut Document, sid: StoryId, opts: FlowOptions, cmd: &str) -> Result<usize> {
    let FlowOptions { following: use_following, add, frames, keep_sides, max_pages } = opts;
    let last = d.story(sid).and_then(|s| s.frames.last().copied()).ok_or_else(|| bad(cmd, "the story has no frame"))?;
    if !matches!(d.find(last).map(|l| l.spread), Some(SpreadRef::Doc(_))) {
        return Err(bad(cmd, "autoflow works only from a frame on a document page"));
    }
    let (dir, story_vertical) = d.story(sid).map(|s| (s.direction, s.vertical)).ok_or_else(|| bad(cmd, "no such story"))?;
    // One frame per page, on the live area.
    let vertical = story_vertical || frames != FlowFrames::PerColumn;
    let flow = Flow { dir, vertical, frames, parent_frames: use_following.then_some(last) };
    let sides = keep_sides.then(|| super::flow::page_sides(d));
    let mut added = 0;
    let mut made: Vec<Made> = Vec::new();
    let mut new_pages = Vec::new();
    let mut first = true;
    // The next page of the document autoflow may set frames on; it only moves forward.
    let mut following = 0;
    // How far the text had got when pages were last added, and how often in a row it got no further.
    let (mut reached, mut stalled) = (None, 0);
    let mut capped = false;
    // The most pages to add at once. It starts small, so text that fits on no page costs only a few,
    // and grows fourfold while the text gets further.
    let mut batch = 3_usize;
    loop {
        let (overset, held, full, forced, rows) = fit(d, sid);
        let Some(at) = overset else { break };
        let len = d.story(sid).map_or(0, |s| s.len());
        // Frames still needed at the rate the full ones are filled, plus one per frame the text
        // starts on its own (at least one); with neither to go by yet, one more.
        let rate = held.checked_div(full).map_or(0, |per_frame| len.saturating_sub(at).div_ceil(per_frame.max(1)));
        let want = rate.saturating_add(forced).max(1);
        let last = *d.story(sid).and_then(|s| s.frames.last()).ok_or_else(|| bad(cmd, "the story has no frame"))?;
        let page = d.page_of_item(last).unwrap_or(d.page_count().saturating_sub(1));
        let layer = d.default_layer();
        let mut prev = last;
        if std::mem::take(&mut first) {
            // In a parent's text frame the text goes on in the parent's frames, not in the columns.
            let parents = flow.parent_frames.and_then(|start| super::primary_frame::parent_frames_on_page(d, page, start));
            let rects = if parents.is_some() { Vec::new() } else { flow_rects(d, dir, vertical, page) };
            if set_parent_frames(d, page, parents.unwrap_or_default(), &mut prev, &mut made)? {
                continue;
            }
            let next = d.item(last).and_then(|it| rects.iter().position(|r| same_rect(*r, it.bounds()))).map_or(rects.len(), |k| k + 1);
            if let (Some(rest), Some((si, _))) = (rects.get(next..).filter(|r| !r.is_empty()), d.page_loc(page)) {
                // Whole pages: an estimate that stops inside one would leave its later columns out
                // of the thread for good. The cleanup below takes the frames the text doesn't reach.
                for r in rest {
                    prev = add_flow_frame(d, si, *r, layer, prev)?;
                    made.push(Made { frame: prev, left_out: None });
                }
                continue;
            }
        }
        following = following.max(page + 1);
        if use_following && following < d.page_count() {
            let mut left = want;
            while left > 0 && following < d.page_count() {
                let frames = made.len();
                flow_onto_page(d, following, flow, &mut prev, &mut made, cmd)?;
                left = left.saturating_sub(made.len().saturating_sub(frames));
                following += 1;
            }
            continue;
        }
        if add == AddPages::Never {
            break;
        }
        // The pages added here are all alike: once several take nothing more, none will. More than
        // one try, as a Start Paragraph option can skip a page.
        let before = reached.replace((at, rows));
        stalled = if before == Some((at, rows)) { stalled + 1 } else { 0 };
        if before.is_some() && stalled == 0 {
            batch = batch.saturating_mul(4);
        }
        if stalled >= 3 {
            break;
        }
        if added >= max_pages {
            capped = true;
            break;
        }
        let place = add_at(d, page, add);
        let after = place.after;
        let per_page = if vertical { 1 } else { d.page(after).map_or(1, |p| p.column_rects().len().max(1)) };
        let pages = if stalled > 0 { 1 } else { want.div_ceil(per_page).clamp(1, batch.min(max_pages - added)) };
        let first_frame = made.len();
        let batch_pages = add_flow_pages(d, place, pages, flow, prev, &mut made, cmd)?;
        let new_frames: Vec<_> = made[first_frame..].iter().map(|m| m.frame).collect();
        if !usable_frames(d, sid, at, &new_frames) {
            // The default text frame style leaves the new frames no room: take them and their
            // pages out again and leave the rest overset.
            for m in made.drain(first_frame..).rev() {
                d.remove_item(m.frame)?;
            }
            d.delete_pages(&(after + 1..=after + pages).collect::<Vec<_>>())?;
            break;
        }
        new_pages.extend(batch_pages);
        added += pages;
    }
    let cs = designcraft_compose::compose_story(d, sid, &Default::default());
    while let Some(m) = made.last() {
        let f = m.frame;
        let frames = d.story(sid).map_or(&[][..], |s| s.frames.as_slice());
        let [.., before, tail] = frames else { break };
        if *tail != f || cs.frame(f).is_some_and(|ft| !ft.range.is_empty()) {
            break;
        }
        let page = d.page_of_item(f);
        if d.page_of_item(*before) != page {
            // The first frame on its page: the estimate asked for more pages than the text needs.
            // Drop the page too when autoflow added it and the frame is all it holds; a page the
            // document had keeps whatever else is on it.
            match page.filter(|pg| d.page(*pg).is_some_and(|p| new_pages.contains(&p.id))) {
                Some(pg) => {
                    let alone = d.spreads.iter().flat_map(|sp| sp.items.iter()).all(|it| it.id == f || d.page_of_item(it.id) != Some(pg));
                    if !alone {
                        break;
                    }
                    d.remove_item(f)?;
                    d.delete_pages(&[pg])?;
                    added = added.saturating_sub(1);
                }
                None => m.take_out(d)?,
            }
        } else {
            m.take_out(d)?;
        }
        made.pop();
    }
    if let Some(sides) = sides.filter(|_| added > 0) {
        added += balance_page(d, sid, &sides, flow, cmd)?;
    }
    // Not an error when the text left over fits on no page: one big first estimate can spend every
    // page on such text. Pages cut for parity are gone by now too, so `added` can't tell the two
    // apart: try some more pages, as many as the stall limit above, on a copy.
    if capped
        && let (Some(at), _, _, _, rows) = fit(d, sid)
        && {
            let mut probe = d.clone();
            let prev = *probe.story(sid).and_then(|s| s.frames.last()).ok_or_else(|| bad(cmd, "the story has no frame"))?;
            // Where autoflow itself would add them: pages after the last frame may be of another size.
            let page = probe.page_of_item(prev).unwrap_or(probe.page_count().saturating_sub(1));
            let place = add_at(&probe, page, add);
            add_flow_pages(&mut probe, place, 3, flow, prev, &mut Vec::new(), cmd)?;
            let (overset, _, _, _, more_rows) = fit(&probe, sid);
            overset.is_none_or(|a| a > at || more_rows > rows)
        }
    {
        return Err(bad(cmd, format!("autoflow stopped after {max_pages} pages")));
    }
    Ok(added)
}

/// Where the pages listed in `sides` changed sides, as an odd number of pages went in before them, add
/// one more after the story's last page, its frame threaded and left empty: that turns them back.
/// Returns pages added.
fn balance_page(d: &mut Document, sid: StoryId, sides: &HashMap<PageId, PageSide>, flow: Flow, cmd: &str) -> Result<usize> {
    if super::flow::keeps_sides(d, sides) {
        return Ok(0);
    }
    let Some(prev) = d.story(sid).and_then(|s| s.frames.last().copied()) else { return Ok(0) };
    let Some(page) = d.page_of_item(prev) else { return Ok(0) };
    Ok(add_flow_pages(d, AddAt { after: page, like: page }, 1, flow, prev, &mut Vec::new(), cmd)?.len())
}

/// Where autoflow adds pages, and what they are like.
#[derive(Clone, Copy)]
struct AddAt {
    after: usize,
    /// The page whose parent, size, margins and columns they take.
    like: usize,
}

/// Where autoflow adds pages for a story whose last frame is on `page`. Pages Smart Text Reflow adds
/// are like that page wherever they go, so that the story goes on in the same frames; the ones a
/// command adds at the end of the document are like the page before them.
fn add_at(d: &Document, page: usize, add: AddPages) -> AddAt {
    let layout_end = || d.layouts().iter().rfind(|l| l.start <= page).map_or(page, |l| l.end.saturating_sub(1)).max(page);
    let after = match add {
        AddPages::AfterStory => page,
        AddPages::LayoutEnd => layout_end(),
        // A layout starts a section too, so the pages stay in the story's own layout.
        AddPages::SectionEnd => {
            let next = d.sections.iter().map(|s| s.start).filter(|start| *start > page).min();
            next.map_or_else(layout_end, |start| start.saturating_sub(1))
        }
        AddPages::Never | AddPages::DocumentEnd => {
            let last = d.page_count().saturating_sub(1);
            return AddAt { after: last, like: last };
        }
    };
    AddAt { after, like: page }
}

/// Whether text from `at` on can be set in any of `frames`: one has a text area and a column with
/// width. A paragraph that spans columns is set across them and their gutters, and a table takes
/// at least a point of width, so either fits where every column has no width.
fn usable_frames(d: &Document, sid: StoryId, at: usize, frames: &[designcraft_doc::ItemId]) -> bool {
    let spans = |p: &ParaFormat| matches!(d.styles.resolve_para(p).0.span_columns, designcraft_doc::SpanColumns::Span(n) if n != 1);
    let wide = d.story(sid).is_some_and(|st| !st.tables.is_empty() || st.paras.get(st.para_at(at)..).unwrap_or_default().iter().any(spans));
    let positive = |r: &Rect| r.width() > 0.0 && r.height() > 0.0;
    designcraft_compose::frame_specs(d, sid)
        .iter()
        .filter(|f| frames.contains(&f.id))
        .any(|f| positive(&f.area) && (wide || f.columns().iter().any(positive)))
}

/// How autoflow sets the frames of a page.
#[derive(Clone, Copy)]
struct Flow {
    dir: TextDirection,
    /// One frame on the live area, not one per column.
    vertical: bool,
    frames: FlowFrames,
    /// The frame the flow starts after, when the frames after one that overrides a parent's text
    /// frame are to override the parent's too.
    parent_frames: Option<designcraft_doc::ItemId>,
}

/// A frame autoflow set on a page.
struct Made {
    frame: designcraft_doc::ItemId,
    /// It overrides a parent item: the parent items the page left out before it did.
    left_out: Option<Vec<designcraft_doc::ItemId>>,
}

impl Made {
    /// Remove the frame again. The parent item it overrode shows on the page as before.
    fn take_out(&self, d: &mut Document) -> Result<()> {
        let page = d.page_of_item(self.frame).and_then(|p| d.page_loc(p));
        d.remove_item(self.frame)?;
        if let (Some(left_out), Some((si, pi))) = (&self.left_out, page)
            && let Some(pg) = d.spreads.get_mut(si).and_then(|sp| std::sync::Arc::make_mut(sp).pages.get_mut(pi))
        {
            pg.overridden.clone_from(left_out);
        }
        Ok(())
    }
}

/// Override the parent's text frames `parents` on document page `page` and thread them after
/// `prev`, which moves on to the last. Whether it set any.
fn set_parent_frames(
    d: &mut Document,
    page: usize,
    parents: Vec<(designcraft_doc::ItemId, f64)>,
    prev: &mut designcraft_doc::ItemId,
    made: &mut Vec<Made>,
) -> Result<bool> {
    let before = made.len();
    for parent in parents {
        let left_out = d.page(page).map(|p| p.overridden.clone());
        let Some(frame) = super::primary_frame::fill_on_page(d, page, parent)? else { continue };
        d.thread(*prev, frame)?;
        *prev = frame;
        made.push(Made { frame, left_out });
    }
    Ok(made.len() > before)
}

/// Set frames on document page `page`, threaded after `prev`, which moves on to the last, and
/// list them in `made`: after a frame that overrides a parent's text frame an override of the
/// parent's frame here, so that it does not show under one of another kind, else as `flow` says.
fn flow_onto_page(d: &mut Document, page: usize, flow: Flow, prev: &mut designcraft_doc::ItemId, made: &mut Vec<Made>, cmd: &str) -> Result<()> {
    let (si, pi) = d.page_loc(page).ok_or_else(|| bad(cmd, "no such page"))?;
    let left_out = d.page(page).map(|p| p.overridden.clone());
    if let Some(frame) = super::primary_frame::continue_on_page(d, page, *prev)? {
        *prev = frame;
        made.push(Made { frame, left_out });
        return Ok(());
    }
    if let Some(start) = flow.parent_frames {
        // The last one in a parent's frame: a page between may show none of the parent's.
        let before = made.iter().rev().find(|m| m.left_out.is_some()).map_or(start, |m| m.frame);
        let parents = super::primary_frame::parent_frames_on_page(d, page, before).unwrap_or_default();
        if set_parent_frames(d, page, parents, prev, made)? {
            return Ok(());
        }
    }
    let layer = d.default_layer();
    let columns = d.spreads[si].pages[pi].columns.clone();
    for r in flow_rects(d, flow.dir, flow.vertical, page) {
        *prev = add_flow_frame(d, si, r, layer, *prev)?;
        made.push(Made { frame: *prev, left_out: None });
        let count = match flow.frames {
            FlowFrames::PerColumn => continue,
            FlowFrames::LiveArea => columns.count.max(1),
            FlowFrames::OneColumn => 1,
        };
        if let Some(tf) = d.item_mut(*prev).and_then(|it| it.text_frame_mut()) {
            tf.options.columns = count;
            tf.options.gutter = columns.gutter;
            if flow.frames == FlowFrames::OneColumn {
                // Not as many columns of the default text frame style's width as fit.
                tf.options.columns_kind = designcraft_doc::ColumnsKind::FixedNumber;
            }
        }
    }
    Ok(())
}

/// Insert `pages` pages at `at`, each with the frames autoflow sets on a page
/// ([`flow_onto_page`]), threaded after `prev` and listed in `made`. Returns the new pages.
fn add_flow_pages(
    d: &mut Document,
    at: AddAt,
    pages: usize,
    flow: Flow,
    mut prev: designcraft_doc::ItemId,
    made: &mut Vec<Made>,
    cmd: &str,
) -> Result<Vec<designcraft_doc::PageId>> {
    let parent = d.page(at.like).and_then(|p| p.parent);
    let new = d.insert_pages_like(Some(at.after), pages, parent, Some(at.like))?;
    for pg in at.after + 1..=at.after + pages {
        flow_onto_page(d, pg, flow, &mut prev, made, cmd)?;
    }
    Ok(new)
}

fn add_flow_frame(
    d: &mut Document,
    si: usize,
    r: Rect,
    layer: designcraft_doc::LayerId,
    prev: designcraft_doc::ItemId,
) -> Result<designcraft_doc::ItemId> {
    let (fid, _) = d.add_text_frame(SpreadRef::Doc(si), r, layer, "", ParaFormat::default())?;
    d.thread(prev, fid)?;
    Ok(fid)
}

/// The Spreadsheet Import Options for a file: the `sheet` param for a spreadsheet, the defaults for
/// any other file. A caret or selection in a table cell (or a footnote) takes the
/// text, and a cell can't hold a table, so a spreadsheet comes in as tabbed text whatever `table`
/// says; the second value is the warning that says so when `table` asked for a table. Refuses a
/// caret in a graphic cell, and options the document can't honour.
fn sheet_options(
    s: &Session,
    p: &Value,
    spreadsheet: bool,
    caret: Option<TextSel>,
    cmd: &str,
) -> Result<(designcraft_doc::SheetImport, Option<&'static str>)> {
    let mut options = if spreadsheet { sheet::param(p, cmd)? } else { designcraft_doc::SheetImport::default() };
    let mut forced = None;
    if let Some(t) = caret.filter(|t| t.cell.is_some()) {
        if super::table::is_graphic_cell(&s.doc()?.doc, t.story, t.cell) {
            return Err(bad(cmd, super::table::GRAPHIC_CELL_HOLDS_NO_TEXT));
        }
        if spreadsheet && options.table != designcraft_doc::SheetTable::TabbedText {
            forced = Some(cell::TABBED);
        }
        options.table = designcraft_doc::SheetTable::TabbedText;
        options.table_style = None;
    }
    if spreadsheet {
        sheet::check(&s.doc()?.doc, &options, cmd)?;
    }
    Ok((options, forced))
}

/// Bounded visible snippet of `story` for the loaded text cursor preview.
pub(crate) fn loaded_text_preview(name: &str, story: &Story) -> String {
    const MAX_CHARS: usize = 240;
    const MAX_LINES: usize = 6;
    let mut out = String::new();
    let mut count = 0usize;
    let mut lines = 0usize;
    for raw_line in story.text.lines() {
        let cleaned: String = raw_line
            .chars()
            .map(|c| if c == '\t' { ' ' } else { c })
            .filter(|&c| !('\u{E000}'..='\u{E1FF}').contains(&c) && !c.is_control())
            .collect();
        let trimmed = cleaned.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !out.is_empty() {
            if lines >= MAX_LINES {
                break;
            }
            if count >= MAX_CHARS {
                out.push('…');
                return out;
            }
            out.push('\n');
            count += 1;
        }
        for ch in trimmed.chars() {
            if count >= MAX_CHARS {
                out.push('…');
                return out;
            }
            out.push(ch);
            count += 1;
        }
        lines += 1;
    }
    if !out.is_empty() {
        return out;
    }
    // Table-only imports (such as .xlsx) hold their text in cells rather than the body stream.
    if let Some(table) = story.tables.values().next() {
        for cell in &table.cells {
            let cleaned: String = cell
                .text
                .text
                .chars()
                .map(|c| if c == '\t' { ' ' } else { c })
                .filter(|&c| !('\u{E000}'..='\u{E1FF}').contains(&c) && !c.is_control())
                .collect();
            let trimmed = cleaned.trim();
            if trimmed.is_empty() {
                continue;
            }
            if !out.is_empty() {
                if count >= MAX_CHARS {
                    out.push('…');
                    return out;
                }
                out.push(' ');
                count += 1;
            }
            for ch in trimmed.chars() {
                if count >= MAX_CHARS {
                    out.push('…');
                    return out;
                }
                out.push(ch);
                count += 1;
            }
        }
    }
    if out.is_empty() { name.to_string() } else { out }
}

/// Import and validate a text file or spreadsheet for the insertion point `caret`, for a frame, or
/// for the place cursor. Returns it with the import's warnings.
pub(crate) fn prepare_loaded_text(
    s: &Session,
    p: &Value,
    (name, bytes): (&str, &[u8]),
    path: Option<String>,
    before: Option<designcraft_doc::Fingerprint>,
    caret: Option<TextSel>,
    command: &str,
) -> Result<(crate::LoadedText, Vec<String>)> {
    let spreadsheet = designcraft_textimport::is_spreadsheet(name, bytes);
    let (options, forced) = sheet_options(s, p, spreadsheet, caret, command)?;
    let mut imp = designcraft_textimport::import_with(name, bytes, &options).map_err(|e| bad(command, e.to_string()))?;
    let remove_styles = p.get("removeStyles").and_then(Value::as_bool).unwrap_or(false);
    if remove_styles {
        strip(&mut imp.story);
        imp.para_styles.clear();
        imp.char_styles.clear();
    }
    let conflict = Conflict::parse(p.get("styleConflicts").and_then(Value::as_str).unwrap_or("useExisting"), command)?;
    let style_map: std::collections::HashMap<String, String> = p
        .get("styleMap")
        .and_then(Value::as_object)
        .map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
        .unwrap_or_default();
    // Create Links When Placing Text and Spreadsheet Files (only a file on disk can be linked).
    let link_path = path.filter(|_| p.get("link").and_then(Value::as_bool).unwrap_or(s.prefs.link_text_files));
    // A file too large for the Links panel to check isn't linked.
    let (link_path, too_large) = match link_path {
        Some(_) if !super::links::checkable_size(bytes.len()) => (None, true),
        l => (l, false),
    };
    let link = link_path.map(|path| crate::LoadedTextLink {
        path,
        size: bytes.len() as u64,
        hash: super::links::fnv_hex(bytes),
        mtime: before.filter(|f| f.size == bytes.len() as u64 && super::links::settled(f)).map_or(0, |f| f.mtime),
    });
    let autoflow = p.get("autoflow").and_then(Value::as_bool).unwrap_or(false);
    let mut warnings = std::mem::take(&mut imp.warnings);
    warnings.extend(forced.map(String::from));
    if too_large {
        warnings.push("not linked: the file is too large to keep linked".into());
    }
    let doc_uid = s.doc()?.uid;
    let preview = loaded_text_preview(name, &imp.story);
    Ok((
        crate::LoadedText {
            doc_uid,
            name: name.to_string(),
            imported: imp,
            style_conflicts: conflict.name().into(),
            style_map,
            remove_styles,
            autoflow,
            sheet: spreadsheet.then(|| Box::new(options)),
            link,
            preview,
        },
        warnings,
    ))
}

/// Where a placed text story lands: an existing frame, or a new frame on a spread/layer/rect.
pub(crate) enum TextTarget {
    Frame(designcraft_doc::ItemId),
    NewFrame { spread: SpreadRef, layer: designcraft_doc::LayerId, rect: Rect },
}

/// Names of imported styles and the document's they stand for.
type StyleMap = std::collections::HashMap<String, String>;

/// Bring what the import `text` needs besides its story into `d`: its styles, and a spreadsheet's
/// swatches, pictures and table style. `imp` is a copy of the import, which takes the document's
/// names. Returns the paragraph and character style maps, and warnings.
fn adopt_import(
    d: &mut Document,
    imp: &mut designcraft_textimport::Imported,
    text: &crate::LoadedText,
    command: &str,
) -> Result<((StyleMap, StyleMap), Vec<String>)> {
    let conflict = Conflict::parse(&text.style_conflicts, command)?;
    let maps = map_styles(d, imp, &text.style_map, &text.style_map, false, conflict);
    let had_notes = d.stories.values().any(|st| holds_notes(st));
    add_styles(d, imp, conflict);
    let mut warnings = Vec::new();
    if let Some(options) = &text.sheet {
        // The table style may have been deleted while the spreadsheet waited in the cursor.
        let missing = if command == "file.place" { sheet::MissingStyle::Fail } else { sheet::MissingStyle::Warn };
        warnings = sheet::adopt(d, imp, options, missing)?;
        sheet::quotes(d, &mut imp.story, options);
    }
    if !had_notes {
        adopt_note_style(d, &imp.story, imp.default_para.as_ref().map(|n| maps.0.get(n).unwrap_or(n).as_str()));
    }
    Ok((maps, warnings))
}

/// What placing a loaded text did.
pub(crate) struct Dropped {
    pub frame: designcraft_doc::ItemId,
    pub story: StoryId,
    pub pages_added: usize,
    /// Characters of the story its frames don't hold.
    pub left: usize,
    pub warnings: Vec<String>,
}

/// Place a prepared `LoadedText` at `target`, in place of what a target frame's story holds, and
/// flow it on as `mode` says.
pub(crate) fn drop_loaded_text(
    d: &mut Document,
    sel: &mut designcraft_doc::Selection,
    text: &crate::LoadedText,
    target: TextTarget,
    mode: FlowMode,
    command: &str,
) -> Result<Dropped> {
    let fid = match target {
        TextTarget::Frame(f) => {
            d.item(f).ok_or_else(|| bad(command, "no such frame"))?;
            f
        }
        TextTarget::NewFrame { spread, layer, rect } => d.add_text_frame(spread, rect, layer, "", ParaFormat::default())?.0,
    };
    let mut imp = text.imported.clone();
    // Type on a path can't hold a table: the file's tables come in as their text.
    let held = d.item(fid).and_then(|it| it.text_frame()).map_or(0, |t| crate::cmd::edit::slice_for_story(d, t.story, &mut imp.story));
    let ((para_map, char_map), mut warnings) = adopt_import(d, &mut imp, text, command)?;
    if held > 0 {
        warnings.push(crate::cmd::edit::tables_as_text_warning(held));
    }
    // Empty frames become text frames.
    let sid = match d.item(fid).map(|i| i.content.clone()) {
        Some(Content::Text(t)) => t.story,
        Some(_) => {
            let sid = StoryId(d.alloc());
            let mut ns = Story::new(sid);
            ns.direction = d.new_story_direction();
            ns.frames = vec![fid];
            d.stories.insert(sid, std::sync::Arc::new(ns));
            if let Some(it) = d.item_mut(fid) {
                it.content = Content::Text(designcraft_doc::TextFrame { story: sid, options: Default::default() });
            }
            sid
        }
        None => return Err(bad(command, "no such frame")),
    };
    d.prune_story_text_ranges(sid);
    let story = d.story_mut(sid).ok_or(designcraft_doc::DocError::NoStory(sid))?;
    fill(story, &imp.story);
    story.file_link = text.link.as_ref().map(|link| TextFileLink {
        path: link.path.clone(),
        size: link.size,
        hash: link.hash.clone(),
        mtime: link.mtime,
        style_map: para_map.into_iter().collect(),
        char_style_map: Some(char_map.into_iter().collect()),
        style_conflicts: text.style_conflicts.clone(),
        remove_styles: text.remove_styles,
        story_hash: super::links::story_hash(story),
        // A linked spreadsheet keeps its import options for Update Link.
        sheet: text.sheet.clone(),
        // The story holds only the import, so its first table is the spreadsheet's.
        table: text.sheet.as_ref().and_then(|_| refresh::first_table(story)),
    });
    *sel = designcraft_doc::Selection::items(vec![fid]);
    let pages_added = super::flow::run(mode, d, sid, command)?;
    Ok(Dropped { frame: fid, story: sid, pages_added, left: characters_left(d, sid), warnings })
}

pub(super) fn place_text(
    s: &mut Session,
    p: &Value,
    name: &str,
    bytes: &[u8],
    path: Option<String>,
    before: Option<designcraft_doc::Fingerprint>,
) -> Result<Value> {
    let load_cursor_param = p.get("loadCursor").and_then(Value::as_bool) == Some(true);
    let append = p.get("append").and_then(Value::as_bool) == Some(true);
    let explicit_frame = super::id_param(p, "frame");
    let page = p.get("page").and_then(Value::as_u64).map(|v| (v as usize).saturating_sub(1));
    let rect = super::rect_param(p, "rect");
    let has_explicit_target = explicit_frame.is_some()
        || page.is_some()
        || rect.is_some()
        || ["x", "y", "spread"].iter().any(|key| p.get(*key).is_some_and(|value| !value.is_null()));
    let st = s.doc()?;
    let caret = if load_cursor_param && append { None } else { st.selection.text };
    let frame = explicit_frame.or_else(|| {
        if (load_cursor_param && append) || has_explicit_target {
            return None;
        }
        st.selection.items.iter().copied().find(|i| {
            st.doc
                .item(*i)
                .is_some_and(|it| matches!(it.content, Content::Text(_)) || (matches!(it.content, Content::Unassigned) && it.path.encloses_area()))
        })
    });
    let (loaded, mut warnings) = prepare_loaded_text(s, p, (name, bytes), path, before, caret, "file.place")?;
    if load_cursor_param && !has_explicit_target && caret.is_none() && frame.is_none() {
        return super::file::load_text_cursor(s, loaded, warnings, append);
    }
    s.edit(|d, sel| {
        if let Some(t) = caret {
            let mut imp = loaded.imported.clone();
            // Type on a path can't hold a table: the file's tables come in as their text.
            let held = crate::cmd::edit::slice_for_story(d, t.story, &mut imp.story);
            let (_, more) = adopt_import(d, &mut imp, &loaded, "file.place")?;
            warnings.extend(more);
            if held > 0 {
                warnings.push(crate::cmd::edit::tables_as_text_warning(held));
            }
            // Into the text at the insertion point (replacing the selection); in a cell or a
            // footnote, without the tables and objects such text can't hold.
            let fitted;
            let body = if t.cell.is_some() {
                let (b, more) = cell::for_cell(&imp.story);
                warnings.extend(more);
                fitted = b;
                &fitted
            } else {
                &imp.story
            };
            let story = d.text_story_mut(t.story, t.cell).ok_or(designcraft_doc::DocError::NoStory(t.story))?;
            let r = t.range();
            let r = r.start.min(story.len())..r.end.min(story.len());
            story.delete(r.clone());
            // An insertion point in an empty paragraph takes the first imported paragraph's style
            // (insert_story would keep the empty paragraph's own, losing the styleMap result).
            let p0 = story.para_at(r.start);
            let blank = story.para_ranges().get(p0).is_some_and(|x| x.is_empty());
            let end = story.insert_story(r.start, body);
            if blank && let (Some(first), Some(p)) = (body.paras.first(), story.paras.get_mut(p0)) {
                *p = ParaFormat { table: p.table, ..first.clone() };
            }
            let ins_len = end.saturating_sub(r.start);
            // Hyperlink and placeholder ranges index the story, not a cell's text.
            if t.cell.is_none() {
                d.adjust_text_ranges(t.story, r, ins_len);
            }
            sel.text = Some(TextSel { anchor: end, focus: end, ..t });
            // A cell left selected would make the next keystroke replace the text just placed.
            sel.cells = None;
            if loaded.link.is_some() {
                warnings.push("not linked: a linked text file fills a whole story, not an insertion point".into());
            }
            let sid = t.story;
            let pages = if loaded.autoflow { autoflow(d, sid, FlowOptions::auto(MAX_PAGES), "file.place")? } else { 0 };
            // Text placed into a cell oversets the cell, not the story around its table.
            let cell_overset = t.cell.is_some_and(|c| {
                let cs = designcraft_compose::compose_story(d, sid, &Default::default());
                d.story(sid)
                    .and_then(|st| st.find_table(c.table))
                    .is_some_and(|t| crate::cmd::table::overset_owners(&cs, t).contains(&(c.row, c.col)))
            });
            let overset = cell_overset || fit(d, sid).0.is_some();
            let mut out = json!({"story": sid.0, "pagesAdded": pages, "overset": overset, "warnings": warnings});
            if let Some(c) = t.cell.filter(|c| c.footnote_id().is_none()) {
                out["cell"] = json!({"table": c.table, "row": c.row, "col": c.col});
            }
            Ok(out)
        } else {
            let target = if let Some(fid) = frame {
                TextTarget::Frame(fid)
            } else {
                let has_spread = p.get("spread").is_some_and(|v| !v.is_null());
                let has_xy = p.get("x").is_some_and(|v| !v.is_null()) || p.get("y").is_some_and(|v| !v.is_null());
                let (sr, default_rect) = if has_spread {
                    let sr = super::spread_param(p, "file.place")?;
                    let sp = d.spread(sr).ok_or_else(|| bad("file.place", "no such spread"))?;
                    let first_column = match sr {
                        SpreadRef::Doc(si) if loaded.autoflow => {
                            flow_rects(d, d.new_story_direction(), false, d.first_page_of_spread(si)).first().copied()
                        }
                        _ => None,
                    };
                    let fallback = first_column
                        .or_else(|| sp.pages.first().map(designcraft_doc::Page::margin_rect))
                        .unwrap_or_else(|| Rect::new(0.0, 0.0, 200.0, 100.0));
                    (sr, fallback)
                } else {
                    let pg = page.unwrap_or(0).min(d.page_count().saturating_sub(1));
                    let (si, pi) = d.page_loc(pg).ok_or_else(|| bad("file.place", "no such page"))?;
                    // An autoflowed story starts in the first column; a placed one on the live area.
                    let first_column = loaded.autoflow.then(|| flow_rects(d, d.new_story_direction(), false, pg).first().copied()).flatten();
                    (SpreadRef::Doc(si), first_column.unwrap_or_else(|| d.spreads[si].pages[pi].margin_rect()))
                };
                let rect = if let Some(r) = rect {
                    super::finite_rect("file.place", r)?
                } else if has_xy {
                    let (x, y) = (super::f64_or(p, "x", 0.0), super::f64_or(p, "y", 0.0));
                    if !x.is_finite() || !y.is_finite() {
                        return Err(bad("file.place", "coordinates must be finite"));
                    }
                    let r = designcraft_tools::thread::click_frame_rect(d, sr, designcraft_geom::Point::new(x, y))
                        .unwrap_or_else(|| Rect::new(x, y, x + 200.0, y + 100.0));
                    super::finite_rect("file.place", r)?
                } else {
                    default_rect
                };
                let layer = d.default_layer();
                TextTarget::NewFrame { spread: sr, layer, rect }
            };
            let mode = if loaded.autoflow { FlowMode::Auto } else { FlowMode::Manual };
            let placed = drop_loaded_text(d, sel, &loaded, target, mode, "file.place")?;
            warnings.extend(placed.warnings);
            Ok(json!({"story": placed.story.0, "pagesAdded": placed.pages_added, "overset": placed.left > 0, "warnings": warnings}))
        }
    })
}

/// A minimal Word package for tests: the document and its styles, with the content types and
/// relationships that tell a reader where those parts are.
#[cfg(test)]
pub(crate) fn word_package(document: &str, styles: &str) -> Vec<u8> {
    word_package_with_footnotes(document, styles, "")
}

/// [`word_package`] with a footnotes part, when `footnotes` isn't empty.
#[cfg(test)]
pub(crate) fn word_package_with_footnotes(document: &str, styles: &str, footnotes: &str) -> Vec<u8> {
    use std::io::Write;
    const CONTENT_TYPES: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>"#;
    const ROOT_RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    const DOCUMENT_RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#;
    // The footnotes part, and what points to it, only when there are footnotes.
    let (types, rels) = if footnotes.is_empty() {
        (CONTENT_TYPES.to_owned(), DOCUMENT_RELS.to_owned())
    } else {
        (
            CONTENT_TYPES.replace("</Types>", r#"<Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/></Types>"#),
            DOCUMENT_RELS.replace("</Relationships>", r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes" Target="footnotes.xml"/></Relationships>"#),
        )
    };
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    for (n, c) in [
        ("[Content_Types].xml", types.as_str()),
        ("_rels/.rels", ROOT_RELS),
        ("word/_rels/document.xml.rels", rels.as_str()),
        ("word/document.xml", document),
        ("word/styles.xml", styles),
        ("word/footnotes.xml", footnotes),
    ] {
        if c.is_empty() {
            continue;
        }
        w.start_file(n, o).unwrap();
        w.write_all(c.as_bytes()).unwrap();
    }
    w.finish().unwrap().into_inner()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod place_pdf_tests {
    use serde_json::json;

    use crate::Session;

    #[test]
    fn place_pdf_renders_and_exports_as_vector() {
        let dir = std::env::temp_dir().join(format!("dc-place-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("ad.pdf");
        // A PDF made by our own exporter: a black square on a page.
        let mut s = Session::new();
        s.execute("file.new", &json!({"width": 200, "height": 100})).unwrap();
        let id = s.execute("frame.create", &json!({"rect": [0, 0, 100, 100]})).unwrap()["id"].as_u64().unwrap();
        s.execute("object.fill", &json!({"ids": [id], "swatch": "[Black]"})).unwrap();
        s.execute("file.exportPdf", &json!({"path": src.to_string_lossy()})).unwrap();
        // Place it in a new document.
        s.execute("file.new", &json!({})).unwrap();
        let r = s.execute("file.place", &json!({"path": src.to_string_lossy(), "x": 100, "y": 100})).unwrap();
        let d = s.doc().unwrap().doc.clone();
        let it = d.spreads[0].items.last().unwrap();
        let b = it.bounds();
        assert!((b.width() - 200.0).abs() < 1.0 && (b.height() - 100.0).abs() < 1.0, "sized by the PDF page: {b:?} {r}");
        let asset = d.assets.values().next().unwrap();
        assert_eq!(asset.mime, "application/pdf");
        // On screen: the square is black, the rest of the placed page white.
        let mut rr = designcraft_render::Renderer::new();
        let img = rr.render_page(&d, &s.cache, 0, 1.0, false, &Default::default()).unwrap();
        assert!(img.pixel(150, 150)[0] < 90, "{:?}", img.pixel(150, 150));
        assert!(img.pixel(250, 150)[0] > 200, "{:?}", img.pixel(250, 150));
        // Exported: still a valid PDF, larger than a page without the placed PDF would be.
        let out = dir.join("out.pdf");
        s.execute("file.exportPdf", &json!({"path": out.to_string_lossy()})).unwrap();
        let bytes = std::fs::read(&out).unwrap();
        let pdf = hayro_syntax::Pdf::new(std::sync::Arc::new(bytes.clone())).expect("valid pdf");
        assert_eq!(pdf.pages().len(), 1);
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/Subtype /Form") || text.contains("/Subtype/Form"), "embedded as a form XObject");
        assert!(!text.contains("/Subtype /Image") && !text.contains("/Subtype/Image"), "not rasterized");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn place_svg_on_screen_and_as_vectors_in_pdf() {
        let dir = std::env::temp_dir().join(format!("dc-place-svg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("logo.svg");
        std::fs::write(
            &src,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="160" height="80"><rect width="80" height="80" fill="#0000ff"/></svg>"##,
        )
        .unwrap();
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        s.execute("file.place", &json!({"path": src.to_string_lossy(), "x": 100, "y": 100})).unwrap();
        let d = s.doc().unwrap().doc.clone();
        let b = d.spreads[0].items.last().unwrap().bounds();
        assert!((b.width() - 120.0).abs() < 1.0 && (b.height() - 60.0).abs() < 1.0, "160×80 px = 120×60 pt: {b:?}");
        assert_eq!(d.assets.values().next().unwrap().mime, "image/svg+xml");
        let mut rr = designcraft_render::Renderer::new();
        let img = rr.render_page(&d, &s.cache, 0, 1.0, false, &Default::default()).unwrap();
        let p = img.pixel(130, 130);
        assert!(p[2] > 200 && p[0] < 60, "blue square on screen: {p:?}");
        let out = dir.join("out.pdf");
        s.execute("file.exportPdf", &json!({"path": out.to_string_lossy()})).unwrap();
        let bytes = std::fs::read(&out).unwrap();
        hayro_syntax::Pdf::new(std::sync::Arc::new(bytes.clone())).expect("valid pdf");
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("/Subtype /Image") && !text.contains("/Subtype/Image"), "not rasterized");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod reflow_tests {
    use serde_json::json;

    use crate::Session;
    use crate::cmd::flow::FlowOptions;

    #[test]
    fn smart_text_reflow_adds_and_removes_pages() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 1, "primaryTextFrame": true})).unwrap();
        let sid = s.doc().unwrap().doc.settings.primary_story.expect("primary story").0;
        assert_eq!(s.doc().unwrap().doc.story(designcraft_doc::StoryId(sid)).unwrap().frames.len(), 1);
        s.execute("text.select", &json!({"story": sid, "anchor": 0, "focus": 0})).unwrap();
        let long = "Words keep coming and the page fills up quickly with them. ".repeat(250);
        s.execute("text.insert", &json!({"text": long})).unwrap();
        let pages = s.doc().unwrap().doc.page_count();
        assert!(pages >= 3, "pages added: {pages}");
        let d = s.doc().unwrap().doc.clone();
        assert_eq!(d.story(designcraft_doc::StoryId(sid)).unwrap().frames.len(), pages);
        // One undo takes the typing and its pages back.
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(s.doc().unwrap().doc.page_count(), 1);
        s.execute("edit.redo", &json!({})).unwrap();
        // Delete the text: the empty pages at the end go.
        let n = s.doc().unwrap().doc.story(designcraft_doc::StoryId(sid)).unwrap().len();
        s.execute("text.select", &json!({"story": sid, "anchor": 0, "focus": n})).unwrap();
        s.execute("text.delete", &json!({})).unwrap();
        assert_eq!(s.doc().unwrap().doc.page_count(), 1);
        s.doc().unwrap().doc.check().unwrap();
        // Off: no pages added.
        s.execute("prefs.set", &json!({"smartTextReflow": false})).unwrap();
        s.execute("text.insert", &json!({"text": long})).unwrap();
        assert_eq!(s.doc().unwrap().doc.page_count(), 1);
    }

    #[test]
    fn smart_text_reflow_adds_primary_frames_with_the_page_columns() {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 1, "columns": 2, "gutter": 18, "primaryTextFrame": true})).unwrap();
        let sid = s.doc().unwrap().doc.settings.primary_story.expect("primary story");
        s.execute("text.select", &json!({"story": sid.0, "anchor": 0, "focus": 0})).unwrap();
        s.execute("text.insert", &json!({"text": "Words keep coming and the page fills up quickly with them. ".repeat(250)})).unwrap();
        let d = s.doc().unwrap().doc.clone();
        let frames = &d.story(sid).unwrap().frames;
        assert!(d.page_count() >= 2);
        assert_eq!(frames.len(), d.page_count());
        for f in frames {
            let it = d.item(*f).unwrap();
            assert_eq!(it.bounds(), d.page(d.page_of_item(*f).unwrap()).unwrap().margin_rect());
            let tf = it.text_frame().unwrap();
            assert_eq!((tf.options.columns, tf.options.gutter), (2, 18.0));
        }
        let n = d.story(sid).unwrap().len();
        s.execute("text.select", &json!({"story": sid.0, "anchor": 0, "focus": n})).unwrap();
        s.execute("text.delete", &json!({})).unwrap();
        assert_eq!(s.doc().unwrap().doc.page_count(), 1);
    }

    /// A primary story whose rows are `rows`, as a table, with Smart Text Reflow off until it is one.
    fn primary_table(rows: &str) -> (Session, designcraft_doc::StoryId) {
        let mut s = Session::new();
        s.execute("file.new", &json!({"preset": "A4", "pages": 1, "primaryTextFrame": true})).unwrap();
        let sid = s.doc().unwrap().doc.settings.primary_story.expect("primary story");
        s.execute("prefs.set", &json!({"smartTextReflow": false})).unwrap();
        s.execute("text.select", &json!({"story": sid.0, "anchor": 0, "focus": 0})).unwrap();
        s.execute("text.insert", &json!({"text": rows})).unwrap();
        s.execute("text.select", &json!({"story": sid.0, "anchor": 0, "focus": rows.len()})).unwrap();
        s.execute("table.convertFromText", &json!({})).unwrap();
        s.execute("prefs.set", &json!({"smartTextReflow": true})).unwrap();
        (s, sid)
    }

    /// Edits that leave the story as it is: each one runs Smart Text Reflow again.
    fn pages_after_edits(s: &mut Session) -> [usize; 3] {
        [(); 3].map(|()| {
            s.execute("frame.create", &json!({"rect": [0, 0, 20, 20], "content": "unassigned"})).unwrap();
            s.doc().unwrap().doc.page_count()
        })
    }

    #[test]
    fn smart_text_reflow_adds_no_pages_for_a_row_no_page_can_hold() {
        let tall = "word ".repeat(1500);
        for header in [false, true] {
            let (mut s, sid) = primary_table(&format!("Head\tB\n{tall}\tshort\nAfter\trow"));
            if header {
                let table = *s.doc().unwrap().doc.story(sid).unwrap().tables.keys().next().unwrap();
                s.execute("table.convertRowsToHeader", &json!({"story": sid.0, "table": table, "row": 0})).unwrap();
            }
            assert_eq!(pages_after_edits(&mut s), [1; 3], "header: {header}");
            let d = &s.doc().unwrap().doc;
            assert_eq!(d.story(sid).unwrap().frames.len(), 1, "header: {header}");
            d.check().unwrap();
        }
    }

    #[test]
    fn smart_text_reflow_adds_no_pages_for_a_graphic_no_page_can_hold() {
        // A long tail makes the first estimate ask for every page autoflow may add.
        for tail in ["After".to_owned(), "word ".repeat(1000)] {
            let mut s = Session::new();
            s.execute("file.new", &json!({"pages": 1, "primaryTextFrame": true})).unwrap();
            let sid = s.doc().unwrap().doc.settings.primary_story.expect("primary story");
            s.execute("prefs.set", &json!({"smartTextReflow": false})).unwrap();
            s.execute("text.select", &json!({"story": sid.0, "anchor": 0, "focus": 0})).unwrap();
            s.execute("text.insert", &json!({"text": format!("Before\n{tail}")})).unwrap();
            let g = s.execute("frame.create", &json!({"rect": [0, 0, 100, 2000], "content": "unassigned"})).unwrap()["id"].as_u64().unwrap();
            s.execute("anchored.insert", &json!({"ids": [g], "story": sid.0, "pos": 7, "position": "inline"})).unwrap();
            s.execute("prefs.set", &json!({"smartTextReflow": true})).unwrap();
            assert_eq!(pages_after_edits(&mut s), [1; 3], "tail: {} bytes", tail.len());
            // Each edit runs autoflow on a copy: the pages it tries and removes again must be few.
            // Every page and frame it adds takes an id.
            let mut d = s.doc().unwrap().doc.as_ref().clone();
            let before = d.next_id;
            super::autoflow(&mut d, sid, FlowOptions::reflow(Default::default(), true, 500), "test").unwrap();
            assert!(d.next_id - before < 40, "ids used by one edit: {}", d.next_id - before);
            s.doc().unwrap().doc.check().unwrap();
        }
    }

    /// Pages skipped for odd or even breaks are removed again, which leaves the count under the
    /// limit: text that more pages would take is still an error.
    #[test]
    fn autoflow_at_its_page_limit_errs_while_more_pages_would_take_text() {
        for (brk, max) in [(designcraft_doc::story::EVEN_PAGE_BREAK, 2), (designcraft_doc::story::ODD_PAGE_BREAK, 1)] {
            let mut s = Session::new();
            s.execute("file.new", &json!({"pages": 1})).unwrap();
            let f = s.execute("frame.create", &json!({"rect": [72, 72, 300, 400], "content": "text"})).unwrap();
            let sid = designcraft_doc::StoryId(f["story"].as_u64().unwrap());
            let text = ["one", "two", "three", "four"].join(&format!("{brk}\n"));
            s.execute("text.insert", &json!({"text": text})).unwrap();
            let mut d = s.doc().unwrap().doc.as_ref().clone();
            let got = super::autoflow(&mut d, sid, FlowOptions::auto(max), "test");
            assert!(got.is_err(), "{brk:?}, limit {max}: {got:?}");
        }
    }

    /// A table's rows move on while the story stays cut at the table itself: that is progress.
    #[test]
    fn smart_text_reflow_flows_a_long_table_to_its_end() {
        let rows: Vec<String> = (0..400).map(|i| format!("Row {i}\tvalue")).collect();
        let (mut s, sid) = primary_table(&rows.join("\n"));
        // One edit takes the table to its end.
        s.execute("frame.create", &json!({"rect": [0, 0, 20, 20], "content": "unassigned"})).unwrap();
        let d = &s.doc().unwrap().doc;
        assert!(d.page_count() > 5, "{}", d.page_count());
        assert!(designcraft_compose::compose_story(d, sid, &Default::default()).overset_at.is_none());
    }

    /// Placing text into the primary frame adds only the pages the text needs, also when a wrap
    /// leaves page 1 little room or the text ends at a page boundary (#1165).
    #[test]
    fn smart_text_reflow_place_adds_no_empty_pages() {
        let dir = std::env::temp_dir().join(format!("dc-reflow-place-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (n, wrap, want) in [(280, true, 5), (250, false, 3)] {
            let mut s = Session::new();
            s.execute("file.new", &json!({"preset": "Letter", "pages": 1, "primaryTextFrame": true})).unwrap();
            if wrap {
                let id = s.execute("frame.create", &json!({"rect": [36, 36, 576, 600]})).unwrap()["id"].as_u64().unwrap();
                s.execute("object.textWrap", &json!({"ids": [id], "mode": "boundingBox"})).unwrap();
            }
            let sid = s.doc().unwrap().doc.settings.primary_story.expect("primary story");
            s.execute("text.select", &json!({"story": sid.0, "anchor": 0, "focus": 0})).unwrap();
            let path = dir.join(format!("words-{n}.txt"));
            std::fs::write(&path, "Words keep coming and the page fills up quickly with them. ".repeat(n)).unwrap();
            s.execute("file.place", &json!({"path": path.to_string_lossy()})).unwrap();
            let d = s.doc().unwrap().doc.clone();
            assert_eq!(d.page_count(), want, "{n} lines");
            let frames = &d.story(sid).unwrap().frames;
            assert_eq!(frames.len(), d.page_count(), "{n} lines");
            let cs = designcraft_compose::compose_story(&d, sid, &Default::default());
            assert!(cs.overset_at.is_none(), "{n} lines");
            for f in frames {
                assert!(cs.frame(*f).is_some_and(|ft| !ft.range.is_empty()), "{n} lines: empty frame {f:?}");
            }
            d.check().unwrap();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod pdf_page_tests {
    use serde_json::json;

    use crate::Session;

    #[test]
    fn place_a_chosen_pdf_page() {
        let dir = std::env::temp_dir().join(format!("dc-pdf-page-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("two.pdf");
        // Page 1 white, page 2 a different size with a black square.
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 2, "facingPages": false, "width": 200, "height": 100})).unwrap();
        s.execute("layout.pageSize", &json!({"pages": [2], "width": 300, "height": 150})).unwrap();
        let id = s.execute("frame.create", &json!({"spread": 1, "rect": [0, 0, 300, 150]})).unwrap()["id"].as_u64().unwrap();
        s.execute("object.fill", &json!({"ids": [id], "swatch": "[Black]"})).unwrap();
        s.execute("file.exportPdf", &json!({"path": src.to_string_lossy()})).unwrap();
        s.execute("file.new", &json!({})).unwrap();
        assert!(s.execute("file.place", &json!({"path": src.to_string_lossy(), "pdfPage": 3})).is_err());
        s.execute("file.place", &json!({"path": src.to_string_lossy(), "pdfPage": 2, "x": 100, "y": 100})).unwrap();
        let d = s.doc().unwrap().doc.clone();
        let it = d.spreads[0].items.last().unwrap();
        let b = it.bounds();
        assert!((b.width() - 300.0).abs() < 1.0 && (b.height() - 150.0).abs() < 1.0, "page 2's size: {b:?}");
        assert_eq!(d.assets.values().next().unwrap().page, 1);
        let mut rr = designcraft_render::Renderer::new();
        rr.threads = 0;
        let img = rr.render_page(&d, &s.cache, 0, 1.0, false, &Default::default()).unwrap();
        assert!(img.pixel(250, 170)[0] < 60, "page 2 (black) shows: {:?}", img.pixel(250, 170));
        let pdf = designcraft_pdf::export_pdf(&d, &s.cache, &Default::default()).unwrap();
        assert!(String::from_utf8_lossy(&pdf).contains("/Subtype /Form") || String::from_utf8_lossy(&pdf).contains("/Subtype/Form"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn word_file() -> Vec<u8> {
        const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;
        let styles = format!(
            r#"<w:styles {W}><w:style w:type="paragraph" w:styleId="Normal"><w:name w:val="Normal"/></w:style>
            <w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:rPr><w:sz w:val="56"/></w:rPr></w:style>
            <w:style w:type="paragraph" w:styleId="Body"><w:name w:val="Body"/><w:rPr><w:sz w:val="20"/></w:rPr></w:style></w:styles>"#
        );
        let doc = format!(
            r#"<w:document {W}><w:body><w:p><w:pPr><w:pStyle w:val="Title"/></w:pPr><w:r><w:t>Head</w:t></w:r></w:p>
            <w:p><w:pPr><w:pStyle w:val="Body"/></w:pPr><w:r><w:t>Text</w:t></w:r></w:p></w:body></w:document>"#
        );
        super::word_package(&doc, &styles)
    }

    #[test]
    fn word_import_options_map_and_rename_styles() {
        let b64 = crate::cmd::base64_encode(&word_file());
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        s.execute("style.paragraph.create", &json!({"name": "Body", "chars": {"size": 9}})).unwrap();
        s.execute("style.paragraph.create", &json!({"name": "Headline", "chars": {"size": 30}})).unwrap();
        let info = s.execute("place.styles", &json!({"base64": b64, "name": "a.docx"})).unwrap();
        assert_eq!(info["conflicts"], json!(["Body"]));
        // Title → the document's Headline; Body clashes → imported as Body_wrd_1.
        let r = s
            .execute("file.place", &json!({"base64": b64, "name": "a.docx", "styleMap": {"Title": "Headline"}, "styleConflicts": "autoRename"}))
            .unwrap();
        let d = &s.doc().unwrap().doc;
        let st = d.story(designcraft_doc::StoryId(r["story"].as_u64().unwrap())).unwrap();
        assert_eq!(st.paras.iter().map(|p| p.style.as_str()).collect::<Vec<_>>(), ["Headline", "Body_wrd_1"]);
        assert!(d.styles.para("Title").is_none(), "mapped styles aren't imported");
        assert_eq!(d.styles.para("Body").unwrap().chars.size, Some(9.0), "the document's Body is untouched");
        // Redefine: the imported definition replaces the document's.
        s.execute("file.place", &json!({"base64": b64, "name": "a.docx", "styleConflicts": "redefine", "rect": [72, 400, 300, 500]})).unwrap();
        assert_eq!(s.doc().unwrap().doc.styles.para("Body").unwrap().chars.size, Some(10.0));
    }

    #[test]
    fn word_first_paragraph_into_empty_caret_keeps_mapped_style() {
        // Regression (#1208): placing into a new text frame (which leaves its caret selected) left the first paragraph unstyled.
        let b64 = crate::cmd::base64_encode(&word_file());
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        s.execute("style.paragraph.create", &json!({"name": "Headline"})).unwrap();
        let fr = s.execute("frame.create", &json!({"rect": [72, 72, 300, 200], "content": "text"})).unwrap();
        let sid = fr["story"].as_u64().unwrap();
        s.execute("file.place", &json!({"base64": b64, "name": "a.docx", "frame": fr["id"], "styleMap": {"Title": "Headline"}})).unwrap();
        let st = s.doc().unwrap().doc.story(designcraft_doc::StoryId(sid)).unwrap().clone();
        assert_eq!(st.paras.iter().map(|p| p.style.as_str()).collect::<Vec<_>>(), ["Headline", "Body"]);
    }

    #[test]
    fn word_normal_comes_in_as_its_own_style() {
        // Regression (#722): Normal's formatting (over Word's document defaults) was dropped.
        const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;
        let styles = format!(
            r#"<w:styles {W}><w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="22"/></w:rPr></w:rPrDefault></w:docDefaults>
            <w:style w:type="paragraph" w:styleId="Normal"><w:name w:val="Normal"/><w:rPr><w:rFonts w:ascii="Georgia"/><w:sz w:val="26"/></w:rPr></w:style></w:styles>"#
        );
        let doc = format!(r#"<w:document {W}><w:body><w:p><w:r><w:t>Plain</w:t></w:r></w:p></w:body></w:document>"#);
        let b64 = crate::cmd::base64_encode(&super::word_package(&doc, &styles));
        let basic = designcraft_doc::story::BASIC_PARAGRAPH;
        let placed = |s: &Session, story: &serde_json::Value| {
            let d = &s.doc().unwrap().doc;
            let st = d.story(designcraft_doc::StoryId(story["story"].as_u64().unwrap())).unwrap();
            let (_, para_chars) = d.styles.resolve_para(&st.paras[0]);
            let c = d.styles.resolve_char(&para_chars, st.format_after(0));
            (st.paras[0].style.clone(), c.size, c.font_family)
        };
        let georgia = |style: &str| (style.to_string(), 13.0, "Georgia".to_string());
        // Default options: the document gains Normal and the text looks as it did in Word.
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        let info = s.execute("place.styles", &json!({"base64": b64, "name": "a.docx"})).unwrap();
        assert_eq!(info["paragraph"], json!(["Normal"]));
        assert_eq!(info["conflicts"], json!([]));
        let r = s.execute("file.place", &json!({"base64": b64, "name": "a.docx"})).unwrap();
        assert_eq!(placed(&s, &r), georgia("Normal"));
        assert!(s.doc().unwrap().doc.styles.para(basic).unwrap().chars.is_empty(), "[Basic Paragraph] untouched");
        // Normal mapped to [Basic Paragraph]: no new style, and the document's definition is used
        // (mapped styles aren't imported, whatever the conflict option).
        s.execute("file.new", &json!({})).unwrap();
        let r =
            s.execute("file.place", &json!({"base64": b64, "name": "a.docx", "styleMap": {"Normal": basic}, "styleConflicts": "redefine"})).unwrap();
        assert!(s.doc().unwrap().doc.styles.para("Normal").is_none());
        assert!(s.doc().unwrap().doc.styles.para(basic).unwrap().chars.is_empty());
        let (style, size, _) = placed(&s, &r);
        assert_eq!((style.as_str(), size), (basic, 12.0));
        // A document with its own Normal: the usual conflict rules.
        s.execute("style.paragraph.create", &json!({"name": "Normal", "chars": {"size": 9}})).unwrap();
        let r = s.execute("file.place", &json!({"base64": b64, "name": "a.docx", "rect": [72, 400, 300, 500]})).unwrap();
        assert_eq!(placed(&s, &r).1, 9.0, "use existing");
        let r =
            s.execute("file.place", &json!({"base64": b64, "name": "a.docx", "styleConflicts": "autoRename", "rect": [72, 520, 300, 600]})).unwrap();
        assert_eq!(placed(&s, &r), georgia("Normal_wrd_1"));
    }

    fn ods_package(files: &[(&str, &str)]) -> Vec<u8> {
        use std::io::Write;
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            z.start_file("mimetype", stored).unwrap();
            z.write_all(b"application/vnd.oasis.opendocument.spreadsheet").unwrap();
            let o = zip::write::SimpleFileOptions::default();
            for (name, body) in files {
                z.start_file(*name, o).unwrap();
                z.write_all(body.as_bytes()).unwrap();
            }
            z.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn place_ods_creates_table_with_repeats_and_merges_and_rejects_bad_files() {
        const NS: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0""#;
        let content = format!(
            r#"<office:document-content {NS}><office:body><office:spreadsheet>
              <table:table table:name="Sheet1">
                <table:table-row>
                  <table:table-cell table:number-columns-spanned="2" office:value-type="string"><text:p>Q1</text:p></table:table-cell>
                  <table:covered-table-cell/>
                </table:table-row>
                <table:table-row>
                  <table:table-cell table:number-columns-repeated="2" office:value-type="float" office:value="42"/>
                </table:table-row>
              </table:table>
            </office:spreadsheet></office:body></office:document-content>"#
        );
        let bytes = ods_package(&[("content.xml", &content)]);
        let b64 = crate::cmd::base64_encode(&bytes);
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        let r = s.execute("file.place", &json!({"base64": b64, "name": "budget.ods"})).unwrap();
        let d = &s.doc().unwrap().doc;
        let st = d.story(designcraft_doc::StoryId(r["story"].as_u64().unwrap())).unwrap();
        let t = st.tables.values().next().expect("placed table");
        t.check().unwrap();
        assert_eq!((t.nrows(), t.ncols()), (2, 2));
        assert_eq!(t.cell(0, 0).unwrap().text.text, "Q1");
        assert_eq!(t.cell(0, 0).unwrap().col_span, 2);
        assert_eq!(t.cell(1, 0).unwrap().text.text, "42");
        assert_eq!(t.cell(1, 1).unwrap().text.text, "42");

        // Malformed `.ods` returns an unreadable-file error rather than falling back to plain text.
        let bad = crate::cmd::base64_encode(b"not a zip");
        let bad_err = s.execute("file.place", &json!({"base64": bad, "name": "broken.ods"})).unwrap_err().to_string();
        assert!(bad_err.contains("can't read the file"), "{bad_err}");
        assert!(!bad_err.contains("too large"), "{bad_err}");

        // A valid sheet over the reader's cell cap returns a distinct size-limit error, not corrupt.
        let oversized_content = format!(
            r#"<office:document-content {NS}><office:body><office:spreadsheet>
              <table:table table:name="Large">
                <table:table-row table:number-rows-repeated="401">
                  <table:table-cell table:number-columns-repeated="1000" office:value-type="float" office:value="1"/>
                </table:table-row>
              </table:table>
            </office:spreadsheet></office:body></office:document-content>"#
        );
        let oversized = crate::cmd::base64_encode(&ods_package(&[("content.xml", &oversized_content)]));
        let limit_err = s.execute("file.place", &json!({"base64": oversized, "name": "large.ods"})).unwrap_err().to_string();
        assert!(limit_err.contains("too large"), "{limit_err}");
        assert!(limit_err.contains("smaller sheet"), "{limit_err}");
        assert!(!limit_err.contains("can't read the file"), "{limit_err}");

        // Password-protected `.ods` returns a clear error.
        let manifest = r#"<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.3">
          <manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/>
          <manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml">
            <manifest:encryption-data manifest:checksum-type="SHA1/1K" manifest:checksum="AAAA">
              <manifest:algorithm manifest:algorithm-name="http://www.w3.org/2001/04/xmlenc#aes256-cbc" manifest:initialisation-vector="AAAA"/>
              <manifest:key-derivation manifest:key-derivation-name="PBKDF2" manifest:iteration-count="100000" manifest:salt="AAAA"/>
            </manifest:encryption-data>
          </manifest:file-entry>
        </manifest:manifest>"#;
        let encrypted = crate::cmd::base64_encode(&ods_package(&[("META-INF/manifest.xml", manifest), ("content.xml", "cipher")]));
        let err = s.execute("file.place", &json!({"base64": encrypted, "name": "secret.ods"})).unwrap_err().to_string();
        assert!(err.contains("password-protected"), "{err}");
    }

    #[test]
    fn place_xls_workbook_as_table_and_reject_malformed() {
        let book = craft_xls::testing::workbook(&[("Prices", vec![vec!["Item".into(), "Price".into()], vec!["Tea".into(), "3.5".into()]])]).unwrap();
        let b64 = crate::cmd::base64_encode(&book);
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        let r = s.execute("file.place", &json!({"base64": b64, "name": "prices.xls"})).unwrap();
        let sid = designcraft_doc::StoryId(r["story"].as_u64().unwrap());
        let st = s.doc().unwrap().doc.story(sid).unwrap();
        let table = st.tables.values().next().expect("placed table");
        assert_eq!((table.nrows(), table.ncols()), (2, 2));
        assert_eq!(table.cell(0, 0).unwrap().text.text, "Item");
        assert_eq!(table.cell(1, 1).unwrap().text.text, "3.5");

        let stories_before = s.doc().unwrap().doc.stories.len();
        let err =
            s.execute("file.place", &json!({"base64": crate::cmd::base64_encode(b"not an xls"), "name": "broken.xls"})).unwrap_err().to_string();
        assert!(err.contains("can't read"), "unexpected error: {err}");
        assert_eq!(s.doc().unwrap().doc.stories.len(), stories_before, "failed place leaves document unchanged");
    }
}
