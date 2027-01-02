//! What the session holds in memory, by holder: for the timing log,
//! the debug panel and the probes.

use std::collections::HashSet;
use std::sync::Arc;

use ifpdf_view_drawing::{Composite, ViewImage};

use super::{Session, WindowId};
use crate::view::View;

/// The bytes the session holds, by holder; what two hold together is counted once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    /// The tiles' memory cache.
    pub tiles: u64,
    /// The open documents' kept stores, the walks of their pages and the lists of letters with them.
    pub stores: u64,
    /// The finders' stores and the pages of the check of the total coverage.
    pub finders: u64,
    /// The pages in small: their pictures and the stores they are drawn through.
    pub small: u64,
    /// The composites, those kept across needs and those held beside them.
    pub composites: u64,
    /// The pictures of the views, not yet cut into pieces.
    pub pictures: u64,
    /// The pieces the windows cut the pictures into, as each window told
    /// ([`Session::set_window_bytes`]).
    pub window: u64,
    /// The timing log's ring.
    pub log: u64,
}

/// The bytes of what is met, an `Arc` met again left out.
#[derive(Default)]
struct Once {
    met: HashSet<*const ()>,
    bytes: u64,
}

impl Once {
    fn add<T>(&mut self, one: &Arc<T>, bytes: usize) {
        if self.met.insert(Arc::as_ptr(one).cast()) {
            self.bytes += bytes as u64;
        }
    }
}

impl View {
    fn add_composites(&self, sum: &mut Once) {
        let ground = self.ground.composites.values();
        let held = self.composites_kept.iter().chain(self.composites.values());
        for one in held.chain(ground).chain(self.deeper.composites()) {
            let one: &Arc<Composite> = one;
            sum.add(one, one.rgba.len());
        }
        for one in self.comment_layers.layers() {
            sum.add(one, usize::try_from(one.bytes()).unwrap_or(usize::MAX));
        }
        // A trial's bases are in words, two bytes each.
        for one in (self.trial.iter()).flat_map(|t| t.bases.values().chain(t.owns.values())) {
            sum.add(one, size_of_val(one.rgba.as_slice()));
        }
    }

    fn add_pictures(&self, sum: &mut Once) {
        let partial =
            (self.partial.iter()).flat_map(|p| p.pictures.values().chain(p.stands.values()));
        let shown = self.shown.iter().chain(&self.ground.image).chain(partial);
        let small = self.overview.iter().map(|overview| &overview.image);
        for one in shown.chain(small).chain(self.deeper.images()) {
            let one: &Arc<ViewImage> = one;
            sum.add(one, one.rgba.len());
        }
        let spare = self.trial.as_ref().and_then(|trial| trial.spare.as_ref());
        sum.bytes += spare.map_or(0, |spare| spare.rgba.len() as u64);
    }
}

impl Session {
    /// What the session holds now.
    pub fn memory(&self) -> Memory {
        let (mut composites, mut pictures) = (Once::default(), Once::default());
        for view in self.views.values() {
            view.add_composites(&mut composites);
            view.add_pictures(&mut pictures);
        }
        let small = self
            .documents
            .values()
            .map(|open| open.small.bytes() as u64);
        Memory {
            tiles: self.cache.stats().bytes,
            stores: self.kept_held(),
            finders: self.finders_held() + self.check_bytes() + self.differences_bytes(),
            small: self.small_held() + small.sum::<u64>(),
            composites: composites.bytes,
            pictures: pictures.bytes,
            window: self.window_bytes.values().sum(),
            log: self.timing.held_bytes() as u64,
        }
    }

    /// The bytes of the engine's stores: the documents', the finders' and those of the pages in
    /// small; and of the plates of a comparison at a chosen resolution. Under Unlimited the
    /// tiles have what they leave.
    pub(crate) fn engine_held(&self) -> u64 {
        let engine = self.kept_held() + self.finders_held() + self.small_held();
        engine + self.differences_beside_tiles()
    }

    fn small_held(&self) -> u64 {
        let stores = self.documents.values().map(|open| open.small.held());
        stores.sum()
    }

    /// A window tells the bytes of the pieces it holds of its pictures, after each change; they go
    /// with the window.
    pub fn set_window_bytes(&mut self, window: WindowId, bytes: u64) {
        if self.windows.contains(&window) {
            self.window_bytes.insert(window, bytes);
        }
    }
}
