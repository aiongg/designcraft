//! The attributes the Eyedropper copies between texts.
//!
//! What it promises: after applying, each attribute whose option is on looks as in the source, and each other one looks
//! as it did, whichever of a style and a local override it comes from. A style name that is copied is applied, and
//! what its definition here says differently from that is set as local overrides. So a source paragraph style of another
//! definition shows its differences as overrides, and copying paragraph attributes alone leaves the look of the
//! characters. The look counts the drop cap, nested and GREP styles laid over the paragraph, but not its nested line
//! styles, which follow the composed lines.

use std::ops::Range;

use designcraft_compose as compose;
use designcraft_doc::story::{BASIC_PARAGRAPH, CharFormat, CharRun, NO_CHAR_STYLE, ParaFormat};
use designcraft_doc::{CharAttrs, CharProps, Document, ParaAttrs, ParaProps, Story, StoryId, Styles, SwatchAdoption, SwatchClash};

use super::options::{Attr, Attrs, char_option, para_option};
use crate::cmd::text::Target;

/// The type attributes picked up from one character and its paragraph.
#[derive(Clone, Debug)]
pub(super) struct TypeLook {
    pub on: Attrs,
    para_style: String,
    para: ParaProps,
    char_style: String,
    chars: CharProps,
}

/// Which fields of [`CharAttrs`] the options in `on` cover, in the order of its fields.
fn char_fields(on: Attrs) -> Vec<bool> {
    CharAttrs::all_keys().iter().map(|k| char_option(k).is_some_and(|a| on.has(a))).collect()
}

/// Which fields of [`ParaAttrs`] the options in `on` cover, in the order of its fields.
fn para_fields(on: Attrs) -> Vec<bool> {
    ParaAttrs::all_keys().iter().map(|k| para_option(k).is_some_and(|a| on.has(a))).collect()
}

fn inverted(fields: &[bool]) -> Vec<bool> {
    fields.iter().map(|on| !on).collect()
}

/// The character attributes of a paragraph under its text's own formatting, where they differ along it: the paragraph's,
/// with those its drop cap, nested and GREP styles lay over them, as composition does. Nested line styles are left out:
/// they follow the composed lines.
struct Under<'a> {
    styles: &'a Styles,
    base: CharProps,
    overlays: Vec<(Range<usize>, String)>,
    bands: Vec<(usize, Vec<usize>)>,
}

impl<'a> Under<'a> {
    /// Of the paragraph at bytes `r` (without its return) of `st`, with attributes `para` and `base`.
    fn new(styles: &'a Styles, st: &Story, r: Range<usize>, para: &ParaProps, base: CharProps) -> Self {
        let overlays = if r.is_empty() { Vec::new() } else { compose::paragraph_style_overlays(&st.text, r, para, st.vertical) };
        let bands = compose::shape::overlay_bands(&overlays);
        Under { styles, base, overlays, bands }
    }

    fn at(&self, byte: usize) -> CharProps {
        let band = self.bands.partition_point(|(start, _)| *start <= byte).checked_sub(1).and_then(|k| self.bands.get(k));
        let covering = band.map_or(&[][..], |(_, covering)| covering);
        covering.iter().filter_map(|i| self.overlays.get(*i)).fold(self.base.clone(), |props, (_, style)| {
            self.styles.resolve_char(&props, &CharFormat { style: style.clone(), over: CharAttrs::default() })
        })
    }

    /// Where it changes.
    fn cuts(&self) -> impl Iterator<Item = usize> {
        self.bands.iter().map(|(start, _)| *start)
    }
}

/// What a piece of text takes of a look: its character attributes, whether its style too, and the fields it doesn't cover.
type Takes<'a> = (&'a CharFormat, bool, &'a [bool]);

/// Format `f` at byte `at` of a paragraph that goes from `old` to `new`, looking as it did except for what it takes.
fn reformat(old: &Under, new: &Under, at: usize, f: &CharFormat, takes: Option<Takes>) -> CharFormat {
    let styles = old.styles;
    let mut wanted = styles.resolve_char(&old.at(at), f);
    let mut format = CharFormat { style: f.style.clone(), over: CharAttrs::default() };
    let mut own = f.over.clone();
    if let Some((look, with_style, not_covered)) = takes {
        wanted.apply(&look.over);
        if with_style {
            format.style.clone_from(&look.style);
        }
        own.retain_fields(not_covered);
    }
    format.over = styles.resolve_char(&new.at(at), &format).delta(&wanted);
    // Overrides kept as they were, those that repeat the style's value included.
    format.over.merge(&own);
    format
}

/// The name in `d` of a style of `library`, the same document as it was: a style gone by name was renamed when `d` has one
/// `library` hasn't with the same definition.
fn renamed_para<'a>(d: &'a Document, library: &Document, name: &str) -> Option<&'a str> {
    let was = library.styles.para(name).filter(|_| d.styles.para(name).is_none())?;
    let same = |p: &&designcraft_doc::ParagraphStyle| {
        library.styles.para(&p.name).is_none() && (&p.based_on, &p.para, &p.chars) == (&was.based_on, &was.para, &was.chars)
    };
    d.styles.paragraph.iter().find(same).map(|p| p.name.as_str())
}

/// [`renamed_para`] for a character style.
fn renamed_char<'a>(d: &'a Document, library: &Document, name: &str) -> Option<&'a str> {
    let was = library.styles.char_style(name).filter(|_| d.styles.char_style(name).is_none())?;
    let same =
        |c: &&designcraft_doc::CharacterStyle| library.styles.char_style(&c.name).is_none() && (&c.based_on, &c.chars) == (&was.based_on, &was.chars);
    d.styles.character.iter().find(same).map(|c| c.name.as_str())
}

impl TypeLook {
    /// The attributes the character at byte `at` of `st`, a story of `d`, shows.
    pub fn of(d: &Document, st: &Story, at: usize, on: Attrs) -> Option<TypeLook> {
        let (pi, r) = st.paras_touching(at..at).into_iter().next()?;
        let p = st.paras.get(pi)?;
        let (para, base) = d.styles.resolve_para(p);
        let f = st.char_format_of(at);
        let chars = d.styles.resolve_char(&Under::new(&d.styles, st, r, &para, base).at(at), f);
        Some(TypeLook { on, para_style: p.style.clone(), para, char_style: f.style.clone(), chars })
    }

    /// The look as a text of its own in `d`, with the styles and swatches it names brought in from `library`.
    fn adopted(&self, d: &mut Document, library: &Document, swatches: &mut SwatchAdoption, on: Attrs) -> Option<(ParaFormat, CharFormat)> {
        let mut para = ParaProps::common([&self.para]);
        para.retain_fields(&para_fields(on));
        let mut chars = CharProps::common([&self.chars]);
        chars.retain_fields(&char_fields(on));
        let (mut para_style, mut char_style) = (BASIC_PARAGRAPH, NO_CHAR_STYLE);
        if on.has(Attr::ParaStyle) {
            para_style = &self.para_style;
        }
        if on.has(Attr::CharStyle) {
            char_style = &self.char_style;
        }
        let (mut para_style, mut char_style) = (para_style.to_string(), char_style.to_string());
        if swatches.clash == SwatchClash::Keep {
            para_style = renamed_para(d, library, &para_style).map(Into::into).unwrap_or(para_style);
            char_style = renamed_char(d, library, &char_style).map(Into::into).unwrap_or(char_style);
        }
        let mut look = Story::new(StoryId(0));
        look.text = "x".into();
        look.paras = vec![ParaFormat { style: para_style, para, ..Default::default() }];
        look.chars = vec![CharRun { len: 1, format: CharFormat { style: char_style, over: chars } }];
        let adopted = d.adopt_text_styles_and_swatches(library, &mut look, swatches);
        crate::cmd::style::drop_adopted_taken_shortcuts(d, &adopted);
        Some((look.paras.pop()?, look.chars.pop()?.format))
    }

    /// Give `target` of `d` the attributes in `on`: its characters the character attributes, and the paragraphs it touches
    /// the paragraph attributes. The styles and swatches they name come from `library`, the source's; `swatches` is
    /// shared by the targets of one operation. Whether the text changed.
    pub fn apply(&self, d: &mut Document, library: &Document, swatches: &mut SwatchAdoption, target: &Target, on: Attrs) -> bool {
        let on = self.on.and(on);
        let Some((look_para, look_chars)) = self.adopted(d, library, swatches, on) else { return false };
        // A style neither document has isn't applied.
        let para_style = on.has(Attr::ParaStyle) && d.styles.para(&look_para.style).is_some();
        let char_style = on.has(Attr::CharStyle) && (look_chars.style == NO_CHAR_STYLE || d.styles.char_style(&look_chars.style).is_some());
        let (para_off, char_off) = (inverted(&para_fields(on)), inverted(&char_fields(on)));
        let takes: Takes = (&look_chars, char_style, &char_off);

        let Some(st) = d.text_story(target.story, target.cell) else { return false };
        let styles = d.styles.clone();
        let runs: Vec<(Range<usize>, &CharFormat)> = st.runs().collect();
        let mut paras: Vec<(usize, ParaFormat)> = Vec::new();
        let mut pieces: Vec<(Range<usize>, CharFormat)> = Vec::new();
        for (pi, r) in st.paras_touching(target.range.clone()) {
            let Some(old) = st.paras.get(pi) else { continue };
            let (old_para, old_base) = styles.resolve_para(old);
            let mut wanted = old_para.clone();
            wanted.apply(&look_para.para);
            let mut new = old.clone();
            if para_style {
                new.style.clone_from(&look_para.style);
            }
            new.para = ParaAttrs::default();
            let (base, new_base) = styles.resolve_para(&new);
            new.para = base.delta(&wanted);
            let mut own = old.para.clone();
            own.retain_fields(&para_off);
            new.para.merge(&own);
            let before = Under::new(&styles, st, r.clone(), &old_para, old_base);
            let after = Under::new(&styles, st, r.clone(), &wanted, new_base);
            restyle(&runs, r, target, &before, &after, takes, &mut pieces);
            if new != *old {
                paras.push((pi, new));
            }
        }
        if paras.is_empty() && pieces.is_empty() {
            return false;
        }
        let Some(st) = d.text_story_mut(target.story, target.cell) else { return false };
        for (pi, new) in paras {
            st.format_para(pi, |p| *p = new);
        }
        if st.is_empty() {
            // Its one run is empty: the format typing takes.
            if let (Some(run), Some((_, format))) = (st.chars.first_mut(), pieces.pop()) {
                run.format = format;
                st.rev = st.rev.wrapping_add(1);
            }
        } else {
            st.format_pieces(&pieces, |f, new| *f = new.clone());
        }
        true
    }
}

/// The new formats, into `pieces`, of the characters of the paragraph at bytes `r` of the story with `runs`, with its return:
/// those of `target` take the look, and the others look as they did although the paragraph changes under them. Cut
/// wherever the target, a run, or a style laid over the paragraph before or after starts or ends, so each piece has one
/// format.
fn restyle(
    runs: &[(Range<usize>, &CharFormat)],
    r: Range<usize>,
    target: &Target,
    before: &Under,
    after: &Under,
    takes: Takes,
    pieces: &mut Vec<(Range<usize>, CharFormat)>,
) {
    let len = runs.last().map_or(0, |(run, _)| run.end);
    if len == 0 {
        // An empty story: its one run is the format typing takes.
        if let Some((_, f)) = runs.first() {
            let format = reformat(before, after, 0, f, Some(takes));
            if format != **f {
                pieces.push((0..0, format));
            }
        }
        return;
    }
    let whole = r.start..(r.end + 1).min(len);
    let mut cuts: Vec<usize> = [target.range.start, target.range.end].into_iter().chain(before.cuts()).chain(after.cuts()).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let first = runs.partition_point(|(run, _)| run.end <= whole.start);
    for (run, f) in runs.iter().skip(first).take_while(|(run, _)| run.start < whole.end) {
        let (mut at, end) = (run.start.max(whole.start), run.end.min(whole.end));
        let next = cuts.partition_point(|cut| *cut <= at);
        for to in cuts.iter().skip(next).copied().take_while(|cut| *cut < end).chain([end]) {
            if at >= to {
                continue;
            }
            let format = reformat(before, after, at, f, target.range.contains(&at).then_some(takes));
            if format != **f {
                pieces.push((at..to, format));
            }
            at = to;
        }
    }
}
