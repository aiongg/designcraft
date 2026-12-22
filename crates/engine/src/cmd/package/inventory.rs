//! `package.inventory`: the fonts, links and inks a package would hold, with what matters for
//! output, for the Package dialog and for automation.

use serde_json::{Value, json};

use super::content::Used;
use super::job::{PlacedFonts, linked_assets};
use super::options::Contents;
use super::{INVENTORY as CMD, fonts};
use crate::cmd::LinkListChecks;
use crate::cmd::preflight::{Issue, Resolved, Scope, counts, full_check_with, in_window};
use crate::{Result, Session};
use designcraft_compose::Cache;
use designcraft_doc::{AssetId, Document, Intent};
use std::path::Path;

/// What the inventory of one document holds.
pub(in crate::cmd) struct Found {
    pub(in crate::cmd) fonts: Vec<Value>,
    pub(in crate::cmd) links: Vec<Value>,
    pub(in crate::cmd) inks: Vec<Value>,
    pub(in crate::cmd) issues: std::result::Result<Vec<Issue>, String>,
}

/// The kind of file a row of `links.list` is of.
fn kind(row: &Value, mime: &str) -> &'static str {
    let name = row["path"].as_str().or(row["name"].as_str()).unwrap_or("");
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    if !row["story"].is_null() {
        "text"
    } else if mime == "application/pdf" {
        "pdf"
    } else if mime.starts_with("video/") || mime.starts_with("audio/") {
        "media"
    } else if matches!(ext.as_deref(), Some("designcraft" | "idml" | "indd")) {
        "document"
    } else {
        "graphic"
    }
}

/// Looks through `d`, whose file is `path`; `rows` are its rows of `links.list`.
pub(in crate::cmd) fn look(
    d: &Document,
    cache: &Cache,
    path: Option<&Path>,
    rows: Vec<Value>,
    checks: &mut LinkListChecks,
    (profile, scope): (&Resolved, Scope),
    contents: Contents,
) -> Found {
    let used = Used::of(d, contents.include_hidden);
    let placed = PlacedFonts::of(d, &used, checks);
    let fonts = fonts::rows(d, cache, &used, &placed.names, contents.copy_fonts).iter().map(fonts::FontRow::json).collect();
    let copied = if contents.copy_links { linked_assets(d, &used.assets) } else { Vec::new() };
    let links = rows
        .into_iter()
        .map(|row| {
            let asset = row["asset"].as_u64().map(AssetId).and_then(|id| d.assets.get(&id));
            let facts = asset.and_then(|a| checks.facts(a));
            let space = facts.as_ref().map(|f| f.space).unwrap_or_default().id();
            // Pixels in RGB don't separate as the person at the screen sees them.
            let rgb = space == "rgb" && facts.is_some_and(|f| f.raster) && d.settings.intent == Intent::Print;
            let status = row["status"].clone();
            let unsure = placed.unsure_of(&row);
            let use_at = |key: &str| row["uses"].as_array().and_then(|u| u.iter().map(|u| &u[key]).find(|p| !p.is_null())).cloned();
            json!({
                "asset": row["asset"], "story": row["story"], "name": row["name"], "path": row["path"],
                "page": use_at("page"), "pageIndex": use_at("pageIndex"), "kind": kind(&row, asset.map_or("", |a| a.mime.as_str())),
                "colorSpace": space, "rgbInPrint": rgb, "fontsUnsure": unsure,
                "problem": rgb || unsure || status == "missing" || status == "modified", "status": status,
                "copy": asset.is_some_and(|a| copied.contains(&a.id)),
            })
        })
        .collect();
    let list = crate::cmd::style::ink_list_json(d);
    let all = list["allToProcess"] == true;
    let ink = |i: &Value| {
        let process = i["kind"] == "process";
        json!({"name": i["name"], "kind": if process { "process" } else { "spot" }, "toProcess": !process && (all || i["process"] == true)})
    };
    let inks = list["inks"].as_array().map(|inks| inks.iter().map(ink).collect()).unwrap_or_default();
    let issues = full_check_with(d, cache, path, &profile.profile, scope, checks).map_err(|e| e.to_string());
    Found { fonts, links, inks, issues }
}

/// The preflight part of the answer.
pub(in crate::cmd) fn preflight_json(issues: &std::result::Result<Vec<Issue>, String>, profile: &Resolved) -> Value {
    match issues {
        Ok(issues) => {
            let (errors, warnings) = counts(issues);
            json!({"errors": errors, "warnings": warnings, "profile": profile.name})
        }
        Err(why) => json!({"errors": null, "warnings": null, "profile": profile.name, "error": why}),
    }
}

/// The inventory of the active document.
pub(super) fn active(s: &mut Session, p: &Value) -> Result<Value> {
    let contents = Contents::read(CMD, p)?;
    let rows = s.execute("links.list", &json!({}))?.as_array().cloned().unwrap_or_default();
    let mut checks = std::mem::take(&mut s.link_checks);
    let found = s.doc().map(|st| {
        let (cache, profile) = (Cache::over(std::sync::Arc::clone(&s.cache)), in_window(s, st));
        let path = st.path.as_deref().map(Path::new);
        let found = look(&st.doc, &cache, path, rows, &mut checks, (&profile, s.prefs.preflight.scope()), contents);
        json!({
            "scope": "document", "documents": [{"file": st.path, "title": st.title()}],
            "fonts": found.fonts, "links": found.links, "inks": found.inks, "preflight": preflight_json(&found.issues, &profile),
        })
    });
    s.link_checks = checks;
    found
}
