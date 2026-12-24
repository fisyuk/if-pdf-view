//! what the two variables of the compilation name.

use ifpdf_view_updates::Source as _;
use ifpdf_view_updates::built::built;

const OURS: &[[u8; 32]] = &[[1; 32]];
const TRIAL: &str = "0202020202020202020202020202020202020202020202020202020202020202";

#[test]
fn the_two_variables() {
    let real = "public=https://example.org/updates";
    let trial = "trial=http://127.0.0.1:8000";
    let none = None::<(&str, &str, Vec<[u8; 32]>)>;
    let ours = Some(("public", "https://example.org/updates", vec![[1; 32]]));
    for (updates, key, expected) in [
        (None, None, none.clone()),
        (Some(""), Some(""), none.clone()),
        (Some("https://example.org"), None, none.clone()),
        (Some("=https://example.org"), None, none.clone()),
        (Some("Public=https://example.org"), None, none.clone()),
        (Some("public=http://example.org"), Some(TRIAL), none.clone()),
        (Some(real), None, ours.clone()),
        // The trial key is not read for a real address.
        (Some(real), Some(TRIAL), ours),
        // A trial build never falls back on the real keys.
        (Some(trial), None, none.clone()),
        (Some(trial), Some(""), none.clone()),
        (Some(trial), Some("02"), none),
        (
            Some(trial),
            Some(TRIAL),
            Some(("trial", "http://127.0.0.1:8000", vec![[2; 32]])),
        ),
    ] {
        let named = built(updates, key, OURS, |_| String::new());
        let named = named.as_ref().map(|named| {
            let address = named.source.address().unwrap();
            (named.channel, address, named.keys.to_vec())
        });
        assert_eq!(named, expected, "{updates:?} {key:?}");
    }
}
