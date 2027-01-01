//! Where two pages differ, by ink, pixel by pixel: where the second page lies on the first, and the zones with what
//! differs in them. Plain calculation on plates that the caller draws: no window, session, thread or file.
//!
//! - A [`Sheet`] tells of a page as drawn; its plates come in [`Tile`]s of [`TILE`] pixels and are kept packed in a
//!   [`Kept`].
//! - [`find_place`] places the second page: by the trim boxes ([`by_trim`]) and the picture ([`by_picture`], on an
//!   [`Overview`] of each page), in a turn, or as set by hand.
//! - A [`Plan`] fixes what is compared with what ([`Mode`], the caller's [`Pair`]s of inks) and cuts the pages into
//!   zones; the [`ZoneJob`] of a zone gives a [`ZoneFound`] with its [`Cell`]s. A pixel is compared by the
//!   [`Kernel`], by the tolerance of [`Settings`]. The pixels themselves come beside the cells as a [`ZoneUnlike`]; an
//!   [`Unlike`] joins those of all zones and gives them as a mask of either page.

mod align;
mod kept;
mod kernel;
mod lab;
mod pair;
mod place;
mod plan;
mod settings;
mod sheet;
mod unlike;
mod vote;
mod want;

pub use align::{Overview, OverviewPart};
pub use kept::{Kept, Packed};
pub use kernel::{Kernel, Tested};
pub use lab::delta_e;
pub use pair::Pair;
pub use place::{ByTrim, MM, Placed, Placement, Trimmed, Trust, Turn, by_trim, unlike_trims};
pub use plan::{CELL, Cell, Half, InPlanes, Mode, Plan, ZoneFound, ZoneJob, join};
pub use settings::{MAX_TOLERANCE, Settings, of_delta, of_percent};
pub use sheet::{Fault, Ink, InkKind, MAX_SIDE, Sheet, Side, TILE, Tile, tile_size};
pub use unlike::{Unlike, ZoneUnlike};
pub use vote::{Page, by_picture};
pub use want::{By, Place, Want, find_place};
