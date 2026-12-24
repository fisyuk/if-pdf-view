//! The resources a host offers for a document.
//!
//!
//!

use crate::{Handle, HostError};

/// A host's definition of an ink.
#[derive(Clone, Debug, PartialEq)]
pub struct InkDefinition {
    /// The ink's name as a document names it.
    pub name: String,
    /// Other names of the same ink.
    pub aliases: Vec<String>,
    pub kind: InkClass,
    /// Whether the ink reaches the press.
    pub prints: bool,
    /// CIELAB of the solid, D50 white point: [L*, a*, b*].
    pub lab: [f64; 3],
    pub tints: Vec<Tint>,
    /// 0 transparent … 1 opaque.
    pub opacity: Option<f64>,
    /// The laydown position, 1 first.
    pub order: Option<u32>,
    /// A CxF/X-4 document (ISO 17972-4), its XML text.
    pub cxf: Option<String>,
}

/// What an ink is. Later classes come by a minor of the contract.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InkClass {
    Process,
    Spot,
    White,
    Varnish,
    Technical,
}

/// A measured tint of an ink.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tint {
    pub percent: f64,
    pub lab: [f64; 3],
}

/// The resources a host offers. Every method has a default answer, so a host implements only
/// what it offers (C5); every method may block (C3).
pub trait Resources: Send + Sync {
    /// The host's ink definitions for the document `doc`; by default none.
    fn inks(&self, _doc: &Handle) -> Result<Vec<InkDefinition>, HostError> {
        Ok(Vec::new())
    }
}
