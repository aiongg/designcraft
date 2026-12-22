//! The swatch dialogs: New Color Swatch, New Tint Swatch, New Gradient Swatch and New Mixed Ink Swatch, which add
//! swatches until Done, and Swatch Options. They share one body, [`swatch_body`]: the name, then the fields of the
//! swatch's kind ([`extension_body`]).
//!
//! A new kind of swatch joins with an arm in `extension_body` for its fields, one in `options::swatch_kind_of` and
//! `options::options_params` for Swatch Options, and a [`NewKind`] for its New dialog.

use super::Dialog;
use super::color_forms::{flag, status, tr};
use super::framework::Form;
use super::gradient_form;
use super::mixed_inks;
use super::options::{Refusal, confirm_swatch_options};
use crate::DesignApp;
use crate::color_entry::{ColorEntry, EntryEdit, EntryMode, EntryOptions, EntryOutput, mode_select_or, srgba};
use crate::effects_dialog::form::edited;
use craft_ui_widgets::choice::Swatch;
use craft_ui_widgets::contract::{Bind, Entry, Politeness, Props as _, Show as _, ShowContainer as _, TooltipSpec, announce};
use craft_ui_widgets::display::Text;
use craft_ui_widgets::form::{Field, FieldGroup, SliderField, SliderFieldLayout};
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::runtime::env::UnitKind;
use craft_ui_widgets::runtime::focus::{FocusRequest, Initial};
use craft_ui_widgets::text::TextField;
use designcraft_color::swatch::{tint_name, value_name};
use designcraft_color::{Color, SwatchValue};
use designcraft_doc::Document;
use egui::Ui;
use serde_json::{Map, Value, json};

pub(crate) const NEW_ID: &str = "newColorSwatch";
pub(crate) const OPTIONS_ID: &str = "swatchOptions";

/// The draft field the Add button sets.
const ADD: &str = "add";
/// The draft field that Other Library… in the Color Mode list sets.
const LIBRARY: &str = "otherLibrary";
/// The draft field naming the field that takes the focus in the next pass.
const FOCUS: &str = "focusField";

/// New Color Swatch and the dialogs of the other kinds.
///
/// Like Swatch Options it opens on the first field the user can type in or, when only its type can change, on Color Type:
/// a disabled name that says why it is disabled can still hold the focus, so `Initial::Field` would open on it. The controls
/// to open on are default stops, and the first one that is enabled takes the focus; with none it is the accept button.
pub(crate) const NEW_SWATCH: Form = Form::new(new_swatch)
    .width(WIDTH)
    .actions(&[("Add", ADD)])
    .letters(&['a'])
    .accepts(accepts)
    .blocked(|app, d| super::framework::blocked_by(app, refusal(d)))
    .actions_need_acceptance()
    .initial_focus(Initial::Default);
/// Swatch Options: the swatch's name and what its kind lets the user change.
pub(crate) const SWATCH_OPTIONS: Form = Form::new(swatch_options)
    .width(WIDTH)
    .accepts(accepts)
    .blocked(|app, d| super::framework::blocked_by(app, refusal(d)))
    .initial_focus(Initial::Default);

const WIDTH: f32 = 460.0;

/// The colour modes of a swatch.
const MODES: [EntryMode; 4] = [EntryMode::Cmyk, EntryMode::Rgb, EntryMode::Lab, EntryMode::Gray];

/// What a body edits: a swatch to add, or one the document has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    New,
    Edit,
}

/// What a New dialog makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NewKind {
    Color,
    Tint,
    Gradient,
    Mixed,
}

impl NewKind {
    const ALL: [NewKind; 4] = [NewKind::Color, NewKind::Tint, NewKind::Gradient, NewKind::Mixed];

    /// The draft's `kind`, which [`extension_body`] picks the fields by.
    pub(crate) fn id(self) -> &'static str {
        match self {
            NewKind::Color => "color",
            NewKind::Tint => "tint",
            NewKind::Gradient => "gradient",
            NewKind::Mixed => mixed_inks::KIND,
        }
    }

    fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.id() == id)
    }

    fn title(self) -> &'static str {
        match self {
            NewKind::Color => "New Color Swatch",
            NewKind::Tint => "New Tint Swatch",
            NewKind::Gradient => "New Gradient Swatch",
            NewKind::Mixed => "New Mixed Ink Swatch",
        }
    }

    /// The fields the dialog opens with, over the parameters `p` of its command.
    fn draft(self, app: &mut DesignApp, doc: &Document, p: &Value) -> Result<Map<String, Value>, String> {
        match self {
            NewKind::Color => color_draft(app, doc, p),
            NewKind::Tint => tint_draft(app, doc, p),
            NewKind::Gradient => Ok(gradient_form::draft(app, doc, p)),
            NewKind::Mixed => mixed_inks::draft(app, doc, p),
        }
    }

    /// `swatch.create`'s parameters for the draft, without the name.
    fn create_params(self, app: &DesignApp, doc: &Document, d: &Dialog) -> Result<Value, Refusal> {
        match self {
            NewKind::Color => {
                let color = draft_color(d).ok_or_else(|| Refusal::new(tr(app, "Enter a color")))?;
                Ok(json!({"color": color, "spot": is_spot(d)}))
            }
            NewKind::Tint => {
                let base = d.s("base");
                if !bases(doc, "").iter().any(|(name, _)| *name == base) {
                    return Err(Refusal::at("base", not_a_color(app, &base)));
                }
                Ok(json!({"base": base, "tint": draft_tint(d)}))
            }
            NewKind::Gradient => Ok(json!({"gradient": gradient_form::params(app, d)?})),
            NewKind::Mixed => Ok(mixed_inks::create_params(d)),
        }
    }
}

/// The dialog's title, a translation key.
pub(super) fn title(d: &Dialog) -> &'static str {
    match NewKind::parse(&d.s("kind")) {
        Some(kind) if d.id == NEW_ID => kind.title(),
        Some(NewKind::Gradient) => "Gradient Options",
        _ => "Swatch Options",
    }
}

/// Whether Swatch Options only shows the swatch: its one button closes it.
pub(super) fn read_only(d: &Dialog) -> bool {
    d.s("kind") == "fixed"
}

/// The labels of the accept and cancel buttons, translation keys.
pub(super) fn footer_labels(d: &Dialog) -> Option<(&'static str, &'static str)> {
    match d.id.as_str() {
        NEW_ID => Some(("OK", "Done")),
        OPTIONS_ID if read_only(d) => Some(("Close", "Cancel")),
        OPTIONS_ID if !accepts(d) => Some(("OK", "Close")),
        _ => None,
    }
}

/// Whether the dialog knows what to do with the draft's kind of swatch.
fn accepts(d: &Dialog) -> bool {
    matches!(d.s("kind").as_str(), "color" | "tint" | "paper" | "gradient" | "fixed" | mixed_inks::KIND)
}

/// What the draft still needs before OK or Add can take it, a translation key.
fn refusal(d: &Dialog) -> Option<&'static str> {
    if d.s("kind") == mixed_inks::KIND { mixed_inks::refusal(d) } else { None }
}

/// Refuses a draft that OK and Add are off for: a control channel confirms without the buttons.
fn check_complete(app: &DesignApp, d: &Dialog) -> Result<(), Refusal> {
    refusal(d).map_or(Ok(()), |why| Err(Refusal::new(tr(app, why))))
}

// ---------- opening ----------

/// `app.newColorSwatchDialog {kind?, type?, base?, name?}`.
pub(crate) fn open_new(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let kind = match text_param(app, p, "kind")? {
        None => NewKind::Color,
        Some(id) => NewKind::parse(id).ok_or_else(|| tr(app, "unknown kind {name} (color, tint, gradient or mixed)").replace("{name}", id))?,
    };
    open_kind(app, kind, p)
}

/// `app.mixedInkDialog {group?, name?}`: with `group` the swatch joins that mixed ink group.
pub(crate) fn open_mixed_ink(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    open_kind(app, NewKind::Mixed, p)
}

fn open_kind(app: &mut DesignApp, kind: NewKind, p: &Value) -> Result<Value, String> {
    let (doc, _) = crate::panels::swatches::shown(app);
    let mut fields = kind.draft(app, &doc, p)?;
    fields.insert("kind".into(), json!(kind.id()));
    app.ui.dialog = Some(bound(app, NEW_ID, fields));
    Ok(Value::Null)
}

/// The text parameter `key`; one that isn't text is refused.
pub(super) fn text_param<'a>(app: &DesignApp, p: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_str().map(Some).ok_or_else(|| tr(app, "{name} must be text").replace("{name}", key)),
    }
}

fn not_a_color(app: &DesignApp, name: &str) -> String {
    tr(app, "{name} isn't a color swatch").replace("{name}", &format!("`{}`", crate::rtl::isolate(name)))
}

/// A dialog that acts on what the Swatches panel shows now: the active document, or with none open the default swatches.
pub(super) fn bound(app: &DesignApp, id: &str, fields: Map<String, Value>) -> Dialog {
    let mut d = Dialog::new(id, Value::Object(fields));
    d.document = active(app);
    d.fields.insert("forDefaults".into(), json!(d.document.is_none()));
    d
}

fn active(app: &DesignApp) -> Option<(u64, u64)> {
    app.session.active().map(|st| (st.uid, st.identity_epoch))
}

/// The swatch and tint of the fill or stroke in front.
fn front(app: &mut DesignApp) -> Option<(String, f32)> {
    let stroke_front = app.ui.stroke_front;
    let (fill, fill_tint, stroke, stroke_tint) = crate::panels::color_target_or_defaults(app)?;
    Some(if stroke_front { (stroke, stroke_tint) } else { (fill, fill_tint) })
}

fn color_draft(app: &mut DesignApp, doc: &Document, p: &Value) -> Result<Map<String, Value>, String> {
    let spot = match text_param(app, p, "type")? {
        None | Some("process") => false,
        Some("spot") => true,
        Some(t) => return Err(tr(app, "unknown type {name} (process or spot)").replace("{name}", t)),
    };
    let name = text_param(app, p, "name")?;
    let picked = crate::panels::swatches::picked(app).and_then(|name| doc.resolve_color(&name, 1.0));
    let shown = picked.or_else(|| front(app).and_then(|(name, _)| doc.resolve_color(&name, 1.0)));
    let color = shown.unwrap_or_else(|| Color::cmyk(0.0, 0.5, 1.0, 0.0));
    let mode = Some(crate::panels::swatches::panel_mode(app)).filter(|m| *m != EntryMode::Hsb && MODES.contains(m)).unwrap_or(EntryMode::Cmyk);
    let mut f = Map::new();
    f.insert("swatchName".into(), json!(name.unwrap_or_default()));
    f.insert("nameWithValue".into(), json!(!spot && name.is_none()));
    f.insert("colorType".into(), json!(if spot { "spot" } else { "process" }));
    set_color(&mut f, color, mode);
    Ok(f)
}

fn tint_draft(app: &mut DesignApp, doc: &Document, p: &Value) -> Result<Map<String, Value>, String> {
    let bases = bases(doc, "");
    let base = match text_param(app, p, "base")? {
        Some(name) if bases.iter().any(|(n, _)| n == name) => name.to_owned(),
        Some(name) => return Err(not_a_color(app, name)),
        None => {
            // The picked swatch, or for a tint the colour it is made from; else the first one of the user's own.
            let picked = crate::panels::swatches::picked(app).map(|name| match doc.swatch(&name).map(|w| &w.value) {
                Some(SwatchValue::Tint { base, .. }) => base.clone(),
                _ => name,
            });
            let own = |name: &String| doc.swatch(name).is_some_and(|w| !w.locked);
            let first = || bases.iter().map(|(name, _)| name).find(|name| own(name)).or(bases.first().map(|(name, _)| name)).cloned();
            picked.filter(|name| bases.iter().any(|(n, _)| n == name)).or_else(first).ok_or_else(|| tr(app, "No color swatch to make a tint of"))?
        }
    };
    let shown = front(app).map(|(_, tint)| f64::from(tint) * 100.0).filter(|t| (0.0..100.0).contains(t));
    let name = text_param(app, p, "name")?;
    let mut f = Map::new();
    f.insert("swatchName".into(), json!(name.unwrap_or_default()));
    f.insert("nameTyped".into(), json!(name.is_some()));
    f.insert("base".into(), json!(base));
    f.insert("tint".into(), json!(shown.unwrap_or(50.0).round()));
    Ok(f)
}

/// The swatches a tint can be made of, with their colours: the listed colour swatches but `own`.
fn bases(doc: &Document, own: &str) -> Vec<(String, Color)> {
    let listed = doc.swatches.iter().filter(|w| !w.hidden && w.name != own);
    listed
        .filter_map(|w| match w.value {
            SwatchValue::Color { color, .. } if w.is_base_color() => Some((w.name.clone(), color)),
            _ => None,
        })
        .collect()
}

/// Whether the panel lists a swatch a tint can be made of.
pub(crate) fn has_base(swatches: &[designcraft_color::Swatch]) -> bool {
    swatches.iter().any(|w| !w.hidden && w.is_base_color())
}

// ---------- the draft ----------

/// Makes the draft the colour `c` entered in `mode`. `entered` keeps the colour as it was given, so trying other modes
/// and coming back loses nothing.
pub(super) fn set_color(f: &mut Map<String, Value>, c: Color, mode: EntryMode) {
    f.insert("entered".into(), json!(c));
    f.insert("mode".into(), json!(mode.id()));
    f.insert("color".into(), json!(mode.convert(&c)));
}

fn color_field(d: &Dialog, key: &str) -> Option<Color> {
    d.fields.get(key).and_then(|v| serde_json::from_value(v.clone()).ok())
}

/// The colour OK stores.
pub(super) fn draft_color(d: &Dialog) -> Option<Color> {
    color_field(d, "color")
}

fn entry_mode(d: &Dialog) -> EntryMode {
    EntryMode::parse(&d.s("mode")).unwrap_or(EntryMode::Cmyk)
}

/// The draft's tint, 0 to 1.
pub(super) fn draft_tint(d: &Dialog) -> f64 {
    d.n("tint").filter(|t| t.is_finite()).map_or(1.0, |t| (t / 100.0).clamp(0.0, 1.0))
}

pub(super) fn is_spot(d: &Dialog) -> bool {
    d.s("colorType") == "spot"
}

/// Whether the name is the colour's values: a spot ink needs a name of its own.
pub(super) fn name_follows_color(d: &Dialog) -> bool {
    d.s("kind") == "color" && d.b("nameWithValue") && !is_spot(d)
}

/// Whether the name is made from the other fields.
fn name_derived(d: &Dialog, mode: Mode) -> bool {
    name_follows_color(d) || mode == Mode::New && d.s("kind") == "tint" && !d.b("nameTyped")
}

/// Writes the name that is made from the other fields.
fn derive_name(d: &mut Dialog, mode: Mode) {
    if !name_derived(d, mode) {
        return;
    }
    let name = if d.s("kind") == "tint" {
        Some(tint_name(&d.s("base"), draft_tint(d) as f32))
    } else {
        color_field(d, "preview").or_else(|| draft_color(d)).map(value_name)
    };
    if let Some(name) = name {
        d.fields.insert("swatchName".into(), json!(name));
    }
}

pub(super) fn say(d: &mut Dialog, text: String) {
    d.fields.insert("status".into(), json!(text));
    d.announce_status = true;
}

pub(super) fn refuse(d: &mut Dialog, refusal: Refusal) {
    say(d, refusal.text);
    if let Some(field) = refusal.field {
        d.fields.insert(FOCUS.into(), json!(field));
    }
}

// ---------- the body ----------

/// The body can run to measure it, when it takes nothing from the draft.
pub(super) fn measuring(ui: &Ui) -> bool {
    ui.is_sizing_pass() || craft_ui_widgets::runtime::measure::active(ui.ctx())
}

fn swatch_options(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    swatch_body(app, ui, d, Mode::Edit);
    None
}

fn new_swatch(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    settle_fields(ui, d, ADD);
    swatch_body(app, ui, d, Mode::New);
    if action_due(ui, d, ADD) {
        add_and_stay(app, ui, d);
    }
    // The chooser's answer comes in a later pass, when this draft is the open dialog's again.
    if d.fields.remove(LIBRARY).is_some()
        && let Err(why) = crate::app::swatch_files::choose_import(app)
    {
        say(d, why);
        ui.ctx().request_repaint();
    }
    None
}

/// The dialogs' shared body: the name, with a colour's Name with Color Value and type, then the kind's own fields.
pub(super) fn swatch_body(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog, mode: Mode) {
    let kind = d.s("kind");
    derive_name(d, mode);
    Stack::new().id_salt("swatch_form").fill_width().show(ui, |ui, _| {
        FieldGroup::new(tr(app, title(d))).id_salt("swatch_form_fields").show(ui, |ui, _| {
            Field::new(tr(app, "Swatch Name:")).id_salt("swatch_name_field").show(ui, |ui, _| name_field(app, ui, d));
            if kind == "color" {
                name_and_type(app, ui, d, mode);
            }
            extension_body(app, ui, d, &kind, mode);
        });
        if kind == mixed_inks::KIND {
            let why = refusal(d);
            mixed_inks::state_line(app, ui, d, why);
        } else {
            status(app, ui, d);
        }
    });
}

/// The fields of a swatch of `kind`.
fn extension_body(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog, kind: &str, mode: Mode) {
    let note = match kind {
        "color" | "paper" => return unless_placed(ui, d, "swatch_color_fields", |ui, d| color_fields(app, ui, d)),
        "tint" => return tint_fields(app, ui, d, mode),
        "gradient" => return gradient_form::fields(app, ui, d),
        mixed_inks::KIND => return mixed_inks::fields(app, ui, d, mode),
        "fixed" => "This swatch can't be edited.",
        _ => "This swatch can't be edited here.",
    };
    Text::new(tr(app, note)).show(ui);
}

/// Shows `fields` of the draft, disabled in Swatch Options for a swatch a placed graphic defines.
fn unless_placed(ui: &mut Ui, d: &mut Dialog, id_salt: &'static str, mut fields: impl FnMut(&mut Ui, &mut Dialog)) {
    if !d.b("placed") {
        return fields(ui, d);
    }
    Stack::new().id_salt(id_salt).fill_width().enabled(false).show(ui, |ui, _| fields(ui, d));
}

/// Takes the request that `field` gets the focus.
pub(super) fn takes_focus(ui: &Ui, d: &mut Dialog, field: &str) -> bool {
    let asked = !measuring(ui) && d.fields.get(FOCUS).and_then(Value::as_str) == Some(field);
    if asked {
        d.fields.remove(FOCUS);
    }
    asked
}

/// Why the name can't be typed.
fn name_fixed(d: &Dialog) -> Option<&'static str> {
    if name_follows_color(d) {
        Some("The name follows the color values")
    } else if d.b("locked") {
        Some("A special swatch keeps its name")
    } else if d.b("placed") {
        Some("Remove the placed graphic to rename this color")
    } else if accepts(d) && !read_only(d) {
        None
    } else {
        Some("This swatch can't be edited.")
    }
}

fn name_field(app: &DesignApp, ui: &mut Ui, d: &mut Dialog) {
    let (label, text) = (tr(app, "Swatch Name"), d.s("swatchName"));
    let fixed = name_fixed(d).map(|why| tr(app, why));
    let focus = takes_focus(ui, d, "name");
    let field = TextField::new(label.clone(), Bind::given(text.clone())).id_salt("swatch_name").limit(None::<usize>).enabled(fixed.is_none());
    let field = match fixed {
        Some(why) => field.tooltip(TooltipSpec::new(label).disabled_text(why.clone())).description(why),
        None if focus => field.default_stop().request_focus(FocusRequest::Take),
        None => field.default_stop(),
    };
    if let Some(next) = edited(field.show(ui).events, text) {
        d.fields.insert("swatchName".into(), json!(next));
        d.fields.insert("nameTyped".into(), json!(true));
    }
}

/// Empties the name for the user to type one.
fn ask_name(d: &mut Dialog) {
    d.fields.insert("swatchName".into(), json!(""));
    d.fields.insert(FOCUS.into(), json!("name"));
}

fn name_and_type(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, mode: Mode) {
    if !is_spot(d) {
        let followed = d.b("nameWithValue");
        unless_placed(ui, d, "swatch_name_with_value", |ui, d| flag(ui, d, "nameWithValue", tr(app, "Name with Color Value")));
        if mode == Mode::New && followed && !d.b("nameWithValue") {
            ask_name(d);
        }
    }
    Field::new(tr(app, "Color Type:")).id_salt("swatch_color_type_field").show(ui, |ui, _| {
        let entries = [Entry::new("process".to_owned(), tr(app, "Process")), Entry::new("spot".to_owned(), tr(app, "Spot"))];
        let shown = if is_spot(d) { "spot" } else { "process" }.to_owned();
        let select = Select::new(tr(app, "Color Type"), Bind::given(shown.clone()), &entries).id_salt("swatch_color_type");
        // The one thing to change of a swatch a placed graphic defines.
        let select = if d.b("placed") { select.default_stop() } else { select };
        let Some(chosen) = edited(select.show(ui).events, shown) else { return };
        if chosen == "spot" {
            if name_follows_color(d) {
                // The values are no name for an ink.
                ask_name(d);
            }
            d.fields.insert("nameWithValue".into(), json!(false));
        } else if mode == Mode::New {
            d.fields.insert("nameWithValue".into(), json!(true));
        }
        d.fields.insert("colorType".into(), json!(chosen));
    });
    // The flag is an ink setting of the document's: the default swatches have none.
    if mode == Mode::Edit && is_spot(d) && !d.b("forDefaults") {
        flag(ui, d, "varnish", tr(app, "Varnish"));
    }
}

fn color_fields(app: &DesignApp, ui: &mut Ui, d: &mut Dialog) {
    let Some(color) = draft_color(d) else { return };
    const SALT: &str = "swatch-dialog";
    // New Color Swatch has a list of its own, which also offers a file's swatches.
    let library = d.id == NEW_ID;
    let picked = if library { mode_select_or(ui, &app.ui.language, SALT, &MODES, entry_mode(d), "Other Library…") } else { None };
    let options = EntryOptions { modes: if library { &[] } else { &MODES }, hex: true, bar: false, gamut: true, default_stop: true, id_salt: SALT };
    let target = egui::Id::unique(("swatch-dialog-color", d.id.clone(), d.document, d.s("name")));
    let entry = ColorEntry { color, mode: entry_mode(d), options, target, tandem: app.ui.color_sliders_tandem, lang: &app.ui.language };
    let mut out = entry.show(ui);
    if !measuring(ui) {
        match picked {
            Some(None) => {
                d.fields.insert(LIBRARY.into(), json!(true));
            }
            Some(mode) => out.mode_changed = mode,
            None => {}
        }
        take_entry(ui, d, out);
    }
    let shown = color_field(d, "preview").or_else(|| draft_color(d)).unwrap_or(color);
    Row::new().id_salt("swatch_color_row").show(ui, |ui, _| {
        Swatch::new(tr(app, "Color"), srgba(&shown)).id_salt("swatch_color_well").show(ui);
        Text::new(value_name(shown)).show(ui);
    });
}

fn take_entry(ui: &Ui, d: &mut Dialog, out: EntryOutput) {
    d.fields.remove("preview");
    let entered = match out.edit {
        Some(EntryEdit::Preview(c)) => {
            d.fields.insert("preview".into(), json!(c));
            None
        }
        Some(EntryEdit::Commit(c) | EntryEdit::Printable(c) | EntryEdit::BarClick { color: c, .. }) => Some(c),
        None => None,
    };
    if entered.is_some() || out.mode_changed.is_some() {
        let mode = out.mode_changed.unwrap_or_else(|| entry_mode(d));
        if let Some(c) = entered.or_else(|| color_field(d, "entered")).or_else(|| draft_color(d)) {
            set_color(&mut d.fields, c, mode);
        }
    }
    if let Some(news) = out.announce {
        announce(ui.ctx(), news, Politeness::Polite);
    }
    if let Some(text) = out.status {
        say(d, text);
    }
}

fn tint_fields(app: &DesignApp, ui: &mut Ui, d: &mut Dialog, mode: Mode) {
    let (doc, _) = crate::panels::swatches::shown(app);
    let own = if mode == Mode::Edit { d.s("name") } else { String::new() };
    let base = d.s("base");
    let mut choices = bases(&doc, &own);
    if !choices.iter().any(|(name, _)| *name == base) {
        // What an imported tint is made from need not be a listed colour.
        choices.insert(0, (base.clone(), doc.resolve_color(&base, 1.0).unwrap_or(Color::WHITE)));
    }
    let entries: Vec<Entry<String>> = choices.iter().map(|(name, c)| Entry::new(name.clone(), name.clone()).swatch(srgba(c))).collect();
    Field::new(tr(app, "Base Color:")).id_salt("swatch_base_field").show(ui, |ui, _| {
        let select = Select::new(tr(app, "Base Color"), Bind::given(base.clone()), &entries).id_salt("swatch_base");
        let select = if takes_focus(ui, d, "base") { select.request_focus(FocusRequest::Take) } else { select };
        if let Some(next) = edited(select.show(ui).events, base.clone()) {
            d.fields.insert("base".into(), json!(next));
        }
    });
    Field::new(tr(app, "Tint:")).id_salt("swatch_tint_field").show(ui, |ui, _| {
        Row::new().id_salt("swatch_tint_row").show(ui, |ui, _| {
            let tint = d.n("tint").unwrap_or(100.0);
            let out = SliderField::new(tr(app, "Tint"), Bind::given(tint), 0.0..=100.0)
                .id_salt("swatch_tint")
                .layout(SliderFieldLayout::Inline)
                .unit_kind(UnitKind::Percent)
                .step(1.0)
                .show(ui);
            if let Some(v) = edited(out.edit.events, tint).filter(|v| v.is_finite()) {
                d.fields.insert("tint".into(), json!(v.round()));
            }
            if let Some(c) = doc.resolve_color(&d.s("base"), draft_tint(d) as f32) {
                Swatch::new(tr(app, "Tint color"), srgba(&c)).id_salt("swatch_tint_well").show(ui);
            }
        });
    });
}

// ---------- Add, OK and Done ----------

/// What had the focus when an action button was pressed.
fn held_focus() -> egui::Id {
    egui::Id::unique("swatch-dialog-add-focus")
}

/// An action button, which sets the draft field `action`, can be pressed from a field whose text isn't in the draft yet.
/// The field gives up the focus first, which commits its text, and the action runs a pass later ([`action_due`]).
pub(super) fn settle_fields(ui: &Ui, d: &mut Dialog, action: &str) {
    if measuring(ui) || !d.b(action) {
        return;
    }
    let held = ui.memory(|m| m.focused());
    if let Some(id) = held {
        ui.memory_mut(|m| m.surrender_focus(id));
    }
    ui.data_mut(|m| m.insert_temp(held_focus(), held));
    d.fields.insert(action.into(), json!(2));
}

/// Whether `action` runs in this pass.
pub(super) fn action_due(ui: &Ui, d: &mut Dialog, action: &str) -> bool {
    if measuring(ui) {
        return false;
    }
    match d.fields.get(action).and_then(Value::as_u64) {
        Some(2) => {
            d.fields.insert(action.into(), json!(1));
            ui.ctx().request_repaint();
            false
        }
        Some(_) => {
            d.fields.remove(action);
            true
        }
        None => false,
    }
}

/// The name of the swatch Add made last.
const LAST_ADDED: &str = "lastAdded";

pub(super) fn last_added(d: &Dialog) -> Option<&str> {
    d.fields.get(LAST_ADDED).and_then(Value::as_str)
}

/// After an action the focus goes to the field the draft asks for, else back to where it was.
pub(super) fn return_focus(ui: &Ui, d: &Dialog) {
    if !d.fields.contains_key(FOCUS)
        && let Some(id) = ui.data(|m| m.get_temp::<Option<egui::Id>>(held_focus())).flatten()
    {
        ui.memory_mut(|m| m.request_focus(id));
    }
    ui.ctx().request_repaint();
}

/// Add: the swatch joins the list and the dialog stays for the next one, which needs a name of its own.
fn add_and_stay(app: &mut DesignApp, ui: &Ui, d: &mut Dialog) {
    derive_name(d, Mode::New);
    match add(app, d) {
        Ok(made) => {
            let name = made.get("name").and_then(Value::as_str).unwrap_or_default();
            d.fields.insert(LAST_ADDED.into(), json!(name));
            say(d, tr(app, "Added {name}").replace("{name}", &crate::rtl::isolate(name)));
            if matches!(d.s("kind").as_str(), "gradient" | mixed_inks::KIND) {
                // The stops or inks stay for a variation, whose name is the next number.
                let (doc, _) = crate::panels::swatches::shown(app);
                let next = mixed_inks::next_child(&doc, d).unwrap_or_else(|| gradient_form::next_name(&doc, name));
                d.fields.insert("swatchName".into(), json!(next));
            } else if !name_follows_color(d) {
                d.fields.insert("swatchName".into(), json!(""));
                d.fields.insert("nameTyped".into(), json!(false));
            }
            let added = content(d);
            d.fields.insert("added".into(), added);
            d.fields.insert(FOCUS.into(), json!("name"));
        }
        Err(refusal) => refuse(d, refusal),
    }
    let to_name = d.fields.get(FOCUS).and_then(Value::as_str) == Some("name");
    if to_name && name_fixed(d).is_some() {
        // A name made from the colour takes no focus.
        d.fields.remove(FOCUS);
    }
    return_focus(ui, d);
}

/// What the draft would add, without a name made from the rest.
fn content(d: &Dialog) -> Value {
    let name = if name_derived(d, Mode::New) { Value::Null } else { json!(d.s("swatchName").trim()) };
    let fields = ["color", "base", "tint", "gradient", mixed_inks::INKS].map(|key| d.fields.get(key));
    json!([name, d.s("colorType"), fields])
}

/// Adds the draft's swatch.
fn add(app: &mut DesignApp, d: &Dialog) -> Result<Value, Refusal> {
    check_document(app, d)?;
    check_complete(app, d)?;
    let kind = NewKind::parse(&d.s("kind")).ok_or_else(|| Refusal::new(tr(app, "This swatch can't be edited here.")))?;
    let (doc, _) = crate::panels::swatches::shown(app);
    let mut p = kind.create_params(app, &doc, d)?;
    p["name"] = json!(check_name(app, &doc, d, None)?);
    if name_follows_color(d) {
        p["nameWithValue"] = json!(true);
    }
    run(app, "swatch.create", p)
}

/// OK of the swatch dialogs. A refusal keeps the dialog open with its reason.
pub(super) fn confirm(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    let done = if d.id == NEW_ID {
        derive_name(&mut d, Mode::New);
        // OK right after Add closes: the swatch is there.
        if d.fields.get("added").is_some_and(|added| *added == content(&d)) { Ok(Value::Null) } else { add(app, &d) }
    } else {
        check_document(app, &d).and_then(|()| check_complete(app, &d)).and_then(|()| confirm_swatch_options(app, &d))
    };
    // Find/Change comes back from under New Color Swatch.
    if let Ok(made) = &done
        && let Some(under) = super::find_color::under(&d, made.get("name").and_then(Value::as_str).or_else(|| last_added(&d)))
    {
        app.ui.dialog = Some(under);
    }
    done.map_err(|refusal| {
        let text = refusal.text.clone();
        refuse(&mut d, refusal);
        app.ui.dialog = Some(d);
        text
    })
}

/// Refuses once what the dialog opened on is no longer what the Swatches panel shows.
pub(super) fn check_document(app: &DesignApp, d: &Dialog) -> Result<(), Refusal> {
    let active = active(app);
    if d.document.is_some_and(|doc| Some(doc) != active) || d.b("forDefaults") && active.is_some() {
        return Err(Refusal::new(tr(app, "The document this dialog opened on is no longer active.")));
    }
    Ok(())
}

/// The draft's name, when a swatch can have it. `own` is the name the swatch has now. The panel doesn't list unnamed
/// colours, so none of them is in the way.
pub(super) fn check_name(app: &DesignApp, doc: &Document, d: &Dialog, own: Option<&str>) -> Result<String, Refusal> {
    let name = d.s("swatchName").trim().to_owned();
    if name.is_empty() {
        let why = if is_spot(d) && d.id == NEW_ID && d.s("kind") == "color" { "Enter a name for the spot swatch" } else { "A swatch needs a name" };
        return Err(Refusal::at("name", tr(app, why)));
    }
    if own != Some(name.as_str()) && doc.swatch(&name).is_some_and(|w| !w.hidden) {
        let text = tr(app, "A swatch named {name} exists").replace("{name}", &format!("`{}`", crate::rtl::isolate(&name)));
        return Err(Refusal::at("name", text));
    }
    Ok(name)
}

/// Runs a swatch command on what the Swatches panel shows: the document, or with none open the default swatches.
pub(super) fn run(app: &mut DesignApp, id: &str, p: Value) -> Result<Value, Refusal> {
    crate::panels::swatches::run_on_shown(app, id, p).map_err(Refusal::new)
}

#[cfg(test)]
#[path = "swatch_forms_tests.rs"]
mod tests;
