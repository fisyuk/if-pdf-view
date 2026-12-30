//! The ready source: a folder of files over HTTPS. One of the
//! two files of View that ask the network, by `ifpdf-view-net`,
//! and only when the session asks it to.
//!
//! `<origin>/<product>/<system>.update` is the signed text, `<origin>/<path>` the file it
//! describes; nothing runs on the other side. It sends an address with the system in it and the
//! `User-Agent` [`USER_AGENT`], nothing else. Trust does not rest on the address: the text is
//! signed, and it holds the file's checksum.

use std::io::Read as _;
use std::time::Duration;

use ifpdf_view_net::{Answer, Client, Failure, Method};
pub use ifpdf_view_net::{Blocked, Limits, USER_AGENT};

use crate::signed::TEXT_MAX;
use crate::{Asked, Description, Newest, Source, SourceError, Stop, Take};

/// How many redirects are followed, each to HTTPS.
const REDIRECTS: usize = 5;
/// The bytes of a piece.
const PIECE: usize = 1 << 16;
/// The one origin that is not HTTPS: this machine, for the tests and trial builds.
pub(crate) const LOOPBACK: &str = "http://127.0.0.1:";

/// The limits of a source: the one of a read is also how long a download waits for its next byte.
const LIMITS: Limits = Limits {
    connect: Duration::from_secs(20),
    write: Duration::from_secs(30),
    read: Duration::from_secs(60),
};

/// Updates from a folder of files at `origin`.
#[derive(Clone, Debug)]
pub struct Https {
    origin: String,
    sends: fn(&str) -> String,
    limits: Limits,
}

impl Https {
    /// The source at `origin`, `https://<host>[:<port>][/<folder>]` or, on this machine,
    /// `http://127.0.0.1:<port>`; none for any other address. It comes from the program's code
    /// alone, never from a file, a setting or a command. `sends` gives the program's sentence for
    /// [`Source::sends`] by the language.
    pub fn new(origin: &str, sends: fn(&str) -> String) -> Option<Https> {
        let port = origin.strip_prefix(LOOPBACK);
        let local = port.is_some_and(|port| port.parse::<u16>().is_ok());
        let folder = secure(origin) && !origin.contains(['?', '#']);
        (local || folder).then(|| Https {
            origin: origin.trim_end_matches('/').to_string(),
            sends,
            limits: LIMITS,
        })
    }

    /// The same source with other time limits.
    pub fn with_limits(self, limits: Limits) -> Https {
        Https { limits, ..self }
    }

    /// The answer to a `GET` of `<origin>/<path>`, from byte `from` on, its redirects followed,
    /// each looked at first. The stop shuts the client of the call down, which ends a request
    /// blocked on the socket at once.
    fn get(&self, path: &str, from: u64, stop: &Stop) -> Result<Answer, SourceError> {
        let client = Client::new(self.limits);
        let stopped = client.clone();
        stop.on_stop(move || stopped.shutdown());
        let range = format!("bytes={from}-");
        let headers = [("Range", range.as_str())];
        let headers = if from > 0 { &headers[..] } else { &[] };
        let mut address = format!("{}/{path}", self.origin);
        for _ in 0..=REDIRECTS {
            let answer = client
                .send(Method::Get, &address, headers, None)
                .map_err(|failure| failed(&failure, stop))?;
            if !matches!(answer.status(), 301 | 302 | 303 | 307 | 308) {
                return Ok(answer);
            }
            let to = answer.header("location").unwrap_or_default();
            address = redirected(&address, to).ok_or_else(|| {
                SourceError::Answer("a redirect to an address outside the rules".to_string())
            })?;
        }
        Err(SourceError::Answer("too many redirects".to_string()))
    }
}

impl Source for Https {
    /// None at 404: nothing is offered for this kind of copy.
    fn newest(&self, asked: &Asked<'_>, stop: &Stop) -> Result<Option<Newest>, SourceError> {
        let path = format!("{}/{}.update", asked.product, asked.system.name());
        let answer = self.get(&path, 0, stop)?;
        match answer.status() {
            200 => {}
            404 => return Ok(None),
            other => return Err(status(other)),
        }
        let mut text = Vec::new();
        read(answer, stop, &mut |piece| {
            text.extend_from_slice(piece);
            if text.len() > TEXT_MAX {
                return Err(SourceError::Answer("the text is over 2 MB".to_string()));
            }
            Ok(())
        })?;
        Ok(Some(text.into()))
    }

    /// Asks for the rest by `Range: bytes=<from>-` alone. A server may ignore it and answer 200
    /// with the whole (RFC 9110, 14.2): then, at 416, and at a part that begins elsewhere, the
    /// file is had from its start only.
    fn file(
        &self,
        _asked: &Asked<'_>,
        of: &Description,
        from: u64,
        stop: &Stop,
        take: &mut Take<'_>,
    ) -> Result<(), SourceError> {
        let answer = self.get(&of.file.path, from, stop)?;
        match answer.status() {
            200 if from == 0 => {}
            206 if from > 0 && begins_at(&answer, from) => {}
            200 | 206 | 416 if from > 0 => return Err(SourceError::FromStart),
            other => return Err(status(other)),
        }
        read(answer, stop, take)
    }

    fn sends(&self, asked: &Asked<'_>) -> String {
        (self.sends)(asked.language)
    }

    fn address(&self) -> Option<&str> {
        Some(&self.origin)
    }
}

/// Whether a 206 begins at byte `from` (`Content-Range: bytes <from>-<to>/<size>`, RFC 9110,
/// 14.4).
fn begins_at(answer: &Answer, from: u64) -> bool {
    answer
        .header("content-range")
        .and_then(|range| range.strip_prefix("bytes "))
        .and_then(|range| range.split_once('-'))
        .is_some_and(|(first, _)| first.parse() == Ok(from))
}

/// The body to its end, piece by piece. A body the stop broke off is the stop, also where the
/// end of the connection is the end of the body.
fn read(answer: Answer, stop: &Stop, take: &mut Take<'_>) -> Result<(), SourceError> {
    let mut body = answer.reader();
    let mut piece = vec![0; PIECE];
    loop {
        let read = body.read(&mut piece);
        if stop.is_stopped() {
            return Err(SourceError::Stopped);
        }
        match read {
            Ok(0) => return Ok(()),
            Ok(read) => take(piece.get(..read).unwrap_or_default())?,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(SourceError::Network(format!("{:?}", error.kind()))),
        }
    }
}

/// A server's own fault (<https://www.rfc-editor.org/rfc/rfc9110#section-15.6>) may pass, and so may
/// what it says "not now" by: 408 (<https://www.rfc-editor.org/rfc/rfc9110#section-15.5.9>) and 429
/// (<https://www.rfc-editor.org/rfc/rfc6585#section-4>).
fn status(status: u16) -> SourceError {
    let text = format!("the status {status}");
    match status {
        408 | 429 | 500..=599 => SourceError::Unavailable(text),
        _ => SourceError::Answer(text),
    }
}

/// A request without an answer, by its kind alone.
fn failed(failure: &Failure, stop: &Stop) -> SourceError {
    if stop.is_stopped() {
        return SourceError::Stopped;
    }
    if let Some(blocked) = failure.blocked() {
        return SourceError::Blocked(blocked);
    }
    let kind = failure.kind().to_string();
    match failure.useless() {
        true => SourceError::Answer(kind),
        false => SourceError::Network(kind),
    }
}

/// Whether `address` is HTTPS with a host and nothing of a person in it.
fn secure(address: &str) -> bool {
    let Some((scheme, rest)) = address.split_once("://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    scheme.eq_ignore_ascii_case("https")
        && !host.is_empty()
        && !host.starts_with(':')
        && !address.contains('@')
        && address.bytes().all(|b| b.is_ascii_graphic())
}

/// Where a redirect from `address` to `to` leads, when that is HTTPS: a whole address, or a path
/// on the same host.
fn redirected(address: &str, to: &str) -> Option<String> {
    let to = to.split('#').next().unwrap_or_default();
    let (scheme, rest) = address.split_once("://")?;
    let next = if to.starts_with("//") {
        format!("{scheme}:{to}")
    } else if to.starts_with('/') {
        let host = rest.split('/').next().unwrap_or_default();
        format!("{scheme}://{host}{to}")
    } else {
        to.to_string()
    };
    secure(&next).then_some(next)
}
