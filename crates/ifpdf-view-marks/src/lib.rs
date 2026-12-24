//! Total ink coverage, Highlight Break and Highlight Overprints (`view.coverage`, `view.break`,
//! `view.overlap`): built-in extensions on View's interface.
//! Each is a quality control tool whose marking is one of
//! View's mark passes (`Over`, `Weak`, `Overlap`): the guest says which, with its parameters and
//! its look; View's core runs the pass, native, on its own tiles. Their settings are
//! one for the application, kept in each extension's own entry, read once from the
//! keys they had before ([`coverage_before`], [`break_before`], [`overlap_before`]).

#![forbid(unsafe_code)]

pub mod ask;
mod breaks;
mod common;
mod coverage;
mod overlaps;

pub use breaks::{
    BREAK, BreakSettings, DEFAULT as BREAK_LOOK, before as break_before, guest as break_guest,
};
pub use coverage::{
    COVERAGE, CoverageSettings, DEFAULT as COVERAGE_LOOK, LIMIT, before as coverage_before,
    guest as coverage,
};
pub use overlaps::{
    DEFAULT as OVERLAP_LOOK, OVERLAP, before as overlap_before, guest as overlap,
    rows as overlap_rows,
};
