//! [`plan_sheets`] against a model that knows only points: where a point of a page must come out on paper, and which of
//! them must show.

use super::*;
use designcraft_geom::Point;

const NEAR: f64 = 1e-6;

/// A page of `size` whose trim has `edge` points around it.
fn page(size: [f64; 2], edge: f64) -> PageBox {
    let trim = Rect::new(edge, edge * 1.5, size[0] - edge * 2.0, size[1] - edge);
    PageBox { size, trim, printed: Rect::new(0.0, 0.0, size[0], size[1]), flip: [false; 2], zero: [0.0; 2] }
}

fn percent(width: f64, height: f64) -> ScaleMode {
    ScaleMode::Percent { width, height }
}

/// Numbers from 0 to `n`, each seed's own sequence.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }

    fn pick<T: Clone>(&mut self, of: &[T]) -> T {
        of[self.roll(of.len())].clone()
    }
}

/// Points all over a page: its corners, its edges and inside.
fn points(size: [f64; 2]) -> impl Iterator<Item = Point> {
    const STEPS: usize = 9;
    (0..=STEPS).flat_map(move |x| (0..=STEPS).map(move |y| Point::new(size[0] * x as f64 / STEPS as f64, size[1] * y as f64 / STEPS as f64)))
}

fn covers(r: Rect, p: Point, slack: f64) -> bool {
    p.x >= r.x0 - slack && p.x <= r.x1 + slack && p.y >= r.y0 - slack && p.y <= r.y1 + slack
}

fn inside(inner: Rect, outer: Rect) -> bool {
    covers(outer, Point::new(inner.x0, inner.y0), NEAR) && covers(outer, Point::new(inner.x1, inner.y1), NEAR)
}

/// Where the point `p` of a sheet is when the sheet is read the right way up: `quarter` for one turned a quarter clockwise,
/// `half` for one that is upside down. `across` is the sheet's width.
fn read(p: Point, sheet: [f64; 2], half: bool, quarter: bool) -> Point {
    let (p, [w, h]) = if quarter { (Point::new(p.y, sheet[0] - p.x), [sheet[1], sheet[0]]) } else { (p, sheet) };
    if half { Point::new(w - p.x, h - p.y) } else { p }
}

/// The fewest tiles of `tile` that share `overlap` and cover `length`, counted one by one.
fn count(length: f64, tile: f64, overlap: f64) -> usize {
    let mut n = 1;
    while tile + (n - 1) as f64 * (tile - overlap) < length - 0.01 {
        n += 1;
    }
    n
}

/// A job made up at random, and what the model needs of it.
struct Case {
    pages: Vec<PageBox>,
    setup: SheetSetup,
    paper: [f64; 2],
    scale: [f64; 2],
}

fn case(dice: &mut Dice) -> Case {
    let sizes = [[612.0, 792.0], [841.89, 1190.55], [792.0, 612.0], [300.0, 300.0], [2000.0, 144.0], [595.276, 841.89]];
    let paper = dice.pick(&[[612.0, 792.0], [595.28, 841.89], [612.0, 1008.0], [1224.0, 792.0], [144.0, 252.0]]);
    let mut pages: Vec<PageBox> = (0..1 + dice.roll(7))
        .map(|_| {
            let edge = dice.pick(&[0.0, 9.0, 24.0]);
            let size = dice.pick(&sizes);
            PageBox { flip: [dice.roll(3) == 0, dice.roll(3) == 0], ..page(size, edge) }
        })
        .collect();
    let zero = dice.pick(&[[0.0, 0.0], [200.0, 300.0], [-30.0, 40.5], [5000.0, 0.0]]);
    pages.iter_mut().for_each(|page| page.zero = zero);
    let scale = dice.pick(&[[100.0, 100.0], [50.0, 50.0], [150.0, 100.0], [33.3, 210.0], [1.0, 1000.0]]);
    let overlap = dice.pick(&[0.0, 12.0, 36.0]);
    let tile = dice.pick(&[Tile::Off, Tile::Auto { overlap }, Tile::Justified { overlap }, Tile::Manual]);
    let fit = dice.roll(3) == 0;
    let thumbnails = (dice.roll(3) == 0).then(|| dice.pick(&THUMBNAIL_COUNTS));
    let setup = SheetSetup {
        paper: Paper::Size(paper),
        orientation: dice.pick(&[Orient::Auto, Orient::Portrait, Orient::Landscape, Orient::ReversePortrait, Orient::ReverseLandscape]),
        position: dice.pick(&[Position::Center, Position::TopLeft, Position::CenterHorizontally, Position::CenterVertically]),
        scale: if fit { ScaleMode::Fit } else { percent(scale[0], scale[1]) },
        tile: if fit { Tile::Off } else { tile },
        thumbnails,
        margins: dice.pick(&[[0.0; 4], [12.0, 18.0, 15.0, 40.0]]),
        right_to_left: dice.roll(2) == 0,
    };
    Case { pages, setup, paper, scale: scale.map(|percent| percent / 100.0) }
}

/// The sheet `case` prints on as the printer sees it: its size and the area that prints. The paper is the printer's, so the
/// margins stay on the edges they are on however the sheet lies on it.
fn model_sheet(case: &Case, landscape: bool) -> ([f64; 2], Rect) {
    let ([w, h], [left, top, right, bottom]) = (case.paper, case.setup.margins);
    let on_paper = Rect::new(left, top, w - right, h - bottom);
    if landscape == (w > h) {
        return ([w, h], on_paper);
    }
    // A landscape sheet lies anticlockwise on portrait paper, so the paper turns clockwise under it, and the other way round.
    let turn = |p: Point| if landscape { Point::new(h - p.y, p.x) } else { Point::new(p.y, w - p.x) };
    let corners = [turn(Point::new(on_paper.x0, on_paper.y0)), turn(Point::new(on_paper.x1, on_paper.y1))];
    ([h, w], Rect::from_points(corners[0], corners[1]))
}

/// What holds for every sheet: it is the paper, standing as asked; nothing shows outside the area that prints; and nothing
/// is larger than its scale.
fn check_sheets(case: &Case, plan: &SheetPlan, context: &str) {
    let most = if case.setup.scale == ScaleMode::Fit || case.setup.thumbnails.is_some() { [1.0; 2] } else { case.scale };
    for sheet in &plan.sheets {
        let landscape = sheet.size[0] > sheet.size[1];
        let (size, area) = model_sheet(case, landscape);
        assert_eq!(sheet.size, size, "{context}");
        assert!(inside(sheet.area, area) && inside(area, sheet.area), "{:?} is not {area:?}: {context}", sheet.area);
        match case.setup.orientation {
            Orient::Portrait | Orient::ReversePortrait => assert!(!landscape, "{context}"),
            Orient::Landscape | Orient::ReverseLandscape => assert!(landscape, "{context}"),
            Orient::Auto if case.setup.thumbnails.is_none() => assert_eq!(landscape, case.pages[0].size[0] > case.pages[0].size[1], "{context}"),
            Orient::Auto => {}
        }
        for cell in &sheet.cells {
            assert!(inside(cell.clip, sheet.area), "{context}");
            let [a, b, c, d, e, f] = cell.matrix.as_coeffs();
            assert!([a, b, c, d, e, f].iter().all(|n| n.is_finite()), "{context}");
            // The page stands or hangs, and never lies on its side.
            assert!(b.abs() < NEAR && c.abs() < NEAR, "{context}");
            let upside_down = matches!(case.setup.orientation, Orient::ReversePortrait | Orient::ReverseLandscape);
            assert_eq!((a < 0.0, d < 0.0), (upside_down, upside_down), "{context}");
            assert!(a.abs() <= most[0] + NEAR && d.abs() <= most[1] + NEAR, "enlarged: {context}");
        }
    }
}

/// The sheets of page `index`, with the cell that shows it.
fn sheets_of(plan: &SheetPlan, index: usize) -> Vec<(&PaperSheet, &Cell)> {
    plan.sheets.iter().flat_map(|sheet| sheet.cells.iter().map(move |cell| (sheet, cell))).filter(|(_, cell)| cell.page == index).collect()
}

/// A page alone on its sheet: its middle and its edges are where the position puts them.
fn check_single(case: &Case, page: &PageBox, (sheet, cell): (&PaperSheet, &Cell), context: &str) {
    let half = matches!(case.setup.orientation, Orient::ReversePortrait | Orient::ReverseLandscape);
    let up = |p: Point| read(p, sheet.size, half, false);
    let area = Rect::from_points(up(sheet.area.origin()), up(Point::new(sheet.area.x1, sheet.area.y1)));
    let first = up(cell.matrix * Point::ZERO);
    let last = up(cell.matrix * Point::new(page.size[0], page.size[1]));
    let middle = first.midpoint(last);
    let whole = Point::new(sheet.size[0] / 2.0, sheet.size[1] / 2.0);
    let is = |a: f64, b: f64, what: &str| assert!((a - b).abs() < 0.01, "{what}: {a}, not {b}: {context}");
    if case.setup.scale == ScaleMode::Fit {
        is(middle.x, area.center().x, "the middle");
        is(middle.y, area.center().y, "the middle");
        assert!(covers(area, first, 0.02) && covers(area, last, 0.02), "a fitted page fits: {context}");
        let grows = last.x - first.x < page.size[0] - 0.01;
        let touches = (last.x - first.x - area.width()).abs() < 0.01 || (last.y - first.y - area.height()).abs() < 0.01;
        assert!(!grows || touches, "a page is shrunk no further than needed: {context}");
        return;
    }
    is(last.x - first.x, page.size[0] * case.scale[0], "the width");
    is(last.y - first.y, page.size[1] * case.scale[1], "the height");
    let position = if case.setup.tile == Tile::Off { case.setup.position } else { Position::Center };
    let centre = if case.setup.tile == Tile::Off { whole } else { area.center() };
    match position {
        Position::Center | Position::CenterHorizontally => is(middle.x, centre.x, "between the sides"),
        Position::TopLeft | Position::CenterVertically => is(first.x, area.x0, "at the left"),
    }
    match position {
        Position::Center | Position::CenterVertically => is(middle.y, centre.y, "between top and bottom"),
        Position::TopLeft | Position::CenterHorizontally => is(first.y, area.y0, "at the top"),
    }
}

/// A tiled page: every point of it shows on some sheet, at the same place of the page on each, and the sheets are as few and
/// share as much as asked.
fn check_tiles(case: &Case, page: &PageBox, sheets: &[(&PaperSheet, &Cell)], context: &str) {
    let area = sheets[0].0.area;
    let tile = [area.width(), area.height()];
    let content = [0, 1].map(|axis| page.size[axis] * case.scale[axis]);
    let shown = |p: Point| sheets.iter().filter(|(_, cell)| covers(cell.clip, cell.matrix * p, 0.011)).count();
    if case.setup.tile == Tile::Manual {
        assert_eq!(sheets.len(), 1, "{context}");
        let (sheet, cell) = sheets[0];
        let half = matches!(case.setup.orientation, Orient::ReversePortrait | Orient::ReverseLandscape);
        // The zero point on the page as laid out, turned over with it, is the corner of the area that prints: the top left
        // one, or the one it became.
        let zero = Point::new(page.trim.x0 + page.zero[0], page.trim.y0 + page.zero[1]);
        let turned = Point::new(
            if page.flip[0] { page.size[0] - zero.x } else { zero.x },
            if page.flip[1] { page.size[1] - zero.y } else { zero.y },
        );
        let at = cell.matrix * turned;
        let right = page.flip[0] != half;
        let bottom = page.flip[1] != half;
        let corner = Point::new(if right { sheet.area.x1 } else { sheet.area.x0 }, if bottom { sheet.area.y1 } else { sheet.area.y0 });
        assert!((at - corner).hypot() < 0.01, "the tile starts at {at:?}, not {corner:?}: {context}");
        return;
    }
    let (Tile::Auto { overlap } | Tile::Justified { overlap }) = case.setup.tile else { panic!("{context}") };
    let expected = [0, 1].map(|axis| count(content[axis], tile[axis], overlap));
    assert_eq!(sheets.len(), expected[0] * expected[1], "{context}");
    for p in points(page.size) {
        assert!(shown(p) > 0, "{p:?} is on no sheet: {context}");
    }
    // The part of the page each sheet shows, in the page's scaled points.
    let windows: Vec<Rect> = sheets
        .iter()
        .map(|(_, cell)| {
            let r = cell.matrix.inverse().transform_rect_bbox(cell.clip);
            Rect::new(r.x0 * case.scale[0], r.y0 * case.scale[1], r.x1 * case.scale[0], r.y1 * case.scale[1])
        })
        .collect();
    for (at, window) in windows.iter().enumerate() {
        assert_eq!(sheets[at].1.tile, Some((at % expected[0], at / expected[0])), "along each row, then down: {context}");
        if (at + 1) % expected[0] != 0 {
            assert!(window.x1 - windows[at + 1].x0 >= overlap - 0.011, "{context}");
        }
        if let Some(below) = windows.get(at + expected[0]) {
            assert!(window.y1 - below.y0 >= overlap - 0.011, "{context}");
        }
    }
    let last = windows[windows.len() - 1];
    if matches!(case.setup.tile, Tile::Justified { .. }) {
        for (end, length, count) in [(last.x1, content[0], expected[0]), (last.y1, content[1], expected[1])] {
            assert!(count == 1 || (end - length).abs() < 0.01, "the last sheet ends at {end}, the page at {length}: {context}");
        }
    }
}

/// Thumbnails: every page once, in order, whole, inside the sheet and apart from the others.
fn check_thumbnails(case: &Case, per_sheet: usize, plan: &SheetPlan, context: &str) {
    assert_eq!(plan.sheets.len(), case.pages.len().div_ceil(per_sheet), "{context}");
    let order: Vec<usize> = plan.sheets.iter().flat_map(|sheet| sheet.cells.iter().map(|cell| cell.page)).collect();
    assert_eq!(order, (0..case.pages.len()).collect::<Vec<_>>(), "{context}");
    let half = matches!(case.setup.orientation, Orient::ReversePortrait | Orient::ReverseLandscape);
    for sheet in &plan.sheets {
        let up = |p: Point| read(p, sheet.size, half, false);
        let boxes: Vec<Rect> = sheet
            .cells
            .iter()
            .map(|cell| {
                let [w, h] = case.pages[cell.page].size;
                let placed = cell.matrix.transform_rect_bbox(Rect::new(0.0, 0.0, w, h));
                assert!(inside(placed, cell.clip), "a thumbnail is whole: {context}");
                Rect::from_points(up(placed.origin()), up(Point::new(placed.x1, placed.y1)))
            })
            .collect();
        for (at, one) in boxes.iter().enumerate() {
            for other in &boxes[at + 1..] {
                let both = one.intersect(*other);
                assert!(both.width() <= NEAR || both.height() <= NEAR, "{one:?} and {other:?}: {context}");
                // The next page is beside this one in reading direction, or in a row below.
                let beside = if case.setup.right_to_left { other.x1 <= one.x0 } else { other.x0 >= one.x1 };
                assert!(beside || other.y0 >= one.y1 - NEAR, "{one:?} then {other:?}: {context}");
            }
        }
    }
}

#[test]
fn sheets_agree_with_the_model() {
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
    let (mut fitted, mut placed, mut tiled, mut thumbnails) = (0, 0, 0, 0);
    for _ in 0..6000 {
        let case = case(&mut dice);
        let context = format!("{:?} of {:?}", case.setup, case.pages);
        let plan = plan_sheets(&case.pages, &case.setup).unwrap_or_else(|why| panic!("{why}: {context}"));
        check_sheets(&case, &plan, &context);
        if let Some(per_sheet) = case.setup.thumbnails {
            check_thumbnails(&case, usize::from(per_sheet), &plan, &context);
            thumbnails += 1;
            continue;
        }
        for (index, page) in case.pages.iter().enumerate() {
            let sheets = sheets_of(&plan, index);
            let area = sheets[0].0.area;
            let fits = page.size[0] * case.scale[0] <= area.width() + 0.01 && page.size[1] * case.scale[1] <= area.height() + 0.01;
            if case.setup.tile == Tile::Off || fits {
                assert_eq!(sheets.len(), 1, "{context}");
                check_single(&case, page, sheets[0], &context);
                if case.setup.scale == ScaleMode::Fit { fitted += 1 } else { placed += 1 }
            } else {
                check_tiles(&case, page, &sheets, &context);
                tiled += 1;
            }
        }
    }
    assert!([fitted, placed, tiled, thumbnails].iter().all(|n| *n > 50), "{fitted} {placed} {tiled} {thumbnails}");
}

/// The numbers of an A3 poster on Letter paper that share 36 points.
#[test]
fn a_poster_takes_four_sheets() {
    let mut setup = SheetSetup {
        paper: Paper::Size([612.0, 792.0]),
        scale: percent(100.0, 100.0),
        tile: Tile::Auto { overlap: 36.0 },
        ..Default::default()
    };
    let poster = [page([841.89, 1190.55], 0.0)];
    let plan = plan_sheets(&poster, &setup).unwrap();
    let starts: Vec<Point> = plan.sheets.iter().map(|sheet| sheet.cells[0].matrix.inverse() * Point::ZERO).collect();
    assert_eq!(starts, [(0.0, 0.0), (576.0, 0.0), (0.0, 756.0), (576.0, 756.0)].map(Point::from));
    // Half the shorter side of the tile is too much, also for a page that fits.
    setup.tile = Tile::Auto { overlap: 306.0 };
    assert_eq!(plan_sheets(&poster, &setup), Err(SheetError::Overlap));
    assert_eq!(plan_sheets(&[page([100.0, 100.0], 0.0)], &setup), Err(SheetError::Overlap));
    setup.tile = Tile::Auto { overlap: 0.0 };
    setup.scale = percent(1000.0, 1000.0);
    setup.paper = Paper::Size([144.0, 252.0]);
    let Err(SheetError::Tiles(sheets)) = plan_sheets(&poster, &setup) else { panic!("a poster of thousands of sheets is refused") };
    assert_eq!(sheets, (8418.9_f64 / 144.0).ceil() * (11905.5_f64 / 252.0).ceil());
}

/// Many posters stop at the job's limit, before their sheets are made.
#[test]
fn a_job_has_a_limit_of_sheets() {
    let setup = SheetSetup {
        paper: Paper::Size([144.0, 252.0]),
        scale: percent(400.0, 400.0),
        tile: Tile::Auto { overlap: 0.0 },
        ..Default::default()
    };
    let one = plan_sheets(&[page([612.0, 792.0], 0.0)], &setup).unwrap().sheets.len();
    let many = vec![page([612.0, 792.0], 0.0); MAX_SHEETS / one + 1];
    assert_eq!(plan_sheets(&many, &setup), Err(SheetError::Sheets));
    assert!(plan_sheets(&many[1..], &setup).is_ok());
}

/// A custom size: automatic sides hold the largest page, the offset moves it, the gap follows it, and transverse turns the
/// sheet and what is on it clockwise.
#[test]
fn a_custom_paper_is_cut_from_the_roll() {
    let pages = [page([612.0, 792.0], 0.0), page([700.0, 300.0], 0.0)];
    let plan = |custom: CustomPaper, scale: ScaleMode| {
        plan_sheets(&pages, &SheetSetup { paper: Paper::Custom(custom), scale, position: Position::TopLeft, ..Default::default() }).unwrap()
    };
    let full = percent(100.0, 100.0);
    let auto = plan(CustomPaper::default(), full);
    assert_eq!(auto.sheets[0].size, [700.0, 792.0]);
    assert!(auto.warnings.is_empty(), "{:?}", auto.warnings);
    assert_eq!(plan(CustomPaper::default(), percent(200.0, 50.0)).sheets[0].size, [1400.0, 396.0], "the size printed counts");
    let moved = plan(CustomPaper { offset: 20.0, gap: 12.0, ..Default::default() }, full);
    assert_eq!(moved.sheets[0].size, [720.0, 804.0]);
    assert!(moved.warnings.is_empty(), "an automatic width holds the offset: {:?}", moved.warnings);
    // Wherever the page stands, and fitted as well, the offset is its distance from the left.
    for scale in [full, ScaleMode::Fit] {
        let custom = CustomPaper { offset: 20.0, ..Default::default() };
        let centred = plan_sheets(&pages[1..], &SheetSetup { paper: Paper::Custom(custom), scale, ..Default::default() }).unwrap();
        assert_eq!(centred.sheets[0].cells[0].matrix * Point::ZERO, Point::new(20.0, 0.0));
        assert!(centred.warnings.is_empty(), "{:?}", centred.warnings);
    }

    let narrow = CustomPaper { width: Some(300.0), offset: 20.0, gap: 12.0, ..Default::default() };
    let cut = plan(narrow.clone(), full);
    assert_eq!(cut.sheets[0].size, [300.0, 804.0]);
    assert_eq!(cut.sheets[0].cells[0].matrix * Point::ZERO, Point::new(20.0, 0.0));
    assert!(cut.warnings[0].contains("the right side is cut off"), "{:?}", cut.warnings);

    let turned = plan(CustomPaper { transverse: true, ..narrow }, full);
    assert_eq!(turned.sheets[0].size, [804.0, 300.0]);
    let on = |p: (f64, f64)| turned.sheets[0].cells[0].matrix * Point::from(p);
    // Clockwise: the top of the page is at the right, its left side at the top.
    assert_eq!((on((0.0, 0.0)), on((0.0, 792.0)), on((100.0, 0.0))), (Point::new(792.0, 20.0), Point::new(0.0, 20.0), Point::new(792.0, 120.0)));

    let huge = SheetSetup { paper: Paper::Custom(CustomPaper::default()), scale: percent(1000.0, 1000.0), ..Default::default() };
    assert!(matches!(plan_sheets(&[page([612.0, 1500.0], 0.0)], &huge), Err(SheetError::Size(..))));
}

/// Paper of each page's own size, turned as asked: the page stays upright, or hangs, and is fitted.
#[test]
fn a_page_on_its_own_paper_is_turned_as_asked() {
    let pages = [page([612.0, 792.0], 0.0), page([400.0, 300.0], 0.0)];
    let plan = |orientation| plan_sheets(&pages, &SheetSetup { orientation, ..Default::default() }).unwrap();
    let auto = plan(Orient::Auto);
    assert_eq!([auto.sheets[0].size, auto.sheets[1].size], [[612.0, 792.0], [400.0, 300.0]]);
    assert_eq!(auto.fit, Some((1.0, 1.0)));
    let hanging = plan(Orient::ReversePortrait);
    assert_eq!(hanging.sheets[0].cells[0].matrix * Point::ZERO, Point::new(612.0, 792.0));
    let landscape = plan(Orient::Landscape);
    assert_eq!(landscape.sheets[0].size, [792.0, 612.0]);
    assert_eq!(landscape.fit, Some((612.0 / 792.0, 1.0)));
    assert!(landscape.warnings.iter().any(|w| w.contains("taller than the landscape sheet")), "{:?}", landscape.warnings);
}

/// Numbers that make no sense are refused or left out, and never put a page nowhere.
#[test]
fn hostile_numbers_are_refused() {
    for size in [[f64::NAN, 10.0], [0.0, 10.0], [f64::INFINITY, 10.0], [-5.0, 10.0]] {
        assert_eq!(plan_sheets(&[page(size, 0.0)], &SheetSetup::default()), Err(SheetError::Page));
    }
    let letter = SheetSetup { paper: Paper::Size([612.0, 792.0]), ..Default::default() };
    for overlap in [f64::NAN, -1.0, f64::INFINITY] {
        let setup = SheetSetup { scale: percent(100.0, 100.0), tile: Tile::Justified { overlap }, ..letter.clone() };
        assert_eq!(plan_sheets(&[page([5000.0; 2], 0.0)], &setup), Err(SheetError::Overlap));
    }
    for margins in [[f64::NAN; 4], [400.0, 0.0, 400.0, 0.0], [-10.0; 4]] {
        let plan = plan_sheets(&[page([612.0, 792.0], 0.0)], &SheetSetup { margins, ..letter.clone() }).unwrap();
        assert_eq!(plan.sheets[0].area, Rect::new(0.0, 0.0, 612.0, 792.0), "{margins:?}");
    }
    let stamp = SheetSetup { paper: Paper::Size([40.0, 40.0]), thumbnails: Some(25), ..Default::default() };
    assert_eq!(plan_sheets(&[page([612.0, 792.0], 0.0)], &stamp), Err(SheetError::Thumbnails(25)), "the gaps alone are wider");
    assert_eq!(plan_sheets(&[], &letter), Ok(SheetPlan::default()));
}
