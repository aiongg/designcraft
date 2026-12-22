//! The places a link record knows stay the same places through any sequence of Save, Save As, Undo, Redo, a paste into
//! another document, and closing and opening again. A small model that knows nothing of how records are kept says which
//! files the document knows; after each sequence the paths, the status, what an export writes and the paths in the saved
//! file agree with it, also once the originals are gone.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use designcraft_doc::{Asset, LinkedSource};
use serde_json::json;

use super::{scratch, wait};
use crate::Session;

/// The most steps in a sequence.
const STEPS: usize = 4;

/// Up to how many steps every sequence runs each time.
const EVERY: usize = 2;

/// How many longer sequences are drawn for each of [`CASES`], the same ones each time.
const DRAWN: usize = 10;

/// Set to anything, it has every sequence of up to [`STEPS`] steps run: thousands, for a change to how links are kept.
const RUN_ALL: &str = "DESIGNCRAFT_TEST_ALL_LINK_SEQUENCES";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Save,
    SaveAs,
    Undo,
    Redo,
    PasteIntoNew,
    PasteIntoSaved,
    Reopen,
}

const ALL: [Step; 7] = [Step::Save, Step::SaveAs, Step::Undo, Step::Redo, Step::PasteIntoNew, Step::PasteIntoSaved, Step::Reopen];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Start {
    InPlace,
    Moved,
    NeverSaved,
}

/// How far the background check has come in a document just opened.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Check {
    Pending,
    Done,
    Undone,
}

const CASES: [(Start, Check); 7] = [
    (Start::InPlace, Check::Pending),
    (Start::InPlace, Check::Done),
    (Start::InPlace, Check::Undone),
    (Start::Moved, Check::Pending),
    (Start::Moved, Check::Done),
    (Start::Moved, Check::Undone),
    (Start::NeverSaved, Check::Pending),
];

/// Sequences that once lost a picture or took another for it, longer than [`EVERY`].
const KNOWN: [(Start, Check, [Step; STEPS]); 7] = [
    // Undo after Save As, then Save.
    (Start::InPlace, Check::Undone, [Step::Redo, Step::SaveAs, Step::Undo, Step::Save]),
    (Start::Moved, Check::Undone, [Step::Redo, Step::SaveAs, Step::Undo, Step::Save]),
    (Start::NeverSaved, Check::Pending, [Step::SaveAs, Step::Undo, Step::Save, Step::Reopen]),
    // A paste into a document never saved.
    (Start::Moved, Check::Pending, [Step::PasteIntoNew, Step::SaveAs, Step::Save, Step::Reopen]),
    (Start::Moved, Check::Undone, [Step::PasteIntoNew, Step::SaveAs, Step::Save, Step::Reopen]),
    // A copy from a document gone back to before its Save As.
    (Start::Moved, Check::Undone, [Step::Redo, Step::SaveAs, Step::Undo, Step::PasteIntoNew]),
    (Start::Moved, Check::Undone, [Step::Redo, Step::SaveAs, Step::Undo, Step::PasteIntoSaved]),
];

/// The pictures: linked, embedded with the link kept, and a small bitmap embedded that follows its file. Another file
/// with the name of a `twin` is in every folder a document is saved in, and where the moved project was.
const PICTURES: [&str; 6] = ["linked.svg", "linked-twin.svg", "embedded.svg", "embedded-twin.svg", "follows.png", "follows-twin.png"];

/// The places the document knows for each picture in it, in the order they are tried.
type Known = BTreeMap<String, Vec<PathBuf>>;

fn picture(name: &str, seed: u32) -> Vec<u8> {
    if name.ends_with(".png") {
        let [_, r, g, b] = seed.to_be_bytes();
        return designcraft_render::Rendered { width: 40, height: 20, pixels: [r, g, b, 255].repeat(800) }.to_png();
    }
    format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="#{seed:06x}"/></svg>"##)
        .into_bytes()
}

fn write_twins(folder: &Path) {
    std::fs::create_dir_all(folder.join("pics")).unwrap();
    for (seed, name) in (900..).zip(PICTURES).filter(|(_, name)| name.contains("twin")) {
        std::fs::write(folder.join("pics").join(name), picture(name, seed)).unwrap();
    }
}

/// The files of one start, made once for all its sequences.
struct World {
    root: tempfile::TempDir,
    start: Start,
    /// The folder of the pictures the document was made with.
    originals: PathBuf,
    /// The document's file and what is in it before a sequence.
    file: Option<(PathBuf, Vec<u8>)>,
    bytes: BTreeMap<String, Vec<u8>>,
}

impl World {
    fn new(start: Start) -> World {
        let root = scratch();
        let home = root.path().join("home");
        std::fs::create_dir_all(home.join("pics")).unwrap();
        let mut bytes = BTreeMap::new();
        for (seed, name) in (100..).zip(PICTURES) {
            let path = home.join("pics").join(name);
            std::fs::write(&path, picture(name, seed)).unwrap();
            // Old enough for its size and time to vouch for it.
            let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
            file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(100)).unwrap();
            bytes.insert(name.to_string(), picture(name, seed));
        }
        let mut world = World { originals: home.join("pics"), root, start, file: None, bytes };
        if start == Start::NeverSaved {
            return world;
        }
        let mut file = home.join("doc.designcraft");
        world.placed().execute("file.saveAs", &json!({"path": file})).unwrap();
        if start == Start::Moved {
            let after = world.root.path().join("after");
            std::fs::rename(&home, &after).unwrap();
            write_twins(&home);
            world.originals = after.join("pics");
            file = after.join("doc.designcraft");
        }
        let stored = std::fs::read(&file).unwrap();
        world.file = Some((file, stored));
        world
    }

    /// A document never saved, with the pictures placed one by one.
    fn placed(&self) -> Session {
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        for (i, name) in PICTURES.iter().enumerate() {
            let path = self.originals.join(name);
            // Left of the page, also after a paste: every save draws the page's preview, and would decode the pictures on it.
            let x = 50 * i as i32 - 400;
            s.execute("file.place", &json!({"path": path, "embed": name.starts_with("embedded"), "x": x, "y": 40})).unwrap();
        }
        wait(&mut s);
        s
    }

    /// The places the document at the start knows: a moved one also the place each picture had before.
    fn known(&self) -> Known {
        let before = (self.start == Start::Moved).then(|| self.root.path().join("home/pics"));
        let folders: Vec<PathBuf> = before.into_iter().chain([self.originals.clone()]).collect();
        PICTURES.iter().map(|name| (name.to_string(), folders.iter().map(|folder| folder.join(name)).collect())).collect()
    }

    /// What the background check makes of `known`: a linked picture found at another place than its link's is linked there.
    fn checked(&self, known: &Known) -> Known {
        let mut known = known.clone();
        for (name, places) in &mut known {
            if name.starts_with("linked")
                && let Some(found) = places.iter().find(|place| place.starts_with(&self.originals)).cloned()
                && places.first() != Some(&found)
            {
                *places = vec![found];
            }
        }
        known
    }
}

/// What the active document and the saved files know, by the steps alone.
struct Model<'a> {
    world: &'a World,
    check: Check,
    /// Where this sequence saves its documents.
    folder: PathBuf,
    file: Option<PathBuf>,
    live: Known,
    undo: Vec<Known>,
    redo: Vec<Known>,
    files: BTreeMap<PathBuf, Known>,
    /// The check of the active document has results nobody has applied.
    unchecked: bool,
}

impl<'a> Model<'a> {
    fn new(world: &'a World, check: Check, folder: PathBuf) -> Self {
        let mut model = Model {
            world,
            check,
            folder,
            file: None,
            live: Known::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            files: BTreeMap::new(),
            unchecked: false,
        };
        match &world.file {
            Some((file, _)) => {
                model.files.insert(file.clone(), world.known());
                model.open(file);
            }
            None => {
                for name in PICTURES {
                    model.undo.push(model.live.clone());
                    model.live.insert(name.to_string(), vec![world.originals.join(name)]);
                }
            }
        }
        model
    }

    fn open(&mut self, file: &Path) {
        self.live = self.files[file].clone();
        self.file = Some(file.to_path_buf());
        (self.undo, self.redo, self.unchecked) = (Vec::new(), Vec::new(), false);
        match self.check {
            Check::Pending => self.unchecked = true,
            Check::Done => self.live = self.world.checked(&self.live),
            Check::Undone => self.redo.push(self.world.checked(&self.live)),
        }
    }

    /// The file step number `i` saves a document as.
    fn target(&self, i: usize) -> PathBuf {
        self.folder.join(format!("deep/{i}/doc.designcraft"))
    }

    /// Take `step`, the `i`th → whether there is anything to do for it.
    fn take(&mut self, step: Step, i: usize) -> bool {
        match step {
            Step::Save => {
                let Some(file) = self.file.clone() else { return false };
                self.files.insert(file, self.live.clone());
            }
            Step::SaveAs => {
                let file = self.target(i);
                self.files.insert(file.clone(), self.live.clone());
                self.file = Some(file);
            }
            Step::Undo => {
                let Some(before) = self.undo.pop() else { return false };
                self.redo.push(std::mem::replace(&mut self.live, before));
            }
            Step::Redo => {
                let Some(after) = self.redo.pop() else { return false };
                self.undo.push(std::mem::replace(&mut self.live, after));
            }
            Step::PasteIntoNew | Step::PasteIntoSaved => {
                if self.live.is_empty() {
                    return false;
                }
                self.file = matches!(step, Step::PasteIntoSaved).then(|| self.target(i));
                if let Some(file) = self.file.clone() {
                    self.files.insert(file, Known::new());
                }
                (self.undo, self.redo, self.unchecked) = (vec![Known::new()], Vec::new(), false);
            }
            Step::Reopen => {
                let Some(file) = self.file.clone() else { return false };
                self.open(&file);
            }
        }
        true
    }
}

fn open(s: &mut Session, file: &Path, check: Check) {
    s.execute("file.open", &json!({"path": file})).unwrap();
    match check {
        Check::Pending => {}
        Check::Done => wait(s),
        Check::Undone => {
            s.execute("guide.add", &json!({"orientation": "vertical", "position": 20})).unwrap();
            wait(s);
            s.execute("edit.undo", &json!({})).unwrap();
        }
    }
}

fn save_as(s: &mut Session, file: &Path) {
    write_twins(file.parent().unwrap());
    s.execute("file.saveAs", &json!({"path": file})).unwrap();
}

fn act(s: &mut Session, step: Step, target: &Path, check: Check) {
    match step {
        Step::Save => drop(s.execute("file.save", &json!({})).unwrap()),
        Step::SaveAs => save_as(s, target),
        Step::Undo => drop(s.execute("edit.undo", &json!({})).unwrap()),
        Step::Redo => drop(s.execute("edit.redo", &json!({})).unwrap()),
        Step::PasteIntoNew | Step::PasteIntoSaved => {
            s.execute("edit.selectAll", &json!({})).unwrap();
            s.execute("edit.copy", &json!({})).unwrap();
            s.execute("file.new", &json!({})).unwrap();
            if matches!(step, Step::PasteIntoSaved) {
                save_as(s, target);
            }
            s.execute("edit.paste", &json!({})).unwrap();
        }
        Step::Reopen => {
            let file = PathBuf::from(s.doc().unwrap().path.clone().unwrap());
            s.execute("file.close", &json!({})).unwrap();
            open(s, &file, check);
        }
    }
}

/// The places the active document's records lead to.
fn places(s: &Session) -> Known {
    let st = s.doc().unwrap();
    let document = st.path.as_deref().map(Path::new);
    let of = |a: &Asset| crate::asset_io::candidates(&LinkedSource::of(a, document).unwrap());
    st.doc.assets.values().map(|a| (a.name.clone(), of(a))).collect()
}

/// `relative` taken from `folder`, by name alone.
fn joined(folder: &Path, relative: &str) -> PathBuf {
    let mut out = folder.to_path_buf();
    for part in Path::new(relative).components() {
        match part {
            Component::Normal(name) => out.push(name),
            Component::ParentDir => assert!(out.pop()),
            other => panic!("{relative}: {other:?}"),
        }
    }
    out
}

/// The status and the export of each picture are those of the files at the places `known`, as they are now.
fn check_files(s: &mut Session, world: &World, known: &Known, case: &str) {
    let rows = s.execute("links.list", &json!({})).unwrap();
    let assets = s.doc().unwrap().doc.assets.clone();
    assert_eq!(assets.len(), known.len(), "{case}");
    for a in assets.values() {
        let (places, original) = (&known[&a.name], &world.bytes[&a.name]);
        let there: Vec<Vec<u8>> = places.iter().filter_map(|place| std::fs::read(place).ok()).collect();
        let status = match there.first() {
            _ if a.name.starts_with("embedded") => "embedded",
            _ if there.contains(original) => "ok",
            Some(_) => "modified",
            None => "missing",
        };
        // An embedded picture is its own bytes; an export of a changed file takes it as it is now; a missing one leaves
        // the stored preview, if any.
        let written = match status {
            "modified" if a.name.starts_with("linked") => there.first().cloned(),
            "missing" if a.name.starts_with("linked") => None,
            _ => Some(original.clone()),
        };
        let row = rows.as_array().unwrap().iter().find(|row| row["asset"] == a.id.0).unwrap();
        assert_eq!(row["status"], status, "{case}: {}", a.name);
        a.data.evict();
        let out = a.output_bytes().ok().filter(|out| !out.proxied).map(|out| out.bytes.to_vec());
        assert!(out == written, "{case}: {} ({status}): the export has other bytes", a.name);
    }
}

fn run(world: &World, check: Check, steps: &[Step], folder: PathBuf) {
    let case = format!("{:?}, check {check:?}, {steps:?}", world.start);
    let mut model = Model::new(world, check, folder.clone());
    let mut s = match &world.file {
        Some((file, stored)) => {
            std::fs::write(file, stored).unwrap();
            let mut s = Session::new();
            open(&mut s, file, check);
            s
        }
        None => world.placed(),
    };
    for (i, step) in steps.iter().enumerate() {
        assert!(model.take(*step, i), "{case}");
        act(&mut s, *step, &model.target(i), check);
    }
    assert_eq!(places(&s), model.live, "{case}: the document");

    if let (Some(Step::Save | Step::SaveAs), Some(file)) = (steps.last(), &model.file) {
        let stored = designcraft_format::load(&std::fs::read(file).unwrap()).unwrap();
        assert_eq!(stored.assets.len(), model.live.len(), "{case}: the saved file");
        for a in stored.assets.values() {
            let known = &model.live[&a.name];
            assert_eq!(a.link.as_deref().map(Path::new), known.first().map(PathBuf::as_path), "{case}: the saved link of {}", a.name);
            let relative = joined(file.parent().unwrap(), a.link_relative.as_deref().unwrap());
            assert_eq!(Some(&relative), known.last(), "{case}: the saved relative path of {}", a.name);
        }
        let mut again = Session::new();
        open(&mut again, file, Check::Pending);
        assert_eq!(places(&again), model.live, "{case}: opened again");
    }

    if model.unchecked {
        model.live = world.checked(&model.live);
    }
    wait(&mut s);
    assert_eq!(places(&s), model.live, "{case}: after the check");
    check_files(&mut s, world, &model.live, &case);
    let away = world.root.path().join("away");
    std::fs::rename(&world.originals, &away).unwrap();
    check_files(&mut s, world, &model.live, &format!("{case}, the originals gone"));
    std::fs::rename(&away, &world.originals).unwrap();
    drop(s);
    let _ = std::fs::remove_dir_all(folder);
}

/// Every sequence of up to `most` steps that each have something to do.
fn sequences(world: &World, check: Check, most: usize) -> Vec<Vec<Step>> {
    let mut all = vec![Vec::new()];
    let mut from = 0;
    for _ in 0..most {
        let to = all.len();
        for at in from..to {
            for step in ALL {
                let mut steps = all[at].clone();
                steps.push(step);
                let mut model = Model::new(world, check, PathBuf::from("unused"));
                if steps.iter().enumerate().all(|(i, step)| model.take(*step, i)) {
                    all.push(steps);
                }
            }
        }
        from = to;
    }
    all
}

/// [`DRAWN`] sequences of [`STEPS`] steps that each have something to do, always the same ones.
fn drawn(world: &World, check: Check) -> Vec<Vec<Step>> {
    // One draw for each case: its place in the table is the seed.
    let mut random = CASES.iter().position(|case| *case == (world.start, check)).unwrap() as u32;
    let mut draw = || {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ALL[(random >> 16) as usize % ALL.len()]
    };
    let sequence = |_| {
        let mut model = Model::new(world, check, PathBuf::from("unused"));
        let mut steps = Vec::new();
        while steps.len() < STEPS {
            let step = draw();
            if model.take(step, steps.len()) {
                steps.push(step);
            }
        }
        steps
    };
    (0..DRAWN).map(sequence).collect()
}

/// The sequences to run for a case: every short one, the [`KNOWN`] ones and some drawn, or all with [`RUN_ALL`] set.
fn chosen(world: &World, check: Check) -> Vec<Vec<Step>> {
    if std::env::var_os(RUN_ALL).is_some() {
        return sequences(world, check, STEPS);
    }
    let known = KNOWN.iter().filter(|(start, at, _)| (*start, *at) == (world.start, check)).map(|(_, _, steps)| steps.to_vec());
    sequences(world, check, EVERY).into_iter().chain(known).chain(drawn(world, check)).collect()
}

/// Runs the short sequences and a fixed choice of longer ones. Set `DESIGNCRAFT_TEST_ALL_LINK_SEQUENCES=1` to run every
/// sequence of up to four steps, which takes many minutes.
#[test]
fn a_document_knows_the_same_files_after_any_sequence_of_steps() {
    let workers = std::thread::available_parallelism().map_or(1, usize::from).min(8);
    std::thread::scope(|scope| {
        for worker in 0..workers {
            scope.spawn(move || {
                for start in [Start::InPlace, Start::Moved, Start::NeverSaved] {
                    let world = World::new(start);
                    for (_, check) in CASES.into_iter().filter(|(at, _)| *at == start) {
                        for (n, steps) in chosen(&world, check).iter().enumerate().filter(|(n, _)| n % workers == worker) {
                            run(&world, check, steps, world.root.path().join(format!("{check:?}-{n}")));
                        }
                    }
                }
            });
        }
    });
}

/// A recovery entry of a moved document, and of a document never saved that took a picture from it, know both places too.
#[test]
fn a_recovered_document_knows_the_same_files() {
    let world = World::new(Start::Moved);
    let (file, _) = world.file.as_ref().unwrap();
    for paste in [false, true] {
        let mut s = Session::new();
        open(&mut s, file, Check::Pending);
        if paste {
            act(&mut s, Step::PasteIntoNew, Path::new("unused"), Check::Pending);
        } else {
            s.execute("guide.add", &json!({"orientation": "vertical", "position": 20})).unwrap();
        }
        let dir = world.root.path().join(format!("recovery-{paste}"));
        s.execute("file.recovery.save", &json!({"dir": dir})).unwrap();
        drop(s);
        let mut s = Session::new();
        s.execute("file.recovery.open", &json!({"dir": dir})).unwrap();
        assert_eq!(places(&s), world.known(), "pasted: {paste}");
    }
}
