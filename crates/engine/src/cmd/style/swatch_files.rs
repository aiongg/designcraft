//! Swatches in files: `swatch.read` and `swatch.load` take them from a swatch exchange file or another
//! document ([`source`]), `swatch.save` writes a swatch exchange file.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use designcraft_color::ase::{self, AseFile, AseGroup};
use designcraft_color::{SwatchKind, SwatchMode};
use designcraft_doc::{Document, SwatchAdoption, SwatchClash};

use super::{CommandSpec, Result, Session, Swatch, SwatchValue, Value, bad, cmd, has_doc, json, str_param};

mod source;

pub use source::{SourceKind, SwatchSource, read_source};

pub(crate) fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "swatch.read",
            "Swatches in File",
            [],
            None,
            "{path | base64, name?: the file's name} → {kind: ase|document|graphics, file, swatches: [{name, kind: process|spot|tint|gradient, mode?: cmyk|rgb|gray|lab, group?, status: new|same (this document has it)|renamed, as?: the name it has or gets here when that is another, uses?: [the listed swatches it is made from]}], groups: [{name, members}], skipped: [{name, reason}], warnings} — what `swatch.load` can bring from a swatch exchange (.ase) file, a .designcraft, .idml, .indd or .indt document, or a PDF (its spot colours; an .ai file saved with PDF content too), and what loading all of it would do",
            has_doc,
            read
        ),
        cmd!(
            "swatch.load",
            "Load Swatches…",
            [],
            None,
            "{path | base64, name?: the file's name, names?: [swatches of the file] (default all), groups?: bool (default true), replace?: bool} — swatches and colour groups from a swatch exchange (.ase) file, a .designcraft, .idml, .indd or .indt document (its listed swatches), or a PDF (its spot colours; an .ai file saved with PDF content too), with the swatches they are made from. One this document defines alike is reused; one it defines differently comes in as \"<name> 2\" or, with `replace`, gives its definition to the swatch here (except a special swatch, an unnamed colour's name, one that a placed graphic defines, and one that a tint or gradient here could no longer be made from). A name the file repeats gets a number and an unnamed colour is named by its value. A group never joins the one of its name here; it takes the swatches that are in no group yet, and none comes in for swatches that all have one → {added, reused, replaced, renamed: {name in the file: name here}, groups: [made], names: [added], skipped: [{name, reason}] (colours the file holds that can't be read), warnings, file}; no undo step when nothing changes",
            has_doc,
            load
        ),
        cmd!(
            noundo "swatch.save",
            "Save Swatches for Exchange…",
            [],
            None,
            "{path? (.ase is added to a name without an extension), names?: [swatches], groups?: [colour groups, with their swatches], flat?: bool (no groups)} — a swatch exchange (.ase) file of the colour swatches named, or of all of them, each in its colour group → {path, bytes, saved, groups: [written], skipped: [{name, reason}]} or, without `path`, {base64, saved, groups, skipped}; tints and gradients can't be stored in one, and special swatches and unnamed colours are left out",
            has_doc,
            save
        ),
    ]
}

/// What [`bring`] did, by the names swatches have here.
#[derive(Debug, Default)]
struct Brought {
    added: Vec<String>,
    reused: Vec<String>,
    replaced: Vec<String>,
    /// The name in the file → the name here, where they differ.
    renamed: BTreeMap<String, String>,
    groups: Vec<String>,
}

/// Brings swatches `names` of `src` into `d` (all that `src` offers when `None`), and with `groups` its
/// colour groups.
fn bring(d: &mut Document, src: &SwatchSource, names: Option<&BTreeSet<String>>, groups: bool, replace: bool) -> Brought {
    let wanted: BTreeSet<String> = names.cloned().unwrap_or_else(|| src.offered().into_iter().collect());
    let mut out = Brought::default();
    let mut swatches = src.swatches.clone();
    let mut asked = wanted.clone();
    if src.kind == SourceKind::Ase {
        let stored = Stored::new(d);
        let taken: HashSet<String> = swatches.iter().map(|w| w.name.clone()).collect();
        for w in swatches.iter_mut().filter(|w| wanted.contains(&w.name)) {
            stored.settle(w);
            if let Some(name) = stored.beside_special(w, &taken) {
                asked.remove(&w.name);
                asked.insert(name.clone());
                out.renamed.insert(std::mem::replace(&mut w.name, name.clone()), name);
            }
        }
    }

    let unlisted: HashSet<String> = d.swatches.iter().filter(|w| w.hidden).map(|w| w.name.clone()).collect();
    let mut op = SwatchAdoption::new(if replace { SwatchClash::Replace } else { SwatchClash::Number });
    let done = d.adopt_swatches(&swatches, asked, &mut op);
    out.renamed.append(&mut op.renamed);
    out.replaced = done.replaced;
    if !out.replaced.is_empty() {
        // Only a spot ink is a varnish.
        let spots: HashSet<&str> = d.swatches.iter().filter(|w| super::is_spot_swatch(w)).map(|w| w.name.as_str()).collect();
        for name in out.replaced.iter().filter(|n| !spots.contains(n.as_str()) && !designcraft_doc::is_process_ink(n)) {
            d.inks.set(name, |s| s.varnish = false);
        }
    }
    let hidden: HashSet<&str> = d.swatches.iter().filter(|w| w.hidden).map(|w| w.name.as_str()).collect();
    // An unnamed colour here that the file lists is new in the list. One the file doesn't list came
    // along for a tint or a gradient and isn't.
    let (newly_listed, reused): (Vec<String>, Vec<String>) =
        done.reused.into_iter().partition(|n| unlisted.contains(n) && !hidden.contains(n.as_str()));
    let own: HashSet<&str> = d.swatches.iter().filter(|w| !w.hidden && !w.locked).map(|w| w.name.as_str()).collect();
    out.reused = reused.into_iter().filter(|n| own.contains(n.as_str())).collect();
    out.added = done.added.into_iter().filter(|n| !hidden.contains(n.as_str())).chain(newly_listed).collect();

    if groups {
        let came = if names.is_none() { None } else { Some(with_references(&src.swatches, &wanted)) };
        let mut incoming = Vec::new();
        {
            let here: HashSet<&str> = d.color_groups.iter().map(|g| g.name.as_str()).collect();
            let mut free: HashSet<&str> = d.swatches.iter().filter(|w| !w.locked).map(|w| w.name.as_str()).collect();
            for n in d.color_groups.iter().flat_map(|g| &g.swatches) {
                free.remove(n.as_str());
            }
            for g in &src.groups {
                if g.swatches.is_empty() && came.is_none() && !here.contains(g.name.as_str()) {
                    incoming.push((g.name.clone(), Vec::new()));
                }
                if !g.swatches.iter().any(|n| wanted.contains(n)) {
                    continue;
                }
                let members = g.swatches.iter().filter(|n| came.as_ref().is_none_or(|c| c.contains(*n)));
                let members: Vec<String> = members.map(|n| out.renamed.get(n).unwrap_or(n)).filter(|n| free.remove(n.as_str())).cloned().collect();
                if !members.is_empty() {
                    incoming.push((g.name.clone(), members));
                }
            }
        }
        out.groups = d.swatch_list().adopt_groups(incoming);
    }
    out
}

/// `names` and everything they are made from in `swatches`.
fn with_references(swatches: &[Swatch], names: &BTreeSet<String>) -> HashSet<String> {
    let by_name: HashMap<&str, &Swatch> = swatches.iter().map(|w| (w.name.as_str(), w)).collect();
    let mut out = HashSet::new();
    let mut todo: Vec<String> = names.iter().cloned().collect();
    while let Some(name) = todo.pop() {
        if let Some(w) = by_name.get(name.as_str())
            && out.insert(name)
        {
            todo.extend(w.references());
        }
    }
    out
}

/// This document's colours as a swatch exchange file stores them, to tell that a colour of a file is
/// one of them although its last digits changed in the file.
struct Stored {
    /// By the name without its number ("Red" for "Red 2"), and by the whole name.
    colors: HashMap<String, Vec<(String, SwatchValue)>>,
    specials: HashSet<String>,
    names: HashSet<String>,
}

/// `name` without the number a clash gave it.
fn unnumbered(name: &str) -> Option<&str> {
    let (base, number) = name.rsplit_once(' ')?;
    (!number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())).then_some(base)
}

impl Stored {
    fn new(d: &Document) -> Self {
        let mut colors: HashMap<String, Vec<(String, SwatchValue)>> = HashMap::new();
        for w in d.swatches.iter().filter(|w| w.is_base_color()) {
            for key in [Some(w.name.as_str()), unnumbered(&w.name)].into_iter().flatten() {
                colors.entry(key.to_string()).or_default().push((w.name.clone(), w.value.clone()));
            }
        }
        Stored {
            colors,
            specials: d.swatches.iter().filter(|w| w.locked).map(|w| w.name.clone()).collect(),
            names: d.swatches.iter().map(|w| w.name.clone()).collect(),
        }
    }

    /// The colour here that the file stores as `w`, a colour of a file: of its name, else of its name with
    /// a number.
    fn alike(&self, w: &Swatch) -> Option<&(String, SwatchValue)> {
        let here = self.colors.get(&w.name)?;
        let mut same = here.iter().filter(|(_, value)| match value {
            SwatchValue::Color { color, color_type } => SwatchValue::Color { color: ase::as_stored(*color), color_type: *color_type } == w.value,
            _ => false,
        });
        let first = same.next()?;
        if first.0 == w.name { Some(first) } else { same.find(|(name, _)| *name == w.name).or(Some(first)) }
    }

    /// Gives `w` the exact value of the colour here that the file stores as it.
    fn settle(&self, w: &mut Swatch) {
        if let Some((_, value)) = self.alike(w) {
            w.value = value.clone();
        }
    }

    /// The name a colour of a file gets that has the name of a special swatch without being it.
    /// `taken` are the file's names.
    fn beside_special(&self, w: &Swatch, taken: &HashSet<String>) -> Option<String> {
        if !self.specials.contains(&w.name) {
            return None;
        }
        let same = self.colors.get(&w.name).into_iter().flatten().filter(|(_, value)| *value == w.value).map(|(name, _)| name);
        let same: Vec<&String> = same.collect();
        if same.contains(&&w.name) {
            return None;
        }
        let here = same.into_iter().find(|n| !taken.contains(*n)).cloned();
        Some(here.unwrap_or_else(|| super::Styles::unique_name(|n| self.names.contains(n) || taken.contains(n), &w.name)))
    }
}

/// `names`: the strings of an optional list.
fn list_param(id: &str, p: &Value, key: &str) -> Result<Option<Vec<String>>> {
    let Some(v) = p.get(key).filter(|v| !v.is_null()) else { return Ok(None) };
    let strings = || bad(id, format!("{key} must be a list of names"));
    v.as_array().ok_or_else(strings)?.iter().map(|n| n.as_str().map(str::to_string).ok_or_else(strings)).collect::<Result<_>>().map(Some)
}

fn bool_param(id: &str, p: &Value, key: &str, default: bool) -> Result<bool> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v.as_bool().ok_or_else(|| bad(id, format!("{key} must be true or false"))),
    }
}

fn load(s: &mut Session, p: &Value) -> Result<Value> {
    // On a copy first: a load that changes nothing leaves no undo step.
    let before = s.doc()?.doc.clone();
    let mut there: Document = (*before).clone();
    let done = load_into(&mut there, p)?;
    if there.swatches != before.swatches || there.color_groups != before.color_groups {
        s.edit(|d, _| {
            *d = there;
            Ok(())
        })?;
    }
    Ok(done)
}

/// `swatch.load` on `d`: a document, or one that holds the swatches new documents start with.
pub(super) fn load_into(d: &mut Document, p: &Value) -> Result<Value> {
    const ID: &str = "swatch.load";
    let names = list_param(ID, p, "names")?;
    let (groups, replace) = (bool_param(ID, p, "groups", true)?, bool_param(ID, p, "replace", false)?);
    if names.as_ref().is_some_and(Vec::is_empty) {
        return Err(bad(ID, "give at least one name"));
    }
    let src = read_source(ID, p)?;
    let names: Option<BTreeSet<String>> = names.map(|n| n.into_iter().collect());
    if let Some(names) = &names {
        let offered: HashSet<String> = src.offered().into_iter().collect();
        if let Some(n) = names.iter().find(|n| !offered.contains(*n)) {
            return Err(bad(ID, format!("no swatch `{n}` in the file")));
        }
    }
    let done = bring(d, &src, names.as_ref(), groups, replace);
    Ok(json!({
        "added": done.added.len(),
        "reused": done.reused.len(),
        "replaced": done.replaced.len(),
        "renamed": done.renamed,
        "groups": done.groups,
        "names": done.added,
        "skipped": src.skipped_json(),
        "warnings": src.warnings,
        "file": src.file,
    }))
}

fn read(s: &mut Session, p: &Value) -> Result<Value> {
    read_for(&s.doc()?.doc, p)
}

/// `swatch.read` for `d`, as [`load_into`].
pub(super) fn read_for(d: &Document, p: &Value) -> Result<Value> {
    let src = read_source("swatch.read", p)?;
    let mut there = d.clone();
    let done = bring(&mut there, &src, None, false, false);
    let added: HashSet<&str> = done.added.iter().map(String::as_str).collect();
    let by_name: HashMap<&str, &Swatch> = src.swatches.iter().map(|w| (w.name.as_str(), w)).collect();
    let offered = src.offered();
    let listed: HashSet<&str> = offered.iter().map(String::as_str).collect();
    let grouped: HashSet<&str> = src.groups.iter().flat_map(|g| g.swatches.iter().map(String::as_str)).collect();

    let row = |name: &str, group: Option<&str>| {
        let w = by_name.get(name)?;
        let here = done.renamed.get(name).map_or(name, String::as_str);
        let status = match (added.contains(here), here == name) {
            (false, _) => "same",
            (true, true) => "new",
            (true, false) => "renamed",
        };
        let mut row = json!({"name": name, "kind": kind_id(w), "status": status});
        if let Some(mode) = mode_id(w, &by_name) {
            row["mode"] = json!(mode);
        }
        if let Some(group) = group {
            row["group"] = json!(group);
        }
        if here != name {
            row["as"] = json!(here);
        }
        let uses: BTreeSet<String> = w.references().into_iter().filter(|n| listed.contains(n.as_str())).collect();
        if !uses.is_empty() {
            row["uses"] = json!(uses);
        }
        Some(row)
    };
    let loose = offered.iter().filter(|n| !grouped.contains(n.as_str())).filter_map(|n| row(n, None));
    let in_groups = src.groups.iter().flat_map(|g| g.swatches.iter().filter_map(|n| row(n, Some(&g.name))));
    let swatches: Vec<Value> = loose.chain(in_groups).collect();
    let groups: Vec<Value> = src.groups.iter().map(|g| json!({"name": g.name, "members": g.swatches})).collect();
    Ok(json!({
        "kind": src.kind.id(),
        "file": src.file,
        "swatches": swatches,
        "groups": groups,
        "skipped": src.skipped_json(),
        "warnings": src.warnings,
    }))
}

fn kind_id(w: &Swatch) -> &'static str {
    match w.kind() {
        SwatchKind::Spot => "spot",
        SwatchKind::Tint => "tint",
        SwatchKind::Gradient(_) => "gradient",
        SwatchKind::MixedInk => "mixedInk",
        _ => "process",
    }
}

/// The colour model of `w`; a tint has its base's.
fn mode_id(w: &Swatch, swatches: &HashMap<&str, &Swatch>) -> Option<&'static str> {
    let mut w = w;
    for _ in 0..=designcraft_color::swatch::MAX_TINT_DEPTH {
        if let SwatchValue::Tint { base, .. } = &w.value {
            w = swatches.get(base.as_str())?;
        }
    }
    match w.mode(&[])? {
        SwatchMode::Cmyk => Some("cmyk"),
        SwatchMode::Rgb => Some("rgb"),
        SwatchMode::Gray => Some("gray"),
        SwatchMode::Lab => Some("lab"),
        _ => None,
    }
}

/// The swatches a save writes, in the Swatches panel's order.
#[derive(Default)]
struct Chosen {
    file: AseFile,
    saved: usize,
    /// (name, why it isn't written)
    skipped: Vec<(String, &'static str)>,
}

impl Chosen {
    /// `w` as a file holds it. Special swatches and unnamed colours are left out without a word: every
    /// document has them.
    fn take(&mut self, w: &Swatch) -> Option<Swatch> {
        if w.locked || w.hidden || w.is_special() {
            return None;
        }
        let why = match w.value {
            SwatchValue::Color { .. } => {
                self.saved += 1;
                return Some(w.clone());
            }
            SwatchValue::Tint { .. } => "a tint can't be stored in a swatch exchange file",
            SwatchValue::Gradient { .. } => "a gradient can't be stored in a swatch exchange file",
            SwatchValue::None | SwatchValue::Paper { .. } | SwatchValue::Registration => return None,
        };
        self.skipped.push((w.name.clone(), why));
        None
    }
}

/// The swatches of `d` to save: `names` and the ones in `groups`, or all when neither is given.
fn choose(d: &Document, names: Option<&[String]>, groups: Option<&[String]>, flat: bool) -> Chosen {
    let all = names.is_none() && groups.is_none();
    let names: HashSet<&str> = names.unwrap_or_default().iter().map(String::as_str).collect();
    let groups: HashSet<&str> = groups.unwrap_or_default().iter().map(String::as_str).collect();
    let by_name: HashMap<&str, &Swatch> = d.swatches.iter().rev().map(|w| (w.name.as_str(), w)).collect();
    let mut out = Chosen::default();

    let mut grouped: HashSet<&str> = HashSet::new();
    let members: Vec<Vec<&Swatch>> = d
        .color_groups
        .iter()
        .map(|g| g.swatches.iter().filter(|n| grouped.insert(n.as_str())).filter_map(|n| by_name.get(n.as_str()).copied()).collect())
        .collect();
    for w in d.swatches.iter().filter(|w| !grouped.contains(w.name.as_str()) && (all || names.contains(w.name.as_str()))) {
        let w = out.take(w);
        out.file.loose.extend(w);
    }
    for (g, members) in d.color_groups.iter().zip(members) {
        let whole = all || groups.contains(g.name.as_str());
        let swatches: Vec<Swatch> = members.into_iter().filter(|w| whole || names.contains(w.name.as_str())).filter_map(|w| out.take(w)).collect();
        if flat {
            out.file.loose.extend(swatches);
        } else if whole || !swatches.is_empty() {
            out.file.groups.push(AseGroup { name: g.name.clone(), swatches });
        }
    }

    let unknown = names.iter().filter(|n| !by_name.contains_key(*n)).map(|n| (n.to_string(), "this document has no such swatch"));
    let here: HashSet<&str> = d.color_groups.iter().map(|g| g.name.as_str()).collect();
    let no_group = groups.iter().filter(|n| !here.contains(*n)).map(|n| (n.to_string(), "this document has no such color group"));
    let mut unknown: Vec<(String, &'static str)> = unknown.chain(no_group).collect();
    unknown.sort_unstable();
    out.skipped.extend(unknown);
    out
}

fn save(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "swatch.save";
    let (names, groups) = (list_param(ID, p, "names")?, list_param(ID, p, "groups")?);
    let chosen = choose(&s.doc()?.doc, names.as_deref(), groups.as_deref(), bool_param(ID, p, "flat", false)?);
    if chosen.saved == 0 {
        return Err(bad(ID, "nothing to save: tints, gradients and special swatches can't be stored in a swatch exchange file"));
    }
    let bytes = ase::write(&chosen.file).map_err(|e| bad(ID, e))?;
    let groups: Vec<&str> = chosen.file.groups.iter().map(|g| g.name.as_str()).collect();
    let skipped: Vec<Value> = chosen.skipped.iter().map(|(name, reason)| json!({"name": name, "reason": reason})).collect();
    let mut out = json!({"saved": chosen.saved, "groups": groups, "skipped": skipped});
    match str_param(p, "path") {
        Some(path) => {
            let path = if std::path::Path::new(path).extension().is_none() { format!("{path}.ase") } else { path.to_string() };
            crate::io::write_file(&path, &bytes).map_err(|e| bad(ID, format!("can't write {e}")))?;
            out["path"] = json!(path);
            out["bytes"] = json!(bytes.len());
        }
        None => out["base64"] = json!(crate::cmd::file::base64_encode(&bytes)),
    }
    Ok(out)
}
