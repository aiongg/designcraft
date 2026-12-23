//! Print presets: what a preset keeps, the names it may have, and what a job makes of it.

use std::sync::Arc;

use designcraft_doc::OutputKind;
use serde_json::{Map, Value, json};

use super::presets::{DEFAULT_PRESET, DOCUMENT_SETTINGS};
use super::run::print_with_backend;
use super::stored_paper;
use crate::Session;
use crate::cmd::export::{PRINT_KEYS, effective_params};
use crate::presets::Place;

fn session() -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 2})).unwrap();
    s
}

fn save(s: &mut Session, name: &str, settings: &Value) {
    s.execute("preset.save", &json!({"kind": "print", "name": name, "settings": settings})).unwrap();
}

/// Saves `settings` as another version wrote them, checked by nobody.
fn save_kept(s: &mut Session, name: &str, settings: &Value) {
    let keys: Vec<&String> = settings.as_object().unwrap().keys().collect();
    s.execute("preset.save", &json!({"kind": "print", "name": name, "settings": {}, "keep": keys, "from": settings})).unwrap();
}

fn get(s: &mut Session, name: &str) -> Value {
    s.execute("preset.get", &json!({"kind": "print", "name": name})).unwrap()["settings"].clone()
}

fn print(s: &mut Session, params: Value) -> Result<Value, String> {
    let mut params = params;
    params["printer"] = json!("Office");
    params["dryRun"] = json!(true);
    s.execute("file.print", &params).map_err(|e| e.to_string())
}

/// A value of the setting `key` that differs from its default. A setting added to `PRINT_KEYS` needs one here.
fn sample(key: &str) -> Value {
    match key {
        "spreads" | "slug" | "compressImages" | "tagged" | "textAsBlack" | "grayscale" | "reverseOrder" | "asBitmap" | "nonPrinting"
        | "allSpotsToProcess" | "negative" | "simulateOverprint" => json!(true),
        "collate" | "printBlankPages" => json!(false),
        "bleed" => json!([9.0, 9.0, 0.0, 4.5]),
        "marks" => json!({"crop": true, "type": "japanese"}),
        "standard" => json!("x4"),
        "compression" => json!({"color": {"downsample": "bicubic", "ppi": 150.0}}),
        "output" => json!({"conversion": "destination"}),
        "flatten" => json!("high"),
        "copies" => json!(3),
        "duplex" => json!("longEdge"),
        "scaling" => json!("exact"),
        "colorMode" => json!("gray"),
        "colorManagement" => json!({"handling": "printer"}),
        "sequence" => json!("odd"),
        "sendData" => json!("optimized"),
        "outputResolution" | "plateResolution" | "bitmapResolution" => json!(200),
        "fonts" => json!("complete"),
        "pagesPerJob" => json!(1),
        "layers" => json!("all"),
        "guides" => json!({"rulers": true}),
        "inks" => json!([{"ink": "Cyan", "print": false}]),
        "flip" => json!("horizontal"),
        "separationsOutput" => json!("proof"),
        "paper" => json!({"size": "a4"}),
        "orientation" => json!("landscape"),
        "position" => json!("topLeft"),
        "scale" => json!({"width": 50.0, "height": 40.0}),
        "tile" => json!({"mode": "auto", "overlap": 9.0}),
        "thumbnails" => json!({"perSheet": 4}),
        other => panic!("no sample for the setting `{other}`"),
    }
}

/// Every setting, with a value of this version, one of a later version and a member of a later version, and a setting of a
/// later version: the store gives back what it was given, also after an export and an import. A save refuses what the
/// document's settings refuse unless it is kept from elsewhere, and a job with the preset is the job with its settings.
#[test]
fn a_preset_keeps_every_setting_and_prints_as_its_settings() {
    let dir = tempfile::tempdir().unwrap();
    let mut refusals = 0;
    for place in [Place::default(), Place::Folder(Some(dir.path().to_owned()))] {
        let mut s = session();
        s.set_preset_place(place);
        for key in PRINT_KEYS.iter().copied().chain(["fromLater"]) {
            let known = key != "fromLater";
            let mut values = vec![json!("fromLater"), json!({"fromLater": [1.5, {"a": true}]})];
            if known {
                values.push(sample(key));
            }
            for value in values {
                let settings = json!({key: value});
                let stored = s.execute("document.outputSettings", &json!({"kind": "print", "settings": settings})).is_ok();
                let checked = s.execute("preset.save", &json!({"kind": "print", "name": "One", "settings": settings}));
                assert_eq!(checked.is_ok(), stored, "{settings}");
                if let Err(e) = checked {
                    refusals += 1;
                    assert!(known || e.to_string().contains("`fromLater`"), "{e}");
                }
                save_kept(&mut s, "One", &settings);
                assert_eq!(get(&mut s, "One"), settings);

                let file = s.execute("preset.export", &json!({"kind": "print", "name": "One"})).unwrap();
                s.execute("preset.delete", &json!({"kind": "print", "names": ["One"]})).unwrap();
                s.execute("preset.import", &json!({"base64": file["base64"], "name": file["fileName"]})).unwrap();
                assert_eq!(get(&mut s, "One"), settings, "imported");

                let expected = if known { settings.clone() } else { json!({}) };
                let expected = s.execute("file.printSummary", &expected);
                let described = s.execute("file.printSummary", &json!({"preset": "One"}));
                match (described, expected) {
                    (Ok(mut described), Ok(expected)) => {
                        let preset = described.as_object_mut().unwrap().remove("preset").unwrap();
                        assert_eq!(preset["ignored"], if known { json!([]) } else { json!([key]) });
                        if known {
                            assert_eq!(described, expected, "{settings}");
                        }
                    }
                    // Refused as a setting, or only once it meets the document and its paper.
                    (Err(e), Err(given)) => {
                        let e = e.to_string();
                        assert!(e.ends_with("(from the print preset `One`)") || e == given.to_string(), "{e}");
                    }
                    // Kept settings that the job's colour mode has no use for are left out, where a given one is refused.
                    (Ok(described), Err(given)) if ["flip", "negative", "simulateOverprint"].contains(&key) => {
                        let plain = s.execute("file.printSummary", &json!({})).unwrap();
                        assert_eq!(described["groups"], plain["groups"], "{settings}: {given}");
                    }
                    (described, expected) => panic!("{settings}: {described:?}, not {expected:?}"),
                }
            }
        }
    }
    assert!(refusals > PRINT_KEYS.len(), "the values of a later version are refused: {refusals}");
}

/// `preset` of a print: the call's keys go over the preset's, which are checked only where they stay, and PDF presets and
/// the document's settings stay apart from print presets.
#[test]
fn a_print_takes_its_settings_from_the_preset_it_names() {
    let mut s = session();
    save(&mut s, "Proof copy", &json!({"copies": 3, "collate": false, "marks": {"crop": true}, "scaling": "exact"}));
    s.execute("document.outputSettings", &json!({"kind": "print", "settings": {"copies": 9}})).unwrap();

    let r = print(&mut s, json!({"preset": "proof COPY"})).unwrap();
    assert_eq!((&r["copies"], &r["preset"]), (&json!(3), &json!({"name": "Proof copy", "source": "user", "ignored": []})));
    assert_eq!(print(&mut s, json!({"preset": "Proof copy", "copies": 2})).unwrap()["copies"], 2);
    let r = print(&mut s, json!({"preset": DEFAULT_PRESET})).unwrap();
    assert_eq!((&r["copies"], &r["preset"]["source"]), (&json!(1), &json!("builtIn")));
    save(&mut s, DEFAULT_PRESET, &json!({"copies": 4}));
    assert_eq!(print(&mut s, json!({"preset": DEFAULT_PRESET})).unwrap()["copies"], 4);
    assert_eq!(print(&mut s, json!({})).unwrap()["copies"], 1, "a print that names no preset has the command's defaults");

    let pdf = print(&mut s, json!({"preset": "PDF/X-4"})).unwrap();
    assert!(pdf.get("preset").is_none() && pdf["copies"] == 1, "a built-in PDF preset is no print preset: {pdf}");
    let both = print(&mut s, json!({"preset": "Proof copy", "useDocumentSettings": true})).unwrap_err();
    assert!(both.contains("not both"), "{both}");
    let unknown = print(&mut s, json!({"preset": "Nope"})).unwrap_err();
    assert!(["Nope", "Proof copy", DEFAULT_PRESET, "PDF/X-4"].iter().all(|name| unknown.contains(name)), "{unknown}");
    assert!(s.execute("file.exportPdf", &json!({"preset": "Proof copy"})).is_err(), "Export PDF takes no print preset");

    // Two settings that can't go together, and a profile that isn't installed.
    for (name, settings, instead) in [
        ("Odd", json!({"spreads": true, "sequence": "odd"}), json!({"spreads": false})),
        ("Far", json!({"colorMode": "cmyk", "colorManagement": {"profile": "No Such Profile"}}), json!({"colorManagement": null})),
    ] {
        save_kept(&mut s, name, &settings);
        let refused = print(&mut s, json!({"preset": name})).unwrap_err();
        assert!(refused.contains(&format!("(from the print preset `{name}`)")), "{refused}");
        let mut call = instead;
        call["preset"] = json!(name);
        print(&mut s, call).unwrap();
    }
}

/// A preset's printer and the paper of its own go under the keys of the call: the paper goes with its printer, and a file has no
/// use for either. A document keeps neither.
#[test]
fn a_print_goes_to_the_printer_of_its_preset() {
    let mut s = session();
    save(&mut s, "Big", &json!({"printer": "Press", "media": "Tabloid", "copies": 2}));
    let runs_with = |s: &Session, given: Value| {
        let mut given = given;
        given["preset"] = json!("Big");
        let params = effective_params(s, "file.print", OutputKind::Print, &given).unwrap();
        assert_eq!(params["copies"], 2);
        (params["printer"].clone(), params["media"].clone())
    };
    let none = Value::Null;
    for (given, expected) in [
        (json!({}), (json!("Press"), json!("Tabloid"))),
        (json!({"printer": "Press"}), (json!("Press"), json!("Tabloid"))),
        (json!({"printer": "Office"}), (json!("Office"), none.clone())),
        (json!({"printer": null}), (none.clone(), none.clone())),
        (json!({"media": "A4"}), (json!("Press"), json!("A4"))),
        (json!({"paper": {"size": "a4"}}), (json!("Press"), none.clone())),
        (json!({"path": "out.pdf"}), (none.clone(), none.clone())),
    ] {
        assert_eq!(runs_with(&s, given.clone()), expected, "{given}");
    }
    assert!(s.execute("document.outputSettings", &json!({"kind": "print", "settings": {"printer": "Press"}})).is_err());
    for settings in [json!({"media": "Tabloid"}), json!({"printer": ""}), json!({"printer": 3})] {
        let saved = s.execute("preset.save", &json!({"kind": "print", "name": "Bad", "settings": settings}));
        assert!(saved.is_err(), "{settings}");
        save_kept(&mut s, "Bad", &settings);
        let why = effective_params(&s, "file.print", OutputKind::Print, &json!({"preset": "Bad"})).unwrap_err().to_string();
        assert!(why.contains("(from the print preset `Bad`)"), "{why}");
    }
}

/// A paper of a queue comes with its preset to systems and calls that have no such queue: the job goes without it and says so. One
/// that the call names is refused there.
#[test]
fn a_presets_paper_that_the_job_cant_have_is_left_out() {
    let mut s = session();
    save(&mut s, "Big", &json!({"printer": "Press", "media": "Tabloid", "copies": 2}));
    for backend in [Some(craft_print::Backend::WindowsPdf), None] {
        let given = json!({"preset": "Big"});
        let mut params = effective_params(&s, "file.print", OutputKind::Print, &given).unwrap();
        let said = stored_paper::settle(&given, &mut params, backend, true).unwrap();
        assert!(said.contains("Tabloid"), "{said}");
        assert_eq!((&params["printer"], &params["copies"], params.get("media")), (&json!("Press"), &json!(2), None));
    }
    let mut sent = Vec::new();
    let r = print_with_backend(&mut s, &json!({"preset": "Big"}), Some(craft_print::Backend::WindowsPdf), |_, job| {
        sent.push((job.printer.clone(), job.copies, job.options.clone()));
        Ok(String::new())
    })
    .unwrap();
    assert_eq!(sent, [(Some("Press".to_owned()), 2, Vec::new())]);
    assert!(r["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("Tabloid")), "{r}");
    let own = json!({"preset": "Big", "media": "Tabloid"});
    let refused = print_with_backend(&mut s, &own, Some(craft_print::Backend::WindowsPdf), |_, _| panic!("{own} was sent")).unwrap_err().to_string();
    assert!(refused.contains("CUPS"), "{refused}");

    // Without a printer there is nobody to have the paper; with one, only that printer can tell, which nobody asks here.
    let cups = Some(craft_print::Backend::Cups);
    for (stored, left_out) in [(json!({"media": "Tabloid"}), true), (json!({"media": "Tabloid", "printer": "Press"}), false)] {
        let mut params = stored.clone();
        assert_eq!(stored_paper::settle(&json!({}), &mut params, cups, false).is_some(), left_out, "{stored}");
        assert_eq!(params.get("media").is_none(), left_out, "{stored}");
    }
}

/// Settings that `file.print` takes one by one but not together are no preset, and a print that finds them in one, or stored
/// with the document, says where they come from. The call can set one of them right, and a file has no use for these.
#[test]
fn settings_that_clash_are_refused_with_their_source() {
    let mut s = session();
    for (settings, instead) in [
        (json!({"copies": 3, "pagesPerJob": 2}), json!({"collate": false})),
        (json!({"colorMode": "separations", "asBitmap": true}), json!({"asBitmap": false})),
    ] {
        let saved = s.execute("preset.save", &json!({"kind": "print", "name": "Clash", "settings": settings}));
        assert!(saved.is_err(), "{settings}");
        save_kept(&mut s, "Clash", &settings);
        let why = print(&mut s, json!({"preset": "Clash"})).unwrap_err();
        assert!(why.contains("(from the print preset `Clash`)"), "{why}");
        let mut call = instead;
        call["preset"] = json!("Clash");
        print(&mut s, call).unwrap();
    }
    s.execute("document.outputSettings", &json!({"kind": "print", "settings": {"copies": 3, "pagesPerJob": 2}})).unwrap();
    let why = print(&mut s, json!({"useDocumentSettings": true})).unwrap_err();
    assert!(why.contains("(from the document's stored print settings)"), "{why}");
    let to_file = json!({"useDocumentSettings": true, "path": "out.pdf"});
    effective_params(&s, "file.print", OutputKind::Print, &to_file).unwrap();
}

/// An option of a later version is left out of the job, which says so, in a book too.
#[test]
fn a_job_names_the_preset_options_it_leaves_out() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session();
    save_kept(&mut s, "Later", &json!({"copies": 2, "futureOption": true}));
    let chapter = dir.path().join("a.designcraft");
    s.execute("file.saveAs", &json!({"path": chapter})).unwrap();
    s.execute("book.new", &json!({"path": dir.path().join("book.dcbook")})).unwrap();
    s.execute("book.add", &json!({"path": chapter})).unwrap();
    let job = json!({"printer": "Office", "preset": "Later", "dryRun": true});
    for command in ["file.print", "file.printSummary", "book.print"] {
        let r = s.execute(command, &job).unwrap();
        assert_eq!(r["preset"]["ignored"], json!(["futureOption"]), "{command}");
        assert!(r["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("`futureOption`")), "{command}: {r}");
    }
    assert_eq!(s.execute("book.print", &job).unwrap()["copies"], 2);
}

#[test]
fn a_print_preset_takes_no_name_that_means_something_else() {
    let mut s = session();
    let mut named = |name: &str| s.execute("preset.save", &json!({"kind": "print", "name": name, "settings": {}})).map_err(|e| e.to_string());
    let long = "x".repeat(101);
    for name in ["", "[Mine]", "PDF/X-4", "desktop printing", DOCUMENT_SETTINGS, long.as_str()] {
        assert!(named(name).is_err(), "`{name}`");
    }
    assert!(named("pdf/x-4").unwrap_err().contains("PDF preset name"));
    named(DEFAULT_PRESET).unwrap();
    named("Mine").unwrap();
    s.execute("preset.rename", &json!({"kind": "print", "name": "Mine", "newName": "Commercial Printing"})).unwrap_err();
    s.execute("preset.save", &json!({"kind": "print", "name": "Job", "settings": {"pages": "1"}})).unwrap_err();
}

/// What `keep` names takes the place of the settings given, and is gone where `from` has none. The settings given are checked
/// all the same, and what is chosen per job is never kept.
#[test]
fn a_save_keeps_the_settings_it_is_told_to() {
    let mut s = session();
    let settings = json!({"copies": 5, "duplex": "off", "collate": false});
    let from = json!({"duplex": "sideways", "fromLater": 1, "flatten": "high"});
    let mut keeping = |settings: &Value, keep: &[&str], from: &Value| {
        s.execute("preset.save", &json!({"kind": "print", "name": "One", "settings": settings, "keep": keep, "from": from}))?;
        s.execute("preset.get", &json!({"kind": "print", "name": "One"})).map(|preset| preset["settings"].clone())
    };
    let saved = keeping(&settings, &["duplex", "fromLater", "copies"], &from).unwrap();
    assert_eq!(saved, json!({"duplex": "sideways", "fromLater": 1, "collate": false}));
    assert!(keeping(&json!({"duplex": "sideways"}), &["fromLater"], &from).is_err());
    assert!(keeping(&settings, &["pages"], &json!({"pages": "2"})).unwrap_err().to_string().contains("chosen per job"));
    assert!(keeping(&settings, &["duplex"], &Value::Null).is_err());
}

/// An import keeps the settings and changes a name it may not have; a file that is no print preset changes nothing.
#[test]
fn an_import_keeps_what_it_can_and_refuses_the_rest() {
    let mut s = session();
    let file = |settings: Value| {
        let mut file = Map::from_iter([("format".to_owned(), json!("print")), ("version".to_owned(), json!(1))]);
        file.extend(settings.as_object().unwrap().clone());
        serde_json::to_vec(&file).unwrap()
    };
    let import = |s: &mut Session, name: &str, bytes: &[u8]| {
        s.execute("preset.import", &json!({"kind": "print", "name": name, "base64": crate::cmd::base64_encode(bytes)})).map_err(|e| e.to_string())
    };
    let good = file(json!({"copies": 2, "colorManagement": {"profile": "No Such Profile"}, "colorMode": "cmyk"}));
    assert_eq!(import(&mut s, "Client set.json", &good).unwrap()["added"], json!(["Client set"]));
    assert_eq!(import(&mut s, "Client set.json", &good).unwrap()["unchanged"], json!(["Client set"]));
    for name in ["Desktop Printing", DOCUMENT_SETTINGS, "[Mine]"] {
        let r = import(&mut s, &format!("{name}.json"), &good).unwrap();
        assert_eq!(r["renamed"], json!([{"from": name, "to": format!("{name} (imported)")}]));
    }
    assert_eq!(import(&mut s, "[Default].json", &good).unwrap()["added"], json!([DEFAULT_PRESET]));

    let before = s.execute("preset.list", &json!({"kind": "print", "settings": true})).unwrap();
    let pages = import(&mut s, "Edited.json", &file(json!({"copies": 2, "pages": "2"}))).unwrap_err();
    assert!(pages.contains("`pages` is chosen per job"), "{pages}");
    let mut large = file(json!({"copies": 2}));
    large.resize(large.len() + (1 << 20), b' ');
    let deep = format!("{{\"format\":\"print\",\"version\":1,\"marks\":{}{}}}", "[".repeat(5000), "]".repeat(5000));
    for (bytes, what) in [
        (good[..good.len() / 2].to_vec(), "cut short"),
        (serde_json::to_vec(&json!({"format": "print", "version": 2, "copies": 2})).unwrap(), "a later format"),
        (serde_json::to_vec(&json!({"format": "exportJob", "version": 1})).unwrap(), "another kind"),
        (b"[1, 2]".to_vec(), "no object"),
        (large, "too large"),
        (deep.into_bytes(), "nested too deep"),
    ] {
        assert!(import(&mut s, "Bad.json", &bytes).is_err(), "{what}");
    }
    assert_eq!(s.execute("preset.list", &json!({"kind": "print", "settings": true})).unwrap(), before);
}

/// The presets the user has are the session's, whichever store keeps them.
#[test]
fn an_edited_default_stands_for_the_built_in_one_in_the_list() {
    let mut s = session();
    s.set_preset_place(Place::Sections(Arc::new(craft_host::MemorySections::default())));
    for name in ["zebra", "Client set", DEFAULT_PRESET, "Proof copy"] {
        save(&mut s, name, &json!({"copies": 2}));
    }
    assert_eq!(super::presets::preset_names(&s), [DEFAULT_PRESET, "Client set", "Proof copy", "zebra"]);
}
