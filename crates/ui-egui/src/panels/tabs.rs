//! Tabs panel (Type › Tabs), and the stop, alignment and glyph pieces its ruler page in Paragraph Style Options › Tabs
//! shares (`dialogs::tab_forms` has the ruler and the X field of both).

use designcraft_doc::{TabAlign, TabStop};
use designcraft_engine::cmd::tabs::{Indents, Marker};
use designcraft_geom::{Point, Unit};
#[cfg(test)]
use egui::vec2;
use egui::{Pos2, Rect, Ui, pos2};
use serde_json::{Value, json};

use crate::DesignApp;
use crate::dialogs::framework::style_forms::tab_forms;
pub(crate) use tab_forms::PAD;

/// The ruler band's height and its tab-mark strip, which the tests aim at.
#[cfg(test)]
const H: f32 = 40.0;
#[cfg(test)]
const STRIP: f32 = 15.0;
/// The narrowest the panel gets when it moves over a frame (its controls fit on one row).
const MIN_WIDTH: f32 = 560.0;
/// The margin between the panel window's edge and its contents, until the ruler was shown once.
const MARGIN: f32 = 10.0;
/// The gap between the text column and the panel beside it.
const GAP: f32 = 8.0;
/// The shortest the ruler gets beside vertical text.
const MIN_LENGTH: f32 = 120.0;
/// Steps of one value this close together, in seconds, are one undo step: an arrow key held down.
const HELD: f64 = 0.5;

/// What is selected on the tab ruler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Picked {
    Stop(usize),
    Marker(Marker),
}

/// The Tabs panel's own state (the stops themselves live in the document).
#[derive(Clone, Debug, Default)]
pub struct PanelState {
    pub selected: Option<usize>,
    /// The indent marker selected instead of a stop.
    pub selected_marker: Option<Marker>,
    /// Alignment for stops added with a click.
    pub align: TabAlign,
    /// The panel sits over the text frame: ruler pixels per point (the view zoom then).
    pub snap: Option<f32>,
    /// Place the panel over the text frame over the next frames (the first one learns its size).
    pub snap_request: u8,
    /// Where the floating window has to go (top-left) and how wide it has to be, once.
    pub place: Option<(Pos2, f32)>,
    /// How tall it has to be with `place`; the height it has without one.
    pub place_height: Option<f32>,
    /// The window was made as long as a vertical column.
    tall: bool,
    /// How far under the window's top the vertical ruler starts, as last shown.
    ruler_top: Option<f32>,
    /// The room between the window's left and right edges and a ruler that lies across, as last shown.
    ruler_sides: Option<[f32; 2]>,
    /// The last step an arrow key made.
    stepped: Option<Stepped>,
}

/// A step an arrow key made: when, of what, and the document's revision after it.
#[derive(Clone, Debug)]
struct Stepped {
    at: f64,
    owner: String,
    revision: u64,
}

impl PanelState {
    fn picked(&self) -> Option<Picked> {
        self.selected.map(Picked::Stop).or(self.selected_marker.map(Picked::Marker))
    }

    /// Select `item` alone; the next arrow key begins an undo step of its own.
    fn pick(&mut self, item: Option<Picked>) {
        if item != self.picked() {
            self.stepped = None;
        }
        (self.selected, self.selected_marker) = match item {
            Some(Picked::Stop(i)) => (Some(i), None),
            Some(Picked::Marker(m)) => (None, Some(m)),
            None => (None, None),
        };
    }

    /// Keeps the room beside the ruler `shown` in the window `win`; one too wide to be a margin is of a window that has
    /// moved since.
    fn note_sides(&mut self, win: Option<Rect>, shown: Option<Rect>) {
        let (Some(win), Some(shown)) = (win, shown) else { return };
        let sides = [shown.min.x - win.min.x, win.max.x - shown.max.x];
        if sides.iter().all(|side| (0.0..=40.0).contains(side)) {
            self.ruler_sides = Some(sides);
        }
    }
}

/// An edit made on the ruler.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum RulerEdit {
    /// Select a stop or an indent marker, or nothing.
    Select(Option<Picked>),
    Add(f64),
    Move(usize, f64),
    Remove(usize),
    /// Give a stop its next alignment.
    Cycle(usize),
    /// Move an indent marker to a position.
    Indent(Marker, f64),
}

pub(crate) fn tab_icon(a: TabAlign) -> &'static str {
    match a {
        TabAlign::Left => "tab-left",
        TabAlign::Center => "tab-center",
        TabAlign::Right => "tab-right",
        TabAlign::Char => "tab-char",
    }
}

/// Tooltip names of the alignments, in button order.
pub(crate) const ALIGNS: [(TabAlign, &str); 4] = [
    (TabAlign::Left, "Left-aligned tab"),
    (TabAlign::Center, "Centered tab"),
    (TabAlign::Right, "Right-aligned tab"),
    (TabAlign::Char, "Tab aligned on a character"),
];

/// Where the selection's text column is on screen.
#[derive(Clone, Copy, Debug, PartialEq)]
enum OnScreen {
    /// Its lines start on this edge and run along the screen: across, or down in a vertical frame.
    Straight(Rect),
    /// It is turned or mirrored in the view, so no ruler lies along it.
    Turned,
}

/// The text column `col` of `frame` on screen; `None` when the frame is not in the view's document. The column of a
/// vertical frame runs down.
fn column_on_screen(app: &DesignApp, frame: u64, col: [f64; 4], vertical: bool) -> Option<OnScreen> {
    let st = app.session.active()?;
    let v = app.view()?;
    let rect = app.canvas_rect?;
    let xf = crate::canvas::Xf::new(rect, v);
    let id = designcraft_doc::ItemId(frame);
    let loc = st.doc.find(id)?;
    let it = st.doc.item_at(&loc)?;
    let layout = st.canvas_layout();
    let m = layout.xf(loc.spread) * st.doc.parent_xf(&loc) * st.doc.text_xf(it);
    let a = xf.to_screen(m * Point::new(col[0], col[1]));
    let b = xf.to_screen(m * Point::new(col[2], col[1]));
    let c = xf.to_screen(m * Point::new(col[0], col[3]));
    let same = |x: f32, y: f32| (x - y).abs() <= 0.5;
    let straight = if vertical {
        same(a.x, b.x) && b.y > a.y && same(a.y, c.y) && c.x < a.x
    } else {
        same(a.y, b.y) && b.x > a.x && same(a.x, c.x) && c.y > a.y
    };
    Some(if straight { OnScreen::Straight(Rect::from_two_pos(b, c)) } else { OnScreen::Turned })
}

fn panel_alignments(ui: &mut Ui, lang: &str, target: &Option<String>, current: TabAlign) -> Option<TabAlign> {
    use craft_ui_widgets::buttons::IconButton;
    use craft_ui_widgets::contract::{Props as _, Show as _};
    use craft_ui_widgets::primitives::IconSpec;

    let mut picked = None;
    for (align, label) in ALIGNS {
        let label = crate::i18n::tr(lang, label);
        if IconButton::new(IconSpec::svg(crate::icons::id(tab_icon(align))))
            .id_salt(("tabs-alignment", target, tab_icon(align)))
            .label(label.to_owned())
            .tooltip(label.to_owned())
            .selected(align == current)
            .show(ui)
            .clicked()
        {
            picked = Some(align);
        }
    }
    picked
}

fn panel_snap(ui: &mut Ui, lang: &str, target: &Option<String>, column: Option<OnScreen>) -> bool {
    use craft_ui_widgets::buttons::IconButton;
    use craft_ui_widgets::contract::{Props as _, Show as _};
    use craft_ui_widgets::primitives::IconSpec;

    let label = crate::i18n::tr(lang, "Position panel above text frame");
    let button = IconButton::new(IconSpec::svg(crate::icons::id("tab-snap")))
        .id_salt(("tabs-snap", target))
        .label(label.to_owned())
        .enabled(matches!(column, Some(OnScreen::Straight(_))));
    let button = if column == Some(OnScreen::Turned) {
        let why = crate::i18n::tr(lang, "Not available: the frame is rotated");
        button.tooltip(format!("{label}\n{why}")).description(why.to_owned())
    } else {
        button.tooltip(label.to_owned())
    };
    button.show(ui).clicked()
}

fn panel_menu(ui: &mut Ui, lang: &str, target: &Option<String>, selected: Option<usize>, cmds: &mut Vec<(&'static str, Value)>) {
    use craft_ui_widgets::buttons::IconButton;
    use craft_ui_widgets::contract::{PopupKind, Props as _, Show as _, ShowContainer as _, Trigger};
    use craft_ui_widgets::menu::{Menu, MenuItem};
    use craft_ui_widgets::primitives::IconSpec;

    let tr = |s: &'static str| crate::i18n::tr(lang, s);
    let opener = IconButton::new(IconSpec::svg(crate::icons::id("menu")))
        .id_salt(("tabs-menu-opener", target))
        .label(tr("Tabs").to_owned())
        .tooltip(tr("Tabs").to_owned())
        .popup(PopupKind::Menu)
        .show(ui);
    let _ = Menu::new(tr("Tabs").to_owned()).id_salt(("tabs-menu", target)).opened_by(&opener, Trigger::Click).show(ui, |ui, _| {
        for (label, id, needs_stop) in
            [("Clear All", "type.tabs.clear", false), ("Delete Tab", "type.tabs.remove", true), ("Repeat Tab", "type.tabs.repeat", true)]
        {
            if MenuItem::new(tr(label).to_owned()).id_salt(id).enabled(!needs_stop || selected.is_some()).show(ui).ran {
                cmds.push((id, selected.map_or(json!({}), |i| json!({"index": i}))));
            }
        }
        if MenuItem::new(tr("Reset Indents").to_owned()).id_salt("type.para").show(ui).ran {
            cmds.push(("type.para", json!({"attrs": {"leftIndent": 0, "firstLineIndent": 0, "rightIndent": 0}})));
        }
    });
}

/// The Tabs panel. The Leader and Align On fields' draft text remains future migration work.
pub fn show(app: &mut DesignApp, ui: &mut Ui) {
    use craft_ui_widgets::runtime::env::{Direction, with_env};

    let direction = if crate::i18n::is_rtl(&app.ui.language) { Direction::Rtl } else { Direction::Ltr };
    with_env(ui, |scope| scope.direction = Some(direction), |ui| show_contents(app, ui));
}

/// What the panel's controls show.
struct Controls<'a> {
    lang: &'a str,
    /// What the buttons act on: a button held while it changes does nothing.
    target: &'a Option<String>,
    unit: Unit,
    indents: &'a Indents,
    tabs: &'a [TabStop],
    /// What is selected on the ruler and its position.
    picked: Option<(Picked, f64)>,
    stop: Option<&'a TabStop>,
    align: TabAlign,
    column: Option<OnScreen>,
}

/// What the controls asked for.
#[derive(Default)]
struct Asked {
    align: Option<TabAlign>,
    /// The edit made in the X field, and whether an arrow key made it.
    position: Option<(RulerEdit, bool)>,
    snap: bool,
    commands: Vec<(&'static str, Value)>,
}

impl Controls<'_> {
    /// Shows the controls. What a pass asked for is added to `asked`: a container may run its body more than once.
    fn show(&self, ui: &mut Ui, asked: &mut Asked) {
        use crate::dialogs::text_forms::committed_text;
        use craft_ui_widgets::contract::{Props as _, ShowContainer as _, Sizing};
        use craft_ui_widgets::form::Field;
        use craft_ui_widgets::layout_components::Row;

        let tr = |s: &'static str| crate::i18n::tr(self.lang, s);
        let selected = match self.picked {
            Some((Picked::Stop(i), _)) => Some(i),
            _ => None,
        };
        Row::new().id_salt("tabs_controls").wrap(true).show(ui, |ui, _| {
            if let Some(align) = panel_alignments(ui, self.lang, self.target, self.align) {
                asked.align = Some(align);
            }
            Field::new(tr("X:")).id_salt("tabs_x").sizing(Sizing::Content).show(ui, |ui, _| {
                if let Some(x) = tab_forms::position_field(ui, tr("X:"), self.picked.map(|(_, at)| at), self.unit, false)
                    && let Some(edit) = x.on(self.picked, self.indents, self.tabs)
                {
                    asked.position = Some((edit, matches!(x, tab_forms::PositionEdit::By(_))));
                }
            });
            Field::new(tr("Leader:")).id_salt("tabs_leader").sizing(Sizing::Content).show(ui, |ui, _| {
                let leader = committed_text(ui, "tabs_leader", tr("Leader:"), self.stop.map_or("", |s| s.leader.as_str()), self.stop.is_some());
                if let (Some(l), Some(i)) = (leader, selected) {
                    asked.commands.push(("type.tabs.change", json!({"index": i, "leader": l})));
                }
            });
            Field::new(tr("Align On:")).id_salt("tabs_align_on").sizing(Sizing::Content).show(ui, |ui, _| {
                let char_tab = self.stop.is_some_and(|s| s.align == TabAlign::Char);
                let align_on = committed_text(ui, "tabs_align_on", tr("Align On:"), self.stop.map_or("", |s| s.align_on.as_str()), char_tab);
                if let (Some(c), Some(i)) = (align_on, selected) {
                    asked.commands.push(("type.tabs.change", json!({"index": i, "alignOn": c})));
                }
            });
            asked.snap |= panel_snap(ui, self.lang, self.target, self.column);
            panel_menu(ui, self.lang, self.target, selected, &mut asked.commands);
        });
    }
}

fn show_contents(app: &mut DesignApp, ui: &mut Ui) {
    let lang = app.ui.language.clone();
    let tr = |s: &'static str| crate::i18n::tr(&lang, s);
    let Ok(v) = app.session.execute("type.tabs.get", &json!({})) else {
        crate::rtl::label(ui, tr("Select text or a text frame."));
        return;
    };
    let tabs: Vec<TabStop> = serde_json::from_value(v["tabs"].clone()).unwrap_or_default();
    let num = |k: &str| v[k].as_f64().unwrap_or(f64::NAN);
    let rtl = v["direction"] == "rtl";
    let indents = Indents::new(num("leftIndent"), num("firstLineIndent"), num("rightIndent"), num("width"), rtl);
    let vertical = v["vertical"] == true;
    let unit = app.session.active().map(|d| d.doc.settings.horizontal_units).unwrap_or(Unit::Picas);
    let column = v["frame"].as_u64().zip(v["column"].as_array().and_then(|a| {
        let f = |i: usize| a.get(i).and_then(Value::as_f64);
        Some([f(0)?, f(1)?, f(2)?, f(3)?])
    }));
    let screen = column.and_then(|(f, c)| column_on_screen(app, f, c, vertical));
    let zoom = app.view().map(|v| v.zoom as f32);

    // Panel position over the frame: on request (the magnet, or opening the panel).
    // The panel's floating window in the docking layout.
    let win = crate::panel_docking::floating_rect(app, "tabs");
    let state = &mut app.ui.tabs_panel;
    if state.selected.is_some_and(|i| i >= tabs.len()) {
        state.selected = None;
    }
    // The strip and the margin over the contents, until the ruler was shown once.
    let top = state.ruler_top.unwrap_or(40.0);
    if state.snap_request > 0 {
        state.snap_request -= 1;
        if let (Some(OnScreen::Straight(column)), Some(z)) = (screen, zoom) {
            if vertical {
                let y = column.min.y - PAD - top;
                state.place = Some((pos2(column.max.x + GAP, y), MIN_WIDTH));
                state.place_height = Some(top + column.height() + 2.0 * PAD + MARGIN);
            } else {
                let size = crate::panel_docking::floating_size("tabs");
                state.place_height = state.tall.then_some(size.y);
                let h = state.place_height.or(win.map(|r| r.height())).unwrap_or(90.0);
                // The room beside the ruler plus its inset put position 0 over the column's edge; the panel spans at least
                // the column.
                let [left, right] = state.ruler_sides.unwrap_or([MARGIN; 2]).map(|side| side + PAD);
                let width = (column.width() + left + right).max(MIN_WIDTH);
                let x = if rtl { column.max.x + right - width } else { column.min.x - left };
                state.place = Some((pos2(x, (column.min.y - h - GAP).max(30.0)), width));
            }
            state.tall = vertical;
            state.snap = Some(z);
            ui.ctx().request_repaint();
        }
    }
    if state.snap.is_some() && state.snap != zoom {
        state.snap = None;
    }
    let picked = state.picked();
    let selected = state.selected;
    let sel = selected.and_then(|i| tabs.get(i));
    let current_align = sel.map_or(state.align, |s| s.align);
    // Stops have index identity, scoped to the real selected paragraphs and their document.
    // A held action may not follow a different range, stop, story, cell or document.
    // Alignment/leader values are not identity: ordinary edits must keep the same focus stop.
    let owner = app.session.active().map(|st| format!("{:?}", (st.uid, st.identity_epoch, &st.selection)));
    let target = owner.as_ref().map(|owner| format!("{:?}", (owner, selected, sel.map(|stop| stop.position.to_bits()))));

    use craft_ui_widgets::contract::{Props as _, Show as _, ShowContainer as _, Sizing};
    use craft_ui_widgets::layout_components::Stack;

    let snap_scale = app.ui.tabs_panel.snap;
    let controls = Controls {
        lang: &lang,
        target: &target,
        unit,
        indents: &indents,
        tabs: &tabs,
        picked: picked.map(|item| match item {
            Picked::Stop(_) => (item, sel.map_or(0.0, |s| s.position)),
            Picked::Marker(m) => (item, indents.position(m)),
        }),
        stop: sel,
        align: current_align,
        column: screen,
    };
    let interval = v["defaultInterval"].as_f64().unwrap_or(0.0);
    // Its id names the paragraphs, so a press or the focus on it doesn't go on to others; a changed list of stops ends
    // only the press.
    let ruler = || {
        tab_forms::TabRuler::new(&lang, tabs.clone(), indents, unit, interval, picked)
            .scale(snap_scale)
            .vertical(vertical)
            .id_salt(("tabs_ruler", &owner))
    };
    let mut asked = Asked::default();
    let mut ruled = None;
    if vertical {
        // The ruler stands at the left edge, beside the column the panel is to the right of, and the controls beside it.
        let length = match snap_scale {
            Some(scale) => indents.width as f32 * scale + 2.0 * PAD,
            None => win.map_or(crate::panel_docking::floating_size("tabs").y, |r| r.height()) - top - MARGIN,
        };
        let (area, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), length.max(MIN_LENGTH)), egui::Sense::hover());
        let at = Rect::from_min_max(area.min, pos2(area.min.x + tab_forms::HEIGHT, area.max.y));
        app.ui.tabs_panel.ruler_top = win.map(|r| (at.min.y - r.min.y).clamp(20.0, 80.0));
        let beside = Rect::from_min_max(pos2(at.max.x + GAP, area.min.y), area.max);
        controls.show(&mut ui.new_child(egui::UiBuilder::new().id_salt("tabs_beside").max_rect(beside)), &mut asked);
        ruled = Some(ruler().show_at(ui, at));
    } else {
        Stack::new().id_salt("tabs_panel").fill_width().show(ui, |ui, _| {
            controls.show(ui, &mut asked);
            ruled = Some(ruler().sizing(Sizing::FillWidth).show(ui));
        });
        app.ui.tabs_panel.note_sides(win, ruled.as_ref().map(|ruled| ruled.response.rect));
    }
    if let Some(a) = asked.align {
        app.ui.tabs_panel.align = a;
        if let Some(i) = selected {
            asked.commands.push(("type.tabs.change", json!({"index": i, "align": a})));
        }
    }
    if asked.snap {
        app.ui.tabs_panel.snap_request = 2;
        ui.ctx().request_repaint();
    }
    for (id, p) in asked.commands {
        match app.run(id, p) {
            Ok(r) if id.starts_with("type.tabs.") => app.ui.tabs_panel.pick(r["index"].as_u64().map(|i| Picked::Stop(i as usize))),
            _ => {}
        }
    }
    let ruled = ruled.and_then(|ruled| Some((ruled.edit?, ruled.by_key)));
    for (edit, by_key) in asked.position.into_iter().chain(ruled) {
        apply(app, ui.ctx(), edit, by_key, &owner, unit);
    }
}

/// Runs an edit made on the ruler or in the X field. One the keyboard made (`by_key`) is said, and the steps of a held
/// arrow key are one undo step.
fn apply(app: &mut DesignApp, ctx: &egui::Context, edit: RulerEdit, by_key: bool, owner: &Option<String>, unit: Unit) {
    let (id, params) = match &edit {
        RulerEdit::Select(item) => return app.ui.tabs_panel.pick(*item),
        RulerEdit::Add(x) => ("type.tabs.add", json!({"position": x, "align": app.ui.tabs_panel.align})),
        RulerEdit::Move(i, x) => ("type.tabs.move", json!({"index": i, "position": x})),
        RulerEdit::Remove(i) => ("type.tabs.remove", json!({"index": i})),
        RulerEdit::Cycle(i) => ("type.tabs.cycle", json!({"index": i})),
        RulerEdit::Indent(m, x) => ("type.tabs.indent", json!({"marker": m.name(), "position": x})),
    };
    let now = ctx.input(|input| input.time);
    let step = by_key && matches!(edit, RulerEdit::Move(..) | RulerEdit::Indent(..));
    let revision = |app: &DesignApp| app.session.active().map(|st| st.revision);
    let goes_on = step
        && app
            .ui
            .tabs_panel
            .stepped
            .as_ref()
            .is_some_and(|last| now - last.at <= HELD && Some(&last.owner) == owner.as_ref() && Some(last.revision) == revision(app));
    let before = app.session.active().map(|st| st.doc.clone());
    let Ok(r) = app.run(id, params) else { return };
    if goes_on && let Some(before) = &before {
        app.session.join_undo_step(before);
    }
    let picked = match &edit {
        RulerEdit::Indent(m, _) => Some(Picked::Marker(*m)),
        _ => r["index"].as_u64().map(|i| Picked::Stop(i as usize)),
    };
    app.ui.tabs_panel.pick(picked);
    app.ui.tabs_panel.stepped = step.then(|| Some(Stepped { at: now, owner: owner.clone()?, revision: revision(app)? })).flatten();
    if by_key {
        let align = r["index"].as_u64().and_then(|i| serde_json::from_value::<TabAlign>(r["tabs"][i as usize]["align"].clone()).ok());
        tab_forms::say(ctx, &app.ui.language, unit, &edit, align.unwrap_or_default());
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::kittest::Queryable;
    use serde_json::json;

    use crate::test_window;

    fn stops(app: &mut crate::DesignApp) -> Vec<f64> {
        let v = app.session.execute("type.tabs.get", &json!({})).unwrap();
        v["tabs"].as_array().unwrap().iter().map(|t| t["position"].as_f64().unwrap()).collect()
    }

    #[test]
    fn shortcut_opens_the_panel_and_a_click_on_the_ruler_adds_a_stop() {
        let mut app = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({})).unwrap();
        let r = app.run("frame.create", json!({"rect": [72, 72, 372, 300], "content": "text", "text": "Name\tPrice"})).unwrap();
        app.run("text.select", json!({"story": r["story"], "anchor": 0, "focus": 0})).unwrap();
        let mut h = test_window::open(app, egui::vec2(1400.0, 900.0));
        h.key_press_modifiers(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::T);
        h.run_steps(6);
        assert!(crate::panel_docking::floating_panels(&h.state().app).iter().any(|p| p == "tabs"), "Cmd+Shift+T floats the Tabs panel");
        // The ruler is the panel's last row, the strip along its top. Its group and the part under the pointer both carry
        // its name: the smallest one is the ruler.
        let ruler = h
            .query_all_by(|n| n.role() == egui::accesskit::Role::Group && n.label().as_deref() == Some("Tabs"))
            .map(|n| n.rect())
            .min_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
            .expect("the ruler");
        test_window::click_at(&mut h, egui::pos2(ruler.min.x + super::PAD + 60.0, ruler.min.y + super::STRIP * 0.5));
        let got = stops(&mut h.state_mut().app);
        assert_eq!(got.len(), 1, "one stop added");
        assert!(got[0] > 0.0);
        assert_eq!(h.state().app.ui.tabs_panel.selected, Some(0));
        // The menu item (Type › Tabs) closes it again.
        h.state_mut().app.run("app.tabsPanel", json!({})).unwrap();
        assert!(!crate::panel_docking::floating_panels(&h.state().app).iter().any(|p| p == "tabs"));
    }
}

#[cfg(test)]
#[path = "tabs_ruler_tests.rs"]
mod ruler_tests;

#[cfg(test)]
mod framework_actions_tests {
    use super::*;
    use craft_ui_widgets::runtime::inspect::{Element, Recorded};
    use egui::{Event, Key, Modifiers, PointerButton, Rect};
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };
    use std::sync::Arc;

    pub(super) struct State {
        pub(super) app: DesignApp,
        recorded: Option<Arc<Recorded>>,
        pub(super) parent: Rect,
    }

    pub(super) fn text_app() -> (DesignApp, Value) {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({"pages": 1, "facingPages": false})).unwrap();
        let frame = app.run("frame.create", json!({"rect": [72, 72, 372, 300], "content": "text", "text": "first\trow\nsecond\trow"})).unwrap();
        app.run("text.select", json!({"story": frame["story"], "anchor": 0, "focus": 0})).unwrap();
        app.canvas_rect = Some(Rect::from_min_size(pos2(500.0, 0.0), vec2(600.0, 700.0)));
        (app, frame["story"].clone())
    }

    pub(super) fn add_stops(app: &mut DesignApp, positions: &[f64]) {
        for position in positions {
            app.run("type.tabs.add", json!({"position": position})).unwrap();
        }
    }

    fn install_arabic_fixture(ctx: &egui::Context, language: &str) {
        #[cfg(target_os = "macos")]
        let family = "Geeza Pro";
        #[cfg(target_os = "windows")]
        let family = "Segoe UI";
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let family = "DejaVu Sans";
        let db = designcraft_fonts::FontDb::global();
        assert!(db.has_family(family), "the native Arabic fixture requires already-installed {family}; no tofu, font installation or skipped locale");
        let face = db.face(family, "Regular");
        assert!(face.family.eq_ignore_ascii_case(family) && !face.is_placeholder(), "require the real {family}, not {}", face.family);
        let keys = [
            "Select text or a text frame.",
            "Tabs",
            "X:",
            "Leader:",
            "Align On:",
            "Position panel above text frame",
            "Clear All",
            "Delete Tab",
            "Repeat Tab",
            "Reset Indents",
        ];
        let mut covered = std::collections::BTreeSet::new();
        for key in keys.into_iter().chain(ALIGNS.into_iter().map(|(_, label)| label)) {
            for c in crate::i18n::tr(language, key).chars().filter(|c| designcraft_fonts::is_rtl(*c) || ('\u{0600}'..='\u{06ff}').contains(c)) {
                assert!(face.covers(c), "{family} lacks real Tabs glyph U+{:04X} from {key}", u32::from(c));
                covered.insert(c);
            }
        }
        assert!(!covered.is_empty());
        let mut definitions = ctx.fonts(|fonts| fonts.definitions().clone());
        let fallback = crate::theme::SystemFont::new("Arab", face.family.clone(), face.data().to_vec(), face.index());
        crate::theme::add_system_fallbacks(&mut definitions, &[fallback], language);
        ctx.set_fonts(definitions);
        eprintln!(
            "Tabs Arabic fixture: {} {}, face {}, {} bytes, {} distinct Tabs glyphs covered",
            face.family,
            face.style,
            face.index(),
            face.data().len(),
            covered.len()
        );
    }

    pub(super) fn harness(mut app: DesignApp) -> Harness<'static, State> {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx, "");
        app.install_framework(&ctx);
        app.raw_input_hook(&ctx, &mut egui::RawInput::default());
        let mut locale_fonts_ready = false;
        let mut h = Harness::builder().with_context(ctx).with_size(vec2(900.0, 330.0)).build_ui_state(
            move |ui, state: &mut State| {
                if !locale_fonts_ready {
                    locale_fonts_ready = true;
                    if state.app.ui.language == "ar" {
                        install_arabic_fixture(ui.ctx(), &state.app.ui.language);
                        return;
                    }
                }
                let region = ui.scope_id();
                let (_, recorded) = craft_ui_widgets::runtime::inspect::record(ui, region, |ui| show(&mut state.app, ui));
                state.parent = ui.min_rect();
                if recorded.is_some() {
                    state.recorded = recorded;
                }
            },
            State { app, recorded: None, parent: Rect::NOTHING },
        );
        h.input_mut().max_texture_side = Some(8192);
        steps(&mut h, 3);
        h
    }

    pub(super) fn steps(h: &mut Harness<'_, State>, count: usize) {
        for _ in 0..count {
            let mut raw = std::mem::take(h.input_mut());
            let ctx = h.ctx.clone();
            h.state_mut().app.raw_input_hook(&ctx, &mut raw);
            *h.input_mut() = raw;
            h.step();
        }
    }

    pub(super) fn event(h: &mut Harness<'_, State>, event: Event) {
        h.input_mut().events.push(event);
        steps(h, 1);
    }

    fn key(h: &mut Harness<'_, State>, key: Key) {
        for pressed in [true, false] {
            event(h, Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE });
        }
        steps(h, 2);
    }

    pub(super) fn pointer(h: &mut Harness<'_, State>, pos: egui::Pos2, pressed: bool) {
        event(h, Event::PointerMoved(pos));
        event(h, Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
    }

    pub(super) fn click_at(h: &mut Harness<'_, State>, pos: egui::Pos2) {
        pointer(h, pos, true);
        pointer(h, pos, false);
        steps(h, 2);
    }

    fn label(h: &Harness<'_, State>, english: &str) -> String {
        crate::i18n::tr(&h.state().app.ui.language, english).to_owned()
    }

    fn element(h: &Harness<'_, State>, component: &str, english: &str) -> Element {
        let name = label(h, english);
        let found: Vec<_> = h
            .state()
            .recorded
            .as_ref()
            .unwrap()
            .elements
            .iter()
            .filter(|e| e.component == component && e.facts.as_ref().is_some_and(|f| f.name.as_deref() == Some(name.as_str())))
            .cloned()
            .collect();
        assert_eq!(found.len(), 1, "one real {component} named {name}: {found:?}");
        found[0].clone()
    }

    fn click(h: &mut Harness<'_, State>, component: &str, english: &str) {
        let _ = element(h, component, english);
        let name = label(h, english);
        let role = if component == "MenuItem" { egui::accesskit::Role::MenuItem } else { egui::accesskit::Role::Button };
        let pos = h.get_by(|n| n.role() == role && n.label().as_deref() == Some(name.as_str())).rect().center();
        click_at(h, pos);
    }

    fn tab_to(h: &mut Harness<'_, State>, english: &str) {
        let name = label(h, english);
        // One complete current accessibility-tree cycle also includes the legacy fields/ruler.
        let bound = h.query_all_by(|_| true).count();
        for _ in 0..=bound {
            if h.query_by(|n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some(name.as_str()))
                .is_some_and(|n| n.is_focused())
            {
                return;
            }
            key(h, Key::Tab);
        }
        panic!("natural Tab did not reach {name} in the current real control cycle");
    }

    fn menu_key_to(h: &mut Harness<'_, State>, english: &str) {
        let name = label(h, english);
        let bound = h.query_all_by(|n| n.role() == egui::accesskit::Role::MenuItem).count();
        assert!(bound > 0, "open the actual menu first");
        for _ in 0..=bound {
            if h.query_by(|n| n.role() == egui::accesskit::Role::MenuItem && n.label().as_deref() == Some(name.as_str()))
                .is_some_and(|n| n.is_focused())
            {
                return;
            }
            key(h, Key::ArrowDown);
        }
        panic!("natural menu arrows did not reach {name}");
    }

    fn closed(h: &Harness<'_, State>) {
        assert_eq!(h.query_all_by(|n| n.role() == egui::accesskit::Role::MenuItem).count(), 0, "the real menu must close");
    }

    pub(super) fn tab_state(h: &mut Harness<'_, State>) -> Value {
        h.state_mut().app.session.execute("type.tabs.get", &json!({})).unwrap()
    }

    pub(super) fn positions(h: &mut Harness<'_, State>) -> Vec<f64> {
        tab_state(h)["tabs"].as_array().unwrap().iter().map(|tab| tab["position"].as_f64().unwrap()).collect()
    }

    fn select(h: &mut Harness<'_, State>, story: &Value, at: usize) {
        h.state_mut().app.run("text.select", json!({"story": story, "anchor": at, "focus": at})).unwrap();
        steps(h, 2);
    }

    pub(super) fn ruler_at(h: &mut Harness<'_, State>, position: f64) -> egui::Pos2 {
        let state = tab_state(h);
        let parent = h.state().parent;
        // The unmodified ruler is the full-width final H-point allocation of the actual parent.
        let scale = h.state().app.ui.tabs_panel.snap.unwrap_or((parent.width() - 2.0 * PAD) / state["width"].as_f64().unwrap() as f32);
        pos2(parent.left() + PAD + position as f32 * scale, parent.bottom() - H + STRIP * 0.5)
    }

    fn pick_stop(h: &mut Harness<'_, State>, index: usize) {
        let position = positions(h)[index];
        let pos = ruler_at(h, position);
        let start = h.state().app.session.journal.len();
        click_at(h, pos);
        assert_eq!(h.state().app.ui.tabs_panel.selected, Some(index), "select using the real ruler");
        assert!(calls(h, start).is_empty(), "selecting a stop is not an edit");
    }

    pub(super) fn calls(h: &Harness<'_, State>, from: usize) -> Vec<(String, Value)> {
        h.state().app.session.journal[from..]
            .iter()
            .filter(|(id, _)| {
                matches!(
                    id.as_str(),
                    "type.tabs.add"
                        | "type.tabs.move"
                        | "type.tabs.change"
                        | "type.tabs.clear"
                        | "type.tabs.remove"
                        | "type.tabs.repeat"
                        | "type.tabs.cycle"
                        | "type.tabs.indent"
                        | "type.para"
                )
            })
            .cloned()
            .collect()
    }

    fn call(id: &str, params: Value) -> (String, Value) {
        (id.to_owned(), params)
    }

    pub(super) fn undo_len(h: &Harness<'_, State>) -> usize {
        h.state().app.session.active().unwrap().history.undo.len()
    }

    pub(super) fn undo(h: &mut Harness<'_, State>) {
        h.state_mut().app.run("edit.undo", json!({})).unwrap();
        steps(h, 2);
    }

    #[test]
    fn installed_ruler_does_not_finish_a_drag_on_another_paragraph() {
        let (mut app, story) = text_app();
        add_stops(&mut app, &[72.0, 144.0]);
        app.run("text.select", json!({"story": story, "anchor": 10, "focus": 10})).unwrap();
        add_stops(&mut app, &[48.0, 120.0]);
        app.run("text.select", json!({"story": story, "anchor": 0, "focus": 0})).unwrap();
        let mut h = harness(app);
        let from = ruler_at(&mut h, 144.0);
        let to = ruler_at(&mut h, 200.0);
        pointer(&mut h, from, true);
        event(&mut h, Event::PointerMoved(to));
        steps(&mut h, 2);
        assert_eq!(h.state().app.ui.tabs_panel.selected, Some(1), "the real drag has grabbed the second tab");
        assert_eq!(positions(&mut h), [72.0, 144.0], "drag remains uncommitted");
        select(&mut h, &story, 10);
        assert_eq!(positions(&mut h), [48.0, 120.0]);
        let before = h.state().app.session.active().unwrap().doc.clone();
        let history = undo_len(&h);
        let mark = h.state().app.session.journal.len();
        pointer(&mut h, to, false);
        steps(&mut h, 2);
        assert_eq!(positions(&mut h), [48.0, 120.0], "the release must not move the other paragraph's tab");
        assert!(calls(&h, mark).is_empty());
        assert_eq!(undo_len(&h), history);
        assert!(Arc::ptr_eq(&h.state().app.session.active().unwrap().doc, &before));

        let from = ruler_at(&mut h, 48.0);
        let to = ruler_at(&mut h, 64.0);
        pointer(&mut h, from, true);
        event(&mut h, Event::PointerMoved(to));
        steps(&mut h, 2);
        assert_eq!(h.state().app.ui.tabs_panel.selected, Some(0), "the gesture may select a new tab before release");
        pointer(&mut h, to, false);
        steps(&mut h, 2);
        assert_eq!(positions(&mut h), [64.0, 120.0]);
        assert_eq!(calls(&h, mark), [call("type.tabs.move", json!({"index": 0, "position": 64.0}))]);
        assert_eq!(undo_len(&h), history + 1);
        undo(&mut h);
        assert!(Arc::ptr_eq(&h.state().app.session.active().unwrap().doc, &before));
    }

    #[test]
    fn installed_default_alignment_uses_real_pointer_and_tab_without_document_edits_until_ruler_add() {
        let (app, _) = text_app();
        let mut h = harness(app);
        let before = h.state().app.session.active().unwrap().doc.clone();
        let history = undo_len(&h);
        let start = h.state().app.session.journal.len();
        for (label, align, keyboard) in [
            ("Centered tab", TabAlign::Center, false),
            ("Tab aligned on a character", TabAlign::Char, true),
            ("Left-aligned tab", TabAlign::Left, false),
            ("Right-aligned tab", TabAlign::Right, true),
        ] {
            if keyboard {
                tab_to(&mut h, label);
                key(&mut h, Key::Space);
            } else {
                click(&mut h, "IconButton", label);
            }
            assert_eq!(h.state().app.ui.tabs_panel.align, align);
            assert_eq!(h.state().app.ui.tabs_panel.selected, None);
            assert!(positions(&mut h).is_empty());
            assert!(calls(&h, start).is_empty());
            assert_eq!(undo_len(&h), history);
            assert!(Arc::ptr_eq(&h.state().app.session.active().unwrap().doc, &before));
        }
        let pos = ruler_at(&mut h, 75.0);
        click_at(&mut h, pos);
        assert_eq!(calls(&h, start), [call("type.tabs.add", json!({"position": 75.0, "align": "right"}))]);
        assert_eq!(positions(&mut h), [75.0]);
        assert_eq!(tab_state(&mut h)["tabs"][0]["align"], "right");
        assert_eq!(undo_len(&h), history + 1);
        steps(&mut h, 3);
        assert_eq!(calls(&h, start).len(), 1);
        undo(&mut h);
        assert!(Arc::ptr_eq(&h.state().app.session.active().unwrap().doc, &before));
    }

    #[test]
    fn installed_selected_stop_alignment_preserves_other_stop_and_paragraph_with_separate_undo() {
        let (mut app, story) = text_app();
        add_stops(&mut app, &[72.0, 144.0]);
        let mut h = harness(app);
        let before = h.state().app.session.active().unwrap().doc.clone();
        let history = undo_len(&h);
        pick_stop(&mut h, 1);
        let start = h.state().app.session.journal.len();
        click(&mut h, "IconButton", "Right-aligned tab");
        assert_eq!(calls(&h, start), [call("type.tabs.change", json!({"index": 1, "align": "right"}))]);
        let right = tab_state(&mut h)["tabs"].clone();
        assert_eq!(right[0]["align"], "left");
        assert_eq!(right[1]["align"], "right");
        assert_eq!(positions(&mut h), [72.0, 144.0]);
        assert_eq!(undo_len(&h), history + 1);
        tab_to(&mut h, "Tab aligned on a character");
        let start = h.state().app.session.journal.len();
        key(&mut h, Key::Space);
        assert_eq!(calls(&h, start), [call("type.tabs.change", json!({"index": 1, "align": "char"}))]);
        let changed = tab_state(&mut h)["tabs"].clone();
        assert_eq!(changed[0], right[0]);
        assert_eq!(changed[1]["align"], "char");
        assert_eq!(changed[1]["alignOn"], ".");
        let name = label(&h, "Tab aligned on a character");
        assert!(
            h.get_by(|n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some(name.as_str())).is_focused(),
            "an ordinary alignment edit retains the real keyboard focus stop"
        );
        assert_eq!(undo_len(&h), history + 2);
        steps(&mut h, 3);
        assert_eq!(calls(&h, start).len(), 1);
        undo(&mut h);
        assert_eq!(tab_state(&mut h)["tabs"], right);
        undo(&mut h);
        assert!(Arc::ptr_eq(&h.state().app.session.active().unwrap().doc, &before));
        select(&mut h, &story, 10);
        assert!(positions(&mut h).is_empty(), "the other paragraph is not the command target");
        select(&mut h, &story, 0);
        assert_eq!(positions(&mut h), [72.0, 144.0]);
    }

    #[test]
    fn installed_menu_delete_clear_disabled_boundaries_close_and_do_not_replay() {
        let (mut app, _) = text_app();
        add_stops(&mut app, &[72.0, 144.0]);
        let mut h = harness(app);
        let before = h.state().app.session.active().unwrap().doc.clone();
        let history = undo_len(&h);
        let start = h.state().app.session.journal.len();
        let name = label(&h, "Tabs");
        assert_eq!(
            h.get_by(|n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some(name.as_str())).accesskit_node().has_popup(),
            Some(egui::accesskit::HasPopup::Menu)
        );
        click(&mut h, "IconButton", "Tabs");
        for name in ["Delete Tab", "Repeat Tab"] {
            assert!(element(&h, "MenuItem", name).facts.unwrap().disabled);
            click(&mut h, "MenuItem", name);
            assert!(calls(&h, start).is_empty());
            assert_eq!(undo_len(&h), history);
        }
        key(&mut h, Key::Escape);
        closed(&h);
        tab_to(&mut h, "Tabs");
        key(&mut h, Key::Space);
        menu_key_to(&mut h, "Clear All");
        key(&mut h, Key::Enter);
        assert_eq!(calls(&h, start), [call("type.tabs.clear", json!({}))]);
        assert!(positions(&mut h).is_empty());
        closed(&h);
        assert_eq!(undo_len(&h), history + 1);
        steps(&mut h, 3);
        assert_eq!(calls(&h, start).len(), 1);
        undo(&mut h);
        assert!(Arc::ptr_eq(&h.state().app.session.active().unwrap().doc, &before));
        for (index, label, id, remaining) in [(1, "Delete Tab", "type.tabs.remove", vec![72.0]), (0, "Clear All", "type.tabs.clear", vec![])] {
            pick_stop(&mut h, index);
            let start = h.state().app.session.journal.len();
            click(&mut h, "IconButton", "Tabs");
            click(&mut h, "MenuItem", label);
            assert_eq!(calls(&h, start), [call(id, json!({"index": index}))]);
            assert_eq!(positions(&mut h), remaining);
            assert_eq!(h.state().app.ui.tabs_panel.selected, None);
            assert_eq!(undo_len(&h), history + 1);
            closed(&h);
            steps(&mut h, 3);
            assert_eq!(calls(&h, start).len(), 1);
            undo(&mut h);
            assert!(Arc::ptr_eq(&h.state().app.session.active().unwrap().doc, &before));
        }
    }

    #[test]
    fn installed_repeat_uses_real_menu_keys_and_preserves_real_refusal_without_history() {
        let (mut app, _) = text_app();
        add_stops(&mut app, &[72.0, 144.0]);
        let mut h = harness(app);
        let before = h.state().app.session.active().unwrap().doc.clone();
        let history = undo_len(&h);
        pick_stop(&mut h, 1);
        tab_to(&mut h, "Tabs");
        key(&mut h, Key::Space);
        menu_key_to(&mut h, "Repeat Tab");
        let start = h.state().app.session.journal.len();
        key(&mut h, Key::Enter);
        assert_eq!(calls(&h, start), [call("type.tabs.repeat", json!({"index": 1}))]);
        assert_eq!(positions(&mut h), [72.0, 144.0, 216.0, 288.0]);
        assert_eq!(h.state().app.ui.tabs_panel.selected, Some(1));
        assert_eq!(undo_len(&h), history + 1);
        closed(&h);
        steps(&mut h, 3);
        assert_eq!(calls(&h, start).len(), 1);
        undo(&mut h);
        assert!(Arc::ptr_eq(&h.state().app.session.active().unwrap().doc, &before));

        let (mut app, _) = text_app();
        add_stops(&mut app, &[0.5]);
        let mut h = harness(app);
        pick_stop(&mut h, 0);
        let before = h.state().app.session.active().unwrap().doc.clone();
        let history = undo_len(&h);
        let start = h.state().app.session.journal.len();
        click(&mut h, "IconButton", "Tabs");
        assert!(!element(&h, "MenuItem", "Repeat Tab").facts.unwrap().disabled, "the existing UI lets the engine report this legitimate refusal");
        click(&mut h, "MenuItem", "Repeat Tab");
        assert!(calls(&h, start).is_empty(), "a refused command is not a successful journal entry");
        assert!(h.state().app.ui.status.contains("at least 1 pt"));
        assert_eq!(positions(&mut h), [0.5]);
        assert_eq!(undo_len(&h), history);
        assert!(Arc::ptr_eq(&h.state().app.session.active().unwrap().doc, &before));
        closed(&h);
    }

    #[test]
    fn installed_reset_indents_retains_stops_exact_payload_and_one_independent_undo() {
        let (mut app, _) = text_app();
        add_stops(&mut app, &[72.0]);
        app.run("type.para", json!({"attrs": {"leftIndent": 18.0, "firstLineIndent": -6.0, "rightIndent": 12.0}})).unwrap();
        let mut h = harness(app);
        let before = h.state().app.session.active().unwrap().doc.clone();
        let previous = tab_state(&mut h);
        let history = undo_len(&h);
        tab_to(&mut h, "Tabs");
        key(&mut h, Key::Space);
        menu_key_to(&mut h, "Reset Indents");
        let start = h.state().app.session.journal.len();
        key(&mut h, Key::Space);
        assert_eq!(calls(&h, start), [call("type.para", json!({"attrs": {"leftIndent": 0, "firstLineIndent": 0, "rightIndent": 0}}))]);
        let reset = tab_state(&mut h);
        for name in ["leftIndent", "firstLineIndent", "rightIndent"] {
            assert_eq!(reset[name].as_f64(), Some(0.0));
        }
        assert_eq!(reset["tabs"], previous["tabs"]);
        assert_eq!(undo_len(&h), history + 1);
        closed(&h);
        steps(&mut h, 3);
        assert_eq!(calls(&h, start).len(), 1);
        undo(&mut h);
        assert_eq!(tab_state(&mut h), previous);
        assert!(Arc::ptr_eq(&h.state().app.session.active().unwrap().doc, &before));
    }

    #[test]
    fn installed_snap_enabled_and_disabled_keep_panel_state_separate_from_document_history() {
        for enabled in [true, false] {
            let (mut app, _) = text_app();
            if !enabled {
                app.canvas_rect = None;
            }
            let mut h = harness(app);
            let before = h.state().app.session.active().unwrap().doc.clone();
            let history = undo_len(&h);
            let start = h.state().app.session.journal.len();
            let button = element(&h, "IconButton", "Position panel above text frame");
            assert_eq!(!button.facts.unwrap().disabled, enabled);
            click(&mut h, "IconButton", "Position panel above text frame");
            if enabled {
                assert_eq!(h.state().app.ui.tabs_panel.snap, h.state().app.view().map(|view| view.zoom as f32));
                let (position, width) = h.state().app.ui.tabs_panel.place.unwrap();
                assert!(position.x.is_finite() && position.y.is_finite());
                assert!(width >= MIN_WIDTH);
            } else {
                assert_eq!(h.state().app.ui.tabs_panel.snap, None);
                assert_eq!(h.state().app.ui.tabs_panel.place, None);
                assert_eq!(h.state().app.ui.tabs_panel.snap_request, 0);
            }
            assert!(calls(&h, start).is_empty());
            assert_eq!(undo_len(&h), history);
            assert!(Arc::ptr_eq(&h.state().app.session.active().unwrap().doc, &before));
            steps(&mut h, 3);
            assert!(calls(&h, start).is_empty());
        }
    }

    #[test]
    fn installed_held_alignment_cannot_follow_another_paragraph_stop_document_or_absent_selection() {
        for transition in ["paragraph", "stop", "document", "absent"] {
            let (mut app, story) = text_app();
            add_stops(&mut app, &[72.0, 144.0]);
            app.run("text.select", json!({"story": story, "anchor": 10, "focus": 10})).unwrap();
            add_stops(&mut app, &[72.0, 144.0]);
            app.run("text.select", json!({"story": story, "anchor": 0, "focus": 0})).unwrap();
            let mut h = harness(app);
            pick_stop(&mut h, 0);
            let name = label(&h, "Right-aligned tab");
            let pos = h.get_by(|n| n.role() == egui::accesskit::Role::Button && n.label().as_deref() == Some(name.as_str())).rect().center();
            pointer(&mut h, pos, true);
            match transition {
                "paragraph" => {
                    h.state_mut().app.run("text.select", json!({"story": story, "anchor": 10, "focus": 10})).unwrap();
                }
                "stop" => {
                    h.state_mut().app.run("type.tabs.remove", json!({"index": 0})).unwrap();
                }
                "document" => {
                    h.state_mut().app.run("file.new", json!({"pages": 1})).unwrap();
                    let frame = h
                        .state_mut()
                        .app
                        .run("frame.create", json!({"rect": [72, 72, 372, 300], "content": "text", "text": "another\tparagraph"}))
                        .unwrap();
                    h.state_mut().app.run("text.select", json!({"story": frame["story"], "anchor": 0, "focus": 0})).unwrap();
                    add_stops(&mut h.state_mut().app, &[72.0, 144.0]);
                }
                "absent" => {
                    h.state_mut().app.run("selection.set", json!({"ids": []})).unwrap();
                }
                _ => panic!("unknown case {transition:?}"),
            }
            steps(&mut h, 2);
            let target_before = h.state().app.session.active().unwrap().doc.clone();
            let original_before = h.state().app.session.documents()[0].doc.clone();
            let history = undo_len(&h);
            let start = h.state().app.session.journal.len();
            pointer(&mut h, pos, false);
            steps(&mut h, 3);
            assert!(calls(&h, start).is_empty(), "held action must cancel across {transition}");
            assert_eq!(undo_len(&h), history);
            assert!(Arc::ptr_eq(&h.state().app.session.active().unwrap().doc, &target_before));
            if transition == "absent" {
                select(&mut h, &story, 0);
            }
            assert_eq!(h.state().app.ui.tabs_panel.selected, Some(0));
            let start = h.state().app.session.journal.len();
            click(&mut h, "IconButton", "Right-aligned tab");
            assert_eq!(calls(&h, start), [call("type.tabs.change", json!({"index": 0, "align": "right"}))]);
            assert_eq!(tab_state(&mut h)["tabs"][0]["align"], "right");
            assert_eq!(undo_len(&h), history + 1);
            undo(&mut h);
            assert!(Arc::ptr_eq(&h.state().app.session.active().unwrap().doc, &target_before));
            assert!(Arc::ptr_eq(&h.state().app.session.documents()[0].doc, &original_before));
        }
    }

    #[test]
    fn installed_held_menu_row_cannot_retarget_another_paragraph_and_fresh_menu_recovers() {
        let (mut app, story) = text_app();
        add_stops(&mut app, &[72.0, 144.0]);
        app.run("text.select", json!({"story": story, "anchor": 10, "focus": 10})).unwrap();
        add_stops(&mut app, &[80.0, 160.0]);
        app.run("text.select", json!({"story": story, "anchor": 0, "focus": 0})).unwrap();
        let mut h = harness(app);
        pick_stop(&mut h, 0);
        click(&mut h, "IconButton", "Tabs");
        let name = label(&h, "Delete Tab");
        let pos = h.get_by(|n| n.role() == egui::accesskit::Role::MenuItem && n.label().as_deref() == Some(name.as_str())).rect().center();
        pointer(&mut h, pos, true);
        select(&mut h, &story, 10);
        let before = h.state().app.session.active().unwrap().doc.clone();
        let history = undo_len(&h);
        let start = h.state().app.session.journal.len();
        pointer(&mut h, pos, false);
        steps(&mut h, 3);
        closed(&h);
        assert!(calls(&h, start).is_empty());
        assert_eq!(positions(&mut h), [80.0, 160.0]);
        assert_eq!(undo_len(&h), history);
        assert!(Arc::ptr_eq(&h.state().app.session.active().unwrap().doc, &before));
        click(&mut h, "IconButton", "Tabs");
        click(&mut h, "MenuItem", "Delete Tab");
        assert_eq!(calls(&h, start), [call("type.tabs.remove", json!({"index": 0}))]);
        assert_eq!(positions(&mut h), [160.0]);
        assert_eq!(undo_len(&h), history + 1);
        closed(&h);
        undo(&mut h);
        assert!(Arc::ptr_eq(&h.state().app.session.active().unwrap().doc, &before));
        select(&mut h, &story, 0);
        assert_eq!(positions(&mut h), [72.0, 144.0]);
    }

    #[test]
    fn installed_localized_complete_tab_and_menu_labels_keep_natural_keyboard_and_logical_rtl() {
        for language in ["de", "ar"] {
            let (mut app, _) = text_app();
            app.ui.language = language.to_owned();
            let mut h = harness(app);
            let before = h.state().app.session.active().unwrap().doc.clone();
            let history = undo_len(&h);
            let start = h.state().app.session.journal.len();
            for (_, english) in ALIGNS {
                let name = label(&h, english);
                assert_ne!(name, english, "exercise real translated complete names");
                let button = element(&h, "IconButton", english);
                assert_eq!(button.facts.as_ref().unwrap().name.as_deref(), Some(name.as_str()));
                assert!(button.stop.is_some());
            }
            assert_eq!(label(&h, "Right-aligned tab"), if language == "de" { "Rechtsbündiger Tabulator" } else { "علامة جدولة محاذاة لليمين" });
            tab_to(&mut h, "Right-aligned tab");
            key(&mut h, Key::Space);
            assert_eq!(h.state().app.ui.tabs_panel.align, TabAlign::Right);
            assert!(calls(&h, start).is_empty());
            assert_eq!(undo_len(&h), history);
            assert!(Arc::ptr_eq(&h.state().app.session.active().unwrap().doc, &before));
            let pos = ruler_at(&mut h, 60.0);
            click_at(&mut h, pos);
            assert_eq!(calls(&h, start), [call("type.tabs.add", json!({"position": 60.0, "align": "right"}))]);
            assert_eq!(tab_state(&mut h)["tabs"][0]["align"], "right");
            assert_eq!(undo_len(&h), history + 1);
            undo(&mut h);
            assert!(Arc::ptr_eq(&h.state().app.session.active().unwrap().doc, &before));
            let start = h.state().app.session.journal.len();
            tab_to(&mut h, "Tabs");
            key(&mut h, Key::Space);
            for english in ["Clear All", "Delete Tab", "Repeat Tab", "Reset Indents"] {
                let name = label(&h, english);
                assert_ne!(name, english);
                assert_eq!(element(&h, "MenuItem", english).facts.as_ref().unwrap().name.as_deref(), Some(name.as_str()));
            }
            key(&mut h, Key::Escape);
            closed(&h);
            assert!(calls(&h, start).is_empty());
            assert_eq!(undo_len(&h), history);
        }
    }
}
