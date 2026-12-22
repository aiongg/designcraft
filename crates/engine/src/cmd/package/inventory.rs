//! `package.inventory`: the fonts, links and inks a package would hold, with what matters for
//! output, for the Package dialog and for automation.

use serde_json::{Value, json};

use super::content::Used;
use super::job::{Held, OpenDocument, PlacedFonts, linked_assets};
use super::options::Contents;
use super::progress::{CANCELLED, Progress, Step};
use super::{INVENTORY as CMD, fonts};
use crate::cmd::preflight::{Issue, Profiles, Resolved, Scope, counts, full_check_with};
use crate::cmd::{LinkListChecks, list_document_links};
use crate::file_access::AutomationRoots;
use crate::{EngineError, Result, Session};
use designcraft_compose::Cache;
use designcraft_doc::{AssetId, Document, Intent, UserDictionaries};
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

/// What the inventory of one document holds.
struct Found {
    fonts: Vec<Value>,
    links: Vec<Value>,
    inks: Vec<Value>,
    issues: std::result::Result<Vec<Issue>, String>,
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
fn look(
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
fn preflight_json(issues: &std::result::Result<Vec<Issue>, String>, profile: &Resolved) -> Value {
    match issues {
        Ok(issues) => {
            let (errors, warnings) = counts(issues);
            json!({"errors": errors, "warnings": warnings, "profile": profile.name})
        }
        Err(why) => json!({"errors": null, "warnings": null, "profile": profile.name, "error": why}),
    }
}

/// A document an inventory is of.
pub(in crate::cmd) struct Listed {
    /// Its first place in the book.
    pub(in crate::cmd) index: Option<usize>,
    pub(in crate::cmd) file: Option<String>,
    pub(in crate::cmd) title: String,
    pub(in crate::cmd) held: Held,
}

/// An inventory to make.
pub struct InventoryJob {
    /// document, book or selection.
    scope: &'static str,
    contents: Contents,
    documents: Vec<Listed>,
    profiles: Profiles,
    check: Scope,
    dictionaries: Arc<UserDictionaries>,
    roots: Option<Arc<AutomationRoots>>,
    checks: LinkListChecks,
}

impl InventoryJob {
    pub(in crate::cmd) fn new(s: &Session, scope: &'static str, contents: Contents, documents: Vec<Listed>) -> Self {
        InventoryJob {
            scope,
            contents,
            documents,
            profiles: Profiles::of(s),
            check: s.prefs.preflight.scope(),
            dictionaries: Arc::clone(s.user_dictionaries()),
            roots: crate::file_access::current(),
            checks: LinkListChecks::default(),
        }
    }

    pub(super) fn of_active(s: &Session, p: &Value) -> Result<Self> {
        let (contents, st) = (Contents::read(CMD, p)?, s.doc()?);
        let held = Held::Open(Box::new(OpenDocument::of(s, st)));
        Ok(Self::new(s, "document", contents, vec![Listed { index: None, file: st.path.clone(), title: st.title(), held }]))
    }

    /// With what an earlier check remembers of the linked files, so that unchanged ones aren't read again.
    pub fn knowing(self, checks: LinkListChecks) -> Self {
        InventoryJob { checks, ..self }
    }

    /// Looks through the documents → the inventory, and what is remembered of the linked files now.
    pub fn run(self, progress: &Progress) -> (Result<Value>, LinkListChecks) {
        let InventoryJob { scope, contents, documents, profiles, check, dictionaries, roots, mut checks } = self;
        let made = crate::file_access::confine(roots.as_ref(), || {
            let in_book = scope != "document";
            let (mut listed, mut fonts, mut links, mut inks) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            let (mut errors, mut warnings, mut names, mut unchecked) = (0u64, 0u64, Vec::new(), Vec::new());
            let (mut seen_inks, mut last) = (HashSet::new(), Value::Null);
            for Listed { index, file, title, held } in documents {
                progress.document(in_book.then(|| title.clone()));
                progress.step(Step::Preparing)?;
                let open = matches!(held, Held::Open(_));
                let failed = |e: EngineError| if in_book { EngineError::Other(format!("{title}: {e}")) } else { e };
                let opened = held.open(&dictionaries, &profiles).map_err(failed)?;
                let path = opened.path.as_deref().map(Path::new);
                let rows = list_document_links(&opened.doc, &opened.cache, path, &mut checks, &progress.cancel);
                let rows = rows.ok_or_else(|| EngineError::Other(CANCELLED.into()))?;
                let found = look(&opened.doc, &opened.cache, path, rows, &mut checks, (&opened.profile, check), contents);
                let of_document = |mut row: Value| {
                    if let Some(index) = index {
                        row["document"] = json!(index);
                    }
                    row
                };
                fonts.extend(found.fonts.into_iter().map(of_document));
                links.extend(found.links.into_iter().map(of_document));
                inks.extend(found.inks.into_iter().filter(|ink| seen_inks.insert((ink["name"].to_string(), ink["toProcess"] == true))));
                last = preflight_json(&found.issues, &opened.profile);
                errors += last["errors"].as_u64().unwrap_or(0);
                warnings += last["warnings"].as_u64().unwrap_or(0);
                if found.issues.is_err() {
                    unchecked.push(title.clone());
                }
                if !names.contains(&opened.profile.name) {
                    names.push(opened.profile.name.clone());
                }
                let mut row = json!({"file": file, "title": title});
                if in_book {
                    (row["index"], row["open"], row["preflight"]) = (json!(index), json!(open), last.clone());
                }
                listed.push(row);
            }
            progress.go_on()?;
            let preflight =
                if in_book { json!({"errors": errors, "warnings": warnings, "profile": names.join(", "), "unchecked": unchecked}) } else { last };
            Ok(json!({"scope": scope, "documents": listed, "fonts": fonts, "links": links, "inks": inks, "preflight": preflight}))
        });
        (made, checks)
    }
}
