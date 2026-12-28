//! Which proxy a request goes by: the environment's first, else the system's, which is read on a
//! thread of its own, for a script of an office may take long or never end.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::client::Proxy;
use crate::system::Reader;

/// How long a request waits for the system's settings.
pub(crate) const LIMIT: Duration = Duration::from_secs(5);

/// Where the proxies come from; the tests give their own.
pub(crate) struct Sources {
    /// The one the environment names.
    pub(crate) environment: Box<dyn Fn() -> Option<Proxy> + Send + Sync>,
    pub(crate) system: Reader,
    /// How long the first request to an origin waits for `system`.
    pub(crate) limit: Duration,
}

impl Sources {
    pub(crate) fn of_this_computer() -> Sources {
        Sources {
            environment: Box::new(Proxy::of_environment),
            system: Arc::new(crate::system::read),
            limit: LIMIT,
        }
    }
}

/// The proxies of one client: chosen for each origin once and kept.
pub(crate) struct Choice {
    sources: Sources,
    kept: Arc<Kept>,
}

#[derive(Default)]
struct Kept {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    /// No one waits any more.
    ended: bool,
    origins: HashMap<String, Origin>,
}

enum Origin {
    Environment(Proxy),
    System {
        /// What the reader told last.
        told: Vec<String>,
        /// The reader ended: it tells nothing more.
        read: bool,
        until: Instant,
    },
}

impl Kept {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Marks the reader of `origin` as ended however it ends.
struct Reading {
    kept: Arc<Kept>,
    origin: String,
}

impl Reading {
    fn set(&self, tell: impl FnOnce(&mut Vec<String>, &mut bool)) {
        if let Some(Origin::System { told, read, .. }) =
            self.kept.lock().origins.get_mut(&self.origin)
        {
            tell(told, read);
        }
        self.kept.changed.notify_all();
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.set(|_, read| *read = true);
    }
}

impl Choice {
    pub(crate) fn new(sources: Sources) -> Choice {
        Choice {
            sources,
            kept: Arc::default(),
        }
    }

    /// The proxy for `address`. The first request to an origin waits for the system up to the
    /// limit; a later one takes what is told by then.
    pub(crate) fn proxy(&self, address: &str) -> Option<Proxy> {
        let origin = origin(address)?;
        let mut state = self.kept.lock();
        if !state.origins.contains_key(&origin) {
            let environment = (self.sources.environment)();
            let reads = environment.is_none();
            let source = match environment {
                Some(proxy) => Origin::Environment(proxy),
                None => Origin::System {
                    told: Vec::new(),
                    read: false,
                    until: Instant::now() + self.sources.limit,
                },
            };
            state.origins.insert(origin.clone(), source);
            if reads {
                // Without the lock: a thread that cannot start tells so here.
                drop(state);
                self.read(&origin);
                state = self.kept.lock();
            }
        }
        loop {
            let left = match state.origins.get(&origin)? {
                Origin::Environment(proxy) => return Some(proxy.clone()),
                Origin::System { told, read, until } => {
                    let left = until.saturating_duration_since(Instant::now());
                    if *read || state.ended || left.is_zero() {
                        return Proxy::first(told);
                    }
                    left
                }
            };
            let waited = self.kept.changed.wait_timeout(state, left);
            state = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// Starts the reader for `origin`; nobody joins it.
    fn read(&self, origin: &str) {
        let system = Arc::clone(&self.sources.system);
        let limit = self.sources.limit;
        let reading = Reading {
            kept: Arc::clone(&self.kept),
            origin: origin.to_string(),
        };
        let read = move || {
            system(&reading.origin, limit, &|entries| {
                reading.set(|told, _| *told = entries);
            });
        };
        let _ = thread::Builder::new()
            .name("system proxy".to_string())
            .spawn(read);
    }

    /// Ends every wait at once.
    pub(crate) fn end(&self) {
        self.kept.lock().ended = true;
        self.kept.changed.notify_all();
    }
}

/// `<scheme>://<host>[:<port>]/` of `address`, all that a system is told of it: a script of an
/// office would see the rest. None for this machine, to which no proxy leads.
fn origin(address: &str) -> Option<String> {
    let (scheme, rest) = address.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit('@').next()?;
    let place = format!("{scheme}://{authority}/").to_ascii_lowercase();
    let host = place.split_once("://")?.1;
    let is =
        |name: &str| (host.strip_prefix(name)).is_some_and(|rest| rest.starts_with([':', '/']));
    let local = is("localhost") || is("[::1]") || host.starts_with("127.");
    (!local).then_some(place)
}

#[cfg(test)]
#[path = "choice_tests.rs"]
mod tests;
