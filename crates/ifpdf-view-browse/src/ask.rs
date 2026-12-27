//! The drawer Document's own questions of View ([`ifpdf_view_extension::Query::Native`]): what the
//! window makes of the embedded profiles of CMYK objects, and
//! what of the file its information lacks.

/// The answer is a `Vec<String>`: the engine's texts of what it could not read of the window's file,
/// or left unread at a limit; empty while the information is not there.
pub struct GapsAsk(pub u64);

/// The answer is an `Option<ObjectProfiles>`, of the window: none while no CMYK object of the
/// document is known to have a profile other than the simulation profile.
pub struct ProfilesAsk(pub u64);

/// The embedded profiles of a document's CMYK objects in a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectProfiles {
    /// They are honored, not ignored.
    pub used: bool,
    /// Of each profile of the file information, in its order; none of one the choice is not about.
    pub listed: Vec<Option<ObjectProfile>>,
    /// Those the drawing found and the information does not name.
    pub others: Vec<ObjectProfile>,
}

/// A profile the choice is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectProfile {
    pub description: Option<String>,
    pub pages: Vec<[u32; 2]>,
    /// Its objects are converted now, whatever the choice says of others.
    pub converted: bool,
}
