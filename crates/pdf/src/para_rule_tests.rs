//! Overprint of paragraph rules in the exported file.

use designcraft_compose::Cache;
use designcraft_doc::build::NewDocument;
use designcraft_doc::{Document, ParaAttrs, ParaFormat, Rule, SpreadRef};
use designcraft_geom::Rect;

use crate::print_tests::overprint_states;
use crate::{PdfOptions, Standard, export_pdf_with_report};

/// Overprint Stroke is written as `/op` with `/OPM 1` and only when set; a PDF/A file has no
/// overprint and the export says it was left out.
#[test]
fn a_rules_overprint_is_written_and_left_out_of_pdfa_with_a_warning() {
    let export = |overprint: bool, standard: Option<Standard>| {
        let mut d = Document::new(&NewDocument::default());
        d.settings.overprint_black = false;
        let rule = Rule { on: true, weight: 4.0, offset: 6.0, color: "C=100 M=0 Y=0 K=0".into(), overprint, ..Default::default() };
        let para = ParaAttrs { rule_below: Some(rule), ..Default::default() };
        let lid = d.default_layer();
        d.add_text_frame(SpreadRef::Doc(0), Rect::new(36.0, 36.0, 336.0, 200.0), lid, "Ruled", ParaFormat { para, ..Default::default() }).unwrap();
        let mut opts = PdfOptions::default();
        if let Some(standard) = standard {
            opts.standard = standard;
        }
        export_pdf_with_report(&d, &Cache::new(), &opts).unwrap()
    };
    assert_eq!(overprint_states(&export(false, None).bytes), []);
    assert_eq!(overprint_states(&export(true, None).bytes), [(true, false, 1)]);
    let archived = export(true, Some(Standard::PdfA2b));
    assert_eq!(overprint_states(&archived.bytes), []);
    assert!(archived.warnings.iter().any(|w| w.contains("overprint was left out")), "{:?}", archived.warnings);
}
