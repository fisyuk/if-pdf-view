//! What the page of a drawing shows beside its lines: the
//! pictures of its dimensions, its solids and its texts. An extension that reads a drawing by
//! [`crate::read_dxf`] gets none of it, and none of it refuses a drawing: what cannot be shown is left
//! out and counted.

#[cfg(feature = "guest")]
use std::collections::BTreeSet;

#[cfg(feature = "guest")]
use ifpdf_view_shapes::flatten::Budget;
use ifpdf_view_shapes::model::Point;
#[cfg(feature = "guest")]
use ifpdf_view_shapes::model::{POINTS_PER_MM, Path, Segment, ShapeError, coordinate_ok};

use crate::hatches::{Definition, Hatch};
#[cfg(feature = "guest")]
use crate::hatches::{Hatched, MOST, Most};
#[cfg(feature = "guest")]
use crate::read::Map;
#[cfg(feature = "guest")]
use crate::texts::Letters;
use crate::texts::Words;
#[cfg(feature = "guest")]
use crate::{Dashed, DxfDrawing, DxfUnit, Passes, Stopped};
use crate::{DxfNote, DxfPath, Shown};

/// How much of it a reading takes at the most, for the whole drawing. The first bound reached ends it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Bounds {
    /// Entities looked at inside dimensions, and cells of their inserts after the first.
    pub(crate) looked: usize,
    /// The steps and corners of its lines and solids, once as read and once as the page has them.
    pub(crate) steps: usize,
    /// The characters of texts, with their codes, and the letters laid out of them.
    pub(crate) characters: usize,
    pub(crate) letters: usize,
}

impl Bounds {
    pub(crate) fn of_walk(self) -> [usize; 4] {
        [self.looked, self.steps, self.characters, self.letters]
    }
}

pub(crate) const BOUNDS: Bounds = Bounds {
    looked: 1_000_000,
    steps: 1_000_000,
    characters: 1_000_000,
    letters: 200_000,
};

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Aside {
    /// In the order of the file, each with the number of its dimension or solid.
    pub(crate) things: Vec<(usize, Thing)>,
    /// The dimensions and solids damaged or over a bound.
    pub(crate) left_out: usize,
    /// The dimensions whose picture the file does not hold.
    pub(crate) without_picture: usize,
    /// The characters of texts with no letter to show them.
    pub(crate) missing: usize,
    /// The forms of attributes outside of a block, which show nothing.
    pub(crate) forms: usize,
    /// The names of the fonts of the texts.
    pub(crate) fonts: Vec<String>,
    /// What was not shown inside the dimensions, and why.
    pub(crate) notes: Vec<DxfNote>,
    /// The layers no line of the drawing uses and its table lacks: their numbers go on after
    /// [`DxfDrawing::layers`].
    pub(crate) layers: Vec<String>,
    /// The hatches in the order of the file, those in blocks and in dimensions too, and what the file
    /// tells of each.
    pub(crate) hatches: Vec<Hatch>,
    pub(crate) definitions: Vec<Definition>,
    /// `$FILLMODE` is 0: a hatch is shown by its outline.
    pub(crate) hollow: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Thing {
    Line(DxfPath),
    /// A solid by its corners in their order round it, drawing units.
    Solid(Shown, [Point; 4]),
    /// Letters of a text, their map to drawing units.
    Words(Shown, Words),
}

impl Thing {
    pub(crate) fn shown_mut(&mut self) -> &mut Shown {
        match self {
            Thing::Line(path) => &mut path.shown,
            Thing::Solid(shown, _) | Thing::Words(shown, _) => shown,
        }
    }
}

/// A thing on the page, points.
#[cfg(feature = "guest")]
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Item<'a> {
    /// The number of its dimension, solid or text.
    pub(crate) of: usize,
    pub(crate) shown: Shown,
    pub(crate) drawn: Drawn<'a>,
}

#[cfg(feature = "guest")]
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Drawn<'a> {
    Line(Dashed, Path),
    Fill(Path),
    /// Letters with their map to points, and the corners of the box round them.
    Words(&'a Words, Map, Path),
}

#[cfg(feature = "guest")]
impl Drawn<'_> {
    /// How it is dashed; none: it is filled.
    pub(crate) fn dashed(&self) -> Option<Dashed> {
        match self {
            Drawn::Line(dashed, _) => Some(*dashed),
            Drawn::Fill(_) | Drawn::Words(..) => None,
        }
    }

    /// The path, or round letters their box.
    pub(crate) fn path(&self) -> &Path {
        match self {
            Drawn::Line(_, path) | Drawn::Fill(path) | Drawn::Words(.., path) => path,
        }
    }
}

/// The outline over these corners.
#[cfg(feature = "guest")]
fn round([a, b, c, d]: [Point; 4]) -> Path {
    let line = Segment::LineTo;
    Path(vec![
        Segment::MoveTo(a),
        line(b),
        line(c),
        line(d),
        Segment::Close,
    ])
}

/// What stands beside the lines of the page.
#[cfg(feature = "guest")]
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Beside<'a> {
    pub(crate) items: Vec<Item<'a>>,
    /// The numbers of the dimensions and solids with something left out of them.
    pub(crate) left_out: BTreeSet<usize>,
    /// The hatches, in the order they are painted, before the lines, and how many are left out.
    pub(crate) hatches: Vec<Hatched>,
    pub(crate) hatches_left_out: usize,
}

#[cfg(feature = "guest")]
impl DxfDrawing {
    /// What stands beside the lines, in points as [`DxfDrawing::paths`] has them, `steps` the bound of
    /// all but the hatches; none where `stopped` ended it.
    pub(crate) fn beside(
        &self,
        unit: DxfUnit,
        scale: f64,
        steps: usize,
        stopped: &Stopped,
    ) -> Option<Beside<'_>> {
        self.beside_within(unit, scale, steps, MOST, stopped)
    }

    /// [`DxfDrawing::beside`], `most` the bounds of the hatches.
    pub(crate) fn beside_within(
        &self,
        unit: DxfUnit,
        scale: f64,
        steps: usize,
        most: Most,
        stopped: &Stopped,
    ) -> Option<Beside<'_>> {
        let f = unit.millimeters() * scale * POINTS_PER_MM;
        let passes = Passes::new(stopped);
        let mut budget = Budget::new(steps);
        let mut out: Vec<Item> = Vec::new();
        let all = |corners: &[Point; 4]| corners.iter().all(|p| coordinate_ok(*p));
        let up = Map {
            a: f,
            d: f,
            ..Map::ID
        };
        let mut left_out = BTreeSet::new();
        // The number of the one that reached the bound: from it on each is left out whole.
        let mut over = None;
        for (of, thing) in &self.aside.things {
            if !passes.go_on() {
                return None;
            }
            let item = match thing {
                _ if over.is_some() => Err(ShapeError::Coordinate),
                Thing::Line(path) => match self.path(path, f, &mut budget, &passes) {
                    Ok(None) => return None,
                    Ok(Some(made)) => Ok((path.shown, Drawn::Line(path.dashed, made))),
                    Err(error) => Err(error),
                },
                Thing::Solid(shown, corners) => {
                    let corners = corners.map(|p| up.apply(p));
                    match all(&corners) {
                        true => (budget.take(4)).map(|()| (*shown, Drawn::Fill(round(corners)))),
                        false => Err(ShapeError::Coordinate),
                    }
                }
                Thing::Words(shown, words) => {
                    let map = up.after(&words.map);
                    let font = self.aside.fonts.get(words.font);
                    let letters = Letters::of(font.map_or("", |font| font));
                    let corners = letters.corners(words).map(|p| map.apply(p));
                    match all(&corners) {
                        true => Ok((*shown, Drawn::Words(words, map, round(corners)))),
                        false => Err(ShapeError::Coordinate),
                    }
                }
            };
            match item {
                Ok((shown, drawn)) => out.push(Item {
                    of: *of,
                    shown,
                    drawn,
                }),
                Err(error) => {
                    left_out.insert(*of);
                    if let ShapeError::TooLarge { .. } = error {
                        // Half a picture would mislead.
                        over = Some(*of);
                        out.retain(|item| item.of != *of);
                    }
                }
            }
        }
        let gone = |of: usize| over.is_some_and(|over| of >= over) && left_out.contains(&of);
        let (hatches, hatches_left_out) = self.hatched(f, gone, most, &passes)?;
        Some(Beside {
            items: out,
            left_out,
            hatches,
            hatches_left_out,
        })
    }
}
