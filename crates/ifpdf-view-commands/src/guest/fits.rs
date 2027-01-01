//! What a guest gives of geometry and numbers, checked before View takes it (principle 8): an
//! outside guest is untrusted, so a value that is not finite, a frame off the page, a step out of
//! the core's repeat's limits or a number past its range refuses the answer (the caller stops the
//! guest) or the query (the guest is answered a failure).

use std::collections::HashSet;
use std::sync::Arc;

use ifpdf_view_extension as wire;
use wire::canvas::{Canvas, Named, Step, Thing};

/// The farthest a guest's point may lie from the origin, points or pixels: far past any side of a
/// page or a surface View draws, so a finite value cannot overflow what View computes from it.
const FAR: f64 = 1.0e7;

/// The slack of a frame's sides past the page, points: the rounding of a frame the guest computed
/// from the page's own box.
const SLACK: f64 = 1e-6;

/// Tenths of a percent: the most of a dot, a tone or a range.
const PERMILLE: u32 = 1000;

fn number(v: f64, what: &str) -> Result<(), String> {
    if v.is_finite() && v.abs() <= FAR {
        Ok(())
    } else {
        Err(format!("{what} not finite or too far"))
    }
}

fn point(p: [f64; 2], what: &str) -> Result<(), String> {
    p.into_iter().try_for_each(|v| number(v, what))
}

fn points(ps: &[[f64; 2]], what: &str) -> Result<(), String> {
    ps.iter().try_for_each(|p| point(*p, what))
}

/// The place a nudge gave the thing at the pointer, surface points.
pub(super) fn nudged(at: [f64; 2]) -> Result<(), String> {
    point(at, "a nudge's place")
}

/// A picture's height over its width in a section: 0.1 to 4, one not finite 0.75.
pub(super) fn ratio(ratio: f64) -> f64 {
    if ratio.is_finite() {
        ratio.clamp(0.1, 4.0)
    } else {
        0.75
    }
}

/// What of a canvas was read before: its things and named parts are read again only where they are
/// others, for a still layer may have thousands.
#[derive(Default)]
pub(crate) struct CanvasRead {
    layers: Vec<(u32, Arc<[Thing]>)>,
    named: Arc<[Named]>,
}

/// What a part shows: one number not finite costs its window every frame, or ends the program past
/// the border. A rectangle the wrong way round is no fault: a frame drawn upwards gives one.
pub(crate) fn canvas(shown: &Canvas, read: &mut CanvasRead) -> Result<(), String> {
    let mut ids = HashSet::new();
    for layer in &shown.layers {
        let id = layer.id;
        if !ids.insert(id) {
            return Err(format!("two layers {id} on one canvas"));
        }
        (layer.cut).map_or(Ok(()), |cut| sides(cut, &format!("the cut of layer {id}")))?;
        (layer.at.into_iter()).try_for_each(|v| number(v, &format!("the place of layer {id}")))?;
        let same = |(_, things): &(u32, Arc<[Thing]>)| Arc::ptr_eq(things, &layer.things);
        if !read.layers.iter().any(same) {
            (layer.things.iter())
                .try_for_each(|thing| canvas_thing(thing, &format!("a thing of layer {id}")))?;
        }
    }
    (shown.areas.iter()).try_for_each(|area| sides(area.rect, "an area"))?;
    if !Arc::ptr_eq(&read.named, &shown.named) {
        let mut names = HashSet::new();
        for named in shown.named.iter() {
            let id = named.id;
            if !names.insert(id) {
                return Err(format!("two named parts {id} on one canvas"));
            }
            sides(named.rect, &format!("the named part {id}"))?;
        }
    }
    if let Some(named) = shown.named.iter().find(|named| !ids.contains(&named.layer)) {
        let (id, layer) = (named.id, named.layer);
        return Err(format!(
            "the named part {id} of the layer {layer}, which is not there"
        ));
    }
    read.layers.clear();
    (read.layers).extend((shown.layers.iter()).map(|layer| (layer.id, Arc::clone(&layer.things))));
    read.named = Arc::clone(&shown.named);
    Ok(())
}

fn canvas_thing(thing: &Thing, what: &str) -> Result<(), String> {
    match thing {
        Thing::Rect(rect) => sides(rect.rect, what),
        Thing::Path(path) => path.steps.iter().try_for_each(|step| match *step {
            Step::Move(to) | Step::Line(to) => point(to, what),
            Step::Curve(a, b, to) => points(&[a, b, to], what),
            _ => Ok(()),
        }),
        Thing::Picture(picture) => sides(picture.rect, what),
        Thing::Text(text) => point(text.at, what),
        Thing::Ground(ground) => sides(ground.rect, what),
        _ => Err(format!("{what} of a kind View does not know")),
    }
}

fn sides(rect: [f64; 4], what: &str) -> Result<(), String> {
    rect.into_iter().try_for_each(|v| number(v, what))
}

/// The height of a long list's rows, taken into [`wire::ROW_HEIGHTS`]; one not finite is that of
/// View's own rows.
pub(super) fn row_height(height: f64) -> f64 {
    let [least, most] = wire::ROW_HEIGHTS;
    if height.is_finite() {
        height.clamp(least, most)
    } else {
        24.0
    }
}

/// A slider's place, taken into 0 to 1: both numbers finite, its greatest value over 0.
pub(super) fn slider(at: f64, max: f64) -> Result<f64, String> {
    if at.is_finite() && max.is_finite() && max > 0.0 {
        Ok(at.clamp(0.0, 1.0))
    } else {
        Err("a slider's place or greatest value not a number it can have".to_string())
    }
}

/// The least and the most of a number field: both finite, in this order. None of a field of a
/// `length`, whose range is not read.
pub(super) fn range(
    range: Option<[f64; 2]>,
    length: &Option<wire::LengthField>,
) -> Result<Option<[f64; 2]>, String> {
    match range {
        _ if length.is_some() => Ok(None),
        Some([least, most]) if !(least.is_finite() && most.is_finite() && least <= most) => {
            Err("a number field's range not finite, or its least above its most".to_string())
        }
        range => Ok(range),
    }
}

/// A mark: every point and angle finite and near.
pub(super) fn mark(mark: &wire::Mark) -> Result<(), String> {
    let what = "a mark";
    match &mark.shape {
        wire::Shape::Line(from, to) => points(&[*from, *to], what),
        // A native extension's alone (built in or a module's); `Lines::new` left out what is not
        // finite.
        wire::Shape::Lines(_) => Ok(()),
        wire::Shape::Rectangle {
            left,
            bottom,
            right,
            top,
        } => points(&[[*left, *bottom], [*right, *top]], what),
        wire::Shape::Polygon(ps) => points(ps, what),
        wire::Shape::Label { at, from, .. } => points(&[*at, *from], what),
        wire::Shape::Number { at, .. } | wire::Shape::Ring { at } => point(*at, what),
        wire::Shape::Band {
            from, to, angle, ..
        } => {
            point(*from, what)?;
            to.map_or(Ok(()), |to| point(to, what))?;
            number(*angle, what)
        }
        wire::Shape::Frame { corners, .. } => points(corners, what),
    }
}

/// The question about a file: at most [`wire::CHOICES_MAX`] choices, one of them chosen, its number
/// and the range finite and in order, and OK runs one of the `commands` of its own.
pub(super) fn file_question(ask: &wire::FileQuestion, commands: &[String]) -> Result<(), String> {
    if ask.choices.len() > wire::CHOICES_MAX || ask.chosen >= ask.choices.len() {
        return Err("a question's choices too many, or none of them chosen".to_string());
    }
    if let Some(wire::FileNumber { value, range, .. }) = &ask.number {
        let [least, most] = *range;
        let finite = [*value, least, most].iter().all(|v| v.is_finite());
        if !finite || least > most {
            return Err("a question's number or its range not one it can have".to_string());
        }
    }
    match &ask.run {
        Some(run) if !commands.contains(&run.id) => {
            Err("a question that runs a command not its own".to_string())
        }
        _ => Ok(()),
    }
}

/// A tag: its corners.
pub(super) fn tag(tag: &wire::Tag) -> Result<(), String> {
    points(&tag.corners, "a tag")
}

/// A pop-up: its width (positive), its target and the places it keeps clear.
pub(super) fn popup(popup: &wire::Popup) -> Result<(), String> {
    let what = "a pop-up";
    number(popup.width, what)?;
    if popup.width <= 0.0 {
        return Err(format!("{what} of no width"));
    }
    std::iter::once(&popup.target)
        .chain(&popup.clear)
        .try_for_each(|[l, t, r, b]| points(&[[*l, *t], [*r, *b]], what))
}

/// The menu of a thing: its box.
pub(super) fn thing_menu(menu: &wire::ThingMenu) -> Result<(), String> {
    let [l, t, r, b] = menu.of;
    points(&[[l, t], [r, b]], "a menu")
}

/// A tool's aim: its point and its line's angle.
pub(super) fn aim(aim: &wire::Aim) -> Result<(), String> {
    match aim {
        wire::Aim::Away => Ok(()),
        wire::Aim::At { point: at, line } => {
            point([at.x, at.y], "an aim")?;
            line.map_or(Ok(()), |line| number(line, "an aim"))
        }
    }
}

/// A part of the composite against the window's page (its sides in points as shown, none before
/// one is shown, when the caller takes no repeat): a repeat's frame inside the page, its step positive and within the core's
/// repeat's limits on each axis (half the side to twice it, `repeat.rs` `within`), every number
/// within its range.
pub(super) fn treatment(part: &wire::Treatment, page: Option<[f64; 2]>) -> Result<(), String> {
    match part {
        wire::Treatment::Marking(marking) => {
            let [_, fading] = crate::session::quality::FADING_RANGE;
            if marking.look.fading > fading {
                return Err("a marking's fading past its range".to_string());
            }
            match marking.pass {
                wire::MarkPass::Weak { dot } if dot > PERMILLE => {
                    Err("a weak dot past its range".to_string())
                }
                _ => Ok(()),
            }
        }
        wire::Treatment::Areas(areas) => {
            let [_, fading] = crate::session::quality::FADING_RANGE;
            if areas.page == 0 {
                return Err("areas of no page: the first is 1".to_string());
            }
            if areas.looks.len() != areas.shapes.groups().len() {
                return Err("areas without a look for each group".to_string());
            }
            if areas.fading > fading || areas.looks.iter().any(|look| look.opacity > 100) {
                return Err("the areas' fading or opacity past its range".to_string());
            }
            Ok(())
        }
        wire::Treatment::Print(print) => {
            let tones: Vec<u32> = match *print {
                wire::Print::Numbers { dot, prints, range } => vec![dot, prints, range],
                wire::Print::Curve { dot, prints, .. } => {
                    [Some(dot), prints].into_iter().flatten().collect()
                }
            };
            if tones.iter().any(|tone| *tone > PERMILLE) {
                return Err("a print's tone past its range".to_string());
            }
            Ok(())
        }
        wire::Treatment::Shift(shift) => {
            let [_, most] = ifpdf_view_qc::APART;
            if shift.microns > most {
                return Err("a shift past its range".to_string());
            }
            Ok(())
        }
        wire::Treatment::Repeat(repeat) => {
            // Before a page is shown nothing is repeated, and nothing is refused.
            let Some([width, height]) = page else {
                return Ok(());
            };
            let [left, top, right, bottom] = repeat.frame;
            let finite = (repeat.frame.iter().chain(&repeat.step)).all(|v| v.is_finite());
            let inside = finite
                && left >= -SLACK
                && top >= -SLACK
                && right <= width + SLACK
                && bottom <= height + SLACK
                && left < right
                && top < bottom;
            if !inside {
                return Err("a repeat's frame off the page".to_string());
            }
            let sides = [right - left, bottom - top];
            let steps = (repeat.step.iter().zip(sides))
                .all(|(step, side)| *step > 0.0 && within(*step, side));
            if !steps {
                return Err("a repeat's step out of its limits".to_string());
            }
            Ok(())
        }
        wire::Treatment::Outlines(outlines) if outlines.artwork > 100 => {
            Err("the outlines keep over 100 % of the artwork".to_string())
        }
        wire::Treatment::Outlines(_) => Ok(()),
    }
}

/// The core's limits of a repeat's step against its side (`repeat.rs`, `within`).
fn within(step: f64, side: f64) -> bool {
    step >= side / 2.0 - 1e-9 && step <= side * 2.0 + 1e-9
}

/// A query's points: finite and near.
pub(super) fn query(query: &wire::Query) -> Result<(), String> {
    match query {
        wire::Query::Reading {
            at: wire::ReadAt::Point(at),
            ..
        } => point([at.x, at.y], "a point read"),
        wire::Query::Reading {
            at:
                wire::ReadAt::Area {
                    left,
                    bottom,
                    right,
                    top,
                    ..
                },
            ..
        } => points(&[[*left, *bottom], [*right, *top]], "an area read"),
        wire::Query::Edge { at, along, .. } => {
            point(*at, "an edge's point")?;
            number(*along, "an edge's angle")
        }
        wire::Query::Snap { at, along, .. } => {
            point(*at, "a snapping end's point")?;
            along.map_or(Ok(()), |along| number(along, "a snapping end's angle"))
        }
        wire::Query::Letter { at, .. } => point(*at, "a letter's point"),
        wire::Query::Ways { microns, .. } if *microns > ifpdf_view_qc::APART[1] => {
            Err("a shift past its range".to_string())
        }
        _ => Ok(()),
    }
}

/// A tree within [`wire::TREE_DEPTH_MAX`] levels and [`wire::TREE_NODES_MAX`] nodes, walked
/// without recursion, so a hostile one is refused before it is read.
pub(super) fn tree(nodes: &[wire::TreeNode]) -> Result<(), String> {
    let mut count = 0usize;
    let mut level: Vec<(&[wire::TreeNode], usize)> = vec![(nodes, 1)];
    while let Some((nodes, depth)) = level.pop() {
        if nodes.is_empty() {
            continue;
        }
        if depth > wire::TREE_DEPTH_MAX {
            return Err(format!("a tree over {} levels", wire::TREE_DEPTH_MAX));
        }
        count += nodes.len();
        if count > wire::TREE_NODES_MAX {
            return Err(format!("a tree over {} nodes", wire::TREE_NODES_MAX));
        }
        level.extend(
            nodes
                .iter()
                .map(|node| (node.children.as_slice(), depth + 1)),
        );
    }
    Ok(())
}

/// A piece's plates: none twice, and at least one where the guest reads it; the red light only of a
/// piece the guest reads, beside plates that all have a name (its own plate's ink is empty).
pub(super) fn plates(piece: &wire::Piece) -> Result<(), String> {
    if piece.plates.is_empty() && matches!(piece.reader, wire::Reader::Guest(_)) {
        return Err("a piece of no plates".to_string());
    }
    if piece.red
        && matches!(
            piece.reader,
            wire::Reader::Codes | wire::Reader::Pass { .. }
        )
    {
        return Err("a piece of codes or of a pass asking for the red light".to_string());
    }
    if piece.red && piece.plates.iter().any(String::is_empty) {
        return Err("a plate of no name beside the red light".to_string());
    }
    let mut seen = HashSet::new();
    if !piece.plates.iter().all(|plate| seen.insert(plate)) {
        return Err("a piece naming a plate twice".to_string());
    }
    Ok(())
}

/// A piece's reader: View's reading of codes, a native piece and a pass are a native extension's
/// alone (`native`), and a pass is a [`wire::TilePass`].
pub(super) fn reader(piece: &wire::Piece, native: bool) -> Result<(), String> {
    match &piece.reader {
        wire::Reader::Guest(_) => Ok(()),
        wire::Reader::Pass { pass, .. }
            if native && pass.of::<std::sync::Arc<dyn wire::TilePass>>().is_none() =>
        {
            Err("a pass of an unknown type".to_string())
        }
        _ if native => Ok(()),
        wire::Reader::Codes => Err("a piece of View's own reading of codes".to_string()),
        wire::Reader::Pass { .. } => Err("a pass of an outside extension".to_string()),
        wire::Reader::Native { .. } => Err("a native piece of an outside extension".to_string()),
    }
}

/// Where a piece may be read (`whole`: a piece of the page): View's reading of codes is a frame's
/// alone, a pass the page's.
pub(super) fn reading(piece: &wire::Piece, whole: bool) -> Result<(), String> {
    match piece.reader {
        wire::Reader::Codes if whole => {
            Err("View's reading of codes planned for the page".to_string())
        }
        wire::Reader::Pass { .. } if !whole => Err("a pass planned for a frame".to_string()),
        _ => Ok(()),
    }
}
