//! Word numbering that shows the numbers the page shows.
//!
//! The page and Word count lists by different rules, so nothing is assumed about what Word will show: every item's label
//! is worked out with the counters of craft-wordmodel, over the numbering as it will be in the file, before the item is
//! given to a list. An item no list can number that way keeps its label as text.

use std::collections::HashMap;
use std::sync::Arc;

use craft_wordmodel::numbering::{AbstractNum, Counters, Level, LevelSuffix, Num, Numbering};
use craft_wordmodel::para::{LINE_BREAK, OBJ, Paragraph, Run};
use craft_wordmodel::props::NumRef;
use craft_wordmodel::section::NumFormat;
use craft_wordmodel::{Block, Blocks};
use designcraft_doc::generated::within;
use designcraft_doc::story::{FORCED_LINE_BREAK, RIGHT_INDENT_TAB};
use designcraft_doc::{ListCounter, NumberStyle, ParaProps, expand_list_text};

/// Levels a list has, here and in Word.
const LEVELS: usize = 9;

/// How many items ahead a new definition looks for the levels it will need.
const LOOKAHEAD: usize = 200;

/// Instances a definition gets before a new one is made: what an item costs grows with them.
const INSTANCES: usize = 64;

/// Characters of level text Word reads.
const LEVEL_TEXT: usize = 64;

/// Between a literal `%` and a digit, which Word would read as a level's number.
const JOINER: char = '\u{2060}';

/// Which count a list paragraph belongs to: an unnamed list counts within its story, cell or note, a named one also
/// through the cells of its story. `scope` tells the texts apart.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct ListKey {
    bullets: bool,
    name: String,
    scope: usize,
}

/// A list paragraph as the page shows it.
pub(super) struct Item {
    key: ListKey,
    level: usize,
    def: Level,
    /// The label without what separates it from the text, when it can be a level's.
    label: Option<String>,
    /// The label as it stands in the text.
    full: String,
    /// The numbers the levels of the list are at, 0 for one that hasn't counted. `None` for a bullet.
    numbers: Option<[u32; LEVELS]>,
}

impl Item {
    /// `scope`: the text the list counts in. `counter`: the count at the paragraph, for a numbered one. A label no level
    /// can hold is taken from the `left` bytes of generated text.
    pub(super) fn new(scope: usize, pp: &ParaProps, counter: Option<&ListCounter>, left: &mut usize) -> Item {
        let level = (pp.list_level.clamp(1, LEVELS as u32) - 1) as usize;
        let template = if counter.is_some() { pp.number_expression.as_str() } else { pp.list_separator.as_str() };
        let (template, suffix) = suffix_of(template);
        let (text, label, full) = match counter {
            Some(counter) => {
                let bare = ParaProps { number_expression: template.to_owned(), ..pp.clone() };
                (level_text(template, level), bare.number_label_in(counter), pp.number_label_in(counter))
            }
            None => {
                let bullet = format!("{}{}", pp.bullet_char.replace(['\n', '\r'], ""), expand_list_text(template, ""));
                (bullet.clone(), bullet, pp.bullet_label())
            }
        };
        // Word's label is one short line of plain characters.
        let plain = |c: char| label_char(c) == Some(c) && c != '\t';
        let fits = label.chars().all(plain) && text.chars().count() <= LEVEL_TEXT;
        let (text, label, full) = if fits { (text, Some(label), full) } else { (String::new(), None, within(full, left)) };
        let start_indent = if super::right_to_left(pp) { pp.right_indent } else { pp.left_indent };
        let def = Level {
            format: if counter.is_some() { number_format(pp.number_style) } else { NumFormat::Bullet },
            text,
            suffix,
            indent: start_indent as f32,
            hanging: -pp.first_line_indent as f32,
            restart: pp.restart_numbers,
            restart_after: u8::try_from(pp.restart_after_level).ok().filter(|m| *m > 0),
            ..Default::default()
        };
        let numbers = counter.map(|c| std::array::from_fn(|k| c.number(k as u32 + 1)));
        // Bullets don't count: all are one list.
        let (name, scope) = if counter.is_some() { (pp.list_name.clone(), scope) } else { Default::default() };
        let key = ListKey { bullets: counter.is_none(), name, scope };
        Item { key, level, def, label, full, numbers }
    }
}

/// What a list paragraph gets in the file.
enum Placed {
    List(NumRef),
    /// Its label as text.
    Text(String),
}

/// The separator a label template ends in, and the template before it.
fn suffix_of(template: &str) -> (&str, LevelSuffix) {
    // After an odd number of carets the character belongs to the last of them.
    let whole = |rest: &&str| rest.chars().rev().take_while(|c| *c == '^').count() % 2 == 0;
    let ends = |end: &str| template.strip_suffix(end).filter(whole);
    if let Some(rest) = ends("^t").or(ends("\t")) {
        (rest, LevelSuffix::Tab)
    } else if let Some(rest) = ends(" ") {
        (rest, LevelSuffix::Space)
    } else {
        (template, LevelSuffix::Nothing)
    }
}

/// A number expression as Word's level text: `^#` and `^1` to `^9` become `%1` to `%9`.
fn level_text(expression: &str, level: usize) -> String {
    let mut out = String::new();
    let mut literal_percent = false;
    let mut chars = expression.chars();
    while let Some(c) = chars.next() {
        let piece = match (c, if c == '^' { chars.next() } else { None }) {
            ('^', Some('#')) => format!("%{}", level + 1),
            ('^', Some(d @ '1'..='9')) => format!("%{d}"),
            ('^', Some(code)) => expand_list_text(&format!("^{code}"), ""),
            (c, _) => expand_list_text(&c.to_string(), ""),
        };
        if literal_percent && piece.starts_with(|c: char| c.is_ascii_digit()) {
            out.push(JOINER);
        }
        literal_percent = piece == "%";
        out.push_str(&piece);
    }
    out
}

fn number_format(style: NumberStyle) -> NumFormat {
    match style {
        NumberStyle::UpperRoman => NumFormat::UpperRoman,
        NumberStyle::LowerRoman => NumFormat::LowerRoman,
        NumberStyle::UpperLetters => NumFormat::UpperLetter,
        NumberStyle::LowerLetters => NumFormat::LowerLetter,
        NumberStyle::ArabicLeadingZero => NumFormat::DecimalZero,
        NumberStyle::Symbols => NumFormat::Chicago,
        NumberStyle::Kanji => NumFormat::IdeographDigital,
        // Word has none with three or four digits: those labels don't match, and are written as text.
        NumberStyle::Arabic | NumberStyle::ArabicThreeDigits | NumberStyle::ArabicFourDigits => NumFormat::Decimal,
    }
}

/// Gives every one of `items` its place, writing the lists it needs into `numbering`. `items` are in document order, the
/// order Word counts in.
fn place(items: &[Item], numbering: &mut Numbering) -> Vec<Placed> {
    let mut lists: HashMap<&ListKey, Vec<usize>> = HashMap::new();
    let mut order: Vec<&ListKey> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let list = lists.entry(&item.key).or_insert_with(|| {
            order.push(&item.key);
            Vec::new()
        });
        list.push(i);
    }
    let mut placed: Vec<Option<Placed>> = items.iter().map(|_| None).collect();
    for key in order {
        let of_list: Vec<(usize, &Item)> = lists.get(key).into_iter().flatten().filter_map(|i| Some((*i, items.get(*i)?))).collect();
        let mut list = List::after(numbering);
        for (at, (i, item)) in of_list.iter().enumerate() {
            let num = if item.label.is_some() { list.number(item, &of_list[at..]) } else { None };
            let place = match num {
                Some(num) => Placed::List(NumRef { num, level: item.level as u8 }),
                None => Placed::Text(item.full.clone()),
            };
            if let Some(slot) = placed.get_mut(*i) {
                *slot = Some(place);
            }
        }
        list.close();
    }
    placed.into_iter().zip(items).map(|(p, item)| p.unwrap_or_else(|| Placed::Text(item.full.clone()))).collect()
}

/// One list as Word will count it: its own definitions and instances, which no other list uses.
struct List<'a> {
    out: &'a mut Numbering,
    /// The definition in use with its instances, not in `out` yet. Word counts each definition on its own.
    open: Numbering,
    counters: Counters,
    /// The instance of the last item.
    current: Option<u32>,
    /// How each level was written last.
    known: [Option<Level>; LEVELS],
    next_abstract: u32,
    next_num: u32,
}

impl<'a> List<'a> {
    /// A list whose ids follow those in `out`.
    fn after(out: &'a mut Numbering) -> List<'a> {
        List {
            open: Numbering::default(),
            counters: Counters::default(),
            current: None,
            known: Default::default(),
            next_abstract: out.abstracts.iter().map(|a| a.id).max().unwrap_or(0) + 1,
            next_num: out.nums.iter().map(|n| n.id).max().unwrap_or(0) + 1,
            out,
        }
    }

    fn close(&mut self) {
        self.out.abstracts.append(&mut self.open.abstracts);
        self.out.nums.append(&mut self.open.nums);
    }

    /// The instance that shows `item`'s label, if there can be one. `rest`: the items of this list from this one on.
    fn number(&mut self, item: &Item, rest: &[(usize, &Item)]) -> Option<u32> {
        let same = self.current.filter(|num| self.open.level(*num, item.level as u8) == Some(&item.def));
        let num = match same {
            Some(num) if shows(&mut self.counters, &self.open, num, item) => Some(num),
            // The page starts this level again.
            Some(_) => self.new_instance(item),
            None => None,
        };
        // Levels that come later are taken along, unless that spoils this label.
        let num = num.or_else(|| self.new_definition(item, rest)).or_else(|| self.new_definition(item, &rest[..1]));
        self.known[item.level] = Some(item.def.clone());
        self.current = num.or(self.current);
        num
    }

    /// Another instance of the open definition, which starts `item`'s level at its number.
    fn new_instance(&mut self, item: &Item) -> Option<u32> {
        let abstract_id = self.open.abstracts.first()?.id;
        let number = *item.numbers?.get(item.level)?;
        if self.open.nums.len() >= INSTANCES {
            return None;
        }
        let id = self.next_num;
        self.open.nums.push(Num { id, abstract_id, start_overrides: vec![(item.level as u8, number)], ..Default::default() });
        if !shows(&mut self.counters, &self.open, id, item) {
            self.open.nums.pop();
            return None;
        }
        self.next_num += 1;
        Some(id)
    }

    /// A new definition that starts where the page's numbers are, on `item`'s level and those above it.
    fn new_definition(&mut self, item: &Item, rest: &[(usize, &Item)]) -> Option<u32> {
        let mut levels: Vec<Level> = (0..LEVELS)
            .map(|k| {
                // A level no item has used shows nothing; one that has a number got it in a story before.
                let counted = item.numbers.is_some_and(|n| n.get(k).is_some_and(|n| *n > 0));
                let format = if counted { NumFormat::Decimal } else { NumFormat::None };
                self.known.get(k).cloned().flatten().unwrap_or(Level { format, text: String::new(), ..Default::default() })
            })
            .collect();
        // How the levels above are written now, and the others when they come: a definition can't be changed once items
        // are counted by it.
        let mut settled: [bool; LEVELS] = std::array::from_fn(|k| k < item.level && self.known.get(k).is_some_and(Option::is_some));
        for (_, next) in rest.iter().take(LOOKAHEAD) {
            if let (Some(level), Some(done)) = (levels.get_mut(next.level), settled.get_mut(next.level))
                && !*done
            {
                *level = next.def.clone();
                *done = true;
            }
        }
        let numbers = item.numbers.into_iter().flatten().take(item.level + 1).enumerate();
        let start_overrides = numbers.filter(|(_, n)| *n > 0).map(|(k, n)| (k as u8, n)).collect();
        let (abstract_id, id) = (self.next_abstract, self.next_num);
        let open = Numbering {
            abstracts: vec![AbstractNum { id: abstract_id, levels, ..Default::default() }],
            nums: vec![Num { id, abstract_id, start_overrides, ..Default::default() }],
        };
        let mut counters = Counters::default();
        if !shows(&mut counters, &open, id, item) {
            return None;
        }
        self.close();
        (self.open, self.counters) = (open, counters);
        self.next_abstract += 1;
        self.next_num += 1;
        Some(id)
    }
}

/// Whether the next item of instance `num` gets `item`'s label; counts it if so.
fn shows(counters: &mut Counters, numbering: &Numbering, num: u32, item: &Item) -> bool {
    let mut after = counters.clone();
    let label = after.next_label(numbering, num, item.level as u8);
    let same = label.zip(item.label.as_ref()).is_some_and(|((word, _), page)| word.replace(JOINER, "") == page.replace(JOINER, ""));
    if same {
        *counters = after;
    }
    same
}

/// Numbers the paragraphs of `parts`, whose list paragraphs hold the place of their item in `items`, counted from 1, as
/// their list. Returns how many labels are written as text.
pub(super) fn number<'a>(items: &[Item], numbering: &mut Numbering, parts: impl Iterator<Item = &'a mut Blocks>) -> usize {
    let placed = place(items, numbering);
    for blocks in parts {
        number_blocks(blocks, &placed);
    }
    placed.iter().filter(|p| matches!(p, Placed::Text(_))).count()
}

fn number_blocks(blocks: &mut Blocks, placed: &[Placed]) {
    for block in blocks {
        match Arc::make_mut(block) {
            Block::Para(p) => {
                let Some(item) = p.props.numbering.take() else { continue };
                match (item.num as usize).checked_sub(1).and_then(|i| placed.get(i)) {
                    Some(Placed::List(num)) => p.props.numbering = Some(*num),
                    Some(Placed::Text(label)) => label_as_text(p, label),
                    None => {}
                }
            }
            Block::Table(t) => t.rows.iter_mut().flat_map(|r| &mut r.cells).for_each(|c| number_blocks(&mut c.blocks, placed)),
        }
    }
}

/// What stands in the file for character `c` of a label.
fn label_char(c: char) -> Option<char> {
    match c {
        FORCED_LINE_BREAK => Some(LINE_BREAK),
        RIGHT_INDENT_TAB | '\t' => Some('\t'),
        c if designcraft_doc::is_story_marker(c) || c.is_control() || matches!(c, OBJ | '\u{FFFE}' | '\u{FFFF}') => None,
        c => Some(c),
    }
}

fn label_as_text(p: &mut Paragraph, label: &str) {
    let label: String = label.chars().filter_map(label_char).collect();
    if label.is_empty() {
        return;
    }
    p.text.insert_str(0, &label);
    p.runs.insert(0, Run { len: label.len(), props: p.mark.clone() });
    p.touch();
}

#[cfg(test)]
mod tests;
