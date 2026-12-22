//! Eyedropper Options: which attributes the Eyedropper copies, and which option covers each attribute of text.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The five lists of Eyedropper Options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttributeSet {
    Fill,
    Stroke,
    Character,
    Paragraph,
    Object,
}

impl AttributeSet {
    pub const ALL: [AttributeSet; 5] =
        [AttributeSet::Fill, AttributeSet::Stroke, AttributeSet::Character, AttributeSet::Paragraph, AttributeSet::Object];

    pub fn label(self) -> &'static str {
        match self {
            AttributeSet::Fill => "Fill Settings",
            AttributeSet::Stroke => "Stroke Settings",
            AttributeSet::Character => "Character Settings",
            AttributeSet::Paragraph => "Paragraph Settings",
            AttributeSet::Object => "Object Settings",
        }
    }

    /// The set's name in `eyedropper.state` and in status messages.
    pub(super) fn name(self) -> &'static str {
        match self {
            AttributeSet::Fill => "fill",
            AttributeSet::Stroke => "stroke",
            AttributeSet::Character => "character",
            AttributeSet::Paragraph => "paragraph",
            AttributeSet::Object => "object",
        }
    }
}

/// One line of Eyedropper Options.
pub struct Attribute {
    pub(super) attr: Attr,
    pub set: AttributeSet,
    /// Its name in `tool.eyedropperSettings` and in the saved preferences.
    pub key: &'static str,
    pub label: &'static str,
}

macro_rules! attributes {
    ($($attr:ident $set:ident $key:literal $label:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(super) enum Attr { $($attr),* }

        /// Every attribute the Eyedropper can copy, in the dialog's order.
        pub const ATTRIBUTES: &[Attribute] =
            &[$(Attribute { attr: Attr::$attr, set: AttributeSet::$set, key: $key, label: $label }),*];
    };
}

attributes! {
    FillColor Fill "fill.color" "Fill Color";
    FillTint Fill "fill.tint" "Fill Tint";
    FillOverprint Fill "fill.overprint" "Fill Overprint";
    StrokeColor Stroke "stroke.color" "Stroke Color";
    StrokeTint Stroke "stroke.tint" "Stroke Tint";
    StrokeWeight Stroke "stroke.weight" "Weight";
    StrokeType Stroke "stroke.type" "Type";
    StrokeAlign Stroke "stroke.align" "Align";
    StrokeCap Stroke "stroke.cap" "Cap";
    StrokeJoin Stroke "stroke.join" "Join";
    StrokeMiter Stroke "stroke.miterLimit" "Miter Limit";
    StrokeStart Stroke "stroke.start" "Start Arrowhead";
    StrokeEnd Stroke "stroke.end" "End Arrowhead";
    GapColor Stroke "stroke.gapColor" "Gap Color";
    GapTint Stroke "stroke.gapTint" "Gap Tint";
    StrokeOverprint Stroke "stroke.overprint" "Stroke Overprint";
    GapOverprint Stroke "stroke.gapOverprint" "Gap Overprint";
    CharStyle Character "character.style" "Character Style";
    CharFont Character "character.font" "Font";
    CharSize Character "character.size" "Size and Leading";
    CharKerning Character "character.kerning" "Kerning and Tracking";
    CharCase Character "character.case" "Case and Position";
    CharColor Character "character.color" "Color";
    CharUnderline Character "character.underline" "Underline and Strikethrough";
    CharOpenType Character "character.openType" "OpenType Features";
    CharLanguage Character "character.language" "Language and Other";
    ParaStyle Paragraph "paragraph.style" "Paragraph Style";
    ParaIndents Paragraph "paragraph.indents" "Indents and Spacing";
    ParaAlignment Paragraph "paragraph.alignment" "Alignment and Justification";
    ParaTabs Paragraph "paragraph.tabs" "Tabs";
    ParaHyphenation Paragraph "paragraph.hyphenation" "Hyphenation";
    ParaKeep Paragraph "paragraph.keep" "Composition and Keep Options";
    ParaDropCaps Paragraph "paragraph.dropCaps" "Drop Caps and Nested Styles";
    ParaRules Paragraph "paragraph.rules" "Rules";
    ParaBorders Paragraph "paragraph.borders" "Borders and Shading";
    ParaLists Paragraph "paragraph.lists" "Bullets and Numbering";
    ParaGrid Paragraph "paragraph.grid" "Grid";
    Transparency Object "object.transparency" "Transparency";
    Isolation Object "object.isolation" "Isolate Blending and Knockout Group";
    DropShadow Object "object.dropShadow" "Drop Shadow";
    InnerShadow Object "object.innerShadow" "Inner Shadow";
    OuterGlow Object "object.outerGlow" "Outer Glow";
    InnerGlow Object "object.innerGlow" "Inner Glow";
    Bevel Object "object.bevel" "Bevel and Emboss";
    Satin Object "object.satin" "Satin";
    BasicFeather Object "object.basicFeather" "Basic Feather";
    DirectionalFeather Object "object.directionalFeather" "Directional Feather";
    GradientFeather Object "object.gradientFeather" "Gradient Feather";
    Corners Object "object.corners" "Corner Options";
    TextWrap Object "object.textWrap" "Text Wrap";
}

/// A set of attributes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Attrs(u64);

// One bit each.
const _: () = assert!(ATTRIBUTES.len() <= 64);

impl Attrs {
    pub fn of(attrs: &[Attr]) -> Self {
        Attrs(attrs.iter().fold(0, |bits, a| bits | 1 << *a as u64))
    }

    pub fn in_sets(sets: &[AttributeSet]) -> Self {
        ATTRIBUTES.iter().filter(|a| sets.contains(&a.set)).fold(Attrs::default(), |on, a| on.with(a.attr, true))
    }

    /// The attributes read from and given to an object.
    pub fn objects() -> Self {
        Self::in_sets(&[AttributeSet::Fill, AttributeSet::Stroke, AttributeSet::Object])
    }

    /// The attributes read from and given to text.
    pub fn text() -> Self {
        Self::in_sets(&[AttributeSet::Character, AttributeSet::Paragraph])
    }

    /// What `object.matchAttributes` copies.
    pub fn matched() -> Self {
        Self::objects().with(Attr::TextWrap, false).with(Attr::Isolation, false)
    }

    pub fn has(self, a: Attr) -> bool {
        self.0 & (1 << a as u64) != 0
    }

    pub fn with(self, a: Attr, on: bool) -> Self {
        let bit = 1 << a as u64;
        Attrs(if on { self.0 | bit } else { self.0 & !bit })
    }

    pub fn and(self, other: Self) -> Self {
        Attrs(self.0 & other.0)
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The attributes in it, in the dialog's order.
    pub fn list(self) -> impl Iterator<Item = &'static Attribute> {
        ATTRIBUTES.iter().filter(move |a| self.has(a.attr))
    }
}

/// The attributes ticked in Eyedropper Options ([`crate::Prefs::eyedropper`]). Saved as an object of booleans by
/// [`Attribute::key`]; a key this build doesn't know, or a value that isn't a boolean, is left out on load.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Value", into = "Value")]
pub struct EyedropperOptions {
    pub(super) on: Attrs,
}

impl Default for EyedropperOptions {
    /// Everything but Text Wrap.
    fn default() -> Self {
        EyedropperOptions { on: Attrs((1 << ATTRIBUTES.len()) - 1).with(Attr::TextWrap, false) }
    }
}

impl EyedropperOptions {
    pub(super) fn set(&mut self, key: &str, on: bool) -> bool {
        let Some(a) = ATTRIBUTES.iter().find(|a| a.key == key) else { return false };
        self.on = self.on.with(a.attr, on);
        true
    }

    pub fn to_json(self) -> Value {
        Value::Object(ATTRIBUTES.iter().map(|a| (a.key.to_string(), Value::Bool(self.on.has(a.attr)))).collect::<Map<_, _>>())
    }
}

impl From<Value> for EyedropperOptions {
    fn from(v: Value) -> Self {
        let mut options = EyedropperOptions::default();
        for (k, on) in v.as_object().into_iter().flatten() {
            if let Some(on) = on.as_bool() {
                options.set(k, on);
            }
        }
        options
    }
}

impl From<EyedropperOptions> for Value {
    fn from(o: EyedropperOptions) -> Self {
        o.to_json()
    }
}

/// The option that covers character attribute `field` (its snake_case name). None for what belongs to the characters
/// themselves rather than to how they look, which the Eyedropper never copies: their ruby text, conditions, tracked
/// change and XML tag.
pub(super) fn char_option(field: &str) -> Option<Attr> {
    Some(match field {
        "font_family" | "font_style" => Attr::CharFont,
        "size" | "leading" | "leading_model" | "h_scale" | "v_scale" => Attr::CharSize,
        "kerning" | "tracking" | "tsume" | "jidori" | "leading_aki" | "trailing_aki" => Attr::CharKerning,
        "capitalization" | "position" | "baseline_shift" | "skew" => Attr::CharCase,
        "fill" | "fill_tint" | "fill_gradient" | "stroke" | "stroke_tint" | "stroke_gradient" | "stroke_weight" | "stroke_behind_fill" => {
            Attr::CharColor
        }
        "underline"
        | "underline_weight"
        | "underline_offset"
        | "underline_color"
        | "underline_tint"
        | "strikethrough"
        | "strikethrough_weight"
        | "strikethrough_offset"
        | "strikethrough_color"
        | "strikethrough_tint" => Attr::CharUnderline,
        "ligatures" | "otf_features" | "glyph_form" | "positional_form" | "digits" => Attr::CharOpenType,
        "language" | "no_break" | "character_alignment" | "character_direction" | "allow_kashidas" => Attr::CharLanguage,
        "diacritic_position" | "diacritic_x_offset" | "diacritic_y_offset" => Attr::CharLanguage,
        "tate_chu_yoko" | "tate_chu_yoko_x_offset" | "tate_chu_yoko_y_offset" => Attr::CharLanguage,
        "warichu"
        | "warichu_lines"
        | "warichu_size"
        | "warichu_line_spacing"
        | "warichu_alignment"
        | "warichu_chars_before_break"
        | "warichu_chars_after_break" => Attr::CharLanguage,
        "shatai_magnification" | "shatai_angle" | "shatai_adjust_rotation" | "shatai_adjust_tsume" => Attr::CharLanguage,
        "kenten"
        | "kenten_kind"
        | "kenten_character"
        | "kenten_character_set"
        | "kenten_font"
        | "kenten_font_style"
        | "kenten_size"
        | "kenten_x_scale"
        | "kenten_y_scale"
        | "kenten_distance"
        | "kenten_position"
        | "kenten_alignment"
        | "kenten_fill"
        | "kenten_fill_tint"
        | "kenten_stroke"
        | "kenten_stroke_tint"
        | "kenten_stroke_weight"
        | "kenten_overprint_fill"
        | "kenten_overprint_stroke" => Attr::CharLanguage,
        "ruby_type"
        | "ruby_alignment"
        | "ruby_position"
        | "ruby_x_offset"
        | "ruby_y_offset"
        | "ruby_font"
        | "ruby_font_style"
        | "ruby_font_size"
        | "ruby_x_scale"
        | "ruby_y_scale"
        | "ruby_open_type_pro"
        | "ruby_auto_tcy_digits"
        | "ruby_auto_tcy_include_roman"
        | "ruby_auto_tcy_auto_scale"
        | "ruby_overhang"
        | "ruby_overhang_amount"
        | "ruby_parent_spacing"
        | "ruby_auto_align"
        | "ruby_auto_scaling"
        | "ruby_scaling_min"
        | "ruby_adjust_leading"
        | "ruby_fill"
        | "ruby_fill_tint"
        | "ruby_stroke"
        | "ruby_stroke_tint"
        | "ruby_stroke_weight"
        | "ruby_overprint_fill"
        | "ruby_overprint_stroke" => Attr::CharLanguage,
        _ => return None,
    })
}

/// The option that covers paragraph attribute `field` (its snake_case name).
pub(super) fn para_option(field: &str) -> Option<Attr> {
    Some(match field {
        "left_indent" | "right_indent" | "first_line_indent" | "last_line_indent" | "space_before" | "space_after" | "same_para_style_spacing" => {
            Attr::ParaIndents
        }
        "align" | "direction" | "single_word_justify" | "auto_leading" | "balance_ragged" | "optical_margin" | "ignore_optical_margin" => {
            Attr::ParaAlignment
        }
        "word_space_min" | "word_space_desired" | "word_space_max" | "letter_space_min" | "letter_space_desired" | "letter_space_max" => {
            Attr::ParaAlignment
        }
        "glyph_scale_min" | "glyph_scale_desired" | "glyph_scale_max" | "kashidas" | "arabic_justification" | "paragraph_kashida_width" => {
            Attr::ParaAlignment
        }
        "tabs" => Attr::ParaTabs,
        "hyphenate" | "hyph_min_word" | "hyph_after_first" | "hyph_before_last" | "hyph_limit" | "hyph_zone" | "hyph_capitalized"
        | "hyph_last_word" | "hyph_across_column" | "hyph_weight" => Attr::ParaHyphenation,
        "composer" | "world_ready" | "korean_char_breaks" | "roman_word_break" | "rotate_roman" | "auto_tcy" | "auto_tcy_include_roman" => {
            Attr::ParaKeep
        }
        "keep_with_next" | "keep_with_previous" | "keep_lines_together" | "keep_all_lines" | "keep_first" | "keep_last" | "start_paragraph" => {
            Attr::ParaKeep
        }
        "span_columns" | "split_inside_gutter" | "split_outside_gutter" | "span_space_before" | "span_space_after" => Attr::ParaKeep,
        "kinsoku" | "kinsoku_type" | "kinsoku_hang" | "mojikumi" | "bunri_kinshi" | "rensuuji" | "treat_ideographic_space_as_space" => Attr::ParaKeep,
        "drop_cap_lines"
        | "drop_cap_chars"
        | "drop_cap_style"
        | "drop_cap_align_left"
        | "drop_cap_scale_descenders"
        | "nested_styles"
        | "nested_line_styles"
        | "grep_styles" => Attr::ParaDropCaps,
        "rule_above" | "rule_below" => Attr::ParaRules,
        "shading_on"
        | "shading_color"
        | "shading_tint"
        | "shading_overprint"
        | "shading_offsets"
        | "shading_corners"
        | "shading_width"
        | "shading_top"
        | "shading_bottom"
        | "shading_clip"
        | "shading_nonprinting" => Attr::ParaBorders,
        "border_on"
        | "border_weights"
        | "border_color"
        | "border_tint"
        | "border_overprint"
        | "border_offsets"
        | "border_type"
        | "border_cap"
        | "border_join"
        | "border_corners"
        | "border_width"
        | "border_top"
        | "border_bottom"
        | "border_display_if_splits"
        | "border_merge"
        | "border_gap_color"
        | "border_gap_tint"
        | "border_gap_overprint" => Attr::ParaBorders,
        "list_type"
        | "list_name"
        | "list_level"
        | "list_separator"
        | "list_hang"
        | "list_tab"
        | "start_at"
        | "restart_numbers"
        | "restart_after_level"
        | "bullet_char"
        | "bullet_char_style"
        | "bullet_align"
        | "bullet_font"
        | "bullet_font_style"
        | "number_style"
        | "number_expression"
        | "number_char_style"
        | "number_align" => Attr::ParaLists,
        "grid_align" | "grid_reference" | "grid_gyoudori" | "paragraph_gyoudori" => Attr::ParaGrid,
        _ => return None,
    })
}
