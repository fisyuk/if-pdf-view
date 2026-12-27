//! The names of a drawing: its layers, line types and blocks.
//!

use std::borrow::Cow;
use std::hash::{Hash, Hasher};

use encoding_rs::{
    BIG5, EUC_KR, Encoding, GBK, IBM866, ISO_8859_2, ISO_8859_3, ISO_8859_4, ISO_8859_5,
    ISO_8859_6, ISO_8859_7, ISO_8859_8, MACINTOSH, SHIFT_JIS, WINDOWS_874, WINDOWS_1250,
    WINDOWS_1251, WINDOWS_1252, WINDOWS_1253, WINDOWS_1254, WINDOWS_1255, WINDOWS_1256,
    WINDOWS_1257, WINDOWS_1258,
};

use crate::dos;

/// The code page of a drawing.
#[derive(Clone, Copy)]
pub(crate) enum Page {
    Known(&'static Encoding),
    /// The characters of the bytes from 80 on, 0 for a byte with none; those below are ASCII.
    Dos(&'static [u16; 128]),
}

impl Page {
    /// The text of `bytes`; none where a byte of them has no character.
    fn decode(self, bytes: &[u8]) -> Option<Cow<'_, str>> {
        match self {
            Page::Known(page) => page.decode_without_bom_handling_and_without_replacement(bytes),
            Page::Dos(high) => (bytes.iter())
                .map(|&byte| match byte.checked_sub(128) {
                    None => Some(char::from(byte)),
                    Some(place) => match high.get(usize::from(place))? {
                        0 => None,
                        &unit => char::from_u32(u32::from(unit)),
                    },
                })
                .collect(),
        }
    }
}

/// The page a `$DWGCODEPAGE` names, in any letter case; none for one with no table here, such as
/// Johab. ISO 8859-1 and 8859-9 are read by the Windows pages that differ from them in the control
/// characters 80 to 9F alone.
pub(crate) fn code_page(name: &str) -> Option<Page> {
    let dos = match name.to_ascii_uppercase().as_str() {
        "DOS437" => &dos::DOS437,
        "DOS850" => &dos::DOS850,
        "DOS852" => &dos::DOS852,
        "DOS855" => &dos::DOS855,
        "DOS857" => &dos::DOS857,
        "DOS860" => &dos::DOS860,
        "DOS861" => &dos::DOS861,
        "DOS863" => &dos::DOS863,
        "DOS864" => &dos::DOS864,
        "DOS865" => &dos::DOS865,
        "DOS869" => &dos::DOS869,
        _ => return known(name).map(Page::Known),
    };
    Some(Page::Dos(dos))
}

/// The page of `encoding_rs` that [`code_page`] names.
fn known(name: &str) -> Option<&'static Encoding> {
    Some(match name.to_ascii_uppercase().as_str() {
        "ANSI_874" => WINDOWS_874,
        "ANSI_932" => SHIFT_JIS,
        "ANSI_936" => GBK,
        "ANSI_949" => EUC_KR,
        "ANSI_950" => BIG5,
        "ANSI_1250" => WINDOWS_1250,
        "ANSI_1251" => WINDOWS_1251,
        "ANSI_1252" | "ISO8859_1" => WINDOWS_1252,
        "ANSI_1253" => WINDOWS_1253,
        "ANSI_1254" | "ISO8859_9" => WINDOWS_1254,
        "ANSI_1255" => WINDOWS_1255,
        "ANSI_1256" => WINDOWS_1256,
        "ANSI_1257" => WINDOWS_1257,
        "ANSI_1258" => WINDOWS_1258,
        "DOS866" => IBM866,
        "DOS932" => SHIFT_JIS,
        "GB2312" => GBK,
        "KSC5601" => EUC_KR,
        "BIG5" => BIG5,
        "MAC-ROMAN" => MACINTOSH,
        "ISO8859_2" => ISO_8859_2,
        "ISO8859_3" => ISO_8859_3,
        "ISO8859_4" => ISO_8859_4,
        "ISO8859_5" => ISO_8859_5,
        "ISO8859_6" => ISO_8859_6,
        "ISO8859_7" => ISO_8859_7,
        "ISO8859_8" => ISO_8859_8,
        _ => return None,
    })
}

/// The bytes of a file as text: UTF-8 when they are valid, whatever the page; else by the page;
/// none with no page, or where it does not decode them whole.
pub(crate) fn decoded(bytes: &[u8], page: Option<Page>) -> Option<String> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text.to_string()),
        Err(_) => page?.decode(bytes).map(Cow::into_owned),
    }
}

/// Each byte as the character of the same number, so that two broken names stay two.
pub(crate) fn by_byte(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

/// The bytes of a file as text: [`decoded`], else [`by_byte`].
pub(crate) fn read(bytes: &[u8], page: Option<Page>) -> String {
    decoded(bytes, page).unwrap_or_else(|| by_byte(bytes))
}

/// A name from its bytes in the file, as the reader gives it: UTF-8 when they are valid, else by
/// `code_page`, a value of `$DWGCODEPAGE`, where it decodes them whole; with none, one not known, or
/// where it does not, each byte is the character of the same number. With the drawing's own
/// [`code_page`] it is the name in [`groups`], [`layers`] and [`notes`].
///
/// `bytes` are the value as the reader has it, without the ASCII white space around it: its line
/// without the end, or in a binary file its bytes before the NUL. The escapes stay as written;
/// [`readable`] decodes them.
///
/// [`code_page`]: crate::DxfDrawing::code_page
/// [`groups`]: crate::DxfDrawing::groups
/// [`layers`]: crate::DxfDrawing::layers
/// [`notes`]: crate::DxfDrawing::notes
pub fn name_of(bytes: &[u8], code_page: Option<&str>) -> String {
    read(bytes, code_page.and_then(self::code_page))
}

/// A name as the reader looks for it, by its text ([`Text`]) or by its number. The reader compares
/// names by it alone, in its maps and in its lists, and where letter case does not matter by
/// [`folded`]: a test counts these comparisons, and a search of a name that is a walk of a list
/// shows there. A comparison of the texts themselves, such as by `eq_ignore_ascii_case`, would not
/// be seen.
#[derive(Debug, Clone, Copy, Eq)]
pub(crate) struct Key<T>(pub(crate) T);

/// A name by its text, its own or borrowed: a borrowed one finds it without a copy.
pub(crate) type Text<'a> = Key<Cow<'a, str>>;

#[cfg(test)]
thread_local! {
    /// The comparisons of [`Key`]s made on this thread.
    pub(crate) static COMPARED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl<T: PartialEq> PartialEq for Key<T> {
    fn eq(&self, other: &Self) -> bool {
        #[cfg(test)]
        COMPARED.set(COMPARED.get() + 1);
        self.0 == other.0
    }
}

impl<T: Hash> Hash for Key<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

impl Text<'_> {
    /// The same name, borrowed.
    pub(crate) fn borrowed(&self) -> Text<'_> {
        key(&self.0)
    }

    /// The same name with a text of its own.
    pub(crate) fn owned(self) -> Text<'static> {
        Key(Cow::Owned(self.0.into_owned()))
    }
}

/// The key of a name.
pub(crate) fn key(name: &str) -> Text<'_> {
    Key(Cow::Borrowed(name))
}

/// The key of a name whose ASCII letter case does not matter: the name in capitals.
pub(crate) fn folded(name: &str) -> Text<'_> {
    if name.bytes().any(|b| b.is_ascii_lowercase()) {
        Key(Cow::Owned(name.to_ascii_uppercase()))
    } else {
        key(name)
    }
}

/// A name as a person reads it, its escapes decoded. The names in [`groups`], [`layers`] and
/// [`notes`] keep their escapes as written: search by those, show what this gives.
///
/// The escapes are `\U+XXXX`, one UTF-16 unit, and `\M+nXXXX`, the two bytes of a character in the
/// page `n` names. An escape cut short, one its page does not decode to one character, and one of a
/// control character, which would break a row of a list, stay as written.
///
/// [`groups`]: crate::DxfDrawing::groups
/// [`layers`]: crate::DxfDrawing::layers
/// [`notes`]: crate::DxfDrawing::notes
pub fn readable(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut rest = name;
    while let Some((before, after)) = rest.split_once('\\') {
        out.push_str(before);
        let (character, after) = escape(after).unwrap_or(('\\', after));
        out.push(character);
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The character an escape gives, `text` what stands after its `\`, and the rest.
pub(crate) fn escape(text: &str) -> Option<(char, &str)> {
    match text.split_at_checked(2)? {
        ("U+", escape) => unicode(escape),
        ("M+", escape) => of_page(escape),
        _ => None,
    }
}

/// The character at the start of `text`, which stood after `\U+`, and the rest: of two escapes that
/// are the halves of one, that one; a half alone is U+FFFD.
fn unicode(text: &str) -> Option<(char, &str)> {
    let (unit, rest) = unit(text)?;
    let whole = (rest.strip_prefix("\\U+").and_then(self::unit)).and_then(|(low, rest)| {
        let character = char::decode_utf16([unit, low]).next()?.ok()?;
        (character.len_utf16() == 2).then_some((character, rest))
    });
    let one = char::from_u32(u32::from(unit)).unwrap_or(char::REPLACEMENT_CHARACTER);
    let (character, rest) = whole.unwrap_or((one, rest));
    (!character.is_control()).then_some((character, rest))
}

/// The character at the start of `text`, which stood after `\M+`, and the rest: a digit for the
/// page, whatever the drawing's own is, and two bytes of it. 4 is Johab, which has no table here.
fn of_page(text: &str) -> Option<(char, &str)> {
    let (digit, rest) = text.split_at_checked(1)?;
    let page = match digit {
        "1" => SHIFT_JIS,
        "2" => BIG5,
        "3" => EUC_KR,
        "5" => GBK,
        _ => return None,
    };
    let (pair, rest) = unit(rest)?;
    let bytes = pair.to_be_bytes();
    let decoded = page.decode_without_bom_handling_and_without_replacement(&bytes)?;
    let mut characters = decoded.chars();
    match (characters.next(), characters.next()) {
        (Some(character), None) => Some((character, rest)),
        _ => None,
    }
}

/// Four hexadecimal digits at the start of `text`, and the rest.
fn unit(text: &str) -> Option<(u16, &str)> {
    let (digits, rest) = text.split_at_checked(4)?;
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some((u16::from_str_radix(digits, 16).ok()?, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same two bytes by each name of a page: no two pages read them alike. The characters are
    /// those of another program's codecs.
    #[test]
    fn each_code_page_is_its_own() {
        for (names, expected) in [
            (&["ANSI_874"][..], "\u{0E20}\u{0E30}"),
            (&["ANSI_932", "DOS932"], "\u{FF80}\u{FF90}"),
            (&["ANSI_936", "GB2312"], "\u{4F6C}"),
            (&["ANSI_949", "KSC5601"], "\u{C77D}"),
            (&["ANSI_950", "BIG5"], "\u{6A97}"),
            (&["ANSI_1250"], "\u{0154}\u{0110}"),
            (&["ANSI_1251"], "\u{0410}\u{0420}"),
            (&["ANSI_1252", "iso8859_1"], "\u{00C0}\u{00D0}"),
            (&["ANSI_1253"], "\u{0390}\u{03A0}"),
            (&["ANSI_1254", "iso8859_9"], "\u{00C0}\u{011E}"),
            (&["ANSI_1255"], "\u{05B0}\u{05C0}"),
            (&["ANSI_1256"], "\u{06C1}\u{0630}"),
            (&["ANSI_1257"], "\u{0104}\u{0160}"),
            (&["ANSI_1258"], "\u{00C0}\u{0110}"),
            (&["DOS866"], "\u{2514}\u{2568}"),
            (&["MAC-ROMAN"], "\u{00BF}\u{2013}"),
        ] {
            for name in names {
                let page = code_page(name);
                assert!(page.is_some(), "{name}");
                assert_eq!(read(b"\xC0\xD0", page), expected, "{name}");
            }
        }
        // Bytes that each of these pages alone reads so, by Unicode's tables: of the
        // DOS pages all by the same three, of ISO 8859 each by one of its own.
        const DOS: &[u8] = &[0x8B, 0x9D, 0x9E];
        for (name, bytes, expected) in [
            ("dos437", DOS, "\u{00EF}\u{00A5}\u{20A7}"),
            ("dos850", DOS, "\u{00EF}\u{00D8}\u{00D7}"),
            ("dos852", DOS, "\u{0151}\u{0141}\u{00D7}"),
            ("dos855", DOS, "\u{0406}\u{042E}\u{044A}"),
            ("dos857", DOS, "\u{00EF}\u{00D8}\u{015E}"),
            ("dos860", DOS, "\u{00CD}\u{00D9}\u{20A7}"),
            ("dos861", DOS, "\u{00D0}\u{00D8}\u{20A7}"),
            ("dos863", DOS, "\u{00EF}\u{00D9}\u{00DB}"),
            ("dos864", DOS, "\u{2534}\u{FEFB}\u{FEFC}"),
            ("dos865", DOS, "\u{00EF}\u{00D8}\u{20A7}"),
            ("dos869", DOS, "\u{2018}\u{03AD}\u{03AE}"),
            ("iso8859_2", b"\xA5", "\u{013D}"),
            ("iso8859_3", b"\xA1", "\u{0126}"),
            ("iso8859_4", b"\xA2", "\u{0138}"),
            ("iso8859_5", b"\xA1", "\u{0401}"),
            ("iso8859_6", b"\xD7", "\u{0637}"),
            ("iso8859_7", b"\xA1", "\u{2018}"),
            ("iso8859_8", b"\xDF", "\u{2017}"),
        ] {
            assert_eq!(read(bytes, code_page(name)), expected, "{name}");
        }
        // Its first letters are the bytes of a byte order mark.
        assert_eq!(read(b"\xFF\xFE\xE6\xE7", code_page("ANSI_1251")), "яюжз");
    }

    /// Each escape alone and between other signs. The characters of the pages are those of another
    /// program's codecs.
    #[test]
    fn escapes_are_decoded() {
        for (written, read) in [
            (r"\U+0416", "\u{0416}"),
            (r"\U+D83D\U+DE00", "\u{1F600}"),
            (r"\U+D83Dz", "\u{FFFD}z"),
            (r"\M+182A0", "\u{3042}"),
            (r"\M+2A4A4", "\u{4E2D}"),
            (r"\M+3B0A1", "\u{AC00}"),
            (r"\M+5BCFE\M+5BAC5", "\u{4EF6}\u{53F7}"),
            // As written: cut short, Johab, a control character.
            (r"\U+041", r"\U+041"),
            (r"\M+5BC", r"\M+5BC"),
            (r"\M+48861", r"\M+48861"),
            (r"\U+000A", r"\U+000A"),
            (r"\M+1000A", r"\M+1000A"),
        ] {
            assert_eq!(readable(written), read, "{written}");
            let between = |name: &str| format!("\\Я{name}ю\\");
            assert_eq!(readable(&between(written)), between(read), "{written}");
        }
    }
}
