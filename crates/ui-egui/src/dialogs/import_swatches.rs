//! Import Swatches: a file's swatches in a list, to choose the ones to add. Add loads the checked ones with one
//! `swatch.load` and the dialog stays for more, until Done.
//!
//! The list can hold as many swatches as a file can, so what it shows is worked out when the file is read or a group
//! folds, and shared from pass to pass: the dialog host clones the draft in every pass.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use craft_behavior::{ColumnKey, ColumnWidth, DisplayOrder, EditEvent, ItemSource, Selection};
use craft_theme::variant::Tone;
use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::contract::{
    Bind, CollectionEvent, ColumnSpec, LeastWidth, OpenChange, Politeness, Props as _, SelectMode, Show as _, ShowCollection as _,
    ShowContainer as _, Sizing, SpaceAction, ToggleColumn, announce,
};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::list::{List, ListRow, ToggleCell, ToggleState};
use craft_ui_widgets::runtime::env::Label;
use craft_ui_widgets::runtime::focus::{self, FocusTarget, Initial};
use designcraft_color::Swatch;
use designcraft_doc::Document;
use designcraft_engine::cmd::swatch_files::{SwatchSource, read_source};
use egui::Ui;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::framework::Form;
use super::swatch_forms::{self, bound, check_document, measuring, say};
use super::{Dialog, color_forms};
use crate::DesignApp;
use crate::app::swatch_files::FileSource;
use crate::i18n::tr;
use crate::panels::swatches::{counted, group_row, run_on_shown, shown, swatch_row};
use crate::rtl::isolate;

pub(crate) const ID: &str = "importSwatches";

pub(crate) const FORM: Form = Form::new(form).width(WIDTH).accepts(|_, d| accepts(d)).initial_focus(Initial::First).description(description);

/// A wide dialog's: a row holds a name, a note and the marks.
const WIDTH: f32 = 700.0;
/// How many rows the list shows before it scrolls.
const ROWS_SHOWN: u16 = 12;

/// The draft field that checks swatches by name, for scripts. The dialog takes it once.
const CHECKED: &str = "checked";

const CHECK: ColumnKey = ColumnKey::new("import");
const NAME: ColumnKey = ColumnKey::new("name");

const CHANGED: &str = "The file has changed. Check the swatches to add again.";
const NO_SWATCHES: &str = "This file has no swatches to import.";

// ---------- what the file holds ----------

/// How a swatch of the file stands to what the Swatches panel lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    New,
    Same,
    Renamed,
}

/// `swatch.read`'s result.
#[derive(Deserialize)]
struct Read {
    file: String,
    swatches: Vec<ReadSwatch>,
    groups: Vec<ReadGroup>,
    skipped: Vec<ReadSkipped>,
    warnings: Vec<String>,
}

#[derive(Deserialize)]
struct ReadSwatch {
    name: String,
    status: Status,
    #[serde(rename = "as")]
    here: Option<String>,
    #[serde(default)]
    uses: Vec<String>,
}

#[derive(Deserialize)]
struct ReadGroup {
    name: String,
    members: Vec<String>,
}

#[derive(Deserialize)]
struct ReadSkipped {
    reason: String,
}

/// The swatches that come along with one, by those it is made from.
#[derive(Debug)]
enum Brings {
    Nothing,
    One(String),
    Several(usize),
}

#[derive(Debug)]
struct Item {
    name: String,
    status: Status,
    /// The name it has or gets here, when that is another.
    here: Option<String>,
    brings: Brings,
    group: Option<usize>,
}

#[derive(Debug)]
struct Group {
    name: String,
    /// Positions in [`Listing::items`].
    members: Vec<usize>,
}

/// A row of the list, by position: names in a file can repeat, and a group can have a swatch's.
#[derive(Clone, Copy)]
enum Key {
    Swatch(usize),
    Group(usize),
}

#[derive(Debug, Default)]
struct Listing {
    file: String,
    /// Those outside groups, then each group's.
    items: Vec<Item>,
    groups: Vec<Group>,
    /// Every swatch of the file, for the chips and marks.
    swatches: Vec<Swatch>,
    by_name: HashMap<String, usize>,
    /// How many colours were left out: of a model that isn't known, and with a value that isn't valid.
    unknown_model: usize,
    invalid: usize,
    warnings: Vec<String>,
}

impl Listing {
    fn new(source: SwatchSource, read: Read) -> Self {
        let at: HashMap<&str, usize> = read.swatches.iter().enumerate().map(|(at, w)| (w.name.as_str(), at)).collect();
        let mut group_of: Vec<Option<usize>> = vec![None; read.swatches.len()];
        let mut groups = Vec::with_capacity(read.groups.len());
        for (number, group) in read.groups.iter().enumerate() {
            let members: Vec<usize> = group.members.iter().filter_map(|name| at.get(name.as_str()).copied()).collect();
            for member in &members {
                group_of[*member] = Some(number);
            }
            groups.push(Group { name: group.name.clone(), members });
        }
        let uses: Vec<Vec<usize>> = read.swatches.iter().map(|w| w.uses.iter().filter_map(|name| at.get(name.as_str()).copied()).collect()).collect();
        let brought: Vec<Brings> = (0..uses.len())
            .map(|at| match brings(&uses, at).as_slice() {
                [] => Brings::Nothing,
                [one] => Brings::One(read.swatches[*one].name.clone()),
                several => Brings::Several(several.len()),
            })
            .collect();
        let items = read.swatches.into_iter().zip(brought).zip(group_of);
        let items = items.map(|((w, brings), group)| Item { name: w.name, status: w.status, here: w.here, brings, group }).collect();
        let unknown_model = read.skipped.iter().filter(|s| s.reason == "unsupported color model").count();
        Listing {
            file: read.file,
            items,
            groups,
            by_name: source.swatches.iter().enumerate().map(|(at, w)| (w.name.clone(), at)).collect(),
            swatches: source.swatches,
            unknown_model,
            invalid: read.skipped.len() - unknown_model,
            warnings: read.warnings,
        }
    }

    fn find(&self, name: &str) -> Option<&Swatch> {
        self.by_name.get(name).and_then(|at| self.swatches.get(*at))
    }

    /// The row a list key stands for: the swatches' positions, then the groups'.
    fn row(&self, key: usize) -> Key {
        match key.checked_sub(self.items.len()) {
            None => Key::Swatch(key),
            Some(group) => Key::Group(group),
        }
    }

    fn group_key(&self, group: usize) -> usize {
        self.items.len() + group
    }

    /// Whether `other` has the same rows, whatever their status.
    fn same_rows(&self, other: &Listing) -> bool {
        self.items.len() == other.items.len()
            && self.groups.len() == other.groups.len()
            && self.items.iter().zip(&other.items).all(|(a, b)| a.name == b.name && a.group == b.group)
            && self.groups.iter().zip(&other.groups).all(|(a, b)| a.name == b.name)
    }
}

/// The swatches that `at` is made from, directly or through others, where `uses` has the direct ones of each.
fn brings(uses: &[Vec<usize>], at: usize) -> Vec<usize> {
    let mut seen = HashSet::from([at]);
    let mut found = Vec::new();
    let mut todo = vec![at];
    while let Some(next) = todo.pop() {
        for used in uses.get(next).into_iter().flatten().copied() {
            if seen.insert(used) {
                found.push(used);
                todo.push(used);
            }
        }
    }
    found
}

/// The length and time of the file at a path, to tell that it has changed. `None` for bytes in memory, which can't, and
/// for a file that isn't there.
type Stamp = Option<(u64, Option<SystemTime>)>;

fn stamp(source: &FileSource) -> Stamp {
    match source {
        FileSource::Path(path) => designcraft_engine::io::metadata(path).ok().map(|m| (m.len(), m.modified().ok())),
        FileSource::Bytes { .. } => None,
    }
}

/// The file as it was read, and what it was compared with.
#[derive(Clone, Debug)]
struct Reading {
    stamp: Stamp,
    seen: Arc<Document>,
    /// Why there is no list when the file can't be read.
    listing: Result<Arc<Listing>, String>,
}

impl Reading {
    fn new(app: &DesignApp, source: &FileSource) -> Self {
        // Before the file is read: a change while it is read then shows as one.
        let stamp = stamp(source);
        let (seen, _) = shown(app);
        let listing = list_of(&seen, source).map(Arc::new);
        Reading { stamp, seen, listing }
    }
}

fn list_of(doc: &Document, source: &FileSource) -> Result<Listing, String> {
    const READ: &str = "swatch.read";
    let params = source.params();
    let swatches = read_source(READ, &params).map_err(|e| plain(READ, &e.to_string()))?;
    let read = designcraft_engine::cmd::edit_swatches(&mut doc.clone(), READ, &params).map_err(|e| plain(READ, &e.to_string()))?;
    let read: Read = serde_json::from_value(read).map_err(|e| format!("{READ}: {e}"))?;
    Ok(Listing::new(swatches, read))
}

/// The refusal `error` of command `id` without the words every refusal starts with.
fn plain(id: &str, error: &str) -> String {
    error.strip_prefix(&format!("invalid parameters for `{id}`: ")).unwrap_or(error).to_owned()
}

// ---------- the draft ----------

/// The swatches checked.
#[derive(Clone, Debug)]
struct Checks {
    on: Vec<bool>,
    /// How many of each group are.
    in_group: Vec<usize>,
    total: usize,
}

impl Checks {
    fn none(listing: &Listing) -> Self {
        Checks { on: vec![false; listing.items.len()], in_group: vec![0; listing.groups.len()], total: 0 }
    }

    fn all(listing: &Listing) -> Self {
        Checks { on: vec![true; listing.items.len()], in_group: listing.groups.iter().map(|g| g.members.len()).collect(), total: listing.items.len() }
    }

    fn is_on(&self, at: usize) -> bool {
        self.on.get(at).copied().unwrap_or(false)
    }

    fn set(&mut self, listing: &Listing, at: usize, on: bool) {
        let Some(held) = self.on.get_mut(at).filter(|held| **held != on) else { return };
        *held = on;
        let step = |count: &mut usize| *count = if on { *count + 1 } else { count.saturating_sub(1) };
        step(&mut self.total);
        if let Some(count) = listing.items.get(at).and_then(|item| item.group).and_then(|group| self.in_group.get_mut(group)) {
            step(count);
        }
    }

    fn group(&self, listing: &Listing, group: usize) -> ToggleState {
        let checked = self.in_group.get(group).copied().unwrap_or(0);
        match listing.groups.get(group).map_or(0, |g| g.members.len()) {
            _ if checked == 0 => ToggleState::Off,
            all if checked >= all => ToggleState::On,
            _ => ToggleState::Mixed,
        }
    }
}

/// The rows shown: those in no folded group.
#[derive(Debug)]
struct View {
    folded: HashSet<usize>,
    /// List keys ([`Listing::row`]) in display order.
    keys: Vec<usize>,
    /// The place of each key, for the ones shown.
    places: Vec<Option<usize>>,
    /// Another number for every view, by which the list knows the rows it has measured.
    revision: u64,
}

impl View {
    fn new(listing: &Listing, folded: HashSet<usize>) -> Self {
        static REVISION: AtomicU64 = AtomicU64::new(0);
        let count = listing.items.len() + listing.groups.len();
        let mut keys: Vec<usize> = Vec::with_capacity(count);
        keys.extend((0..listing.items.len()).filter(|at| listing.items[*at].group.is_none()));
        for (number, group) in listing.groups.iter().enumerate() {
            keys.push(listing.group_key(number));
            if !folded.contains(&number) {
                keys.extend(&group.members);
            }
        }
        let mut places = vec![None; count];
        for (at, key) in keys.iter().enumerate() {
            places[*key] = Some(at);
        }
        View { folded, keys, places, revision: REVISION.fetch_add(1, Ordering::Relaxed) }
    }
}

/// What the dialog keeps besides its fields.
#[derive(Clone, Debug)]
pub(crate) struct Picker {
    source: FileSource,
    reading: Reading,
    view: Arc<View>,
    checks: Arc<Checks>,
    /// The swatches Add brought in or found here already. They show so while they are here: Undo takes them away.
    added: Arc<HashSet<usize>>,
    /// The key of the selected row.
    row: Option<usize>,
    /// Whether what the dialog opened on is no longer shown.
    gone: bool,
    /// To announce in the next pass: what stands in the list's place.
    news: Option<String>,
    /// The list takes the focus in the next pass.
    refocus: bool,
    /// The New Color Swatch dialog this one opened over, which comes back when it closes.
    under: Option<Arc<Dialog>>,
}

impl Picker {
    fn new(app: &DesignApp, source: FileSource) -> Self {
        let reading = Reading::new(app, &source);
        let empty = Listing::default();
        let mut picker = Picker {
            source,
            reading,
            view: Arc::new(View::new(&empty, HashSet::new())),
            checks: Arc::new(Checks::none(&empty)),
            added: Arc::default(),
            row: None,
            gone: false,
            news: None,
            refocus: false,
            under: None,
        };
        picker.start(&app.ui.language);
        picker
    }

    /// Shows the list as just read, with nothing checked.
    fn start(&mut self, lang: &str) {
        let listing = self.reading.listing.clone().unwrap_or_default();
        self.view = Arc::new(View::new(&listing, HashSet::new()));
        self.checks = Arc::new(Checks::none(&listing));
        self.added = Arc::default();
        self.row = self.view.keys.first().copied();
        self.news = match &self.reading.listing {
            Err(why) => Some(why.clone()),
            Ok(listing) if listing.items.is_empty() => Some(tr(lang, NO_SWATCHES).to_owned()),
            Ok(_) => None,
        };
    }

    /// Reads the file again, for what the Swatches panel lists now. The checks stay while the file is the same; whether
    /// it is another.
    fn read_again(&mut self, app: &DesignApp) -> bool {
        let before = std::mem::replace(&mut self.reading, Reading::new(app, &self.source));
        let same = before.stamp == self.reading.stamp
            && match (&before.listing, &self.reading.listing) {
                (Ok(before), Ok(now)) => before.same_rows(now),
                (Err(before), Err(now)) => before == now,
                _ => false,
            };
        if !same {
            self.start(&app.ui.language);
        }
        !same
    }

    /// Follows the document: another in front, or a change of this one (Undo, a script).
    fn follow(&mut self, app: &DesignApp, ui: &Ui, d: &mut Dialog) {
        let refusal = check_document(app, d).err();
        if let Some(refusal) = refusal.as_ref().filter(|_| !self.gone) {
            announce(ui.ctx(), refusal.text.clone(), Politeness::Polite);
        }
        self.gone = refusal.is_some();
        if self.gone {
            return;
        }
        if app.session.active().is_some_and(|st| !Arc::ptr_eq(&st.doc, &self.reading.seen)) && self.read_again(app) {
            let status = if self.reading.listing.is_ok() { tr(&app.ui.language, CHANGED) } else { "" };
            say(d, status.to_owned());
            ui.ctx().request_repaint();
        }
        if let Err(why) = self.take_checked(d) {
            say(d, why);
            ui.ctx().request_repaint();
        }
        if let Some(news) = self.news.take() {
            announce(ui.ctx(), news, Politeness::Polite);
        }
    }

    /// Checks the swatches the draft's `checked` names, and no others.
    fn take_checked(&mut self, d: &mut Dialog) -> Result<(), String> {
        let Some(asked) = d.fields.remove(CHECKED) else { return Ok(()) };
        let listing = self.reading.listing.clone()?;
        let names: Vec<String> = serde_json::from_value(asked).map_err(|_| format!("{CHECKED} must be a list of names"))?;
        let at: HashMap<&str, usize> = listing.items.iter().enumerate().map(|(at, item)| (item.name.as_str(), at)).collect();
        let mut checks = Checks::none(&listing);
        for name in &names {
            let at = at.get(name.as_str()).ok_or_else(|| format!("no swatch `{}` in the file", isolate(name)))?;
            checks.set(&listing, *at, true);
        }
        self.checks = Arc::new(checks);
        Ok(())
    }

    /// Checks or unchecks the row `key`: a swatch, or all of a group's.
    fn check(&mut self, listing: &Listing, key: usize, on: bool) {
        let checks = Arc::make_mut(&mut self.checks);
        match listing.row(key) {
            Key::Swatch(at) => checks.set(listing, at, on),
            Key::Group(group) => {
                for at in listing.groups.get(group).into_iter().flat_map(|g| &g.members) {
                    checks.set(listing, *at, on);
                }
            }
        }
    }

    fn fold(&mut self, listing: &Listing, change: &OpenChange<usize>) {
        let Key::Group(group) = listing.row(change.key) else { return };
        let mut folded = self.view.folded.clone();
        let groups = if change.all { 0..listing.groups.len() } else { group..group + 1 };
        for group in groups {
            if change.open {
                folded.remove(&group)
            } else {
                folded.insert(group)
            };
        }
        self.view = Arc::new(View::new(listing, folded));
        // The selected swatch went with its group.
        if self.row.is_some_and(|key| self.view.places.get(key).copied().flatten().is_none()) {
            self.row = Some(change.key);
        }
    }

    /// Adds the checked swatches: what was done in words, and `swatch.load`'s result.
    fn add(&mut self, app: &mut DesignApp, d: &mut Dialog) -> Result<(String, Value), String> {
        const LOAD: &str = "swatch.load";
        let lang = app.ui.language.clone();
        check_document(app, d).map_err(|refusal| refusal.text)?;
        self.take_checked(d)?;
        if stamp(&self.source) != self.reading.stamp && self.read_again(app) {
            // What was checked may be other colours now.
            self.news = None;
            self.reading.listing.clone()?;
            return Err(tr(&lang, CHANGED).to_owned());
        }
        let listing = self.reading.listing.clone()?;
        let checked: Vec<usize> = (0..listing.items.len()).filter(|at| self.checks.is_on(*at)).collect();
        if checked.is_empty() {
            return Err(tr(&lang, "Check the swatches to add first.").to_owned());
        }
        let mut params = self.source.params();
        params["names"] = json!(checked.iter().map(|at| listing.items[*at].name.as_str()).collect::<Vec<_>>());
        // The default swatches have no groups.
        params["groups"] = json!(d.document.is_some());
        let done = run_on_shown(app, LOAD, params).map_err(|e| plain(LOAD, &e))?;
        self.checks = Arc::new(Checks::none(&listing));
        self.refocus = true;
        if !self.read_again(app)
            && let Ok(now) = &self.reading.listing
        {
            // Also those that came along.
            let came = |at: &usize| listing.items[*at].status != Status::Same && now.items[*at].status == Status::Same;
            let came: Vec<usize> = (0..listing.items.len()).filter(came).collect();
            Arc::make_mut(&mut self.added).extend(checked.into_iter().chain(came));
        }
        Ok((added_text(&lang, &done), done))
    }
}

/// What an Add did, from `swatch.load`'s result.
fn added_text(lang: &str, done: &Value) -> String {
    let count = |key: &str| done.get(key).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
    let groups = done.get("groups").and_then(Value::as_array).map_or(0, Vec::len);
    match (count("added"), count("reused")) {
        // Swatches that were here in no group joined the file's.
        (0, _) if groups > 0 => counted(lang, "Added 1 color group.", "Added {n} color groups.", groups),
        (0, _) => tr(lang, "Nothing new: the checked swatches are already there.").to_owned(),
        (added, 0) => counted(lang, "Added 1 swatch.", "Added {n} swatches.", added),
        (added, reused) => {
            counted(lang, "Added 1 swatch, {k} already there.", "Added {n} swatches, {k} already there.", added).replace("{k}", &reused.to_string())
        }
    }
}

// ---------- opening and closing ----------

/// Opens the dialog on `source`. An open New Color Swatch dialog comes back when it closes. On a file that can't be read
/// the dialog says why, and so does the result: `{error}`.
pub(crate) fn open(app: &mut DesignApp, source: FileSource) -> Result<Value, String> {
    super::end_open_dialog_preview(app);
    let under = match app.ui.dialog.as_ref() {
        Some(open) if open.id == swatch_forms::NEW_ID => Some(Arc::new(open.clone())),
        Some(open) => open.import.as_ref().and_then(|picker| picker.under.clone()),
        None => None,
    };
    let mut picker = Picker::new(app, source);
    picker.under = under;
    let read = picker.reading.listing.as_ref().map_or_else(|why| json!({ "error": why }), |_| Value::Null);
    let d = dialog(app, picker, Map::new());
    super::replace_dialog(app, d);
    Ok(read)
}

/// The dialog that `ui.dialog.open` opens with `fields`: the file's `path`, and the swatches `checked`.
pub(crate) fn from_fields(app: &DesignApp, fields: Value) -> Result<Dialog, String> {
    let path = fields.get("path").and_then(Value::as_str).ok_or("missing `path`")?.to_owned();
    let picker = Picker::new(app, FileSource::Path(path));
    let Value::Object(fields) = fields else { return Err("missing `path`".into()) };
    Ok(dialog(app, picker, fields))
}

fn dialog(app: &DesignApp, picker: Picker, fields: Map<String, Value>) -> Dialog {
    let mut d = bound(app, ID, fields);
    d.import = Some(Box::new(picker));
    d
}

/// The dialog to show once `d` closed.
pub(super) fn under(d: &Dialog) -> Option<Dialog> {
    d.import.as_ref()?.under.as_deref().cloned()
}

pub(super) fn title(app: &DesignApp, d: &Dialog) -> String {
    let lang = &app.ui.language;
    match file_name(d) {
        Some(file) => tr(lang, "Import Swatches from {file}").replace("{file}", &isolate(file)),
        None => tr(lang, "Import Swatches").to_owned(),
    }
}

fn listing(d: &Dialog) -> Option<&Arc<Listing>> {
    d.import.as_ref()?.reading.listing.as_ref().ok()
}

/// The file's name, also of one that couldn't be read.
fn file_name(d: &Dialog) -> Option<&str> {
    let given = || match &d.import.as_ref()?.source {
        FileSource::Path(path) => std::path::Path::new(path).file_name()?.to_str(),
        FileSource::Bytes { name, .. } => Some(name.as_str()),
    };
    listing(d).map(|listing| listing.file.as_str()).or_else(given).filter(|file| !file.is_empty())
}

fn description(app: &DesignApp, d: &Dialog) -> String {
    let count = counted(&app.ui.language, "1 swatch", "{n} swatches", listing(d).map_or(0, |listing| listing.items.len()));
    match file_name(d) {
        Some(file) => format!("{}, {count}", isolate(file)),
        None => count,
    }
}

fn accepts(d: &Dialog) -> bool {
    d.import.as_ref().is_some_and(|picker| !picker.gone && picker.checks.total > 0)
}

/// Add. The dialog stays open whatever comes of it, and says so.
pub(super) fn confirm(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    let Some(mut picker) = d.import.take() else { return Err("no file to import swatches from".into()) };
    let done = picker.add(app, &mut d);
    say(&mut d, done.as_ref().map_or_else(Clone::clone, |(text, _)| text.clone()));
    d.import = Some(picker);
    app.ui.dialog = Some(d);
    done.map(|(_, result)| result)
}

// ---------- the body ----------

fn form(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let mut picker = d.import.take()?;
    if !measuring(ui) {
        picker.follow(app, ui, d);
    }
    // A width of its own: a list as wide as its rows would have to measure every one of them.
    let width = super::framework::least_width(ui.ctx(), WIDTH).unwrap_or(LeastWidth::Popup);
    Stack::new().id_salt("import_swatches").sizing(Sizing::RoleWidth(width)).show(ui, |ui, _| body(app, ui, d, &mut picker));
    d.import = Some(picker);
    None
}

fn body(app: &DesignApp, ui: &mut Ui, d: &Dialog, picker: &mut Picker) {
    let lang = app.ui.language.as_str();
    if picker.gone {
        return refusal(ui, tr(lang, "The document this dialog opened on is no longer active."));
    }
    let listing = match &picker.reading.listing {
        Ok(listing) => listing.clone(),
        Err(why) => return refusal(ui, why),
    };
    if listing.items.is_empty() {
        note(ui, tr(lang, NO_SWATCHES).to_owned());
    } else {
        let before = picker.checks.total;
        let inks = app.session.active().is_some_and(|st| st.doc.settings.intent == designcraft_doc::Intent::Print);
        list(lang, ui, d.document.is_none(), inks, picker, &listing);
        Row::new().id_salt("import_swatches_all").show(ui, |ui, _| {
            if Button::new(tr(lang, "Select All").to_owned()).id_salt("import_swatches_select_all").show(ui).clicked() {
                picker.checks = Arc::new(Checks::all(&listing));
            }
            if Button::new(tr(lang, "Select None").to_owned()).id_salt("import_swatches_select_none").show(ui).clicked() {
                picker.checks = Arc::new(Checks::none(&listing));
            }
        });
        let now = tr(lang, "{n} of {total} checked");
        let now = now.replace("{n}", &picker.checks.total.to_string()).replace("{total}", &listing.items.len().to_string());
        if picker.checks.total != before && !measuring(ui) {
            announce(ui.ctx(), now.clone(), Politeness::Polite);
        }
        note(ui, now);
    }
    if listing.unknown_model > 0 {
        let one = "1 color uses a model DesignCraft can't read and was skipped.";
        note(ui, counted(lang, one, "{n} colors use a model DesignCraft can't read and were skipped.", listing.unknown_model));
    }
    if listing.invalid > 0 {
        let one = "1 color has values that can't be read and was skipped.";
        note(ui, counted(lang, one, "{n} colors have values that can't be read and were skipped.", listing.invalid));
    }
    for warning in &listing.warnings {
        note(ui, warning.clone());
    }
    color_forms::status(app, ui, d);
}

/// What stands in the list's place when there is none to show.
fn refusal(ui: &mut Ui, text: &str) {
    Text::new(text.to_owned()).tone(Tone::Bad).sizing(Sizing::FillWidth).show(ui);
}

/// A muted line that wraps in the dialog's width.
fn note(ui: &mut Ui, text: String) {
    Text::new(text).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
}

/// The list's rows.
struct Rows<'a> {
    listing: &'a Listing,
    view: &'a View,
    checks: &'a Checks,
}

impl Rows<'_> {
    fn row(&self, at: usize) -> Option<Key> {
        self.view.keys.get(at).map(|key| self.listing.row(*key))
    }
}

impl DisplayOrder<usize> for Rows<'_> {
    fn len(&self) -> usize {
        self.view.keys.len()
    }

    fn key(&self, at: usize) -> usize {
        self.view.keys.get(at).copied().unwrap_or(usize::MAX)
    }

    fn index_of(&self, key: &usize) -> Option<usize> {
        self.view.places.get(*key).copied().flatten()
    }

    fn depth(&self, at: usize) -> usize {
        match self.row(at) {
            Some(Key::Swatch(at)) => usize::from(self.listing.items.get(at).is_some_and(|item| item.group.is_some())),
            Some(Key::Group(_)) | None => 0,
        }
    }

    fn has_children(&self, at: usize) -> bool {
        matches!(self.row(at), Some(Key::Group(_)))
    }

    fn open(&self, at: usize) -> bool {
        matches!(self.row(at), Some(Key::Group(group)) if !self.view.folded.contains(&group))
    }

    fn text(&self, at: usize) -> Option<Cow<'_, str>> {
        let name = match self.row(at)? {
            Key::Swatch(at) => &self.listing.items.get(at)?.name,
            Key::Group(group) => &self.listing.groups.get(group)?.name,
        };
        Some(Cow::Borrowed(name))
    }

    fn revision(&self) -> Option<u64> {
        Some(self.view.revision)
    }
}

impl ItemSource<usize> for Rows<'_> {
    fn indexed_auto_rows(&self) -> bool {
        true
    }

    /// A group with some of its swatches checked is off, so that a press checks them all.
    fn toggled(&self, at: usize, column: &ColumnKey) -> bool {
        *column == CHECK
            && match self.row(at) {
                Some(Key::Swatch(at)) => self.checks.is_on(at),
                Some(Key::Group(group)) => self.checks.group(self.listing, group) == ToggleState::On,
                None => false,
            }
    }

    fn toggle_enabled(&self, at: usize, _: &ColumnKey) -> bool {
        match self.row(at) {
            Some(Key::Group(group)) => self.listing.groups.get(group).is_some_and(|g| !g.members.is_empty()),
            Some(Key::Swatch(_)) => true,
            None => false,
        }
    }
}

/// The swatches under their groups, each with its check box. `defaults`: they go to the default swatches.
/// `inks`: they go to a print document, which blends gradients with Lab stops as inks.
fn list(lang: &str, ui: &mut Ui, defaults: bool, inks: bool, picker: &mut Picker, listing: &Listing) {
    let (view, checks, added) = (picker.view.clone(), picker.checks.clone(), picker.added.clone());
    let rows = Rows { listing, view: &view, checks: &checks };
    let columns = vec![ColumnSpec::toggle(CHECK, Label::Empty, ToggleColumn::default()), ColumnSpec::new(NAME, Label::Empty, ColumnWidth::fill(1.0))];
    let check_name = tr(lang, "Import {row}").to_owned();
    let find = |name: &str| listing.find(name);
    let mut selection = picker.row.map_or_else(Selection::default, Selection::single);
    let out = List::<usize>::new(tr(lang, "Swatches").to_owned())
        .id_salt("import_swatches_list")
        .tree(true)
        .select(SelectMode::Single)
        .arrows_select(true)
        .allow_empty(false)
        .header(false)
        .columns(columns)
        // The check boxes are no focus stops, so Space on the row is their key.
        .space(SpaceAction::ToggleCell)
        .min_rows(1)
        .max_rows(ROWS_SHOWN)
        .sizing(Sizing::FillWidth)
        .selection(Bind::bound(&mut selection))
        .show_items(ui, &rows, &mut |key, icx| {
            let (row, state) = match listing.row(*key) {
                Key::Swatch(at) => {
                    let Some(item) = listing.items.get(at) else { return ListRow::spacer() };
                    let row = match listing.find(&item.name) {
                        Some(w) => swatch_row(lang, w, &find, inks),
                        None => ListRow::new(item.name.clone()),
                    };
                    let row = row.depth(usize::from(item.group.is_some()));
                    let note = row_note(lang, item, added.contains(&at), defaults);
                    let row = if note.is_empty() { row } else { row.detail(note).detail_after() };
                    (row, ToggleState::of(checks.is_on(at)))
                }
                Key::Group(group) => {
                    let Some(held) = listing.groups.get(group) else { return ListRow::spacer() };
                    let row = group_row(lang, &held.name, held.members.len(), !view.folded.contains(&group));
                    (row, checks.group(listing, group))
                }
            };
            row.toggle(ToggleCell::check(CHECK, state, check_name.clone())).cells(icx.cells()).state(icx.row.clone())
        });
    picker.row = selection.items.first().copied().or(picker.row);
    for event in out.events {
        match event {
            CollectionEvent::Toggle(EditEvent::Set { after, .. } | EditEvent::Commit { after, .. }) if after.column == CHECK => {
                picker.check(listing, after.key, after.on);
            }
            CollectionEvent::Open(change) => picker.fold(listing, &change),
            _ => {}
        }
    }
    // Add is disabled once nothing is checked and can't keep the focus.
    if !measuring(ui) && std::mem::take(&mut picker.refocus) {
        let _ = focus::request(ui.ctx(), FocusTarget::Id(out.response.id));
    }
}

/// What stands after a swatch's name: whether it is here, and what comes along with it.
fn row_note(lang: &str, item: &Item, added: bool, defaults: bool) -> String {
    let named = |text: &str, name: &str| tr(lang, text).replace("{name}", &isolate(name));
    let here = |text: &str, other: &str| match &item.here {
        Some(name) => named(other, name),
        None => tr(lang, text).to_owned(),
    };
    let status = match item.status {
        Status::New => None,
        Status::Renamed => Some(named("Will be added as {name}", item.here.as_deref().unwrap_or(&item.name))),
        Status::Same if added => Some(here("Added", "Added as {name}")),
        Status::Same if defaults => Some(here("Already in the default swatches", "Already in the default swatches as {name}")),
        Status::Same => Some(here("Already in this document", "Already in this document as {name}")),
    };
    let brings = match &item.brings {
        Brings::Nothing => None,
        Brings::One(base) => Some(tr(lang, "Comes with {base}").replace("{base}", &isolate(base))),
        Brings::Several(n) => Some(tr(lang, "Comes with {n} swatches").replace("{n}", &n.to_string())),
    };
    [status, brings].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
#[path = "import_swatches_tests.rs"]
mod tests;
