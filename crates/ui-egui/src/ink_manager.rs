//! The Ink Manager: every ink of the document (`ink.list`), process inks first, with its plate output toggle, its
//! type, its number in the trapping sequence and its neutral density; the selected ink's alias, trapping and screen
//! settings ([`options`]); and the settings of the document's inks as a whole. Edits stay in the dialog's draft; OK runs
//! one `ink.options` with every change (one undo step), and OK with no change runs nothing. Cancel and Escape discard.
//!
//! The draft lives in `app.ui.dialog` like every other dialog's, so the control channel's `ui.dialog.confirm` and
//! `ui.dialog.cancel` work on it: `list` is the `ink.list` result the dialog opened with, `rows` one [`Edit`] per ink,
//! `allToProcess`, `disableAliases`, `useLabForSpots` and `selected` the draft of the rest.

mod options;

use designcraft_doc::inks::{InkType, TrapSlot, checked_angle, checked_frequency, move_in_trap_sequence, trap_sequence};
use egui::Ui;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::DesignApp;
use crate::dialogs::Dialog;

/// The dialog's id.
pub const ID: &str = "inkManager";

/// The neutral density range `ink.options` takes.
const DENSITY_RANGE: std::ops::RangeInclusive<f64> = 0.001..=10.0;

/// How wide, in characters, a density field is.
const DENSITY_CHARS: u16 = 7;

/// How many rows the table shows before it scrolls.
const ROWS_SHOWN: u16 = 8;
/// The least width the dialog opens at, where the window has the room: names stand beside "Prints on" another ink.
const WIDTH: f32 = 540.0;
/// The most of the table's width the Type column takes.
const TYPE_SHARE: f32 = 0.35;

/// One ink as `ink.list` lists it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Ink {
    name: String,
    /// `process`, `spot` or `other` (a placed graphic's ink without a swatch, or another name with a setting).
    kind: String,
    #[serde(default = "yes")]
    print: bool,
    /// The typed density, else the default.
    neutral_density: Option<f64>,
    default_neutral_density: Option<f64>,
    /// The ink it is aliased to, whether or not aliases are used.
    alias: Option<String>,
    to_process: bool,
    ink_type: InkType,
    default_ink_type: InkType,
    /// What the trapping sequence sorts it by once moved ([`TrapSlot`]).
    stored_sequence: Option<u32>,
    angle: f64,
    default_angle: f64,
    frequency: Option<f64>,
    /// A clear coating, which always prints on its own plate.
    varnish: bool,
    /// The inks of the same ink `ink.list` lists, at most a few of them.
    duplicates: Vec<Duplicate>,
    /// How many more inks of the same ink there are than `duplicates` lists.
    more_duplicates: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
struct Duplicate {
    name: String,
}

fn yes() -> bool {
    true
}

impl Ink {
    fn spot(&self) -> bool {
        self.kind == "spot"
    }

    /// The density the user typed for this ink, `None` where it uses the default.
    fn typed_density(&self) -> Option<f64> {
        match (self.neutral_density, self.default_neutral_density) {
            (Some(v), Some(d)) if same_density(v, d) => None,
            (v, _) => v,
        }
    }

    /// The angle the user typed for this ink, `None` where it uses the default.
    fn typed_angle(&self) -> Option<f64> {
        (!same_density(self.angle, self.default_angle)).then_some(self.angle)
    }

    /// The row's draft as the dialog opens.
    fn edit(&self) -> Edit {
        Edit {
            print: self.print,
            density: self.typed_density().map(density_text).unwrap_or_default(),
            to_process: self.to_process,
            alias: self.alias.clone(),
            ink_type: self.ink_type,
            trap_sequence: self.stored_sequence,
            sequence: String::new(),
            angle: self.typed_angle().map(number_text).unwrap_or_default(),
            frequency: self.frequency.map(number_text).unwrap_or_default(),
        }
    }
}

/// One row's draft.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Edit {
    print: bool,
    /// The density as typed; empty for the default.
    density: String,
    to_process: bool,
    /// The ink its Ink Alias names.
    #[serde(default)]
    alias: Option<String>,
    #[serde(default)]
    ink_type: InkType,
    /// What the trapping sequence sorts it by once moved.
    #[serde(default)]
    trap_sequence: Option<u32>,
    /// The sequence number being typed; empty once it has moved the ink.
    #[serde(default)]
    sequence: String,
    /// The screen angle and frequency as typed; empty for the default angle, and for the output device's screen.
    #[serde(default)]
    angle: String,
    #[serde(default)]
    frequency: String,
}

/// Where an ink prints, in the draft.
#[derive(Clone, Debug, PartialEq)]
enum Plate {
    Own,
    /// On the plate of this ink.
    On(String),
    Process,
}

/// A field of a row that takes typed text.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Typed {
    Sequence,
    Density,
    Angle,
    Frequency,
}

impl Typed {
    const ALL: [Self; 4] = [Self::Sequence, Self::Density, Self::Angle, Self::Frequency];

    /// The field's name for an ink, with `{ink}` in the ink's place.
    fn name(self) -> &'static str {
        match self {
            Self::Density => "Neutral Density: {ink}",
            Self::Sequence => "Trapping Sequence: {ink}",
            Self::Angle => "Angle: {ink}",
            Self::Frequency => "Frequency: {ink}",
        }
    }

    /// Whether the field takes `text`, with `plates` inks in the trapping sequence.
    fn takes(self, text: &str, plates: usize) -> bool {
        match self {
            Self::Density => parse_density(text).is_ok(),
            Self::Sequence => text.trim().is_empty() || sequence_number(text, plates).is_some(),
            Self::Angle => parse_number(text, checked_angle).is_ok(),
            Self::Frequency => parse_number(text, checked_frequency).is_ok(),
        }
    }
}

/// A number of a trapping sequence of `plates` inks.
fn sequence_number(text: &str, plates: usize) -> Option<u32> {
    text.trim().parse::<u32>().ok().filter(|n| (1..=plates).contains(&(*n as usize)))
}

/// Two densities are the same when they round to the same thousandth.
fn same_density(a: f64, b: f64) -> bool {
    (a * 1000.0).round() == (b * 1000.0).round()
}

/// `v` kept to three decimals, half away from zero.
fn round_density(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// A density as the dialog writes it: up to three decimals, at least two ("1.70", "0.905").
fn density_text(v: f64) -> String {
    let mut s = format!("{:.3}", round_density(v));
    if s.ends_with('0') {
        s.pop();
    }
    s
}

/// The density a field's text asks for: `Ok(None)` for an empty field (the default), `Err` for text that is no
/// number or a number outside 0.001 to 10 after rounding to three decimals.
fn parse_density(text: &str) -> Result<Option<f64>, ()> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let v: f64 = text.replace(',', ".").parse().map_err(|_| ())?;
    let v = round_density(v);
    if v.is_finite() && DENSITY_RANGE.contains(&v) { Ok(Some(v)) } else { Err(()) }
}

/// An angle or a frequency as the dialog writes it: up to three decimals.
fn number_text(v: f64) -> String {
    round_density(v).to_string()
}

/// The value an angle or frequency field's text asks for, as `check` keeps it: `Ok(None)` for an empty field.
fn parse_number(text: &str, check: fn(f64) -> Option<f32>) -> Result<Option<f64>, ()> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let v = text.replace(',', ".").parse().ok().and_then(check).ok_or(())?;
    Ok(Some(round_density(f64::from(v))))
}

/// The dialog's draft, read from and written back to the dialog's fields.
struct State {
    inks: Vec<Ink>,
    /// The switches as the dialog opened.
    before: Switches,
    edits: Vec<Edit>,
    now: Switches,
    selected: usize,
}

/// What the dialog sets for every ink at once.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Switches {
    all_to_process: bool,
    disable_aliases: bool,
    use_lab_for_spots: bool,
}

impl Switches {
    /// The switches among `fields`, each as `or` has it when it isn't there.
    fn read(fields: &Map<String, Value>, or: Switches) -> Switches {
        let flag = |key: &str, or: bool| fields.get(key).and_then(Value::as_bool).unwrap_or(or);
        Switches {
            all_to_process: flag("allToProcess", or.all_to_process),
            disable_aliases: flag("disableAliases", or.disable_aliases),
            use_lab_for_spots: flag("useLabForSpots", or.use_lab_for_spots),
        }
    }

    /// Each with its name in `ink.list`, `ink.options` and the draft.
    fn named(self) -> [(&'static str, bool); 3] {
        [("allToProcess", self.all_to_process), ("disableAliases", self.disable_aliases), ("useLabForSpots", self.use_lab_for_spots)]
    }
}

impl State {
    fn of(d: &Dialog) -> Option<State> {
        let list = d.fields.get("list")?;
        let inks: Vec<Ink> = serde_json::from_value(list.get("inks")?.clone()).ok()?;
        let edits: Vec<Edit> = serde_json::from_value(d.fields.get("rows")?.clone()).ok()?;
        if inks.is_empty() || edits.len() != inks.len() {
            return None;
        }
        let before = Switches::read(list.as_object()?, Switches::default());
        let now = Switches::read(&d.fields, before);
        let selected = d.fields.get("selected").and_then(Value::as_u64).map_or(0, |n| n as usize).min(inks.len() - 1);
        Some(State { inks, before, edits, now, selected })
    }

    fn store(&self, d: &mut Dialog) {
        d.fields.insert("rows".into(), serde_json::to_value(&self.edits).unwrap_or(Value::Null));
        for (key, on) in self.now.named() {
            d.fields.insert(key.into(), json!(on));
        }
        d.fields.insert("selected".into(), json!(self.selected));
    }

    /// Every field holds a usable entry.
    fn valid(&self) -> bool {
        self.faults().next().is_none()
    }

    /// The fields that hold an unusable entry, by row.
    fn faults(&self) -> impl Iterator<Item = (usize, Typed)> + '_ {
        (0..self.inks.len())
            .flat_map(move |at| Typed::ALL.into_iter().map(move |field| (at, field)))
            .filter(move |(at, field)| !self.usable(*at, *field))
    }

    /// Whether row `at`'s `field` holds a usable entry.
    fn usable(&self, at: usize, field: Typed) -> bool {
        let edit = &self.edits[at];
        let text = match field {
            // An ink without a plate has no number to refuse.
            Typed::Sequence if self.plate(at) != Plate::Own => return true,
            Typed::Sequence => &edit.sequence,
            Typed::Density => &edit.density,
            Typed::Angle => &edit.angle,
            Typed::Frequency => &edit.frequency,
        };
        // Counting the plates takes a pass over the inks, so only a number that needs it does.
        let plates = if field == Typed::Sequence && !text.trim().is_empty() { self.plates() } else { 0 };
        field.takes(text, plates)
    }

    /// What `field` takes, for an entry it doesn't.
    fn range_text(&self, lang: &str, field: Typed) -> String {
        let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
        match field {
            Typed::Density => tr("0.001 to 10"),
            Typed::Sequence => tr("1 to {n}").replace("{n}", &self.plates().to_string()),
            Typed::Angle => tr("a number of degrees"),
            Typed::Frequency => tr("10 to 400"),
        }
    }

    /// How many inks print on plates of their own.
    fn plates(&self) -> usize {
        (0..self.inks.len()).filter(|at| self.plate(*at) == Plate::Own).count()
    }

    fn row(&self, name: &str) -> Option<usize> {
        self.inks.iter().position(|i| i.name == name)
    }

    /// Where row `at` prints, as output resolves it: along its aliases, then by the conversion of the ink at their end.
    fn plate(&self, at: usize) -> Plate {
        self.plate_when(at, !self.now.disable_aliases)
    }

    fn plate_when(&self, at: usize, aliases: bool) -> Plate {
        let ink = &self.inks[at];
        // No setting moves or converts a placed graphic's ink, which goes in as it is, or a varnish.
        if !ink.spot() || ink.varnish {
            return Plate::Own;
        }
        if self.now.all_to_process {
            return Plate::Process;
        }
        let mut end = at;
        for _ in 0..self.inks.len() {
            match self.edits[end].alias.as_deref().filter(|_| aliases).and_then(|to| self.row(to)) {
                Some(next) => end = next,
                None => break,
            }
        }
        if self.inks[end].spot() && !self.inks[end].varnish && self.edits[end].to_process {
            Plate::Process
        } else if end == at {
            Plate::Own
        } else {
            Plate::On(self.inks[end].name.clone())
        }
    }

    /// The inks row `at` can print on: those with a plate of their own, which no alias back to `at` can have, and the
    /// one it names now.
    fn alias_targets(&self, at: usize) -> Vec<&str> {
        let now = self.edits[at].alias.as_deref();
        (0..self.inks.len())
            .filter(|i| *i != at && self.inks[*i].kind != "other")
            .filter(|i| self.plate_when(*i, true) == Plate::Own || now == Some(self.inks[*i].name.as_str()))
            .map(|i| self.inks[i].name.as_str())
            .collect()
    }

    /// Whether row `at` is a spot converted to process by its own setting.
    fn converted(&self, at: usize) -> bool {
        !self.inks[at].varnish && self.edits[at].to_process && (self.edits[at].alias.is_none() || self.now.disable_aliases)
    }

    /// Converts row `at` to process or back. An alias is followed before the conversion, so one that is in use goes.
    fn convert(&mut self, at: usize, on: bool) {
        let used = !self.now.disable_aliases;
        let edit = &mut self.edits[at];
        edit.to_process = on;
        if used {
            edit.alias = None;
        }
    }

    fn slots(&self) -> Vec<TrapSlot> {
        (0..self.inks.len()).map(|at| TrapSlot { own_plate: self.plate(at) == Plate::Own, stored: self.edits[at].trap_sequence }).collect()
    }

    /// Each row's number in the trapping sequence.
    fn sequence(&self) -> Vec<Option<u32>> {
        trap_sequence(&self.slots())
    }

    /// The usable number typed into row `at`'s sequence field.
    fn typed_sequence(&self, at: usize) -> Option<u32> {
        sequence_number(&self.edits[at].sequence, self.plates())
    }

    /// Moves row `at` to the number typed for it, when that is usable: how many other inks took another number.
    fn settle_sequence(&mut self, at: usize) -> usize {
        let Some(to) = self.typed_sequence(at) else { return 0 };
        let before = self.sequence();
        let mut slots = self.slots();
        if !move_in_trap_sequence(&mut slots, at, to) {
            return 0;
        }
        for (edit, slot) in self.edits.iter_mut().zip(slots) {
            edit.trap_sequence = slot.stored;
        }
        self.edits[at].sequence.clear();
        self.sequence().iter().zip(before).enumerate().filter(|(i, (now, before))| *i != at && **now != *before).count()
    }

    /// Writes row `at`'s angle and frequency as they will be kept, once their fields are left.
    fn settle_screen(&mut self, at: usize) {
        let default = self.inks[at].default_angle;
        let edit = &mut self.edits[at];
        if let Ok(v) = parse_number(&edit.angle, checked_angle) {
            edit.angle = v.filter(|v| !same_density(*v, default)).map(number_text).unwrap_or_default();
        }
        if let Ok(v) = parse_number(&edit.frequency, checked_frequency) {
            edit.frequency = v.map(number_text).unwrap_or_default();
        }
    }

    /// The other inks with the same screen as row `at`, by name.
    fn same_screen(&self, at: usize) -> Vec<&str> {
        let screen = |i: usize| {
            let frequency = parse_number(&self.edits[i].frequency, checked_frequency).ok()??;
            let angle = parse_number(&self.edits[i].angle, checked_angle).ok()?.unwrap_or(self.inks[i].default_angle);
            (self.plate(i) == Plate::Own).then_some((frequency, angle))
        };
        let Some(own) = screen(at) else { return Vec::new() };
        let same = |other: (f64, f64)| other.0 == own.0 && (other.1 - own.1).abs() < 0.001;
        (0..self.inks.len()).filter(|i| *i != at && screen(*i).is_some_and(same)).map(|i| self.inks[i].name.as_str()).collect()
    }

    /// The other spots of the same ink as row `at` that still print on plates of their own, beside its own.
    fn duplicates(&self, at: usize) -> Vec<&str> {
        if !self.edits[at].print || self.plate(at) != Plate::Own {
            return Vec::new();
        }
        let prints = |name: &str| self.row(name).is_some_and(|i| self.edits[i].print && self.plate(i) == Plate::Own);
        self.inks[at].duplicates.iter().map(|d| d.name.as_str()).filter(|n| prints(n)).collect()
    }

    /// The `ink.options` call OK makes: only what differs from how the dialog opened; `None` when nothing does.
    /// `Err` while a field holds an unusable entry.
    fn params(&self) -> Result<Option<Value>, ()> {
        if !self.valid() {
            return Err(());
        }
        let mut inks = Vec::new();
        for at in 0..self.inks.len() {
            let mut entry = self.entry(at)?;
            if !entry.is_empty() {
                entry.insert("ink".into(), json!(self.inks[at].name));
                inks.push(Value::Object(entry));
            }
        }
        inks.extend(self.moves().into_iter().map(|(at, to)| json!({"ink": self.inks[at].name, "sequence": to})));
        let mut params = Map::new();
        if !inks.is_empty() {
            params.insert("inks".into(), Value::Array(inks));
        }
        for ((key, on), (_, before)) in self.now.named().into_iter().zip(self.before.named()) {
            if on != before {
                params.insert(key.into(), json!(on));
            }
        }
        Ok((!params.is_empty()).then_some(Value::Object(params)))
    }

    /// Row `at`'s changes, but for its place in the trapping sequence.
    fn entry(&self, at: usize) -> Result<Map<String, Value>, ()> {
        let (ink, edit) = (&self.inks[at], &self.edits[at]);
        let mut entry = Map::new();
        let mut set = |key: &str, v: Value| entry.insert(key.into(), v);
        let number = |v: Option<f64>| v.map_or(Value::Null, |v| json!(v));
        if edit.print != ink.print {
            set("print", json!(edit.print));
        }
        // A typed value equal to the default is the default.
        let density = parse_density(&edit.density)?.filter(|v| ink.default_neutral_density.is_none_or(|d| !same_density(*v, d)));
        if !same_value(density, ink.typed_density()) {
            set("neutralDensity", number(density));
        }
        if ink.spot() && edit.to_process != ink.to_process {
            set("toProcess", json!(edit.to_process));
        }
        if ink.spot() && edit.alias != ink.alias {
            set("alias", json!(edit.alias));
        }
        // An ink without a plate of its own takes no type.
        if edit.ink_type != ink.ink_type && self.plate(at) == Plate::Own {
            set("type", if edit.ink_type == ink.default_ink_type { Value::Null } else { json!(edit.ink_type.key()) });
        }
        let angle = parse_number(&edit.angle, checked_angle)?.filter(|v| !same_density(*v, ink.default_angle));
        if !same_value(angle, ink.typed_angle()) {
            set("angle", number(angle));
        }
        let frequency = parse_number(&edit.frequency, checked_frequency)?;
        if !same_value(frequency, ink.frequency) {
            set("frequency", number(frequency));
        }
        Ok(entry)
    }

    /// The moves, in order, that bring the trapping sequence from how the dialog opened, over the plates the other
    /// edits leave, to the draft's.
    fn moves(&self) -> Vec<(usize, u32)> {
        let mut wanted = State { inks: self.inks.clone(), edits: self.edits.clone(), ..*self };
        for at in 0..wanted.inks.len() {
            wanted.settle_sequence(at);
        }
        let mut order: Vec<(u32, usize)> = wanted.sequence().into_iter().enumerate().filter_map(|(at, n)| Some((n?, at))).collect();
        order.sort_unstable();
        let mut slots = self.slots();
        for (slot, ink) in slots.iter_mut().zip(&self.inks) {
            slot.stored = ink.stored_sequence;
        }
        let mut moves = Vec::new();
        for (to, at) in order {
            if trap_sequence(&slots)[at] != Some(to) && move_in_trap_sequence(&mut slots, at, to) {
                moves.push((at, to));
            }
        }
        moves
    }

    /// Where row `at` prints, in the draft: its type cell's text, its icon, and whether that text is a note (the spot
    /// prints as process or on another ink's plate, or has an alias that isn't used).
    fn type_cell(&self, lang: &str, at: usize) -> (String, &'static str, bool) {
        let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
        let ink = &self.inks[at];
        match self.plate(at) {
            Plate::Process => (tr("Process"), "ink-process", true),
            Plate::On(to) => (tr("Prints on {target}").replace("{target}", &crate::rtl::isolate(&to)), "ink-alias", true),
            Plate::Own if ink.kind == "process" => (tr("Process"), "ink-process", false),
            Plate::Own if ink.varnish => (tr("Varnish"), "ink-spot", false),
            Plate::Own if ink.spot() && self.edits[at].alias.is_some() => (tr("Alias not used"), "ink-spot", true),
            Plate::Own if ink.spot() => (tr("Spot"), "ink-spot", false),
            Plate::Own => (tr("Placed"), "ink-spot", false),
        }
    }

    /// Why row `at` can't be converted, `None` when it can.
    fn fixed_type(&self, at: usize) -> Option<&'static str> {
        match self.inks[at].kind.as_str() {
            "process" => Some("Process inks cannot be converted"),
            "spot" if self.inks[at].varnish => Some("Varnish prints on its own plate"),
            "spot" if self.now.all_to_process => Some("All Spots to Process converts this ink"),
            "spot" => None,
            _ => Some("This ink has no swatch to convert"),
        }
    }
}

/// The same setting: none in both, or values equal to the thousandth.
fn same_value(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => same_density(a, b),
        (a, b) => a.is_none() && b.is_none(),
    }
}

/// Open the Ink Manager on the active document's inks.
pub(crate) fn open(app: &mut DesignApp) -> Result<Value, String> {
    let Some(document) = app.session.active().map(|st| (st.uid, st.identity_epoch)) else { return Err("no document open".into()) };
    // A previewing dialog's preview comes off first, so the list is the document's own.
    crate::dialogs::end_open_dialog_preview(app);
    let list = app.run("ink.list", json!({}))?;
    let inks: Vec<Ink> = serde_json::from_value(list.get("inks").cloned().unwrap_or(Value::Null)).map_err(|e| format!("ink.list: {e}"))?;
    let rows: Vec<Edit> = inks.iter().map(Ink::edit).collect();
    let mut d = Dialog::new(ID, json!({"list": list, "rows": rows, "selected": 0}));
    d.document = Some(document);
    // Export PDF opens it over itself, and shows again when it closes.
    d.under = app.ui.dialog.take_if(|open| open.id == crate::dialogs::pdf_export::ID).map(Box::new);
    crate::dialogs::replace_dialog(app, d);
    Ok(Value::Null)
}

/// OK, then the dialog the Ink Manager was opened from, if one was. That one stays closed when the edits belong to another
/// document.
pub(crate) fn confirm(app: &mut DesignApp, d: &Dialog) -> Result<Value, String> {
    let result = apply(app, d);
    if result.is_ok() && app.ui.dialog.is_none() {
        app.ui.dialog = d.held.as_deref().cloned();
    }
    result
}

/// OK: one `ink.options` with every change, or nothing when nothing changed. An unusable entry, inks that changed
/// since the dialog opened, or a call the engine refuses keep the dialog open with its edits and say why. A draft of
/// another document, or of one reverted since, or one that can't be read, closes with the reason on the status line.
fn apply(app: &mut DesignApp, d: &Dialog) -> Result<Value, String> {
    let lang = app.ui.language.clone();
    let tr = |s: &str| crate::i18n::tr(&lang, s).to_owned();
    if app.session.active().map(|st| (st.uid, st.identity_epoch)) != d.document {
        return dropped(app, tr("The Ink Manager closed: the active document changed after it opened."));
    }
    let Some(state) = State::of(d) else { return dropped(app, tr("The Ink Manager closed: its edits could not be read.")) };
    let params = match state.params() {
        Ok(params) => params,
        Err(()) => {
            let Some((at, field)) = state.faults().next() else { return dropped(app, tr("The Ink Manager closed: its edits could not be read.")) };
            let name = tr(field.name()).replace("{ink}", &state.inks[at].name);
            return keep_open(app, d, format!("{name} {}", state.range_text(&lang, field)));
        }
    };
    let Some(params) = params else { return Ok(Value::Null) };
    // `ink.options` names inks, and the draft holds differences from the inks as the dialog listed them: after any
    // change to the listed inks (a rename, a new swatch, a spot deleted and made again under its name, or new color
    // settings giving spots other default densities) a name could denote another ink, or the draft could undo the
    // change. An ink listed the same in every field takes it.
    let now = match app.run("ink.list", json!({})) {
        Ok(now) => now,
        Err(e) => return keep_open(app, d, e),
    };
    if d.fields.get("list") != Some(&now) {
        return keep_open(app, d, tr("The document's inks or the color settings changed after the Ink Manager opened. Cancel, then open it again."));
    }
    match app.run("ink.options", params) {
        Ok(v) => Ok(v),
        Err(e) => keep_open(app, d, e),
    }
}

fn keep_open(app: &mut DesignApp, d: &Dialog, why: String) -> Result<Value, String> {
    app.status(why.clone());
    app.ui.dialog = Some(d.clone());
    Err(why)
}

/// The draft no longer belongs to the active document: the dialog closes, and the status line says why.
fn dropped(app: &mut DesignApp, why: String) -> Result<Value, String> {
    app.status(why.clone());
    Err(why)
}

/// Draw the open Ink Manager, then confirm or cancel it as its buttons and keys ask. `enabled` is the enabled state
/// of the app's Ui the dialog belongs to: a disabled app takes no accept, cancel or edit through its dialog.
pub(crate) fn show(app: &mut DesignApp, ctx: &egui::Context, enabled: bool) {
    let Some(mut draft) = app.ui.dialog.clone().filter(|d| d.id == ID) else { return };
    // The area only gives the dialog a parent: the framework mounts its own modal layer.
    let shown =
        egui::Area::new(egui::Id::unique("ink_manager_host")).order(egui::Order::Foreground).show(ctx, |ui| dialog(app, ui, &mut draft, enabled));
    app.ui.dialog = Some(draft);
    let (out, entered) = shown.inner;
    if !enabled {
        return;
    }
    // Enter on a row is OK, so it does nothing while OK waits for a usable entry.
    let entered = entered && app.ui.dialog.as_ref().and_then(State::of).is_some_and(|state| state.valid());
    if out.picked == Some(0) || entered {
        let _ = crate::dialogs::confirm(app);
    } else if out.closed.is_some() {
        let held = app.ui.dialog.as_mut().and_then(|d| d.held.take());
        crate::dialogs::cancel(app);
        app.ui.dialog = held.map(|held| *held);
    }
}

/// Shows the dialog over the draft: what its buttons and keys did, and whether Enter was pressed on a row of the table.
fn dialog(app: &DesignApp, ui: &mut Ui, draft: &mut Dialog, enabled: bool) -> (craft_ui_panels::dialog::DialogOutput, bool) {
    use craft_ui_panels::dialog::Dialog as FrameworkDialog;
    use craft_ui_panels::sections::{DialogRole, FooterButton};
    use craft_ui_widgets::contract::{Bind, Props as _, ShowContainer as _};
    use craft_ui_widgets::runtime::focus::Initial;
    use craft_ui_widgets::runtime::overlay::Backdrop;

    use crate::dialogs::framework;

    let lang = app.ui.language.clone();
    let tr = |s: &str| crate::i18n::tr(&lang, s).trim().to_owned();
    // OK waits for every field to hold a usable entry.
    let valid = State::of(draft).is_some_and(|s| s.valid());
    let mut opened = true;
    let width = WIDTH.min(framework::main_window_rect(ui.ctx()).width() * framework::DIALOG_WIDTH_SHARE);
    let dialog = FrameworkDialog::new(tr("Ink Manager"))
        .id_salt("ink_manager")
        // The table comes first: focus opens on its first row.
        .initial_focus(Initial::First)
        .opened(Bind::bound(&mut opened))
        .enabled(enabled)
        .backdrop(Backdrop::None)
        .closable(false)
        .outer_gesture(false)
        .overlay(|overlay| overlay.min_width(craft_behavior::overlay::MinWidth::Points(width)))
        // With OK disabled, the framework's Enter would close the dialog and drop the edits.
        .close_on_enter(enabled && valid)
        .buttons([
            FooterButton::new(tr("OK"), DialogRole::Accept).enabled(enabled && valid).stays_open(true),
            FooterButton::new(tr("Cancel"), DialogRole::Cancel).enabled(enabled),
        ]);
    // The body can run more than once in a pass, and only one run sees the key.
    let mut entered = false;
    let out = framework::in_own_window(dialog, framework::own_windows(app), true).show(ui, |ui, _| entered |= form(&lang, ui, draft)).output;
    (out, entered)
}

/// The dialog's body over the draft, in focus order: the ink table, the selected ink's settings, then those of the
/// document's inks as a whole. Returns whether Enter was pressed on a row of the table.
fn form(lang: &str, ui: &mut Ui, d: &mut Dialog) -> bool {
    use craft_theme::variant::Tone;
    use craft_ui_widgets::contract::{Gap, Politeness, Props as _, Show as _, ShowContainer as _, announce};
    use craft_ui_widgets::display::Text;
    use craft_ui_widgets::layout_components::Stack;

    let Some(mut state) = State::of(d) else { return false };
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let mut entered = false;
    // A number typed for an ink that is no longer selected has no field left to leave.
    let mut renumbered = 0;
    for at in (0..state.inks.len()).filter(|at| *at != state.selected).collect::<Vec<_>>() {
        renumbered = renumbered.max(state.settle_sequence(at));
    }
    Stack::new().id_salt("ink_manager_form").fill_width().gap(Gap::Section).show(ui, |ui, _| {
        options::note(ui, &tr("These settings change output. Colors in the document are not changed."));
        entered |= table(lang, ui, &mut state);
        // Each unusable entry says so under the table too, not only in its field's tooltip.
        for (at, field) in state.faults().collect::<Vec<_>>() {
            let name = tr(field.name()).replace("{ink}", &crate::rtl::isolate(&state.inks[at].name));
            Text::new(format!("{name}: {}", state.range_text(lang, field))).tone(Tone::Bad).show(ui);
        }
        renumbered = renumbered.max(options::group(lang, ui, &mut state));
        options::switches(lang, ui, &mut state);
    });
    // The numbers that changed are in other rows, away from the focus.
    match renumbered {
        0 => {}
        1 => announce(ui.ctx(), tr("Sequence changed for 1 other ink"), Politeness::Polite),
        n => announce(ui.ctx(), tr("Sequence changed for {n} other inks").replace("{n}", &n.to_string()), Politeness::Polite),
    }
    state.store(d);
    entered
}

/// The table's columns.
mod columns {
    use craft_behavior::ColumnKey;

    pub(super) const PRINT: ColumnKey = ColumnKey::new("print");
    pub(super) const TYPE: ColumnKey = ColumnKey::new("type");
    pub(super) const NAME: ColumnKey = ColumnKey::new("name");
    pub(super) const SEQUENCE: ColumnKey = ColumnKey::new("sequence");
    pub(super) const DENSITY: ColumnKey = ColumnKey::new("density");
}

/// The rows as the table's source: named by their inks, the print toggle from the draft.
struct Rows {
    names: Vec<String>,
    prints: Vec<bool>,
}

impl craft_behavior::DisplayOrder<usize> for Rows {
    fn len(&self) -> usize {
        self.names.len()
    }
    fn key(&self, at: usize) -> usize {
        at
    }
    fn index_of(&self, key: &usize) -> Option<usize> {
        (*key < self.names.len()).then_some(*key)
    }
    fn text(&self, at: usize) -> Option<std::borrow::Cow<'_, str>> {
        self.names.get(at).map(|name| std::borrow::Cow::Borrowed(name.as_str()))
    }
}

impl craft_behavior::ItemSource<usize> for Rows {
    fn toggled(&self, at: usize, column: &craft_behavior::ColumnKey) -> bool {
        *column == columns::PRINT && self.prints.get(at).copied().unwrap_or(false)
    }
}

/// The ink table: one row per ink, its print toggle, type button, name, sequence number and density field. The rows
/// are one Tab stop: Up and Down move between them, Space flips the selected row's print toggle, Right moves from the row
/// into its type button (Space there converts the ink) and then its density field. Tab goes on from there to the column
/// headers, the table's second stop, and then to the settings under the table. Returns whether Enter was pressed on a
/// row; a double click on one does nothing.
fn table(lang: &str, ui: &mut Ui, state: &mut State) -> bool {
    use columns::{DENSITY, NAME, PRINT, SEQUENCE, TYPE};
    use craft_behavior::{ColumnWidth, IconId, Selection, SelectionChange};
    use craft_theme::variant::Tone;
    use craft_ui_widgets::contract::{
        Bind, CollectionEvent, ColumnKind, ColumnSpec, Props as _, SelectMode, ShowCollection as _, Sizing, SpaceAction, ToggleColumn, Validity,
    };
    use craft_ui_widgets::list::{ListRow, ToggleCell, ToggleState};
    use craft_ui_widgets::primitives::IconSpec;
    use craft_ui_widgets::runtime::env::Message;
    use craft_ui_widgets::table::Table;
    use craft_ui_widgets::text::TextField;
    use std::cell::RefCell;

    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let columns = vec![
        // As wide as its header, which is wider than the check box a toggle column has room for.
        ColumnSpec::new(PRINT, tr("Print"), ColumnWidth::Content).kind(ColumnKind::Toggle(ToggleColumn::sweepable())),
        // As wide as its widest button, but "Prints on" a long ink name leaves the names room.
        ColumnSpec::new(TYPE, tr("Type"), ColumnWidth::Content).at_most(TYPE_SHARE),
        ColumnSpec::new(NAME, tr("Name"), ColumnWidth::fill(1.0)),
        ColumnSpec::new(SEQUENCE, tr("Sequence"), ColumnWidth::Content),
        ColumnSpec::new(DENSITY, tr("Neutral Density"), ColumnWidth::Content),
    ];
    let rows = Rows { names: state.inks.iter().map(|i| i.name.clone()).collect(), prints: state.edits.iter().map(|e| e.print).collect() };
    let numbers = state.sequence();
    let message = tr("0.001 to 10");
    let print_name = tr("Print plate: {row}");
    let density_name = tr("Neutral Density: {ink}");
    let same_as = tr("Same ink as {names}");
    let same_as_more = tr("Same ink as {names} and {n} more");
    let typed: RefCell<Vec<(usize, String)>> = RefCell::new(Vec::new());
    let clicked: RefCell<Vec<usize>> = RefCell::new(Vec::new());
    let draft: &State = state;
    let (inks, edits) = (&draft.inks, &draft.edits);
    let out = Table::<usize>::new(tr("Inks"), columns)
        .id_salt("ink_manager_inks")
        .select(SelectMode::Single)
        // The toggle cells are no focus stops, so Space on the row is their keyboard path. As a key of the column it
        // would also be taken from the row's type button.
        .space(SpaceAction::ToggleCell)
        .min_rows(1)
        .max_rows(ROWS_SHOWN)
        .sizing(Sizing::FillWidth)
        .selection(Bind::given(Selection::single(draft.selected)))
        .show_items(ui, &rows, &mut |key, icx| {
            let at = *key;
            let (ink, edit) = (&inks[at], &edits[at]);
            let (type_button, note) = options::type_button(lang, draft, at);
            // The default shows as the empty field's placeholder; an ink with none shows a dash.
            let placeholder = ink.default_neutral_density.map_or_else(|| "—".to_owned(), density_text);
            let check = |message: &String, text: &String| {
                if parse_density(text).is_ok() { Validity::Ok } else { Validity::Error(Message::new(message.clone())) }
            };
            let field =
                TextField::new(density_name.replace("{ink}", &ink.name), Bind::given(edit.density.clone()).check_with(message.clone(), check))
                    .placeholder(placeholder)
                    .width_chars(DENSITY_CHARS)
                    // Enter commits the field; outside a field it means OK.
                    .submits()
                    .id_salt(("ink_manager_density", at));
            let (typed, clicked) = (&typed, &clicked);
            let before = edit.density.clone();
            let mut row = ListRow::new(ink.name.clone())
                .cells(icx.cells())
                .toggle(ToggleCell::check(PRINT, ToggleState::of(edit.print), print_name.clone()))
                // The label and its note stand in the first column with no text cell, and a field doesn't count as one:
                // the empty text keeps them out of the type button's column, in the name's.
                .cell(TYPE, "")
                .cell_field(TYPE, type_button, move |out| {
                    if out.clicked() {
                        clicked.borrow_mut().push(at);
                    }
                })
                .cell(SEQUENCE, numbers[at].map_or_else(|| "—".to_owned(), |n| n.to_string()))
                // The draft follows the text as it is typed, not only once committed, so OK's state and OK itself
                // read the text the field shows.
                .cell_field(DENSITY, field, move |out| {
                    let mut text = before.clone();
                    for event in &out.events {
                        event.apply(&mut text);
                    }
                    if text != before {
                        typed.borrow_mut().push((at, text));
                    }
                });
            if numbers[at].is_none() {
                row = row.cell_muted(SEQUENCE);
            }
            // A spot that prints on its own plate beside another of the same ink; the text says it, not only the tone.
            let same = draft.duplicates(at);
            if !note && !same.is_empty() {
                let names: Vec<String> = same.iter().map(|name| crate::rtl::isolate(name)).collect();
                let detail = if ink.more_duplicates > 0 {
                    same_as_more.replace("{n}", &ink.more_duplicates.to_string()).replace("{names}", &names.join(", "))
                } else {
                    same_as.replace("{names}", &names.join(", "))
                };
                row = row.icon(IconSpec::svg(IconId::new("warning"))).detail(detail).detail_tone(Tone::Warn);
            }
            row
        });
    for (at, text) in typed.into_inner() {
        if let Some(edit) = state.edits.get_mut(at) {
            edit.density = text;
        }
    }
    for at in clicked.into_inner() {
        state.selected = at;
        if state.fixed_type(at).is_none() {
            state.convert(at, !state.converted(at));
        }
    }
    let mut entered = false;
    for event in out.events {
        match event {
            // A double click activates a row too, with its click count.
            CollectionEvent::Activate(_) if out.activation_clicks == 0 => entered = true,
            CollectionEvent::Selection { change: SelectionChange::Set(keys), .. } => {
                if let Some(at) = keys.last().copied().filter(|at| *at < state.inks.len()) {
                    state.selected = at;
                }
            }
            CollectionEvent::Toggle(edit) => {
                if let Some(cell) = edit.landed().filter(|cell| cell.column == PRINT)
                    && let Some(row) = state.edits.get_mut(cell.key)
                {
                    row.print = cell.on;
                }
            }
            _ => {}
        }
    }
    entered
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ink(name: &str, kind: &str, density: Option<f64>, default: Option<f64>) -> Ink {
        Ink {
            name: name.into(),
            kind: kind.into(),
            print: true,
            neutral_density: density.or(default),
            default_neutral_density: default,
            ..Ink::default()
        }
    }

    /// OK sends only what the user changed: nothing for an untouched dialog, one entry naming the changed ink and
    /// field, nothing for a density typed back to its default, and no call while an entry is unusable.
    #[test]
    fn ok_sends_only_the_changes() {
        let inks = vec![ink("Cyan", "process", None, Some(0.61)), ink("Gold", "spot", Some(0.9), Some(0.3)), ink("Navy", "spot", None, Some(1.2))];
        let edits: Vec<Edit> = inks.iter().map(Ink::edit).collect();
        let mut state = State { inks, before: Switches::default(), edits, now: Switches::default(), selected: 0 };
        assert_eq!(state.params(), Ok(None), "an untouched dialog sends nothing");

        state.edits[0].density = density_text(0.61);
        state.edits[1].print = false;
        let params = state.params().unwrap().expect("a changed print flag is sent");
        let entries = params["inks"].as_array().unwrap();
        assert_eq!(entries.len(), 1, "only the changed ink is sent: {params}");
        assert_eq!(entries[0]["ink"], "Gold");
        assert!(entries[0].get("print").is_some() && entries[0].get("neutralDensity").is_none(), "only the changed field: {params}");
        assert!(params.get("allToProcess").is_none());

        state.edits[1].print = true;
        state.edits[1].density.clear();
        let params = state.params().unwrap().expect("clearing a typed density is sent");
        assert!(params["inks"][0]["neutralDensity"].is_null(), "a cleared field returns the ink to its default: {params}");

        for bad in ["0", "0.0004", "11", "1e9", "-1", "text"] {
            state.edits[2].density = bad.into();
            assert!(state.params().is_err() && !state.valid(), "`{bad}` is refused");
        }
        state.edits[2].density.clear();
        for (field, bad) in [("sequence", ["0", "4", "2.5", "x"]), ("angle", ["x", "1e30", "NaN", "--1"]), ("frequency", ["9", "400.5", "-3", "x"])] {
            for bad in bad {
                let edit = &mut state.edits[2];
                *match field {
                    "sequence" => &mut edit.sequence,
                    "angle" => &mut edit.angle,
                    _ => &mut edit.frequency,
                } = bad.into();
                assert!(state.params().is_err(), "{field} `{bad}` is refused");
            }
            let edit = &mut state.edits[2];
            (edit.sequence, edit.angle, edit.frequency) = Default::default();
        }
    }

    /// What the dialog shows for its edits is what the document has after OK: every ink's plate, alias, conversion, type,
    /// place in the trapping sequence and screen, over a run of random edits to a document with four spots, a varnish and a
    /// placed ink.
    #[test]
    fn ok_leaves_what_the_dialog_showed() {
        struct Rng(u64);
        impl Rng {
            /// A number below `n`.
            fn below(&mut self, n: usize) -> usize {
                self.0 ^= self.0 << 13;
                self.0 ^= self.0 >> 7;
                self.0 ^= self.0 << 17;
                (self.0 % n as u64) as usize
            }
        }
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        let mut app = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({})).unwrap();
        for name in ["Gold", "Navy", "Teal", "Silver"] {
            app.run("swatch.create", json!({"name": name, "spot": true, "color": {"c": 0, "m": 20, "y": 80, "k": 10}})).unwrap();
        }
        app.run("swatch.create", json!({"name": "Gloss", "spot": true, "color": {"c": 0, "m": 0, "y": 0, "k": 10}})).unwrap();
        app.run("ink.options", json!({"inks": [{"ink": "Foil", "print": false}, {"ink": "Gloss", "varnish": true}]})).unwrap();
        for round in 0..200 {
            open(&mut app).unwrap();
            let mut d = app.ui.dialog.clone().unwrap();
            let mut state = State::of(&d).unwrap();
            for _ in 0..1 + rng.below(8) {
                let at = rng.below(state.inks.len());
                match rng.below(7) {
                    0 | 1 if state.fixed_type(at).is_none() => state.convert(at, !state.converted(at)),
                    2 if state.inks[at].spot() && !state.inks[at].varnish => {
                        let targets: Vec<String> = state.alias_targets(at).into_iter().map(str::to_owned).collect();
                        state.edits[at].alias = targets.get(rng.below(targets.len() + 1)).cloned();
                    }
                    3 | 4 if state.plate(at) == Plate::Own => {
                        state.edits[at].sequence = (1 + rng.below(state.plates())).to_string();
                        state.settle_sequence(at);
                    }
                    5 if state.plate(at) == Plate::Own => state.edits[at].ink_type = InkType::ALL[rng.below(4)],
                    5 => state.edits[at].angle = (rng.below(4) * 45).to_string(),
                    6 => match rng.below(3) {
                        0 => state.now.all_to_process = !state.now.all_to_process,
                        1 => state.now.disable_aliases = !state.now.disable_aliases,
                        _ => state.now.use_lab_for_spots = !state.now.use_lab_for_spots,
                    },
                    _ => {}
                }
            }
            state.store(&mut d);
            let asked = state.params().unwrap();
            confirm(&mut app, &d).unwrap_or_else(|e| panic!("round {round}: {e}: {asked:?}"));
            app.ui.dialog = None;
            let list = app.run("ink.list", json!({})).unwrap();
            let after: Vec<Ink> = serde_json::from_value(list["inks"].clone()).unwrap();
            let numbers = state.sequence();
            for (at, ink) in after.iter().enumerate() {
                let (row, edit) = (&list["inks"][at], &state.edits[at]);
                let plate = match state.plate(at) {
                    Plate::Own => json!(ink.name),
                    Plate::On(to) => json!(to),
                    Plate::Process => Value::Null,
                };
                assert_eq!((&ink.name, &row["plate"]), (&state.inks[at].name, &plate), "round {round}: {asked:?}");
                assert_eq!(row["sequence"], json!(numbers[at]), "round {round}, {}: {asked:?}", ink.name);
                assert_eq!((&ink.alias, ink.to_process), (&edit.alias, edit.to_process), "round {round}, {}: {asked:?}", ink.name);
                if state.plate(at) == Plate::Own {
                    assert_eq!(ink.ink_type, edit.ink_type, "round {round}, {}: {asked:?}", ink.name);
                }
                let angle = parse_number(&edit.angle, checked_angle).unwrap().unwrap_or(ink.default_angle);
                assert!(same_density(ink.angle, angle), "round {round}, {}: {asked:?}", ink.name);
            }
            // Opened again with nothing changed, it has nothing to send.
            open(&mut app).unwrap();
            assert_eq!(State::of(app.ui.dialog.as_ref().unwrap()).unwrap().params(), Ok(None), "round {round}");
        }
    }

    /// The type column follows the alias chain as the plates do: an alias to a missing swatch is ignored, a chain
    /// stops at the last spot it reached, a spot named as a process ink takes its plate, and of two aliases making a
    /// loop the first holds. With every spot converted, or aliases off, none is followed. A varnish is named as one and
    /// stays on its plate throughout.
    #[test]
    fn the_type_column_names_the_plate_the_alias_chain_ends_on() {
        let mut app = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({})).unwrap();
        for name in ["Gold", "Navy", "Teal", "Cyan", "Alpha", "Beta", "Gloss"] {
            app.run("swatch.create", json!({"name": name, "spot": true, "color": {"c": 0, "m": 20, "y": 80, "k": 10}})).unwrap();
        }
        let aliases = [("Gold", "Bronze"), ("Navy", "Gold"), ("Teal", "Cyan"), ("Alpha", "Beta"), ("Beta", "Alpha")];
        app.session
            .edit(|d, _| {
                d.inks.aliases = aliases.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
                d.inks.set("Gloss", |ink| ink.varnish = true);
                Ok(())
            })
            .unwrap();
        open(&mut app).unwrap();
        let mut state = State::of(app.ui.dialog.as_ref().unwrap()).unwrap();
        let text = |state: &State, name: &str| {
            let (text, _, note) = state.type_cell("en", state.row(name).unwrap());
            (text, note)
        };
        let note_on = |state: &State, name: &str, target: &str| {
            let (text, note) = text(state, name);
            assert!(note && text.contains(target), "{name}: {text}");
        };
        assert!(!text(&state, "Gold").1 && !text(&state, "Beta").1, "{:?} {:?}", text(&state, "Gold"), text(&state, "Beta"));
        note_on(&state, "Navy", "Gold");
        note_on(&state, "Teal", "Cyan");
        note_on(&state, "Alpha", "Beta");
        let gloss = state.row("Gloss").unwrap();
        let varnish = |state: &State| {
            assert_eq!((text(state, "Gloss"), state.plate(gloss)), (("Varnish".to_owned(), false), Plate::Own));
            assert!(state.fixed_type(gloss).is_some_and(|why| why.contains("own plate")), "conversion and alias are off, with the reason");
        };
        varnish(&state);
        assert!(state.alias_targets(state.row("Gold").unwrap()).contains(&"Gloss"), "another spot can print on its plate");

        state.now.disable_aliases = true;
        assert!(["Navy", "Teal", "Alpha"].iter().all(|name| state.plate(state.row(name).unwrap()) == Plate::Own));
        state.now = Switches { all_to_process: true, ..Switches::default() };
        varnish(&state);
        assert!(text(&state, "Gold").1, "{:?}", text(&state, "Gold"));
        for name in ["Navy", "Teal"] {
            assert_eq!(text(&state, name), text(&state, "Gold"), "{name} prints as its own process colour");
        }
    }

    /// OK applies the draft only to the inks it was made from: a spot deleted and made again under its name since
    /// the dialog opened keeps the dialog open and keeps its own settings.
    #[test]
    fn ok_refuses_a_draft_of_an_ink_made_again_since_it_opened() {
        let mut app = crate::DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({})).unwrap();
        app.run("swatch.create", json!({"name": "Gold", "spot": true, "color": {"c": 0, "m": 20, "y": 80, "k": 10}})).unwrap();
        open(&mut app).unwrap();
        let mut d = app.ui.dialog.clone().expect("the Ink Manager opened");
        let mut state = State::of(&d).unwrap();
        let gold = state.inks.iter().position(|i| i.name == "Gold").unwrap();
        state.edits[gold].print = false;
        state.store(&mut d);
        app.run("swatch.delete", json!({"name": "Gold"})).unwrap();
        app.run("swatch.create", json!({"name": "Gold", "spot": true, "color": {"c": 100, "m": 0, "y": 0, "k": 60}})).unwrap();
        assert!(confirm(&mut app, &d).is_err() && app.ui.dialog.as_ref().is_some_and(|d| d.id == ID));
        let list = app.run("ink.list", json!({})).unwrap();
        assert!(list["inks"].as_array().unwrap().iter().any(|i| i["name"] == "Gold" && i["print"] == true), "{list}");
    }

    /// Enter on a row is OK: it applies the edits and closes the dialog. It does nothing while an entry is unusable, and a
    /// double click on a row never closes the dialog.
    #[test]
    fn enter_on_a_row_is_ok_and_a_double_click_is_not() {
        use crate::dialogs::table_layout_kit as kit;
        use egui::{Event, Key, Modifiers, PointerButton};
        use egui_kittest::kittest::Queryable as _;

        let mut app = kit::app(1, false);
        kit::open(&mut app, "app.inkManager");
        let mut h = kit::harness(app);
        kit::steps(&mut h, 3);
        let at = h.query_all_by_label("Magenta").next().expect("Magenta's row").rect().center();
        kit::event(&mut h, Event::PointerMoved(at));
        // Each click's press and release share a frame, so the second press comes within the double-click time.
        for _ in 0..2 {
            for pressed in [true, false] {
                h.input_mut().events.push(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
            }
            kit::steps(&mut h, 1);
        }
        kit::steps(&mut h, 3);
        assert_eq!(kit::draft(&h).id, ID, "a double click keeps the dialog open");
        assert_eq!(kit::draft(&h).fields["selected"], 1, "the clicks landed on the row");

        let set_density = |h: &mut egui_kittest::Harness<'_, DesignApp>, text: &str| {
            h.state_mut().ui.dialog.as_mut().expect("the dialog is open").fields["rows"][0]["density"] = json!(text);
            kit::steps(h, 2);
        };
        set_density(&mut h, "99");
        kit::key(&mut h, Key::Enter, Modifiers::NONE);
        assert_eq!(kit::draft(&h).fields["rows"][0]["density"], "99", "Enter waits for a usable entry, as OK does");
        assert!(kit::journal(&h, "ink.options").is_empty());

        set_density(&mut h, "0.7");
        kit::key(&mut h, Key::Enter, Modifiers::NONE);
        assert!(h.state().ui.dialog.is_none(), "Enter on a row closes the dialog");
        assert_eq!(kit::journal(&h, "ink.options").len(), 1, "with its edits applied");
    }

    /// Each ink's name is painted in the Name column, clear of its type button, and so is the note on a spot of the same
    /// ink as another. The types and the headers beside them are painted whole, "Prints on" a short ink name too.
    #[test]
    fn each_name_and_its_note_are_painted_in_the_name_column() {
        use crate::dialogs::table_layout_kit as kit;
        use egui::accesskit::Role;
        use egui_kittest::kittest::{NodeT as _, Queryable as _};

        /// Each text in view, where it is and whether it is painted whole.
        fn texts(shape: &egui::Shape, clip: egui::Rect, out: &mut Vec<(String, egui::Rect, bool)>) {
            match shape {
                egui::Shape::Text(t) if t.visual_bounding_rect().intersects(clip) => {
                    let at = t.visual_bounding_rect();
                    out.push((
                        t.galley.job.text.clone(),
                        at,
                        !t.galley.elided && clip.x_range().contains(at.left()) && clip.x_range().contains(at.right()),
                    ));
                }
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| texts(shape, clip, out)),
                _ => {}
            }
        }

        let mut app = kit::app(1, false);
        for name in ["Gold", "Gold Copy"] {
            app.run("swatch.create", json!({"name": name, "spot": true, "color": {"c": 0, "m": 20, "y": 80, "k": 10}})).unwrap();
        }
        kit::open(&mut app, "app.inkManager");
        let mut h = kit::harness(app);
        kit::steps(&mut h, 3);
        let column = h.get_by(|node| node.role() == Role::ColumnHeader && node.label().as_deref() == Some("Name")).rect().expand(0.5);
        let mut painted = Vec::new();
        h.output().shapes.iter().for_each(|s| texts(&s.shape, s.clip_rect, &mut painted));
        let in_column: Vec<_> =
            painted.iter().filter(|(_, at, _)| column.x_range().contains(at.left()) && column.x_range().contains(at.right())).collect();
        for name in ["Cyan", "Black", "Gold", "Gold Copy"] {
            let (_, at, _) =
                in_column.iter().find(|(text, ..)| text == name).unwrap_or_else(|| panic!("{name} is painted in {column:?}: {painted:?}"));
            let lead = format!("Ink type: {}, ", crate::rtl::isolate(name));
            let button = h.query_all_by_label_contains(&lead).find(|node| node.accesskit_node().role() == Role::Button).expect("the type button");
            assert!(button.rect().right() <= at.left(), "{name} is clear of its type button: {:?} {at:?}", button.rect());
        }
        let notes = in_column.iter().filter(|(text, ..)| text.starts_with("Same ink as ")).count();
        assert_eq!(notes, 2, "both spots of the same ink have their note under the name: {painted:?}");

        // The texts before the Name column that are painted whole.
        let whole = |painted: &[(String, egui::Rect, bool)], column: egui::Rect, name: &str| {
            painted.iter().filter(|(text, at, whole)| *whole && text == name && at.right() <= column.left() + 0.5).count()
        };
        assert_eq!((whole(&painted, column, "Process"), whole(&painted, column, "Spot")), (4, 2), "every type is whole: {painted:?}");
        assert_eq!((whole(&painted, column, "Print"), whole(&painted, column, "Type")), (1, 1), "the headers are whole: {painted:?}");

        let rows = &mut h.state_mut().ui.dialog.as_mut().expect("the dialog is open").fields["rows"];
        rows[4]["toProcess"] = json!(true);
        rows[5]["alias"] = json!("Magenta");
        kit::steps(&mut h, 3);
        let column = h.get_by(|node| node.role() == Role::ColumnHeader && node.label().as_deref() == Some("Name")).rect();
        let mut painted = Vec::new();
        h.output().shapes.iter().for_each(|s| texts(&s.shape, s.clip_rect, &mut painted));
        let target = format!("Prints on {}", crate::rtl::isolate("Magenta"));
        for (text, count) in [("Process", 5), (target.as_str(), 1)] {
            assert_eq!(whole(&painted, column, text), count, "{text} is whole: {painted:?}");
        }
    }

    /// The keyboard reaches a row's print toggle, type button and density field: Space on the row flips its print, Right
    /// moves from the row into its type button and density field, Space on the type button of an aliased spot converts it
    /// and drops the alias, which output would follow first, and Tab from the field goes past the column headers to the
    /// settings under the table, so the table traps nothing.
    #[test]
    fn keyboard_reaches_a_rows_toggle_type_and_density() {
        use egui::{Event, Key, Modifiers};
        use egui_kittest::Harness;
        use egui_kittest::kittest::{NodeT as _, Queryable};

        struct Fixture {
            app: DesignApp,
            draft: Dialog,
        }
        fn steps(h: &mut Harness<'_, Fixture>, count: usize) {
            for _ in 0..count {
                let mut raw = std::mem::take(h.input_mut());
                let ctx = h.ctx.clone();
                h.state_mut().app.raw_input_hook(&ctx, &mut raw);
                *h.input_mut() = raw;
                h.step();
            }
        }
        fn key(h: &mut Harness<'_, Fixture>, key: Key) {
            for pressed in [true, false] {
                h.input_mut().events.push(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE });
                steps(h, 1);
            }
            steps(h, 2);
        }
        fn focused(h: &Harness<'_, Fixture>, name: impl Fn(&str) -> bool) -> bool {
            h.query_by(|node| node.is_focused() && node.label().is_some_and(|label| name(&label))).is_some()
        }

        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({})).unwrap();
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx, "en");
        app.install_framework(&ctx);
        app.raw_input_hook(&ctx, &mut egui::RawInput::default());
        let gold = Ink { alias: Some("Cyan".into()), ..ink("Gold", "spot", None, Some(0.3)) };
        let inks = [ink("Cyan", "process", None, Some(0.61)), gold];
        let rows: Vec<Edit> = inks.iter().map(Ink::edit).collect();
        let list = json!({"inks": [
            {"name": "Cyan", "kind": "process", "neutralDensity": 0.61, "defaultNeutralDensity": 0.61},
            {"name": "Gold", "kind": "spot", "neutralDensity": 0.3, "defaultNeutralDensity": 0.3, "alias": "Cyan"},
        ]});
        let draft = Dialog::new(ID, json!({"list": list, "rows": rows, "allToProcess": false, "selected": 0}));
        let mut h = Harness::builder().with_context(ctx).with_size(egui::vec2(560.0, 1000.0)).build_ui_state(
            |ui, fx: &mut Fixture| {
                let lang = fx.app.ui.language.clone();
                form(&lang, ui, &mut fx.draft);
            },
            Fixture { app, draft },
        );
        steps(&mut h, 3);

        for tabs in 0.. {
            if focused(&h, |name| name == "Cyan") {
                break;
            }
            assert!(tabs < 12, "Tab reaches the first row");
            key(&mut h, Key::Tab);
        }
        let print = |h: &Harness<'_, Fixture>| State::of(&h.state().draft).expect("the draft reads").edits[0].print;
        let before = print(&h);
        key(&mut h, Key::Space);
        assert_ne!(print(&h), before, "Space on the row flips its print");
        assert!(focused(&h, |name| name == "Cyan"), "the row keeps focus after the flip");
        let right_to = |h: &mut Harness<'_, Fixture>, start: &str| {
            for _ in 0..3 {
                if focused(h, |name| name.starts_with(start)) {
                    return;
                }
                key(h, Key::ArrowRight);
            }
            assert!(focused(h, |name| name.starts_with(start)), "Right moves from the row to `{start}`");
        };
        key(&mut h, Key::ArrowDown);
        right_to(&mut h, "Ink type: ");
        key(&mut h, Key::Space);
        let gold = State::of(&h.state().draft).expect("the draft reads").edits[1].clone();
        assert!(gold.to_process && gold.alias.is_none() && gold.print, "Space converts the ink and leaves its print alone: {gold:?}");
        right_to(&mut h, "Neutral Density: Gold");
        // The column headers are a stop of their own after the rows.
        let mut passed = Vec::new();
        while !focused(&h, |name| name.starts_with("Ink Alias: ")) {
            assert!(passed.len() < 2, "Tab leaves the table from the field for the ink's settings under it, not for {passed:?}");
            key(&mut h, Key::Tab);
            let focus = h.query_all_by(|node| node.is_focused()).map(|node| node.accesskit_node());
            passed.push(focus.map(|node| (node.role(), node.label())).collect::<Vec<_>>());
        }
    }
}
