//! Colour entry: the mode, channel sliders and fields, hex field, out-of-gamut alert and colour bar
//! every place that takes a colour shares. A host gives [`ColorEntry`] a colour and gets back what
//! the user did ([`EntryOutput`]); the host runs the command, so the widget holds no document state.

use std::cell::RefCell;

use craft_behavior::{Codec, DragModifier, DragModifiers, EditEvent, NotAValue, Value as Bindable};
use craft_color_ui::ui::{ColorRamp, Gamut, RampKind, RampPick};
use craft_theme::Srgba;
use craft_ui_widgets::contract::{Bind, Entry, LeastHeight, Props as _, Show as _, ShowContainer as _, Sizing};
use craft_ui_widgets::display::Text;
use craft_ui_widgets::form::Field;
use craft_ui_widgets::layout_components::Row;
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::runtime::env::UnitKind;
use craft_ui_widgets::text::{NumberField, TextField};
use craft_ui_widgets::value_drag::{Slider, SliderThumb, TrackFace};
use designcraft_color::{Color, cms};
use egui::{Color32, Ui};

use crate::channel_ramp::ChannelRamp;
use crate::i18n::tr;
use crate::widgets::printable_chip::PrintableChip;

/// What the entry's fields count.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum EntryMode {
    Cmyk,
    Rgb,
    Hsb,
    Lab,
    Gray,
}

/// One channel of a mode, in the units its field shows.
struct Channel {
    label: &'static str,
    name: &'static str,
    min: f64,
    max: f64,
    unit: Option<UnitKind>,
}

const fn channel(label: &'static str, name: &'static str, min: f64, max: f64, unit: Option<UnitKind>) -> Channel {
    Channel { label, name, min, max, unit }
}

const PERCENT: Option<UnitKind> = Some(UnitKind::Percent);
const CMYK: [Channel; 4] = [
    channel("C", "Cyan", 0.0, 100.0, PERCENT),
    channel("M", "Magenta", 0.0, 100.0, PERCENT),
    channel("Y", "Yellow", 0.0, 100.0, PERCENT),
    channel("K", "Black", 0.0, 100.0, PERCENT),
];
const RGB: [Channel; 3] = [channel("R", "Red", 0.0, 255.0, None), channel("G", "Green", 0.0, 255.0, None), channel("B", "Blue", 0.0, 255.0, None)];
const HSB: [Channel; 3] = [
    channel("H", "Hue", 0.0, 360.0, Some(UnitKind::Degrees)),
    channel("S", "Saturation", 0.0, 100.0, PERCENT),
    channel("B", "Brightness", 0.0, 100.0, PERCENT),
];
const LAB: [Channel; 3] =
    [channel("L", "Lightness", 0.0, 100.0, None), channel("a", "Green-red", -128.0, 127.0, None), channel("b", "Blue-yellow", -128.0, 127.0, None)];
const GRAY: [Channel; 1] = [channel("K", "Black", 0.0, 100.0, PERCENT)];

/// A mode's channel values, in its fields' units; unused places are 0.
pub(crate) type Values = [f64; 4];

impl EntryMode {
    pub fn id(self) -> &'static str {
        match self {
            EntryMode::Cmyk => "cmyk",
            EntryMode::Rgb => "rgb",
            EntryMode::Hsb => "hsb",
            EntryMode::Lab => "lab",
            EntryMode::Gray => "gray",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        [EntryMode::Cmyk, EntryMode::Rgb, EntryMode::Hsb, EntryMode::Lab, EntryMode::Gray].into_iter().find(|m| m.id() == id)
    }

    /// The mode's name, a translation key.
    pub fn name(self) -> &'static str {
        match self {
            EntryMode::Cmyk => "CMYK",
            EntryMode::Rgb => "RGB",
            EntryMode::Hsb => "HSB",
            EntryMode::Lab => "Lab",
            EntryMode::Gray => "Gray",
        }
    }

    /// The mode whose fields count what `c` is stored in.
    pub(crate) fn of(c: &Color) -> Self {
        match c {
            Color::Cmyk { .. } => EntryMode::Cmyk,
            Color::Rgb { .. } => EntryMode::Rgb,
            Color::Lab { .. } => EntryMode::Lab,
            Color::Gray { .. } => EntryMode::Gray,
        }
    }

    /// `c` in this mode's model, through the document's colour context and in the whole steps the fields show. A
    /// colour stored in that model already is unchanged.
    pub(crate) fn convert(self, c: &Color) -> Color {
        if Self::of(c) == self { *c } else { self.color(self.values(c).map(f64::round)) }
    }

    /// The mode a Shift-click on the colour bar goes to: CMYK, RGB, Lab and round again.
    pub fn next(self) -> Self {
        match self {
            EntryMode::Cmyk => EntryMode::Rgb,
            EntryMode::Rgb => EntryMode::Lab,
            EntryMode::Lab | EntryMode::Hsb | EntryMode::Gray => EntryMode::Cmyk,
        }
    }

    fn channels(self) -> &'static [Channel] {
        match self {
            EntryMode::Cmyk => &CMYK,
            EntryMode::Rgb => &RGB,
            EntryMode::Hsb => &HSB,
            EntryMode::Lab => &LAB,
            EntryMode::Gray => &GRAY,
        }
    }

    /// The decimals the mode's fields show and keep.
    fn decimals(self) -> usize {
        if self == EntryMode::Lab { 2 } else { 0 }
    }

    /// Whether Shift moves the mode's sliders together.
    fn tandem(self) -> bool {
        matches!(self, EntryMode::Cmyk | EntryMode::Rgb | EntryMode::Lab)
    }

    /// `c` in this mode's channels, through the document's colour context.
    pub(crate) fn values(self, c: &Color) -> Values {
        let cms = cms::active();
        let model = match self {
            EntryMode::Cmyk => cms::Model::Cmyk,
            EntryMode::Rgb | EntryMode::Hsb => cms::Model::Rgb,
            EntryMode::Lab => cms::Model::Lab,
            EntryMode::Gray => cms::Model::Gray,
        };
        let v = match cms.convert(c, model, cms.settings().intent) {
            Color::Cmyk { c, m, y, k } => [c, m, y, k].map(|v| f64::from(v) * 100.0),
            Color::Rgb { r, g, b } if self == EntryMode::Hsb => {
                let [h, s, b] = Color::hsb_of([r, g, b]).map(f64::from);
                [h, s * 100.0, b * 100.0, 0.0]
            }
            Color::Rgb { r, g, b } => [r, g, b, 0.0].map(|v| f64::from(v) * 255.0),
            Color::Lab { l, a, b } => [l, a, b, 0.0].map(f64::from),
            Color::Gray { k } => [f64::from(k) * 100.0, 0.0, 0.0, 0.0],
        };
        self.within(v)
    }

    /// The colour `v` stands for: HSB as RGB, the others in their own model.
    pub(crate) fn color(self, v: Values) -> Color {
        let f = v.map(|v| v as f32);
        match self {
            EntryMode::Cmyk => Color::cmyk(f[0] / 100.0, f[1] / 100.0, f[2] / 100.0, f[3] / 100.0),
            EntryMode::Rgb => Color::rgb(f[0] / 255.0, f[1] / 255.0, f[2] / 255.0),
            EntryMode::Hsb => Color::from_hsb(f[0], f[1] / 100.0, f[2] / 100.0),
            EntryMode::Lab => Color::lab(f[0], f[1], f[2]),
            EntryMode::Gray => Color::gray(f[0] / 100.0),
        }
    }

    /// `v` with each channel in its range; 0 for a value that isn't a number.
    fn within(self, mut v: Values) -> Values {
        for (v, ch) in v.iter_mut().zip(self.channels()) {
            *v = if v.is_nan() { 0.0 } else { v.clamp(ch.min, ch.max) };
        }
        v
    }

    /// The colour at `x` on the track of channel `k`: an ink or a primary by itself, or the shown
    /// colour `v` with that channel moved.
    fn track_color(self, k: usize, x: f64, v: Values) -> Color32 {
        let mut at = match self {
            EntryMode::Cmyk | EntryMode::Rgb | EntryMode::Gray => [0.0; 4],
            EntryMode::Hsb if k == 0 => [0.0, 100.0, 100.0, 0.0],
            EntryMode::Hsb | EntryMode::Lab => v,
        };
        at[k] = x;
        let [r, g, b, _] = self.color(at).to_rgba8(1.0);
        Color32::from_rgb(r, g, b)
    }
}

/// `anchor` with channel `i` at `x` and the others moved in proportion: by the ratio `x` is of the
/// channel's anchor value, never below 0, so that a Lab channel dragged through zero leaves the
/// others at zero instead of turning them to the opposite hue. A channel that starts at 0 has no
/// ratio: the others move by the same share of their ranges.
///
/// craft-color-ui's own rule moves a channel that is at 0 along with the others, and covers no
/// signed channel: it would turn a neutral Lab grey into a colour.
fn tandem_values(mode: EntryMode, anchor: Values, i: usize, x: f64) -> Values {
    let channels = mode.channels();
    let Some((dragged, from)) = channels.get(i).zip(anchor.get(i).copied()) else { return anchor };
    let mut out = anchor;
    for (j, ch) in channels.iter().enumerate() {
        out[j] = if j == i {
            x
        } else if from == 0.0 {
            anchor[j] + x / (dragged.max - dragged.min) * (ch.max - ch.min)
        } else {
            anchor[j] * (x / from).max(0.0)
        };
    }
    mode.within(out)
}

/// A slider drag in progress. It belongs to the colour it began on: once the mode, the target or the target's colour is
/// another, it shows and applies nothing for as long as the button stays down.
#[derive(Clone, Copy)]
struct Drag {
    mode: EntryMode,
    /// The target and its colour when the drag began.
    began: (egui::Id, Color),
    ended: bool,
    channel: usize,
    /// The values the drag has reached.
    moved: Values,
    /// The values when Shift went down; `None` while the slider moves alone.
    anchor: Option<Values>,
}

impl Drag {
    /// The drag as of this pass, over `target` in `mode`: with `together` the values shown now become the anchor, without
    /// it the other channels stay where they are.
    fn held(mut self, mode: EntryMode, target: (egui::Id, Color), together: bool) -> Self {
        self.ended |= (self.mode, self.began) != (mode, target);
        // The rounded values are what the user sees: a channel that shows 0 counts as 0.
        self.anchor = together.then(|| self.anchor.unwrap_or(self.moved.map(f64::round)));
        self
    }

    fn step(&mut self, x: f64) {
        self.moved = match self.anchor {
            Some(anchor) => tandem_values(self.mode, anchor, self.channel, x),
            None => {
                self.moved[self.channel] = x;
                self.mode.within(self.moved)
            }
        };
    }
}

/// What a [`ColorEntry`] shows.
#[derive(Clone, Copy)]
pub(crate) struct EntryOptions {
    /// The modes offered, in the combo's order; none leaves the combo out, for a host with one of its own.
    pub(crate) modes: &'static [EntryMode],
    /// A hex field in RGB mode.
    pub(crate) hex: bool,
    /// The colour bar under the channels.
    pub(crate) bar: bool,
    /// The out-of-gamut alert.
    pub(crate) gamut: bool,
    /// The first channel's field is its dialog's default stop, which `Initial::Default` opens on.
    pub(crate) default_stop: bool,
    /// Tells this entry's controls and kept values from another's.
    pub(crate) id_salt: &'static str,
}

/// What the user did to the colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum EntryEdit {
    /// A slider is being dragged: show it, don't apply it.
    Preview(Color),
    Commit(Color),
    /// The alert's closest printable colour was taken.
    Printable(Color),
    /// A pick on the colour bar; `other` for the fill or stroke that isn't in front.
    BarClick {
        color: Color,
        other: bool,
    },
}

#[derive(Default)]
pub(crate) struct EntryOutput {
    pub(crate) edit: Option<EntryEdit>,
    pub(crate) mode_changed: Option<EntryMode>,
    /// Why a typed value was changed or refused, for the status line.
    pub(crate) status: Option<String>,
    /// News for assistive technology.
    pub(crate) announce: Option<String>,
}

/// A colour that can't be printed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GamutAlert {
    /// The closest printable colour, in CMYK.
    pub(crate) nearest: Color,
}

/// The out-of-gamut alert of `color` in the active document's colour context, if it can't be printed.
pub(crate) fn gamut_alert(color: &Color) -> Option<GamutAlert> {
    // The panel and a dialog may ask for a colour each on every frame.
    const KEPT: usize = 4;
    type Checked = (u64, Color, Option<GamutAlert>);
    thread_local! {
        static CHECKED: RefCell<Vec<Checked>> = const { RefCell::new(Vec::new()) };
    }
    let generation = cms::generation();
    CHECKED.with_borrow_mut(|checked| {
        if let Some((.., alert)) = checked.iter().find(|(g, c, _)| *g == generation && c == color) {
            return *alert;
        }
        let alert = cms::active().gamut(color).nearest.map(|nearest| GamutAlert { nearest });
        if checked.len() >= KEPT {
            checked.remove(0);
        }
        checked.push((generation, *color, alert));
        alert
    })
}

/// `c` as the screen shows it.
pub(crate) fn srgba(c: &Color) -> Srgba {
    let [r, g, b] = c.to_rgb().map(|v| v.clamp(0.0, 1.0));
    Srgba::rgb(r, g, b)
}

fn rgb8(c: &Color) -> [u8; 4] {
    c.to_rgba8(1.0)
}

/// A hex colour's three bytes: `#rgb` or `#rrggbb`, the `#` optional, in either case.
fn parse_hex(text: &str) -> Option<[u8; 3]> {
    let text = text.trim();
    let digits = text.strip_prefix('#').unwrap_or(text);
    let nibbles: Vec<u8> = digits.chars().map(|c| c.to_digit(16).and_then(|d| u8::try_from(d).ok())).collect::<Option<_>>()?;
    match *nibbles.as_slice() {
        [r, g, b] => Some([r, g, b].map(|d| d * 17)),
        [r1, r2, g1, g2, b1, b2] => Some([r1 * 16 + r2, g1 * 16 + g2, b1 * 16 + b2]),
        _ => None,
    }
}

/// `#rrggbb` in lower case.
#[derive(Clone, Copy)]
struct Hex;

impl Codec for Hex {
    type Value = [u8; 3];

    fn format(&self, [r, g, b]: &[u8; 3]) -> String {
        format!("#{r:02x}{g:02x}{b:02x}")
    }

    fn parse(&self, text: &str, _start: &[u8; 3]) -> Result<[u8; 3], NotAValue> {
        parse_hex(text).ok_or(NotAValue)
    }
}

/// The shared colour-entry widget.
pub(crate) struct ColorEntry<'a> {
    pub(crate) color: Color,
    pub(crate) mode: EntryMode,
    pub(crate) options: EntryOptions,
    /// What an edit colours, told apart from anything else the host may show here next: an edit in progress ends without
    /// applying when this changes.
    pub(crate) target: egui::Id,
    /// Every slider drag and step moves the sliders together, without Shift.
    pub(crate) tandem: bool,
    pub(crate) lang: &'a str,
}

impl ColorEntry<'_> {
    pub(crate) fn show(self, ui: &mut Ui) -> EntryOutput {
        let Self { color, mode, options, target, lang, .. } = self;
        let salt = options.id_salt;
        let mode_changed = if options.modes.is_empty() { None } else { mode_select(ui, lang, salt, options.modes, mode) };
        let mut out = EntryOutput { mode_changed, ..Default::default() };
        let values = self.shown_values(ui);
        let mut entered = self.sliders(ui, values, &mut out);
        if options.hex && mode == EntryMode::Rgb {
            let shown = values.map(|v| v.round() as u8);
            let row = Field::new("HEX".to_owned()).id_salt(("color-entry-hex-row", salt)).show(ui, |ui, _| {
                let given = Bind::given([shown[0], shown[1], shown[2]]);
                TextField::with_codec("HEX".to_owned(), given, Hex).id_salt(("color-entry-hex", salt, target)).show(ui)
            });
            if let Some(hex) = row.inner {
                if hex.rejected {
                    out.status = Some(tr(lang, "Enter a hex colour such as #3a7f5c").to_owned());
                }
                if let Some([r, g, b]) = hex.events.committed().copied() {
                    entered = Some((true, [r, g, b, 0].map(f64::from)));
                }
            }
        }
        let shown = entered.map_or(color, |(_, v)| mode.color(v));
        if let Some((done, v)) = entered {
            out.edit = Some(if done { EntryEdit::Commit(shown) } else { EntryEdit::Preview(shown) });
            if done {
                ui.data_mut(|d| d.insert_temp(kept_id(salt), (mode, v)));
            }
        }
        if options.gamut {
            self.alert(ui, &shown, &mut out);
        }
        if options.bar {
            let bar = color_bar(ui, lang, salt, target, mode);
            out.edit = bar.edit.or(out.edit);
            out.mode_changed = bar.mode_changed.or(out.mode_changed);
        }
        out
    }

    /// The channel values of the colour. The HSB and Lab values last entered here stand while they
    /// still give the colour shown, so a grey or a black keeps its hue.
    fn shown_values(&self, ui: &Ui) -> Values {
        let exact = matches!((self.mode, self.color), (EntryMode::Lab, Color::Lab { .. }));
        let kept: Option<(EntryMode, Values)> = ui.data(|d| d.get_temp(kept_id(self.options.id_salt)));
        kept.filter(|(mode, _)| *mode == self.mode && !exact && matches!(mode, EntryMode::Hsb | EntryMode::Lab))
            .map(|(_, v)| v)
            .filter(|v| rgb8(&self.mode.color(*v)) == rgb8(&self.color))
            .unwrap_or_else(|| self.mode.values(&self.color))
    }

    /// The channel rows: what they entered this pass, and whether it is final.
    fn sliders(&self, ui: &mut Ui, values: Values, out: &mut EntryOutput) -> Option<(bool, Values)> {
        let Self { mode, options: EntryOptions { id_salt: salt, default_stop, .. }, target, lang, .. } = *self;
        let on = (target, self.color);
        let drag_id = egui::Id::unique(("color-entry-drag", salt));
        // Shift counts with the pointer on the slider only: Shift with an arrow key is a larger step.
        let (shift, pressed) = ui.input(|i| (i.modifiers.shift, i.pointer.primary_down() || i.pointer.primary_released()));
        let together = mode.tandem() && (self.tandem || shift && pressed);
        let mut drag = ui.data(|d| d.get_temp::<Drag>(drag_id)).map(|d| d.held(mode, on, together));
        let mut entered = None;
        let mut eventful = false;
        for (k, ch) in mode.channels().iter().enumerate() {
            let begun = Drag { mode, began: on, ended: false, channel: k, moved: values, anchor: None }.held(mode, on, together);
            // The slider dragged keeps the value its drag began with; the others follow the drag.
            let running = drag.filter(|d| !d.ended);
            let live = running.map_or(values, |d| d.moved);
            let given = if running.is_some_and(|d| d.channel == k) { values[k] } else { live[k] };
            let (label, name) = (ch.label.to_owned(), tr(lang, ch.name));
            let shown = Row::new().id_salt(("color-entry-channel", salt, k)).show(ui, |ui, _| {
                Text::new(label.clone()).show(ui);
                let n = 24;
                let stops = (0..=n).map(|i| mode.track_color(k, ch.min + (ch.max - ch.min) * f64::from(i) / f64::from(n), live)).collect();
                let slider = Slider::new(Bind::given(given.round()), ch.min..=ch.max)
                    .step(1.0)
                    .thumb(SliderThumb::Triangle)
                    .track_face(TrackFace::new(ChannelRamp::new(stops)))
                    // Shift moves the sliders together instead of coarsening the drag.
                    .pointer_modifiers(DragModifiers::new(Some(DragModifier::Alt), None))
                    .label(format!("{name} {}", tr(lang, mode.name())))
                    .id_salt(("color-entry-slider", salt, k));
                let slider = if ch.unit == PERCENT { slider.value_text(format!("{:.0} %", live[k])) } else { slider };
                let slid = slider.show(ui).events;
                // A field keeps the decimals it shows, so what was typed is what reads back.
                let decimals = mode.decimals();
                let places = 10f64.powi(i32::try_from(decimals).unwrap_or(0));
                let field = NumberField::new(label.clone(), Bind::given(Some((live[k] * places).round() / places)))
                    .id_salt(("color-entry-field", salt, k, target))
                    .range(ch.min..=ch.max)
                    .commit_decimals(decimals);
                let field = if decimals == 0 { field.fixed_decimals(0) } else { field.max_decimals(decimals) };
                let field = match ch.unit {
                    Some(unit) => field.unit_kind(unit),
                    None => field,
                };
                let field = if default_stop && k == 0 { field.default_stop() } else { field };
                (slid, field.show(ui))
            });
            let Some((slid, field)) = shown.inner else { continue };
            for event in slid {
                eventful = true;
                match event {
                    EditEvent::Begin { .. } => drag = Some(begun),
                    EditEvent::Update { value, .. } => {
                        let d = drag.get_or_insert(begun);
                        if !d.ended {
                            d.step(value);
                            entered = Some((false, d.moved));
                        }
                    }
                    EditEvent::Commit { after, .. } => {
                        let mut d = drag.take().unwrap_or(begun);
                        if !d.ended {
                            d.step(after);
                            entered = Some((true, d.moved));
                        }
                    }
                    // One step on the colour shown: a key, the wheel, or a press and release in one pass.
                    EditEvent::Set { after, .. } => {
                        let mut d = begun;
                        d.step(after);
                        entered = Some((true, d.moved));
                    }
                    EditEvent::Cancel { .. } => drag = None,
                    _ => {}
                }
            }
            if let Some(alert) = &field.out_of_range {
                let text = tr(lang, "{name} is {min} to {max}").replace("{name}", name);
                out.status = Some(text.replace("{min}", &alert.range.start().to_string()).replace("{max}", &alert.range.end().to_string()));
            }
            if let Some(v) = field.edit.events.committed().copied().flatten().filter(|v| v.is_finite()) {
                let mut next = values;
                next[k] = v;
                entered = Some((true, mode.within(next)));
            }
        }
        // A drag whose end never came (its slider went away) is over once the button is up.
        if !pressed && !eventful {
            drag = None;
        }
        // A drag held still, or one in which only Shift changed, still shows where it is.
        if let Some(d) = drag.filter(|d| !d.ended && entered.is_none()) {
            entered = Some((false, d.moved));
        }
        ui.data_mut(|d| match drag {
            Some(drag) => {
                d.insert_temp(drag_id, drag);
            }
            None => {
                d.remove::<Drag>(drag_id);
            }
        });
        entered
    }

    /// The out-of-gamut alert of `shown`: a warning and the closest printable colour, which a click
    /// takes and a drag carries to an object.
    fn alert(&self, ui: &mut Ui, shown: &Color, out: &mut EntryOutput) {
        let salt = self.options.id_salt;
        let alert = gamut_alert(shown);
        let on_id = egui::Id::unique(("color-entry-alert", salt));
        let was_on = ui.data(|d| d.get_temp::<bool>(on_id)).unwrap_or(false);
        // A drag in and out of the gamut says so once, at its end.
        if !matches!(out.edit, Some(EntryEdit::Preview(_))) {
            ui.data_mut(|d| d.insert_temp(on_id, alert.is_some()));
            if alert.is_some() && !was_on {
                out.announce = Some(tr(self.lang, "Colour is out of the printable gamut").to_owned());
            }
        }
        let Some(alert) = alert else { return };
        let tip = tr(self.lang, "Out of gamut for printing. Use closest printable colour").to_owned();
        if PrintableChip::new(tip.clone(), alert.nearest).tooltip(tip).id_salt(("color-entry-gamut", salt)).show(ui).clicked {
            out.edit = Some(EntryEdit::Printable(alert.nearest));
            out.mode_changed = Some(EntryMode::Cmyk);
        }
    }
}

fn kept_id(salt: &'static str) -> egui::Id {
    egui::Id::unique(("color-entry-kept", salt))
}

/// The mode combo: the mode picked this pass.
pub(crate) fn mode_select(ui: &mut Ui, lang: &str, salt: &'static str, modes: &[EntryMode], mode: EntryMode) -> Option<EntryMode> {
    mode_list(ui, lang, salt, &mode_entries(lang, modes), mode)
}

/// [`mode_select`] with a last entry `other` (a translation key) that picks no mode: `Some(None)`. Only the open list
/// offers it, so that stepping through the modes doesn't run it.
pub(crate) fn mode_select_or(
    ui: &mut Ui,
    lang: &str,
    salt: &'static str,
    modes: &[EntryMode],
    mode: EntryMode,
    other: &str,
) -> Option<Option<EntryMode>> {
    let mut entries: Vec<Entry<Option<EntryMode>>> = mode_entries(lang, modes).into_iter().map(|entry| entry.map(Some)).collect();
    entries.push(Entry::separator());
    entries.push(Entry::new(None, tr(lang, other).to_owned()).stepped(false));
    mode_list(ui, lang, salt, &entries, Some(mode))
}

fn mode_entries(lang: &str, modes: &[EntryMode]) -> Vec<Entry<EntryMode>> {
    modes
        .iter()
        .map(|m| {
            let entry = Entry::new(*m, tr(lang, m.name()).to_owned());
            match crate::panels::swatches::mode_icon(*m) {
                Some(icon) => entry.icon(icon),
                None => entry,
            }
        })
        .collect()
}

fn mode_list<T: Bindable>(ui: &mut Ui, lang: &str, salt: &'static str, entries: &[Entry<T>], shown: T) -> Option<T> {
    Select::new(tr(lang, "Color Mode").to_owned(), Bind::given(shown), entries)
        .id_salt(("color-entry-mode", salt))
        .sizing(Sizing::Content)
        .show(ui)
        .events
        .committed()
        .cloned()
}

/// The least height of the colour bar, a hue by lightness grid: tall enough to pick its tints at the
/// top and its shades at the bottom.
const BAR_HEIGHT: f32 = 36.0;

/// The colour bar, hue across and light to dark down. A click or drag picks for the fill or stroke in
/// front, with Alt for the other one; a Shift-click asks for the next mode and picks nothing. In CMYK
/// mode the bar shows and picks printable colours. A drag ends without picking when `target` ([`ColorEntry::target`]) changes.
pub(crate) fn color_bar(ui: &mut Ui, lang: &str, salt: &'static str, target: egui::Id, mode: EntryMode) -> EntryOutput {
    let shown = Row::new().id_salt(("color-entry-bar-row", salt)).fill_width().least_height(LeastHeight::Points(BAR_HEIGHT)).show(ui, |ui, _| {
        let ramp =
            ColorRamp::new(tr(lang, "Color spectrum").to_owned(), RampKind::Spectrum, Bind::given(RampPick::new(Srgba::rgb(0.0, 0.0, 0.0), false)))
                .boxes(false)
                .kind_name(tr(lang, mode.name()).to_owned())
                .tooltip(tr(lang, "Click to pick; Shift-click to change colour model; Alt-click to set the other box").to_owned())
                .id_salt(("color-entry-bar", salt, target))
                .sizing(Sizing::Fill);
        let ramp = if mode == EntryMode::Cmyk {
            let cms = cms::active();
            ramp.gamut_revision(cms::generation()).gamut(Gamut::new(move |c| printable(&cms, c)))
        } else {
            ramp
        };
        ramp.show(ui)
    });
    let Some(ramp) = shown.inner else { return EntryOutput::default() };
    if ramp.cycle {
        return EntryOutput { mode_changed: Some(mode.next()), ..Default::default() };
    }
    let pick = ramp.edit.events.committed();
    EntryOutput { edit: pick.map(|p| EntryEdit::BarClick { color: screen_color(mode, p.color), other: p.other }), ..Default::default() }
}

/// The closest colour to `shown` that prints, on screen.
fn printable(cms: &cms::Cms, shown: Srgba) -> Srgba {
    let [r, g, b] = cms.srgb_to_rgb([shown.r, shown.g, shown.b]);
    match cms.gamut(&Color::rgb(r, g, b)).nearest {
        Some(nearest) => {
            let [r, g, b] = cms.display_rgb(&nearest);
            Srgba::rgb(r, g, b).with_alpha(shown.a)
        }
        None => shown,
    }
}

/// The document's RGB numbers of a colour of the screen.
pub(crate) fn document_rgb(shown: Srgba) -> [f32; 3] {
    cms::active().srgb_to_rgb([shown.r, shown.g, shown.b].map(|v| v.clamp(0.0, 1.0))).map(|v| v.clamp(0.0, 1.0))
}

/// The document colour that shows as `picked`, a colour of the screen, in the steps the fields of `mode` show: inks in
/// CMYK mode, else the document's own RGB numbers.
pub(crate) fn screen_color(mode: EntryMode, picked: Srgba) -> Color {
    let cms = cms::active();
    let shown = [picked.r, picked.g, picked.b].map(|v| v.clamp(0.0, 1.0));
    if mode == EntryMode::Cmyk {
        let [c, m, y, k] = cms.srgb_to_cmyk(shown, cms.settings().intent).map(|v| (v * 100.0).round() / 100.0);
        Color::cmyk(c, m, y, k)
    } else {
        cms.color_shown_as(shown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whole channel values: the ends of each range, zero, and a few on both sides of it.
    fn samples(ch: &Channel) -> Vec<i64> {
        let (min, max) = (ch.min as i64, ch.max as i64);
        let mut v = vec![min, min / 6, 0, 1, max / 5, max];
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Every start and target of a tandem drag, in whole numbers, against the rule as proportions: `others : anchor =
    /// x : from` without a division, all at zero once the dragged channel crosses zero, equal shares of the ranges from a
    /// channel at zero.
    #[test]
    fn a_tandem_drag_keeps_the_proportions_of_its_start() {
        for mode in [EntryMode::Cmyk, EntryMode::Rgb, EntryMode::Lab] {
            let channels = mode.channels();
            let mut starts = vec![vec![]];
            for ch in channels {
                starts = starts.into_iter().flat_map(|s: Vec<i64>| samples(ch).into_iter().map(move |v| [s.clone(), vec![v]].concat())).collect();
            }
            for start in &starts {
                let mut anchor = [0.0; 4];
                anchor.iter_mut().zip(start).for_each(|(a, s)| *a = *s as f64);
                for (i, dragged) in channels.iter().enumerate() {
                    for x in samples(dragged) {
                        let got = tandem_values(mode, anchor, i, x as f64);
                        assert_eq!(got[i], x as f64);
                        for (j, ch) in channels.iter().enumerate().filter(|(j, _)| *j != i) {
                            let (from, other) = (start[i], start[j]);
                            // The exact answer as a fraction over a positive whole number.
                            let (top, bottom) = if from == 0 {
                                let (span_i, span_j) = ((dragged.max - dragged.min) as i64, (ch.max - ch.min) as i64);
                                (other * span_i + x * span_j, span_i)
                            } else if x * from <= 0 {
                                (0, 1)
                            } else {
                                (other * x.abs(), from.abs())
                            };
                            let held = top.clamp(ch.min as i64 * bottom, ch.max as i64 * bottom);
                            let off = (got[j] * bottom as f64 - held as f64).abs();
                            assert!(off < 1e-6 * bottom as f64, "{mode:?} {start:?}, {} to {x}: {} is {}", dragged.label, ch.label, got[j]);
                        }
                    }
                }
                assert_eq!(tandem_values(mode, anchor, 0, anchor[0]), anchor, "back at the start: the start");
            }
        }
    }

    /// Shift let go during a drag leaves the other channels where they are; pressed again, it keeps the proportions
    /// they have then.
    #[test]
    fn shift_counts_from_when_it_goes_down_and_until_it_is_let_go() {
        let (mode, on) = (EntryMode::Cmyk, (egui::Id::unique("a target"), Color::BLACK));
        let d = Drag { mode, began: on, ended: false, channel: 0, moved: [20.0, 40.0, 10.0, 0.0], anchor: None };
        let mut d = d.held(mode, on, true);
        d.step(40.0);
        let together = d.moved;
        assert!(together[1] > 40.0 && together[2] > 10.0);
        d = d.held(mode, on, false);
        d.step(10.0);
        assert_eq!(d.moved[1..], together[1..], "the slider moves alone");
        d = d.held(mode, on, true);
        d.step(5.0);
        assert_eq!(d.moved, [5.0, together[1] / 2.0, together[2] / 2.0, 0.0]);
        // Anything else under the pointer ends it, and it stays ended when the first target comes back.
        let others = [(mode, (egui::Id::unique("another"), Color::BLACK)), (mode, (on.0, Color::WHITE)), (EntryMode::Rgb, on)];
        for (mode, target) in others {
            assert!(d.held(mode, target, false).held(EntryMode::Cmyk, on, false).ended, "{mode:?} {target:?}");
        }
        assert!(!d.held(mode, on, false).ended);
    }

    #[test]
    fn a_hex_field_takes_three_or_six_digits_and_refuses_the_rest() {
        for typed in ["#aabbcc", "AABBCC", "#abc", " abc "] {
            assert_eq!(parse_hex(typed), Some([0xaa, 0xbb, 0xcc]), "{typed:?}");
        }
        for typed in ["", "#", "#12", "#12345678", "zzzzzz", "##abc", "+f+f+f", "ab\0", "\u{ff11}\u{ff12}\u{ff13}", "é1"] {
            assert_eq!(parse_hex(typed), None, "{typed:?}");
        }
    }

    /// Entering a mode's own values and reading them back gives them unchanged, so a commit moves one channel only.
    #[test]
    fn values_read_back_as_entered() {
        let _settings = designcraft_engine::colormgmt::lock_settings();
        for (mode, v) in [
            (EntryMode::Cmyk, [20.0, 40.0, 60.0, 10.0]),
            (EntryMode::Rgb, [58.0, 127.0, 92.0, 0.0]),
            (EntryMode::Hsb, [200.0, 80.0, 70.0, 0.0]),
            (EntryMode::Lab, [60.0, 40.0, -30.0, 0.0]),
            (EntryMode::Gray, [35.0, 0.0, 0.0, 0.0]),
        ] {
            let back = mode.values(&mode.color(v));
            assert!(back.iter().zip(v).all(|(a, b)| (a - b).abs() < 1e-3), "{mode:?}: {back:?}");
        }
    }
}
