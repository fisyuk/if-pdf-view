//! which build is offered, and what is kept of the checks.

mod common;

use common::{Folder, description, signed};
use ifpdf_view_updates::order::{self, FILE, checked, kept, see, standing};
use ifpdf_view_updates::{Build, Error, LastCheck, Outcome, Standing};

/// The clock of the tests.
const NOW: u64 = 3_000;

fn build(version: &str, number: u32) -> Build {
    Build::new(version, number).unwrap()
}

#[test]
fn the_order_of_builds() {
    use Standing::{Lower, Newer, Same};
    for (running, offered, expected) in [
        (("0.1.0", 100), ("0.1.0", 100), Same),
        (("0.1.0", 100), ("0.1.0", 101), Newer),
        (("0.1.0", 100), ("0.1.0", 99), Lower),
        (("0.1.0", 100), ("0.2.0", 50), Newer),
        (("0.1.0-x", 100), ("0.1.0", 100), Newer),
        (("0.1.0", 100), ("0.1.0-x", 100), Lower),
        (("0.9.0", 100), ("0.10.0", 100), Newer),
    ] {
        let (running, offered) = (build(running.0, running.1), build(offered.0, offered.1));
        assert_eq!(
            standing(&running, None, &offered),
            Ok(expected),
            "{running}, offered {offered}"
        );
    }
}

/// An old signed text served again: above the running build, below one already seen. The mark of
/// another channel holds nothing back.
#[test]
fn a_build_below_one_already_seen() {
    let folder = Folder::new();
    see(&folder.0, &signed(&description("0.2.0", 120, b"")), NOW);
    let (running, offered) = (build("0.1.0", 100), build("0.1.0", 110));
    let ours = kept(&folder.0, "testers", NOW).seen;
    assert_eq!(
        standing(&running, ours.as_ref(), &offered),
        Err(Error::Older {
            seen: build("0.2.0", 120),
            offered: offered.clone()
        })
    );
    let public = kept(&folder.0, "public", NOW).seen;
    assert_eq!(
        standing(&running, public.as_ref(), &offered),
        Ok(Standing::Newer)
    );
}

/// Two copies of View write one after the other, the one that knows less last.
#[test]
fn the_higher_build_and_the_later_check_stay() {
    let folder = Folder::new();
    let later = LastCheck {
        at: 2_000,
        outcome: Outcome::Needs(build("0.2.0", 120), "27.0".to_string()),
    };
    let earlier = LastCheck {
        at: 1_000,
        outcome: Outcome::Failed("update.network".to_string()),
    };
    see(&folder.0, &signed(&description("0.2.0", 120, b"")), NOW);
    checked(&folder.0, "testers", &later, NOW);
    see(&folder.0, &signed(&description("0.1.0", 110, b"")), NOW);
    checked(&folder.0, "testers", &earlier, NOW);
    checked(&folder.0, "public", &earlier, NOW);
    let ours = kept(&folder.0, "testers", NOW);
    assert_eq!(ours.seen, Some(build("0.2.0", 120)));
    assert_eq!(ours.last, Some(later));
    assert_eq!(kept(&folder.0, "public", NOW).last, Some(earlier));
}

#[test]
fn a_broken_file_counts_as_empty() {
    let folder = Folder::new();
    std::fs::write(folder.0.join(FILE), "{\"channels\": [").unwrap();
    assert_eq!(kept(&folder.0, "testers", NOW), order::Kept::default());
    see(&folder.0, &signed(&description("0.2.0", 120, b"")), NOW);
    assert_eq!(
        kept(&folder.0, "testers", NOW).seen,
        Some(build("0.2.0", 120))
    );
}

/// A check written while the clock was ahead: no check, and the next one, earlier by its time,
/// takes its place.
#[test]
fn a_check_ahead_of_the_clock_is_none() {
    let folder = Folder::new();
    let at = |at| LastCheck {
        at,
        outcome: Outcome::Current,
    };
    checked(&folder.0, "testers", &at(9_000), 9_000);
    assert_eq!(kept(&folder.0, "testers", NOW).last, None);
    checked(&folder.0, "testers", &at(NOW), NOW);
    assert_eq!(kept(&folder.0, "testers", 9_000).last, Some(at(NOW)));
}
