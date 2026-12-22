//! The engine's texts by the names of the dialog's rows.

use designcraft_engine::cmd::{
    check_print_colors, check_print_graphics, check_print_paper, check_print_parts, check_print_separations, print_range,
};
use serde_json::{Value, json};

use super::super::table_layout_kit as kit;
use super::names::{self, Names};
use super::tests::says;
use super::{PRINT_SECTIONS, draft, finish, job_params, summary};
use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::dialogs::parameter_names::{of_rows, without_colon};

fn open(pages: u64) -> (DesignApp, Dialog) {
    let mut app = kit::app(pages, false);
    let d = draft(&mut app, Value::Null);
    (app, d)
}

/// What the command refuses is said by the names of the rows, whichever section shows; what has no row keeps its id.
#[test]
fn a_refusal_names_the_rows_of_every_section() {
    type Check = fn(&Value) -> designcraft_engine::Result<()>;
    let (mut app, d) = open(2);
    let refused: [(Check, Value, &str); 10] = [
        (
            check_print_parts,
            json!({"colorMode": "separations", "asBitmap": true}),
            "Print as Bitmap can't be used with separations: the plates are already bitmaps",
        ),
        (check_print_parts, json!({"bitmapResolution": 9}), "Resolution (dpi) is a number from 72 to 1200"),
        (
            check_print_separations,
            json!({"colorMode": "rgb", "simulateOverprint": true, "asBitmap": true}),
            "Print as Bitmap can't be used with Simulate Overprint: pages are already bitmaps",
        ),
        (check_print_separations, json!({"colorMode": "rgb", "flip": "both"}), "Flip and Negative apply to Composite Gray and separations"),
        (check_print_separations, json!({"inks": [{"ink": "Cyan", "frequency": 1}]}), "Frequency (lpi) of Cyan is a number from 10 to 400, not 1"),
        (check_print_paper, json!({"thumbnails": {"perSheet": 4}, "tile": {"mode": "auto"}}), "Thumbnails can't be combined with Scale or Tile"),
        (check_print_paper, json!({"tile": {"mode": "auto"}}), "Tile needs Scaling \"exact\" or Scale"),
        (check_print_paper, json!({"paper": {"size": "a4", "width": 9}}), "Width applies to a custom size only"),
        (check_print_colors, json!({"colorManagement": {"profile": "Press"}}), "Printer Profile needs Color rgb or cmyk"),
        (check_print_graphics, json!({"sendData": "copies"}), "Send Data is one of all, optimized, proxy, none, not \"copies\""),
    ];
    for (check, params, said) in refused {
        let why = check(&params).unwrap_err().to_string();
        assert_eq!(names::in_words(&mut app, &d, &why), said, "{params}");
    }
    for (why, said) in [
        ("`marks.weight` is a number of points from 0.05 to 6", "Weight is a number of points from 0.05 to 6"),
        ("`path` writes one file; use `separateJobs: false`", "`path` writes one file; use Print each layout separately: false"),
        ("`output.destination` has no effect without `output.conversion`.", "`output.destination` has no effect without `output.conversion`."),
        (
            "`driverOptions` cannot set `media` (use the `media` paper option instead)",
            "Printer Options cannot set `media` (use the Paper Size paper option instead)",
        ),
        ("one ` alone, `copies", "one ` alone, `copies"),
    ] {
        assert_eq!(names::in_words(&mut app, &d, why), said);
    }
    app.ui.language = "ja".to_owned();
    assert_eq!(names::in_words(&mut app, &d, "`copies`"), "部数");
}

/// A layout, a parent, a preset, an ink, a paper or a profile may be named like a parameter, and so may what was typed.
#[test]
fn a_name_that_reads_like_a_parameter_stays() {
    let (mut app, d) = open(2);
    let mut refused: Vec<String> = Vec::new();
    for params in [
        json!({"layouts": ["copies"]}),
        json!({"parentPages": ["copies"]}),
        json!({"preset": "copies"}),
        json!({"colorMode": "separations", "inks": [{"ink": "copies"}, {"ink": "copies"}]}),
        json!({"colorMode": "separations", "inks": [{"ink": "Cyan", "copies": 2}]}),
        json!({"paper": {"size": "copies"}}),
        json!({"colorMode": "cmyk", "colorManagement": {"profile": "copies"}}),
        json!({"sequence": "copies"}),
        json!({"duplex": "copies"}),
    ] {
        refused.push(app.session.execute("file.printSummary", &params).unwrap_err().to_string());
    }
    for typed in ["a `copies` b", "\"`copies`"] {
        refused.push(check_print_graphics(&json!({"sendData": typed})).unwrap_err().to_string());
    }
    let numbering = crate::dialogs::typed_page_numbering(&app);
    refused.push(print_range(&app.session.active().unwrap().doc, "copies", numbering).unwrap_err());
    // Those of the printers and of stored presets, which take a queue or a preset to be refused.
    refused.push("unknown printer `copies`".to_owned());
    refused.push("a preset named `copies` exists".to_owned());
    refused.push("Copies is wrong (from the print preset `copies`)".to_owned());
    let names = Names::of(&mut app, &d);
    for why in refused {
        let said = names.in_words(&why);
        assert!(why.contains("`copies`") && said.matches("`copies`").count() == why.matches("`copies`").count(), "{why}: {said}");
    }
}

/// Every parameter a section writes has a name, and has the same one when its row shows.
#[test]
fn a_setting_has_its_name_whatever_rows_show() {
    let (mut app, d) = open(2);
    let names = Names::of(&mut app, &d);
    for key in PRINT_SECTIONS.iter().flat_map(|spec| spec.keys) {
        assert!(names.name(key).is_some(), "{key}");
    }
    let plates = json!({"colorMode": "separations", "paperSize": "custom", "tile": "manual", "range": "layouts", "layouts": ["One"]});
    let gray = json!({"colorMode": "gray", "tile": "auto"});
    let mut rows = Vec::new();
    for fields in [plates, gray] {
        let d = draft(&mut app, fields);
        for spec in PRINT_SECTIONS.iter().filter(|spec| spec.id != summary::SECTION.id) {
            rows.extend(of_rows((spec.rows)(&mut app, &d)));
        }
    }
    for (parameter, row) in [
        ("layouts", "layouts"),
        ("separateJobs", "separateJobs"),
        ("paper.width", "paperWidth"),
        ("paper.height", "paperHeight"),
        ("paper.offset", "paperOffset"),
        ("paper.gap", "paperGap"),
        ("paper.transverse", "paperTransverse"),
        ("tile.overlap", "overlap"),
        ("tileZeroPoint", "tileX"),
        ("simulateOverprint", "simulateOverprint"),
        ("separationsOutput", "separationsOutput"),
        ("plateResolution", "plateResolution"),
        ("inks", "inks"),
        ("allSpotsToProcess", "allSpotsToProcess"),
        ("flip", "flip"),
        ("negative", "negative"),
    ] {
        let label = rows.iter().find(|(key, _)| key == row).map(|(_, label)| without_colon(label));
        assert!(label.is_some(), "no row {row}");
        assert_eq!(names.name(parameter), label, "{parameter}");
    }
}

/// The window says a refusal by the names of its rows, under the rows, under Range and in the preview; the confirm's answer and
/// the draft's `status`, which scripts read, have the command's own text.
#[test]
fn the_window_names_rows_where_scripts_read_parameters() {
    let set = |h: &mut egui_kittest::Harness<'_, DesignApp>, fields: Value| {
        let d = h.state_mut().ui.dialog.as_mut().unwrap();
        for (key, value) in fields.as_object().unwrap() {
            d.set_field(key, value.clone());
        }
        kit::steps(h, 3);
    };
    let mut app = kit::app(2, false);
    crate::dialogs::open_print(&mut app);
    let mut h = kit::harness(app);
    set(&mut h, json!({"colorMode": "separations", "asBitmap": true}));
    let why = crate::dialogs::confirm(h.state_mut()).unwrap_err();
    assert!(why.starts_with("`asBitmap` can't be used"), "{why}");
    kit::steps(&mut h, 3);
    assert_eq!(kit::draft(&h).s("status"), why);
    assert!(says(&h, "Error: Print as Bitmap can't be used") && !says(&h, "`asBitmap`"));

    set(&mut h, json!({"section": "general", "colorMode": "unchanged", "asBitmap": false, "range": "range", "pages": ","}));
    assert!(says(&h, "Error: Range names no page") && says(&h, "No preview: Range names no page"));
}

/// The alert after printing has the names too; the command's result keeps the parameters.
#[test]
fn the_alert_after_printing_names_rows() {
    let (mut app, d) = open(1);
    let params = job_params(&app, &d);
    let warning = "`position` has no effect with scale to fit";
    let result = finish(&mut app, d, &params, Ok(json!({"printer": "Office", "pages": 1, "warnings": [warning], "skippedHidden": 0}))).unwrap();
    assert_eq!(result["warnings"], json!([warning]));
    let alert = app.ui.dialog.take().expect("the warnings show");
    assert_eq!(alert.s("message"), "Page Position has no effect with scale to fit");
}
