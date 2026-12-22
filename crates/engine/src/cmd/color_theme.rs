//! Colour themes: one to five colours picked from the page, from a placed image or by a harmony rule. The session keeps one
//! theme, outside every document: no undo step, nothing saved, and it stays when documents close. Its colours are what the
//! screen shows (sRGB); they become a document's own when they are applied or added to its swatches.

mod colors;
mod quantize;
#[cfg(test)]
mod tests;

use craft_color_ui::harmony::Harmony;
use designcraft_color::{Color, ColorType, Swatch, SwatchValue, cms};
use designcraft_doc::{CharAttrs, Document, Intent, Item, ItemId, SpreadRef, Styles, SwatchAdoption};
use designcraft_geom::Rect;
use designcraft_tools::color_theme::{ThemeLoad, area_at, item_area};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub use colors::{THEME_RULES, ThemeVariation, rule_label};
use colors::{rule, rule_theme};
use quantize::{MAX_COLORS, quantize_theme, without_edges};

use super::paint::{FillPaint, Painted, paint_targets};
use super::style::ScreenColor;
use super::text::Target;
use super::{CommandSpec, always, bad, bool_or, cmd, has_doc, point_param, rect_param, spread_param, str_param, typed_param};
use crate::{EngineError, Result, Session, ViewInfo};

const PICK_FIRST: &str = "Pick a color theme first";
const NOTHING_THERE: &str = "Nothing to sample there";
const TOO_LARGE: &str = "The area is too large to sample";
const NO_OBJECT: &str = "Select an object to pick a color theme from";
const NO_TARGET: &str = "Select an object or text to apply the color to";
const LOCKED: &str = "That object is locked";
const TEXT_LOCKED: &str = "That text is locked";

/// The longest side, in points, of an area a theme is picked from.
const MAX_SIDE: f64 = 20_000.0;
/// The most pixels an area is drawn with along its longer side, and the most per point.
const MAX_PIXELS: f64 = 256.0;
const PIXELS_PER_POINT: f64 = 2.0;

/// The model a theme's colours are applied and added to the swatches in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeConversion {
    Cmyk,
    Rgb,
    /// CMYK in a document made for print, RGB in others. Also what an unknown name in a settings file means.
    #[default]
    #[serde(other)]
    Intent,
}

impl ThemeConversion {
    /// In the order the choices are listed.
    pub const ALL: [ThemeConversion; 3] = [ThemeConversion::Intent, ThemeConversion::Cmyk, ThemeConversion::Rgb];

    pub fn id(self) -> &'static str {
        match self {
            ThemeConversion::Intent => "intent",
            ThemeConversion::Cmyk => "cmyk",
            ThemeConversion::Rgb => "rgb",
        }
    }

    /// Its name, a translation key.
    pub fn label(self) -> &'static str {
        match self {
            ThemeConversion::Intent => "Convert as per document intent",
            ThemeConversion::Cmyk => "Convert to CMYK",
            ThemeConversion::Rgb => "Convert to RGB",
        }
    }

    /// `convert` of the call, else the setting.
    fn param(s: &Session, p: &Value, id: &str) -> Result<ThemeConversion> {
        let named = typed_param(p, "convert", id, "intent, cmyk or rgb", |v| Self::ALL.into_iter().find(|c| v.as_str() == Some(c.id())))?;
        Ok(named.unwrap_or(s.prefs.color_theme_convert))
    }

    fn to_cmyk(self, d: &Document) -> bool {
        self == ThemeConversion::Cmyk || self == ThemeConversion::Intent && d.settings.intent == Intent::Print
    }
}

/// Where a theme comes from.
#[derive(Clone, Debug, PartialEq)]
enum ThemeSource {
    /// Areas of spreads.
    Sampled(Vec<(SpreadRef, Rect)>),
    Rule {
        rule: Harmony,
        base: ScreenColor,
    },
}

/// One to five colours.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorTheme {
    /// Before the variation.
    base: Vec<ScreenColor>,
    source: ThemeSource,
    variation: Option<ThemeVariation>,
    active: usize,
}

impl ColorTheme {
    fn new(base: Vec<ScreenColor>, source: ThemeSource) -> Self {
        ColorTheme { base, source, variation: None, active: 0 }
    }

    fn varied(&self, variation: Option<ThemeVariation>) -> Vec<ScreenColor> {
        self.base.iter().map(|c| variation.map_or(*c, |v| v.of(*c))).collect()
    }

    fn shown(&self) -> Vec<ScreenColor> {
        self.varied(self.variation)
    }

    fn active_color(&self) -> Option<ScreenColor> {
        self.shown().get(self.active).copied()
    }

    /// Its colours as the screen shows them, in order.
    pub fn colors(&self) -> Vec<[u8; 3]> {
        self.shown().into_iter().map(|c| c.0).collect()
    }

    /// The place of the colour a click applies.
    pub fn active(&self) -> usize {
        self.active
    }

    pub fn variation(&self) -> Option<ThemeVariation> {
        self.variation
    }

    /// The name a swatch group made from it gets when none is given: a translation key.
    pub fn default_name(&self) -> String {
        match self.source {
            ThemeSource::Rule { rule, .. } => rule_label(rule),
            ThemeSource::Sampled(_) => DEFAULT_NAME.to_string(),
        }
    }

    /// The themes the panel lists: this one without a variation, its five variations, and the six rules for its active colour.
    pub fn alternatives(&self) -> Vec<ThemeRow> {
        let row = |kind, id: &'static str, name: String, colors: Vec<ScreenColor>| ThemeRow {
            kind,
            id,
            name,
            colors: colors.into_iter().map(|c| c.0).collect(),
        };
        let mut rows = vec![row(ThemeRowKind::Current, "none", "Current".into(), self.base.clone())];
        rows.extend(ThemeVariation::ALL.map(|v| row(ThemeRowKind::Variation, v.id(), v.label().into(), self.varied(Some(v)))));
        if let Some(base) = self.active_color() {
            rows.extend(THEME_RULES.map(|r| row(ThemeRowKind::Rule, r.id(), rule_label(r), rule_theme(r, base))));
        }
        rows
    }
}

/// What choosing a [`ThemeRow`] does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeRowKind {
    /// `colorTheme.variation {name: "none"}`.
    Current,
    /// `colorTheme.variation` with the row's id as `name`.
    Variation,
    /// `colorTheme.fromRule` with the row's id as `rule` and its first colour as `base`.
    Rule,
}

impl ThemeRowKind {
    fn id(self) -> &'static str {
        match self {
            ThemeRowKind::Current => "current",
            ThemeRowKind::Variation => "variation",
            ThemeRowKind::Rule => "rule",
        }
    }
}

/// A theme of [`ColorTheme::alternatives`].
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeRow {
    pub kind: ThemeRowKind,
    /// Of the variation or the rule.
    pub id: &'static str,
    /// A translation key.
    pub name: String,
    pub colors: Vec<[u8; 3]>,
}

const DEFAULT_NAME: &str = "Color Theme";

/// The colours of rule `rule` for `base`, both as the screen shows them; empty for an unknown rule.
pub fn rule_colors(rule_id: &str, base: [u8; 3]) -> Vec<[u8; 3]> {
    rule(rule_id).map(|r| rule_theme(r, ScreenColor(base)).into_iter().map(|c| c.0).collect()).unwrap_or_default()
}

/// Something a colour theme command did, for the status line and the live region: English, to translate, with a value for
/// each `{key}` in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeNotice {
    pub text: &'static str,
    pub values: Vec<(&'static str, String)>,
}

impl ThemeNotice {
    fn new(text: &'static str, values: Vec<(&'static str, String)>) -> Self {
        ThemeNotice { text, values }
    }
}

/// What the area of a drag was read for: it is read again when any of this changes.
type AreaKey = (SpreadRef, Rect, u64, u64);

/// The colour theme state, in the [`Session`].
#[derive(Debug, Default)]
pub(crate) struct ColorThemes {
    theme: Option<ColorTheme>,
    /// The rule a base colour picked without one gets; Analogous when none was chosen.
    rule: Option<Harmony>,
    /// Clicks pick a theme although there is one.
    picking: bool,
    notices: Vec<ThemeNotice>,
    dragged: Option<(AreaKey, Vec<[u8; 3]>)>,
}

impl ColorThemes {
    fn rule(&self) -> Harmony {
        self.rule.unwrap_or(Harmony::Analogous)
    }
}

impl Session {
    pub fn color_theme(&self) -> Option<&ColorTheme> {
        self.color_themes.theme.as_ref()
    }

    /// The id of the rule a Shift-click with the Color Theme tool uses.
    pub fn color_theme_rule(&self) -> &'static str {
        self.color_themes.rule().id()
    }

    /// Whether the tool's clicks pick a theme although there is one.
    pub fn color_theme_picking(&self) -> bool {
        self.color_themes.picking
    }

    pub fn set_color_theme_picking(&mut self, on: bool) {
        self.color_themes.picking = on;
    }

    /// What the last colour theme command did, unless it was taken already.
    pub fn take_color_theme_notices(&mut self) -> Vec<ThemeNotice> {
        std::mem::take(&mut self.color_themes.notices)
    }

    /// The theme the area of the tool's drag would give, while there is a drag. The session's theme stays as it is.
    pub fn color_theme_preview(&mut self, view: ViewInfo) -> Option<Vec<[u8; 3]>> {
        let Some((spread, rect)) = self.theme_area(view) else {
            self.color_themes.dragged = None;
            return None;
        };
        let key = (spread, rect, self.active()?.revision, cms::generation());
        if let Some((read, colors)) = &self.color_themes.dragged
            && *read == key
        {
            return Some(colors.clone());
        }
        let colors: Vec<[u8; 3]> = match area_on(self, spread, rect).and_then(|area| read_theme(self, &[area])) {
            Ok(colors) => colors.into_iter().map(|c| c.0).collect(),
            Err(_) => Vec::new(),
        };
        self.color_themes.dragged = Some((key, colors.clone()));
        Some(colors)
    }

    /// The places of the theme's colours that CMYK can't show, when applying or adding them converts to CMYK.
    pub fn color_theme_out_of_gamut(&self) -> Vec<usize> {
        let (Some(theme), Some(st)) = (&self.color_themes.theme, self.active()) else { return Vec::new() };
        in_document(&st.doc, &theme.shown(), self.prefs.color_theme_convert).1
    }

    pub(crate) fn color_theme_to_apply(&self) -> Option<ThemeLoad> {
        let color = self.color_themes.theme.as_ref()?.active_color()?.0;
        Some(ThemeLoad { color, picking: self.color_themes.picking })
    }

    fn set_theme(&mut self, theme: ColorTheme) {
        let count = theme.base.len();
        self.color_themes.notices = vec![match count {
            1 => ThemeNotice::new("Color theme picked: 1 color", vec![]),
            _ => ThemeNotice::new("Color theme picked: {count} colors", vec![("count", count.to_string())]),
        }];
        self.color_themes.theme = Some(theme);
    }
}

fn has_theme(s: &Session) -> std::result::Result<(), String> {
    if s.color_themes.theme.is_some() { Ok(()) } else { Err(PICK_FIRST.into()) }
}

fn has_doc_and_theme(s: &Session) -> std::result::Result<(), String> {
    has_doc(s)?;
    has_theme(s)
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            noundo "colorTheme.sample",
            "Pick Color Theme",
            [],
            None,
            "{rect?: [x0, y0, x1, y1] | at?: [x, y] (the object there with what shows in its bounds, or a square of 48 pt around the point), spread?: the spread they are on (default 0) | ids?: [the objects whose bounds are read] (default the selected objects), commit?: bool (default true; false: only return the colors)} → {colors: [#rrggbb], source, rule, base, areas, variation, active} — makes a theme of up to five colors from what the page shows there, the color of the largest part first; the theme stays until colorTheme.clear, in every document, and is not saved",
            has_doc,
            sample
        ),
        cmd!(
            noundo "colorTheme.fromRule",
            "Color Theme from Rule",
            [],
            None,
            "{base?: #rrggbb as the screen shows it or a color of the document as object.color takes it | at?: [x, y] (the color the page shows there), spread? (default 0), rule?: analogous|monochromatic|triad|complementary|compound|shades|… (default the rule of colorTheme.options), commit?: bool (default true; false: only return the colors)} → as colorTheme.sample — makes a theme of five colors from a base color and a harmony rule",
            always,
            from_rule
        ),
        cmd!(
            noundo "colorTheme.variation",
            "Color Theme Variation",
            [],
            None,
            "{name: colorful|bright|dark|deep|muted|none} → as colorTheme.sample — varies the theme's own colors, whatever variation it had",
            has_theme,
            vary
        ),
        cmd!(noundo "colorTheme.select", "Select Theme Color", [], None, "{index: 0-based} — the color the Color Theme tool and colorTheme.apply use", has_theme, |s, p| {
            const ID: &str = "colorTheme.select";
            let index = index_param(s, p, ID)?.ok_or_else(|| bad(ID, "missing index"))?;
            if let Some(t) = &mut s.color_themes.theme {
                t.active = index;
            }
            Ok(state(s))
        }),
        cmd!(noundo "colorTheme.clear", "Clear Color Theme", [], None, "{} — forgets the theme", always, |s, _| {
            if s.color_themes.theme.take().is_some() {
                s.color_themes.notices = vec![ThemeNotice::new("Color theme cleared", vec![])];
            }
            Ok(state(s))
        }),
        cmd!(
            query "colorTheme.state",
            "Color Theme State",
            [],
            None,
            "{all?: bool} → {colors: [#rrggbb], baseColors (before the variation), source: sampled|rule|null (no theme), rule, base (of a rule), areas: [{spread, rect}] (of a sampled theme), variation: name|null, active: index, convert, themes?: [{kind: current|variation|rule, id, name, colors}] (with `all`: the variations, and the rules for the active color)}",
            always,
            |s, p| {
                let mut out = state(s);
                if bool_or(p, "all", false) {
                    let rows = s.color_themes.theme.as_ref().map(ColorTheme::alternatives).unwrap_or_default();
                    out["themes"] =
                        rows.iter().map(|r| json!({"kind": r.kind.id(), "id": r.id, "name": r.name, "colors": r.colors.iter().map(|c| ScreenColor(*c).hex()).collect::<Vec<_>>()})).collect();
                }
                Ok(out)
            }
        ),
        cmd!(
            noundo "colorTheme.options",
            "Color Theme Tool Options…",
            [],
            None,
            "{convert?: intent (CMYK in a print document, else RGB)|cmyk|rgb, rule?: the rule for a base color picked without one} → {convert, rule} — how the theme's colors are applied and added to the swatches; `convert` is kept with the preferences",
            always,
            options
        ),
        cmd!(
            "colorTheme.apply",
            "Apply Theme Color",
            [],
            None,
            "{index?: 0-based (default the active color), ids?: [objects] (default the selected objects or text; a group gives it to its members), target?: fill|stroke|text (the characters; default fill), point?: [x, y] (with target text and one frame: only the story, cell or note there), convert?: as colorTheme.options} → {applied: how many objects or texts, color, outOfGamut: bool} — applies the color as an unnamed color, one undo step; locked objects are left as they are",
            has_doc_and_theme,
            apply
        ),
        cmd!(
            "colorTheme.addToSwatches",
            "Add Theme to Swatches",
            [],
            None,
            "{index?: 0-based (only this color, named by its values; default the whole theme as a color group), name?, convert?: as colorTheme.options} → {name, swatches: [names], reused: [names the document had already], outOfGamut: [indices adjusted to CMYK]} — one undo step",
            has_doc_and_theme,
            add_to_swatches
        ),
        cmd!(query "color.extractTheme", "Extract Color Theme", [], None,
            "{id?: selected image frame} → {from, colors: [up to five RGB hex colours]} — samples the source raster, the colour of the largest part first, ignoring transparent pixels; at most 16 million pixels",
            has_doc, extract),
        cmd!(
            "swatch.addColorTheme",
            "Color Theme…",
            [],
            None,
            "{colors: [one to five #rrggbb, as the screen shows them] | base: as colorTheme.fromRule, rule, name?: group name, convert?: as colorTheme.options} → {name, swatches, reused, outOfGamut: [indices adjusted to CMYK]} — adds the colours as one undoable swatch group",
            has_doc,
            add
        ),
    ]
}

fn state(s: &Session) -> Value {
    let convert = s.prefs.color_theme_convert.id();
    match &s.color_themes.theme {
        Some(theme) => {
            let mut out = theme_json(theme);
            out["convert"] = json!(convert);
            out
        }
        None => {
            json!({"colors": [], "baseColors": [], "source": null, "rule": null, "base": null, "areas": [], "variation": null, "active": 0, "convert": convert})
        }
    }
}

fn hex(colors: &[ScreenColor]) -> Vec<String> {
    colors.iter().map(|c| c.hex()).collect()
}

fn theme_json(t: &ColorTheme) -> Value {
    let (source, rule, base, areas) = match &t.source {
        ThemeSource::Sampled(areas) => ("sampled", None, None, areas.as_slice()),
        ThemeSource::Rule { rule, base } => ("rule", Some(rule.id()), Some(base.hex()), &[][..]),
    };
    json!({
        "colors": hex(&t.shown()),
        "baseColors": hex(&t.base),
        "source": source,
        "rule": rule,
        "base": base,
        "areas": areas.iter().map(|(spread, r)| json!({"spread": spread, "rect": [r.x0, r.y0, r.x1, r.y1]})).collect::<Vec<_>>(),
        "variation": t.variation.map(ThemeVariation::id),
        "active": t.active,
    })
}

fn other<T>(why: &str) -> Result<T> {
    Err(EngineError::Other(why.into()))
}

/// Keeps `theme` unless the call says `commit: false`, and returns it.
fn finish(s: &mut Session, p: &Value, id: &str, theme: ColorTheme) -> Result<Value> {
    let commit = typed_param(p, "commit", id, "true or false", Value::as_bool)?.unwrap_or(true);
    let out = theme_json(&theme);
    if commit {
        s.set_theme(theme);
    }
    Ok(out)
}

/// `index` of the call: one of the theme's colours.
fn index_param(s: &Session, p: &Value, id: &str) -> Result<Option<usize>> {
    let count = s.color_themes.theme.as_ref().map_or(0, |t| t.base.len());
    match typed_param(p, "index", id, "a nonnegative integer", Value::as_u64)? {
        None => Ok(None),
        Some(i) => usize::try_from(i).ok().filter(|i| *i < count).map(Some).ok_or_else(|| bad(id, format!("no color {i}"))),
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Picking

fn sample(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "colorTheme.sample";
    let areas = areas(s, p, ID)?;
    let colors = read_theme(s, &areas)?;
    finish(s, p, ID, ColorTheme::new(colors, ThemeSource::Sampled(areas)))
}

/// The areas the call names, or of the selected objects.
fn areas(s: &Session, p: &Value, id: &str) -> Result<Vec<(SpreadRef, Rect)>> {
    let given = |key: &str| p.get(key).is_some_and(|v| !v.is_null());
    if [given("rect"), given("at"), given("ids") || given("id")].into_iter().filter(|given| *given).count() > 1 {
        return Err(bad(id, "give one of rect, at and ids"));
    }
    if given("rect") {
        let rect = rect_param(p, "rect").filter(|r| r.is_finite()).ok_or_else(|| bad(id, "rect must be [x0, y0, x1, y1]"))?;
        return Ok(vec![area_on(s, spread_param(p, id)?, rect.abs())?]);
    }
    let st = s.doc()?;
    if given("at") {
        let at = point_param(p, "at").filter(|p| p.is_finite()).ok_or_else(|| bad(id, "at must be [x, y]"))?;
        let spread = spread_param(p, id)?;
        // At the reach of a click at 100%.
        return Ok(vec![area_on(s, spread, area_at(&st.doc, spread, at, 4.0))?]);
    }
    let ids: Vec<ItemId> = match ids_param(p, id)? {
        Some(ids) => ids,
        None if !st.selection.items.is_empty() => st.selection.items.clone(),
        // The frame of selected text.
        None => st.selection.text.and_then(|t| t.frame).into_iter().collect(),
    };
    let mut areas: Vec<(SpreadRef, Rect)> = Vec::new();
    for id in ids {
        let Some((spread, rect)) = item_area(&st.doc, id) else { return other(NO_OBJECT) };
        match areas.iter_mut().find(|(sr, _)| *sr == spread) {
            Some((_, all)) => *all = all.union(rect),
            None => areas.push((spread, rect)),
        }
    }
    if areas.is_empty() {
        return other(NO_OBJECT);
    }
    areas.into_iter().map(|(spread, rect)| area_on(s, spread, rect)).collect()
}

/// The objects the call names with `ids` or `id`.
fn ids_param(p: &Value, id: &str) -> Result<Option<Vec<ItemId>>> {
    let list = |v: &Value| v.as_array()?.iter().map(|id| id.as_u64().map(ItemId)).collect::<Option<Vec<_>>>();
    Ok(match typed_param(p, "ids", id, "a list of object ids", list)? {
        Some(ids) => Some(ids),
        None => typed_param(p, "id", id, "an object id", Value::as_u64)?.map(|id| vec![ItemId(id)]),
    })
}

/// The part of `rect` on the pasteboard of `spread`.
fn area_on(s: &Session, spread: SpreadRef, rect: Rect) -> Result<(SpreadRef, Rect)> {
    if rect.width() > MAX_SIDE || rect.height() > MAX_SIDE {
        return other(TOO_LARGE);
    }
    let layout = s.doc()?.canvas_layout_for(matches!(spread, SpreadRef::Parent(_)));
    let Some(slot) = layout.slot(spread) else { return other(NOTHING_THERE) };
    let area = rect.intersect(slot.xf.inverse().transform_rect_bbox(slot.pasteboard));
    // Too thin to draw.
    if area.width() < 1e-3 || area.height() < 1e-3 { other(NOTHING_THERE) } else { Ok((spread, area)) }
}

/// The colours that stand for what the page shows in `areas`. They don't depend on the view.
fn read_theme(s: &Session, areas: &[(SpreadRef, Rect)]) -> Result<Vec<ScreenColor>> {
    let d = &s.doc()?.doc;
    let mut samples = Vec::new();
    for (spread, area) in areas {
        let scale = (MAX_PIXELS / area.width().max(area.height())).min(PIXELS_PER_POINT);
        let pixels = |side: f64| (side * scale).ceil().clamp(1.0, MAX_PIXELS) as u32;
        let size = (pixels(area.width()), pixels(area.height()));
        let shown = super::style::shown_region(d, &s.cache, *spread, *area, size);
        samples.extend(without_edges(&shown, size.0 as usize + 2, super::style::shown_paper(d)));
    }
    let theme = quantize_theme(samples);
    if theme.is_empty() { other(NOTHING_THERE) } else { Ok(theme.into_iter().map(|(color, _)| color).collect()) }
}

/// A colour given to a theme: a string is what the screen shows, as the colours a theme lists; the other forms are colours
/// of the document.
fn screen_color(v: &Value, id: &str) -> Result<ScreenColor> {
    if let Some(text) = v.as_str() {
        return match Color::from_hex(text) {
            Some(Color::Rgb { r, g, b }) => Ok(ScreenColor([r, g, b].map(|v| (v * 255.0).round() as u8))),
            _ => Err(bad(id, "bad color")),
        };
    }
    let [r, g, b, _] = super::style::read_color(v).map_err(|e| bad(id, e))?.to_rgba8(1.0);
    Ok(ScreenColor([r, g, b]))
}

/// `rule` of the call.
fn rule_param(p: &Value, id: &str) -> Result<Option<Harmony>> {
    match typed_param(p, "rule", id, "the name of a rule", Value::as_str)? {
        None => Ok(None),
        Some(name) => rule(name).map(Some).ok_or_else(|| bad(id, format!("unknown rule `{name}`"))),
    }
}

fn from_rule(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "colorTheme.fromRule";
    let rule = rule_param(p, ID)?.unwrap_or(s.color_themes.rule());
    let base = match (p.get("base").filter(|v| !v.is_null()), p.get("at").filter(|v| !v.is_null())) {
        (Some(_), Some(_)) => return Err(bad(ID, "give base or at, not both")),
        (Some(base), None) => screen_color(base, ID)?,
        (None, Some(_)) => {
            let at = point_param(p, "at").filter(|p| p.is_finite()).ok_or_else(|| bad(ID, "at must be [x, y]"))?;
            // Only on the pasteboard is there anything to draw.
            let (spread, _) = area_on(s, spread_param(p, ID)?, Rect::from_center_size(at, (0.1, 0.1)))?;
            match super::style::shown_color_at(&s.doc()?.doc, &s.cache, spread, at, Vec::new()) {
                Some(color) => color,
                None => return other(NOTHING_THERE),
            }
        }
        (None, None) => return Err(bad(ID, "missing base")),
    };
    finish(s, p, ID, ColorTheme::new(rule_theme(rule, base), ThemeSource::Rule { rule, base }))
}

fn vary(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "colorTheme.variation";
    let name = str_param(p, "name").ok_or_else(|| bad(ID, "missing name"))?;
    let variation = match name {
        "none" => None,
        _ => Some(ThemeVariation::parse(name).ok_or_else(|| bad(ID, format!("unknown variation `{name}`")))?),
    };
    if let Some(t) = &mut s.color_themes.theme {
        t.variation = variation;
    }
    Ok(state(s))
}

fn options(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "colorTheme.options";
    let (convert, rule) = (ThemeConversion::param(s, p, ID)?, rule_param(p, ID)?);
    s.prefs.color_theme_convert = convert;
    if rule.is_some() {
        s.color_themes.rule = rule;
    }
    Ok(json!({"convert": convert.id(), "rule": s.color_theme_rule()}))
}

// ---------------------------------------------------------------------------------------------------------------------
// Applying and adding to the swatches

/// `colors` as colours of the active document `d`, and the places of those its CMYK can't show, which are converted all the
/// same. CMYK is in whole percent, the steps it is entered in.
fn in_document(d: &Document, colors: &[ScreenColor], convert: ThemeConversion) -> (Vec<Color>, Vec<usize>) {
    let rgb = colors.iter().map(|c| c.in_document());
    if !convert.to_cmyk(d) {
        return (rgb.collect(), Vec::new());
    }
    let cms = cms::active();
    let cmyk = |c: &Color| {
        let [c, m, y, k] = cms.to_cmyk(c, cms.settings().intent).map(|v| (v * 100.0).round() / 100.0);
        Color::cmyk(c, m, y, k)
    };
    let rgb: Vec<Color> = rgb.collect();
    let adjusted = rgb.iter().enumerate().filter(|(_, c)| cms.out_of_gamut(c)).map(|(i, _)| i).collect();
    (rgb.iter().map(cmyk).collect(), adjusted)
}

fn adjusted_notice(count: usize) -> Option<ThemeNotice> {
    match count {
        0 => None,
        1 => Some(ThemeNotice::new("1 color was outside the CMYK range and was adjusted", vec![])),
        _ => Some(ThemeNotice::new("{count} colors were outside the CMYK range and were adjusted", vec![("count", count.to_string())])),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Fill,
    Stroke,
    Text,
}

fn apply(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "colorTheme.apply";
    let slot = match typed_param(p, "target", ID, "fill, stroke or text", Value::as_str)? {
        None | Some("fill") => Slot::Fill,
        Some("stroke") => Slot::Stroke,
        Some("text") => Slot::Text,
        Some(_) => return Err(bad(ID, "target must be fill, stroke or text")),
    };
    let convert = ThemeConversion::param(s, p, ID)?;
    let index = index_param(s, p, ID)?;
    let Some(shown) = s.color_themes.theme.as_ref().and_then(|t| t.shown().get(index.unwrap_or(t.active)).copied()) else {
        return other(PICK_FIRST);
    };
    let ids = ids_param(p, ID)?;
    let st = s.doc()?;
    if let Some(ids) = &ids {
        if ids.is_empty() {
            return other(NO_TARGET);
        }
        if let Some(gone) = ids.iter().find(|id| Painted::Item(**id).item(&st.doc).is_none()) {
            return Err(designcraft_doc::DocError::NoItem(*gone).into());
        }
    }
    let (colors, adjusted) = in_document(&st.doc, &[shown], convert);
    let Some(color) = colors.first().copied() else { return other(PICK_FIRST) };
    let sel = &st.selection;
    let text_selected = sel.text.is_some() || sel.cells.is_some();
    let (applied, onto) = match (&ids, slot) {
        (None, _) if text_selected => (apply_to_selected_text(s, color, slot)?, Slot::Text),
        (ids, Slot::Text) => {
            let targets = match ids {
                Some(ids) => story_targets(s, ids, p, ID)?,
                None => super::text::format_targets_pub(s),
            };
            (apply_to_stories(s, targets, color)?, Slot::Text)
        }
        (_, slot) => (apply_to_objects(s, ids.as_deref(), color, slot == Slot::Stroke)?, slot),
    };
    s.step_label = Some("Apply Color");
    let text = match onto {
        Slot::Fill => "Applied {color} to fill",
        Slot::Stroke => "Applied {color} to stroke",
        Slot::Text => "Applied {color} to text",
    };
    s.color_themes.notices = vec![ThemeNotice::new(text, vec![("color", shown.hex())])];
    s.color_themes.notices.extend(adjusted_notice(adjusted.len()));
    Ok(json!({"applied": applied, "color": color, "outOfGamut": !adjusted.is_empty()}))
}

/// Gives `color` to the selected characters or cells, as the Color panel does: at a caret it is for the next typing.
fn apply_to_selected_text(s: &mut Session, color: Color, slot: Slot) -> Result<usize> {
    let targets = super::text::format_targets_pub(s);
    if targets.is_empty() {
        return other(NO_TARGET);
    }
    super::eyedropper::check_text_unlocked(s, &targets)?;
    let target = if slot == Slot::Stroke { "stroke" } else { "fill" };
    super::style::apply_color(s, &json!({"color": color, "target": target}))?;
    Ok(targets.len())
}

/// The text of the frames `ids`: the whole story of each, or with `point` the text there (a story, a table cell or a note).
/// Characters selected in it stand for it.
fn story_targets(s: &Session, ids: &[ItemId], p: &Value, id: &str) -> Result<Vec<Target>> {
    let st = s.doc()?;
    let point = match p.get("point").filter(|v| !v.is_null()) {
        None => None,
        Some(_) => Some(point_param(p, "point").filter(|p| p.is_finite()).ok_or_else(|| bad(id, "point must be [x, y]"))?),
    };
    let mut targets: Vec<Target> = Vec::new();
    for &frame in ids {
        let (story, cell) = match point {
            Some(at) => {
                let (story, _, cell) = super::text::char_under(s, frame, at, id)?;
                (story, cell)
            }
            None => match Painted::Item(frame).item(&st.doc).and_then(Item::text_frame) {
                Some(tf) => (tf.story, None),
                None => continue,
            },
        };
        if targets.iter().any(|t| (t.story, t.cell) == (story, cell)) {
            continue;
        }
        let selected = st.selection.text.filter(|t| !t.is_caret() && (t.story, t.cell) == (story, cell)).map(|t| t.range());
        let whole = 0..st.doc.text_story(story, cell).map_or(0, |x| x.len());
        targets.push(Target { story, cell, range: selected.unwrap_or(whole) });
    }
    Ok(targets)
}

/// Gives `color` to the characters of `targets`, but for locked ones. Returns how many of them it was given to.
fn apply_to_stories(s: &mut Session, mut targets: Vec<Target>, color: Color) -> Result<usize> {
    if targets.is_empty() {
        return other(NO_TARGET);
    }
    targets.retain(|t| super::eyedropper::check_text_unlocked(s, std::slice::from_ref(t)).is_ok());
    if targets.is_empty() {
        return other(TEXT_LOCKED);
    }
    let mut next = (*s.doc()?.doc).clone();
    let attrs = CharAttrs { fill: Some(super::style::color_swatch(&mut next, color)), fill_tint: Some(1.0), ..Default::default() };
    if targets.iter().any(|t| super::eyedropper::text_lacks(&next, t, &attrs)) {
        super::text::apply_char_attrs(&mut next, &targets, &attrs, &[]);
        replace(s, next)?;
    }
    Ok(targets.len())
}

/// Gives `color` to the fill or the stroke of the objects `ids`, or of the selected ones, but for locked ones. Returns how
/// many it was given to.
fn apply_to_objects(s: &mut Session, ids: Option<&[ItemId]>, color: Color, stroke: bool) -> Result<usize> {
    const ID: &str = "colorTheme.apply";
    let named = match ids {
        Some(ids) => json!({"ids": ids.iter().map(|id| id.0).collect::<Vec<_>>()}),
        None => json!({}),
    };
    let mut targets = paint_targets(s, &named, ID)?;
    let d = &s.doc()?.doc;
    targets.objects = targets.objects.iter().flat_map(|p| members(d, *p)).collect();
    if targets.objects.is_empty() {
        return other(NO_TARGET);
    }
    targets.objects.retain(|p| !super::anchored::paint_locked(d, &s.cache, p.id()));
    if targets.objects.is_empty() {
        return other(LOCKED);
    }
    let objects = targets.objects.clone();
    let mut next = (**d).clone();
    let applied = if stroke {
        let taken = targets.stroked(d)?;
        let swatch = super::style::color_swatch(&mut next, color);
        for p in &taken.objects {
            if let Some(it) = p.item_mut(&mut next) {
                (it.stroke.swatch, it.stroke.tint) = (swatch.clone(), 1.0);
                super::object::visible_weight(&mut it.stroke);
            }
        }
        taken.objects.len()
    } else {
        let filled = targets.filled(d, FillPaint::Colour)?;
        let swatch = super::style::color_swatch(&mut next, color);
        let done = filled.apply(&mut next, |fill| (fill.swatch, fill.tint) = (swatch.clone(), 1.0));
        done["changed"].as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or(0)
    };
    if objects.iter().any(|p| p.item(d) != p.item(&next)) {
        replace(s, next)?;
    }
    Ok(applied)
}

/// The objects a colour given to `p` goes to: `p`, or the members of a group.
fn members(d: &Document, p: Painted) -> Vec<Painted> {
    let mut out = Vec::new();
    let mut todo: Vec<&Item> = p.item(d).into_iter().collect();
    while let Some(it) = todo.pop() {
        if it.is_group() {
            todo.extend(it.shown_children().filter(|c| !c.hidden).map(|c| &**c));
        } else {
            out.push(match p {
                Painted::Item(_) => Painted::Item(it.id),
                Painted::Anchored { sel, .. } => Painted::Anchored { sel, id: it.id },
            });
        }
    }
    out
}

fn replace(s: &mut Session, next: Document) -> Result<()> {
    s.edit(|d, _| {
        *d = next;
        Ok(())
    })
}

fn add_to_swatches(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "colorTheme.addToSwatches";
    let convert = ThemeConversion::param(s, p, ID)?;
    let index = index_param(s, p, ID)?;
    let name = typed_param(p, "name", ID, "a string", Value::as_str)?;
    let Some(theme) = &s.color_themes.theme else { return other(PICK_FIRST) };
    let shown = theme.shown();
    let Some(index) = index else {
        let name = name.map_or_else(|| theme.default_name(), str::to_string);
        return add_group(s, ID, &shown, &name, convert);
    };
    let Some(one) = shown.get(index) else { return other(PICK_FIRST) };
    let st = s.doc()?;
    let (colors, adjusted) = in_document(&st.doc, &[*one], convert);
    let Some(color) = colors.first().copied() else { return other(PICK_FIRST) };
    let label = match name {
        Some(name) => group_name(name, ID)?.to_string(),
        None => designcraft_color::swatch::value_name(color),
    };
    let swatch = theme_swatch(label.clone(), color, name.is_some());
    let mut next = (*st.doc).clone();
    let mut op = SwatchAdoption::default();
    let done = next.adopt_swatches(&[swatch], [label.clone()].into(), &mut op);
    let label = op.renamed.remove(&label).unwrap_or(label);
    if next.swatches != st.doc.swatches {
        replace(s, next)?;
    }
    let text = if done.added.is_empty() { "{name} is already in the Swatches panel" } else { "Added {name} to Swatches" };
    s.color_themes.notices = vec![ThemeNotice::new(text, vec![("name", label.clone())])];
    s.color_themes.notices.extend(adjusted_notice(adjusted.len()));
    let out_of_gamut: Vec<usize> = adjusted.iter().map(|_| index).collect();
    Ok(json!({"name": label, "swatches": [label], "reused": done.reused, "outOfGamut": out_of_gamut}))
}

fn theme_swatch(name: String, color: Color, named: bool) -> Swatch {
    let value = SwatchValue::Color { color, color_type: ColorType::Process };
    Swatch { name, value, locked: false, named, hidden: false, overprint: false, imported: false, mixed: None }
}

fn group_name<'a>(name: &'a str, id: &str) -> Result<&'a str> {
    let name = name.trim();
    if name.is_empty() || name.len() > 256 { Err(bad(id, "the group name must contain 1 to 256 bytes")) } else { Ok(name) }
}

/// Adds `colors` as colour group `name`, its swatches "<group> 1" and up, in one edit.
fn add_group(s: &mut Session, id: &str, colors: &[ScreenColor], name: &str, convert: ThemeConversion) -> Result<Value> {
    let name = group_name(name, id)?;
    let mut next = (*s.doc()?.doc).clone();
    let (colors, adjusted) = in_document(&next, colors, convert);
    let group = Styles::unique_name(|n| next.color_groups.iter().any(|g| g.name == n), name);
    let swatches: Vec<String> = colors
        .iter()
        .enumerate()
        .map(|(i, color)| {
            // A name of its own: a swatch the document has may be in another group.
            let label = Styles::unique_name(|n| next.swatch(n).is_some(), &format!("{group} {}", i + 1));
            next.adopt_swatch(&theme_swatch(label, *color, true))
        })
        .collect();
    let group = next.adopt_color_group(&group, &swatches);
    replace(s, next)?;
    s.color_themes.notices = vec![match swatches.len() {
        1 => ThemeNotice::new("Added color group {name} with 1 swatch", vec![("name", group.clone())]),
        n => ThemeNotice::new("Added color group {name} with {count} swatches", vec![("name", group.clone()), ("count", n.to_string())]),
    }];
    s.color_themes.notices.extend(adjusted_notice(adjusted.len()));
    Ok(json!({"name": group, "swatches": swatches, "reused": [], "outOfGamut": adjusted}))
}

fn add(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "swatch.addColorTheme";
    let convert = ThemeConversion::param(s, p, ID)?;
    let name = typed_param(p, "name", ID, "a string", Value::as_str)?;
    let (colors, default) = match (p.get("base").filter(|v| !v.is_null()), p.get("colors").filter(|v| !v.is_null())) {
        (Some(_), Some(_)) => return Err(bad(ID, "give colors, or base and rule, not both")),
        (Some(base), None) => {
            let rule = rule_param(p, ID)?.unwrap_or(s.color_themes.rule());
            (rule_theme(rule, screen_color(base, ID)?), rule_label(rule))
        }
        (None, colors) => {
            let input = colors
                .and_then(Value::as_array)
                .filter(|a| !a.is_empty() && a.len() <= MAX_COLORS)
                .ok_or_else(|| bad(ID, "colors must contain one to five RGB hex colours"))?;
            let hex = |v: &Value| v.as_str().is_some_and(|s| s.len() == 7 && s.starts_with('#') && s.bytes().skip(1).all(|b| b.is_ascii_hexdigit()));
            if !input.iter().all(hex) {
                return Err(bad(ID, "each colour must be #rrggbb"));
            }
            (input.iter().map(|v| screen_color(v, ID)).collect::<Result<_>>()?, DEFAULT_NAME.to_string())
        }
    };
    add_group(s, ID, &colors, name.unwrap_or(&default), convert)
}

// ---------------------------------------------------------------------------------------------------------------------
// A placed image's file

fn extract(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "color.extractTheme";
    let st = s.doc()?;
    let id = match p.get("id") {
        Some(v) => ItemId(v.as_u64().ok_or_else(|| bad(ID, "id must be an image frame id"))?),
        None => {
            if st.selection.items.len() != 1 {
                return Err(bad(ID, "select one placed raster image"));
            }
            st.selection.items.first().copied().ok_or_else(|| bad(ID, "select one placed raster image"))?
        }
    };
    let graphic = st.doc.item(id).and_then(|it| it.graphic()).ok_or_else(|| bad(ID, "select one placed raster image"))?;
    let asset = st.doc.assets.get(&graphic.asset).filter(|a| a.is_raster()).ok_or_else(|| bad(ID, "a raster image is required"))?;
    let bytes = crate::cmd::asset_bytes(ID, asset)?;
    let (width, height) = designcraft_images::pixel_size(&bytes).ok_or_else(|| bad(ID, "cannot read image dimensions"))?;
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 16_000_000 {
        return Err(bad(ID, "the image must contain between 1 and 16 million pixels"));
    }
    let img = designcraft_images::decode_rgba(&bytes).ok_or_else(|| bad(ID, "cannot decode this image"))?;
    // A regular 128 × 128 grid bounds work and includes both axes even for very thin images.
    let (nx, ny) = (width.min(128), height.min(128));
    let mut samples = Vec::with_capacity((nx * ny) as usize);
    for y in 0..ny {
        for x in 0..nx {
            let px = ((u64::from(x) * 2 + 1) * u64::from(width) / (u64::from(nx) * 2)) as u32;
            let py = ((u64::from(y) * 2 + 1) * u64::from(height) / (u64::from(ny) * 2)) as u32;
            if let Some(pixel) = img.get_pixel_checked(px, py) {
                let [r, g, b, a] = pixel.0;
                if a > 0 {
                    samples.push((ScreenColor([r, g, b]), u64::from(a)));
                }
            }
        }
    }
    let colors: Vec<String> = quantize_theme(samples).into_iter().map(|(color, _)| color.hex()).collect();
    if colors.is_empty() {
        return Err(bad(ID, "the image has no visible sampled pixels"));
    }
    Ok(json!({"from": id.0, "colors": colors}))
}
