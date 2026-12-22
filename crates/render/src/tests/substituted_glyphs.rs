//! Preferences › Composition › Substituted Glyphs.

use super::*;

/// The highlight changes the picture only inside the cell of the character a fallback font draws;
/// it is off by default, as exports render, and leaves text whose font is missing to that highlight.
#[test]
fn only_the_cell_of_a_substituted_glyph_is_highlighted() {
    let helper = designcraft_fonts::testing::font_with("DC Test Highlighted Glyph Helper", &['語']).unwrap();
    designcraft_fonts::FontDb::global().add_font(helper);
    let text = "a語b";
    // The columns of pixels the highlight changes, and the cell of the character.
    let highlighted = |family: &str| {
        let mut d = Document::new(&NewDocument::default());
        d.settings.glyph_fallback = true;
        let lid = d.default_layer();
        let (_, sid) = d.add_text_frame(SpreadRef::Doc(0), Rect::new(36.0, 36.0, 336.0, 100.0), lid, text, ParaFormat::default()).unwrap();
        d.story_mut(sid).unwrap().format_chars(0..text.len(), |f| f.over.font_family = Some(family.into()));
        let cache = Cache::new();
        let mut r = Renderer::new();
        r.threads = 0;
        let mut render = |on| {
            let options = RenderOptions { highlight_substituted_glyphs: on, ..Default::default() };
            r.render_page(&d, &cache, 0, 1.0, false, &options).unwrap()
        };
        let (off, on) = (render(false), render(true));
        let columns: Vec<u32> = (0..on.width).filter(|&x| (0..on.height).any(|y| on.pixel(x, y) != off.pixel(x, y))).collect();
        let cs = cache.get(&d, sid, None);
        let glyph = cs.frames[0].lines[0].glyphs.iter().find(|g| g.byte == 1).unwrap();
        (columns, glyph.x.floor() as u32..=(glyph.x + glyph.adv).ceil() as u32)
    };
    let (columns, cell) = highlighted(designcraft_fonts::DEFAULT_FAMILY);
    assert!(!columns.is_empty() && columns.iter().all(|x| cell.contains(x)), "{columns:?}, the cell {cell:?}");
    assert!(highlighted("DC Test No Such Family").0.is_empty(), "the font is substituted, not the glyph");
}
