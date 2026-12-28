//! A key set's file: files that are no sets, and pieces out of bounds.

use serde_json::{Value, json};

use super::{FILE_BYTES, KeyFile, Refused, read, write};

/// A file of `keys`, with what `over` changes; `null` takes a field out.
fn file(keys: Value, over: Value) -> Vec<u8> {
    let mut file = json!({ "format": "ifpdf-view-keys", "version": 1, "name": "Mine" });
    file["keys"] = keys;
    for (name, value) in over.as_object().expect("the fields") {
        match value {
            Value::Null => _ = file.as_object_mut().expect("a file").remove(name),
            value => file[name] = value.clone(),
        }
    }
    file.to_string().into_bytes()
}

#[test]
fn files_that_are_no_sets() {
    let spaced = |bytes: usize| {
        let mut text = file(json!([]), json!({}));
        text.resize(bytes, b' ');
        text
    };
    let many = |count: usize| {
        let entries: Vec<Value> = (0..count)
            .map(|n| json!({ "tool": n.to_string(), "keys": "" }))
            .collect();
        file(json!(entries), json!({}))
    };
    let form = Err(Refused::Form);
    for (what, bytes, code) in [
        ("no JSON", b"keys".to_vec(), form),
        ("a list", b"[1]".to_vec(), form),
        (
            "another kind",
            file(json!([]), json!({ "format": "x" })),
            form,
        ),
        ("version 0", file(json!([]), json!({ "version": 0 })), form),
        (
            "no version",
            file(json!([]), json!({ "version": null })),
            form,
        ),
        ("half", file(json!([]), json!({ "version": 1.5 })), form),
        ("no list", file(json!({ "tool": "H" }), json!({})), form),
        (
            "a newer one",
            file(json!({ "tools": 7 }), json!({ "version": 2 })),
            Err(Refused::Newer),
        ),
        ("the most bytes", spaced(FILE_BYTES), Ok(0)),
        ("a byte over", spaced(FILE_BYTES + 1), Err(Refused::Large)),
        ("the most entries", many(1000), Ok(1000)),
        ("an entry over", many(1001), Err(Refused::Large)),
    ] {
        assert_eq!(read(&bytes).map(|set| set.keys.len()), code, "{what}");
    }
}

#[test]
fn pieces_out_of_bounds() {
    let long = "x".repeat(1100);
    let given = json!([
        { "tool": "a", "keys": "H" },
        { "tool": "b", "keys": "J", "run": "rm" },
        { "command": "c", "settings": { "text": long }, "keys": "K" },
        7,
        { "tool": "d" },
        { "tool": "a", "keys": "L" },
    ]);
    let kept = json!([{ "tool": "b", "keys": "J" }, { "tool": "a", "keys": "L" }]);
    let set = read(&file(given, json!({}))).expect("a set");
    assert_eq!((json!(set.keys), set.dropped), (kept, 3));

    let name = |name: Value| {
        let set = read(&file(json!([]), json!({ "name": name }))).expect("a set");
        set.name
    };
    let turned = format!(" \u{202E}A\u{7}\n  \u{2066}b\u{200F} {}", "x".repeat(200));
    let cleaned = format!("A b {}", "x".repeat(60));
    assert_eq!(name(json!(turned)), Some(cleaned));
    for none in [json!("\u{1} \u{61C}"), json!(5), Value::Null] {
        assert_eq!(name(none), None);
    }

    let mut marked = b"\xEF\xBB\xBF".to_vec();
    marked.extend(file(json!([]), json!({ "later": true })));
    let empty = KeyFile {
        name: Some("Mine".to_string()),
        keys: Vec::new(),
        dropped: 0,
    };
    assert_eq!(read(&marked), Ok(empty));
}

/// The example of the format's description is read whole and written to the same JSON.
#[test]
fn the_example_of_the_description() {
    let text = include_str!("KEY_SETS.md");
    let example = (text.split_once("```json"))
        .and_then(|(_, rest)| rest.split_once("```"))
        .map(|(example, _)| example)
        .expect("the example");
    let set = read(example.as_bytes()).expect("a set");
    assert_eq!(set.dropped, 0);
    let written = write(&set.name.expect("its name"), &set.keys);
    let json = |text: &str| serde_json::from_str::<Value>(text).expect("JSON");
    assert_eq!(json(&written), json(example));
}
