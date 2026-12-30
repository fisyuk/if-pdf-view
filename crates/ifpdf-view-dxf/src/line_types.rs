//! Line types: the dashes and gaps of one, and the lists
//! by which the page tells View's drawer how each line is dashed. The page keeps every line whole.

#[cfg(feature = "guest")]
use std::collections::HashMap;
#[cfg(feature = "guest")]
use std::fmt::Write;

#[cfg(feature = "guest")]
use ifpdf_view_extension::{LINES_COLOR, LINES_CORNERS, LINES_DASH};
#[cfg(feature = "guest")]
use ifpdf_view_shapes::model::POINTS_PER_MM;

#[cfg(feature = "guest")]
use crate::aside::Item;
#[cfg(feature = "guest")]
use crate::hatches::{Hatched, Part};
#[cfg(feature = "guest")]
use crate::page::{Background, PATHS_A_LOOK, Unpaged, color_of_solid, color_on, numbers, stroke};
#[cfg(feature = "guest")]
use crate::{By, DxfDrawing, DxfUnit, Shown, Stopped};

/// The most numbers of one pattern, and of all the lists of a page together, 8 counted for each
/// list beside its pattern: the engine keeps 4,096 nodes of a list and 2^20 of a page, and cuts
/// what is over.
#[cfg(feature = "guest")]
pub(crate) const LISTS: [usize; 2] = [2_000, 1 << 19];
/// The least and the greatest period of a pattern that is drawn, points.
#[cfg(feature = "guest")]
const PERIODS: std::ops::RangeInclusive<f64> = 0.001..=1.0e9;

/// A line type of the drawing.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LineType {
    /// Lengths in drawing units, a dash and a gap in turn, a dash first; none for a solid type.
    pub(crate) pattern: Vec<f64>,
    /// Letters or shapes stand in it, which are not drawn.
    pub(crate) symbols: bool,
}

/// The pattern of a type's elements (group code 49): above 0 a dash, 0 a dot, below 0 a gap. It is
/// turned to begin with its first dash, and neighbors of one kind are added together: the gaps on
/// the two sides of a type's letters are one.
pub(crate) fn pattern(elements: &[f64]) -> Vec<f64> {
    let gap = |element: &f64| *element < 0.0;
    let Some(first) = elements.iter().position(|element| !gap(element)) else {
        return Vec::new();
    };
    let (before, from) = elements.split_at(first);
    let mut out: Vec<f64> = Vec::new();
    let mut last = None;
    for element in from.iter().chain(before) {
        match out.last_mut() {
            Some(length) if last == Some(gap(element)) => *length += element.abs(),
            _ => out.push(element.abs()),
        }
        last = Some(gap(element));
    }
    if last == Some(false) {
        out.push(0.0);
    }
    // One dash and its gap at the least; with no gap between the dashes they are one.
    match out.iter().skip(1).step_by(2).any(|gap| *gap > 0.0) {
        true => out,
        false => Vec::new(),
    }
}

/// How the page tells the drawer its lines are dashed.
#[cfg(feature = "guest")]
#[derive(Debug, PartialEq)]
pub(crate) enum Lists {
    /// No line is dashed: the page says nothing.
    None,
    /// The lists would be over [`LISTS`]: the page says nothing, every line is solid.
    TooLarge,
    Of {
        /// The dictionary of each list: the color of its lines and, where they are dashed, how.
        lists: Vec<String>,
        /// The list of each thing on the page in the order of painting: the parts of the hatches, the
        /// paths of [`DxfDrawing::paths`], the items.
        of: Vec<usize>,
    },
}

/// The lists of `drawing` on `background`, its paths made in `unit` at `scale`: one for lines alike,
/// in the order of first use, no more than `most` ([`LISTS`]). `hatches` stand before the paths and
/// `items` after them: with any of them everything on the page has a list, by which alone the drawer
/// shows a fill. Without `dashes` the lists have the
/// colors alone.
#[cfg(feature = "guest")]
pub(crate) fn lists(
    drawing: &DxfDrawing,
    (hatches, items): (&[Hatched], &[Item]),
    (unit, scale): (DxfUnit, f64),
    background: Background,
    (most, dashes): ([usize; 2], bool),
    stopped: &Stopped,
) -> Result<Lists, Unpaged> {
    let [longest, all] = most;
    let points = unit.millimeters() * scale * POINTS_PER_MM * drawing.type_scale;
    // The place in `patterns` of a type at a size, none for a solid line; that of each pattern.
    let mut sizes: HashMap<(usize, u64), Option<usize>> = HashMap::new();
    let mut place: HashMap<Vec<u64>, usize> = HashMap::new();
    let mut patterns: Vec<Vec<f64>> = Vec::new();
    // The list of a color, a pattern and whether its corners count.
    type Alike = ([u8; 3], Option<(usize, bool)>);
    let mut list: HashMap<Alike, usize> = HashMap::new();
    let (mut lists, mut of) = (Vec::new(), Vec::new());
    let mut count = 0usize;
    let lines_alone = hatches.is_empty() && items.is_empty();
    let on = |shown: Shown| color_on(background, shown.color);
    let parts =
        (hatches.iter()).flat_map(|hatch| hatch.parts.iter().map(|part| (hatch.shown, part)));
    let under = parts.map(|(shown, part)| match part {
        Part::Solid(_) => (color_of_solid(background, shown.color), None),
        Part::Outline(_) | Part::Lines(..) => (on(shown), None),
    });
    let drawn = (drawing.drawn()).map(|path| (on(path.shown), Some(path.dashed)));
    let beside = (items.iter()).map(|item| (on(item.shown), item.drawn.dashed()));
    for (i, (color, dashed)) in under.chain(drawn).chain(beside).enumerate() {
        if i % PATHS_A_LOOK == 0 && stopped.is_set() {
            return Err(Unpaged::Stopped);
        }
        let (by, scale, corners) = match dashed.filter(|_| dashes) {
            Some(dashed) => (dashed.by, dashed.scale, dashed.corners),
            None => (By::Solid, 1.0, false),
        };
        let pattern = match by {
            By::Solid | By::Unread(_) => None,
            By::Type(of) => match sizes.get(&(of, scale.to_bits())) {
                Some(&known) => known,
                None => {
                    let pattern = (drawing.line_types.get(of)).map_or(&[][..], |t| &t.pattern);
                    if pattern.len() > longest {
                        return Ok(Lists::TooLarge);
                    }
                    let found = written(pattern, points * scale).map(|pattern| {
                        let key = pattern.iter().map(|length| length.to_bits()).collect();
                        *place.entry(key).or_insert_with(|| {
                            patterns.push(pattern);
                            patterns.len() - 1
                        })
                    });
                    sizes.insert((of, scale.to_bits()), found);
                    found
                }
            },
        };
        let key = (color, pattern.map(|pattern| (pattern, corners)));
        let at = match list.get(&key) {
            Some(&at) => at,
            None => {
                let pattern = pattern
                    .and_then(|at| patterns.get(at))
                    .map_or(&[][..], |p| p);
                count = count.saturating_add(8 + pattern.len());
                // With no dashed line yet there may be nothing to tell.
                if count > all && !(patterns.is_empty() && lines_alone) {
                    return Ok(Lists::TooLarge);
                }
                lists.push(entry(color, pattern, corners));
                list.insert(key, lists.len() - 1);
                lists.len() - 1
            }
        };
        of.push(at);
    }
    Ok(match patterns.is_empty() && lines_alone {
        true => Lists::None,
        false => Lists::Of { lists, of },
    })
}

/// A pattern at `size` as [`numbers`] writes it, in points; none where the line is solid: no gap is
/// left, or the period is out of [`PERIODS`] or no number.
#[cfg(feature = "guest")]
fn written(pattern: &[f64], size: f64) -> Option<Vec<f64>> {
    let pattern: Vec<f64> = (pattern.iter())
        .map(|length| (length * size * 1.0e4).round() / 1.0e4)
        .collect();
    let gap = pattern.iter().skip(1).step_by(2).any(|gap| *gap > 0.0);
    (gap && PERIODS.contains(&pattern.iter().sum())).then_some(pattern)
}

/// The dictionary of one list, by which `ifpdf-view-drawing` reads it (`dashes.rs` there).
#[cfg(feature = "guest")]
fn entry(color: [u8; 3], pattern: &[f64], corners: bool) -> String {
    let array = |values: &[f64]| {
        let mut out = String::new();
        numbers(&mut out, values);
        out.trim_end().to_string()
    };
    let mut out = format!("<< /{LINES_COLOR} [{}]", array(&stroke(color)));
    if !pattern.is_empty() {
        let _ = write!(out, " /{LINES_DASH} [{}]", array(pattern));
        if corners {
            let _ = write!(out, " /{LINES_CORNERS} true");
        }
    }
    out.push_str(" >>");
    out
}
