//! The painted geometry of a page: the
//! engine's `ifpdf_geometry::PageGeometry`, walked once, and the edges within an area of the parts
//! that count for the inks shown, as polylines. The engine's types stay inside [`Painted`]; every
//! point is in the page's default user space, in points. A refusal is [`DrawError`]'s with the
//! engine's code; a walk stopped by its cancel flag is [`DrawError::Canceled`]. A mode's
//! outlines come from the same
//! geometry: [`Painted::outlines`], with the crosses of the images' frames made after the walk.

use std::collections::HashMap;
use std::sync::Arc;

use ifpdf_geometry::{
    Answer, Edge, Flow, Hit, Kind, Object, OcEntry, Options, PageGeometry, Paint, Part, Query,
    Region, StrokeAs,
};
use ifpdf_host::Cancel;
use ifpdf_model::{AnnotationChoice, BoxKind};
use ifpdf_view_document::Document;

use crate::dashes::{self, Color, Hatch, Pattern, Thing, Track, Wrong};
use crate::fills::{self, Fill};
use crate::{
    DrawError, LayerChoice, LineWeight, PaintNames, PaintsOut, canceled, engine_of, page_of,
    refused,
};

/// The painted geometry of one page, walked once, with the crosses of its images'
/// frames.
#[derive(Debug)]
pub struct Painted {
    geometry: PageGeometry,
    /// The cross of each visible image's and image mask's frame, by its object's index: its
    /// lines, two points each.
    crosses: Vec<(u32, Cross)>,
    /// The code of the crosses' query's refusal: the frames have no crosses.
    crosses_refused: Option<&'static str>,
    /// Where the content of each layer and each rule over layers is, by its object.
    layers: HashMap<[u32; 2], LayerPlace>,
    /// The lines of the patterns of hatches, by their objects; none on a page of another kind than one
    /// of lines.
    hatches: HashMap<u32, Hatch>,
    /// What the page tells of its lines, for the walk of [`Painted::of_lines`] alone.
    told: Option<Lines>,
    /// The inks of the page's ground, for the walk of [`Painted::of_lines`] alone.
    ground: Vec<(String, u8)>,
    /// How many times the page was asked whether its ground is a rectangle.
    #[cfg(test)]
    asked: std::sync::atomic::AtomicUsize,
    /// What is left out of the page.
    left_out: PaintNames,
    /// The page breaks a rule of a page of lines: View draws none of its lines.
    left_to_engine: bool,
}

/// The colors and the dashes of the lines of a page that tells them,
/// and its fills.
#[derive(Debug)]
struct Lines {
    /// The samples of each color by the plates' names in View.
    samples: Vec<Vec<(String, u8)>>,
    /// The place of the color of each line, by its object.
    colors: HashMap<u32, usize>,
    /// The dashed lines, by their objects: the parts their patterns lie on, exact and whole, for a
    /// tile's are cut at its edges and tell no more where on the line they lie.
    dashed: HashMap<u32, (Arc<Pattern>, Vec<Track>)>,
    /// The visible fills in paint order, without the ground, exact and whole: a query for a tile leaves
    /// out the sides its own cut makes.
    fills: Vec<Fill>,
    /// The bytes of `dashed` and `fills`, counted once: the window asks at every poll.
    bytes: usize,
}

/// The paths of [`Painted::middles`], in paint order.
#[derive(Debug, Default)]
pub(crate) struct Middles {
    pub(crate) lines: Vec<Vec<[f64; 2]>>,
    /// The place of each one's color in [`Painted::samples`]; empty where the page tells none.
    pub(crate) colors: Vec<usize>,
    /// The object of each, and so its place among the fills; empty where the page tells none.
    pub(crate) objects: Vec<u32>,
}

/// How near rings the engine has to join come to their curves on a page with fills, points: letters
/// that run into each other.
const JOINED: f64 = 0.01;

/// Where the content of a layer, or of a rule over layers, is on a page ([`Painted::layer`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LayerPlace {
    /// The box round what of it the page shows, `[x0, y0, x1, y1]` in default user space.
    At([f64; 4]),
    /// The page has objects of it, none visible.
    Hidden,
}

/// What of the ground [`dashes::told`] does not see: the box of an object says nothing of its path.
const NO_RECTANGLE: Wrong = Wrong {
    object: 0,
    reason: "in no level of lines, and no ground, for it is not one rectangle",
};

/// The bytes a walked page holds for each of its objects.
///
///
pub(crate) const OBJECT_BYTES: u64 = 1 << 10;

/// A ring an ink paints: its points, and whether it is closed ([`Painted::ink_rings`]).
pub type InkRing = (Vec<[f64; 2]>, bool);

/// The lines of an image's cross, two points each.
type Cross = Vec<[[f64; 2]; 2]>;

/// A point within this of the line through its neighbors is no corner of a frame,
/// points.
const COLLINEAR: f64 = 0.01;

/// An edge of a part that counts: a polyline in default user space, a closed one ending at its
/// first point, the indices in the asked inks of those it counts by, its object in the paint order
/// and whether it is of the object's stroke.
#[derive(Clone, Debug, PartialEq)]
pub struct PaintedEdge {
    pub points: Vec<[f64; 2]>,
    pub inks: Vec<usize>,
    pub object: u32,
    pub stroke: bool,
}

/// How a stroke gives its edges ([`Painted::edges`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strokes {
    /// The boundary of what it paints, each dash's own.
    Outline,
    /// The path in its middle, whole over the gaps of its dashes.
    Middle,
}

impl Painted {
    /// Walks `page` (numbered as [`crate::EngineRender`] asks the engine) of `document` under
    /// `layers`, without its comments. On a page of lines with the levels that tell
    /// the lines of a hatch, which nobody reads on another.
    pub fn new(
        document: &Document,
        page: usize,
        layers: &LayerChoice,
        cancel: &Cancel,
    ) -> Result<Painted, DrawError> {
        Painted::without(document, page, layers, &PaintsOut::default(), cancel)
    }

    /// [`Painted::new`] without the objects of `paints_out`: an index counts only those left, so one
    /// of this walk names no object of another.
    pub fn without(
        document: &Document,
        page: usize,
        layers: &LayerChoice,
        paints_out: &PaintsOut,
        cancel: &Cancel,
    ) -> Result<Painted, DrawError> {
        let lines = document.made().is_some_and(|made| made.lines);
        let walked = Painted::walked(document, page, layers, paints_out, lines, cancel);
        walked.map(|(painted, _)| painted)
    }

    /// The walk of a page of lines, for View's drawer ([`crate::lines`]): that of [`Painted::without`],
    /// and what the page tells of its lines, the colors it names drawn. The lines of a page that
    /// breaks a rule of the interface ("A page of lines" of `ifpdf-view-extension`) stay the engine's
    /// ([`Painted::left_to_engine`]), and the tools read its walk all the same; the log says why, of every
    /// refusal too.
    pub(crate) fn of_lines(
        document: &Document,
        page: usize,
        layers: &LayerChoice,
        paints_out: &PaintsOut,
        cancel: &Cancel,
    ) -> Result<Painted, DrawError> {
        let logged = |object: Option<u32>, error: &DrawError| {
            if *error != DrawError::Canceled {
                tracing::warn!(
                    format = document.made().map(|made| made.id.as_str()),
                    page,
                    object,
                    reason = %error,
                    "a page of lines is left to the engine, without lines of View's"
                );
            }
        };
        let (mut painted, crop) = Painted::walked(document, page, layers, paints_out, true, cancel)
            .inspect_err(|error| logged(None, error))?;
        match painted.lines_told(document, crop, cancel) {
            Ok(told) => painted.told = told,
            Err((_, DrawError::Canceled)) => return Err(DrawError::Canceled),
            Err((object, error)) => {
                logged(object, &error);
                painted.left_to_engine = true;
            }
        }
        Ok(painted)
    }

    /// What the walked page tells of its lines; none where it has no level of them. A refusal is with
    /// the object that breaks a rule, if one does. The ground is found on the way, and kept.
    fn lines_told(
        &mut self,
        document: &Document,
        crop: Option<[f64; 4]>,
        cancel: &Cancel,
    ) -> Result<Option<Lines>, (Option<u32>, DrawError)> {
        let refusal = |error: DrawError| (None, error);
        let broken = |wrong: Wrong| (Some(wrong.object), refused("draw.lines", wrong.reason));
        let told = dashes::told(&self.geometry, crop).map_err(broken)?;
        let rectangle = match self.ground_is_a_rectangle(crop, cancel) {
            // A page with no level has no ground then, and its lines are drawn all the same.
            Err(error) if told.is_some() || error == DrawError::Canceled => {
                return Err(refusal(error));
            }
            found => found.unwrap_or(false),
        };
        if rectangle {
            let fill = dashes::ground(&self.geometry, crop).and_then(|object| object.fill.as_ref());
            self.ground = fill.map(dashes::inks_of).unwrap_or_default();
        }
        let Some(told) = told else {
            return Ok(None);
        };
        if !rectangle {
            return Err(broken(NO_RECTANGLE));
        }
        let mut dashed: HashMap<u32, (Arc<Pattern>, Vec<Track>)> = HashMap::new();
        let mut fills = Vec::new();
        let mut stopped = None;
        let mut query = Query::default();
        query.region = Region::Page;
        if told.fills {
            query.tolerance = JOINED;
        }
        query.strokes = StrokeAs::Path;
        query.budget = None;
        query.cancel = cancel.clone();
        (self.geometry)
            .edges(&query, &mut |hit: Hit<'_>| {
                let object = hit.object.index;
                match (hit.part, told.objects.get(&object)) {
                    (
                        Part::Stroke,
                        Some(Thing {
                            pattern: Some(pattern),
                            ..
                        }),
                    ) => {
                        let entry = dashed.entry(object);
                        let (_, parts) = entry.or_insert_with(|| (Arc::clone(pattern), Vec::new()));
                        let tracks = hit.edges.iter().filter_map(Track::of);
                        parts.extend(tracks.flat_map(|track| track.parts(pattern.corners)));
                    }
                    (
                        Part::Fill,
                        Some(Thing {
                            fill: Some(color), ..
                        }),
                    ) if hit.object.visible => match Fill::of(object, *color, &hit.edges, cancel) {
                        Ok(fill) => fills.extend(fill),
                        Err(error) => {
                            stopped = Some(error);
                            return Flow::Stop;
                        }
                    },
                    _ => {}
                }
                Flow::Continue
            })
            .map_err(|error| refusal(geometry_error(error, cancel)))?;
        if let Some(error) = stopped {
            return Err(refusal(error));
        }
        let held = |part: &Track| size_of::<Track>() + size_of_val::<[_]>(part.pieces.as_slice());
        let bytes = (dashed.values().flat_map(|(_, parts)| parts).map(held)).sum::<usize>()
            + fills.iter().map(Fill::held).sum::<usize>();
        let named: Vec<&[f64]> = (told.colors.iter())
            .filter_map(|color| match color {
                Color::Told(parts) => Some(parts.as_slice()),
                Color::Own(_) => None,
            })
            .collect();
        let drawn = match named.is_empty() {
            true => Vec::new(),
            false => dashes::samples(document, &named, cancel).map_err(refusal)?,
        };
        let mut drawn = drawn.into_iter();
        let samples = (told.colors.into_iter()).map(|color| match color {
            Color::Told(_) => drawn.next().unwrap_or_default(),
            Color::Own(samples) => samples,
        });
        Ok(Some(Lines {
            samples: samples.collect(),
            colors: (told.objects.into_iter())
                .filter_map(|(object, thing)| Some((object, thing.stroke?)))
                .collect(),
            dashed,
            fills,
            bytes,
        }))
    }

    /// Whether the lines of a page of lines are left to the engine, for it breaks a rule of them.
    pub(crate) fn left_to_engine(&self) -> bool {
        self.left_to_engine
    }

    /// The ground of the page is one rectangle, or the page has none. The first hit of the query is
    /// its fill, and ends it.
    fn ground_is_a_rectangle(
        &self,
        crop: Option<[f64; 4]>,
        cancel: &Cancel,
    ) -> Result<bool, DrawError> {
        #[cfg(test)]
        (self.asked).fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let Some(ground) = dashes::ground(&self.geometry, crop) else {
            return Ok(true);
        };
        // Wider than the ground: an edge is cut to the region, whose far sides are not in it.
        let [x0, y0, x1, y1] = ground.bounds;
        let mut query = Query::default();
        query.region = Region::Rect([x0 - 1.0, y0 - 1.0, x1 + 1.0, y1 + 1.0]);
        query.budget = None;
        query.cancel = cancel.clone();
        let mut rectangle = false;
        (self.geometry)
            .edges(&query, &mut |hit: Hit<'_>| {
                rectangle = hit.object.index == ground.index
                    && hit.part == Part::Fill
                    && fills::rectangle(&hit.edges, ground.bounds);
                Flow::Stop
            })
            .map_err(|error| geometry_error(error, cancel))?;
        Ok(rectangle)
    }

    /// The walk, with the levels of marked content where `marked`, and the page's crop box as the
    /// file gives it: what the ground of a page of lines covers, whatever box is shown.
    fn walked(
        document: &Document,
        page: usize,
        layers: &LayerChoice,
        paints_out: &PaintsOut,
        marked: bool,
        cancel: &Cancel,
    ) -> Result<(Painted, Option<[f64; 4]>), DrawError> {
        let found = page_of(document, page)?;
        let mut options = Options::default();
        options.annotations = AnnotationChoice::WithoutMarkup;
        options.layers = layers.engine();
        options.cancel = cancel.clone();
        options.marked = marked;
        options.left_out = paints_out.names().clone();
        let geometry = PageGeometry::new(engine_of(document)?, &found, &options)
            .map_err(|error| geometry_error(error, cancel))?;
        let (crosses, crosses_refused) = match frames(&geometry, cancel) {
            Ok(crosses) => (crosses, None),
            Err(DrawError::Canceled) => return Err(DrawError::Canceled),
            Err(DrawError::Refused { code, .. } | DrawError::Reader { code, .. }) => {
                (Vec::new(), Some(code))
            }
        };
        let rect_of = |kind: BoxKind| {
            let rect = found.effective(kind).ok()?.value;
            Some([rect.left, rect.bottom, rect.right, rect.top])
        };
        let crop = rect_of(BoxKind::Crop);
        let shown = rect_of(crate::box_shown(document.shows_media()));
        let layers = layer_places(geometry.objects(), shown);
        let painted = Painted {
            hatches: dashes::hatches(&geometry),
            geometry,
            crosses,
            crosses_refused,
            layers,
            told: None,
            ground: Vec::new(),
            #[cfg(test)]
            asked: Default::default(),
            left_out: options.left_out,
            left_to_engine: false,
        };
        Ok((painted, crop))
    }

    /// Where the content of `object` is: of an optional content group or a membership dictionary by
    /// its number and generation. `None` where the walk has no object of it, or the visible ones all
    /// lie off the page; it has none for the content of a tiling pattern's cell and of a soft mask.
    pub fn layer(&self, object: [u32; 2]) -> Option<LayerPlace> {
        self.layers.get(&object).copied()
    }

    /// The engine's own, for the widths of its strokes ([`crate::Widths`]).
    pub(crate) fn engine(&self) -> &PageGeometry {
        &self.geometry
    }

    /// What the walk left out of the page.
    pub(crate) fn left_out(&self) -> &PaintNames {
        &self.left_out
    }

    /// The bytes the walked page is taken to hold: the engine tells its objects alone,
    /// and the paths kept for the dashes and the
    /// fills are counted.
    pub fn bytes(&self) -> u64 {
        let paths = self.told.as_ref().map_or(0, |told| told.bytes);
        self.geometry.objects().len() as u64 * OBJECT_BYTES + paths as u64
    }

    /// The rings `ink` paints (its name's bytes), a fill's outlines and holes and a stroke's paths,
    /// as points of default user space within `tolerance` points, each with whether it is closed: of
    /// the content that is off too, whatever layers the page was walked under
    /// (`PageGeometry::ink`).
    pub fn ink_rings(
        &self,
        ink: &[u8],
        tolerance: f64,
        cancel: &Cancel,
    ) -> Result<Vec<InkRing>, DrawError> {
        let paths = (self.geometry.ink(ink, tolerance, cancel))
            .map_err(|error| geometry_error(error, cancel))?;
        let rings = paths.paths.into_iter().flat_map(|path| {
            let areas = path.area.into_iter();
            let areas = areas.flat_map(|area| std::iter::once(area.outer).chain(area.holes));
            areas.chain(path.lines)
        });
        Ok(rings.map(|ring| (ring.points, ring.closed)).collect())
    }

    /// The samples of the colors [`Painted::middles`] names, by the plates' names in View; none
    /// where the page does not tell its lines' colors.
    pub(crate) fn samples(&self) -> Option<&[Vec<(String, u8)>]> {
        self.told.as_ref().map(|told| told.samples.as_slice())
    }

    /// The visible fills of a page that tells them, in paint order, without the ground.
    pub(crate) fn fills(&self) -> &[Fill] {
        self.told.as_ref().map_or(&[], |told| told.fills.as_slice())
    }

    /// The inks of the page's ground, 0 to 255 by their names in View: those of [`dashes::ground`]
    /// where that is one rectangle; none, and so no ink of the ground, else.
    pub(crate) fn ground(&self) -> &[(String, u8)] {
        &self.ground
    }

    /// The paths of the visible strokes within `area` (default user space, half-open as the
    /// engine's), as polylines within `tolerance` points, in paint order (`PageGeometry::edges`),
    /// whole over the gaps the file's own dashes leave. On a page that tells its lines the dashes of
    /// a dashed one that meet the area stand in its place, by the length `pixel` of a device pixel and
    /// drawn in by `into` for the line's weight ([`dashes::lay`]), and each line has its color. Of a
    /// hatch the lines too dense for this weight are left out, and its dashes are drawn in as well. In a
    /// picture `ratio` times finer than the window's pixels the least gap of the dashes is of the
    /// window's. No work bound; a stop by `cancel` is [`DrawError::Canceled`].
    pub(crate) fn middles_finer(
        &self,
        area: [f64; 4],
        near: [f64; 3],
        ratio: f64,
        cancel: &Cancel,
    ) -> Result<Middles, DrawError> {
        let mut query = Query::default();
        query.parts.fill = false;
        query.parts.bounds = false;
        self.middles_by(query, area, (near, ratio), cancel)
    }

    /// [`Painted::middles_finer`] in a picture of the window's own pixels.
    #[cfg(test)]
    pub(crate) fn middles(
        &self,
        area: [f64; 4],
        near: [f64; 3],
        cancel: &Cancel,
    ) -> Result<Middles, DrawError> {
        self.middles_finer(area, near, 1.0, cancel)
    }

    /// [`Painted::middles_finer`] by `query`, whose parts alone are the caller's.
    fn middles_by(
        &self,
        mut query: Query,
        area: [f64; 4],
        ([tolerance, pixel, into], ratio): ([f64; 3], f64),
        cancel: &Cancel,
    ) -> Result<Middles, DrawError> {
        // A dash of a hatch cut by the query is drawn in from the cut: no farther than `into` from it, so
        // the cut lies that much outside of the area.
        let cut = match self.hatches.values().any(|hatch| hatch.dashes) {
            true => into,
            false => 0.0,
        };
        let [x0, y0, x1, y1] = area;
        let width = 2.0 * into + LineWeight::default().width() * pixel;
        query.region = Region::Rect([x0 - cut, y0 - cut, x1 + cut, y1 + cut]);
        query.tolerance = tolerance;
        query.strokes = StrokeAs::Path;
        query.budget = None;
        query.cancel = cancel.clone();
        let mut found = Middles::default();
        self.geometry
            .edges(&query, &mut |hit: Hit<'_>| {
                if hit.object.visible && hit.part == Part::Stroke {
                    let told = self.told.as_ref();
                    let object = &hit.object.index;
                    let hatch = self.hatches.get(object).copied().unwrap_or_default();
                    if hatch.widest.is_some_and(|widest| widest < width) {
                        return Flow::Continue;
                    }
                    if let Some((pattern, parts)) = told.and_then(|t| t.dashed.get(object)) {
                        for part in parts {
                            let near = [tolerance, pixel * ratio, into];
                            dashes::lay(part, pattern, near, area, &mut found.lines);
                        }
                    } else {
                        let lines = hit.edges.iter();
                        let lines = lines.filter_map(|edge| polyline(edge, hit.tolerance));
                        found.lines.extend(lines.map(|line| match hatch.dashes {
                            true => dashes::shorter(line, into),
                            false => line,
                        }));
                    }
                    if let Some(told) = told {
                        let color = told.colors.get(object).copied();
                        let count = found.lines.len();
                        found.colors.resize(count, color.unwrap_or(usize::MAX));
                        found.objects.resize(count, *object);
                    }
                }
                Flow::Continue
            })
            .map_err(|error| geometry_error(error, cancel))?;
        Ok(found)
    }

    /// The code of the refusal of the query that gives the images' frames their crosses:
    /// the frames are outlined without crosses.
    pub fn crosses_refused(&self) -> Option<&'static str> {
        self.crosses_refused
    }

    /// A mode's outlines within `area` (default user space,
    /// `[x0, y0, x1, y1]`, half-open as the engine's), as polylines in default user space within
    /// `tolerance` points: the fills' edges, the painted strokes' outlines (a
    /// hairline as its center line), the shadings' bounds, and with `images` the images' frames
    /// and the held crosses of those whose cross's box meets `area`, of the objects visible and
    /// counting for `inks` (View's names of the inks shown). No work bound; a stop by `cancel` is
    /// [`DrawError::Canceled`].
    pub fn outlines(
        &self,
        area: [f64; 4],
        tolerance: f64,
        inks: &[&str],
        images: bool,
        cancel: &Cancel,
    ) -> Result<Vec<Vec<[f64; 2]>>, DrawError> {
        let mut query = Query::default();
        query.region = Region::Rect(area);
        query.tolerance = tolerance;
        query.strokes = StrokeAs::Outline;
        query.budget = None;
        query.cancel = cancel.clone();
        let mut found = Vec::new();
        self.geometry
            .edges(&query, &mut |hit: Hit<'_>| {
                let image = matches!(hit.object.kind, Kind::Image | Kind::ImageMask);
                let shown = images || !(image && hit.part == Part::Bounds);
                if shown && !counted(hit.object, hit.part, inks).is_empty() {
                    let lines = hit.edges.iter();
                    found.extend(lines.filter_map(|edge| polyline(edge, hit.tolerance)));
                }
                Flow::Continue
            })
            .map_err(|error| geometry_error(error, cancel))?;
        if images {
            let objects = self.geometry.objects();
            for (index, lines) in &self.crosses {
                let Some(object) = objects.get(*index as usize) else {
                    continue;
                };
                let [x0, y0, x1, y1] = area;
                let [bx0, by0, bx1, by1] = lines_box(lines);
                let meets = bx0 <= x1 && bx1 >= x0 && by0 <= y1 && by1 >= y0;
                if meets && !counted(object, Part::Bounds, inks).is_empty() {
                    found.extend(lines.iter().map(|line| line.to_vec()));
                }
            }
        }
        Ok(found)
    }

    /// The edges within `area` (default user space, `[x0, y0, x1, y1]`, half-open as the
    /// engine's) of the parts that count for `inks`, View's names of the inks shown,
    /// as polylines within `tolerance` points (a curve at its hit's own tolerance, which may be
    /// coarser), each with the indices in `inks` of those it counts by, the strokes as `strokes`
    /// says; without the lines of the patterns of hatches, whose ends would crowd out the corners of the
    /// contour. `budget` is the work left
    /// (the engine's `Query::budget`: the candidates of the page's index, the points flattened
    /// and the polygon operations' points), lessened by this query's; `Ok(None)` where the engine
    /// gave up at it, with nothing left. A `cancel` set ends the query as [`DrawError::Canceled`].
    pub fn edges(
        &self,
        area: [f64; 4],
        tolerance: f64,
        strokes: Strokes,
        inks: &[&str],
        budget: &mut u64,
        cancel: Option<&Cancel>,
    ) -> Result<Option<Vec<PaintedEdge>>, DrawError> {
        let mut query = Query::default();
        if let Some(cancel) = cancel {
            query.cancel = cancel.clone();
        }
        query.region = Region::Rect(area);
        query.tolerance = tolerance;
        query.strokes = match strokes {
            Strokes::Outline => StrokeAs::Outline,
            Strokes::Middle => StrokeAs::Path,
        };
        query.budget = Some(*budget);
        let mut found = Vec::new();
        let answer = self
            .geometry
            .edges(&query, &mut |hit: Hit<'_>| {
                let by = counted(hit.object, hit.part, inks);
                if !by.is_empty() && !self.hatches.contains_key(&hit.object.index) {
                    for edge in &hit.edges {
                        if let Some(points) = polyline(edge, hit.tolerance) {
                            found.push(PaintedEdge {
                                points,
                                inks: by.clone(),
                                object: hit.object.index,
                                stroke: hit.part == Part::Stroke,
                            });
                        }
                    }
                }
                Flow::Continue
            })
            .map_err(|error| geometry_error(error, &query.cancel))?;
        *budget = budget.saturating_sub(answer.work());
        Ok(match answer {
            Answer::GaveUp { .. } => {
                *budget = 0;
                None
            }
            _ => Some(found),
        })
    }
}

/// The places of the layers of `objects` ([`Painted::layer`]): an object is of every group and
/// membership dictionary in its `oc` and of every group such a dictionary names. The box is round the
/// visible ones without the forms' (a form's is its `/BBox`, not what it paints, and its content comes
/// as objects of its own), each cut to `crop` before they are joined, a line or a point staying one.
fn layer_places(objects: &[Object], crop: Option<[f64; 4]>) -> HashMap<[u32; 2], LayerPlace> {
    // The box so far, and whether an object of the layer is visible.
    let mut found: HashMap<[u32; 2], (Option<[f64; 4]>, bool)> = HashMap::new();
    for object in objects {
        let boxed = (object.visible && !matches!(object.kind, Kind::Form))
            .then(|| {
                let [x0, y0, x1, y1] = object.bounds;
                crop.map_or(object.bounds, |[left, bottom, right, top]| {
                    [x0.max(left), y0.max(bottom), x1.min(right), y1.min(top)]
                })
            })
            .filter(|[x0, y0, x1, y1]| x0 <= x1 && y0 <= y1);
        let mut add = |id: [u32; 2]| {
            // A direct dictionary has no number.
            if id == [0, 0] {
                return;
            }
            let (joined, visible) = found.entry(id).or_default();
            *visible |= object.visible;
            if let Some([x0, y0, x1, y1]) = boxed {
                *joined = Some(match *joined {
                    Some([a, b, c, d]) => [a.min(x0), b.min(y0), c.max(x1), d.max(y1)],
                    None => [x0, y0, x1, y1],
                });
            }
        };
        for entry in object.oc.iter() {
            match entry {
                OcEntry::Group { object, .. } => add(*object),
                OcEntry::Membership { object, groups } => {
                    object.iter().copied().for_each(&mut add);
                    groups.iter().for_each(|(group, _)| add(*group));
                }
                _ => {}
            }
        }
    }
    let place = |(joined, visible): (Option<[f64; 4]>, bool)| match joined {
        Some(at) => Some(LayerPlace::At(at)),
        None => (!visible).then_some(LayerPlace::Hidden),
    };
    (found.into_iter())
        .filter_map(|(id, of)| Some((id, place(of)?)))
        .collect()
}

/// the indices in `shown` of the inks the part of
/// `object` counts by; none for an object hidden by the layers or a form's box.
fn counted(object: &Object, part: Part, shown: &[&str]) -> Vec<usize> {
    let paint = match part {
        _ if !object.visible || matches!(object.kind, Kind::Form) => None,
        Part::Fill | Part::Bounds => object.fill.as_ref(),
        Part::Stroke => object.stroke.as_ref(),
        _ => None,
    };
    paint
        .map(|paint| counts_by(paint, shown))
        .unwrap_or_default()
}

/// the crosses of the frames of the page's visible images and image masks, by
/// one query of their frames' whole rings over the box of their bounds grown by a point, at the
/// engine's default tolerance, unbounded, stopped by `cancel`. None on a page without an image.
fn frames(geometry: &PageGeometry, cancel: &Cancel) -> Result<Vec<(u32, Cross)>, DrawError> {
    let mut query = Query::default();
    query.parts.fill = false;
    query.parts.stroke = false;
    frames_by(geometry, query, cancel)
}

/// [`frames`] by `query`, whose parts alone are the caller's.
fn frames_by(
    geometry: &PageGeometry,
    mut query: Query,
    cancel: &Cancel,
) -> Result<Vec<(u32, Cross)>, DrawError> {
    let image = |object: &&Object| {
        object.visible
            && matches!(object.kind, Kind::Image | Kind::ImageMask)
            && object.bounds[0] <= object.bounds[2]
            && object.bounds[1] <= object.bounds[3]
    };
    let images: Vec<&Object> = geometry.objects().iter().filter(image).collect();
    if images.is_empty() {
        return Ok(Vec::new());
    }
    let [x0, y0, x1, y1] = (images.iter()).fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |[x0, y0, x1, y1], object| {
            let [a, b, c, d] = object.bounds;
            [x0.min(a), y0.min(b), x1.max(c), y1.max(d)]
        },
    );
    query.region = Region::Rect([x0 - 1.0, y0 - 1.0, x1 + 1.0, y1 + 1.0]);
    query.budget = None;
    query.cancel = cancel.clone();
    let mut rings: Vec<(u32, Vec<Vec<[f64; 2]>>)> = Vec::new();
    geometry
        .edges(&query, &mut |hit: Hit<'_>| {
            let object = hit.object;
            if hit.part == Part::Bounds && image(&object) {
                let found = hit.edges.iter();
                let found = found.filter_map(|edge| polyline(edge, hit.tolerance));
                match rings.iter_mut().find(|(index, _)| *index == object.index) {
                    Some((_, held)) => held.extend(found),
                    None => rings.push((object.index, found.collect())),
                }
            }
            Flow::Continue
        })
        .map_err(|error| geometry_error(error, cancel))?;
    Ok((rings.into_iter())
        .map(|(index, rings)| (index, cross(&rings)))
        .filter(|(_, lines)| !lines.is_empty())
        .collect())
}

/// the cross of a frame given as its rings (closed polylines). One convex ring
/// of four corners, after dropping each point within [`COLLINEAR`] of the line through its
/// neighbors: its two diagonals, corner to corner. Any other frame: the two diagonals of its
/// rings' box, kept only inside the frame, the parts between consecutive crossings with the rings
/// whose midpoint is inside by the even-odd rule.
pub(crate) fn cross(rings: &[Vec<[f64; 2]>]) -> Cross {
    let rings: Vec<&[[f64; 2]]> = (rings.iter())
        .map(|ring| match ring.split_last() {
            Some((last, rest)) if rest.first() == Some(last) => rest,
            _ => ring.as_slice(),
        })
        .filter(|ring| ring.len() >= 3)
        .collect();
    if let [ring] = rings.as_slice() {
        let found = corners(ring);
        if let [a, b, c, d] = found.as_slice()
            && convex(&[*a, *b, *c, *d])
        {
            return vec![[*a, *c], [*b, *d]];
        }
    }
    let all = rings.iter().flat_map(|ring| ring.iter());
    let [x0, y0, x1, y1] = all.fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |[x0, y0, x1, y1], [x, y]| [x0.min(*x), y0.min(*y), x1.max(*x), y1.max(*y)],
    );
    if !(x0 < x1 && y0 < y1) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for [a, b] in [[[x0, y0], [x1, y1]], [[x0, y1], [x1, y0]]] {
        let at = |t: f64| [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
        let mut cuts = vec![0.0, 1.0];
        for ring in &rings {
            cuts.extend(sides(ring).filter_map(|(p, q)| crossing(a, b, p, q)));
        }
        cuts.sort_by(f64::total_cmp);
        cuts.dedup_by(|one, two| (*one - *two).abs() < 1e-9);
        let mut kept: Option<[f64; 2]> = None;
        for pair in cuts.windows(2) {
            let &[from, to] = pair else {
                continue;
            };
            if inside(&rings, at((from + to) / 2.0)) {
                kept = Some(match kept {
                    Some([start, end]) if end == from => [start, to],
                    Some([start, end]) => {
                        out.push([at(start), at(end)]);
                        [from, to]
                    }
                    None => [from, to],
                });
            }
        }
        if let Some([start, end]) = kept {
            out.push([at(start), at(end)]);
        }
    }
    out
}

/// The corners of a ring without its closing point: each point within [`COLLINEAR`] of the line
/// through its neighbors dropped, the neighbors being those left.
fn corners(ring: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let mut out: Vec<[f64; 2]> = Vec::with_capacity(ring.len());
    for point in ring {
        while let [.., before, last] = out.as_slice()
            && off_line(*last, *before, *point) < COLLINEAR
        {
            out.pop();
        }
        out.push(*point);
    }
    while let [first, second, _, ..] = out.as_slice() {
        let (first, second) = (*first, *second);
        let [.., before, last] = out.as_slice() else {
            break;
        };
        if off_line(*last, *before, first) < COLLINEAR {
            out.pop();
        } else if off_line(first, *last, second) < COLLINEAR {
            out.remove(0);
        } else {
            break;
        }
    }
    out
}

/// The sides of a ring without its closing point, the last one back to the first point.
fn sides(ring: &[[f64; 2]]) -> impl Iterator<Item = ([f64; 2], [f64; 2])> + '_ {
    let next = ring.iter().cycle().skip(1);
    ring.iter().zip(next).map(|(p, q)| (*p, *q))
}

/// The distance of `point` from the line through `a` and `b` (from `a` where they meet).
fn off_line(point: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length = dx.hypot(dy);
    let (px, py) = (point[0] - a[0], point[1] - a[1]);
    if length < 1e-12 {
        return px.hypot(py);
    }
    (dx * py - dy * px).abs() / length
}

/// Four corners turning one way, none straight.
fn convex(corners: &[[f64; 2]; 4]) -> bool {
    let after = corners.iter().cycle().skip(2);
    let turns = sides(corners)
        .zip(after)
        .map(|((a, b), c)| (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]));
    let turns: Vec<f64> = turns.collect();
    turns.iter().all(|turn| *turn > 0.0) || turns.iter().all(|turn| *turn < 0.0)
}

/// Where the segment `a`–`b` crosses the segment `p`–`q`, as the parameter along `a`–`b`; none
/// where they are parallel or miss.
fn crossing(a: [f64; 2], b: [f64; 2], p: [f64; 2], q: [f64; 2]) -> Option<f64> {
    let (rx, ry) = (b[0] - a[0], b[1] - a[1]);
    let (sx, sy) = (q[0] - p[0], q[1] - p[1]);
    let denominator = rx * sy - ry * sx;
    if denominator.abs() < 1e-12 {
        return None;
    }
    let (wx, wy) = (p[0] - a[0], p[1] - a[1]);
    let t = (wx * sy - wy * sx) / denominator;
    let u = (wx * ry - wy * rx) / denominator;
    let near = -1e-9..=1.0 + 1e-9;
    (near.contains(&t) && near.contains(&u)).then_some(t.clamp(0.0, 1.0))
}

/// Inside the rings by the even-odd rule.
pub(crate) fn inside(rings: &[&[[f64; 2]]], [x, y]: [f64; 2]) -> bool {
    let mut odd = false;
    for ring in rings {
        for (p, q) in sides(ring) {
            if (p[1] > y) != (q[1] > y) {
                let at = p[0] + (y - p[1]) / (q[1] - p[1]) * (q[0] - p[0]);
                if x < at {
                    odd = !odd;
                }
            }
        }
    }
    odd
}

/// The box of a cross's lines, `[x0, y0, x1, y1]`.
fn lines_box(lines: &[[[f64; 2]; 2]]) -> [f64; 4] {
    let points = lines.iter().flat_map(|line| line.iter());
    points.fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |[x0, y0, x1, y1], [x, y]| [x0.min(*x), y0.min(*y), x1.max(*x), y1.max(*y)],
    )
}

/// the indices in `shown` of the inks a paint counts by. An ink of the paint at a tint
/// above 0 or varying; where it reaches none of its inks, all of them; `All` and a paint with no
/// inks, every ink shown.
fn counts_by(paint: &Paint, shown: &[&str]) -> Vec<usize> {
    if paint.inks.is_empty() || paint.inks.iter().any(|ink| ink.name == b"All") {
        return (0..shown.len()).collect();
    }
    let reached: Vec<String> = paint
        .inks
        .iter()
        .filter(|ink| ink.tint.is_none_or(|tint| tint > 0.0))
        .map(|ink| ifpdf_view_document::info::name(&ink.name))
        .collect();
    let names = if reached.is_empty() {
        let all = paint.inks.iter();
        all.map(|ink| ifpdf_view_document::info::name(&ink.name))
            .collect()
    } else {
        reached
    };
    (shown.iter().enumerate())
        .filter(|(_, name)| names.iter().any(|one| one == *name))
        .map(|(index, _)| index)
        .collect()
}

/// An edge as a polyline, a closed one ending at its first point; a subpath of cubics flattened
/// within `tolerance`.
fn polyline(edge: &Edge, tolerance: f64) -> Option<Vec<[f64; 2]>> {
    let closed = |mut points: Vec<[f64; 2]>| {
        if let (Some(first), Some(last)) = (points.first(), points.last())
            && first != last
        {
            points.push(*first);
        }
        points
    };
    match edge {
        Edge::Line {
            points,
            closed: true,
        } => Some(closed(points.clone())),
        Edge::Line { points, .. } | Edge::Hairline { points } => Some(points.clone()),
        Edge::Curves {
            start,
            segments,
            closed: shut,
        } => {
            let mut points = vec![*start];
            let mut from = *start;
            for &[one, two, to] in segments {
                flatten([from, one, two, to], tolerance, &mut points);
                from = to;
            }
            Some(if *shut { closed(points) } else { points })
        }
        _ => None,
    }
}

/// A cubic by Wang's bound: `n = ⌈√(0.75 · L / tolerance)⌉` pieces of equal parameter, `L` the
/// larger length of the control points' two second differences; one piece for a straight side.
/// The points after the first go to `out`.
pub(crate) fn flatten([p0, p1, p2, p3]: [[f64; 2]; 4], tolerance: f64, out: &mut Vec<[f64; 2]>) {
    let second = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
        (a[0] - 2.0 * b[0] + c[0]).hypot(a[1] - 2.0 * b[1] + c[1])
    };
    let most = second(p0, p1, p2).max(second(p1, p2, p3));
    let pieces = (0.75 * most / tolerance).sqrt().ceil().clamp(1.0, 4096.0) as usize;
    for k in 1..=pieces {
        let t = k as f64 / pieces as f64;
        let s = 1.0 - t;
        let (a, b, c, d) = (s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t);
        out.push([
            a * p0[0] + b * p1[0] + c * p2[0] + d * p3[0],
            a * p0[1] + b * p1[1] + c * p2[1] + d * p3[1],
        ]);
    }
}

/// The engine's refusal as View's: stopped where `cancel` is set, else its code.
pub(crate) fn geometry_error(error: ifpdf_geometry::Error, cancel: &Cancel) -> DrawError {
    if canceled(cancel) {
        DrawError::Canceled
    } else {
        refused(error.code(), error)
    }
}

#[cfg(test)]
mod tests {
    use ifpdf_view_document::testing::{
        EDGES_FADES, EDGES_PAGE, EDGES_PANEL, EDGES_PICTURE, EDGES_TURNED, edges_pdf, edges_turn,
    };

    use super::*;

    const INKS: [&str; 4] = ["Cyan", "Magenta", "Yellow", "Black"];

    fn near(a: [f64; 2], b: [f64; 2], within: f64) -> bool {
        (a[0] - b[0]).hypot(a[1] - b[1]) <= within
    }

    /// A polyline of two points joining `a` and `b`, either way.
    fn has_line(lines: &[Vec<[f64; 2]>], a: [f64; 2], b: [f64; 2]) -> bool {
        lines.iter().any(|line| match line.as_slice() {
            [p, q] => {
                (near(*p, a, 0.01) && near(*q, b, 0.01)) || (near(*p, b, 0.01) && near(*q, a, 0.01))
            }
            _ => false,
        })
    }

    /// A closed polyline lying on the boundary of `[x0, y0, x1, y1]` and reaching its four
    /// corners.
    fn has_frame(lines: &[Vec<[f64; 2]>], [x0, y0, x1, y1]: [f64; 4]) -> bool {
        let on = |[x, y]: [f64; 2]| {
            let side =
                (x - x0).abs().min((x - x1).abs()) < 0.01 && (y0 - 0.01..=y1 + 0.01).contains(&y);
            let level =
                (y - y0).abs().min((y - y1).abs()) < 0.01 && (x0 - 0.01..=x1 + 0.01).contains(&x);
            side || level
        };
        let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
        lines.iter().any(|line| {
            line.len() > 4
                && line.iter().all(|point| on(*point))
                && corners
                    .iter()
                    .all(|corner| line.iter().any(|point| near(*point, *corner, 0.01)))
        })
    }

    /// the outlines of `edges_pdf()`'s pages 1 and 2 through the engine.
    #[test]
    fn outlines_of_a_page() {
        let document = Document::open(edges_pdf()).expect("edges_pdf opens");
        let cancel = Cancel::new();
        let one = Painted::new(&document, 1, &LayerChoice::Document, &cancel).expect("page 1");
        assert_eq!(one.crosses_refused(), None);
        let [w, h] = EDGES_PAGE;
        let page = [-1.0, -1.0, w + 1.0, h + 1.0];
        let inner = [60.0, 50.0, 100.0, 60.0];
        let [x0, y0, x1, y1] = EDGES_PICTURE;
        let diagonals = [[[x0, y0], [x1, y1]], [[x0, y1], [x1, y0]]];
        for images in [true, false] {
            let lines = one
                .outlines(page, 0.1, &INKS, images, &cancel)
                .expect("outlines");
            assert_eq!(
                has_frame(&lines, EDGES_PICTURE),
                images,
                "the picture's frame"
            );
            for fade in EDGES_FADES {
                assert!(has_frame(&lines, fade), "the shading's bounds {fade:?}");
            }
            let within = one
                .outlines(inner, 0.1, &INKS, images, &cancel)
                .expect("outlines");
            assert!(!has_frame(&within, EDGES_PICTURE));
            for [a, b] in diagonals {
                assert_eq!(has_line(&lines, a, b), images, "the cross on the page");
                assert_eq!(
                    has_line(&within, a, b),
                    images,
                    "the cross inside the picture"
                );
            }
        }
        // Page 2: page 1 as a form turned; the form's box is never outlined, its contents are.
        let two = Painted::new(&document, 2, &LayerChoice::Document, &cancel).expect("page 2");
        let (size, degrees) = EDGES_TURNED;
        let turn = edges_turn(size, degrees);
        let place = |[x, y]: [f64; 2]| {
            let [a, b, c, d, e, f] = turn;
            [a * x + c * y + e, b * x + d * y + f]
        };
        let page = [-1.0, -1.0, size[0] + 1.0, size[1] + 1.0];
        let lines = two
            .outlines(page, 0.1, &INKS, true, &cancel)
            .expect("outlines");
        let box_corners = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]].map(place);
        let points = || lines.iter().flat_map(|line| line.iter());
        assert!(
            !points().any(|point| box_corners.iter().any(|corner| near(*point, *corner, 1.0))),
            "the form's box"
        );
        let [px0, py0, _, _] = EDGES_PANEL;
        assert!(
            points().any(|point| near(*point, place([px0, py0]), 0.01)),
            "the panel"
        );
        let [a, b, c, d] = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(place);
        assert!(
            has_line(&lines, a, c) && has_line(&lines, b, d),
            "the turned picture's own corners"
        );
        // A cancel already set reaches the engine.
        let set = Cancel::new();
        set.cancel();
        let stopped = one.outlines(page, 0.1, &INKS, true, &set);
        assert!(matches!(stopped, Err(DrawError::Canceled)), "{stopped:?}");
    }

    /// where the layers of `stray_layers_pdf`'s page 1 are. Defects: an object past the
    /// page's edge or a form's `/BBox` stretching the box; a straight hairline dropped (the top edge,
    /// 180, is the line's alone); hidden content framed; a layer named only through a membership
    /// dictionary lost.
    #[test]
    fn the_places_of_the_layers_of_a_page() {
        use ifpdf_view_document::testing::stray_layers_pdf;
        let document = Document::open(stray_layers_pdf()).expect("the file opens");
        let page = Painted::new(&document, 1, &LayerChoice::Document, &Cancel::new());
        let page = page.expect("page 1");
        let at = |sides: [f64; 4]| Some(LayerPlace::At(sides));
        for (object, place) in [
            (5, at([20.0, 20.0, 190.0, 180.0])),
            (6, None),
            (7, Some(LayerPlace::Hidden)),
            (8, at([100.0, 20.0, 120.0, 40.0])),
            (10, Some(LayerPlace::Hidden)),
            (12, at([20.0, 30.0, 35.0, 110.0])),
        ] {
            assert_eq!(page.layer([object, 0]), place, "object {object}");
        }
    }

    /// the cross of frames `edges_pdf()` has not.
    #[test]
    fn the_cross_of_a_frame() {
        // A rectangle turned by 30°, one point on a side between two corners.
        let (sin, cos) = 30f64.to_radians().sin_cos();
        let turn = |[x, y]: [f64; 2]| [10.0 + cos * x - sin * y, 20.0 + sin * x + cos * y];
        let [a, b, c, d] = [[0.0, 0.0], [40.0, 0.0], [40.0, 20.0], [0.0, 20.0]].map(turn);
        let side = turn([40.0, 7.0]);
        let lines = cross(&[vec![a, b, side, c, d, a]]);
        assert_eq!(lines.len(), 2, "{lines:?}");
        let joins = |p: [f64; 2], q: [f64; 2]| {
            lines.iter().any(|[one, two]| {
                (near(*one, p, 1e-9) && near(*two, q, 1e-9))
                    || (near(*one, q, 1e-9) && near(*two, p, 1e-9))
            })
        };
        assert!(joins(a, c) && joins(b, d), "{lines:?}");
        // An L: its box's diagonals cut to the L.
        let l = vec![
            [0.0, 0.0],
            [30.0, 0.0],
            [30.0, 10.0],
            [10.0, 10.0],
            [10.0, 40.0],
            [0.0, 40.0],
            [0.0, 0.0],
        ];
        let lines = cross(std::slice::from_ref(&l));
        assert!(!lines.is_empty());
        let open: &[[f64; 2]] = &l[..l.len() - 1];
        let on_ring = |point: [f64; 2]| {
            (0..open.len()).any(|index| {
                let [p, q] = [open[index], open[(index + 1) % open.len()]];
                let t = ((point[0] - p[0]) * (q[0] - p[0]) + (point[1] - p[1]) * (q[1] - p[1]))
                    / ((q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2));
                let t = t.clamp(0.0, 1.0);
                near(
                    point,
                    [p[0] + t * (q[0] - p[0]), p[1] + t * (q[1] - p[1])],
                    1e-9,
                )
            })
        };
        for [p, q] in &lines {
            let middle = [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0];
            assert!(inside(&[open], middle), "{p:?}–{q:?} leaves the L");
            assert!(on_ring(*p) && on_ring(*q), "{p:?}–{q:?} ends off the ring");
        }
        let box_corner = |point: [f64; 2]| {
            [[0.0, 0.0], [30.0, 40.0], [0.0, 40.0], [30.0, 0.0]]
                .iter()
                .any(|corner| near(point, *corner, 1e-9))
        };
        assert!(
            lines.iter().any(|[p, q]| box_corner(*p) || box_corner(*q)),
            "the box's diagonals"
        );
        // A rectangle with a rectangular hole: nothing of the cross inside the hole.
        let outer = vec![
            [0.0, 0.0],
            [40.0, 0.0],
            [40.0, 40.0],
            [0.0, 40.0],
            [0.0, 0.0],
        ];
        let hole = vec![
            [10.0, 10.0],
            [10.0, 30.0],
            [30.0, 30.0],
            [30.0, 10.0],
            [10.0, 10.0],
        ];
        let lines = cross(&[outer, hole]);
        assert_eq!(lines.len(), 4, "{lines:?}");
        for [p, q] in &lines {
            for t in [0.01, 0.5, 0.99] {
                let [x, y] = [p[0] + t * (q[0] - p[0]), p[1] + t * (q[1] - p[1])];
                assert!(
                    !((10.0..=30.0).contains(&x) && (10.0..=30.0).contains(&y)),
                    "{p:?}–{q:?}"
                );
            }
        }
    }

    /// The Tape and the Gauge measure to a dashed line's path, never to the end of a dash, which the
    /// drawer alone lays.
    #[test]
    fn a_dashed_line_is_measured_whole() {
        let list = "/Properties << /D0 << /Color [0] /Dash [10 10] >> >>";
        let content = "0 w 0 G /IFPDFLine /D0 BDC 10 50 m 90 50 l S EMC";
        let file = crate::dashes::pdf([100, 100], list, content);
        let document = Document::open(file).expect("the file opens");
        let cancel = Cancel::new();
        let painted = Painted::of_lines(
            &document,
            1,
            &LayerChoice::Document,
            &PaintsOut::default(),
            &cancel,
        )
        .expect("the walk");
        let area = [0.0, 0.0, 100.0, 100.0];
        let dashes = painted
            .middles(area, [0.1, 1.0, 0.0], &cancel)
            .expect("dashes");
        // 80 long: 4 periods, the first and the last dash half.
        assert_eq!(dashes.lines.len(), 5);
        let edges = (painted.edges(
            area,
            0.1,
            Strokes::Middle,
            &["Black"],
            &mut { 1 << 20 },
            None,
        ))
        .expect("the edges")
        .expect("within the budget");
        let points: Vec<_> = edges.into_iter().map(|edge| edge.points).collect();
        assert_eq!(points, [[[10.0, 50.0], [90.0, 50.0]]]);
    }

    /// the pieces of a hatch are drawn in for a thick line as if each were whole, wherever the
    /// area asked for cuts them. Defect: a mark along the edge of a tile where the pattern has a gap.
    #[test]
    fn a_piece_is_drawn_in_alike_in_every_area() {
        let list = "/Properties << /D0 << /Color [0] >> /H0 << /Dashes true >> >>";
        // Pieces of 8 from 10 on, with gaps of 4.
        let pieces: String = (0..6)
            .map(|i| format!("{} 50 m {} 50 l ", 10 + 12 * i, 18 + 12 * i))
            .collect();
        let content = format!("0 w 0 G /IFPDFHatch /H0 BDC /IFPDFLine /D0 BDC {pieces}S EMC EMC");
        let file = crate::dashes::pdf([100, 100], list, &content);
        let document = Document::open(file).expect("the file opens");
        let cancel = Cancel::new();
        let painted = Painted::of_lines(
            &document,
            1,
            &LayerChoice::Document,
            &PaintsOut::default(),
            &cancel,
        )
        .expect("the walk");
        // Of the width 8 at a pixel to a point.
        let into = (8.0 - 1.25) / 2.0;
        // 4 before the end of the second piece, 2 past the beginning of the fifth.
        let area = [26.0, 40.0, 60.0, 60.0];
        let within = |asked: [f64; 4]| -> Vec<[f64; 2]> {
            let found = painted.middles(asked, [0.1, 1.0, into], &cancel);
            let ends = found.expect("the pieces").lines.into_iter().map(|line| {
                let [first, last] = [line[0], line[line.len() - 1]];
                [first[0].max(area[0]), last[0].min(area[2])]
            });
            ends.filter(|[from, to]| from <= to).collect()
        };
        let whole = within([0.0, 0.0, 100.0, 100.0]);
        let expected = [[22.0, 30.0], [34.0, 42.0], [46.0, 54.0]]
            .map(|[from, to]| [f64::max(from + into, area[0]), to - into]);
        for found in [whole, within(area)] {
            let near = found.len() == expected.len()
                && (found.iter().flatten().zip(expected.iter().flatten()))
                    .all(|(a, b)| (a - b).abs() < 1e-6);
            assert!(near, "{found:?} for {expected:?}");
        }
    }

    /// a query of the strokes alone, or of the frames alone, answers as one of all the parts
    /// does: on a page of fills, strokes, shadings and images, and on one that tells its lines.
    #[test]
    fn the_parts_left_out_change_no_answer() {
        let cancel = Cancel::new();
        let layers = LayerChoice::Document;
        let list = "/Properties << /D0 << /Color [0] /Dash [10 10] >> /H0 << /Dashes true >> >>";
        let content = "0 0 0 0.5 k 5 5 90 60 re f 0 w 0 G \
                       /IFPDFLine /D0 BDC 10 50 m 90 50 l S EMC \
                       /IFPDFHatch /H0 BDC 10 30 m 18 30 l 22 30 m 30 30 l S EMC \
                       1 0 0 0 k 20 70 30 20 re B";
        let lines = crate::dashes::pdf([100, 100], list, content);
        let mut crosses = 0;
        for pdf in [edges_pdf(), lines] {
            let document = Document::open(pdf).expect("the file opens");
            for page in 1..=document.page_count() {
                let painted =
                    Painted::of_lines(&document, page, &layers, &PaintsOut::default(), &cancel)
                        .expect("the walk");
                let area = [0.0, 0.0, 1000.0, 1000.0];
                let near = [0.1, 1.0, 1.0];
                let told = |found: Result<Middles, DrawError>| {
                    let found = found.expect("the paths");
                    (found.lines, found.colors, found.objects)
                };
                let alone = told(painted.middles(area, near, &cancel));
                let all = told(painted.middles_by(Query::default(), area, (near, 1.0), &cancel));
                assert_eq!(alone, all, "page {page}");
                assert!(!alone.0.is_empty(), "page {page}: no path");
                let alone = frames(&painted.geometry, &cancel).expect("the frames");
                let all = frames_by(&painted.geometry, Query::default(), &cancel);
                assert_eq!(alone, all.expect("the frames"), "page {page}");
                crosses += alone.len();
            }
        }
        assert!(crosses > 0, "no image");
    }

    /// Whether the ground is one rectangle is asked in the walk, where a stop ends it, and never by the
    /// tiles.
    #[test]
    fn the_ground_is_asked_once_and_stops() {
        let content = "0 0 0 1 k 0 0 96 96 re f 0 0 0 1 K 1 w 10 80 m 86 80 l S";
        let document =
            Document::open(crate::dashes::pdf([96; 2], "", content)).expect("the page opens");
        let layers = LayerChoice::Document;
        let walk = Painted::of_lines(&document, 1, &layers, &PaintsOut::default(), &Cancel::new());
        let mut painted = walk.expect("the walk");
        for _ in 0..3 {
            let black = (String::from("Black"), 255);
            assert!(painted.ground().contains(&black), "{:?}", painted.ground());
        }
        assert_eq!(*painted.asked.get_mut(), 1);
        let stop = Cancel::new();
        stop.cancel();
        let told = painted.lines_told(&document, Some([0.0, 0.0, 96.0, 96.0]), &stop);
        assert!(matches!(told, Err((None, DrawError::Canceled))), "{told:?}");
    }

    /// a ground as large as the crop box is the page's ground with the media box shown
    /// too, so the same objects are told as lines.
    #[test]
    fn a_page_shown_whole_keeps_its_lines() {
        let content = "0 0 0 0 k 10 10 76 76 re f 0 0 0 1 K 1 w \
                       /IFPDFLine /D0 BDC 20 70 m 70 70 l S 20 30 m 70 40 l S EMC";
        let resources = "/Properties << /D0 << /Color [1 0 0] >> >>";
        let media = "/MediaBox [0 0 96 96]";
        let pdf = ifpdf_view_document::testing::boxed_pages_pdf(&[(
            format!("{media} /CropBox [10 10 86 86]"),
            format!("<< {resources} >>"),
            content.as_bytes().to_vec(),
        )]);
        let file = Document::open(pdf).expect("the page opens");
        let whole = file.by_media(true);
        let told = [&file, &whole].map(|document| {
            let layers = LayerChoice::Document;
            let walk =
                Painted::of_lines(document, 1, &layers, &PaintsOut::default(), &Cancel::new())
                    .expect("the walk");
            assert!(!walk.left_to_engine());
            let told = walk.told.expect("its lines");
            let mut lines: Vec<_> = told.colors.into_iter().collect();
            lines.sort_unstable();
            (lines, told.samples)
        });
        let [of_file, of_whole] = told;
        assert_eq!(of_file.0.len(), 2);
        assert_eq!(of_whole, of_file);
    }



    #[test]
    fn a_page_without_some_of_its_objects() {
        use crate::testing::{covered_page, paint_names};
        let document = Document::open(covered_page()).expect("the page opens");
        let names = paint_names(&document, 1);
        let [_, rectangle, _, cover] = names.as_slice() else {
            panic!("four objects: {names:?}")
        };
        let hidden = [rectangle, cover].map(Clone::clone).into_iter().collect();
        let hidden = PaintsOut::new(1, hidden);
        let (layers, cancel) = (LayerChoice::Document, Cancel::new());
        let kept = crate::Kept::with_cut_pages(&document, crate::KEPT_BYTES, crate::CUT_PAGE_BYTES);

        let left = kept
            .walk(&document, 1, &layers, &hidden, &cancel)
            .expect("the walk");
        let whole = kept
            .walk_of_any_layers(&document, 1, &layers, &cancel)
            .expect("the walk");
        // Where the edges by the rectangle's left side stand.
        let sides = |walk: &Painted| {
            let area = [15.0, 45.0, 25.0, 55.0];
            let mut budget = u64::MAX;
            let edges = walk.edges(area, 0.01, Strokes::Outline, &["Black"], &mut budget, None);
            let edges = edges.expect("the edges").expect("all of them");
            let mut at: Vec<i64> = (edges.iter())
                .flat_map(|edge| &edge.points)
                .map(|point| (point[0] * 10.0).round() as i64)
                .collect();
            at.sort_unstable();
            at.dedup();
            at
        };
        assert_eq!(sides(&left), [185, 215], "the rule's");
        assert_eq!(sides(&whole), [185, 195, 205, 215], "the rectangle's too");
        let widths = |walk: &Painted| {
            let widths = walk.widths(&document, 1, &cancel).expect("a walk");
            let widths = widths.expect("the strokes are the geometry's");
            let objects = walk.engine().objects().iter();
            objects
                .filter_map(|object| widths.of(object.index))
                .collect::<Vec<_>>()
        };
        assert_eq!((widths(&left), widths(&whole)), (vec![3.0], vec![3.0, 1.0]));

        let words =
            |letters: Result<crate::Letters, DrawError>| letters.expect("a list").runs.len();
        let shown = crate::Letters::without(&document, 1, &layers, &hidden, &cancel);
        let covered = crate::Letters::new(&document, 1, &layers, &cancel);
        assert_eq!((words(shown), words(covered)), (1, 0));
    }
}
