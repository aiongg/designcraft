//! What the Story Editor draws in a text beyond its characters: markers as labelled chips, variables by their names, one
//! mark for hidden conditional text, and marks around hyperlink sources, cross-references and XML elements. Each kind is
//! a [`Decorator`]; a package that has something to show in the editor adds one to [`DECORATORS`].

use std::cell::{OnceCell, RefCell};
use std::cmp::Reverse;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use designcraft_compose::ComposedStory;
use designcraft_compose::vars::{RunningIndex, values};
use designcraft_compose::xref::{XrefIndex, texts_in};
use designcraft_doc::numbering::NumberStarts;
use designcraft_doc::vars::var_index;
use designcraft_doc::{
    ANCHOR_MARK, COLUMN_BREAK, CellAddr, Document, ENDNOTE_REF, EVEN_PAGE_BREAK, FOOTNOTE_REF, FRAME_BREAK, HyperlinkDest, HyperlinkSource,
    INDENT_HERE, INDEX_MARK, NEXT_PAGE_NUMBER, NOTE_MARK, OBJECT_MARK, ODD_PAGE_BREAK, PAGE_BREAK, PAGE_NUMBER, PREV_PAGE_NUMBER, RIGHT_INDENT_TAB,
    SECTION_MARKER, Story, StoryId, StructNode, TABLE_ANCHOR, XREF_MARK, XmlContent, is_story_marker,
};

use super::display::Substitute;

/// The most characters of a tag's name or a marker's number its label shows.
const LABEL_CHARS: usize = 12;
/// The most characters of a variable's name or result, or of a cross-reference's text, the editor shows. They come from
/// the document, one for each instance.
const RESULT_CHARS: usize = 120;
/// A space no line breaks at, so a chip stays on one row.
const FIXED_SPACE: char = '\u{A0}';
/// The letters on the marks around a hyperlink's source and a cross-reference.
const LINK: &str = "H";
const XREF: &str = "X";

/// What a decorator reads: a text of the document and how it is composed.
pub(super) struct DecorCx<'a> {
    pub(super) doc: &'a Document,
    /// The editor's story.
    pub(super) sid: StoryId,
    /// The table cell or footnote whose text this is; `None` for the story's own text.
    pub(super) cell: Option<CellAddr>,
    pub(super) text: &'a Story,
    /// The composition of the story's own text.
    pub(super) cs: Option<&'a ComposedStory>,
    /// The page a cell or footnote is on.
    pub(super) page: Option<usize>,
    pub(super) lang: &'a str,
    pub(super) variables: &'a Variables,
}

impl DecorCx<'_> {
    fn tr(&self, text: &str) -> String {
        crate::i18n::tr(self.lang, text).to_owned()
    }
}

/// What the fields of a pass read of the whole document, each worked out once: the text variables' results by page, what
/// running headers and cross-references need, and where lists start.
#[derive(Default)]
pub(super) struct Variables {
    pub(super) running: Option<Arc<RunningIndex>>,
    /// The pages of the text anchors, while the story holds a cross-reference.
    pub(super) xrefs: Option<Arc<XrefIndex>>,
    pages: RefCell<HashMap<Option<usize>, Rc<Vec<String>>>>,
    starts: OnceCell<NumberStarts>,
}

impl Variables {
    pub(super) fn new(running: Option<Arc<RunningIndex>>, xrefs: Option<Arc<XrefIndex>>) -> Variables {
        Variables { running, xrefs, ..Variables::default() }
    }

    fn on(&self, doc: &Document, page: Option<usize>) -> Rc<Vec<String>> {
        self.pages.borrow_mut().entry(page).or_insert_with(|| Rc::new(values(doc, page, self.running.as_deref()))).clone()
    }

    /// Where the lists that continue across stories start in each.
    pub(super) fn starts(&self, doc: &Document) -> &NumberStarts {
        self.starts.get_or_init(|| doc.number_starts())
    }
}

/// How a piece of shown text that the person edits whole is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum AtomLook {
    /// A marker: a filled chip with a short label over the piece.
    Chip(String),
    /// A name in the text, framed, in a colour of its own.
    Name(Option<[u8; 3]>),
    /// A text variable's name, tinted.
    Variable,
    /// The mark at the start (`opens`) or the end of a linked text: a chip with a short label, pointed towards the text.
    End { label: &'static str, opens: bool },
    /// A text the document generates, with such a mark at each of its ends in the piece ([`ends`]).
    Between(&'static str),
    /// The text itself, with nothing drawn on it.
    Plain,
}

/// One thing drawn in a text: `shown` in place of the text it covers, edited whole. With no text covered, it is a label
/// the story does not hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Decoration {
    /// The bytes of the text it covers.
    pub(super) story: Range<usize>,
    pub(super) shown: String,
    pub(super) look: AtomLook,
    /// Its tooltip.
    pub(super) tip: Option<String>,
    /// Its accessible name, for a label node of its own.
    pub(super) name: Option<String>,
    /// The footnote a click on it, or Enter with the caret at it, expands or collapses.
    pub(super) note: Option<u64>,
}

/// A kind of decoration. A pass asks each decorator of [`DECORATORS`] once for each text it shows.
pub(super) trait Decorator: Sync {
    /// Adds the decorations of the whole of `cx.text` to `out`, those at one place in reading order.
    fn decorate(&self, cx: &DecorCx<'_>, out: &mut Vec<Decoration>);
}

/// Every decorator. Of two decorations at one place the one of the earlier decorator comes first in the text, or, when
/// both cover text there, takes the place of the other: the mark for hidden text that of a marker in it.
const DECORATORS: &[&dyn Decorator] = &[&XmlTags, &Conditions, &Hyperlinks, &Markers, &TextVariables];

/// The decorations of `cx.text`, in text order.
pub(super) fn decorate(cx: &DecorCx<'_>) -> Vec<Decoration> {
    let mut out = Vec::new();
    for decorator in DECORATORS {
        decorator.decorate(cx, &mut out);
    }
    out.sort_by_key(|d| d.story.start);
    out
}

/// The replacements `decorations` make in the text over `range`, counted from its start. One that covers more than the
/// range, as hidden text on both sides of a table does, replaces what it covers of it.
pub(super) fn substitutes(decorations: &[Decoration], range: &Range<usize>) -> Vec<Substitute> {
    let atom = |d: &Decoration| {
        let (start, end) = (d.story.start.max(range.start), d.story.end.min(range.end));
        let touches = start < end || (start == end && d.story.is_empty());
        touches.then(|| Substitute { story: start - range.start..end - range.start, shown: d.shown.clone() })
    };
    decorations.iter().filter_map(atom).collect()
}

/// Which part of `decorations` (in text order) touches the text over each of `ranges` (ascending, apart): the
/// decorations that start in it, and those from before it that reach into it.
pub(super) fn by_block(decorations: &[Decoration], ranges: &[Range<usize>]) -> Vec<Vec<Decoration>> {
    let mut open: Vec<&Decoration> = Vec::new();
    let mut rest = decorations.iter().peekable();
    let last = ranges.len().saturating_sub(1);
    let mut out = Vec::with_capacity(ranges.len());
    for (k, range) in ranges.iter().enumerate() {
        open.retain(|d| d.story.end > range.start);
        let mut found: Vec<Decoration> = open.iter().map(|&d| d.clone()).collect();
        while let Some(d) = rest.next_if(|d| d.story.start < range.end || (d.story.start == range.end && (k == last || d.story.is_empty()))) {
            // One that lies between two blocks belongs to neither: a table's anchor.
            if d.story.start >= range.start || d.story.end > range.start {
                found.push(d.clone());
            }
            if d.story.end > range.end {
                open.push(d);
            }
        }
        out.push(found);
    }
    out
}

/// `at`, or where the hidden text it is inside of starts: `hidden` is what the document hides ([`Document::hidden_ranges`]),
/// which shows as one mark, so that a mark in it moves before it.
fn before_hidden(hidden: &[Range<usize>], at: usize) -> usize {
    let k = hidden.partition_point(|r| r.end <= at);
    hidden.get(k).filter(|r| r.start < at).map_or(at, |r| r.start)
}

/// The parts of a piece shown at `shown` that look [`AtomLook::Between`] marks labelled `label`: the mark at its start,
/// the text, unless it is empty, and the mark at its end.
pub(super) fn ends(shown: &Range<usize>, label: &'static str) -> Vec<(Range<usize>, AtomLook)> {
    let mark = chip_text(label).len();
    let (from, to) = (shown.start + mark, shown.end.saturating_sub(mark));
    let end = |range: Range<usize>, opens: bool| (range, AtomLook::End { label, opens });
    let mut out = vec![end(shown.start..from, true)];
    if from < to {
        out.push((from..to, AtomLook::Plain));
    }
    out.push(end(to.max(from)..shown.end, false));
    out
}

/// `text` as one line of plain characters, cut to the characters the editor shows of a generated text.
fn one_line(text: &str) -> String {
    text.chars().take(RESULT_CHARS).map(|c| if c.is_control() || is_story_marker(c) { ' ' } else { c }).collect()
}

/// `name` cut to the characters a label shows.
fn short(name: &str) -> String {
    let name: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    if name.chars().count() <= LABEL_CHARS { name } else { name.chars().take(LABEL_CHARS).chain(['…']).collect() }
}

/// The text a chip labelled `label` lies over: the label between fixed spaces, its signs as fixed spaces too, for a
/// line can break at a sign.
fn chip_text(label: &str) -> String {
    let label = label.chars().map(|c| if c.is_alphanumeric() { c } else { FIXED_SPACE });
    std::iter::once(FIXED_SPACE).chain(label).chain([FIXED_SPACE]).collect()
}

/// The markers of a text: footnote and endnote references by number, the other point markers, page numbers and breaks
/// by a sign.
struct Markers;

impl Markers {
    /// A page number, break or indent character's label and English name.
    fn standalone(ch: char) -> Option<(&'static str, &'static str)> {
        Some(match ch {
            PAGE_NUMBER => ("#", "Current page number"),
            NEXT_PAGE_NUMBER => (">#", "Next page number"),
            PREV_PAGE_NUMBER => ("<#", "Previous page number"),
            SECTION_MARKER => ("§", "Section marker"),
            COLUMN_BREAK => ("|", "Column break"),
            FRAME_BREAK => ("||", "Frame break"),
            PAGE_BREAK => ("|||", "Page break"),
            ODD_PAGE_BREAK => ("|o", "Odd page break"),
            EVEN_PAGE_BREAK => ("|e", "Even page break"),
            INDENT_HERE => ("|>", "Indent to here"),
            RIGHT_INDENT_TAB => (">|", "Right indent tab"),
            TABLE_ANCHOR => ("T", "Table"),
            _ => return None,
        })
    }

    /// The number each footnote of the text shows, by its index: the page's own for a placed one.
    fn footnote_labels(cx: &DecorCx<'_>) -> Vec<String> {
        let mut labels = vec![None; cx.text.notes.len()];
        if cx.cell.is_none() {
            for note in cx.cs.iter().flat_map(|cs| &cs.frames).flat_map(|frame| &frame.notes) {
                if let Some(label) = labels.get_mut(note.index) {
                    *label = Some(note.label.clone());
                }
            }
        }
        let options = &cx.doc.footnote_options;
        let mut start = None;
        let mut number = |k: usize| {
            let start = *start.get_or_insert_with(|| cx.doc.footnote_start(cx.sid));
            options.label(start.saturating_add(u32::try_from(k).unwrap_or(u32::MAX)), false)
        };
        labels.into_iter().enumerate().map(|(k, label)| label.unwrap_or_else(|| number(k))).collect()
    }

    fn endnote_label(cx: &DecorCx<'_>, start: &mut Option<u32>, index: usize) -> String {
        let start = *start.get_or_insert_with(|| cx.doc.endnote_start(cx.sid));
        cx.doc.endnote_options.label(start.saturating_add(u32::try_from(index).unwrap_or(u32::MAX)))
    }
}

impl Decorator for Markers {
    fn decorate(&self, cx: &DecorCx<'_>, out: &mut Vec<Decoration>) {
        let mut footnotes: Option<Vec<String>> = None;
        let mut endnotes = None;
        let mut targets: HashMap<u64, String> = HashMap::new();
        let mut references: Option<HashMap<usize, String>> = None;
        // The markers of each kind stand in the order of the kind's list.
        let mut seen: HashMap<char, usize> = HashMap::new();
        for (at, ch) in cx.text.text.char_indices().filter(|&(_, ch)| is_story_marker(ch)) {
            let next = seen.entry(ch).or_default();
            let index = *next;
            *next += 1;
            let named = |kind: &str, slot: &str, value: &str| cx.tr(kind).replace(slot, value);
            let mut note = None;
            let mut tip = None;
            let (label, name) = match ch {
                FOOTNOTE_REF => {
                    let label = footnotes.get_or_insert_with(|| Self::footnote_labels(cx)).get(index).cloned().unwrap_or_default();
                    // Only the story's own footnotes open in the editor.
                    note = cx.text.notes.get(index).filter(|_| cx.cell.is_none()).map(|n| n.id);
                    let name = named("Footnote {n}", "{n}", &label);
                    (label, name)
                }
                ENDNOTE_REF => {
                    let label = Self::endnote_label(cx, &mut endnotes, index);
                    tip = Some(cx.tr("Edit endnotes in layout view"));
                    let name = named("Endnote {n}", "{n}", &label);
                    (label, name)
                }
                NOTE_MARK => ("N".to_owned(), cx.tr("Note")),
                ANCHOR_MARK => ("A".to_owned(), named("Anchor {name}", "{name}", cx.text.anchors.get(index).map_or("", |a| &a.name))),
                XREF_MARK => {
                    let target = cx.text.xrefs.get(index).map_or(0, |x| x.target);
                    let to = targets.entry(target).or_insert_with(|| cx.doc.anchor(target).map(|a| a.name.clone()).unwrap_or_default());
                    let name = if to.is_empty() { cx.tr("Cross-reference") } else { named("Cross-reference to {name}", "{name}", to) };
                    let all = 0..cx.text.text.len();
                    let texts = references.get_or_insert_with(|| texts_in(cx.doc, cx.text, all, cx.variables.xrefs.as_deref()));
                    let mark = chip_text(XREF);
                    out.push(Decoration {
                        story: at..at + ch.len_utf8(),
                        shown: format!("{mark}{}{mark}", one_line(texts.get(&at).map_or("", String::as_str))),
                        look: AtomLook::Between(XREF),
                        tip: Some(name.clone()),
                        name: Some(name),
                        note: None,
                    });
                    continue;
                }
                INDEX_MARK => {
                    let topics = cx.text.index_refs.get(index).map(|r| r.topics.join(": ")).unwrap_or_default();
                    ("I".to_owned(), named("Index marker {topics}", "{topics}", &topics))
                }
                OBJECT_MARK => ("O".to_owned(), cx.tr("Anchored object")),
                _ => match Self::standalone(ch) {
                    Some((label, name)) => (label.to_owned(), cx.tr(name)),
                    // A variable, or a character of the marker block that means nothing.
                    None => continue,
                },
            };
            let label = short(&label);
            let tip = tip.map_or_else(|| name.clone(), |tip| format!("{name}\n{tip}"));
            out.push(Decoration {
                story: at..at + ch.len_utf8(),
                shown: chip_text(&label),
                look: AtomLook::Chip(label),
                tip: Some(tip),
                name: Some(name),
                note,
            });
        }
    }
}

/// Text variables, by their names; the tooltip and the accessible name also give the result on the page they are on.
struct TextVariables;

impl Decorator for TextVariables {
    fn decorate(&self, cx: &DecorCx<'_>, out: &mut Vec<Decoration>) {
        if cx.doc.text_variables.is_empty() {
            return;
        }
        for (at, ch) in cx.text.text.char_indices() {
            let Some((index, variable)) = var_index(ch).and_then(|i| Some((i, cx.doc.text_variables.get(i)?))) else { continue };
            let page = match cx.cell {
                None => cx.cs.and_then(|cs| designcraft_compose::vars::page_of(cx.doc, cs, at)),
                Some(_) => cx.page,
            };
            let results = cx.variables.on(cx.doc, page);
            let result = one_line(results.get(index).map_or("", String::as_str));
            let label: String = one_line(&variable.name).chars().map(|c| if c.is_whitespace() { FIXED_SPACE } else { c }).collect();
            let name = cx.tr("Variable {name}: {result}").replace("{result}", result.trim()).replace("{name}", &variable.name);
            out.push(Decoration {
                story: at..at + ch.len_utf8(),
                shown: format!("{FIXED_SPACE}{label}{FIXED_SPACE}"),
                look: AtomLook::Variable,
                tip: Some(name.clone()),
                name: Some(name),
                note: None,
            });
        }
    }
}

/// Text whose conditions are all hidden: one mark stands for each stretch of it, named by its conditions.
struct Conditions;

impl Decorator for Conditions {
    fn decorate(&self, cx: &DecorCx<'_>, out: &mut Vec<Decoration>) {
        if cx.doc.conditions.iter().all(|c| c.visible) {
            return;
        }
        let mut found: Vec<(Range<usize>, Vec<&str>)> = Vec::new();
        for span in cx.text.attr_spans(0..cx.text.text.len()).filter(|span| cx.doc.conditions_hide(span.conditions)) {
            match found.last_mut() {
                Some((range, _)) if range.end == span.range.start => range.end = span.range.end,
                _ => found.push((span.range, Vec::new())),
            }
            if let Some((_, names)) = found.last_mut() {
                for name in span.conditions {
                    if !names.contains(&name.as_str()) {
                        names.push(name);
                    }
                }
            }
        }
        for (story, names) in found.into_iter().filter(|(story, _)| !story.is_empty()) {
            let name = cx.tr("Hidden text: {conditions}").replace("{conditions}", &names.join(", "));
            let label = "…".to_owned();
            let (shown, look) = (chip_text(&label), AtomLook::Chip(label));
            out.push(Decoration { story, shown, look, tip: Some(name.clone()), name: Some(name), note: None });
        }
    }
}

/// The sources of the document's hyperlinks in the story's text: a mark where each starts and one where it ends.
struct Hyperlinks;

impl Decorator for Hyperlinks {
    fn decorate(&self, cx: &DecorCx<'_>, out: &mut Vec<Decoration>) {
        if cx.cell.is_some() || cx.doc.hyperlinks.is_empty() {
            return;
        }
        let len = cx.text.text.len();
        let hidden = cx.doc.hidden_ranges(cx.text);
        let mut marks = Vec::new();
        for link in &cx.doc.hyperlinks {
            let HyperlinkSource::Text { story, start, end } = link.source else { continue };
            let (start, end) = (before_hidden(&hidden, start.min(len)), before_hidden(&hidden, end.min(len)));
            if story != cx.sid || start >= end {
                continue;
            }
            let to = match &link.dest {
                HyperlinkDest::Page(page) => cx.tr("Page {n}").replace("{n}", &(page + 1).to_string()),
                HyperlinkDest::Anchor(id) => cx.doc.anchor(*id).map_or_else(|| link.dest.label(), |a| a.name.clone()),
                HyperlinkDest::Url(_) | HyperlinkDest::Email(_) => link.dest.label(),
            };
            marks.push((start, true, Reverse(end), to.clone()));
            marks.push((end, false, Reverse(start), to));
        }
        // At one place the links that end there come before those that start, and a link in another is inside its marks.
        marks.sort_by_key(|(at, opens, other, _)| (*at, *opens, *other));
        for (at, opens, _, to) in marks {
            let name = cx.tr(if opens { "Hyperlink to {destination}" } else { "End of hyperlink to {destination}" });
            out.push(Decoration {
                story: at..at,
                shown: chip_text(LINK),
                look: AtomLook::End { label: LINK, opens },
                name: Some(name.replace("{destination}", &to)),
                tip: Some(to),
                note: None,
            });
        }
    }
}

/// The XML elements in the story's text: the tag's name in brackets where each starts and ends, in the tag's colour.
struct XmlTags;

impl XmlTags {
    /// The tags of the elements in story `sid`'s text, in the order `Document::derived_ranges` gives their ranges.
    fn tags(nodes: &[StructNode], sid: StoryId) -> Option<Vec<&str>> {
        fn derived<'a>(nodes: &'a [StructNode], out: &mut Vec<&'a str>) {
            for node in nodes.iter().filter(|node| node.derived) {
                out.push(&node.tag);
                derived(&node.children, out);
            }
        }
        nodes.iter().find_map(|node| {
            if matches!(node.content, XmlContent::Story { story } if story == sid) && !node.derived {
                let mut out = Vec::new();
                derived(&node.children, &mut out);
                return Some(out);
            }
            Self::tags(&node.children, sid)
        })
    }
}

impl Decorator for XmlTags {
    fn decorate(&self, cx: &DecorCx<'_>, out: &mut Vec<Decoration>) {
        if cx.cell.is_some() || cx.doc.xml.tags.is_empty() {
            return;
        }
        let nodes = cx.doc.structure();
        let Some(tags) = Self::tags(&nodes, cx.sid) else { return };
        let len = cx.text.text.len();
        let hidden = cx.doc.hidden_ranges(cx.text);
        let label = |at: usize, tag: &str, close: bool| Decoration {
            story: at..at,
            shown: format!("[{}{}]", if close { "/" } else { "" }, short(tag)),
            look: AtomLook::Name(cx.doc.xml.tags.iter().find(|t| t.name == tag).map(|t| t.color)),
            tip: Some(tag.to_owned()),
            name: Some(cx.tr(if close { "End of tag {name}" } else { "Tag {name}" }).replace("{name}", tag)),
            note: None,
        };
        // Outer elements come before the ones in them: an element closes before the next one that starts past its end.
        let mut open: Vec<(usize, &str)> = Vec::new();
        for (range, tag) in cx.doc.derived_ranges(cx.sid).into_iter().zip(tags) {
            let (start, end) = (before_hidden(&hidden, range.start.min(len)), before_hidden(&hidden, range.end.min(len)));
            while let Some((at, tag)) = open.pop_if(|(end, _)| *end <= start) {
                out.push(label(at, tag, true));
            }
            out.push(label(start, tag, false));
            open.push((end, tag));
        }
        out.extend(open.into_iter().rev().map(|(at, tag)| label(at, tag, true)));
    }
}
