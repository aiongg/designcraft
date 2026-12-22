//! PDF export presets (preset kind `pdfExport`): what the exports make of a saved preset, what a
//! preset keeps, and the names it may take.

use std::sync::Arc;

use craft_host::{MemorySections, SectionStore};
use craft_settings::presets::PRESETS_SECTION;
use designcraft_engine::Session;
use designcraft_engine::presets::Place;
use serde_json::{Value, json};

const KIND: &str = "pdfExport";

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn refusal(s: &mut Session, id: &str, params: Value) -> String {
    match s.execute(id, &params) {
        Ok(r) => panic!("{id} {params} gave {r}"),
        Err(e) => e.to_string(),
    }
}

fn session() -> Session {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"pages": 1}));
    run(&mut s, "frame.create", json!({"rect": [72, 72, 300, 200], "content": "text", "text": "Preset"}));
    s
}

fn save(s: &mut Session, name: &str, settings: &Value) {
    run(s, "preset.save", json!({"kind": KIND, "name": name, "settings": settings}));
}

fn settings(s: &mut Session, name: &str) -> Value {
    run(s, "preset.get", json!({"kind": KIND, "name": name}))["settings"].clone()
}

/// `file.exportPdf` with `params`, the same file for the same settings.
fn export(s: &mut Session, mut params: Value) -> Value {
    params["created"] = json!(1_700_000_000);
    run(s, "file.exportPdf", params)
}

fn import(s: &mut Session, name: &str, text: &str) -> Result<Value, String> {
    let base64 = designcraft_engine::cmd::base64_encode(text.as_bytes());
    s.execute("preset.import", &json!({"kind": KIND, "name": name, "base64": base64})).map_err(|e| e.to_string())
}

/// A saved preset exports the file its settings give when they are named in the call, by its name
/// in any case, under the keys the call adds. `[Default]` is the command's defaults until the user
/// saves one, and again after that one is deleted.
#[test]
fn a_saved_preset_exports_as_its_settings_do() {
    let mut s = session();
    let shop = json!({"standard": "x4", "marks": {"crop": true, "weight": 0.5}});
    let mut kept = shop.clone();
    kept["description"] = json!("For the print shop");
    save(&mut s, "Shop", &kept);

    let by_name = export(&mut s, json!({"preset": "shop"}));
    assert_eq!(by_name["base64"], export(&mut s, shop.clone())["base64"]);
    assert_eq!(by_name["preset"], json!({"name": "Shop", "source": "user", "ignored": []}));

    let mut without_crop = shop.clone();
    without_crop["marks"]["crop"] = json!(false);
    let over = export(&mut s, json!({"preset": "Shop", "marks": {"crop": false}}));
    assert_eq!(over["base64"], export(&mut s, without_crop)["base64"], "a key of the call changes only itself");
    assert_ne!(over["base64"], by_name["base64"]);

    let plain = export(&mut s, json!({}))["base64"].clone();
    let default = export(&mut s, json!({"preset": "[default]"}));
    assert_eq!((&default["base64"], &default["preset"]["source"]), (&plain, &json!("builtIn")));
    save(&mut s, "[Default]", &shop);
    let mine = export(&mut s, json!({"preset": "[Default]"}));
    assert_eq!((&mine["base64"], &mine["preset"]["source"]), (&by_name["base64"], &json!("user")));
    run(&mut s, "preset.delete", json!({"kind": KIND, "names": ["[Default]"]}));
    assert_eq!(export(&mut s, json!({"preset": "[Default]"}))["base64"], plain);

    let unknown = refusal(&mut s, "file.exportPdf", json!({"preset": "Nope"}));
    assert!(unknown.contains("Shop") && unknown.contains("PDF/X-4"), "both lists: {unknown}");
    refusal(&mut s, "file.print", json!({"printer": "Office", "dryRun": true, "preset": "Shop"}));
}

/// Books and packages take a saved preset: a merge of chapters refuses its standard by the
/// preset's name, as it does a built-in's.
#[test]
fn books_and_packages_take_a_saved_preset() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new();
    run(&mut s, "book.new", json!({"path": dir.path().join("book.dcbook")}));
    for name in ["a.designcraft", "b.designcraft"] {
        let path = dir.path().join(name);
        run(&mut s, "file.new", json!({}));
        run(&mut s, "file.saveAs", json!({"path": path}));
        run(&mut s, "file.close", json!({}));
        run(&mut s, "book.add", json!({"path": path}));
    }
    save(&mut s, "Plain", &json!({"bleed": true, "tagged": true}));
    save(&mut s, "Press", &json!({"standard": "x4"}));
    let book = run(&mut s, "book.exportPdf", json!({"preset": "plain"}));
    assert_eq!(book["preset"]["name"], "Plain", "{book}");
    assert!(refusal(&mut s, "book.exportPdf", json!({"preset": "press"})).contains("Press"));

    run(&mut s, "file.new", json!({}));
    let package = run(&mut s, "file.package", json!({"dir": dir.path().join("package"), "pdf": {"preset": "press"}}));
    assert_eq!(package["preset"]["name"], "Press");
    let pdf = package["files"].as_array().unwrap().iter().filter_map(Value::as_str).find(|f| f.ends_with(".pdf")).unwrap().to_owned();
    let bytes = std::fs::read(pdf).unwrap();
    assert!(bytes.windows(b"PDF/X-4".len()).any(|w| w == b"PDF/X-4"), "the package's PDF has the preset's standard");
}

/// Every built-in preset without a standard exports a book whose chapters merge. What a merged file can't keep of a
/// preset is left out and named, and hidden layers with it, which would show without PDF layers. The same option in the
/// call is refused.
#[test]
fn a_merged_book_takes_presets_without_what_it_cannot_keep() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new();
    run(&mut s, "book.new", json!({"path": dir.path().join("book.dcbook")}));
    for name in ["a.designcraft", "b.designcraft"] {
        let path = dir.path().join(name);
        run(&mut s, "file.new", json!({}));
        run(&mut s, "file.saveAs", json!({"path": path}));
        run(&mut s, "file.close", json!({}));
        run(&mut s, "book.add", json!({"path": path}));
    }
    let list = run(&mut s, "preset.list", json!({"kind": KIND, "settings": true}));
    let plain = |p: &&Value| p["settings"]["standard"].as_str().is_none_or(|x| x == "none");
    for p in list.as_array().unwrap().iter().filter(plain) {
        run(&mut s, "book.exportPdf", json!({"preset": p["name"]}));
    }

    save(&mut s, "Proof", &json!({"fastWebView": true, "compatibility": "1.5", "createLayers": true, "layers": "all", "bleed": true}));
    let named = |s: &mut Session, p: Value| -> Vec<bool> {
        let warnings = run(s, "book.exportPdf", p)["warnings"].to_string();
        ["fastWebView", "compatibility", "createLayers", "layers", "bleed"].map(|key| warnings.contains(key)).to_vec()
    };
    assert_eq!(named(&mut s, json!({"preset": "Proof"})), [true, true, true, true, false]);
    assert_eq!(named(&mut s, json!({"preset": "Proof", "fastWebView": false})), [false, true, true, true, false], "the call turned it off");
    assert!(refusal(&mut s, "book.exportPdf", json!({"preset": "Proof", "thumbnails": true})).contains("thumbnails"));
}

/// A password in the settings `preset.save` is given is refused by its key, whatever it is in: before the settings
/// are read, whose refusals could repeat it.
#[test]
fn a_refused_save_repeats_no_password() {
    let mut s = session();
    for settings in [
        json!({"output": [{"openPassword": "tiger"}]}),
        json!({"compression": {"color": {"openPassword": "tiger"}}}),
        json!({"compatibility": {"openPassword": "tiger"}}),
        json!({"later": {"openPassword": ["tiger"]}}),
        json!({"userPassword": "tiger", "standard": "x9"}),
        json!({"encryptionKey": "tiger"}),
    ] {
        let e = refusal(&mut s, "preset.save", json!({"kind": KIND, "name": "Bad", "settings": settings}));
        assert!(!e.contains("tiger") && ["assword`", "encryptionKey`"].iter().any(|key| e.contains(key)), "{settings}: {e}");
    }
    let e = refusal(&mut s, "preset.save", json!({"kind": KIND, "name": "Bad", "settings": "tiger"}));
    assert!(!e.contains("tiger") && e.contains("settings"), "{e}");
}

/// `preset.save` refuses what is chosen for one job, what the export refuses and an option it
/// doesn't know, by name. A preset file from elsewhere loses its passwords and job options, and
/// the import says so; what is written holds no password.
#[test]
fn a_preset_keeps_no_password_and_no_job_option() {
    let store = Arc::new(MemorySections::default());
    let mut s = session();
    s.set_preset_place(Place::Sections(store.clone()));
    for (settings, says) in [
        (json!({"pages": "1-2"}), "pages"),
        (json!({"security": {"openPassword": "tiger"}}), "security"),
        (json!({"standard": "x4", "compatibility": "1.7"}), "compatibility"),
        (json!({"holographic": true}), "holographic"),
        (json!({"description": "x".repeat(2001)}), "description"),
    ] {
        let e = refusal(&mut s, "preset.save", json!({"kind": KIND, "name": "Bad", "settings": settings}));
        assert!(e.contains(says) && !e.contains("tiger"), "{settings}: {e}");
    }
    let file = json!({
        "format": KIND, "version": 1, "bleed": true, "pages": "2", "security": {"openPassword": "tiger"},
        "output": {"registry": "http://www.color.org", "Password": "tiger"}, "userPassword": "tiger", "later": [{"PASSWORDS": ["tiger"], "b": 1}],
        "marks": {"crop": true, "encryptionKey": "tiger"}, "permissionBits": "tiger",
    });
    let r = import(&mut s, "Client.json", &file.to_string()).unwrap();
    let notes = r["converted"][0]["notes"].to_string();
    for key in ["pages", "security", "output", "userPassword", "later", "marks", "permissionBits"] {
        assert!(notes.contains(key), "{key} is named: {notes}");
    }
    let kept = settings(&mut s, "Client");
    assert_eq!((&kept["bleed"], &kept["output"]["registry"], &kept["pages"]), (&json!(true), &json!("http://www.color.org"), &Value::Null));
    let written = serde_json::to_string(&store.read(PRESETS_SECTION)).unwrap();
    assert!(!written.contains("tiger"), "{written}");
}

/// The file of a preset that was edited by hand is exported without the passwords and job options
/// in it, and with everything else, options of a newer version included. One that can't be read is
/// refused, as its passwords can't be found, and the refusal repeats nothing of it.
#[test]
fn an_exported_preset_file_holds_no_password() {
    let store = Arc::new(MemorySections::default());
    let edited = json!({
        "format": KIND, "version": 1, "bleed": true, "pages": "2", "openPassword": "tiger",
        "security": {"permissionsPassword": "tiger"}, "holographic": {"foil": 2, "Password": "tiger"},
    });
    let newer = json!({"format": KIND, "version": 2, "openPassword": "tiger"});
    let table = json!({KIND: {"Edited": edited.to_string(), "Newer": newer.to_string(), "Cut": &edited.to_string()[..90]}});
    store.write(PRESETS_SECTION, serde_json::from_value(table).unwrap());
    let mut s = session();
    s.set_preset_place(Place::Sections(store));

    let file = run(&mut s, "preset.export", json!({"kind": KIND, "name": "edited"}));
    assert_eq!(file["name"], "Edited");
    let bytes = designcraft_engine::cmd::base64_decode(file["base64"].as_str().unwrap());
    let written: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(!written.to_string().contains("tiger"), "{written}");
    assert_eq!((&written["format"], &written["bleed"], &written["pages"]), (&json!(KIND), &json!(true), &Value::Null));
    assert_eq!(written["holographic"], json!({"foil": 2}));
    for name in ["Newer", "Cut"] {
        let e = refusal(&mut s, "preset.export", json!({"kind": KIND, "name": name}));
        assert!(e.contains(name) && !e.contains("tiger"), "{e}");
    }
}

/// A preset a newer version saved is used without the options this version doesn't have, which are
/// named and stay in its file; a value this version refuses is refused with the preset's name,
/// unless the call replaces it.
#[test]
fn a_preset_from_a_newer_version_is_used_without_what_is_new() {
    let store = Arc::new(MemorySections::default());
    let newer = json!({"format": KIND, "version": 1, "bleed": true, "holographic": {"foil": 2}});
    let refused = json!({"format": KIND, "version": 1, "standard": "x9"});
    let table = json!({KIND: {"Newer": newer.to_string(), "Refused": refused.to_string()}});
    store.write(PRESETS_SECTION, serde_json::from_value(table).unwrap());
    let mut s = session();
    s.set_preset_place(Place::Sections(store));

    let r = export(&mut s, json!({"preset": "Newer"}));
    assert_eq!(r["preset"]["ignored"], json!(["holographic"]));
    assert!(r["warnings"].to_string().contains("holographic"), "{r}");
    assert_eq!(r["base64"], export(&mut s, json!({"bleed": true}))["base64"]);
    assert_eq!(settings(&mut s, "Newer")["holographic"], json!({"foil": 2}));
    run(&mut s, "preset.duplicate", json!({"kind": KIND, "name": "Newer"}));

    let e = refusal(&mut s, "file.exportPdf", json!({"preset": "Refused"}));
    assert!(e.contains("standard") && e.contains("Refused"), "{e}");
    export(&mut s, json!({"preset": "Refused", "standard": "none"}));
}

/// A profile or flattener preset this computer lacks doesn't stop a preset from being kept: the
/// import names it, and the export that needs it refuses it.
#[test]
fn names_of_things_missing_here_are_kept_and_refused_in_use() {
    let mut s = session();
    let file = json!({
        "format": KIND, "version": 1, "flatten": "Client flattener",
        "output": {"conversion": "destination", "destination": "Press Hall 7"},
    });
    let r = import(&mut s, "Client.json", &file.to_string()).unwrap();
    let notes = r["converted"][0]["notes"].to_string();
    assert!(notes.contains("Press Hall 7") && notes.contains("Client flattener"), "{notes}");
    assert_eq!(settings(&mut s, "Client")["output"]["destination"], "Press Hall 7");
    let e = refusal(&mut s, "file.exportPdf", json!({"preset": "Client"}));
    assert!(e.contains("Press Hall 7") && e.contains("Client"), "{e}");
}

/// No preset takes a name that means something else in the dialog or a built-in's, `[Default]`
/// aside; an import under such a name takes another, and a copy of any built-in gets a usable one.
#[test]
fn names_that_mean_something_else_are_refused() {
    let mut s = session();
    let builtins: Vec<String> =
        run(&mut s, "preset.list", json!({"kind": KIND})).as_array().unwrap().iter().filter_map(|l| l["name"].as_str().map(str::to_owned)).collect();
    for name in ["Custom", "[Custom]", "[Other]", "current document settings", "", "desktop printing"] {
        refusal(&mut s, "preset.save", json!({"kind": KIND, "name": name, "settings": {}}));
    }
    refusal(&mut s, "preset.save", json!({"kind": KIND, "name": "x".repeat(101), "settings": {}}));
    let r = import(&mut s, "Desktop Printing.json", &json!({"format": KIND, "version": 1}).to_string()).unwrap();
    assert!(r["renamed"][0]["to"].as_str().is_some_and(|to| to != "Desktop Printing"), "{r}");

    for name in builtins {
        let copy = run(&mut s, "preset.duplicate", json!({"kind": KIND, "name": name}))["name"].as_str().unwrap().to_owned();
        assert_eq!(settings(&mut s, &copy), settings(&mut s, &name), "{name} as {copy}");
    }
}

/// `file.print` takes `[Default]` as the built-in, whatever the user saved under that name: an export's settings.
#[test]
fn a_print_with_the_default_preset_uses_the_built_in() {
    let mut s = session();
    save(&mut s, "[Default]", &json!({"fastWebView": true, "bleed": true}));
    run(&mut s, "file.print", json!({"printer": "Office", "preset": "[Default]", "dryRun": true}));
    assert!(refusal(&mut s, "file.print", json!({"printer": "Office", "preset": "Nowhere", "dryRun": true})).contains("[Default]"));
}

/// A file no preset can be named after gives a preset with a near name, counted as renamed; the marks that turn text
/// around are in neither the name nor the description. Another program's file takes no built-in's place, not even that of
/// `[Default]`, which the user may.
#[test]
fn a_file_name_no_preset_can_have_gives_a_near_one() {
    let mut s = session();
    let long = "x".repeat(255);
    for stem in [&long[..101], long.as_str(), "Client <A>", "Client \"A\"", "CON", "Shop."] {
        let r = import(&mut s, &format!("{stem}.joboptions"), PROVIDER).unwrap();
        assert_eq!((&r["renamed"][0]["from"], &r["added"]), (&json!(stem), &json!([])), "{r}");
        let to = r["renamed"][0]["to"].as_str().unwrap();
        assert!(to.chars().take(2).eq(stem.chars().take(2)), "{stem} as {to}");
        assert_eq!(r["converted"][0]["name"], to);
        settings(&mut s, to);
    }

    let r = import(&mut s, "Press\u{202e}FDP\u{200f}.joboptions", PROVIDER).unwrap();
    assert_eq!(r["added"], json!(["PressFDP"]), "{r}");
    assert!(settings(&mut s, "PressFDP")["description"].as_str().unwrap().contains("PressFDP.joboptions"));

    for on_conflict in ["rename", "replace"] {
        let base64 = designcraft_engine::cmd::base64_encode(PROVIDER.as_bytes());
        let p = json!({"kind": KIND, "name": "[Default].joboptions", "base64": base64, "onConflict": on_conflict});
        assert_eq!(run(&mut s, "preset.import", p)["renamed"].as_array().map(Vec::len), Some(1));
        assert_eq!(settings(&mut s, "[Default]"), json!({}), "{on_conflict}");
    }
}

/// The user's own `[Default]`, exported and deleted, is back after an import of its file. A later import asks for another name
/// or replaces it, as with any preset; no other built-in's name is taken.
#[test]
fn a_preset_file_brings_back_the_users_default() {
    let mut s = session();
    let file = |spreads: bool| json!({"format": KIND, "version": 1, "spreads": spreads}).to_string();
    save(&mut s, "[Default]", &json!({"spreads": true}));
    let made = run(&mut s, "preset.export", json!({"kind": KIND, "name": "[Default]"}));
    run(&mut s, "preset.delete", json!({"kind": KIND, "names": ["[Default]"]}));
    assert_eq!(settings(&mut s, "[Default]"), json!({}));
    let p = json!({"kind": KIND, "name": made["fileName"], "base64": made["base64"]});
    assert_eq!(run(&mut s, "preset.import", p.clone())["added"], json!(["[Default]"]));
    assert_eq!(settings(&mut s, "[Default]"), json!({"spreads": true}));
    assert_eq!(run(&mut s, "preset.import", p)["unchanged"], json!(["[Default]"]));

    let r = import(&mut s, "[Default].json", &file(false)).unwrap();
    assert_eq!((&r["renamed"][0]["from"], settings(&mut s, "[Default]")), (&json!("[Default]"), json!({"spreads": true})), "{r}");
    let base64 = designcraft_engine::cmd::base64_encode(file(false).as_bytes());
    let replace = json!({"kind": KIND, "name": "[Default].json", "base64": base64, "onConflict": "replace"});
    assert_eq!(run(&mut s, "preset.import", replace)["replaced"], json!(["[Default]"]));
    assert_eq!(settings(&mut s, "[Default]"), json!({"spreads": false}));
    assert_eq!(import(&mut s, "Desktop Printing.json", &file(true)).unwrap()["added"], json!([]));
}

/// A flattener preset the file names is looked up by a name one can have here: "High Resolution" is kept for the
/// built-in, so the file's own of that name is another.
#[test]
fn a_flattener_preset_of_a_reserved_name_is_another_one() {
    let mut s = session();
    let file = |name: &str| format!("<< /PDFX1aCheck true /FlattenerPreset << /PresetSelector /UseName /PresetName ({name}) >> >>");
    import(&mut s, "Reserved.joboptions", &file("High Resolution")).unwrap();
    let name = settings(&mut s, "Reserved")["flatten"].as_str().unwrap().to_owned();
    assert!(refusal(&mut s, "file.exportPdf", json!({"preset": "Reserved"})).contains(&name));
    run(&mut s, "preset.save", json!({"kind": "flattener", "name": name, "settings": {}}));
    export(&mut s, json!({"preset": "Reserved"}));

    import(&mut s, "Built in.joboptions", &file("[High Resolution]")).unwrap();
    export(&mut s, json!({"preset": "Built in"}));
}

/// A print provider's file, made for this test.
const PROVIDER: &str = "%!PS-Adobe-3.0
<< /CompatibilityLevel 1.4 /CheckCompliance [ /PDFX3:2003 ]
   /DownsampleColorImages true /ColorImageDownsampleType /Bicubic /ColorImageResolution 300 /ColorImageDownsampleThreshold 1.5
   /ColorImageFilter /DCTEncode /ColorImageDict << /QFactor 0.4 >>
   /ConvertColors /ConvertToCMYK /DestinationProfileSelector /UseName /DestinationProfileName (Press Hall 7)
   /AddCropMarks true /AddBleedMarks true /MarksWeight 0.25 /MarksOffset 6 /UseDocumentBleed true
   /PreserveOPIComments true /OpenPassword (tiger)
>> setdistillerparams";

/// A print provider's job-options file becomes a preset by its content, named after the file: what
/// it can't do is in the answer and in the preset's description, no password comes along, and the
/// same file again changes nothing. Once what this computer lacks is replaced, it exports.
#[test]
fn a_job_options_file_becomes_a_preset() {
    let mut s = session();
    let r = import(&mut s, "Provider interior.joboptions", PROVIDER).unwrap();
    let converted = &r["converted"][0];
    assert_eq!((&r["added"], &converted["name"]), (&json!(["Provider interior"]), &json!("Provider interior")));
    let notes = converted["notes"].to_string();
    for named in ["PreserveOPIComments", "Press Hall 7", "password"] {
        assert!(notes.contains(named), "{named}: {notes}");
    }
    let kept = settings(&mut s, "Provider interior");
    assert_eq!((&kept["standard"], &kept["marks"]["crop"], &kept["bleed"]), (&json!("x3"), &json!(true), &json!(true)));
    assert_eq!((&kept["compression"]["color"]["ppi"], &kept["compression"]["color"]["quality"]), (&json!(300.0), &json!("high")));
    let description = kept["description"].as_str().unwrap();
    assert!(description.contains("PreserveOPIComments") && description.contains("Press Hall 7"), "{description}");
    assert!(!kept.to_string().contains("tiger") && !r.to_string().contains("tiger"));
    assert_eq!(import(&mut s, "Provider interior.joboptions", PROVIDER).unwrap()["unchanged"], json!(["Provider interior"]));

    let e = refusal(&mut s, "file.exportPdf", json!({"preset": "Provider interior"}));
    assert!(e.contains("Press Hall 7"), "{e}");
    let done = export(&mut s, json!({"preset": "Provider interior", "output": {"destination": ""}}));
    assert_eq!(done["standard"], "x3", "{done}");
}

/// Files that are no presets are refused with the reason, and leave the presets as they were.
#[test]
fn files_that_are_no_presets_are_refused() {
    let mut s = session();
    save(&mut s, "Shop", &json!({"bleed": true}));
    let list = |s: &mut Session| run(s, "preset.list", json!({"kind": KIND, "settings": true}));
    let before = list(&mut s);
    let cases = [
        ("old.pdfs", "<< /AddCropMarks true >>".to_owned(), "older version"),
        ("cut.joboptions", "<< /AddCropMarks [ 1 2".to_owned(), "cut off"),
        ("deep.joboptions", format!("<< /A {} >>", "[".repeat(200)), "malformed"),
        ("large.joboptions", " ".repeat(1_000_001), "larger than 1 MB"),
        ("text.joboptions", "hello".to_owned(), "no settings block"),
        ("page.joboptions", "<< /PageSize [ 612 792 ] >>".to_owned(), "no PDF export settings"),
        ("bell\u{7}.joboptions", PROVIDER.to_owned(), "preset name"),
        ("print.json", json!({"format": "exportJob", "version": 1}).to_string(), "not PDF Export Presets"),
    ];
    for (name, text, says) in cases {
        let e = import(&mut s, name, &text).unwrap_err();
        assert!(e.contains(says), "{name}: {e}");
    }
    let base64 = designcraft_engine::cmd::base64_encode(b"{}");
    for (kind, format) in [(KIND, "pdfs"), ("exportJob", "joboptions")] {
        refusal(&mut s, "preset.import", json!({"kind": kind, "name": "a.json", "base64": base64, "format": format}));
    }
    assert_eq!(list(&mut s), before);
}
