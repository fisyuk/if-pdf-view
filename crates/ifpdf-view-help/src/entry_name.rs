//! The name of a What's New entry outside the development tree. One piece of code for the site's
//! export ([`crate::site`]) and for the public tree, which takes
//! this file by its path: an address made of the name is the same whichever tree the program was
//! built from. No module of the crate itself.



pub fn without_task(name: &str) -> String {
    let renamed = || {
        let rest = name.strip_prefix('V')?;
        let rest = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        let rest = rest.strip_prefix('-')?;
        let number = rest.find(|c: char| !c.is_ascii_digit())?;
        let (number, rest) = rest.split_at(number);
        let part = rest
            .strip_prefix("-P")
            .filter(|part| part.starts_with(|c: char| c.is_ascii_digit()));
        Some(match part {
            Some(part) => format!("{number}-{part}"),
            None => format!("{number}{rest}"),
        })
    };
    renamed().unwrap_or_else(|| name.to_string())
}
