//! The one client by which View reaches the network: the updates and
//! the report's Send ask through it, by the environment's proxy or the system's, and trust a server by the
//! built-in roots or by the system's own judgment.
//!
//! It depends on no engine crate and no other crate of View, has no user interface, and no type
//! of the libraries inside leaves it. Nothing it tells holds an address, a name or a password.
//!
//! Rules of the workspace, G4: outside tests no `unwrap`,
//! `expect`, `panic!` or indexing that can panic.

#![deny(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

mod choice;
mod client;
mod system;
mod trust;

#[cfg(test)]
mod bench_tests;

pub use client::{Answer, Blocked, Client, Failure, Limits, Method, USER_AGENT};
pub use trust::random;
