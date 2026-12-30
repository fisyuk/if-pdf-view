//! the download from a server of the test on this
//! machine, over breaks, wrong answers and stops.

mod common;

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{ASKED, Folder, description, signed};
use ifpdf_view_updates::fetch::FOLDER;
use ifpdf_view_updates::{
    Asked, Description, Download, Error, Https, Newest, Signed, Source, SourceError, Stop, Take,
};

/// The package of the tests, longer than one piece of a read.
fn package() -> Vec<u8> {
    (0..200_000u32).map(|i| (i * 31 % 251) as u8).collect()
}

const HALF: usize = 100_000;

/// The first bytes the requests asked for, in their order.
type Asks = Arc<Mutex<Vec<usize>>>;

/// A server on this machine: `answer` writes to the connection, by the request's place in the
/// order and the byte it asks from; the connection closes when it returns.
fn serve(answer: impl Fn(usize, usize, &mut TcpStream) + Send + 'static) -> (Https, Asks) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let asks = Asks::default();
    let seen = asks.clone();
    std::thread::spawn(move || {
        for (index, connection) in listener.incoming().enumerate() {
            let mut connection = connection.unwrap();
            let mut from = 0;
            for line in BufReader::new(connection.try_clone().unwrap()).lines() {
                let line = line.unwrap().to_ascii_lowercase();
                if let Some(range) = line.strip_prefix("range: bytes=") {
                    from = range.trim_end_matches('-').parse().unwrap();
                }
                if line.is_empty() {
                    break;
                }
            }
            seen.lock().unwrap().push(from);
            answer(index, from, &mut connection);
        }
    });
    let source = Https::new(&format!("http://127.0.0.1:{port}"), |_| String::new()).unwrap();
    (source, asks)
}

/// A head with the length of the body, then `body`, which may be shorter or longer. A client
/// that hung up is no error here.
fn send(connection: &mut TcpStream, head: &str, length: usize, body: &[u8]) {
    let head = format!("HTTP/1.1 {head}\r\nContent-Length: {length}\r\n\r\n");
    let _ = connection.write_all(head.as_bytes());
    let _ = connection.write_all(body);
}

/// What a server that knows `Range` answers.
fn rest(connection: &mut TcpStream, from: usize) {
    let (all, size) = (package(), package().len());
    let head = match from {
        0 => "200 OK".to_string(),
        _ => format!(
            "206 Partial\r\nContent-Range: bytes {from}-{}/{size}",
            size - 1
        ),
    };
    send(connection, &head, size - from, &all[from..]);
}

fn ours() -> Signed {
    signed(&description("0.2.0", 120, &package()))
}

fn run(download: &Download, source: &Https) -> Result<PathBuf, Error> {
    download.run(source, &ASKED, &Stop::new(), &mut |held| {
        assert!(held <= package().len() as u64, "{held} bytes held");
    })
}

/// The names in the updates folder but its lock.
fn left(folder: &Folder) -> Vec<String> {
    std::fs::read_dir(folder.0.join(FOLDER))
        .unwrap()
        .map(|item| item.unwrap().file_name().into_string().unwrap())
        .filter(|name| !name.ends_with(".lock"))
        .collect()
}

/// A break in the middle, then three servers: one that goes on, one that knows no `Range`, one
/// that refuses it. The same bytes come of each.
#[test]
fn a_break_in_the_middle() {
    type Then = fn(&mut TcpStream, usize);
    let whole: Then = |connection, _| rest(connection, 0);
    let refuses: Then = |connection, from| match from {
        0 => rest(connection, 0),
        _ => send(connection, "416 Range Not Satisfiable", 0, b""),
    };
    for (what, then, expected) in [
        ("goes on", rest as Then, vec![0, HALF]),
        ("ignores Range", whole, vec![0, HALF, 0]),
        ("answers 416", refuses, vec![0, HALF, 0]),
    ] {
        let folder = Folder::new();
        let (source, asks) = serve(move |index, from, connection| match index {
            0 => send(connection, "200 OK", package().len(), &package()[..HALF]),
            _ => then(connection, from),
        });
        let download = Download::begin(&folder.0, &ours()).unwrap();
        let broken = run(&download, &source);
        assert!(
            matches!(broken, Err(Error::Network(_))),
            "{what}: {broken:?}"
        );
        assert_eq!(download.held(), HALF as u64, "{what}");
        let file = run(&download, &source).unwrap();
        assert!(file.ends_with("View.dmg"), "{what}");
        assert!(std::fs::read(&file).unwrap() == package(), "{what}");
        assert_eq!(*asks.lock().unwrap(), expected, "{what}");
        // Whole and in its place: given at once, no request.
        assert_eq!(run(&download, &source), Ok(file), "{what}");
        assert_eq!(asks.lock().unwrap().len(), expected.len(), "{what}");
    }
}

/// A wrong file is asked for once more from its start; wrong twice, nothing of it is kept.
#[test]
fn a_wrong_file() {
    let damaged = || {
        let mut bytes = package();
        bytes[HALF] ^= 1;
        bytes
    };
    type Wrong = Box<dyn Fn(&mut TcpStream) + Send>;
    let wrongs: [(&str, Wrong); 3] = [
        (
            "too much",
            Box::new(|connection| {
                // Without end: only the client's hanging up stops it.
                let _ = connection.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
                while connection.write_all(&package()).is_ok() {}
            }),
        ),
        (
            "too little",
            Box::new(|connection| send(connection, "200 OK", HALF, &package()[..HALF])),
        ),
        (
            "other bytes",
            Box::new(move |connection| send(connection, "200 OK", package().len(), &damaged())),
        ),
    ];
    for (what, wrong) in wrongs {
        let folder = Folder::new();
        let (source, asks) = serve(move |_, _, connection| wrong(connection));
        let download = Download::begin(&folder.0, &ours()).unwrap();
        assert_eq!(run(&download, &source), Err(Error::Checksum), "{what}");
        assert_eq!(*asks.lock().unwrap(), [0, 0], "{what}");
        assert_eq!(left(&folder), [""; 0], "{what}");
    }

    let folder = Folder::new();
    let (source, asks) = serve(move |index, from, connection| match index {
        0 => send(connection, "200 OK", package().len(), &damaged()),
        _ => rest(connection, from),
    });
    let download = Download::begin(&folder.0, &ours()).unwrap();
    let file = run(&download, &source).unwrap();
    assert!(std::fs::read(file).unwrap() == package());
    assert_eq!(*asks.lock().unwrap(), [0, 0]);
}

/// A download deletes what the ones of other packages left, and nothing else.
#[test]
fn the_parts_and_packages_of_others() {
    let folder = Folder::new();
    let ours = ours();
    let updates = folder.0.join(FOLDER);
    let digits = &ours.file.sha256[..16];
    let (own, other) = (format!("{digits}.part"), "0123456789abcdef");
    std::fs::create_dir_all(updates.join(other)).unwrap();
    std::fs::create_dir_all(updates.join("helper")).unwrap();
    std::fs::write(updates.join(other).join("View.dmg"), "old").unwrap();
    std::fs::write(updates.join("fedcba9876543210.part"), "old").unwrap();
    std::fs::write(updates.join("notes.part"), "not ours").unwrap();
    std::fs::write(updates.join(&own), &package()[..HALF]).unwrap();
    let download = Download::begin(&folder.0, &ours).unwrap();
    let mut names = left(&folder);
    names.sort();
    let mut expected = [own.as_str(), "helper", "notes.part"];
    expected.sort();
    assert_eq!(names, expected);
    assert_eq!(download.held(), HALF as u64);
}

#[test]
fn a_redirect_away_from_https() {
    let folder = Folder::new();
    let (source, asks) = serve(|_, _, connection| {
        let port = connection.local_addr().unwrap().port();
        let head = format!("302 Found\r\nLocation: http://127.0.0.1:{port}/other");
        send(connection, &head, 0, b"");
    });
    let download = Download::begin(&folder.0, &ours()).unwrap();
    let answer = run(&download, &source);
    assert!(matches!(answer, Err(Error::Answer(_))), "{answer:?}");
    assert_eq!(asks.lock().unwrap().len(), 1);

    // "not now" is told from an answer of no use.
    for status in ["408 Timeout", "429 Too Many", "503 Unavailable"] {
        let (source, _) = serve(move |_, _, connection| send(connection, status, 0, b""));
        let answer = run(&download, &source);
        let again = matches!(answer, Err(Error::Unavailable(_)));
        assert!(again, "{status}: {answer:?}");
    }
}

/// Runs a try on a thread; gives what it held after each piece, its stop and its end.
fn try_on_a_thread(
    download: &Arc<Download>,
    source: impl Source + 'static,
) -> (Receiver<u64>, Stop, Receiver<Result<PathBuf, Error>>) {
    let (held, helds) = channel();
    let (end, ends) = channel();
    let (stop, download) = (Stop::new(), download.clone());
    let stopped = stop.clone();
    std::thread::spawn(move || {
        let result = download.run(&source, &ASKED, &stopped, &mut |bytes| {
            let _ = held.send(bytes);
        });
        let _ = end.send(result);
    });
    (helds, stop, ends)
}

/// a stop is heard while the server is silent, and the next press goes on at once from the
/// bytes held; another copy of the program is told that the folder is taken.
#[test]
fn a_stop_while_the_server_is_silent() {
    let folder = Folder::new();
    let (source, asks) = serve(|index, from, connection| match index {
        0 => {
            send(connection, "200 OK", package().len(), &package()[..HALF]);
            // Silent: held open on a thread of its own until the client hangs up.
            let mut held = connection.try_clone().unwrap();
            std::thread::spawn(move || std::io::copy(&mut held, &mut std::io::sink()));
        }
        _ => rest(connection, from),
    });
    let download = Arc::new(Download::begin(&folder.0, &ours()).unwrap());
    let (helds, stop, ends) = try_on_a_thread(&download, source.clone());
    while helds.recv().unwrap() < HALF as u64 {}
    let pressed = Instant::now();
    stop.stop();
    let end = ends.recv_timeout(Duration::from_secs(20)).unwrap();
    assert!(pressed.elapsed() < Duration::from_secs(2));
    assert_eq!(end, Err(Error::Stopped));

    let other = Download::begin(&folder.0, &ours());
    assert_eq!(other.err(), Some(Error::Busy));
    let file = run(&download, &source).unwrap();
    assert!(std::fs::read(file).unwrap() == package());
    assert_eq!(*asks.lock().unwrap(), [0, HALF]);
}

/// A source that does not hear the stop, as a call blocked in a name lookup: the job is left
/// behind, the next one does not wait for it, and what it brings later is refused.
#[test]
fn a_job_left_behind() {
    struct Deaf(Mutex<Receiver<()>>);
    impl Source for Deaf {
        fn newest(&self, _: &Asked<'_>, _: &Stop) -> Result<Option<Newest>, SourceError> {
            Ok(None)
        }
        fn file(
            &self,
            _: &Asked<'_>,
            _: &Description,
            _: u64,
            _: &Stop,
            take: &mut Take<'_>,
        ) -> Result<(), SourceError> {
            self.0.lock().unwrap().recv().unwrap();
            assert_eq!(take(b"late"), Err(SourceError::Stopped));
            Ok(())
        }
        fn sends(&self, _: &Asked<'_>) -> String {
            String::new()
        }
    }
    let folder = Folder::new();
    let download = Arc::new(Download::begin(&folder.0, &ours()).unwrap());
    let (release, released) = channel();
    let (helds, stop, ends) = try_on_a_thread(&download, Deaf(Mutex::new(released)));
    helds.recv().unwrap();
    stop.stop();
    let (source, _) = serve(|_, from, connection| rest(connection, from));
    let file = run(&download, &source).unwrap();
    release.send(()).unwrap();
    assert_eq!(ends.recv().unwrap(), Err(Error::Stopped));
    assert!(std::fs::read(file).unwrap() == package());
}
