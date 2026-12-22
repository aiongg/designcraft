//! Discretionary line breaks (U+200B): a line may end after one from composition revision 2 on.

use super::*;
use designcraft_doc::CharAttrs;

fn composed(text: &str, width: f64, revision: u32, composer: Composer, chars: &CharAttrs) -> ComposedStory {
    let para = ParaAttrs { composer: Some(composer), hyphenate: Some(false), ..Default::default() };
    let (mut d, sid, _) = doc_with(text, Rect::new(0.0, 0.0, width, 2000.0), para);
    d.settings.composition_revision = revision;
    d.story_mut(sid).unwrap().format_chars(0..text.len(), |f| f.over.merge(chars));
    compose_story(&d, sid, &ComposeOptions::default())
}

/// The width of `text` on one line.
fn set_width(text: &str, revision: u32, chars: &CharAttrs) -> f64 {
    let cs = composed(text, 2000.0, revision, Composer::Paragraph, chars);
    let lines = all_lines(&cs);
    assert_eq!(lines.len(), 1);
    lines[0].end_x - lines[0].x0
}

/// A word too long for the line ends it at the break, with no hyphen, whichever composer sets it
/// and also inside a ligature. A document of revision 1 has no place to end the line there.
#[test]
fn a_line_ends_at_a_discretionary_break_under_the_current_rules_only() {
    let plain = CharAttrs::default();
    for (head, tail) in [("super", "califragilistic"), ("of", "ficeholders")] {
        let text = format!("{head}\u{200B}{tail} and more");
        let at = head.len() + '\u{200B}'.len_utf8();
        let width = (set_width(&format!("{head}{tail}"), 2, &plain) + set_width(tail, 2, &plain)) / 2.0;
        for composer in [Composer::Paragraph, Composer::SingleLine] {
            let first_end = |revision| {
                let cs = composed(&text, width, revision, composer, &plain);
                let first = all_lines(&cs)[0];
                assert!(!first.hyphenated, "{head}|{tail} {composer:?}, revision {revision}");
                first.range.end
            };
            assert_eq!(first_end(2), at, "{head}|{tail} {composer:?}");
            assert_ne!(first_end(1), at, "{head}|{tail} {composer:?}");
        }
    }
}

/// A break the line doesn't need takes no room in tracked text; revision 1 keeps the tracking it
/// always gave the character.
#[test]
fn an_unused_discretionary_break_takes_no_width() {
    let tracked = CharAttrs { tracking: Some(200.0), ..Default::default() };
    let added = |revision| set_width("super\u{200B}cali", revision, &tracked) - set_width("supercali", revision, &tracked);
    let kept = added(1);
    assert!(kept > 0.0, "{kept}");
    assert!(added(2).abs() < kept / 4.0, "{} of {kept}", added(2));
}

/// Where the line could end just before it anyway, a break adds no place of its own: no line is
/// left with nothing on it before a word that is too long.
#[test]
fn discretionary_breaks_leave_no_empty_line() {
    let plain = CharAttrs::default();
    let word = "supercalifragilistic";
    let width = set_width(word, 2, &plain) * 0.6;
    for text in [format!("\u{200B}{word}"), format!("an \u{200B}{word}"), format!("an\u{200B}\u{200B}{word}\u{200B}")] {
        for composer in [Composer::Paragraph, Composer::SingleLine] {
            let cs = composed(&text, width, 2, composer, &plain);
            for line in all_lines(&cs) {
                assert!(line.glyphs.iter().any(|g| g.visible && g.adv > 0.0), "{text:?} {composer:?}: nothing on {:?}", line.range);
            }
        }
    }
}
