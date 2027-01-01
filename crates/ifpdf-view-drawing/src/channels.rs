//! The channels of a print profile of five to seven inks:
//! which of them are Cyan, Magenta, Yellow and Black, what the further ones are called, and which
//! spot ink of a page is one of them.

use ifpdf_icc::{ErrorKind, Intent, Limits, Model, Options, Precalc, Profile, Transform};
use ifpdf_view_document::ProfileRefused;

/// The process inks as the plates are named, in the order the engine's link takes their channels.
const PROCESS: [&str; 4] = ["Cyan", "Magenta", "Yellow", "Black"];

/// The channels of a profile, from 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Channels {
    /// Of Cyan, Magenta, Yellow and Black.
    pub(crate) process: [usize; 4],
    /// The others in their order, each with its name; one without a name is no ink's and stays 0, and
    /// so does one whose name another of them has too. Spaces around a name are no part of it.
    pub(crate) further: Vec<(usize, Option<String>)>,
}

/// The channels of the profile of `bytes`: by the names of its tag `clrt` (ICC.1:2022, 9.2.19 and
/// 10.5) where they tell the four of process, else by the colors of its solids. None where neither
/// does: that the first four are CMYK is never assumed.
pub(crate) fn channels(bytes: &[u8]) -> Result<Option<Channels>, ProfileRefused> {
    let refused = |error: ifpdf_icc::Error, other: ProfileRefused| {
        tracing::info!(%error, "the channels of a profile are not read");
        match error.kind {
            ErrorKind::Limit => ProfileRefused::TooLarge,
            _ => other,
        }
    };
    let limits = Limits::default();
    let profile = Profile::from_bytes(bytes, &limits)
        .map_err(|error| refused(error, ProfileRefused::Damaged))?;
    let unlinked = |error| refused(error, ProfileRefused::NoConversion);
    let written = profile.colorants(&limits).map_err(unlinked)?;
    let written: Option<Vec<Option<String>>> = written.map(|names| {
        (names.iter())
            .map(|name| Some(name.trim().to_string()))
            .collect()
    });
    let by_names = written.as_ref().and_then(|names| {
        let names: Vec<Option<&str>> = names.iter().map(Option::as_deref).collect();
        process(&names)
    });
    // The names written in the profile come first, whichever way told the four.
    let (process, names) = match (by_names, written) {
        (Some(process), Some(names)) => (process, names),
        (_, written) => {
            let inks = solids(&profile, &limits).map_err(unlinked)?;
            let inks: Vec<Option<&str>> = inks.into_iter().map(ink).collect();
            let Some(process) = process(&inks) else {
                return Ok(None);
            };
            let names: Vec<Option<String>> = match written {
                Some(names) => names,
                None => inks.iter().map(|ink| ink.map(str::to_string)).collect(),
            };
            (process, names)
        }
    };
    let further: Vec<(usize, Option<String>)> = (names.into_iter().enumerate())
        .filter(|(channel, _)| !process.contains(channel))
        .collect();
    let single = |name: &String| {
        let mut same = (further.iter()).filter(|(_, other)| {
            (other.as_ref()).is_some_and(|other| other.eq_ignore_ascii_case(name))
        });
        same.next().is_some() && same.next().is_none()
    };
    let further = (further.iter())
        .map(|(channel, name)| (*channel, name.clone().filter(single)))
        .collect();
    Ok(Some(Channels { process, further }))
}

/// The channels of the process inks where each is named exactly once, letters' case aside.
fn process(names: &[Option<&str>]) -> Option<[usize; 4]> {
    let mut found = [0; 4];
    for (slot, ink) in found.iter_mut().zip(PROCESS) {
        let mut named = (names.iter().enumerate())
            .filter(|(_, name)| name.is_some_and(|name| name.eq_ignore_ascii_case(ink)))
            .map(|(channel, _)| channel);
        *slot = named.next().filter(|_| named.next().is_none())?;
    }
    Some(found)
}

/// The Lab of each solid, that channel full and the others 0: relative colorimetric, without black
/// point compensation.
fn solids(profile: &Profile, limits: &Limits) -> Result<Vec<[f64; 3]>, ifpdf_icc::Error> {
    let options = Options {
        intent: Intent::RelativeColorimetric,
        black_point_compensation: false,
        precalc: Precalc::Off,
    };
    let lab = Profile::lab_d50();
    let link = Transform::from_inks(profile, &lab, Model::Lab, &options, limits)?;
    let count = profile.channels().map_or(0, usize::from);
    (0..count)
        .map(|solid| {
            let inks: Vec<u16> = (0..count)
                .map(|channel| if channel == solid { u16::MAX } else { 0 })
                .collect();
            let mut words = [0; 3];
            link.apply(&inks, &mut words)?;
            let [l, a, b] = words.map(|word| f64::from(word) / 65535.0);
            Ok([l * 100.0, a * 255.0 - 128.0, b * 255.0 - 128.0])
        })
        .collect()
}

/// The ink whose solid has this Lab. The table is ours, no standard has one: its ground is the solids
/// of 41 print profiles.
fn ink([l, a, b]: [f64; 3]) -> Option<&'static str> {
    if a.hypot(b) < 15.0 {
        return (l < 60.0).then_some("Black");
    }
    match b.atan2(a).to_degrees().rem_euclid(360.0) {
        340.0.. | ..=20.0 => Some("Magenta"),
        45.0..75.0 => Some("Orange"),
        75.0..=110.0 => Some("Yellow"),
        150.0..=200.0 => Some("Green"),
        210.0..=265.0 => Some("Cyan"),
        295.0..=330.0 => Some("Violet"),
        _ => None,
    }
}

/// Which of the plates called `plates`, all those of a tile in their order, is the further channel
/// called `further`: a spot ink of exactly that name, letters' case aside, and of two such the one with
/// the very name, else the first. The colors of the tiles on disk are by this rule and by
/// [`channels`]: a change of either raises [`crate::TILE_FORMAT`].
pub(crate) fn plate_of<'a>(
    plates: impl Iterator<Item = &'a str> + Clone,
    further: &str,
) -> Option<usize> {
    let mut spots = (plates.enumerate())
        .filter(|(_, plate)| !PROCESS.iter().any(|ink| plate.eq_ignore_ascii_case(ink)));
    let very = spots.clone().find(|(_, plate)| *plate == further);
    very.or_else(|| spots.find(|(_, plate)| plate.eq_ignore_ascii_case(further)))
        .map(|(at, _)| at)
}

#[cfg(test)]
mod tests {
    use ifpdf_view_document::testing::{WIDE_INKS, wide_profile};

    use super::*;




    #[test]
    fn the_names_tell_the_channels_and_else_the_colors() {
        let renamed = |names: [&'static str; 6]| {
            let mut inks = WIDE_INKS;
            inks.iter_mut()
                .zip(names)
                .for_each(|(ink, name)| ink.0 = name);
            inks
        };
        let mut two_magentas = WIDE_INKS;
        two_magentas[5].1 = [55.0, 70.0, 5.0];
        // Violet, Black, Cyan, Yellow, Magenta, Varnish.
        let told = |violet: Option<&str>, varnish: Option<&str>| {
            Some(Channels {
                process: [2, 4, 3, 1],
                further: vec![(0, violet.map(Into::into)), (5, varnish.map(Into::into))],
            })
        };
        for (what, inks, named, wanted) in [
            (
                "by the names",
                renamed(["Violet ", "Black", "Cyan", "Yellow", "Magenta", "Varnish"]),
                true,
                told(Some("Violet"), Some("Varnish")),
            ),
            (
                "by the colors",
                WIDE_INKS,
                false,
                told(Some("Violet"), None),
            ),
            (
                "short names",
                renamed(["V", "K", "C", "Y", "M", "O"]),
                true,
                told(Some("V"), Some("O")),
            ),
            ("two magentas", two_magentas, false, None),
            (
                "a further name twice",
                renamed(["Varnish", "Black", "Cyan", "Yellow", "Magenta", "VARNISH"]),
                true,
                told(None, None),
            ),
        ] {
            let read = channels(&wide_profile("Channels", &inks, named));
            assert_eq!(read, Ok(wanted), "{what}");
        }
    }

    /// Check 3. Defects: two plates on one channel, which the engine refuses and the page goes blank;
    /// a spot ink on a channel of process.
    #[test]
    fn a_spot_ink_is_the_channel_of_its_very_name() {
        for (spots, further, wanted) in [
            (&["ORANGE"][..], "Orange", Some(4)),
            (&["ORANGE", "Orange"], "Orange", Some(5)),
            (&["ORANGE", "orange"], "Orange", Some(4)),
            (&["cyan"], "Cyan", None),
            (&["Orange 021"], "Orange", None),
        ] {
            let plates = PROCESS.iter().chain(spots).copied();
            assert_eq!(plate_of(plates, further), wanted, "{spots:?}");
        }
    }
}
