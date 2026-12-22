//! The Ink Manager under its table: the selected ink's settings, and the switches for every ink.

use craft_theme::variant::{Tone, Variant};
use craft_ui_panels::sections::GroupBox;
use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::choice::Checkbox;
use craft_ui_widgets::contract::{Bind, Entry, Props as _, Show as _, ShowContainer as _, Sizing, TooltipSpec, Validity};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::form::{Field, Help};
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::primitives::IconSpec;
use craft_ui_widgets::runtime::env::Message;
use craft_ui_widgets::style::TypeRole;
use craft_ui_widgets::text::TextField;
use designcraft_doc::inks::InkType;
use egui::Ui;

use super::{Plate, State, Typed, density_text, number_text, parse_density};

/// What density to type, under its field.
const DENSITY_GUIDANCE: [&str; 4] = [
    "Density only changes trapping. It never changes how the ink looks.",
    "Metallic or opaque inks: set a value well above the default so they do not spread.",
    "Pastel inks: set a value below the default so darker neighbours spread into them.",
    "Other inks that look very different from their CMYK equivalent, such as turquoise or neon orange: compare printed swatches and adjust.",
];

/// A quiet line of explanation.
pub(super) fn note(ui: &mut Ui, text: &str) {
    Text::new(text.to_owned()).role(TypeRole::Caption).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
}

/// Row `at`'s type as a button that converts the ink to process and back, and whether its text is a note.
pub(super) fn type_button(lang: &str, state: &State, at: usize) -> (Button<'static>, bool) {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let (text, icon, noted) = state.type_cell(lang, at);
    let name = tr("Ink type: {ink}, {type}").replace("{ink}", &crate::rtl::isolate(&state.inks[at].name)).replace("{type}", &text);
    let button = Button::new(name.clone())
        .painted(text)
        .icon(IconSpec::svg(crate::icons::id(icon)))
        .id_salt(("ink_manager_type", at))
        .variant(Variant::GHOST)
        .selected(state.converted(at));
    let button = match state.fixed_type(at) {
        Some(why) => {
            let why = tr(why);
            button.enabled(false).description(why.clone()).tooltip(TooltipSpec::new(name).disabled_text(why))
        }
        None => button.tooltip(tr("Click to convert the ink to process, or back to a spot")),
    };
    (button, noted)
}

/// Why the selected ink's trapping settings can't be set: it has no plate of its own.
fn no_plate(lang: &str, state: &State, at: usize) -> Option<String> {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    match state.plate(at) {
        Plate::Own => None,
        Plate::On(to) => Some(tr("Prints on {target}").replace("{target}", &crate::rtl::isolate(&to))),
        Plate::Process => Some(tr("Prints as process")),
    }
}

/// The selected ink's settings. Returns how many other inks a typed sequence number moved.
pub(super) fn group(lang: &str, ui: &mut Ui, state: &mut State) -> usize {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let mut renumbered = 0;
    GroupBox::new(tr("Ink Options"), None).id_salt("ink_manager_options").show(ui, |ui, _| {
        alias(lang, ui, state);
        ink_type(lang, ui, state);
        renumbered = renumbered.max(sequence(lang, ui, state));
        note(
            ui,
            &if designcraft_engine::trapping::AVAILABLE {
                tr("Saved with the document and written to IDML. Used when separations print with Trapping on.")
            } else {
                tr("Saved with the document and written to IDML. The web version doesn't print, so it makes no traps.")
            },
        );
        density(lang, ui, state);
        screen(lang, ui, state);
    });
    renumbered
}

/// A picker over `entries` (value and caption) named `name` for the ink, beside its `label`: the value picked.
fn menu(
    ui: &mut Ui,
    (label, name): (String, String),
    salt: &str,
    now: String,
    entries: &[(String, String)],
    help: Option<String>,
    on: bool,
) -> Option<String> {
    let entries: Vec<Entry<String>> = entries.iter().map(|(value, caption)| Entry::new(value.clone(), caption.clone())).collect();
    let mut picked = None;
    let mut field = Field::new(label).id_salt((salt.to_owned(), "row"));
    if let Some(help) = &help {
        field = field.help(Help::Text(help.clone().into()));
    }
    field.show(ui, |ui, _| {
        let mut select = Select::new(name.clone(), Bind::given(now.clone()), &entries).keeps_name(true).id_salt(salt.to_owned()).enabled(on);
        if let Some(help) = &help {
            select = select.description(help.clone());
        }
        picked = select.show(ui).events.committed().filter(|v| **v != now).cloned().or(picked.take());
    });
    picked
}

fn named(lang: &str, name: &str, ink: &str) -> String {
    crate::i18n::tr(lang, name).replace("{ink}", ink)
}

/// Ink Alias, with the shortcut to it for a spot that prints the same ink as another.
fn alias(lang: &str, ui: &mut Ui, state: &mut State) {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let at = state.selected;
    let ink = &state.inks[at];
    let on = ink.spot() && state.fixed_type(at).is_none();
    let targets: Vec<String> = if ink.spot() { state.alias_targets(at).into_iter().map(str::to_owned).collect() } else { Vec::new() };
    // An ink can't have an empty name, so it stands for None.
    let mut entries = vec![(String::new(), tr("None"))];
    entries.extend(targets.iter().map(|name| (name.clone(), name.clone())));
    let help = if !ink.spot() {
        Some(tr("Only spot inks can print on another ink's plate."))
    } else if let Some(why) = state.fixed_type(at) {
        Some(tr(why))
    } else if state.now.disable_aliases && state.edits[at].alias.is_some() {
        Some(tr("Alias not used"))
    } else {
        None
    };
    let names = (tr("Ink Alias:"), named(lang, "Ink Alias: {ink}", &ink.name));
    let duplicate = state.duplicates(at).into_iter().find(|name| on && targets.iter().any(|t| t == name)).map(str::to_owned);
    let now = state.edits[at].alias.clone().unwrap_or_default();
    if let Some(to) = menu(ui, names, &format!("ink_manager_alias_{at}"), now, &entries, help, on) {
        state.edits[at].alias = (!to.is_empty()).then_some(to);
    }
    if let Some(to) = duplicate {
        let button = Button::new(tr("Alias to {name}").replace("{name}", &crate::rtl::isolate(&to))).id_salt("ink_manager_alias_duplicate");
        if button.show(ui).clicked() {
            state.edits[at].alias = Some(to);
        }
    }
}

fn ink_type(lang: &str, ui: &mut Ui, state: &mut State) {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let at = state.selected;
    let entries = InkType::ALL.map(|t| (t.key().to_owned(), tr(t.label())));
    let names = (tr("Type:"), named(lang, "Type: {ink}", &state.inks[at].name));
    let why = no_plate(lang, state, at);
    let on = why.is_none();
    let now = state.edits[at].ink_type.key().to_owned();
    if let Some(picked) = menu(ui, names, &format!("ink_manager_ink_type_{at}"), now, &entries, why, on).and_then(|key| InkType::from_key(&key)) {
        state.edits[at].ink_type = picked;
    }
}

/// How a typed field of the selected ink looks: its texts and what stands in for an empty one.
struct Look {
    label: String,
    placeholder: String,
    chars: u16,
    unit: Option<String>,
    help: Option<Help>,
    description: String,
}

/// The selected row's `field` over `text`: what the text became, and whether the entry was finished (Enter, or the
/// field left).
fn typed(lang: &str, ui: &mut Ui, state: &State, field: Typed, text: String, look: Look, on: bool) -> (Option<String>, bool) {
    let at = state.selected;
    // The check takes plain values only: the field by its place in `Typed::ALL`, the count, and what a refusal says.
    let inputs = (field as usize, state.plates(), state.range_text(lang, field));
    let mut out = (None, false);
    let mut row = Field::new(look.label.clone()).id_salt(("ink_manager_field", field as u8, at));
    if let Some(help) = look.help {
        row = row.help(help);
    }
    row.show(ui, |ui, _| {
        Row::new().id_salt(("ink_manager_field_row", field as u8)).show(ui, |ui, _| {
            let value = Bind::given(text.clone()).check_with(inputs.clone(), |(field, plates, refused), text: &String| {
                let takes = Typed::ALL.get(*field).is_none_or(|field| field.takes(text, *plates));
                if takes { Validity::Ok } else { Validity::Error(Message::new(refused.clone())) }
            });
            let shown = TextField::new(named(lang, field.name(), &state.inks[at].name), value)
                .keeps_name(true)
                .placeholder(look.placeholder.clone())
                .width_chars(look.chars)
                .description(look.description.clone())
                .enabled(on)
                // Enter commits the field; outside a field it means OK.
                .submits()
                .id_salt(("ink_manager_typed", field as u8, at))
                .show(ui);
            let mut now = text.clone();
            for event in &shown.events {
                event.apply(&mut now);
            }
            if now != text {
                out.0 = Some(now);
            }
            out.1 |= shown.events.committed().is_some();
            if let Some(unit) = &look.unit {
                Text::new(unit.clone()).show(ui);
            }
        });
    });
    out
}

/// The ink's number in the trapping sequence. Returns how many other inks a typed one moved.
fn sequence(lang: &str, ui: &mut Ui, state: &mut State) -> usize {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let at = state.selected;
    let why = no_plate(lang, state, at);
    let number = state.sequence()[at].map(|n| n.to_string()).unwrap_or_default();
    let pending = &state.edits[at].sequence;
    let text = if pending.is_empty() { number.clone() } else { pending.clone() };
    let advice = tr("Opaque inks with a lower number spread under opaque inks with a higher number. Change only on your print provider's advice.");
    let look = Look {
        label: tr("Trapping Sequence:"),
        placeholder: "—".into(),
        chars: 6,
        unit: None,
        help: Some(Help::Text(why.clone().unwrap_or_else(|| advice.clone()).into())),
        description: why.clone().unwrap_or(advice),
    };
    let (typed, finished) = typed(lang, ui, state, Typed::Sequence, text, look, why.is_none());
    if let Some(text) = typed {
        state.edits[at].sequence = if text.trim() == number { String::new() } else { text };
    }
    if finished { state.settle_sequence(at) } else { 0 }
}

fn density(lang: &str, ui: &mut Ui, state: &mut State) {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let at = state.selected;
    let (ink, edit) = (&state.inks[at], &state.edits[at]);
    let default = ink.default_neutral_density;
    let now = parse_density(&edit.density).ok().flatten().or(default);
    let low = default.filter(|d| edit.ink_type.is_opaque() && state.plate(at) == Plate::Own && now.is_some_and(|v| v <= *d));
    let hint = low.map(|d| tr("This ink is opaque; a density above {default} is usual").replace("{default}", &density_text(d)));
    let guidance = DENSITY_GUIDANCE.map(tr);
    let look = Look {
        label: tr("Neutral Density:"),
        placeholder: default.map_or_else(|| "—".to_owned(), density_text),
        chars: super::DENSITY_CHARS,
        unit: None,
        help: hint.clone().map(|hint| Help::Status(Tone::Warn, hint.into())),
        description: hint.into_iter().chain(guidance.clone()).collect::<Vec<_>>().join(" "),
    };
    let (text, _) = typed(lang, ui, state, Typed::Density, edit.density.clone(), look, true);
    if let Some(text) = text {
        state.edits[at].density = text;
    }
    for line in &guidance {
        note(ui, line);
    }
    let reset = Button::new(tr("Reset Density")).id_salt("ink_manager_reset").enabled(!state.edits[at].density.trim().is_empty()).show(ui);
    if reset.clicked() {
        state.edits[at].density.clear();
    }
}

fn screen(lang: &str, ui: &mut Ui, state: &mut State) {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let at = state.selected;
    let use_note = tr("Screen angle and frequency are used when printing separations.");
    let same = state.same_screen(at);
    let warning = (!same.is_empty()).then(|| {
        let names: Vec<String> = same.iter().map(|name| crate::rtl::isolate(name)).collect();
        tr("Same screen as {names}: may cause moire").replace("{names}", &names.join(", "))
    });
    let mut finished = false;
    let look = Look {
        label: tr("Angle:"),
        placeholder: number_text(state.inks[at].default_angle),
        chars: 8,
        unit: Some("°".into()),
        help: warning.clone().map(|warning| Help::Status(Tone::Warn, warning.into())),
        description: warning.into_iter().chain([use_note.clone()]).collect::<Vec<_>>().join(" "),
    };
    let (text, done) = typed(lang, ui, state, Typed::Angle, state.edits[at].angle.clone(), look, true);
    if let Some(text) = text {
        state.edits[at].angle = text;
    }
    finished |= done;
    let look = Look {
        label: tr("Frequency:"),
        placeholder: tr("Device screen"),
        chars: 14,
        unit: Some(tr("lpi")),
        help: None,
        description: use_note.clone(),
    };
    let (text, done) = typed(lang, ui, state, Typed::Frequency, state.edits[at].frequency.clone(), look, true);
    if let Some(text) = text {
        state.edits[at].frequency = text;
    }
    finished |= done;
    if finished {
        state.settle_screen(at);
    }
    note(ui, &use_note);
    let edit = &mut state.edits[at];
    let set = !edit.angle.trim().is_empty() || !edit.frequency.trim().is_empty();
    if Button::new(tr("Reset Screen")).id_salt("ink_manager_reset_screen").enabled(set).show(ui).clicked() {
        edit.angle.clear();
        edit.frequency.clear();
    }
}

/// Convert to Process for the selected ink, and the switches for every ink.
pub(super) fn switches(lang: &str, ui: &mut Ui, state: &mut State) {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    // `fixed`: why the box can't be changed.
    let check = |ui: &mut Ui, salt: &str, label: &str, on: bool, fixed: Option<&str>| {
        let mut check = Checkbox::new(Bind::given(on)).id_salt(salt.to_owned()).label(tr(label)).enabled(fixed.is_none());
        if let Some(why) = fixed {
            check = check.description(tr(why)).tooltip(TooltipSpec::new(tr(label)).disabled_text(tr(why)));
        }
        check.show(ui).events.committed().copied().filter(|next| *next != on)
    };
    let at = state.selected;
    Stack::new().id_salt("ink_manager_switches").fill_width().show(ui, |ui, _| {
        if let Some(on) = check(ui, "ink_manager_to_process", "Convert to Process", state.converted(at), state.fixed_type(at)) {
            state.convert(at, on);
        }
        if let Some(on) = check(ui, "ink_manager_all_to_process", "All Spots to Process", state.now.all_to_process, None) {
            state.now.all_to_process = on;
        }
        if state.now.all_to_process {
            note(ui, &tr("Aliases and per-ink conversions are kept but not used while this is on."));
        }
        if let Some(on) = check(ui, "ink_manager_aliases", "Use Ink Aliases", !state.now.disable_aliases, None) {
            state.now.disable_aliases = !on;
        }
        if let Some(on) = check(ui, "ink_manager_lab", "Use Standard Lab Values For Spots", state.now.use_lab_for_spots, None) {
            state.now.use_lab_for_spots = on;
        }
    });
}
