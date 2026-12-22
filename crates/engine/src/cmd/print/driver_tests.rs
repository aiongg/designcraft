//! Which setting wins over which, and what a print that failed says.

use serde_json::{Value, json};

use super::build_job;
use super::run::{print_with, print_with_backend};
use crate::Session;

const CUPS: Option<craft_print::Backend> = Some(craft_print::Backend::Cups);

fn session(pages: usize) -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": pages, "facingPages": false, "title": "Quarterly"})).unwrap();
    s
}

/// The value `lp` prints with for the option `name`: the last one it is given.
fn used(job: &craft_print::Job, name: &str) -> Option<String> {
    let args = craft_print::lp_args(job);
    let given = args.iter().zip(args.iter().skip(1)).filter(|(flag, _)| *flag == "-o").filter_map(|(_, option)| option.split_once('='));
    given.filter(|(key, _)| key.eq_ignore_ascii_case(name)).next_back().map(|(_, value)| value.to_owned())
}

/// Every setting a job has a key for, at each of its values, against every kind of driver option: the job's value prints,
/// an option for the same thing is refused, and the colour option counts only while the job leaves the colour open.
#[test]
fn a_jobs_own_settings_win_over_driver_options() {
    // A setting's parameter, the option it prints with and the value that must print; none: left to the queue.
    type Setting = (&'static str, Value, &'static str, Option<&'static str>);
    let settings: [&[Setting]; 5] = [
        &[
            ("duplex", json!("default"), "sides", None),
            ("duplex", json!("off"), "sides", Some("one-sided")),
            ("duplex", json!("longEdge"), "sides", Some("two-sided-long-edge")),
            ("duplex", json!("shortEdge"), "sides", Some("two-sided-short-edge")),
        ],
        &[
            ("scaling", json!("shrinkToFit"), "print-scaling", Some("auto-fit")),
            ("scaling", json!("exact"), "print-scaling", Some("none")),
        ],
        &[("collate", json!(true), "collate", Some("true")), ("collate", json!(false), "collate", Some("false"))],
        &[("media", Value::Null, "media", None), ("media", json!("A4"), "media", Some("A4"))],
        &[
            ("colorMode", json!("unchanged"), "print-color-mode", None),
            ("colorMode", json!("gray"), "print-color-mode", Some("monochrome")),
            ("colorMode", json!("rgb"), "print-color-mode", Some("color")),
            ("colorMode", json!("cmyk"), "print-color-mode", Some("color")),
            ("colorMode", json!("separations"), "print-color-mode", Some("monochrome")),
        ],
    ];
    let mut jobs: Vec<Vec<&Setting>> = vec![Vec::new()];
    for values in settings {
        jobs = jobs.iter().flat_map(|job| values.iter().map(move |value| job.iter().copied().chain([value]).collect())).collect();
    }
    let refused = [
        ("Duplex", "None"),
        ("sides", "one-sided"),
        ("Sides", "one-sided"),
        ("print-scaling", "fill"),
        ("fit-to-page", "true"),
        ("fitplot", "true"),
        ("scaling", "50"),
        ("Collate", "False"),
        ("multiple-document-handling", "single-document"),
        ("copies", "9"),
        ("media", "Letter"),
        ("PageSize", "Letter"),
        ("orientation-requested", "4"),
        ("landscape", "true"),
        ("page-ranges", "1"),
    ];
    let taken =
        [("InputSlot", "Tray2"), ("OutputMode", "Photo"), ("number-up", "4"), ("print-color-mode", "monochrome"), ("print-color-mode", "color")];
    for job in &jobs {
        let mut params = json!({"printer": "Office", "copies": 3});
        for (key, value, ..) in job {
            params[*key] = value.clone();
        }
        for (key, value) in refused {
            params["driverOptions"] = json!({key: value});
            let why = build_job("file.print", &params, String::new(), CUPS).expect_err("the job has a key for it").to_string();
            assert!(why.contains(&format!("cannot set `{key}`")), "{params}: {why}");
        }
        for (key, value) in taken {
            params["driverOptions"] = json!({key: value});
            let made = build_job("file.print", &params, String::new(), CUPS).unwrap();
            assert_eq!(made.copies, 3);
            for (.., option, wanted) in job {
                let wanted = if *option == key { wanted.or(Some(value)) } else { *wanted };
                assert_eq!(used(&made, option).as_deref(), wanted, "{option} of {params}");
            }
            if key != "print-color-mode" {
                assert_eq!(used(&made, key).as_deref(), Some(value), "{params}");
            }
        }
    }
}

/// An option that rearranges pages prints with a warning; a choice of it that does nothing has none.
#[test]
fn a_driver_option_that_rearranges_pages_gives_a_warning() {
    let mut s = session(2);
    s.execute("frame.create", &json!({"rect": [40, 40, 300, 100], "content": "text", "text": "Ink"})).unwrap();
    let mut warned = |options: Value, mode: &str| -> Vec<String> {
        let mut p = json!({"driverOptions": options, "colorMode": mode});
        let summary = s.execute("file.printSummary", &p);
        p["dryRun"] = json!(true);
        let job = print_with_backend(&mut s, &p, CUPS, |_, _| panic!("a dry run sends nothing")).unwrap();
        let warnings: Vec<String> = serde_json::from_value(job["warnings"].clone()).unwrap();
        let mine: Vec<String> = warnings.into_iter().filter(|text| text.contains("rearranges pages")).collect();
        // The summary is that of this system's own backend.
        if craft_print::backend() == CUPS {
            let summary: Vec<String> = serde_json::from_value(summary.unwrap()["warnings"].clone()).unwrap();
            assert_eq!(summary.into_iter().filter(|text| text.contains("rearranges pages")).collect::<Vec<_>>(), mine);
        }
        mine
    };
    let found = warned(json!({"number-up": "4", "InputSlot": "Tray2", "booklet": "Left"}), "unchanged");
    assert!(found.len() == 2 && found.iter().any(|text| text.contains("number-up")) && found.iter().any(|text| text.contains("booklet")), "{found:?}");
    assert!(warned(json!({"number-up": "1", "page-set": "all", "OutputOrder": "Normal", "Booklet": "None"}), "unchanged").is_empty());
    assert!(warned(json!({"Mirror": "True"}), "separations")[0].ends_with("Separations should not be combined with this option."));
}

/// Odd or even pages of a range without one are refused in the same words by the job, its summary and its layout.
#[test]
fn a_sequence_without_a_page_names_the_pages_it_looked_at() {
    for (pages, range, sequence, says) in [
        (6, json!("2"), "odd", "Odd pages only leaves no page: the selected pages (2) contain no odd page."),
        (6, json!([1, 3, 5]), "even", "Even pages only leaves no page: the selected pages (1, 3, 5) contain no even page."),
        (1, Value::Null, "even", "Even pages only leaves no page: the selected pages (all pages) contain no even page."),
    ] {
        let mut s = session(pages);
        let p = json!({"pages": range, "sequence": sequence});
        let job = print_with(&mut s, &p, |_, _| panic!("{p} must not spool")).unwrap_err().to_string();
        assert!(job.ends_with(says), "{job}");
        for query in ["file.printSummary", "file.printLayout"] {
            let refused = s.execute(query, &p).unwrap_err().to_string();
            assert!(refused.ends_with(says), "{query}: {refused}");
        }
    }
    let mut six = session(6);
    assert_eq!(print_with(&mut six, &json!({"pages": "1-3", "sequence": "odd"}), |_, _| Ok(String::new())).unwrap()["pages"], 2);

    // Odd and even count the pages that show.
    six.edit(|d, _| {
        std::sync::Arc::make_mut(&mut d.spreads[0]).hidden = true;
        Ok(Value::Null)
    })
    .unwrap();
    let refused = print_with(&mut six, &json!({"pages": "3", "sequence": "odd"}), |_, _| panic!("must not spool")).unwrap_err().to_string();
    assert!(refused.contains("(3) contain no odd page, not counting pages on hidden spreads"), "{refused}");
}

/// A failure says what happened to the printer and what to do, with the system's own words last.
#[test]
fn a_refused_job_says_the_cause_and_the_next_step() {
    let mut s = session(1);
    let mut said = |printer: Option<&str>, raw: &str| {
        let error = craft_print::Error::Spool(raw.to_owned());
        print_with(&mut s, &json!({"printer": printer}), |_, _| Err(error.clone())).unwrap_err().to_string()
    };
    assert_eq!(
        said(Some("Press"), "lp: The printer or class does not exist."),
        "The printer Press is no longer available. Choose another printer and print again. Details: lp: The printer or class does not exist."
    );
    assert_eq!(said(Some("Press"), "lp: Unknown reason\n"), "The printer Press did not accept the job. Details: lp: Unknown reason");
    for (raw, lead) in [
        ("lp: Unable to connect to server", "The print service can't be reached. Check that it is running"),
        ("lp: Destination \"Press\" is not accepting jobs.", "The queue Press is not accepting jobs. Ask whoever manages it"),
        ("lp: Forbidden", "You are not allowed to print to Press. Choose another printer or ask for access."),
    ] {
        let message = said(Some("Press"), raw);
        assert!(message.starts_with(lead) && message.ends_with(&format!(" Details: {raw}")), "{message}");
    }
    assert_eq!(said(None, ""), "The default printer did not accept the job.");
}

/// What a user passes on names the step, the printer, the job and how it was sent, and nothing of the document, no file and
/// no address.
#[test]
fn details_of_a_failure_leave_out_the_document_files_and_addresses() {
    let mut s = session(2);
    s.execute("frame.create", &json!({"rect": [40, 40, 300, 100], "content": "text", "text": "Merger"})).unwrap();
    let raw = "lp: Unable to connect to 192.0.2.15:631 (ipp://ana.example.com/printers/Press), see /home/ana/Merger Plans/print.log";
    let fail = |_: &[u8], _: &craft_print::Job| Err(craft_print::Error::Spool(raw.into()));
    let message = print_with(&mut s, &json!({"printer": "Press"}), fail).unwrap_err().to_string();
    let failure = s.take_print_failure().unwrap();
    assert_eq!(failure.message, message);
    for text in [&message, &failure.details] {
        assert!(["Merger", "ana", "192.0", "631", "/home"].iter().all(|part| !text.contains(part)), "{text}");
    }
    for part in ["Sending", "Press", "Quarterly", "The print service can't be reached.", if cfg!(windows) { "xps-print" } else { "lp -d Press" }] {
        assert!(failure.details.contains(part), "{part} in {}", failure.details);
    }
    assert!(s.take_print_failure().is_none());

    // A later print that isn't refused by the queue has none.
    let _ = print_with(&mut s, &json!({"printer": "Press"}), fail);
    print_with(&mut s, &json!({"printer": "Press"}), |_, _| Ok(String::new())).unwrap();
    assert!(s.take_print_failure().is_none());
}

/// A refusal of the export names its step, sends nothing, and a dry run gives it too.
#[test]
fn pages_that_cannot_be_made_stop_the_job_before_it_is_sent() {
    let mut s = session(1);
    for dry_run in [false, true] {
        let p = json!({"flatten": "No such preset", "dryRun": dry_run});
        let why = print_with(&mut s, &p, |_, _| panic!("{p} must not spool")).unwrap_err().to_string();
        assert!(why.starts_with("The pages could not be prepared for printing: ") && why.contains("No such preset"), "{why}");
        assert!(s.take_print_failure().is_none());
    }
}
