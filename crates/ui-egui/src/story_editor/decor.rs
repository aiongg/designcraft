//! What the Story Editor draws in a text beyond its characters: markers as labelled chips, variables as their results,
//! hidden conditional text, hyperlink sources and XML tags. Each kind is a [`Decorator`]; a package that has something
//! to show in the editor adds one to [`DECORATORS`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use designcraft_compose::ComposedStory;
use designcraft_compose::vars::{RunningIndex, values};
use designcraft_doc::vars::var_index;
use designcraft_doc::{
    ANCHOR_MARK, COLUMN_BREAK, CellAddr, Document, ENDNOTE_REF, EVEN_PAGE_BREAK, FOOTNOTE_REF, FRAME_BREAK, HyperlinkDest, HyperlinkSource,
    INDENT_HERE, INDEX_MARK, NEXT_PAGE_NUMBER, NOTE_MARK, OBJECT_MARK, ODD_PAGE_BREAK, PAGE_BREAK, PAGE_NUMBER, PREV_PAGE_NUMBER, RIGHT_INDENT_TAB,
    SECTION_MARKER, Story, StoryId, StructNode, TABLE_ANCHOR, XREF_MARK, XmlContent, is_story_marker,
};

use super::display::Substitute;

/// The most characters of a tag's or a condition's name its label shows.
const LABEL_CHARS: usize = 12;
/// The most characters of a variable's result the editor shows. Results come from the document, one for each instance.
const RESULT_CHARS: usize = 120;
/// A space no line breaks at, so a chip stays on one row.
const FIXED_SPACE: char = '\u{A0}';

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

/// The text variables' results, worked out once per page in a pass.
#[derive(Default)]
pub(super) struct Variables {
    pub(super) running: Option<Arc<RunningIndex>>,
    pages: RefCell<HashMap<Option<usize>, Rc<Vec<String>>>>,
}

impl Variables {
    pub(super) fn new(running: Option<Arc<RunningIndex>>) -> Variables {
        Variables { running, pages: RefCell::default() }
    }

    fn on(&self, doc: &Document, page: Option<usize>) -> Rc<Vec<String>> {
        self.pages.borrow_mut().entry(page).or_insert_with(|| Rc::new(values(doc, page, self.running.as_deref()))).clone()
    }
}

/// How a mark underlines its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Underline {
    Solid,
    Dotted,
}

/// How a piece of shown text that the person edits whole is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum AtomLook {
    /// A marker: a filled chip with a short label over the piece.
    Chip(String),
    /// A name in the text, framed, in a colour of its own.
    Name(Option<[u8; 3]>),
    /// Generated text, tinted.
    Result,
}

/// What a decoration does with the text it covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum DecorKind {
    /// `shown` in place of the text, edited whole. With no text covered, it is a label the story does not hold.
    Atom { shown: String, look: AtomLook },
    /// The text in the faint or the link colour, underlined.
    Mark { muted: bool, underline: Underline },
}

/// One thing drawn in a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Decoration {
    /// The bytes of the text it covers.
    pub(super) story: Range<usize>,
    pub(super) kind: DecorKind,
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

/// Every decorator. Of two decorations at one place the one of the earlier decorator comes first in the text, and the
/// one of the later is painted over it.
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

/// The replacements `decorations` make in the text over `range`, counted from its start.
pub(super) fn substitutes(decorations: &[Decoration], range: &Range<usize>) -> Vec<Substitute> {
    let atom = |d: &Decoration| match &d.kind {
        DecorKind::Atom { shown, .. } => {
            Some(Substitute { story: d.story.start - range.start..d.story.end - range.start, shown: shown.clone() })
        }
        DecorKind::Mark { .. } => None,
    };
    decorations.iter().filter(|d| d.story.start >= range.start && d.story.end <= range.end).filter_map(atom).collect()
}

/// Which part of `decorations` (in text order) touches the text over each of `ranges` (ascending, apart): the
/// decorations that start in it, and the marks from before it that reach into it.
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
                    ("X".to_owned(), name)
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
                kind: DecorKind::Atom { shown: chip_text(&label), look: AtomLook::Chip(label) },
                tip: Some(tip),
                name: Some(name),
                note,
            });
        }
    }
}

/// Text variables, as their results on the page they are on.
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
            let result: String = results.get(index).map_or("", String::as_str).chars().take(RESULT_CHARS).collect();
            let result: String = result.chars().map(|c| if c.is_control() || is_story_marker(c) { ' ' } else { c }).collect();
            let shown = if result.trim().is_empty() { format!("«{}»", short(&variable.name)) } else { result.clone() };
            out.push(Decoration {
                story: at..at + ch.len_utf8(),
                kind: DecorKind::Atom { shown, look: AtomLook::Result },
                tip: Some(variable.name.clone()),
                name: Some(cx.tr("Variable {name}: {result}").replace("{result}", result.trim()).replace("{name}", &variable.name)),
                note: None,
            });
        }
    }
}

/// Text whose conditions are all hidden: muted and dotted, after the name of its first condition. It stays editable.
struct Conditions;

impl Decorator for Conditions {
    fn decorate(&self, cx: &DecorCx<'_>, out: &mut Vec<Decoration>) {
        if cx.doc.conditions.iter().all(|c| c.visible) {
            return;
        }
        let hidden = cx.text.attr_spans(0..cx.text.text.len()).filter(|span| cx.doc.conditions_hide(span.conditions));
        let mut before: Option<(usize, &[String])> = None;
        for span in hidden {
            // A tracked change inside the text splits its spans; the name shows once.
            let starts = before != Some((span.range.start, span.conditions));
            before = Some((span.range.end, span.conditions));
            let names = span.conditions.join(", ");
            let name = cx.tr("Hidden text: {conditions}").replace("{conditions}", &names);
            if starts {
                out.push(Decoration {
                    story: span.range.start..span.range.start,
                    kind: DecorKind::Atom { shown: short(span.conditions.first().map_or("", String::as_str)), look: AtomLook::Name(None) },
                    tip: Some(names),
                    name: Some(name.clone()),
                    note: None,
                });
            }
            out.push(Decoration {
                story: span.range,
                kind: DecorKind::Mark { muted: true, underline: Underline::Dotted },
                tip: Some(name),
                name: None,
                note: None,
            });
        }
    }
}

/// The sources of the document's hyperlinks in the story's text, underlined in the link colour.
struct Hyperlinks;

impl Decorator for Hyperlinks {
    fn decorate(&self, cx: &DecorCx<'_>, out: &mut Vec<Decoration>) {
        if cx.cell.is_some() {
            return;
        }
        let len = cx.text.text.len();
        for link in &cx.doc.hyperlinks {
            let HyperlinkSource::Text { story, start, end } = link.source else { continue };
            let (start, end) = (start.min(len), end.min(len));
            if story != cx.sid || start >= end {
                continue;
            }
            let to = match &link.dest {
                HyperlinkDest::Page(page) => cx.tr("Page {n}").replace("{n}", &(page + 1).to_string()),
                HyperlinkDest::Anchor(id) => cx.doc.anchor(*id).map_or_else(|| link.dest.label(), |a| a.name.clone()),
                HyperlinkDest::Url(_) | HyperlinkDest::Email(_) => link.dest.label(),
            };
            out.push(Decoration {
                story: start..end,
                kind: DecorKind::Mark { muted: false, underline: Underline::Solid },
                name: Some(cx.tr("Hyperlink to {destination}").replace("{destination}", &to)),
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
        let label = |at: usize, tag: &str, close: bool| Decoration {
            story: at..at,
            kind: DecorKind::Atom {
                shown: format!("[{}{}]", if close { "/" } else { "" }, short(tag)),
                look: AtomLook::Name(cx.doc.xml.tags.iter().find(|t| t.name == tag).map(|t| t.color)),
            },
            tip: Some(tag.to_owned()),
            name: Some(cx.tr(if close { "End of tag {name}" } else { "Tag {name}" }).replace("{name}", tag)),
            note: None,
        };
        // Outer elements come before the ones in them: an element closes before the next one that starts past its end.
        let mut open: Vec<(usize, &str)> = Vec::new();
        for (range, tag) in cx.doc.derived_ranges(cx.sid).into_iter().zip(tags) {
            let (start, end) = (range.start.min(len), range.end.min(len));
            while let Some((at, tag)) = open.pop_if(|(end, _)| *end <= start) {
                out.push(label(at, tag, true));
            }
            out.push(label(start, tag, false));
            open.push((end, tag));
        }
        out.extend(open.into_iter().rev().map(|(at, tag)| label(at, tag, true)));
    }
}
