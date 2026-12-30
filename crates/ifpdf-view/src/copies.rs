//! One copy of the program for each user, login session and identity on Windows and Linux: a start
//! beside a running copy gives it its files and ends ([`start`], [`rule`]). What goes between them
//! is one [`Request`] and a yes or no, by a channel of each system: `platform::pipe` and
//! `platform::session_bus`. No file is lost: where the running copy does not take the files in
//! time, the start opens a window of its own.
//!
//! On macOS the system itself gives the running program its files (`platform::macos`); there only a
//! program with parameters of its own has a channel, `platform::socket`, and only a start with a
//! value gives by it.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use ifpdf_view_commands::Values;

use crate::{Identity, PARAMETERS, VALUE};

/// How long a start tries to give its files away. After 5 s without an answer both systems call a
/// program hung themselves
/// (<https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-ishungappwindow>;
/// `check-alive-timeout`,
/// <https://github.com/GNOME/mutter/blob/main/data/org.gnome.mutter.gschema.xml.in>).
pub(crate) const BOUND: Duration = Duration::from_secs(5);
/// How much longer it waits for an answer already on its way.
pub(crate) const GRACE: Duration = Duration::from_millis(500);
/// The pause before it asks again.
pub(crate) const PAUSE: Duration = Duration::from_millis(20);
/// The most paths of one request.
pub(crate) const PATHS: usize = 4096;
/// The most bytes they take together.
pub(crate) const BYTES: usize = 1 << 20;
/// With the value `1` the process is a copy of its own: it gives its files to nobody and takes
/// nobody's. For probes on a machine where another copy may run.
const OWN_COPY: &str = "IFPDF_VIEW_OWN_COPY";

/// What a start asks of the running copy: to open the files, or with none to show a window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Request {
    /// The [`clock`]'s time after which it is not to be taken: the start has its own window then.
    pub(crate) until: u64,
    /// Absolute.
    pub(crate) paths: Vec<PathBuf>,
    /// The right to come to the front, on Linux.
    pub(crate) token: Option<String>,
    /// What the start gives for the program's own parameters: foreign text. Its `Debug` hides it.
    pub(crate) values: Values,
}

impl Request {
    /// Whether it keeps the limits: absolute paths and named values, no more and no longer than
    /// allowed, a name once. The start asks nothing else, and the running copy takes nothing else.
    pub(crate) fn is_sound(&self) -> bool {
        let bytes = self.paths.iter().map(|path| path.as_os_str().len()).sum();
        let of_a_value = |(at, (name, value)): (usize, (&str, &str))| {
            crate::names_a_parameter(name)
                && value.len() <= VALUE
                && self
                    .values
                    .iter()
                    .take(at)
                    .all(|(before, _)| before != name)
        };
        fits(self.paths.len(), bytes)
            && self.paths.iter().all(|path| path.is_absolute())
            && self.values.iter().len() <= PARAMETERS
            && self.values.iter().enumerate().all(of_a_value)
    }

    /// Whether it is one for a program whose parameters are `named`: sound, and without a value for
    /// another.
    pub(crate) fn is_for(&self, named: &[&str]) -> bool {
        self.is_sound() && self.values.iter().all(|(name, _)| named.contains(&name))
    }

    /// Whether the start still waits for it. A time later than any start would name is none.
    pub(crate) fn is_in_time(&self) -> bool {
        let now = clock();
        now < self.until && self.until <= now.saturating_add(millis(BOUND))
    }
}

/// Whether so many paths of so many bytes together may go in one request.
pub(crate) fn fits(paths: usize, bytes: usize) -> bool {
    paths <= PATHS && bytes <= BYTES
}

/// The machine's own clock in milliseconds, the same for every process.
pub(crate) fn clock() -> u64 {
    #[cfg(target_os = "windows")]
    {
        // SAFETY: a call without arguments that cannot fail.
        #[allow(unsafe_code)]
        unsafe {
            windows_sys::Win32::System::SystemInformation::GetTickCount64()
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
        let whole = u64::try_from(now.tv_sec).unwrap_or_default() * 1000;
        whole + u64::try_from(now.tv_nsec).unwrap_or_default() / 1_000_000
    }
}

pub(crate) fn millis(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

/// The answer to a claim of the channel.
#[derive(Debug)]
pub(crate) enum Claimed<C> {
    /// This is the running copy.
    Mine(C),
    Another,
    /// There can be none here.
    NoChannel,
}

/// What became of a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Given {
    Taken,
    /// The running copy is ending, is being updated, or has too much to do.
    NotNow,
    /// It has ended.
    Gone,
    Refused,
}

/// What a start does.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Start<C> {
    /// It ends: the running copy has its files.
    Given,
    /// It opens its own window; with a claim it is the running copy, at once or after the one that
    /// is.
    Stay(Option<C>),
}

/// Where a start stands before it asks anybody.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stands {
    /// A copy of its own.
    Apart,
    /// An update is under way, or its failure is not told yet: it gives its files to nobody.
    Updating,
    /// On macOS, without a value: the system brings the files itself. It gives nothing.
    Silent,
    Free,
}

/// The rule of a start. `claim` and `give` run on a thread, for `give` waits as long as the other
/// copy is silent: after `bound` neither begins, and after `grace` more nothing is waited for; a
/// claim that comes later is dropped. `queue` claims once more, by a place in the queue where the
/// system has one.
pub(crate) fn rule<C: Send + 'static>(
    stands: Stands,
    (bound, grace): (Duration, Duration),
    mut claim: impl FnMut() -> Claimed<C> + Send + 'static,
    mut give: impl FnMut(u64) -> Given + Send + 'static,
    queue: impl FnOnce() -> Option<C>,
) -> Start<C> {
    match stands {
        Stands::Apart => return Start::Stay(None),
        Stands::Updating | Stands::Silent => return Start::Stay(queue()),
        Stands::Free => {}
    }
    let until = clock().saturating_add(millis(bound));
    let mut asked = move || {
        while clock() < until {
            match claim() {
                Claimed::Mine(claim) => return Some(Start::Stay(Some(claim))),
                Claimed::NoChannel => return Some(Start::Stay(None)),
                Claimed::Another => {}
            }
            if clock() >= until {
                return None;
            }
            match give(until) {
                Given::Taken => return Some(Start::Given),
                Given::Refused => return None,
                Given::NotNow | Given::Gone => std::thread::sleep(PAUSE),
            }
        }
        None
    };
    let (tell, told) = mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("another copy".to_string())
        .spawn(move || drop(tell.send(asked())));
    if let Err(error) = thread {
        tracing::warn!(%error, "the running copy is not asked");
    }
    match told.recv_timeout(bound + grace) {
        Ok(Some(start)) => start,
        Ok(None) | Err(_) => Start::Stay(queue()),
    }
}

/// What a program knows of its own update.
#[derive(Clone, Debug)]
pub(crate) struct Updating {
    state: Option<PathBuf>,
    build: Option<ifpdf_view_updates::Build>,
}

impl Updating {
    /// Of the program `identity` with the state folder `state`.
    pub(crate) fn of(identity: &Identity, state: Option<PathBuf>) -> Updating {
        let number = identity.build.as_ref().map_or(0, |build| build.number);
        let build = ifpdf_view_updates::Build::new(&identity.version, number);
        Updating { state, build }
    }

    /// Whether an update is under way: the running copy takes no files then.
    pub(crate) fn is_under_way(&self) -> bool {
        (self.state.as_deref())
            .is_some_and(|state| ifpdf_view_updates::replace::under_way(state, self.build.as_ref()))
    }

    /// Whether the last one failed and this start is to tell it.
    fn failure_is_untold(&self) -> bool {
        (self.state.as_deref().zip(self.build.as_ref()))
            .is_some_and(|(state, build)| ifpdf_view_updates::replace::failure_untold(state, build))
    }
}

#[cfg(target_os = "windows")]
use crate::platform::pipe as channel;
#[cfg(target_os = "linux")]
use crate::platform::session_bus as channel;
#[cfg(target_os = "macos")]
use crate::platform::socket as channel;

pub(crate) use channel::Claim;

/// The start of the program `identity` with the `files` and the `values` of its command line and the
/// activation `token` of its environment.
pub(crate) fn start(
    identity: &Identity,
    updating: &Updating,
    files: &[PathBuf],
    values: &Values,
    token: Option<&str>,
) -> Start<Claim> {
    let began = std::time::Instant::now();
    #[cfg(target_os = "windows")]
    let elevated = channel::is_elevated();
    #[cfg(not(target_os = "windows"))]
    let elevated = false;
    let stands = if elevated || is_own_copy(std::env::var_os(OWN_COPY).as_deref()) {
        Stands::Apart
    } else if updating.is_under_way() || updating.failure_is_untold() {
        Stands::Updating
    } else if cfg!(target_os = "macos") && values.is_empty() {
        Stands::Silent
    } else {
        Stands::Free
    };
    let request = Request {
        until: 0,
        paths: files.iter().map(absolute).collect(),
        token: token.map(str::to_string),
        values: values.clone(),
    };
    #[cfg(target_os = "macos")]
    let channel = channel::Channel::of(identity, updating.state.as_deref());
    #[cfg(not(target_os = "macos"))]
    let channel = channel::Channel::of(identity);
    let start = match channel {
        Some(channel) => {
            let (claiming, giving) = (channel.clone(), channel.clone());
            rule(
                stands,
                (BOUND, GRACE),
                move || claiming.claim(),
                move |until| {
                    let request = Request {
                        until,
                        ..request.clone()
                    };
                    match request.is_sound() {
                        true => giving.give(&request),
                        false => Given::Refused,
                    }
                },
                move || channel.queue(),
            )
        }
        None => Start::Stay(None),
    };
    let outcome = match &start {
        Start::Given => "given to the running copy",
        Start::Stay(Some(_)) => "the running copy",
        Start::Stay(None) => "a copy of its own",
    };
    let ms = began.elapsed().as_secs_f64() * 1000.0;
    tracing::info!(outcome, ?stands, ms, "the start beside other copies");
    start
}

/// The path as another process, or an extension, is given it.
pub(crate) fn absolute(path: &PathBuf) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.clone())
}

fn is_own_copy(value: Option<&OsStr>) -> bool {
    value.is_some_and(|value| value == "1")
}

/// The bytes between two copies where the channel carries bytes alone: the pipe of Windows, the
/// socket of macOS. A start writes one request and reads one byte.
///
/// Whatever its version, a request begins with that version and the length of the rest, four bytes
/// each, the lowest first. The rest of version 1: `until` in eight bytes, the count of the paths in
/// four, and of each path the count of its units in four and the units, UTF-16 on Windows and bytes
/// elsewhere. Version 2, only for a start with values, since a copy of before refuses it: after
/// that the count of the values in four, and of each its name and its value, UTF-8, each after its
/// count of bytes in four.
#[cfg(any(target_os = "windows", target_os = "macos"))]
pub(crate) mod bytes {
    use std::ffi::{OsStr, OsString};
    use std::io::{self, Read, Write};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use ifpdf_view_commands::Values;

    use super::{BYTES, Given, PATHS, PAUSE, Request};
    use crate::{NAME, PARAMETERS, VALUE};

    /// The bytes of a unit of a path.
    const UNIT: usize = if cfg!(windows) { 2 } else { 1 };
    /// The longest rest of a request.
    const REST: usize = 8 + 4 + 4 * PATHS + UNIT * BYTES + 4 + PARAMETERS * (4 + NAME + 4 + VALUE);
    const NOT_NOW: u8 = 0;
    const TAKEN: u8 = 1;
    const REFUSED: u8 = 2;
    /// The connections served at once.
    const SERVED: usize = 32;

    /// One of the connections served.
    pub(crate) struct One(Arc<AtomicUsize>);

    impl One {
        /// Waits until there is room for one more.
        pub(crate) fn wait(served: &Arc<AtomicUsize>) {
            while served.load(Ordering::Acquire) >= SERVED {
                std::thread::sleep(PAUSE);
            }
        }

        pub(crate) fn of(served: &Arc<AtomicUsize>) -> One {
            served.fetch_add(1, Ordering::AcqRel);
            One(served.clone())
        }
    }

    impl Drop for One {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::AcqRel);
        }
    }

    /// Writes the `request` to the running copy and waits for its answer.
    pub(crate) fn ask(mut stream: impl Read + Write, request: &[u8]) -> Given {
        let mut answer = [0];
        let asked = stream.write_all(request);
        match asked.and_then(|()| stream.read_exact(&mut answer)) {
            Ok(()) => match answer {
                [TAKEN] => Given::Taken,
                [NOT_NOW] => Given::NotNow,
                _ => Given::Refused,
            },
            Err(_) => Given::Gone,
        }
    }

    /// Reads one request and answers it: what is none for the parameters `named` is refused, any
    /// other by what `take` says. An error: it was cut short.
    pub(crate) fn answer(
        mut stream: impl Read + Write,
        named: &[&str],
        take: &impl Fn(Request) -> bool,
    ) -> io::Result<()> {
        let mut head = [0; 8];
        stream.read_exact(&mut head)?;
        let mut head = &head[..];
        let version = number(&mut head);
        let length = number(&mut head).and_then(|length| usize::try_from(length).ok());
        // Nothing is set aside for one that is too long.
        let length = length.filter(|length| *length <= REST);
        let request = match length {
            Some(length) => {
                let mut rest = vec![0; length];
                // One of another version too: what asks writes to the end before it reads.
                stream.read_exact(&mut rest)?;
                version.and_then(|version| read(version, &rest))
            }
            None => None,
        };
        let answer = match request.filter(|request| request.is_for(named)) {
            Some(request) => match take(request) {
                true => TAKEN,
                false => NOT_NOW,
            },
            None => {
                tracing::info!(?version, "what another copy asked is no request");
                REFUSED
            }
        };
        stream.write_all(&[answer])
    }

    /// The bytes of a request.
    pub(crate) fn written(request: &Request) -> Vec<u8> {
        let four = |number: usize| u32::try_from(number).unwrap_or(u32::MAX).to_le_bytes();
        let mut rest = request.until.to_le_bytes().to_vec();
        rest.extend(four(request.paths.len()));
        for path in &request.paths {
            let units = units(path.as_os_str());
            rest.extend(four(units.len() / UNIT));
            rest.extend(units);
        }
        let mut version = 1_u32;
        if !request.values.is_empty() {
            version = 2;
            rest.extend(four(request.values.iter().len()));
            for text in (request.values.iter()).flat_map(|(name, value)| [name, value]) {
                rest.extend(four(text.len()));
                rest.extend(text.as_bytes());
            }
        }
        [&version.to_le_bytes()[..], &four(rest.len()), &rest].concat()
    }

    /// The request in the rest of one of the `version`; none where a count does not fit it.
    fn read(version: u32, rest: &[u8]) -> Option<Request> {
        let rest = &mut &*rest;
        let until = u64::from_le_bytes(cut(rest, 8)?.try_into().ok()?);
        let count = usize::try_from(number(rest)?).ok()?;
        if !(1..=2).contains(&version) || count > PATHS {
            return None;
        }
        let mut paths = Vec::with_capacity(count);
        for _ in 0..count {
            let length = usize::try_from(number(rest)?).ok()?.checked_mul(UNIT)?;
            paths.push(PathBuf::from(name(cut(rest, length)?)));
        }
        let mut values = Vec::new();
        if version == 2 {
            let count = usize::try_from(number(rest)?).ok()?;
            if count > PARAMETERS {
                return None;
            }
            let mut text = || {
                let length = usize::try_from(number(rest)?).ok()?;
                Some(std::str::from_utf8(cut(rest, length)?).ok()?.to_string())
            };
            for _ in 0..count {
                values.push((text()?, text()?));
            }
        }
        rest.is_empty().then_some(Request {
            until,
            paths,
            token: None,
            values: Values::new(values),
        })
    }

    #[cfg(windows)]
    fn units(name: &OsStr) -> Vec<u8> {
        use std::os::windows::ffi::OsStrExt as _;
        name.encode_wide().flat_map(u16::to_le_bytes).collect()
    }

    #[cfg(windows)]
    fn name(units: &[u8]) -> OsString {
        use std::os::windows::ffi::OsStringExt as _;
        let units = units.as_chunks().0.iter();
        let units: Vec<u16> = units.map(|unit| u16::from_le_bytes(*unit)).collect();
        OsString::from_wide(&units)
    }

    #[cfg(not(windows))]
    fn units(name: &OsStr) -> Vec<u8> {
        std::os::unix::ffi::OsStrExt::as_bytes(name).to_vec()
    }

    #[cfg(not(windows))]
    fn name(units: &[u8]) -> OsString {
        std::os::unix::ffi::OsStringExt::from_vec(units.to_vec())
    }

    fn cut<'a>(rest: &mut &'a [u8], length: usize) -> Option<&'a [u8]> {
        let (cut, left) = rest.split_at_checked(length)?;
        *rest = left;
        Some(cut)
    }

    fn number(rest: &mut &[u8]) -> Option<u32> {
        Some(u32::from_le_bytes(cut(rest, 4)?.try_into().ok()?))
    }
}

/// The files of the command line, then those the system gave in the launch, each once.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn joined(files: Vec<PathBuf>, came: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut joined: Vec<PathBuf> = Vec::new();
    for file in files.into_iter().chain(came) {
        let same = |other: &PathBuf| absolute(other) == absolute(&file);
        if !joined.iter().any(same) {
            joined.push(file);
        }
    }
    joined
}

/// Which build of the program: a development build and a release build stand apart.
pub(crate) fn build(identity: &Identity) -> &'static str {
    match identity.build {
        Some(_) => "release",
        None => "dev",
    }
}

/// The pipe's name for the person `sid` in the login session `session`; none over the system's
/// 256 characters (<https://learn.microsoft.com/en-us/windows/win32/ipc/pipe-names>).
#[cfg(any(target_os = "windows", test))]
pub(crate) fn pipe_name(identity: &Identity, session: u32, sid: &str) -> Option<String> {
    let name = format!(
        r"\\.\pipe\{}.{}.{session}.{sid}",
        identity.id,
        build(identity)
    );
    (name.encode_utf16().count() <= 256).then_some(name)
}

/// The name on the session bus, which every login session of the person may share: so the
/// `display` is in it. Under the program's own ID, where a Flatpak may own names
/// (<https://docs.flatpak.org/en/latest/sandbox-permissions.html>). None over the 255 characters
/// of the bus (<https://dbus.freedesktop.org/doc/dbus-specification.html>, "Bus names").
#[cfg(any(target_os = "linux", test))]
pub(crate) fn bus_name(identity: &Identity, flatpak: bool, display: &str) -> Option<String> {
    let place = if flatpak { "flatpak" } else { "host" };
    let element = ["copy", &identity.id, build(identity), place, display].join("_");
    let allowed = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let element = element.replace(|c| !allowed(c), "_");
    let name = format!("{}.{element}", identity.app_id.unwrap_or(crate::APP_ID));
    (name.len() <= 255).then_some(name)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Instant;

    use super::*;

    /// A bound that decides nothing: for what is not about how long a start waits. An answer lost
    /// for good costs it.
    pub(crate) const LONG: Duration = Duration::from_secs(60);

    /// A claim whose end is seen.
    #[derive(Debug)]
    struct Held(Arc<AtomicBool>);

    impl Drop for Held {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    /// the rule of a start, each row a branch of its own. Lost here, a file never opens; a wait
    /// where none is due is felt at every start.
    #[test]
    fn a_start() {
        use Given::{Gone, NotNow, Refused, Taken};
        // What stands in the way of the claim, by turns, then nothing; what the running copy
        // answers by turns.
        struct Row {
            name: &'static str,
            stands: Stands,
            others: usize,
            answers: &'static [Given],
            /// `None`: given; else whether it has the claim, and whether by the queue.
            stays: Option<Option<&'static str>>,
        }
        let row = |name, stands, others, answers, stays| Row {
            name,
            stands,
            others,
            answers,
            stays,
        };
        let free = Stands::Free;
        let table = [
            row("nobody there", free, 0, &[][..], Some(Some("claim"))),
            row("taken", free, 9, &[Taken], None),
            row(
                "not now, then gone",
                free,
                3,
                &[NotNow, NotNow, Gone],
                Some(Some("claim")),
            ),
            row("refused", free, 9, &[Refused], Some(Some("queue"))),
            row("updating", Stands::Updating, 9, &[], Some(Some("queue"))),
            row("apart", Stands::Apart, 0, &[], Some(None)),
        ];
        for row in table {
            let (claims, gives) = (AtomicUsize::new(0), Arc::new(AtomicUsize::new(0)));
            let given = gives.clone();
            let began = Instant::now();
            let start = rule(
                row.stands,
                (LONG, LONG),
                move || match claims.fetch_add(1, Ordering::SeqCst) < row.others {
                    true => Claimed::Another,
                    false => Claimed::Mine("claim"),
                },
                move |_| row.answers[given.fetch_add(1, Ordering::SeqCst)],
                || Some("queue"),
            );
            let expected = row.stays.map_or(Start::Given, Start::Stay);
            assert_eq!(start, expected, "{}", row.name);
            assert_eq!(gives.load(Ordering::SeqCst), row.answers.len());
            assert!(began.elapsed() < Duration::from_secs(5), "{}", row.name);
        }
        let none = rule(
            free,
            (LONG, LONG),
            || Claimed::<()>::NoChannel,
            |_| panic!("nobody to ask"),
            || panic!("no queue"),
        );
        assert_eq!(none, Start::Stay(None), "no channel");
    }

    /// a file named on the command line and brought by the launch of macOS is one.
    #[test]
    fn the_files_of_a_launch() {
        let files = |names: &[&str]| names.iter().map(PathBuf::from).collect::<Vec<_>>();
        let here = absolute(&PathBuf::from("b.pdf"));
        let mut came = files(&["/z.pdf", "/a.pdf"]);
        came.insert(1, here);
        assert_eq!(
            joined(files(&["b.pdf", "/a.pdf", "/c.pdf"]), came),
            files(&["b.pdf", "/a.pdf", "/c.pdf", "/z.pdf"])
        );
    }



    #[test]
    fn a_silent_copy() {
        let (bound, grace) = (Duration::from_millis(60), Duration::from_millis(40));
        let dropped = Arc::new(AtomicBool::new(false));
        let late = dropped.clone();
        let (release, held) = mpsc::channel::<()>();
        let began = Instant::now();
        let start = rule(
            Stands::Free,
            (bound, grace),
            move || {
                held.recv().ok();
                Claimed::Mine(Held(late.clone()))
            },
            |_| Given::Taken,
            || None,
        );
        assert!(began.elapsed() >= bound + grace);
        assert!(matches!(start, Start::Stay(None)));
        release.send(()).expect("the thread waits");
        while !dropped.load(Ordering::SeqCst) {
            assert!(began.elapsed() < Duration::from_secs(10), "not dropped");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// whose copy a name means. One name for two of these, and a development build takes a
    /// person's files.
    #[test]
    fn names() {
        let release = Identity {
            build: crate::Build::read(
                Some("2"),
                Some("0123456789ab"),
                Some("2026-12-07T19:39:45+01:00"),
            ),
            ..Identity::new("acme", "Acme", "1.0")
        };
        assert!(release.build.is_some());
        let dev = Identity {
            build: None,
            ..release.clone()
        };
        let other = Identity {
            id: "other".to_string(),
            ..release.clone()
        };
        let own = Identity {
            app_id: Some("org.acme.Own"),
            ..release.clone()
        };
        let long = Identity {
            id: "a".repeat(250),
            ..release.clone()
        };
        let sid = "S-1-5-21-1";
        let mut pipes = vec![
            pipe_name(&release, 1, sid),
            pipe_name(&dev, 1, sid),
            pipe_name(&other, 1, sid),
            pipe_name(&release, 2, sid),
            pipe_name(&release, 1, "S-1-5-21-2"),
        ];
        assert_eq!(
            pipes[0].as_deref(),
            Some(r"\\.\pipe\acme.release.1.S-1-5-21-1")
        );
        assert_eq!(pipe_name(&long, 1, sid), None);
        let mut buses = vec![
            bus_name(&release, false, "wayland-0"),
            bus_name(&dev, false, "wayland-0"),
            bus_name(&other, false, "wayland-0"),
            bus_name(&own, false, "wayland-0"),
            bus_name(&release, true, "wayland-0"),
            bus_name(&release, false, "wayland-1"),
        ];
        assert_eq!(bus_name(&long, false, ":0"), None);
        assert_eq!(
            bus_name(&own, false, "/run/a.b:0").as_deref(),
            Some("org.acme.Own.copy_acme_release_host__run_a_b_0")
        );
        for names in [&mut pipes, &mut buses] {
            let all = names.len();
            assert!(names.iter().all(Option::is_some), "{names:?}");
            names.sort();
            names.dedup();
            assert_eq!(names.len(), all, "{names:?}");
        }
    }


    pub(crate) mod shared {
        use super::*;
        use crate::copies::channel::Channel;

        /// The parameters the running copy of a test names.
        const NAMED: [&str; 2] = ["job", "note"];

        /// A path of the system's own form.
        fn path(name: &str) -> PathBuf {
            std::env::temp_dir().join(name)
        }

        /// The running copy of a test: it takes what a start still waits for and notes it. Not
        /// [`Request::is_in_time`]: that takes no time farther ahead than [`BOUND`], the product's
        /// rule for a foreign request, and a start with [`LONG`] would ask on until 5 s are left.
        pub(crate) fn serve(claim: Claim, taken: &Arc<Mutex<Vec<PathBuf>>>) {
            let taken = taken.clone();
            claim.serve(NAMED.to_vec(), move |request| {
                let takes = clock() < request.until;
                if takes {
                    let mut taken = taken.lock().expect("whole");
                    taken.extend(request.paths);
                }
                takes
            });
        }

        /// The requests in bytes that are none, given to the running copy by `ask`.
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        pub(crate) fn wrong_bytes(ask: impl Fn(&[u8]) -> Given) {
            use crate::copies::bytes::written;

            // As the start's rule does: the pipe is busy until its next instance waits.
            let ask = |request: &[u8]| loop {
                match ask(request) {
                    Given::NotNow => std::thread::sleep(PAUSE),
                    given => return given,
                }
            };
            // A length over the limit.
            assert_eq!(ask(&[1, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF]), Given::Refused);
            // Counts over what follows: of the paths, of the values.
            let paths = [&[1, 0, 0, 0, 12, 0, 0, 0][..], &[0; 8], &[0xFF; 4]].concat();
            assert_eq!(ask(&paths), Given::Refused);
            let values = [&[2, 0, 0, 0, 16, 0, 0, 0][..], &[0; 12], &[9, 0, 0, 0]].concat();
            assert_eq!(ask(&values), Given::Refused);
            let relative = Request {
                until: u64::MAX,
                paths: vec![PathBuf::from("a.pdf")],
                ..Request::default()
            };
            assert_eq!(ask(&written(&relative)), Given::Refused);
            let mut later = written(&Request::default());
            later[0] = 3;
            assert_eq!(ask(&later), Given::Refused, "a later version");
        }

        pub(crate) fn begin(
            channel: &Channel,
            bounds: (Duration, Duration),
            path: PathBuf,
        ) -> Start<Claim> {
            let (claiming, giving) = (channel.clone(), channel.clone());
            let queue = channel.clone();
            rule(
                Stands::Free,
                bounds,
                move || claiming.claim(),
                move |until| {
                    giving.give(&Request {
                        until,
                        paths: vec![path.clone()],
                        ..Request::default()
                    })
                },
                move || queue.queue(),
            )
        }

        fn mine(channel: &Channel) -> Claim {
            match channel.claim() {
                Claimed::Mine(claim) => claim,
                other => panic!("the channel is not free: {other:?}"),
            }
        }

        /// Eight starts at one moment: one is the running copy, and the paths of the others reach
        /// it, each once. Two running copies otherwise.
        pub(crate) fn eight_starts(channel: &Channel) {
            let taken = Arc::default();
            let gate = std::sync::Barrier::new(8);
            let stays: Vec<usize> = std::thread::scope(|scope| {
                let start = |at: usize| {
                    let (taken, gate) = (&taken, &gate);
                    move || {
                        gate.wait();
                        // Not the product's bound: past it a start stays, a second running copy.
                        match begin(channel, (LONG, GRACE), path(&at.to_string())) {
                            Start::Given => None,
                            Start::Stay(claim) => {
                                serve(claim.expect("the claim"), taken);
                                Some(at)
                            }
                        }
                    }
                };
                let threads: Vec<_> = (0..8).map(|at| scope.spawn(start(at))).collect();
                (threads.into_iter())
                    .filter_map(|thread| thread.join().expect("a start"))
                    .collect()
            });
            let [first] = stays[..] else {
                panic!("the running copies: {stays:?}")
            };
            let mut expected: Vec<PathBuf> = (0..8)
                .filter(|at| *at != first)
                .map(|at| path(&at.to_string()))
                .collect();
            expected.sort();
            let mut taken = taken.lock().expect("whole").clone();
            taken.sort();
            assert_eq!(taken, expected);
        }

        /// A running copy that reads and is silent holds a start for the bound and the grace, and
        /// does not take the request when it wakes: the start has opened the file by then.
        pub(crate) fn a_hung_copy(channel: &Channel) {
            let bounds = (Duration::from_millis(300), Duration::from_millis(200));
            let (tell, told) = mpsc::channel();
            let (wake, asleep) = mpsc::channel::<()>();
            let asleep = Mutex::new(asleep);
            mine(channel).serve(Vec::new(), move |request| {
                asleep.lock().expect("whole").recv().ok();
                let takes = request.is_in_time();
                tell.send(takes).ok();
                takes
            });
            let began = Instant::now();
            let start = begin(channel, bounds, path("a"));
            let took = began.elapsed();
            assert!(took >= bounds.0 + bounds.1, "{took:?}");
            // Not until the copy wakes, which it does below: far above the bounds, as a loaded
            // machine has taken 3.7 s.
            assert!(took < Duration::from_secs(30), "{took:?}");
            assert!(matches!(start, Start::Stay(_)), "{start:?}");
            wake.send(()).expect("it sleeps");
            let took = told.recv_timeout(crate::hang_tests::HANG);
            assert_eq!(took, Ok(false), "taken after the start gave up");
        }

        /// The running copy ends while a start waits for its answer: the start takes its place.
        pub(crate) fn a_copy_that_ends(channel: &Channel) {
            let claim = mine(channel);
            let start = std::thread::scope(|scope| {
                // Not the product's bound: past it a start stays without the claim.
                let start = scope.spawn(|| begin(channel, (LONG, GRACE), path("a")));
                std::thread::sleep(Duration::from_millis(100));
                drop(claim);
                start.join().expect("a start")
            });
            assert!(matches!(start, Start::Stay(Some(_))), "{start:?}");
        }

        /// A request with `values` that waits long.
        fn with(values: &[(&str, &str)]) -> Request {
            let owned = |(name, value): &(&str, &str)| (name.to_string(), value.to_string());
            Request {
                until: clock().saturating_add(millis(LONG)),
                values: Values::new(values.iter().map(owned).collect()),
                ..Request::default()
            }
        }

        /// the values of a start arrive as they were given, with its files, and what
        /// is written of the request for a log has none of them.
        pub(crate) fn a_start_with_values(channel: &Channel) {
            // Cyrillic letters take two bytes each.
            let long = format!("{}\n1", "ж".repeat(VALUE / 2 - 1));
            assert_eq!(long.len(), VALUE);
            let request = Request {
                paths: vec![path("a.pdf"), path("b.pdf")],
                ..with(&[("note", &long), ("job", "")])
            };
            let (tell, told) = mpsc::channel();
            let tell = Mutex::new(tell);
            mine(channel).serve(NAMED.to_vec(), move |request| {
                tell.lock().expect("whole").send(request).is_ok()
            });
            assert_eq!(channel.give(&request), Given::Taken);
            let came = told.recv_timeout(crate::hang_tests::HANG).expect("it came");
            assert_eq!(came, request);
            let written = format!("{came:?}");
            assert!(
                written.contains("note") && !written.contains('ж'),
                "{written}"
            );
        }

        /// The running copy goes on after what is no request (`wrong` gives it that), and takes a
        /// name that is not Unicode whole.
        pub(crate) fn after_no_request(channel: &Channel, name: PathBuf, wrong: impl FnOnce()) {
            let taken = Arc::default();
            serve(mine(channel), &taken);
            wrong();
            for values in [
                vec![("foreign", "17")],
                vec![("job", "17"), ("job", "17")],
                vec![("job", "7".repeat(VALUE + 1).leak())],
            ] {
                let request = with(&values);
                let given = loop {
                    match channel.give(&request) {
                        Given::NotNow => std::thread::sleep(PAUSE),
                        given => break given,
                    }
                };
                assert_eq!(given, Given::Refused, "{request:?}");
            }
            // Not the product's bound: past it a start stays, and its file is not given.
            let start = begin(channel, (LONG, GRACE), name.clone());
            assert!(matches!(start, Start::Given), "{start:?}");
            assert_eq!(*taken.lock().expect("whole"), [name]);
        }
    }
}
