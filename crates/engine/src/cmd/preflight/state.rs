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
}

impl Default for PreflightPrefs {
    fn default() -> Self {
        PreflightPrefs {
            embed_working: false,
            on_open: OnOpen::default(),
            layers: Layers::default(),
            non_printing: false,
            pasteboard: false,
            enable_for_all: true,
        }
    }
}

impl PreflightPrefs {
    pub fn scope(&self) -> Scope {
        Scope { layers: self.layers, non_printing: self.non_printing, pasteboard: self.pasteboard }
    }
}

/// An open document's live preflight. It is kept beside the document, so changing it is neither an
/// undo step nor an unsaved change; whatever writes the document writes it too
/// ([`DocPreflight::stamp`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocPreflight {
    /// What the document keeps: its own switch, when it was set, and the profile chosen for it.
    pub stored: PreflightState,
    /// Whether the document is checked while it is edited.
    pub on: bool,
}

impl DocPreflight {
    pub(crate) fn of(d: &Document) -> Self {
        DocPreflight { stored: d.preflight_state.clone(), on: d.preflight_state.on.unwrap_or(true) }
    }

    /// Applies the options to `d` as it opens.
    pub(crate) fn open(&mut self, d: &Document, prefs: &PreflightPrefs) {
        self.on = self.stored.on.unwrap_or(prefs.enable_for_all);
        match prefs.on_open {
            OnOpen::UseWorking => self.stored.profile = None,
            OnOpen::UseEmbedded => {
                if let Some(e) = embedded(d) {
                    self.stored.profile = Some(e.name.clone());
                }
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
    match s.active().and_then(|st| st.preflight.stored.profile.as_deref()) {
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
        cmd!(noundo "preflight.options", "Preflight Options", [], None,
            "{workingProfile?: string|null, embedWorking?: bool, onOpen?: useEmbedded|useWorking, layers?: all|visible|visiblePrintable, nonPrinting?: bool, pasteboard?: bool, enableForAll?: bool} → the options as stored; without parameters it only reads them. `workingProfile`: a built-in or a user profile, null for [Basic]; `embedWorking`: new documents keep a copy of it; `onOpen`: which profile a document opens with; `layers`, `nonPrinting`, `pasteboard`: the objects checked; `enableForAll`: whether documents opened or created later are checked while they are edited",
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
    s.doc_mut()?.preflight.stored.profile = name;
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
