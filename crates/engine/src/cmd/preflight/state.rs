//! Whether an open document is checked while it is edited and with which profile, and the
//! application's Preflight Options.

use designcraft_doc::Document;
use designcraft_doc::preflight::PreflightState;
use designcraft_doc::presets::{PresetEntry, same_name};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::scope::{Layers, Scope};
use crate::cmd::{CommandSpec, always, bad, cmd, has_doc, str_param};
use crate::preflight_profile::{BASIC, PreflightProfile, rules_table};
use crate::presets::{self, Kind, KindOps, PresetKind, Source};
use crate::{Result, Session};

/// Which profile applies when a document opens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OnOpen {
    /// The profile kept in the document; without one, the profile last chosen for it.
    #[default]
    UseEmbedded,
    UseWorking,
}

/// Preflight Options, but for the working profile, which is the default preset of the kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PreflightPrefs {
    /// New documents keep a copy of the working profile, when it is a user profile.
    pub embed_working: bool,
    pub on_open: OnOpen,
    pub layers: Layers,
    pub non_printing: bool,
    pub pasteboard: bool,
    /// Whether documents opened or created from now on are checked while they are edited, unless
    /// the document has its own switch.
    pub enable_for_all: bool,
    /// The most issues of each kind the panel lists; `None` lists them all.
    pub row_limit: Option<u32>,
    /// Whether the Export PDF, Print and Package dialogs tell of errors before they go on.
    pub check_before_output: bool,
}

/// The range of [`PreflightPrefs::row_limit`].
pub const ROW_LIMITS: std::ops::RangeInclusive<u32> = 1..=10_000;
/// The row limit until one is chosen.
pub const DEFAULT_ROW_LIMIT: u32 = 25;

impl Default for PreflightPrefs {
    fn default() -> Self {
        PreflightPrefs {
            embed_working: false,
            on_open: OnOpen::default(),
            layers: Layers::default(),
            non_printing: false,
            pasteboard: false,
            enable_for_all: true,
            row_limit: Some(DEFAULT_ROW_LIMIT),
            check_before_output: true,
        }
    }
}

impl PreflightPrefs {
    pub fn scope(&self) -> Scope {
        Scope { layers: self.layers, non_printing: self.non_printing, pasteboard: self.pasteboard }
    }
}

/// An open document's live preflight. It is kept beside the document, so changing it is neither an
/// undo step nor an unsaved change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocPreflight {
    /// What the document keeps, written whenever the document is ([`DocPreflight::stamp`]): its
    /// own switch and the profile chosen for it. Only a choice made for this document changes it,
    /// never what the options made of the document when it opened.
    pub stored: PreflightState,
    /// Whether the document is checked while it is edited.
    pub on: bool,
    /// The name of the profile it is checked with; `None` is the working profile.
    pub profile: Option<String>,
}

impl DocPreflight {
    pub(crate) fn of(d: &Document) -> Self {
        let stored = d.preflight_state.clone();
        DocPreflight { on: stored.on.unwrap_or(true), profile: stored.profile.clone(), stored }
    }

    /// Applies the options to `d` as it opens.
    pub(crate) fn open(&mut self, d: &Document, prefs: &PreflightPrefs) {
        self.on = self.stored.on.unwrap_or(prefs.enable_for_all);
        self.profile = match prefs.on_open {
            OnOpen::UseWorking => None,
            OnOpen::UseEmbedded => embedded(d).map(|e| e.name.clone()).or_else(|| self.stored.profile.clone()),
        };
    }

    /// Chooses profile `name` for the document; `None` is the working profile.
    fn choose(&mut self, name: Option<String>) {
        self.stored.profile.clone_from(&name);
        self.profile = name;
    }

    /// Puts `to` wherever the document names profile `from`.
    fn replace_name(&mut self, from: &str, to: Option<&str>) {
        for name in [&mut self.stored.profile, &mut self.profile] {
            if name.as_deref().is_some_and(|n| same_name(n, from)) {
                *name = to.map(str::to_owned);
            }
        }
    }

    /// Puts the state in `d`, a document about to be written. Returns whether `d` changed.
    pub(crate) fn stamp(&self, d: &mut Document) -> bool {
        let changed = d.preflight_state != self.stored;
        if changed {
            d.preflight_state = self.stored.clone();
        }
        changed
    }
}

/// The profile kept in `d`: the first of its entries.
pub fn embedded(d: &Document) -> Option<&PresetEntry> {
    d.presets.get(PreflightProfile::ID).first()
}

/// Keeps a copy of the working profile in the new document `d` when the options ask for it and it
/// is a user profile: built-ins are everywhere.
pub(crate) fn embed_working(s: &Session, d: &mut Document) {
    if !s.prefs.preflight.embed_working {
        return;
    }
    let Some(found) = Kind::<PreflightProfile>::NEW.get(s, "file.new", &working_name(s), Some(Source::User)).ok() else { return };
    if let Some(settings) = found.settings {
        d.presets.put(PreflightProfile::ID, PresetEntry { name: found.name, settings });
    }
}

/// The profile a check runs, and where it comes from.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    pub name: String,
    pub source: Source,
    pub profile: PreflightProfile,
    /// The profile chosen for the document, when there is none of that name: `name` stands in.
    pub missing: Option<String>,
}

/// The working profile's name: the kind's default preset, else `[Basic]`.
pub fn working_name(s: &Session) -> String {
    presets::default::<PreflightProfile>(s).map_or_else(|| BASIC.to_owned(), |(name, _)| name)
}

fn locate(s: &Session, name: &str) -> Option<Resolved> {
    presets::locate::<PreflightProfile>(s, name).map(|(name, source, profile)| Resolved { name, source, profile, missing: None })
}

fn working(s: &Session) -> Resolved {
    locate(s, &working_name(s)).unwrap_or_else(|| Resolved {
        name: BASIC.to_owned(),
        source: Source::BuiltIn,
        profile: PreflightProfile::default(),
        missing: None,
    })
}

/// The active document's profile: the one chosen for it (its own copy, the user's, the
/// built-in), else the working profile. The working profile without a document.
pub fn resolved(s: &Session) -> Resolved {
    match s.active().and_then(|st| st.preflight.profile.as_deref()) {
        None => working(s),
        Some(chosen) => locate(s, chosen).unwrap_or_else(|| Resolved { missing: Some(chosen.to_owned()), ..working(s) }),
    }
}

/// Profile `name`, for a command that takes one.
pub(super) fn named(s: &Session, cmd: &str, name: &str) -> Result<Resolved> {
    locate(s, name).ok_or_else(|| bad(cmd, format!("no preflight profile `{}`", name.trim())))
}

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(query "preflight.rules", "Preflight Rules", [], None,
            "{} → [{id, category, label, kinds: [issue kind], on, severity, live: bool (false: only `preflight.run` checks it), params: [{id, label, type: number|integer|choice|sizes, unit?, min?, max?, options?, default}]}]: every rule a preflight profile sets, with the defaults of [Basic]",
            always, |_, _| Ok(rules_table())),
        cmd!(query "preflight.profile", "Preflight Profile", [], None,
            "{name?} → {name, source: builtIn|user|document, description, rules: {links, color, images, objects, text, document}, missing? (the name chosen for the document, when no profile has it)}: profile `name`, or the one the active document is checked with",
            always, profile),
        cmd!(noundo "preflight.setProfile", "Preflight Profile", [], None,
            "{name: string|null} → {profile}: the profile the document is checked with; null chooses the working profile. Not an undo step or an unsaved change; the next save keeps it",
            has_doc, set_profile),
        cmd!(noundo "preflight.setOn", "Preflight Document", [], None,
            "{on: bool} → {on}: whether the document is checked while it is edited. Not an undo step or an unsaved change; the next save keeps it",
            has_doc, set_on),
        cmd!(
            "preflight.embed",
            "Embed Preflight Profile",
            [],
            None,
            "{name?: a user profile (default: the document's profile), replace?: bool = false} → {name}: keeps a copy of the profile in the document, which has room for one; `replace` lets it take the place of another",
            has_doc,
            embed
        ),
        cmd!(
            "preflight.unembed",
            "Remove Embedded Preflight Profile",
            [],
            None,
            "{} → {name}: removes the profile kept in the document. A document checked with it goes on with the user profile of that name, else with the working profile",
            has_doc,
            unembed
        ),
        cmd!(noundo "preflight.options", "Preflight Options", [], None,
            "{workingProfile?: string|null, embedWorking?: bool, onOpen?: useEmbedded|useWorking, layers?: all|visible|visiblePrintable, nonPrinting?: bool, pasteboard?: bool, enableForAll?: bool, rowLimit?: 1-10000|null, checkBeforeOutput?: bool} → the options as stored; without parameters it only reads them. `workingProfile`: a built-in or a user profile, null for [Basic]; `embedWorking`: new documents keep a copy of it; `onOpen`: which profile a document opens with; `layers`, `nonPrinting`, `pasteboard`: the objects checked; `enableForAll`: whether documents opened or created later are checked while they are edited; `rowLimit`: the most issues of each kind the panel lists, null for all; `checkBeforeOutput`: whether the Export PDF, Print and Package dialogs tell of errors before they go on (a command takes `preflight` instead)",
            always, options),
    ]
}

/// The profile as `preflight.run` and `preflight.setProfile` name it.
pub(super) fn profile_json(r: &Resolved) -> Value {
    let mut v = json!({"name": r.name, "source": r.source});
    if let Some(missing) = &r.missing {
        v["missing"] = json!(missing);
    }
    v
}

fn profile(s: &mut Session, p: &Value) -> Result<Value> {
    let r = match str_param(p, "name") {
        Some(name) => named(s, "preflight.profile", name)?,
        None => resolved(s),
    };
    let mut v = profile_json(&r);
    v["description"] = json!(r.profile.description);
    v["rules"] = Value::Object(r.profile.rules_json());
    Ok(v)
}

fn set_profile(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "preflight.setProfile";
    let name = match p.get("name") {
        Some(Value::Null) => None,
        Some(Value::String(name)) => Some(named(s, CMD, name)?.name),
        _ => return Err(bad(CMD, "`name` is a profile's name, or null for the working profile")),
    };
    s.doc_mut()?.preflight.choose(name);
    Ok(json!({"profile": profile_json(&resolved(s))}))
}

fn set_on(s: &mut Session, p: &Value) -> Result<Value> {
    let on = p.get("on").and_then(Value::as_bool).ok_or_else(|| bad("preflight.setOn", "`on` must be true or false"))?;
    let preflight = &mut s.doc_mut()?.preflight;
    preflight.stored.on = Some(on);
    preflight.on = on;
    Ok(json!({"on": on}))
}

/// `p`'s `key` as `T`, or `current` when it is not given; `values` says what it can be.
fn option<T: for<'de> Deserialize<'de>>(cmd: &str, p: &Value, key: &str, values: &str, current: T) -> Result<T> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(current),
        Some(v) => T::deserialize(v).map_err(|_| bad(cmd, format!("`{key}`: {values}"))),
    }
}

const TRUE_FALSE: &str = "true or false";

/// `scope` with the `layers`, `nonPrinting` and `pasteboard` that `p` gives.
pub(super) fn scope_params(cmd: &str, p: &Value, scope: Scope) -> Result<Scope> {
    Ok(Scope {
        layers: option(cmd, p, "layers", "all, visible or visiblePrintable", scope.layers)?,
        non_printing: option(cmd, p, "nonPrinting", TRUE_FALSE, scope.non_printing)?,
        pasteboard: option(cmd, p, "pasteboard", TRUE_FALSE, scope.pasteboard)?,
    })
}

/// The `rowLimit` of `p`: `None` when it is not given, `Some(None)` for null, no limit.
pub(super) fn row_limit_param(cmd: &str, p: &Value) -> Result<Option<Option<u32>>> {
    match p.get("rowLimit") {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(v) => {
            let n = v.as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| ROW_LIMITS.contains(n));
            n.map(|n| Some(Some(n))).ok_or_else(|| bad(cmd, format!("`rowLimit`: {} to {}, or null", ROW_LIMITS.start(), ROW_LIMITS.end())))
        }
    }
}

fn options(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "preflight.options";
    let now = s.prefs.preflight;
    let scope = scope_params(CMD, p, now.scope())?;
    let next = PreflightPrefs {
        embed_working: option(CMD, p, "embedWorking", TRUE_FALSE, now.embed_working)?,
        on_open: option(CMD, p, "onOpen", "useEmbedded or useWorking", now.on_open)?,
        layers: scope.layers,
        non_printing: scope.non_printing,
        pasteboard: scope.pasteboard,
        enable_for_all: option(CMD, p, "enableForAll", TRUE_FALSE, now.enable_for_all)?,
        row_limit: row_limit_param(CMD, p)?.unwrap_or(now.row_limit),
        check_before_output: option(CMD, p, "checkBeforeOutput", TRUE_FALSE, now.check_before_output)?,
    };
    // Every value is read before the first is stored, and the working profile, the one that can
    // still fail, is stored first.
    match p.get("workingProfile") {
        None => {}
        Some(Value::Null) => Kind::<PreflightProfile>::NEW.set_default(s, CMD, None)?,
        Some(Value::String(name)) => {
            let name = (!same_name(name.trim(), BASIC)).then_some(name.as_str());
            Kind::<PreflightProfile>::NEW.set_default(s, CMD, name)?;
        }
        Some(_) => return Err(bad(CMD, "`workingProfile` is a profile's name, or null for [Basic]")),
    }
    s.prefs.preflight = next;
    let mut out = serde_json::to_value(next).map_err(|e| bad(CMD, e.to_string()))?;
    out["workingProfile"] = json!(working_name(s));
    Ok(out)
}

/// Whether a profile other than the document's own copy has `name`.
fn elsewhere(s: &Session, name: &str) -> bool {
    [Source::User, Source::BuiltIn].into_iter().any(|source| Kind::<PreflightProfile>::NEW.get(s, "", name, Some(source)).is_ok())
}

fn embed(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "preflight.embed";
    let kind = Kind::<PreflightProfile>::NEW;
    let replace = option(CMD, p, "replace", TRUE_FALSE, false)?;
    let name = match p.get("name") {
        None | Some(Value::Null) => resolved(s).name,
        Some(Value::String(name)) => name.trim().to_owned(),
        Some(_) => return Err(bad(CMD, "`name` is a profile's name")),
    };
    let held = embedded(&s.doc()?.doc).cloned();
    let same = held.as_ref().is_some_and(|e| same_name(&e.name, &name));
    let found = match kind.get(s, CMD, &name, Some(Source::User)) {
        Ok(found) => found,
        // The document's own copy, with no user profile to renew it from.
        Err(_) if same => return Ok(json!({"name": held.map_or(name, |e| e.name)})),
        // Says why: a built-in, or no profile of that name.
        Err(_) => return kind.embed(s, CMD, &name, None).map(|name| json!({"name": name})),
    };
    if let Some(other) = held.as_ref().filter(|_| !same && !replace) {
        return Err(bad(CMD, format!("profile `{}` is already embedded; pass replace", other.name)));
    }
    let entry = PresetEntry { name: found.name.clone(), settings: found.settings.unwrap_or_default() };
    if held.as_ref() == Some(&entry) {
        return Ok(json!({"name": entry.name}));
    }
    s.edit(|d, _| {
        // The first entry is the embedded one; what else an older file carries stays.
        let list = d.presets.0.entry(PreflightProfile::ID.to_owned()).or_default();
        list.drain(..list.len().min(1));
        list.retain(|e| !same_name(&e.name, &entry.name));
        list.insert(0, entry);
        Ok(())
    })?;
    s.presets_changed();
    // A document checked with the copy that is gone goes on with the one in its place.
    if let Some(other) = held.filter(|e| !same && !elsewhere(s, &e.name)) {
        s.doc_mut()?.preflight.replace_name(&other.name, Some(&found.name));
    }
    Ok(json!({"name": found.name}))
}

fn unembed(s: &mut Session, _: &Value) -> Result<Value> {
    const CMD: &str = "preflight.unembed";
    let name = embedded(&s.doc()?.doc).map(|e| e.name.clone()).ok_or_else(|| bad(CMD, "the document has no embedded preflight profile"))?;
    Kind::<PreflightProfile>::NEW.unembed(s, CMD, &name)?;
    if !elsewhere(s, &name) {
        s.doc_mut()?.preflight.replace_name(&name, None);
    }
    Ok(json!({"name": name}))
}

/// Open documents that name profile `from` of `source` name `to` once it is renamed. A document
/// with a copy of its own under that name keeps to the copy.
pub(crate) fn renamed(s: &mut Session, from: &str, to: &str, source: Source) {
    let active = s.active_index();
    for (i, st) in s.docs.iter_mut().enumerate() {
        let follows = match source {
            Source::Document => active == Some(i),
            _ => !st.doc.presets.get(PreflightProfile::ID).iter().any(|e| same_name(&e.name, from)),
        };
        if follows {
            st.preflight.replace_name(from, Some(to));
        }
    }
}
