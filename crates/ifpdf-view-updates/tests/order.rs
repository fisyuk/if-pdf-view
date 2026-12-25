//! which build is offered, and what is kept of the checks.

mod common;

use common::{Folder, description, signed};
use ifpdf_view_updates::order::{self, FILE, checked, highest, kept, see, standing};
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
    see(
        &folder.0,
        &signed(&description("0.2.0", 120, b"")),
        None,
        NOW,
    );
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
    see(
        &folder.0,
        &signed(&description("0.2.0", 120, b"")),
        None,
        NOW,
    );
    checked(&folder.0, "testers", &later, NOW);
    see(
        &folder.0,
        &signed(&description("0.1.0", 110, b"")),
        None,
        NOW,
    );
    checked(&folder.0, "testers", &earlier, NOW);
    checked(&folder.0, "public", &earlier, NOW);
    let ours = kept(&folder.0, "testers", NOW);
    assert_eq!(ours.seen, Some(build("0.2.0", 120)));
    assert_eq!(ours.last, Some(later));
    assert_eq!(kept(&folder.0, "public", NOW).last, Some(earlier));
}

/// Two rows of one channel: a build below the highest of the one is no old one in the other, and
/// each row still refuses its own.
#[test]
fn each_row_has_its_own_mark() {
    let folder = Folder::new();
    let see = |number, row| {
        let text = signed(&description("0.1.0", number, b""));
        see(&folder.0, &text, Some(row), NOW)
    };
    let running = build("0.1.0", 100);
    let stands =
        |seen: Option<Build>, number| standing(&running, seen.as_ref(), &build("0.1.0", number));
    assert_eq!(stands(see(200, "early"), 200), Ok(Standing::Newer));
    assert_eq!(stands(see(150, "slow"), 150), Ok(Standing::Newer));
    assert_eq!(
        stands(see(140, "slow"), 140),
        Err(Error::Older {
            seen: build("0.1.0", 150),
            offered: build("0.1.0", 140)
        })
    );
    assert_eq!(highest(&folder.0, "testers"), Some(build("0.1.0", 200)));
    assert_eq!(highest(&folder.0, "public"), None);
}

/// The file of a source without rows, as the versions before the rows wrote it: read, and written
/// again in the same form.
#[test]
fn without_rows_the_file_is_as_before() {
    let folder = Folder::new();
    let file = |at: u64, number: u32| {
        format!(
            "{{\"answered\":true,\"channels\":{{\"testers\":{{\"last\":{{\"at\":{at},\
             \"outcome\":\"current\"}},\"seen\":{{\"number\":{number},\"version\":\"0.1.0\"}}}}}},\
             \"started\":true,\"version\":1}}"
        )
    };
    std::fs::write(folder.0.join(FILE), file(1_000, 100)).unwrap();
    let last = |at| LastCheck {
        at,
        outcome: Outcome::Current,
    };
    let ours = kept(&folder.0, "testers", NOW);
    assert_eq!(ours.seen, Some(build("0.1.0", 100)));
    assert_eq!(ours.last, Some(last(1_000)));
    see(
        &folder.0,
        &signed(&description("0.1.0", 110, b"")),
        None,
        NOW,
    );
    checked(&folder.0, "testers", &last(2_000), NOW);
    let written = std::fs::read_to_string(folder.0.join(FILE)).unwrap();
    assert_eq!(written, file(2_000, 110));
}

/// An earlier version of the program writes its channel's entry anew, as a source without rows
/// does: the rows stay.
#[test]
fn the_rows_outlive_a_write_without_them() {
    let folder = Folder::new();
    let text = |number| signed(&description("0.1.0", number, b""));
    see(&folder.0, &text(200), Some("early"), NOW);
    see(&folder.0, &text(150), Some("slow"), NOW);
    see(&folder.0, &text(110), None, NOW);
    let last = LastCheck {
        at: 2_000,
        outcome: Outcome::Current,
    };
    checked(&folder.0, "testers", &last, NOW);
    for (row, number) in [(Some("early"), 200), (Some("slow"), 150), (None, 110)] {
        let seen = see(&folder.0, &text(1), row, NOW);
        assert_eq!(seen, Some(build("0.1.0", number)), "{row:?}");
    }
}

#[test]
fn a_broken_file_counts_as_empty() {
    let folder = Folder::new();
    std::fs::write(folder.0.join(FILE), "{\"channels\": [").unwrap();
    assert_eq!(kept(&folder.0, "testers", NOW), order::Kept::default());
    see(
        &folder.0,
        &signed(&description("0.2.0", 120, b"")),
        None,
        NOW,
    );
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
