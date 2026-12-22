//! Gradients on the plates: generated gradients and Ink Manager settings, separated as Separations
//! Preview separates them and as `file.print` prints them, against a model of its own that says which
//! plates have ink and how much at each point.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use designcraft_color::cms;
use designcraft_color::{Color, ColorType, Gradient, GradientKind, GradientStop, Swatch, SwatchValue, swatch};
use designcraft_compose::Cache;
use designcraft_doc::build::NewDocument;
use designcraft_doc::{Document, Fill, InkSettings, Item, ItemId, Shape, SpreadRef, Stroke};
use designcraft_geom::{Point, Rect, shapes};
use serde_json::json;

use crate::cmd::print::run::print_with;
use crate::separations::{Print, separate};
use crate::{Session, colormgmt};

const PROCESS: [&str; 4] = ["Cyan", "Magenta", "Yellow", "Black"];
/// In the order the model lets one be aliased to a later one, so that no alias closes a loop.
const SPOTS: [&str; 4] = ["Sky", "Gold", "Silver", "Neon"];
const GRADIENTS: usize = 8;
/// The page in points: whole pixels at 72 and at 150 dpi, the least `file.print` makes plates at.
const PAGE: (f64, f64) = (264.0, 216.0);
/// Of a tint: rounding to 8 bits in the PDF and in the plate, and the gradient's own steps.
const NEAR: f64 = 0.025;
/// An RGB stop beside inks is converted when the PDF is written, a solid RGB fill when it is separated.
const CONVERTED: f64 = 0.08;

fn color(name: &str) -> Color {
    match name {
        "Sky" => Color::lab(60.0, -10.0, -40.0),
        "Gold" => Color::cmyk(0.0, 0.3, 0.9, 0.1),
        "Silver" => Color::cmyk(0.2, 0.15, 0.1, 0.3),
        "Neon" => Color::rgb(1.0, 0.1, 0.5),
        "Ocean" => Color::cmyk(0.6, 0.0, 0.2, 0.0),
        "Wine" => Color::cmyk(0.0, 0.8, 0.4, 0.1),
        "Ash" => Color::gray(0.5),
        "Screen" => Color::rgb(0.1, 0.4, 0.9),
        "Leaf" => Color::lab(50.0, -40.0, 30.0),
        _ => panic!("{name}"),
    }
}

/// What a stop is painted in: a swatch at a tint of its own, or a colour without a swatch.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Paint {
    Swatch(&'static str),
    Tint(&'static str, f64),
    Plain,
    Paper,
    Registration(f64),
}

const PLAIN: [f32; 4] = [0.3, 0.7, 0.0, 0.0];
const PAINTS: [Paint; 18] = [
    Paint::Swatch("Sky"),
    Paint::Swatch("Gold"),
    Paint::Swatch("Gold"),
    Paint::Swatch("Silver"),
    Paint::Swatch("Neon"),
    Paint::Tint("Gold", 0.4),
    Paint::Tint("Silver", 0.25),
    Paint::Swatch("Ocean"),
    Paint::Swatch("Wine"),
    Paint::Tint("Ocean", 0.5),
    Paint::Swatch("Ash"),
    Paint::Swatch("Screen"),
    Paint::Swatch("Leaf"),
    Paint::Plain,
    Paint::Paper,
    Paint::Paper,
    Paint::Registration(1.0),
    Paint::Registration(0.5),
];

impl Paint {
    /// The name of its swatch.
    fn name(self) -> Option<String> {
        match self {
            Paint::Swatch(name) => Some(name.into()),
            Paint::Tint(base, tint) => Some(format!("{base} {tint}")),
            Paint::Plain => None,
            Paint::Paper => Some(swatch::PAPER.into()),
            Paint::Registration(tint) if tint < 1.0 => Some(format!("Marks {tint}")),
            Paint::Registration(_) => Some(swatch::REGISTRATION.into()),
        }
    }
}

/// Pseudorandom numbers below `n`, the same every run.
struct Dice(u64);
impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

#[derive(Clone, Debug)]
struct Fade {
    kind: GradientKind,
    stroke: bool,
    /// Offset, paint and the midpoint towards the next stop.
    stops: Vec<(f64, Paint, f64)>,
}

fn fade(dice: &mut Dice) -> Fade {
    // Radial on a line's stroke is a circle around its middle: fills only here.
    let (kind, stroke) = [(GradientKind::Linear, false), (GradientKind::Linear, true), (GradientKind::Radial, false)][dice.below(3)];
    let mut at = [0.0, 0.1][dice.below(2)];
    let stops = (0..2 + dice.below(3))
        .map(|_| {
            let stop = (at, PAINTS[dice.below(PAINTS.len())], [0.5, 0.5, 0.3, 0.7][dice.below(4)]);
            at += [0.2, 0.25, 0.3][dice.below(3)];
            stop
        })
        .collect();
    Fade { kind, stroke, stops }
}

/// The Ink Manager as the model reads it.
#[derive(Clone, Debug, Default)]
struct Inks {
    aliases: BTreeMap<&'static str, &'static str>,
    converted: Vec<&'static str>,
    all: bool,
    off: Vec<&'static str>,
    /// The spots painted solid on the second page only.
    away: Vec<&'static str>,
    /// The spot plates the first page has, by what is painted on it.
    sheet: Vec<&'static str>,
}

fn inks(dice: &mut Dice) -> Inks {
    let mut inks = Inks { all: dice.below(8) == 0, ..Default::default() };
    for (i, spot) in SPOTS.into_iter().enumerate() {
        match dice.below(6) {
            0 if i + 1 < SPOTS.len() => {
                inks.aliases.insert(spot, SPOTS[i + 1 + dice.below(SPOTS.len() - i - 1)]);
            }
            1 => {
                inks.aliases.insert(spot, PROCESS[dice.below(4)]);
            }
            2 => inks.converted.push(spot),
            3 => inks.off.push(spot),
            _ => {}
        }
    }
    // Their values are known without a solid to measure.
    inks.away = ["Gold", "Silver"].into_iter().filter(|_| dice.below(2) == 0).collect();
    inks
}

/// What a spot prints as.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Printed {
    Plate(&'static str),
    /// The colour of this spot, in process inks.
    Converted(&'static str),
}

/// How a stop prints: its tint on each plate it puts ink on.
#[derive(Clone, Debug, PartialEq)]
enum Ink {
    Tints(BTreeMap<&'static str, f64>),
    /// Process colour whose CMYK values are measured where the swatch is painted solid.
    AsSolid(&'static str),
}

impl Inks {
    fn printed(&self, spot: &'static str) -> Printed {
        let mut end = spot;
        while let Some(&to) = self.aliases.get(end).filter(|_| !self.all) {
            end = to;
        }
        let converted = SPOTS.contains(&end) && (self.all || self.converted.contains(&end));
        if converted { Printed::Converted(end) } else { Printed::Plate(end) }
    }

    /// Notes the spot plates that the first page has: from its solids, and from the stops of `fades`
    /// that name a spot.
    fn paint(&mut self, fades: &[Fade]) {
        let solids = SPOTS.into_iter().filter(|spot| !self.away.contains(spot));
        let stops = fades.iter().flat_map(|fade| &fade.stops).filter_map(|(_, paint, _)| match *paint {
            Paint::Swatch(name) | Paint::Tint(name, _) if SPOTS.contains(&name) => Some(name),
            _ => None,
        });
        let plates = solids.chain(stops).filter_map(|spot| match self.printed(spot) {
            Printed::Plate(plate) if SPOTS.contains(&plate) => Some(plate),
            _ => None,
        });
        self.sheet = plates.collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    }

    /// The plates `[Registration]` prints on: those the page has.
    fn plates(&self) -> Vec<&'static str> {
        PROCESS.into_iter().chain(self.sheet.iter().copied()).collect()
    }

    fn ink(&self, paint: Paint) -> Ink {
        let (name, tint) = match paint {
            Paint::Swatch(name) => (name, 1.0),
            Paint::Tint(name, tint) => (name, tint),
            Paint::Plain => return process(PLAIN, 1.0),
            Paint::Paper => return Ink::Tints(BTreeMap::new()),
            Paint::Registration(tint) => return Ink::Tints(self.plates().into_iter().map(|plate| (plate, tint)).collect()),
        };
        let name = match SPOTS.contains(&name).then(|| self.printed(name)) {
            Some(Printed::Plate(plate)) => return Ink::Tints(BTreeMap::from([(plate, tint)])),
            Some(Printed::Converted(end)) => end,
            None => name,
        };
        match color(name) {
            Color::Cmyk { c, m, y, k } => process([c, m, y, k], tint),
            Color::Gray { k } => process([0.0, 0.0, 0.0, k], tint),
            // No tint of these is among the paints; an alias to one can bring a tint along.
            Color::Rgb { .. } | Color::Lab { .. } if tint >= 1.0 => Ink::AsSolid(name),
            _ => Ink::AsSolid("tint"),
        }
    }
}

fn process(cmyk: [f32; 4], tint: f64) -> Ink {
    Ink::Tints(PROCESS.into_iter().zip(cmyk).map(|(plate, v)| (plate, f64::from(v) * tint)).filter(|(_, v)| *v > 0.0).collect())
}

fn stripe(row: usize) -> Rect {
    let y = 10.0 + 24.0 * row as f64;
    Rect::new(10.0, y, 210.0, y + 16.0)
}

/// Where swatch `name` is painted solid.
fn patch(name: &str) -> Point {
    let row = SPOTS.into_iter().chain(["Screen", "Leaf"]).position(|n| n == name).unwrap();
    Point::new(240.0, 20.0 + 24.0 * row as f64)
}

fn document(fades: &[Fade], inks: &Inks) -> Document {
    let mut d = Document::new(&NewDocument { width: PAGE.0, height: PAGE.1, pages: 2, facing_pages: false, bleed: [0.0; 4], ..Default::default() });
    let made = |name: &str, value: SwatchValue| Swatch { value, ..Swatch::color(name, Color::BLACK) };
    d.swatches.extend(SPOTS.map(|n| made(n, SwatchValue::Color { color: color(n), color_type: ColorType::Spot })));
    d.swatches.extend(["Ocean", "Wine", "Ash", "Screen", "Leaf"].map(|n| Swatch::color(n, color(n))));
    for paint in PAINTS {
        let (base, tint) = match paint {
            Paint::Tint(base, tint) => (base, tint),
            Paint::Registration(tint) if tint < 1.0 => (swatch::REGISTRATION, tint),
            _ => continue,
        };
        d.swatches.push(made(&paint.name().unwrap(), SwatchValue::Tint { base: base.into(), tint: tint as f32 }));
    }
    // The paper as an edited [Paper] shows it: it prints nothing all the same.
    for w in &mut d.swatches {
        if let SwatchValue::Paper { color } = &mut w.value {
            *color = Color::rgb(0.9, 0.85, 0.6);
        }
    }
    d.inks.aliases = inks.aliases.iter().map(|(from, to)| (from.to_string(), to.to_string())).collect();
    d.inks.to_process = inks.converted.iter().map(ToString::to_string).collect();
    d.inks.all_to_process = inks.all;
    d.inks.inks = inks.off.iter().map(|spot| InkSettings { print: false, ..InkSettings::named(spot) }).collect();
    let layer = d.default_layer();
    let paint_on = |d: &mut Document, spread: usize, shape: Shape, path, fill: Fill, stroke: Stroke| {
        let mut item = Item::new(ItemId(d.alloc()), layer, shape, path);
        (item.fill, item.stroke) = (fill, stroke);
        d.insert_item(SpreadRef::Doc(spread), item, None).unwrap();
    };
    let paint = |d: &mut Document, shape, path, fill, stroke| paint_on(d, 0, shape, path, fill, stroke);
    for name in SPOTS.into_iter().chain(["Screen", "Leaf"]) {
        let at = patch(name);
        let spread = usize::from(inks.away.contains(&name));
        let solid = shapes::rectangle(Rect::from_center_size(at, (14.0, 14.0)));
        paint_on(&mut d, spread, Shape::Rectangle, solid, Fill::swatch(name), Stroke::none());
    }
    for (row, fade) in fades.iter().enumerate() {
        let name = format!("Fade {row}");
        let stop = |&(offset, paint, midpoint): &(f64, Paint, f64)| {
            let [c, m, y, k] = PLAIN;
            let swatch = paint.name();
            let color = swatch.as_deref().map_or(Color::cmyk(c, m, y, k), |name| d.resolve_color(name, 1.0).unwrap());
            GradientStop { swatch, midpoint: midpoint as f32, ..GradientStop::new(offset as f32, color) }
        };
        let gradient = Gradient { kind: fade.kind, stops: fade.stops.iter().map(stop).collect() };
        d.swatches.push(made(&name, SwatchValue::Gradient { gradient }));
        let r = stripe(row);
        if fade.stroke {
            let y = r.center().y;
            let stroke = Stroke { swatch: name, tint: 1.0, weight: r.height(), ..Default::default() };
            paint(&mut d, Shape::GraphicLine, shapes::line(Point::new(r.x0, y), Point::new(r.x1, y)), Fill::none(), stroke);
        } else {
            paint(&mut d, Shape::Rectangle, shapes::rectangle(r), Fill::swatch(&name), Stroke::none());
        }
    }
    d
}

/// The plates of the page: a byte per pixel, 255 for a solid.
struct Plates {
    /// Pixels per point.
    scale: f64,
    width: usize,
    planes: BTreeMap<String, Vec<u8>>,
    /// The plates the Ink Manager turned off, which only a preview shows.
    left_out: Vec<&'static str>,
    warnings: Vec<String>,
}

impl Plates {
    fn previewed(doc: &Document) -> Self {
        let sheet = separate(doc, &Cache::new(), 0, 72.0, &Print::default()).unwrap();
        let named = sheet.plates.inks.iter().map(|(id, ink)| (ink.name().to_owned(), sheet.plates.plane(id).unwrap().to_vec()));
        let planes = named.collect();
        let scale = f64::from(sheet.plates.dpi) / 72.0;
        Plates { scale, width: sheet.plates.width as usize, planes, left_out: Vec::new(), warnings: sheet.warnings }
    }

    /// Read back from the pages `file.print` sends.
    fn printed(doc: &Document, inks: &Inks) -> Self {
        const DPI: f64 = 150.0;
        let mut s = Session::new();
        s.execute("file.new", &json!({})).unwrap();
        s.edit(|d, _| {
            *d = doc.clone();
            Ok(())
        })
        .unwrap();
        let mut sent = Vec::new();
        let result = print_with(&mut s, &json!({"colorMode": "separations", "plateResolution": DPI}), |pdf, _| {
            sent.push(pdf.to_vec());
            Ok(String::new())
        })
        .unwrap();
        let scale = DPI / 72.0;
        let size = ((PAGE.0 * scale) as u32, (PAGE.1 * scale) as u32);
        let pages = designcraft_render::PrintPages::open(&sent[0]).unwrap();
        let plane = |page: usize| pages.render_rgb(page, size).unwrap().as_chunks::<3>().0.iter().map(|px| 255 - px[0]).collect();
        let plates = result["separations"]["pages"][0]["plates"].as_array().unwrap();
        let planes = plates.iter().enumerate().map(|(page, plate)| (plate["ink"].as_str().unwrap().to_owned(), plane(page))).collect();
        let warnings = result["warnings"].as_array().unwrap().iter().map(ToString::to_string).collect();
        Plates { scale, width: size.0 as usize, planes, left_out: inks.off.clone(), warnings }
    }

    /// The tint of `plate` at pixel (`x`, `y`); none for a plate the page doesn't have.
    fn tint(&self, plate: &str, (x, y): (usize, usize)) -> f64 {
        self.planes.get(plate).map_or(0.0, |plane| f64::from(plane[y * self.width + x]) / 255.0)
    }

    fn pixel(&self, p: Point) -> (usize, usize) {
        ((p.x * self.scale) as usize, (p.y * self.scale) as usize)
    }
}

/// The tint of `plate` at `t` along `stops`: straight lines between them, through half way at each midpoint.
fn between(stops: &[(f64, f64, f64)], t: f64) -> f64 {
    let mut points = Vec::new();
    for (i, &(at, value, midpoint)) in stops.iter().enumerate() {
        points.push((at, value));
        if let Some(&(next, to, _)) = stops.get(i + 1) {
            points.push((at + (next - at) * midpoint, (value + to) / 2.0));
        }
    }
    let after = points.iter().position(|(at, _)| *at > t);
    match after {
        Some(0) => points[0].1,
        None => points.last().unwrap().1,
        Some(i) => {
            let ((a, from), (b, to)) = (points[i - 1], points[i]);
            from + (to - from) * (t - a) / (b - a)
        }
    }
}

fn check(sheet: &Plates, row: usize, fade: &Fade, inks: &Inks) {
    let context = || format!("{fade:?} with {inks:?}: {:?}", sheet.warnings);
    let paints: Vec<Paint> = fade.stops.iter().map(|s| s.1).collect();
    let printed: Vec<Ink> = paints.iter().map(|p| inks.ink(*p)).collect();
    if printed.contains(&Ink::AsSolid("tint")) {
        return;
    }
    let rgb = |ink: &Ink| matches!(ink, Ink::AsSolid(name) if matches!(color(name), Color::Rgb { .. }));
    // Every ink of the gradient is a process ink that no plate asks to keep: with an RGB stop it is
    // written in RGB, which mixes the inks of its other stops.
    let ink_of_its_own = |p: &Paint| match p {
        Paint::Swatch(n) | Paint::Tint(n, _) => SPOTS.contains(n) && matches!(inks.printed(n), Printed::Plate(_)),
        Paint::Registration(_) => true,
        Paint::Plain | Paint::Paper => false,
    };
    let in_rgb = printed.iter().any(rgb) && !paints.iter().any(ink_of_its_own);
    // Alone or with [Paper], RGB stops keep their own values where they are, but not in between.
    let only_rgb = printed.iter().all(|ink| rgb(ink) || *ink == Ink::Tints(BTreeMap::new()));
    let r = stripe(row);
    let y = sheet.pixel(r.center()).1;
    for plate in PROCESS.into_iter().chain(SPOTS) {
        if sheet.left_out.contains(&plate) {
            assert!(!sheet.planes.contains_key(plate), "{plate} is turned off\n{}", context());
            continue;
        }
        let stops: Vec<(f64, f64, f64)> = fade
            .stops
            .iter()
            .zip(&printed)
            .map(|(&(at, _, midpoint), ink)| {
                let value = match ink {
                    Ink::Tints(tints) => tints.get(plate).copied().unwrap_or(0.0),
                    Ink::AsSolid(name) if PROCESS.contains(&plate) => sheet.tint(plate, sheet.pixel(patch(name))),
                    Ink::AsSolid(_) => 0.0,
                };
                (at, value, midpoint)
            })
            .collect();
        let near = if printed.iter().any(rgb) { CONVERTED } else { NEAR };
        for x in sheet.pixel(r.origin()).0 + 3..sheet.pixel(Point::new(r.x1, r.y0)).0 - 3 {
            let at = Point::new((x as f64 + 0.5) / sheet.scale, (y as f64 + 0.5) / sheet.scale);
            let (dx, dy) = (at.x - r.center().x, at.y - r.center().y);
            let t = match fade.kind {
                GradientKind::Radial => (2.0 * dx / r.width()).hypot(2.0 * dy / r.height()),
                _ => dx / r.width() + 0.5,
            };
            let got = sheet.tint(plate, (x, y));
            let at_a_stop = stops.iter().any(|(at, ..)| (at - t).abs() < 0.003);
            if in_rgb && PROCESS.contains(&plate) && !(only_rgb && at_a_stop) {
                continue;
            }
            let want = between(&stops, t);
            assert!((got - want).abs() <= near, "{plate} at {t:.3}: {got:.3}, not {want:.3}\n{}", context());
        }
    }
}

#[test]
fn gradients_put_each_stops_ink_on_its_own_plates() {
    let _settings = colormgmt::lock_settings();
    cms::set_active(&cms::ColorSettings::default()).unwrap();
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
    let pages: Vec<(Inks, Vec<Fade>)> = (0..60)
        .map(|_| {
            let mut inks = inks(&mut dice);
            let fades: Vec<Fade> = (0..GRADIENTS).map(|_| fade(&mut dice)).collect();
            inks.paint(&fades);
            (inks, fades)
        })
        .collect();
    // The pages don't depend on each other, and one after the other they take most of a minute in a debug build.
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let page = next.fetch_add(1, Ordering::Relaxed);
                    let Some((inks, fades)) = pages.get(page) else { break };
                    check_page(page, inks, fades);
                }
            });
        }
    });
}

fn check_page(page: usize, inks: &Inks, fades: &[Fade]) {
    let doc = document(fades, inks);
    let mut sheets = vec![Plates::previewed(&doc)];
    // Printing draws the page at twice the size, once more for each plate.
    if page.is_multiple_of(4) {
        sheets.push(Plates::printed(&doc, inks));
    }
    for sheet in &sheets {
        let extra: Vec<_> = sheet.planes.keys().filter(|plate| !inks.plates().contains(&plate.as_str())).collect();
        assert!(extra.is_empty(), "plates of inks that only the other page has: {extra:?} with {inks:?} and {fades:?}");
        for (row, fade) in fades.iter().enumerate() {
            check(sheet, row, fade, inks);
        }
    }
}
