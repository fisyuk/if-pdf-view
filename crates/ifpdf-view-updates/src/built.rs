//! Where a build looks for its updates, by the two variables of its compilation:
//! `IFPDF_VIEW_UPDATES`, `<channel>=<origin>`, and, for a
//! trial build alone, `IFPDF_VIEW_UPDATES_KEY`, a public half in hex.

use crate::https::LOOPBACK;
use crate::{Https, from_hex};

/// What the two variables name.
#[derive(Clone, Debug)]
pub struct Built {
    pub source: Https,
    pub channel: &'static str,
    /// The public halves the build trusts.
    pub keys: &'static [[u8; 32]],
}

/// The source of a build with the variables `updates` and `key`, or none: unset, empty (a script
/// that forwards an unset variable gives that) or malformed.
///
/// One rule keeps the two worlds apart. An origin on this machine (`http://127.0.0.1:<port>`)
/// trusts `key` alone, never `keys`; an `https` origin trusts `keys` alone, and `key` is not read.
/// So a trial program reaches no real address, and a real one trusts no trial key.
pub fn built(
    updates: Option<&'static str>,
    key: Option<&'static str>,
    keys: &'static [[u8; 32]],
    sends: fn(&str) -> String,
) -> Option<Built> {
    let (channel, origin) = updates?.split_once('=')?;
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    if channel.is_empty() || !channel.bytes().all(plain) {
        return None;
    }
    let source = Https::new(origin, sends)?;
    let keys = if origin.starts_with(LOOPBACK) {
        // Once in the life of the program: a build has one pair of variables.
        &*Box::leak(Box::new([from_hex(key?)?]))
    } else {
        keys
    };
    Some(Built {
        source,
        channel,
        keys,
    })
}
