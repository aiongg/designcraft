//! Story → word-processor file (.docx), through craft-docx's document model.
//!
//! Styles become named styles with their resolved attributes, and a paragraph or run carries only what differs from its
//! style, so the file imports back with the same styles and overrides. Lists become Word numbering that counts to the
//! numbers the page shows. What a word-processor document has no place for (custom-positioned objects, drop caps, nested
//! and GREP styles, change tracking) is left out or kept as plain text, with one warning per kind.

mod lists;

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::sync::Arc;

use craft_wordmodel::para::{self, InlineObject, NoteKind, Paragraph, Run};
use craft_wordmodel::props::{self, LineSpacing, NumRef, TextColor, Underline, VMerge, VertAlign};
use craft_wordmodel::styles::{Style, StyleKind};
use craft_wordmodel::{Block, Blocks, Cell, Part, PartKind, Row, Table as WordTable, para_block};
use designcraft_doc::anchored::{AnchorPosition, OBJECT_MARK};
use designcraft_doc::endnotes::ENDNOTE_REF;
use designcraft_doc::generated::{ListLabels, MAX_GENERATED_BYTES, StoryXrefs, XrefTargets};
use designcraft_doc::notes::FOOTNOTE_REF;
use designcraft_doc::numbering::{ListCounters, NumberStarts};
use designcraft_doc::story::{
    COLUMN_BREAK, EVEN_PAGE_BREAK, FORCED_LINE_BREAK, FRAME_BREAK, INDENT_HERE, NEXT_PAGE_NUMBER, NO_CHAR_STYLE, ODD_PAGE_BREAK, PAGE_BREAK,
    PAGE_NUMBER, PREV_PAGE_NUMBER, RIGHT_INDENT_TAB, SECTION_MARKER, TABLE_ANCHOR,
};
use designcraft_doc::{
    ANCHOR_MARK, Align, Capitalization, ChangeMark, CharFormat, CharProps, Document, HyperlinkDest, HyperlinkSource, INDEX_MARK, Leading, NOTE_MARK,
    ParaProps, Position, Story, StoryId, TabAlign, TextDirection, XREF_MARK,
};

/// Tables inside tables inside tables: past this the text of the inner ones is left out.
const MAX_DEPTH: usize = 8;

/// What a document of `story` has no place for: how often each kind was met.
#[derive(Default)]
struct Lost(BTreeMap<&'static str, usize>);

impl Lost {
    /// `kind` in the singular.
    fn add(&mut self, kind: &'static str) {
        *self.0.entry(kind).or_default() += 1;
    }

    fn warnings(self) -> Vec<String> {
        self.0.into_iter().map(|(kind, n)| if n == 1 { format!("1 {kind} not exported") } else { format!("{n} {kind}s not exported") }).collect()
    }
}

/// The file and what it leaves out. `from`: where in story `id` of the document `story`'s text starts, for a part of a
/// story, so the document's hyperlinks are found.
pub fn docx(doc: &Document, story: &Story, from: Option<(StoryId, usize)>) -> Result<(Vec<u8>, Vec<String>), String> {
    let mut w = Writer {
        doc,
        out: craft_wordmodel::Document::new(),
        styles: HashMap::new(),
        items: Vec::new(),
        texts: 0,
        targets: XrefTargets::new(doc),
        starts: std::cell::OnceCell::new(),
        left: MAX_GENERATED_BYTES,
        lost: Lost::default(),
        next_part: 1,
    };
    let body = w.blocks(story, from, 0, None);
    w.out.body = body;
    let parts = w.out.parts.values_mut().map(|part| &mut part.blocks);
    let as_text = lists::number(&w.items, Arc::make_mut(&mut w.out.numbering), std::iter::once(&mut w.out.body).chain(parts));
    let bytes = craft_docx::write(&w.out).map_err(|e| e.to_string())?;
    let mut warnings = w.lost.warnings();
    match as_text {
        0 => {}
        1 => warnings.push("1 list label exported as text".into()),
        n => warnings.push(format!("{n} list labels exported as text")),
    }
    Ok((bytes, warnings))
}

struct Writer<'a> {
    doc: &'a Document,
    out: craft_wordmodel::Document,
    /// The styles written, by kind and name: the id in the file and the character attributes.
    styles: HashMap<(StyleKind, String), (String, props::CharProps)>,
    /// The list paragraphs of the file, in its order. Until all are known each paragraph holds the place of its own here,
    /// from 1, as its list.
    items: Vec<lists::Item>,
    /// The texts begun: the story, cells and notes.
    texts: usize,
    targets: XrefTargets<'a>,
    starts: std::cell::OnceCell<NumberStarts>,
    /// Generated text (cross-references) still allowed.
    left: usize,
    lost: Lost,
    next_part: u32,
}

impl Writer<'_> {
    /// The paragraphs and tables of `story`: the story exported, or the text of a cell or a note. `host`: the scope and the
    /// counts of the named lists a cell goes on with.
    fn blocks(&mut self, story: &Story, from: Option<(StoryId, usize)>, depth: usize, host: Option<(usize, &ListCounters)>) -> Blocks {
        let mut out: Blocks = Vec::new();
        self.texts += 1;
        let own = self.texts;
        let named = host.map_or(own, |(scope, _)| scope);
        let ranges = story.para_ranges();
        let mut labels = ListLabels::new(self.doc, story, &ranges);
        if let Some((_, counters)) = host {
            labels = labels.starting_from(counters);
        }
        let links = self.links(from, story.text.len());
        let xrefs = StoryXrefs::new(story);
        let mut marks = Marks::default();
        let runs: Vec<_> = story.runs().collect();
        for (i, r) in ranges.iter().cloned().enumerate() {
            let format = story.paras.get(i).cloned().unwrap_or_default();
            let (pp, base) = self.doc.styles.resolve_para(&format);
            let (style_pp, style_cp) = self.doc.styles.resolve_para_style(&format.style);
            let (style, style_chars) = self.para_style(&format.style);
            let mut p = Paragraph::new();
            p.props = para_changes(para_props(&pp, &base), &para_props(&style_pp, &style_cp));
            p.props.style = Some(style);
            p.mark = char_changes(self.char_props(&base), &style_chars);
            self.note_losses(&pp);
            let mut table = None;
            let first = runs.partition_point(|(rr, _)| rr.end <= r.start);
            for (rr, f) in runs.iter().skip(first).take_while(|(rr, _)| rr.start < r.end) {
                let cp = self.doc.styles.resolve_char(&base, f);
                let hidden = self.doc.conditions_hide(&cp.conditions) || cp.change == ChangeMark::Deleted;
                if cp.change != ChangeMark::None {
                    self.lost.add("tracked change");
                }
                let mut run = self.char_props(&cp);
                match self.char_style(f) {
                    Some((id, chars)) => {
                        run = char_changes(run, &both_styles(&style_chars, &chars));
                        run.style = Some(id);
                    }
                    None => run = char_changes(run, &style_chars),
                }
                for (at, c) in story.text[rr.start.max(r.start)..rr.end.min(r.end)].char_indices() {
                    let at = rr.start.max(r.start) + at;
                    // Counted when hidden too: the next one is the next in the list.
                    let index = marks.index(c);
                    if hidden {
                        continue;
                    }
                    let link = links.iter().find(|(range, _)| range.contains(&at));
                    let linked = link.map(|(_, url)| props::CharProps { link: Some(url.clone()), ..run.clone() });
                    let props = linked.as_ref().unwrap_or(&run);
                    match c {
                        TABLE_ANCHOR => table = format.table,
                        XREF_MARK => {
                            let doc = self.doc;
                            let starts = &self.starts;
                            let text = xrefs.shown(&self.targets, at, &|| starts.get_or_init(|| doc.number_starts()), &mut self.left);
                            push_text(&mut p, &text, props);
                        }
                        OBJECT_MARK | FOOTNOTE_REF | ENDNOTE_REF => self.object(&mut p, story, (c, index), props, depth),
                        c => self.character(&mut p, c, props),
                    }
                }
            }
            // The page numbers what it counts, whether or not all of it is in the file.
            let doc = self.doc;
            let item = labels.visit(i, &r, &|| self.starts.get_or_init(|| doc.number_starts()), |pp, counter| {
                let scope = if pp.list_name.is_empty() { own } else { named };
                lists::Item::new(scope, pp, counter, &mut self.left)
            });
            let table = table.and_then(|id| story.tables.get(&id));
            if let Some(t) = table {
                // Word joins two tables with nothing between them.
                if out.last().is_some_and(|b| b.as_table().is_some()) {
                    out.push(para_block(Paragraph::new()));
                }
                if let Some(t) = self.table(t, depth, (named, labels.cell_starts(t.id))) {
                    out.push(Arc::new(Block::Table(t)));
                }
            } else if let Some(item) = item {
                self.items.push(item);
                p.props.numbering = Some(NumRef { num: self.items.len() as u32, level: 0 });
            }
            if table.is_none() || !p.text.is_empty() {
                out.push(para_block(p));
            }
        }
        // A document, a cell and a note end with a paragraph.
        if out.last().is_none_or(|b| b.as_table().is_some()) {
            out.push(para_block(Paragraph::new()));
        }
        out
    }

    fn note_losses(&mut self, pp: &ParaProps) {
        if pp.drop_cap_lines > 1 && pp.drop_cap_chars > 0 {
            self.lost.add("drop cap");
        }
        if !pp.nested_styles.is_empty() {
            self.lost.add("nested style");
        }
        if !pp.grep_styles.is_empty() {
            self.lost.add("GREP style");
        }
    }

    /// The object or note that mark `c`, the `index`-th of its kind in `story`, stands for.
    fn object(&mut self, p: &mut Paragraph, story: &Story, (c, index): (char, usize), props: &props::CharProps, depth: usize) {
        if c == OBJECT_MARK {
            match story.objects.get(index).and_then(|o| self.picture(o)) {
                Some(picture) => push_object(p, picture, props),
                None => self.lost.add("anchored object"),
            }
            return;
        }
        let (notes, kind, part) = match c {
            FOOTNOTE_REF => (&story.notes, NoteKind::Footnote, PartKind::Footnote),
            _ => (&story.endnotes, NoteKind::Endnote, PartKind::Endnote),
        };
        let Some(text) = notes.get(index).map(|n| &n.text) else { return };
        let id = self.note(text, part, depth);
        let raised = props::CharProps { vert_align: Some(VertAlign::Superscript), ..props.clone() };
        push_object(p, InlineObject::NoteRef { kind, id, custom: String::new() }, &raised);
    }

    fn character(&mut self, p: &mut Paragraph, c: char, props: &props::CharProps) {
        match c {
            PAGE_NUMBER => push_object(p, field("PAGE"), props),
            // Word has no field for the page a story goes on to or came from.
            NEXT_PAGE_NUMBER | PREV_PAGE_NUMBER => {
                self.lost.add("jump page number");
                push_text(p, "#", props);
            }
            FORCED_LINE_BREAK => push_char(p, para::LINE_BREAK, props),
            PAGE_BREAK | ODD_PAGE_BREAK | EVEN_PAGE_BREAK => push_char(p, para::PAGE_BREAK, props),
            COLUMN_BREAK | FRAME_BREAK => self.lost.add("column or frame break"),
            RIGHT_INDENT_TAB | '\t' => push_char(p, '\t', props),
            SECTION_MARKER => self.lost.add("section marker"),
            INDENT_HERE => self.lost.add("indent to here character"),
            INDEX_MARK => self.lost.add("index marker"),
            ANCHOR_MARK => self.lost.add("text anchor"),
            NOTE_MARK => self.lost.add("editorial note"),
            c if designcraft_doc::vars::var_index(c).is_some() => self.lost.add("text variable"),
            c if designcraft_doc::is_story_marker(c) => {}
            // The model gives the object character a meaning of its own, and XML has no place for the controls.
            c if c.is_control() || matches!(c, para::OBJ | '\u{FFFE}' | '\u{FFFF}') => {}
            c => push_char(p, c, props),
        }
    }

    /// The links to web and mail addresses in the text, by their place in it.
    fn links(&mut self, from: Option<(StoryId, usize)>, len: usize) -> Vec<(Range<usize>, String)> {
        let Some((id, start)) = from else { return Vec::new() };
        let mut out = Vec::new();
        for link in &self.doc.hyperlinks {
            let HyperlinkSource::Text { story, start: a, end: b } = link.source else { continue };
            let range = a.saturating_sub(start)..b.saturating_sub(start).min(len);
            if story != id || range.is_empty() {
                continue;
            }
            let url = match &link.dest {
                HyperlinkDest::Url(url) => url.clone(),
                HyperlinkDest::Email(address) if address.starts_with("mailto:") => address.clone(),
                HyperlinkDest::Email(address) => format!("mailto:{address}"),
                HyperlinkDest::Page(_) | HyperlinkDest::Anchor(_) => {
                    self.lost.add("link inside the document");
                    continue;
                }
            };
            if designcraft_doc::is_safe_link_url(&url) {
                out.push((range, url));
            } else {
                self.lost.add("unsafe link");
            }
        }
        out
    }

    fn note(&mut self, text: &Story, kind: PartKind, depth: usize) -> u32 {
        let id = self.next_part;
        self.next_part += 1;
        let blocks = self.blocks(text, None, depth + 1, None);
        self.out.parts.insert(id, Part { kind, blocks, ..Default::default() });
        id
    }

    /// The picture an object in the line is, when it is one and its file can be had.
    fn picture(&mut self, object: &designcraft_doc::anchored::AnchoredObject) -> Option<InlineObject> {
        if matches!(object.position, AnchorPosition::Custom { .. }) || object.item.hidden || object.item.nonprinting {
            return None;
        }
        let asset = self.doc.assets.get(&object.item.graphic()?.asset)?;
        let bytes = asset.output_bytes().ok()?.bytes;
        let ext = match bytes.as_slice() {
            [0x89, b'P', b'N', b'G', ..] => "png",
            [0xFF, 0xD8, 0xFF, ..] => "jpeg",
            [b'G', b'I', b'F', b'8', ..] => "gif",
            _ => return None,
        };
        let (w, h) = object.size();
        let media = self.out.add_media(bytes.as_ref().clone(), ext);
        Some(InlineObject::Image {
            media,
            w: w as f32,
            h: h as f32,
            alt: object.item.alt_text.clone(),
            float: Default::default(),
            crop: [0.0; 4],
            fx: Default::default(),
            ole: None,
        })
    }

    /// `named`: the scope of the named lists, and their counts at each cell that goes on with one.
    fn table(&mut self, t: &designcraft_doc::Table, depth: usize, named: (usize, &[Option<Arc<ListCounters>>])) -> Option<WordTable> {
        if depth >= MAX_DEPTH {
            self.lost.add("nested table");
            return None;
        }
        let columns = t.ncols().min(craft_wordmodel::table::MAX_COLS);
        if t.ncols() > columns {
            self.lost.add("table wider than 63 columns");
        }
        let headers = t.header_rows();
        let mut out = WordTable { grid: t.columns.iter().take(columns).map(|c| c.width as f32).collect(), ..Default::default() };
        out.props.bidi_visual = t.options.direction == TextDirection::RightToLeft;
        for r in 0..t.nrows() {
            let mut row = Row::default();
            row.props.header = r < headers;
            let mut c = 0;
            while c < columns {
                let (or, oc) = t.owner(r, c);
                let Some(cell) = t.cell(or, oc) else { break };
                let span = (cell.col_span.max(1) as usize).min(columns - c);
                let mut word = Cell::default();
                word.props.span = span as u32;
                word.props.width = Some(t.columns[c..c + span].iter().map(|c| c.width as f32).sum());
                word.props.vmerge = match (cell.row_span > 1, or == r) {
                    (false, _) => VMerge::None,
                    (true, true) => VMerge::Restart,
                    (true, false) => VMerge::Continue,
                };
                word.props.shading = t.drawn_fill(or, oc).and_then(|(swatch, tint)| self.rgb(swatch, tint));
                word.blocks = if or == r {
                    let none = ListCounters::new();
                    let counters = named.1.get(or * t.ncols() + oc).and_then(Option::as_deref).unwrap_or(&none);
                    self.blocks(&cell.text, None, depth + 1, Some((named.0, counters)))
                } else {
                    vec![para_block(Paragraph::new())]
                };
                row.cells.push(word);
                c += span;
            }
            out.rows.push(row);
        }
        Some(out)
    }

    fn rgb(&self, swatch: &str, tint: f32) -> Option<props::Rgb> {
        let [r, g, b] = self.doc.resolve_color(swatch, tint)?.to_rgb().map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
        Some(props::Rgb(r, g, b))
    }

    // ---------- styles ----------

    /// Paragraph style `name` in the file, written with its resolved attributes: its id and character attributes.
    fn para_style(&mut self, name: &str) -> (String, props::CharProps) {
        if let Some(style) = self.styles.get(&(StyleKind::Paragraph, name.to_owned())) {
            return style.clone();
        }
        let (pp, cp) = self.doc.styles.resolve_para_style(name);
        let style = Style { para: para_props(&pp, &cp), chr: self.char_props(&cp), ..Default::default() };
        self.add_style(StyleKind::Paragraph, name, style)
    }

    /// The character style of a run, if it has one, as [`Self::para_style`] gives one.
    fn char_style(&mut self, f: &CharFormat) -> Option<(String, props::CharProps)> {
        if f.style == NO_CHAR_STYLE || f.style.is_empty() {
            return None;
        }
        if let Some(style) = self.styles.get(&(StyleKind::Character, f.style.clone())) {
            return Some(style.clone());
        }
        let plain = CharProps::default();
        let own = self.doc.styles.resolve_char(&plain, &CharFormat { style: f.style.clone(), ..Default::default() });
        let style = Style { chr: char_changes(self.char_props(&own), &self.char_props(&plain)), ..Default::default() };
        Some(self.add_style(StyleKind::Character, &f.style, style))
    }

    /// Adds `style` under `name`. The first one named like a built-in style takes its place; Word reads the names of
    /// those without case, and of all others with it.
    fn add_style(&mut self, kind: StyleKind, name: &str, style: Style) -> (String, props::CharProps) {
        let taken = |id: &str| self.styles.iter().any(|((k, _), (used, _))| *k == kind && used == id);
        let sheet = Arc::make_mut(&mut self.out.styles);
        let at = sheet.styles.iter().position(|s| s.kind == kind && s.builtin && s.name.eq_ignore_ascii_case(name) && !taken(&s.id));
        let id = at.map_or_else(
            || {
                // Free of every id there is: built-in ids are names without spaces.
                let mut n = sheet.styles.len();
                while sheet.styles.iter().any(|s| s.id.eq_ignore_ascii_case(&format!("Style{n}"))) {
                    n += 1;
                }
                format!("Style{n}")
            },
            |at| sheet.styles[at].id.clone(),
        );
        let written = (id.clone(), style.chr.clone());
        let style = Style { id, name: name.to_owned(), kind, quick: true, ..style };
        match at {
            Some(at) => sheet.styles[at] = Style { default: sheet.styles[at].default, builtin: true, ..style },
            None => sheet.styles.push(style),
        }
        self.styles.insert((kind, name.to_owned()), written.clone());
        written
    }

    /// `cp` as Word's properties, all of them.
    fn char_props(&self, cp: &CharProps) -> props::CharProps {
        let (bold, italic) = weight(cp);
        // Black is the reader's own text colour, as in a document typed there.
        let black = cp.fill == "[Black]" && cp.fill_tint >= 1.0;
        props::CharProps {
            font: Some(cp.font_family.clone()),
            bold: Some(bold),
            italic: Some(italic),
            size: Some(cp.size as f32),
            underline: Some(if cp.underline { Underline::Single } else { Underline::None }),
            strike: Some(cp.strikethrough),
            color: if black { Some(TextColor::Auto) } else { self.rgb(&cp.fill, cp.fill_tint).map(TextColor::Rgb) },
            caps: Some(cp.capitalization == Capitalization::AllCaps),
            small_caps: Some(matches!(cp.capitalization, Capitalization::SmallCaps | Capitalization::OpenTypeAllSmallCaps)),
            vert_align: Some(match cp.position {
                Position::Superscript | Position::OtSuperscript => VertAlign::Superscript,
                Position::Subscript | Position::OtSubscript => VertAlign::Subscript,
                _ => VertAlign::Baseline,
            }),
            lang: designcraft_doc::language_tag(&cp.language).map(str::to_owned),
            ..Default::default()
        }
    }
}

/// What a run gets from its paragraph style and its character style; `None` where that can't be relied on. Bold,
/// italic, capitals and strikethrough are toggles in Word: set in both styles, they cancel out (ECMA-376 Part 1, 17.7.3).
fn both_styles(para: &props::CharProps, character: &props::CharProps) -> props::CharProps {
    let toggle = |para: Option<bool>, character: Option<bool>| match (para, character) {
        (Some(true), Some(_)) => None,
        (para, character) => character.or(para),
    };
    props::CharProps {
        font: character.font.clone().or_else(|| para.font.clone()),
        bold: toggle(para.bold, character.bold),
        italic: toggle(para.italic, character.italic),
        size: character.size.or(para.size),
        underline: character.underline.or(para.underline),
        strike: toggle(para.strike, character.strike),
        color: character.color.or(para.color),
        caps: toggle(para.caps, character.caps),
        small_caps: toggle(para.small_caps, character.small_caps),
        vert_align: character.vert_align.or(para.vert_align),
        lang: character.lang.clone().or_else(|| para.lang.clone()),
        ..Default::default()
    }
}

fn drop_same<T: PartialEq>(own: &mut Option<T>, base: &Option<T>) {
    if own == base {
        *own = None;
    }
}

/// What of `own` a run or style has to say itself when it gets `base` from its styles.
fn char_changes(mut own: props::CharProps, base: &props::CharProps) -> props::CharProps {
    // One font style, here and when the file is placed again.
    if (own.bold, own.italic) == (base.bold, base.italic) {
        (own.bold, own.italic) = (None, None);
    }
    drop_same(&mut own.font, &base.font);
    drop_same(&mut own.size, &base.size);
    drop_same(&mut own.underline, &base.underline);
    drop_same(&mut own.strike, &base.strike);
    drop_same(&mut own.color, &base.color);
    drop_same(&mut own.caps, &base.caps);
    drop_same(&mut own.small_caps, &base.small_caps);
    drop_same(&mut own.vert_align, &base.vert_align);
    drop_same(&mut own.lang, &base.lang);
    own
}

/// How many objects and notes the text has had: they are listed in the order of their marks.
#[derive(Default)]
struct Marks {
    objects: usize,
    notes: usize,
    endnotes: usize,
}

impl Marks {
    /// The place in its list of what mark `c` stands for.
    fn index(&mut self, c: char) -> usize {
        let count = match c {
            OBJECT_MARK => &mut self.objects,
            FOOTNOTE_REF => &mut self.notes,
            ENDNOTE_REF => &mut self.endnotes,
            _ => return 0,
        };
        *count += 1;
        *count - 1
    }
}

fn push_text(p: &mut Paragraph, text: &str, props: &props::CharProps) {
    if text.is_empty() {
        return;
    }
    p.text.push_str(text);
    match p.runs.last_mut().filter(|run| run.props == *props) {
        Some(run) => run.len += text.len(),
        None => p.runs.push(Run { len: text.len(), props: props.clone() }),
    }
}

fn push_char(p: &mut Paragraph, c: char, props: &props::CharProps) {
    push_text(p, c.encode_utf8(&mut [0; 4]), props);
}

fn push_object(p: &mut Paragraph, object: InlineObject, props: &props::CharProps) {
    push_char(p, para::OBJ, props);
    p.objects.push(object);
}

/// A field Word fills in; `#` stands for its result until then, as Text Only writes it.
fn field(instr: &str) -> InlineObject {
    InlineObject::Field { instr: instr.into(), result: "#".into(), locked: false, dirty: true, code: false, form: String::new() }
}

/// Whether the font style reads as bold and as italic.
fn weight(cp: &CharProps) -> (bool, bool) {
    let style = cp.font_style.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| style.contains(w));
    (has(&["bold", "black", "heavy"]), has(&["italic", "oblique"]))
}

fn spacing(pp: &ParaProps, cp: &CharProps) -> LineSpacing {
    match cp.leading {
        Leading::Points(p) => LineSpacing::Exactly(p as f32),
        // Word's single spacing is about our automatic leading of 120%.
        Leading::Auto => LineSpacing::Multiple((pp.auto_leading / 1.2) as f32),
    }
}

/// Whether the lines of a paragraph run from right to left, as composition decides it.
fn right_to_left(pp: &ParaProps) -> bool {
    pp.is_world_ready() && pp.direction == TextDirection::RightToLeft
}

/// `pp` as Word's properties, all of them. In a right-to-left paragraph Word's left is the side where lines start, for
/// the alignment and the indents (`w:bidi`, ECMA-376 Part 1, 17.3.1.6); here left is left.
fn para_props(pp: &ParaProps, cp: &CharProps) -> props::ParaProps {
    let bidi = right_to_left(pp);
    let (start, end) = if bidi { (pp.right_indent, pp.left_indent) } else { (pp.left_indent, pp.right_indent) };
    let stop = |t: &designcraft_doc::TabStop| props::TabStop {
        pos: t.position as f32,
        align: match t.align {
            TabAlign::Left => props::TabAlign::Left,
            TabAlign::Center => props::TabAlign::Center,
            TabAlign::Right => props::TabAlign::Right,
            TabAlign::Char => props::TabAlign::Decimal,
        },
        leader: match t.leader.trim().chars().next() {
            Some('.' | '…') => props::TabLeader::Dot,
            Some('-' | '–' | '—') => props::TabLeader::Hyphen,
            Some('_') => props::TabLeader::Underscore,
            Some('·') => props::TabLeader::MiddleDot,
            _ => props::TabLeader::None,
        },
    };
    props::ParaProps {
        align: Some(match pp.align {
            Align::Center => props::Align::Center,
            a if a.is_justified() => props::Align::Justify,
            a if (a == Align::Right) != bidi => props::Align::Right,
            _ => props::Align::Left,
        }),
        indent_left: Some(start as f32),
        indent_right: Some(end as f32),
        indent_first: Some(pp.first_line_indent as f32),
        space_before: Some(pp.space_before as f32),
        space_after: Some(pp.space_after as f32),
        line_spacing: Some(spacing(pp, cp)),
        keep_next: Some(pp.keep_with_next > 0),
        tabs: Some(pp.tabs.iter().filter(|t| t.position.is_finite()).map(stop).collect()),
        bidi: Some(bidi),
        ..Default::default()
    }
}

/// What of `own` a paragraph has to say itself when it gets `base` from its style.
fn para_changes(mut own: props::ParaProps, base: &props::ParaProps) -> props::ParaProps {
    drop_same(&mut own.align, &base.align);
    drop_same(&mut own.indent_left, &base.indent_left);
    drop_same(&mut own.indent_right, &base.indent_right);
    drop_same(&mut own.indent_first, &base.indent_first);
    drop_same(&mut own.space_before, &base.space_before);
    drop_same(&mut own.space_after, &base.space_after);
    drop_same(&mut own.line_spacing, &base.line_spacing);
    drop_same(&mut own.keep_next, &base.keep_next);
    drop_same(&mut own.tabs, &base.tabs);
    drop_same(&mut own.bidi, &base.bidi);
    // A paragraph's stops are added to its style's: one it doesn't have is cleared.
    if let Some(tabs) = &mut own.tabs {
        let gone = |stop: &&props::TabStop| !tabs.iter().any(|t| t.pos == stop.pos);
        let cleared: Vec<_> = base.tabs.iter().flatten().filter(gone).map(|t| props::TabStop { align: props::TabAlign::Clear, ..*t }).collect();
        tabs.extend(cleared);
    }
    own
}

#[cfg(test)]
mod tests {
    use designcraft_doc::build::NewDocument;
    use designcraft_doc::{CharAttrs, CharacterStyle, ListType, ParaAttrs, ParaFormat, ParagraphStyle, Table};

    use super::*;

    fn document() -> Document {
        let mut doc = Document::new(&NewDocument::default());
        for (name, size) in [("Title", 30.0), ("Body", 10.0)] {
            doc.styles_mut().paragraph.push(ParagraphStyle {
                name: name.into(),
                based_on: None,
                next_style: None,
                para: ParaAttrs { space_after: Some(6.0), ..Default::default() },
                chars: CharAttrs { size: Some(size), ..Default::default() },
                shortcut: String::new(),
            });
        }
        doc
    }

    fn back(doc: &Document, story: &Story) -> (crate::Imported, Vec<String>) {
        let (bytes, warnings) = docx(doc, story, Some((story.id, 0))).unwrap();
        (crate::import("story.docx", &bytes).unwrap(), warnings)
    }

    /// Text, paragraph styles and bold come back; a run that looks like its style carries nothing of its own.
    #[test]
    fn a_story_comes_back_with_its_styles_and_formatting() {
        let doc = document();
        let mut st = Story::with_text(StoryId(1), "Heading\nSome bold text\u{2028}and more\n\u{5DE}\u{5D9}\u{5DC}\u{5D4}", ParaFormat::default());
        st.format_paras(0..1, |p| p.style = "Title".into());
        st.format_paras(9..st.len(), |p| p.style = "Body".into());
        let b = st.text.find("bold").unwrap();
        st.format_chars(b..b + 4, |f| f.over = CharAttrs { font_style: Some("Bold".into()), ..Default::default() });
        let (got, warnings) = back(&doc, &st);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(got.story.text, st.text);
        let styles: Vec<&str> = got.story.paras.iter().map(|p| p.style.as_str()).collect();
        assert_eq!(styles, ["Title", "Body", "Body"]);
        let bold: Vec<&str> =
            got.story.runs().filter(|(_, f)| f.over.font_style.as_deref() == Some("Bold")).map(|(r, _)| &got.story.text[r]).collect();
        assert_eq!(bold, ["bold"]);
        assert!(got.story.runs().filter(|(r, _)| r.start != b).all(|(_, f)| f.over == CharAttrs::default()));
    }

    /// Each list paragraph shows in the file the number it has on the page: across levels, a restart, another list
    /// between and an empty paragraph, which has no number.
    #[test]
    fn list_numbers_are_the_pages() {
        let doc = document();
        let items: &[(&str, u32, Option<u32>)] = &[
            ("a", 1, None),
            ("b", 2, None),
            ("c", 2, None),
            ("d", 1, None),
            ("e", 2, None),
            ("", 1, None),
            ("f", 1, Some(7)),
            ("g", 1, None),
            ("h", 3, None),
        ];
        let text: Vec<&str> = items.iter().map(|i| i.0).collect();
        let mut st = Story::with_text(StoryId(1), &text.join("\n"), ParaFormat::default());
        let ranges = st.para_ranges();
        for (r, (_, level, start)) in ranges.iter().zip(items) {
            st.format_paras(r.start..r.start, |p| {
                p.para = ParaAttrs {
                    list_type: Some(ListType::Numbers),
                    list_level: Some(*level),
                    number_expression: Some(if *level == 2 { "^1.^#^t" } else { "^#.^t" }.into()),
                    start_at: start.map(Some),
                    ..Default::default()
                };
            });
        }
        let ours = crate::export::plain_text(&doc, &st);
        assert!(ours.contains("1.2.\tc") || ours.contains("1.2\tc"), "{ours:?}");
        let (got, _) = back(&doc, &st);
        let mut target = document();
        // Styles the file brought don't number, so the target document needs none of them.
        target.styles_mut().paragraph.retain(|s| s.name != "Title");
        let theirs = crate::export::plain_text(&target, &got.story);
        let lines = |t: &str| t.split("\r\n").filter(|l| !l.is_empty()).map(str::to_owned).collect::<Vec<_>>();
        assert_eq!(lines(&theirs), lines(&ours));
    }

    /// The file as Word reads it, not as our importer does.
    fn word(doc: &Document, story: &Story) -> craft_wordmodel::Document {
        craft_docx::read(&docx(doc, story, None).unwrap().0).unwrap()
    }

    /// Two styles of a document stay two in the file, also when only case tells them apart or both are named like a
    /// built-in one.
    #[test]
    fn styles_that_differ_in_case_stay_apart() {
        let mut doc = document();
        let names = ["Body", "BODY", "Heading 1", "heading 1"];
        for (name, size) in names.into_iter().zip([10.0, 44.0, 20.0, 30.0]).skip(1) {
            let other = ParagraphStyle { name: name.into(), ..doc.styles.para("Body").unwrap().clone() };
            doc.styles_mut().paragraph.push(ParagraphStyle { chars: CharAttrs { size: Some(size), ..Default::default() }, ..other });
        }
        let mut st = Story::with_text(StoryId(1), "a\nb\nc\nd", ParaFormat::default());
        for (r, name) in st.para_ranges().into_iter().zip(names) {
            st.format_paras(r.start..r.start, |p| p.style = name.into());
        }
        let word = word(&doc, &st);
        let sizes: Vec<_> = (0..4)
            .map(|i| {
                let id = word.body[i].as_para().unwrap().props.style.clone().unwrap();
                word.styles.styles.iter().find(|s| s.id == id).and_then(|s| s.chr.size)
            })
            .collect();
        assert_eq!(sizes, [Some(10.0), Some(44.0), Some(20.0), Some(30.0)]);
    }

    /// Where both styles of a run set a toggle the run says the value itself, and so does a run that goes back to what
    /// its paragraph style says against its character style. One that looks like its styles says nothing.
    #[test]
    fn a_run_says_what_its_two_styles_do_not_settle() {
        let mut doc = document();
        let bold = || CharAttrs { font_style: Some("Bold".into()), ..Default::default() };
        let strong = CharacterStyle { name: "Strong".into(), based_on: None, chars: bold(), shortcut: String::new() };
        doc.styles_mut().character.push(strong);
        doc.styles_mut().paragraph.iter_mut().find(|s| s.name == "Title").unwrap().chars = bold();
        let mut st = Story::with_text(StoryId(1), "both\nplain undone", ParaFormat::default());
        st.format_paras(0..1, |p| p.style = "Title".into());
        st.format_paras(5..6, |p| p.style = "Body".into());
        st.format_chars(0..st.len(), |f| f.style = "Strong".into());
        st.format_chars(11..st.len(), |f| f.over = CharAttrs { font_style: Some("Regular".into()), ..Default::default() });
        let word = word(&doc, &st);
        let bold = |p: usize, run: usize| word.body[p].as_para().unwrap().runs[run].props.bold;
        assert_eq!([bold(0, 0), bold(1, 0), bold(1, 1)], [Some(true), None, Some(false)]);
    }

    /// Word measures a right-to-left paragraph from its right edge. One that differs from its style in the direction
    /// alone says the sides that changes, and a table keeps its first column on the right.
    #[test]
    fn right_to_left_text_keeps_its_sides() {
        let mut doc = document();
        let sides = ParaAttrs { align: Some(Align::Right), left_indent: Some(6.0), right_indent: Some(24.0), ..Default::default() };
        doc.styles_mut().paragraph.iter_mut().find(|s| s.name == "Body").unwrap().para = sides;
        let mut st = Story::with_text(StoryId(1), "\u{5E9}\u{5DC}\u{5D5}\u{5DD}", ParaFormat::default());
        st.format_paras(0..1, |p| {
            p.style = "Body".into();
            p.para.direction = Some(TextDirection::RightToLeft);
        });
        let mut t = Table::new(1, 1, 2, 0, 0, 200.0);
        t.options.direction = TextDirection::RightToLeft;
        st.insert_table(st.len(), t);
        let word = word(&doc, &st);
        let p = &word.body[0].as_para().unwrap().props;
        assert_eq!((p.bidi, p.align), (Some(true), Some(props::Align::Left)));
        assert_eq!((p.indent_left, p.indent_right), (Some(24.0), Some(6.0)));
        assert!(word.body.iter().find_map(|b| b.as_table()).unwrap().props.bidi_visual);
    }

    /// Merged cells keep their place, and a table that ends the story still has its text.
    #[test]
    fn tables_keep_their_cells() {
        let doc = document();
        let mut t = Table::new(1, 1, 3, 1, 0, 300.0);
        for (r, c, text) in [(0, 0, "wide"), (0, 2, "tall"), (1, 0, "x"), (1, 1, "y")] {
            t.cell_mut(r, c).unwrap().text.insert(0, text);
        }
        t.cell_mut(0, 0).unwrap().col_span = 2;
        t.cell_mut(0, 2).unwrap().row_span = 2;
        let mut st = Story::with_text(StoryId(1), "before\n", ParaFormat::default());
        st.insert_table(st.len(), t);
        let (got, _) = back(&doc, &st);
        let table = got.story.tables.values().next().expect("a table");
        let cell = |r, c| table.cell(r, c).unwrap();
        assert_eq!((table.nrows(), table.ncols()), (2, 3));
        assert_eq!((cell(0, 0).text.text.as_str(), cell(0, 0).col_span), ("wide", 2));
        assert_eq!((cell(0, 2).text.text.as_str(), cell(0, 2).row_span), ("tall", 2));
        assert_eq!((cell(1, 0).text.text.as_str(), cell(1, 1).text.text.as_str()), ("x", "y"));
    }

    /// Footnotes come back at their place; what the file can't hold is counted, once per kind.
    #[test]
    fn notes_are_kept_and_losses_are_counted() {
        let doc = document();
        let mut st = Story::with_text(StoryId(1), "one two", ParaFormat::default());
        st.insert_note(3, "a note", ParaFormat::default()).unwrap();
        for _ in 0..2 {
            st.insert(0, &OBJECT_MARK.to_string());
        }
        st.objects = vec![Arc::default(), Arc::default()];
        st.insert(st.len(), &format!("{SECTION_MARKER}{SECTION_MARKER}{INDENT_HERE}"));
        let (got, warnings) = back(&doc, &st);
        assert_eq!(got.story.notes.first().map(|n| n.text.text.as_str()), Some("a note"));
        assert_eq!(warnings, ["2 anchored objects not exported", "1 indent to here character not exported", "2 section markers not exported"]);
    }

    /// Control characters, the model's own object character and a very long paragraph still give a file that opens.
    #[test]
    fn hostile_text_gives_a_readable_file() {
        let doc = document();
        let long = "word ".repeat(400_000);
        let st = Story::with_text(StoryId(1), &format!("a\u{0}b\u{1F}c\u{FFFC}d\u{FFFE}\u{B}\n{long}"), ParaFormat::default());
        let (got, _) = back(&doc, &st);
        assert!(got.story.text.starts_with("abcd\n") && got.story.text.len() > long.len());
    }
}
