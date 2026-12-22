//! Making a package. [`begin`] and [`crate::cmd::book::package`] take what it needs out of the
//! session, so the work can go on on another thread; [`PackageJob::run`] does it.
//!
//! Everything is written into a staging folder ([`super::staging`]). A document at a time is read,
//! looked through and written; only then does the package take its place.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use designcraft_compose::Cache;
use designcraft_doc::{AssetId, ComposeUsing, Document, OutputKind, Unavailable, UserDictionaries};
use serde_json::{Value, json};

use super::LINKS_FOLDER;
use super::component::safe_component;
use super::content::Used;
use super::fonts::{self, FontCopies, FontRow};
use super::guard::{Guard, InUse};
use super::links::{LinkCopies, Relink, content_of};
use super::names::{Taken, unique_base, unique_name};
use super::options::Options;
use super::progress::{Progress, Step};
use super::report::{LinkLine, Report, Section, document_facts, print_settings};
use super::staging::{Destination, Staging, is_there};
use crate::cmd::book::preflight::BookGate;
use crate::cmd::export::{PresetUse, missing_links};
use crate::cmd::links::embedded_copy;
use crate::cmd::links::followed::followed_files;
use crate::cmd::preflight::{Profiles, Resolved, Scope, full_check_with};
use crate::cmd::{LinkListChecks, export, list_document_links, preflight, spelling};
use crate::file_access::AutomationRoots;
use crate::{DocState, EngineError, FontScope, Result, Session};

pub(super) const CMD: &str = "file.package";

/// One document of a package.
pub(in crate::cmd) struct Member {
    /// The name it is shown by.
    pub(in crate::cmd) name: String,
    /// The name of its files, without extension, before other members' names are looked at.
    pub(in crate::cmd) base: String,
    pub(in crate::cmd) held: Held,
}

impl Member {
    /// Its file, which tells it from another member of its name; its name while it has none.
    fn original(&self) -> String {
        let file = match &self.held {
            Held::Open(open) => open.path.clone(),
            Held::File(file) => Some(file.clone()),
        };
        file.unwrap_or_else(|| self.name.clone())
    }
}

/// Where a document of a package comes from.
pub(in crate::cmd) enum Held {
    /// Open in the session: as it is in its window.
    Open(Box<OpenDocument>),
    /// A closed member of a book.
    File(String),
}

/// A document ready to be looked through.
pub(super) struct Opened {
    pub(super) doc: Arc<Document>,
    pub(super) path: Option<String>,
    pub(super) cache: Arc<Cache>,
    /// Keeps the document's own fonts loaded.
    pub(super) fonts: Option<Arc<FontScope>>,
    pub(super) profile: Resolved,
    unsaved: bool,
}

impl Held {
    /// Reads a closed document's file.
    pub(super) fn open(self, dictionaries: &Arc<UserDictionaries>, profiles: &Profiles) -> Result<Opened> {
        Ok(match self {
            Held::Open(open) => {
                let OpenDocument { doc, path, cache, fonts, profile, unsaved } = *open;
                // Reads the window's compositions and never changes them.
                Opened { doc, path, cache: Arc::new(Cache::over(cache)), fonts, profile, unsaved }
            }
            Held::File(file) => {
                let (d, fonts) = crate::cmd::book::preflight::read_member(&file, dictionaries).map_err(EngineError::Other)?;
                let profile = profiles.opening(&preflight::Kept::of(&d));
                Opened { doc: Arc::new(d), path: Some(file), cache: Arc::new(Cache::new()), fonts, profile, unsaved: false }
            }
        })
    }
}

pub(in crate::cmd) struct OpenDocument {
    doc: Arc<Document>,
    path: Option<String>,
    cache: Arc<Cache>,
    /// Keeps the document's own fonts loaded should it be closed while it is packaged.
    fonts: Option<Arc<FontScope>>,
    profile: Resolved,
    unsaved: bool,
}

impl OpenDocument {
    pub(in crate::cmd) fn of(s: &Session, st: &DocState) -> Self {
        let mut doc = Arc::clone(&st.doc);
        // The preflight choice made in the window is saved with the packaged copy.
        st.preflight.stamp_shared(&mut doc);
        OpenDocument {
            doc,
            path: st.path.clone(),
            cache: Arc::clone(&s.cache),
            fonts: st.fonts.clone(),
            profile: preflight::in_window(s, st),
            unsaved: st.is_dirty(),
        }
    }
}

/// The book file of a package, written with the names its documents got.
pub(in crate::cmd) struct BookFile {
    /// Without extension.
    pub(in crate::cmd) base: String,
    /// The file for the documents' names, in the order of [`PackageJob::members`].
    pub(in crate::cmd) write: Box<dyn FnOnce(&[String]) -> Result<Vec<u8>> + Send>,
}

/// A package to make.
pub struct PackageJob {
    cmd: &'static str,
    dir: PathBuf,
    destination: Destination,
    options: Options,
    title: String,
    members: Vec<Member>,
    book: Option<BookFile>,
    /// What the check before output said, for a document.
    preflight: Option<String>,
    /// The check before output, for a book.
    gate: Option<BookGate>,
    profiles: Profiles,
    /// The user's presets, which the PDF's options may name.
    presets: crate::presets::Place,
    scope: Scope,
    dictionaries: Arc<UserDictionaries>,
    roots: Option<Arc<AutomationRoots>>,
    /// What was in use in the session when the job was made, for a package that replaces a folder.
    in_use: Option<InUse>,
}

/// The name a document's files get: that of its file, else its title.
pub(in crate::cmd) fn base_name(path: Option<&str>, title: &str) -> String {
    let stem = path.and_then(|p| Path::new(p).file_stem()).map(|s| s.to_string_lossy().into_owned());
    safe_component(stem.as_deref().unwrap_or(title), "Untitled")
}

/// `file.package` with parameters `p`, checked and ready to run. Nothing is written yet.
pub(super) fn begin(s: &mut Session, p: &Value) -> Result<PackageJob> {
    let mut options = Options::read(CMD, p)?;
    let st = s.doc()?;
    let base = base_name(st.path.as_deref(), &st.doc.title);
    let title = st.doc.title.clone();
    // Read first, so that bad options write nothing. The packaged copy has the document's sections
    // and stored settings.
    if let Some(raw) = &options.pdf {
        pdf_options(s, CMD, &st.doc, raw)?;
    }
    let name = st.title();
    options.folder = options.folder.map(|f| if f.trim().is_empty() { format!("{base} Folder") } else { f });
    let job = PackageJob::new(s, CMD, p, options, title)?;
    let preflight = preflight::gate(s, CMD, p)?;
    let member = Member { name, base, held: Held::Open(Box::new(OpenDocument::of(s, s.doc()?))) };
    Ok(PackageJob { members: vec![member], preflight, ..job })
}

/// The options `file.exportPdf` runs with for `raw` and `d`, and the preset they came from; refused when it would
/// refuse them, or when they are about files a package names itself.
fn pdf_options(s: &Session, cmd: &str, d: &Document, raw: &Value) -> Result<(Value, Option<PresetUse>)> {
    // The callers check the keys of `file.package`, not those inside `pdf`.
    crate::check_params("file.exportPdf", raw)?;
    let resolved = export::effective_params_with(export::Stored::Document(s, d), cmd, OutputKind::PdfExport, raw)?;
    let options = resolved.params;
    export::check_export_options(s, "file.exportPdf", &options, d.page_count())?;
    export::refuse_file_export_only(cmd, &options)?;
    export::page_limit(cmd, d, &options)?;
    Ok((options, resolved.preset))
}

/// `e` with the step it happened in.
fn during(step: &str) -> impl FnOnce(EngineError) -> EngineError {
    let step = step.to_owned();
    move |e| EngineError::Other(format!("{step}: {e}"))
}

/// A document read and looked through.
struct Prepared {
    doc: Arc<Document>,
    path: Option<String>,
    cache: Arc<Cache>,
    _fonts: Option<Arc<FontScope>>,
    used: Used,
    /// How many files only hidden or nonprinting content uses, when that is left out.
    left_links: usize,
    /// The files to copy into `Links`.
    links: Vec<AssetId>,
    rows: Vec<Value>,
    fonts: Vec<FontRow>,
    section: Section,
    warnings: Vec<String>,
    /// The PDF's options, and the preset they came from.
    pdf: Option<(Value, Option<PresetUse>)>,
}

/// What [`PackageJob::write`] adds to.
struct Written {
    links: LinkCopies,
    fonts: FontCopies,
    /// Every file so far, in the staging folder.
    files: Vec<PathBuf>,
    warnings: Vec<String>,
    left_links: usize,
    left_fonts: usize,
    /// The used files the package lacks, as `missingLinks` lists them.
    missing_links: Vec<Value>,
    /// The preset the PDFs were made with, the first document's.
    preset: Option<PresetUse>,
}

impl PackageJob {
    /// A job without members. Refuses what can't be written, before anything is.
    pub(in crate::cmd) fn new(s: &Session, cmd: &'static str, p: &Value, options: Options, title: String) -> Result<Self> {
        let dir = crate::cmd::str_param(p, "dir").filter(|d| !d.is_empty()).ok_or_else(|| crate::cmd::bad(cmd, "missing `dir`"))?;
        let dir = PathBuf::from(dir);
        let destination = Destination::find(cmd, &dir, options.folder.as_deref(), options.overwrite)?;
        let in_use = destination.replaces().then(|| InUse::of(s));
        Ok(PackageJob {
            cmd,
            dir,
            destination,
            options,
            title,
            members: Vec::new(),
            book: None,
            preflight: None,
            gate: None,
            profiles: Profiles::of(s),
            presets: s.preset_place.clone(),
            scope: s.prefs.preflight.scope(),
            dictionaries: Arc::clone(s.user_dictionaries()),
            roots: crate::file_access::current(),
            in_use,
        })
    }

    /// The job for `members` of a book, which `gate` checks first.
    pub(in crate::cmd) fn with(self, members: Vec<Member>, book: BookFile, gate: Option<BookGate>) -> Self {
        PackageJob { members, book: Some(book), gate, ..self }
    }

    /// Called before the job runs with `progress`: its check of the book becomes the book's latest
    /// preflight, whose results [`Progress::exchange`] and [`Progress::end`] give the session.
    pub fn begin(&mut self, s: &mut Session, progress: &Progress) {
        progress.checks_for(self.gate.as_mut().and_then(|gate| gate.register(s)));
    }

    /// A session without documents that has the user's presets: the job runs away from the one that began it.
    fn preset_session(&self) -> Session {
        let mut s = Session::new();
        s.set_preset_place(self.presets.clone());
        s
    }

    /// The folder the package will be.
    pub fn folder(&self) -> &Path {
        self.destination.path()
    }

    /// Makes the package. When this fails or `progress` is cancelled, the chosen folder is as it
    /// was.
    pub fn run(self, progress: &Progress) -> Result<Value> {
        let roots = self.roots.clone();
        let mut staged = None;
        let made = crate::file_access::confine(roots.as_ref(), || self.package(progress, &mut staged));
        made.map_err(|e| {
            let cancelled = progress.cancelled() && progress.at().1 != Step::Placing;
            let why = if cancelled { super::progress::CANCELLED.to_owned() } else { e.to_string() };
            match staged.filter(|folder| is_there(folder)) {
                Some(left) => EngineError::Other(format!("{why} The folder {} could not be deleted.", left.display())),
                None if cancelled => EngineError::Other(why),
                None => e,
            }
        })
    }

    fn package(mut self, progress: &Progress, staged: &mut Option<PathBuf>) -> Result<Value> {
        progress.step(Step::Preparing)?;
        let members = std::mem::take(&mut self.members);
        let in_book = self.book.is_some();
        // Every name in the package's folder is known before the first file is written.
        let mut taken = Taken::default();
        let bases: Vec<String> = members.iter().map(|m| unique_base(&m.base, &mut taken)).collect();
        let mut names: Vec<String> = bases.iter().map(|b| format!("{b}.designcraft")).collect();
        for base in &bases {
            if self.options.idml {
                names.push(unique_name(format!("{base}.idml"), &mut taken));
            }
            if self.options.pdf.is_some() {
                names.push(unique_name(format!("{base}.pdf"), &mut taken));
            }
        }
        let book = self.book.take().map(|b| (unique_name(format!("{}.dcbook", b.base), &mut taken), b.write));
        names.extend(book.iter().map(|(name, _)| name.clone()));
        let report_name = unique_name(self.options.report_name.clone(), &mut taken);
        names.push(report_name.clone());
        // A folder of one of these names that is there already would be taken for the package's when
        // the document is opened, whether or not the package has one.
        let folders = [LINKS_FOLDER, designcraft_fonts::DOCUMENT_FONTS_FOLDER];
        self.destination.refuse_clashes(names.iter().map(String::as_str).chain(folders))?;
        let mut guard = self.destination.guard()?;
        if let (Some(guard), Some(in_use)) = (&mut guard, self.in_use.take()) {
            guard.keep_in_use(in_use, &self.dictionaries, progress)?;
        }

        if let Some(gate) = self.gate.take() {
            let mut next = |at: usize, of: usize, name: &str| {
                progress.document(Some(name.to_owned()));
                progress.step(Step::Preflight { at, of })
            };
            self.preflight = gate.check(&mut next, &mut |checked| progress.checked(checked))?;
        }

        let count = members.len();
        let mut staging: Option<(Staging, Written)> = None;
        let mut sections = Vec::with_capacity(count);
        for (member, base) in members.into_iter().zip(&bases) {
            progress.document(in_book.then(|| member.name.clone()));
            progress.step(Step::Preparing)?;
            let original = member.original();
            let failed = |e: EngineError| if in_book { EngineError::Other(format!("{original}: {e}")) } else { e };
            // The report and the warnings go by the names in the package: two documents may have had one name.
            let name = format!("{base}.designcraft");
            let mut prepared = self.prepare(member, in_book.then_some(name.as_str()), progress).map_err(failed)?;
            self.refuse_early(&prepared, staging.as_ref().map(|(_, written)| written), guard.as_mut())?;
            let (stage, mut written) = match staging.take() {
                Some(staging) => staging,
                None => self.stage()?,
            };
            *staged = Some(stage.path().to_path_buf());
            let (warned, listed) = (written.warnings.len(), written.missing_links.len());
            self.write(&stage, &mut written, base, &mut prepared, progress).map_err(failed)?;
            if in_book {
                for warning in &mut written.warnings[warned..] {
                    *warning = format!("{name}: {warning}");
                }
                for link in &mut written.missing_links[listed..] {
                    link["document"] = json!(name);
                }
            }
            sections.push(prepared.section);
            staging = Some((stage, written));
        }
        let (stage, mut written) = match staging {
            Some(staging) => staging,
            None => return Err(crate::cmd::bad(self.cmd, "there is no document to package")),
        };
        progress.document(None);
        let root = stage.path().to_path_buf();
        if let Some((name, write)) = book {
            let documents: Vec<String> = bases.iter().map(|b| format!("{b}.designcraft")).collect();
            let path = root.join(name);
            stage.root.write(&path, &write(&documents)?)?;
            written.files.push(path);
        }
        progress.step(Step::Report)?;
        if let Some(found) = self.preflight.take() {
            written.warnings.insert(0, found);
        }
        let report_path = root.join(&report_name);
        written.files.push(report_path.clone());
        let relative = |path: &PathBuf| path.strip_prefix(&root).unwrap_or(path).to_path_buf();
        let files: Vec<PathBuf> = written.files.iter().map(relative).collect();
        let listed: Vec<String> =
            files.iter().map(|f| f.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")).collect();
        let created =
            self.options.created.clone().or_else(|| preflight::report::utc(designcraft_doc::vars::now())).unwrap_or_else(|| "unknown".into());
        let text = Report {
            instructions: &self.options.instructions,
            title: &self.title,
            created: &created,
            sections: &sections,
            warnings: &written.warnings,
            files: &listed,
        }
        .text();
        stage.root.write(&report_path, text.as_bytes()).map_err(during("Report"))?;
        if let Some(guard) = &mut guard {
            // Once more, for what was opened, and what links came to lead there, in the meantime.
            if let Some(in_use) = progress.in_use()? {
                guard.keep_in_use(in_use, &self.dictionaries, progress)?;
            }
            guard.check()?;
        }
        // From here on Cancel is too late.
        progress.step(Step::Placing)?;
        let folder = self.destination.path().to_path_buf();
        written.warnings.extend(stage.finish(guard.as_ref().map(Guard::contents))?);
        let shown = |path: PathBuf| folder.join(path).to_string_lossy().into_owned();
        let files: Vec<String> = files.into_iter().map(shown).collect();
        let mut out = json!({
            "dir": self.dir.to_string_lossy(), "folder": folder.to_string_lossy(), "files": files, "report": text,
            "reportFile": folder.join(&report_name).to_string_lossy(), "warnings": written.warnings,
            "copied": {"fonts": written.fonts.files.len(), "links": written.links.files.len()},
            "leftOut": {"fonts": written.left_fonts, "links": written.left_links},
            "missingLinks": written.missing_links,
        });
        // Its warnings are in the report already.
        if let Some(preset) = &written.preset {
            out["preset"] = preset.value();
        }
        if in_book {
            out["documents"] = json!(count);
        } else if let Some(base) = bases.first() {
            out["base"] = json!(base);
        }
        Ok(out)
    }

    fn stage(&self) -> Result<(Staging, Written)> {
        let stage = self.destination.clone().stage()?;
        let written = Written {
            links: LinkCopies::new(stage.root.child(LINKS_FOLDER)?, true),
            fonts: FontCopies::new(stage.root.child(designcraft_fonts::DOCUMENT_FONTS_FOLDER)?),
            files: Vec::new(),
            warnings: Vec::new(),
            left_links: 0,
            left_fonts: 0,
            missing_links: Vec::new(),
            preset: None,
        };
        Ok((stage, written))
    }

    /// What can be told of a document's part of the package before it is written: sources in the
    /// folder to be replaced, and the room it needs.
    fn refuse_early(&self, m: &Prepared, written: Option<&Written>, guard: Option<&mut Guard>) -> Result<()> {
        if let Some(guard) = guard {
            let file = m.path.as_deref().map(Path::new);
            let fonts = m.fonts.iter().filter_map(FontRow::file);
            guard.keep(fonts.chain(file).map(Path::to_path_buf).chain(followed_files(&m.doc, file)))?;
        }
        let Some(free) = self.destination.free_space() else { return Ok(()) };
        // Only what is sure to be written: the files copied as they are, each once, and none that is
        // in the staging folder already. A disk that turns out full ends in the rollback.
        let unchanged: BTreeSet<AssetId> = m.rows.iter().filter(|row| row["status"] == "ok").filter_map(asset_of).collect();
        let mut counted = HashSet::new();
        let links = m.links.iter().filter(|id| unchanged.contains(id)).filter_map(|id| m.doc.assets.get(id));
        let links = links.map(|a| (content_of(a), a.data.len())).filter(|(held, _)| written.is_none_or(|w| !w.links.holds(held)));
        let fonts = m.fonts.iter().filter_map(FontRow::to_copy).filter(|(held, _)| written.is_none_or(|w| !w.fonts.holds(held)));
        let need = links.chain(fonts).filter(|(held, _)| counted.insert(held.clone())).fold(0u64, |sum, (_, len)| sum.saturating_add(len));
        if need > free {
            let within = self.dir.display();
            return Err(EngineError::Other(format!("Not enough space in {within}: {} needed, {} free", size(need), size(free))));
        }
        Ok(())
    }

    /// Reads `member` and looks through it. `packaged`: its name in the package of a book.
    fn prepare(&self, member: Member, packaged: Option<&str>, progress: &Progress) -> Result<Prepared> {
        let mut warnings = Vec::new();
        let original = member.original();
        let Opened { doc, path, cache, fonts: fonts_scope, profile, unsaved } = member.held.open(&self.dictionaries, &self.profiles)?;
        if packaged.is_some() && unsaved {
            warnings.push("it was packaged with unsaved changes".to_owned());
        }
        let file = path.as_deref().map(Path::new);
        let pdf = self.options.pdf.as_ref().map(|raw| pdf_options(&self.preset_session(), self.cmd, &doc, raw)).transpose()?;
        let contents = self.options.contents;
        let mut checks = LinkListChecks::default();
        let rows = list_document_links(&doc, &cache, file, &mut checks, &progress.cancel);
        let rows = rows.ok_or_else(|| EngineError::Other(super::progress::CANCELLED.into()))?;
        let issues = full_check_with(&doc, &cache, file, &profile.profile, self.scope, &mut checks).map_err(|e| e.to_string());
        progress.go_on()?;
        let used = Used::of(&doc, contents.include_hidden);
        let placed = PlacedFonts::of(&doc, &used, &mut checks);
        let fonts = fonts::rows(&doc, &cache, &used, &placed.names, contents.copy_fonts);
        progress.go_on()?;
        let links = if contents.copy_links { linked_assets(&doc, &used.assets) } else { Vec::new() };
        if self.options.document_hyphenation {
            let n = spelling::words_from_user_dictionaries(&doc);
            if n > 0 {
                warnings.push(format!("Hyphenation in the package differs from the open document in {n} words"));
            }
        }
        for a in used.assets.iter().filter_map(|id| doc.assets.get(id)) {
            if follows_others(a) {
                warnings.push(format!("Placed file {} may link other files; they are not packaged", a.name));
            }
        }
        let unsure = rows.iter().filter(|row| placed.unsure_of(row)).filter_map(|row| row["name"].as_str());
        let unsure: Vec<String> =
            unsure.map(|name| format!("{name} was not looked at completely; it may use other fonts it does not embed")).collect();
        warnings.extend(unsure.iter().cloned());
        // An embedded image is in the packaged document all the same, and a file that is placed twice
        // is copied for the placement that counts.
        let linked = |ids: &BTreeSet<AssetId>| linked_assets(&doc, ids).into_iter().filter_map(|id| doc.assets.get(&id)).collect::<Vec<_>>();
        let mut listed: HashSet<String> = linked(&used.assets).into_iter().map(|a| content_of(a)).collect();
        let left_links = linked(&used.left_out).into_iter().filter(|a| listed.insert(content_of(a)));
        let mut left_out: Vec<String> = left_links.map(|a| a.name.clone()).collect();
        let left_links = left_out.len();
        let left_fonts = if contents.include_hidden { Vec::new() } else { left_out_fonts(&doc, &cache, &used) };
        left_out.extend(left_fonts);
        let shown = file.and_then(Path::file_name).map_or_else(|| "not saved".to_owned(), |n| n.to_string_lossy().into_owned());
        let mut facts = document_facts(&doc, packaged.unwrap_or(&shown));
        if packaged.is_some() {
            facts.insert(1, ("Original", original));
        }
        let preset =
            self.options.pdf.as_ref().map(|p| p["preset"].as_str().map_or_else(|| "PDF: default settings".into(), |p| format!("PDF preset: {p}")));
        let section = Section {
            heading: packaged.map(str::to_owned),
            facts,
            fonts: Vec::new(),
            unsure,
            links: Vec::new(),
            idml_layer_note: false,
            inks: crate::cmd::style::ink_list_json(&doc),
            print: print_settings(&doc),
            pdf: preset,
            profile,
            issues,
            left_out,
        };
        Ok(Prepared { doc, path, cache, _fonts: fonts_scope, used, left_links, links, rows, fonts, section, warnings, pdf })
    }

    /// Writes a document and its files into the staging folder.
    fn write(&self, stage: &Staging, out: &mut Written, base: &str, m: &mut Prepared, progress: &Progress) -> Result<()> {
        let (root, contents) = (&stage.root, self.options.contents);
        let (links_before, fonts_before, of) = (out.links.files.len(), out.fonts.files.len(), m.links.len());
        out.left_links += m.left_links;
        out.left_fonts += m.section.left_out.len() - m.left_links;
        let relink = if contents.update_links { Relink::Beside(LINKS_FOLDER) } else { Relink::Keep };
        let mut next = |n: usize| progress.step(Step::Links { at: n + 1, of });
        let linked = out.links.copy(root, &m.doc, &m.links, relink, &mut next).map_err(during("Links"))?;
        out.warnings.append(&mut m.warnings);
        out.warnings.extend(linked.warnings);
        // Files that aren't copied by request are named too when they are missing.
        let mut lacking = linked.unread;
        for id in m.rows.iter().filter(|row| row["status"] == "missing").filter_map(asset_of) {
            if m.used.assets.contains(&id) && !linked.names.contains_key(&id) && !lacking.iter().any(|(known, _)| *known == id) {
                lacking.push((id, Unavailable::Missing));
            }
        }
        let mut packed = linked.doc;
        if self.options.document_hyphenation {
            packed.settings.compose_using = ComposeUsing::Document;
        }

        progress.step(Step::Document)?;
        let document = stage.path().join(format!("{base}.designcraft"));
        root.write(&document, &crate::cmd::to_bytes(&packed).map_err(during("Document"))?).map_err(during("Document"))?;
        let mut files = vec![document];
        files.extend_from_slice(&out.links.files[links_before..]);

        let of = m.fonts.len();
        for (n, row) in m.fonts.iter_mut().enumerate() {
            progress.step(Step::Fonts { at: n + 1, of })?;
            out.fonts.copy_row(root, row).map_err(during("Fonts"))?;
        }
        out.warnings.extend(m.fonts.iter().filter_map(FontRow::warning));
        files.extend_from_slice(&out.fonts.files[fonts_before..]);

        if self.options.idml {
            progress.step(Step::Idml)?;
            let path = stage.path().join(format!("{base}.idml"));
            // The images are in Links beside it: link them there, without embedded copies. One the
            // document embeds has no file there, so it stays embedded whatever file it came from.
            let mut linked = packed.clone();
            for a in linked.assets.values_mut() {
                if embedded_copy(a) {
                    Arc::make_mut(a).set_link(None, None);
                }
            }
            let opts = designcraft_idml::ExportOptions { embed_images: false, ..Default::default() };
            let written = crate::cmd::interchange::idml_bytes_as_placed(&linked, &opts).map_err(during("IDML"))?;
            root.write(&path, &written.bytes).map_err(during("IDML"))?;
            // The package has the document too, so what its IDML copy lacks is named, not asked about.
            let lost = designcraft_idml::unwritten(&packed);
            if !lost.is_empty() {
                out.warnings.push(format!("The IDML copy lacks part of the document: {}", crate::cmd::file::idml_losses_text(&lost)));
            }
            out.warnings.extend(written.warnings_beside_losses());
            files.push(path);
            // A per-placement PDF layer choice cannot travel in an IDML copy that links its files
            // (an external-only IDML export rejects one for the same reason): the report says so.
            m.section.idml_layer_note = crate::cmd::interchange::has_applicable_pdf_layer_overrides(&packed);
        }
        let mut drawn = Vec::new();
        if let Some((params, preset)) = &m.pdf {
            progress.step(Step::Pdf)?;
            let path = stage.path().join(format!("{base}.pdf"));
            let cache = Cache::over(Arc::clone(&m.cache));
            let pdf = export::pdf_report(&self.preset_session(), &packed, &cache, params).map_err(during("PDF"))?;
            root.write(&path, &pdf.bytes).map_err(during("PDF"))?;
            out.warnings.extend(export::page_limit(self.cmd, &packed, params)?);
            let (_, hidden) = export::page_counts(&packed, params)?;
            if hidden > 0 {
                out.warnings.push(format!("The PDF leaves out {hidden} page(s) on hidden spreads"));
            }
            out.warnings.extend(pdf.warnings);
            drawn = pdf.missing_links;
            out.warnings.extend(preset.iter().flat_map(PresetUse::warnings));
            out.preset = out.preset.take().or_else(|| preset.clone());
            files.push(path);
        }
        // Every file the package lacks, whatever its PDF shows: what the PDF drew instead says it for the images on its pages.
        out.missing_links.extend(drawn.iter().map(missing_links::MissingLink::value));
        lacking.retain(|(id, _)| !drawn.iter().any(|link| link.asset() == *id));
        let so = "it isn't in the package, and the packaged document keeps its old link";
        for (_, warning, entry) in missing_links::not_copied(&m.doc, &m.cache, &lacking, so)? {
            out.warnings.push(warning);
            out.missing_links.push(entry);
        }
        out.files.extend(files);

        m.section.links = m.rows.iter().map(|row| link_line(row, &linked.names, contents.update_links)).collect();
        m.section.fonts = std::mem::take(&mut m.fonts);
        Ok(())
    }
}

/// `bytes` for people.
fn size(bytes: u64) -> String {
    const MIB: u64 = 1 << 20;
    if bytes < MIB { format!("{} KB", bytes.div_ceil(1024)) } else { format!("{:.1} MB", bytes as f64 / MIB as f64) }
}

/// The assets among `ids` that follow a file: those a package copies.
pub(super) fn linked_assets(d: &Document, ids: &BTreeSet<AssetId>) -> Vec<AssetId> {
    ids.iter().filter(|id| d.assets.get(id).is_some_and(|a| !embedded_copy(a) && !a.is_icc_profile())).copied().collect()
}

/// What the placed PDFs in scope say of their fonts.
#[derive(Default)]
pub(super) struct PlacedFonts {
    /// Those they use and do not embed.
    pub(super) names: BTreeSet<String>,
    /// The PDFs that could not be read, or not to their end: they may use others.
    pub(super) unsure: BTreeSet<AssetId>,
}

impl PlacedFonts {
    pub(super) fn of(d: &Document, used: &Used, checks: &mut LinkListChecks) -> Self {
        let mut out = PlacedFonts::default();
        for a in used.assets.iter().filter_map(|id| d.assets.get(id)).filter(|a| a.mime == "application/pdf") {
            let facts = checks.facts(a);
            if facts.as_ref().is_none_or(|f| !f.fonts_complete) {
                out.unsure.insert(a.id);
            }
            out.names.extend(facts.iter().flat_map(|f| f.fonts.iter().cloned()));
        }
        out
    }

    /// Whether the file of `row` of `links.list` is there and may use fonts that are not among the names.
    pub(super) fn unsure_of(&self, row: &Value) -> bool {
        row["status"] != "missing" && asset_of(row).is_some_and(|id| self.unsure.contains(&id))
    }
}

/// Whether `a` is a kind of file that links files of its own.
fn follows_others(a: &designcraft_doc::Asset) -> bool {
    let name = a.link.as_deref().unwrap_or(&a.name);
    name.rsplit_once('.').is_some_and(|(_, ext)| ["designcraft", "idml", "indd"].iter().any(|e| ext.eq_ignore_ascii_case(e)))
}

/// The fonts only what `used` leaves out is set in.
fn left_out_fonts(d: &Document, cache: &Cache, used: &Used) -> Vec<String> {
    let kept = used.fonts(d, cache).0;
    let all = Used::of(d, true).fonts(d, cache).0;
    all.into_keys().filter(|font| !kept.contains_key(font)).map(|(family, style)| format!("{family} {style}")).collect()
}

/// The asset of a row of `links.list`; `None` for linked text.
fn asset_of(row: &Value) -> Option<AssetId> {
    row["asset"].as_u64().map(AssetId)
}

/// The report's line for a row of `links.list`.
fn link_line(row: &Value, names: &std::collections::BTreeMap<AssetId, String>, relinked: bool) -> LinkLine {
    let status = row["status"].as_str().unwrap_or("");
    let copied = asset_of(row).and_then(|id| names.get(&id)).filter(|_| relinked);
    LinkLine {
        name: row["name"].as_str().unwrap_or("").to_owned(),
        status: if row["story"].is_null() { status.to_owned() } else { format!("{status}; linked text, not packaged") },
        path: row["path"].as_str().map(str::to_owned),
        packaged: copied.map(|name| format!("{LINKS_FOLDER}/{name}")),
    }
}
