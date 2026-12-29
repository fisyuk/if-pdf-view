use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::{added, read};

/// The test authority's root, as the verifier takes it and as `trust` writes one.
const DER: &[u8] = include_bytes!("../../tests/authority/root.der");
const PEM: &str = include_str!("../../tests/authority/root.pem");

/// Time enough for any stand-in that ends, however busy the machine.
const AMPLE: Duration = Duration::from_secs(60);

/// A folder of one test with its stand-ins for `trust`. One test at a time: a program started while
/// another test still writes its stand-in would keep that file open for writing, and Linux refuses
/// to run such a file.
struct Bench {
    folder: PathBuf,
    mark: PathBuf,
    _alone: MutexGuard<'static, ()>,
}

impl Bench {
    fn new(of: &str) -> Bench {
        static ALONE: Mutex<()> = Mutex::new(());
        let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        let name = format!("ifpdf-view-net-host-roots-{of}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir(&folder).expect("a folder");
        let mark = folder.join(".flatpak-info");
        fs::write(&mark, "[Application]\n").expect("a mark");
        Bench {
            folder,
            mark,
            _alone: alone,
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    /// A program that notes the file it is to write and then does `does`; `$file` is that file.
    /// Asked for anything but the list of the server's roots it fails.
    fn stand_in(&self, name: &str, does: &str) -> PathBuf {
        let asked = "extract --format=pem-bundle --filter=ca-anchors --purpose=server-auth";
        let text = format!(
            "#!/bin/sh\n[ \"$1 $2 $3 $4\" = \"{asked}\" ] || exit 3\nfile=$5\n\
             echo \"$file\" > '{}'\n{does}\n",
            self.path("file").display()
        );
        let program = self.path(name);
        fs::write(&program, text).expect("a stand-in");
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("it runs");
        program
    }

    /// Whether the folder the last stand-in was to write into is gone.
    fn removed(&self) -> bool {
        let file = fs::read_to_string(self.path("file")).expect("a stand-in ran");
        let folder = Path::new(file.trim_end()).parent().expect("a folder");
        !folder.exists()
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn gives(list: &str) -> String {
    format!("cat > \"$file\" <<'LIST'\n{list}\nLIST")
}

#[test]
fn the_list_gives_the_roots() {
    let bench = Bench::new("gives");
    // As p11-kit writes it, a name over each; one that is no certificate is left out.
    let broken = "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----";
    let program = bench.stand_in(
        "trust",
        &gives(&format!("# no root\n{broken}\n# a root\n{PEM}")),
    );
    let roots = added(&bench.mark, &program, AMPLE);
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].as_ref(), DER);
    assert!(bench.removed());
}

#[test]
fn a_list_not_had_adds_nothing() {
    let bench = Bench::new("refused");
    let broken = "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----";
    let cases = [
        // The list is whole, and the program still says it failed.
        (format!("{}\nexit 1", gives(PEM)), "the program failed"),
        ("exit 0".to_string(), "no list to read"),
        (": > \"$file\"".to_string(), "no root in the list"),
        (gives("not a list"), "no root in the list"),
        (gives(broken), "no root in the list"),
    ];
    for (number, (does, reason)) in cases.iter().enumerate() {
        let program = bench.stand_in(&format!("trust-{number}"), does);
        let got = read(&bench.mark, &program, AMPLE).expect("in a Flatpak");
        assert_eq!(got, Err(*reason), "{does}");
        assert!(bench.removed(), "{does}");
    }
    let got = read(&bench.mark, &bench.path("none"), AMPLE);
    assert_eq!(got, Some(Err("no trust program")));
}

#[test]
fn a_program_over_its_time_is_stopped() {
    let bench = Bench::new("time");
    let noted = bench.path("process");
    let does = format!(
        "echo $$ > '{}'\n{}\nexec sleep 600",
        noted.display(),
        gives(PEM)
    );
    let program = bench.stand_in("trust", &does);
    // The limit: long enough to start a shell and write its number on a busy machine.
    let got = read(&bench.mark, &program, Duration::from_secs(2));
    assert_eq!(got, Some(Err("the program ran over its time")));
    let process = fs::read_to_string(noted).expect("its number");
    let alive = Command::new("kill")
        .args(["-0", process.trim_end()])
        .output()
        .expect("kill runs");
    assert!(!alive.status.success());
    assert!(bench.removed());
}

#[test]
fn outside_a_flatpak_nothing_runs() {
    let bench = Bench::new("outside");
    let program = bench.stand_in("trust", &gives(PEM));
    fs::remove_file(&bench.mark).expect("no mark");
    assert_eq!(read(&bench.mark, &program, AMPLE), None);
    assert!(added(&bench.mark, &program, AMPLE).is_empty());
    assert!(!bench.path("file").exists());
}
