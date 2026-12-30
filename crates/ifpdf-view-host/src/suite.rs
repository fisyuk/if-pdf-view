//! The contract suite: rules C1 and C2 checked on any host, with no window. A host, the host
//! "files on a disk" included, runs [`check`] in its own tests on a document whose bytes the
//! test knows.

use std::fmt;
use std::ops::Range;

use crate::{At, Digest, DocumentInfo, Documents, Handle, HostError, Stop, VersionTag};

/// A document up to this length has a range tried at every offset; a longer one at every offset
/// of [`EDGE`] bytes at each end and at every [`STRIDE`]th between. A host runs the suite on a
/// document of at most this length to have a read checked at every offset.
const WHOLE: u64 = 4096;
const EDGE: u64 = 512;
const STRIDE: u64 = 509;
/// The lengths of the ranges tried at each offset.
const SPANS: [u64; 2] = [1, 64];
/// What the suite appends: a PDF comment line, so a PDF document stays a PDF.
const ADDITION: &[u8] = b"\n% contract suite\n";

/// A broken rule: its name (`C1`, `C2`) and what was seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub rule: &'static str,
    pub what: String,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.rule, self.what)
    }
}

/// Checks C1 and C2 on the document `doc` of `docs`, whose current bytes are `bytes`, and gives
/// every failure. The document gains one addition (C2): afterwards its bytes are `bytes`
/// followed by a PDF comment line.
///
/// Besides reads and appends it checks the descriptions: the current version is described by
/// its tag as `describe` gives it, a tag never given is not described, a digest given is
/// [`Digest::of`] the version's bytes before and after the append, the append's description and
/// a describe after it name the base, and the old version is described after the append as it
/// was (the same tag, length and base) or refused with [`HostError::Changed`]. An append whose
/// [`Stop`] is set before it begins writes nothing.
pub fn check(docs: &dyn Documents, doc: &Handle, bytes: &[u8]) -> Vec<Failure> {
    let mut out = Vec::new();
    let mut fail = |rule: &'static str, what: String| out.push(Failure { rule, what });
    let info = match docs.describe(doc) {
        Ok(info) => info,
        Err(error) => {
            fail("C1", format!("describe refused: {error}"));
            return out;
        }
    };
    let length = bytes.len() as u64;
    if info.length != length {
        fail(
            "C1",
            format!(
                "describe gives {} bytes, the document has {length}",
                info.length
            ),
        );
        return out;
    }
    check_digest(&mut fail, "describe", &info, bytes);
    let base = info.version.clone();
    let stop = Stop::new();

    // C1: the current version is described by its tag as `describe` gives it.
    match docs.describe_at(doc, &At::Version(base.clone())) {
        Ok(got) => {
            if !same_version(&got, &info) {
                fail(
                    "C1",
                    format!(
                        "the current version by its tag is described as {got:?}, by describe as {info:?}"
                    ),
                );
            }
            check_digest(&mut fail, "the current version by its tag", &got, bytes);
        }
        Err(error) => fail(
            "C1",
            format!("the current version by its tag is refused with {error}"),
        ),
    }

    // C1: every range inside gives exactly its bytes.
    let mut ranges = vec![0..length, 0..0, length..length];
    for start in (0..length)
        .filter(|&at| length <= WHOLE || at < EDGE || at + EDGE >= length || at % STRIDE == 0)
    {
        ranges.extend(SPANS.iter().map(|span| start..(start + span).min(length)));
    }
    for range in ranges {
        let want = slice(bytes, &range);
        match docs.read(doc, &base, range.clone(), &stop) {
            Ok(got) if got == want => {}
            Ok(got) => fail(
                "C1",
                format!(
                    "read {range:?} gives {} bytes that are not the document's {}",
                    got.len(),
                    want.len()
                ),
            ),
            Err(error) => fail("C1", format!("read {range:?} inside the document: {error}")),
        }
    }
    // C1: a range past the end is `Range`.
    for range in [length..length + 1, length.saturating_sub(1)..length + 1] {
        match docs.read(doc, &base, range.clone(), &stop) {
            Err(HostError::Range) => {}
            Ok(got) => fail(
                "C1",
                format!("read {range:?} past the end gives {} bytes", got.len()),
            ),
            Err(error) => fail(
                "C1",
                format!("read {range:?} past the end is not `Range`: {error}"),
            ),
        }
    }
    // C1: a version the host never gave serves no bytes.
    let unknown = VersionTag::new(format!("{}, never given", base.as_str()));
    if let Ok(got) = docs.read(doc, &unknown, 0..length, &stop) {
        fail(
            "C1",
            format!("a version never given serves {} bytes", got.len()),
        );
    }
    if let Ok(got) = docs.describe_at(doc, &At::Version(unknown)) {
        fail(
            "C1",
            format!("a version never given is described as {:?}", got.version),
        );
    }

    // C2: an append stopped before it begins is `Stopped`, and nothing is written.
    let stopped = Stop::new();
    stopped.stop();
    match docs.append(doc, &base, ADDITION, &stopped) {
        Err(HostError::Stopped) => {}
        other => fail(
            "C2",
            format!("a stopped append is not `Stopped`: {other:?}"),
        ),
    }
    match docs.read(doc, &base, 0..length, &stop) {
        Ok(got) if got == bytes => {}
        _ => fail("C2", "a stopped append changes the document".into()),
    }

    // C2: an append on the current version is the base followed by the addition.
    let mut whole = bytes.to_vec();
    whole.extend_from_slice(ADDITION);
    let new = match docs.append(doc, &base, ADDITION, &stop) {
        Ok(new) => new.info,
        Err(error) => {
            fail(
                "C2",
                format!("append on the current version refused: {error}"),
            );
            return out;
        }
    };
    if new.length != whole.len() as u64 || new.version == base {
        fail(
            "C2",
            format!(
                "append gives {} bytes and {} version, want {} bytes and a new version",
                new.length,
                if new.version == base {
                    "the same"
                } else {
                    "a new"
                },
                whole.len()
            ),
        );
    }
    check_base(&mut fail, "the append's description", &new, &base);
    check_digest(&mut fail, "the append's description", &new, &whole);
    match docs.read(doc, &new.version, 0..whole.len() as u64, &stop) {
        Ok(got) if got == whole => {}
        Ok(_) => fail(
            "C2",
            "the new version is not the base followed by the addition".into(),
        ),
        Err(error) => fail("C2", format!("the new version does not read: {error}")),
    }
    match docs.describe(doc) {
        Ok(now) => {
            check_base(&mut fail, "describe after the append", &now, &base);
            check_digest(&mut fail, "describe after the append", &now, &whole);
        }
        Err(error) => fail("C1", format!("describe after the append refused: {error}")),
    }
    // C1: the old version is still served as it was, or refused with `Changed`.
    match docs.read(doc, &base, 0..length, &stop) {
        Ok(got) if got == bytes => {}
        Err(HostError::Changed) => {}
        Ok(_) => fail("C1", "the old version serves other bytes".into()),
        Err(error) => fail("C1", format!("the old version is refused with {error}")),
    }
    match docs.describe_at(doc, &At::Version(base.clone())) {
        Ok(old) => {
            if !same_version(&old, &info) {
                fail(
                    "C1",
                    format!("the old version is described as {old:?}, it was {info:?}"),
                );
            }
            check_digest(&mut fail, "the old version's description", &old, bytes);
        }
        Err(HostError::Changed) => {}
        Err(error) => fail(
            "C1",
            format!("the old version's description is refused with {error}"),
        ),
    }
    // C2: an append on a version that is no longer current is `Changed`, and nothing is written.
    match docs.append(doc, &base, ADDITION, &stop) {
        Err(HostError::Changed) => {}
        Ok(_) => fail("C2", "an append on a stale base is accepted".into()),
        Err(error) => fail(
            "C2",
            format!("an append on a stale base is not `Changed`: {error}"),
        ),
    }
    match docs.describe(doc) {
        Ok(now) if now.length == whole.len() as u64 && now.version == new.version => {}
        Ok(now) => fail(
            "C2",
            format!(
                "after a refused append the document has {} bytes, want {}",
                now.length,
                whole.len()
            ),
        ),
        Err(error) => fail("C2", format!("describe after a refused append: {error}")),
    }
    out
}

/// Whether two descriptions are of the same version as it was: the same tag, length and base.
/// The digest is checked against the bytes on its own, as a host may give it later; the display
/// name may change.
fn same_version(one: &DocumentInfo, other: &DocumentInfo) -> bool {
    one.version == other.version && one.length == other.length && one.base == other.base
}

/// C1: a digest `info` gives is [`Digest::of`] the version's `bytes`.
fn check_digest(
    fail: &mut impl FnMut(&'static str, String),
    what: &str,
    info: &DocumentInfo,
    bytes: &[u8],
) {
    if let Some(digest) = info.digest
        && digest != Digest::of(bytes)
    {
        fail(
            "C1",
            format!("{what} gives a digest that is not the digest of the version's bytes"),
        );
    }
}

/// C2: the version an append made names its base.
fn check_base(
    fail: &mut impl FnMut(&'static str, String),
    what: &str,
    info: &DocumentInfo,
    base: &VersionTag,
) {
    if info.base.as_ref() != Some(base) {
        fail(
            "C2",
            format!("{what} names the base {:?}, want {base:?}", info.base),
        );
    }
}

/// The bytes of `range` of `bytes`; empty outside.
fn slice(bytes: &[u8], range: &Range<u64>) -> Vec<u8> {
    let start = usize::try_from(range.start).unwrap_or(usize::MAX);
    let end = usize::try_from(range.end).unwrap_or(usize::MAX);
    bytes
        .get(start..end)
        .map(<[u8]>::to_vec)
        .unwrap_or_default()
}
