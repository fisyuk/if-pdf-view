//! A picture as a window shows it: what it holds, what the person does with it, the size of its place.

use std::sync::Arc;

use ifpdf_view_extension::Image;

use crate::content::Text;
use crate::input::Button;

/// A picture as a panel shows it (`Content::Picture`).
#[derive(Clone, Debug, PartialEq)]
pub struct PanelPicture {
    pub panel: String,
    /// The picture's own, once a panel.
    pub id: String,
    /// The image fills its place whatever its sides; none: the background alone.
    pub image: Option<Arc<Image>>,
    /// The place's height over its width in a section, 0.1 to 4.
    pub ratio: f64,
    /// What a screen reader says.
    pub name: Text,
}

/// An act on a picture. Places in display pixels are from the picture's top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PictureDo {
    /// Once placed and at each change: display pixels, the display's scale, the color the widget
    /// itself paints behind the picture. An image of other sides is stretched to the whole place,
    /// across and down apart.
    Size {
        size: [u32; 2],
        scale: f64,
        behind: [u8; 3],
    },
    /// The step since the last one, logical pixels; Shift as it was at the press.
    Drag {
        step: [f64; 2],
        /// Where the button went down, display pixels: given with the first step of a press alone,
        /// so it also says that a drag begins. That step holds the whole way from there.
        from: Option<[f64; 2]>,
        button: Button,
        shift: bool,
    },
    /// Display pixels; a press let go within 3 logical pixels.
    Click {
        at: [f64; 2],
        button: Button,
        shift: bool,
    },
    /// Display pixels.
    Double { at: [f64; 2] },
    /// Logical pixels, above 0 for the wheel turned up (what is under it moves down); the place as
    /// a share of the picture's sides.
    Wheel { by: f64, at: [f64; 2] },
    /// The factor's change, 0 for none; the place as a share of the picture's sides.
    Pinch { by: f64, at: [f64; 2] },
}

/// The size last given of a picture's place ([`PictureDo::Size`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PictureSize {
    pub size: [u32; 2],
    pub scale: f64,
    pub behind: [u8; 3],
    /// Of the panel's own window, not of its section or drawer.
    pub own_window: bool,
}
