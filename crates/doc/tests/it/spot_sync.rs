//! The spot swatches that placed graphics bring, checked on generated runs of edits against a plain model
//! that decides name by name.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use designcraft_color::{Color, ColorType, Swatch, SwatchValue};
use designcraft_doc::build::NewDocument;
use designcraft_doc::geom::{Affine, Rect, shapes};
use designcraft_doc::{Asset, AssetId, Content, Document, Fill, Graphic, Item, ItemId, PlacedSpot, Shape, SpotColor, SpreadRef, SyncedSpots};
use proptest::prelude::*;

/// A file's inks: the number of each ink's name and its cyan in quarters, each name once.
type Inks = Vec<(usize, u8)>;

fn name(n: usize) -> String {
    format!("Ink {n}")
}

fn file_name(file: usize) -> String {
    format!("file-{file}.pdf")
}

fn cyan(v: u8) -> f32 {
    f32::from(v) / 4.0
}

fn value(ink: u8, spot: bool) -> SwatchValue {
    SwatchValue::Color { color: Color::cmyk(cyan(ink), 0.0, 0.5, 0.0), color_type: if spot { ColorType::Spot } else { ColorType::Process } }
}

fn spots(inks: &Inks) -> Vec<PlacedSpot> {
    inks.iter().map(|(n, ink)| PlacedSpot { name: name(*n), color: SpotColor::Cmyk([cyan(*ink), 0.0, 0.5, 0.0]) }).collect()
}

/// One change of an edit. An edit can hold several, as pasting a group or relinking many files does.
#[derive(Clone, Debug)]
enum Change {
    /// Places file `.0`; the inks count when the document doesn't have the file.
    Place(usize, Inks),
    /// Deletes a graphic.
    Remove(usize),
    /// File `.0` has other inks now, when it is placed.
    Update(usize, Inks),
    /// Makes or redefines a swatch by hand, when no graphic defines it: its name, cyan and whether it is a spot.
    Define(usize, u8, bool),
    /// Deletes a swatch, when no graphic defines it.
    Delete(usize),
}

fn change() -> impl Strategy<Value = Change> {
    let inks = || {
        prop::collection::vec((0usize..3, 0u8..3), 0..4).prop_map(|list| {
            let mut seen = BTreeSet::new();
            list.into_iter().filter(|(n, _)| seen.insert(*n)).collect::<Inks>()
        })
    };
    prop_oneof![
        3 => (0usize..3, inks()).prop_map(|(f, i)| Change::Place(f, i)),
        2 => (0usize..4).prop_map(Change::Remove),
        2 => (0usize..3, inks()).prop_map(|(f, i)| Change::Update(f, i)),
        1 => (0usize..3, 0u8..3, any::<bool>()).prop_map(|(n, i, s)| Change::Define(n, i, s)),
        1 => (0usize..3).prop_map(Change::Delete),
    ]
}

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    name: usize,
    ink: u8,
    spot: bool,
    /// Its definition came from a graphic and nobody changed it since.
    came: bool,
}

#[derive(Clone, Debug, Default)]
struct Model {
    swatches: Vec<Entry>,
    /// The files the document has, placed or not.
    files: BTreeMap<usize, Inks>,
    /// The file each graphic shows.
    graphics: Vec<usize>,
}

impl Model {
    fn shows(&self, file: usize) -> bool {
        self.graphics.contains(&file)
    }

    fn ink_in(&self, file: usize, name: usize) -> Option<u8> {
        self.files.get(&file)?.iter().find(|(n, _)| *n == name).map(|(_, ink)| *ink)
    }

    fn placed(&self, name: usize) -> bool {
        self.swatches.iter().any(|e| e.name == name && e.came) && self.graphics.iter().any(|f| self.ink_in(*f, name).is_some())
    }

    /// The end of the edit that began at `before`.
    fn finish(&mut self, before: &Model, replace: bool) -> SyncedSpots {
        let shown: BTreeSet<usize> = self.graphics.iter().copied().collect();
        let news: Vec<usize> = shown.into_iter().filter(|f| !before.shows(*f) || before.files.get(f) != self.files.get(f)).collect();
        let mut names: Vec<usize> = Vec::new();
        for (n, _) in news.iter().filter_map(|f| self.files.get(f)).flatten() {
            if !names.contains(n) {
                names.push(*n);
            }
        }
        let mut told = SyncedSpots::default();
        for n in names {
            let offers: Vec<(usize, u8)> = news.iter().filter_map(|f| Some((*f, self.ink_in(*f, n)?))).collect();
            let (file, ink) = offers[0];
            let Some(entry) = self.swatches.iter_mut().find(|e| e.name == n) else {
                self.swatches.push(Entry { name: n, ink, spot: true, came: true });
                told.added.push(name(n));
                continue;
            };
            if entry.came && before.placed(n) {
                // Only a file that had the ink in another colour moves it.
                let recoloured = offers.iter().find(|(f, ink)| before.shows(*f) && before.ink_in(*f, n).is_some_and(|old| old != *ink));
                if let Some((_, ink)) = recoloured {
                    entry.ink = *ink;
                }
            } else if !(entry.spot && entry.ink == ink) {
                entry.came = replace;
                if replace {
                    (entry.ink, entry.spot) = (ink, true);
                    told.replaced.push((name(n), file_name(file)));
                }
            }
        }
        told
    }
}

fn asset(file: usize, inks: &Inks) -> Asset {
    Asset { id: AssetId(1000 + file as u64), name: file_name(file), spots: spots(inks), ..Default::default() }
}

fn graphic(d: &mut Document, asset: AssetId) -> ItemId {
    let id = ItemId(d.alloc());
    let mut it = Item::new(id, d.default_layer(), Shape::Rectangle, shapes::rectangle(Rect::new(0.0, 0.0, 30.0, 20.0)));
    it.content = Content::Graphic(Graphic {
        transparency: Default::default(),
        layer_options: None,
        asset,
        size: (30.0, 20.0),
        xf: Affine::IDENTITY,
        clip: None,
        auto_fit: Default::default(),
        fit_align: 4,
        crop: [0.0; 4],
        wrap: Default::default(),
        fill: Default::default(),
        color: None,
    });
    d.insert_item(SpreadRef::Doc(0), it, None).unwrap();
    id
}

/// Makes `change` in the document and the model. `before` is the model when the edit began.
fn apply(change: &Change, d: &mut Document, items: &mut Vec<ItemId>, m: &mut Model, before: &Model) {
    match change {
        Change::Place(f, inks) => {
            let made = asset(*f, m.files.entry(*f).or_insert_with(|| inks.clone()));
            let id = made.id;
            d.assets.entry(id).or_insert_with(|| Arc::new(made));
            items.push(graphic(d, id));
            m.graphics.push(*f);
        }
        Change::Remove(i) if !items.is_empty() => {
            let i = i % items.len();
            d.remove_item(items.remove(i)).unwrap();
            m.graphics.remove(i);
        }
        Change::Update(f, inks) if m.shows(*f) => {
            let new = asset(*f, inks);
            d.assets.insert(new.id, Arc::new(new));
            m.files.insert(*f, inks.clone());
        }
        Change::Define(n, ink, spot) if !before.placed(*n) => {
            let made = Swatch { value: value(*ink, *spot), ..Swatch::color(&name(*n), Color::WHITE) };
            match d.swatches.iter_mut().find(|w| w.name == made.name) {
                Some(w) => *w = made,
                None => d.swatches.push(made),
            }
            let entry = Entry { name: *n, ink: *ink, spot: *spot, came: false };
            match m.swatches.iter_mut().find(|e| e.name == *n) {
                Some(e) => *e = entry,
                None => m.swatches.push(entry),
            }
        }
        Change::Delete(n) if !before.placed(*n) => {
            d.swatches.retain(|w| w.name != name(*n));
            m.swatches.retain(|e| e.name != *n);
        }
        _ => {}
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 500, ..ProptestConfig::default() })]

    /// After each edit the swatches, their order, which ones a graphic defines and what is told are the model's.
    #[test]
    fn placed_spots_follow_the_model(edits in prop::collection::vec((prop::collection::vec(change(), 1..4), any::<bool>()), 1..10)) {
        let (mut d, mut m, mut items) = (Document::new(&NewDocument::default()), Model::default(), Vec::new());
        for (changes, replace) in edits {
            let (was, before) = (d.clone(), m.clone());
            for c in &changes {
                apply(c, &mut d, &mut items, &mut m, &before);
            }
            let arrived = d.arrived_spot_graphics(&was);
            let told = d.sync_placed_spots(&arrived, &was, replace);
            prop_assert_eq!(told, m.finish(&before, replace));
            let placed = d.placed_spot_swatches();
            let shown: Vec<_> =
                d.swatches.iter().filter(|w| w.name.starts_with("Ink ")).map(|w| (w.name.clone(), w.value.clone(), placed.contains(&w.name))).collect();
            let expected: Vec<_> = m.swatches.iter().map(|e| (name(e.name), value(e.ink, e.spot), m.placed(e.name))).collect();
            prop_assert_eq!(shown, expected);
        }
    }
}

/// An unnamed colour gives its name to an arriving ink and keeps its look where it is used; names that are no ink
/// of their own bring nothing.
#[test]
fn an_unnamed_colour_moves_aside_and_special_names_are_left_alone() {
    let mut d = Document::new(&NewDocument::default());
    d.swatches.push(Swatch { named: false, hidden: true, ..Swatch::color("Gold", Color::rgb(0.1, 0.4, 0.6)) });
    let id = ItemId(d.alloc());
    let mut it = Item::new(id, d.default_layer(), Shape::Rectangle, shapes::rectangle(Rect::new(0.0, 0.0, 30.0, 20.0)));
    it.fill = Fill::swatch("Gold");
    d.insert_item(SpreadRef::Doc(0), it, None).unwrap();
    let was = d.clone();
    let ink = |name: &str| PlacedSpot { name: name.into(), color: SpotColor::Cmyk([0.0, 0.25, 1.0, 0.0]) };
    let file = Asset { id: AssetId(1000), spots: ["Gold", "[Paper]", "Cyan", ""].map(ink).to_vec(), ..Default::default() };
    d.assets.insert(file.id, Arc::new(file));
    graphic(&mut d, AssetId(1000));
    let told = d.sync_placed_spots(&d.arrived_spot_graphics(&was), &was, true);
    assert_eq!(told, SyncedSpots { added: vec!["Gold".into()], replaced: Vec::new() });
    let filled = d.item(id).unwrap().fill.swatch.clone();
    assert_ne!(filled, "Gold");
    assert_eq!(d.swatch(&filled).unwrap().value, was.swatch("Gold").unwrap().value, "the object looks the same");
    assert_eq!(d.swatch("[Paper]"), was.swatch("[Paper]"));
}
