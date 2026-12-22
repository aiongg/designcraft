//! The Swatches panel's list operations on generated documents, checked against plain models: what
//! each object shows, and lists sorted by keys the test makes itself.

use std::collections::{BTreeMap, BTreeSet};

use designcraft_color::{Color, ColorType, Gradient, GradientKind, GradientStop, Swatch, SwatchValue};
use designcraft_doc::build::NewDocument;
use designcraft_doc::geom::{Rect, shapes};
use designcraft_doc::{
    CharAttrs, ColorGroup, Document, Item, ItemId, MAX_GROUP_NAME, ParaFormat, ParagraphStyle, Shape, SpreadRef, StoryId, SwatchAdoption,
    SwatchClash, SwatchOrder, SwatchReplacement, Table,
};
use proptest::prelude::*;

/// A generated swatch. Components and tints are quarters, so colours computed two ways are equal.
#[derive(Clone, Debug)]
struct Made {
    /// 0–2 a colour (CMYK, RGB, grey), 3 a tint, 4 a gradient. A tint of a swatch that is no earlier
    /// colour is a plain colour instead, and so is a stop on one that is no earlier colour or tint.
    kind: u8,
    parts: [u8; 4],
    spot: bool,
    of: usize,
    hidden: bool,
    group: Option<usize>,
}

fn made() -> impl Strategy<Value = Made> {
    (0u8..5, prop::array::uniform4(0u8..5), any::<bool>(), 0usize..8, prop::bool::weighted(0.2), prop::option::weighted(0.4, 0usize..2))
        .prop_map(|(kind, parts, spot, of, hidden, group)| Made { kind, parts, spot, of, hidden, group })
}

fn quarter(v: u8) -> f32 {
    f32::from(v) / 4.0
}

fn is_color(m: &Made) -> bool {
    m.kind < 3
}

fn name(i: usize) -> String {
    format!("S{i}")
}

fn color(m: &Made) -> Color {
    let [a, b, c, d] = m.parts.map(quarter);
    match m.kind {
        1 => Color::rgb(a, b, c),
        2 => Color::gray(a),
        _ => Color::cmyk(a, b, c, d),
    }
}

fn is_tint(all: &[Made], i: usize) -> bool {
    all[i].kind == 3 && made_from(all, i).is_some()
}

/// The swatch that swatch `i` is a tint of or has a stop on.
fn made_from(all: &[Made], i: usize) -> Option<usize> {
    let of = all[i].of;
    (of < i && (is_color(&all[of]) || all[i].kind == 4 && is_tint(all, of))).then_some(of)
}

fn swatch(all: &[Made], i: usize) -> Swatch {
    let m = &all[i];
    let color = color(m);
    let of = made_from(all, i).filter(|_| !is_color(m)).map(name);
    let value = match (m.kind, of) {
        (3, Some(base)) => SwatchValue::Tint { base, tint: 0.5 },
        (4, of) => SwatchValue::Gradient {
            gradient: Gradient {
                kind: GradientKind::Linear,
                stops: vec![GradientStop { swatch: of, ..GradientStop::new(0.0, color) }, GradientStop::new(1.0, Color::WHITE)],
            },
        },
        _ => SwatchValue::Color { color, color_type: if m.spot { ColorType::Spot } else { ColorType::Process } },
    };
    Swatch { name: name(i), value, locked: false, named: true, hidden: m.hidden, overprint: false, imported: false, mixed: None }
}

const GROUPS: usize = 2;

fn with_swatches(all: &[Made]) -> Document {
    let mut d = Document::new(&NewDocument::default());
    d.swatches.extend((0..all.len()).map(|i| swatch(all, i)));
    for g in 0..GROUPS {
        let swatches = (0..all.len()).filter(|&i| all[i].group == Some(g)).map(name).collect();
        d.color_groups.push(ColorGroup { name: format!("G{g}"), swatches });
    }
    d.refresh_gradient_stops();
    d
}

/// One place of each kind that names a swatch, and the document's other names are of specials.
const SITES: usize = 7;
const STYLE_SITE: usize = 5;

struct Used {
    d: Document,
    item: ItemId,
    story: StoryId,
}

fn using(all: &[Made], sites: &[String; SITES]) -> Used {
    let mut d = with_swatches(all);
    let layer = d.default_layer();
    let (_, story) = d.add_text_frame(SpreadRef::Doc(0), Rect::new(0.0, 0.0, 200.0, 200.0), layer, "some text", ParaFormat::default()).unwrap();
    let item = ItemId(d.alloc());
    let mut it = Item::new(item, layer, Shape::Rectangle, shapes::rectangle(Rect::new(0.0, 210.0, 50.0, 300.0)));
    it.fill.swatch = sites[0].clone();
    it.fill.tint = 0.5;
    it.stroke.swatch = sites[1].clone();
    d.insert_item(SpreadRef::Doc(0), it, None).unwrap();
    let st = d.story_mut(story).unwrap();
    st.format_chars(0..4, |f| f.over.fill = Some(sites[2].clone()));
    let mut t = Table::new(77, 1, 1, 0, 0, 90.0);
    t.cells[0].fill = sites[3].clone();
    let end = st.len();
    st.insert_table(end, t);
    d.footnote_options.rule.color = sites[4].clone();
    d.styles_mut().paragraph.push(ParagraphStyle {
        name: "Set in a swatch".into(),
        based_on: None,
        next_style: None,
        para: Default::default(),
        chars: CharAttrs { fill: Some(sites[STYLE_SITE].clone()), ..Default::default() },
        shortcut: String::new(),
    });
    d.settings.new_object.fill = sites[6].clone();
    Used { d, item, story }
}

/// What the places of [`using`] name now, read one by one.
fn sites(u: &Used) -> [String; SITES] {
    let it = u.d.item(u.item).unwrap();
    let st = u.d.story(u.story).unwrap();
    [
        it.fill.swatch.clone(),
        it.stroke.swatch.clone(),
        st.char_format_at(1).over.fill.clone().unwrap(),
        st.tables.values().next().unwrap().cells[0].fill.clone(),
        u.d.footnote_options.rule.color.clone(),
        u.d.styles.para("Set in a swatch").unwrap().chars.fill.clone().unwrap(),
        u.d.settings.new_object.fill.clone(),
    ]
}

/// What an object with swatch `name` shows: the colours of its gradient, or its colour.
fn look(d: &Document, name: &str) -> Vec<Option<Color>> {
    match d.swatch(name).map(|w| &w.value) {
        Some(SwatchValue::Gradient { gradient }) => gradient.stops.iter().map(|s| Some(s.color)).collect(),
        _ => vec![d.resolve_color(name, 1.0)],
    }
}

/// `d` with its generated swatches under the names `to` gives them.
fn renamed(mut d: Document, to: &dyn Fn(usize) -> String) -> Document {
    let own = d.swatches.iter().position(|w| w.name == name(0)).unwrap_or(d.swatches.len());
    for i in (0..d.swatches.len() - own).filter(|&i| to(i) != name(i)) {
        d.swatches[own + i].name = to(i);
        d.rename_swatch_refs(&name(i), &to(i));
    }
    d
}

/// Names for the swatches of `all`, half of them the name another colour, or the swatch itself, has by its values: what
/// takes a deleted swatch's place as an unnamed colour is named so.
fn value_names(all: &[Made]) -> Vec<String> {
    let mut taken: BTreeSet<String> = Document::new(&NewDocument::default()).swatches.into_iter().map(|w| w.name).collect();
    let mut names = Vec::new();
    for (i, m) in all.iter().enumerate() {
        let like = &all[(i + m.of) % all.len()];
        let by_value = Some(designcraft_color::swatch::value_name(color(like))).filter(|n| i % 2 == 0 && is_color(like) && !taken.contains(n));
        let name = by_value.unwrap_or_else(|| name(i));
        taken.insert(name.clone());
        names.push(name);
    }
    names
}

/// Every tint and stop names a swatch of the document, and every group member is one.
fn nothing_dangles(d: &Document) -> bool {
    d.swatches.iter().flat_map(Swatch::references).chain(d.color_groups.iter().flat_map(|g| g.swatches.clone())).all(|n| d.swatch(&n).is_some())
}

fn swatches_and_sites() -> impl Strategy<Value = (Vec<Made>, [String; SITES], BTreeSet<String>)> {
    prop::collection::vec(made(), 2..8).prop_flat_map(|all| {
        let n = all.len();
        (Just(all), prop::array::uniform7((0..n).prop_map(name)), prop::collection::btree_set((0..n).prop_map(name), 1..=n))
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 200, ..ProptestConfig::default() })]

    /// The usage of a swatch is the number of places that name it, and the unused swatches are the
    /// listed ones that no place reaches, through tints and stops too.
    #[test]
    fn usage_counts_the_places_that_name_a_swatch((all, at, _) in swatches_and_sites()) {
        let u = using(&all, &at);
        let names: Vec<String> = (0..all.len()).map(name).collect();
        for usage in u.d.swatch_usages(&names) {
            let named = |sites: &[String]| sites.iter().filter(|n| **n == usage.name).count();
            prop_assert_eq!((usage.objects, usage.styles), (named(&at[..STYLE_SITE]), named(&at[STYLE_SITE..=STYLE_SITE])), "{}", usage.name);
        }

        let mut used: BTreeSet<String> = at[..=STYLE_SITE].iter().cloned().collect();
        used.extend(u.d.swatches.iter().filter(|w| w.hidden && matches!(w.value, SwatchValue::Tint { .. })).map(|w| w.name.clone()));
        for _ in 0..all.len() {
            let more: Vec<String> = used.iter().filter_map(|n| u.d.swatch(n)).flat_map(Swatch::references).collect();
            used.extend(more);
        }
        let unused: BTreeSet<String> = (0..all.len()).filter(|&i| !all[i].hidden).map(name).filter(|n| !used.contains(n)).collect();
        // The colours every new document starts with are unused too.
        let found: BTreeSet<String> = u.d.unused_swatches().into_iter().filter(|n| names.contains(n)).collect();
        prop_assert_eq!(&found, &unused);
        let mut d = u.d.clone();
        prop_assert!(d.delete_swatches(&unused.into_iter().collect::<Vec<_>>(), None).is_ok(), "unused swatches need no replacement");
    }

    /// Whatever goes, with an unnamed colour in its place everything looks as it did.
    #[test]
    fn deleting_as_unnamed_colours_changes_no_look((all, at, gone) in swatches_and_sites()) {
        let to = value_names(&all);
        let named = |n: &String| to[(0..all.len()).find(|&i| name(i) == *n).unwrap()].clone();
        let mut u = using(&all, &at);
        u.d = renamed(u.d, &|i| to[i].clone());
        let (at, gone) = (at.map(|n| named(&n)), gone.iter().map(named).collect::<BTreeSet<_>>());
        let tints = |d: &Document, names: &[String]| names.iter().map(|n| matches!(d.swatch(n).unwrap().value, SwatchValue::Tint { .. })).collect::<Vec<_>>();
        let before: Vec<_> = at.iter().take(STYLE_SITE + 1).map(|n| look(&u.d, n)).collect();
        let kept: Vec<String> = to.iter().filter(|n| !gone.contains(*n)).cloned().collect();
        let looked: Vec<_> = kept.iter().map(|n| look(&u.d, n)).collect();
        let were = tints(&u.d, &kept);
        u.d.delete_swatches(&gone.iter().cloned().collect::<Vec<_>>(), Some(&SwatchReplacement::Unnamed)).unwrap();

        let now = sites(&u);
        prop_assert!(gone.iter().filter_map(|n| u.d.swatch(n)).all(|w| w.hidden && !w.named), "only an unnamed colour may have the name of one that went");
        prop_assert!(now.iter().all(|n| u.d.swatch(n).is_some()), "{:?}", now);
        prop_assert_eq!(tints(&u.d, &kept), were, "a tint stays one");
        prop_assert_eq!(now.iter().take(STYLE_SITE + 1).map(|n| look(&u.d, n)).collect::<Vec<_>>(), before);
        prop_assert_eq!(kept.iter().map(|n| look(&u.d, n)).collect::<Vec<_>>(), looked);
        prop_assert!(nothing_dangles(&u.d));
    }

    /// With a swatch in its place, what named a deleted swatch names that one, and nothing else changes. A tint of a
    /// deleted swatch is one of the replacement, on gradient stops too; a stop on a deleted swatch keeps its colour.
    #[test]
    fn deleting_with_a_replacement_moves_only_the_deleted_names((all, at, gone) in swatches_and_sites()) {
        let mut u = using(&all, &at);
        let deleted = |i: usize| gone.contains(&name(i));
        let retinted = |i: usize| is_tint(&all, i) && made_from(&all, i).is_some_and(deleted);
        let black = u.d.resolve_color("[Black]", 0.5);
        let looks: Vec<_> = (0..all.len())
            .filter(|&i| !deleted(i))
            .map(|i| {
                let mut look = look(&u.d, &name(i));
                let stop_on_retinted = all[i].kind == 4 && made_from(&all, i).is_some_and(|of| !deleted(of) && retinted(of));
                if retinted(i) || stop_on_retinted {
                    look[0] = black;
                }
                (i, look)
            })
            .collect();
        u.d.delete_swatches(&gone.iter().cloned().collect::<Vec<_>>(), Some(&SwatchReplacement::Swatch("[Black]".into()))).unwrap();
        for (i, expected) in looks {
            prop_assert_eq!(look(&u.d, &name(i)), expected, "{}", name(i));
        }
        let expected = at.clone().map(|n| if gone.contains(&n) { "[Black]".to_string() } else { n });
        prop_assert_eq!(sites(&u), expected);
        prop_assert!(gone.iter().all(|n| u.d.swatch(n).is_none()));
        prop_assert!(nothing_dangles(&u.d));
    }

    /// Everything that named a merged swatch names the one that stays, which looks as it did; the
    /// swatches left keep their order.
    #[test]
    fn merging_moves_every_name_to_the_one_that_stays((all, at, picked) in swatches_and_sites()) {
        let mut u = using(&all, &at);
        let names: Vec<String> = picked.into_iter().rev().filter(|n| !matches!(u.d.swatch(n).unwrap().value, SwatchValue::Gradient { .. })).collect();
        prop_assume!(names.len() >= 2);
        let (into, order) = (names[0].clone(), u.d.swatch_display_order());
        let stays = look(&u.d, &into);
        u.d.merge_swatches(&names, None).unwrap();
        prop_assert_eq!(sites(&u), at.clone().map(|n| if names.contains(&n) { into.clone() } else { n }));
        prop_assert_eq!(look(&u.d, &into), stays);
        prop_assert_eq!(u.d.swatch_display_order(), order.into_iter().filter(|n| *n == into || !names.contains(n)).collect::<Vec<_>>());
        prop_assert!(nothing_dangles(&u.d));
    }

    /// Swatches brought into a document that has some of their names look as they did where they
    /// came from, and the document's own look as they did. Brought again they change nothing.
    /// A third of the names are another's with a number, as clashes make them.
    #[test]
    fn adopted_swatches_keep_their_look(theirs in prop::collection::vec(made(), 1..8), mine in prop::collection::vec(made(), 0..8)) {
        let name = |i: usize| if i % 3 == 2 { format!("S{} 2", i - 2) } else { name(i) };
        let (src, mut d) = (renamed(with_swatches(&theirs), &name), renamed(with_swatches(&mine), &name));
        let own: BTreeMap<String, _> = (0..mine.len()).map(|i| (name(i), look(&d, &name(i)))).collect();
        let before = d.swatches.len();
        let mut op = SwatchAdoption::default();
        let done = d.adopt_swatches(&src.swatches, (0..theirs.len()).map(name).collect(), &mut op);
        for i in 0..theirs.len() {
            let here = op.renamed.get(&name(i)).cloned().unwrap_or_else(|| name(i));
            prop_assert_eq!(look(&d, &here), look(&src, &name(i)), "{} came in as {}", name(i), here);
            prop_assert_eq!(d.swatch(&here).unwrap().color_type(&d.swatches), src.swatch(&name(i)).unwrap().color_type(&src.swatches));
        }
        prop_assert!(own.iter().all(|(n, was)| look(&d, n) == *was));
        prop_assert_eq!(d.swatches.len(), before + done.added.len());
        prop_assert_eq!(d.swatches.iter().map(|w| &w.name).collect::<BTreeSet<_>>().len(), d.swatches.len(), "names stay unique");

        let (once, mut again) = (d.clone(), SwatchAdoption::default());
        let done = d.adopt_swatches(&src.swatches, (0..theirs.len()).map(name).collect(), &mut again);
        prop_assert_eq!(&d, &once);
        prop_assert!(done.added.is_empty());
        prop_assert_eq!(again.renamed, op.renamed, "under the same names");
    }

    /// Swatches that replace the ones here look as they did where they came from, in the places those
    /// had. Only what is one of them or made from one changes its look, and tints keep a colour.
    #[test]
    fn replacing_swatches_keep_their_look_and_their_place(theirs in prop::collection::vec(made(), 1..8), mine in prop::collection::vec(made(), 0..8)) {
        let (src, mut d) = (with_swatches(&theirs), with_swatches(&mine));
        let was = d.clone();
        let mut op = SwatchAdoption::new(SwatchClash::Replace);
        let done = d.adopt_swatches(&src.swatches, (0..theirs.len()).map(name).collect(), &mut op);
        let used: BTreeSet<String> = was.swatches.iter().flat_map(Swatch::references).collect();
        for (i, n) in (0..theirs.len()).map(|i| (i, name(i))) {
            let here = op.renamed.get(&n).unwrap_or(&n);
            prop_assert_eq!(look(&d, here), look(&src, &n), "{} came in as {}", n, here);
            if mine.get(i).is_none_or(|m| !m.hidden) && !used.contains(&n) {
                prop_assert_eq!(here, &n, "nothing stands in the way of its own name");
            }
        }
        let names = |d: &Document| d.swatches.iter().map(|w| w.name.clone()).collect::<Vec<_>>();
        prop_assert_eq!(&names(&d)[..was.swatches.len()], &names(&was)[..]);
        prop_assert_eq!(d.swatches.len(), was.swatches.len() + done.added.len());
        for w in &was.swatches {
            let changes = done.replaced.contains(&w.name) || w.references().iter().any(|n| done.replaced.contains(n));
            prop_assert!(changes || look(&d, &w.name) == look(&was, &w.name), "{}", w.name);
            prop_assert!(!w.hidden || !done.replaced.contains(&w.name), "an unnamed colour is an object's own");
        }
        let based = d.swatches.iter().all(|w| !matches!(w.value, SwatchValue::Tint { .. }) || w.color_type(&d.swatches).is_some());
        prop_assert!(based, "every tint has its base");
    }

    /// Sorting is stable against a model that sorts by a word and a number, or by the colour's parts as whole
    /// numbers. Special swatches lead, hidden and unselected ones stay where they are.
    #[test]
    fn sorting_follows_the_model(
        all in prop::collection::vec((made(), 0usize..4, prop::option::of(0u32..13)), 1..12),
        only in prop::option::of(prop::collection::btree_set(0usize..12, 1..8)),
        by_name in any::<bool>(),
    ) {
        const WORDS: [&str; 4] = ["Red", "red", "Zinc", "blue"];
        let mut names: Vec<String> = Vec::new();
        for (_, word, number) in &all {
            let n = number.map_or(WORDS[*word].to_string(), |n| format!("{} {n}", WORDS[*word]));
            if !names.contains(&n) {
                names.push(n);
            }
        }
        let specs: Vec<Made> = all.iter().take(names.len()).map(|(m, ..)| Made { kind: m.kind % 3, ..m.clone() }).collect();
        let mut d = Document::new(&NewDocument::default());
        d.swatches.truncate(4);
        for (i, n) in names.iter().enumerate() {
            d.swatches.push(Swatch { name: n.clone(), ..swatch(&specs, i) });
        }
        let members = |g| (0..names.len()).filter(|&i| specs[i].group == g).map(|i| names[i].clone()).collect::<Vec<_>>();
        d.color_groups = vec![ColorGroup { name: "G".into(), swatches: members(Some(0)) }, ColorGroup { name: "H".into(), swatches: members(Some(1)) }];
        let selected: Option<Vec<String>> = only.map(|o| o.into_iter().filter_map(|i| names.get(i).cloned()).collect());

        let name_key = |n: &String| {
            let (word, number) = n.split_once(' ').map_or((n.as_str(), -1), |(w, k)| (w, k.parse::<i64>().unwrap()));
            (word.to_lowercase(), number, n.clone())
        };
        let key = |n: &String| {
            let m = &specs[names.iter().position(|x| x == n).unwrap()];
            let used = [4, 3, 1][usize::from(m.kind)];
            let parts: Vec<u8> = if by_name { vec![] } else { std::iter::once(m.kind).chain(m.parts[..used].iter().copied()).collect() };
            (parts, name_key(n))
        };
        let sorted = |list: Vec<String>| {
            let takes_part = |n: &String| !specs[names.iter().position(|x| x == n).unwrap()].hidden && selected.as_ref().is_none_or(|s| s.contains(n));
            let mut moving: Vec<String> = list.iter().filter(|n| takes_part(n)).cloned().collect();
            moving.sort_by_key(key);
            let mut moving = moving.into_iter();
            list.into_iter().map(|n| if takes_part(&n) { moving.next().unwrap() } else { n }).collect::<Vec<_>>()
        };
        let expected = [sorted(members(None)), sorted(members(Some(0))), sorted(members(Some(1)))];

        let by = if by_name { SwatchOrder::Name } else { SwatchOrder::Value };
        let specials: Vec<String> = d.swatches[..4].iter().map(|w| w.name.clone()).collect();
        let moved = d.swatch_list().sort(by, selected.as_deref());
        let top: Vec<String> = d.swatches[4..].iter().map(|w| w.name.clone()).filter(|n| members(None).contains(n)).collect();
        prop_assert_eq!([top, d.color_groups[0].swatches.clone(), d.color_groups[1].swatches.clone()], expected);
        prop_assert_eq!(d.swatches[..4].iter().map(|w| w.name.clone()).collect::<Vec<_>>(), specials);
        let again = d.swatch_list().sort(by, selected.as_deref());
        prop_assert_eq!(again, 0, "sorted once, {} moved", moved);
    }
}

/// The swatch list as a plain model: the names in no group, unnamed colours among them, and each group with its own.
#[derive(Clone, Debug, PartialEq)]
struct Panel {
    top: Vec<String>,
    groups: Vec<(String, Vec<String>)>,
    unnamed: BTreeSet<String>,
}

impl Panel {
    fn of(d: &Document) -> Panel {
        let grouped: Vec<&String> = d.color_groups.iter().flat_map(|g| &g.swatches).collect();
        let ordinary = || d.swatches.iter().filter(|w| !w.locked);
        Panel {
            top: ordinary().map(|w| w.name.clone()).filter(|n| !grouped.contains(&n)).collect(),
            groups: d.color_groups.iter().map(|g| (g.name.clone(), g.swatches.clone())).collect(),
            unnamed: ordinary().filter(|w| w.hidden).map(|w| w.name.clone()).collect(),
        }
    }

    /// What joins a group is listed.
    fn list(&mut self, names: &[String]) {
        self.unnamed.retain(|n| !names.contains(n));
    }

    fn names(&self) -> Vec<String> {
        self.top.iter().chain(self.groups.iter().flat_map(|(_, members)| members)).cloned().collect()
    }

    fn has_group(&self, name: &str) -> bool {
        self.groups.iter().any(|(n, _)| n == name)
    }

    fn take_out(&mut self, names: &[String]) {
        for list in std::iter::once(&mut self.top).chain(self.groups.iter_mut().map(|(_, members)| members)) {
            list.retain(|n| !names.contains(n));
        }
    }

    fn members(&mut self, group: Option<usize>) -> &mut Vec<String> {
        match group {
            Some(g) => &mut self.groups[g].1,
            None => &mut self.top,
        }
    }
}

/// "<base>", or with a number from 2 the first that isn't taken.
fn numbered(base: &str, taken: impl Fn(&String) -> bool) -> String {
    let mut name = base.to_string();
    let mut n = 1;
    while taken(&name) {
        n += 1;
        name = format!("{base} {n}");
    }
    name
}

/// One change to the groups. Numbers pick a swatch or group of those there are.
#[derive(Clone, Debug)]
enum Step {
    New { name: Option<usize>, members: Vec<usize> },
    Move { names: Vec<usize>, group: Option<usize>, before: Option<usize> },
    Ungroup(usize),
    Duplicate(usize),
    Delete(Vec<usize>),
    Rename { group: usize, to: usize },
    Adopt { name: usize, members: Vec<usize> },
}

fn step() -> impl Strategy<Value = Step> {
    let some = || prop::collection::vec(0usize..32, 0..5);
    prop_oneof![
        (prop::option::of(0usize..4), some()).prop_map(|(name, members)| Step::New { name, members }),
        (some(), prop::option::of(0usize..8), prop::option::of(0usize..8)).prop_map(|(names, group, before)| Step::Move { names, group, before }),
        (0usize..8).prop_map(Step::Ungroup),
        (0usize..8).prop_map(Step::Duplicate),
        prop::collection::vec(0usize..8, 1..3).prop_map(Step::Delete),
        (0usize..8, 0usize..4).prop_map(|(group, to)| Step::Rename { group, to }),
        (0usize..4, some()).prop_map(|(name, members)| Step::Adopt { name, members }),
    ]
}

/// The names steps give groups: "G0" and "G1" are there from the start.
fn group_name(i: usize) -> String {
    format!("G{i}")
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 300, ..ProptestConfig::default() })]

    /// Making, filling, copying, renaming, dissolving and deleting groups, one after another, leave
    /// the panel as the model has it, unnamed colours too: they are listed once in a group. No step
    /// changes how a swatch that stays looks, and a copied group is made of its own swatches.
    #[test]
    fn color_groups_follow_the_model(
        all in prop::collection::vec(made(), 1..9),
        steps in prop::collection::vec(step(), 1..10),
    ) {
        let all: Vec<Made> = all.into_iter().map(|m| Made { hidden: m.hidden && m.group.is_none(), ..m }).collect();
        let mut d = with_swatches(&all);
        let mut model = Panel::of(&d);
        for step in steps {
            let (was, before) = (d.clone(), model.clone());
            let names = before.names();
            let pick = |i: &usize| names.get(i % names.len().max(1)).cloned();
            let picked = |list: &[usize]| {
                let mut out: Vec<String> = Vec::new();
                for n in list.iter().filter_map(pick) {
                    if !out.contains(&n) {
                        out.push(n);
                    }
                }
                out
            };
            let group = |i: usize| (!before.groups.is_empty()).then(|| i % before.groups.len());
            let refused = match &step {
                Step::New { name, members } => {
                    let members = picked(members);
                    let name = name.map(group_name);
                    let made = d.swatch_list().new_group(name.as_deref(), &members);
                    let clash = name.as_ref().is_some_and(|n| before.has_group(n));
                    if !clash {
                        let name = name.unwrap_or_else(|| (1..).map(|i| format!("Color Group {i}")).find(|n| !before.has_group(n)).unwrap());
                        prop_assert_eq!(&made, &Ok((name.clone(), members.len())));
                        model.take_out(&members);
                        model.list(&members);
                        model.groups.push((name, names.iter().filter(|n| members.contains(n)).cloned().collect()));
                    }
                    prop_assert_eq!(made.is_err(), clash);
                    clash
                }
                Step::Move { names, group: to, before: at } => {
                    let (moving, to) = (picked(names), to.and_then(group));
                    let mut place = model.members(to).clone();
                    place.retain(|n| to.is_some() || !before.unnamed.contains(n));
                    let at = at.filter(|_| !place.is_empty()).map(|i| i % place.len());
                    let target = to.map(|g| before.groups[g].0.clone());
                    let moved = d.swatch_list().move_to(&moving, target.as_deref(), at.map(|i| place[i].as_str()));
                    if !moving.is_empty() {
                        // Ahead of the first swatch from there on that stays.
                        let anchor = at.and_then(|i| place[i..].iter().find(|n| !moving.contains(n)));
                        model.take_out(&moving);
                        if to.is_some() {
                            model.list(&moving);
                        }
                        let list = model.members(to);
                        let i = anchor.and_then(|a| list.iter().position(|n| n == a)).unwrap_or(list.len());
                        list.splice(i..i, moving.iter().cloned());
                        if model != before {
                            prop_assert_eq!(moved.clone(), Ok(moving.len()));
                        }
                    }
                    prop_assert_eq!(moved.is_err(), moving.is_empty());
                    moving.is_empty()
                }
                Step::Ungroup(g) => {
                    let Some(g) = group(*g) else { continue };
                    let (name, members) = model.groups.remove(g);
                    prop_assert_eq!(d.swatch_list().ungroup(&name), Ok(members.len()));
                    model.top.extend(members);
                    false
                }
                Step::Duplicate(g) => {
                    let Some(g) = group(*g) else { continue };
                    let (name, members) = before.groups[g].clone();
                    let copy = d.swatch_list().duplicate_group(&name).unwrap();
                    let mut taken = names.clone();
                    let mut copies = Vec::new();
                    for m in &members {
                        let made = numbered(&format!("{m} copy"), |n| taken.contains(n));
                        prop_assert_eq!(look(&d, &made), look(&was, m), "{} copied from {}", made, m);
                        taken.push(made.clone());
                        copies.push(made);
                    }
                    let own = |n: &String| members.contains(n);
                    prop_assert!(!copies.iter().filter_map(|n| d.swatch(n)).flat_map(Swatch::references).any(|n| own(&n)), "made from the copies");
                    let name = numbered(&format!("{name} copy"), |n| before.has_group(n));
                    prop_assert_eq!(&copy.name, &name);
                    model.groups.insert(g + 1, (name, copies));
                    false
                }
                Step::Delete(list) => {
                    let mut at: Vec<usize> = list.iter().filter_map(|g| group(*g)).collect();
                    at.sort_unstable();
                    at.dedup();
                    let gone: Vec<String> = at.iter().map(|&g| before.groups[g].0.clone()).collect();
                    let done = d.delete_color_groups(&gone, Some(&SwatchReplacement::Unnamed)).unwrap();
                    let members: Vec<String> = at.iter().flat_map(|&g| before.groups[g].1.clone()).collect();
                    prop_assert_eq!((done.groups, done.swatches.deleted.len()), (at.len(), members.len()));
                    // An unnamed colour in its place may have the name of the one it stands for.
                    prop_assert!(members.iter().all(|n| d.swatch(n).is_none_or(|w| w.hidden)));
                    model.groups.retain(|(n, _)| !gone.contains(n));
                    // The unnamed colours that took the place of swatches in use.
                    let new: Vec<String> = Panel::of(&d).top.into_iter().filter(|n| !model.top.contains(n)).collect();
                    model.unnamed.extend(new.iter().cloned());
                    model.top.extend(new);
                    false
                }
                Step::Rename { group: g, to } => {
                    let Some(g) = group(*g) else { continue };
                    let (from, to) = (before.groups[g].0.clone(), group_name(*to));
                    let clash = from != to && before.has_group(&to);
                    let renamed = d.swatch_list().rename_group(&from, &format!(" {to} "));
                    prop_assert_eq!(renamed.is_err(), clash);
                    if !clash {
                        model.groups[g].0 = to;
                    }
                    clash
                }
                Step::Adopt { name, members } => {
                    let members = picked(members);
                    let name = group_name(*name);
                    let here = d.adopt_color_group(&name, &members);
                    let joining: Vec<String> = members.into_iter().filter(|n| before.top.contains(n)).collect();
                    prop_assert!(!before.has_group(&here), "never into a group of that name");
                    model.take_out(&joining);
                    model.list(&joining);
                    model.groups.push((numbered(&name, |n| before.has_group(n)), joining));
                    false
                }
            };
            prop_assert_eq!(&Panel::of(&d), &model, "{:?} on {:?}", step, before);
            if refused {
                prop_assert_eq!(&d, &was, "a refusal changes nothing");
            }
            let stay: Vec<String> = model.names().into_iter().filter(|n| names.contains(n)).collect();
            prop_assert!(stay.iter().all(|n| look(&d, n) == look(&was, n)), "{:?} keeps every look", step);
            prop_assert!(nothing_dangles(&d));
        }
    }
}

/// A name near the longest a group can have still gives a copy a name of its own, no longer than
/// that.
#[test]
fn copies_of_a_group_with_a_long_name_stay_within_the_limit() {
    let mut d = Document::new(&NewDocument::default());
    let (name, _) = d.swatch_list().new_group(Some(&"é".repeat(400)), &[]).unwrap();
    let copies: Vec<String> = (0..2).map(|_| d.swatch_list().duplicate_group(&name).unwrap().name).collect();
    assert_eq!(BTreeSet::from([&name, &copies[0], &copies[1]]).len(), 3);
    assert!(d.color_groups.iter().all(|g| g.name.chars().count() <= MAX_GROUP_NAME));
}

/// A tint merged with the swatch it is based on would be a tint of itself: it keeps its look as a
/// colour of its own, and the base's other tints become tints of it.
#[test]
fn a_tint_that_outlives_its_base_keeps_its_look() {
    let mut d = Document::new(&NewDocument::default());
    d.swatches.push(Swatch::color("Base", Color::cmyk(1.0, 0.5, 0.0, 0.0)));
    for name in ["Half", "Other half"] {
        let value = SwatchValue::Tint { base: "Base".into(), tint: 0.5 };
        d.swatches.push(Swatch { value, ..Swatch::color(name, Color::BLACK) });
    }
    let half = d.resolve_color("Half", 1.0);
    d.merge_swatches(&["Half".into(), "Base".into()], None).unwrap();
    assert_eq!(d.resolve_color("Half", 1.0), half);
    assert_eq!(d.resolve_color("Other half", 1.0), d.resolve_color("Half", 0.5));
}

/// A tint takes the replacement of its deleted base, and a gradient stop on the tint shows its new colour.
#[test]
fn a_stop_on_a_tint_follows_the_tints_new_base() {
    let mut d = Document::new(&NewDocument::default());
    d.swatches.push(Swatch::color("Red", Color::cmyk(0.0, 1.0, 1.0, 0.0)));
    d.swatches.push(Swatch::color("Blue", Color::cmyk(1.0, 0.5, 0.0, 0.0)));
    let tint = SwatchValue::Tint { base: "Red".into(), tint: 0.5 };
    d.swatches.push(Swatch { value: tint, ..Swatch::color("Half", Color::BLACK) });
    let stops = vec![GradientStop { swatch: Some("Half".into()), ..GradientStop::new(0.0, Color::BLACK) }, GradientStop::new(1.0, Color::WHITE)];
    let gradient = Gradient { kind: GradientKind::Linear, stops };
    d.swatches.push(Swatch { value: SwatchValue::Gradient { gradient }, ..Swatch::color("Sky", Color::BLACK) });
    d.refresh_gradient_stops();
    d.delete_swatches(&["Red".into()], Some(&SwatchReplacement::Swatch("Blue".into()))).unwrap();
    let half = d.resolve_color("Half", 1.0);
    assert_eq!(half, Some(Color::cmyk(0.5, 0.25, 0.0, 0.0)));
    assert_eq!(look(&d, "Sky")[0], half);
}

/// A tint stays a tint when its base, named by its colour values, is deleted as an unnamed colour.
#[test]
fn a_tint_of_a_swatch_named_by_its_values_stays_a_tint() {
    let mut d = Document::new(&NewDocument::default());
    let base = d.swatches.iter().find(|w| !w.locked).unwrap().name.clone();
    let tint = SwatchValue::Tint { base: base.clone(), tint: 0.5 };
    d.swatches.push(Swatch { value: tint, ..Swatch::color("Half", Color::BLACK) });
    let before = d.resolve_color("Half", 1.0);
    d.delete_swatches(&[base], Some(&SwatchReplacement::Unnamed)).unwrap();
    assert_eq!(d.resolve_color("Half", 1.0), before);
    let SwatchValue::Tint { base, .. } = &d.swatch("Half").unwrap().value else { panic!("no longer a tint") };
    assert!(d.swatch(base).unwrap().hidden);
}
