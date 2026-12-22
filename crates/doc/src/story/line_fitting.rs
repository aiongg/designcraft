//! What fits text to the lines of one frame, and is in the way once the text runs in frames of other widths: forced line
//! breaks, discretionary hyphens and manual kerning.

use std::ops::{AddAssign, Range};
use std::sync::Arc;

use serde::Serialize;

use super::{FORCED_LINE_BREAK, INDENT_HERE, RIGHT_INDENT_TAB, Story, is_break_char};
use crate::attrs::{ChangeMark, Kerning};
use crate::ids::StoryId;
use crate::{ANCHOR_MARK, Document, INDEX_MARK, NOTE_MARK};

const DISCRETIONARY_HYPHEN: char = '\u{AD}';

/// How much of it was taken out of a text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineFitting {
    pub line_breaks: usize,
    pub hyphens: usize,
    /// Stretches of text with one manual kerning value.
    pub kerning: usize,
}

impl AddAssign for LineFitting {
    fn add_assign(&mut self, other: Self) {
        self.line_breaks += other.line_breaks;
        self.hyphens += other.hyphens;
        self.kerning += other.kerning;
    }
}

/// A byte range of a text and what stands there instead: nothing or one space.
type Edit = (Range<usize>, &'static str);

/// Whether a line break next to `c` leaves nothing behind: `c` keeps the words apart, joins them, or ends the paragraph.
fn needs_no_space(c: char) -> bool {
    c.is_whitespace() || is_break_char(c) || matches!(c, '-' | '\u{2010}' | '\u{2011}' | DISCRETIONARY_HYPHEN | RIGHT_INDENT_TAB)
}

impl Story {
    /// Take the forced line breaks, the discretionary hyphens and the manual kerning out of this story's own text, not of
    /// its table cells and notes. A line break becomes one space where the words around it would run together; several in
    /// a row count as one there. Text deleted by a tracked change doesn't keep words apart. The kerning is the text's
    /// styles' again, and all other formatting stays. → what was taken out, and the text edits, in order: a byte range of
    /// the text as it was and the length of what is there instead.
    pub fn clear_line_fitting(&mut self) -> (LineFitting, Vec<(Range<usize>, usize)>) {
        let (edits, mut cleared) = self.line_fitting_edits();
        self.shorten(&edits);
        cleared.kerning = self.clear_manual_kerning();
        if cleared != LineFitting::default() {
            self.rev = self.rev.wrapping_add(1);
        }
        (cleared, edits.into_iter().map(|(range, with)| (range, with.len())).collect())
    }

    fn line_fitting_edits(&self) -> (Vec<Edit>, LineFitting) {
        let (mut edits, mut found) = (Vec::<Edit>::new(), LineFitting::default());
        // The last character before the line breaks at hand, and the first of those breaks as an index in `edits`.
        let (mut before, mut open) = (None::<char>, None::<usize>);
        for (run, format) in self.runs() {
            let deleted = format.over.change == Some(ChangeMark::Deleted);
            for (at, c) in self.text.get(run.clone()).unwrap_or_default().char_indices() {
                let at = run.start + at;
                let range = at..at + c.len_utf8();
                if c == FORCED_LINE_BREAK {
                    found.line_breaks += 1;
                    if !deleted {
                        open.get_or_insert(edits.len());
                    }
                    edits.push((range, ""));
                    continue;
                }
                // Marks that show nothing in the text are not next to anything.
                let shows = !deleted && !matches!(c, ANCHOR_MARK | INDEX_MARK | NOTE_MARK | INDENT_HERE);
                if shows {
                    let apart = before.is_none_or(needs_no_space) || needs_no_space(c);
                    if let Some(edit) = open.take().filter(|_| !apart).and_then(|first| edits.get_mut(first)) {
                        edit.1 = " ";
                    }
                    before = Some(c);
                }
                if c == DISCRETIONARY_HYPHEN {
                    found.hyphens += 1;
                    edits.push((range, ""));
                }
            }
        }
        (edits, found)
    }

    /// Make `edits`: each lies in one run and leaves less text than there was. No return and no marker goes, so the
    /// paragraphs and what the markers stand for stay as they are.
    fn shorten(&mut self, edits: &[Edit]) {
        if edits.is_empty() {
            return;
        }
        let mut text = String::with_capacity(self.text.len());
        let mut end = 0;
        for (range, with) in edits {
            text.push_str(self.text.get(end..range.start).unwrap_or_default());
            text.push_str(with);
            end = range.end;
        }
        text.push_str(self.text.get(end..).unwrap_or_default());
        self.text = text;
        let mut edits = edits.iter().peekable();
        let mut end = 0;
        for run in &mut self.chars {
            end += run.len;
            while let Some((range, with)) = edits.next_if(|(range, _)| range.start < end) {
                run.len = run.len.saturating_sub(range.len().saturating_sub(with.len()));
            }
        }
        self.normalize();
    }

    fn clear_manual_kerning(&mut self) -> usize {
        let (mut cleared, mut last) = (0, None);
        for run in &mut self.chars {
            let manual = run.format.over.kerning.filter(|k| matches!(k, Kerning::Manual(_)));
            if manual.is_some() {
                run.format.over.kerning = None;
                cleared += usize::from(manual != last);
            }
            last = manual;
        }
        if cleared > 0 {
            self.normalize();
        }
        cleared
    }
}

impl Document {
    /// [`Story::clear_line_fitting`] for story `sid` with its table cells, footnotes and endnotes. Hyperlinks and data
    /// merge fields stay on their text.
    pub fn clear_line_fitting(&mut self, sid: StoryId) -> LineFitting {
        let Some(st) = self.story_mut(sid) else { return LineFitting::default() };
        let (mut cleared, edits) = st.clear_line_fitting();
        let mut visit = |t: &mut Story| cleared += t.clear_line_fitting().0;
        st.for_each_text_mut(&mut visit);
        // `for_each_text_mut` leaves endnotes to its callers.
        for note in &mut st.endnotes {
            Arc::make_mut(note).text.for_each_text_mut(&mut visit);
        }
        // From the last edit to the first, so that each range is still where the text was.
        for (range, len) in edits.into_iter().rev() {
            self.adjust_text_ranges(sid, range, len);
        }
        cleared
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CharAttrs, CharFormat};

    /// A character with the formatting it has: bold, a manual kerning value, deleted by a tracked change.
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Letter {
        c: char,
        bold: bool,
        kerning: Option<Kerning>,
        deleted: bool,
    }

    fn format(l: Letter) -> CharFormat {
        let over = CharAttrs {
            font_style: l.bold.then(|| "Bold".to_string()),
            kerning: l.kerning,
            change: l.deleted.then_some(ChangeMark::Deleted),
            ..Default::default()
        };
        CharFormat { over, ..Default::default() }
    }

    fn story(letters: &[Letter]) -> Story {
        let mut st = Story::new(StoryId(1));
        for l in letters {
            st.insert_with(st.len(), &l.c.to_string(), format(*l));
        }
        st
    }

    fn letters(st: &Story) -> Vec<Letter> {
        let mut out = Vec::new();
        for (run, f) in st.runs() {
            out.extend(st.text[run].chars().map(|c| Letter {
                c,
                bold: f.over.font_style.is_some(),
                kerning: f.over.kerning,
                deleted: f.over.change.is_some(),
            }));
        }
        out
    }

    /// The rules character by character: what is on each side of a line break is looked up from the break itself.
    fn model(letters: &[Letter]) -> (Vec<Letter>, LineFitting) {
        const LB: char = '\u{2028}';
        let seen = |l: &&Letter| !l.deleted && l.c != ANCHOR_MARK;
        let plain = |l: Option<&Letter>| l.is_some_and(|l| !['\n', ' ', '\t', '-', '\u{AD}'].contains(&l.c));
        let mut out = Vec::new();
        let mut counts = LineFitting::default();
        for (i, l) in letters.iter().enumerate() {
            let (left, right) = (&letters[..i], &letters[i + 1..]);
            match l.c {
                '\u{AD}' => counts.hyphens += 1,
                LB => {
                    counts.line_breaks += 1;
                    let follows_another = left.iter().rev().find(seen).is_some_and(|l| l.c == LB);
                    let word_before = plain(left.iter().rev().filter(seen).find(|l| l.c != LB));
                    let word_after = plain(right.iter().filter(seen).find(|l| l.c != LB));
                    if !l.deleted && !follows_another && word_before && word_after {
                        out.push(Letter { c: ' ', ..*l });
                    }
                }
                _ => out.push(*l),
            }
        }
        let manual = |l: &Letter| l.kerning.filter(|k| *k != Kerning::Optical);
        counts.kerning = (0..out.len()).filter(|&i| manual(&out[i]).is_some() && (i == 0 || manual(&out[i - 1]) != manual(&out[i]))).count();
        for l in &mut out {
            l.kerning = l.kerning.filter(|k| *k == Kerning::Optical);
        }
        (out, counts)
    }

    /// Every text of up to five of these characters, each with formatting picked by the case's number.
    #[test]
    fn clearing_follows_the_model() {
        const CHARS: [char; 9] = ['a', 'é', ' ', '\t', '-', '\u{AD}', '\u{2028}', '\n', ANCHOR_MARK];
        let looks = [
            (false, None, false),
            (true, None, false),
            (false, Some(Kerning::Manual(20.0)), false),
            (true, Some(Kerning::Manual(20.0)), false),
            (false, Some(Kerning::Manual(-5.0)), false),
            (true, Some(Kerning::Optical), false),
            (false, None, true),
        ];
        let mut random = 7_u32;
        for len in 0..=5_u32 {
            for case in 0..CHARS.len().pow(len) {
                let mut rest = case;
                let mut text = Vec::new();
                for _ in 0..len {
                    random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    // Mostly the first look, so that runs are longer than a character.
                    let (bold, kerning, deleted) = *looks.get((random >> 24) as usize % 14).unwrap_or(&looks[0]);
                    text.push(Letter { c: CHARS[rest % CHARS.len()], bold, kerning, deleted });
                    rest /= CHARS.len();
                }
                let mut st = story(&text);
                let before = st.clone();
                let (want, counts) = model(&text);
                let (cleared, edits) = st.clear_line_fitting();
                st.check().unwrap_or_else(|e| panic!("{text:?}: {e}"));
                assert_eq!(letters(&st), want, "{text:?}");
                assert_eq!((cleared.line_breaks, cleared.hyphens), (counts.line_breaks, counts.hyphens), "{text:?}");
                assert_eq!(st.paras, before.paras, "{text:?}");
                assert_eq!(st.anchors, before.anchors, "{text:?}");
                // The edits, made one by one from the end, give the same text.
                let mut edited = before.text.clone();
                for (range, len) in edits.iter().rev() {
                    edited.replace_range(range.clone(), if *len == 0 { "" } else { " " });
                }
                assert_eq!(edited, st.text, "{text:?}");
                assert_eq!(st == before, cleared == LineFitting::default(), "{text:?}: unchanged means nothing was cleared");
                assert_eq!(st.clear_line_fitting().0, LineFitting::default(), "{text:?}: once is enough");
                if !st.is_empty() {
                    assert_eq!(cleared.kerning, counts.kerning, "{text:?}");
                }
            }
        }
    }

    #[test]
    fn a_link_stays_on_its_words() {
        use crate::{Hyperlink, HyperlinkSource};
        let mut d = Document::new(&crate::build::NewDocument { pages: 1, ..Default::default() });
        let layer = d.default_layer();
        let text = "one\u{2028}t\u{AD}wo th\u{AD}ree";
        let (_, sid) = d
            .add_text_frame(crate::SpreadRef::Doc(0), crate::geom::Rect::new(0.0, 0.0, 100.0, 100.0), layer, text, Default::default())
            .unwrap();
        for word in ["t\u{AD}wo", "th\u{AD}ree"] {
            let start = text.find(word).unwrap();
            d.hyperlinks.push(Hyperlink {
                id: start as u64 + 1,
                name: String::new(),
                source: HyperlinkSource::Text { story: sid, start, end: start + word.len() },
                dest: crate::HyperlinkDest::Url("https://example.com".into()),
                visible: true,
            });
        }
        assert_eq!(d.clear_line_fitting(sid), LineFitting { line_breaks: 1, hyphens: 2, kerning: 0 });
        let text = &d.story(sid).unwrap().text;
        let words: Vec<&str> = d
            .hyperlinks
            .iter()
            .map(|h| match &h.source {
                HyperlinkSource::Text { start, end, .. } => &text[*start..*end],
                HyperlinkSource::Item { .. } => "",
            })
            .collect();
        assert_eq!((text.as_str(), words), ("one two three", vec!["two", "three"]));
    }
}
