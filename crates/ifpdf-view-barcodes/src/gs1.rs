//! The parts of a GS1 code:
//! identifiers and their values one after another in one string.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::Verdict;
use crate::linear::check_digit;

/// What ends a value whose length is not fixed.
const SEPARATOR: char = '\u{1d}';

/// One identifier with its value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// The identifier's digits, "01" or "3103".
    pub id: String,
    /// The text that names it, `gs1-01`, for those that have a name here.
    pub name: Option<&'static str>,
    /// As it is told: a weight with its decimals, a date as 2027-03-31.
    pub value: String,
    /// Of a value that ends with a check digit.
    pub verdict: Verdict,
}

/// The parts of the content of a GS1 code, and what could not be split: the string from the first
/// place that breaks the rules to its end.
pub fn parts(text: &str) -> (Vec<Part>, Option<String>) {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    // A mean year of the calendar; the century changes fifty years away from today.
    parts_in(text, 1970 + (seconds / 31_556_952) as i32)
}

/// The same, with the year it is.
pub(crate) fn parts_in(text: &str, year: i32) -> (Vec<Part>, Option<String>) {
    let mut parts = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        match part(rest, year) {
            Some((part, left)) => {
                parts.push(part);
                rest = left;
            }
            None => return (parts, Some(rest.to_string())),
        }
    }
    (parts, None)
}

/// The first part of the string, and what follows it.
fn part(text: &str, year: i32) -> Option<(Part, &str)> {
    let begins: u32 = digits(text.get(..2)?)?.parse().ok()?;
    let length = match begins {
        0..=3 | 10..=22 | 30 | 37 | 90..=99 => 2,
        23..=25 | 40..=42 | 71 => 3,
        31..=36 | 39 | 43 | 70 | 72 | 80..=82 => 4,
        _ => return None,
    };
    let (id, rest) = text.split_at_checked(length)?;
    digits(id)?;
    // The table of predefined lengths: these need no separator.
    let fixed = match begins {
        0 => Some(18),
        1..=3 => Some(14),
        11..=19 => Some(6),
        20 => Some(2),
        31..=36 => Some(6),
        41 => Some(13),
        _ => None,
    };
    let (value, left) = match fixed {
        Some(count) => {
            let (value, left) = rest.split_at_checked(count)?;
            (digits(value)?, left.strip_prefix(SEPARATOR).unwrap_or(left))
        }
        None => rest.split_once(SEPARATOR).unwrap_or((rest, "")),
    };
    if value.is_empty() {
        return None;
    }
    let name = Some(match id {
        "00" => "gs1-00",
        "01" => "gs1-01",
        "10" => "gs1-10",
        "11" => "gs1-11",
        "13" => "gs1-13",
        "15" => "gs1-15",
        "16" => "gs1-16",
        "17" => "gs1-17",
        "21" => "gs1-21",
        "30" | "37" => "gs1-30",
        "400" => "gs1-400",
        _ if id.starts_with("310") => "gs1-310",
        _ => "",
    })
    .filter(|name| !name.is_empty());
    let checked = matches!(begins, 0..=2) || (410..=417).contains(&id.parse().unwrap_or(0));
    let told = match begins {
        11 | 12 | 13 | 15 | 16 | 17 => date(value, year),
        31..=36 => decimals(id, value),
        _ => None,
    };
    let part = Part {
        id: id.to_string(),
        name,
        value: told.unwrap_or_else(|| value.to_string()),
        verdict: if checked {
            check_digit(value)
        } else {
            Verdict::None
        },
    };
    Some((part, left))
}

fn digits(text: &str) -> Option<&str> {
    text.bytes()
        .all(|byte| byte.is_ascii_digit())
        .then_some(text)
}

/// Six digits with as many decimals as the identifier's last digit says.
fn decimals(id: &str, value: &str) -> Option<String> {
    let count: usize = id.get(3..)?.parse().ok()?;
    let (whole, part) = value.split_at_checked(value.len().checked_sub(count)?)?;
    let whole: u32 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    Some(match part {
        "" => whole.to_string(),
        part => format!("{whole}.{part}"),
    })
}

/// YYMMDD as 2027-03-31, the day 00 as the month alone; the century is the one that puts the year
/// from 49 in the past to 50 in the future.
fn date(value: &str, now: i32) -> Option<String> {
    let of = |from: usize| value.get(from..from + 2)?.parse::<i32>().ok();
    let (year, month, day) = (of(0)?, of(2)?, of(4)?);
    let year = now - now.rem_euclid(100) + year;
    let year = match year - now {
        51.. => year - 100,
        ..-49 => year + 100,
        _ => year,
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    match day {
        0 => Some(format!("{year}-{month:02}")),
        _ if day <= days => Some(format!("{year}-{month:02}-{day:02}")),
        _ => None,
    }
}
