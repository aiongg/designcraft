use std::sync::Arc;

use craft_wordmodel::Blocks;
use craft_wordmodel::numbering::Counters;
use craft_wordmodel::para::{InlineObject, LINE_BREAK, OBJ};
use designcraft_doc::anchored::OBJECT_MARK;
use designcraft_doc::build::NewDocument;
use designcraft_doc::notes::{FOOTNOTE_REF, Footnote};
use designcraft_doc::numbering::ListCounters;
use designcraft_doc::story::{FORCED_LINE_BREAK, TABLE_ANCHOR};
use designcraft_doc::{ChangeMark, CharAttrs, Condition, Document, ListCounter, ListType, NumberStyle, ParaAttrs, ParaFormat, Story, StoryId, Table};

use super::super::docx;
use super::JOINER;

/// Random stories, with the label the page gives each paragraph that has text to find it by.
struct Stories {
    doc: Document,
    seed: u64,
    /// Only labels Word can count.
    plain: bool,
    tables: u64,
    /// The text of each paragraph and its label.
    expected: Vec<(String, String)>,
}

/// What a paragraph holds. The page counts it unless it is empty or deleted.
#[derive(Clone, Copy, PartialEq)]
enum Holds {
    Text,
    Nothing,
    /// An object the file leaves out.
    Object,
    Hidden,
    Deleted,
    Table,
    Note,
}

impl Stories {
    /// A number below `n`.
    fn any(&mut self, n: usize) -> usize {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed >> 11) as usize % n
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        let at = self.any(of.len());
        of[at]
    }

    fn list(&mut self) -> ParaAttrs {
        use ListType::{Bullets, None as Plain, Numbers};
        use NumberStyle::{Arabic, ArabicLeadingZero, ArabicThreeDigits, Kanji, LowerLetters, Symbols, UpperRoman};
        let plain = self.plain;
        let styles: &[NumberStyle] =
            if plain { &[Arabic, UpperRoman, LowerLetters] } else { &[Arabic, ArabicLeadingZero, ArabicThreeDigits, Kanji, Symbols] };
        // The last is a marker, which shows nothing.
        let bullets = ["\u{2022}", "%1", "\u{E001}"];
        let line = format!("^#{FORCED_LINE_BREAK}^t");
        let expressions = ["^#.^t", "(^#) ", "^#", "%^#^t", "^^^#^^t", "^1.^#^t", "^1-^2-^3^t", "^3^#0^t", "^t^#^t", "", line.as_str()];
        ParaAttrs {
            list_type: Some(self.pick(&[Numbers, Numbers, Numbers, Numbers, Numbers, Bullets, Plain])),
            list_level: Some(self.pick(&[1, 1, 1, 2, 2, 3, 4])),
            list_name: Some(self.pick(&["", "", "Steps", "Notes"]).into()),
            number_style: Some(self.pick(styles)),
            number_expression: Some(self.pick(if plain { &expressions[..5] } else { &expressions[..] }).into()),
            bullet_char: Some(self.pick(if plain { &bullets[..2] } else { &bullets[..] }).into()),
            start_at: Some(self.pick(&[None, None, None, None, None, None, Some(0), Some(1), Some(7), Some(40)])),
            restart_numbers: Some(self.pick(&[true, true, false])),
            restart_after_level: Some(self.pick(&[0, 0, 1, 2, 3])),
            left_indent: Some(self.pick(&[0.0, 18.0, 18.0])),
            ..Default::default()
        }
    }

    /// `named`: the counts the named lists are at, which a cell goes on with and hands back.
    fn story(&mut self, depth: usize, named: &mut ListCounters) -> Story {
        let count = 1 + self.any(if depth == 0 { 14 } else { 4 });
        let looks: Vec<ParaAttrs> = (0..3).map(|_| self.list()).collect();
        let mut text = String::new();
        let mut paras = Vec::new();
        for k in 0..count {
            use Holds::{Deleted, Hidden, Note, Nothing, Object, Table, Text};
            let holds = match self.pick(&[Text, Text, Text, Text, Text, Text, Nothing, Object, Hidden, Deleted, Table, Note]) {
                Table if depth > 1 => Text,
                // Neither a cell nor a note can have one.
                Note if depth > 0 => Text,
                // Nothing joins the last paragraph to another.
                Deleted if k + 1 == count => Text,
                holds => holds,
            };
            // Mostly a few looks that come back, as styles do.
            let para = if self.any(4) == 0 { self.list() } else { looks[self.any(looks.len())].clone() };
            let name = format!("<{}>", self.expected.len() + paras.len() + self.any(1_000_000) * 1000);
            text.push_str(if k > 0 { "\n" } else { "" });
            match holds {
                Text | Hidden | Deleted => text.push_str(&name),
                Nothing => {}
                Object => text.push(OBJECT_MARK),
                Table => text.push(TABLE_ANCHOR),
                Note => {
                    text.push_str(&name);
                    text.push(FOOTNOTE_REF);
                }
            }
            paras.push((holds, para, name));
        }
        let mut st = Story::with_text(StoryId(depth as u64), &text, ParaFormat::default());
        // Each mark came with an empty one.
        st.objects.clear();
        st.notes.clear();
        let mut unnamed = ListCounter::default();
        for (k, (r, (holds, para, name))) in st.para_ranges().into_iter().zip(paras).enumerate() {
            st.paras[k].para = para;
            let mark = |st: &mut Story, end: usize, over: CharAttrs| st.format_chars(r.start..end, |f| f.over = over.clone());
            match holds {
                Holds::Object => st.objects.push(Arc::default()),
                Holds::Hidden => mark(&mut st, r.end, CharAttrs { conditions: Some(vec!["Secret".into()]), ..Default::default() }),
                Holds::Deleted => mark(&mut st, r.end + 1, CharAttrs { change: Some(ChangeMark::Deleted), ..Default::default() }),
                _ => {}
            }
            let (pp, _) = self.doc.styles.resolve_para(&st.paras[k]);
            let named_list = !pp.list_name.is_empty();
            let counted = !matches!(holds, Holds::Nothing | Holds::Deleted) && (holds != Holds::Table || named_list);
            let label = match pp.list_type {
                ListType::Bullets => pp.bullet_label(),
                ListType::Numbers if counted => {
                    let counter = if named_list { named.entry(pp.list_name.clone()).or_default() } else { &mut unnamed };
                    counter.advance(&pp);
                    pp.number_label_in(counter)
                }
                _ => String::new(),
            };
            if matches!(holds, Holds::Text | Holds::Note) {
                self.expected.push((name, shown(&label)));
            }
            if holds == Holds::Table {
                self.tables += 1;
                let mut table = Table::new(self.tables, 2, 2, 0, 0, 200.0);
                for (r, c) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                    table.cell_mut(r, c).unwrap().text = self.story(depth + 1, named);
                }
                st.paras[k].table = Some(self.tables);
                st.tables.insert(self.tables, Arc::new(table));
            }
            if holds == Holds::Note {
                let text = self.story(depth + 1, &mut ListCounters::new());
                st.notes.push(Arc::new(Footnote { id: k as u64, text }));
            }
        }
        st
    }
}

/// A label as both sides show it: without its separator, and without the characters that stand for something else.
fn shown(label: &str) -> String {
    let kept = |c: &char| *c != JOINER && !designcraft_doc::is_story_marker(*c);
    label.replace(LINE_BREAK, "\u{2028}").chars().filter(kept).collect::<String>().trim_end_matches(['\t', ' ']).to_owned()
}

/// The paragraphs of `blocks` that hold a name, with their labels as craft-wordmodel counts them.
fn word_labels(doc: &craft_wordmodel::Document, blocks: &Blocks, counters: &mut Counters, out: &mut Vec<(String, String)>) {
    for block in blocks {
        if let Some(p) = block.as_para() {
            let counted = p.props.numbering.and_then(|n| counters.next_label(&doc.numbering, n.num, n.level));
            if let Some((before, rest)) = p.text.split_once('<')
                && let Some((name, _)) = rest.split_once('>')
            {
                let label = counted.map(|(label, _)| label).unwrap_or_default();
                // A note's text starts with the note's own number, which is no part of the label.
                let own_number = matches!(p.objects.first(), Some(InlineObject::NoteRef { .. }));
                let before = before.strip_prefix(OBJ).filter(|_| own_number).unwrap_or(before);
                out.push((format!("<{name}>"), shown(&(label + before))));
            }
        }
        for cell in block.as_table().into_iter().flat_map(|t| &t.rows).flat_map(|r| &r.cells) {
            word_labels(doc, &cell.blocks, counters, out);
        }
    }
}

/// Every label in the file is the page's: over levels, named and unnamed lists, restarts, set starts, cells, notes, and
/// items whose content is not in the file. Only what Word has no numbers for is written as text.
#[test]
fn labels_in_the_file_are_the_pages() {
    for case in 1..=600_u64 {
        let mut doc = Document::new(&NewDocument::default());
        doc.conditions.push(Condition { name: "Secret".into(), color: [0, 0, 0], visible: false });
        let mut made = Stories { doc, seed: case.wrapping_mul(0x9E37_79B9_7F4A_7C15), plain: case % 2 == 0, tables: 0, expected: Vec::new() };
        let story = made.story(0, &mut ListCounters::new());
        let (bytes, warnings) = docx(&made.doc, &story, None).unwrap();
        let word = craft_docx::read(&bytes).unwrap();
        let mut labels = Vec::new();
        let mut counters = Counters::default();
        word_labels(&word, &word.body, &mut counters, &mut labels);
        for part in word.parts.values() {
            word_labels(&word, &part.blocks, &mut counters, &mut labels);
        }
        labels.sort();
        made.expected.sort();
        assert_eq!(labels, made.expected, "case {case}");
        let as_text = warnings.iter().any(|w| w.contains("as text"));
        assert!(!made.plain || !as_text, "case {case}: {warnings:?}");
    }
}
