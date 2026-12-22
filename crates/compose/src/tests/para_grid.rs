//! Lines on the baseline grid in turned frames, cells and footnotes, the Japanese composers over
//! Latin and Korean text, and the glyphs a fallback font draws.

use super::*;
use designcraft_doc::{Cell, CharAttrs, FrameBaselineGrid, FrameGridRelative, Leading};

const START: f64 = 36.0;
const STEP: f64 = 12.0;

fn aligned() -> ParaAttrs {
    ParaAttrs { grid_align: Some(GridAlign::AllLines), ..Default::default() }
}

fn lead(story: &mut Story, points: f64) {
    let end = story.text.len();
    for p in &mut story.paras {
        p.chars.leading = Some(Leading::Points(points));
    }
    story.format_chars(0..end, |f| f.over.merge(&CharAttrs { leading: Some(Leading::Points(points)), ..Default::default() }));
}

/// The baselines of three lines, 14 pt apart without a grid, in a frame placed by `xf` in a
/// document of `revision` with a 12 pt grid.
fn baselines(revision: u32, xf: Affine, para: ParaAttrs, own: Option<FrameBaselineGrid>) -> Vec<f64> {
    let (mut d, sid, fid) = doc_with("One\nTwo\nThree", Rect::new(0.0, 0.0, 150.0, 200.0), para);
    d.settings.composition_revision = revision;
    d.settings.baseline_grid.start = START;
    d.settings.baseline_grid.increment = STEP;
    lead(d.story_mut(sid).unwrap(), 14.0);
    let item = d.item_mut(fid).unwrap();
    item.xf = xf;
    item.text_frame_mut().unwrap().options.baseline_grid = own;
    let cs = compose_story(&d, sid, &ComposeOptions::default());
    let ys: Vec<f64> = all_lines(&cs).iter().map(|l| l.baseline).collect();
    assert_eq!(ys.len(), 3);
    ys
}

/// Under the current rules a frame turned by 180° or flipped top to bottom sets its lines on the
/// page's grid lines, or on those of its own grid measured from the page. An earlier document sets
/// them as with no alignment, and so does a frame turned by any other angle under both.
#[test]
fn an_upside_down_frame_takes_the_page_grid_under_the_current_rules() {
    let at = |linear: Affine| Affine::translate((300.0, 405.3)) * linear;
    let own = FrameBaselineGrid { relative_to: FrameGridRelative::TopOfPage, ..FrameBaselineGrid::new(5.0, 17.0) };
    for upside_down in [at(Affine::rotate(std::f64::consts::PI)), at(Affine::scale_non_uniform(1.0, -1.0))] {
        for (own, grid) in [(None, (START, STEP)), (Some(own), (5.0, 17.0))] {
            let new: Vec<f64> = baselines(2, upside_down, aligned(), own).iter().map(|y| (upside_down * Point::new(0.0, *y)).y).collect();
            assert!(new.iter().all(|y| on_grid(*y, grid)), "{new:?}");
            assert!(new.windows(2).all(|w| w[0] > w[1]), "one below the other in the frame, so up the page: {new:?}");
            assert_eq!(baselines(1, upside_down, aligned(), own), baselines(1, upside_down, ParaAttrs::default(), own));
        }
    }
    for angle in [1.75_f64, 90.0, 178.0] {
        let turned = at(Affine::rotate(angle.to_radians()));
        for revision in [1, 2] {
            assert_eq!(baselines(revision, turned, aligned(), None), baselines(revision, turned, ParaAttrs::default(), None), "{angle}°");
        }
    }
}

/// Each line goes to the first grid line at or below where its leading puts it, and never shares
/// one: 14 pt leading skips a line, 6 pt leading doesn't close up. A cell and a footnote keep their
/// own leading, and the text after the table is back on the grid.
#[test]
fn lines_step_by_whole_grid_lines_outside_cells_and_footnotes() {
    let grid = (0.0, STEP);
    let para = || ParaFormat { para: aligned(), ..Default::default() };
    for (leading, steps) in [(14.0, 2.0), (12.0, 1.0), (6.0, 1.0)] {
        let (mut d, sid, fid) = doc_with("One\nTwo\nThree\n", Rect::new(0.0, 0.0, 300.0, 600.0), aligned());
        d.item_mut(fid).unwrap().text_frame_mut().unwrap().options.baseline_grid = Some(FrameBaselineGrid::new(0.0, STEP));
        let story = d.story_mut(sid).unwrap();
        lead(story, leading);
        let end = story.len();
        let mut table = designcraft_doc::Table::new(1, 1, 1, 0, 0, 200.0);
        table.cells[0] = Cell::with_text("In a cell\nand on", para());
        lead(&mut table.cells[0].text, 17.0);
        story.insert_table(end, table);
        let end = story.len();
        story.insert(end, "\nAfter");
        story.insert_note(3, "A note\nand on", para());
        lead(&mut Arc::make_mut(&mut story.notes[0]).text, 17.0);
        d.check().unwrap();
        let cs = compose_story(&d, sid, &ComposeOptions::default());
        let ft = &cs.frames[0];
        let ys: Vec<f64> = ft.lines.iter().take(3).map(|l| l.baseline).collect();
        assert!(ys.iter().all(|y| on_grid(*y, grid)), "{ys:?}");
        assert!(ys.windows(2).all(|w| (w[1] - w[0] - steps * STEP).abs() < 1e-6), "{leading} pt leading: {ys:?}");
        assert!(on_grid(ft.lines.last().unwrap().baseline, grid), "after the table");
        for (place, text) in [("cell", &ft.tables[0].cells[0].text), ("footnote", &ft.notes[0].text)] {
            let lines = &text.frames[0].lines;
            assert!((lines[1].baseline - lines[0].baseline - 17.0).abs() < 1e-6, "{place}");
        }
    }
}

/// Where each line starts and ends in the text, and its glyphs' places.
fn set_lines(d: &Document, sid: StoryId) -> Vec<(Range<usize>, Vec<f64>)> {
    all_lines(&compose_story(d, sid, &ComposeOptions::default())).iter().map(|l| (l.range.clone(), l.glyphs.iter().map(|g| g.x).collect())).collect()
}

/// The hint under a Japanese composer: Latin text breaks like the World-Ready composer of the same kind.
#[test]
fn latin_text_breaks_the_same_under_japanese_and_world_ready_composers() {
    for (japanese, western) in [(Composer::Japanese, Composer::Paragraph), (Composer::JapaneseSingleLine, Composer::SingleLine)] {
        for align in [Align::Left, Align::LeftJustified] {
            let set = |composer| {
                let para = ParaAttrs { composer: Some(composer), world_ready: Some(true), align: Some(align), ..Default::default() };
                let (d, sid, _) = doc_with(LOREM, Rect::new(0.0, 0.0, 170.0, 900.0), para);
                set_lines(&d, sid)
            };
            assert_eq!(set(japanese), set(western), "{japanese:?} {align:?}");
        }
    }
}

/// `text` in the Korean stand-in font, `width` wide, in a document of `revision`.
fn korean(revision: u32, text: &str, width: f64, para: ParaAttrs) -> (Document, StoryId) {
    let (mut d, sid) = korean_doc(text, "Korean", para);
    d.settings.composition_revision = revision;
    let fid = d.story(sid).unwrap().frames[0];
    d.item_mut(fid).unwrap().path = designcraft_geom::shapes::rectangle(Rect::new(0.0, 0.0, width, 900.0));
    (d, sid)
}

/// The narrowest word space inside the lines, the last line left out.
fn narrowest_space(d: &Document, sid: StoryId) -> f64 {
    let cs = compose_story(d, sid, &ComposeOptions::default());
    let lines = all_lines(&cs);
    let spaces = lines[..lines.len() - 1].iter().flat_map(|l| &l.glyphs).filter(|g| g.visible && g.rendered_char == ' ');
    spaces.map(|g| g.adv).fold(f64::INFINITY, f64::min)
}

/// Justified Korean text under a Japanese composer fills one line after another and never closes
/// its word spaces up, as InDesign sets it. An earlier document keeps total fit and spaces that
/// shrink. A first line's nested style ends with that line under both, as both measure it with the
/// breaker that sets it.
#[test]
fn justified_korean_fills_its_lines_under_the_current_rules() {
    let para = |char_breaks| ParaAttrs {
        composer: Some(Composer::Japanese),
        align: Some(Align::LeftJustified),
        korean_char_breaks: Some(char_breaks),
        ..Default::default()
    };
    let (left, sid) = korean(2, KO_WORDS, 900.0, ParaAttrs::default());
    let cs = compose_story(&left, sid, &ComposeOptions::default());
    let space = all_lines(&cs)[0].glyphs.iter().find(|g| g.rendered_char == ' ').unwrap().adv;
    let (mut moved, mut closed_up) = (false, false);
    for char_breaks in [false, true] {
        for width in (70..150).map(f64::from) {
            let [(old, _), (new, sid)] = [1, 2].map(|revision| korean(revision, KO_WORDS, width, para(char_breaks)));
            assert!(narrowest_space(&new, sid) > space - 1e-6, "{width} pt: a word space closed up");
            // First fit with no shrink is what the single-line composer does with a minimum of 100%.
            let filled = ParaAttrs { composer: Some(Composer::SingleLine), word_space_min: Some(1.0), ..para(char_breaks) };
            let (filled, _) = korean(1, KO_WORDS, width, filled);
            assert_eq!(set_lines(&new, sid), set_lines(&filled, sid), "{width} pt");
            moved |= set_lines(&new, sid) != set_lines(&old, sid);
            closed_up |= narrowest_space(&old, sid) < space - 1e-6;
            for mut d in [old, new] {
                let chars = CharAttrs { fill: Some("[Registration]".into()), ..Default::default() };
                let lead = designcraft_doc::CharacterStyle { name: "Lead".into(), based_on: None, chars, shortcut: String::new() };
                Arc::make_mut(&mut d.styles).character.push(lead);
                let nested = designcraft_doc::NestedLineStyle { style: "Lead".into(), lines: 1 };
                d.story_mut(sid).unwrap().paras[0].para.nested_line_styles = Some(vec![nested]);
                let cs = compose_story(&d, sid, &ComposeOptions::default());
                for (i, l) in all_lines(&cs).iter().enumerate() {
                    let styled = |g: &PlacedGlyph| cs.styles[g.style as usize].fill == "[Registration]";
                    assert!(l.glyphs.iter().filter(|g| g.len > 0 && g.visible).all(|g| styled(g) == (i == 0)), "{width} pt, line {i}");
                }
            }
        }
    }
    assert!(moved && closed_up, "an earlier document sets some of these widths otherwise: {moved}, {closed_up}");
}

/// The new rule for Korean reaches nothing else: Korean that isn't justified or is under a Western
/// composer, Japanese, and a paragraph that is mostly Latin set the same under both.
#[test]
fn other_text_keeps_its_lines_under_the_current_rules() {
    let justified = |composer| ParaAttrs { composer: Some(composer), align: Some(Align::LeftJustified), ..Default::default() };
    let latin = format!("{LOREM} 한국어");
    let cases = [
        ("Korean, left", KO_WORDS, ParaAttrs { composer: Some(Composer::Japanese), ..Default::default() }),
        ("Korean, Western composer", KO_WORDS, justified(Composer::Paragraph)),
        ("Japanese", "日本語の文章は文字ごとに改行します。日本語の文章は文字ごとに改行します。", justified(Composer::Japanese)),
        ("mostly Latin", &latin, justified(Composer::Japanese)),
    ];
    for (name, text, para) in cases {
        for width in [90.0, 110.0, 130.0, 170.0] {
            let [(old, _), (new, sid)] = [1, 2].map(|revision| korean(revision, text, width, para.clone()));
            assert_eq!(set_lines(&new, sid), set_lines(&old, sid), "{name}, {width} pt");
        }
    }
}

/// A glyph is marked where a fallback font draws a character its font lacks: not the characters
/// around it, not one that shows nothing, and not in text whose font isn't installed.
#[test]
fn only_glyphs_a_fallback_font_draws_are_marked() {
    use designcraft_fonts::testing::font_with;
    FontDb::global().add_font(font_with("DC Test Substituted Glyph Helper", &['語', '\u{200B}']).unwrap());
    let text = "a語\u{200B}b";
    let marked = |family: &str, fallback: bool| {
        let (mut d, sid, _) = doc_with(text, Rect::new(0.0, 0.0, 300.0, 100.0), ParaAttrs::default());
        d.settings.glyph_fallback = fallback;
        d.story_mut(sid).unwrap().format_chars(0..text.len(), |f| f.over.font_family = Some(family.into()));
        let cs = compose_story(&d, sid, &ComposeOptions::default());
        let glyphs = all_lines(&cs).into_iter().flat_map(|l| &l.glyphs);
        glyphs.filter_map(|g| cs.substituted_for(g).map(|font| (g.byte, font.family.clone()))).collect::<Vec<_>>()
    };
    let font = designcraft_fonts::DEFAULT_FAMILY;
    assert_eq!(marked(font, true), [(1, font.to_owned())]);
    assert!(marked(font, false).is_empty(), "drawn as the font's missing-glyph box");
    assert!(marked("DC Test No Such Family", true).is_empty(), "the font is substituted, not the glyph");
}
