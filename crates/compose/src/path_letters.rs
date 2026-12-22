//! The letters of a line of type on a path: which part of the line each takes up, and how far each
//! closes up where the path bends sharply (Type on a Path Options › Spacing).

use std::f64::consts::{FRAC_PI_4, PI, TAU};

use designcraft_doc::Align;

use crate::{Line, PlacedGlyph};

/// Letters of a line overlap by less than this unless one is set over the other.
const TOUCH: f64 = 0.01;
/// Two neighbours closer in direction than this (1 degree) stand on a straight stretch.
const STRAIGHT: f64 = PI / 180.0;

/// The part of the line one letter takes up, with everything that is set over or under it.
pub(crate) struct Letter {
    pub x0: f64,
    pub x1: f64,
    /// The middle of the glyph, which rests on the path.
    pub centre: f64,
    /// How far it is moved back along the path; negative is forward.
    pub shift: f64,
    /// Whether there is anything to see of it: not a space.
    pub shown: bool,
    rtl: bool,
}

/// The letters of a line, spaces included, from left to right.
#[derive(Default)]
pub(crate) struct Letters {
    list: Vec<Letter>,
    /// The story byte each letter starts at with its place in `list`, in order.
    bytes: Vec<(usize, usize)>,
}

fn left(g: &PlacedGlyph) -> f64 {
    g.x - g.dx
}

impl Letters {
    pub fn of(line: &Line) -> Self {
        let (mut text, mut added): (Vec<&PlacedGlyph>, Vec<&PlacedGlyph>) =
            line.glyphs.iter().filter(|g| g.adv > 0.0).partition(|g| g.len > 0 || g.list_label);
        text.sort_by(|a, b| left(a).total_cmp(&left(b)));
        added.sort_by(|a, b| left(a).total_cmp(&left(b)));
        let mut letters = Letters::default();
        for g in text {
            letters.add(g);
            if g.len > 0 && !g.list_label {
                letters.bytes.push((g.byte, letters.list.len() - 1));
            }
        }
        letters.bytes.sort_unstable();
        // A reading or a leader belongs to the letter it is set with; a hyphen follows the last one.
        for g in added {
            if letters.list.last().is_none_or(|last| left(g) >= last.x1 - TOUCH) {
                letters.add(g);
            }
        }
        letters
    }

    fn add(&mut self, g: &PlacedGlyph) {
        let (x0, x1) = (left(g), left(g) + g.adv);
        let shown = g.visible && !g.rendered_char.is_whitespace();
        match self.list.last_mut() {
            Some(last) if x0 < last.x1 - TOUCH => {
                last.x1 = last.x1.max(x1);
                last.shown |= shown;
            }
            _ => self.list.push(Letter { x0, x1, centre: g.x + g.adv / 2.0, shift: 0.0, shown, rtl: g.rtl }),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Letter> {
        self.list.iter()
    }

    /// Where `x` is in `list`: the letter over it, or the nearest one. Between two letters it is the
    /// right one.
    fn index_at(&self, x: f64) -> usize {
        self.list.partition_point(|l| l.x0 <= x + TOUCH).saturating_sub(1)
    }

    /// The letter glyph `g` of the line stands with: a mark without a width of its own goes with the
    /// letter before it in the text.
    pub fn of_glyph(&self, g: &PlacedGlyph) -> Option<&Letter> {
        let before = self.bytes.partition_point(|(byte, _)| *byte <= g.byte).checked_sub(1).and_then(|k| self.bytes.get(k));
        let index = match before {
            Some((_, index)) if g.adv <= 0.0 => *index,
            _ => self.index_at(left(g) + g.adv / 2.0),
        };
        self.list.get(index)
    }

    /// The letter a caret at `x` belongs to: the caret stands before its letter, which is on its
    /// right, or on its left in right-to-left text.
    pub fn at_caret(&self, x: f64) -> Option<&Letter> {
        let index = self.index_at(x);
        let ends_here = |l: &&Letter| l.rtl && (l.x1 - x).abs() <= TOUCH;
        index.checked_sub(1).and_then(|before| self.list.get(before)).filter(ends_here).or_else(|| self.list.get(index))
    }

    /// How far the line is moved back at `x`: as far as the letter whose middle is there, and evenly
    /// between two of them.
    pub fn shift_at(&self, x: f64) -> f64 {
        let after = self.list.partition_point(|l| l.centre <= x);
        let next = self.list.get(after);
        match (after.checked_sub(1).and_then(|k| self.list.get(k)), next) {
            (Some(a), Some(b)) if b.centre > a.centre => {
                let t = ((x - a.centre) / (b.centre - a.centre)).clamp(0.0, 1.0);
                a.shift + (b.shift - a.shift) * t
            }
            (Some(l), _) | (None, Some(l)) => l.shift,
            (None, None) => 0.0,
        }
    }

    /// Closes the letters up by up to `spacing` where the path turns between two neighbours.
    /// `angle` is the direction of the path at a place on the line. The end of the line that `align`
    /// holds stays where it is, and so does the middle of a centred line.
    pub fn close_up(&mut self, spacing: f64, align: Align, angle: impl Fn(f64) -> f64) {
        let Some(last) = self.list.len().checked_sub(1) else { return };
        let middle = self.list.first().zip(self.list.last()).map_or(0.0, |(a, b)| (a.x0 + b.x1) / 2.0);
        let held = match align {
            Align::Center => self.index_at(middle),
            Align::Right => last,
            _ => 0,
        };
        // Never by more than half of the letter before, so the letters keep their order.
        let closing = |a: f64, b: f64, before: &Letter| {
            let turn = (b - a).rem_euclid(TAU);
            let turn = turn.min(TAU - turn);
            if turn < STRAIGHT { 0.0 } else { (spacing * (turn / FRAC_PI_4).min(1.0)).min((before.x1 - before.x0) / 2.0) }
        };
        // Each letter is measured where it would stand if only the turns up to its neighbour closed
        // up, so every bend of the path counts once.
        let (mut shift, mut angle_before) = (0.0, angle(self.list[held].centre));
        for i in held + 1..=last {
            let here = angle(self.list[i].centre - shift);
            shift += closing(angle_before, here, &self.list[i - 1]);
            self.list[i].shift = shift;
            angle_before = here;
        }
        let (mut shift, mut angle_after) = (0.0, angle(self.list[held].centre));
        for i in (0..held).rev() {
            let here = angle(self.list[i].centre - shift);
            shift -= closing(here, angle_after, &self.list[i]);
            self.list[i].shift = shift;
            angle_after = here;
        }
    }
}
