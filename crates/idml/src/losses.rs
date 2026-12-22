//! What the IDML writer leaves out without refusing the export: [`unwritten_kinds`].

use designcraft_doc::{
    CharAttrs, Content, DocSettings, Document, Effects, GridAlign, InkManager, Item, ObjectStyle, ParaAttrs, Story, StrokeType, Styles, TextWrap,
    TocScope, index,
};

/// What else of `d` than [`unwritten`](crate::unwritten) the writer leaves out, by the name the
/// interface gives it. These don't stop an export: they are settings for other output or for work
/// in the document, or show little on the page. The writer itself warns of what it finds as it
/// writes, such as strokes with dashes of their own. `tests::fields` lists what becomes of the fields
/// of the document, its settings, pages, items, stories and text attributes.
pub fn unwritten_kinds(d: &Document) -> Vec<&'static str> {
    let mut found = document_kinds(d);
    found.extend(settings_kinds(&d.settings));
    found.extend(style_kinds(&d.styles));
    found.extend(text_kinds(d));
    found.extend(item_kinds(d));
    let mut listed = std::collections::HashSet::new();
    found.into_iter().filter_map(|(lost, name)| lost.then_some(name)).filter(|name| listed.insert(*name)).collect()
}

type Kinds = Vec<(bool, &'static str)>;

fn document_kinds(d: &Document) -> Kinds {
    // What else the Ink Manager loses is counted by unwritten.
    let InkManager { all_to_process, to_process, aliases, inks: _, disable_aliases: _, use_lab_for_spots: _ } = &d.inks;
    let spot = |name: &str| {
        d.swatch(name)
            .is_some_and(|s| matches!(s.value, designcraft_color::SwatchValue::Color { color_type: designcraft_color::ColorType::Spot, .. }))
    };
    let inks = *all_to_process || to_process.iter().chain(aliases.iter().map(|(ink, _)| ink)).any(|ink| !spot(ink));
    // A page whose parent items are hidden hides those of the whole spread.
    let hidden_on_one = |s: &designcraft_doc::Spread| {
        let hidden = s.pages.iter().filter(|p| !p.show_parent_items).count();
        hidden > 0 && hidden < s.pages.len()
    };
    let pages = || d.spreads.iter().flat_map(|s| &s.pages);
    // An import takes margins as the page's own only where they differ from the parent page's.
    let like_parent =
        |p: &designcraft_doc::Page| p.local_margins && d.parent_page(p).is_some_and(|q| q.margins == p.margins && q.columns == p.columns);
    let anchored = |source: &designcraft_doc::HyperlinkSource| match source {
        designcraft_doc::HyperlinkSource::Item { id } => d.item(*id).is_none() && d.anchored_item(*id).is_some(),
        designcraft_doc::HyperlinkSource::Text { .. } => false,
    };
    vec![
        (!d.file_info.is_empty(), "File Info"),
        (!d.articles.is_empty(), "articles"),
        (!d.xml.is_empty(), "XML tags"),
        (!d.user_words.is_empty(), "words added to the document's dictionary"),
        (!d.data_merge.is_empty(), "Data Merge settings"),
        (d.index.is_some(), "Generate Index settings"),
        (d.endnote_options != designcraft_doc::EndnoteOptions::default(), "Endnote Options"),
        (
            d.tocs.iter().map(|t| t.scope).chain(d.toc_styles.iter().map(|t| t.scope)).any(|scope| scope == TocScope::EntireBook),
            "Entire Book as the scope of a table of contents",
        ),
        (inks, "All Spots to Process, and ink aliases of inks without a swatch"),
        (
            d.stroke_styles.iter().any(|s| !matches!(s.kind, StrokeType::Stripes { .. } | StrokeType::Dashed { .. } | StrokeType::Dotted)),
            "stroke styles that rename a built-in type",
        ),
        (d.hyperlinks.iter().any(|h| anchored(&h.source)), "hyperlinks of anchored objects"),
        (d.spreads.iter().any(|s| s.hidden), "hidden spreads (they are written as shown)"),
        (d.spreads.iter().any(|s| hidden_on_one(s)), "parent items hidden on one page of a spread (they are hidden on all of it)"),
        (pages().any(|p| p.transition.is_some()), "page transitions"),
        (pages().any(like_parent), "margins of a page's own that equal its parent page's (they follow the parent page)"),
        (d.swatches.iter().any(|s| s.hidden), "colours without a name (they become swatches)"),
    ]
}

fn settings_kinds(s: &DocSettings) -> Kinds {
    let plain = DocSettings::default();
    let view = |s: &DocSettings| {
        let colors = [s.margin_color, s.column_color, s.bleed_color, s.slug_color, s.baseline_grid.color, s.grid.color];
        (colors, s.zero_point_locked)
    };
    vec![
        (view(s) != view(&plain), "the colours of guides and grids, and Lock Zero Point"),
        (s.kerning_increment != plain.kerning_increment, "the kerning increment"),
        (s.new_object != plain.new_object, "the fill and stroke of new objects"),
        (s.track_changes, "Track Changes being on"),
        (s.glyph_fallback, "Draw Missing Glyphs from Fallback Fonts"),
        (s.global_light != plain.global_light, "Global Light (effects keep the angle they have)"),
        (s.primary_story.is_some(), "the primary text flow"),
    ]
}

fn style_kinds(s: &Styles) -> Kinds {
    let plain = Styles::default();
    let defaults = |s: &Styles| {
        [&s.default_paragraph, &s.default_character, &s.default_text_frame, &s.default_graphic_frame, &s.default_table].map(String::clone)
    };
    let shortcuts = s
        .paragraph
        .iter()
        .map(|s| &s.shortcut)
        .chain(s.character.iter().map(|s| &s.shortcut))
        .chain(s.cell.iter().map(|s| &s.shortcut))
        .chain(s.table.iter().map(|s| &s.shortcut));
    vec![
        (defaults(s) != defaults(&plain) || s.graphic_frame_stroke_current != plain.graphic_frame_stroke_current, "the default styles"),
        (shortcuts.into_iter().any(|keys| !keys.is_empty()), "shortcuts of styles"),
        (s.object.iter().any(object_style_loses), "gradient angles, fill overprint, some feathers and the baseline grid in object styles"),
    ]
}

fn object_style_loses(s: &ObjectStyle) -> bool {
    let fill = s.fill.as_ref().is_some_and(|f| f.gradient_angle.is_some() || f.gradient_vector.is_some() || f.overprint);
    let stroke = s.stroke.as_ref().is_some_and(|f| f.gradient_angle.is_some() || f.gradient_vector.is_some());
    let effects = s.effects.as_ref().is_some_and(|e| e.gradient_feather.on || e.directional_feather.on);
    fill || stroke || effects || s.text_frame.as_ref().is_some_and(|t| t.baseline_grid.is_some())
}

/// The formatting of styles and of every text, in table cells and notes too, and the settings of
/// cells.
fn text_kinds(d: &Document) -> Kinds {
    let mut lost = TextLosses::default();
    d.styles.paragraph.iter().for_each(|s| {
        lost.para(&s.para);
        lost.chars(&s.chars);
    });
    d.styles.character.iter().for_each(|s| lost.chars(&s.chars));
    for story in d.stories.values() {
        story.for_each_text(&mut |s: &Story| lost.story(s));
    }
    vec![
        (lost.tags, "XML tags"),
        (lost.ruby_leading, "Ruby Adjusts Leading"),
        (lost.korean_breaks, "Korean line breaks between characters"),
        (lost.optical_margin, "Optical Margin Alignment set on paragraphs"),
        (lost.hang, "which list indents the Bulleted List and Numbered List buttons set (the indents are kept)"),
        (lost.symbol_numbers, "lists numbered with symbols (they become 1, 2, 3)"),
        (lost.captions, "links of captions to their images and tables"),
        (lost.features, "OpenType features IDML has no setting for"),
        (lost.grid, "a grid reference without Align to Grid"),
        (lost.unlinked, "table cells unlinked from their style"),
        (lost.spacing_limit, "Paragraph Spacing Limit of table cells"),
        (lost.see, "the places of See and See also references in the index"),
    ]
}

/// Does the list hold a feature that no IDML attribute gives back?
fn loses_features(list: &[String]) -> bool {
    use designcraft_doc::otf;
    let mut back = Vec::new();
    otf::set_figures(&mut back, otf::figures(list));
    otf::set_stylistic_sets(&mut back, otf::stylistic_sets(list));
    list.iter().any(|tag| !back.contains(tag) && !otf::TOGGLES.iter().any(|(toggle, ..)| *toggle == tag.trim_start_matches('-')))
}

#[derive(Default)]
struct TextLosses {
    ruby_leading: bool,
    tags: bool,
    korean_breaks: bool,
    optical_margin: bool,
    hang: bool,
    symbol_numbers: bool,
    captions: bool,
    features: bool,
    grid: bool,
    unlinked: bool,
    spacing_limit: bool,
    see: bool,
}

impl TextLosses {
    fn chars(&mut self, a: &CharAttrs) {
        self.ruby_leading |= a.ruby_adjust_leading == Some(true);
        self.features |= a.otf_features.as_deref().is_some_and(loses_features);
        self.tags |= a.xml_tag.as_ref().is_some_and(|tag| !tag.is_empty());
    }

    fn para(&mut self, a: &ParaAttrs) {
        self.korean_breaks |= a.korean_char_breaks == Some(true);
        self.optical_margin |= a.optical_margin == Some(true);
        self.hang |= a.list_hang == Some(true);
        self.symbol_numbers |= a.number_style == Some(designcraft_doc::NumberStyle::Symbols);
        self.grid |= a.grid_reference.is_some() && !matches!(a.grid_align, Some(GridAlign::AllLines | GridAlign::FirstLineOnly));
    }

    fn story(&mut self, s: &Story) {
        for p in &s.paras {
            self.para(&p.para);
            self.chars(&p.chars);
            self.captions |= p.caption_of.is_some();
        }
        s.chars.iter().for_each(|run| self.chars(&run.format.over));
        self.captions |= s.objects.iter().any(|o| o.caption_id.is_some());
        self.see |= s.index_refs.iter().any(|r| matches!(r.range, index::IndexRange::See(_) | index::IndexRange::SeeAlso(_)));
        for cell in s.tables.values().flat_map(|t| &t.cells) {
            self.unlinked |= cell.unlinked;
            self.spacing_limit |= cell.paragraph_spacing_limit != 0.0;
        }
    }
}

fn item_kinds(d: &Document) -> Kinds {
    let items = d.placed_items();
    let item = |has: fn(&Item) -> bool| items.iter().any(|it| has(it));
    let story = |has: fn(&Story) -> bool| d.stories.values().any(|s| has(s));
    let global_light = |e: &Effects| {
        [(e.drop_shadow.on, e.drop_shadow.global_light), (e.inner_shadow.on, e.inner_shadow.global_light), (e.bevel.on, e.bevel.global_light)]
            .contains(&(true, true))
    };
    vec![
        (item(|it| !it.xml_tag.is_empty()), "XML tags"),
        (item(|it| it.liquid.is_some()), "liquid layout pins of objects"),
        (
            item(|it| it.export_options.rasterize || it.export_options.page_break_before || !it.export_options.align.is_empty()),
            "Object Export Options for EPUB and HTML",
        ),
        (item(|it| it.wrap.alpha_threshold != TextWrap::default().alpha_threshold), "the alpha threshold of text wrap"),
        (item(|it| it.media.is_some()), "media options"),
        (item(|it| !it.states.is_empty()), "object states"),
        (item(|it| it.hidden_until_triggered), "Hidden Until Triggered"),
        (item(|it| it.live_caption.is_some()), "live captions (their text is kept)"),
        (item(|it| it.flex.is_some()), "Flex Layout"),
        (item(|it| it.graphic_type && matches!(it.content, Content::Unassigned)), "empty graphic frames (they become unassigned frames)"),
        (items.iter().any(|it| global_light(&it.effects)), "Global Light (effects keep the angle they have)"),
        (story(|s| s.frame_grid.is_some()), "frame grids"),
        (story(|s| s.link.is_some() || s.file_link.is_some()), "links of stories to their source"),
        (item(|it| it.button.is_some() || it.form_field.is_some()), "buttons and form fields"),
    ]
}
