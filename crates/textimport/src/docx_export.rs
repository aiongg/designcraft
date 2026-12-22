//! Story → word-processor file (.docx), through craft-docx's document model.
//!
//! Styles become named styles with their resolved attributes, and a paragraph or run carries only what differs from its
//! style, so the file imports back with the same styles and overrides. Lists become Word numbering that counts to the
//! numbers the page shows. What a word-processor document has no place for (custom-positioned objects, drop caps, nested
//! and GREP styles, change tracking) is left out or kept as plain text, with one warning per kind.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::sync::Arc;

use craft_wordmodel::numbering::{AbstractNum, Level, LevelSuffix, Num};
use craft_wordmodel::para::{self, InlineObject, NoteKind, Paragraph, Run};
use craft_wordmodel::props::{self, LineSpacing, NumRef, TextColor, Underline, VMerge, VertAlign};
use craft_wordmodel::section::NumFormat;
use craft_wordmodel::styles::{Style, StyleKind};
use craft_wordmodel::{Block, Blocks, Cell, Part, PartKind, Row, Table as WordTable, para_block};
use designcraft_doc::anchored::{AnchorPosition, OBJECT_MARK};
use designcraft_doc::endnotes::ENDNOTE_REF;
use designcraft_doc::generated::{MAX_GENERATED_BYTES, StoryXrefs, XrefTargets};
use designcraft_doc::notes::FOOTNOTE_REF;
use designcraft_doc::numbering::NumberStarts;
use designcraft_doc::story::{
    COLUMN_BREAK, EVEN_PAGE_BREAK, FORCED_LINE_BREAK, FRAME_BREAK, NEXT_PAGE_NUMBER, NO_CHAR_STYLE, ODD_PAGE_BREAK, PAGE_BREAK, PAGE_NUMBER,
    PREV_PAGE_NUMBER, RIGHT_INDENT_TAB, TABLE_ANCHOR,
};
use designcraft_doc::{
    Align, Capitalization, ChangeMark, CharFormat, CharProps, Document, HyperlinkDest, HyperlinkSource, Leading, ListCounter, ListType, NumberStyle,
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
        lists: HashMap::new(),
        targets: XrefTargets::new(doc),
        starts: std::cell::OnceCell::new(),
        left: MAX_GENERATED_BYTES,
        lost: Lost::default(),
        next_part: 1,
    };
    let body = w.blocks(story, from, 0);
    w.out.body = body;
    let bytes = craft_docx::write(&w.out).map_err(|e| e.to_string())?;
    Ok((bytes, w.lost.warnings()))
}

struct Writer<'a> {
    doc: &'a Document,
    out: craft_wordmodel::Document,
    /// Style ids in the file, by kind and name.
    styles: HashMap<(StyleKind, String), String>,
    /// The numbering of each list, by the name it counts under.
    lists: HashMap<String, List>,
    targets: XrefTargets<'a>,
    starts: std::cell::OnceCell<NumberStarts>,
    /// Generated text (cross-references) still allowed.
    left: usize,
    lost: Lost,
    next_part: u32,
}

/// One list's counting, as the page does it and as Word will.
#[derive(Default)]
struct List {
    counter: ListCounter,
    /// The numbers the page shows, by level.
    shown: [Option<u32>; 9],
    /// The definition and instance in use, and what Word has counted in it.
    current: Option<(u32, u32)>,
    word: [Option<u32>; 9],
}

impl Writer<'_> {
    fn blocks(&mut self, story: &Story, from: Option<(StoryId, usize)>, depth: usize) -> Blocks {
        let mut out: Blocks = Vec::new();
        let links = self.links(from, story.text.len());
        let xrefs = StoryXrefs::new(story);
        let mut marks = Marks::default();
        let runs: Vec<_> = story.runs().collect();
        for (i, r) in story.para_ranges().into_iter().enumerate() {
            let format = story.paras.get(i).cloned().unwrap_or_default();
            let (pp, base) = self.doc.styles.resolve_para(&format);
            let (style_pp, style_cp) = self.doc.styles.resolve_para_style(&format.style);
            let mut p = Paragraph::new();
            p.props = para_props(&pp, &base, Some((&style_pp, &style_cp)));
            p.props.style = Some(self.para_style(&format.style));
            p.mark = self.char_props(&base, Some(&style_cp));
            self.note_losses(&pp);
            let mut table = None;
            let first = runs.partition_point(|(rr, _)| rr.end <= r.start);
            for (rr, f) in runs.iter().skip(first).take_while(|(rr, _)| rr.start < r.end) {
                let cp = self.doc.styles.resolve_char(&base, f);
                let hidden = self.doc.conditions_hide(&cp.conditions) || cp.change == ChangeMark::Deleted;
                if cp.change != ChangeMark::None {
                    self.lost.add("tracked change");
                }
                let mut run = self.char_props(&cp, Some(&style_cp));
                run.style = self.char_style(f);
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
            // An empty paragraph has no number on the page either.
            if !p.text.is_empty() && table.is_none() {
                p.props.numbering = self.numbering(&pp);
            }
            let table = table.and_then(|id| story.tables.get(&id));
            if let Some(t) = table {
                // Word joins two tables with nothing between them.
                if out.last().is_some_and(|b| b.as_table().is_some()) {
                    out.push(para_block(Paragraph::new()));
                }
                if let Some(t) = self.table(t, depth) {
                    out.push(Arc::new(Block::Table(t)));
                }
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
            NEXT_PAGE_NUMBER | PREV_PAGE_NUMBER => push_text(p, "#", props),
            FORCED_LINE_BREAK => push_char(p, para::LINE_BREAK, props),
            PAGE_BREAK | ODD_PAGE_BREAK | EVEN_PAGE_BREAK => push_char(p, para::PAGE_BREAK, props),
            COLUMN_BREAK | FRAME_BREAK => self.lost.add("column or frame break"),
            RIGHT_INDENT_TAB | '\t' => push_char(p, '\t', props),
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
        // Notes count their lists on their own.
        let lists = std::mem::take(&mut self.lists);
        let blocks = self.blocks(text, None, depth + 1);
        self.lists = lists;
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

    fn table(&mut self, t: &designcraft_doc::Table, depth: usize) -> Option<WordTable> {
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
                word.blocks = if or == r { self.blocks(&cell.text, None, depth + 1) } else { vec![para_block(Paragraph::new())] };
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

    /// The id of paragraph style `name` in the file, written with its resolved attributes.
    fn para_style(&mut self, name: &str) -> String {
        if let Some(id) = self.styles.get(&(StyleKind::Paragraph, name.to_owned())) {
            return id.clone();
        }
        let (pp, cp) = self.doc.styles.resolve_para_style(name);
        let style = Style { para: para_props(&pp, &cp, None), chr: self.char_props(&cp, None), ..Default::default() };
        self.add_style(StyleKind::Paragraph, name, style)
    }

    /// The id of the character style of a run, if it has one.
    fn char_style(&mut self, f: &CharFormat) -> Option<String> {
        if f.style == NO_CHAR_STYLE || f.style.is_empty() {
            return None;
        }
        if let Some(id) = self.styles.get(&(StyleKind::Character, f.style.clone())) {
            return Some(id.clone());
        }
        let plain = CharProps::default();
        let own = self.doc.styles.resolve_char(&plain, &CharFormat { style: f.style.clone(), ..Default::default() });
        let style = Style { chr: self.char_props(&own, Some(&plain)), ..Default::default() };
        Some(self.add_style(StyleKind::Character, &f.style, style))
    }

    /// Adds `style` under `name`, in place of a built-in style of that name.
    fn add_style(&mut self, kind: StyleKind, name: &str, style: Style) -> String {
        let sheet = Arc::make_mut(&mut self.out.styles);
        let at = sheet.styles.iter().position(|s| s.kind == kind && s.name.eq_ignore_ascii_case(name));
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
        let style = Style { id: id.clone(), name: name.to_owned(), kind, quick: true, ..style };
        match at {
            Some(at) => sheet.styles[at] = Style { default: sheet.styles[at].default, builtin: sheet.styles[at].builtin, ..style },
            None => sheet.styles.push(style),
        }
        self.styles.insert((kind, name.to_owned()), id.clone());
        id
    }

    /// `cp` as Word's properties: all of them, or what differs from `than`.
    fn char_props(&self, cp: &CharProps, than: Option<&CharProps>) -> props::CharProps {
        let other = |same: fn(&CharProps, &CharProps) -> bool| than.is_none_or(|t| !same(cp, t));
        let mut out = props::CharProps::default();
        if other(|a, b| a.font_family == b.font_family) {
            out.font = Some(cp.font_family.clone());
        }
        if other(|a, b| weight(a) == weight(b)) {
            let (bold, italic) = weight(cp);
            (out.bold, out.italic) = (Some(bold), Some(italic));
        }
        if other(|a, b| a.size == b.size) {
            out.size = Some(cp.size as f32);
        }
        if other(|a, b| a.underline == b.underline) {
            out.underline = Some(if cp.underline { Underline::Single } else { Underline::None });
        }
        if other(|a, b| a.strikethrough == b.strikethrough) {
            out.strike = Some(cp.strikethrough);
        }
        if other(|a, b| a.fill == b.fill && a.fill_tint == b.fill_tint) {
            // Black is the reader's own text colour, as in a document typed there.
            let black = cp.fill == "[Black]" && cp.fill_tint >= 1.0;
            out.color = if black { Some(TextColor::Auto) } else { self.rgb(&cp.fill, cp.fill_tint).map(TextColor::Rgb) };
        }
        if other(|a, b| a.capitalization == b.capitalization) {
            out.caps = Some(cp.capitalization == Capitalization::AllCaps);
            out.small_caps = Some(matches!(cp.capitalization, Capitalization::SmallCaps | Capitalization::OpenTypeAllSmallCaps));
        }
        if other(|a, b| a.position == b.position) {
            out.vert_align = Some(match cp.position {
                Position::Superscript | Position::OtSuperscript => VertAlign::Superscript,
                Position::Subscript | Position::OtSubscript => VertAlign::Subscript,
                _ => VertAlign::Baseline,
            });
        }
        if other(|a, b| a.language == b.language) {
            out.lang = designcraft_doc::language_tag(&cp.language).map(str::to_owned);
        }
        out
    }

    // ---------- lists ----------

    /// The numbering of a paragraph with text: an instance that shows the number the page does.
    fn numbering(&mut self, pp: &ParaProps) -> Option<NumRef> {
        if pp.list_type == ListType::None {
            return None;
        }
        let level = (pp.list_level.clamp(1, 9) - 1) as usize;
        let def = list_level(pp, level);
        // Bullets and numbers never share a definition.
        let name = format!("{:?} {}", pp.list_type, pp.list_name);
        let numbering = Arc::make_mut(&mut self.out.numbering);
        let list = self.lists.entry(name).or_default();
        let shown = (pp.list_type == ListType::Numbers).then(|| list.counter.advance(pp));

        let counted = list.word[level].map_or(1, |n| n.saturating_add(1));
        let fits = list.current.is_some_and(|(abs, _)| {
            let known = numbering.abstracts.iter().find(|a| a.id == abs).and_then(|a| a.levels.get(level));
            known.is_some_and(|l| *l == def || l.text.is_empty())
        });
        if !fits {
            let id = numbering.abstracts.iter().map(|a| a.id).max().unwrap_or(0) + 1;
            // An empty text marks a level no paragraph has used yet.
            let unused = Level { text: String::new(), format: NumFormat::None, ..Default::default() };
            let mut levels = vec![unused; 9];
            // Levels above keep how they number, which this one's text can refer to.
            if let Some(old) = list.current.and_then(|(abs, _)| numbering.abstracts.iter().find(|a| a.id == abs)) {
                levels[..level].clone_from_slice(&old.levels[..level]);
            }
            numbering.abstracts.push(AbstractNum { id, levels, ..Default::default() });
            list.current = Some((id, 0));
        }
        let (abs, mut num) = list.current?;
        if let Some(l) = numbering.abstracts.iter_mut().find(|a| a.id == abs).and_then(|a| a.levels.get_mut(level)) {
            *l = def;
        }
        if num == 0 || shown.is_some_and(|n| n != counted) {
            num = numbering.nums.iter().map(|n| n.id).max().unwrap_or(0) + 1;
            // Its levels start where the page's numbers are.
            let above = (0..level).filter_map(|k| Some((k as u8, list.shown[k]?)));
            let start_overrides = above.chain(shown.map(|n| (level as u8, n))).collect();
            numbering.nums.push(Num { id: num, abstract_id: abs, start_overrides, ..Default::default() });
            list.current = Some((abs, num));
            list.word = [None; 9];
            list.word[..level].copy_from_slice(&list.shown[..level]);
        }
        list.word[level] = Some(shown.unwrap_or(1));
        list.shown[level] = shown;
        // A new item starts the levels below it again, as `Level::restart` has Word do.
        for below in level + 1..9 {
            list.word[below] = None;
            list.shown[below] = None;
        }
        Some(NumRef { num, level: level as u8 })
    }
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

/// `pp` as Word's properties: all of them, or what differs from the paragraph style's.
fn para_props(pp: &ParaProps, cp: &CharProps, than: Option<(&ParaProps, &CharProps)>) -> props::ParaProps {
    let other = |same: fn(&ParaProps, &ParaProps) -> bool| than.is_none_or(|(t, _)| !same(pp, t));
    let mut out = props::ParaProps::default();
    if other(|a, b| a.align == b.align) {
        out.align = Some(match pp.align {
            Align::Center => props::Align::Center,
            Align::Right => props::Align::Right,
            a if a.is_justified() => props::Align::Justify,
            _ => props::Align::Left,
        });
    }
    if other(|a, b| a.left_indent == b.left_indent) {
        out.indent_left = Some(pp.left_indent as f32);
    }
    if other(|a, b| a.right_indent == b.right_indent) {
        out.indent_right = Some(pp.right_indent as f32);
    }
    if other(|a, b| a.first_line_indent == b.first_line_indent) {
        out.indent_first = Some(pp.first_line_indent as f32);
    }
    if other(|a, b| a.space_before == b.space_before) {
        out.space_before = Some(pp.space_before as f32);
    }
    if other(|a, b| a.space_after == b.space_after) {
        out.space_after = Some(pp.space_after as f32);
    }
    let lines = spacing(pp, cp);
    if than.is_none_or(|(tp, tc)| spacing(tp, tc) != lines) {
        out.line_spacing = Some(lines);
    }
    if other(|a, b| a.keep_with_next == b.keep_with_next) {
        out.keep_next = Some(pp.keep_with_next > 0);
    }
    if other(|a, b| a.tabs == b.tabs) && !pp.tabs.is_empty() {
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
        out.tabs = Some(pp.tabs.iter().filter(|t| t.position.is_finite()).map(stop).collect());
    }
    if other(|a, b| a.direction == b.direction) && (than.is_some() || pp.direction == TextDirection::RightToLeft) {
        out.bidi = Some(pp.direction == TextDirection::RightToLeft);
    }
    out
}

/// The Word level that labels a paragraph of `pp` at `level` (from 0).
fn list_level(pp: &ParaProps, level: usize) -> Level {
    let base = Level { indent: pp.left_indent as f32, hanging: -pp.first_line_indent as f32, ..Default::default() };
    if pp.list_type == ListType::Bullets {
        let suffix = match pp.list_separator.as_str() {
            "" => LevelSuffix::Nothing,
            " " => LevelSuffix::Space,
            _ => LevelSuffix::Tab,
        };
        return Level { format: NumFormat::Bullet, text: pp.bullet_char.clone(), suffix, ..base };
    }
    let mut expression = pp.number_expression.as_str();
    let mut suffix = LevelSuffix::Nothing;
    if let Some(rest) = expression.strip_suffix("^t").or(expression.strip_suffix('\t')) {
        (expression, suffix) = (rest, LevelSuffix::Tab);
    } else if let Some(rest) = expression.strip_suffix(' ') {
        (expression, suffix) = (rest, LevelSuffix::Space);
    }
    let mut text = String::new();
    let mut chars = expression.chars();
    while let Some(c) = chars.next() {
        match (c, if c == '^' { chars.next() } else { None }) {
            ('^', Some('#')) => text.push_str(&format!("%{}", level + 1)),
            ('^', Some(d @ '1'..='9')) => text.push_str(&format!("%{d}")),
            ('^', Some('^')) => text.push('^'),
            ('^', Some('t')) => text.push(' '),
            ('^', _) => {}
            (c, _) => text.push(c),
        }
    }
    let format = match pp.number_style {
        NumberStyle::UpperRoman => NumFormat::UpperRoman,
        NumberStyle::LowerRoman => NumFormat::LowerRoman,
        NumberStyle::UpperLetters => NumFormat::UpperLetter,
        NumberStyle::LowerLetters => NumFormat::LowerLetter,
        NumberStyle::ArabicLeadingZero => NumFormat::DecimalZero,
        NumberStyle::Symbols => NumFormat::Chicago,
        _ => NumFormat::Decimal,
    };
    Level { format, text, suffix, restart: pp.restart_numbers, restart_after: u8::try_from(pp.restart_after_level).ok().filter(|m| *m > 0), ..base }
}

#[cfg(test)]
mod tests {
    use designcraft_doc::build::NewDocument;
    use designcraft_doc::{CharAttrs, ParaAttrs, ParaFormat, ParagraphStyle, Table};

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

    /// Merged cells keep their place, and a table that ends the story still has its text.
    #[test]
    fn tables_keep_their_cells() {
        let doc = document();
        let mut t = Table::new(1, 2, 3, 1, 0, 300.0);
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
        let (got, warnings) = back(&doc, &st);
        assert_eq!(got.story.notes.first().map(|n| n.text.text.as_str()), Some("a note"));
        assert_eq!(warnings, ["2 anchored objects not exported"]);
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
