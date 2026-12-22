//! `MarginPreference@ColumnDirection`: columns stacked down the margin box, with their positions measured down it.

use std::sync::Arc;

use super::*;

#[test]
fn stacked_columns_and_their_positions_survive_the_round_trip() {
    let mut d = Document::new(&NewDocument { pages: 3, facing_pages: true, width: 400.0, height: 700.0, columns: 2, ..Default::default() });
    let height = d.spreads[1].pages[0].margin_rect().height();
    for (page, positions) in [(0, None), (1, Some(vec![0.0, 100.0, 120.0, height]))] {
        let pg = &mut Arc::make_mut(&mut d.spreads[1]).pages[page];
        (pg.columns.vertical, pg.columns.positions, pg.local_margins) = (true, positions, true);
    }
    let again = import_idml(&export_idml(&d)).unwrap();
    for abs in 0..3 {
        let (a, b) = (d.page(abs).unwrap(), again.page(abs).unwrap());
        assert_eq!(a.columns.vertical, b.columns.vertical, "page {}", abs + 1);
        for (was, is) in a.column_rects().iter().zip(b.column_rects()) {
            let near = |x: f64, y: f64| (x - y).abs() < 0.01;
            assert!(near(was.x0, is.x0) && near(was.y0, is.y0) && near(was.x1, is.x1) && near(was.y1, is.y1), "page {}: {was:?} {is:?}", abs + 1);
        }
    }
}
