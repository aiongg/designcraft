//! Which setting wins over which, and what a print that failed says.

use serde_json::{Value, json};

use craft_print::submission::{Failure, JobId, NativeStatus, Receipt};

use super::build_job;
use super::run::{print_with, print_with_backend};
use super::tests::refused;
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
    let mut given = args.iter().zip(args.iter().skip(1)).filter(|(flag, _)| *flag == "-o").filter_map(|(_, option)| option.split_once('='));
    given.rfind(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.to_owned())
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
        &[("scaling", json!("shrinkToFit"), "print-scaling", Some("auto-fit")), ("scaling", json!("exact"), "print-scaling", Some("none"))],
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
    assert!(
        found.len() == 2 && found.iter().any(|text| text.contains("number-up")) && found.iter().any(|text| text.contains("booklet")),
        "{found:?}"
    );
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

/// Odd pages of a range whose only odd one is blank and left out: the refusal says that blank pages are.
#[test]
fn a_sequence_without_a_page_says_that_blank_ones_are_left_out() {
    let mut s = session(3);
    for spread in [0, 1] {
        s.execute("frame.create", &json!({"spread": spread, "rect": [40, 40, 300, 100], "content": "text", "text": "Ink"})).unwrap();
    }
    let mut refused = |blank: bool| {
        let p = json!({"pages": "2-3", "sequence": "odd", "printBlankPages": blank, "dryRun": true});
        print_with(&mut s, &p, |_, _| panic!("{p} must not spool")).map(|_| ()).map_err(|e| e.to_string())
    };
    let why = refused(false).unwrap_err();
    assert!(why.ends_with("the selected pages (2) contain no odd page. Blank pages are left out."), "{why}");
    assert!(refused(true).is_ok(), "page 3 prints blank");
}

/// A failure says what happened to the printer and what to do, with the system's own words last.
#[test]
fn a_refused_job_says_the_cause_and_the_next_step() {
    let mut s = session(1);
    let mut said = |printer: Option<&str>, raw: &str| {
        print_with(&mut s, &json!({"printer": printer}), |_, _| Err(refused(raw))).unwrap_err().to_string()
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

/// A cause is read from what the system says of the printer, not from a word in a name or about something else.
#[test]
fn a_cause_is_not_read_from_a_name() {
    let mut s = session(1);
    let mut said = |printer: Option<&str>, raw: &str| {
        print_with(&mut s, &json!({"printer": printer}), |_, _| Err(refused(raw))).unwrap_err().to_string()
    };
    for (printer, raw) in [
        ("Press", "lp: The option MediaType=Foo does not exist"),
        ("Forbidden_City", "lp: Forbidden_City: out of toner"),
        ("forbidden", "lp: Error on \"Forbidden\": out of toner"),
        ("Press", "lp: Forbidden_City and not-accepting are printers"),
    ] {
        let message = said(Some(printer), raw);
        assert!(message.starts_with(&format!("The printer {printer} did not accept the job. Details: ")), "{message}");
    }
    assert!(said(None, "lp: Forbidden_City: out of toner").starts_with("The default printer did not accept the job."));
    for raw in [
        "lp: The printer or class does not exist.",
        "lp: Printer \"Forbidden_City\" does not exist",
        "lp: Destination Other does not exist",
        "lp: error - unknown destination \"Forbidden_City\"",
    ] {
        let message = said(Some("Forbidden_City"), raw);
        assert!(message.starts_with("The printer Forbidden_City is no longer available."), "{message}");
    }
    let message = said(Some("Forbidden_City"), "lp: Destination \"Forbidden_City\" is not accepting jobs.");
    assert!(message.starts_with("The queue Forbidden_City is not accepting jobs."), "{message}");
}

/// A job that may be in the queue is never said to be refused, nor to be printed again without a look at the queue.
#[test]
fn a_job_that_may_be_in_the_queue_is_not_called_refused() {
    let mut s = session(1);
    let mut said = |failure: Failure| print_with(&mut s, &json!({"printer": "Press"}), |_, _| Err(failure.clone())).unwrap_err().to_string();
    let open = |message: &str, status: Option<NativeStatus>, receipt: Option<Receipt>| Failure::OutcomeUnknown { message: message.into(), status, receipt };
    let receipt = |job_id| Receipt { message: "request id is Press-42".into(), job_id, status: None };
    let exit = Some(NativeStatus::ProcessExit(1));
    assert_eq!(
        said(open("lp: broken pipe", exit, Some(receipt(Some(JobId::Cups("Press-42".into())))))),
        "The printer Press took the job (Press-42), but an error followed. Check the printer's queue before printing again, to avoid a duplicate. Details: lp: broken pipe"
    );
    // The words of a cause don't count once the queue has the job.
    let taken = said(open("lp: Forbidden", exit, Some(receipt(None))));
    assert!(taken.starts_with("The printer Press took the job, but an error followed. Check the printer's queue before"), "{taken}");
    assert_eq!(
        said(open("lp: Unknown reason", exit, None)),
        "The printer Press did not confirm the job, which may still print. Check the printer's queue before printing again. Details: lp: Unknown reason"
    );
    let lost = said(open("lp: Unable to connect to server", exit, None));
    assert!(lost.contains("look in the printer's queue before printing again"), "{lost}");
    let gone = said(open("lp: The printer or class does not exist.", exit, None));
    assert_eq!(gone, "The printer Press is no longer available. Choose another printer and print again. Details: lp: The printer or class does not exist.");
    let status = said(open("the device stopped", Some(NativeStatus::WindowsHResult(-2147467259)), None));
    assert!(status.ends_with(" Details: the device stopped (Windows HRESULT 0x80004005)"), "{status}");
}

/// The defaults a user saved for a queue, which `lp` uses for what a job leaves out, can't change which pages print or how many
/// stand on a sheet: the job says it, for its own number of sheets, unless a driver option of the job does.
#[test]
fn a_queues_layout_defaults_do_not_reach_the_job() {
    let mut s = session(4);
    let mut sent = |params: Value, backend| {
        let mut jobs = Vec::new();
        print_with_backend(&mut s, &params, backend, |_, job| {
            jobs.push(job.clone());
            Ok(String::new())
        })
        .unwrap();
        jobs
    };
    let says = |job: &craft_print::Job, wanted: &[(&str, Option<&str>)]| {
        for (name, value) in wanted {
            assert_eq!(used(job, name).as_deref(), *value, "{name} of {:?}", job.options);
        }
    };
    let jobs = sent(json!({"printer": "Office", "pages": "2-4"}), CUPS);
    let plain = [("page-set", Some("all")), ("number-up", Some("1")), ("mirror", Some("false")), ("landscape", Some("false"))];
    says(&jobs[0], &plain);
    says(&jobs[0], &[("page-ranges", Some("1-3")), ("fitplot", None)]);
    let jobs = sent(json!({"printer": "Office", "pagesPerJob": 3, "scaling": "exact"}), CUPS);
    says(&jobs[0], &[("page-ranges", Some("1-3")), ("fitplot", Some("false"))]);
    says(&jobs[1], &[("page-ranges", Some("1-1"))]);
    let jobs = sent(json!({"printer": "Office", "driverOptions": {"Number-Up": "4", "page-set": "odd", "Mirror": "True"}}), CUPS);
    says(&jobs[0], &[("number-up", Some("4")), ("page-set", Some("odd")), ("mirror", Some("True")), ("landscape", Some("false"))]);
    // The sheets the engine makes, not the pages on them.
    let jobs = sent(json!({"printer": "Office", "paper": {"size": "a4"}, "thumbnails": {"perSheet": 4}}), CUPS);
    says(&jobs[0], &[("page-ranges", Some("1-1"))]);
    let jobs = sent(json!({"printer": "Office"}), Some(craft_print::Backend::WindowsPdf));
    assert!(jobs[0].options.is_empty(), "Windows has no such defaults: {:?}", jobs[0].options);
}

/// A queue whose driver rearranges pages by default is named, unless the job sets that option or it does nothing.
#[test]
fn a_queues_own_page_layout_gives_a_warning() {
    let option = |key: &str, default: &str| craft_print::PrinterOption {
        key: key.into(),
        label: key.into(),
        group: String::new(),
        choices: vec![(default.into(), default.into())],
        default: default.into(),
    };
    let queue = [option("Booklet", "Left"), option("NumberUp", "1"), option("Poster", "None"), option("InputSlot", "Tray2"), option("PageSet", "")];
    let said = super::queue_layout_warnings("Office", &queue, None);
    assert!(said.len() == 1 && said[0].contains("Office") && said[0].contains("Booklet=Left"), "{said:?}");
    assert!(super::queue_layout_warnings("Office", &queue, Some(&json!({"booklet": "None"}))).is_empty());
    // A printer that stacks its sheets face up prints them in reverse to get them in order.
    assert!(super::queue_layout_warnings("Office", &[option("OutputOrder", "Reverse")], None).is_empty());
}

/// The system's words come as they are, names, paths and addresses included, but on one line, without what a terminal or the
/// reading direction would act on, and not without end.
#[test]
fn the_systems_words_are_shown_on_one_line() {
    let mut s = session(1);
    let mut said = |raw: &str| {
        print_with(&mut s, &json!({"printer": "Press"}), |_, _| Err(refused(raw))).unwrap_err().to_string()
    };
    let raw = "lp: no answer from 192.0.2.15:631 (ipp://ana.example.com/printers/Press), see /home/ana/Merger Plans/print.log";
    assert!(said(raw).ends_with(&format!(" Details: {raw}")));
    let message = said("lp: bell \u{7}\nand \u{202e}turned\u{2069}\ttext");
    assert!(message.ends_with(" Details: lp: bell and turned text"), "{message:?}");
    let message = said("lp: \u{1b}[1;31mred\u{1b}[0m and \u{1b}]cut \u{1b}[31");
    assert!(message.ends_with(" Details: lp: red and ]cut"), "{message:?}");
    let long = said(&"a line of a log\n".repeat(100_000));
    assert!(long.chars().count() < 1200 && long.ends_with('\u{2026}'), "{}", long.chars().count());
}

/// A refusal of the export names its step, sends nothing, and a dry run gives it too.
#[test]
fn pages_that_cannot_be_made_stop_the_job_before_it_is_sent() {
    let mut s = session(1);
    for dry_run in [false, true] {
        let p = json!({"flatten": "No such preset", "dryRun": dry_run});
        let why = print_with(&mut s, &p, |_, _| panic!("{p} must not spool")).unwrap_err().to_string();
        assert!(why.starts_with("The pages could not be prepared for printing: ") && why.contains("No such preset"), "{why}");
    }
}
