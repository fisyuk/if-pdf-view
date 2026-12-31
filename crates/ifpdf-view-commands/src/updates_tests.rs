


use std::collections::VecDeque;
use std::io::Read as _;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ed25519_dalek::{Signer as _, SigningKey};
use ifpdf_view_host::Documents as _;
use ifpdf_view_updates::https::Blocked;
use ifpdf_view_updates::order::{self, LastCheck, Outcome};
use ifpdf_view_updates::replace::{self, Failed, Own, Reason, Uninstall, Way};
use ifpdf_view_updates::signed::{Description, Package, Program, compose, signed_bytes};
use ifpdf_view_updates::{Asked, Newest, Source, SourceError, Stop, System, Take, hex};
use serde_json::json;
use sha2::{Digest as _, Sha256};

use super::{
    Commits, Desktop, Handed, Portal, Prepared, Refusal, Replaces, Setup, UPDATE_CANCEL,
    UPDATE_CHECK, UPDATE_CHECKS, UPDATE_DOWNLOAD, UPDATE_INSTALL, UPDATE_PAUSE, UpdateCommands,
    UpdateState, UpdateStep, WAITS, answer,
};
use crate::jobs::Job;
use crate::reopen::WRITING;
use crate::{Arrangement, Error, SettingsTab, WindowRequest};

type Said<T> = Result<T, SourceError>;

/// A source in memory: each question takes the next answer of its row, the last one for good.
#[derive(Default)]
struct Memory {
    newest: Mutex<VecDeque<Said<Option<Newest>>>>,
    before: Mutex<VecDeque<Said<Option<String>>>>,
    /// How many bytes a try gives before its error; without one it gives all.
    file: Mutex<VecDeque<(usize, SourceError)>>,
    asked: [AtomicUsize; 3],
    /// The byte each try of the file began at.
    from: Mutex<Vec<u64>>,
}

fn next<T: Clone>(row: &Mutex<VecDeque<T>>) -> Option<T> {
    let mut row = row.lock().unwrap();
    match row.len() {
        0 => None,
        1 => row.front().cloned(),
        _ => row.pop_front(),
    }
}

const BYTES: &[u8] = b"the package of the update";

impl Source for Memory {
    fn sends(&self, _: &Asked<'_>) -> String {
        String::new()
    }

    fn newest(&self, _: &Asked<'_>, _: &Stop) -> Said<Option<Newest>> {
        self.asked[0].fetch_add(1, Ordering::Relaxed);
        next(&self.newest).unwrap_or(Ok(None))
    }

    fn before(&self, asked: &Asked<'_>, _: &Description, _: &Stop) -> Said<Option<String>> {
        self.asked[1].fetch_add(1, Ordering::Relaxed);
        let line = next(&self.before).unwrap_or(Ok(None))?;
        Ok(line.map(|line| format!("{line} ({})", asked.language)))
    }

    fn file(
        &self,
        _: &Asked<'_>,
        _: &Description,
        from: u64,
        _: &Stop,
        take: &mut Take<'_>,
    ) -> Said<()> {
        self.asked[2].fetch_add(1, Ordering::Relaxed);
        self.from.lock().unwrap().push(from);
        let rest = &BYTES[from as usize..];
        match self.file.lock().unwrap().pop_front() {
            Some((count, error)) => {
                take(&rest[..count.min(rest.len())])?;
                Err(error)
            }
            None => take(rest),
        }
    }
}

fn key() -> SigningKey {
    SigningKey::from_bytes(&[7; 32])
}

/// The signed text of the build `number` of `version`.
fn text(version: &str, number: u32, needs: Option<&str>) -> Said<Option<Newest>> {
    text_of(version, number, needs, None)
}

/// The same with the commit of the repository `ostree`.
fn text_of(
    version: &str,
    number: u32,
    needs: Option<&str>,
    ostree: Option<&str>,
) -> Said<Option<Newest>> {
    let description = Description {
        format: 1,
        product: "test-view".to_string(),
        channel: "testers".to_string(),
        system: System::MacosUniversal.name().to_string(),
        version: version.to_string(),
        number,
        day: "2027-01-14".to_string(),
        needs: needs.map(str::to_string),
        ostree: ostree.map(str::to_string),
        file: Package {
            path: format!("test-view/{version}-{number}/package.dmg"),
            size: BYTES.len() as u64,
            sha256: hex(&Sha256::digest(BYTES)),
        },
        program: Program {
            size: BYTES.len() as u64,
            sha256: hex(&Sha256::digest(BYTES)),
        },
        news: Vec::new(),
    };
    let description = serde_json::to_vec(&description).unwrap();
    let signature = key().sign(&signed_bytes(&description)).to_bytes();
    Ok(Some(compose(&signature, &description).into()))
}

/// The build `number` of the running version, in the row `row`.
fn in_row(row: &'static str, number: u32, needs: Option<&str>) -> Said<Option<Newest>> {
    let newest = text("0.1.0", number, needs)?;
    Ok(newest.map(|newest| Newest {
        row: Some(row),
        ..newest
    }))
}

/// The program's own installation in memory.
struct Exchange {
    way: Mutex<Way>,
    /// Why the new version cannot be made ready.
    fails: Mutex<Option<ifpdf_view_updates::Error>>,
    made: AtomicUsize,
    gone: Arc<AtomicUsize>,
}

struct Made(Arc<AtomicUsize>);

impl Prepared for Made {
    fn go(self: Box<Self>) -> Result<(), ifpdf_view_updates::Error> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

impl Replaces for Exchange {
    fn way(&self, _: &Own<'_>, _: &ifpdf_view_updates::Signed) -> Way {
        self.way.lock().unwrap().clone()
    }

    fn prepare(
        &self,
        _: &Own<'_>,
        _: &ifpdf_view_updates::signed::Signed,
        _: Option<Uninstall>,
        _: &Stop,
    ) -> Result<Box<dyn Prepared>, ifpdf_view_updates::Error> {
        self.made.fetch_add(1, Ordering::Relaxed);
        match &*self.fails.lock().unwrap() {
            Some(fault) => Err(fault.clone()),
            None => Ok(Box::new(Made(self.gone.clone()))),
        }
    }
}

fn downloaded(way: Way) -> UpdateState {
    UpdateState::Downloaded { why: None, way }
}

fn by_hand() -> UpdateState {
    downloaded(Way::ByHand(None))
}

fn network() -> SourceError {
    SourceError::Network("no route".to_string())
}

fn person(command: Option<&str>) -> SourceError {
    SourceError::Person {
        text: "Choose the folder first.".to_string(),
        command: command.map(str::to_string),
    }
}

/// A session of a program at version 0.1.0, build 100, on macOS 26.4.
struct Bench {
    session: crate::Session,
    registrar: crate::Registrar,
    jobs: crate::jobs::Jobs,
    source: Arc<Memory>,
    folder: std::path::PathBuf,
    /// What the system does with the package, and the bytes of each it was given.
    answer: Arc<Mutex<Handed>>,
    opened: Arc<Mutex<Vec<Vec<u8>>>>,
    exchange: Arc<Exchange>,
}

impl Drop for Bench {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).ok();
    }
}

impl Bench {
    fn new(source: Memory) -> Bench {
        Bench::of(source, true, Some(System::MacosUniversal))
    }

    fn of(source: Memory, with_key: bool, system: Option<System>) -> Bench {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let folder =
            std::env::temp_dir().join(format!("ifpdf-view-updates-{}-{n}", std::process::id()));
        Bench::at(source, with_key.then_some(("0.1.0", 100)), system, folder)
    }

    /// A start of the build `build` in `folder`; none: a program without a key.
    fn at(
        source: Memory,
        build: Option<(&str, u32)>,
        system: Option<System>,
        folder: std::path::PathBuf,
    ) -> Bench {
        let source = Arc::new(source);
        let mut registrar = crate::Registrar::new();
        registrar.add(&crate::ViewExtension).unwrap();
        let mut session = crate::Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        let keys: &'static [[u8; 32]] = if build.is_some() {
            Box::leak(Box::new([key().verifying_key().to_bytes()]))
        } else {
            &[]
        };
        let answer = Arc::new(Mutex::new(Handed::Opened));
        let opened = Arc::new(Mutex::new(Vec::new()));
        let (says, given) = (answer.clone(), opened.clone());
        let (version, number) = build.unwrap_or(("0.1.0", 100));
        let exchange = Arc::new(Exchange {
            way: Mutex::new(Way::ByHand(None)),
            fails: Mutex::default(),
            made: AtomicUsize::new(0),
            gone: Arc::default(),
        });
        session.set_updates(Setup {
            source: source.clone(),
            channel: "testers",
            keys,
            name: "Test View".to_string(),
            product: "test-view".to_string(),
            version: version.to_string(),
            number,
            system,
            system_version: Some("26.4".to_string()),
            clock: |_| Some("2026-12-02T10:42".to_string()),
            state: Some(folder.join("state")),
            cache: Some(folder.join("cache")),
            opener: Arc::new(move |_, mut file| {
                let mut bytes = Vec::new();
                file.read_to_end(&mut bytes).unwrap();
                given.lock().unwrap().push(bytes);
                says.lock().unwrap().clone()
            }),
            file: Some(folder.join("app/Contents/MacOS/test-view")),
            replaces: exchange.clone(),
            portal: None,
        });
        if session.has_updates() {
            registrar.add(&UpdateCommands).unwrap();
        }
        registrar.give_points(&mut session).unwrap();
        Bench {
            session,
            registrar,
            jobs: crate::jobs::Jobs::new(2, None),
            source,
            folder,
            answer,
            opened,
            exchange,
        }
    }

    fn run(&mut self, id: crate::CommandId, settings: serde_json::Value) -> Result<(), Error> {
        let mut cx = crate::RunContext::new(&mut self.session, None, &self.jobs);
        let run = (self.registrar.registry()).run_json(&mut cx, id.as_str(), settings);
        run.map(|_| ())
    }

    fn press(&mut self, id: crate::CommandId) {
        self.run(id, json!({})).unwrap();
    }

    /// Polls until no job of the updates runs; the state it ends in.
    fn ended(&mut self) -> UpdateState {
        // The guard alone: `Session::busy` does not count the updates' jobs.
        let start = crate::hang_tests::start();
        loop {
            self.session.poll(&self.jobs);
            if self.session.updates_ref().job.is_none() {
                return self.session.update_state().clone();
            }
            start.check("the job ends");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn check(&mut self) -> UpdateState {
        self.press(UPDATE_CHECK);
        self.ended()
    }

    fn asked(&self) -> [usize; 3] {
        [0, 1, 2].map(|at| self.source.asked[at].load(Ordering::Relaxed))
    }

    fn part(&self) -> bool {
        let list = std::fs::read_dir(self.folder.join("cache/updates")).unwrap();
        list.flatten()
            .any(|item| item.path().extension().is_some_and(|end| end == "part"))
    }
}

fn of(newest: Vec<Said<Option<Newest>>>) -> Memory {
    Memory {
        newest: Mutex::new(newest.into()),
        ..Memory::default()
    }
}

fn failed(step: UpdateStep, code: &'static str) -> UpdateState {
    UpdateState::Failed {
        step,
        why: Error::new(code),
    }
}

/// with no key there is no command, no tab and no request; with one all of them.
#[test]
fn without_a_key_nothing_of_the_updates_is_there() {
    let mut dark = Bench::of(of(vec![text("0.2.0", 1, None)]), false, None);
    let tabs = |bench: &Bench| -> Vec<SettingsTab> {
        // View's own: a built-in extension's tab comes with its extension.
        (bench.session.settings_tabs().into_iter())
            .map(|(tab, _)| tab)
            .filter(|tab| !matches!(tab, SettingsTab::Module(_)))
            .collect()
    };
    let own = |bench: &Bench| {
        (bench.registrar.registry().specs()).any(|spec| spec.id.as_str().starts_with("app.update."))
    };
    dark.session.poll(&dark.jobs);
    assert_eq!(tabs(&dark), SettingsTab::ALL);
    assert!(!own(&dark));
    assert_eq!(dark.asked(), [0; 3]);

    let light = Bench::new(Memory::default());
    assert_eq!(tabs(&light)[4], SettingsTab::Updates);
    assert_eq!(tabs(&light).len(), SettingsTab::ALL.len() + 1);
    assert!(own(&light));
    assert_eq!(light.asked(), [0; 3], "a start asks nothing");
}

/// what each answer to the check leads to, and what the settings keep of it.
#[test]
fn where_a_check_ends() {
    let mac = Some(System::MacosUniversal);
    for (system, newest, state, outcome) in [
        (None, text("0.2.0", 1, None), UpdateState::Unfit, "unfit"),
        (mac, Ok(None), UpdateState::Unfit, "unfit"),
        (
            mac,
            text("0.1.0", 100, None),
            UpdateState::Current,
            "current",
        ),
        (
            mac,
            text("0.1.0", 101, None),
            UpdateState::Available,
            "available",
        ),
        (
            mac,
            text("0.2.0", 1, Some("26.4")),
            UpdateState::Available,
            "available",
        ),
        (
            mac,
            text("0.2.0", 1, Some("27")),
            UpdateState::Needs,
            "needs",
        ),
        (
            mac,
            Err(network()),
            failed(UpdateStep::Check, "update.network"),
            "failed",
        ),
        (
            mac,
            Err(person(None)),
            UpdateState::Asks {
                text: "Choose the folder first.".to_string(),
                command: None,
                step: UpdateStep::Check,
            },
            "person",
        ),
    ] {
        let mut bench = Bench::of(of(vec![newest]), true, system);
        assert_eq!(bench.check(), state);
        let last = bench
            .session
            .last_update_check()
            .expect("the check is kept");
        let kind = match last.outcome {
            Outcome::Current => "current",
            Outcome::Available(_) => "available",
            Outcome::Needs(..) => "needs",
            Outcome::Unfit => "unfit",
            Outcome::Person => "person",
            Outcome::Failed(_) => "failed",
        };
        assert_eq!(kind, outcome);
    }
}

/// the source's line: shown, read again in the person's new language, and while it is not
/// read nothing can be downloaded.
#[test]
fn the_line_of_the_source() {
    let source = of(vec![text("0.2.0", 1, None)]);
    let line = |text: &str| Ok(Some(text.to_string()));
    *source.before.lock().unwrap() = [Err(network()), line("one"), line("two")].into();
    let mut bench = Bench::new(source);
    assert_eq!(bench.check(), UpdateState::Unread);
    assert_eq!(
        bench.run(UPDATE_DOWNLOAD, json!({})).unwrap_err().code,
        "update.state"
    );
    bench.run(UPDATE_CHECK, json!({ "line": true })).unwrap();
    assert_eq!(bench.ended(), UpdateState::Available);
    assert_eq!(bench.session.update_line(), Some("one (en)"));
    assert_eq!(bench.asked(), [1, 2, 0], "only the line is asked again");

    bench
        .run(
            crate::session::settings::APP_LANGUAGE,
            json!({ "language": "ru" }),
        )
        .unwrap();
    assert_eq!(bench.ended(), UpdateState::Available);
    assert_eq!(bench.session.update_line(), Some("two (ru)"));
}

/// the source's words in place of the file, then the same step once more.
#[test]
fn words_in_place_of_the_file() {
    let source = of(vec![text("0.2.0", 1, None)]);
    source
        .file
        .lock()
        .unwrap()
        .push_back((0, person(Some("folder.choose"))));
    let mut bench = Bench::new(source);
    bench.check();
    bench.press(UPDATE_DOWNLOAD);
    assert_eq!(
        bench.ended(),
        UpdateState::Asks {
            text: "Choose the folder first.".to_string(),
            command: Some("folder.choose".to_string()),
            step: UpdateStep::Download,
        }
    );
    bench.press(UPDATE_DOWNLOAD);
    assert_eq!(bench.ended(), by_hand());
    assert_eq!(bench.asked(), [1, 1, 2]);
}

/// a download that breaks goes on by itself from the same byte after each wait, a try that
/// brings a byte starts the waits anew, and after the last one it fails; Try Again asks for the
/// newest build again, and the part is not lost.
#[test]
fn a_break_past_the_waits() {
    let source = of(vec![text("0.2.0", 1, None)]);
    let tries = [(3, network()), (0, network()), (2, network())].into_iter();
    let last = std::iter::repeat_n((0, network()), WAITS.len());
    *source.file.lock().unwrap() = tries.chain(last).collect();
    let mut bench = Bench::new(source);
    bench.check();
    bench.press(UPDATE_DOWNLOAD);
    let waits = [0, 1].into_iter().chain(0..WAITS.len());
    for at in waits {
        let state = bench.ended();
        let UpdateState::Broken { at: until, .. } = state else {
            panic!("{state:?}, not the wait {at}");
        };
        let left = until - bench.session.updates_ref().now();
        let wait = WAITS[at];
        assert!(
            left <= wait && left + Duration::from_secs(1) > wait,
            "{left:?} of {wait:?}"
        );
        assert!(bench.session.updates_ref().wake().is_some());
        bench.session.updates_ahead(wait);
    }
    assert_eq!(
        bench.ended(),
        failed(UpdateStep::Download, "update.network")
    );
    assert_eq!(*bench.source.from.lock().unwrap(), [0, 3, 3, 5, 5, 5, 5, 5]);
    assert!(bench.part());

    assert_eq!(bench.check(), UpdateState::Available);
    bench.press(UPDATE_DOWNLOAD);
    assert_eq!(bench.ended(), by_hand());
    assert_eq!(bench.source.from.lock().unwrap().last(), Some(&5));
    assert_eq!(bench.asked()[0], 2);
}

/// each of the three final refusals on the way has words of its own, with the program's
/// name where they want one, and is not tried again by itself, neither the check nor the download.
#[test]
fn a_refusal_on_the_way_is_not_tried_again() {
    for (blocked, code) in [
        (Blocked::ProxyPassword, "update.proxy-password"),
        (Blocked::Proxy, "update.proxy"),
        (Blocked::Certificate, "update.certificate"),
    ] {
        let refused = || SourceError::Blocked(blocked);
        let mut bench = Bench::new(of(vec![Err(refused()), text("0.2.0", 1, None)]));
        let of_check = bench.check();
        assert_eq!(bench.asked()[0], 1, "{code}");
        bench.source.file.lock().unwrap().push_back((0, refused()));
        assert_eq!(bench.check(), UpdateState::Available);
        bench.press(UPDATE_DOWNLOAD);
        let of_download = bench.ended();
        assert_eq!(bench.source.from.lock().unwrap().len(), 1, "{code}");
        let steps = [UpdateStep::Check, UpdateStep::Download];
        for (state, expected) in [of_check, of_download].iter().zip(steps) {
            let UpdateState::Failed { step, why } = state else {
                panic!("{code}: {state:?}");
            };
            assert_eq!((*step, why.code), (expected, code));
            let words = texts().error(&crate::Language::ENGLISH, why);
            assert!(
                !words.contains('$') && !words.contains("update."),
                "{words}"
            );
        }
    }
}

/// a server that cannot answer now is tried again as after a break.
#[test]
fn a_server_out_of_order_is_tried_again() {
    let source = of(vec![text("0.2.0", 1, None)]);
    let fault = SourceError::Unavailable("the status 503".to_string());
    source.file.lock().unwrap().push_back((0, fault));
    let mut bench = Bench::new(source);
    bench.check();
    bench.press(UPDATE_DOWNLOAD);
    assert!(matches!(bench.ended(), UpdateState::Broken { .. }));
    bench.session.updates_ahead(WAITS[0]);
    assert_eq!(bench.ended(), by_hand());
}

/// Pause keeps the part, Cancel deletes it; another copy that downloads is told, and once
/// it is done the package is there at once.
#[test]
fn pause_cancel_and_another_copy() {
    let source = of(vec![text("0.2.0", 1, None)]);
    source.file.lock().unwrap().push_back((3, network()));
    let mut bench = Bench::new(source);
    bench.check();
    bench.press(UPDATE_DOWNLOAD);
    bench.ended();
    bench.press(UPDATE_DOWNLOAD);
    bench.press(UPDATE_PAUSE);
    assert_eq!(*bench.session.update_state(), UpdateState::Paused);
    bench.session.poll(&bench.jobs);
    assert_eq!(*bench.session.update_state(), UpdateState::Paused);
    bench.press(UPDATE_CANCEL);
    assert_eq!(*bench.session.update_state(), UpdateState::Available);
    assert!(!bench.part());

    let lock = std::fs::File::options()
        .write(true)
        .open(bench.folder.join("cache/updates/updates.lock"))
        .unwrap();
    // The job stopped above may hold the folder a moment longer.
    lock.lock().unwrap();
    bench.press(UPDATE_DOWNLOAD);
    assert_eq!(bench.ended(), UpdateState::Busy);
    release(lock);
    bench.press(UPDATE_DOWNLOAD);
    assert_eq!(bench.ended(), by_hand());
}

/// a package lies ready, the next check has no network: it is still ready, the reason beside
/// it; so is it after a check that was stopped.
#[test]
fn a_ready_package_outlives_a_failed_check() {
    let mut bench = Bench::new(of(vec![text("0.2.0", 1, None), Err(network())]));
    bench.check();
    bench.press(UPDATE_DOWNLOAD);
    assert_eq!(bench.ended(), by_hand());
    let why = Some(Error::new("update.network"));
    let way = Way::ByHand(None);
    assert_eq!(bench.check(), UpdateState::Downloaded { why, way });
    assert_eq!(bench.session.update_offer().unwrap().version, "0.2.0");
    assert!(bench.session.update_ready().is_some());
    let package = bench.session.update_package().unwrap().to_path_buf();
    assert_eq!(std::fs::read(&package).unwrap(), BYTES);

    bench.press(UPDATE_CHECK);
    bench.press(UPDATE_CANCEL);
    assert_eq!(*bench.session.update_state(), by_hand());
    // Deleted meanwhile: the failure is told as one.
    std::fs::remove_file(&package).unwrap();
    assert_eq!(bench.check(), failed(UpdateStep::Check, "update.network"));
}

/// the source asks something of the person at a check: the package that lies ready can
/// still be installed, and its words stand in the settings for this run. Of a newer version than the
/// one ready it asks before that one's line.
#[test]
fn a_ready_package_outlives_words_to_the_person() {
    let mut bench = Bench::ready(of(vec![text("0.2.0", 1, None), Err(person(Some("a")))]));
    assert_eq!(bench.check(), by_hand());
    let words = "Choose the folder first.";
    assert_eq!(bench.session.update_asked(), Some((words, Some("a"))));
    let last = |bench: &Bench| told(&texts(), &bench.session.last_check_text());
    assert_eq!(last(&bench), format!("December 2, 2026, 10:42. {words}"));
    assert_eq!(bench.install(), UpdateState::Opening);
    let again = Bench::at(
        Memory::default(),
        Some(("0.1.0", 100)),
        Some(System::MacosUniversal),
        bench.folder.clone(),
    );
    let constant = told(
        &texts(),
        &crate::Text::Key(crate::TextKey::message("update-last-person")),
    );
    assert_eq!(last(&again), format!("December 2, 2026, 10:42. {constant}"));

    let source = of(vec![text("0.2.0", 1, None), text("0.3.0", 1, None)]);
    *source.before.lock().unwrap() = [Ok(None), Err(person(None))].into();
    let mut bench = Bench::ready(source);
    let asks = UpdateState::Asks {
        text: words.to_string(),
        command: None,
        step: UpdateStep::Line,
    };
    assert_eq!(bench.check(), asks);
    assert_eq!(bench.session.update_offer().unwrap().version, "0.3.0");
}

/// The early row's build 200 lies ready, then the check of another day ends without a failure: the
/// status line tells of the package only while it is offered, or one above it.
#[test]
fn a_package_no_longer_offered_is_not_ready() {
    for (newest, state, ready) in [
        (Ok(None), UpdateState::Unfit, None),
        (in_row("slow", 90, None), UpdateState::Current, None),
        (in_row("slow", 150, Some("27")), UpdateState::Needs, None),
        (in_row("slow", 150, None), UpdateState::Available, None),
        (
            in_row("early", 300, None),
            UpdateState::Available,
            Some(200),
        ),
        (in_row("early", 200, None), by_hand(), Some(200)),
    ] {
        let mut bench = Bench::ready(of(vec![in_row("early", 200, None), newest]));
        assert_eq!(bench.check(), state);
        let lies = bench.session.updates_ref().ready.as_ref();
        let lies = lies.map(|ready| ready.offer.build().number());
        assert_eq!(lies, ready, "{state:?}");
        assert_eq!(bench.session.update_ready().is_some(), ready.is_some());
    }
}

/// Back in the slow row, whose newest is below the running build: up to date, in the window and
/// as the last check, though the early row's 200 was seen.
#[test]
fn a_row_below_the_running_build() {
    let newest = vec![in_row("early", 200, None), in_row("slow", 90, None)];
    let mut bench = Bench::new(of(newest));
    assert_eq!(bench.check(), UpdateState::Available);
    assert_eq!(bench.check(), UpdateState::Current);
    let last = bench.session.last_update_check().map(|last| &last.outcome);
    assert_eq!(last, Some(&Outcome::Current));
}

/// Rows may share a build and its text: the same bytes are taken in both, and each row keeps a mark
/// of its own.
#[test]
fn one_text_in_two_rows() {
    let shared = text("0.1.0", 150, None).unwrap().unwrap();
    let given = |row| {
        let text = shared.text.clone();
        Ok(Some(Newest {
            text,
            row: Some(row),
        }))
    };
    let newest = vec![
        given("early"),
        given("slow"),
        in_row("early", 200, None),
        given("slow"),
        given("early"),
    ];
    let mut bench = Bench::new(of(newest));
    for _ in 0..4 {
        assert_eq!(bench.check(), UpdateState::Available);
    }
    let UpdateState::Failed { why, .. } = bench.check() else {
        panic!("the early row's old text is taken again");
    };
    assert_eq!(why.code, "update.older");
}

/// A source that answers a check already given up: its build is not noted as seen.
#[test]
fn a_stopped_check_raises_no_mark() {
    let bench = Bench::new(of(vec![in_row("early", 200, None)]));
    let who = bench.session.updates_ref().who().unwrap();
    let state = bench.folder.join("state");
    let stop = Stop::new();
    stop.stop();
    let stopped = who.newest(1_000, &stop);
    assert_eq!(stopped.err(), Some(ifpdf_view_updates::Error::Stopped));
    assert_eq!(order::highest(&state, "testers"), None);
    who.newest(1_000, &Stop::new()).unwrap();
    assert!(order::highest(&state, "testers").is_some());
}

impl Bench {
    /// With the package of the first build ready.
    fn ready(source: Memory) -> Bench {
        let mut bench = Bench::new(source);
        bench.check();
        bench.press(UPDATE_DOWNLOAD);
        assert_eq!(bench.ended(), by_hand());
        bench
    }

    /// A title typed in the report of a problem.
    fn types(&mut self, title: &str) {
        self.command("report.edit", json!({ "title": title }));
    }

    fn command(&mut self, id: &str, settings: serde_json::Value) {
        let mut cx = crate::RunContext::new(&mut self.session, None, &self.jobs);
        (self.registrar.registry())
            .run_json(&mut cx, id, settings)
            .unwrap();
    }

    /// Keeps `workers` of the two that write files at rest until the sender goes.
    fn holds(&self, workers: usize) -> std::sync::mpsc::Sender<()> {
        let (sender, gate) = std::sync::mpsc::channel::<()>();
        let gate = Arc::new(Mutex::new(gate));
        for _ in 0..workers {
            let gate = gate.clone();
            drop(self.jobs.spawn(Job::new(move |_| {
                let _ = gate.lock().unwrap().recv();
                Ok(Box::new(()))
            })));
        }
        sender
    }

    /// Polls until no file is saved: `Session::busy` does not count a save.
    fn saved(&mut self) {
        let saving = crate::hang_tests::start();
        while self.session.running_work().is_some() {
            saving.check("the file is saved");
            self.session.poll(&self.jobs);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn install(&mut self) -> UpdateState {
        self.press(UPDATE_INSTALL);
        self.ended()
    }

    /// Whether the program was asked to end since the last call.
    fn quits(&mut self) -> bool {
        let mut cx = crate::RunContext::new(&mut self.session, None, &self.jobs);
        self.registrar.registry().run_asked(&mut cx);
        cx.take_requests().contains(&WindowRequest::End)
    }

    /// The program goes on: nothing opened, nothing to open again, the other copies see it.
    fn stays(&mut self) {
        assert!(self.opened.lock().unwrap().is_empty() && !self.quits());
        self.left();
    }

    fn left(&self) {
        assert!(!self.folder.join("state/reopen.json").exists());
        assert!(self.other().try_lock().is_err(), "held shared again");
    }

    /// The lock of the running copies as another copy opens it.
    fn other(&self) -> std::fs::File {
        std::fs::File::open(self.folder.join("state/running.lock")).unwrap()
    }
}

/// Lets go of a lock the test held as another copy. The close alone does not: a process another
/// test starts at that moment has the open file too, until its program begins, and the lock with it.
fn release(lock: std::fs::File) {
    lock.unlock().unwrap();
}

/// An extension with unsaved work on every document while told so.
struct Drafts(Arc<AtomicBool>);

impl crate::Attendant for Drafts {
    fn turn(&mut self, _: &mut crate::Attending<'_>) -> crate::Turn {
        crate::Turn::default()
    }

    fn unsaved(&self, _: crate::WindowId, _: crate::DocumentId) -> Option<crate::Text> {
        let unsaved = self.0.load(Ordering::Relaxed);
        unsaved.then(|| crate::Text::Plain("1 note".to_string()))
    }
}

/// The press opens the package once and ends the program; what holds it back opens nothing,
/// writes nothing and leaves a way on.
#[test]
fn the_press_of_the_installation() {
    let newer = || of(vec![text("0.2.0", 1, None)]);
    let mut bench = Bench::ready(newer());
    let other = bench.other();
    other.lock_shared().unwrap();
    assert_eq!(bench.install(), UpdateState::Copies);
    bench.stays();
    release(other);
    assert_eq!(bench.install(), UpdateState::Opening);
    assert_eq!(*bench.opened.lock().unwrap(), [BYTES]);
    assert!(bench.quits() && bench.folder.join("state/reopen.json").exists());
    assert!(bench.other().try_lock_shared().is_err(), "held to the end");



    let mut bench = Bench::ready(newer());
    bench.press(UPDATE_INSTALL);
    bench.types("The page is black");
    assert_eq!(bench.ended(), by_hand());
    bench.stays();
    assert_eq!(bench.install(), UpdateState::Opening);

    // A zip of it on its way at the press, which then fails: no list has named the report.
    let mut bench = Bench::ready(newer());
    bench.types("The page is black");
    let gate = bench.holds(1);
    let nowhere = bench.folder.join("nowhere/report.zip");
    bench.command("report.save", json!({ "path": nowhere }));
    // After the zip, on the one worker left.
    let after = bench.jobs.spawn(Job::new(|_| Ok(Box::new(()))));
    after.wait().unwrap();
    bench
        .run(UPDATE_INSTALL, json!({ "stop_work": true }))
        .unwrap();
    assert_eq!(bench.ended(), by_hand());
    bench.stays();
    assert_eq!(bench.session.not_kept().len(), 1);
    drop(gate);

    // A file whose saving began after the press is not cut.
    let mut bench = Bench::ready(newer());
    let gate = bench.holds(2);
    bench.press(UPDATE_INSTALL);
    let zip = bench.folder.join("report.zip");
    bench.command("report.save", json!({ "path": zip }));
    let (work, only_close) = ("update-work-file", false);
    assert_eq!(bench.ended(), UpdateState::Working { work, only_close });
    bench.stays();
    drop(gate);


    let mut bench = Bench::ready(newer());
    bench.shows_a_page();
    let unsaved = Arc::new(AtomicBool::new(false));
    let drafts = Box::new(Drafts(Arc::clone(&unsaved)));
    let registrar = &mut bench.registrar;
    registrar.program_attendant("test.drafts", drafts).unwrap();
    bench.registrar.give_points(&mut bench.session).unwrap();
    bench.press(UPDATE_INSTALL);
    unsaved.store(true, Ordering::Relaxed);
    assert_eq!(bench.ended(), by_hand());
    bench.stays();
    assert_eq!(bench.session.not_kept().len(), 1);
    assert_eq!(bench.install(), UpdateState::Opening);

    // An append hears no stop, so the press goes no further until it has ended.
    let mut bench = Bench::ready(newer());
    let window = bench.shows_a_page();
    let (standing, stands) = std::sync::mpsc::channel();
    let (go, waits) = std::sync::mpsc::channel::<()>();
    let waits = Mutex::new(waits);
    let disk = Arc::clone(bench.session.disk());
    disk.sync_by(move |file| {
        let _ = standing.send(());
        let _ = waits.lock().unwrap().recv();
        file.sync_all()
    });
    let document = bench.session.view(window).unwrap().document().unwrap();
    let base = bench.session.base(document).unwrap();
    let append = std::thread::spawn(move || {
        let stop = ifpdf_view_host::Stop::new();
        disk.append(&base.handle, &base.version, b"% seen\n", &stop)
            .is_ok()
    });
    stands.recv().unwrap();
    (bench.run(UPDATE_INSTALL, json!({ "stop_work": true }))).unwrap();
    let (work, only_close) = (WRITING, false);
    let state = bench.ended();
    bench.stays();
    drop(go);
    assert_eq!(state, UpdateState::Working { work, only_close });
    assert!(append.join().unwrap());
    assert_eq!(bench.install(), UpdateState::Opening);

    // Changed on the disk, its length kept.
    let mut bench = Bench::ready(newer());
    let package = bench.session.update_package().unwrap().to_path_buf();
    std::fs::write(&package, vec![b'x'; BYTES.len()]).unwrap();
    assert_eq!(bench.install(), failed(UpdateStep::Open, "update.changed"));
    bench.stays();
    assert!(!package.exists());

    // Not read, here because it is gone: the system's words, not "changed".
    let mut bench = Bench::ready(newer());
    std::fs::remove_file(bench.session.update_package().unwrap()).unwrap();
    let state = bench.install();
    assert!(
        matches!(&state, UpdateState::Failed { step: UpdateStep::Open, why }
            if why.code == "update.open"),
        "{state:?}"
    );
    bench.stays();

    // Another line than the one read is shown, and the next press goes through.
    let line = |text: &str| Ok(Some(text.to_string()));
    let mut source = newer();
    source.before = Mutex::new(vec![line("one"), line("two")].into());
    let mut bench = Bench::ready(source);
    assert_eq!(bench.session.update_line(), Some("one (en)"));
    assert_eq!(bench.install(), by_hand());
    assert_eq!(bench.session.update_line(), Some("two (en)"));
    bench.stays();
    assert_eq!(bench.install(), UpdateState::Opening);

    // The line not read: nothing is installed without it.
    let mut source = newer();
    source.before = Mutex::new(vec![Ok(None), Err(network())].into());
    let mut bench = Bench::ready(source);
    assert_eq!(bench.install(), UpdateState::Unread);
    bench.stays();

    // The system opens nothing.
    for (answer, state) in [
        (Handed::Canceled, by_hand()),
        (Handed::NoProgram, UpdateState::NoOpener),
        (
            Handed::Refused("no".to_string()),
            UpdateState::Failed {
                step: UpdateStep::Open,
                why: Error::new("update.open").arg("words", "no"),
            },
        ),
    ] {
        let mut bench = Bench::ready(newer());
        *bench.answer.lock().unwrap() = answer;
        assert_eq!(bench.install(), state);
        assert!(!bench.quits());
        bench.left();
        // Close ifPDF View: nothing is opened, and the files come back at the next start.
        if state == UpdateState::NoOpener {
            let close = json!({ "only_close": true });
            bench.types("The page is black");
            bench.run(UPDATE_INSTALL, close).unwrap();
            assert_eq!(*bench.session.update_state(), by_hand(), "typed since");
            assert!(!bench.quits());
            bench.left();
            assert_eq!(bench.install(), UpdateState::NoOpener);
            let mut cx = crate::RunContext::new(&mut bench.session, None, &bench.jobs);
            let close = json!({ "only_close": true });
            (bench.registrar.registry())
                .run_json(&mut cx, UPDATE_INSTALL.as_str(), close)
                .unwrap();
            assert!(cx.take_requests().contains(&WindowRequest::End));
            assert!(bench.folder.join("state/reopen.json").exists());
        }
    }
}

/// The first start of the program, by the arrangement it finds, if any, and a page drawn.
fn started(source: Memory, checks: Option<&str>) -> Bench {
    drawn(Bench::new(source), checks)
}

/// One more start of the program `before` is of, on the same folders.
fn started_again(source: Memory, before: &Bench, checks: Option<&str>) -> Bench {
    let (build, system) = (Some(("0.1.0", 100)), Some(System::MacosUniversal));
    drawn(
        Bench::at(source, build, system, before.folder.clone()),
        checks,
    )
}

fn drawn(mut bench: Bench, checks: Option<&str>) -> Bench {
    if let Some(checks) = checks {
        let stored = Arrangement {
            checks: checks.to_string(),
            ..bench.session.start_arrangement().clone()
        };
        bench.session.set_start_arrangement(stored);
    }
    bench.shows_a_page();
    bench
}

impl Bench {
    /// A window with a page drawn.
    fn shows_a_page(&mut self) -> crate::WindowId {
        let file = self.folder.join("page.pdf");
        std::fs::write(&file, crate::session::tests::pdf(&[[200, 200]])).unwrap();
        let window = self.session.open_window();
        self.session.set_area(window, 200.0, 200.0, 1.0);
        self.session
            .open(window, crate::Source::Path(file), &self.jobs);
        self.session.settle(&self.jobs);
        assert!(self.session.shows_a_page());
        window
    }

    fn stored(&self) -> String {
        self.session.start_arrangement().checks.clone()
    }

    /// The windows asked for since the last call.
    fn windows(&mut self) -> usize {
        let mut cx = crate::RunContext::new(&mut self.session, None, &self.jobs);
        self.registrar.registry().run_asked(&mut cx);
        let show = WindowRequest::Show(crate::AppWindow::Update);
        cx.take_requests().iter().filter(|r| **r == show).count()
    }

    fn later(&mut self, hours: u64) {
        self.session
            .updates_ahead(Duration::from_secs(hours * 3600));
        self.session.settle(&self.jobs);
        self.ended();
    }

    fn checks(&mut self, checks: &str) {
        self.run(UPDATE_CHECKS, json!({ "checks": checks }))
            .unwrap();
        self.session.poll(&self.jobs);
        self.ended();
    }
}

/// the question comes once, at the second start, though nothing of the window was changed
/// and so no arrangement stored, and though a check by hand came between the two; nothing is
/// asked of the source before a yes; a choice in Settings and a window closed without an answer
/// are answers.
#[test]
fn the_question_once() {
    let newer = || of(vec![text("0.2.0", 1, None)]);
    let none = [0, 0, 0];
    let mut first = started(newer(), None);
    assert_eq!(
        (first.stored(), first.windows(), first.asked()),
        ("ask".to_string(), 0, none)
    );
    assert_eq!(first.check(), UpdateState::Available);

    let mut second = started_again(newer(), &first, None);
    assert_eq!(*second.session.update_state(), UpdateState::Question);
    assert_eq!((second.windows(), second.asked()), (1, none));
    assert_eq!(second.stored(), "manual", "closed without an answer");
    second.later(25);
    assert_eq!((second.windows(), second.asked()), (0, none));
    second.checks("auto");
    assert_eq!((second.stored(), second.windows()), ("auto".to_string(), 0));
    assert_eq!(second.asked(), [1, 1, 1], "a yes checks and downloads");

    let mut chosen = started(newer(), None);
    chosen.checks("manual");
    let stored = chosen.stored();
    for checks in ["manual", &stored] {
        let mut later = started_again(newer(), &chosen, Some(checks));
        later.later(25);
        assert_eq!((later.windows(), later.asked()), (0, none));
    }
}

/// once a day, whatever the last check was and whoever made it; the package comes by
/// itself, with no window.
#[test]
fn once_a_day_by_itself() {
    let mut bench = started(of(vec![text("0.2.0", 1, None)]), Some("auto"));
    bench.ended();
    assert_eq!(*bench.session.update_state(), by_hand());
    let ready = bench.session.update_ready_args().expect("a build ready");
    assert!(ready.contains(&("version", "0.2.0".to_string())));
    assert_eq!((bench.windows(), bench.asked()), (0, [1, 1, 1]));
    bench.later(23);
    assert_eq!(bench.asked()[0], 1);
    bench.later(2);
    assert_eq!(bench.asked()[0], 2);

    // A failed one counts, and so does one of another copy, made since this one began.
    let mut source = of(vec![]);
    source.newest = Mutex::new(vec![Err(network())].into());
    let mut bench = started(source, Some("auto"));
    bench.ended();
    assert_eq!(
        *bench.session.update_state(),
        failed(UpdateStep::Check, "update.network")
    );
    bench.later(23);
    let state = bench.folder.join("state");
    let time = bench.session.updates_ref().time();
    let last = LastCheck {
        at: time,
        outcome: Outcome::Current,
    };
    order::checked(&state, "testers", &last, time);
    bench.later(2);
    assert_eq!((bench.windows(), bench.asked()[0]), (0, 1));
    assert_eq!(bench.session.last_update_check(), Some(&last));
    bench.later(23);
    assert_eq!(bench.asked()[0], 2);

    // The source's line, and its words, wait for a person.
    let mut source = of(vec![text("0.2.0", 1, None)]);
    source.before = Mutex::new(vec![Ok(Some("a line".to_string()))].into());
    let mut line = started(source, Some("auto"));
    line.ended();
    assert_eq!(*line.session.update_state(), UpdateState::Available);
    assert_eq!((line.windows(), line.asked()), (0, [1, 1, 0]));
    let mut source = of(vec![]);
    let words = SourceError::Person {
        text: "sign in".to_string(),
        command: None,
    };
    source.newest = Mutex::new(vec![Err(words)].into());
    let mut asks = started(source, Some("auto"));
    asks.ended();
    assert!(matches!(
        asks.session.update_state(),
        UpdateState::Asks { .. }
    ));
    assert_eq!((asks.windows(), asks.asked()), (0, [1, 0, 0]));
    let last = asks.session.last_update_check().map(|last| &last.outcome);
    assert_eq!(last, Some(&Outcome::Person));

    // A press that opened nothing does not end the days' checks.
    for copies in [false, true] {
        let mut bench = started(of(vec![text("0.2.0", 1, None)]), Some("auto"));
        bench.ended();
        *bench.answer.lock().unwrap() = Handed::NoProgram;
        let other = bench.other();
        let state = if copies {
            other.lock_shared().unwrap();
            UpdateState::Copies
        } else {
            UpdateState::NoOpener
        };
        assert_eq!(bench.install(), state);
        bench.later(25);
        assert_eq!(bench.asked()[0], 2, "{state:?}");
    }

    // Only When I Ask ends the check that runs by itself.
    let newest = vec![text("0.1.0", 100, None), text("0.2.0", 1, None)];
    let mut bench = started(of(newest), Some("auto"));
    assert_eq!(bench.ended(), UpdateState::Current);
    bench.session.updates_ahead(Duration::from_secs(25 * 3600));
    bench.session.poll(&bench.jobs);
    assert_eq!(*bench.session.update_state(), UpdateState::Checking);
    bench.checks("manual");
    bench.later(25);
    assert_eq!(*bench.session.update_state(), UpdateState::Idle);
    assert_eq!(bench.asked()[2], 0);

    // So it does the download that broke off, but not one a person pressed.
    for pressed in [false, true] {
        let mut source = of(vec![text("0.2.0", 1, None)]);
        source.file = Mutex::new(vec![(4, network()), (4, network())].into());
        let mut bench = started(source, Some("auto"));
        assert!(matches!(bench.ended(), UpdateState::Broken { .. }));
        if pressed {
            bench.press(UPDATE_DOWNLOAD);
            assert!(matches!(bench.ended(), UpdateState::Broken { .. }));
        }
        bench.checks("manual");
        bench.later(1);
        let (state, tries) = match pressed {
            true => (by_hand(), 3),
            false => (UpdateState::Available, 1),
        };
        assert_eq!(*bench.session.update_state(), state);
        assert_eq!(bench.asked()[2], tries);
        assert!(!bench.part());
    }
}

/// what the program's end loses is said before the press; an untouched document loses
/// nothing.
#[test]
fn what_is_not_kept() {
    let mut bench = Bench::new(Memory::default());
    let file = bench.folder.join("inks.pdf");
    std::fs::write(&file, ifpdf_view_document::testing::inks_pdf()).unwrap();
    let window = bench.session.open_window();
    bench.session.set_area(window, 200.0, 200.0, 1.0);
    (bench.session).open(window, crate::Source::Path(file), &bench.jobs);
    bench.session.settle(&bench.jobs);
    let lost = |bench: &Bench| -> Vec<String> {
        let lines = bench.session.not_kept();
        lines.iter().map(|line| told(&texts(), line)).collect()
    };
    assert!(bench.session.shows_a_page());
    assert_eq!(lost(&bench), [""; 0]);
    for (id, settings) in [
        ("ink.visible", json!({ "ink": "Cyan", "on": false })),
        ("report.edit", json!({ "title": "A wrong color" })),
    ] {
        let mut cx = crate::RunContext::new(&mut bench.session, Some(window), &bench.jobs);
        (bench.registrar.registry())
            .run_json(&mut cx, id, settings)
            .unwrap();
    }
    assert_eq!(
        lost(&bench),
        [
            "inks.pdf: 1 hidden ink",
            "the problem report you have typed"
        ]
    );
    // a zip of the report as it stands is on its way (no poll has taken its end), then
    // the report is typed further.
    let (typed, work) = ("the problem report you have typed", "update-work-file");
    let zip = bench.folder.join("report.zip");
    bench.command("report.save", json!({ "path": zip }));
    assert_eq!(lost(&bench).len(), 1);
    assert_eq!(bench.session.running_work(), Some(work));
    bench.types("A wrong color on page 2");
    assert_eq!(lost(&bench).last().map(String::as_str), Some(typed));
    bench.saved();
    assert_eq!(lost(&bench).last().map(String::as_str), Some(typed));
    // A key set on its way to a file.
    bench.command("app.keys.duplicate", json!({}));
    let keys = bench.folder.join("keys.json");
    bench.command("app.keys.export", json!({ "path": keys }));
    assert_eq!(bench.session.running_work(), Some(work));
}

/// A start empties the updates folder once the build found, in whatever row, is the running one,
/// not before.
#[test]
fn a_start_empties_the_folder() {
    let rows = [
        (text("0.2.0", 1, None), ("0.2.0", 1)),
        (in_row("early", 200, None), ("0.1.0", 200)),
    ];
    for (newest, found) in rows {
        let bench = Bench::ready(of(vec![newest]));
        let package = bench.session.update_package().unwrap().to_path_buf();
        let start = |version: &str, number: u32| {
            let mut setup = bench.session.updates_ref().setup.clone().unwrap();
            (setup.version, setup.number) = (version.to_string(), number);
            crate::Session::new(Arc::new(ifpdf_view_drawing::EngineRender)).set_updates(setup);
        };
        start("0.1.0", 100);
        assert!(package.exists(), "{found:?}");
        start(found.0, found.1);
        assert!(!package.exists(), "{found:?}");
    }
}

/// View's own texts.
fn texts() -> crate::Texts {
    let mut texts = crate::Texts::new();
    let (language, table) = (crate::Language::ENGLISH, crate::builtin::ENGLISH_TEXTS);
    texts.add("view", &language, table).unwrap();
    texts
}

/// A text of the interface in English.
fn told(texts: &crate::Texts, text: &crate::Text) -> String {
    let get = |key, args: &[_]| texts.get(&crate::Language::ENGLISH, key, args).unwrap();
    match text {
        crate::Text::Key(key) => get(key, &[]),
        crate::Text::Message { key, args } => get(key, args),
        crate::Text::Plain(text) => text.clone(),
        crate::Text::Join(parts) => parts.iter().map(|text| told(texts, text)).collect(),
    }
}

/// Every error of the updates, with the arguments the window puts before its own
/// (`Session::update_args`), has a whole sentence in both languages: no argument stays unfilled.
#[test]
fn every_error_has_its_arguments() {
    use ifpdf_view_updates::{Build, Error as Fault};
    let build = |number| Build::new("0.1.0", number).unwrap();
    let words = || "the system's words".to_string();
    let faults = [
        Fault::Network(words()),
        Fault::Answer(words()),
        Fault::Unavailable(words()),
        Fault::Blocked(Blocked::ProxyPassword),
        Fault::Blocked(Blocked::Proxy),
        Fault::Blocked(Blocked::ProxyLater),
        Fault::Blocked(Blocked::Certificate),
        Fault::Signature,
        Fault::Older {
            seen: build(101),
            offered: build(100),
        },
        Fault::Format(2),
        Fault::Checksum,
        Fault::Space(1),
        Fault::Folder(words()),
        Fault::Package(words()),
        Fault::Exchange(words()),
        Fault::Installed,
        Fault::Start(words()),
        Fault::Refused(words()),
        Fault::StillOpen,
        Fault::Interrupted,
    ];
    let mut errors: Vec<Error> = faults.iter().map(super::told).collect();
    // The same kept by the helper, with what its file has beside the code.
    errors.extend(faults.iter().map(|fault| {
        let failed: Failed = serde_json::from_value(json!({
            "format": 1, "try": "0".repeat(32), "version": "0.2.0", "number": 101,
            "code": fault.code(),
            "words": matches!(fault, Fault::Exchange(_) | Fault::Refused(_)).then(words),
            "size": matches!(fault, Fault::Space(_)).then_some(1),
        }))
        .unwrap();
        super::kept_error(&failed)
    }));
    // Those the session makes itself.
    errors.extend([
        Error::new("update.changed"),
        Error::new("update.open").arg("words", words()),
        Error::new("update.denied").arg("command", "a command"),
    ]);

    let mut texts = texts();
    let russian = crate::Language::RUSSIAN;
    texts
        .add("view", &russian, crate::builtin::RUSSIAN_TEXTS)
        .unwrap();
    for system in [System::MacosUniversal, System::LinuxX64Archive] {
        let mut bench = Bench::new(Memory::default());
        bench.session.updates_mut().setup.as_mut().unwrap().system = Some(system);
        for error in &errors {
            let args = [bench.session.update_args(), error.args.clone()].concat();
            for language in [crate::Language::ENGLISH, russian.clone()] {
                let text = texts.get(&language, &crate::TextKey::error(error.code), &args);
                let text = text.unwrap_or_else(|| panic!("no text of {error:?}"));
                assert!(!text.contains(['{', '$']), "{error:?}: {text}");
            }
        }
    }
}

/// The words with a build beside equal versions and without, and the settings' line, whose
/// outcome is told anew once the running build is the one found.
#[test]
fn the_words_of_a_build() {
    let say = |bench: &Bench, id: &str| {
        let args = bench.session.update_args();
        texts().get(
            &crate::Language::ENGLISH,
            &crate::TextKey::message(id),
            &args,
        )
    };
    let last = |bench: &Bench| {
        let text = bench.session.last_check_text();
        told(&texts(), &text)
    };
    let mut bench = Bench::new(of(vec![text("0.1.0", 101, None)]));
    assert_eq!(last(&bench), "Not yet.");
    bench.check();
    assert_eq!(
        say(&bench, "update-available").as_deref(),
        Some("Version 0.1.0 (build 101) is available")
    );
    assert_eq!(
        say(&bench, "update-available-more").as_deref(),
        Some("You have build 100. Released January 14, 2027, 1 MB.")
    );
    assert_eq!(
        last(&bench),
        "December 2, 2026, 10:42. Version 0.1.0 (build 101) is available."
    );
    bench.session.updates_mut().setup.as_mut().unwrap().number = 101;
    assert_eq!(last(&bench), "December 2, 2026, 10:42. Up to date.");

    let mut bench = Bench::new(of(vec![text("0.2.0", 1, Some("27"))]));
    bench.check();
    assert_eq!(
        say(&bench, "update-needs").as_deref(),
        Some("Version 0.2.0 needs macOS 27 or later. You have 26.4.")
    );
}



#[test]
fn the_press_of_a_program_that_replaces_itself() {
    let newer = || of(vec![text("0.2.0", 101, None)]);
    let itself = || Way::Itself(None);
    let ready = |way: Way| {
        let mut bench = Bench::new(newer());
        *bench.exchange.way.lock().unwrap() = way.clone();
        bench.check();
        bench.press(UPDATE_DOWNLOAD);
        assert_eq!(bench.ended(), downloaded(way));
        bench
    };
    let went = |bench: &Bench| bench.exchange.gone.load(Ordering::Relaxed);
    // Pressed, and the new version made ready with nothing taken of it yet.
    let staged = |bench: &mut Bench| {
        let before = bench.exchange.made.load(Ordering::Relaxed);
        bench.press(UPDATE_INSTALL);
        // The guard alone: another thread's count, which no poll brings.
        let start = crate::hang_tests::start();
        while bench.exchange.made.load(Ordering::Relaxed) == before {
            start.check("the new version is made ready");
            std::thread::sleep(Duration::from_millis(1));
        }
    };

    // By hand with its reason: the package is opened, as before.
    let mut bench = ready(Way::ByHand(Some(Reason::Download)));
    assert_eq!(bench.install(), UpdateState::Opening);
    assert_eq!(bench.opened.lock().unwrap().len(), 1);
    assert_eq!(bench.exchange.made.load(Ordering::Relaxed), 0);

    // A copy started, and work begun, while the new version was made ready.
    let mut bench = ready(itself());
    let late = bench.folder.join("state/running-late.lock");
    let late = std::fs::File::open(late).unwrap();
    staged(&mut bench);
    late.lock_shared().unwrap();
    assert_eq!(bench.ended(), UpdateState::Copies);
    bench.stays();
    release(late);

    staged(&mut bench);
    // The save waits for a free worker, so it still runs when the new version is ready.
    let shut = bench.holds(2);
    let save = json!({ "path": bench.folder.join("report.zip") });
    bench.command("report.save", save);
    let work = "update-work-file";
    let only_close = false;
    assert_eq!(bench.ended(), UpdateState::Working { work, only_close });
    bench.stays();
    assert_eq!(went(&bench), 0);
    drop(shut);
    bench.saved();

    // a report typed while it was made ready is lost unasked by no `go`.
    staged(&mut bench);
    bench.types("The page is black");
    assert_eq!(bench.ended(), downloaded(itself()));
    bench.stays();
    assert_eq!(went(&bench), 0);
    bench.types("");

    // The way that closed since the download is told in place of a press that can only fail.
    let folder = Way::ByHand(Some(Reason::Folder));
    *bench.exchange.way.lock().unwrap() = folder.clone();
    assert_eq!(bench.install(), downloaded(folder));
    bench.stays();

    let mut bench = ready(itself());
    assert_eq!(bench.install(), UpdateState::Opening);
    assert!(went(&bench) == 1 && bench.quits());
    assert!(bench.folder.join("state/reopen.json").exists());
    assert!(bench.opened.lock().unwrap().is_empty());

    // A failure: the program stays. One of the build closes the way until Try Again.
    use ifpdf_view_updates::Error as Fault;
    let mut bench = ready(itself());
    *bench.exchange.fails.lock().unwrap() = Some(Fault::Package("other".to_string()));
    assert_eq!(
        bench.install(),
        failed(UpdateStep::Install, "update.package")
    );
    bench.stays();
    assert_eq!(bench.check(), by_hand());
    assert!(bench.session.update_failure().is_some());
    assert!(
        bench.session.update_ready_args().is_none(),
        "no status line"
    );

    let mut bench = ready(itself());
    *bench.exchange.fails.lock().unwrap() = Some(Fault::Interrupted);
    let interrupted = failed(UpdateStep::Install, "update.interrupted");
    assert_eq!(bench.install(), interrupted);
    assert_eq!(bench.check(), downloaded(itself()));
    *bench.exchange.fails.lock().unwrap() = Some(Fault::Package("other".to_string()));
    bench.install();
    *bench.exchange.fails.lock().unwrap() = None;
    assert_eq!(bench.install(), UpdateState::Opening, "Try Again");
    assert!(went(&bench) == 1 && bench.quits());
}



#[test]
fn the_answers_of_the_portal() {
    let bus = |name: &str| format!("org.freedesktop.DBus.Error.{name}");
    let ended = |status, name: &str, words: &str, counted| answer(status, (name, words), counted);
    for counted in [false, true] {
        assert_eq!(ended(0, "", "", counted), None);
        for status in [1, 2] {
            assert_eq!(ended(status, "", "", counted), Some(Ok(())));
        }
    }
    let said = |words: &str| Refusal::Words(words.to_string());
    let front = "GDBus.Error:org.freedesktop.DBus.Error.AccessDenied: Only the focused app is \
                 allowed to show a system access dialog";
    let missing = "org.freedesktop.Flatpak.Error.RuntimeNotFound";
    for (name, words, counted, refusal) in [
        (bus("AccessDenied"), front, false, Refusal::NotInFront),
        (
            bus("AccessDenied"),
            "Application update not allowed",
            false,
            Refusal::Denied,
        ),
        // Of the system's own, on the way of the installation.
        (bus("AccessDenied"), "No right", true, said("No right")),
        (
            bus("LimitsExceeded"),
            "Already installing",
            false,
            Refusal::Asked,
        ),
        (
            bus("NotSupported"),
            "New permissions",
            true,
            Refusal::Permissions,
        ),
        (
            bus("NotSupported"),
            "No updates here",
            false,
            Refusal::Absent,
        ),
        (missing.to_string(), "No runtime", true, said("No runtime")),
        (missing.to_string(), "", true, said(missing)),
    ] {
        let told = ended(3, &name, words, counted);
        assert_eq!(told, Some(Err(refusal)), "{name}: {words}");
    }
}

/// The portal in memory.
struct Installer {
    state: std::path::PathBuf,
    /// The commit that is installed.
    installed: Mutex<&'static str>,
    /// How each update ends, with the commit installed then; none left: as the one before.
    ends: Mutex<VecDeque<(Result<(), Refusal>, &'static str)>>,
    updates: AtomicUsize,
    starts: AtomicUsize,
    starts_new: bool,
}

const OLD: &str = "old";
const SIGNED: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const NEXT: &str = "2222222222222222222222222222222222222222222222222222222222222222";

impl Portal for Installer {
    fn installed(&self) -> Result<Commits, Refusal> {
        Ok(Commits {
            running: OLD.to_string(),
            installed: self.installed.lock().unwrap().to_string(),
        })
    }

    fn update(&self, _: &Stop, part: &mut dyn FnMut(f64)) -> Result<(), Refusal> {
        self.updates.fetch_add(1, Ordering::Relaxed);
        part(0.5);
        let (end, installed) = next(&self.ends).expect("an end");
        *self.installed.lock().unwrap() = installed;
        end
    }

    fn start(&self) -> Result<(), Refusal> {
        self.starts.fetch_add(1, Ordering::Relaxed);
        let wanted = self.state.join(replace::WANTED);
        assert!(
            self.state.join("reopen.json").exists() && wanted.exists(),
            "both before the start"
        );
        match self.starts_new {
            true => Ok(()),
            false => Err(Refusal::Words("no".to_string())),
        }
    }
}

/// the program asks the system for the update, and what it then says comes from the commit
/// that is installed.
#[test]
fn the_press_where_the_system_installs() {
    let signed = |number, commit| text_of("0.2.0", number, None, Some(commit));
    let bench = |newest, ends: Vec<(Result<(), Refusal>, &'static str)>, starts_new| {
        let mut bench = Bench::new(of(newest));
        *bench.exchange.way.lock().unwrap() = Way::Portal;
        let system = Arc::new(Installer {
            state: bench.folder.join("state"),
            installed: Mutex::new(OLD),
            ends: Mutex::new(ends.into()),
            updates: AtomicUsize::new(0),
            starts: AtomicUsize::new(0),
            starts_new,
        });
        let mut setup = bench.session.updates_ref().setup.clone().unwrap();
        let desktop = Desktop {
            portal: system.clone(),
            id: "org.test.View".to_string(),
        };
        setup.portal = Some(desktop);
        bench.session.updates_mut().setup = Some(setup);
        (bench, system)
    };
    let press = |bench: &mut Bench| {
        bench.press(UPDATE_DOWNLOAD);
        bench.ended()
    };
    let asked = |system: &Installer| system.updates.load(Ordering::Relaxed);
    let one = || vec![signed(101, SIGNED)];

    // Automatically is a check and no more. Then: the end of the update with the old commit still
    // there is not the new version, and one that is gone through leaves both files to Restart.
    let ends = vec![(Ok(()), OLD), (Ok(()), SIGNED)];
    let newest = vec![signed(101, SIGNED), signed(101, SIGNED), Err(network())];
    let (mut bench1, system) = bench(newest, ends, true);
    bench1.checks("auto");
    assert_eq!(bench1.check(), UpdateState::Available);
    assert_eq!((asked(&system), bench1.asked()[2]), (0, 0));
    assert!(bench1.session.update_may_ask());
    assert_eq!(press(&mut bench1), UpdateState::Available);
    assert_eq!(bench1.session.update_hint(), Some("update-not-yet"));
    assert_eq!(press(&mut bench1), UpdateState::Installed);
    assert!(!bench1.session.update_may_ask());
    for said in ["said again", "without a network"] {
        assert_eq!(bench1.check(), UpdateState::Installed, "{said}");
        let status = bench1.session.update_ready().map(|(id, _)| id);
        assert_eq!(status, Some("update-installed"), "{said}");
    }
    assert_eq!((asked(&system), bench1.asked()[2]), (2, 0));
    assert!(!bench1.quits());
    // a file is being saved at the press, and a report typed before the second one.
    let gate = bench1.holds(2);
    let zip = bench1.folder.join("report.zip");
    bench1.command("report.save", json!({ "path": zip }));
    bench1.press(UPDATE_INSTALL);
    let (work, only_close) = ("update-work-file", false);
    let working = UpdateState::Working { work, only_close };
    assert_eq!(*bench1.session.update_state(), working);
    bench1.types("The page is black");
    drop(gate);
    bench1.saved();
    bench1.press(UPDATE_INSTALL);
    assert_eq!(*bench1.session.update_state(), UpdateState::Installed);
    assert_eq!(system.starts.load(Ordering::Relaxed), 0);
    assert!(!bench1.folder.join("state/reopen.json").exists());
    bench1.press(UPDATE_INSTALL);
    // The guard alone: another thread's count, which no poll brings.
    let start = crate::hang_tests::start();
    while system.starts.load(Ordering::Relaxed) == 0 {
        start.check("the installed version is started");
        std::thread::sleep(Duration::from_millis(1));
    }
    for _ in 0..50 {
        bench1.session.poll(&bench1.jobs);
        assert!(!bench1.quits(), "not before the mark");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(*bench1.session.update_state(), UpdateState::Starting);
    let [wanted, answered] =
        [replace::WANTED, replace::STARTED].map(|name| system.state.join(name));
    std::fs::copy(wanted, answered).unwrap();
    bench1.ended();
    assert!(bench1.quits() && system.starts.load(Ordering::Relaxed) == 1);
    let left = |name| bench1.folder.join("state").join(name).exists();
    assert!(left("reopen.json") && !left(replace::WANTED) && !left(replace::STARTED));

    // The installed version does not start: the program stays, with nothing left to open.
    let (mut bench1, _) = bench(one(), vec![(Ok(()), SIGNED)], false);
    bench1.check();
    press(&mut bench1);
    let state = bench1.install();
    assert!(
        matches!(&state, UpdateState::Failed { step: UpdateStep::Install, why }
            if why.code == "update.start"),
        "{state:?}"
    );
    bench1.stays();

    // A third commit: the text is read once more, and names it or does not.
    for (newest, state) in [
        (signed(102, NEXT), UpdateState::Installed),
        (
            signed(101, SIGNED),
            downloaded(Way::ByHand(Some(Reason::Another))),
        ),
    ] {
        let newest = vec![signed(101, SIGNED), newest];
        let (mut bench, system) = bench(newest, vec![(Ok(()), NEXT)], true);
        bench.check();
        let before = bench.asked()[0];
        assert_eq!(press(&mut bench), state);
        assert_eq!((asked(&system), bench.asked()[0]), (1, before + 1));
    }

    // A version between the two was installed before the press: the end of the update tells, until
    // the text names that very one.
    let mut newest = vec![signed(101, SIGNED); 3];
    newest.push(signed(102, NEXT));
    let ends = vec![(Ok(()), NEXT), (Err(Refusal::NotInFront), NEXT)];
    let (mut bench1, system) = bench(newest, ends, true);
    *system.installed.lock().unwrap() = NEXT;
    bench1.check();
    for id in ["update-not-yet", "update-in-front"] {
        assert_eq!(press(&mut bench1), UpdateState::Available);
        assert_eq!(bench1.session.update_hint(), Some(id));
    }
    assert_eq!(press(&mut bench1), UpdateState::Installed);

    // Another copy is at it: the system is not asked.
    let (mut bench1, system) = bench(one(), vec![(Ok(()), SIGNED)], true);
    bench1.check();
    let updates = bench1.folder.join("cache/updates");
    std::fs::create_dir_all(&updates).unwrap();
    let lock = std::fs::File::create(updates.join("updates.lock")).unwrap();
    lock.lock().unwrap();
    assert_eq!(press(&mut bench1), UpdateState::Busy);
    assert_eq!(asked(&system), 0);
    release(lock);
    // That copy has brought it.
    *system.installed.lock().unwrap() = SIGNED;
    assert_eq!(press(&mut bench1), UpdateState::Installed);
    assert_eq!(asked(&system), 0);

    // The refusals.
    let hint = |id| (UpdateState::Available, Some(id));
    let command = "flatpak permission-remove flatpak updates org.test.View";
    let denied = UpdateState::Failed {
        step: UpdateStep::Install,
        why: Error::new("update.denied").arg("command", command),
    };
    let by_hand_for = |reason| (downloaded(Way::ByHand(reason)), None);
    for (refusal, (state, id)) in [
        (Refusal::NotInFront, hint("update-in-front")),
        (Refusal::Asked, hint("update-answer-first")),
        (Refusal::Denied, (denied, None)),
        (Refusal::Permissions, by_hand_for(Some(Reason::Permissions))),
        (Refusal::Absent, by_hand_for(None)),
    ] {
        let (mut bench, _) = bench(one(), vec![(Err(refusal), OLD)], true);
        bench.check();
        assert_eq!(press(&mut bench), state);
        assert_eq!(bench.session.update_hint(), id);
    }
}


#[test]
fn a_failed_installation_is_told_once() {
    let newer = |number| of(vec![text("0.2.0", number, None)]);
    // The file as the helper writes it.
    let write = |folder: &std::path::Path, code: &str| {
        let failed = json!({
            "format": 1, "try": "0".repeat(32), "version": "0.2.0", "number": 101, "code": code,
        });
        std::fs::create_dir_all(folder.join("state")).unwrap();
        std::fs::write(
            folder.join("state").join(replace::FAILED),
            failed.to_string(),
        )
        .unwrap();
    };
    let start = |source: Memory, folder: &std::path::Path, build: (&str, u32)| {
        let system = Some(System::MacosUniversal);
        let mut bench = Bench::at(source, Some(build), system, folder.to_path_buf());
        *bench.exchange.way.lock().unwrap() = Way::Itself(None);
        let stored = Arrangement {
            checks: "auto".to_string(),
            ..bench.session.start_arrangement().clone()
        };
        bench.session.set_start_arrangement(stored);
        bench
    };
    let shows = |bench: &mut Bench| {
        bench.session.first_frame_drawn();
        bench.session.poll(&bench.jobs);
        assert_eq!(bench.windows(), 0, "the files first");
        bench.session.reopened_asked();
        bench.session.poll(&bench.jobs);
        bench.windows()
    };

    let mut first = Bench::new(newer(101));
    let folder = first.folder.clone();
    first.check();
    write(&folder, "update.start");
    let mut bench = start(newer(101), &folder, ("0.1.0", 100));
    let told = failed(UpdateStep::Install, "update.start");
    assert_eq!(*bench.session.update_state(), told);
    assert_eq!(shows(&mut bench), 1);
    assert_eq!(bench.asked(), [0; 3], "the day's check waits");

    // The next start: nothing is told, nothing downloaded by itself; by hand from the menu.
    let mut bench = start(newer(101), &folder, ("0.1.0", 100));
    assert_eq!(shows(&mut bench), 0);
    bench.later(48);
    assert_eq!(*bench.session.update_state(), UpdateState::Available);
    assert_eq!(bench.asked()[2], 0);
    bench.press(UPDATE_DOWNLOAD);
    assert_eq!(bench.ended(), by_hand());

    // Try Again in its window: by itself once more.
    write(&folder, "update.start");
    let mut bench = start(newer(101), &folder, ("0.1.0", 100));
    shows(&mut bench);
    bench.press(UPDATE_INSTALL);
    bench.session.settle(&bench.jobs);
    assert_eq!(bench.ended(), downloaded(Way::Itself(None)));

    // No fault of the build: its way stays.
    write(&folder, "update.interrupted");
    let mut bench = start(newer(101), &folder, ("0.1.0", 100));
    assert_eq!(shows(&mut bench), 1);
    bench.later(48);
    assert_eq!(bench.ended(), downloaded(Way::Itself(None)));

    // A build above the one that failed is as any other, and its start deletes the file.
    write(&folder, "update.start");
    let mut bench = start(newer(102), &folder, ("0.1.0", 100));
    shows(&mut bench);
    bench.later(96);
    assert_eq!(bench.ended(), downloaded(Way::Itself(None)));
    let bench = start(newer(102), &folder, ("0.2.0", 102));
    assert_eq!(*bench.session.update_state(), UpdateState::Idle);
    assert!(!folder.join("state").join(replace::FAILED).exists());

    // Without a key none of it is read.
    write(&folder, "update.start");
    let bench = Bench::at(
        newer(101),
        None,
        Some(System::MacosUniversal),
        folder.clone(),
    );
    assert_eq!(*bench.session.update_state(), UpdateState::Idle);
    let build = ifpdf_view_updates::Build::new("0.1.0", 100).unwrap();
    let kept = Failed::kept(&folder.join("state"), &build).expect("left as it is");
    assert!(!kept.shown);
}
