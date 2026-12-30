//! The hosts of View and the contract suite.

use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use ifpdf_view_host::disk::DiskHost;
use ifpdf_view_host::memory::MemoryHost;
use ifpdf_view_host::suite::{self, Failure};
use ifpdf_view_host::{
    Appended, At, Digest, DocumentInfo, Documents, Handle, HostError, Stop, VersionTag,
    append_rebuilt,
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

/// Tells `host` that a window shows its current version, whose bytes are `bytes`; gives the version.
fn shown(host: &DiskHost, doc: &Handle, bytes: &[u8]) -> VersionTag {
    let version = host.describe(doc).expect("the file describes").version;
    host.hold(doc, &version, bytes.len() as u64, Digest::of(bytes));
    version
}

/// What a file server does: the file at `path` gets a time of `seconds` after 1970, its bytes stay.
fn retimed(path: &Path, seconds: u64) {
    let file = OpenOptions::new().write(true).open(path);
    file.and_then(|file| file.set_modified(UNIX_EPOCH + Duration::from_secs(seconds)))
        .expect("the time is set");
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
    shown(&host, &doc, &bytes);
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

/// The disk host on a folder whose server gives the file another time after each append.
struct Moving {
    host: DiskHost,
    path: PathBuf,
}

impl Documents for Moving {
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
        self.host.read(doc, version, range, stop)
    }

    fn append(
        &self,
        doc: &Handle,
        base: &VersionTag,
        addition: &[u8],
        stop: &Stop,
    ) -> Result<Appended, HostError> {
        let made = self.host.append(doc, base, addition, stop)?;
        retimed(&self.path, 1);
        Ok(made)
    }
}

/// the version an append told is the current one and reads whole, though the server has given
/// the file another time. Catches an own write taken for another program's.
#[test]
fn a_server_that_moves_the_time_keeps_the_contract() {
    // Short, for each reading is a round trip where the test runs on a share.
    let bytes = b"%PDF-1.7\na document\n";
    let file = TempFile::new(bytes);
    let host = DiskHost::new();
    let doc = host.handle(file.path()).expect("the file registers");
    shown(&host, &doc, bytes);
    let path = file.path().to_path_buf();
    let failures = suite::check(&Moving { host, path }, &doc, bytes);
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
        stop: &Stop,
    ) -> Result<Appended, HostError> {
        match self.mutant {
            Mutant::StaleBase => {
                let current = self.host.describe(doc)?.version;
                self.host.append(doc, &current, addition, stop)
            }
            _ => self.host.append(doc, base, addition, stop),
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
        stop: &Stop,
    ) -> Result<Appended, HostError> {
        let digest = self.host.describe(doc)?.digest;
        let new = self.host.append(doc, base, addition, stop)?;
        let info = match self.mutant {
            MemoryMutant::DigestKept => DocumentInfo { digest, ..new.info },
            MemoryMutant::NoBase => DocumentInfo {
                base: None,
                ..new.info
            },
            _ => new.info,
        };
        Ok(Appended { info, ..new })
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
        host.append(&doc, &base, b"\n% remark\n", &Stop::new()),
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
            host.append(&doc, &base, b"\n% remark\n", &Stop::new())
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

/// a stop ends the wait for a file another program holds and the wait for an append of this
/// host, in a read too, with nothing written. Catches a thread that waits for ever.
#[test]
fn a_stop_ends_the_wait_for_a_lock() {
    let bytes = document();
    let file = TempFile::new(&bytes);
    let host = Arc::new(DiskHost::new());
    let doc = host.handle(file.path()).expect("the file registers");
    let base = host.describe(&doc).expect("the file describes").version;
    let other = OpenOptions::new()
        .read(true)
        .write(true)
        .open(file.path())
        .expect("the other program opens the file");
    other.lock().expect("the other program locks the file");
    // One call of the host in a thread of its own, with its stop, and its error once it has ended.
    type Call = fn(&DiskHost, &Handle, &VersionTag, &Stop) -> Option<HostError>;
    let append: Call = |host, doc, base, stop| host.append(doc, base, b"\n%\n", stop).err();
    let read: Call = |host, doc, base, stop| host.read(doc, base, 0..9, stop).err();
    let begin = |call: Call| {
        let (ends, ended) = mpsc::channel();
        let stop = Stop::new();
        let (host, doc, base, heard) = (Arc::clone(&host), doc.clone(), base.clone(), stop.clone());
        thread::spawn(move || ends.send(call(&host, &doc, &base, &heard)));
        (stop, ended)
    };
    let (first_stop, first) = begin(append);
    // Stands at the file's lock by now, with the host's own mutex. Where it does not yet, the second
    // append stands at the file's lock instead: a slow machine sees less but is never red.
    thread::sleep(Duration::from_millis(100));
    let waits = [("append after append", append), ("read", read)].map(|(of, call)| {
        let (stop, ended) = begin(call);
        (of, stop, ended)
    });
    thread::sleep(Duration::from_millis(100));
    let last = ("append", first_stop, first);
    for (of, stop, ended) in waits.into_iter().chain([last]) {
        assert_eq!(ended.try_recv(), Err(mpsc::TryRecvError::Empty), "{of}");
        stop.stop();
        let got = ended.recv_timeout(Duration::from_secs(20));
        assert_eq!(got, Ok(Some(HostError::Stopped)), "{of}");
    }
    drop(other);
    assert_eq!(fs::read(file.path()).expect("the file reads"), bytes);
}

/// while an append waits for the lock, the program that holds it saves by renaming: the old
/// file gets a second name and a new one takes the place. The addition goes into neither. Catches
/// one written into the other program's backup and told as saved.
#[cfg(unix)]
#[test]
fn an_append_does_not_follow_a_renamed_file() {
    const ADDITION: &[u8] = b"\n% remark\n";
    let bytes = document();
    for same_look in [false, true] {
        let file = TempFile::new(&bytes);
        let backup = TempFile::new(b"");
        let host = Arc::new(DiskHost::new());
        let doc = host.handle(file.path()).expect("the file registers");
        let base = host.describe(&doc).expect("the file describes").version;
        let other = fs::File::open(file.path()).expect("the other program opens the file");
        other.lock().expect("the other program locks the file");
        let append = thread::spawn({
            let (host, doc) = (Arc::clone(&host), doc.clone());
            move || host.append(&doc, &base, ADDITION, &Stop::new())
        });
        // The append stands at the lock of the old file by then.
        thread::sleep(Duration::from_millis(200));
        let time = other
            .metadata()
            .and_then(|meta| meta.modified())
            .expect("a time");
        fs::rename(file.path(), backup.path()).expect("the backup is made");
        let mut new = bytes.clone();
        new.reverse();
        if !same_look {
            // As long as the old file with the addition: the length alone does not tell it.
            new.extend_from_slice(ADDITION);
        }
        fs::write(file.path(), &new).expect("the new file is written");
        let placed = OpenOptions::new()
            .write(true)
            .open(file.path())
            .expect("it opens");
        let time = match same_look {
            true => time,
            false => time + Duration::from_secs(1),
        };
        placed.set_modified(time).expect("the time is set");
        other.unlock().expect("the lock is released");
        let got = append.join().expect("the append does not panic");
        assert_eq!(got, Err(HostError::Changed), "the same look: {same_look}");
        let left = fs::read(backup.path()).expect("the backup reads");
        assert_eq!(left, bytes, "the same look: {same_look}");
        assert_eq!(fs::read(file.path()).expect("the file reads"), new);
    }
}

/// three additions built on one version of a file land one after another, though no window
/// has shown the versions between. Catches a save refused though nobody else wrote.
#[test]
fn additions_in_a_row_build_on_one_version() {
    let file = TempFile::new(&document());
    let host = DiskHost::new();
    let doc = host.handle(file.path()).expect("the file registers");
    let built_on = shown(&host, &doc, &document());
    let mut want = document();
    for _ in 0..3 {
        let mut build = |info: &DocumentInfo| {
            let addition = remark(info);
            want.extend_from_slice(&addition);
            Ok::<_, HostError>(addition)
        };
        append_rebuilt(&host, &doc, &built_on, 1, &Stop::new(), &mut build)
            .expect("the addition is appended");
    }
    assert_eq!(fs::read(file.path()).expect("the file reads"), want);
}

/// saves in a row go through wherever the server moves the time: before anything is made here,
/// after an append for good, for a while only, and once the window shows the last save. Catches a save
/// refused, into a copy or after a write cut back too, though nobody else wrote.
#[test]
fn saves_in_a_row_outlast_a_server_that_moves_the_time() {
    let file = TempFile::new(&document());
    let host = DiskHost::new();
    let doc = host.handle(file.path()).expect("the file registers");
    let mut built_on = shown(&host, &doc, &document());
    let mut want = document();
    for save in 1..=4 {
        let told = fs::metadata(file.path()).and_then(|meta| meta.modified());
        let told = told.expect("a time");
        if save == 4 {
            let last = host.describe(&doc).expect("the file describes").version;
            host.hold(&doc, &last, want.len() as u64, Digest::of(&want));
            built_on = last;
        }
        retimed(file.path(), save);
        let mut build = |info: &DocumentInfo| {
            let read = host.read(&doc, &info.version, 0..info.length, &Stop::new())?;
            assert_eq!(read, want, "save {save}");
            if save == 3 {
                let file = OpenOptions::new().write(true).open(file.path());
                file.and_then(|file| file.set_modified(told))
                    .expect("the time is set back");
            }
            let addition = remark(info);
            want.extend_from_slice(&addition);
            Ok::<_, HostError>(addition)
        };
        let made = append_rebuilt(&host, &doc, &built_on, 1, &Stop::new(), &mut build);
        assert!(made.is_ok(), "save {save}: {made:?}");
    }
    assert_eq!(fs::read(file.path()).expect("the file reads"), want);
}

/// another program changes one byte under our own addition, and the length stays: the next
/// addition is refused, the file is as that program left it, and is told as its version from then on.
/// Catches a time forgiven, a comparison of the end alone, and a host that claims its version for ever.
#[test]
fn a_byte_changed_under_an_own_addition_is_changed() {
    let file = TempFile::new(&document());
    let host = DiskHost::new();
    let doc = host.handle(file.path()).expect("the file registers");
    let base = shown(&host, &doc, &document());
    let own = host
        .append(&doc, &base, b"\n% remark\n", &Stop::new())
        .expect("the append is written")
        .info;
    let mut changed = fs::read(file.path()).expect("the file reads");
    changed[700] ^= 1;
    fs::write(file.path(), &changed).expect("the change is written");
    retimed(file.path(), 1);
    let mut build = |_: &DocumentInfo| Ok::<_, HostError>(b"% lost\n".to_vec());
    let got = append_rebuilt(&host, &doc, &base, 3, &Stop::new(), &mut build);
    assert_eq!(got, Err(HostError::Changed));
    assert_eq!(fs::read(file.path()).expect("the file reads"), changed);
    let now = host.describe(&doc).expect("the file describes");
    assert_eq!((now.version != own.version, now.base), (true, None));
    let read = host.read(&doc, &now.version, 0..now.length, &Stop::new());
    assert_eq!(read, Ok(changed));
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
    (doc, outcome.map(|made| made.info), given)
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

/// What the report's second process does, `ask` or `rename`, and to which file: by the environment.
const DOES: &str = "IFPDF_SHARE_SECOND_DOES";
const TO: &str = "IFPDF_SHARE_SECOND_TO";

/// This test program once more, as another process with the file at `path`; it speaks by its errors.
fn second(does: &str, path: &Path) -> Child {
    let program = std::env::current_exe().expect("the test program");
    let mut second = Command::new(program);
    second
        .args([
            "--exact",
            "--ignored",
            "--nocapture",
            "a_shared_folder_reports_itself",
        ])
        .env(DOES, does)
        .env(TO, path)
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    second.spawn().expect("the second process starts")
}

/// What the second process does.
fn as_second(does: &str, path: &Path) {
    let file = OpenOptions::new().read(true).write(true).open(path);
    let file = file.expect("it opens");
    if does == "ask" {
        eprintln!("asked by another process: {:?}", file.try_lock());
        return;
    }
    file.lock().expect("it locks");
    eprintln!("locked");
    thread::sleep(Duration::from_secs(1));
    renamed_away(path);
    file.unlock().expect("it unlocks");
}

/// The file at `path` gets another name, and one of another length takes its place.
fn renamed_away(path: &Path) {
    fs::rename(path, path.with_extension("backup")).expect("it is renamed");
    fs::write(path, b"another program's").expect("another takes its place");
}

/// Prints the time of the file at `path`, by the path and by a file held open, for 3 s, whenever one of
/// them is another.
fn times(path: &Path) {
    let since = Instant::now();
    let time = |of: std::io::Result<fs::Metadata>| {
        let time = of.and_then(|of| of.modified()).ok()?;
        time.duration_since(UNIX_EPOCH).ok()
    };
    let (mut held, mut last) = (None, None);
    while since.elapsed() < Duration::from_secs(3) {
        let by_path = time(fs::metadata(path));
        let held = held.get_or_insert_with(|| fs::File::open(path).expect("it opens"));
        let now = (by_path, time(held.metadata()));
        if last != Some(now) {
            println!(
                "  {:?}: by the path {:?}, by the file {:?}",
                since.elapsed(),
                now.0,
                now.1
            );
            last = Some(now);
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// A look at a network folder, by hand: `TMPDIR=<the folder> … a_shared_folder --ignored --nocapture`
/// prints how long a save and a reading take, when the server gives a file another time, whether
/// another process is held off by the lock, and what fails where the file was renamed away. It judges
/// nothing.
#[test]
#[ignore = "by hand, with TMPDIR on a share"]
fn a_shared_folder_reports_itself() {
    if let (Ok(does), Some(path)) = (std::env::var(DOES), std::env::var_os(TO)) {
        return as_second(&does, Path::new(&path));
    }
    let open = |path: &Path| {
        let file = OpenOptions::new().read(true).write(true).open(path);
        file.expect("it opens")
    };
    let file = TempFile::new(&document());
    let host = DiskHost::new();
    let doc = host.handle(file.path()).expect("the file registers");
    let base = shown(&host, &doc, &document());
    for save in 1..=6 {
        let since = Instant::now();
        let mut build = |info: &DocumentInfo| Ok::<_, HostError>(remark(info));
        let made = append_rebuilt(&host, &doc, &base, 1, &Stop::new(), &mut build);
        println!("save {save}, {:?}: {made:?}", since.elapsed());
        // The first three follow one another at once.
        if save > 3 {
            times(file.path());
        }
    }
    let now = host.describe(&doc).expect("the file describes");
    for reading in ["the first reading", "the next"] {
        let since = Instant::now();
        let read = host.read(&doc, &now.version, 0..now.length, &Stop::new());
        println!(
            "{reading}, {:?}: {:?}",
            since.elapsed(),
            read.map(|read| read.len())
        );
    }

    let copy = TempFile::new(b"");
    fs::remove_file(copy.path()).expect("it is removed");
    let mut new = fs::File::create(copy.path()).expect("a new file");
    new.write_all(&document()).expect("it is written");
    println!("a copy: {:?}", new.sync_all());
    times(copy.path());
    drop(new);
    println!("the copy, closed:");
    times(copy.path());

    let one = open(file.path());
    println!("a lock: {:?}", one.try_lock());
    // Before a second handle here: closing that one seems to give the server's lock back.
    let said = second("ask", file.path())
        .wait_with_output()
        .expect("it ends");
    println!("{}", String::from_utf8_lossy(&said.stderr));
    println!("a second handle: {:?}", open(file.path()).try_lock());
    drop(one);

    let away = TempFile::new(&document());
    let _backup = TempFile(away.path().with_extension("backup"));
    let mut held = open(away.path());
    println!("a file renamed away, its lock: {:?}", held.try_lock());
    renamed_away(away.path());
    println!("  its look: {:?}", held.metadata().map(|of| of.len()));
    println!("  its end: {:?}", held.seek(SeekFrom::End(0)));
    println!("  a write: {:?}", held.write_all(b"% remark\n"));
    println!("  the sync: {:?}", held.sync_all());
    println!(
        "  the length back: {:?}",
        held.set_len(document().len() as u64)
    );
    println!("  the time back: {:?}", held.set_modified(UNIX_EPOCH));
    println!("  the unlock: {:?}", held.unlock());
    drop(held);

    let away = TempFile::new(&document());
    let _backup = TempFile(away.path().with_extension("backup"));
    let doc = host.handle(away.path()).expect("the file registers");
    let base = shown(&host, &doc, &document());
    let mut other = second("rename", away.path());
    let mut said = String::new();
    let mut lines = BufReader::new(other.stderr.take().expect("its errors"));
    lines.read_line(&mut said).expect("it speaks");
    let got = host.append(&doc, &base, b"% remark\n", &Stop::new());
    println!("another process: {}; an append then: {got:?}", said.trim());
    println!("  it ended: {:?}", other.wait());
}
