//! Total Ink Coverage's own question of View ([`ifpdf_view_extension::Query::Native`]), of values
//! no other extension needs: how far the check of the whole page is.
//!

/// `Option<PageCheck>`, of the window: none while the places are marked at the view's resolution
/// alone, or with no document.
pub struct CoverageAsk(pub u64);

/// The check of the page a window shows at the measurement resolution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageCheck {
    /// The measurement resolution.
    pub ppi: u32,
    pub state: PageState,
}

/// What the picture the window shows is marked by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageState {
    /// The view's tiles: the page is being checked, `percent` of it so far, under 100.
    Checking { percent: u32 },
    /// The whole page at the measurement resolution.
    Shown,
    /// The view's tiles: the page's check was stopped, failed or was refused, or memory is short.
    Not,
    /// The view's tiles: the page is repeated.
    Repeat,
    /// Not by the marking asked now: its picture is not there yet.
    Wait,
}
