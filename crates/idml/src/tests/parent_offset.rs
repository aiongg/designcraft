//! A page's `MasterPageTransform`: where it shows its parent's items.

use std::sync::Arc;

use super::*;

const NS: &str = r#"xmlns:idPkg="http://ns.adobe.com/AdobeInDesign/idml/1.0/packaging" DOMVersion="16.0""#;

/// One single-sided page, 400 x 600 pt, with the page attributes `page`, on a parent page whose bounds start at `corner`
/// (top, left) in its own coordinates.
fn fixture(corner: (f64, f64), page: &str) -> (Document, Vec<String>) {
    let (top, left) = corner;
    let master = format!(
        r#"<idPkg:MasterSpread {NS}><MasterSpread Self="m1" Name="A-Parent" NamePrefix="A" BaseName="Parent" PageCount="1" ItemTransform="1 0 0 1 0 0"><Page Self="mp1" GeometricBounds="{top} {left} {} {}" ItemTransform="1 0 0 1 {} {}"/></MasterSpread></idPkg:MasterSpread>"#,
        top + 600.0,
        left + 400.0,
        -200.0 - left,
        -300.0 - top,
    );
    let spread = format!(
        r#"<idPkg:Spread {NS}><Spread Self="sp0" PageCount="1" ItemTransform="1 0 0 1 0 0"><Page Self="p1" AppliedMaster="m1" {page}/></Spread></idPkg:Spread>"#
    );
    let map = format!(
        r#"<Document {NS} Self="d"><idPkg:Preferences src="Resources/Preferences.xml"/><Layer Self="L1" Name="Layer 1"/><idPkg:MasterSpread src="MasterSpreads/m1.xml"/><idPkg:Spread src="Spreads/sp0.xml"/></Document>"#
    );
    let prefs = format!(r#"<idPkg:Preferences {NS}><DocumentPreference PageWidth="400" PageHeight="600" FacingPages="false"/></idPkg:Preferences>"#);
    let file = zip_files(&[
        ("designmap.xml", &map),
        ("Resources/Preferences.xml", &prefs),
        ("MasterSpreads/m1.xml", &master),
        ("Spreads/sp0.xml", &spread),
    ]);
    let imported = import_idml_report(&file, &|_| None).unwrap();
    (imported.document, imported.warnings)
}

#[test]
fn a_page_transform_is_where_the_parents_corner_lands_on_the_page() {
    let plain = r#"GeometricBounds="0 0 600 400" ItemTransform="1 0 0 1 -200 -300""#;
    // The page was made shorter from the top: its corner is at (50, 20) in its own coordinates.
    let cut = r#"GeometricBounds="20 50 600 400" ItemTransform="1 0 0 1 -200 -300""#;
    for (corner, page, xf, offset) in [
        ((0.0, 0.0), plain, None, [0.0, 0.0]),
        ((0.0, 0.0), plain, Some("1 0 0 1 0 0"), [0.0, 0.0]),
        ((0.0, 0.0), plain, Some("1 0 0 1 30 10"), [30.0, 10.0]),
        ((0.0, 0.0), plain, Some("1 0 0 1 0.00000001 -7e-15"), [0.0, 0.0]),
        ((0.0, 0.0), cut, Some("1 0 0 1 50 20"), [0.0, 0.0]),
        ((0.0, 0.0), cut, Some("1 0 0 1 0 0"), [-50.0, -20.0]),
        ((5.0, 7.0), plain, Some("1 0 0 1 -7 -5"), [0.0, 0.0]),
        ((0.0, 0.0), plain, Some("1 0 0 1 30"), [0.0, 0.0]),
        ((0.0, 0.0), plain, Some("1 0 0 1 NaN 10"), [0.0, 0.0]),
    ] {
        let page = xf.map_or_else(|| page.to_owned(), |xf| format!(r#"{page} MasterPageTransform="{xf}""#));
        let (d, warnings) = fixture(corner, &page);
        let got = d.spreads[0].pages[0].parent_offset;
        assert!(got.iter().zip(offset).all(|(a, b)| (a - b).abs() < 1e-6), "{corner:?} {page}: {got:?}");
        assert!(!warnings.iter().any(|w| w.contains("transform")), "{page}: {warnings:?}");
    }
}

#[test]
fn a_turned_parent_keeps_its_place_and_says_so() {
    let page = r#"GeometricBounds="0 0 600 400" ItemTransform="1 0 0 1 -200 -300" MasterPageTransform="0 1 -1 0 30 10""#;
    let (d, warnings) = fixture((0.0, 0.0), page);
    assert_eq!(d.spreads[0].pages[0].parent_offset, [30.0, 10.0]);
    assert_eq!(warnings.iter().filter(|w| w.starts_with("parent page transform approximated")).count(), 1, "{warnings:?}");
}

#[test]
fn an_offset_survives_the_round_trip_and_none_is_written_for_an_unmoved_page() {
    let mut d = Document::new(&designcraft_doc::build::NewDocument { pages: 2, facing_pages: false, ..Default::default() });
    Arc::make_mut(&mut d.spreads[0]).pages[0].parent_offset = [30.0, -10.5];
    let again = import_idml(&export_idml(&d)).unwrap();
    let offsets: Vec<_> = again.pages().map(|(_, _, pg)| pg.parent_offset).collect();
    assert_eq!(offsets, [[30.0, -10.5], [0.0, 0.0]]);
}
