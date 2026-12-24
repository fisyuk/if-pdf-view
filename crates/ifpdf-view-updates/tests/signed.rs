//! a signed text is taken whole or not at all.

mod common;

use common::{ASKED, KEY, description, public, sign, sign_as};
use ifpdf_view_updates::signed::read;
use ifpdf_view_updates::{Description, Error, Signed};
use serde_json::{Value, json};

fn read_ours(text: &[u8]) -> Result<Signed, Error> {
    read(text, &[public(KEY)], &ASKED)
}

/// The JSON of a good description with `name` set to `value`.
fn json_with(name: &str, value: Value) -> Vec<u8> {
    let mut json = serde_json::to_value(description("0.2.0", 120, b"package")).unwrap();
    json[name] = value;
    serde_json::to_vec(&json).unwrap()
}

fn answer(result: Result<Signed, Error>) -> String {
    match result {
        Err(Error::Answer(text)) => text,
        other => panic!("an answer of no use was expected: {other:?}"),
    }
}

#[test]
fn a_text_signed_by_any_trusted_key_is_read() {
    let ours: Description = description("0.2.0", 120, b"package");
    let text = sign(KEY, &serde_json::to_vec(&ours).unwrap());
    assert_eq!(*read_ours(&text).unwrap(), ours);
    let spare = [public([9; 32]), public(KEY)];
    assert_eq!(*read(&text, &spare, &ASKED).unwrap(), ours);
    assert_eq!(read(&text, &[], &ASKED), Err(Error::Signature));
}

/// Bytes nobody signed are refused as that, before anything of them is parsed: the changed
/// description here is no JSON any more, and the reason is still the signature.
#[test]
fn a_text_nobody_of_ours_signed() {
    let json = json_with("day", json!("2026-12-22"));
    let good = sign(KEY, &json);
    let mut changed = good.clone();
    *changed.last_mut().unwrap() = b'!';
    let mut signature = good.clone();
    let digit = &mut signature["ifpdf-view-update 1 ".len()];
    *digit = if *digit == b'0' { b'1' } else { b'0' };
    for (what, text) in [
        ("a byte of the description", changed),
        ("a digit of the signature", signature),
        ("another key", sign([8; 32], &json)),
        ("no prefix", sign_as(KEY, b"", &json)),
    ] {
        assert_eq!(read_ours(&text), Err(Error::Signature), "{what}");
    }
}

/// The two programs that share the keys: a right signature by a right key over the other
/// program's description is refused.
#[test]
fn another_product_with_a_right_signature() {
    let text = sign(KEY, &json_with("product", json!("another-program")));
    assert!(answer(read_ours(&text)).contains("product"));
}

#[test]
fn another_channel_system_or_form() {
    let text = sign(KEY, &json_with("channel", json!("public")));
    assert!(answer(read_ours(&text)).contains("channel"));
    let text = sign(KEY, &json_with("system", json!("windows-x64")));
    assert!(answer(read_ours(&text)).contains("system"));
    // A newer form may lack every field of this one.
    let text = sign(KEY, br#"{"format": 2}"#);
    assert_eq!(read_ours(&text), Err(Error::Format(2)));
}

#[test]
fn an_unknown_field_is_passed_over() {
    let text = sign(KEY, &json_with("later", json!({ "a": 1 })));
    assert_eq!(read_ours(&text).unwrap().number, 120);
}

/// A file's place is under the source's origin, and its name one that any disk takes.
#[test]
fn a_path_outside_the_rules() {
    for path in [
        "../View.dmg",
        "a/../View.dmg",
        "/View.dmg",
        "https://example.org/View.dmg",
        "a//View.dmg",
        "a\\View.dmg",
        "a/View.dmg/",
        "a/..",
        "",
    ] {
        let file = json!({ "path": path, "size": 7, "sha256": "0".repeat(64) });
        let text = sign(KEY, &json_with("file", file));
        assert!(answer(read_ours(&text)).contains("path"), "{path:?}");
    }
}
