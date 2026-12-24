//! The sizes given to the gauge by the extensions that hold them:
//! how a [`SizeValue`] is written, and which of the given ones is meant by an id.

use ifpdf_view_extension::{GivenSize, SizeTable, SizeValue, Text};

/// The size in effect, millimeters, not rounded.
pub(crate) fn mm(size: SizeValue) -> f64 {
    match size {
        SizeValue::Mm(mm) => mm,
        SizeValue::Sixteenths(n) => f64::from(n) * 25.4 / 16.0,
    }
}

/// Sixteenths as a reduced fraction, "1/16", "3/16", "1/2"; `None` for millimeters.
pub(crate) fn fraction(size: SizeValue) -> Option<String> {
    let SizeValue::Sixteenths(n) = size else {
        return None;
    };
    let common = gcd(n, 16).max(1);
    Some(format!("{}/{}", n / common, 16 / common))
}

/// Sixteenths in millimeters with two decimals, counted in whole hundredths so that a half goes up.
///
pub(crate) fn hundredths(size: SizeValue) -> Option<String> {
    let SizeValue::Sixteenths(n) = size else {
        return None;
    };
    let hundredths = (u64::from(n) * 15_875 + 50) / 100;
    Some(format!("{}.{:02}", hundredths / 100, hundredths % 100))
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// The given size `id`.
pub(crate) fn given<'t>(tables: &'t [SizeTable], id: &str) -> Option<&'t GivenSize> {
    (tables.iter())
        .flat_map(|table| &table.tabs)
        .flat_map(|tab| &tab.rows)
        .find(|size| size.id == id)
}

/// The message `id` with `args`.
pub(crate) fn message(id: &str, args: Vec<(&'static str, String)>) -> Text {
    Text::message(id, args)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// n · 25.4 / 16 mm, the fraction reduced, the hundredths
    /// counted whole.
    #[test]
    fn sixteenths_as_shown() {
        let shown = [1, 2, 3, 4, 8].map(|n| {
            let size = SizeValue::Sixteenths(n);
            (fraction(size).unwrap(), hundredths(size).unwrap())
        });
        let expected = [
            ("1/16", "1.59"),
            ("1/8", "3.18"),
            ("3/16", "4.76"),
            ("1/4", "6.35"),
            ("1/2", "12.70"),
        ]
        .map(|(a, b)| (a.to_string(), b.to_string()));
        assert_eq!(shown, expected);
    }
}
