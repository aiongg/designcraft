//! Layout › Margins and Columns: the values it takes for each side, the columns and their direction, and the check that
//! they fit every page before one changes.

use std::sync::Arc;

use designcraft_doc::{Document, MAX_COLUMNS, MAX_PAGE_SIDE, Page};

use super::adjust::{AdjustMode, FontBasis, LayoutSnapshot, adjust_layout, adjust_mode, adjust_options, with_report};
use super::margins::scale_columns;
use super::parents::parent_spread_index;
use super::{Result, Session, Value, bad, json};

const ID: &str = "layout.marginsAndColumns";

/// How far a gutter may differ from the page's and still count as unchanged, in points. A dialog
/// shows the gutter in the ruler unit, rounded (inches to four decimals: up to 0.0036 pt
/// off), so an OK that leaves the field alone can send back a slightly different number.
const GUTTER_TOLERANCE: f64 = 0.01;

/// The least width and height, in points, of a margin box and of a column.
const LEAST_ROOM: f64 = 1.0;

/// What the command sets on each page; a value left out stays each page's own.
#[derive(Clone, Copy, Debug, Default)]
struct Edit {
    /// Top, bottom, inside, outside.
    margins: [Option<f64>; 4],
    columns: Option<u32>,
    gutter: Option<f64>,
    /// Column direction: stacked from top to bottom instead of side by side.
    vertical: Option<bool>,
}

impl Edit {
    fn parse(p: &Value) -> Result<Edit> {
        let number = |key: &str| match p.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v.as_f64().filter(|n| n.is_finite()).map(Some).ok_or_else(|| bad(ID, format!("{key}: a number"))),
        };
        Ok(Edit {
            margins: parse_margins(p)?,
            // Counts outside 1 to 216 go to the nearer end, and a gutter is never negative.
            columns: number("columns")?.map(|n| n.round().clamp(1.0, f64::from(MAX_COLUMNS)) as u32),
            gutter: number("gutter")?.map(|g| g.max(0.0)),
            vertical: match p.get("columnDirection") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) if s == "horizontal" => Some(false),
                Some(Value::String(s)) if s == "vertical" => Some(true),
                Some(_) => return Err(bad(ID, "columnDirection: horizontal or vertical")),
            },
        })
    }

    fn apply(&self, pg: &mut Page) {
        // Positions across the page say nothing down it.
        if let Some(vertical) = self.vertical.filter(|v| *v != pg.columns.vertical) {
            pg.columns.vertical = vertical;
            pg.columns.positions = None;
        }
        let extent_before = pg.column_extent();
        let [top, bottom, inside, outside] = self.margins;
        let m = &mut pg.margins;
        for (side, new) in [(&mut m.top, top), (&mut m.bottom, bottom), (&mut m.inside, inside), (&mut m.outside, outside)] {
            *side = new.unwrap_or(*side);
        }
        scale_columns(pg, extent_before);
        // A new count or gutter re-divides the columns evenly: dragged column positions are what
        // the new value replaces. A value sent unchanged keeps them.
        if let Some(count) = self.columns.filter(|c| *c != pg.columns.count) {
            pg.columns.count = count;
            pg.columns.positions = None;
        }
        if let Some(gutter) = self.gutter.filter(|g| (g - pg.columns.gutter).abs() > GUTTER_TOLERANCE) {
            pg.columns.gutter = gutter;
            pg.columns.positions = None;
        }
    }

    /// Why the values don't fit `pg`, which messages call `place`.
    fn misfit(&self, pg: &Page, place: &str) -> Option<String> {
        let mut pg = pg.clone();
        self.apply(&mut pg);
        let m = &pg.margins;
        let (width, height) = (pg.width - m.inside - m.outside, pg.height - m.top - m.bottom);
        // A size that is no number has no room either.
        let has_room = width >= LEAST_ROOM && height >= LEAST_ROOM;
        if !has_room {
            return Some(format!("margins leave no room on {place}"));
        }
        let (count, gutter, extent) = (pg.columns.count.max(1), pg.columns.gutter, if pg.columns.vertical { height } else { width });
        let column = (extent - f64::from(count - 1) * gutter) / f64::from(count);
        let fits = column >= LEAST_ROOM || pg.columns.valid_positions(extent).is_some();
        (!fits).then(|| format!("{count} columns with a {} pt gutter do not fit {place}", (gutter * 1000.0).round() / 1000.0))
    }
}

/// The `margins` parameter: one number for the four sides, or the sides to change.
fn parse_margins(p: &Value) -> Result<[Option<f64>; 4]> {
    const SIDES: [&str; 4] = ["top", "bottom", "inside", "outside"];
    let side = |v: &Value| v.as_f64().filter(|m| (0.0..=MAX_PAGE_SIDE).contains(m)).ok_or_else(|| bad(ID, "margins: 0 to 216 in"));
    match p.get("margins") {
        None | Some(Value::Null) => Ok([None; 4]),
        Some(Value::Object(sides)) => {
            if let Some(key) = sides.keys().find(|key| !SIDES.contains(&key.as_str())) {
                return Err(bad(ID, format!("margins: no side `{key}` (top, bottom, inside, outside)")));
            }
            let mut margins = [None; 4];
            for (margin, key) in margins.iter_mut().zip(SIDES) {
                *margin = sides.get(key).map(side).transpose()?;
            }
            Ok(margins)
        }
        Some(v @ Value::Number(_)) => side(v).map(|m| [Some(m); 4]),
        Some(_) => Err(bad(ID, "margins: a number or {top?, bottom?, inside?, outside?}")),
    }
}

/// The `pages` parameter: indices below `count`, each once; without it every page.
fn parse_pages(p: &Value, count: usize) -> Result<Vec<usize>> {
    let list = match p.get("pages") {
        None | Some(Value::Null) => return Ok((0..count).collect()),
        Some(v) => v.as_array().filter(|a| !a.is_empty()).ok_or_else(|| bad(ID, "pages: a list of page indices"))?,
    };
    let mut pages = Vec::with_capacity(list.len());
    for v in list {
        let page = v.as_u64().and_then(|n| usize::try_from(n).ok()).filter(|n| *n < count);
        pages.push(page.ok_or_else(|| bad(ID, format!("pages: no page {v} (0 to {})", count.saturating_sub(1))))?);
    }
    pages.sort_unstable();
    pages.dedup();
    Ok(pages)
}

fn page_mut(d: &mut Document, parent: Option<usize>, page: usize) -> Option<&mut Page> {
    let (spread, page) = match parent {
        Some(parent) => (d.parents.get_mut(parent)?, page),
        None => {
            let (spread, page) = d.page_loc(page)?;
            (d.spreads.get_mut(spread)?, page)
        }
    };
    Arc::make_mut(spread).pages.get_mut(page)
}

/// The first of `pages` the edit doesn't fit, as an error.
fn check(s: &Session, parent: Option<usize>, pages: &[usize], edit: &Edit) -> Result<()> {
    let d = &s.doc()?.doc;
    let sheet = parent.and_then(|i| d.parents.get(i));
    for &page in pages {
        let (pg, place) = match sheet {
            Some(sp) => {
                let label = sp.parent.as_ref().map(|i| i.label()).unwrap_or_default();
                (sp.pages.get(page), format!("page {} of parent {label}", page + 1))
            }
            None => (d.page(page), format!("page {}", s.page_label(page))),
        };
        if let Some(misfit) = pg.and_then(|pg| edit.misfit(pg, &place)) {
            return Err(bad(ID, misfit));
        }
    }
    Ok(())
}

pub(super) fn margins_and_columns(s: &mut Session, p: &Value) -> Result<Value> {
    let d = &s.doc()?.doc;
    let parent = match p.get("parent") {
        None | Some(Value::Null) => None,
        Some(v) => Some(parent_spread_index(d, v).ok_or_else(|| bad(ID, "no such parent"))?),
    };
    let count = parent.map_or_else(|| d.page_count(), |i| d.parents.get(i).map_or(0, |sp| sp.pages.len()));
    let pages = parse_pages(p, count)?;
    let edit = Edit::parse(p)?;
    let mode = adjust_mode(ID, p, d)?;
    let opts = adjust_options(ID, p, d, FontBasis::MarginBox)?;
    check(s, parent, &pages, &edit)?;
    s.edit(|d, _| {
        let before = (mode != AdjustMode::Off).then(|| LayoutSnapshot::take(d, mode));
        for &page in &pages {
            let Some(pg) = page_mut(d, parent, page) else { continue };
            edit.apply(pg);
            pg.local_margins |= parent.is_none();
        }
        if parent.is_some() {
            d.sync_parent_margins();
        }
        let adjusted = before.map(|b| adjust_layout(ID, d, &b, &opts)).transpose()?;
        Ok(with_report(json!({"pages": pages.len()}), mode, adjusted))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use designcraft_doc::Margins;

    /// Three single pages, 600 x 800 pt, with margins of 36 pt and one column with a 12 pt gutter.
    fn pages() -> Session {
        let mut s = Session::new();
        s.execute("file.new", &json!({"pages": 3, "facingPages": false, "width": 600, "height": 800, "margins": 36, "gutter": 12})).unwrap();
        s
    }

    fn page(s: &Session, abs: usize) -> &Page {
        s.doc().unwrap().doc.page(abs).unwrap()
    }

    #[test]
    fn a_side_changes_alone_and_the_rest_stays_each_pages_own() {
        let mut s = pages();
        s.execute(ID, &json!({"pages": [2], "margins": 50, "columns": 2, "gutter": 20})).unwrap();
        let before = [0, 1, 2].map(|abs| page(&s, abs).clone());
        let r = s.execute(ID, &json!({"pages": [0, 2], "margins": {"top": 60}})).unwrap();
        assert_eq!(r, json!({"pages": 2}));
        for abs in [0, 2] {
            let was = &before[abs];
            assert_eq!(page(&s, abs).margins, Margins { top: 60.0, ..was.margins });
            assert_eq!(page(&s, abs).columns, was.columns);
        }
        assert_eq!(page(&s, 1), &before[1]);
    }

    /// Vertical stacks the columns down the margin box with the gutter between them; the change drops dragged positions,
    /// and the writing direction of the document's stories is another setting.
    #[test]
    fn the_column_direction_stacks_the_columns_of_the_pages_given() {
        let mut s = pages();
        s.execute(ID, &json!({"pages": [0], "columns": 3})).unwrap();
        s.execute("view.lockColumnGuides", &json!({"on": false})).unwrap();
        s.execute("layout.moveColumnGuide", &json!({"page": 0, "gutter": 0, "position": 150})).unwrap();
        let preferences = s.execute("document.preferences", &json!({})).unwrap();
        let before = s.doc().unwrap().doc.clone();
        s.execute(ID, &json!({"pages": [0], "columnDirection": "vertical"})).unwrap();
        let (m, bands) = (page(&s, 0).margin_rect(), page(&s, 0).column_rects());
        assert_eq!(bands.len(), 3);
        assert!(bands.iter().all(|b| (b.x0, b.x1) == (m.x0, m.x1)), "{bands:?}");
        assert!(bands.windows(2).all(|w| (w[1].y0 - w[0].y1 - 12.0).abs() < 1e-6 && (w[1].height() - w[0].height()).abs() < 1e-6), "{bands:?}");
        assert_eq!((bands[0].y0, bands[2].y1), (m.y0, m.y1));
        assert_eq!(page(&s, 1), before.page(1).unwrap());
        assert_eq!(s.execute("document.preferences", &json!({})).unwrap(), preferences);
        assert!(s.execute("layout.moveColumnGuide", &json!({"page": 0, "gutter": 0, "position": 150})).is_err());
        // The room is measured down the page: 60 columns with 12 pt gutters fit neither way, 50 only stacked.
        assert!(s.execute(ID, &json!({"pages": [0], "columns": 60, "gutter": 12})).is_err());
        s.execute(ID, &json!({"pages": [0], "columns": 50, "gutter": 12})).unwrap();
        assert!(s.execute(ID, &json!({"pages": [0], "columnDirection": "horizontal"})).is_err());
        assert!(s.execute(ID, &json!({"pages": [0], "columnDirection": "sideways"})).is_err());
        s.execute(ID, &json!({"pages": [0], "columnDirection": "horizontal", "columns": 3})).unwrap();
        let strips = page(&s, 0).column_rects();
        assert!(strips.windows(2).all(|w| (w[1].width() - w[0].width()).abs() < 1e-6 && w[1].x0 > w[0].x1), "even again: {strips:?}");
    }

    #[test]
    fn values_that_do_not_fit_a_page_are_refused_before_any_page_changes() {
        let mut s = pages();
        s.execute("layout.pageSize", &json!({"pages": [2], "width": 200, "height": 300})).unwrap();
        let (before, steps) = (s.doc().unwrap().doc.clone(), s.doc().unwrap().history.undo.len());
        let mut refuse = |params: Value, names: &[&str]| {
            let e = s.execute(ID, &params).unwrap_err().to_string();
            assert!(names.iter().all(|name| e.contains(name)), "{params}: {e}");
            assert_eq!((&s.doc().unwrap().doc, s.doc().unwrap().history.undo.len()), (&before, steps), "{params}");
        };
        // The first page has room for each.
        refuse(json!({"margins": 100}), &["page 2"]);
        refuse(json!({"margins": {"bottom": 264}}), &["page 2"]);
        refuse(json!({"columns": 10, "gutter": 30}), &["page 2", "10", "30"]);
        refuse(json!({"margins": {"inside": 80, "outside": 80}, "columns": 3, "gutter": 19}), &["page 2"]);
        for params in [
            json!({"margins": -1}),
            json!({"margins": 1e9}),
            json!({"margins": {"top": "wide"}}),
            json!({"margins": {"left": 3}}),
            json!({"margins": "wide"}),
            json!({"columns": "two"}),
            json!({"gutter": true}),
            json!({"pages": [0, 3], "columns": 2}),
            json!({"pages": [-1]}),
            json!({"pages": []}),
            json!({"parent": "A", "pages": [9]}),
        ] {
            refuse(params, &[]);
        }
        // A least column and margin box of 1 pt still fit.
        s.execute(ID, &json!({"pages": [1], "margins": {"inside": 80, "outside": 80}, "columns": 3, "gutter": 18.5})).unwrap();
        s.execute(ID, &json!({"pages": [1], "margins": {"top": 149, "bottom": 150}})).unwrap();
    }

    /// A page as the rules describe it, without this module's code: margins (top, bottom, inside, outside), count, gutter
    /// and direction.
    #[derive(Clone, Debug, PartialEq)]
    struct Sheet {
        size: (f64, f64),
        margins: [f64; 4],
        count: f64,
        gutter: f64,
        vertical: bool,
    }

    impl Sheet {
        fn of(pg: &Page) -> Sheet {
            let m = &pg.margins;
            Sheet {
                size: (pg.width, pg.height),
                margins: [m.top, m.bottom, m.inside, m.outside],
                count: f64::from(pg.columns.count),
                gutter: pg.columns.gutter,
                vertical: pg.columns.vertical,
            }
        }

        fn fits(&self) -> bool {
            let [top, bottom, inside, outside] = self.margins;
            let (w, h) = (self.size.0 - inside - outside, self.size.1 - top - bottom);
            let along = if self.vertical { h } else { w };
            let room = along - (self.count - 1.0) * self.gutter;
            w >= 1.0 && h >= 1.0 && room >= self.count
        }
    }

    /// Edits of random fields on random pages of different sizes: each page has what was sent and keeps the rest, the
    /// columns fill the margin box, and an edit one page has no room for changes none.
    #[test]
    fn random_edits_follow_the_rules() {
        let mut seed = 7_u64;
        let mut below = move |n: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % n
        };
        let mut s = pages();
        s.execute("layout.pageSize", &json!({"pages": [2], "width": 200, "height": 300})).unwrap();
        s.execute("layout.pageSize", &json!({"pages": [3], "width": 900, "height": 150})).unwrap();
        let (mut done, mut refused) = (0, 0);
        for step in 0..600 {
            let before = [0, 1, 2].map(|abs| Sheet::of(page(&s, abs)));
            let mut expected = before.clone();
            let chosen: Vec<usize> = (0..3).filter(|_| below(2) == 0).collect();
            let targets = if chosen.is_empty() { vec![0, 1, 2] } else { chosen.clone() };
            let mut p = json!({});
            if !chosen.is_empty() {
                p["pages"] = json!(chosen);
            }
            for (k, side) in ["top", "bottom", "inside", "outside"].into_iter().enumerate() {
                if below(3) == 0 {
                    let v = below(130) as f64 / 2.0;
                    p["margins"][side] = json!(v);
                    targets.iter().for_each(|&abs| expected[abs].margins[k] = v);
                }
            }
            if below(3) == 0 {
                let v = 1 + below(12);
                p["columns"] = json!(v);
                targets.iter().for_each(|&abs| expected[abs].count = v as f64);
            }
            if below(3) == 0 {
                let v = below(30) as f64;
                p["gutter"] = json!(v);
                targets.iter().for_each(|&abs| expected[abs].gutter = v);
            }
            if below(3) == 0 {
                let vertical = below(2) == 0;
                p["columnDirection"] = json!(if vertical { "vertical" } else { "horizontal" });
                targets.iter().for_each(|&abs| expected[abs].vertical = vertical);
            }
            let fits = targets.iter().all(|&abs| expected[abs].fits());
            assert_eq!(s.execute(ID, &p).is_ok(), fits, "step {step}: {p} on {before:?}");
            let after = [0, 1, 2].map(|abs| Sheet::of(page(&s, abs)));
            assert_eq!(after, if fits { expected } else { before }, "step {step}: {p}");
            (done, refused) = if fits { (done + 1, refused) } else { (done, refused + 1) };
            for abs in 0..3 {
                let (pg, columns) = (page(&s, abs), page(&s, abs).column_rects());
                let hull = columns.iter().copied().reduce(|a, b| a.union(b)).unwrap();
                let (m, near) = (pg.margin_rect(), |a: f64, b: f64| (a - b).abs() < 1e-6);
                assert!(near(hull.x0, m.x0) && near(hull.y0, m.y0) && near(hull.x1, m.x1) && near(hull.y1, m.y1), "step {step}: {hull:?} in {m:?}");
            }
        }
        assert!(done > 100 && refused > 20, "{done} done, {refused} refused");
    }

    #[test]
    fn a_count_and_a_gutter_out_of_range_go_to_the_nearest_value() {
        let mut s = pages();
        for (given, taken) in [(json!({"columns": 99_999, "gutter": -4}), (MAX_COLUMNS, 0.0)), (json!({"columns": 0}), (1, 0.0))] {
            s.execute(ID, &given).unwrap();
            let columns = &page(&s, 0).columns;
            assert_eq!((columns.count, columns.gutter), taken, "{given}");
        }
    }
}
