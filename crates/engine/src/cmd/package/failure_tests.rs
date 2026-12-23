//! A package that can't be finished: each step that changes the disk is made to fail in turn, with
//! generated content in the chosen folder, and the folder is compared with what it was. The
//! expected result comes from what is on disk before, not from the code under test.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

use super::disk::faults::{Fail, with, with_free};
use super::progress::{CANCELLED, Progress};
use super::staging::sweep;
use crate::Session;

/// What is at a path.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Entry {
    Folder,
    File(Vec<u8>, bool),
    Link(PathBuf),
}

type Tree = BTreeMap<PathBuf, Entry>;

/// Everything under `root`, links not followed.
fn tree(root: &Path) -> Tree {
    let mut out = Tree::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            let m = std::fs::symlink_metadata(&path).unwrap();
            let found = if m.is_symlink() {
                Entry::Link(std::fs::read_link(&path).unwrap())
            } else if m.is_dir() {
                folders.push(path.clone());
                Entry::Folder
            } else {
                Entry::File(std::fs::read(&path).unwrap(), m.permissions().readonly())
            };
            out.insert(path.strip_prefix(root).unwrap().to_path_buf(), found);
        }
    }
    out
}

/// A small generator (xorshift): the same content for the same seed.
struct Random(u64);

impl Random {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }

    /// Fills `folder` with files, folders and links, none of a name the package needs.
    fn fill(&mut self, folder: &Path, depth: u32) {
        const NAMES: [&str; 12] = [
            "Links 2",
            "Annual",
            "Annual.designcraft.bak",
            "Instructions",
            ".designcraft-package-mine",
            "note.txt",
            "é.txt",
            "zz",
            "Document",
            "a b",
            ".hidden",
            "Annual.indd",
        ];
        for name in NAMES {
            let path = folder.join(name);
            match self.below(8) {
                0..=2 => {
                    let bytes: Vec<u8> = (0..self.below(200)).map(|_| self.below(256) as u8).collect();
                    std::fs::write(&path, bytes).unwrap();
                }
                3 if depth < 2 => {
                    std::fs::create_dir(&path).unwrap();
                    self.fill(&path, depth + 1);
                }
                4 => std::fs::create_dir(&path).unwrap(),
                #[cfg(unix)]
                5 => {
                    let to = [folder.join("note.txt"), PathBuf::from("nowhere"), folder.to_path_buf()][self.below(3) as usize].clone();
                    std::os::unix::fs::symlink(to, &path).unwrap();
                }
                6 => {
                    std::fs::write(&path, name).unwrap();
                    let mut permissions = std::fs::metadata(&path).unwrap().permissions();
                    permissions.set_readonly(true);
                    std::fs::set_permissions(&path, permissions).unwrap();
                }
                _ => {}
            }
        }
    }
}

/// How the package takes its place.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    /// A folder that is not there, in one that is.
    New,
    /// `dir` itself is not there, nor the folder above it.
    NewDir,
    Into,
    IntoEmpty,
    Replace,
}

const WAYS: [Way; 5] = [Way::New, Way::NewDir, Way::Into, Way::IntoEmpty, Way::Replace];

/// A session with a document that links a file and has a font of its own, in `source`.
fn session(source: &Path) -> Session {
    use designcraft_fonts::testing::font_with;
    const FAMILY: &str = "DocFont Package Failure";
    let fonts = source.join(designcraft_fonts::DOCUMENT_FONTS_FOLDER);
    std::fs::create_dir_all(&fonts).unwrap();
    std::fs::write(fonts.join("own.ttf"), font_with(FAMILY, &['F']).unwrap()).unwrap();
    std::fs::write(source.join("art.svg"), r##"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><rect width="9" height="9"/></svg>"##)
        .unwrap();
    let mut s = Session::new();
    s.execute("file.new", &json!({"width": 100, "height": 100})).unwrap();
    s.execute("file.place", &json!({"path": source.join("art.svg"), "x": 5, "y": 5})).unwrap();
    crate::cmd::native_links::wait(&mut s);
    let frame = s.execute("frame.create", &json!({"rect": [10, 40, 90, 90], "content": "text", "text": "FFF"})).unwrap();
    s.execute("text.select", &json!({"story": frame["story"], "anchor": 0, "focus": 3})).unwrap();
    s.execute("type.char", &json!({"fontFamily": FAMILY, "fontStyle": "Regular"})).unwrap();
    let path = source.join("Annual.designcraft");
    s.execute("file.saveAs", &json!({"path": path})).unwrap();
    let mut s = Session::new();
    assert_eq!(s.execute("file.open", &json!({"path": path})).unwrap()["documentFonts"], 1);
    crate::cmd::native_links::wait(&mut s);
    s
}

/// Prepares `base` for `way` with the content of `seed` → the parameters of the package and the
/// folder it will be, relative to `base`.
fn prepare(base: &Path, way: Way, seed: u64) -> (Value, PathBuf) {
    let mut random = Random(seed);
    let out = base.join("Out");
    std::fs::create_dir(&out).unwrap();
    random.fill(&out, 0);
    let folder = out.join("Pkg");
    match way {
        Way::New => {}
        Way::NewDir => return (json!({"dir": out.join("new/deep/Pkg"), "created": "now"}), "Out/new/deep/Pkg".into()),
        Way::Into => return (json!({"dir": out, "created": "now"}), "Out".into()),
        Way::IntoEmpty => std::fs::create_dir(&folder).unwrap(),
        Way::Replace => {
            std::fs::create_dir(&folder).unwrap();
            random.fill(&folder, 0);
            std::fs::write(folder.join("Annual.designcraft"), b"an earlier package").unwrap();
        }
    }
    (json!({"dir": out, "folderName": "Pkg", "overwrite": way == Way::Replace, "created": "now"}), "Out/Pkg".into())
}

/// What `before` becomes when a package of the files `made` takes its place in `folder`.
fn placed(before: &Tree, folder: &Path, made: &Tree, way: Way) -> Tree {
    let mut out = before.clone();
    if way == Way::Replace {
        out.retain(|path, _| !path.starts_with(folder) || path == folder);
    }
    for above in folder.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        out.entry(above.to_path_buf()).or_insert(Entry::Folder);
    }
    out.extend(made.iter().map(|(path, entry)| (folder.join(path), entry.clone())));
    out
}

/// The files of a package made without a fault, and the steps it took.
fn whole(s: &mut Session, way: Way, seed: u64) -> (Tree, usize) {
    let base = tempfile::tempdir().unwrap();
    let (p, folder) = prepare(base.path(), way, seed);
    let before = tree(base.path());
    let (r, steps) = with(Fail::None, None, || s.execute("file.package", &p));
    let r = r.unwrap();
    assert_eq!(r["warnings"], json!([]), "{way:?}");
    let after = tree(base.path());
    let made: Tree = after
        .iter()
        .filter(|(path, _)| path.starts_with(&folder) && *path != &folder && (way == Way::Replace || !before.contains_key(*path)))
        .map(|(path, entry)| (path.strip_prefix(&folder).unwrap().to_path_buf(), entry.clone()))
        .collect();
    let names: Vec<&str> = made.keys().filter_map(|p| p.to_str()).collect();
    let expected: Vec<PathBuf> =
        ["Annual.designcraft", "Annual.idml", "Document Fonts", "Document Fonts/own.ttf", "Instructions.txt", "Links", "Links/art.svg"]
            .iter()
            .map(PathBuf::from)
            .collect();
    assert_eq!(made.keys().cloned().collect::<Vec<_>>(), expected, "{way:?}: {names:?}");
    assert_eq!(after, placed(&before, &folder, &made, way), "{way:?}: nothing else changes");
    (made, steps.len())
}

/// Without what a package says it left behind because it could not be deleted.
fn without_leftovers(mut after: Tree, base: &Path, told: &str) -> Tree {
    let left: Vec<PathBuf> = after
        .keys()
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(".designcraft-package-") && n != ".designcraft-package-mine"))
        .cloned()
        .collect();
    for folder in left {
        assert!(told.contains(&*base.join(&folder).to_string_lossy()), "{} is left and nothing says so: {told}", folder.display());
        after.retain(|p, _| !p.starts_with(&folder));
    }
    after
}

/// The report's text says which files were made and the same document can be written with other
/// ids in its container, so files the package makes are compared by name.
fn names_of(t: &Tree, folder: &Path, before: &Tree) -> BTreeMap<PathBuf, Option<Entry>> {
    t.iter().map(|(p, e)| (p.clone(), (before.contains_key(p) && !(p.starts_with(folder) && before.get(p) != Some(e))).then(|| e.clone()))).collect()
}

#[test]
fn a_failure_at_any_step_leaves_the_folder_as_it_was() {
    let source = tempfile::tempdir().unwrap();
    let mut s = session(source.path());
    let own = tree(source.path());
    for (way, seed) in WAYS.into_iter().flat_map(|way| [(way, 0x9E37_79B9), (way, 0xDEAD_BEEF)]) {
        let (made, steps) = whole(&mut s, way, seed);
        assert!(steps > 10, "{way:?}: {steps} steps");
        for n in 0..steps {
            let base = tempfile::tempdir().unwrap();
            let (p, folder) = prepare(base.path(), way, seed);
            let before = tree(base.path());
            let (r, seen) = with(Fail::At(n), None, || s.execute("file.package", &p));
            let context = format!("{way:?}, seed {seed:x}, step {n} ({:?}): {r:?}", seen.get(n));
            let after = tree(base.path());
            match &r {
                Err(_) => assert_eq!(after, before, "{context}"),
                // What was not needed any more could not be deleted at once.
                Ok(v) => {
                    let after = without_leftovers(after, base.path(), &v["warnings"].to_string());
                    let expected = placed(&before, &folder, &made, way);
                    assert_eq!(names_of(&after, &folder, &before), names_of(&expected, &folder, &before), "{context}");
                }
            }
        }
    }
    assert_eq!(tree(source.path()), own, "the document and its files are never touched");
    assert!(!s.doc().unwrap().is_dirty());
}

/// From a step on nothing works any more, the undoing neither. What was in the folder is still
/// there, or in a folder the error names.
#[test]
fn a_disk_that_goes_away_costs_nothing_that_was_there() {
    let source = tempfile::tempdir().unwrap();
    let mut s = session(source.path());
    for way in WAYS {
        let (_, steps) = whole(&mut s, way, 0x5EED);
        for n in 0..steps {
            let base = tempfile::tempdir().unwrap();
            let (p, folder) = prepare(base.path(), way, 0x5EED);
            let before = tree(base.path());
            let (r, seen) = with(Fail::From(n), None, || s.execute("file.package", &p));
            let context = format!("{way:?}, from step {n} ({:?}): {r:?}", seen.get(n));
            let after = tree(base.path());
            let moved = after.keys().find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(".designcraft-package-old-")));
            let moved = moved.filter(|_| r.is_err() && !after.contains_key(&folder));
            if let Some(moved) = moved {
                let told = r.as_ref().unwrap_err().to_string();
                assert!(told.contains(&*base.path().join(moved).to_string_lossy()), "{context}");
            }
            for (path, entry) in &before {
                let there = match (moved, path.strip_prefix(&folder)) {
                    (Some(moved), Ok(rest)) if way == Way::Replace => moved.join(rest),
                    _ => path.clone(),
                };
                // A package that has taken its place took that of the folder it replaces.
                if way == Way::Replace && r.is_ok() && path.starts_with(&folder) {
                    continue;
                }
                assert_eq!(after.get(&there), Some(entry), "{}: {context}", path.display());
            }
        }
    }
}

/// Cancel at any step leaves the folder as it was, or comes too late and the package is whole.
/// The same package can be made right after.
#[test]
fn cancelling_at_any_step_leaves_nothing() {
    let source = tempfile::tempdir().unwrap();
    let mut s = session(source.path());
    for way in WAYS {
        let (made, steps) = whole(&mut s, way, 0xCA11);
        let mut cancelled = 0;
        for n in 0..steps {
            let base = tempfile::tempdir().unwrap();
            let (p, folder) = prepare(base.path(), way, 0xCA11);
            let before = tree(base.path());
            let job = s.prepare_package("file.package", &p).unwrap();
            assert_eq!(tree(base.path()), before, "preparing writes nothing");
            let progress = Arc::new(Progress::default());
            let stop = Arc::clone(&progress);
            let cancel = Box::new(move |at: usize| {
                if at == n {
                    stop.cancel()
                }
            });
            let (r, _) = with(Fail::None, Some(cancel), || job.run(&progress));
            match r {
                Err(e) => {
                    cancelled += 1;
                    assert_eq!(e.to_string(), CANCELLED);
                    assert_eq!(tree(base.path()), before, "{way:?}, step {n}");
                    s.execute("file.package", &p).unwrap();
                }
                Ok(_) => {
                    let expected = placed(&before, &folder, &made, way);
                    assert_eq!(names_of(&tree(base.path()), &folder, &before), names_of(&expected, &folder, &before), "{way:?}, step {n}");
                }
            }
        }
        assert!(cancelled > 0 && cancelled < steps, "{way:?}: {cancelled} of {steps}");
    }
}

/// Another program puts something in the package's place while it is made: it is never replaced, nor deleted with a
/// folder the package replaces.
#[test]
fn what_appears_meanwhile_is_not_replaced() {
    let source = tempfile::tempdir().unwrap();
    let mut s = session(source.path());
    for (way, name) in [
        (Way::New, "Out/Pkg"),
        (Way::Into, "Out/Links"),
        (Way::Into, "Out/annual.idml"),
        (Way::IntoEmpty, "Out/Pkg/Instructions.txt"),
        (Way::Replace, "Out/Pkg/saved meanwhile.designcraft"),
    ] {
        let (_, steps) = whole(&mut s, way, 0xF00D);
        for n in 0..steps {
            let base = tempfile::tempdir().unwrap();
            let (p, _) = prepare(base.path(), way, 0xF00D);
            let mut before = tree(base.path());
            let theirs = base.path().join(name);
            let was_put = Arc::new(AtomicBool::new(false));
            let (put, done) = (theirs.clone(), Arc::clone(&was_put));
            let meanwhile = Box::new(move |at: usize| {
                // Between its two renames the folder that is replaced is not there.
                if at == n && std::fs::symlink_metadata(&put).is_err() && put.parent().is_some_and(Path::is_dir) {
                    std::fs::write(&put, b"theirs").unwrap();
                    done.store(true, Ordering::Relaxed);
                }
            });
            let (r, _) = with(Fail::None, Some(meanwhile), || s.execute("file.package", &p));
            let context = format!("{way:?} {name}, step {n}: {r:?}");
            if !was_put.load(Ordering::Relaxed) {
                assert!(r.is_ok(), "{context}");
                continue;
            }
            assert_eq!(std::fs::read(&theirs).unwrap(), b"theirs", "{context}");
            if r.is_err() {
                before.insert(name.into(), Entry::File(b"theirs".to_vec(), false));
                assert_eq!(tree(base.path()), before, "{context}");
            }
        }
    }
}

/// Files that several documents and links share take their room once. A volume that is too small is told of before
/// anything is written; one that doesn't say how small it is refuses nothing.
#[test]
fn the_room_needed_counts_each_copy_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new();
    let art =
        format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><rect width="9" height="9"/><!--{}--></svg>"##, "x".repeat(9000));
    let size = art.len() as u64;
    let mut documents = Vec::new();
    for name in ["one", "two"] {
        s.execute("file.new", &json!({})).unwrap();
        // The same picture under two names.
        for copy in ["a", "b"] {
            let path = dir.path().join(format!("{name} {copy}.svg"));
            std::fs::write(&path, &art).unwrap();
            s.execute("edit.deselectAll", &json!({})).unwrap();
            s.execute("file.place", &json!({"path": path, "x": 5, "y": 5})).unwrap();
        }
        crate::cmd::native_links::wait(&mut s);
        documents.push(dir.path().join(format!("{name}.designcraft")));
        s.execute("file.saveAs", &json!({"path": documents.last()})).unwrap();
        s.execute("file.close", &json!({})).unwrap();
    }
    s.execute("book.new", &json!({"path": dir.path().join("Guide.dcbook")})).unwrap();
    s.execute("book.add", &json!({"paths": documents})).unwrap();
    let out = dir.path().join("Out");
    let mut package = |free: Option<u64>| {
        let r = with_free(free, || s.execute("book.package", &json!({"dir": out, "copyFonts": false})));
        let made = out.exists();
        let _ = std::fs::remove_dir_all(&out);
        assert_eq!(r.is_ok(), made, "{r:?}");
        r.map_err(|e| e.to_string())
    };
    assert!(package(Some(size - 1)).unwrap_err().contains("Not enough space"));
    assert_eq!(package(Some(size)).unwrap()["copied"]["links"], 1);
    package(None).unwrap();
}

/// A file that changes in the folder to be replaced, at any step before that folder is out of reach, keeps it.
#[test]
fn a_folder_that_changes_meanwhile_is_kept() {
    let source = tempfile::tempdir().unwrap();
    let mut s = session(source.path());
    let (_, steps) = whole(&mut s, Way::Replace, 0xC4A6);
    let mut kept = 0;
    for n in 0..steps {
        let base = tempfile::tempdir().unwrap();
        let (p, folder) = prepare(base.path(), Way::Replace, 0xC4A6);
        let theirs = base.path().join(&folder).join("Annual.designcraft");
        let was = std::fs::read(&theirs).unwrap();
        // Its new time can't be the old one, however fast this goes.
        std::fs::File::options().write(true).open(&theirs).unwrap().set_modified(SystemTime::now() - Duration::from_secs(3600)).unwrap();
        let (path, mut edited) = (theirs.clone(), was.clone());
        edited[0] ^= 1;
        let now = edited.clone();
        let meanwhile = Box::new(move |at: usize| {
            if at == n && std::fs::read(&path).is_ok_and(|bytes| bytes == was) {
                std::fs::write(&path, &now).unwrap();
            }
        });
        let (r, _) = with(Fail::None, Some(meanwhile), || s.execute("file.package", &p));
        if let Err(e) = r {
            kept += 1;
            assert!(e.to_string().contains("changed while the package was made"), "step {n}: {e}");
            assert_eq!(std::fs::read(&theirs).unwrap(), edited, "step {n}");
        }
    }
    assert!(kept > 10, "{kept} of {steps}");
}

/// The next package clears away what a run that was cut short left, and nothing else.
#[test]
fn only_old_staging_folders_are_swept() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name);
    let names = [
        ".designcraft-package-aB3dE6gH9jK1", // a staging folder
        ".designcraft-package-old-aB3dE6gH9jK1",
        ".designcraft-package-aB3dE6gH9jK",
        ".designcraft-package-aB3dE6gH9jK1.tmp",
        ".designcraft-package-aB3dE6gH9-K1",
        "Links",
    ];
    for name in names {
        std::fs::create_dir_all(at(name).join("Links")).unwrap();
        std::fs::write(at(name).join("Links/a.svg"), b"x").unwrap();
    }
    std::fs::write(at(".designcraft-package-file00000000"), b"x").unwrap();
    #[cfg(unix)]
    {
        std::fs::create_dir(at("target")).unwrap();
        std::fs::write(at("target/keep"), b"x").unwrap();
        std::os::unix::fs::symlink(at("target"), at(".designcraft-package-link00000000")).unwrap();
        std::os::unix::fs::symlink(at("target"), at(names[0]).join("link")).unwrap();
    }
    let before = tree(dir.path());
    let now = SystemTime::now();
    sweep(dir.path(), now + Duration::from_secs(23 * 60 * 60));
    assert_eq!(tree(dir.path()), before, "a run may still be going on");
    sweep(dir.path(), now - Duration::from_secs(48 * 60 * 60));
    assert_eq!(tree(dir.path()), before, "times to come are not old");
    sweep(dir.path(), now + Duration::from_secs(25 * 60 * 60));
    let mut left = before;
    left.retain(|p, _| !p.starts_with(names[0]));
    assert_eq!(tree(dir.path()), left);
}
