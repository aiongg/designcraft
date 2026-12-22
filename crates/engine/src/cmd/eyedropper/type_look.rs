//! The attributes the Eyedropper copies between texts.
//!
//! What it promises: after applying, each attribute whose option is on looks as in the source, and each other one looks
//! as it did, whichever of a style and a local override it comes from. A style name that is copied is applied, and
//! what its definition here says differently from that is set as local overrides. So a source paragraph style of another
//! definition shows its differences as overrides, and copying paragraph attributes alone leaves the look of the
//! characters.

use std::ops::Range;

use designcraft_doc::story::{BASIC_PARAGRAPH, CharFormat, CharRun, NO_CHAR_STYLE, ParaFormat};
use designcraft_doc::{CharAttrs, CharProps, Document, ParaAttrs, ParaProps, Story, StoryId, Styles, SwatchAdoption};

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

/// Format `f` in a paragraph whose character attributes go from `old_base` to `new_base`, looking as it did except for what
/// it takes: the attributes of a look, whether its style too, and the fields it doesn't cover.
fn reformat(styles: &Styles, old_base: &CharProps, new_base: &CharProps, f: &CharFormat, takes: Option<(&CharFormat, bool, &[bool])>) -> CharFormat {
    let mut wanted = styles.resolve_char(old_base, f);
    let mut format = CharFormat { style: f.style.clone(), over: CharAttrs::default() };
    let mut own = f.over.clone();
    if let Some((look, with_style, not_covered)) = takes {
        wanted.apply(&look.over);
        if with_style {
            format.style.clone_from(&look.style);
        }
        own.retain_fields(not_covered);
    }
    format.over = styles.resolve_char(new_base, &format).delta(&wanted);
    // Overrides kept as they were, those that repeat the style's value included.
    format.over.merge(&own);
    format
}

impl TypeLook {
    /// The attributes of the character at byte `at` of `st`, a story of `d`.
    pub fn of(d: &Document, st: &Story, at: usize, on: Attrs) -> Option<TypeLook> {
        let p = st.paras.get(st.para_at(at))?;
        let (para, base) = d.styles.resolve_para(p);
        let f = st.char_format_at(at);
        Some(TypeLook { on, para_style: p.style.clone(), para, char_style: f.style.clone(), chars: d.styles.resolve_char(&base, f) })
    }

    /// Give `target` of `d` the attributes in `on`: its characters the character attributes, and the paragraphs it touches
    /// the paragraph attributes. The styles and swatches they name come from `library`, the source's; `swatches` is
    /// shared by the targets of one operation. Whether the text changed.
    pub fn apply(&self, d: &mut Document, library: &Document, swatches: &mut SwatchAdoption, target: &Target, on: Attrs) -> bool {
        let on = self.on.and(on);
        let (para_on, char_on) = (para_fields(on), char_fields(on));
        // As a text of its own, which takes the names its styles and swatches have in this document.
        let mut para = ParaProps::common([&self.para]);
        para.retain_fields(&para_on);
        let mut chars = CharProps::common([&self.chars]);
        chars.retain_fields(&char_on);
        let (para_style, char_style) = (on.has(Attr::ParaStyle), on.has(Attr::CharStyle));
        let mut look = Story::new(StoryId(0));
        look.text = "x".into();
        look.paras =
            vec![ParaFormat { style: if para_style { self.para_style.as_str() } else { BASIC_PARAGRAPH }.into(), para, ..Default::default() }];
        let style = if char_style { self.char_style.as_str() } else { NO_CHAR_STYLE }.into();
        look.chars = vec![CharRun { len: 1, format: CharFormat { style, over: chars } }];
        d.adopt_text_styles_and_swatches(library, &mut look, swatches);
        let (Some(look_para), Some(look_chars)) = (look.paras.first(), look.chars.first().map(|r| &r.format)) else { return false };
        // A style neither document has isn't applied.
        let para_style = para_style && d.styles.para(&look_para.style).is_some();
        let char_style = char_style && (look_chars.style == NO_CHAR_STYLE || d.styles.char_style(&look_chars.style).is_some());

        let Some(st) = d.text_story(target.story, target.cell) else { return false };
        let styles = d.styles.clone();
        let (para_off, char_off) = (inverted(&para_on), inverted(&char_on));
        let runs: Vec<(Range<usize>, &CharFormat)> = st.runs().filter(|(r, _)| !r.is_empty() || st.is_empty()).collect();
        let mut paras: Vec<(usize, ParaFormat)> = Vec::new();
        let mut pieces: Vec<(Range<usize>, CharFormat)> = Vec::new();
        for (pi, r) in st.paras_touching(target.range.clone()) {
            let Some(old) = st.paras.get(pi) else { continue };
            let (mut wanted, old_base) = styles.resolve_para(old);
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

            // The paragraph's characters with its return, those outside the target included: the new style must not change
            // how they look.
            let whole = r.start..(r.end + 1).min(st.text.len());
            let first = runs.partition_point(|(run, _)| run.end <= whole.start && !st.is_empty());
            for (run, f) in runs.iter().skip(first).take_while(|(run, _)| run.start < whole.end || st.is_empty()) {
                let (a, b) = (run.start.max(whole.start), run.end.min(whole.end));
                let inside = target.range.start.clamp(a, b)..target.range.end.clamp(a, b);
                for (piece, taken) in [(a..inside.start, false), (inside.clone(), true), (inside.end..b, false)] {
                    if piece.is_empty() && !(taken && st.is_empty()) {
                        continue;
                    }
                    let format = reformat(&styles, &old_base, &new_base, f, taken.then_some((look_chars, char_style, char_off.as_slice())));
                    if format != **f {
                        pieces.push((piece, format));
                    }
                }
            }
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
