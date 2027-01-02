//! The binary of ifPDF View: the application with View's identity.
//!
//! On Windows a release build is a program of the window subsystem: started from Explorer, it
//! opens no console window. Started from a terminal, it joins that terminal's console, so the log
//! reaches it; output sent to a file or a pipe goes there as before.

#![deny(unsafe_code)]
// A release program on Windows opens no console window; a debug build keeps its console and logs.
//
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::process::ExitCode;
use std::sync::Arc;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() -> ExitCode {
    ifpdf_view::join_terminal();
    let mut app = ifpdf_view::App::new(ifpdf_view::Identity::view());
    // A build from source has neither variable and looks for no updates.
    if let Some(built) = ifpdf_view_updates::built::built(
        option_env!("IFPDF_VIEW_UPDATES"),
        option_env!("IFPDF_VIEW_UPDATES_KEY"),
        ifpdf_view_updates::KEYS,
        ifpdf_view::update_sends,
    ) {
        app = app.updates(Arc::new(built.source), built.channel, built.keys);
    }
    match app.with_reclaim(ifpdf_view::mimalloc_collect()).run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ifpdf-view: {error}");
            ExitCode::from(error.exit_code())
        }
    }
}
