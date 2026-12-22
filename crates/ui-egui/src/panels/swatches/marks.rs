//! The Swatches panel's glyphs: the marks at the end of its rows, the colour group folder and the footer's actions.

use craft_ui_widgets::display::Icon;
use craft_ui_widgets::list::ListRow;
use craft_ui_widgets::primitives::{Glyph, IconSpec};
use craft_ui_widgets::style::UiTokens;
use designcraft_color::{ColorType, SwatchValue};
use egui::{Color32, Rect, vec2};

use crate::i18n::tr;
use crate::icons;

/// What a Swatches panel row marks on its right, as InDesign's columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RowMarks {
    /// [None], [Registration] and [Black] can't be edited ([Paper] can).
    pub(super) not_editable: bool,
    pub(super) kind: Option<ColorType>,
    pub(super) mode: Option<RowMode>,
    /// Paint in the swatch overprints because of the swatch.
    pub(super) overprints: bool,
}

/// The colour-mode column: the ink model, or the special swatches' own glyphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RowMode {
    Cmyk,
    Rgb,
    Gray,
    Lab,
    None,
    Registration,
}

/// The marks of `sw`, one of the document's `swatches` (a tint or gradient overprints as the spot colours it uses do).
pub(super) fn row_marks(swatches: &[designcraft_color::swatch::Swatch], sw: &designcraft_color::swatch::Swatch) -> RowMarks {
    use designcraft_color::Color;
    let overprints = designcraft_color::swatch::overprints_by_default(swatches, &sw.name);
    // Paper's colour can be edited, whatever the swatch is called (as the options dialog allows).
    let not_editable = sw.locked && !matches!(sw.value, SwatchValue::Paper { .. });
    match &sw.value {
        SwatchValue::Color { color, color_type } => {
            let mode = match color {
                Color::Cmyk { .. } => RowMode::Cmyk,
                Color::Rgb { .. } => RowMode::Rgb,
                Color::Gray { .. } => RowMode::Gray,
                Color::Lab { .. } => RowMode::Lab,
            };
            RowMarks { not_editable, kind: Some(*color_type), mode: Some(mode), overprints }
        }
        SwatchValue::None => RowMarks { not_editable, kind: None, mode: Some(RowMode::None), overprints },
        SwatchValue::Registration => RowMarks { not_editable, kind: None, mode: Some(RowMode::Registration), overprints },
        _ => RowMarks { not_editable, kind: None, mode: None, overprints },
    }
}

/// A row's accessible name: the swatch's name, then what its marks show (colour type, colour
/// mode, that it can't be edited, that it overprints). [None] and [Registration] say their mode by name.
#[cfg(test)]
pub(super) fn row_label(lang: &str, name: &str, marks: RowMarks) -> String {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_string();
    let mut parts = vec![name.to_string()];
    match marks.kind {
        Some(ColorType::Process) => parts.push(tr("Process")),
        Some(ColorType::Spot) => parts.push(tr("Spot")),
        None => {}
    }
    match marks.mode {
        Some(RowMode::Cmyk) => parts.push(tr("CMYK")),
        Some(RowMode::Rgb) => parts.push(tr("RGB")),
        Some(RowMode::Gray) => parts.push(tr("Gray")),
        Some(RowMode::Lab) => parts.push(tr("Lab")),
        Some(RowMode::None | RowMode::Registration) | None => {}
    }
    if marks.not_editable {
        parts.push(tr("Cannot be edited"));
    }
    if marks.overprints {
        parts.push(tr("Overprints"));
    }
    parts.join(", ")
}

/// Whether accessible name `label` is swatch `name`'s row (its name, then its marks).
#[cfg(test)]
pub(crate) fn names_swatch(label: &str, name: &str) -> bool {
    label.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.starts_with(", "))
}

/// A pencil with a stroke through it: the swatch can't be edited. Drawn in code.
fn paint_not_editable(p: &egui::Painter, r: egui::Rect, ink: egui::Color32) {
    // The pencil: its tip at the lower left, its body up to the right.
    let tip = r.left_bottom() + vec2(1.5, -1.5);
    let d = vec2(1.0, -1.0).normalized();
    let n = vec2(d.y, -d.x) * 1.9;
    let (b0, b1) = (tip + d * 3.4, tip + d * 12.5);
    p.add(egui::Shape::convex_polygon(vec![tip, b0 + n, b0 - n], ink, egui::Stroke::NONE));
    p.add(egui::Shape::convex_polygon(vec![b0 + n, b1 + n, b1 - n, b0 - n], ink, egui::Stroke::NONE));
    // The stroke through it, with a gap of the panel's colour around it so it reads on the body.
    let (s0, s1) = (r.left_top() + vec2(1.5, 1.5), r.right_bottom() - vec2(1.5, 1.5));
    p.line_segment([s0, s1], egui::Stroke::new(3.2, egui::Color32::from_black_alpha(140)));
    p.line_segment([s0, s1], egui::Stroke::new(1.2, ink));
}

/// The colour type: a process colour is a halftone square, a spot colour a disc in a square.
fn paint_color_type(p: &egui::Painter, r: egui::Rect, kind: ColorType, ink: egui::Color32) {
    let sq = egui::Rect::from_center_size(r.center(), vec2(10.0, 10.0));
    p.rect_filled(sq, 0.0, ink);
    if kind == ColorType::Spot {
        p.circle_filled(sq.center(), 3.2, egui::Color32::from_black_alpha(110));
    } else {
        // A fine halftone: a grey square with a light dot screen.
        let dot = egui::Color32::from_black_alpha(70);
        for i in 0..4u8 {
            for j in 0..4u8 {
                let o = if j % 2 == 0 { 1.5 } else { 2.6 };
                p.circle_filled(sq.min + vec2(o + 2.2 * f32::from(i), 1.6 + 2.3 * f32::from(j)), 0.6, dot);
            }
        }
    }
}

/// An ink over another: two squares that overlap, the overlap in both inks and so the darkest part.
fn paint_overprints(p: &egui::Painter, r: egui::Rect, ink: egui::Color32) {
    let sq = egui::Rect::from_center_size(r.center(), vec2(11.0, 11.0));
    let side = vec2(7.0, 7.0);
    let (under, over) = (egui::Rect::from_min_size(sq.min, side), egui::Rect::from_min_size(sq.max - side, side));
    p.rect_filled(under, 0.0, ink.gamma_multiply(0.35));
    p.rect_filled(under.intersect(over), 0.0, ink);
    p.rect_stroke(over, 0.0, egui::Stroke::new(1.0, ink), egui::StrokeKind::Inside);
}

/// The colour mode: CMYK's four inks meeting in the middle, RGB's three primaries, a grey ramp, Lab's
/// two colour axes (green to red across, yellow to blue down) as a diamond on grey,
/// [None]'s red slash and [Registration]'s target.
fn paint_mode(p: &egui::Painter, r: egui::Rect, mode: RowMode, ink: egui::Color32) {
    let sq = egui::Rect::from_center_size(r.center(), vec2(11.0, 11.0));
    let c = sq.center();
    let rgb = egui::Color32::from_rgb;
    match mode {
        RowMode::Cmyk => {
            let corners = [sq.left_top(), sq.right_top(), sq.right_bottom(), sq.left_bottom()];
            // Top, right, bottom, left: magenta, yellow, black, cyan.
            let inks = [rgb(236, 0, 140), rgb(255, 230, 0), rgb(30, 30, 30), rgb(0, 174, 239)];
            for (k, colour) in inks.into_iter().enumerate() {
                let (a, b) = (corners[k], corners[(k + 1) % 4]);
                p.add(egui::Shape::convex_polygon(vec![a, b, c], colour, egui::Stroke::NONE));
            }
            p.rect_stroke(sq, 0.0, egui::Stroke::new(1.0, ink), egui::StrokeKind::Outside);
        }
        RowMode::Rgb => {
            let w = sq.width() / 3.0;
            for (k, colour) in [rgb(230, 40, 40), rgb(40, 190, 60), rgb(40, 90, 230)].into_iter().enumerate() {
                let x = sq.min.x + w * k as f32;
                p.rect_filled(egui::Rect::from_min_max(egui::pos2(x, sq.min.y), egui::pos2(x + w, sq.max.y)), 0.0, colour);
            }
            p.rect_stroke(sq, 0.0, egui::Stroke::new(1.0, ink), egui::StrokeKind::Outside);
        }
        RowMode::Gray => {
            let w = sq.width() / 4.0;
            for k in 0..4u8 {
                let x = sq.min.x + w * f32::from(k);
                p.rect_filled(
                    egui::Rect::from_min_max(egui::pos2(x, sq.min.y), egui::pos2(x + w, sq.max.y)),
                    0.0,
                    egui::Color32::from_gray(255 - 70 * k),
                );
            }
            p.rect_stroke(sq, 0.0, egui::Stroke::new(1.0, ink), egui::StrokeKind::Outside);
        }
        RowMode::Lab => {
            p.rect_filled(sq, 0.0, egui::Color32::from_gray(170));
            let ends = [sq.center_top(), sq.right_center(), sq.center_bottom(), sq.left_center()];
            // Between yellow and red, red and blue, blue and green, green and yellow.
            let hues = [rgb(240, 140, 40), rgb(200, 50, 150), rgb(30, 130, 190), rgb(130, 180, 50)];
            for (k, colour) in hues.into_iter().enumerate() {
                p.add(egui::Shape::convex_polygon(vec![ends[k], ends[(k + 1) % 4], c], colour, egui::Stroke::NONE));
            }
            p.rect_stroke(sq, 0.0, egui::Stroke::new(1.0, ink), egui::StrokeKind::Outside);
        }
        RowMode::None => {
            p.rect_filled(sq, 0.0, egui::Color32::WHITE);
            p.line_segment([sq.left_bottom(), sq.right_top()], egui::Stroke::new(1.5, rgb(220, 30, 30)));
            p.rect_stroke(sq, 0.0, egui::Stroke::new(1.0, ink), egui::StrokeKind::Outside);
        }
        RowMode::Registration => {
            p.rect_stroke(sq, 0.0, egui::Stroke::new(1.0, ink), egui::StrokeKind::Inside);
            p.circle_stroke(c, 3.0, egui::Stroke::new(1.0, ink));
            p.line_segment([c - vec2(4.5, 0.0), c + vec2(4.5, 0.0)], egui::Stroke::new(1.0, ink));
            p.line_segment([c - vec2(0.0, 4.5), c + vec2(0.0, 4.5)], egui::Stroke::new(1.0, ink));
        }
    }
}

/// The footer's three actions, drawn with the app's own artwork.
#[derive(Clone, Copy, craft_ui::contract::MemoProps)]
pub(super) enum FooterAction {
    Group,
    New,
    Delete,
}

impl FooterAction {
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Group => "new-group",
            Self::New => "new-swatch",
            Self::Delete => "delete-swatch",
        }
    }
}

impl Glyph for FooterAction {
    fn paint(&self, painter: &egui::Painter, tokens: &UiTokens, rect: Rect, color: Color32, _mirrored: bool) {
        match self {
            Self::Group => folder(painter, rect, color),
            Self::New => icons::paint(painter, tokens, rect, "plus", color),
            Self::Delete => icons::paint(painter, tokens, rect, "trash", color),
        }
    }
}

/// The folder the colour groups and New Color Group show: the existing artwork, not an icon provider's.
fn folder(painter: &egui::Painter, rect: Rect, color: Color32) {
    let f = Rect::from_center_size(rect.center(), vec2(14.0, 10.0));
    painter.rect_stroke(f, 1.5, egui::Stroke::new(1.2, color), egui::StrokeKind::Inside);
    painter.line_segment([f.left_top() + vec2(1.0, 3.0), f.right_top() + vec2(-1.0, 3.0)], egui::Stroke::new(1.0, color));
}

/// A colour group's folder.
pub(super) static FOLDER: FooterAction = FooterAction::Group;

/// The marks at the end of a swatch row, as the native columns draw them; `Blank` keeps an empty column's room.
#[derive(Clone, Copy, craft_ui::contract::MemoProps)]
enum Mark {
    NotEditable,
    Process,
    Spot,
    Cmyk,
    Rgb,
    Gray,
    Lab,
    NoColor,
    Registration,
    Overprints,
    Blank,
}

impl Glyph for Mark {
    fn paint(&self, painter: &egui::Painter, _tokens: &UiTokens, rect: Rect, color: Color32, _mirrored: bool) {
        match self {
            Mark::NotEditable => paint_not_editable(painter, rect, color),
            Mark::Process => paint_color_type(painter, rect, ColorType::Process, color),
            Mark::Spot => paint_color_type(painter, rect, ColorType::Spot, color),
            Mark::Cmyk => paint_mode(painter, rect, RowMode::Cmyk, color),
            Mark::Rgb => paint_mode(painter, rect, RowMode::Rgb, color),
            Mark::Gray => paint_mode(painter, rect, RowMode::Gray, color),
            Mark::Lab => paint_mode(painter, rect, RowMode::Lab, color),
            Mark::NoColor => paint_mode(painter, rect, RowMode::None, color),
            Mark::Registration => paint_mode(painter, rect, RowMode::Registration, color),
            Mark::Overprints => paint_overprints(painter, rect, color),
            Mark::Blank => {}
        }
    }
}

static NOT_EDITABLE: Mark = Mark::NotEditable;

static PROCESS: Mark = Mark::Process;

static SPOT: Mark = Mark::Spot;

static CMYK: Mark = Mark::Cmyk;

static RGB: Mark = Mark::Rgb;

static GRAY: Mark = Mark::Gray;

static LAB: Mark = Mark::Lab;

static NO_COLOR: Mark = Mark::NoColor;

static REGISTRATION: Mark = Mark::Registration;

static OVERPRINTS: Mark = Mark::Overprints;

static BLANK: Mark = Mark::Blank;

/// The marks at the end of a swatch row, outermost first: the colour mode, the colour type, whether it can be edited
/// and whether it overprints. A row with any mark keeps the first three columns, so the marks stand in line from row to
/// row; the overprint mark is the innermost and takes room only in the rows that have it.
pub(super) fn with_marks<'r>(mut row: ListRow<'r>, lang: &str, marks: RowMarks) -> ListRow<'r> {
    if marks.mode.is_none() && marks.kind.is_none() && !marks.not_editable && !marks.overprints {
        return row;
    }
    let blank = || Icon::new(IconSpec::glyph(&BLANK));
    row = match marks.mode {
        Some(RowMode::Cmyk) => row.trailing_icon(IconSpec::glyph(&CMYK), tr(lang, "CMYK").to_owned()),
        Some(RowMode::Rgb) => row.trailing_icon(IconSpec::glyph(&RGB), tr(lang, "RGB").to_owned()),
        Some(RowMode::Gray) => row.trailing_icon(IconSpec::glyph(&GRAY), tr(lang, "Gray").to_owned()),
        Some(RowMode::Lab) => row.trailing_icon(IconSpec::glyph(&LAB), tr(lang, "Lab").to_owned()),
        Some(RowMode::None) => row.trailing_icon(IconSpec::glyph(&NO_COLOR), tr(lang, "None").to_owned()),
        Some(RowMode::Registration) => row.trailing_icon(IconSpec::glyph(&REGISTRATION), tr(lang, "Registration").to_owned()),
        None => row.trailing_space(blank()),
    };
    row = match marks.kind {
        Some(ColorType::Process) => row.trailing_icon(IconSpec::glyph(&PROCESS), tr(lang, "Process").to_owned()),
        Some(ColorType::Spot) => row.trailing_icon(IconSpec::glyph(&SPOT), tr(lang, "Spot").to_owned()),
        None => row.trailing_space(blank()),
    };
    row = if marks.not_editable {
        row.trailing_icon(IconSpec::glyph(&NOT_EDITABLE), tr(lang, "Cannot be edited").to_owned())
    } else {
        row.trailing_space(blank())
    };
    if marks.overprints { row.trailing_icon(IconSpec::glyph(&OVERPRINTS), tr(lang, "Overprints").to_owned()) } else { row }
}

/// The colour-mode mark of `mode`, for a list of modes; HSB is entered as RGB and has none of its own.
pub(crate) fn mode_icon(mode: crate::color_entry::EntryMode) -> Option<IconSpec<'static>> {
    use crate::color_entry::EntryMode;
    let mark = match mode {
        EntryMode::Cmyk => &CMYK,
        EntryMode::Rgb => &RGB,
        EntryMode::Lab => &LAB,
        EntryMode::Gray => &GRAY,
        EntryMode::Hsb => return None,
    };
    Some(IconSpec::glyph(mark))
}
