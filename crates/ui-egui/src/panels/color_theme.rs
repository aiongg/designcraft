//! The Color Theme panel: the session's theme with what can be done with it, and a theme built from a base colour and a
//! harmony rule. Also what the window does with the theme besides the panel: its messages, the status line while the
//! Color Theme tool is over something it would colour, and the tool's Escape.

#[cfg(test)]
mod tests;

use craft_behavior::{SelectionChange, keyed};
use craft_theme::Srgba;
use craft_ui::runtime::keys::{Intent, with_window_intents};
use craft_ui_widgets::buttons::{Button, ButtonOutput, ToggleButton};
use craft_ui_widgets::choice::{RadioGroup, Swatch};
use craft_ui_widgets::contract::{
    Bind, CollectionEvent, Entry, Politeness, Props as _, Show as _, ShowCollection as _, ShowContainer as _, Sizing, TooltipSpec, Trigger, announce,
};
use craft_ui_widgets::display::{Icon, Picture, Shade, Text};
use craft_ui_widgets::form::Field;
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::list::ThumbAspect;
use craft_ui_widgets::menu::{Menu, MenuItem};
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::primitives::{ContentPainterCx, HAlign, IconSpec};
use craft_ui_widgets::runtime::focus::{self, FocusTarget};
use craft_ui_widgets::style::TypeRole;
use craft_ui_widgets::tabs::{Tab as TabItem, TabKind, TabStrip};
use craft_ui_widgets::text::TextField;
use designcraft_color::{Color, cms};
use designcraft_doc::{Intent as Purpose, ItemId};
use designcraft_engine::cmd::color_theme::{ColorTheme, THEME_RULES, ThemeConversion, ThemeRow, ThemeRowKind, ThemeVariation, rule_colors, rule_label};
use designcraft_geom::Point;
use designcraft_tools::Mods;
use designcraft_tools::color_theme::ThemeSlot;
use egui::{Color32, Context, Rect, Stroke, StrokeKind, Ui};
use serde_json::{Value, json};

use super::swatches::{counted, present_loaded};
use crate::color_entry::{ColorEntry, EntryEdit, EntryMode, EntryOptions};
use crate::i18n::tr;
use crate::{DesignApp, ScreenMode};

/// The panel's id in the dock, and the tool's.
pub(crate) const ID: &str = "colorTheme";
/// What the panel says without a theme.
const NO_THEME: &str = "Click an object or drag over an area with the Color Theme tool to pick a theme.";
/// The models of the base colour, in the order the list has them.
const MODES: [EntryMode; 4] = [EntryMode::Cmyk, EntryMode::Rgb, EntryMode::Hsb, EntryMode::Lab];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Theme,
    Create,
}

impl Tab {
    /// Key and name (a translation key) of the tabs, in order.
    const ALL: [(Tab, &'static str, &'static str); 2] = [(Tab::Theme, "theme", "Theme"), (Tab::Create, "create", "Create")];
}

/// What the alert glyphs were worked out for: the theme, how it is converted, the document (uid, epoch, purpose) and the
/// colour settings' generation.
type GamutKey = (ColorTheme, ThemeConversion, Option<(u64, u64, Purpose)>, u64);

/// The panel's own state, for the session.
#[derive(Clone, Debug)]
pub struct ThemePanel {
    tab: Tab,
    /// The list of all themes is open.
    all: bool,
    /// The name typed for the group, with the theme it was typed for ([`identity`]).
    name: Option<(Identity, String)>,
    /// Create: the base colour, the fields it is entered in, the place of the rule in [`THEME_RULES`] and the name typed.
    base: Color,
    mode: EntryMode,
    rule: usize,
    rule_name: Option<String>,
    gamut: Option<(GamutKey, Vec<usize>)>,
    /// The chip that had the keyboard focus when the chips were last drawn.
    focused: Option<usize>,
    /// There was a theme when the window last looked.
    had_theme: bool,
    hover: Option<Hover>,
}

impl Default for ThemePanel {
    fn default() -> Self {
        ThemePanel {
            tab: Tab::default(),
            all: false,
            name: None,
            base: Color::rgb(1.0, 0.0, 0.0),
            mode: EntryMode::Rgb,
            rule: 0,
            rule_name: None,
            gamut: None,
            focused: None,
            had_theme: false,
            hover: None,
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The panel

/// A command a control of the panel asks for.
type Ask = (&'static str, Value);

pub fn show(app: &mut DesignApp, ui: &mut Ui) {
    let lang = app.ui.language.clone();
    tabs(app, ui, &lang);
    let ask = match app.ui.color_theme.tab {
        Tab::Theme => theme_tab(app, ui, &lang),
        Tab::Create => create_tab(app, ui, &lang),
    };
    if let Some((id, params)) = ask {
        if let Err(why) = app.run(id, params) {
            let why = tr(&lang, &why).to_owned();
            app.status_announced(why);
        }
        // What the command says is shown at the start of a frame.
        ui.ctx().request_repaint();
    }
}

fn tabs(app: &mut DesignApp, ui: &mut Ui, lang: &str) {
    let current = app.ui.color_theme.tab;
    let keys: Vec<&'static str> = Tab::ALL.iter().map(|(_, key, _)| *key).collect();
    let shown = Tab::ALL.iter().find(|(tab, ..)| *tab == current).map_or("theme", |(_, key, _)| *key);
    let source = keyed(&keys, |key: &&'static str| *key);
    let strip = TabStrip::new(tr(lang, "Color Theme").to_owned())
        .id_salt("color-theme-tabs")
        .kind(TabKind::Text)
        .shown(shown)
        .natural_height(true)
        .show_items(ui, &source, &mut |key, _| {
            TabItem::new(tr(lang, Tab::ALL.iter().find(|(_, held, _)| held == key).map_or("", |(.., label)| *label)).to_owned())
        });
    for event in strip.response.events {
        if let CollectionEvent::Selection { change: SelectionChange::Set(keys), .. } = event
            && let Some((tab, ..)) = keys.last().and_then(|key| Tab::ALL.iter().find(|(_, held, _)| held == key))
        {
            app.ui.color_theme.tab = *tab;
        }
    }
}

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn chip_name(lang: &str, at: usize, count: usize, color: [u8; 3]) -> String {
    let name = tr(lang, "Color {n} of {count}, {color}").replace("{n}", &(at + 1).to_string());
    name.replace("{count}", &count.to_string()).replace("{color}", &hex(color))
}

fn strip_name(lang: &str, count: usize) -> String {
    counted(lang, "Color Theme, 1 color", "Color Theme, {n} colors", count)
}

fn hex_text(ui: &mut Ui, color: [u8; 3]) {
    Text::new(hex(color)).role(TypeRole::Caption).show(ui);
}

/// `colors` side by side in `rect`.
fn paint_colors(cx: &ContentPainterCx<'_>, rect: Rect, colors: &[[u8; 3]]) {
    let width = rect.width() / colors.len().max(1) as f32;
    for (at, [r, g, b]) in colors.iter().enumerate() {
        let left = rect.left() + width * at as f32;
        cx.painter.rect_filled(Rect::from_x_y_ranges(left..=left + width, rect.y_range()), 0.0, Color32::from_rgb(*r, *g, *b));
    }
    let edge = crate::theme::Tokens::get(cx.painter.ctx()).field_border;
    cx.painter.rect_stroke(rect, 0.0, Stroke::new(1.0, edge), StrokeKind::Inside);
}

/// A theme that can only be looked at.
fn shown_theme(ui: &mut Ui, lang: &str, salt: &'static str, colors: &[[u8; 3]]) {
    Row::new().id_salt(salt).label(strip_name(lang, colors.len())).wrap(true).show(ui, |ui, _| {
        for (at, &color) in colors.iter().enumerate() {
            Stack::new().id_salt((salt, at)).show(ui, |ui, _| {
                Picture::painter(chip_name(lang, at, colors.len(), color), ThumbAspect::SQUARE, move |cx, rect| paint_colors(cx, rect, &[color]))
                    .id_salt((salt, "color", at))
                    .show(ui);
                hex_text(ui, color);
            });
        }
    });
}

/// A button named `label`; one that can't act is off and says why.
fn action(ui: &mut Ui, lang: &str, salt: &'static str, label: &str, can: &Result<(), String>) -> ButtonOutput {
    let label = tr(lang, label).to_owned();
    let button = Button::new(label.clone()).id_salt(("color-theme", salt));
    match can {
        Ok(()) => button.show(ui),
        Err(why) => {
            let why = tr(lang, why).to_owned();
            button.enabled(false).tooltip(TooltipSpec::new(label).disabled_text(why.clone())).description(why).show(ui)
        }
    }
}

/// The Name field for the colour group, showing `name`; what was typed, `None` when it was emptied.
fn name_field(ui: &mut Ui, lang: &str, salt: &'static str, name: String) -> Option<Option<String>> {
    let typed = Field::new(tr(lang, "Name:").to_owned()).id_salt(("color-theme-name", salt)).show(ui, |ui, _| {
        let field = TextField::new(tr(lang, "Name").to_owned(), Bind::given(name.clone())).id_salt(("color-theme-name-text", salt));
        field.limit(None::<usize>).show(ui).events.committed().cloned()
    });
    typed.inner.flatten().map(|name| Some(name.trim().to_owned()).filter(|name| !name.is_empty()))
}

/// Whether a command can run now, and why not.
fn can_run(app: &DesignApp, id: &str) -> Result<(), String> {
    designcraft_engine::find_command(id).map_or(Ok(()), |command| (command.enabled)(&app.session))
}

fn has_selection(app: &DesignApp, why: &str) -> Result<(), String> {
    designcraft_engine::cmd::has_doc(&app.session)?;
    let selected = app.session.active().is_some_and(|st| {
        let s = &st.selection;
        !s.items.is_empty() || s.anchored.is_some() || s.text.is_some() || s.cells.is_some()
    });
    if selected { Ok(()) } else { Err(why.to_owned()) }
}

/// What tells a theme from another whatever its variation and its active colour: its name and its colours before the
/// variation.
type Identity = (String, Vec<[u8; 3]>);

fn identity(theme: &ColorTheme) -> Identity {
    (theme.default_name(), theme.alternatives().into_iter().next().map(|row| row.colors).unwrap_or_default())
}

/// The name a group of `theme` gets.
fn group_name(app: &DesignApp, lang: &str, theme: &ColorTheme) -> String {
    let typed = app.ui.color_theme.name.as_ref().filter(|(of, _)| *of == identity(theme)).map(|(_, name)| name.clone());
    typed.unwrap_or_else(|| tr(lang, &theme.default_name()).to_owned())
}

fn theme_tab(app: &mut DesignApp, ui: &mut Ui, lang: &str) -> Option<Ask> {
    let mut ask = None;
    let mut cleared = false;
    let theme = app.session.color_theme().cloned();
    let view = app.view_info();
    match (app.session.color_theme_preview(view), &theme) {
        (Some(colors), _) => shown_theme(ui, lang, "color-theme-drag", &colors),
        (None, Some(theme)) => (ask, cleared) = chips(app, ui, lang, theme),
        (None, None) => {
            Text::new(tr(lang, NO_THEME).to_owned()).shade(Shade::Muted).show(ui);
        }
    }
    if let Some(theme) = &theme {
        ask = variations(app, ui, lang, theme).or(ask);
        if let Some(typed) = name_field(ui, lang, "theme", group_name(app, lang, theme)) {
            app.ui.color_theme.name = typed.map(|name| (identity(theme), name));
        }
    }
    ask = conversion(app, ui, lang).or(ask);

    let picking = app.session.color_theme_picking();
    let from = has_selection(app, "Select an object to pick a color theme from");
    let onto = can_run(app, "colorTheme.apply").and_then(|()| has_selection(app, "Select an object or text to apply the color to"));
    let add = can_run(app, "colorTheme.addToSwatches");
    let clear = if theme.is_some() { Ok(()) } else { Err("Pick a color theme first".to_owned()) };
    let target = if app.ui.stroke_front { "stroke" } else { "fill" };
    let mut pick = None;
    Row::new().id_salt("color-theme-actions").wrap(true).show(ui, |ui, _| {
        let label = tr(lang, "Pick").to_owned();
        let out = ToggleButton::new(label.clone(), Bind::given(picking))
            .id_salt("color-theme-pick")
            .tooltip(tr(lang, "Pick another theme with the Color Theme tool").to_owned())
            .show(ui);
        if let Some(on) = out.events.committed() {
            ask = Some(("app.colorThemePick", json!({"on": on})));
        }
        pick = Some(out.response.id);
        if action(ui, lang, "from", "From Selection", &from).clicked() {
            ask = Some(("colorTheme.sample", json!({})));
        }
        if action(ui, lang, "apply", "Apply to Selection", &onto).clicked() {
            ask = Some(("colorTheme.apply", json!({"target": target})));
        }
        let out = action(ui, lang, "add", "Add This Theme to Swatches", &add);
        if out.clicked()
            && let Some(theme) = &theme
        {
            // Alt adds the active colour alone.
            let one = json!({"index": theme.active()});
            ask = Some(("colorTheme.addToSwatches", if out.mods.alt { one } else { json!({"name": group_name(app, lang, theme)}) }));
        }
        if action(ui, lang, "clear", "Clear", &clear).clicked() {
            ask = Some(("colorTheme.clear", json!({})));
        }
    });
    if cleared && let Some(pick) = pick {
        // The chip that had the focus goes with the theme.
        let _ = focus::request(ui.ctx(), FocusTarget::Id(pick));
    }
    ask
}

/// The theme's colours as chips, of which one is active: arrow keys and a click choose another, Escape clears the theme.
/// Returns what they ask for, and whether that was Escape.
fn chips(app: &mut DesignApp, ui: &mut Ui, lang: &str, theme: &ColorTheme) -> (Option<Ask>, bool) {
    let (colors, active) = (theme.colors(), theme.active());
    let adjusted = out_of_gamut(app, theme);
    let add = can_run(app, "colorTheme.addToSwatches").is_ok();
    let mut shown: Vec<egui::Response> = Vec::new();
    let group = RadioGroup::new(strip_name(lang, colors.len()), Bind::given(active)).id_salt("color-theme-chips").show(ui, |ui, _| {
        shown.clear();
        Row::new().id_salt("color-theme-chip-row").wrap(true).show(ui, |ui, _| {
            for (at, &color) in colors.iter().enumerate() {
                Stack::new().id_salt(("color-theme-chip", at)).show(ui, |ui, _| {
                    let name = chip_name(lang, at, colors.len(), color);
                    let [r, g, b] = color.map(|v| f32::from(v) / 255.0);
                    let chip = Swatch::new(name.clone(), Srgba::rgb(r, g, b)).member(at).id_salt(("color-theme-color", at)).tooltip(name);
                    let alert = adjusted.contains(&at);
                    let chip = if alert { chip.description(tr(lang, "Outside the CMYK range").to_owned()) } else { chip };
                    shown.push(chip.show(ui).response);
                    hex_text(ui, color);
                    // The ring and the colour alone would tell neither.
                    Row::new().id_salt(("color-theme-marks", at)).show(ui, |ui, _| {
                        if at == active {
                            Icon::new(IconSpec::svg(craft_behavior::IconId::new("check"))).id_salt(("color-theme-active", at)).show(ui);
                        }
                        if alert {
                            Icon::new(IconSpec::svg(craft_behavior::IconId::new("warning"))).id_salt(("color-theme-alert", at)).show(ui);
                        }
                    });
                });
            }
        });
    });
    // The arrow keys move the focus alone: the chip it comes to is chosen. Tab comes to the active one.
    let focused = shown.iter().position(|chip| focus::is_focused(ui.ctx(), chip.id));
    let came = focused != std::mem::replace(&mut app.ui.color_theme.focused, focused);
    let chosen = group.output.events.committed().copied().or(focused.filter(|_| came));
    let mut ask = chosen.filter(|at| *at != active).map(|at| ("colorTheme.select", json!({"index": at})));
    for (at, chip) in shown.iter().enumerate() {
        let label = tr(lang, "Add Color to Swatches").to_owned();
        let menu = Menu::new(tr(lang, "Color Theme").to_owned()).id_salt(("color-theme-chip-menu", at)).opened_by(chip, Trigger::Context);
        let ran = menu.show(ui, |ui, _| MenuItem::new(label.clone()).id_salt("add").enabled(add).show(ui).ran).inner;
        if ran == Some(true) {
            ask = Some(("colorTheme.addToSwatches", json!({"index": at})));
        }
    }
    let escaped = focused.is_some() && with_window_intents(ui.ctx(), false, |window| window.take(Intent::Cancel));
    if escaped {
        ask = Some(("colorTheme.clear", json!({})));
    }
    (ask, escaped)
}

/// The places of the colours CMYK can't show, worked out again when what they depend on changes.
fn out_of_gamut(app: &mut DesignApp, theme: &ColorTheme) -> Vec<usize> {
    let doc = app.session.active().map(|st| (st.uid, st.identity_epoch, st.doc.settings.intent));
    let key: GamutKey = (theme.clone(), app.session.prefs.color_theme_convert, doc, cms::generation());
    if let Some((held, places)) = &app.ui.color_theme.gamut
        && *held == key
    {
        return places.clone();
    }
    let places = app.session.color_theme_out_of_gamut();
    app.ui.color_theme.gamut = Some((key, places.clone()));
    places
}

/// The Variations list, and the button that opens the list of all themes with a row for each.
fn variations(app: &mut DesignApp, ui: &mut Ui, lang: &str, theme: &ColorTheme) -> Option<Ask> {
    let mut entries = vec![Entry::new(None, tr(lang, "None").to_owned())];
    entries.extend(ThemeVariation::ALL.map(|v| Entry::new(Some(v), tr(lang, v.label()).to_owned())));
    let picked = Field::new(tr(lang, "Variations").to_owned()).id_salt("color-theme-variations-row").show(ui, |ui, _| {
        Select::new(tr(lang, "Variations").to_owned(), Bind::given(theme.variation()), &entries)
            .id_salt("color-theme-variations")
            .show(ui)
            .events
            .committed()
            .copied()
    });
    let name = |v: Option<ThemeVariation>| v.map_or("none", ThemeVariation::id);
    let mut ask = picked.inner.flatten().map(|v| ("colorTheme.variation", json!({"name": name(v)})));

    let open = app.ui.color_theme.all;
    if Button::new(tr(lang, "View All Themes").to_owned()).id_salt("color-theme-all").expanded(open).show(ui).clicked() {
        app.ui.color_theme.all = !open;
    }
    if open {
        let rows = theme.alternatives();
        Stack::new().id_salt("color-theme-rows").label(tr(lang, "All themes").to_owned()).fill_width().show(ui, |ui, _| {
            for row in &rows {
                let on = match row.kind {
                    ThemeRowKind::Current => theme.variation().is_none(),
                    ThemeRowKind::Variation => theme.variation().is_some_and(|v| v.id() == row.id),
                    ThemeRowKind::Rule => false,
                };
                if theme_row(ui, lang, row, on) {
                    ask = Some(match row.kind {
                        ThemeRowKind::Current | ThemeRowKind::Variation => ("colorTheme.variation", json!({"name": row.id})),
                        ThemeRowKind::Rule => ("colorTheme.fromRule", json!({"rule": row.id, "base": row.colors.first().map(|c| hex(*c))})),
                    });
                }
            }
        });
    }
    ask
}

/// A theme of the list, `on` when it is the one shown above. Whether it was chosen.
fn theme_row(ui: &mut Ui, lang: &str, row: &ThemeRow, on: bool) -> bool {
    let colors = row.colors.clone();
    let aspect = ThumbAspect::new(5, 1);
    Button::new(tr(lang, &row.name).to_owned())
        .id_salt(("color-theme-row", row.id))
        .picture(aspect, Picture::painter("", aspect, move |cx, rect| paint_colors(cx, rect, &colors)))
        .description(row.colors.iter().map(|c| hex(*c)).collect::<Vec<_>>().join(", "))
        .selected(on)
        .align(HAlign::Start)
        .sizing(Sizing::FillWidth)
        .show(ui)
        .clicked()
}

fn conversion(app: &DesignApp, ui: &mut Ui, lang: &str) -> Option<Ask> {
    let convert = app.session.prefs.color_theme_convert;
    let picked = conversion_select(ui, lang, "panel", convert)?;
    Some(("colorTheme.options", json!({"convert": picked.id()})))
}

/// "When applying colors:" with the ways a theme's colours are stored; the one picked.
pub(crate) fn conversion_select(ui: &mut Ui, lang: &str, salt: &'static str, convert: ThemeConversion) -> Option<ThemeConversion> {
    let entries: Vec<Entry<ThemeConversion>> = ThemeConversion::ALL.iter().map(|c| Entry::new(*c, tr(lang, c.label()).to_owned())).collect();
    let picked = Field::new(tr(lang, "When applying colors:").to_owned()).id_salt(("color-theme-convert-row", salt)).show(ui, |ui, _| {
        Select::new(tr(lang, "When applying colors").to_owned(), Bind::given(convert), &entries)
            .id_salt(("color-theme-convert", salt))
            .show(ui)
            .events
            .committed()
            .copied()
    });
    picked.inner.flatten()
}

fn create_tab(app: &mut DesignApp, ui: &mut Ui, lang: &str) -> Option<Ask> {
    let mut ask = None;
    let ThemePanel { base, mode, rule, .. } = app.ui.color_theme;
    let tandem = app.ui.color_sliders_tandem;
    let options = EntryOptions { modes: &MODES, hex: true, bar: true, gamut: true, id_salt: "theme-base" };
    let target = egui::Id::unique("color-theme-base");
    let entered = Stack::new().id_salt("color-theme-base-entry").label(tr(lang, "Base color").to_owned()).fill_width().show(ui, |ui, _| {
        Text::new(tr(lang, "Base color").to_owned()).show(ui);
        ColorEntry { color: base, mode, options, target, tandem, lang }.show(ui)
    });
    let mut shown = base;
    if let Some(out) = entered.inner {
        if let Some(mode) = out.mode_changed {
            app.ui.color_theme.mode = mode;
        }
        if let Some(news) = out.announce {
            app.ui.status_announce = Some(news);
        }
        if let Some(status) = out.status {
            app.status(status);
        }
        match out.edit {
            // A slider being dragged: the colours below follow it.
            Some(EntryEdit::Preview(color)) => shown = color,
            Some(EntryEdit::Commit(color) | EntryEdit::Printable(color) | EntryEdit::BarClick { color, .. }) => {
                shown = color;
                app.ui.color_theme.base = color;
            }
            None => {}
        }
    }

    let entries: Vec<Entry<usize>> = THEME_RULES.iter().enumerate().map(|(at, r)| Entry::new(at, tr(lang, &rule_label(*r)).to_owned())).collect();
    // "Rule" alone is a line in the catalogs.
    let picked = Field::new(tr(lang, "Harmony rule").to_owned()).id_salt("color-theme-rule-row").show(ui, |ui, _| {
        Select::new(tr(lang, "Harmony rule").to_owned(), Bind::given(rule), &entries)
            .id_salt("color-theme-rule")
            .show(ui)
            .events
            .committed()
            .copied()
    });
    let rule = picked.inner.flatten().unwrap_or(rule);
    app.ui.color_theme.rule = rule;
    let harmony = *THEME_RULES.get(rule)?;
    let [r, g, b, _] = shown.to_rgba8(1.0);
    shown_theme(ui, lang, "color-theme-created", &rule_colors(harmony.id(), [r, g, b]));

    let default = tr(lang, &rule_label(harmony)).to_owned();
    if let Some(typed) = name_field(ui, lang, "create", app.ui.color_theme.rule_name.clone().unwrap_or_else(|| default.clone())) {
        app.ui.color_theme.rule_name = typed.filter(|name| *name != default);
    }
    let name = app.ui.color_theme.rule_name.clone().unwrap_or(default);
    let add = can_run(app, "swatch.addColorTheme");
    let base = app.ui.color_theme.base;
    Row::new().id_salt("color-theme-create-actions").wrap(true).show(ui, |ui, _| {
        if action(ui, lang, "use", "Use as Current Theme", &Ok(())).clicked() {
            ask = Some(("colorTheme.fromRule", json!({"base": base, "rule": harmony.id()})));
        }
        if action(ui, lang, "add-created", "Add This Theme to Swatches", &add).clicked() {
            ask = Some(("swatch.addColorTheme", json!({"base": base, "rule": harmony.id(), "name": name})));
        }
    });
    ask
}

// ---------------------------------------------------------------------------------------------------------------------
// The window

/// `app.colorThemePanel`: shows the panel.
pub(crate) fn open(app: &mut DesignApp) -> Result<Value, String> {
    crate::panel_docking::command(app, "window.panel.activate", &json!({"panel": ID})).unwrap_or(Ok(Value::Null))
}

/// `app.colorThemePick {on?}`: whether the Color Theme tool's clicks pick a theme although there is one; on takes the tool.
pub(crate) fn pick(app: &mut DesignApp, on: Option<bool>) -> Value {
    let on = on.unwrap_or(!app.session.color_theme_picking());
    app.session.set_color_theme_picking(on);
    if on && app.session.tool_id() != ID {
        app.select_tool(ID);
    }
    json!({ "on": on })
}

/// Whether the panel can be seen.
fn visible(app: &DesignApp) -> bool {
    app.ui.hidden_panels == 0 && crate::panel_docking::showing(app, ID)
}

/// Opens the panel on the first theme picked, and shows what the colour theme commands did in the status line and through
/// the live region: they come from the canvas or a command, away from where the focus is.
pub(crate) fn follow(app: &mut DesignApp, ctx: &Context) {
    let has = app.session.color_theme().is_some();
    let had = std::mem::replace(&mut app.ui.color_theme.had_theme, has);
    if has && !had && app.ui.hidden_panels == 0 && app.ui.screen_mode != ScreenMode::Presentation && !visible(app) {
        app.ui.color_theme.tab = Tab::Theme;
        let _ = open(app);
    }
    let notices = app.session.take_color_theme_notices();
    if notices.is_empty() {
        return;
    }
    let lang = app.ui.language.clone();
    let said: Vec<String> = notices
        .iter()
        .map(|notice| {
            let mut text = tr(&lang, notice.text).to_owned();
            // A name last: it may hold a "{…}" of its own.
            for (key, value) in notice.values.iter().filter(|(key, _)| *key != "name") {
                text = text.replace(&format!("{{{key}}}"), value);
            }
            for (_, value) in notice.values.iter().filter(|(key, _)| *key == "name") {
                text = text.replace("{name}", &crate::rtl::isolate(value));
            }
            text
        })
        .collect();
    let said = said.join("; ");
    app.status(said.clone());
    announce(ctx, said, Politeness::Polite);
    if let Some(hover) = &mut app.ui.color_theme.hover {
        hover.over = true;
    }
}

/// After command `id` added colours of a theme to the swatches, the Swatches panel has them selected, their group open.
pub(crate) fn present_added(app: &mut DesignApp, id: &str, done: &Result<Value, String>) {
    if !matches!(id, "colorTheme.addToSwatches" | "swatch.addColorTheme") {
        return;
    }
    let Ok(done) = done else { return };
    let names: Vec<String> = done["swatches"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
    present_loaded(app, &names, &[]);
}

/// Whether Escape is for the Color Theme tool: there is a theme to clear, or its panel to hide.
pub(crate) fn takes_escape(app: &DesignApp) -> bool {
    app.session.tool_id() == ID && app.session.active().is_some() && (app.session.color_theme().is_some() || visible(app))
}

/// Escape with the Color Theme tool: the first clears the theme, the next hides the panel. Whether it did either.
pub(crate) fn escape(app: &mut DesignApp) -> bool {
    if !takes_escape(app) {
        return false;
    }
    if app.session.color_theme().is_some() {
        let _ = app.run("colorTheme.clear", json!({}));
    } else {
        crate::panel_docking::hide(app, ID);
    }
    true
}

/// What a click would colour, said in the status line while the pointer rests on it.
#[derive(Clone, Debug)]
struct Hover {
    /// The canvas pane the pointer is over.
    pane: u8,
    target: (u64, ItemId, ThemeSlot, [u8; 3]),
    text: String,
    /// The status line when the pointer came: a message since then stays.
    before: String,
    /// A message with the same words came since then.
    over: bool,
}

/// The pointer is at canvas point `at` of the pane drawn, where the Color Theme tool would colour something, or not (`None`).
pub(crate) fn hover(app: &mut DesignApp, ctx: &Context, at: Option<Point>, mods: Mods) {
    let view = app.view_info();
    let to = at.and_then(|at| app.session.color_theme_target(at, mods, view));
    let color = app.session.color_theme().and_then(|theme| theme.colors().get(theme.active()).copied());
    let pane = app.pane;
    let found = to.zip(color).and_then(|(to, color)| {
        let st = app.session.active()?;
        Some(((st.uid, to.id, to.slot, color), super::layers::item_label(&st.doc, st.doc.item(to.id)?)))
    });
    let held = app.ui.color_theme.hover.as_ref();
    let Some((target, name)) = found else {
        if held.is_some_and(|hover| hover.pane == pane) {
            app.ui.color_theme.hover = None;
            ctx.request_repaint();
        }
        return;
    };
    if held.is_some_and(|hover| hover.pane == pane && hover.target == target) {
        return;
    }
    let text = match target.2 {
        ThemeSlot::Fill => "Apply {color} to the fill of {name}",
        ThemeSlot::Stroke => "Apply {color} to the stroke of {name}",
        ThemeSlot::Text => "Apply {color} to the text of {name}",
    };
    let text = tr(&app.ui.language, text).replace("{color}", &hex(target.3)).replace("{name}", &crate::rtl::isolate(&name));
    app.ui.color_theme.hover = Some(Hover { pane, target, text, before: app.ui.status.clone(), over: false });
    ctx.request_repaint();
}

/// What the status line shows in place of its message, while the pointer rests on something the tool would colour.
pub(crate) fn hover_text(app: &DesignApp) -> Option<&str> {
    let hover = app.ui.color_theme.hover.as_ref()?;
    (app.session.tool_id() == ID && !hover.over && hover.before == app.ui.status).then_some(hover.text.as_str())
}
