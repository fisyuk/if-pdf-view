


use std::time::{Duration, UNIX_EPOCH};

use super::zip::{Method, Zip, dos_time};
use super::zip_tests::{system_list, system_unzip};

/// A file of the test's own in the system's temporary folder, removed when dropped.
pub(crate) struct Scratch(pub std::path::PathBuf);

impl Scratch {
    /// A path of its own in the system's temporary folder: the process's id and a count, so
    /// tests running side by side never share one (one's drop would remove the other's file).
    pub(crate) fn new(name: &str) -> Scratch {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let unique = format!("ifpdf-view-{}-{n}-{name}", std::process::id());
        Scratch(std::env::temp_dir().join(unique))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_file(&self.0).ok();
    }
}

/// every entry's bytes, a Store entry and a Deflate entry among them, equal what went in,
/// as the system's own reader reads them.
#[test]
fn t8_the_system_reads_the_zip() {
    let text: Vec<u8> = (0..20_000)
        .flat_map(|i: u32| format!("line {i}\n").into_bytes())
        .collect();
    let picture: Vec<u8> = (0..70_000u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect();
    let entries = [
        (
            "report.json",
            br#"{"format":"ifpdf-report/1"}"#.to_vec(),
            Method::Deflate,
        ),
        ("session-log.jsonl", text, Method::Deflate),
        ("picture-1.png", picture, Method::Store),
        ("empty.txt", Vec::new(), Method::Deflate),
    ];
    let mut zip = Zip::new(UNIX_EPOCH + Duration::from_secs(1_766_000_000));
    for (name, data, method) in &entries {
        zip.add(name, data, *method).expect("the entry");
    }
    let file = Scratch::new("t8.zip");
    std::fs::write(&file.0, zip.finish().expect("the zip")).expect("the file");
    for (name, data, _) in &entries {
        assert!(
            system_unzip(&file.0, name) == *data,
            "{name} read back differs"
        );
    }
}

/// The DOS time of known moments (APPNOTE 4.4.6: year from 1980, two-second steps).
#[test]
fn dos_time_of_known_moments() {
    // 2026-12-18 21:30:45 UTC is 1,797,629,445 s after 1970 (date -u -r 1797629445).
    let (time, date) = dos_time(1_797_629_445);
    assert_eq!((date >> 9, (date >> 5) & 15, date & 31), (46, 12, 18));
    assert_eq!(
        (time >> 11, (time >> 5) & 63, (time & 31) * 2),
        (21, 30, 44)
    );
    assert_eq!(dos_time(0), (0, (1 << 5) | 1));
}

/// the home folder (plain, JSON-escaped, with either slash) and the user name leave no
/// trace; every `.jsonl` line still parses; a two-letter name and a name inside a longer word
/// stay.
#[test]
fn t9_the_scrub_leaves_no_path_or_name() {
    use crate::timing::scrub;
    let windows = r"C:\Users\olga";
    let lines = [
        serde_json::json!({ "path": format!("{windows}\\Documents\\a.pdf"), "who": "olga" })
            .to_string(),
        serde_json::json!({ "path": "C:/Users/olga/b.pdf", "note": "olga's file, not olgas" })
            .to_string(),
        format!("plain {windows}\\c.pdf and C:/Users/olga/d.pdf"),
    ];
    let text = lines.join("\n");
    let out = scrub(&text, windows, "olga");
    let mac = scrub("/Users/olga/x.pdf by olga", "/Users/olga", "olga");
    assert_eq!(mac, "~/x.pdf by <user>");
    for line in out.lines() {
        assert!(!line.contains("Users") && !line.contains("olga'"), "{line}");
    }
    assert!(out.contains("olgas"), "a name inside a longer word stays");
    for line in out.lines().take(2) {
        serde_json::from_str::<serde_json::Value>(line).expect("still JSON");
    }
    assert_eq!(scrub("by al at /h/al", "/h/al", "al"), "by al at ~");
}




#[test]
fn t9_the_scrub_keeps_the_logs_own_words() {
    use crate::timing::{Event, Timing, Value, scrub};
    let home = r"C:\Users\view";
    let mut own = String::new();
    Timing::new().header().write(&mut own);
    Event::new("view").with("kind", "open").write(&mut own);
    Event::new("action")
        .with("command", Value::Text("view.zoom.set".into()))
        .write(&mut own);
    assert_eq!(scrub(&own, home, "view"), own);
    let mut later = String::new();
    Event::new("action")
        .with("path", Value::Text(r"D:\shared\view\a.pdf".into()))
        .with("note", Value::Text("denied for view".into()))
        .write(&mut later);
    let expected = later
        .replace(r"\\view\\", r"\\<user>\\")
        .replace("for view", "for <user>");
    assert_ne!(expected, later);
    assert_eq!(scrub(&later, home, "view"), expected);
}

/// The program's own name in a sentence stays whole for a user named as a part of it, and that
/// user's name goes from every path and value as any other's; so does a name equal to the program's.
#[test]
fn the_scrub_keeps_the_programs_name() {
    use crate::timing::scrub;
    for user in ["file", "view", "ifpdf"] {
        let home = format!("/home/{user}");
        for own in [
            "2026-12-29 INFO ifpdf-view 0.1.0 starts on Linux\n",
            "stopped: \"ifpdf-view\" (ifpdf-view, ifpdf-view: ifpdf-view).",
            "This is ifpdf-view.",
        ] {
            assert_eq!(scrub(own, &home, user), own, "{user}");
        }
        for (text, clean) in [
            (format!("{home}/a.pdf"), "~/a.pdf"),
            (format!("/data/{user}/a.pdf"), "/data/<user>/a.pdf"),
            (format!(r"D:\{user}\a.pdf"), r"D:\<user>\a.pdf"),
            (format!("denied for {user}"), "denied for <user>"),
            (
                format!("ifpdf-view: denied for {user}."),
                "ifpdf-view: denied for <user>.",
            ),
        ] {
            assert_eq!(scrub(&text, &home, user), clean);
        }
    }
    // In a path the program's name may be another's folder.
    for (text, clean) in [
        ("/data/ifpdf-view/a.pdf", "/data/ifpdf-<user>/a.pdf"),
        ("a ifpdf-view.pdf", "a ifpdf-<user>.pdf"),
    ] {
        assert_eq!(scrub(text, "/home/view", "view"), clean);
    }
    let whole = scrub("ifpdf-view starts", "/home/ifpdf-view", "ifpdf-view");
    assert_eq!(whole, "<user> starts");
}

/// A session with View's commands and one window of 800 × 600.
struct Bench {
    session: crate::Session,
    registrar: crate::Registrar,
    jobs: crate::jobs::Jobs,
    window: crate::WindowId,
}

impl Bench {
    fn new() -> Bench {
        let mut registrar = crate::Registrar::new();
        registrar
            .add(&crate::ViewExtension)
            .expect("View's extension registers");
        let mut session =
            crate::Session::new(std::sync::Arc::new(ifpdf_view_drawing::EngineRender));
        registrar
            .give_points(&mut session)
            .expect("the points register");
        let window = session.open_window();
        session.set_area(window, 800.0, 600.0, 1.0);
        Bench {
            session,
            registrar,
            jobs: crate::jobs::Jobs::new(2, None),
            window,
        }
    }

    fn run(&mut self, id: &str, settings: serde_json::Value) -> Result<(), crate::Error> {
        let mut cx = crate::RunContext::new(&mut self.session, Some(self.window), &self.jobs);
        self.registrar
            .registry()
            .run_json(&mut cx, id, settings)
            .map(|_| ())
    }

    /// Polls until `done` holds; fails at once when two polls in a row show that nothing can bring
    /// it. Not `Wait::polled`: `Session::busy` counts neither the saves nor the report's sending
    /// and upload.
    fn until(&mut self, done: impl Fn(&crate::Session) -> bool) {
        let (start, mut idle) = (crate::hang_tests::start(), 0);
        loop {
            self.session.poll(&self.jobs);
            if done(&self.session) {
                return;
            }
            start.check("the state comes");
            let (session, report) = (&self.session, self.session.report_ref());
            let uploads = report.upload.as_ref().is_some_and(|pdf| pdf.step.is_some());
            let works = session.busy()
                || session.wake_at().is_some()
                || session.saving()
                || report.sending.is_some()
                || uploads;
            idle = if works { 0 } else { idle + 1 };
            assert!(
                idle < 2,
                "the state comes: no job runs and no wake is armed; the report is {:?}",
                report.draft.state
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

impl Bench {
    /// The command in the window: whether it asks for a picture of it.
    fn asks(&mut self, id: &str, settings: serde_json::Value) -> bool {
        let mut cx = crate::RunContext::new(&mut self.session, Some(self.window), &self.jobs);
        (self.registrar.registry())
            .run_json(&mut cx, id, settings)
            .expect("the command");
        (cx.take_requests()).contains(&crate::WindowRequest::Snapshot(self.window))
    }

    fn report_asks(&mut self) -> bool {
        self.asks("help.report", serde_json::json!({}))
    }

    /// Opens a document of its own in the window, in place of what it shows.
    fn open_another(&mut self) -> Scratch {
        let file = scratch_file("report-shot.pdf", &ifpdf_view_document::testing::info_pdf());
        let (window, before) = (self.window, self.session.shown_document(self.window));
        let path = file.0.to_str().unwrap();
        (self.run("file.open", serde_json::json!({ "path": path }))).expect("file.open");
        self.until(|session| {
            let shown = session.shown_document(window);
            shown.is_some() && shown != before
        });
        file
    }

    /// The picture a `help.report` or a Retake asked for comes.
    fn shoot(&mut self) {
        let window = self.window;
        (self.session).set_report_snapshot(window, picture_bytes(true, 3_000));
    }
}

/// A report sent from a window without a document leaves no picture to keep: with a document
/// opened since, the next Report a Problem asks for one.
#[test]
fn a_report_after_a_sent_one_takes_its_own_picture() {
    let stub = Stub::new(taken_reply);
    let mut bench = Bench::new();
    (bench.session).set_reports(Some(stub.service()), None, "ifPDF View");
    assert!(bench.report_asks(), "the first report");
    bench.shoot();
    let words = serde_json::json!({ "title": "No window", "description": "Empty." });
    bench.run("report.edit", words).expect("report.edit");
    send_to_end(&mut bench);
    // The Report window, still open, takes the picture again after the sending.
    bench.shoot();
    let _document = bench.open_another();
    assert!(bench.report_asks());
}

/// Words already written keep their picture while the window shows the same document, and lose
/// it to a new one once it shows another, also after an edit of the draft has seen that other.
#[test]
fn written_words_keep_the_picture_of_their_document() {
    let mut bench = Bench::new();
    let _first = bench.open_another();
    assert!(bench.report_asks(), "the first report");
    bench.shoot();
    assert!(bench.report_asks(), "no words yet");
    bench.shoot();
    let words = serde_json::json!({ "title": "Hairlines vanish" });
    bench.run("report.edit", words).expect("report.edit");
    assert!(!bench.report_asks(), "the same document");
    let _second = bench.open_another();
    assert!(bench.report_asks(), "another document");
    bench.shoot();
    let _third = bench.open_another();
    let words = serde_json::json!({ "description": "At 400 %." });
    bench.run("report.edit", words).expect("report.edit");
    assert!(bench.report_asks(), "another document, seen by an edit");
}

/// No picture is asked for where the draft takes none, or while it is being sent.
#[test]
fn no_picture_for_a_draft_without_one_or_being_sent() {
    let gate = std::sync::Arc::<Gate>::default();
    let held = gate.clone();
    let stub = Stub::new(move |request| Reply::Held(held.clone(), Box::new(taken_reply(request))));
    let mut bench = Bench::new();
    (bench.session).set_reports(Some(stub.service()), None, "ifPDF View");
    assert!(bench.report_asks(), "the first report");
    bench.shoot();
    let off = serde_json::json!({ "snapshot": false });
    bench.run("report.edit", off).expect("report.edit");
    let _first = bench.open_another();
    assert!(!bench.report_asks(), "the picture is off");
    let words =
        serde_json::json!({ "snapshot": true, "title": "Hairlines", "description": "Gone." });
    assert!(
        bench.asks("report.edit", words),
        "on again, another document"
    );
    (bench.run("report.send", serde_json::json!({}))).expect("report.send");
    let _second = bench.open_another();
    assert!(bench.session.report_draft().sending());
    assert!(!bench.report_asks(), "a draft being sent");
    gate.open();
}

/// The Timing Log's lines of the ends of the sendings, each without its time.
fn ends(session: &crate::Session) -> Vec<serde_json::Value> {
    (session.timing().events().iter())
        .filter(|event| matches!(event.name, "report.end" | "report.pdf.end"))
        .map(|event| {
            let mut text = String::new();
            event.write(&mut text);
            let mut line: serde_json::Value = serde_json::from_str(&text).expect("a JSON line");
            line.as_object_mut().expect("an object").remove("t");
            line
        })
        .collect()
}

/// The line of a report sent with the number `number`.
fn sent_line(number: u64) -> serde_json::Value {
    serde_json::json!({ "event": "report.end", "outcome": "sent", "number": number })
}

/// A file of `bytes` in a scratch place of the test's own.
fn scratch_file(name: &str, bytes: &[u8]) -> Scratch {
    let file = Scratch::new(name);
    std::fs::write(&file.0, bytes).expect("the scratch file");
    file
}

/// Bytes that begin with a picture's signature: PNG's, or a JPEG's SOI and a marker.
fn picture_bytes(png: bool, len: usize) -> Vec<u8> {
    let head: &[u8] = if png {
        &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]
    } else {
        &[0xFF, 0xD8, 0xFF, 0xE0]
    };
    let mut bytes = head.to_vec();
    bytes.extend((0..len.saturating_sub(head.len())).map(|i| (i * 7 % 251) as u8));
    bytes
}





#[test]
fn t7_the_saved_zip() {
    use super::limits;
    let mut bench = Bench::new();
    let pdf = ifpdf_view_document::testing::info_pdf();
    let document = scratch_file("t7.pdf", &pdf);
    bench
        .run(
            "file.open",
            serde_json::json!({ "path": document.0.to_str().unwrap() }),
        )
        .expect("file.open");
    let window = bench.window;
    // With the information gathered, `about.txt` has all it can hold of a file.
    bench.until(|session| session.ready_info(window).is_some());
    // The system's name and the commit, which `about.txt` leaves out where none is given.
    let program = ("A system".to_string(), Some("abc1234".to_string()));
    bench.session.timing_mut().set_program(program.0, program.1);
    bench
        .run("help.report", serde_json::json!({}))
        .expect("help.report");
    let shot = picture_bytes(true, 3_000);
    bench.session.set_report_snapshot(window, shot.clone());
    let words = serde_json::json!({
        "kind": "question", "title": "Hairlines vanish", "description": "At 400 %.", "attach": true
    });
    bench.run("report.edit", words).expect("report.edit");
    let png = scratch_file("t7-a.png", &picture_bytes(true, 5_000));
    let jpg = scratch_file("t7-b.jpg", &picture_bytes(false, 6_000));
    for picture in [&png, &jpg] {
        let path = picture.0.to_str().unwrap();
        bench
            .run("report.picture", serde_json::json!({ "path": path }))
            .expect("report.picture");
    }
    let log = scratch_file("t7-program.log", b"a line\n");
    // The older log is there only once the newer has gone over its size.
    let older = Scratch::new("t7-program.1.log");
    let logs = vec![older.0.clone(), log.0.clone()];
    bench.session.set_report_logs(logs);
    let holds_pdf = |bytes: &[u8]| bytes.windows(pdf.len()).any(|w| w == pdf.as_slice());

    let save = |bench: &mut Bench, zip: &Scratch| {
        let path = zip.0.to_str().unwrap();
        bench
            .run("report.save", serde_json::json!({ "path": path }))
            .expect("report.save");
        bench.until(|session| !session.saving());
    };
    let with = Scratch::new("t7-with.zip");
    save(&mut bench, &with);
    assert!(bench.session.report_draft().attach, "attach is on");
    let names = system_list(&with.0);
    // All that a report holds: these entries, and in `about.txt` the keys below. The line beside
    // Send, `report-note` in `en.ftl` and `ru.ftl`, names it to the person: what is added here is
    // added to that line too, and to the help page `report-a-problem`.
    let saved = [
        "report.json",
        "about.txt",
        "file-log.jsonl",
        "session-log.jsonl",
        "program.log",
        "snapshot.png",
        "picture-1.png",
        "picture-2.jpg",
    ];
    assert_eq!(names, saved);
    let entry = |name: &str| system_unzip(&with.0, name);
    let about = String::from_utf8(entry("about.txt")).expect("about.txt is text");
    let about: Vec<&str> = (about.lines())
        .map(|line| line.split_once(": ").map_or(line, |(key, _)| key))
        .collect();
    assert_eq!(
        about,
        [
            "version",
            "commit",
            "engine",
            "system",
            "system_name",
            "arch",
            "cores",
            "memory_mib",
            "keep",
            "scale",
            "width",
            "height",
            "doc",
            "hash",
            "bytes",
            "pages",
            "inks",
            "layers",
            "file-log.jsonl",
        ]
    );
    for name in &names {
        assert!(!holds_pdf(&entry(name)), "{name} holds the PDF");
    }
    let json: serde_json::Value = serde_json::from_slice(&entry("report.json")).expect("JSON");
    let keys: Vec<&str> = json
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let mut expected = [
        "format",
        "product",
        "version",
        "system",
        "type",
        "title",
        "description",
    ];
    expected.sort_unstable();
    let mut keys = keys;
    keys.sort_unstable();
    assert_eq!(keys, expected);
    assert_eq!(json["format"], "ifpdf-report/1");
    assert_eq!(json["product"], "view");
    assert_eq!(json["type"], "question");
    assert_eq!(json["title"], "Hairlines vanish");
    assert_eq!(json["description"], "At 400 %.");
    assert!(entry("snapshot.png") == shot, "the snapshot");
    assert!(
        entry("picture-1.png") == std::fs::read(&png.0).unwrap(),
        "the PNG"
    );
    assert!(
        entry("picture-2.jpg") == std::fs::read(&jpg.0).unwrap(),
        "the JPEG"
    );
    let name = with.0.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(bench.session.report_draft().saved, Some(Ok(name)));

    let off = serde_json::json!({ "attach": false, "snapshot": false });
    bench.run("report.edit", off).expect("report.edit");
    let without = Scratch::new("t7-without.zip");
    save(&mut bench, &without);
    let names = system_list(&without.0);
    assert_eq!(names, [&saved[..5], &saved[6..]].concat());
    for name in &names {
        assert!(
            !holds_pdf(&system_unzip(&without.0, name)),
            "{name} holds the PDF"
        );
    }

    // Another file in the same window: the timing log still holds what names the first one, as
    // `report-note` in `en.ftl` and `ru.ftl` tells the person.
    let about_hash = |zip: &Scratch| {
        let about = String::from_utf8(system_unzip(&zip.0, "about.txt")).expect("about.txt");
        let hash = about.lines().find_map(|line| line.strip_prefix("hash: "));
        hash.expect("the hash").to_string()
    };
    let first = about_hash(&with);
    let other = ifpdf_view_document::testing::marked_pdf("TBB");
    let other = scratch_file("t7-other.pdf", &other);
    let shown = bench.session.shown_document(window);
    bench
        .run(
            "file.open",
            serde_json::json!({ "path": other.0.to_str().unwrap() }),
        )
        .expect("file.open");
    bench.until(|session| {
        session.shown_document(window) != shown && session.ready_info(window).is_some()
    });
    let after = Scratch::new("t7-after.zip");
    save(&mut bench, &after);
    assert_ne!(about_hash(&after), first, "the window shows the other file");
    let session_log = system_unzip(&after.0, "session-log.jsonl");
    let session_log = String::from_utf8(session_log).expect("session-log.jsonl is text");
    assert!(session_log.contains(&first), "{first}: {session_log}");

    // Three more pictures of 7,000,000 bytes: the zip passes 20,000,000 bytes.
    let large = scratch_file("t7-large.png", &picture_bytes(true, 7_000_000));
    for _ in 0..3 {
        let path = large.0.to_str().unwrap();
        bench
            .run("report.picture", serde_json::json!({ "path": path }))
            .expect("report.picture");
    }
    let folder = Scratch::new("t7-large");
    std::fs::create_dir(&folder.0).expect("a folder of its own");
    let refused = Scratch(folder.0.join("large.zip"));
    save(&mut bench, &refused);
    let Some(Err(error)) = &bench.session.report_draft().saved else {
        panic!("the save fails: {:?}", bench.session.report_draft().saved);
    };
    assert_eq!(error.code, "report.large");
    let size: usize = error.get("size").unwrap().parse().unwrap();
    assert!(size > limits::ZIP);
    std::fs::remove_dir(&folder.0).expect("no zip and no temporary file is left");
}

/// `log.report` with a file of some megabytes, more than its buffer holds at once: the zip's first
/// entry is the file whole, as the system's reader reads it, and both its headers tell its CRC-32
/// and its size.
#[test]
fn a_report_streams_the_file() {
    let mut bench = Bench::new();
    let pdf = sized_pdf(3_300_001);
    let document = scratch_file("v151.pdf", &pdf);
    let path = document.0.to_str().unwrap();
    (bench.run("file.open", serde_json::json!({ "path": path }))).expect("file.open");
    let window = bench.window;
    bench.until(|session| session.shown_document(window).is_some());
    let saved = Scratch::new("v151.zip");
    let settings = serde_json::json!({ "path": saved.0.to_str().unwrap(), "attach": true });
    bench.run("log.report", settings).expect("log.report");
    bench.until(|session| !session.saving());
    let name = saved.0.file_name().unwrap().to_str().unwrap();
    assert_eq!(bench.session.last_save(window), Some(&Ok(name.to_string())));

    assert_eq!(system_list(&saved.0)[0], "document.pdf");
    assert!(
        system_unzip(&saved.0, "document.pdf") == pdf,
        "the file whole"
    );
    let zip = std::fs::read(&saved.0).expect("the zip");
    // APPNOTE 4.3.7 and 4.3.12: the CRC-32, then the two sizes, 14 bytes into a local header and
    // 16 into a central one, whose place the archive's last 22 bytes tell (4.3.16).
    let word = |at: usize| u32::from_le_bytes(zip[at..at + 4].try_into().unwrap());
    let central = word(zip.len() - 22 + 16) as usize;
    let size = u32::try_from(pdf.len()).unwrap();
    for at in [14, central + 16] {
        let told = [at, at + 4, at + 8].map(word);
        assert_eq!(told, [crc32fast::hash(&pdf), size, size]);
    }
}

/// The report file's logs go whole: a session log of lines Deflate
/// cannot fold, its zip past the 64,000 bytes the logs were once cut to, reaches the sent zip
/// byte for byte, as the system's reader reads it, and the saved zip's entries alike.
#[test]
fn the_logs_go_whole() {
    use super::{Facts, log_zip};
    let mut log = b"{\"log\":\"session\"}\n".to_vec();
    let mut x: u64 = 1;
    while log.len() < 300_000 {
        let mut line = String::from("{\"e\":\"");
        for _ in 0..8 {
            x = x
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            line.push_str(&format!("{x:016x}"));
        }
        line.push_str("\"}\n");
        log.extend_from_slice(line.as_bytes());
    }
    let about = b"about\n".to_vec();
    let entries = vec![
        ("about.txt", about.clone()),
        ("session-log.jsonl", log.clone()),
    ];
    let at = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let (saved, zip) = log_zip(&Facts::default(), entries, at).expect("the log zip");
    let file = Scratch::new("whole.zip");
    std::fs::write(&file.0, &zip).expect("the zip written");
    assert!(
        system_unzip(&file.0, "session-log.jsonl") == log,
        "the log goes whole"
    );
    assert!(
        system_unzip(&file.0, "about.txt") == about,
        "about.txt tells of no cut"
    );
    let entry = |name: &str| saved.iter().find(|(n, _)| *n == name).map(|(_, b)| b);
    assert!(
        entry("session-log.jsonl") == Some(&log),
        "the saved zip's log"
    );
    assert!(zip.len() > 64_000, "the zip is of {} bytes", zip.len());
}

/// The program's log in a report: of two files over the bound together their end, from the start of
/// a line, without the home folder and the user name; with neither file no entry, and the report is
/// saved all the same.
#[test]
fn the_program_log_goes_by_its_end() {
    use crate::timing::PROGRAM_LOG;
    let (home, user) = ("/home/anna.berg", "anna.berg");
    let mut bench = Bench::new();
    let program_log = |bench: &Bench| {
        let mut job = bench.session.report_job(None, false).expect("the job");
        (job.home, job.user) = (home.to_string(), user.to_string());
        let entries = job.entries().expect("the entries");
        let entry = entries.into_iter().find(|(name, _)| *name == "program.log");
        entry.map(|(_, bytes)| String::from_utf8(bytes).expect("UTF-8"))
    };
    // Lines of different lengths, so that the bound falls inside one.
    let lines = |from: usize| -> Vec<String> {
        (from..from + 9_000)
            .map(|n| format!("line {n} of {user} in {home}/jobs/{}\n", "x".repeat(n % 37)))
            .collect()
    };
    let (before, now) = (lines(0), lines(9_000));
    let files = [&before, &now].map(|lines| scratch_file("program.log", lines.concat().as_bytes()));
    let paths = || files.iter().map(|file| file.0.clone()).collect();
    bench.session.set_report_logs(paths());

    let whole: Vec<String> = (before.iter().chain(&now))
        .map(|line| line.replace(home, "~").replace(user, "<user>"))
        .collect();
    let text = program_log(&bench).expect("the program's log");
    let count = text.lines().count();
    assert!(count > now.len(), "the older file's end is in it: {count}");
    assert!(
        text == whole[whole.len() - count..].concat(),
        "whole lines, to the last"
    );
    // The most lines that fit: one more is over the bound.
    let all: Vec<&String> = before.iter().chain(&now).collect();
    let read = |count: usize| -> usize { all[all.len() - count..].iter().map(|l| l.len()).sum() };
    let most = PROGRAM_LOG as usize;
    assert!(
        read(count) <= most && read(count + 1) > most,
        "{count} lines"
    );

    drop(files);
    assert_eq!(program_log(&bench), None);
    let zip = Scratch::new("no-program-log.zip");
    let path = serde_json::json!({ "path": zip.0.to_str().unwrap() });
    bench.run("report.save", path).expect("report.save");
    bench.until(|session| !session.saving());
    assert!(!system_list(&zip.0).contains(&"program.log".to_string()));
}

/// `report.json` within its bound: a description of 20,000 four-byte
/// characters, the contract's longest, goes whole; one of 70,000 is cut at a character's end
/// and the note ends it, the same in the draft the window shows and in the saved zip.
#[test]
fn report_json_within_its_bound() {
    use super::{CUT, limits};
    let mut bench = Bench::new();
    bench
        .run("help.report", serde_json::json!({}))
        .expect("help.report");
    for (count, whole) in [(20_000, true), (70_000, false)] {
        let description = "\u{1F5A8}".repeat(count);
        let words = serde_json::json!({ "title": "Long", "description": description });
        bench.run("report.edit", words).expect("report.edit");
        let shown = bench.session.report_draft().description.clone();
        let zip = Scratch::new("bound.zip");
        let path = zip.0.to_str().unwrap();
        bench
            .run("report.save", serde_json::json!({ "path": path }))
            .expect("report.save");
        bench.until(|session| !session.saving());
        let bytes = system_unzip(&zip.0, "report.json");
        assert!(
            bytes.len() <= limits::REPORT_JSON,
            "report.json of {} bytes",
            bytes.len()
        );
        let json: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON");
        assert_eq!(
            json["description"],
            shown.as_str(),
            "the window shows the cut"
        );
        if whole {
            assert_eq!(shown, description, "{count} characters go whole");
        } else {
            let kept = shown.strip_suffix(CUT).expect("the note ends the cut");
            assert!(kept.len() < description.len() && description.starts_with(kept));
        }
    }
}

/// A title far over the bound of `report.json` takes nothing of the description: the draft
/// keeps both as given, and the saved zip's `report.json`, within its bound, holds the title's
/// first characters on one line and the whole description.
#[test]
fn a_long_title_leaves_the_description() {
    use super::{limits, send};
    let mut bench = Bench::new();
    bench
        .run("help.report", serde_json::json!({}))
        .expect("help.report");
    let title = "A\nb".repeat(100_000);
    let words = serde_json::json!({ "title": title, "description": "At 400 %." });
    bench.run("report.edit", words).expect("report.edit");
    let draft = bench.session.report_draft();
    assert!(draft.title == title, "the title as typed");
    assert_eq!(draft.description, "At 400 %.");
    let zip = Scratch::new("title.zip");
    let path = zip.0.to_str().unwrap();
    bench
        .run("report.save", serde_json::json!({ "path": path }))
        .expect("report.save");
    bench.until(|session| !session.saving());
    let bytes = system_unzip(&zip.0, "report.json");
    assert!(bytes.len() <= limits::REPORT_JSON);
    let json: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON");
    let kept: String = (title.replace('\n', " ").chars())
        .take(send::limits::TITLE)
        .collect();
    assert_eq!(json["title"], kept.as_str());
    assert_eq!(json["description"], "At 400 %.");
}

/// a picture by its first bytes, whatever its name; a file of another kind refused, the
/// error naming the file without its folder; the sixth picture and one over 10,000,000 bytes
/// refused.
#[test]
fn t10_pictures() {
    use super::{PictureKind, limits};
    let mut bench = Bench::new();
    let add = |bench: &mut Bench, file: &Scratch| {
        let path = file.0.to_str().unwrap();
        bench.run("report.picture", serde_json::json!({ "path": path }))
    };
    let jpeg = scratch_file("t10-jpeg.png", &picture_bytes(false, 2_000));
    add(&mut bench, &jpeg).expect("JPEG bytes under a .png name");
    let pictures = &bench.session.report_draft().pictures;
    assert_eq!(pictures.len(), 1);
    assert_eq!(pictures[0].kind, PictureKind::Jpeg);
    let name = jpeg.0.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(pictures[0].name, name);

    let folder = std::env::temp_dir();
    let folder = folder.to_string_lossy();
    let refused = |result: Result<(), crate::Error>, file: &Scratch, reason: &str| {
        let error = result.expect_err("refused");
        assert_eq!(
            (error.code, error.get("reason")),
            ("report.picture", Some(reason))
        );
        let name = file.0.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(error.get("name"), Some(name.as_str()));
        for (_, value) in &error.args {
            assert!(!value.contains(folder.trim_end_matches('/')), "{value}");
        }
    };
    let text = scratch_file("t10-text.png", b"not a picture at all\n");
    refused(add(&mut bench, &text), &text, "kind");
    let big = scratch_file("t10-big.png", &picture_bytes(true, limits::PICTURE + 1));
    refused(add(&mut bench, &big), &big, "size");
    let png = scratch_file("t10-more.png", &picture_bytes(true, 1_000));
    for _ in 1..limits::PICTURES {
        add(&mut bench, &png).expect("a picture up to the fifth");
    }
    refused(add(&mut bench, &png), &png, "count");
    assert_eq!(
        bench.session.report_draft().pictures.len(),
        limits::PICTURES
    );
}

impl Bench {
    /// `report.paste`: the number of its request, or its refusal.
    fn ask_paste(&mut self) -> Result<u64, crate::Error> {
        let mut cx = crate::RunContext::new(&mut self.session, Some(self.window), &self.jobs);
        let settings = serde_json::json!({});
        (self.registrar.registry()).run_json(&mut cx, "report.paste", settings)?;
        match cx.take_requests().as_slice() {
            [crate::WindowRequest::PastePicture(sends)] => Ok(*sends),
            other => panic!("one request for the picture: {other:?}"),
        }
    }

    /// Pastes `bytes` as the picture on the clipboard.
    fn paste(&mut self, bytes: Vec<u8>) -> Result<(), crate::Error> {
        let sends = self.ask_paste()?;
        self.session.paste_report_picture(sends, Ok(bytes))
    }

    fn refusal(&self) -> Option<&str> {
        let refusal = self.session.report_draft().refusal.as_ref();
        refusal.and_then(|error| error.get("reason"))
    }
}

/// A pasted picture takes the least number no picture of the draft has, a file's name and a removed
/// picture's counted; one over the bytes of a picture and the sixth are refused, and the draft keeps
/// the refusal.
#[test]
fn a_pasted_picture_has_a_name_of_its_own() {
    use super::limits;
    let mut bench = Bench::new();
    let folder = Scratch::new("pasted");
    std::fs::create_dir(&folder.0).expect("a folder of its own");
    let file = Scratch(folder.0.join("pasted-1.png"));
    std::fs::write(&file.0, picture_bytes(true, 1_000)).expect("the picture's file");
    let path = serde_json::json!({ "path": file.0.to_str().unwrap() });
    bench.run("report.picture", path).expect("report.picture");
    let names = |bench: &Bench| -> Vec<String> {
        let pictures = &bench.session.report_draft().pictures;
        pictures.iter().map(|it| it.name.clone()).collect()
    };
    bench.paste(picture_bytes(true, 1_000)).expect("a PNG");
    bench.paste(picture_bytes(false, 1_000)).expect("a JPEG");
    assert_eq!(
        names(&bench),
        ["pasted-1.png", "pasted-2.png", "pasted-3.jpg"]
    );
    let drop = serde_json::json!({ "drop": 2 });
    bench.run("report.edit", drop).expect("report.edit");
    bench.paste(picture_bytes(true, 1_000)).expect("a PNG");
    assert_eq!(
        names(&bench),
        ["pasted-1.png", "pasted-3.jpg", "pasted-2.png"]
    );

    let big = bench.paste(picture_bytes(true, limits::PICTURE + 1));
    assert_eq!(big.expect_err("refused").get("reason"), Some("size"));
    assert_eq!(bench.refusal(), Some("size"));
    for _ in names(&bench).len()..limits::PICTURES {
        bench
            .paste(picture_bytes(true, 1_000))
            .expect("up to the fifth");
    }
    assert_eq!(bench.refusal(), None, "a picture added");
    let sixth = bench.ask_paste().expect_err("the sixth");
    assert_eq!(sixth.get("reason"), Some("count"));
    assert_eq!(bench.refusal(), Some("count"));
    std::fs::remove_file(&file.0).expect("the picture's file");
    std::fs::remove_dir(&folder.0).expect("its folder");
}

/// A picture asked before Send is not added to the report that goes, nor, come after Sent, to the
/// next one: the draft keeps the refusal through its clearing and the window's own new snapshot,
/// until the person's next change.
#[test]
fn a_picture_later_than_send_is_refused() {
    for while_it_goes in [true, false] {
        let gate = std::sync::Arc::<Gate>::default();
        let held = gate.clone();
        let stub =
            Stub::new(move |request| Reply::Held(held.clone(), Box::new(taken_reply(request))));
        let mut bench = Bench::new();
        (bench.session).set_reports(Some(stub.service()), None, "ifPDF View");
        assert!(bench.report_asks(), "the first report");
        let words = serde_json::json!({ "title": "Hairlines", "description": "Gone." });
        bench.run("report.edit", words).expect("report.edit");
        let asked = bench.ask_paste().expect("report.paste");
        let come = |bench: &mut Bench| {
            let picture = Ok(picture_bytes(true, 1_000));
            let late = bench.session.paste_report_picture(asked, picture);
            assert_eq!(late.expect_err("refused").get("reason"), Some("late"));
        };
        (bench.run("report.send", serde_json::json!({}))).expect("report.send");
        if while_it_goes {
            assert!(bench.session.report_draft().sending());
            come(&mut bench);
        }
        gate.open();
        bench.until(|session| !session.report_draft().sending());
        if !while_it_goes {
            come(&mut bench);
        }
        bench.shoot();
        let draft = bench.session.report_draft();
        assert!(matches!(draft.state, super::State::Sent { .. }) && draft.shot.is_some());
        assert!(draft.title.is_empty() && draft.pictures.is_empty());
        assert_eq!(bench.refusal(), Some("late"), "going: {while_it_goes}");
        let words = serde_json::json!({ "title": "The next" });
        bench.run("report.edit", words).expect("report.edit");
        assert_eq!(bench.refusal(), None);
    }
}

/// A request as the stub read it: its method, its path, its headers (names lowercase) and its
/// body.
#[derive(Clone, Debug, Default)]
struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        let mut found = self.headers.iter().filter(|(n, _)| n == name);
        found.next().map(|(_, value)| value.as_str())
    }

    fn is(&self, method: &str, path: &str) -> bool {
        self.method == method && self.path == path
    }
}

/// A gate a held answer waits at, under the binary's hang guard; it records when a wait at it
/// ends, so a test can tell that the answer is still held without a clock.
#[derive(Default)]
struct Gate(
    std::sync::Mutex<bool>,
    std::sync::Condvar,
    std::sync::atomic::AtomicBool,
);

impl Gate {
    fn open(&self) {
        *self.0.lock().unwrap() = true;
        self.1.notify_all();
    }

    fn wait(&self) {
        let start = std::time::Instant::now();
        let mut open = self.0.lock().unwrap();
        while !*open && start.elapsed() < crate::hang_tests::HANG {
            open = self
                .1
                .wait_timeout(open, Duration::from_millis(50))
                .unwrap()
                .0;
        }
        drop(open);
        self.2.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// No wait at the gate has ended: the answer held there has not gone out.
    fn holds(&self) -> bool {
        !self.2.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// What the stub does with a request.
enum Reply {
    /// The status, more header lines (each ending in CRLF) and the body.
    Answer(u16, &'static str, String),
    /// The connection closed, no answer, once this many bytes of the body are read.
    Cut(usize),
    /// The whole request read, the reply held until the gate opens.
    Held(std::sync::Arc<Gate>, Box<Reply>),
    /// The body read as the drain says, the connection closed, no answer.
    Drain(std::sync::Arc<Drain>),
}

/// A body the stub reads about 64 KB every 20 ms, then, once `fast`, as fast as it can, until
/// the connection ends or `Content-Length` bytes came.
#[derive(Default)]
struct Drain {
    /// The body's bytes read so far.
    read: std::sync::atomic::AtomicUsize,
    /// Set by the test right after `report.stop`.
    fast: std::sync::atomic::AtomicBool,
    /// Once the reading ended: the bytes read, `Content-Length` and when.
    end: std::sync::Mutex<Option<(usize, usize, std::time::Instant)>>,
}

impl Drain {
    fn serve(&self, reader: &mut impl std::io::Read, length: usize) {
        use std::sync::atomic::Ordering::SeqCst;
        let mut chunk = vec![0; 64 * 1024];
        let mut read = 0;
        while read < length {
            let fast = self.fast.load(SeqCst);
            let want = chunk.len().min(length - read);
            match reader.read(&mut chunk[..want]) {
                Ok(0) | Err(_) => break,
                Ok(n) => read += n,
            }
            self.read.store(read, SeqCst);
            if !fast {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        *self.end.lock().unwrap() = Some((read, length, std::time::Instant::now()));
    }
}

type Plan = dyn Fn(&Request) -> Reply + Send + Sync;

/// The report service's stub: a `TcpListener` on `127.0.0.1:0`, each connection
/// served on a thread of its own, one request each, `std` alone; it records what it reads.
struct Stub {
    origin: &'static str,
    seen: std::sync::Arc<std::sync::Mutex<Vec<Request>>>,
    connections: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl Stub {
    fn new(plan: impl Fn(&Request) -> Reply + Send + Sync + 'static) -> Stub {
        use std::sync::Arc;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("the stub listens");
        let port = listener.local_addr().expect("its address").port();
        let origin = Box::leak(format!("http://127.0.0.1:{port}").into_boxed_str());
        let stub = Stub {
            origin,
            seen: Arc::default(),
            connections: Arc::default(),
        };
        let plan: Arc<Plan> = Arc::new(plan);
        let (seen, connections) = (Arc::clone(&stub.seen), Arc::clone(&stub.connections));
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                connections.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let (plan, seen) = (Arc::clone(&plan), Arc::clone(&seen));
                std::thread::spawn(move || serve(stream, &*plan, &seen));
            }
        });
        stub
    }

    fn seen(&self) -> Vec<Request> {
        self.seen.lock().unwrap().clone()
    }

    fn connections(&self) -> usize {
        self.connections.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn service(&self) -> super::send::Service {
        super::send::Service {
            origin: self.origin,
            product: super::PRODUCT,
        }
    }
}

/// One request read and replied to as the plan says.
fn serve(stream: std::net::TcpStream, plan: &Plan, seen: &std::sync::Mutex<Vec<Request>>) {
    use std::io::{BufRead, Read};
    let Ok(clone) = stream.try_clone() else {
        return;
    };
    let mut reader = std::io::BufReader::new(clone);
    let mut stream = stream;
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let mut words = line.split_whitespace();
    let mut request = Request {
        method: words.next().unwrap_or_default().to_string(),
        path: words.next().unwrap_or_default().to_string(),
        ..Request::default()
    };
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).unwrap_or(0) == 0 {
            return;
        }
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            let name = name.trim().to_ascii_lowercase();
            request.headers.push((name, value.trim().to_string()));
        }
    }
    let length: usize = (request.header("content-length"))
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let mut reply = plan(&request);
    let read = match &reply {
        Reply::Cut(n) => (*n).min(length),
        Reply::Drain(drain) => return drain.serve(&mut reader, length),
        _ => length,
    };
    request.body = vec![0; read];
    if reader.read_exact(&mut request.body).is_err() {
        return;
    }
    seen.lock().unwrap().push(request);
    loop {
        match reply {
            Reply::Cut(_) | Reply::Drain(_) => {
                let _ = stream.shutdown(std::net::Shutdown::Both);
                return;
            }
            Reply::Held(gate, then) => {
                gate.wait();
                reply = *then;
            }
            Reply::Answer(status, more, body) => {
                let head = format!(
                    "HTTP/1.1 {status} Stub\r\nContent-Type: application/json\r\nContent-Length: \
                     {}\r\nConnection: close\r\n{more}\r\n",
                    body.len()
                );
                answer(&mut stream, &mut reader, [head, body].concat().as_bytes());
                return;
            }
        }
    }
}

/// The answer's bytes in one write, the end told, and the connection held until the client has ended
/// it too: a socket closed at once may take the answer's last bytes with it (RFC 9112, 9.6), and the
/// client then has `UnexpectedEof` where the test expects a status (Windows, 2026-12-30).
fn answer(
    stream: &mut std::net::TcpStream,
    reader: &mut std::io::BufReader<std::net::TcpStream>,
    bytes: &[u8],
) {
    use std::io::{Read, Write};
    // A client stopped by its test is gone, no fault; the kind is in the output of a test that fails.
    if let Err(error) = stream.write_all(bytes) {
        eprintln!("the stub's answer did not go out: {:?}", error.kind());
        return;
    }
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let _ = std::io::copy(&mut reader.by_ref(), &mut std::io::sink());
}

/// A part of a form: its name, file name, media type and bytes.
type FormPart = (String, Option<String>, Option<String>, Vec<u8>);

/// The parts of a `multipart/form-data` body.
fn form(request: &Request) -> Vec<FormPart> {
    let find = |bytes: &[u8], what: &[u8]| bytes.windows(what.len()).position(|w| w == what);
    let kind = request.header("content-type").unwrap_or_default();
    let boundary = kind.split("boundary=").nth(1).expect("a boundary");
    let delimiter = format!("\r\n--{boundary}");
    let mut rest = (request.body.strip_prefix(&delimiter.as_bytes()[2..])).expect("the first");
    let mut parts = Vec::new();
    while let Some(next) = rest.strip_prefix(b"\r\n") {
        let end = find(next, b"\r\n\r\n").expect("a part's head");
        let head = String::from_utf8_lossy(&next[..end]).into_owned();
        let body = &next[end + 4..];
        let end = find(body, delimiter.as_bytes()).expect("a part's end");
        let quoted = |key: &str| {
            let at = head.find(key)? + key.len();
            head[at..].split('"').next().map(str::to_string)
        };
        let media = (head.lines())
            .find_map(|line| line.strip_prefix("Content-Type: "))
            .map(str::to_string);
        parts.push((
            quoted("; name=\"").unwrap_or_default(),
            quoted("filename=\""),
            media,
            body[..end].to_vec(),
        ));
        rest = &body[end + delimiter.len()..];
    }
    assert!(
        rest.starts_with(b"--"),
        "the body ends with the last delimiter"
    );
    parts
}

/// A PDF of exactly `size` bytes: one page whose content is a long comment.
fn sized_pdf(size: usize) -> Vec<u8> {
    let mut filler = size;
    loop {
        let mut content = b"% ".to_vec();
        content.resize(filler, b'x');
        content.extend_from_slice(b"\n0 0 m\n");
        let pdf = ifpdf_view_document::testing::pages_pdf(
            200.0,
            200.0,
            &[("<< >>".to_string(), content)],
        );
        if pdf.len() == size {
            return pdf;
        }
        filler = (filler + size)
            .checked_sub(pdf.len())
            .expect("the filler shrinks");
    }
}

/// The report's answer of the stub's: number 1234, its link at `link`, the upload at `upload`.
fn answer_201(link: &str, upload: &str) -> Reply {
    let json = serde_json::json!({
        "number": 1234, "status": "received", "status_url": link,
        "pdf_upload": {
            "url": upload, "token": "t0ken", "part_size": 100_000, "parts": 3,
            "expires": "2999-01-01T00:00:00Z"
        }
    });
    Reply::Answer(201, "", json.to_string())
}

/// The stub's replies to the PDF's calls at `/v1/uploads/u`: every part, `GET` with part 1
/// held, `complete` and `DELETE` answered.
fn upload_reply(request: &Request) -> Reply {
    match (request.method.as_str(), request.path.as_str()) {
        ("PUT", _) => Reply::Answer(200, "", r#"{"part":1,"size":100000}"#.to_string()),
        ("GET", "/v1/uploads/u") => Reply::Answer(200, "", r#"{"parts":3,"received":[1]}"#.into()),
        ("POST", "/v1/uploads/u/complete") => {
            Reply::Answer(200, "", r#"{"pdf":"received","size":250000}"#.into())
        }
        ("DELETE", _) => Reply::Answer(204, "", String::new()),
        _ => Reply::Answer(404, "", r#"{"error":"not_found"}"#.into()),
    }
}

/// A bench whose window shows a synthetic PDF of 250,000 bytes, the Report draft of it with
/// words, the PDF attached when `attach`, the snapshot and two pictures, and `stub` as the
/// service. The PDF's file, the pictures' files and the snapshot.
fn sending_bench(stub: &Stub, attach: bool) -> (Bench, Vec<Scratch>, Vec<u8>) {
    let mut bench = Bench::new();
    let pdf = scratch_file("t11.pdf", &sized_pdf(250_000));
    let path = pdf.0.to_str().unwrap();
    (bench.run("file.open", serde_json::json!({ "path": path }))).expect("file.open");
    let window = bench.window;
    bench.until(|session| session.shown_document(window).is_some());
    bench
        .run("help.report", serde_json::json!({}))
        .expect("help.report");
    let shot = picture_bytes(true, 3_000);
    bench.session.set_report_snapshot(window, shot.clone());
    let words = serde_json::json!({
        "kind": "feature", "title": "Hairlines\nvanish", "description": "At 400 %.", "attach": attach
    });
    bench.run("report.edit", words).expect("report.edit");
    let png = scratch_file("t11-a.png", &picture_bytes(true, 5_000));
    let jpg = scratch_file("t11-b.jpg", &picture_bytes(false, 6_000));
    for picture in [&png, &jpg] {
        let path = picture.0.to_str().unwrap();
        (bench.run("report.picture", serde_json::json!({ "path": path }))).expect("report.picture");
    }
    let session = &mut bench.session;
    session.set_reports(Some(stub.service()), None, "ifPDF View");
    (bench, vec![pdf, png, jpg], shot)
}




#[test]
fn t11_the_report_and_its_pdf() {
    use super::{Pdf, State, send};
    let stub = Stub::new(|request| match request.path.as_str() {
        "/v1/reports" => {
            let origin = request.header("host").map(|host| format!("http://{host}"));
            let origin = origin.unwrap_or_default();
            answer_201(
                &format!("{origin}/r/1234/k"),
                &format!("{origin}/v1/uploads/u"),
            )
        }
        _ => upload_reply(request),
    });
    let (mut bench, files, shot) = sending_bench(&stub, true);
    bench
        .run("report.send", serde_json::json!({}))
        .expect("report.send");
    bench.until(|session| session.report_draft().pdf == Pdf::Received);
    let seen = stub.seen();
    let report = &seen[0];
    assert!(report.is("POST", "/v1/reports"), "the report goes first");
    let length = report.header("content-length").expect("Content-Length");
    assert_eq!(length, report.body.len().to_string());
    assert_eq!(report.header("transfer-encoding"), None, "never chunked");
    // The contract's own example of the form.
    let example = send::user_agent("ifPDF View", "0.3.0 (abc1234)", "macOS 15.2, arm64");
    assert_eq!(example, "ifPDF-View/0.3.0 (macOS 15.2; arm64)");
    // A header is ASCII; a Linux's name need not be.
    let named = send::user_agent("ifPDF View", "0.3.0", "Schrödinger’s Cat (Flatpak), x64");
    assert_eq!(named, "ifPDF-View/0.3.0 (Schr?dinger?s Cat (Flatpak); x64)");
    let facts = bench.session.report_draft().facts().clone();
    let agent = send::user_agent("ifPDF View", &facts.version, &facts.system);
    assert_eq!(report.header("user-agent"), Some(agent.as_str()));

    let parts = form(report);
    let heads: Vec<(&str, Option<&str>, Option<&str>)> = (parts.iter())
        .map(|(name, file, kind, _)| (name.as_str(), file.as_deref(), kind.as_deref()))
        .collect();
    let png = files[1].0.file_name().unwrap().to_str().unwrap();
    let jpg = files[2].0.file_name().unwrap().to_str().unwrap();
    let pdf_name = files[0].0.file_name().unwrap().to_str().unwrap();
    // What Send holds: what is added here is added to `report-note` too (the line beside Send).
    assert_eq!(
        heads,
        [
            ("product", None, None),
            ("type", None, None),
            ("title", None, None),
            ("description", None, None),
            ("version", None, None),
            ("system", None, None),
            ("log", Some("report.zip"), Some("application/zip")),
            ("snapshot", Some("snapshot.png"), Some("image/png")),
            ("picture", Some(png), Some("image/png")),
            ("picture", Some(jpg), Some("image/jpeg")),
            ("pdf_size", None, None),
            ("pdf_name", None, None),
        ]
    );
    let value = |n: usize| String::from_utf8_lossy(&parts[n].3).into_owned();
    let fields: Vec<String> = [0, 1, 2, 3, 4, 5, 10, 11].map(value).into();
    let expected = [
        "view",
        "feature",
        "Hairlines vanish",
        "At 400 %.",
        &facts.version,
        &facts.system,
        "250000",
        pdf_name,
    ];
    assert_eq!(fields, expected);
    let log = Scratch::new("t11-log.zip");
    std::fs::write(&log.0, &parts[6].3).expect("the log");
    let names = system_list(&log.0);
    let entries = [
        "report.json",
        "about.txt",
        "file-log.jsonl",
        "session-log.jsonl",
    ];
    assert_eq!(names, entries, "the log form's entries alone");
    let json: serde_json::Value =
        serde_json::from_slice(&system_unzip(&log.0, "report.json")).expect("JSON");
    let mut keys: Vec<&String> = json.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["format", "product", "system", "version"]);
    assert!(parts[7].3 == shot, "the snapshot as the draft holds it");
    for (n, file) in [(8, &files[1]), (9, &files[2])] {
        assert!(parts[n].3 == std::fs::read(&file.0).unwrap(), "picture {n}");
    }
    let pdf = std::fs::read(&files[0].0).unwrap();
    assert!(
        !(report.body.windows(pdf.len()).any(|w| w == pdf.as_slice())),
        "the PDF goes by its own upload alone"
    );

    // (b) The PDF.
    let calls: Vec<(&str, &str)> = (seen[1..].iter())
        .map(|r| (r.method.as_str(), r.path.as_str()))
        .collect();
    assert_eq!(
        calls,
        [
            ("PUT", "/v1/uploads/u/parts/1"),
            ("PUT", "/v1/uploads/u/parts/2"),
            ("PUT", "/v1/uploads/u/parts/3"),
            ("POST", "/v1/uploads/u/complete"),
        ]
    );
    let mut joined = Vec::new();
    for put in &seen[1..4] {
        assert_eq!(put.header("authorization"), Some("Bearer t0ken"));
        let length = put.header("content-length").expect("Content-Length");
        assert_eq!(length, put.body.len().to_string());
        joined.extend_from_slice(&put.body);
    }
    assert!(joined == pdf, "the parts joined are the file");
    // The key opens the report: it goes with the report alone, not to the upload.
    assert!(report.header("idempotency-key").is_some());
    let calls_keys = seen[1..].iter().map(|r| r.header("idempotency-key"));
    assert!(calls_keys.into_iter().all(|key| key.is_none()));
    assert_eq!(seen[4].header("authorization"), Some("Bearer t0ken"));
    let draft = bench.session.report_draft();
    let link = format!("{}/r/1234/k", stub.origin);
    let sent = State::Sent {
        number: 1234,
        link,
        opens: true,
    };
    assert_eq!(draft.state, sent, "the number and the link stay");
    assert!(draft.title.is_empty() && draft.pictures.is_empty() && !draft.attach);
    let complete = serde_json::json!(
        { "event": "report.pdf.end", "number": 1234, "outcome": "complete" }
    );
    assert_eq!(ends(&bench.session), [sent_line(1234), complete]);
}

/// A program with a service of its own names itself in `report.json` as in the request's field; one
/// without a service stays View.
#[test]
fn a_report_names_the_product_of_its_service() {
    let mut session = Bench::new().session;
    let product = |session: &crate::Session| {
        let json = super::report_json(session.report_draft().facts(), None);
        let json: serde_json::Value = serde_json::from_slice(&json).expect("JSON");
        json["product"].as_str().expect("a product").to_string()
    };
    assert_eq!(product(&session), "view");
    let service = super::send::Service {
        origin: "https://reports.acme.test",
        product: "acme",
    };
    session.set_reports(Some(service), None, "Acme");
    session.set_report_facts("1.0".into(), "macOS".into());
    assert_eq!(product(&session), "acme");
    session.set_reports(None, None, "Acme");
    assert_eq!(product(&session), "view");
}



#[test]
fn t11_the_pdf_resumes() {
    use super::Pdf;
    let cut = std::sync::atomic::AtomicBool::new(false);
    let stub = Stub::new(move |request| match request.path.as_str() {
        "/v1/reports" => {
            let origin = format!("http://{}", request.header("host").unwrap_or_default());
            answer_201(
                &format!("{origin}/r/1234/k"),
                &format!("{origin}/v1/uploads/u"),
            )
        }
        "/v1/uploads/u/parts/2" if !cut.swap(true, std::sync::atomic::Ordering::SeqCst) => {
            Reply::Cut(40_000)
        }
        _ => upload_reply(request),
    });
    let (mut bench, files, _) = sending_bench(&stub, true);
    bench
        .run("report.send", serde_json::json!({}))
        .expect("report.send");
    let interrupted = |session: &crate::Session| {
        matches!(
            session.report_draft().pdf,
            Pdf::Interrupted {
                received: 1,
                parts: 3,
                ..
            }
        )
    };
    bench.until(interrupted);
    assert!(bench.session.report_draft().busy(), "the draft waits");
    // the report is there, its PDF is not; nothing runs.
    let lost = crate::extension::Text::Key(crate::TextKey::message("update-lost-pdf"));
    assert_eq!(bench.session.not_kept(), [lost]);
    assert_eq!(bench.session.running_work(), None);
    let Pdf::Interrupted { error, .. } = &bench.session.report_draft().pdf else {
        unreachable!("waited for it");
    };
    let not_reached = serde_json::json!({
        "event": "report.pdf.end", "number": 1234, "outcome": "network",
        "reason": error.get("reason"), "given_up": false
    });
    bench
        .run("report.send", serde_json::json!({}))
        .expect("resume");
    bench.until(|session| session.report_draft().pdf == Pdf::Received);
    let calls: Vec<(String, String)> = (stub.seen().into_iter())
        .map(|r| (r.method, r.path))
        .collect();
    let calls: Vec<(&str, &str)> = calls
        .iter()
        .map(|(m, p)| (m.as_str(), p.as_str()))
        .collect();
    assert_eq!(
        calls,
        [
            ("POST", "/v1/reports"),
            ("PUT", "/v1/uploads/u/parts/1"),
            ("PUT", "/v1/uploads/u/parts/2"),
            ("GET", "/v1/uploads/u"),
            ("PUT", "/v1/uploads/u/parts/2"),
            ("PUT", "/v1/uploads/u/parts/3"),
            ("POST", "/v1/uploads/u/complete"),
        ]
    );
    let seen = stub.seen();
    let pdf = std::fs::read(&files[0].0).unwrap();
    let joined: Vec<u8> = [&seen[1], &seen[4], &seen[5]]
        .iter()
        .flat_map(|put| put.body.clone())
        .collect();
    assert!(joined == pdf, "the parts joined are the file");
    let complete = serde_json::json!(
        { "event": "report.pdf.end", "number": 1234, "outcome": "complete" }
    );
    assert_eq!(
        ends(&bench.session),
        [sent_line(1234), not_reached, complete],
        "a part that goes again is no end"
    );
}

/// The PDF unread at a part, the file gone after part 1 or cut short within part 2, is the
/// file's error, not the service's: `Interrupted` with `report.pdf`; the file back, Resume ends in
/// `Received`. The reader of a part alone tells the early end: the client's own error at it is
/// one of the network.
#[test]
fn a_pdf_that_cannot_be_read() {
    use super::{Pdf, send};
    use std::io::{ErrorKind, Read};
    use std::sync::{Arc, Mutex, OnceLock};
    let failed = Arc::new(OnceLock::new());
    let mut part = send::PartBody {
        inner: &b"four"[..],
        left: 5,
        failed: Arc::clone(&failed),
    };
    let mut read = Vec::new();
    let error = part.read_to_end(&mut read).expect_err("the file is short");
    assert_eq!(error.kind(), ErrorKind::UnexpectedEof);
    assert_eq!(read, b"four");
    assert_eq!(failed.get(), Some(&ErrorKind::UnexpectedEof));

    for gone in [true, false] {
        let file: Arc<Mutex<Option<std::path::PathBuf>>> = Arc::default();
        let taken = Arc::clone(&file);
        let stub = Stub::new(move |request| match request.path.as_str() {
            "/v1/reports" => {
                let origin = format!("http://{}", request.header("host").unwrap_or_default());
                answer_201(
                    &format!("{origin}/r/1234/k"),
                    &format!("{origin}/v1/uploads/u"),
                )
            }
            "/v1/uploads/u/parts/1" => {
                if let Some(path) = taken.lock().unwrap().take() {
                    if gone {
                        std::fs::rename(&path, path.with_extension("away")).expect("renamed");
                    } else {
                        let file = std::fs::OpenOptions::new().write(true).open(&path);
                        file.and_then(|file| file.set_len(150_000)).expect("cut");
                    }
                }
                upload_reply(request)
            }
            _ => upload_reply(request),
        });
        let (mut bench, files, _) = sending_bench(&stub, true);
        let path = files[0].0.clone();
        let pdf = std::fs::read(&path).unwrap();
        *file.lock().unwrap() = Some(path.clone());
        bench
            .run("report.send", serde_json::json!({}))
            .expect("report.send");
        bench.until(|session| matches!(session.report_draft().pdf, Pdf::Interrupted { .. }));
        let Pdf::Interrupted {
            received, error, ..
        } = bench.session.report_draft().pdf.clone()
        else {
            unreachable!("waited for it");
        };
        assert_eq!((received, error.code), (1, "report.pdf"));
        let reason = if gone { "NotFound" } else { "UnexpectedEof" };
        assert_eq!(error.get("reason"), Some(reason));
        let line = serde_json::json!({
            "event": "report.pdf.end", "number": 1234, "outcome": "failed",
            "code": "report.pdf", "given_up": false
        });
        assert_eq!(ends(&bench.session), [sent_line(1234), line]);
        let _ = std::fs::remove_file(path.with_extension("away"));
        std::fs::write(&path, &pdf).expect("the file back");
        bench
            .run("report.send", serde_json::json!({}))
            .expect("resume");
        bench.until(|session| session.report_draft().pdf == Pdf::Received);
    }
}





#[test]
fn t11_refusals_keep_the_draft() {
    use super::{State, send};
    let count = std::sync::atomic::AtomicUsize::new(0);
    let stub = Stub::new(
        move |_| match count.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
            0 => {
                let json = r#"{"error":"too_large","field":"snapshot","message":"Over 10 MB."}"#;
                Reply::Answer(413, "", json.to_string())
            }
            1 => {
                let json = r#"{"error":"rate_limited","field":null,"message":"Later."}"#;
                Reply::Answer(429, "Retry-After: 120\r\n", json.to_string())
            }
            2 => Reply::Answer(201, "", "<html>no JSON</html>".to_string()),
            3 => Reply::Answer(500, "", "<html>no JSON</html>".to_string()),
            4 => Reply::Cut(usize::MAX),
            _ => Reply::Cut(1),
        },
    );
    let (mut bench, _files, _) = sending_bench(&stub, false);
    let mut errors = Vec::new();
    for n in 0..6 {
        if n == 5 {
            // The client takes a small body in one read: it would be whole before the cut.
            let window = bench.window;
            let snapshot = picture_bytes(true, BIG);
            bench.session.set_report_snapshot(window, snapshot);
        }
        bench
            .run("report.send", serde_json::json!({}))
            .expect("report.send");
        bench.until(|session| matches!(session.report_draft().state, State::Failed(_)));
        let draft = bench.session.report_draft();
        assert_eq!(draft.title, "Hairlines\nvanish", "the draft stays");
        assert_eq!(draft.pictures.len(), 2, "the pictures stay");
        if let State::Failed(error) = &draft.state {
            errors.push(error.clone());
        }
    }
    let arg = |n: usize, name: &str| errors[n].get(name).unwrap_or_default().to_string();
    assert_eq!(errors[0].code, "report.refused");
    let first = ["status", "error", "message"].map(|name| arg(0, name));
    assert_eq!(first, ["413", "too_large", "Over 10 MB."]);
    assert_eq!(
        ["status", "retry", "number"].map(|name| arg(1, name)),
        ["429", "minutes", "2"]
    );
    assert_eq!(errors[1].code, "report.refused");
    let codes = [2, 3, 4].map(|n: usize| errors[n].code);
    assert_eq!(codes, ["report.unanswered"; 3]);
    assert_eq!([arg(2, "reason"), arg(3, "reason")], ["201", "500"]);
    assert_eq!(errors[5].code, "report.network");

    // A failure that is neither: the body over the contract's limit, before anything connects.
    let window = bench.window;
    let over = usize::try_from(send::limits::BODY).expect("a size") + 1;
    let snapshot = picture_bytes(true, over);
    bench.session.set_report_snapshot(window, snapshot);
    bench
        .run("report.send", serde_json::json!({}))
        .expect("report.send");
    bench.until(|session| matches!(session.report_draft().state, State::Failed(_)));
    let refused = |status: u64, word: &str| {
        serde_json::json!({
            "event": "report.end", "outcome": "refused", "status": status, "error": word
        })
    };
    let unanswered = |n: usize| {
        serde_json::json!({
            "event": "report.end", "outcome": "unanswered", "reason": errors[n].get("reason")
        })
    };
    let expected = [
        refused(413, "too_large"),
        refused(429, "rate_limited"),
        unanswered(2),
        unanswered(3),
        unanswered(4),
        serde_json::json!(
            { "event": "report.end", "outcome": "network", "reason": errors[5].get("reason") }
        ),
        serde_json::json!(
            { "event": "report.end", "outcome": "failed", "code": "report.large" }
        ),
    ];
    assert_eq!(ends(&bench.session), expected);
}


#[test]
fn t11_foreign_addresses() {
    use super::{Pdf, State};
    let stub = Stub::new(|request| {
        let port = request
            .header("host")
            .unwrap_or_default()
            .rsplit(':')
            .next();
        let port = port.unwrap_or_default().to_string();
        match request.path.as_str() {
            "/v1/reports" => answer_201(
                "https://elsewhere.example/r/1234/k",
                &format!("http://localhost:{port}/v1/uploads/u"),
            ),
            _ => upload_reply(request),
        }
    });
    let (mut bench, _files, _) = sending_bench(&stub, true);
    let program = Program::new(&mut bench);
    bench
        .run("report.send", serde_json::json!({}))
        .expect("report.send");
    bench.until(|session| matches!(session.report_draft().pdf, Pdf::Failed(_)));
    assert!(program.end(&mut bench).is_empty(), "the program: nothing");
    let draft = bench.session.report_draft();
    assert!(matches!(draft.state, State::Sent { opens: false, .. }));
    assert!(matches!(&draft.pdf, Pdf::Failed(error) if error.code == "report.upload"));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(stub.seen().len(), 1, "no PUT to another origin");
}

/// The error of a PDF that was not taken, after the report was: its `code`, and in both
/// languages a text of its own that says the report was received and holds that language's
/// `words`, English first.
fn assert_report_taken(error: &crate::Error, code: &str, words: [&str; 2]) {
    assert_eq!(error.code, code);
    let mut texts = crate::Texts::new();
    let languages = [
        (
            "en",
            crate::ENGLISH_TEXTS,
            "the report was received",
            "refused the report",
        ),
        (
            "ru",
            crate::RUSSIAN_TEXTS,
            "отчёт получен",
            "не принял отчёт",
        ),
    ];
    for ((tag, table, received, refused), words) in languages.into_iter().zip(words) {
        let language = crate::Language::new(tag);
        texts.add("view", &language, table).expect("View's texts");
        let text = texts.error(&language, error);
        assert!(text.starts_with(received), "{tag}: {text}");
        assert!(!text.contains(refused), "{tag}: {text}");
        assert!(text.contains(words), "{tag}: {text}");
    }
}

/// A `201` without `pdf_upload` to a report with a PDF: the report is `Sent` with its number
/// and link, the PDF's error `report.room`, nothing uploaded.
#[test]
fn no_room_for_the_pdf() {
    use super::{Pdf, State};
    let stub = Stub::new(|request| {
        let origin = format!("http://{}", request.header("host").unwrap_or_default());
        let json = serde_json::json!({
            "number": 1234, "status": "received", "status_url": format!("{origin}/r/1234/k")
        });
        Reply::Answer(201, "", json.to_string())
    });
    let (mut bench, _files, _) = sending_bench(&stub, true);
    bench
        .run("report.send", serde_json::json!({}))
        .expect("report.send");
    bench.until(|session| matches!(session.report_draft().pdf, Pdf::Failed(_)));
    let draft = bench.session.report_draft();
    let sent = State::Sent {
        number: 1234,
        link: format!("{}/r/1234/k", stub.origin),
        opens: true,
    };
    assert_eq!(draft.state, sent);
    let Pdf::Failed(error) = &draft.pdf else {
        unreachable!("waited for it");
    };
    let words = ["no room for the PDF", "нет места для PDF"];
    assert_report_taken(error, "report.room", words);
    let given_up = serde_json::json!({
        "event": "report.pdf.end", "number": 1234, "outcome": "failed",
        "code": "report.room", "given_up": true
    });
    assert_eq!(ends(&bench.session), [sent_line(1234), given_up]);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(stub.seen().len(), 1, "nothing is uploaded");
}

/// A `201` whose upload has parts that do not make up the PDF: the report is `Sent`, the PDF's
/// error is `report.upload`, which says that the report was received, and no part is sent.
#[test]
fn an_upload_that_does_not_fit_the_pdf() {
    use super::{Pdf, State};
    let stub = Stub::new(|request| {
        let origin = format!("http://{}", request.header("host").unwrap_or_default());
        let json = serde_json::json!({
            "number": 1234, "status": "received", "status_url": format!("{origin}/r/1234/k"),
            "pdf_upload": {
                "url": format!("{origin}/v1/uploads/u"), "token": "t0ken",
                "part_size": 100_000, "parts": 4, "expires": "2999-01-01T00:00:00Z"
            }
        });
        Reply::Answer(201, "", json.to_string())
    });
    let (mut bench, _files, _) = sending_bench(&stub, true);
    bench
        .run("report.send", serde_json::json!({}))
        .expect("report.send");
    bench.until(|session| matches!(session.report_draft().pdf, Pdf::Failed(_)));
    let draft = bench.session.report_draft();
    assert!(matches!(draft.state, State::Sent { number: 1234, .. }));
    let Pdf::Failed(error) = &draft.pdf else {
        unreachable!("waited for it");
    };
    assert_report_taken(error, "report.upload", ["unfit_upload", "unfit_upload"]);
    assert_eq!(stub.seen().len(), 1, "no PUT");
}

/// A refusal of the PDF's upload at each of its calls (a part, `complete`, the `GET` that
/// resumes): the upload ends, the report stays `Sent`, the error is `report.upload` with the
/// service's words.
#[test]
fn an_upload_refused_after_the_report() {
    use super::{Pdf, State};
    const WORDS: &str = "The service has no room for the PDF now; the report itself is received.";
    // The refused call, its answer, and the calls the service sees in all.
    let cases = [
        (("PUT", "/v1/uploads/u/parts/2"), 409, "upload_closed", 3),
        (("POST", "/v1/uploads/u/complete"), 422, "not_a_pdf", 5),
        (("GET", "/v1/uploads/u"), 409, "upload_closed", 4),
    ];
    for (refused, status, code, calls) in cases {
        // The `GET` is made only to resume: part 2 is cut before it.
        let resumes = refused.0 == "GET";
        let cut = std::sync::atomic::AtomicBool::new(false);
        let stub =
            Stub::new(
                move |request| match (request.method.as_str(), request.path.as_str()) {
                    ("POST", "/v1/reports") => {
                        let origin =
                            format!("http://{}", request.header("host").unwrap_or_default());
                        answer_201(
                            &format!("{origin}/r/1234/k"),
                            &format!("{origin}/v1/uploads/u"),
                        )
                    }
                    ("PUT", "/v1/uploads/u/parts/2")
                        if resumes && !cut.swap(true, std::sync::atomic::Ordering::SeqCst) =>
                    {
                        Reply::Cut(40_000)
                    }
                    call if call == refused => {
                        let json = serde_json::json!({ "error": code, "message": WORDS });
                        Reply::Answer(status, "", json.to_string())
                    }
                    _ => upload_reply(request),
                },
            );
        let (mut bench, _files, _) = sending_bench(&stub, true);
        bench
            .run("report.send", serde_json::json!({}))
            .expect("report.send");
        // Either end of the upload, so that a wrong one fails at once.
        let stopped = |session: &crate::Session| {
            matches!(
                session.report_draft().pdf,
                Pdf::Failed(_) | Pdf::Interrupted { .. }
            )
        };
        bench.until(stopped);
        if resumes {
            bench
                .run("report.send", serde_json::json!({}))
                .expect("resume");
            bench.until(stopped);
        }
        let draft = bench.session.report_draft();
        assert!(matches!(draft.state, State::Sent { number: 1234, .. }));
        let Pdf::Failed(error) = &draft.pdf else {
            unreachable!("{refused:?}: the upload goes on: {:?}", draft.pdf);
        };
        assert!(!draft.busy(), "the upload ended");
        assert_report_taken(error, "report.upload", [WORDS, WORDS]);
        let given_up = serde_json::json!({
            "event": "report.pdf.end", "number": 1234, "outcome": "refused",
            "status": status, "error": code, "given_up": true
        });
        assert_eq!(ends(&bench.session).last(), Some(&given_up), "{refused:?}");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(stub.seen().len(), calls, "{refused:?}: nothing after");
    }
}


#[test]
fn t11_fields_before_any_connection() {
    let stub = Stub::new(upload_reply);
    let (mut bench, _files, _) = sending_bench(&stub, false);
    let title = "t".repeat(201);
    let cases = [
        (serde_json::json!({ "title": title }), "title"),
        (
            serde_json::json!({ "title": "A title", "description": "" }),
            "description",
        ),
    ];
    for (words, field) in cases {
        bench.run("report.edit", words).expect("report.edit");
        let error = (bench.run("report.send", serde_json::json!({}))).expect_err("refused");
        assert_eq!(
            (error.code, error.get("field")),
            ("report.field", Some(field))
        );
    }
    assert_eq!(stub.connections(), 0, "nothing connects");
}

/// A sending stopped once the stub holds the whole report: `Stopping` while the answer is still
/// held, and a second Send or Stop does nothing.
fn stop_a_whole_report(bench: &mut Bench, stub: &Stub, gate: &Gate) {
    use super::State;
    let start = crate::hang_tests::start();
    while stub.seen().is_empty() {
        start.check("the stub reads it");
        std::thread::sleep(Duration::from_millis(5));
    }
    for id in ["report.stop", "report.send", "report.stop"] {
        bench.run(id, serde_json::json!({})).expect(id);
        assert_eq!(bench.session.report_draft().state, State::Stopping, "{id}");
    }
    assert!(
        gate.holds(),
        "Stop waits for nothing: the answer still held"
    );
    assert_eq!(stub.connections(), 1, "one report");
}

/// Stop that comes once the whole report is out: its number is the draft's `late`, the words
/// kept, and nothing is sent again until the draft changes. A save beside it is not the report's
/// state, and a draft changed after its save is not saved.
fn a_late_number_and_a_save() {
    use super::{Late, State};
    let gate = std::sync::Arc::new(Gate::default());
    let held = std::sync::Arc::clone(&gate);
    let stub = Stub::new(move |request| {
        let origin = format!("http://{}", request.header("host").unwrap_or_default());
        let json = serde_json::json!({ "number": 1234, "status_url": format!("{origin}/r/1/k") });
        let answer = Reply::Answer(201, "", json.to_string());
        Reply::Held(std::sync::Arc::clone(&held), Box::new(answer))
    });
    let (mut bench, files, _) = sending_bench(&stub, false);
    let zip = Scratch::new("stopped.zip");
    let name = zip.0.file_name().unwrap().to_string_lossy().into_owned();
    let save = |bench: &mut Bench| {
        let path = zip.0.to_str().unwrap();
        (bench.run("report.save", serde_json::json!({ "path": path }))).expect("report.save");
    };
    let send = |bench: &mut Bench| {
        (bench.run("report.send", serde_json::json!({}))).expect("report.send");
    };
    let lost = |bench: &Bench| {
        let report = crate::extension::Text::Key(crate::TextKey::message("update-lost-report"));
        bench.session.not_kept().contains(&report)
    };
    save(&mut bench);
    send(&mut bench);
    bench.until(|session| session.report_draft().saved.is_some());
    let draft = bench.session.report_draft();
    assert_eq!(draft.state, State::Sending, "the save's end is its own");
    assert_eq!(draft.saved, Some(Ok(name.clone())));

    stop_a_whole_report(&mut bench, &stub, &gate);
    gate.open();
    bench.until(|session| session.report_draft().state != State::Stopping);
    let late = Some(Late {
        number: 1234,
        link: format!("{}/r/1/k", stub.origin),
        opens: true,
    });
    let line = serde_json::json!({
        "event": "report.end", "outcome": "sent", "number": 1234, "stopped": true
    });
    assert_eq!(ends(&bench.session), [line]);
    let draft = bench.session.report_draft();
    assert_eq!((&draft.state, &draft.late), (&State::Idle, &late));
    assert_eq!(draft.title, "Hairlines\nvanish", "the words stay");
    assert_eq!(draft.pictures.len(), 2, "the pictures stay");

    save(&mut bench);
    bench.until(|session| !session.saving());
    assert!(!lost(&bench), "saved as it is");
    send(&mut bench);
    let draft = bench.session.report_draft();
    assert_eq!((&draft.state, &draft.late), (&State::Idle, &late));
    assert_eq!(stub.connections(), 1, "the same report goes once");

    // A picture between the save's command and its end is in no file.
    save(&mut bench);
    let picture = files[1].0.to_str().unwrap();
    (bench.run("report.picture", serde_json::json!({ "path": picture }))).expect("report.picture");
    bench.until(|session| !session.saving());
    let draft = bench.session.report_draft();
    assert_eq!(draft.saved, Some(Ok(name)));
    assert_eq!(draft.late, late, "the number stays");
    assert!(lost(&bench), "the picture is not saved");
    send(&mut bench);
    let draft = bench.session.report_draft();
    assert_eq!((&draft.state, &draft.late), (&State::Sending, &None));
    bench.until(|session| matches!(session.report_draft().state, State::Sent { .. }));
    assert_eq!(stub.connections(), 2, "a changed report goes");
}

/// the other answers after such a Stop. With a PDF, a number: the upload canceled by its
/// `DELETE`, no part sent. The contract's refusal: stopped as asked. A 500 with a page of a
/// proxy's: nobody knows whether the service has the report.
fn the_answers_after_a_stop() {
    use super::{Pdf, State};
    let refusal = r#"{"error":"too_large","field":"snapshot","message":"Over 10 MB."}"#;
    let stopped = serde_json::json!({ "event": "report.end", "outcome": "stopped" });
    let unanswered = serde_json::json!({
        "event": "report.end", "outcome": "unanswered", "reason": "500"
    });
    let error = super::send::unanswered(500, true);
    let cases = [
        (201, "", crate::Error::new("job.stopped"), stopped.clone()),
        (413, refusal, crate::Error::new("job.stopped"), stopped),
        (500, "<html>no JSON</html>", error, unanswered),
    ];
    for (status, body, error, line) in cases {
        let gate = std::sync::Arc::new(Gate::default());
        let held = std::sync::Arc::clone(&gate);
        let stub = Stub::new(move |request| {
            if request.path != "/v1/reports" {
                return upload_reply(request);
            }
            let origin = format!("http://{}", request.header("host").unwrap_or_default());
            let answer = match status {
                201 => answer_201(
                    &format!("{origin}/r/1/k"),
                    &format!("{origin}/v1/uploads/u"),
                ),
                _ => Reply::Answer(status, "", body.to_string()),
            };
            Reply::Held(std::sync::Arc::clone(&held), Box::new(answer))
        });
        let (mut bench, _files, _) = sending_bench(&stub, true);
        let program = Program::new(&mut bench);
        (bench.run("report.send", serde_json::json!({}))).expect("report.send");
        stop_a_whole_report(&mut bench, &stub, &gate);
        gate.open();
        bench.until(|session| session.report_draft().state != State::Stopping);
        let told: &[u64] = if status == 201 { &[1234] } else { &[] };
        assert_eq!(program.end(&mut bench), told, "{status}: the program");
        // saved nowhere, it is lost with the program unless the service has it.
        let lost = !bench.session.not_kept().is_empty();
        assert_eq!(lost, status != 201, "{status}: lost");
        let draft = bench.session.report_draft();
        if status != 201 {
            assert_eq!(draft.state, State::Failed(error), "{status}");
            assert_eq!((&draft.late, &draft.pdf), (&None, &Pdf::None), "{status}");
            assert_eq!(ends(&bench.session), [line], "{status}");
            continue;
        }
        assert_eq!(draft.late.as_ref().map(|late| late.number), Some(1234));
        assert_eq!(draft.pdf, Pdf::Canceled);
        let start = crate::hang_tests::start();
        while stub.seen().len() < 2 {
            start.check("DELETE comes");
            std::thread::sleep(Duration::from_millis(5));
        }
        let seen = stub.seen();
        assert!(seen[1].is("DELETE", "/v1/uploads/u"), "no part goes");
        assert_eq!(seen[1].header("authorization"), Some("Bearer t0ken"));
        let sent = serde_json::json!({
            "event": "report.end", "outcome": "sent", "number": 1234, "stopped": true
        });
        let canceled = serde_json::json!(
            { "event": "report.pdf.end", "number": 1234, "outcome": "canceled" }
        );
        assert_eq!(ends(&bench.session), [sent, canceled]);
    }
}

/// no service, `report.service` and no connection; Stop of a sending whose whole report the
/// stub holds, by its answers; Stop while the stub holds part 2, `Canceled` while part 2 is still held, and `DELETE` with the
/// token. Stop waits for nothing: it returns before the gate opens.
#[test]
fn t12_no_service_and_stop() {
    use super::Pdf;
    let stub = Stub::new(upload_reply);
    let (mut bench, _files, _) = sending_bench(&stub, false);
    bench.session.set_reports(None, None, "ifPDF View");
    let error = (bench.run("report.send", serde_json::json!({}))).expect_err("no service");
    assert_eq!(error.code, "report.service");
    assert_eq!(stub.connections(), 0, "nothing connects");

    a_late_number_and_a_save();
    the_answers_after_a_stop();

    let gate = std::sync::Arc::new(Gate::default());
    let held = std::sync::Arc::clone(&gate);
    let stub = Stub::new(move |request| match request.path.as_str() {
        "/v1/reports" => {
            let origin = format!("http://{}", request.header("host").unwrap_or_default());
            answer_201(
                &format!("{origin}/r/1/k"),
                &format!("{origin}/v1/uploads/u"),
            )
        }
        "/v1/uploads/u/parts/2" => Reply::Held(
            std::sync::Arc::clone(&held),
            Box::new(upload_reply(request)),
        ),
        _ => upload_reply(request),
    });
    let (mut bench, _files, _) = sending_bench(&stub, true);
    bench
        .run("report.send", serde_json::json!({}))
        .expect("report.send");
    let holds = |stub: &Stub| stub.seen().iter().any(|r| r.path.ends_with("/parts/2"));
    let start = crate::hang_tests::start();
    while !holds(&stub) {
        start.check("part 2 comes");
        bench.session.poll(&bench.jobs);
        std::thread::sleep(Duration::from_millis(5));
    }
    bench
        .run("report.stop", serde_json::json!({}))
        .expect("report.stop");
    assert!(gate.holds(), "Stop waits for nothing: part 2 still held");
    assert_eq!(bench.session.report_draft().pdf, Pdf::Canceled);
    let deleted = |stub: &Stub| {
        let seen = stub.seen();
        let delete = seen.iter().find(|r| r.is("DELETE", "/v1/uploads/u"));
        delete.and_then(|r| r.header("authorization").map(str::to_string))
    };
    let start = crate::hang_tests::start();
    while deleted(&stub).is_none() {
        start.check("DELETE comes");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(deleted(&stub).as_deref(), Some("Bearer t0ken"));
    let canceled = serde_json::json!(
        { "event": "report.pdf.end", "number": 1234, "outcome": "canceled" }
    );
    assert_eq!(ends(&bench.session), [sent_line(1234), canceled]);
    gate.open();
}

/// The Timing Log's lines of a sending hold none of the person's words or names, none of the
/// private link, the token or the service's words, and of the contract's `error` word only
/// lower-case letters, digits and `_`, at most 40 characters.
#[test]
fn the_log_holds_no_private_words() {
    use super::{Pdf, State};
    // A word of the contract's form, and whether it is kept.
    let cases = [
        ("Zanzibar Word".to_string(), false),
        ("a".repeat(41), false),
        ("b_9".repeat(13) + "z", true),
    ];
    for (word, keeps) in cases {
        let given = word.clone();
        let stub = Stub::new(move |request| match request.method.as_str() {
            "POST" if request.path == "/v1/reports" => {
                let origin = format!("http://{}", request.header("host").unwrap_or_default());
                answer_201(
                    &format!("{origin}/r/1234/k3y-zanzibar"),
                    &format!("{origin}/v1/uploads/u"),
                )
            }
            "PUT" => {
                let json = serde_json::json!({
                    "error": given, "field": "zanzibar-field",
                    "message": "Zanzibar message to jane@zanzibar.example"
                });
                Reply::Answer(409, "", json.to_string())
            }
            _ => upload_reply(request),
        });
        let (mut bench, files, _) = sending_bench(&stub, true);
        let words = serde_json::json!({
            "title": "Zanzibar title", "description": "Zanzibar, jane@zanzibar.example"
        });
        bench.run("report.edit", words).expect("report.edit");
        bench
            .run("report.send", serde_json::json!({}))
            .expect("report.send");
        bench.until(|session| matches!(session.report_draft().pdf, Pdf::Failed(_)));
        assert!(matches!(
            bench.session.report_draft().state,
            State::Sent { .. }
        ));
        let lines = ends(&bench.session);
        assert_eq!(lines.len(), 2);
        let kept = if keeps { word.as_str() } else { "other" };
        assert_eq!(lines[1]["error"], kept, "{word}");
        let log = bench.session.timing().snapshot().text();
        let mut private = vec![
            "zanzibar".to_string(),
            "Zanzibar".to_string(),
            "t0ken".to_string(),
            "/r/1234".to_string(),
            "/v1/uploads".to_string(),
            stub.origin.to_string(),
        ];
        if !keeps {
            private.push(word);
        }
        for file in &files {
            let name = file.0.file_name().expect("a name").to_string_lossy();
            private.push(name.into_owned());
        }
        for private in private {
            assert!(!log.contains(&private), "{private} in the log: {log}");
        }
    }
}

/// `report.stop` once `drain` has read the body's first 64 KB, then the stub drains it: fewer
/// bytes than `Content-Length` came, so the Stop ended the connection.
///
fn stop_ends_the_body(bench: &mut Bench, drain: &Drain, what: &str) {
    use std::sync::atomic::Ordering::SeqCst;
    let start = crate::hang_tests::start();
    while drain.read.load(SeqCst) < 64 * 1024 {
        start.check(format_args!("{what} comes"));
        bench.session.poll(&bench.jobs);
        std::thread::sleep(Duration::from_millis(5));
    }
    let stopped = crate::hang_tests::start();
    bench
        .run("report.stop", serde_json::json!({}))
        .expect("report.stop");
    drain.fast.store(true, SeqCst);
    let (read, length, _) = loop {
        if let Some(end) = *drain.end.lock().unwrap() {
            break end;
        }
        stopped.check(format_args!("{what} ends"));
        std::thread::sleep(Duration::from_millis(5));
    };
    eprintln!("{what}: {read} of {length} bytes read");
    assert!(read < length, "{what} stops: {read} of {length} bytes read");
}


const BIG: usize = 32 * 1024 * 1024;


#[test]
fn t12_stop_ends_the_reports_body() {
    let drain = std::sync::Arc::new(Drain::default());
    let held = std::sync::Arc::clone(&drain);
    let stub = Stub::new(move |_| Reply::Drain(std::sync::Arc::clone(&held)));
    let (mut bench, _files, _) = sending_bench(&stub, false);
    let window = bench.window;
    bench
        .session
        .set_report_snapshot(window, picture_bytes(true, BIG));
    bench
        .run("report.send", serde_json::json!({}))
        .expect("report.send");
    stop_ends_the_body(&mut bench, &drain, "the report's body");
}



#[test]
fn t12_stop_ends_the_pdfs_part() {
    use std::io::Write;
    let drain = std::sync::Arc::new(Drain::default());
    let held = std::sync::Arc::clone(&drain);
    let stub = Stub::new(move |request| match request.method.as_str() {
        "POST" => {
            let origin = format!("http://{}", request.header("host").unwrap_or_default());
            let json = serde_json::json!({
                "number": 1234, "status": "received", "status_url": format!("{origin}/r/1/k"),
                "pdf_upload": {
                    "url": format!("{origin}/v1/uploads/u"), "token": "t0ken",
                    "part_size": BIG, "parts": 1, "expires": "2999-01-01T00:00:00Z"
                }
            });
            Reply::Answer(201, "", json.to_string())
        }
        "PUT" => Reply::Drain(std::sync::Arc::clone(&held)),
        _ => upload_reply(request),
    });
    let (mut bench, files, _) = sending_bench(&stub, true);
    let mut pdf = (std::fs::OpenOptions::new().append(true))
        .open(&files[0].0)
        .expect("the PDF's file");
    let size = pdf.metadata().expect("its size").len();
    let past = BIG - usize::try_from(size).expect("a size");
    pdf.write_all(&vec![b'\n'; past])
        .expect("bytes past its end");
    drop(pdf);
    bench
        .run("report.send", serde_json::json!({}))
        .expect("report.send");
    stop_ends_the_body(&mut bench, &drain, "the PDF's part");
}

/// The `Idempotency-Key` of the report `POST` the stub read last.
fn last_key(stub: &Stub) -> String {
    let seen = stub.seen();
    let report = seen.iter().rev().find(|r| r.is("POST", "/v1/reports"));
    let key = report.and_then(|r| r.header("idempotency-key"));
    key.expect("a key").to_string()
}

/// Sends the draft and waits for the sending's end.
fn send_to_end(bench: &mut Bench) {
    use super::State;
    bench
        .run("report.send", serde_json::json!({}))
        .expect("report.send");
    bench.until(|session| {
        matches!(
            session.report_draft().state,
            State::Failed(_) | State::Sent { .. }
        )
    });
}

/// After an unanswered sending, Send again with nothing changed goes with the same key; the
/// service answers with the first one's number and no upload, so the draft is sent with that
/// number and the PDF is not said to be received or going.
#[test]
fn send_again_after_no_answer_takes_the_same_key() {
    use super::{Pdf, State};
    let count = std::sync::atomic::AtomicUsize::new(0);
    let stub = Stub::new(move |request| {
        if count.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
            return Reply::Cut(usize::MAX);
        }
        let origin = format!("http://{}", request.header("host").unwrap_or_default());
        let json = serde_json::json!({
            "number": 1234, "status": "received", "status_url": format!("{origin}/r/1234/k")
        });
        Reply::Answer(201, "", json.to_string())
    });
    let (mut bench, _files, _) = sending_bench(&stub, true);
    send_to_end(&mut bench);
    let State::Failed(error) = &bench.session.report_draft().state else {
        panic!("unanswered");
    };
    assert_eq!(
        (error.code, error.get("keyed")),
        ("report.unanswered", Some("yes"))
    );
    let first = last_key(&stub);
    send_to_end(&mut bench);
    assert_eq!(last_key(&stub), first);
    let draft = bench.session.report_draft();
    let sent = State::Sent {
        number: 1234,
        link: format!("{}/r/1234/k", stub.origin),
        opens: true,
    };
    assert_eq!(draft.state, sent);
    let Pdf::Failed(error) = &draft.pdf else {
        panic!("the PDF does not go: {:?}", draft.pdf);
    };
    assert_eq!(error.code, "report.room");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(stub.seen().len(), 2, "nothing is uploaded");
}

/// What leaves the report as it was keeps its key: the value already there set again, and the
/// reported window closed, which is not sent.
#[test]
fn an_unchanged_report_keeps_its_key() {
    let stub = Stub::new(|_| Reply::Cut(usize::MAX));
    let (mut bench, _files, _) = sending_bench(&stub, false);
    send_to_end(&mut bench);
    let first = last_key(&stub);
    let same = serde_json::json!({ "kind": "feature" });
    bench.run("report.edit", same).expect("report.edit");
    send_to_end(&mut bench);
    assert_eq!(last_key(&stub), first, "the same kind");
    let window = bench.window;
    bench.session.close_window(window);
    send_to_end(&mut bench);
    assert_eq!(last_key(&stub), first, "the window closed");
}

/// A change of anything a report is sent with makes a new key: the service compares no
/// contents, so the old key would lose the change.
#[test]
fn a_changed_report_takes_another_key() {
    let stub = Stub::new(|_| Reply::Cut(usize::MAX));
    let (mut bench, files, _) = sending_bench(&stub, true);
    send_to_end(&mut bench);
    let mut last = last_key(&stub);
    let picture = files[1].0.to_str().unwrap();
    let rows = [
        (
            "title",
            "report.edit",
            serde_json::json!({ "title": "Other" }),
        ),
        (
            "description",
            "report.edit",
            serde_json::json!({ "description": "Other." }),
        ),
        ("kind", "report.edit", serde_json::json!({ "kind": "bug" })),
        (
            "picture",
            "report.picture",
            serde_json::json!({ "path": picture }),
        ),
        (
            "snapshot mark",
            "report.edit",
            serde_json::json!({ "snapshot": false }),
        ),
        ("PDF size", "", serde_json::Value::Null),
        (
            "PDF mark",
            "report.edit",
            serde_json::json!({ "attach": false }),
        ),
    ];
    for (what, id, settings) in rows {
        if id.is_empty() {
            // Appended, so that the file View holds open is never cut.
            let file = std::fs::OpenOptions::new().append(true).open(&files[0].0);
            std::io::Write::write_all(&mut file.expect("the PDF"), b"\n% more\n")
                .expect("appended");
        } else {
            bench.run(id, settings).expect(id);
        }
        send_to_end(&mut bench);
        let key = last_key(&stub);
        assert_ne!(key, last, "{what}");
        last = key;
        if what == "PDF size" {
            let seen = stub.seen();
            let parts = form(seen.last().expect("the report"));
            let size = parts.iter().find(|part| part.0 == "pdf_size");
            let size = size.map(|part| String::from_utf8_lossy(&part.3).into_owned());
            assert_eq!(size.as_deref(), Some("250008"), "still attached, longer");
        }
    }
}

/// Two drafts, one after the other, go with two keys of the service's form: 22 to 128 of
/// letters, digits, `-` and `_`.
#[test]
fn each_draft_takes_its_own_key() {
    use super::State;
    let stub = Stub::new(|request| {
        let origin = format!("http://{}", request.header("host").unwrap_or_default());
        let json = serde_json::json!({ "number": 1, "status_url": format!("{origin}/r/1/k") });
        Reply::Answer(201, "", json.to_string())
    });
    let (mut bench, _files, _) = sending_bench(&stub, false);
    let mut keys = Vec::new();
    for _ in 0..2 {
        let words = serde_json::json!({ "title": "A title", "description": "Words." });
        bench.run("report.edit", words).expect("report.edit");
        send_to_end(&mut bench);
        let state = &bench.session.report_draft().state;
        assert!(matches!(state, State::Sent { .. }), "{state:?}");
        keys.push(last_key(&stub));
    }
    assert_ne!(keys[0], keys[1]);
    for key in keys {
        assert!((22..=128).contains(&key.len()), "{key}");
        let allowed = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        assert!(key.chars().all(allowed), "{key}");
    }
}

/// each refusal on the way to the service has a sentence of its own, in both languages.
#[test]
fn each_refusal_on_the_way_has_its_sentence() {
    use ifpdf_view_net::Blocked;
    for (tag, table) in [("en", crate::ENGLISH_TEXTS), ("ru", crate::RUSSIAN_TEXTS)] {
        let language = crate::Language::new(tag);
        let mut texts = crate::Texts::new();
        texts.add("view", &language, table).expect("View's texts");
        let blocked = [
            Blocked::ProxyPassword,
            Blocked::Proxy,
            Blocked::ProxyLater,
            Blocked::Certificate,
        ];
        let reasons = blocked.map(super::send::on_the_way);
        // The general sentence shows its reason.
        let general = |reason: &str| {
            let error = crate::Error::new("report.network").arg("reason", "Timeout");
            texts.error(&language, &error).replace("Timeout", reason)
        };
        let mut said = std::collections::BTreeSet::new();
        for reason in reasons {
            let error = crate::Error::new("report.network").arg("reason", reason);
            let sentence = texts.error(&language, &error);
            assert_ne!(sentence, general(reason), "{tag}, {reason}");
            assert!(said.insert(sentence), "{tag}, {reason}");
        }
    }
}

/// The key opens the report as its private link does: its digits stand in no line of the Timing
/// Log, no saved zip, no error and no `Debug` output of the draft.
#[test]
fn the_key_stands_nowhere_else() {
    use super::State;
    let stub = Stub::new(|_| Reply::Cut(usize::MAX));
    let (mut bench, _files, _) = sending_bench(&stub, true);
    send_to_end(&mut bench);
    let key = last_key(&stub);
    let State::Failed(error) = &bench.session.report_draft().state else {
        panic!("unanswered");
    };
    let mut said = vec![error.to_string(), format!("{error:?}")];
    let mut texts = crate::Texts::new();
    for (tag, table) in [("en", crate::ENGLISH_TEXTS), ("ru", crate::RUSSIAN_TEXTS)] {
        let language = crate::Language::new(tag);
        texts.add("view", &language, table).expect("View's texts");
        said.push(texts.error(&language, error));
        // Without a key the old warning shows, not the promise of the text with one.
        let [without, with] =
            [false, true].map(|keyed| texts.error(&language, &super::send::unanswered(500, keyed)));
        assert_ne!(without, with, "{tag}");
    }
    let draft = format!("{:?}", bench.session.report_draft());
    assert!(draft.contains("Key(..)"), "the draft holds it: {draft}");
    said.push(draft);
    said.push(bench.session.timing().snapshot().text());
    for text in said {
        assert!(!text.contains(&key), "{text}");
    }
    let zip = Scratch::new("key.zip");
    let path = zip.0.to_str().unwrap();
    (bench.run("report.save", serde_json::json!({ "path": path }))).expect("report.save");
    bench.until(|session| !session.saving());
    let names = system_list(&zip.0);
    assert!(!names.is_empty());
    let mut entries: Vec<Vec<u8>> = names.iter().map(|n| system_unzip(&zip.0, n)).collect();
    entries.push(std::fs::read(&zip.0).expect("the zip"));
    for bytes in entries {
        assert!(!bytes.windows(key.len()).any(|w| w == key.as_bytes()));
    }
}

/// The program's site in the tests, and an address of its own there.
const PROGRAM: &str = "https://program.example";
const OWN: &str = "https://program.example/r/9";

fn plain(words: &str) -> Option<crate::extension::Text> {
    Some(crate::extension::Text::Plain(words.to_string()))
}

/// A program that hears of the reports: a thread that reads the receiver and keeps what came, and
/// the loop's waker, counted.
struct Program {
    listener: super::listener::Listener,
    heard: std::sync::Arc<std::sync::Mutex<Vec<super::listener::Taken>>>,
    reader: std::thread::JoinHandle<()>,
    wakes: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl Program {
    fn new(bench: &mut Bench) -> Program {
        let (listener, receiver) = super::listener::Listener::new();
        let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let list = std::sync::Arc::clone(&heard);
        let reader = std::thread::spawn(move || {
            for taken in receiver {
                list.lock().unwrap().push(taken);
            }
        });
        let wakes = std::sync::Arc::default();
        let session = &mut bench.session;
        session.set_report_listener(Some(listener.clone()), Some(PROGRAM), counted(&wakes));
        Program {
            listener,
            heard,
            reader,
            wakes,
        }
    }

    fn numbers(&self) -> Vec<u64> {
        let heard = self.heard.lock().unwrap();
        heard.iter().map(|taken| taken.number()).collect()
    }

    /// The first report it hears of, waited for.
    fn first(&self) -> super::listener::Taken {
        let start = crate::hang_tests::start();
        loop {
            if let Some(taken) = self.heard.lock().unwrap().pop() {
                return taken;
            }
            start.check("the program hears of the report");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn woken(&self) -> usize {
        self.wakes.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The channel closed and read to its end: the numbers it heard.
    fn end(self, bench: &mut Bench) -> Vec<u64> {
        let session = &mut bench.session;
        session.set_report_listener(None, None, std::sync::Arc::new(|| {}));
        let Program {
            listener,
            heard,
            reader,
            ..
        } = self;
        drop(listener);
        reader.join().expect("the program's thread");
        let heard = heard.lock().unwrap();
        heard.iter().map(|taken| taken.number()).collect()
    }
}

/// A waker that counts its calls in `wakes`.
fn counted(wakes: &std::sync::Arc<std::sync::atomic::AtomicUsize>) -> crate::jobs::Wake {
    let wakes = std::sync::Arc::clone(wakes);
    std::sync::Arc::new(move || {
        wakes.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    })
}

/// The link of the report shown, sent or late.
fn shown_link(session: &crate::Session) -> String {
    let draft = session.report_draft();
    match (&draft.state, &draft.late) {
        (super::State::Sent { link, .. }, _) => link.clone(),
        (_, Some(late)) => late.link.clone(),
        (state, None) => panic!("no report shown: {state:?}"),
    }
}

/// The answer to the report of a request to the stub, its link and its upload at the stub.
fn taken_reply(request: &Request) -> Reply {
    let origin = format!("http://{}", request.header("host").unwrap_or_default());
    answer_201(
        &format!("{origin}/r/1234/k"),
        &format!("{origin}/v1/uploads/u"),
    )
}

/// the program hears of a report as the service answers, before its PDF goes, and once.
#[test]
fn the_program_hears_of_a_sent_report_once() {
    use super::Pdf;
    let gate = std::sync::Arc::new(Gate::default());
    let held = std::sync::Arc::clone(&gate);
    let stub = Stub::new(move |request| match request.path.as_str() {
        "/v1/reports" => taken_reply(request),
        "/v1/uploads/u/parts/1" => Reply::Held(
            std::sync::Arc::clone(&held),
            Box::new(upload_reply(request)),
        ),
        _ => upload_reply(request),
    });
    let (mut bench, _files, _) = sending_bench(&stub, true);
    let program = Program::new(&mut bench);
    send_to_end(&mut bench);
    let start = crate::hang_tests::start();
    while program.numbers().is_empty() {
        start.check("the program hears of the report");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(gate.holds(), "before the PDF's first part is in");
    let link = program.heard.lock().unwrap()[0].link().to_string();
    assert_eq!(link, format!("{}/r/1234/k", stub.origin));
    gate.open();
    bench.until(|session| session.report_draft().pdf == Pdf::Received);
    assert_eq!(program.end(&mut bench), [1234]);
}

/// what the program gives back stands in the session for the window, of a sent report and
/// of one Stop came too late for: its lines, and one address of its own site in the link's place;
/// any other address is refused and spends nothing. Each change wakes the loop, the same value
/// does not.
#[test]
fn what_the_program_gives_back_is_shown() {
    let gate = std::sync::Arc::new(Gate::default());
    let held = std::sync::Arc::clone(&gate);
    let stub = Stub::new(move |request| {
        let answer = Box::new(taken_reply(request));
        Reply::Held(std::sync::Arc::clone(&held), answer)
    });
    for late in [true, false] {
        let (mut bench, _files, _) = sending_bench(&stub, false);
        let program = Program::new(&mut bench);
        if late {
            (bench.run("report.send", serde_json::json!({}))).expect("report.send");
            stop_a_whole_report(&mut bench, &stub, &gate);
            gate.open();
            bench.until(|session| session.report_draft().late.is_some());
        } else {
            send_to_end(&mut bench);
        }
        let taken = program.first();
        let link = shown_link(&bench.session);
        assert_eq!(taken.link(), link);
        assert_eq!(program.woken(), 0);
        let lines = |bench: &Bench| bench.session.report_lines();
        for (n, line) in [plain("One"), plain("Two"), None].into_iter().enumerate() {
            for _ in 0..2 {
                taken.say(line.clone());
                program.listener.before(line.clone());
                assert_eq!(program.woken(), 2 * (n + 1), "late {late}: {line:?}");
            }
            let shown = lines(&bench);
            assert_eq!((&shown.before, &shown.after), (&line, &line), "late {late}");
        }
        let woken = program.woken();
        let refused = [
            "http://program.example/r/9",
            "https://elsewhere.example/r/9",
            "https://user@program.example/r/9",
            "https://program.example:8443/r/9",
            "https://program.example/r 9",
            "https://program.example/r\n9",
        ];
        for address in refused {
            assert!(!taken.address(address), "late {late}: {address}");
            bench.session.poll(&bench.jobs);
            assert_eq!(shown_link(&bench.session), link, "late {late}: {address}");
        }
        assert_eq!(program.woken(), woken, "nothing changed");
        assert!(taken.address(OWN), "late {late}");
        assert!(!taken.address("https://program.example/r/10"), "once");
        assert_eq!(program.woken(), woken + 1);
        bench.session.poll(&bench.jobs);
        assert_eq!(shown_link(&bench.session), OWN, "late {late}");
        assert_eq!(taken.link(), link, "the service's own stays");
    }
}

/// an answer that comes for a report no longer shown is for nobody: the next report, of
/// the same number, has its own link and no line. With the receiver dropped a report is sent as
/// with no program.
#[test]
fn a_late_answer_changes_nothing() {
    let count = std::sync::atomic::AtomicUsize::new(1);
    let stub = Stub::new(move |request| {
        let n = count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let origin = format!("http://{}", request.header("host").unwrap_or_default());
        answer_201(&format!("{origin}/r/1234/k{n}"), "")
    });
    let (mut bench, _files, _) = sending_bench(&stub, false);
    let (listener, receiver) = super::listener::Listener::new();
    let wake = std::sync::Arc::new(|| {});
    bench
        .session
        .set_report_listener(Some(listener), Some(PROGRAM), wake);
    send_to_end(&mut bench);
    let first = receiver.try_recv().expect("the first report");
    first.say(plain("Of the first"));
    drop(receiver);
    let words = serde_json::json!({ "title": "Another", "description": "Again." });
    bench.run("report.edit", words).expect("report.edit");
    bench.session.poll(&bench.jobs);
    assert!(!first.address(OWN), "no report is shown");
    send_to_end(&mut bench);
    first.say(plain("Late"));
    assert!(!first.address(OWN), "its report is not shown");
    bench.session.poll(&bench.jobs);
    let second = format!("{}/r/1234/k2", stub.origin);
    assert_eq!(shown_link(&bench.session), second);
    assert_eq!(bench.session.report_lines().after, None);
}

/// the private link, the program's address in its place and its lines stand in no line of
/// the Timing Log and no `Debug` output of the point's.
#[test]
fn the_programs_words_stand_nowhere_else() {
    let stub = Stub::new(taken_reply);
    let (mut bench, _files, _) = sending_bench(&stub, false);
    let program = Program::new(&mut bench);
    program.listener.before(plain("Zanzibar before"));
    send_to_end(&mut bench);
    let taken = program.first();
    taken.say(plain("Zanzibar after"));
    assert!(taken.address(OWN));
    bench.session.poll(&bench.jobs);
    assert_eq!(shown_link(&bench.session), OWN);
    let said = [
        bench.session.timing().snapshot().text(),
        format!("{taken:?}"),
        format!("{:?}", program.listener),
    ];
    for text in said {
        for private in ["Zanzibar", taken.link(), OWN] {
            assert!(!text.contains(private), "{private}: {text}");
        }
    }
}
