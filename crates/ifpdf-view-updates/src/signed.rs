//! The signed text of an update: one file, so that a
//! description and its signature never come from two moments.
//!
//! ```text
//! ifpdf-view-update 1 <128 hex digits: the signature>\n
//! <the description: JSON, exact bytes to the end of the file>
//! ```
//!
//! The signature is Ed25519 over [`signed_bytes`]. It is checked before the JSON is parsed: bytes
//! nobody of ours signed never reach a parser.

use std::ops::Deref;

use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

use crate::{Asked, Build, Error, from_hex, hex};

/// The most bytes of a signed text that are read, "MB" as 10^6 bytes.
pub const TEXT_MAX: usize = 2_000_000;
/// The form of the description this crate reads and writes.
pub const FORMAT: u64 = 1;

/// The start of the first line, before the signature.
const HEAD: &[u8] = b"ifpdf-view-update 1 ";
/// What stands before the description in the signed bytes.
const PREFIX: &[u8] = b"ifpdf-view update 1\n";
/// The hex digits of a signature (RFC 8032, 5.1.6: 64 bytes).
const SIGNATURE_DIGITS: usize = 128;

/// What is signed, all together. A field that is not here is passed over, so an older program
/// reads a newer text of the same form. A [`Source`](crate::Source) is given it with the request
/// for the file: which build it is asked for (`version`, `number`, `day`) and where the file lies.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Description {
    /// [`FORMAT`].
    pub format: u64,
    /// The program's id.
    pub product: String,
    /// The row of builds it belongs to.
    pub channel: String,
    /// [`System::name`](crate::System::name).
    pub system: String,
    pub version: String,
    /// The count of commits.
    pub number: u32,
    /// `2026-12-22`.
    pub day: String,
    /// The least version of the system, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<String>,
    /// The Flatpak's commit in the repository of its row, 64 lowercase hex digits: the one the
    /// system has installed once this build is in place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ostree: Option<String>,
    pub file: Package,
    /// The program as the package holds it: what stands after an exchange is compared with it.
    pub program: Program,
    /// Every dated What's New entry of the build.
    pub news: Vec<News>,
}

impl Description {
    /// Its place in the order of builds; none when `version` is no version.
    pub fn build(&self) -> Option<Build> {
        Build::new(&self.version, self.number)
    }
}

/// The package's file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    /// Under the source's origin: folders and a name with `/` between them.
    pub path: String,
    pub size: u64,
    /// SHA-256, 64 lowercase hex digits.
    pub sha256: String,
}

impl Package {
    /// The file's own name, the last part of `path`.
    pub fn name(&self) -> &str {
        self.path
            .rsplit_once('/')
            .map_or(self.path.as_str(), |(_, name)| name)
    }
}

/// The program file of the package: on Windows the installed program, on macOS the one in the
/// bundle's `Contents/MacOS`, on Linux the program itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Program {
    pub size: u64,
    /// SHA-256, 64 lowercase hex digits.
    pub sha256: String,
}

/// A What's New entry: its name, the build and the day it came with, its file as it stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct News {
    pub name: String,
    pub dated: (u32, String),
    pub text: String,
}

/// A description a trusted key signed for this very program: only [`read`] makes one, so nothing
/// can be downloaded by a text whose signature, product, channel or system was not checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signed {
    description: Description,
    build: Build,
    text: Vec<u8>,
}

impl Signed {
    /// Its place in the order of builds.
    pub fn build(&self) -> &Build {
        &self.build
    }

    /// The signed text whole, for a program that reads it again ([`replace`](crate::replace)).
    pub fn text(&self) -> &[u8] {
        &self.text
    }
}

impl Deref for Signed {
    type Target = Description;

    fn deref(&self) -> &Description {
        &self.description
    }
}

/// The bytes a signature is made over. The prefix keeps a signature made for anything else from
/// passing here.
pub fn signed_bytes(description: &[u8]) -> Vec<u8> {
    [PREFIX, description].concat()
}

/// The signed text of `description` with its signature.
pub fn compose(signature: &[u8; 64], description: &[u8]) -> Vec<u8> {
    [HEAD, hex(signature).as_bytes(), b"\n", description].concat()
}

/// The description of a signed text for the program `asked`: signed by one of `keys`, of a form
/// this crate reads, of the same product, channel and system.
///
/// Programs made of View share the keys, so `product` is all that tells their updates apart.
pub fn read(text: &[u8], keys: &[[u8; 32]], asked: &Asked<'_>) -> Result<Signed, Error> {
    let description = open(text, keys)?;
    let same = |what: &str, theirs: &str, ours: &str| {
        if theirs == ours {
            Ok(())
        } else {
            Err(Error::Answer(format!(
                "the {what} is {theirs:?}, not {ours:?}"
            )))
        }
    };
    same("product", &description.product, asked.product)?;
    same("channel", &description.channel, asked.channel)?;
    same("system", &description.system, asked.system.name())?;
    let build = description
        .build()
        .ok_or_else(|| Error::Answer(format!("no version: {:?}", description.version)))?;
    Ok(Signed {
        description,
        build,
        text: text.to_vec(),
    })
}

/// The description of a signed text, whoever it is for: signed by one of `keys`, of a form this
/// crate reads. For the signing tool, which looks at the texts of every program; a program
/// takes [`read`].
pub fn open(text: &[u8], keys: &[[u8; 32]]) -> Result<Description, Error> {
    let answer = |text: &str| Error::Answer(text.to_string());
    if text.len() > TEXT_MAX {
        return Err(answer("the text is over 2 MB"));
    }
    let rest = text
        .strip_prefix(HEAD)
        .ok_or_else(|| answer("no first line of ours"))?;
    let (signature, rest) = rest
        .split_at_checked(SIGNATURE_DIGITS)
        .ok_or_else(|| answer("no whole signature"))?;
    let signature: [u8; 64] = std::str::from_utf8(signature)
        .ok()
        .and_then(from_hex)
        .ok_or_else(|| answer("the signature is not hex"))?;
    let description = rest
        .strip_prefix(b"\n")
        .ok_or_else(|| answer("no end of the first line"))?;

    let signature = Signature::from_bytes(&signature);
    let bytes = signed_bytes(description);
    if !keys
        .iter()
        .filter_map(|key| VerifyingKey::from_bytes(key).ok())
        .any(|key| key.verify_strict(&bytes, &signature).is_ok())
    {
        return Err(Error::Signature);
    }
    parse(description)
}

/// The description of its JSON, its form asked first: the fields of a newer form may be others.
pub fn parse(description: &[u8]) -> Result<Description, Error> {
    #[derive(Deserialize)]
    struct Form {
        format: u64,
    }
    let broken = |error: serde_json::Error| Error::Answer(format!("the description: {error}"));
    match serde_json::from_slice::<Form>(description)
        .map_err(broken)?
        .format
    {
        FORMAT => {}
        higher if higher > FORMAT => return Err(Error::Format(higher)),
        other => return Err(Error::Answer(format!("no such form: {other}"))),
    }
    let description: Description = serde_json::from_slice(description).map_err(broken)?;
    let file = &description.file;
    if !relative(&file.path) {
        return Err(Error::Answer(format!(
            "the file's path is outside the rules: {:?}",
            file.path
        )));
    }
    for (what, sha256) in [
        ("file", &file.sha256),
        ("program", &description.program.sha256),
    ] {
        if from_hex::<32>(sha256).is_none() {
            return Err(Error::Answer(format!(
                "the checksum of the {what} is not SHA-256"
            )));
        }
    }
    let commit = |commit: &String| from_hex::<32>(commit).is_some();
    if !description.ostree.as_ref().is_none_or(commit) {
        return Err(Error::Answer("no commit of a repository".to_string()));
    }
    Ok(description)
}

/// Whether `path` names a file under the origin alone, and one any disk takes: parts of letters,
/// digits, `.`, `-` and `_` (a folder's also `+`, which a version may have), with no part of dots
/// alone, so no scheme, no leading `/` and no `..`.
fn relative(path: &str) -> bool {
    let (folders, name) = path.rsplit_once('/').unwrap_or(("", path));
    let part = |part: &str, more: &[u8]| {
        part.bytes().any(|b| b != b'.')
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b) || more.contains(&b))
    };
    part(name, b"") && (!path.contains('/') || folders.split('/').all(|folder| part(folder, b"+")))
}
