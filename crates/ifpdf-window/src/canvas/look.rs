//! What the names of a canvas's look stand for:
//! a table to [`ifpdf_ui::look`], and no number of its own.

use std::cell::RefCell;

use ifpdf_ui::elided::lay_text;
use ifpdf_ui::look::{self, color as colors, size as sizes};
use ifpdf_view_extension::canvas::{ColorName, Look, Paint, SizeName, State, TextRole};
use masonry::core::{BrushIndex, StyleSet};
use masonry::parley::{FontContext, Layout, LayoutContext};
use masonry::peniko::Color;

/// The colors of a canvas by what it stands in, whose ground is its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Colors {
    Panel,
    OwnWindow,
    /// Over the page: the gray round it.
    Page,
}

impl Colors {
    pub(super) fn of(self, name: ColorName) -> Color {
        match name {
            ColorName::Ground => match self {
                Colors::Panel => colors::GROUND,
                Colors::OwnWindow => colors::WINDOW,
                Colors::Page => colors::page::GROUND,
            },
            ColorName::Tile => colors::TILE,
            ColorName::Line => colors::HAIRLINE,
            ColorName::Border => colors::BORDER,
            ColorName::Secondary => colors::SECONDARY,
            ColorName::Off => colors::TEXT_OFF,
            ColorName::Ink => colors::INK,
            ColorName::Chosen => colors::CHOSEN,
            ColorName::OnChosen => colors::ON_CHOSEN,
            ColorName::Current => colors::CURRENT,
            ColorName::OnCurrent => colors::ON_CURRENT,
            ColorName::Warning => colors::WARNING,
            ColorName::Wrong => colors::WRONG,
            ColorName::Guide => colors::GUIDE,
            // `Text`, and a name this table lacks.
            _ => colors::TEXT,
        }
    }

    pub(super) fn paint(self, paint: Paint) -> Color {
        match paint {
            Paint::Look(name) => self.of(name),
            Paint::Data([r, g, b, a]) => Color::from_rgba8(r, g, b, a),
            _ => colors::TEXT,
        }
    }
}

pub(super) fn size(name: SizeName) -> f64 {
    match name {
        SizeName::Row => sizes::ROW,
        SizeName::Gap => sizes::GAP,
        SizeName::GapSmall => sizes::GAP_SMALL,
        SizeName::Margin => sizes::PANEL_MARGIN,
        SizeName::Icon => sizes::ICON,
        SizeName::Corners => sizes::CORNERS,
        SizeName::Strong => sizes::STRONG,
        // `Hair`, and a name this table lacks.
        _ => sizes::LINE.get(),
    }
}

/// The ground of a row in `state`; none where it has none of its own.
pub(super) fn row(state: State) -> Option<Color> {
    match state {
        State::Over | State::Pressed => Some(colors::ROW_HOVER),
        State::Chosen => Some(colors::CHOSEN),
        _ => None,
    }
}

type Shapers<'a> = (&'a mut FontContext, &'a mut LayoutContext<BrushIndex>);

/// A text in the face and the weight of the panels, whose headings are larger and no bolder.
pub(super) fn lay((font, layout): Shapers<'_>, role: TextRole, text: &str) -> Layout<BrushIndex> {
    let mut styles = StyleSet::new(match role {
        TextRole::Caption => sizes::TEXT_SMALL,
        TextRole::Heading => sizes::HEAD,
        TextRole::Title => sizes::TITLE,
        _ => sizes::TEXT,
    });
    look::text_styles(&mut styles);
    lay_text(font, layout, &styles, text, None)
}

/// What measures a text: the toolkit's, or where a widget goes, which has none at hand, one of its own.
/// The program registers no font, so they are the same.
pub(super) enum Fonts<'a> {
    Toolkit(Shapers<'a>),
    Own(Option<Box<(FontContext, LayoutContext<BrushIndex>)>>),
}

impl Fonts<'_> {
    fn shapers(&mut self) -> Shapers<'_> {
        match self {
            Fonts::Toolkit((font, layout)) => (font, layout),
            Fonts::Own(own) => {
                let (font, layout) = &mut **own.get_or_insert_default();
                (font, layout)
            }
        }
    }
}

/// The look as a part asks it.
pub(super) struct Looks<'a> {
    pub(super) colors: Colors,
    pub(super) fonts: RefCell<Fonts<'a>>,
}

impl Look for Looks<'_> {
    fn size(&self, of: SizeName) -> f64 {
        size(of)
    }

    fn text(&self, role: TextRole, text: &str) -> [f64; 2] {
        let laid = lay(self.fonts.borrow_mut().shapers(), role, text);
        [laid.width(), laid.height()].map(f64::from)
    }

    fn rgba(&self, color: ColorName) -> [u8; 4] {
        self.colors.of(color).to_rgba8().to_u8_array()
    }
}
