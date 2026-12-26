//! The Inkspector's own question of View ([`ifpdf_view_extension::Query::Native`]), of values no
//! other extension needs: what its held points have in the file where an embedded profile converts
//! them.

use ifpdf_view_extension::Values;

/// The answer is a `Vec<Outcome>`: of the window's held points in their order, shorter while the
/// last ones are not compared.
pub struct OriginalsAsk(pub u64);

/// What a held point's reading is beside the one with the embedded CMYK profiles ignored.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// No embedded profile converts it, or the two cannot be compared.
    Same,
    /// Every number of `original` is one an object of the file has.
    Converted { original: Values, by: By },
    /// Converted, and mixed by transparency: the file has no such numbers.
    Mixed,
}

/// The profile a point is converted by; a description of `None` is a profile without one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum By {
    /// The object's own.
    Object(Option<String>),
    /// The object's own, one of several that cannot be told apart.
    Unnamed,
    /// One known by the engine's answer alone: what uses it is not known.
    File(Option<String>),
}
