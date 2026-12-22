//! File › Package and Links › Copy Links To: gather a document with the files it uses.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{CommandSpec, bad, cmd, has_doc, str_param};
use crate::{EngineError, Result, Session};
use designcraft_compose::ComposedStory;
use designcraft_doc::{AssetId, Document, Fingerprint, LinkedSource, Storage};
use designcraft_fonts::{FaceRef, FontFace, FontSource};
use serde_json::{Value, json};

mod names;
mod output;

pub(super) use names::safe_component;
use names::{Taken, font_file_name, link_name, unique_name};
use output::{OutputRoot, path_error};

/// The folder of a package that holds the files its document places.
const LINKS_FOLDER: &str = "Links";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            noundo "file.package",
            "Package…",
            ["File"],
            None,
            "{dir: folder to create, preflight?: off (default)|warn|block (check the document first with its preflight profile: warn adds a warning that counts the errors and warnings, block writes nothing when there are errors), idml?: true, pdf?: false|true|{…options of file.exportPdf, pageNumbering?, preset? and useDocumentSettings? included (the document's sections and stored PDF export settings)}, instructions?: text} — the document (its placed files relinked to Links/), Links/, the font files that draw its text in Document Fonts/ (fallback fonts included; unless their licence restricts it), an IDML copy (linking the files in Links/, nothing embedded), an optional PDF and a report → {dir, files, report, warnings: link, IDML and PDF export warnings (the IDML copy's include settings it can't hold, such as those of inks without a swatch), and each Bounding Box crop of a PDF that can't be read, which the IDML copy writes with only its size}",
            has_doc,
            package
        ),
        cmd!(
            "links.copyTo",
            "Copy Link(s) To…",
            [],
            None,
            "{dir, assets?: [asset ids] (default: all)} — write the placed files to `dir` and relink to the copies → {copied, files: [path]}",
            has_doc,
            copy_links
        ),
    ]
}

fn package_output_path(dir: &Path, title: &str, extension: &str) -> Result<PathBuf> {
    let path = dir.join(format!("{title}.{extension}"));
    if path.parent() != Some(dir) {
        return Err(bad("file.package", "an output filename would be outside the selected directory"));
    }
    Ok(path)
}

/// Write each asset's bytes into `dir`; returns the relinked document and the paths written.
/// `relative_to` names the folder `dir` is, beside the saved document: the links then read
/// `Links/logo.png`, so a package holds no path from the machine that made it (#340). `None` links
/// the copies by their full paths (Links › Copy Link(s) To, which relinks the open document).
fn write_links(
    d: &Document,
    root: &OutputRoot,
    dir: &Path,
    only: Option<&[AssetId]>,
    relative_to: Option<&str>,
) -> Result<(Document, Vec<PathBuf>, Vec<String>)> {
    root.validate_directory(dir)?;
    let mut out = d.clone();
    let mut taken = Taken::default();
    let mut written = Vec::new();
    let mut warnings = Vec::new();
    // Only files something places; the saved document leaves the others out.
    let ids = d.used_assets();
    for id in ids {
        if only.is_some_and(|o| !o.contains(&id)) {
            continue;
        }
        let Some(a) = d.assets.get(&id) else { continue };
        // A document profile's ICC bytes stay embedded in the packaged document.
        if a.is_icc_profile() {
            continue;
        }
        // A missing link has no bytes: an empty file under its name would read as present, so it
        // keeps its old (missing) path instead.
        // Bytes that can't be had are left like a missing link.
        // A changed file is copied as it is on disk now, with a warning.
        let Some((bytes, modified)) = a.data.load_for_output().ok().filter(|(b, _)| !b.is_empty()) else {
            continue;
        };
        if modified {
            warnings.push(format!("the linked file `{}` has changed; the file on disk is copied", a.name));
        }
        let name = link_name(a.link.as_deref().unwrap_or(&a.name), id, &mut taken);
        let path = dir.join(&name);
        root.write(&path, bytes.as_slice())?;
        // `dir` may be relative; links are read from the document, not from where this ran.
        let mut full = std::path::absolute(&path).map_err(|e| path_error(&path, e))?;
        // A `..` left in it (Unix) was taken through any link before it when the file was
        // written, but may be taken by name when the link is read: store where the copy is.
        if full.components().any(|c| c == std::path::Component::ParentDir) {
            full = std::fs::canonicalize(dir).map_err(|e| path_error(dir, e))?.join(&name);
        }
        let mut na = (**a).clone();
        let link = match relative_to {
            Some(folder) => format!("{folder}/{name}"),
            None => full.to_string_lossy().to_string(),
        };
        // The copy is the linked file now, and the original's size and time say nothing of it.
        // Its own are too recent to vouch for it yet: the first check compares the bytes and
        // keeps them (`remember_link_files`).
        if na.storage == Storage::Linked {
            // A linked original stays a link, to its copy, told by its hash until then. Its
            // bytes are read from the copy (by its full path: the package's document reads its
            // copies once opened beside them).
            let hash = crate::asset_io::content_hash(&bytes);
            let fingerprint = Fingerprint { size: bytes.len() as u64, mtime: super::links::UNVERIFIED_MTIME };
            na.link_relative = relative_to.map(|_| link.clone());
            na.link_hash = Some(hash.clone());
            na.set_link(Some(link), Some(fingerprint));
            na.data = na.data.with_source(LinkedSource {
                path: full.to_string_lossy().into_owned(),
                relative: None,
                document: None,
                len: fingerprint.size,
                fingerprint: Some(fingerprint),
                hash: Some(hash),
            });
        } else {
            na.set_link(Some(link), None);
        }
        out.assets.insert(id, Arc::new(na));
        written.push(path);
    }
    Ok((out, written, warnings))
}

/// Copy the font file of `face` into `dir` (created when first needed) unless its licence
/// restricts it or it is already there (`copied`: the source files copied) → what the package
/// report adds after the font's name (nothing when copied).
fn copy_font(root: &OutputRoot, face: &FontFace, dir: &Path, copied: &mut Vec<PathBuf>, taken: &mut Taken, files: &mut Vec<PathBuf>) -> String {
    let from = match &face.source {
        FontSource::Bundled => return " — included with DesignCraft".into(),
        FontSource::Memory => return " — not copied: no font file".into(),
        FontSource::Installed(p) | FontSource::Document(p) => p.clone(),
        // Named by its path in what was handed over: a key and a file name here, not a file to read.
        FontSource::DocumentContents(name) => PathBuf::from(name),
    };
    if face.restricted_licence() {
        return " — not copied: its licence doesn't allow it".into();
    }
    if copied.contains(&from) {
        return String::new();
    }
    // A document's font file is read under the automation roots in force now; installed fonts
    // are the system's, outside any root.
    if matches!(face.source, FontSource::Document(_))
        && let Err(e) = crate::file_access::check_read(&from)
    {
        return format!(" — not copied: {e}");
    }
    let name = safe_component(&from.file_name().map(|n| n.to_string_lossy()).unwrap_or_default(), "font");
    let to = dir.join(unique_name(font_file_name(name, face.data()), taken));
    // A font handed over as contents is written from them; a font file is copied, keeping its
    // permissions.
    let written = root.validate_directory(dir).and_then(|_| match &face.source {
        FontSource::DocumentContents(_) => root.write(&to, face.data()),
        _ => root.copy(&from, face.data(), &to),
    });
    match written {
        Ok(()) => {
            copied.push(from);
            files.push(to);
            String::new()
        }
        Err(e) => format!(" — not copied: {e}"),
    }
}

/// Add the faces that draw the visible glyphs of `cs` (table cells and footnotes included) to
/// `out`, each once.
fn drawn_faces(cs: &ComposedStory, depth: usize, out: &mut Vec<FaceRef>) {
    // Cells and footnotes hold composed stories of their own; tables nest only so deep.
    if depth > 16 {
        return;
    }
    for f in &cs.frames {
        for g in f.lines.iter().flat_map(|l| &l.glyphs).filter(|g| g.visible) {
            if !out.iter().any(|o| o.id() == g.face.id()) {
                out.push(g.face);
            }
        }
        for c in f.tables.iter().flat_map(|t| &t.cells) {
            drawn_faces(&c.text, depth + 1, out);
        }
        for n in &f.notes {
            drawn_faces(&n.text, depth + 1, out);
        }
    }
}

fn package(s: &mut Session, p: &Value) -> Result<Value> {
    let dir = PathBuf::from(str_param(p, "dir").ok_or_else(|| bad("file.package", "missing `dir`"))?);
    let st = s.doc()?;
    // The PDF: with the default settings, or with the options of a PDF preset, made as
    // file.exportPdf makes it. Read first, so that bad options write nothing.
    let pdf = match p.get("pdf") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => None,
        Some(Value::Bool(true)) => Some(json!({})),
        Some(o @ Value::Object(_)) => {
            // `pageNumbering`, `preset` and `useDocumentSettings` resolve here; the packaged copy has the document's
            // sections and stored settings.
            let o = super::export::effective_params_with(
                super::export::Stored::Document(&st.doc),
                "file.package",
                designcraft_doc::OutputKind::PdfExport,
                o,
            )?;
            super::export::check_pdf_options("file.exportPdf", &o, st.doc.page_count())?;
            Some(o)
        }
        Some(v) => return Err(bad("file.package", format!("`pdf` is true, false or PDF export options, not {v}"))),
    };
    if pdf.as_ref().is_some_and(|o| o.get("preflight").is_some_and(|v| !v.is_null())) {
        return Err(bad("file.package", "`preflight` goes beside `pdf`, not in it: it is about the whole package"));
    }
    let preflight = super::preflight::gate(s, "file.package", p)?;
    let st = s.doc()?;
    let root = OutputRoot::new(dir.clone())?;
    let display_title = st.doc.title.clone();
    let title = safe_component(&display_title, "Untitled");
    let fonts = s.execute("font.list", &json!({}))?;
    let links = s.execute("links.list", &json!({}))?;
    let pre = s.execute("preflight.run", &json!({})).unwrap_or(Value::Null);
    let mut d = s.doc()?.doc.clone();
    s.doc()?.preflight.stamp_shared(&mut d);
    let links_dir = root.child(LINKS_FOLDER)?;
    let (packed, mut files, mut warnings) = write_links(&d, &root, &links_dir, None, Some(LINKS_FOLDER))?;
    warnings.extend(preflight);
    let doc_path = package_output_path(&dir, &title, "designcraft")?;
    root.write(&doc_path, &super::to_bytes(&packed)?)?;
    files.insert(0, doc_path);
    // The font files, and what the report says about each font.
    let db = designcraft_fonts::FontDb::global().scoped(d.font_scope);
    let fonts_dir = root.child(designcraft_fonts::DOCUMENT_FONTS_FOLDER)?;
    let (mut copied, mut taken) = (Vec::new(), Taken::default());
    let (mut font_lines, mut named) = (Vec::new(), Vec::new());
    // Fonts only unused styles name are not in the document's text: not packaged or reported.
    for f in fonts.as_array().into_iter().flatten().filter(|f| f["inStylesOnly"] != true) {
        let (family, style) = (f["family"].as_str().unwrap_or(""), f["style"].as_str().unwrap_or(""));
        let missing = f["missing"].as_bool().unwrap_or(false) || f["styleMissing"].as_bool().unwrap_or(false);
        // A missing font's text is drawn in its substitute, which isn't a fallback font.
        let face = db.face(family, style);
        named.push(face.id());
        let note = if missing { " — MISSING".to_string() } else { copy_font(&root, &face, &fonts_dir, &mut copied, &mut taken, &mut files) };
        font_lines.push(format!("  {family} {style}{note}\n"));
    }
    // Fallback fonts: the faces that draw characters the named fonts lack.
    let mut drawn = Vec::new();
    for sid in d.stories.keys() {
        drawn_faces(&s.cache.get(&d, *sid, None), 0, &mut drawn);
    }
    drawn.retain(|f| !named.contains(&f.id()));
    drawn.sort_by(|a, b| (&a.family, &a.style).cmp(&(&b.family, &b.style)));
    let fallback_lines: Vec<String> = drawn
        .iter()
        .map(|f| format!("  {} {}{}\n", f.family, f.style, copy_font(&root, f, &fonts_dir, &mut copied, &mut taken, &mut files)))
        .collect();
    // The IDML copy links the placed files, so a per-placement PDF layer choice cannot travel in
    // it (an external-only IDML export rejects one for the same reason). Say so in the report
    // instead of leaving a silent difference between the package's copies.
    let mut idml_layer_note = "";
    if p.get("idml").and_then(Value::as_bool).unwrap_or(true) {
        let path = package_output_path(&dir, &title, "idml")?;
        // The images are in Links/ beside it: link them there, without embedded copies.
        let opts = designcraft_idml::ExportOptions { embed_images: false, ink_densities: super::interchange::idml_ink_densities(&packed) };
        // Bounding Box crops get the box they are drawn with, as Export IDML writes them.
        let (boxed, unread) = super::interchange::with_recorded_boxes(&packed);
        let (bytes, idml_warnings) = designcraft_idml::export_idml_report(&boxed, &opts);
        root.write(&path, &bytes)?;
        warnings.extend(unread);
        warnings.extend(idml_warnings);
        files.push(path);
        if super::interchange::has_applicable_pdf_layer_overrides(&packed) {
            idml_layer_note = "\nPlaced PDF layers\nThe IDML copy links the placed PDFs, so it shows their file defaults. The DesignCraft document keeps each placement's Object Layer Options choice.\n";
        }
    }
    if let Some(params) = pdf {
        let path = package_output_path(&dir, &title, "pdf")?;
        let pdf = super::export::pdf_report(&packed, &s.cache, &params)?;
        root.write(&path, &pdf.bytes)?;
        warnings.extend(pdf.warnings);
        files.push(path);
    }
    // The printing instructions first, as the form gave them; then the report: fonts (missing
    // first), links, preflight.
    let mut r = String::new();
    if let Some(t) = str_param(p, "instructions").filter(|t| !t.trim().is_empty()) {
        r += &format!("Instructions\n{t}\n\n");
    }
    r += &format!("Package report: {display_title}\n\n");
    r += "Fonts\n";
    r += &font_lines.concat();
    if !fallback_lines.is_empty() {
        r += "\nFallback fonts (for characters the fonts above lack)\n";
        r += &fallback_lines.concat();
    }
    r += "\nLinks\n";
    for l in links.as_array().into_iter().flatten() {
        r += &format!("  {} ({})\n", l["name"].as_str().unwrap_or(""), l["status"].as_str().unwrap_or(""));
    }
    r += idml_layer_note;
    if let Some(issues) = pre.get("issues").and_then(Value::as_array) {
        r += &format!("\nPreflight: {} issue(s)\n", issues.len());
        for i in issues {
            r += &format!("  {}\n", i.get("message").and_then(Value::as_str).unwrap_or(""));
        }
    }
    if !warnings.is_empty() {
        r += "\nWarnings\n";
        for warning in &warnings {
            r += &format!("  {warning}\n");
        }
    }
    let report = dir.join("Instructions.txt");
    root.write(&report, r.as_bytes())?;
    files.push(report);
    Ok(
        json!({"dir": dir.to_string_lossy(), "files": files.iter().map(|f| f.to_string_lossy().to_string()).collect::<Vec<_>>(), "report": r, "warnings": warnings}),
    )
}

fn copy_links(s: &mut Session, p: &Value) -> Result<Value> {
    let dir = PathBuf::from(str_param(p, "dir").ok_or_else(|| bad("links.copyTo", "missing `dir`"))?);
    let only: Option<Vec<AssetId>> = p.get("assets").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_u64).map(AssetId).collect());
    let d = s.doc()?.doc.clone();
    let root = OutputRoot::new(dir.clone())?;
    let (relinked, written, warnings) = write_links(&d, &root, &dir, only.as_deref(), None)?;
    s.edit(|doc, _| {
        doc.assets = relinked.assets;
        Ok(())
    })?;
    // The paths as well as the count: a caller that reports every file a run writes cannot
    // report files the command does not name, and `write_links` already knows them (#1214).
    Ok(json!({"copied": written.len(), "files": written.iter().map(|f| f.to_string_lossy().to_string()).collect::<Vec<_>>(), "warnings": warnings}))
}

#[cfg(test)]
mod tests;
