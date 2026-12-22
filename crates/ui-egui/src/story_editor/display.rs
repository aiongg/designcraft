//! What a text field of the Story Editor shows for a stretch of story text, and the way back: which bytes of the story
//! a position or an edit of the shown text stands for.
//!
//! The shown text is the story's text with some stretches replaced (a marker by its chip's label, a variable by its
//! result) and some text put in that the story does not hold (an XML tag's name). Each of these is a [`Piece`], and the
//! person edits a piece whole or not at all; everywhere else the two texts are the same byte for byte.

use std::ops::Range;

/// The space a leading tab is shown as, one per em of its width.
const EM_SPACE: char = '\u{2003}';

/// A stretch of the shown text that differs from the story's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Piece {
    /// The bytes of the story's text it stands for; empty for text the story does not hold (a virtual piece).
    pub(super) story: Range<usize>,
    /// Its bytes in the shown text.
    pub(super) shown: Range<usize>,
}

impl Piece {
    fn is_virtual(&self) -> bool {
        self.story.is_empty()
    }
}

/// A replacement [`Display::new`] makes: the bytes of the text it takes the place of, and what shows there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Substitute {
    pub(super) story: Range<usize>,
    pub(super) shown: String,
}

/// How a field's text is shown beyond its decorations.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct DisplayOptions {
    /// The width, in ems of the editor's font, each tab at the start of a paragraph is shown at, whatever the tab stops
    /// of the paragraph are; `None` leaves it an ordinary tab. A tab after other text always is one.
    pub(crate) leading_tab_em: Option<f32>,
}

/// Which side of the pieces at a story position a shown position is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    /// Before the virtual pieces there: where the line that starts at the position starts.
    Before,
    /// After them: where the text at the position goes on.
    After,
}

/// The text a field shows, and the pieces of it that differ from the story's, in order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Display {
    pub(super) text: String,
    pub(super) pieces: Vec<Piece>,
}

impl Display {
    /// `text` with `subs` in place of what they cover, and its leading tabs as `options` shows them. Substitutes are
    /// taken in text order, one that covers nothing before one that covers the text after it. One that overlaps a
    /// substitute before it, ends past the text or splits a character is left out.
    pub(super) fn new(text: &str, mut subs: Vec<Substitute>, options: DisplayOptions) -> Display {
        if let Some(em) = options.leading_tab_em.filter(|em| em.is_finite() && *em > 0.0) {
            // A caller's width is a few ems; the cap keeps a wrong one from filling memory.
            let shown: String = std::iter::repeat_n(EM_SPACE, em.ceil().min(100.0) as usize).collect();
            subs.extend(leading_tabs(text).map(|at| Substitute { story: at..at + 1, shown: shown.clone() }));
        }
        subs.sort_by_key(|sub| (sub.story.start, !sub.story.is_empty()));
        let mut out = Display { text: String::with_capacity(text.len()), pieces: Vec::with_capacity(subs.len()) };
        let mut at = 0;
        for sub in subs {
            let Range { start, end } = sub.story;
            if start < at || end < start {
                continue;
            }
            let Some(plain) = text.get(at..start).filter(|_| text.is_char_boundary(end)) else { continue };
            out.text.push_str(plain);
            let from = out.text.len();
            out.text.push_str(&sub.shown);
            out.pieces.push(Piece { story: start..end, shown: from..out.text.len() });
            at = end;
        }
        out.text.push_str(text.get(at..).unwrap_or_default());
        out
    }

    /// The shown position of byte `at` of the story's text. A position inside a piece is at the piece's nearer edge.
    pub(super) fn to_shown(&self, at: usize, side: Side) -> usize {
        let before = self.pieces.partition_point(|p| p.story.start < at || (side == Side::After && p.is_virtual() && p.story.start == at));
        let Some(piece) = before.checked_sub(1).and_then(|k| self.pieces.get(k)) else { return at.min(self.text.len()) };
        if at < piece.story.end {
            return if at - piece.story.start < piece.story.end - at { piece.shown.start } else { piece.shown.end };
        }
        (piece.shown.end + (at - piece.story.end)).min(self.text.len())
    }

    /// The byte of the story's text that shown position `at` stands for. A position inside a piece is at the piece's
    /// nearer edge.
    pub(super) fn to_story(&self, at: usize) -> usize {
        let before = self.pieces.partition_point(|p| p.shown.start < at);
        let Some(piece) = before.checked_sub(1).and_then(|k| self.pieces.get(k)) else { return at };
        if at >= piece.shown.end {
            return piece.story.end + (at - piece.shown.end);
        }
        if nearer_start(piece, at) { piece.story.start } else { piece.story.end }
    }

    /// The piece that shown position `at` is inside of, not at an edge.
    fn inside(&self, at: usize) -> Option<&Piece> {
        let before = self.pieces.partition_point(|p| p.shown.start < at);
        before.checked_sub(1).and_then(|k| self.pieces.get(k)).filter(|p| at < p.shown.end)
    }

    /// Where a caret that reached shown position `at` from `from` stops: a piece is one step, so a caret inside it goes
    /// on to the edge it was moving to, and one that came from nowhere in particular (a click) to the nearer edge.
    pub(super) fn snap(&self, at: usize, from: Option<usize>) -> usize {
        let Some(piece) = self.inside(at) else { return at };
        let back = match from {
            Some(from) if from >= piece.shown.end => true,
            Some(from) if from <= piece.shown.start => false,
            _ => nearer_start(piece, at),
        };
        if back { piece.shown.start } else { piece.shown.end }
    }

    /// The edit `(start, end, text)` of the shown text as an edit of the story's. An edit that takes part of a piece
    /// takes it whole; text typed inside one goes to its nearer edge. `None` for an edit that only changes a virtual
    /// piece, which the story does not hold.
    pub(super) fn story_edit(&self, (start, end, text): (usize, usize, String)) -> Option<(usize, usize, String)> {
        if start >= end {
            if self.inside(start).is_some_and(Piece::is_virtual) {
                return None;
            }
            let at = self.to_story(start);
            return (!text.is_empty()).then_some((at, at, text));
        }
        let (first, last) = (self.inside(start), self.inside(end));
        if let (Some(a), Some(b)) = (first, last)
            && a == b
            && a.is_virtual()
        {
            return None;
        }
        let from = first.map_or_else(|| self.to_story(start), |p| p.story.start);
        let to = last.map_or_else(|| self.to_story(end), |p| p.story.end).max(from);
        // What is left is part of a virtual piece up to its edge, with nothing of the story in it.
        let partial = first.is_some() || last.is_some();
        (from != to || (!text.is_empty() && !partial)).then_some((from, to, text))
    }
}

fn nearer_start(piece: &Piece, at: usize) -> bool {
    at - piece.shown.start < piece.shown.end - at
}

/// The bytes of the tabs at the start of `text`'s paragraphs: those with only tabs before them.
fn leading_tabs(text: &str) -> impl Iterator<Item = usize> + '_ {
    let mut leading = true;
    text.bytes().enumerate().filter_map(move |(at, byte)| {
        let tab = leading && byte == b'\t';
        leading = tab || byte == b'\n';
        tab.then_some(at)
    })
}

/// The edit that turned `old` into `new` as one range replacement ([`super::minimal_edit`]), `None` when they are equal.
/// Where text was only put in or only taken out, equal characters beside it leave several places it could have been:
/// the one at `caret`, the caret's byte in `new` after the edit, is taken. That tells which of two chips side by side
/// Backspace was in.
pub(super) fn edit_at(old: &str, new: &str, caret: Option<usize>) -> Option<(usize, usize, String)> {
    let (start, end, text) = super::minimal_edit(old, new)?;
    // The change if it was at the caret: a deletion starts there, an insertion ends there.
    let placed = caret.and_then(|caret| {
        let (from, to) = match (start == end, text.is_empty()) {
            (false, true) => (caret, caret + (end - start)),
            (true, false) => (caret.checked_sub(text.len())?, caret.checked_sub(text.len())?),
            _ => return None,
        };
        let put = if from == to { new.get(from..caret)? } else { "" };
        let same = old.get(..from)? == new.get(..from)? && old.get(to..)? == new.get(caret..)?;
        same.then(|| (from, to, put.to_owned()))
    });
    Some(placed.unwrap_or((start, end, text)))
}

#[cfg(test)]
mod tests {
    use super::{Display, DisplayOptions, Side, Substitute, edit_at};

    fn sub(story: std::ops::Range<usize>, shown: &str) -> Substitute {
        Substitute { story, shown: shown.to_owned() }
    }

    /// `a`, a two-byte marker shown as a five-byte chip, `b`, a tag around `cd`, and `é`.
    fn display() -> (String, Display) {
        let text = "a¤bcdé".to_owned();
        let subs = vec![sub(1..3, "<12>_"), sub(4..4, "[t]"), sub(6..6, "[/t]")];
        let shown = Display::new(&text, subs, DisplayOptions::default());
        assert_eq!(shown.text, "a<12>_b[t]cd[/t]é");
        (text, shown)
    }

    /// Every edit of the shown text, checked against a model: the pieces it touches go whole, the rest of the story
    /// stays, and the typed text lands outside every piece.
    #[test]
    fn edits_of_the_shown_text_take_pieces_whole_and_keep_the_rest() {
        let (text, shown) = display();
        let bounds: Vec<usize> = (0..=shown.text.len()).filter(|&i| shown.text.is_char_boundary(i)).collect();
        for &a in &bounds {
            for &b in bounds.iter().filter(|&&b| b >= a) {
                for typed in ["", "X"] {
                    let case = format!("{a}..{b} by {typed:?}");
                    // The story bytes the edit must remove: those shown in the range, and of a touched marker all.
                    let touched = |s: &std::ops::Range<usize>| a < b && s.start < b && s.end > a;
                    let removed: Vec<usize> = (0..text.len())
                        .filter(|&i| match shown.pieces.iter().find(|p| p.story.contains(&i)) {
                            Some(piece) => touched(&piece.shown),
                            None => (a..b).contains(&shown.to_shown(i, Side::After)),
                        })
                        .collect();
                    let edit = shown.story_edit((a, b, typed.to_owned()));
                    let Some((from, to, insert)) = edit else {
                        assert!(removed.is_empty(), "{case} was dropped but covers story text {removed:?}");
                        continue;
                    };
                    assert_eq!((from..to).collect::<Vec<_>>(), removed, "{case}");
                    assert_eq!(insert, typed, "{case}");
                    let mut after = text.clone();
                    after.replace_range(from..to, &insert);
                    assert!(!after.contains(['<', '[']), "{case} put shown text in the story: {after:?}");
                }
            }
        }
        // Text typed at the edge of a chip or a tag goes into the story; inside a tag's name it goes nowhere.
        assert_eq!(shown.story_edit((1, 1, "X".into())), Some((1, 1, "X".into())));
        assert_eq!(shown.story_edit((6, 6, "X".into())), Some((3, 3, "X".into())));
        assert_eq!(shown.story_edit((8, 8, "X".into())), None);
    }

    /// Every caret stop maps to the story and back to a position that stands for the same byte, and an arrow key takes a
    /// piece in one step either way.
    #[test]
    fn carets_step_over_pieces_and_map_back() {
        let (text, shown) = display();
        for at in (0..=text.len()).filter(|&i| text.is_char_boundary(i)) {
            for side in [Side::Before, Side::After] {
                assert_eq!(shown.to_story(shown.to_shown(at, side)), at, "{at} {side:?}");
            }
        }
        for piece in &shown.pieces {
            for at in piece.shown.start + 1..piece.shown.end {
                assert_eq!(shown.snap(at, Some(piece.shown.start)), piece.shown.end);
                assert_eq!(shown.snap(at, Some(piece.shown.end)), piece.shown.start);
            }
        }
    }

    /// The caret tells which of two equal characters an edit was about: here, which of two chips Backspace was in.
    #[test]
    fn the_caret_places_an_edit_between_equal_characters() {
        let (old, new) = ("--", "-");
        assert_eq!(edit_at(old, new, Some(0)), Some((0, 1, String::new())));
        assert_eq!(edit_at(old, new, Some(1)), Some((1, 2, String::new())));
        assert_eq!(edit_at("aa", "aaa", Some(1)), Some((0, 0, "a".into())));
        assert_eq!(edit_at("aa", "aaa", Some(3)), Some((2, 2, "a".into())));
        // A caret that does not fit the change is ignored.
        assert_eq!(edit_at("abc", "xbc", Some(3)), Some((0, 1, "x".into())));
    }

    /// Tabs at a paragraph's start show as spaces of the given width and stay tabs in the story; a tab after text is
    /// left alone.
    #[test]
    fn a_leading_tab_is_an_indent_and_stays_a_tab() {
        let text = "\tOne\nTwo\tThree\n\t\tFour";
        let options = DisplayOptions { leading_tab_em: Some(2.0) };
        let shown = Display::new(text, Vec::new(), options);
        assert_eq!(shown.pieces.iter().map(|p| p.story.start).collect::<Vec<_>>(), [0, 15, 16]);
        assert!(shown.text.contains("Two\tThree"));
        let typed = shown.pieces[0].shown.end;
        assert_eq!(shown.story_edit((typed, typed, "X".into())), Some((1, 1, "X".into())));
    }

    /// A 1 MB story of 10,000 markers is mapped in one pass, and substitutes that overlap, run past the end or split a
    /// character are left out rather than panic.
    #[test]
    fn hostile_texts_and_substitutes_build() {
        let text = format!("{}¤", "x".repeat(100)).repeat(10_000);
        let subs = (0..10_000).map(|k| sub(k * 102 + 100..k * 102 + 102, "<1>")).collect();
        let shown = Display::new(&text, subs, DisplayOptions::default());
        assert_eq!(shown.pieces.len(), 10_000);
        assert_eq!(shown.to_story(shown.text.len()), text.len());
        let bad = vec![sub(0..3, "A"), sub(1..2, "B"), sub(4..5, "C"), sub(3..90, "D")];
        let shown = Display::new("abcé", bad, DisplayOptions::default());
        assert_eq!(shown.text, "Aé");
    }
}
