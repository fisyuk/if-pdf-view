//! The keyboard layout in effect: the place of each key on the US
//! layout by the sign the key types. The systems are read elsewhere; here is the rule alone.
//!
//! A chord is a key by its letter or sign; its place is where that key lies, named by the US layout.
//! Standard's chords are keys, a person's own are stored as places.

use crate::keys::{Chord, Key};

/// The keys a layout moves, each with its sign on the US layout, in the order the rule looks at them.
const SIGNS: [(Key, char); 36] = [
    (Key::Q, 'q'),
    (Key::W, 'w'),
    (Key::E, 'e'),
    (Key::R, 'r'),
    (Key::T, 't'),
    (Key::Y, 'y'),
    (Key::U, 'u'),
    (Key::I, 'i'),
    (Key::O, 'o'),
    (Key::P, 'p'),
    (Key::A, 'a'),
    (Key::S, 's'),
    (Key::D, 'd'),
    (Key::F, 'f'),
    (Key::G, 'g'),
    (Key::H, 'h'),
    (Key::J, 'j'),
    (Key::K, 'k'),
    (Key::L, 'l'),
    (Key::Z, 'z'),
    (Key::X, 'x'),
    (Key::C, 'c'),
    (Key::V, 'v'),
    (Key::B, 'b'),
    (Key::N, 'n'),
    (Key::M, 'm'),
    (Key::Minus, '-'),
    (Key::Equal, '='),
    (Key::BracketLeft, '['),
    (Key::BracketRight, ']'),
    (Key::Comma, ','),
    (Key::Period, '.'),
    (Key::Slash, '/'),
    (Key::Semicolon, ';'),
    (Key::Quote, '\''),
    (Key::Backslash, '\\'),
];

/// A layout with fewer of the 26 letters is of another alphabet: the US one stands for it.
const LETTERS: usize = 13;

/// A place of the keyboard, named by its key on the US layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Spot {
    name: Key,
    /// The sign of the US layout.
    us: char,
    /// The sign it types.
    typed: Option<char>,
    /// The key that lies here.
    key: Key,
    /// Where the key of `name` lies.
    place: Key,
}

/// What the keys type with the same modifiers held, in the order of [`SIGNS`].
#[derive(Clone, Debug, PartialEq, Eq)]
struct Table([Spot; SIGNS.len()]);

impl Table {
    fn us() -> Table {
        Table(SIGNS.map(|(name, us)| Spot {
            name,
            us,
            typed: Some(us),
            key: name,
            place: name,
        }))
    }

    fn read(typed: impl Fn(Key) -> Option<char>) -> Table {
        let signs = SIGNS.map(|(name, _)| {
            let sign = typed(name).filter(|sign| !sign.is_control() && !sign.is_whitespace());
            (name, sign)
        });
        let place_of = |sign: char| signs.iter().find(|(_, typed)| *typed == Some(sign));
        let letters = SIGNS.iter().filter(|(_, sign)| sign.is_alphabetic());
        if letters
            .filter(|(_, sign)| place_of(*sign).is_some())
            .count()
            < LETTERS
        {
            return Table::us();
        }
        // The keys with their places: first those whose sign is typed somewhere.
        let mut lie: Vec<(Key, Key)> = Vec::new();
        for (key, sign) in SIGNS {
            // Zoom In is on the key of `=`, which many layouts print as `+`.
            let looked: &[char] = if sign == '=' { &['=', '+'] } else { &[sign] };
            let found = looked.iter().find_map(|sign| {
                let own = signs.contains(&(key, Some(*sign)));
                own.then_some(key)
                    .or_else(|| place_of(*sign).map(|(place, _)| *place))
            });
            lie.extend(found.map(|place| (key, place)));
        }
        // Another stays, or goes where the one that took its place was, and so on.
        for (key, _) in SIGNS {
            if lie.iter().any(|(one, _)| *one == key) {
                continue;
            }
            let mut at = key;
            while let Some((other, _)) = lie.iter().find(|(_, place)| *place == at) {
                at = *other;
            }
            lie.push((key, at));
        }
        let mut table = Table::us();
        for (spot, (_, sign)) in table.0.iter_mut().zip(signs) {
            spot.typed = sign;
            for (key, place) in &lie {
                if *place == spot.name {
                    spot.key = *key;
                }
                if *key == spot.name {
                    spot.place = *place;
                }
            }
        }
        table
    }

    fn spot(&self, name: Key) -> Option<&Spot> {
        self.0.iter().find(|spot| spot.name == name)
    }

    /// The sign that `key` types, by its place.
    fn sign(&self, key: Key) -> Option<char> {
        self.spot(self.spot(key)?.place)?.typed
    }

    /// The name of `key` by the sign it types, a letter as a capital; where it types none, by that
    /// of the US layout.
    fn name(&self, key: Key) -> Option<String> {
        let sign = self.sign(key).or_else(|| Some(self.spot(key)?.us))?;
        // With a key for `ı`, whose capital is I, the capital of `i` is İ, as Turkish and
        // Azerbaijani type them (SpecialCasing.txt of Unicode).
        if sign == 'i' && self.0.iter().any(|spot| spot.typed == Some('ı')) {
            return Some("İ".to_string());
        }
        let capital = sign.to_uppercase();
        Some(if capital.len() == 1 {
            capital.to_string()
        } else {
            sign.to_string()
        })
    }
}

/// The layout in effect: what the keys type alone, and with Primary held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    alone: Table,
    primary: Table,
}

impl Default for Layout {
    /// The US layout.
    fn default() -> Layout {
        Layout {
            alone: Table::us(),
            primary: Table::us(),
        }
    }
}

impl Layout {
    /// The keys a layout moves, each named by its place on the US layout.
    pub fn keys() -> impl Iterator<Item = Key> {
        SIGNS.into_iter().map(|(key, _)| key)
    }

    /// The layout by what the key at each place types, with Primary held or alone; none for nothing
    /// or for more than one character.
    pub fn read(typed: impl Fn(Key, bool) -> Option<char>) -> Layout {
        Layout {
            alone: Table::read(|key| typed(key, false)),
            primary: Table::read(|key| typed(key, true)),
        }
    }

    fn table(&self, chord: Chord) -> &Table {
        if chord.mods.primary {
            &self.primary
        } else {
            &self.alone
        }
    }

    /// The place of a chord's key.
    pub fn place(&self, chord: Chord) -> Chord {
        let spot = self.table(chord).spot(chord.key);
        Chord::new(chord.mods, spot.map_or(chord.key, |spot| spot.place))
    }

    /// The chord whose key lies at the place `chord` names: the other way of [`Layout::place`].
    pub fn key(&self, chord: Chord) -> Chord {
        let spot = self.table(chord).spot(chord.key);
        Chord::new(chord.mods, spot.map_or(chord.key, |spot| spot.key))
    }

    /// The sign that a chord's key types; none for one that types nothing, and for a key that no
    /// layout moves.
    pub fn sign(&self, chord: Chord) -> Option<char> {
        self.table(chord).sign(chord.key)
    }

    /// The name of a chord's key by the sign it types; none for a key that no layout moves.
    pub fn name(&self, chord: Chord) -> Option<String> {
        self.table(chord).name(chord.key)
    }

    /// Whether a chord's key types the key's own sign: no other one stands for it.
    pub fn is_own(&self, chord: Chord) -> bool {
        let table = self.table(chord);
        (table.spot(chord.key)).is_none_or(|spot| table.sign(chord.key) == Some(spot.us))
    }

    /// What the keys type, in the rule's order, for the log: alone, and with Primary held.
    pub fn signs(&self) -> [String; 2] {
        [&self.alone, &self.primary].map(|table| {
            let signs = (table.0).map(|spot| spot.typed.map_or("none".to_string(), String::from));
            signs.join(" ")
        })
    }
}

/// Layouts for the tests, those of the crates above too.
#[cfg(any(test, feature = "testing"))]
pub mod testing {
    use super::{Layout, SIGNS};

    // What the 36 keys type alone.
    pub const GERMAN: &str =
        "q w e r t z u i o p a s d f g h j k l y x c v b n m ß ´ ü + , . - ö ä #";
    pub const FRENCH: &str =
        "a z e r t y u i o p q s d f g h j k l w x c v b n , ) - ^ $ ; : = m ù `";

    /// The layout whose keys type a table's signs, with Primary held and without.
    pub fn layout(table: &str) -> Layout {
        Layout::read(|key, _| {
            let at = SIGNS.iter().position(|(one, _)| *one == key)?;
            table.split(' ').nth(at)?.chars().next()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{FRENCH, GERMAN, layout};
    use super::{Layout, SIGNS};
    use crate::keys::{Chord, Key, Mods};

    // What the 36 keys type alone.
    const TURKISH: &str = "q w e r t y u ı o p a s d f g h j k l z x c v b n m * - ğ ü ö ç . ş i ,";
    const RUSSIAN: &str =
        "й ц у к е н г ш щ з ф ы в а п р о л д я ч с м и т ь - = х ъ б ю . ж э \\";

    /// the rule on a table of each branch. Defects: a displaced key left on its US place (two
    /// commands on one key), the US names given key by key (two keys of one name), "SS", two keys
    /// called "I".
    #[test]
    fn each_key_has_one_place_and_its_own_name() {
        let alone = |key| Chord::new(Mods::NONE, key);
        for table in [GERMAN, FRENCH, TURKISH, RUSSIAN] {
            let layout = layout(table);
            let mut names = Vec::new();
            for (key, _) in SIGNS {
                for mods in [Mods::NONE, Mods::PRIMARY] {
                    let chord = Chord::new(mods, key);
                    assert_eq!(layout.key(layout.place(chord)), chord, "{table}");
                }
                names.push(layout.name(alone(key)).expect("a name"));
            }
            names.sort();
            names.dedup();
            assert_eq!(names.len(), SIGNS.len(), "{table}: {names:?}");
        }
        let check = |table, key, place, name: &str| {
            let layout = layout(table);
            assert_eq!(layout.place(alone(key)).key, place, "{table}: {key:?}");
            assert_eq!(layout.name(alone(key)).as_deref(), Some(name), "{table}");
        };
        check(GERMAN, Key::Z, Key::Y, "Z");
        check(GERMAN, Key::Equal, Key::BracketRight, "+");
        check(GERMAN, Key::BracketRight, Key::Equal, "´");
        check(GERMAN, Key::Slash, Key::Minus, "ß");
        check(FRENCH, Key::Slash, Key::Minus, ")");
        check(FRENCH, Key::Period, Key::Period, ":");
        check(FRENCH, Key::M, Key::Semicolon, "M");
        check(TURKISH, Key::I, Key::Quote, "İ");
        check(TURKISH, Key::Quote, Key::I, "I");
        assert_eq!(layout(RUSSIAN), Layout::default());
    }
}
