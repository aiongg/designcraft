//! What becomes in an IDML file of each field of the document, its settings, pages, spreads, items
//! and stories, and of each text attribute. The patterns name every field, so one that is new
//! doesn't compile here until it has its place: written by the exporter, or named by `unwritten`,
//! `unwritten_kinds` or a warning of the writer; and compared by `round_trip_diff`, or not. Other
//! structs (tables, cells, styles, effects, swatches) are not covered.

use designcraft_doc::{CharAttrs, DocSettings, Document, Item, Page, ParaAttrs, Spread, Story};

const _: fn(&Document) = |v| {
    let Document {
        // Written, read back and compared.
        settings: _,
        spreads: _,
        parents: _,
        layers: _, // names
        stories: _,
        styles: _,     // names; what a style is made of is not
        swatches: _,   // names and tints
        conditions: _, // names and visibility
        sections: _,
        hyperlinks: _,
        // Written and read back; the comparison says nothing about them.
        title: _,
        color_groups: _,
        assets: _,
        text_variables: _,
        footnote_options: _,
        xref_formats: _,
        // Written but for the part named here, which the losses name.
        stroke_styles: _,    // renamed built-in types
        inks: _,             // settings of inks without a swatch, All Spots to Process
        mixed_ink_groups: _, // inks that are off
        tocs: _,             // Entire Book
        toc_styles: _,       // Entire Book
        // Not written; the losses name them.
        file_info: _,
        xml: _,
        articles: _,
        presets: _,
        color_profiles: _,
        endnote_options: _,
        data_merge: _,
        bookmarks: _,
        user_words: _,
        removed_words: _,
        hyphenation_exceptions: _,
        index: _,
        // Not written, and nothing names it.
        preflight_state: _,
        // Nothing to lose.
        endnote_story: _,  // follows from the endnotes
        alpha_outlines: _, // made from the images
        dictionaries: _,   // the user's, of the session
        created: _,        // set anew
        modified: _,       // set anew
        next_id: _,        // ids are given anew
        id_floor: _,       // ids are given anew
        laid_parents: _,   // of a copy made to print parent pages
        numbered_as: _,    // of a copy made for output
        font_scope: _,     // of the session
    } = v;
};

const _: fn(&DocSettings) = |v| {
    let DocSettings {
        // Written, read back and compared.
        page_width: _,
        page_height: _,
        facing_pages: _,
        bleed: _,
        slug: _,
        chapter_number: _,
        chapter_style: _,
        chapter_source: _,
        // Written and read back; the comparison says nothing about them.
        intent: _,
        right_to_left_binding: _,
        primary_text_frame: _,
        horizontal_units: _,
        vertical_units: _,
        pasteboard: _,
        keyboard_increment: _,
        lists: _,
        advanced_type: _,
        blend_space: _,
        overprint_black: _,
        ruler_origin: _,
        zero_point: _,
        column_guides_locked: _,
        epub_split: _,
        // Written but for the part named here, which the losses name.
        baseline_grid: _, // its colour
        grid: _,          // its colour
        // Not written; the losses name them.
        margin_color: _,
        column_color: _,
        bleed_color: _,
        slug_color: _,
        kerning_increment: _,
        primary_story: _,
        global_light: _,
        track_changes: _,
        glyph_fallback: _,
        zero_point_locked: _,
        new_object: _,
        output: _,
        compose_using: _,
        // Not written, and nothing names it.
        composition_revision: _,
    } = v;
};

const _: fn(&Item) = |v| {
    let Item {
        // Written, read back and compared.
        name: _,
        layer: _,
        shape: _,
        path: _,
        xf: _,
        fill: _,
        stroke: _,
        corners: _,
        opacity: _,
        levels: _,
        locked: _,
        hidden: _,
        nonprinting: _,
        object_style: _,
        content: _,
        // Written and read back; the comparison says nothing about them.
        blend: _,
        overrides: _,
        alt_text: _,
        isolate: _,
        knockout: _,
        // Written but for the part named here, which the losses name.
        effects: _,        // Global Light
        export_options: _, // all but whether it is decoration
        wrap: _,           // the alpha threshold
        // Not written; the losses name them.
        label: _,
        liquid: _,
        form_field: _,
        live_caption: _,
        media: _,
        button: _,
        hidden_until_triggered: _,
        states: _,
        xml_tag: _,
        flex: _,
        graphic_type: _,
        // Nothing to lose.
        id: _,                 // given anew
        pdf_hidden_layers: _,  // the engine writes a PDF without them
        pdf_layer_override: _, // as `pdf_hidden_layers`
        legacy_button: _,      // read into `button`
        active_state: _,       // of `states`
    } = v;
};

const _: fn(&Page) = |v| {
    let Page {
        // Written, read back and compared.
        width: _,
        height: _,
        margins: _,
        columns: _,
        parent: _,
        // Written and read back; the comparison says nothing about them.
        overridden: _,
        guides: _,
        liquid: _,
        view_rotation: _,
        // Written but for the part named here, which the losses name.
        show_parent_items: _, // one hidden page of a spread
        local_margins: _,     // read as such only where they differ from the parent page's
        // Not written; the losses name them.
        transition: _,
        trap_preset: _,
        // Nothing to lose.
        id: _,                  // given anew
        x: _,                   // follows from the widths
        side: _,                // follows from the place
        show_parent_overlay: _, // of the window
    } = v;
};

const _: fn(&Spread) = |v| {
    let Spread {
        // Written, read back and compared.
        pages: _,
        items: _,
        parent: _,
        flatten: _,
        // Written and read back; the comparison says nothing about them.
        allow_shuffle: _,
        // Not written; the losses name them.
        hidden: _,
        // Nothing to lose.
        id: _, // given anew
    } = v;
};

const _: fn(&Story) = |v| {
    let Story {
        // Written, read back and compared.
        text: _,
        paras: _,
        chars: _,
        frames: _,
        tables: _,
        notes: _,
        xrefs: _,
        objects: _,
        // Written and read back; the comparison says nothing about them.
        direction: _,
        vertical: _,
        optical_margin: _,
        anchors: _,
        // Written but for the part named here, which the losses name.
        index_refs: _, // See and See also
        // Not written; the losses name them.
        frame_grid: _,
        endnotes: _,
        editorial: _,
        link: _,
        file_link: _,
        // Nothing to lose.
        id: _,  // given anew
        rev: _, // of the session
    } = v;
};

const _: fn(&CharAttrs) = |v| {
    let CharAttrs {
        // Written, read back and compared.
        font_family: _,
        font_style: _,
        size: _,
        leading: _,
        fill: _,
        fill_tint: _,
        ruby: _,
        ruby_type: _,
        conditions: _,
        // Written and read back; the comparison says nothing about them.
        kerning: _,
        tracking: _,
        leading_aki: _,
        trailing_aki: _,
        tsume: _,
        jidori: _,
        character_alignment: _,
        leading_model: _,
        kenten_character: _,
        h_scale: _,
        v_scale: _,
        baseline_shift: _,
        skew: _,
        stroke: _,
        stroke_tint: _,
        fill_gradient: _,
        stroke_gradient: _,
        stroke_weight: _,
        stroke_behind_fill: _,
        capitalization: _,
        position: _,
        underline: _,
        strikethrough: _,
        underline_weight: _,
        underline_offset: _,
        underline_color: _,
        underline_tint: _,
        strikethrough_weight: _,
        strikethrough_offset: _,
        strikethrough_color: _,
        strikethrough_tint: _,
        ligatures: _,
        no_break: _,
        tate_chu_yoko: _,
        tate_chu_yoko_x_offset: _,
        tate_chu_yoko_y_offset: _,
        kenten: _,
        warichu: _,
        warichu_lines: _,
        warichu_size: _,
        warichu_line_spacing: _,
        warichu_alignment: _,
        warichu_chars_before_break: _,
        warichu_chars_after_break: _,
        kenten_kind: _,
        kenten_font: _,
        kenten_font_style: _,
        kenten_x_scale: _,
        kenten_y_scale: _,
        kenten_distance: _,
        kenten_position: _,
        kenten_alignment: _,
        kenten_fill: _,
        kenten_fill_tint: _,
        kenten_stroke: _,
        kenten_stroke_tint: _,
        kenten_stroke_weight: _,
        kenten_overprint_fill: _,
        kenten_overprint_stroke: _,
        shatai_magnification: _,
        shatai_angle: _,
        shatai_adjust_rotation: _,
        shatai_adjust_tsume: _,
        ruby_alignment: _,
        ruby_position: _,
        ruby_x_offset: _,
        ruby_y_offset: _,
        ruby_font: _,
        ruby_font_style: _,
        ruby_font_size: _,
        ruby_x_scale: _,
        ruby_y_scale: _,
        ruby_open_type_pro: _,
        ruby_auto_tcy_digits: _,
        ruby_auto_tcy_include_roman: _,
        ruby_auto_tcy_auto_scale: _,
        ruby_overhang: _,
        ruby_overhang_amount: _,
        ruby_parent_spacing: _,
        ruby_auto_align: _,
        ruby_auto_scaling: _,
        ruby_scaling_min: _,
        ruby_fill: _,
        ruby_fill_tint: _,
        ruby_stroke: _,
        ruby_stroke_tint: _,
        ruby_stroke_weight: _,
        ruby_overprint_fill: _,
        ruby_overprint_stroke: _,
        digits: _,
        character_direction: _,
        allow_kashidas: _,
        diacritic_position: _,
        diacritic_x_offset: _,
        diacritic_y_offset: _,
        language: _,
        change: _,
        // Written but for the part named here, which the losses name.
        otf_features: _, // features without an attribute
        // Written but for the part named here, which nothing names.
        glyph_form: _,           // none over a style that has one comes back as the style's
        positional_form: _,      // none over a style that has one comes back as the style's
        kenten_size: _,          // none over a style that has one comes back as the style's
        kenten_character_set: _, // none over a style that has one comes back as the style's
        // Not written; the losses name them.
        ruby_adjust_leading: _,
        xml_tag: _,
    } = v;
};

const _: fn(&ParaAttrs) = |v| {
    let ParaAttrs {
        // Written, read back and compared.
        align: _,
        left_indent: _,
        right_indent: _,
        first_line_indent: _,
        last_line_indent: _,
        space_before: _,
        space_after: _,
        list_type: _,
        list_name: _,
        start_at: _,
        bullet_char: _,
        number_expression: _,
        list_separator: _,
        // Written and read back; the comparison says nothing about them.
        direction: _,
        same_para_style_spacing: _,
        drop_cap_lines: _,
        drop_cap_chars: _,
        drop_cap_align_left: _,
        drop_cap_scale_descenders: _,
        nested_styles: _,
        grep_styles: _,
        nested_line_styles: _,
        grid_align: _,
        composer: _,
        world_ready: _,
        hyphenate: _,
        hyph_min_word: _,
        hyph_after_first: _,
        hyph_before_last: _,
        hyph_limit: _,
        hyph_zone: _,
        hyph_capitalized: _,
        hyph_last_word: _,
        hyph_across_column: _,
        hyph_weight: _,
        word_space_min: _,
        word_space_desired: _,
        word_space_max: _,
        letter_space_min: _,
        letter_space_desired: _,
        letter_space_max: _,
        glyph_scale_min: _,
        glyph_scale_desired: _,
        glyph_scale_max: _,
        auto_leading: _,
        single_word_justify: _,
        kashidas: _,
        keep_with_next: _,
        keep_with_previous: _,
        keep_lines_together: _,
        keep_all_lines: _,
        keep_first: _,
        keep_last: _,
        start_paragraph: _,
        span_columns: _,
        split_inside_gutter: _,
        split_outside_gutter: _,
        tabs: _,
        balance_ragged: _,
        ignore_optical_margin: _,
        kinsoku_hang: _,
        bunri_kinshi: _,
        rensuuji: _,
        treat_ideographic_space_as_space: _,
        auto_tcy: _,
        auto_tcy_include_roman: _,
        rotate_roman: _,
        roman_word_break: _,
        grid_gyoudori: _,
        paragraph_gyoudori: _,
        shading_on: _,
        shading_color: _,
        shading_tint: _,
        shading_overprint: _,
        shading_offsets: _,
        border_on: _,
        border_weights: _,
        border_color: _,
        border_tint: _,
        border_overprint: _,
        border_offsets: _,
        border_cap: _,
        border_join: _,
        border_corners: _,
        border_width: _,
        border_top: _,
        border_bottom: _,
        border_display_if_splits: _,
        border_merge: _,
        border_gap_color: _,
        border_gap_tint: _,
        border_gap_overprint: _,
        shading_corners: _,
        shading_width: _,
        shading_top: _,
        shading_bottom: _,
        shading_clip: _,
        shading_nonprinting: _,
        span_space_before: _,
        span_space_after: _,
        list_level: _,
        bullet_char_style: _,
        number_char_style: _,
        bullet_align: _,
        number_align: _,
        list_tab: _,
        restart_numbers: _,
        restart_after_level: _,
        bullet_font: _,
        // Written but for the part named here, which nothing names.
        drop_cap_style: _,          // none over a style that has one comes back as the style's
        bullet_font_style: _,       // none over a style that has one comes back as the style's
        kinsoku: _,                 // none over a style that has one comes back as the style's
        mojikumi: _,                // none over a style that has one comes back as the style's
        kinsoku_type: _,            // none over a style that has one comes back as the style's
        arabic_justification: _,    // none over a style that has one comes back as the style's
        paragraph_kashida_width: _, // none over a style that has one comes back as the style's
        // Written but for the part named here, which the losses name.
        grid_reference: _, // one whose text is not aligned to the grid
        rule_above: _,     // own dashes
        rule_below: _,     // own dashes
        number_style: _,   // Symbols
        border_type: _,    // own dashes
        // Not written; the losses name them.
        korean_char_breaks: _,
        list_hang: _,
        optical_margin: _,
    } = v;
};
