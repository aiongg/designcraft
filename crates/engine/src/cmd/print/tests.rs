//! `file.print` up to the spooler boundary.

use serde_json::{Value, json};

use super::run::{print_with, print_with_backend};
use crate::Session;

#[test]
fn print_builds_the_spool_command() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 4})).unwrap();
    let r = s.execute("file.print", &json!({"printer": "Office", "copies": 2, "pages": "2-3", "dryRun": true})).unwrap();
    assert_eq!(r["pages"], 2);
    assert_eq!(r["submissions"], json!([]));
    let command: Vec<&str> = r["command"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    if craft_print::backend() == Some(craft_print::Backend::Cups) {
        assert_eq!(&command[..5], ["lp", "-d", "Office", "-n", "2"]);
        assert!(command.contains(&"print-scaling=auto-fit"));
        assert!(!command.iter().any(|a| a.starts_with("sides=")));
    } else {
        assert_eq!(
            command,
            ["xps-print", "printer=Office", "copies=2", "collate=true", "duplex=(queue default)", "scaling=shrink-to-fit", "color=(driver default)"]
        );
    }
    assert!(r["bytes"].as_u64().unwrap() > 500);
    assert!(s.execute("file.print", &json!({"pages": "9", "dryRun": true})).is_err());
    assert!(s.execute("file.printers", &json!({})).unwrap()["printers"].is_array());
}

#[test]
fn print_forwards_job_options_and_driver_options() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 4})).unwrap();
    let params = json!({
        "printer": "Press",
        "copies": 3,
        "collate": false,
        "duplex": "shortEdge",
        "scaling": "exact",
        "grayscale": true,
        "marks": {"crop": true, "bleed": false, "pageInfo": true, "weight": 0.5, "offset": 8.0},
        "bleed": true
    });
    let r = print_with(&mut s, &params, |pdf, job| {
        assert!(pdf.starts_with(b"%PDF-"));
        assert_eq!(job.printer.as_deref(), Some("Press"));
        assert_eq!(job.copies, 3);
        assert!(!job.collate);
        assert_eq!(job.duplex, Some(craft_print::Duplex::ShortEdge));
        assert_eq!(job.scaling, craft_print::Scaling::Exact);
        assert!(job.grayscale);
        assert!(job.options.is_empty());
        Ok("ok".into())
    })
    .unwrap();
    let command: Vec<&str> = r["command"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    if craft_print::backend() == Some(craft_print::Backend::Cups) {
        assert!(command.contains(&"collate=false"));
        assert!(command.contains(&"sides=two-sided-short-edge"));
        assert!(command.contains(&"fit-to-page=false"));
        assert!(command.contains(&"print-color-mode=monochrome"));
    } else {
        assert!(command.contains(&"collate=false"));
        assert!(command.contains(&"duplex=short-edge"));
        assert!(command.contains(&"scaling=exact"));
        assert!(command.contains(&"color=grayscale"));
    }

    // CUPS PPD options forward through `job.options` into `lp_args` on CUPS backends.
    let cups_params = json!({
        "printer": "Press",
        "driverOptions": {"InputSlot": "Tray2", "MediaType": "Glossy"}
    });
    let mut captured_lp = Vec::new();
    print_with_backend(&mut s, &cups_params, Some(craft_print::Backend::Cups), |_pdf, job| {
        assert_eq!(job.options, vec![("InputSlot".to_string(), "Tray2".to_string()), ("MediaType".to_string(), "Glossy".to_string())]);
        captured_lp = craft_print::lp_args(job);
        Ok("ok".into())
    })
    .unwrap();
    assert!(captured_lp.iter().any(|a| a == "InputSlot=Tray2"));
    assert!(captured_lp.iter().any(|a| a == "MediaType=Glossy"));
}

#[test]
fn print_refuses_driver_options_on_non_cups_backends() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 2})).unwrap();
    let with_ppd = json!({"printer": "Office", "driverOptions": {"InputSlot": "Tray2"}});
    for backend in [Some(craft_print::Backend::WindowsPdf), None] {
        let err = print_with_backend(&mut s, &with_ppd, backend, |_, _| panic!("non-CUPS backend must refuse driverOptions before submission"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("CUPS"), "expected explicit CUPS-only error, got: {err}");

        // Ordinary jobs (omitted or empty `driverOptions`) remain accepted.
        for ordinary in [
            json!({"printer": "Office", "copies": 2, "collate": false, "duplex": "longEdge", "scaling": "exact", "grayscale": true}),
            json!({"printer": "Office", "driverOptions": {}}),
        ] {
            let r = print_with_backend(&mut s, &ordinary, backend, |_pdf, job| {
                assert!(job.options.is_empty());
                Ok("ok".into())
            })
            .unwrap();
            assert_eq!(r["pages"], 2);
        }
    }
}

#[test]
fn print_filters_sequence_and_reverses_page_order() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 4, "facingPages": false})).unwrap();
    // Give each page a distinct size so the emitted PDF MediaBox order proves the sequence.
    s.edit(|d, _| {
        for (i, height) in [200.0, 300.0, 400.0, 500.0].into_iter().enumerate() {
            std::sync::Arc::make_mut(&mut d.spreads[i]).pages[0].height = height;
        }
        Ok(Value::Null)
    })
    .unwrap();
    let mut heights = Vec::new();
    let r = print_with(&mut s, &json!({"sequence": "even", "reverseOrder": true}), |pdf, _| {
        heights = designcraft_render::pdf_page_sizes(pdf).unwrap().into_iter().map(|(_, h)| h.round() as i32).collect();
        Ok("ok".into())
    })
    .unwrap();
    assert_eq!(r["pages"], 2);
    assert_eq!(heights, [500, 300], "even pages (2, 4) reversed to [4, 2]");

    heights.clear();
    let r = print_with(&mut s, &json!({"pages": "1-3", "sequence": "odd"}), |pdf, _| {
        heights = designcraft_render::pdf_page_sizes(pdf).unwrap().into_iter().map(|(_, h)| h.round() as i32).collect();
        Ok("ok".into())
    })
    .unwrap();
    assert_eq!(r["pages"], 2);
    assert_eq!(heights, [200, 400], "odd pages in 1-3 are [1, 3]");
}

#[test]
fn print_rejects_invalid_options_before_spooling() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 1})).unwrap();
    let too_long = "a".repeat(65);
    for bad_params in [
        json!({"duplex": "flip"}),
        json!({"duplex": 1}),
        json!({"scaling": "stretch"}),
        json!({"collate": "yes"}),
        json!({"grayscale": 1}),
        json!({"sequence": "prime"}),
        json!({"sequence": "even"}),
        json!({"reverseOrder": "true"}),
        json!({"driverOptions": ["Tray1"]}),
        json!({"driverOptions": {"InputSlot": 2}}),
        json!({"driverOptions": {"bad key": "Tray1"}}),
        json!({"driverOptions": {"": "Tray1"}}),
        json!({"driverOptions": {"InputSlot": ""}}),
        json!({"driverOptions": {"AP_D_InputSlot": ""}}),
        json!({"driverOptions": {"InputSlot": too_long}}),
        json!({"driverOptions": {"InputSlot": "Tray=1"}}),
        json!({"driverOptions": {"Duplex": "DuplexNoTumble"}}),
        json!({"driverOptions": {"pagesize": "A4"}}),
        json!({"driverOptions": {"media": "A4"}}),
        json!({"driverOptions": {"InputSlot": "Tray1", "inputslot": "Tray2"}}),
    ] {
        let res =
            print_with_backend(&mut s, &bad_params, Some(craft_print::Backend::Cups), |_, _| panic!("invalid params must not spool: {bad_params}"));
        assert!(res.is_err(), "expected error for {bad_params}");
    }
    assert!(s.execute("file.printerOptions", &json!({})).is_err());
    assert!(s.execute("file.printerOptions", &json!({"printer": "  "})).is_err());
    let opts = s.execute("file.printerOptions", &json!({"printer": "NoSuchPrinter_Test"})).unwrap();
    assert_eq!(opts["printer"], "NoSuchPrinter_Test");
    assert!(opts["options"].is_array());
}

#[test]
fn print_submits_the_selected_export_and_reports_refusal() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 4})).unwrap();
    // A fixed creation date: both exports would otherwise take the clock's second.
    let params = json!({"printer": "Office (east)", "copies": 2, "collate": false, "duplex": "shortEdge",
        "pages": "2-3", "marks": true, "bleed": true, "created": 1_700_000_000});
    let expected = crate::cmd::export::pdf_export(&s, &params).unwrap().bytes;
    let r = print_with(&mut s, &params, |pdf, job| {
        // The production export options and full bytes reach the shared spooler boundary.
        assert_eq!(pdf, expected);
        assert!(pdf.starts_with(b"%PDF-"));
        assert_eq!(job.printer.as_deref(), Some("Office (east)"));
        assert_eq!(job.copies, 2);
        assert!(!job.collate);
        assert_eq!(job.duplex, Some(craft_print::Duplex::ShortEdge));
        assert!(!job.grayscale);
        assert_eq!(job.scaling, craft_print::Scaling::ShrinkToFit);
        assert!(!job.title.is_empty());
        Ok("request id is Office-1".into())
    })
    .unwrap();
    assert_eq!(r["pages"], 2);
    assert_eq!(r["submissions"].as_array().unwrap().len(), 1);
    assert_eq!(r["submissions"][0]["receipt"], "request id is Office-1");
    let refusal = print_with(&mut s, &params, |_, _| Err(craft_print::Error::Spool("printer offline".into()))).unwrap_err();
    assert!(refusal.to_string().contains("printer offline"));
    print_with(&mut s, &json!({"dryRun": true}), |_, _| panic!("dry runs must not spool")).unwrap();
    assert!(print_with(&mut s, &json!({"pages": "9"}), |_, _| panic!("invalid ranges must not spool")).is_err());
    assert!(print_with(&mut s, &json!({"created": "today"}), |_, _| panic!("an invalid date must not spool")).is_err());
    assert!(print_with(&mut s, &json!({"duplex": "both"}), |_, _| panic!("an invalid duplex mode must not spool")).is_err());
    assert!(print_with(&mut s, &json!({"grayscale": "yes"}), |_, _| panic!("an invalid color mode must not spool")).is_err());
}

#[test]
fn grayscale_spools_neutral_art_and_keeps_the_driver_hint() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"width": 180, "height": 120, "pages": 1})).unwrap();
    let id = s.execute("frame.create", &json!({"rect": [10, 10, 160, 100]})).unwrap()["id"].clone();
    s.execute("object.fill", &json!({"ids": [id], "swatch": "C=100 M=0 Y=0 K=0"})).unwrap();
    for grayscale in [false, true] {
        print_with(&mut s, &json!({"grayscale": grayscale}), |pdf, job| {
            assert_eq!(job.grayscale, grayscale);
            assert_eq!(designcraft_render::pdf_page_sizes(pdf).unwrap(), [(180.0, 120.0)]);
            let page = designcraft_render::render_pdf_page_checked(pdf, 0, 200).unwrap();
            let art = page.data().iter().filter(|p| p.a == 255 && p.r < 220);
            assert!(art.clone().count() > 400, "the printed swatch is visible");
            assert_eq!(art.clone().all(|p| p.r == p.g && p.g == p.b), grayscale);
            Ok("request id is Office-1".into())
        })
        .unwrap();
    }
}

/// File › Print spools the PDF that File › Export PDF writes with the same settings: soft
/// effects as images, CMYK print color, the same warnings.
#[test]
fn print_spools_what_export_pdf_writes() {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    let id = s.execute("frame.create", &json!({"rect": [72, 72, 200, 200]})).unwrap()["id"].clone();
    s.execute("object.fill", &json!({"ids": [id], "swatch": "C=100 M=0 Y=0 K=0"})).unwrap();
    s.execute("object.dropShadow", &json!({"ids": [id], "on": true, "distance": 8, "size": 6})).unwrap();
    let params = json!({"standard": "x4"});
    // The creation date is in whole seconds: an attempt can straddle a second boundary.
    let mut matched = false;
    for _ in 0..3 {
        let exported = s.execute("file.exportPdf", &params).unwrap();
        let mut printed = Vec::new();
        let r = print_with(&mut s, &params, |pdf, _| {
            printed = pdf.to_vec();
            Ok("request id is Office-1".into())
        })
        .unwrap();
        assert_eq!(r["warnings"], exported["warnings"]);
        assert!(r["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("soft effects")), "{r}");
        if printed == crate::cmd::file::base64_decode(exported["base64"].as_str().unwrap()) {
            matched = true;
            break;
        }
    }
    assert!(matched, "File › Print spools Export PDF's bytes");
}

#[cfg(windows)]
#[test]
fn driver_properties_are_used_once_and_only_for_the_chosen_queue() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 2})).unwrap();
    // A DEVMODE header with a fixed size and no vendor data. The test stops at the spooler boundary.
    let mut bytes = vec![0; 220];
    bytes[68..70].copy_from_slice(&220u16.to_le_bytes());
    let dev_mode = craft_print::rgb::DevMode::from_bytes(bytes).unwrap();
    let settings = craft_print::DriverSettings::new("Office", dev_mode);
    let chosen = json!({"printer": "Office", "pages": "2"});
    s.stage_print_driver_settings(Some(settings.clone()));
    // The responsive print worker owns a document snapshot, while the UI clears its slot.
    let mut worker = Session::new();
    worker.add_document(s.doc().unwrap().clone());
    s.stage_print_driver_settings(None);
    let printed = print_with(&mut worker, &chosen, |_, job| {
        assert_eq!(job.driver_settings.as_ref(), Some(&settings));
        Ok(String::new())
    })
    .unwrap();
    assert_eq!(printed["pages"], 1);
    print_with(&mut worker, &chosen, |_, job| {
        assert!(job.driver_settings.is_none(), "a second command must not inherit the first job's settings");
        Ok(String::new())
    })
    .unwrap();

    s.stage_print_driver_settings(Some(settings.clone()));
    print_with(&mut s, &json!({"printer": "Other office"}), |_, job| {
        assert!(job.driver_settings.is_none(), "the settings belong to another queue");
        Ok(String::new())
    })
    .unwrap();

    s.stage_print_driver_settings(Some(settings));
    assert!(print_with(&mut s, &json!({"duplex": "bad"}), |_, _| panic!("the invalid job must not spool")).is_err());
    assert!(s.doc().unwrap().staged_print_driver_settings.0.is_none(), "even an early refusal consumes the staged settings");
}

#[test]
fn print_paper_key_needs_a_named_cups_queue_that_offers_it() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 1})).unwrap();
    // A paper key is only for a CUPS queue, and the queue must be named.
    let not_cups = print_with_backend(&mut s, &json!({"printer": "Office", "media": "A4"}), None, |_, _| {
        panic!("a paper key must not spool on a non-CUPS backend")
    });
    assert!(not_cups.is_err());
    for params in [json!({"media": "A4"}), json!({"printer": "NoSuchPrinter_Test", "media": ""})] {
        let res = print_with_backend(&mut s, &params, Some(craft_print::Backend::Cups), |_, _| {
            panic!("a paper key without a named queue must not spool: {params}")
        });
        assert!(res.is_err(), "expected error for {params}");
    }
    #[cfg(unix)]
    {
        // The queue has to advertise the key: this name is not a queue, so it advertises none.
        assert!(s.execute("file.printerMedia", &json!({})).is_err());
        let sizes = s.execute("file.printerMedia", &json!({"printer": "NoSuchPrinter_Test"})).unwrap();
        assert!(sizes["sizes"].is_array());
        let res = print_with_backend(&mut s, &json!({"printer": "NoSuchPrinter_Test", "media": "A4"}), Some(craft_print::Backend::Cups), |_, _| {
            panic!("a paper the queue does not advertise must not spool")
        });
        assert!(res.is_err());
    }
}

#[test]
fn print_layouts_together_or_as_a_job_each() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 2, "facingPages": false, "title": "Mag"})).unwrap();
    s.execute("layout.createAlternate", &json!({"name": "Wide", "width": 900, "height": 600})).unwrap();
    let mut sent = Vec::new();
    let r = print_with(&mut s, &json!({"layouts": ["Wide"]}), |pdf, job| {
        sent.push((designcraft_render::pdf_page_count(pdf), job.title.clone()));
        Ok(String::new())
    })
    .unwrap();
    assert_eq!(r["pages"], 2);
    assert_eq!(sent, [(Some(2), "Mag".to_string())]);
    sent.clear();
    let r = print_with(&mut s, &json!({"layouts": [], "separateJobs": true}), |pdf, job| {
        sent.push((designcraft_render::pdf_page_count(pdf), job.title.clone()));
        Ok(String::new())
    })
    .unwrap();
    assert_eq!(r["jobs"], json!(["Mag - Layout 1", "Mag - Wide"]));
    assert_eq!(sent, [(Some(2), "Mag - Layout 1".to_string()), (Some(2), "Mag - Wide".to_string())]);
    let mut calls = 0;
    let partial = print_with(&mut s, &json!({"layouts": [], "separateJobs": true}), |_, _| {
        calls += 1;
        if calls == 1 { Ok("job-1".into()) } else { Err(craft_print::Error::Spool("driver disconnected".into())) }
    })
    .unwrap_err();
    assert!(partial.to_string().contains("acknowledged 1 of 2 jobs"));
    assert!(partial.to_string().contains("driver disconnected"));
    assert!(print_with(&mut s, &json!({"layouts": ["Nope"]}), |_, _| panic!("unknown layouts must not spool")).is_err());
    assert!(print_with(&mut s, &json!({"layouts": "Wide"}), |_, _| panic!("bad layouts must not spool")).is_err());
}

#[test]
fn print_spreads_rejects_odd_even_sequence_and_counts_sheets() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 4, "facingPages": true})).unwrap();
    // Give each spread a distinct height so the emitted PDF proves both sheet count and spread order.
    s.edit(|d, _| {
        for (i, height) in [200.0, 300.0, 400.0].into_iter().enumerate() {
            for page in &mut std::sync::Arc::make_mut(&mut d.spreads[i]).pages {
                page.height = height;
            }
        }
        Ok(Value::Null)
    })
    .unwrap();

    for seq in ["odd", "even"] {
        let err = print_with(&mut s, &json!({"spreads": true, "sequence": seq}), |_, _| panic!("odd/even sequence with spreads must not spool"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("spreads") && err.contains("sequence"), "expected spreads+sequence error, got: {err}");
    }

    let mut heights = Vec::new();
    let r = print_with(&mut s, &json!({"spreads": true}), |pdf, _| {
        heights = designcraft_render::pdf_page_sizes(pdf).unwrap().into_iter().map(|(_, h)| h.round() as i32).collect();
        Ok("ok".into())
    })
    .unwrap();
    assert_eq!(r["pages"], 3, "4 facing pages print as 3 spreads");
    assert_eq!(heights, [200, 300, 400]);

    heights.clear();
    let r = print_with(&mut s, &json!({"pages": "2-3", "spreads": true}), |pdf, _| {
        heights = designcraft_render::pdf_page_sizes(pdf).unwrap().into_iter().map(|(_, h)| h.round() as i32).collect();
        Ok("ok".into())
    })
    .unwrap();
    assert_eq!(r["pages"], 1, "facing pages 2-3 print as 1 spread");
    assert_eq!(heights, [300]);

    heights.clear();
    let r = print_with(&mut s, &json!({"spreads": true, "reverseOrder": true}), |pdf, _| {
        heights = designcraft_render::pdf_page_sizes(pdf).unwrap().into_iter().map(|(_, h)| h.round() as i32).collect();
        Ok("ok".into())
    })
    .unwrap();
    assert_eq!(r["pages"], 3);
    assert_eq!(heights, [400, 300, 200], "reversed spreads keep spread order");
}
