//! The style mapping of an alternate layout's text against a small model: a style's copy is "G/" and its name, for every
//! style that is there and not built in; whatever named the style names the copy.

use std::collections::BTreeSet;
use std::sync::Arc;

use designcraft_doc::build::NewDocument;
use designcraft_doc::{
    CharAttrs, CharacterStyle, Document, LayoutText, ParaAttrs, ParaFormat, ParagraphStyle, SpreadRef, Story, StoryId, StyleKind, Styles, Table,
};
use designcraft_geom::Rect;

use super::layout_text::{apply, new_group};
use crate::cmd::load_styles::para_char_styles;

const PARAGRAPH: StyleKind = StyleKind::Paragraph;
const CHARACTER: StyleKind = StyleKind::Character;

/// Styles of both kinds, some under the same name; a style names only ones before it as its base.
const STYLES: [(StyleKind, &str); 8] = [
    (CHARACTER, "Body"),
    (CHARACTER, "Emph"),
    (CHARACTER, "Set/Emph"),
    (PARAGRAPH, "Body"),
    (PARAGRAPH, "Head"),
    (PARAGRAPH, "Set/Body"),
    (PARAGRAPH, "Set/Sub/Quote"),
    (PARAGRAPH, "G"),
];

struct Random(u32);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 16) as usize % n
    }

    /// A style of `kind` among the first `before` of [`STYLES`], a built-in one or a missing one.
    fn style(&mut self, kind: StyleKind, before: usize) -> String {
        let mut names: Vec<&str> = STYLES[..before].iter().filter(|(k, _)| *k == kind).map(|(_, name)| *name).collect();
        names.extend([if kind == PARAGRAPH { "[Basic Paragraph]" } else { "[None]" }, "Missing"]);
        names[self.below(names.len())].to_string()
    }

    fn maybe(&mut self, kind: StyleKind, before: usize) -> Option<String> {
        (self.below(3) > 0).then(|| self.style(kind, before))
    }
}

fn add_styles(st: &mut Styles, random: &mut Random) {
    for (i, (kind, name)) in STYLES.into_iter().enumerate() {
        let (name, based_on, chars) = (name.to_string(), random.maybe(kind, i), CharAttrs::default());
        let shortcut = format!("Cmd+Alt+{i}");
        if kind == CHARACTER {
            st.character.push(CharacterStyle { name, based_on, chars, shortcut });
            continue;
        }
        let para = ParaAttrs {
            drop_cap_style: random.maybe(CHARACTER, STYLES.len()),
            number_char_style: random.maybe(CHARACTER, STYLES.len()),
            ..Default::default()
        };
        st.paragraph.push(ParagraphStyle { name, based_on, next_style: random.maybe(kind, STYLES.len()), para, chars, shortcut });
    }
}

/// Text of a few paragraphs and runs in random styles.
fn fill(st: &mut Story, random: &mut Random) {
    let end = st.len();
    st.insert(end, "one two\nthree\nfour");
    for p in &mut st.paras {
        p.style = random.style(PARAGRAPH, STYLES.len());
        p.para.bullet_char_style = random.maybe(CHARACTER, STYLES.len());
    }
    for start in [0, 4, 9] {
        let style = random.style(CHARACTER, STYLES.len());
        st.format_chars(start..start + 3, |f| f.style.clone_from(&style));
    }
}

fn story(d: &mut Document, random: &mut Random) -> StoryId {
    let layer = d.default_layer();
    let (_, sid) = d.add_text_frame(SpreadRef::Doc(0), Rect::new(0.0, 0.0, 200.0, 200.0), layer, "", ParaFormat::default()).unwrap();
    let st = d.story_mut(sid).unwrap();
    fill(st, random);
    if random.below(2) == 0 {
        st.insert_note(2, "", ParaFormat::default()).unwrap();
        fill(&mut Arc::make_mut(&mut st.notes[0]).text, random);
    }
    if random.below(2) == 0 {
        let mut table = Table::new(1, 1, 2, 0, 0, 100.0);
        table.cells.iter_mut().for_each(|cell| fill(&mut cell.text, random));
        st.insert_table(st.len(), table);
    }
    sid
}

/// Every style the text names, in the order of the text.
fn named(d: &Document, sid: StoryId) -> Vec<(StyleKind, String)> {
    let mut out = Vec::new();
    d.story(sid).unwrap().for_each_text(&mut |t| {
        for p in &t.paras {
            out.push((PARAGRAPH, p.style.clone()));
            out.extend(para_char_styles(&p.para).map(|name| (CHARACTER, name.clone())));
        }
        // By character: two runs become one when their styles are the same.
        out.extend(t.runs().flat_map(|(range, f)| range.map(|_| (CHARACTER, f.style.clone()))));
    });
    out
}

fn there(kind: StyleKind, name: &str) -> bool {
    STYLES.contains(&(kind, name))
}

fn copy_name(kind: StyleKind, name: &str) -> String {
    if there(kind, name) { format!("G/{name}") } else { name.to_string() }
}

/// The styles that `used` leads to through what styles name.
fn reached(st: &Styles, used: &[(StyleKind, String)]) -> BTreeSet<(&'static str, String)> {
    let key = |kind: StyleKind, name: &str| (if kind == PARAGRAPH { "p" } else { "c" }, name.to_string());
    let mut found: BTreeSet<_> = used.iter().filter(|(kind, name)| there(*kind, name)).map(|(kind, name)| key(*kind, name)).collect();
    loop {
        let mut more = Vec::new();
        for s in st.paragraph.iter().filter(|s| found.contains(&key(PARAGRAPH, &s.name))) {
            more.extend(s.based_on.iter().chain(&s.next_style).map(|name| (PARAGRAPH, name.clone())));
            more.extend(s.para.drop_cap_style.iter().chain(&s.para.number_char_style).map(|name| (CHARACTER, name.clone())));
        }
        for s in st.character.iter().filter(|s| found.contains(&key(CHARACTER, &s.name))) {
            more.extend(s.based_on.iter().map(|name| (CHARACTER, name.clone())));
        }
        let before = found.len();
        found.extend(more.iter().filter(|(kind, name)| there(*kind, name)).map(|(kind, name)| key(*kind, name)));
        if found.len() == before {
            return found;
        }
    }
}

/// The copies that belong in the group, made from the styles `st` by the rules.
fn expected(st: &Styles, copied: &BTreeSet<(&'static str, String)>) -> (Vec<ParagraphStyle>, Vec<CharacterStyle>) {
    let map = |kind: StyleKind, name: &Option<String>| name.as_deref().map(|name| copy_name(kind, name));
    let paragraph = st.paragraph.iter().filter(|s| copied.contains(&("p", s.name.clone())));
    let paragraph = paragraph.map(|s| {
        let mut copy = ParagraphStyle { name: format!("G/{}", s.name), shortcut: String::new(), ..s.clone() };
        (copy.based_on, copy.next_style) = (map(PARAGRAPH, &s.based_on), map(PARAGRAPH, &s.next_style));
        copy.para.drop_cap_style = map(CHARACTER, &s.para.drop_cap_style);
        copy.para.number_char_style = map(CHARACTER, &s.para.number_char_style);
        copy
    });
    let character = st.character.iter().filter(|s| copied.contains(&("c", s.name.clone())));
    let character = character.map(|s| CharacterStyle {
        name: format!("G/{}", s.name),
        based_on: map(CHARACTER, &s.based_on),
        chars: s.chars.clone(),
        shortcut: String::new(),
    });
    (paragraph.collect(), character.collect())
}

#[test]
fn copied_text_and_copied_styles_name_the_copies() {
    let mut random = Random(11);
    for case in 0..400 {
        let mut d = Document::new(&NewDocument { pages: 1, ..Default::default() });
        add_styles(d.styles_mut(), &mut random);
        let (sid, other) = (story(&mut d, &mut random), story(&mut d, &mut random));
        let (before, source) = (d.styles.clone(), d.story(other).cloned());
        let (texts, names) = (d.story(sid).unwrap().text.clone(), named(&d, sid));
        // Half the time the group starts empty, as if every style were made after the layout.
        let all = case % 2 == 0;
        if all {
            let made = new_group("test", &mut d, "G", 0).unwrap();
            assert_eq!(made, ("G".to_string(), STYLES.len()), "case {case}");
        } else {
            d.styles_mut().groups.add(PARAGRAPH, "G");
        }
        let settings = LayoutText { style_group: Some("G".into()), smart_reflow: false };
        let (copied, _) = apply("test", &mut d, &[sid], &settings).unwrap();
        d.check().unwrap();

        let every: Vec<(StyleKind, String)> = STYLES.iter().map(|(kind, name)| (*kind, name.to_string())).collect();
        let belong = reached(&before, if all { &every } else { &names });
        assert_eq!(copied, if all { 0 } else { belong.len() }, "case {case}");
        let want: Vec<_> = names.iter().map(|(kind, name)| (*kind, copy_name(*kind, name))).collect();
        assert_eq!(named(&d, sid), want, "case {case}");
        assert_eq!(d.story(sid).unwrap().text, texts);
        assert_eq!(d.story(other), source.as_ref(), "case {case}: other text keeps its styles");
        let (paragraph, character) = expected(&before, &belong);
        assert_eq!(d.styles.paragraph, [before.paragraph.clone(), paragraph].concat(), "case {case}");
        assert_eq!(d.styles.character, [before.character.clone(), character].concat(), "case {case}");

        let done = d.clone();
        assert_eq!(apply("test", &mut d, &[sid], &settings).unwrap().0, 0);
        assert_eq!(d, done, "case {case}: once is enough");
    }
}
