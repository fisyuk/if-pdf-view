//! The screenings per page and per ink:
//! for each page, each listed ink painted there and the distinct labels of the halftones
//! it is painted under, from the engine's `Data::screening` (`Screening::Pages`).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crate::info::{ComponentHalftone, HalftoneData, ScreenData, SpotFunction, Tree};

/// The key of the known editor's private extension dictionary in a type 1 halftone dictionary.
///
pub(crate) const EXTENSION: &str = "Esko_ExtHT";
/// The dot name entry of that dictionary: the dot the user set, a name.
pub(crate) const DOT_NAME: &str = "DotName";

/// The names of an array of spot functions a dot's text has at most.
const NAMES_MAX: usize = 8;
/// The characters of a dot's text at most, the "…" of a cut one among them.
const DOT_MAX: usize = 120;

/// A screen's dot as the file sets it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dot {
    /// A name exactly as written: the private dot name, a predefined spot function, or an
    /// array of them joined with "/"; cut to a bound, then ending with "…".
    Name(Arc<str>),
    /// A spot function given as a function.
    Function,
}

/// One screening an ink is painted under. Rulings are kept to one decimal and angles to two, so
/// labels equal after rounding are equal.
#[derive(Clone, Debug, PartialEq)]
pub enum ScreenLabel {
    /// The device's screen: no `/HT`, or `/HT /Default`.
    Default,
    /// A type 1 screen: the ruling in lines per inch, the angle in degrees, the dot where the
    /// file sets it explicitly.
    Lines {
        ruling: f64,
        angle: f64,
        dot: Option<Dot>,
    },
    /// A threshold array (types 6, 10 and 16).
    Threshold,
    /// Another halftone type.
    Type(u32),
    /// A halftone whose screen cannot be read (no type, a type 1 missing an entry, a type 5
    /// with no component for the ink).
    Unread,
}

/// Per page (from 1), per listed ink painted there, its labels: the default first, then in the
/// engine's order (first use).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Screens {
    pub pages: BTreeMap<u32, BTreeMap<String, Vec<ScreenLabel>>>,
}

impl Screens {
    /// The labels of `ink` on `page`, empty where it is not painted.
    pub fn labels(&self, page: u32, ink: &str) -> &[ScreenLabel] {
        self.pages
            .get(&page)
            .and_then(|inks| inks.get(ink))
            .map_or(&[], Vec::as_slice)
    }

    /// Adds `label` to `ink` on `page` unless an equal one is there.
    pub fn add(&mut self, page: u32, ink: &str, label: ScreenLabel) {
        let labels = self
            .pages
            .entry(page)
            .or_default()
            .entry(ink.to_string())
            .or_default();
        if !labels.contains(&label) {
            labels.push(label);
        }
    }
}

/// The screenings of `screening` for the inks named in `listed`.
pub(crate) fn read(screening: Option<&[ScreenData]>, listed: &[&str]) -> Screens {
    let mut screens = Screens::default();
    for screen in screening.unwrap_or(&[]) {
        // Made once a halftone, of type 5 once a component: a file has as many inks and pages under
        // one as it likes.
        let mut labels = HashMap::new();
        for page in &screen.pages {
            for ink in &page.inks {
                if !listed.contains(&ink.name.as_str()) {
                    continue;
                }
                let component =
                    (ink.component.as_deref()).filter(|_| screen.halftone.halftone_type == Some(5));
                let label = (labels.entry(component)).or_insert_with(|| label(screen, component));
                screens.add(page.page, &ink.name, label.clone());
            }
        }
    }
    screens
}

/// The label of an ink under `screen`, screened by the type 5 key `component` where there is one.
fn label(screen: &ScreenData, component: Option<&str>) -> ScreenLabel {
    let halftone: &HalftoneData = &screen.halftone;
    if halftone.default {
        return ScreenLabel::Default;
    }
    let root = screen.tree.as_ref().and_then(entries);
    match halftone.halftone_type {
        Some(5) => {
            let Some(key) = component else {
                return ScreenLabel::Unread;
            };
            let Some(found) = halftone
                .components
                .iter()
                .find(|entry| entry.colorant == key)
            else {
                return ScreenLabel::Unread;
            };
            let own = root.and_then(|root| get(root, key)).and_then(entries);
            typed(&found.halftone, own)
        }
        _ => typed(
            &ComponentHalftone {
                halftone_type: halftone.halftone_type,
                frequency: halftone.frequency,
                angle: halftone.angle,
                spot_function: halftone.spot_function.clone(),
                transfer: halftone.transfer,
            },
            root,
        ),
    }
}

/// A halftone of one type read by that type; `dict` its dictionary's entries in the raw tree.
fn typed(halftone: &ComponentHalftone, dict: Option<&[(String, Tree)]>) -> ScreenLabel {
    match halftone.halftone_type {
        Some(1) => {
            let (Some(ruling), Some(angle)) = (halftone.frequency, halftone.angle) else {
                return ScreenLabel::Unread;
            };
            if !ruling.is_finite() || !angle.is_finite() {
                return ScreenLabel::Unread;
            }
            let extension = dict.and_then(|dict| get(dict, EXTENSION));
            let dot = match extension {
                // The private extension: its dot name, else none; the standard spot function is
                // a stand-in there.
                Some(extension) => entries(extension)
                    .and_then(|entries| get(entries, DOT_NAME))
                    .and_then(|name| match name {
                        Tree::Name(name) => Some(dot(std::slice::from_ref(name))),
                        _ => None,
                    }),
                None => halftone.spot_function.as_ref().map(|spot| match spot {
                    SpotFunction::Name(name) => dot(std::slice::from_ref(name)),
                    SpotFunction::Names(names) => dot(names),
                    SpotFunction::Function => Dot::Function,
                }),
            };
            ScreenLabel::Lines {
                ruling: (ruling * 10.0).round() / 10.0,
                angle: (angle * 100.0).round() / 100.0,
                dot,
            }
        }
        Some(6 | 10 | 16) => ScreenLabel::Threshold,
        Some(other) => ScreenLabel::Type(other),
        None => ScreenLabel::Unread,
    }
}

/// The dot of `names` joined with "/", its text built no further than its bound.
fn dot(names: &[String]) -> Dot {
    let more = if names.len() > NAMES_MAX { "/…" } else { "" };
    let mut chars = (names.iter().take(NAMES_MAX).enumerate())
        .flat_map(|(at, name)| (at > 0).then_some('/').into_iter().chain(name.chars()))
        .chain(more.chars());
    let mut text: String = chars.by_ref().take(DOT_MAX).collect();
    if chars.next().is_some() {
        text.pop();
        text.push('…');
    }
    Dot::Name(text.into())
}

/// The entries of a dictionary or a stream's dictionary.
fn entries(tree: &Tree) -> Option<&[(String, Tree)]> {
    match tree {
        Tree::Dict(entries) | Tree::Stream(entries) => Some(entries),
        _ => None,
    }
}

/// The value of `key` among `entries`.
fn get<'a>(entries: &'a [(String, Tree)], key: &str) -> Option<&'a Tree> {
    entries
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value)
}

#[cfg(test)]
mod tests {
    use ifpdf_host::Cancel;

    use super::*;
    use crate::Document;
    use crate::info::{InkScreen, ScreenPage};
    use crate::testing::screens_pdf;

    fn lines(ruling: f64, angle: f64, dot: Option<&str>) -> ScreenLabel {
        ScreenLabel::Lines {
            ruling,
            angle,
            dot: dot.map(|name| Dot::Name(name.into())),
        }
    }

    /// the labels per page and ink, each halftone read by its own type.
    #[test]
    fn the_screenings() {
        let info = Document::open(screens_pdf())
            .expect("screens_pdf opens")
            .info(&Cancel::new());
        assert!(info.report.is_ok(), "{:?}", info.report);
        let screens = info.screens();
        let xr1 = Some("XR1");
        assert_eq!(
            screens.labels(1, "Cyan"),
            [
                ScreenLabel::Default,
                lines(120.0, 15.0, xr1),
                lines(120.0, 22.5, xr1)
            ]
        );
        for ink in ["Magenta", "Yellow", "Black"] {
            assert_eq!(
                screens.labels(1, ink),
                [ScreenLabel::Default, lines(120.0, 45.0, xr1)],
                "{ink}"
            );
        }
        assert_eq!(screens.labels(1, "Green"), [lines(150.0, 45.0, Some("C"))]);
        assert_eq!(screens.labels(1, "Gold"), [ScreenLabel::Threshold]);
        assert_eq!(
            screens.labels(1, "Silver"),
            [lines(133.3, 7.5, Some("Round"))]
        );
        assert_eq!(screens.labels(1, "Tin"), [lines(120.0, 45.0, None)]);
        assert_eq!(
            screens.labels(1, "Lead"),
            [ScreenLabel::Lines {
                ruling: 100.0,
                angle: 0.0,
                dot: Some(Dot::Function)
            }]
        );
        assert_eq!(screens.labels(1, "Copper"), [ScreenLabel::Unread]);
        assert_eq!(screens.labels(1, "Zinc"), [ScreenLabel::Threshold]);
        let page2 = screens.pages.get(&2).expect("page 2");
        assert_eq!(page2.len(), 4, "{page2:?}");
        assert!(
            page2
                .values()
                .all(|labels| labels == &[ScreenLabel::Default])
        );
    }

    /// A dot's text is bounded and made once a halftone, whatever the file has in it: of an array
    /// of 10,000 names, of a name of 10,000 characters, set as the standard says and in the private
    /// extension.
    #[test]
    fn a_dots_text_is_bounded_and_shared() {
        let long = "x".repeat(10_000);
        let read = |spot: Option<SpotFunction>, tree: Option<Tree>| {
            let ink = |name: &str| InkScreen {
                name: name.to_string(),
                component: None,
            };
            let page = |page| ScreenPage {
                page,
                inks: vec![ink("Cyan"), ink("Black")],
                placed: None,
            };
            let screen = ScreenData {
                halftone: HalftoneData {
                    default: false,
                    halftone_type: Some(1),
                    frequency: Some(100.0),
                    angle: Some(45.0),
                    spot_function: spot,
                    transfer: None,
                    components: Vec::new(),
                },
                objects: Vec::new(),
                tree,
                pages: vec![page(1), page(2)],
            };
            let screens = super::read(Some(&[screen]), &["Cyan", "Black"]);
            let dots = [(1, "Cyan"), (1, "Black"), (2, "Cyan"), (2, "Black")].map(|(page, ink)| {
                match screens.labels(page, ink) {
                    [
                        ScreenLabel::Lines {
                            dot: Some(Dot::Name(name)),
                            ..
                        },
                    ] => Arc::clone(name),
                    other => panic!("{other:?}"),
                }
            });
            assert!(dots.iter().all(|dot| Arc::ptr_eq(dot, &dots[0])));
            dots[0].to_string()
        };
        let names = |name: &str, count| vec![name.to_string(); count];
        let of = |names| read(Some(SpotFunction::Names(names)), None);
        assert_eq!(of(names("Round", 8)), names("Round", 8).join("/"));
        assert_eq!(
            of(names("Round", 10_000)),
            names("Round", 8).join("/") + "/…"
        );
        let cut = "x".repeat(DOT_MAX - 1) + "…";
        assert_eq!(of(names(&long, 10_000)), cut);
        assert_eq!(read(Some(SpotFunction::Name(long.clone())), None), cut);
        let own = vec![(DOT_NAME.to_string(), Tree::Name(long))];
        let own = Tree::Dict(vec![(EXTENSION.to_string(), Tree::Dict(own))]);
        assert_eq!(read(None, Some(own)), cut);
    }
}
