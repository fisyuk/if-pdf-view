//! Barcodes (`view.barcodes`): a built-in extension on View's interface,
//! and what any finder of codes builds its commands, rows and
//! pop-ups with (`common`). Without the feature `guest` the crate is the reading alone, for a
//! program that is no extension: the answers of the plates gathered into the list of codes, and
//! nothing of View's interface comes with it.

#![forbid(unsafe_code)]

pub mod barcodes;
#[cfg(feature = "guest")]
pub mod common;

#[cfg(feature = "guest")]
pub use common::{
    CodeGo, CodeRowsSettings, CodeShowSettings, CodeState, CodesPageSettings, SwitchSettings,
};
