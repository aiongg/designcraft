//! The Swatches panel's glyphs: the marks at the end of its rows and in its tiles' corners, the colour group folder and
//! the footer's buttons.

use craft_ui_widgets::contract::Props as _;
use craft_ui_widgets::display::Icon;
use craft_ui_widgets::list::ListRow;
use craft_ui_widgets::primitives::{ContentPainterCx, Glyph, IconSpec};
use craft_ui_widgets::style::UiTokens;
use designcraft_color::mixed::percent_text;
use designcraft_color::swatch::{FindSwatch, overprints_by_default_with};
use designcraft_color::{ColorType, GradientShape, InkPart, InkRef, MixedInk, Swatch, SwatchKind, SwatchMode};
use egui::{Color32, Pos2, Rect, Vec2, pos2, vec2};

use super::view::SwatchFilter;
use crate::i18n::tr;
use crate::icons;
use crate::theme::Tokens;

/// What a Swatches panel row marks on its right, as InDesign's columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RowMarks {
    /// [None], [Registration] and [Black] can't be edited ([Paper] can), nor can a colour a placed graphic defines.
    pub(super) not_editable: bool,
    pub(super) kind: Option<ColorType>,
    pub(super) mode: Option<RowMode>,
    /// Paint in the swatch overprints because of the swatch.
    pub(super) overprints: bool,
}

/// The colour-mode column: the ink model, how a gradient runs, or the special swatches' own glyphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RowMode {
    Cmyk,
    Rgb,
    Gray,
    Lab,
    Linear,
    Radial,
    None,
    Registration,
    MixedInk,
}

impl RowMode {
    fn label(self) -> &'static str {
        match self {
            RowMode::Cmyk => "CMYK",
            RowMode::Rgb => "RGB",
            RowMode::Gray => "Gray",
            RowMode::Lab => "Lab",
            RowMode::Linear => "Linear Gradient",
            RowMode::Radial => "Radial Gradient",
            RowMode::None => "None",
            RowMode::Registration => "Registration",
            RowMode::MixedInk => "Mixed ink",
        }
    }
}

fn type_label(color_type: ColorType) -> &'static str {
    match color_type {
        ColorType::Process => "Process",
        ColorType::Spot => "Spot",
    }
}

const NOT_EDITABLE_LABEL: &str = "Cannot be edited";

const OVERPRINTS_LABEL: &str = "Overprints";

/// The marks of `sw`, which a placed graphic defines when `placed`; a tint has the type and mode of its base in
/// `swatches`, and a tint or gradient overprints as the spot colours it uses do.
pub(super) fn row_marks(sw: &Swatch, placed: bool, find: FindSwatch<'_, '_>) -> RowMarks {
    let kind = sw.kind();
    let mode = match kind {
        SwatchKind::None => Some(RowMode::None),
        SwatchKind::Registration => Some(RowMode::Registration),
        SwatchKind::Paper => None,
        SwatchKind::Gradient(GradientShape::Linear) => Some(RowMode::Linear),
        SwatchKind::Gradient(GradientShape::Radial) => Some(RowMode::Radial),
        _ => match sw.mode_with(find) {
            Some(SwatchMode::Cmyk) => Some(RowMode::Cmyk),
            Some(SwatchMode::Rgb) => Some(RowMode::Rgb),
            Some(SwatchMode::Gray) => Some(RowMode::Gray),
            Some(SwatchMode::Lab) => Some(RowMode::Lab),
            Some(SwatchMode::MixedInk) => Some(RowMode::MixedInk),
            _ => None,
        },
    };
    // Paper's colour can be edited, whatever the swatch is called (as the options dialog allows).
    RowMarks {
        not_editable: placed || sw.locked && kind != SwatchKind::Paper,
        kind: sw.color_type_with(find),
        mode,
        overprints: overprints_by_default_with(find, &sw.name),
    }
}

/// A row's accessible name: the swatch's name, then what its marks show (colour type, colour
/// mode, that it can't be edited, that it overprints). [None] and [Registration] say their mode by name.
pub(super) fn row_label(lang: &str, name: &str, marks: RowMarks) -> String {
    let mode = marks.mode.filter(|mode| !matches!(mode, RowMode::None | RowMode::Registration));
    let parts = [
        marks.kind.map(type_label),
        mode.map(RowMode::label),
        marks.not_editable.then_some(NOT_EDITABLE_LABEL),
        marks.overprints.then_some(OVERPRINTS_LABEL),
    ];
    parts.into_iter().flatten().fold(name.to_owned(), |label, part| format!("{label}, {}", tr(lang, part)))
}

/// The inks of the mixed ink `mix` in words, spot inks first: "Gold 50%, Cyan 20%". An ink that is off is left out.
pub(super) fn inks_text(lang: &str, mix: &MixedInk) -> String {
    let on = || mix.parts.iter().filter(|part| part.included);
    let word = |part: &InkPart| {
        let name = match &part.ink {
            InkRef::Process(ink) => tr(lang, ink.name()),
            InkRef::Spot(name) => name.as_str(),
        };
        format!("{name} {}", percent_text(part.percent))
    };
    on().filter(|part| part.ink.is_spot()).chain(on().filter(|part| !part.ink.is_spot())).map(word).collect::<Vec<_>>().join(", ")
}

/// The mark in the corner of a chip shown without its name: a triangle, with a dot for a spot colour and two for a mixed
/// ink.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Corner {
    Process,
    Spot,
    Mixed,
}

/// The corner mark of `sw`. Special swatches and gradients have none, nor has a tint of a process colour in `swatches`.
pub(super) fn corner(sw: &Swatch, find: FindSwatch<'_, '_>) -> Option<Corner> {
    match sw.kind() {
        SwatchKind::Process => Some(Corner::Process),
        SwatchKind::Spot => Some(Corner::Spot),
        SwatchKind::MixedInk => Some(Corner::Mixed),
        SwatchKind::Tint => (sw.color_type_with(find) == Some(ColorType::Spot)).then_some(Corner::Spot),
        _ => None,
    }
}

/// Paints `mark` in the bottom right corner of the chip `r`, edged so it shows on any colour.
pub(super) fn paint_corner(p: &egui::Painter, r: Rect, mark: Corner) {
    let t = Tokens::get(p.ctx());
    let side = r.width() * 0.5;
    let corner = r.right_bottom();
    let points = vec![corner, corner - vec2(side, 0.0), corner - vec2(0.0, side)];
    p.add(egui::Shape::convex_polygon(points, t.panel, egui::Stroke::new(1.0, t.text)));
    let dots: &[Vec2] = match mark {
        Corner::Process => &[],
        Corner::Spot => &[Vec2::splat(0.3)],
        Corner::Mixed => &[vec2(0.55, 0.2), vec2(0.2, 0.42)],
    };
    for at in dots {
        p.circle_filled(corner - *at * side, side * 0.17, t.text);
    }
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

/// A drop of ink with its round part, of radius `r`, around `c` and its tip above.
fn drop_shape(c: Pos2, r: f32, fill: Color32, edge: egui::Stroke) -> egui::Shape {
    const STEPS: u8 = 12;
    // The lines from the tip meet the round part 56 degrees to either side of the top.
    let round = (0..=STEPS).map(|k| {
        let turn = (-34.0 + 248.0 * f32::from(k) / f32::from(STEPS)).to_radians();
        c + Vec2::angled(turn) * r
    });
    let points = std::iter::once(c - vec2(0.0, 1.8 * r)).chain(round).collect();
    egui::Shape::convex_polygon(points, fill, edge)
}

/// A mixed ink: two overlapping drops in `sq`, one filled and one drawn as its outline.
fn paint_mix(p: &egui::Painter, sq: Rect, ink: Color32) {
    let r = sq.width() * 0.27;
    let y = sq.bottom() - r - 0.5;
    let edge = egui::Stroke::new(1.0, ink);
    p.add(drop_shape(pos2(sq.left() + r + 0.5, y), r, ink, egui::Stroke::NONE));
    p.add(drop_shape(pos2(sq.right() - r - 0.5, y), r, Color32::TRANSPARENT, edge));
}

/// The parent of a mixed ink group: the drops of a mixed ink over a line that holds them.
fn paint_mixed_group(p: &egui::Painter, r: Rect, ink: Color32) {
    let sq = Rect::from_center_size(r.center(), vec2(14.0, 12.0));
    paint_mix(p, Rect::from_min_size(sq.min + vec2(2.0, 0.0), vec2(10.0, 9.0)), ink);
    let edge = egui::Stroke::new(1.2, ink);
    for (from, to) in [(sq.left_bottom(), sq.right_bottom()), (sq.left_bottom(), sq.left_center()), (sq.right_bottom(), sq.right_center())] {
        p.line_segment([from, to], edge);
    }
}

/// A grey `k` steps along a ramp of `n` from dark to light.
fn ramp_grey(k: u8, n: u8) -> Color32 {
    Color32::from_gray(30 + (225 / (n - 1)) * k)
}

/// The colour mode: CMYK's four inks meeting in the middle, RGB's three primaries, a grey ramp, Lab's
/// two colour axes (green to red across, yellow to blue down) as a diamond on grey, a gradient's ramp across or out from
/// the middle,
/// [None]'s red slash, [Registration]'s target and a mixed ink's two drops.
fn paint_mode(p: &egui::Painter, r: egui::Rect, mode: RowMode, ink: egui::Color32) {
    let sq = egui::Rect::from_center_size(r.center(), vec2(11.0, 11.0));
    let c = sq.center();
    let rgb = egui::Color32::from_rgb;
    match mode {
        RowMode::MixedInk => paint_mix(p, sq, ink),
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
        RowMode::Linear => {
            const STEPS: u8 = 6;
            let w = sq.width() / f32::from(STEPS);
            for k in 0..STEPS {
                let x = sq.min.x + w * f32::from(k);
                p.rect_filled(Rect::from_min_max(pos2(x, sq.min.y), pos2(x + w, sq.max.y)), 0.0, ramp_grey(k, STEPS));
            }
            p.rect_stroke(sq, 0.0, egui::Stroke::new(1.0, ink), egui::StrokeKind::Outside);
        }
        RowMode::Radial => {
            const RINGS: u8 = 4;
            p.rect_filled(sq, 0.0, ramp_grey(0, RINGS));
            for k in 1..RINGS {
                p.circle_filled(c, sq.width() * 0.5 * f32::from(RINGS - k) / f32::from(RINGS - 1), ramp_grey(k, RINGS));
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

/// The footer's filter buttons: four chips, one plain chip, a ramp, a folder.
impl Glyph for SwatchFilter {
    fn paint(&self, painter: &egui::Painter, _tokens: &UiTokens, rect: Rect, color: Color32, _mirrored: bool) {
        let sq = Rect::from_center_size(rect.center(), vec2(11.0, 11.0));
        match self {
            SwatchFilter::All => {
                for (k, at) in [sq.left_top(), sq.right_top(), sq.left_bottom(), sq.right_bottom()].into_iter().enumerate() {
                    let chip = Rect::from_two_pos(at, sq.center()).shrink2(vec2(0.5, 0.5));
                    if k == 0 || k == 3 {
                        painter.rect_filled(chip, 0.0, color);
                    } else {
                        painter.rect_stroke(chip, 0.0, egui::Stroke::new(1.0, color), egui::StrokeKind::Inside);
                    }
                }
            }
            SwatchFilter::Color => {
                painter.rect_filled(sq, 0.0, color);
            }
            SwatchFilter::Gradient => {
                const STEPS: u8 = 5;
                let w = sq.width() / f32::from(STEPS);
                for k in 0..STEPS {
                    let x = sq.min.x + w * f32::from(k);
                    let strength = f32::from(k + 1) / f32::from(STEPS);
                    painter.rect_filled(Rect::from_min_max(pos2(x, sq.min.y), pos2(x + w, sq.max.y)), 0.0, color.gamma_multiply(strength));
                }
                painter.rect_stroke(sq, 0.0, egui::Stroke::new(1.0, color), egui::StrokeKind::Inside);
            }
            SwatchFilter::Groups => folder(painter, rect, color),
        }
    }
}

/// The filter's glyph.
pub(super) fn filter_icon(filter: SwatchFilter) -> IconSpec<'static> {
    static ALL: SwatchFilter = SwatchFilter::All;
    static COLOR: SwatchFilter = SwatchFilter::Color;
    static GRADIENT: SwatchFilter = SwatchFilter::Gradient;
    static GROUPS: SwatchFilter = SwatchFilter::Groups;
    IconSpec::glyph(match filter {
        SwatchFilter::All => &ALL,
        SwatchFilter::Color => &COLOR,
        SwatchFilter::Gradient => &GRADIENT,
        SwatchFilter::Groups => &GROUPS,
    })
}

/// The folder the colour groups and New Color Group show: the existing artwork, not an icon provider's.
fn folder(painter: &egui::Painter, rect: Rect, color: Color32) {
    let f = Rect::from_center_size(rect.center(), vec2(14.0, 10.0));
    painter.rect_stroke(f, 1.5, egui::Stroke::new(1.2, color), egui::StrokeKind::Inside);
    painter.line_segment([f.left_top() + vec2(1.0, 3.0), f.right_top() + vec2(-1.0, 3.0)], egui::Stroke::new(1.0, color));
}

/// A colour group's folder.
pub(super) static FOLDER: FooterAction = FooterAction::Group;

/// The marks at the end of a swatch row; `Blank` keeps an empty column's room.
#[derive(Clone, Copy, craft_ui::contract::MemoProps)]
enum Mark {
    NotEditable,
    Process,
    Spot,
    Cmyk,
    Rgb,
    Gray,
    Lab,
    Linear,
    Radial,
    NoColor,
    Registration,
    Overprints,
    MixedInk,
    MixedGroup,
    Blank,
}

impl Glyph for Mark {
    fn paint(&self, painter: &egui::Painter, _tokens: &UiTokens, rect: Rect, color: Color32, _mirrored: bool) {
        let mode = match self {
            Mark::NotEditable => return paint_not_editable(painter, rect, color),
            Mark::Process => return paint_color_type(painter, rect, ColorType::Process, color),
            Mark::Spot => return paint_color_type(painter, rect, ColorType::Spot, color),
            Mark::Overprints => return paint_overprints(painter, rect, color),
            Mark::MixedGroup => return paint_mixed_group(painter, rect, color),
            Mark::Blank => return,
            Mark::Cmyk => RowMode::Cmyk,
            Mark::Rgb => RowMode::Rgb,
            Mark::Gray => RowMode::Gray,
            Mark::Lab => RowMode::Lab,
            Mark::Linear => RowMode::Linear,
            Mark::Radial => RowMode::Radial,
            Mark::NoColor => RowMode::None,
            Mark::Registration => RowMode::Registration,
            Mark::MixedInk => RowMode::MixedInk,
        };
        paint_mode(painter, rect, mode, color);
    }
}

static NOT_EDITABLE: Mark = Mark::NotEditable;

static PROCESS: Mark = Mark::Process;

static SPOT: Mark = Mark::Spot;

static CMYK: Mark = Mark::Cmyk;

static RGB: Mark = Mark::Rgb;

static GRAY: Mark = Mark::Gray;

static LAB: Mark = Mark::Lab;

static LINEAR: Mark = Mark::Linear;

static RADIAL: Mark = Mark::Radial;

static NO_COLOR: Mark = Mark::NoColor;

static REGISTRATION: Mark = Mark::Registration;

static OVERPRINTS: Mark = Mark::Overprints;

static MIXED_INK: Mark = Mark::MixedInk;

static MIXED_GROUP: Mark = Mark::MixedGroup;

static BLANK: Mark = Mark::Blank;

/// The glyph of a mixed ink group's parent row.
pub(super) fn mixed_group_icon() -> IconSpec<'static> {
    IconSpec::glyph(&MIXED_GROUP)
}

/// The marks at the end of a swatch row, outermost first: the colour mode, the colour type, whether it can be edited
/// and whether it overprints. A row with any mark keeps the first three columns, so the marks stand in line from row to
/// row; the overprint mark is the innermost and takes room only in the rows that have it. Each has a tooltip; the row's
/// accessible name ([`row_label`]) says them all, so they are no part of its description.
pub(super) fn with_marks<'r>(row: ListRow<'r>, lang: &str, marks: RowMarks) -> ListRow<'r> {
    if marks.mode.is_none() && marks.kind.is_none() && !marks.not_editable && !marks.overprints {
        return row;
    }
    let mode = marks.mode.map(|mode| {
        let glyph: &'static Mark = match mode {
            RowMode::Cmyk => &CMYK,
            RowMode::Rgb => &RGB,
            RowMode::Gray => &GRAY,
            RowMode::Lab => &LAB,
            RowMode::Linear => &LINEAR,
            RowMode::Radial => &RADIAL,
            RowMode::None => &NO_COLOR,
            RowMode::Registration => &REGISTRATION,
            RowMode::MixedInk => &MIXED_INK,
        };
        (glyph, mode.label())
    });
    let color_type = marks.kind.map(|color_type| {
        let glyph: &'static Mark = match color_type {
            ColorType::Process => &PROCESS,
            ColorType::Spot => &SPOT,
        };
        (glyph, type_label(color_type))
    });
    let not_editable = marks.not_editable.then_some((&NOT_EDITABLE, NOT_EDITABLE_LABEL));
    let mark = |row: ListRow<'r>, (glyph, name): (&'static Mark, &str)| {
        row.trailing_field(Icon::new(IconSpec::glyph(glyph)).tooltip(tr(lang, name).to_owned()), |_| {})
    };
    let row = [mode, color_type, not_editable].into_iter().fold(row, |row, column| match column {
        Some(column) => mark(row, column),
        None => row.trailing_space(Icon::new(IconSpec::glyph(&BLANK))),
    });
    if marks.overprints { mark(row, (&OVERPRINTS, OVERPRINTS_LABEL)) } else { row }
}

/// The row of `sw` in a list outside the panel: its chip, its name and its marks. `find` looks up what it is made from;
/// `inks`: a gradient with a Lab stop blends as a print document's does. `notes`: see [`with_notes`].
pub(crate) fn swatch_row<'r>(lang: &str, sw: &Swatch, find: FindSwatch<'_, '_>, inks: bool, notes: &[String]) -> ListRow<'r> {
    let (color, gradient) = crate::widgets::swatch_colors_with(find, &sw.name, 1.0, inks);
    // Editing happens in the panel, so a graphic's claim on the swatch isn't shown here.
    let marks = row_marks(sw, false, find);
    let row = with_notes(ListRow::new(sw.name.clone()), row_label(lang, &sw.name, marks), notes);
    let row = row.lead_painter(move |cx: &ContentPainterCx<'_>, slot: Rect| {
        let most = f32::from(Tokens::get(cx.painter.ctx()).swatch_chip_small);
        let well = Rect::from_center_size(slot.center(), Vec2::splat(slot.width().min(slot.height()).min(most)));
        crate::widgets::paint_chip(&cx.painter, well, color, gradient);
    });
    with_marks(row, lang, marks)
}

/// `row` with `notes` after its label. Its accessible name is `name` and then the notes: a row with a name of its own
/// doesn't say its detail.
pub(crate) fn with_notes<'r>(row: ListRow<'r>, name: String, notes: &[String]) -> ListRow<'r> {
    if notes.is_empty() {
        return row.accessible_name(name);
    }
    row.accessible_name(format!("{name}, {}", notes.join(", "))).detail(notes.join(" · ")).detail_after()
}

/// The folder row of the colour group `name` with `members` swatches, in a list outside the panel.
pub(crate) fn group_row<'r>(lang: &str, name: &str, members: usize, open: bool) -> ListRow<'r> {
    let label = super::groups::row_label(lang, name, members);
    ListRow::new(name.to_owned()).group(open).icon(IconSpec::glyph(&FOLDER)).accessible_name(label)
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
