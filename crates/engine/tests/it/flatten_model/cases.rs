//! The generated documents: a few flat rectangles and groups on a coarse grid, made from a seed.

use std::fmt::Write;

use designcraft_color::BlendMode;
use designcraft_engine::Session;
use serde_json::{Value, json};

use super::ink::{INKS, PerInk, covers};

/// The page is this many grid cells wide and high.
pub const GRID: i32 = 24;
/// A grid cell's side, in points.
pub const CELL: f64 = 10.0;

/// Name, CMYK percentages, and the plate of a spot ink (whose CMYK is only its alternate colour).
/// Multiples of 20 % are exact in the 8 bits the writer keeps, so a dodge or burn, which divides,
/// has no rounding to enlarge. [Black] is left out: a preference makes it overprint by itself.
const SWATCHES: [(&str, [u32; 4], Option<usize>); 11] = [
    ("Sky", [100, 0, 0, 0], None),
    ("Lemon", [0, 0, 100, 0], None),
    ("Rose", [0, 60, 0, 0], None),
    ("Brick", [0, 100, 80, 0], None),
    ("Moss", [60, 0, 80, 0], None),
    ("Sand", [20, 40, 60, 0], None),
    ("Slate", [80, 40, 20, 40], None),
    ("Soot", [0, 0, 0, 100], None),
    // No ink at all: it knocks out what lies under it, and overprinting it paints nothing.
    ("Blank", [0, 0, 0, 0], None),
    ("Gold", [0, 20, 80, 10], Some(4)),
    ("Teal", [80, 0, 40, 0], Some(5)),
];

pub struct Object {
    pub kind: Kind,
    /// Percent.
    pub opacity: u32,
    pub blend: BlendMode,
}

pub enum Kind {
    Rect {
        /// Left, top, right and bottom, in grid cells.
        cells: [i32; 4],
        /// Index in [`SWATCHES`].
        swatch: usize,
        /// Percent; 100 for a process swatch.
        tint: u32,
        overprint: bool,
    },
    Group {
        isolate: bool,
        knockout: bool,
        /// Bottom to top.
        children: Vec<Object>,
    },
}

impl Object {
    pub fn rect(cells: [i32; 4], swatch: &str) -> Self {
        let swatch = SWATCHES.iter().position(|(name, ..)| *name == swatch).unwrap();
        Self::new(Kind::Rect { cells, swatch, tint: 100, overprint: false })
    }

    pub fn group(isolate: bool, knockout: bool, children: Vec<Object>) -> Self {
        Self::new(Kind::Group { isolate, knockout, children })
    }

    fn new(kind: Kind) -> Self {
        Self { kind, opacity: 100, blend: BlendMode::Normal }
    }

    pub fn opacity(self, opacity: u32) -> Self {
        Self { opacity, ..self }
    }

    pub fn blend(self, blend: BlendMode) -> Self {
        Self { blend, ..self }
    }

    pub fn overprinting(mut self) -> Self {
        if let Kind::Rect { overprint, .. } = &mut self.kind {
            *overprint = true;
        }
        self
    }

    /// The ink a rectangle's fill asks for, 0 to 1 for each plate.
    pub fn tints(&self) -> PerInk<f64> {
        let mut tints = [0.0; INKS.len()];
        if let Kind::Rect { swatch, tint, .. } = self.kind {
            let (_, cmyk, spot) = SWATCHES[swatch];
            match spot {
                Some(plate) => tints[plate] = f64::from(tint) / 100.0,
                None => (0..4).for_each(|i| tints[i] = f64::from(cmyk[i]) / 100.0),
            }
        }
        tints
    }

    /// It involves transparency: opacity, a blend mode or Knockout Group, on it or inside it.
    /// Isolate Blending alone changes nothing unless something in the group blends.
    pub fn is_transparent(&self) -> bool {
        let inside = match &self.kind {
            Kind::Rect { .. } => false,
            Kind::Group { knockout, children, .. } => *knockout || children.iter().any(Object::is_transparent),
        };
        inside || self.opacity < 100 || self.blend != BlendMode::Normal
    }

    /// The object as the file holds it: a group without a setting of its own leaves no trace there,
    /// so what is grouped in it counts one by one.
    pub fn parts(&self) -> Vec<&Object> {
        match &self.kind {
            Kind::Group { isolate: false, knockout: false, children } if self.opacity == 100 && self.blend == BlendMode::Normal => {
                children.iter().flat_map(Object::parts).collect()
            }
            _ => vec![self],
        }
    }

    /// It is, or holds, a group that isolates its blending.
    pub fn isolates(&self) -> bool {
        matches!(&self.kind, Kind::Group { isolate, children, .. } if *isolate || children.iter().any(Object::isolates))
    }

    /// The rectangles of the object and what is grouped in it.
    pub fn rects(&self) -> Vec<[i32; 4]> {
        match &self.kind {
            Kind::Rect { cells, .. } => vec![*cells],
            Kind::Group { children, .. } => children.iter().flat_map(Object::rects).collect(),
        }
    }

    pub fn paints(&self, cell: [i32; 2]) -> bool {
        self.rects().into_iter().any(|r| covers(r, cell))
    }

    pub fn bounds(&self) -> [i32; 4] {
        let join = |a: [i32; 4], b: [i32; 4]| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])];
        self.rects().into_iter().reduce(join).unwrap()
    }

    pub fn on_page(&self) -> bool {
        overlap(self.bounds(), [0, 0, GRID, GRID])
    }
}

/// The two share an area, not only an edge.
pub fn overlap(a: [i32; 4], b: [i32; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// SplitMix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// From `low` to `high`, both possible; `low` when `high` is smaller.
    fn range(&mut self, low: i32, high: i32) -> i32 {
        let span = u64::from(high.saturating_sub(low).max(0).unsigned_abs()) + 1;
        low + (self.next() % span) as i32
    }

    fn percent(&mut self, chance: i32) -> bool {
        self.range(1, 100) <= chance
    }
}

/// The objects of case `seed`, bottom to top.
pub fn generate(seed: u64) -> Vec<Object> {
    let mut rng = Rng(seed);
    let mut placed = Vec::new();
    let count = rng.range(3, 7);
    let mut objects = Vec::new();
    if seed.is_multiple_of(6) {
        // Opaque objects in an isolated group: the page has a transparency group that changes
        // nothing.
        let mut opaque = || object(&mut rng, 2, &mut placed).opacity(100).blend(BlendMode::Normal);
        objects.push(Object::group(true, false, vec![opaque(), opaque()]));
    }
    while objects.len() < count as usize {
        objects.push(object(&mut rng, 0, &mut placed));
    }
    // One object of the case has the mode of its turn, so 16 seeds in a row use every mode.
    let turn = rng.range(1, count - 1) as usize;
    objects[turn].blend = BlendMode::ALL[(seed % 16) as usize];
    objects
}

/// The objects of case `seed` without what craft-prepress is known to composite by other rules:
/// - where the page shows through (on it, or in groups that don't isolate), a blend mode other
///   than Normal and Multiply, which blends with white paper there;
/// - Difference and Exclusion, which it applies to spot inks;
/// - overprint in an isolated group, which it applies over a partly transparent backdrop as over
///   an opaque one.
pub fn generate_settled(seed: u64) -> Vec<Object> {
    let mut objects = generate(seed);
    settle(&mut objects, true);
    objects
}

fn settle(objects: &mut [Object], page_shows: bool) {
    for o in objects {
        match o.blend {
            BlendMode::Normal | BlendMode::Multiply => {}
            _ if page_shows => o.blend = BlendMode::Multiply,
            BlendMode::Difference | BlendMode::Exclusion => o.blend = BlendMode::Screen,
            _ => {}
        }
        // The writer isolates an object with opacity or a blend mode.
        let written_isolated = o.opacity < 100 || o.blend != BlendMode::Normal;
        match &mut o.kind {
            Kind::Rect { overprint, .. } => *overprint &= page_shows,
            Kind::Group { isolate, children, .. } => settle(children, page_shows && !*isolate && !written_isolated),
        }
    }
}

fn object(rng: &mut Rng, depth: u32, placed: &mut Vec<[i32; 4]>) -> Object {
    let kind = if depth < 2 && rng.percent(35) {
        let children = (0..rng.range(2, 3)).map(|_| object(rng, depth + 1, placed)).collect();
        Kind::Group { isolate: rng.percent(40), knockout: rng.percent(40), children }
    } else {
        // The two spots are drawn for apart from the nine process swatches, to come up more often.
        let spot = rng.percent(40);
        let swatch = if spot { rng.range(9, 10) } else { rng.range(0, 8) } as usize;
        let tint = if spot { 20 * rng.range(1, 5) as u32 } else { 100 };
        let cells = place(rng, placed);
        placed.push(cells);
        Kind::Rect { cells, swatch, tint, overprint: rng.percent(40) }
    };
    let opacity = if rng.percent(40) { 10 * rng.range(2, 9) as u32 } else { 100 };
    let blend = if rng.percent(30) { BlendMode::ALL[rng.range(1, 15) as usize] } else { BlendMode::Normal };
    Object { kind, opacity, blend }
}

/// A rectangle, most often placed by one that is there already.
fn place(rng: &mut Rng, placed: &[[i32; 4]]) -> [i32; 4] {
    let (w, h) = (rng.range(3, 12), rng.range(3, 12));
    let (x, y) = (rng.range(0, GRID - w), rng.range(0, GRID - h));
    let free = [x, y, x + w, y + h];
    if placed.is_empty() {
        return free;
    }
    let base = placed[rng.range(0, placed.len() as i32 - 1) as usize];
    if !overlap(base, [0, 0, GRID, GRID]) {
        return free;
    }
    let [x0, y0, x1, y1] = base;
    match rng.range(1, 100) {
        // Over a corner or an edge of it; this one can cross the page edge.
        1..=35 => {
            let (x, y) = (rng.range(x0 + 1, x1 - 1), rng.range(y0 - 2, y1 - 1).max(0));
            [x, y, x + w, y + h]
        }
        // Inside it.
        36..=50 => {
            let (x, y) = (rng.range(x0 + 1, x1 - 2), rng.range(y0 + 1, y1 - 2));
            [x, y, rng.range(x + 1, x1 - 1), rng.range(y + 1, y1 - 1)]
        }
        51..=60 => base,
        // Sharing part of its right edge, or of its bottom edge.
        61..=70 if rng.percent(50) => [x1, y0, x1 + w, y0 + h],
        61..=70 => [x0, y1, x0 + w, y1 + h],
        // On the pasteboard, off the page.
        71..=74 => [GRID + 1, y, GRID + 1 + w, y + h],
        _ => free,
    }
}

fn run(s: &mut Session, command: &str, params: Value) -> Result<Value, String> {
    s.execute(command, &params).map_err(|e| format!("{command} {params}: {e}"))
}

/// A document of `objects`, and the ids of the top-level ones, bottom to top.
pub fn build(objects: &[Object]) -> Result<(Session, Vec<u64>), String> {
    let mut s = Session::new();
    let side = f64::from(GRID) * CELL;
    run(&mut s, "file.new", json!({"pages": 1, "facingPages": false, "width": side, "height": side}))?;
    // The writer then gives the page a DeviceCMYK group, so process colours blend as the inks the
    // model blends.
    run(&mut s, "edit.transparencyBlendSpace", json!({"space": "cmyk"}))?;
    for (name, [c, m, y, k], spot) in SWATCHES {
        run(&mut s, "swatch.create", json!({"name": name, "color": {"c": c, "m": m, "y": y, "k": k}, "spot": spot.is_some()}))?;
    }
    let ids = objects.iter().map(|o| create(&mut s, o)).collect::<Result<_, _>>()?;
    Ok((s, ids))
}

/// Makes `object` on top of the page's objects.
fn create(s: &mut Session, object: &Object) -> Result<u64, String> {
    let made = match &object.kind {
        Kind::Rect { cells, .. } => run(s, "frame.create", json!({"rect": cells.map(|c| f64::from(c) * CELL), "content": "unassigned"}))?,
        Kind::Group { children, .. } => {
            let ids = children.iter().map(|c| create(s, c)).collect::<Result<Vec<_>, _>>()?;
            run(s, "object.group", json!({"ids": ids}))?
        }
    };
    let id = made["id"].as_u64().ok_or("no id for a new object")?;
    match object.kind {
        Kind::Rect { swatch, tint, overprint, .. } => {
            run(s, "object.stroke", json!({"ids": [id], "swatch": "[None]", "weight": 0}))?;
            run(s, "object.fill", json!({"ids": [id], "swatch": SWATCHES[swatch].0, "tint": f64::from(tint) / 100.0}))?;
            run(s, "object.attributes", json!({"ids": [id], "overprintFill": overprint}))?;
        }
        Kind::Group { isolate, knockout, .. } => {
            run(s, "object.transparencyGroup", json!({"ids": [id], "isolate": isolate, "knockout": knockout}))?;
        }
    }
    let opacity = f64::from(object.opacity) / 100.0;
    run(s, "object.opacity", json!({"ids": [id], "level": "object", "opacity": opacity, "blend": object.blend.label()}))?;
    Ok(id)
}

/// The objects as a list to read, bottom to top, with sizes in points.
pub fn listing(objects: &[Object]) -> String {
    let mut out = String::new();
    list(objects, 1, &mut out);
    out
}

fn list(objects: &[Object], depth: usize, out: &mut String) {
    for (i, o) in objects.iter().enumerate() {
        write!(out, "{:indent$}{}. ", "", i + 1, indent = depth * 2).unwrap();
        match &o.kind {
            Kind::Rect { cells, swatch, tint, overprint } => {
                let (name, cmyk, spot) = SWATCHES[*swatch];
                write!(out, "rect {:?} pt, ", cells.map(|c| f64::from(c) * CELL)).unwrap();
                match spot {
                    Some(_) => write!(out, "{name} (spot) {tint} %").unwrap(),
                    None => write!(out, "{name} CMYK {cmyk:?}").unwrap(),
                }
                out.push_str(if *overprint { ", overprint" } else { "" });
            }
            Kind::Group { isolate, knockout, .. } => {
                out.push_str("group");
                out.push_str(if *isolate { ", isolated" } else { "" });
                out.push_str(if *knockout { ", knockout" } else { "" });
            }
        }
        if o.opacity < 100 {
            write!(out, ", opacity {} %", o.opacity).unwrap();
        }
        if o.blend != BlendMode::Normal {
            write!(out, ", {}", o.blend.label()).unwrap();
        }
        out.push('\n');
        if let Kind::Group { children, .. } = &o.kind {
            list(children, depth + 1, out);
        }
    }
}

/// The seeds the test runs hold every kind of case: a change to the generator that loses one
/// would leave the comparison passing on less.
#[test]
fn the_cases_hold_every_kind_of_object_and_overlap() {
    fn walk<'a>(objects: &'a [Object], depth: u32, found: &mut Vec<(&'a Object, u32)>) {
        for o in objects {
            found.push((o, depth));
            if let Kind::Group { children, .. } = &o.kind {
                walk(children, depth + 1, found);
            }
        }
    }
    let cases: Vec<Vec<Object>> = super::SEEDS.map(generate).collect();
    let mut found = Vec::new();
    cases.iter().for_each(|c| walk(c, 0, &mut found));

    for mode in BlendMode::ALL {
        assert!(found.iter().any(|(o, _)| o.blend == mode), "{mode:?}");
    }
    for wanted in [(false, false), (true, false), (false, true), (true, true)] {
        for wanted_depth in [0, 1] {
            let group = |o: &Object| matches!(o.kind, Kind::Group { isolate, knockout, .. } if (isolate, knockout) == wanted);
            assert!(found.iter().any(|(o, depth)| *depth == wanted_depth && group(o)), "isolate, knockout {wanted:?} at depth {wanted_depth}");
        }
    }
    let quiet = |o: &Object| matches!(o.kind, Kind::Group { isolate: true, .. }) && !o.is_transparent();
    assert!(found.iter().any(|(o, _)| quiet(o)), "an isolated group without transparency");
    // Overprint counts where the path has no group of its own.
    for spot in [false, true] {
        let overprints = |o: &Object| matches!(o.kind, Kind::Rect { swatch, overprint: true, .. } if SWATCHES[swatch].2.is_some() == spot);
        assert!(found.iter().any(|(o, _)| overprints(o) && !o.is_transparent()), "overprint, spot {spot}");
    }
    let page = [0, 0, GRID, GRID];
    let inside = |a: [i32; 4], b: [i32; 4]| a[0] > b[0] && a[1] > b[1] && a[2] < b[2] && a[3] < b[3];
    let touch = |a: [i32; 4], b: [i32; 4]| !overlap(a, b) && a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3];
    let kinds: [(&str, &dyn Fn([i32; 4], [i32; 4]) -> bool); 7] = [
        ("identical", &|a, b| a == b),
        ("nested", &|a, b| inside(a, b)),
        ("partly overlapping", &|a, b| overlap(a, b) && a != b && !inside(a, b) && !inside(b, a)),
        ("touching", &|a, b| touch(a, b)),
        ("apart", &|a, b| !touch(a, b) && !overlap(a, b)),
        ("off the page", &|a, _| !overlap(a, page)),
        ("across the page edge", &|a, _| overlap(a, page) && (a[2] > GRID || a[3] > GRID)),
    ];
    for (name, holds) in kinds {
        let any = cases.iter().any(|c| {
            let rects: Vec<[i32; 4]> = c.iter().flat_map(Object::rects).collect();
            rects.iter().enumerate().any(|(i, a)| rects[..i].iter().any(|b| holds(*a, *b)))
        });
        assert!(any, "{name}");
    }
}
