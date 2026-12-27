//! The point where a program built on View hears of the reports the service took:
//! a channel, read by the program on a thread of its own, and its
//! lines in the Report window. View calls no code of the program's, so none can hold a window.

use std::fmt;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use super::send;
use crate::extension::Text;
use crate::jobs::Wake;

/// What a program hears of the reports taken, and its line before a sending. The program gives it
/// with its identity and reads the receiver on a thread of its own; a receiver it drops or never
/// reads changes nothing. It is equal to its clones alone.
#[derive(Clone)]
pub struct Listener(Arc<Inner>);

struct Inner {
    taken: Sender<Taken>,
    before: Mutex<Before>,
}

#[derive(Default)]
struct Before {
    line: Option<Text>,
    /// The loop's waker, from the start on.
    wake: Option<Wake>,
}

/// The lock's value, whatever a thread did that held it: each hold is one read or one write.
fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `new` in the place of `old`; whether it is another value.
fn put<T: PartialEq>(old: &mut T, new: T) -> bool {
    let other = *old != new;
    *old = new;
    other
}

impl Listener {
    /// A listener and the end the reports taken come out of.
    pub fn new() -> (Listener, Receiver<Taken>) {
        let (taken, receiver) = channel();
        let before = Mutex::default();
        (Listener(Arc::new(Inner { taken, before })), receiver)
    }

    /// The line over the buttons, `None`: none. From any thread, before the start too. The
    /// window shows two rows of it, about 150 characters; a longer one ends in "…".
    pub fn before(&self, line: Option<Text>) {
        let mut before = held(&self.0.before);
        let wake = put(&mut before.line, line).then(|| before.wake.clone());
        drop(before);
        if let Some(wake) = wake.flatten() {
            wake();
        }
    }

    /// The line over the buttons now.
    pub(super) fn line(&self) -> Option<Text> {
        held(&self.0.before).line.clone()
    }

    /// The loop's waker, called at a change of the line from now.
    pub(super) fn wake_by(&self, wake: Wake) {
        held(&self.0.before).wake = Some(wake);
    }

    /// Tells the program of a report taken; with no receiver, nobody.
    pub(super) fn tell(&self, taken: Taken) {
        let _ = self.0.taken.send(taken);
    }
}

impl PartialEq for Listener {
    fn eq(&self, other: &Listener) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Listener {}

impl fmt::Debug for Listener {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Listener(..)")
    }
}

/// What the program gives back for one report, while the window shows that report.
#[derive(Default)]
pub(super) struct Slot {
    pub(super) after: Option<Text>,
    pub(super) address: Option<String>,
    /// The program's site: an address of its origin alone is taken.
    site: Option<&'static str>,
}

/// The slot of the report the window shows, held by the session; [`Taken`] holds it weakly, so
/// what comes for a report no longer shown finds nothing.
pub(super) struct Shown(Arc<Mutex<Slot>>);

impl Shown {
    pub(super) fn get(&self) -> MutexGuard<'_, Slot> {
        held(&self.0)
    }
}

/// A report the service took. A number may come again: the service gives the first number to a
/// report it is sent again. So a program keeps its list by the number, and hearing one twice
/// harms nothing.
pub struct Taken {
    number: u64,
    link: String,
    slot: Weak<Mutex<Slot>>,
    wake: Wake,
}

impl Taken {
    /// A report of the number and the private link given, with the slot the window reads.
    pub(super) fn new(
        (number, link): (u64, String),
        site: Option<&'static str>,
        wake: Wake,
    ) -> (Taken, Shown) {
        let slot = Slot {
            site,
            ..Slot::default()
        };
        let slot = Arc::new(Mutex::new(slot));
        let taken = Taken {
            number,
            link,
            slot: Arc::downgrade(&slot),
            wake,
        };
        (taken, Shown(slot))
    }

    /// The report's number at the service.
    pub fn number(&self) -> u64 {
        self.number
    }

    /// The report's private link, as the service gave it: who has it can open the report.
    pub fn link(&self) -> &str {
        &self.link
    }

    /// The line under the report's own; may change later. Two rows of it, as of
    /// [`Listener::before`]. Nothing once the window shows the report no more.
    pub fn say(&self, line: Option<Text>) {
        let Some(slot) = self.slot.upgrade() else {
            return;
        };
        let changed = put(&mut held(&slot).after, line);
        if changed {
            (self.wake)();
        }
    }

    /// Another address in place of the link, once: whether it was taken. The report is the one of
    /// the window's last round: a person who has just gone on from it may never see the address.
    ///
    /// Only an `https` address of the origin of the program's site, of visible ASCII alone (a URI
    /// is written in US-ASCII, <https://www.rfc-editor.org/rfc/rfc3986#section-2>). One that was
    /// not taken leaves the link, and another may be given.
    pub fn address(&self, address: &str) -> bool {
        let Some(slot) = self.slot.upgrade() else {
            return false;
        };
        let mut slot = held(&slot);
        let ours = |site| send::same_origin(address, site);
        let fits = address.bytes().all(|b| b.is_ascii_graphic())
            && send::origin(address).is_some_and(|(scheme, _, _)| scheme == "https")
            && slot.site.is_some_and(ours);
        if !fits || slot.address.is_some() {
            return false;
        }
        slot.address = Some(address.to_string());
        drop(slot);
        (self.wake)();
        true
    }
}

/// The number alone: the link opens the report.
impl fmt::Debug for Taken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Taken").field(&self.number).finish()
    }
}

/// The program's lines as the Report window shows them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lines {
    /// Before a sending, over the buttons ([`Listener::before`]).
    pub before: Option<Text>,
    /// Of the report shown, under its own line ([`Taken::say`]).
    pub after: Option<Text>,
}
