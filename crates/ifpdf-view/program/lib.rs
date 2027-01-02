//! ifPDF View, the program: its start, its icon and its packages. Its windows are those of `ifpdf_window`,
//! and what a program built on View takes of them has its names here.

#![deny(unsafe_code)]

pub use ifpdf_window::for_view::*;

#[cfg(test)]
mod release;
