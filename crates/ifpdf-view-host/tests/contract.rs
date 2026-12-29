//! The hosts of View and the contract suite.

use std::fs::{self, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use ifpdf_view_host::disk::DiskHost;
use ifpdf_view_host::memory::MemoryHost;
use ifpdf_view_host::suite::{self, Failure};
use ifpdf_view_host::{
    At, Digest, DocumentInfo, Documents, Handle, HostError, Stop, VersionTag, append_rebuilt,
};

/// A file of the test in the system's temporary folder, removed when dropped.
struct TempFile(PathBuf);

impl TempFile {
    fn new(bytes: &[u8]) -> TempFile {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "ifpdf-view-host-{}-{}.pdf",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        fs::write(&path, bytes).expect("the test file is written");
        TempFile(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// 1300 bytes of a document: the suite tries a range at every offset of it.
fn document() -> Vec<u8> {
    let mut bytes = b"%PDF-1.7\n".to_vec();
    bytes.extend((0..1291u32).map(|i| b'a' + (i % 26) as u8));
    bytes
}

/// The digest's bytes as lowercase hexadecimal.
fn hex(digest: Digest) -> String {
    digest.0.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// the hosts of View keep the contract, and the digest is SHA-256: the digest of "abc" is
/// NIST's published example (the page "Example Values", "SHA-256":
/// https://csrc.nist.gov/CSRC/media/Projects/Cryptographic-Standards-and-Guidelines/documents/examples/SHA256.pdf),
/// which `printf abc | shasum -a 256` also gives.
#[test]
fn hosts_of_view_pass_the_suite() {
    assert_eq!(
        hex(Digest::of(b"abc")),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );

    let bytes = document();
    let file = TempFile::new(&bytes);
    let host = DiskHost::new();
    let doc = host.handle(file.path()).expect("the file registers");
    let failures = suite::check(&host, &doc, &bytes);
    assert!(failures.is_empty(), "{failures:#?}");
    let mut whole = bytes.clone();
    whole.extend_from_slice(b"\n% contract suite\n");
    assert_eq!(fs::read(file.path()).expect("the file reads"), whole);

    let host = MemoryHost::new();
    let doc = host.add("suite.pdf", &bytes);
    let failures = suite::check(&host, &doc, &bytes);
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Which rule a mutant of the disk host breaks.
#[derive(Clone, Copy)]
enum Mutant {
    /// Reads starting at one offset come one byte later.
    ShiftedRead,
    /// A read up to the end gives one byte fewer, without an error.
    ShortAtEnd,
    /// An append ignores a stale base and appends to the current version.
    StaleBase,
}

struct Mutated {
    host: DiskHost,
    mutant: Mutant,
}

impl Documents for Mutated {
    fn describe_at(&self, doc: &Handle, at: &At) -> Result<DocumentInfo, HostError> {
        self.host.describe_at(doc, at)
    }

    fn read(
        &self,
        doc: &Handle,
        version: &VersionTag,
        range: Range<u64>,
        stop: &Stop,
    ) -> Result<Vec<u8>, HostError> {
        match self.mutant {
            Mutant::ShiftedRead if range.start == 700 => {
                self.host
                    .read(doc, version, range.start + 1..range.end + 1, stop)
            }
            Mutant::ShortAtEnd => {
                let mut got = self.host.read(doc, version, range.clone(), stop)?;
                let length = self.host.describe(doc)?.length;
                if range.end == length && !got.is_empty() {
                    got.pop();
                }
                Ok(got)
            }
            _ => self.host.read(doc, version, range, stop),
        }
    }

    fn append(
        &self,
        doc: &Handle,
        base: &VersionTag,
        addition: &[u8],
    ) -> Result<DocumentInfo, HostError> {
        match self.mutant {
            Mutant::StaleBase => {
                let current = self.host.describe(doc)?.version;
                self.host.append(doc, &current, addition)
            }
            _ => self.host.append(doc, base, addition),
        }
    }
}

/// Which rule a mutant of the memory host breaks.
#[derive(Clone, Copy)]
enum MemoryMutant {
    /// The append's description keeps the base's digest.
    DigestKept,
    /// A tag never given is described as the current version.
    UnknownIsCurrent,
    /// A version that is served is described as the current one.
    OldIsNew,
    /// Every version named by its tag, the current one included, is refused with `Changed`.
    NoVersions,
    /// The append's description names no base.
    NoBase,
}

struct MemoryMutated {
    host: MemoryHost,
    mutant: MemoryMutant,
}

impl Documents for MemoryMutated {
    fn describe_at(&self, doc: &Handle, at: &At) -> Result<DocumentInfo, HostError> {
        match (self.mutant, self.host.describe_at(doc, at)) {
            (MemoryMutant::UnknownIsCurrent, Err(HostError::Changed))
            | (MemoryMutant::OldIsNew, Ok(_)) => self.host.describe(doc),
            (MemoryMutant::NoVersions, _) if matches!(at, At::Version(_)) => {
                Err(HostError::Changed)
            }
            (_, got) => got,
        }
    }

    fn read(
        &self,
        doc: &Handle,
        version: &VersionTag,
        range: Range<u64>,
        stop: &Stop,
    ) -> Result<Vec<u8>, HostError> {
        self.host.read(doc, version, range, stop)
    }

    fn append(
        &self,
        doc: &Handle,
        base: &VersionTag,
        addition: &[u8],
    ) -> Result<DocumentInfo, HostError> {
        let digest = self.host.describe(doc)?.digest;
        let new = self.host.append(doc, base, addition)?;
        Ok(match self.mutant {
            MemoryMutant::DigestKept => DocumentInfo { digest, ..new },
            MemoryMutant::NoBase => DocumentInfo { base: None, ..new },
            _ => new,
        })
    }
}

/// the suite finds each broken host and names the rule it breaks.
#[test]
fn suite_finds_broken_hosts() {
    for (mutant, rule) in [
        (Mutant::ShiftedRead, "C1"),
        (Mutant::ShortAtEnd, "C1"),
        (Mutant::StaleBase, "C2"),
    ] {
        let bytes = document();
        let file = TempFile::new(&bytes);
        let host = DiskHost::new();
        let doc = host.handle(file.path()).expect("the file registers");
        let failures: Vec<Failure> = suite::check(&Mutated { host, mutant }, &doc, &bytes);
        assert!(
            failures.iter().any(|failure| failure.rule == rule),
            "{rule}: {failures:#?}"
        );
    }
    for (mutant, rule) in [
        (MemoryMutant::DigestKept, "C1"),
        (MemoryMutant::UnknownIsCurrent, "C1"),
        (MemoryMutant::OldIsNew, "C1"),
        (MemoryMutant::NoVersions, "C1"),
        (MemoryMutant::NoBase, "C2"),
    ] {
        let bytes = document();
        let host = MemoryHost::new();
        let doc = host.add("suite.pdf", &bytes);
        let failures = suite::check(&MemoryMutated { host, mutant }, &doc, &bytes);
        assert!(
            failures.iter().any(|failure| failure.rule == rule),
            "{rule}: {failures:#?}"
        );
    }
}

/// an append on a base another program has rewritten is refused, and the rewrite stays.
#[test]
fn append_after_a_rewrite_is_changed() {
    let file = TempFile::new(&document());
    let host = DiskHost::new();
    let doc = host.handle(file.path()).expect("the file registers");
    let base = host.describe(&doc).expect("the file describes").version;
    let rewrite = b"%PDF-1.7\nrewritten by another program\n".to_vec();
    fs::write(file.path(), &rewrite).expect("the rewrite is written");
    assert_eq!(
        host.append(&doc, &base, b"\n% remark\n"),
        Err(HostError::Changed)
    );
    assert_eq!(fs::read(file.path()).expect("the file reads"), rewrite);
}

/// an append waits for the file lock another program holds, then sees its rewrite.
#[test]
fn append_waits_for_the_file_lock() {
    let file = TempFile::new(&document());
    let host = Arc::new(DiskHost::new());
    let doc = host.handle(file.path()).expect("the file registers");
    let base = host.describe(&doc).expect("the file describes").version;
    let mut other = OpenOptions::new()
        .read(true)
        .write(true)
        .open(file.path())
        .expect("the other program opens the file");
    other.lock().expect("the other program locks the file");
    let (begins, begun) = mpsc::channel();
    let append = thread::spawn({
        let host = Arc::clone(&host);
        let doc = doc.clone();
        move || {
            begins.send(()).expect("the test listens");
            host.append(&doc, &base, b"\n% remark\n")
        }
    });
    begun.recv().expect("the append begins");
    // Nothing here tells that a thread stands at the file's lock. An append that did not wait would
    // end within this time: it is watched, not waited for, and a slow machine sees less but is
    // never red.
    thread::sleep(Duration::from_millis(200));
    assert!(!append.is_finished(), "it waits while the lock is held");
    let rewrite = b"%PDF-1.7\nrewritten under the lock\n".to_vec();
    other.set_len(0).expect("the file truncates");
    other.seek(SeekFrom::Start(0)).expect("the file seeks");
    other.write_all(&rewrite).expect("the rewrite is written");
    other.sync_all().expect("the rewrite syncs");
    other.unlock().expect("the lock is released");
    let got = append.join().expect("the append does not panic");
    assert_eq!(got, Err(HostError::Changed));
    drop(other);
    assert_eq!(fs::read(file.path()).expect("the file reads"), rewrite);
}


fn remark(info: &DocumentInfo) -> Vec<u8> {
    format!("% remark on {}\n", info.version.as_str()).into_bytes()
}

/// The current bytes of `doc`.
fn current_bytes(host: &MemoryHost, doc: &Handle) -> Vec<u8> {
    let info = host.describe(doc).expect("the document describes");
    host.read(doc, &info.version, 0..info.length, &Stop::new())
        .expect("the document reads")
}

/// Runs `append_rebuilt` with 3 attempts on a new document of `host`, built on its first
/// version; before the builder's `n`th addition the host does `meanwhile(host, doc, n)`, whose
/// error is the builder's own. Gives the document, the outcome and the versions the builder was
/// given.
fn rebuilt(
    host: &MemoryHost,
    stop: &Stop,
    meanwhile: &dyn Fn(&MemoryHost, &Handle, usize) -> Result<(), HostError>,
) -> (Handle, Result<DocumentInfo, HostError>, Vec<DocumentInfo>) {
    let doc = host.add("rebuilt.pdf", b"%PDF-1.7\nbase\n");
    let built_on = host.describe(&doc).expect("the document describes").version;
    let mut given = Vec::new();
    let outcome = append_rebuilt(
        host,
        &doc,
        &built_on,
        3,
        stop,
        &mut |info: &DocumentInfo| {
            given.push(info.clone());
            meanwhile(host, &doc, given.len())?;
            Ok(remark(info))
        },
    );
    (doc, outcome, given)
}

/// a writer refused with `Changed` rebuilds its addition on a host's addition, gives up on
/// a replaced document, ends while a host keeps writing, and stops, writing nothing when stopped
/// during a build; a builder's error is its own.
#[test]
fn append_rebuilt_rebases_only_on_additions() {
    const HOST: &[u8] = b"% the host's remark\n";
    let host = MemoryHost::new();
    let stop = Stop::new();

    // (a) The host appends once meanwhile: the addition is rebuilt on the host's version.
    let (doc, outcome, given) = rebuilt(&host, &stop, &|host, doc, n| {
        if n == 1 {
            host.append_as_host(doc, HOST)?;
        }
        Ok(())
    });
    let new = outcome.expect("(a) the rebuilt addition is appended");
    assert_eq!(given.len(), 2, "(a) the builder runs twice");
    let hosts = &given[1];
    assert_eq!(
        hosts.base.as_ref(),
        Some(&given[0].version),
        "(a) {hosts:?}"
    );
    assert_eq!(new.base.as_ref(), Some(&hosts.version), "(a) {new:?}");
    let mut want = b"%PDF-1.7\nbase\n".to_vec();
    want.extend_from_slice(HOST);
    want.extend_from_slice(&remark(hosts));
    assert_eq!(current_bytes(&host, &doc), want, "(a)");

    // (b) The host replaces the document meanwhile: nothing is appended to the replacement.
    let replacement = b"%PDF-1.7\nreplaced\n";
    let (doc, outcome, given) = rebuilt(&host, &stop, &|host, doc, n| {
        if n == 1 {
            host.replace(doc, replacement)?;
        }
        Ok(())
    });
    assert_eq!(outcome, Err(HostError::Changed), "(b)");
    assert_eq!(given.len(), 1, "(b) the builder runs once");
    assert_eq!(current_bytes(&host, &doc), replacement, "(b)");

    // (c) The host appends at every build: the loop ends after three builds.
    let (_, outcome, given) = rebuilt(&host, &stop, &|host, doc, _| {
        host.append_as_host(doc, HOST).map(drop)
    });
    assert_eq!(outcome, Err(HostError::Changed), "(c)");
    assert_eq!(given.len(), 3, "(c) the builder runs three times");

    // (d) Stopped before the call: no build.
    let stopped = Stop::new();
    stopped.stop();
    let (_, outcome, given) = rebuilt(&host, &stopped, &|_, _, _| Ok(()));
    assert_eq!(outcome, Err(HostError::Stopped), "(d)");
    assert!(given.is_empty(), "(d) the builder never runs");

    // (e) The builder's own error is returned as it is, and nothing is appended.
    let (doc, outcome, given) =
        rebuilt(&host, &stop, &|_, _, _| Err(HostError::Refused("x".into())));
    assert_eq!(outcome, Err(HostError::Refused("x".into())), "(e)");
    assert_eq!(given.len(), 1, "(e) the builder runs once");
    assert_eq!(current_bytes(&host, &doc), b"%PDF-1.7\nbase\n", "(e)");

    // (f) Stopped during the build: nothing is appended.
    let late = Stop::new();
    let (doc, outcome, given) = rebuilt(&host, &late, &|_, _, _| {
        late.stop();
        Ok(())
    });
    assert_eq!(outcome, Err(HostError::Stopped), "(f)");
    assert_eq!(given.len(), 1, "(f) the builder runs once");
    assert_eq!(current_bytes(&host, &doc), b"%PDF-1.7\nbase\n", "(f)");
}
