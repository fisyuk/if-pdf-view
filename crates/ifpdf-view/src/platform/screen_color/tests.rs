use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

use ifpdf_view_drawing::screen_testing;

use super::{
    Applied, Converts, EVERY, Reader, ScreenColor, ScreenProfile, linux, macos, of, windows,
};

const SYSTEM: Converts = Converts::System { hdr: false };
const HDR: Converts = Converts::System { hdr: true };

/// who converts, by what each system answers. Defect: a conversion
/// made twice, where the system's own is taken for nobody's.
#[test]
fn the_state_by_the_answers_of_each_system() {
    // The numbers of `DXGI_COLOR_SPACE_TYPE`: 0 is sRGB, 12 PQ.
    // The call for the default profile gave one, none, or no answer; the first two rows are trial 3's.
    let (given, none) = (Some(true), Some(false));
    for (remote, build, space, given, converts) in [
        (false, 19044, Some(0), none, Converts::Nobody),
        (false, 19044, Some(0), given, Converts::Nobody),
        (false, 19044, Some(0), None, Converts::Unknown),
        (false, 19045, Some(12), given, HDR),
        (false, 22620, Some(0), none, Converts::Nobody),
        (false, 22621, Some(0), none, Converts::Unknown),
        (false, 22621, Some(0), given, Converts::Nobody),
        (false, 22621, Some(12), none, HDR),
        (false, 22621, Some(12), given, HDR),
        (false, 19045, None, given, Converts::Unknown),
        (true, 19045, Some(0), given, Converts::Unknown),
    ] {
        let answer = windows::Answer {
            remote,
            build,
            space,
            given,
        };
        assert_eq!(windows::choice(answer), converts, "{answer:?}");
    }

    // The numbers of the color protocol: the primaries 1 sRGB, 6 BT.2020; the curves 2 gamma 2.2,
    // 9 sRGB, 11 PQ, 13 HLG. The first row is what trial 6 read on GNOME; the third the same session in a
    // sandbox without the color service (trial 7).
    let plain = (Some(1), Some(2));
    for (described, (primaries, curve), desktop, device, converts) in [
        (true, plain, "ubuntu:GNOME", true, Converts::Nobody),
        (true, (Some(1), Some(9)), "GNOME", true, Converts::Nobody),
        (true, plain, "GNOME", false, Converts::Unknown),
        (true, plain, "Budgie:GNOME", true, Converts::Unknown),
        (true, plain, "KDE", true, Converts::Unknown),
        (true, plain, "", true, Converts::Unknown),
        (true, (Some(6), Some(11)), "GNOME", true, HDR),
        (true, (Some(6), Some(2)), "GNOME", true, SYSTEM),
        (true, (Some(1), Some(13)), "GNOME", true, SYSTEM),
        (true, (None, Some(2)), "GNOME", true, SYSTEM),
        (true, (None, None), "KDE", false, SYSTEM),
        (false, (None, None), "GNOME", true, Converts::Unknown),
    ] {
        let answer = linux::Answer {
            described,
            primaries,
            curve,
            desktop,
            device,
        };
        assert_eq!(linux::choice(answer), converts, "{answer:?}");
    }

    let files = |factory: &[&str], custom: &[&str]| macos::Files {
        factory: factory.iter().map(ToString::to_string).collect(),
        custom: custom.iter().map(ToString::to_string).collect(),
    };
    for (bytes, files, state) in [
        (true, Some(files(&["/f.icc"], &[])), (SYSTEM, true)),
        (true, Some(files(&["/f.icc"], &["/f.icc"])), (SYSTEM, true)),
        (
            true,
            Some(files(&["/f.icc"], &["/own.icc"])),
            (SYSTEM, false),
        ),
        (true, None, (SYSTEM, false)),
        (false, None, (Converts::Unknown, false)),
    ] {
        let answer = macos::Answer {
            bytes,
            files: files.as_ref(),
        };
        assert_eq!(macos::choice(answer), state, "{answer:?}");
    }
}

/// A profile of `class` and `space` with the one tag `desc`.
fn icc(class: &[u8; 4], space: &[u8; 4], desc: &[u8]) -> Vec<u8> {
    tagged(class, space, &[(b"desc", desc)])
}

/// A profile of `class` and `space` with `tags`.
fn tagged(class: &[u8; 4], space: &[u8; 4], tags: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut bytes = vec![0; 128];
    bytes[12..16].copy_from_slice(class);
    bytes[16..20].copy_from_slice(space);
    bytes.extend((tags.len() as u32).to_be_bytes());
    let mut at = 132 + 12 * tags.len();
    for (name, data) in tags {
        bytes.extend(*name);
        bytes.extend((at as u32).to_be_bytes());
        bytes.extend((data.len() as u32).to_be_bytes());
        at += data.len();
    }
    for (_, data) in tags {
        bytes.extend(*data);
    }
    let size = (bytes.len() as u32).to_be_bytes();
    bytes[..4].copy_from_slice(&size);
    bytes
}

/// A name as version 2 writes it: its length with the zero at its end, then the text.
fn version_2(name: &str) -> Vec<u8> {
    let mut tag = b"desc\0\0\0\0".to_vec();
    tag.extend((name.len() as u32 + 1).to_be_bytes());
    tag.extend(name.as_bytes());
    // The zero, then the empty Unicode and Macintosh parts of the type.
    tag.extend([0; 79]);
    tag
}

/// Names as version 4 writes them, by language.
fn version_4(names: &[(&[u8; 4], &str)]) -> Vec<u8> {
    let mut tag = b"mluc\0\0\0\0".to_vec();
    tag.extend((names.len() as u32).to_be_bytes());
    tag.extend(12_u32.to_be_bytes());
    let mut texts = Vec::new();
    for (language, name) in names {
        let text: Vec<u8> = name.encode_utf16().flat_map(u16::to_be_bytes).collect();
        tag.extend(*language);
        tag.extend((text.len() as u32).to_be_bytes());
        tag.extend((16 + 12 * names.len() as u32 + texts.len() as u32).to_be_bytes());
        texts.extend(text);
    }
    tag.extend(texts);
    tag
}

/// A display's name in Russian, from its code points.
const RUSSIAN: &str = "\u{426}\u{432}\u{435}\u{442}\u{43d}\u{43e}\u{439} \u{416}\u{41a}";

/// the name of a profile in both forms, and what is not a display's profile. Defects: a wrong offset
/// in either form, and a profile that would turn the window into nonsense.
#[test]
fn a_display_s_profile_is_read_and_another_is_not() {
    let read = |bytes: Vec<u8>, language: &str| {
        super::profile(bytes, language, Some("file"), false).map(|profile| profile.name)
    };
    let two = version_4(&[(b"enUS", "Color LCD"), (b"ruRU", RUSSIAN)]);
    let foreign = version_4(&[(b"deDE", "Farb-LCD"), (b"frFR", "LCD couleur")]);
    let long = "n".repeat(50);
    let cut = format!("{}…", "n".repeat(39));
    for (tag, language, name) in [
        (version_2("DELL U2412M"), "ru", "DELL U2412M"),
        (two.clone(), "ru", RUSSIAN),
        (two.clone(), "en", "Color LCD"),
        (two.clone(), "de", "Color LCD"),
        (foreign, "ru", "Farb-LCD"),
        (version_2("a\u{7}b\n"), "en", "ab"),
        (version_2(&long), "en", &cut),
        // Without a name of its own the file's: an empty one, a tag cut short, another type.
        (version_2(""), "en", "file"),
        (two[..60].to_vec(), "ru", "file"),
        (b"XYZ \0\0\0\0".to_vec(), "en", "file"),
    ] {
        let read = read(icc(b"mntr", b"RGB ", &tag), language);
        assert_eq!(read.as_deref(), Ok(name), "{language}");
    }
    // What macOS makes: the telling name is in `dscm`.
    let made = [(b"desc", version_2("Display")), (b"dscm", two.clone())];
    let tags = made.each_ref().map(|(name, data)| (*name, data.as_slice()));
    let made = read(tagged(b"mntr", b"RGB ", &tags), "ru");
    assert_eq!(made.as_deref(), Ok(RUSSIAN));
    let name = version_2("A profile");
    let mut short = icc(b"mntr", b"RGB ", &name);
    short.pop();
    for bytes in [
        icc(b"mntr", b"CMYK", &name),
        icc(b"prtr", b"RGB ", &name),
        short,
        vec![0; 20],
    ] {
        assert!(read(bytes, "en").is_err());
    }
}

/// the reader tells only a change, and any number of asks during a look is one more look; the one
/// message with a profile says what became of it. Defects: a redraw of every window at each focus, a
/// yellow line for good on a display at sRGB, and one at every start until the table is there.
#[test]
fn only_a_change_is_told_and_asks_during_a_look_are_one() {
    const LONG: Duration = Duration::from_secs(60);
    let answer = |bytes: Vec<u8>, applied: Option<Applied>| {
        vec![ScreenColor {
            display: EVERY.to_string(),
            converts: Converts::Nobody,
            profile: Some(ScreenProfile {
                hash: [bytes.len() as u8; 32],
                bytes: bytes.into(),
                name: "One".to_string(),
                made: false,
            }),
            unread: None,
            refused: None,
            applied,
        }]
    };
    // A display at sRGB, and bytes the engine takes for no profile.
    let one = |applied| answer(screen_testing::srgb(), applied);
    let two = |applied| answer(vec![7; 40], applied);
    let reader = Reader::new("en");
    let (began, begins) = channel();
    let (answers, answered) = channel();
    let (told, tells) = channel();
    let own = reader.clone();
    std::thread::spawn(move || {
        own.run(
            |language| {
                let _ = began.send(language.to_string());
                // Its thread stays here once the test is over.
                answered.recv().unwrap_or_else(|_| {
                    loop {
                        std::thread::park();
                    }
                })
            },
            move |colors| drop(told.send(colors)),
        )
    });
    // The first look, three asks during it.
    assert_eq!(begins.recv_timeout(LONG).as_deref(), Ok("en"));
    for _ in 0..3 {
        reader.look();
    }
    answers.send(one(None)).expect("the reader runs");
    let first = tells.recv_timeout(LONG).expect("the first is told");
    assert_eq!(first, one(Some(Applied::AsIs)));
    assert!(first[0].told("").applied, "right as it is");
    // One look for the three, which finds nothing new.
    assert_eq!(begins.recv_timeout(LONG).as_deref(), Ok("en"));
    answers.send(one(None)).expect("the reader runs");
    let none = begins.recv_timeout(Duration::from_millis(200));
    assert_eq!(none, Err(RecvTimeoutError::Timeout), "a look nobody asked");
    // The language of the interface asks for a look where it is another one.
    reader.speak("en");
    reader.speak("ru");
    assert_eq!(begins.recv_timeout(LONG).as_deref(), Ok("ru"));
    answers.send(two(None)).expect("the reader runs");
    let second = tells.recv_timeout(LONG).expect("a change is told");
    let refused = two(Some(Applied::Refused));
    assert_eq!(second, refused, "the equal look between was told");
    assert!(!second[0].told("").applied);
    assert_eq!(of(&second, "any"), second.first());
}
