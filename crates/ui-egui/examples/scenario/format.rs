//! Scenario files: one TOML file per acceptance id, plus `_setups.toml` with the named setups of
//! its folder. The format is described in `scenarios/README.md`.

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub struct Scenario {
    pub id: String,
    pub title: String,
    pub features: Vec<String>,
    pub observed_by: Vec<String>,
    pub setup: Option<String>,
    pub steps: Vec<Value>,
    pub not_scriptable: Option<String>,
    pub differs_live: Option<String>,
    pub file: PathBuf,
}

impl Scenario {
    /// The package part of the id: `TBL-P05` of `TBL-P05-S01`.
    pub fn package(&self) -> String {
        match self.id.rsplit_once('-') {
            Some((pkg, s)) if s.starts_with('S') => pkg.to_string(),
            _ => self.id.clone(),
        }
    }
}

/// Named setups: each a list of steps.
pub type Setups = BTreeMap<String, Vec<Value>>;

/// The scenarios in `paths` (files, or folders whose `*.toml` files are read, `_setups.toml` as
/// the setups), sorted by id, and every folder's setups.
pub fn load(paths: &[PathBuf]) -> Result<(Vec<Scenario>, Setups), String> {
    let mut files = Vec::new();
    let mut setup_files = Vec::new();
    for p in paths {
        if p.is_dir() {
            let mut entries: Vec<PathBuf> = std::fs::read_dir(p)
                .map_err(|e| format!("{}: {e}", p.display()))?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|f| f.extension().is_some_and(|x| x == "toml"))
                .collect();
            entries.sort();
            for f in entries {
                if f.file_name().is_some_and(|n| n == "_setups.toml") {
                    setup_files.push(f);
                } else {
                    files.push(f);
                }
            }
        } else {
            let setups = p.parent().map(|d| d.join("_setups.toml")).filter(|f| f.is_file());
            setup_files.extend(setups);
            files.push(p.clone());
        }
    }
    setup_files.sort();
    setup_files.dedup();
    let mut setups = Setups::new();
    for f in &setup_files {
        let v = read_toml(f)?;
        let Value::Object(map) = v else { return Err(format!("{}: not a table", f.display())) };
        for (name, steps) in map {
            let Value::Array(steps) = steps else {
                return Err(format!("{}: setup `{name}` must be a list of steps ([[{name}]])", f.display()));
            };
            setups.insert(name, steps);
        }
    }
    let mut scenarios = files.iter().map(|f| parse(f)).collect::<Result<Vec<_>, _>>()?;
    scenarios.sort_by(|a, b| a.id.cmp(&b.id));
    Ok((scenarios, setups))
}

fn read_toml(f: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(f).map_err(|e| format!("{}: {e}", f.display()))?;
    let v: toml::Value = toml::from_str(&text).map_err(|e| format!("{}: {e}", f.display()))?;
    serde_json::to_value(v).map_err(|e| format!("{}: {e}", f.display()))
}

fn parse(f: &Path) -> Result<Scenario, String> {
    let v = read_toml(f)?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let list = |k: &str| match v.get(k) {
        Some(Value::String(one)) => vec![one.clone()],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        _ => vec![],
    };
    let id = s("id").ok_or_else(|| format!("{}: missing `id`", f.display()))?;
    let steps = match v.get("step") {
        Some(Value::Array(a)) => a.clone(),
        None => vec![],
        Some(_) => return Err(format!("{}: `step` must be a list of tables ([[step]])", f.display())),
    };
    Ok(Scenario {
        title: s("title").unwrap_or_default(),
        features: list("features"),
        observed_by: list("observed_by"),
        setup: s("setup"),
        steps,
        not_scriptable: s("not_scriptable"),
        differs_live: s("differs_live"),
        file: f.to_path_buf(),
        id,
    })
}
