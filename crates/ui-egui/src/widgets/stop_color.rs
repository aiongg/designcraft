//! The colour of a gradient stop: a swatch of the document or a colour of the stop's own. It holds no document state: a
//! host shows [`StopColor`] and gives the stop the [`StopPaint`] that comes back.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};

use craft_ui_widgets::contract::{Bind, Entry, Props as _, Show as _, ShowContainer as _, Sizing};
use craft_ui_widgets::display::Text;
use craft_ui_widgets::layout_components::Row;
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::runtime::focus::FocusRequest;
use designcraft_color::swatch::{PAPER, is_paper, is_paper_with, stop_color, stop_color_with};
use designcraft_color::{Color, GradientStop, Swatch, cms};
use designcraft_doc::Document;
use egui::Ui;

use crate::color_entry::{ColorEntry, EntryEdit, EntryMode, EntryOptions, srgba};
use crate::i18n::tr;

/// What a `[Paper]` stop is, a translation key.
const PAPER_TIP: &str = "Paper: prints no ink, shows the paper colour. Use Opacity to let the page show through.";

/// What a stop's colour is chosen from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum StopMode {
    Swatches,
    Entry(EntryMode),
}

impl StopMode {
    const ALL: [StopMode; 4] =
        [StopMode::Swatches, StopMode::Entry(EntryMode::Cmyk), StopMode::Entry(EntryMode::Rgb), StopMode::Entry(EntryMode::Lab)];

    /// The mode's name, a translation key.
    fn name(self) -> &'static str {
        match self {
            StopMode::Swatches => "Swatches",
            StopMode::Entry(mode) => mode.name(),
        }
    }

    /// The mode that shows `stop` as it is.
    fn of(stop: &GradientStop) -> Self {
        match (&stop.swatch, EntryMode::of(&stop.color)) {
            (Some(_), _) => StopMode::Swatches,
            (None, EntryMode::Gray) => StopMode::Entry(EntryMode::Cmyk),
            (None, mode) => StopMode::Entry(mode),
        }
    }
}

/// The mode picked for a stop, for as long as the stop keeps the paint it had then: picking a mode changes no stop.
#[derive(Clone, Debug, Default)]
pub struct StopColorState {
    picked: Option<(StopPaint, StopMode)>,
}

impl StopColorState {
    fn mode(&self, stop: &GradientStop) -> StopMode {
        self.picked.as_ref().filter(|(paint, _)| *paint == StopPaint::of(stop)).map_or_else(|| StopMode::of(stop), |(_, mode)| *mode)
    }
}

/// A stop's colour and the swatch it is taken from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StopPaint {
    pub(crate) color: Color,
    pub(crate) swatch: Option<String>,
}

impl StopPaint {
    fn of(stop: &GradientStop) -> Self {
        StopPaint { color: stop.color, swatch: stop.swatch.clone() }
    }

    /// Gives `stop` this paint; its place, midpoint and opacity stay.
    pub(crate) fn give(self, stop: &mut GradientStop) {
        (stop.color, stop.swatch) = (self.color, self.swatch);
    }
}

/// What the user did to the stop's colour.
#[derive(Debug, Default)]
pub(crate) struct StopColorOutput {
    pub(crate) paint: Option<StopPaint>,
    /// Why a typed value was changed or refused, for the status line.
    pub(crate) status: Option<String>,
    /// News for assistive technology.
    pub(crate) announce: Option<String>,
}

/// The accessible name of a control labelled `label`, with why it can't be used when it can't.
pub(crate) fn named(label: &str, why: Option<&str>) -> String {
    match why {
        Some(why) => format!("{label}, {why}"),
        None => label.to_owned(),
    }
}

/// The Stop Color controls: a combo with Swatches, CMYK, RGB and Lab, and under it the swatches a stop can take or the
/// colour's channels. `StopColor { .. }.show(ui)`.
///
/// The list of swatches at the stop, and which swatches it offers, are adapted from PiMinusMax's
/// (storytold/designcraft#1533).
pub(crate) struct StopColor<'a> {
    pub(crate) stop: &'a GradientStop,
    pub(crate) doc: &'a Arc<Document>,
    pub(crate) state: &'a mut StopColorState,
    /// What an edit lands on, stop included, as [`ColorEntry::target`]: an edit in progress ends without applying when it
    /// changes.
    pub(crate) target: egui::Id,
    /// Every slider moves the others with it (`ui.color_sliders_tandem`).
    pub(crate) tandem: bool,
    pub(crate) enabled: bool,
    /// Why the controls are disabled, for their accessible names.
    pub(crate) why: Option<&'a str>,
    /// The combo takes the focus in this pass.
    pub(crate) focus: bool,
    /// Tells these controls and their kept values from another host's.
    pub(crate) id_salt: &'static str,
    pub(crate) lang: &'a str,
}

impl StopColor<'_> {
    pub(crate) fn show(self, ui: &mut Ui) -> StopColorOutput {
        let mode = self.state.mode(self.stop);
        if let Some(picked) = self.mode_row(ui, mode) {
            self.state.picked = Some((StopPaint::of(self.stop), picked));
        }
        match mode {
            StopMode::Swatches => StopColorOutput { paint: self.swatch_list(ui), ..StopColorOutput::default() },
            StopMode::Entry(mode) if self.enabled => self.entry(ui, mode),
            StopMode::Entry(_) => StopColorOutput::default(),
        }
    }

    fn mode_row(&self, ui: &mut Ui, mode: StopMode) -> Option<StopMode> {
        let modes = StopMode::ALL.map(|mode| Entry::new(mode, tr(self.lang, mode.name()).to_owned()));
        let row = Row::new().id_salt(("stop-color", self.id_salt)).fill_width().enabled(self.enabled).show(ui, |ui, _| {
            Text::new(tr(self.lang, "Stop Color:").to_owned()).show(ui);
            let select = Select::new(named(tr(self.lang, "Stop Color"), self.why), Bind::given(mode), &modes)
                .id_salt(("stop-color-mode", self.id_salt))
                .enabled(self.enabled);
            let select = if self.focus { select.request_focus(FocusRequest::Take) } else { select };
            select.show(ui).events.committed().copied()
        });
        row.inner.flatten()
    }

    fn swatch_list(&self, ui: &mut Ui) -> Option<StopPaint> {
        let swatches = &self.doc.swatches;
        let entries = cached_entries(ui.ctx(), self.doc, self.lang);
        // By name: another swatch may have the same colour.
        let held = self.stop.swatch.clone().unwrap_or_default();
        let select = Select::new(named(tr(self.lang, "Stop Color Swatch"), self.why), Bind::given(held), entries.as_slice())
            .id_salt(("stop-color-swatch", self.id_salt, self.target))
            .sizing(Sizing::FillWidth)
            .enabled(self.enabled);
        let select = match &self.stop.swatch {
            // One the list doesn't offer: an unnamed swatch, or [Registration] in an older document.
            Some(name) => select.unlisted_label(name.clone()),
            None => select.placeholder(tr(self.lang, "Custom").to_owned()),
        };
        let paper = self.stop.swatch.as_deref().is_some_and(|name| is_paper(swatches, name));
        let select = if paper { select.tooltip(tr(self.lang, PAPER_TIP).to_owned()) } else { select };
        let name = select.show(ui).events.committed().cloned()?;
        Some(StopPaint { color: stop_color(swatches, &name).ok()?, swatch: Some(name) })
    }

    fn entry(&self, ui: &mut Ui, mode: EntryMode) -> StopColorOutput {
        let options = EntryOptions { modes: &[], hex: true, bar: false, gamut: true, default_stop: false, id_salt: self.id_salt };
        let out = ColorEntry { color: self.stop.color, mode, options, target: self.target, tandem: self.tandem, lang: self.lang }.show(ui);
        let color = match out.edit {
            Some(EntryEdit::Commit(color) | EntryEdit::Printable(color) | EntryEdit::BarClick { color, .. }) => Some(color),
            Some(EntryEdit::Preview(_)) | None => None,
        };
        StopColorOutput { paint: color.map(|color| StopPaint { color, swatch: None }), status: out.status, announce: out.announce }
    }
}

/// What a kept list of [`swatch_entries`] was made of.
#[derive(Clone)]
struct EntriesOf {
    /// Held, so that no other document gets its address.
    doc: Weak<Document>,
    lang: String,
    /// The colour settings the entries' colours are shown through.
    colors: u64,
}

/// [`swatch_entries`], kept from pass to pass until the document or what they are shown in changes.
fn cached_entries(ctx: &egui::Context, doc: &Arc<Document>, lang: &str) -> Arc<Vec<Entry<String>>> {
    let id = egui::Id::unique("stop-color-swatches");
    let colors = cms::generation();
    if let Some((of, entries)) = ctx.data(|d| d.get_temp::<(EntriesOf, Arc<Vec<Entry<String>>>)>(id))
        && of.doc.ptr_eq(&Arc::downgrade(doc))
        && of.lang == lang
        && of.colors == colors
    {
        return entries;
    }
    let entries = Arc::new(swatch_entries(doc, lang));
    let of = EntriesOf { doc: Arc::downgrade(doc), lang: lang.to_owned(), colors };
    ctx.data_mut(|d| d.insert_temp(id, (of, entries.clone())));
    entries
}

/// The listed swatches of `doc` that a stop can take: those outside colour groups, with a mixed ink group's together, then
/// each colour group's under its name.
fn swatch_entries(doc: &Document, lang: &str) -> Vec<Entry<String>> {
    let grouped: HashSet<&str> = doc.color_groups.iter().flat_map(|g| g.swatches.iter().map(String::as_str)).collect();
    let mut by_name: HashMap<&str, &Swatch> = HashMap::new();
    for w in &doc.swatches {
        by_name.entry(w.name.as_str()).or_insert(w);
    }
    let find = |name: &str| by_name.get(name).copied();
    let entry = |w: &Swatch| {
        let color = stop_color_with(&find, &w.name).ok().filter(|_| !w.hidden)?;
        let label = if w.name == PAPER { tr(lang, "Paper (no ink)").to_owned() } else { w.name.clone() };
        let entry = Entry::new(w.name.clone(), label).swatch(srgba(&color));
        Some(if is_paper_with(&find, &w.name) { entry.description(tr(lang, PAPER_TIP).to_owned()) } else { entry })
    };
    let order = doc.swatch_display_order();
    let loose = order.iter().filter(|name| !grouped.contains(name.as_str()));
    let mut entries: Vec<Entry<String>> = loose.filter_map(|name| find(name)).filter_map(&entry).collect();
    for group in &doc.color_groups {
        let members: Vec<Entry<String>> = group.swatches.iter().filter_map(|name| find(name)).filter_map(&entry).collect();
        if !members.is_empty() {
            entries.push(Entry::heading(group.name.clone()));
            entries.extend(members);
        }
    }
    entries
}
