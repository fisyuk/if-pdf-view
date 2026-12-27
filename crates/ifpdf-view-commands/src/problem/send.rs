//! Sending a report to the report service: the contract's `/v1` alone,
//! one multipart `POST` streamed from what the session holds, then the PDF
//! by parts from its own file. One of the two files of View that reach the network (rule `Net`).

use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::Error;
use crate::jobs::JobStop;

/// A report service, from the code alone: never from a file, a setting or a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Service {
    /// The service's origin, `https://…` (the tests' stub `http://127.0.0.1:<port>`).
    pub origin: &'static str,
    /// The contract's `product`.
    pub product: &'static str,
}

/// The contract's limits of a sending, "MB" read as 10^6 bytes.
pub mod limits {
    /// `title`, in characters.
    pub const TITLE: usize = 200;
    /// `description`, in characters.
    pub const DESCRIPTION: usize = 20_000;
    /// The whole request.
    pub const BODY: u64 = 60_000_000;
    /// `pdf_size`: 2 GiB.
    pub const PDF: u64 = 2_147_483_648;
    /// `pdf_name`, in characters.
    pub const PDF_NAME: usize = 255;
    /// The first characters of an error's `message` kept.
    pub const MESSAGE: usize = 200;
    /// The most of an answer's body read.
    pub const ANSWER: u64 = 1_000_000;
}

/// The title on one line, as a report holds it: line breaks become spaces, then trimmed.
fn one_line(title: &str) -> String {
    title.replace(['\r', '\n'], " ").trim().to_string()
}

/// The title as the saved zip's `report.json` holds it: on one line, its first
/// [`limits::TITLE`] characters.
pub(super) fn saved_title(title: &str) -> String {
    one_line(title).chars().take(limits::TITLE).collect()
}

/// The title as the contract takes it, on one line; 1 to
/// [`limits::TITLE`] characters, and the description 1 to [`limits::DESCRIPTION`], else
/// `report.field` naming the field and its limit.
pub fn fields(title: &str, description: &str) -> Result<String, Error> {
    let title = one_line(title);
    let field = |name: &str, limit: usize| {
        Error::new("report.field")
            .arg("field", name)
            .arg("limit", limit)
    };
    let count = title.chars().count();
    if count == 0 || count > limits::TITLE {
        return Err(field("title", limits::TITLE));
    }
    let count = description.chars().count();
    if count == 0 || count > limits::DESCRIPTION {
        return Err(field("description", limits::DESCRIPTION));
    }
    Ok(title)
}

/// The `User-Agent` of the contract's form, `ifPDF-View/0.3.0 (macOS 15.2; arm64)`: the
/// application's name with its spaces as `-`, the version's first word, the system and its
/// architecture as `report.json`'s `system` names them (`macOS 15.2, arm64`). A system's
/// name is free text (a Linux's may be any UTF-8), while a header's value is to be US-ASCII
/// (RFC 9110, section 5.5) and the client refuses such text: every character of the system
/// outside visible ASCII and space goes as `?`.
pub fn user_agent(name: &str, version: &str, system: &str) -> String {
    let version = version.split_whitespace().next().unwrap_or("0");
    let system: String = (system.replace(", ", "; ").chars())
        .map(|c| if matches!(c, ' '..='~') { c } else { '?' })
        .collect();
    format!("{}/{version} ({system})", name.replace(' ', "-"))
}

/// A part's bytes: the request's own, or shared with the session's draft (no copy).
#[derive(Clone, Debug)]
pub enum Bytes {
    Owned(Vec<u8>),
    Shared(Arc<Vec<u8>>),
}

impl Bytes {
    fn as_slice(&self) -> &[u8] {
        match self {
            Bytes::Owned(bytes) => bytes,
            Bytes::Shared(bytes) => bytes,
        }
    }
}

/// One part of the `multipart/form-data` body (RFC 7578).
#[derive(Clone, Debug)]
pub struct Part {
    pub name: &'static str,
    /// The file's name and its media type, for a file part.
    pub file: Option<(String, &'static str)>,
    pub bytes: Bytes,
}

impl Part {
    /// A text field.
    pub fn field(name: &'static str, value: impl Into<String>) -> Part {
        Part {
            name,
            file: None,
            bytes: Bytes::Owned(value.into().into_bytes()),
        }
    }

    /// A file part.
    pub fn file(name: &'static str, file: String, kind: &'static str, bytes: Bytes) -> Part {
        Part {
            name,
            file: Some((file, kind)),
            bytes,
        }
    }
}

/// The `Idempotency-Key` of a report's sending: the service makes no second report for a key it
/// has seen, and answers as it did the first time, so the key opens the report as its private
/// link does. Its `Debug` prints no digit of it, and it goes into the header alone.
#[derive(Clone, PartialEq, Eq)]
pub struct Key(String);

impl Key {
    /// 128 random bits as 32 hex digits, from the secure random source of the client's TLS
    /// provider; `None` when that fails.
    pub fn new() -> Option<Key> {
        // The provider of `agent`, deprecated for its key exchange alone.
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let mut bytes = [0; 16];
        provider.secure_random.fill(&mut bytes).ok()?;
        Some(Key(bytes.iter().map(|b| format!("{b:02x}")).collect()))
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(..)")
    }
}

/// The boundary: `ifpdf-` and 32 hex digits of SHA-256 over the parts' bytes; when a part
/// holds it, the hash again with a counter.
pub fn boundary(parts: &[Part]) -> String {
    let mut counter = 0u32;
    loop {
        let mut hash = Sha256::new();
        for part in parts {
            hash.update(part.bytes.as_slice());
        }
        hash.update(counter.to_be_bytes());
        let digest = hash.finalize();
        let hex: String = digest.iter().take(16).map(|b| format!("{b:02x}")).collect();
        let boundary = format!("ifpdf-{hex}");
        let held = parts.iter().any(|part| {
            let bytes = part.bytes.as_slice();
            bytes
                .windows(boundary.len())
                .any(|w| w == boundary.as_bytes())
        });
        if !held {
            return boundary;
        }
        counter += 1;
    }
}

/// A name in a part's header: a quote, a backslash and the line breaks escaped as RFC 7578, 4.2
/// allows, by percent-encoding.
fn quoted(name: &str) -> String {
    name.replace('%', "%25")
        .replace('"', "%22")
        .replace('\\', "%5C")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

/// The body: each part's head, its bytes, and the end, read in turn; nothing copied.
pub struct Body {
    segments: Vec<Bytes>,
    index: usize,
    at: usize,
}

impl Body {
    /// The body of `parts` with `boundary`, and its length in bytes.
    pub fn new(parts: Vec<Part>, boundary: &str) -> (Body, u64) {
        let mut segments = Vec::new();
        for part in parts {
            let mut head = format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"",
                part.name
            );
            if let Some((file, kind)) = &part.file {
                head.push_str(&format!(
                    "; filename=\"{}\"\r\nContent-Type: {kind}",
                    quoted(file)
                ));
            }
            head.push_str("\r\n\r\n");
            segments.push(Bytes::Owned(head.into_bytes()));
            segments.push(part.bytes);
            segments.push(Bytes::Owned(b"\r\n".to_vec()));
        }
        segments.push(Bytes::Owned(format!("--{boundary}--\r\n").into_bytes()));
        let length = segments.iter().map(|s| s.as_slice().len() as u64).sum();
        (
            Body {
                segments,
                index: 0,
                at: 0,
            },
            length,
        )
    }
}

impl Read for Body {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        while let Some(segment) = self.segments.get(self.index) {
            let rest = segment.as_slice().get(self.at..).unwrap_or_default();
            if rest.is_empty() {
                self.index += 1;
                self.at = 0;
                continue;
            }
            let n = rest.len().min(buf.len());
            for (to, from) in buf.iter_mut().zip(rest) {
                *to = *from;
            }
            self.at += n;
            return Ok(n);
        }
        Ok(0)
    }
}

/// How far the report's body is out, one value of the sending's job and the session. It changes by
/// compare-and-exchange alone, so of a Stop and the body's last bytes exactly one wins: no report
/// is whole after a Stop that won.
#[derive(Clone, Debug, Default)]
pub struct Out(Arc<AtomicU8>);

impl Out {
    const GOING: u8 = 0;
    const WHOLE: u8 = 1;
    const STOPPED: u8 = 2;

    /// Leaves `GOING` for `to`; whether the state is `to` now.
    fn turn(&self, to: u8) -> bool {
        let turned = (self.0).compare_exchange(Self::GOING, to, Ordering::SeqCst, Ordering::SeqCst);
        turned.is_ok() || turned == Err(to)
    }

    /// Stops the body; false when it was whole before: the service may have the report.
    pub fn stop(&self) -> bool {
        self.turn(Self::STOPPED)
    }

    /// Whether the whole body was handed to the client.
    pub fn is_whole(&self) -> bool {
        self.0.load(Ordering::SeqCst) == Self::WHOLE
    }
}

/// The report's body, `left` bytes of it to hand over. The read that reaches its end turns
/// [`Out`] to whole before it gives its bytes; once stopped, every read fails, so the client drops
/// the connection.
struct Counted<R> {
    inner: R,
    left: u64,
    out: Out,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let stopped = || std::io::Error::from(ErrorKind::ConnectionAborted);
        if self.out.0.load(Ordering::SeqCst) == Out::STOPPED {
            return Err(stopped());
        }
        let n = self.inner.read(buf)?;
        self.left = self.left.saturating_sub(n as u64);
        if self.left == 0 && !self.out.turn(Out::WHOLE) {
            return Err(stopped());
        }
        Ok(n)
    }
}

/// A part of the PDF read until its job's stop: once stopped, every read fails, so the client
/// drops the connection and the rest of the body stays unsent; bytes already handed to the
/// socket still go.
struct Stoppable<R> {
    inner: R,
    stop: JobStop,
}

impl<R: Read> Read for Stoppable<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.stop.is_stopped() {
            return Err(std::io::ErrorKind::ConnectionAborted.into());
        }
        self.inner.read(buf)
    }
}

/// A part's bytes from the PDF's file: exactly `left` of them. The client reads on until the
/// part's length is reached (ureq 3.6.0, `send_body`), so a file that ends before it is an error
/// here, never `Ok(0)`: that call would not end. The reader keeps its own failure, which tells
/// the person's file from the network.
pub(super) struct PartBody<R> {
    pub(super) inner: R,
    pub(super) left: u64,
    pub(super) failed: Arc<OnceLock<ErrorKind>>,
}

impl<R: Read> Read for PartBody<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let most = usize::try_from(self.left).unwrap_or(usize::MAX);
        let most = most.min(buf.len());
        let Some(buf) = buf.get_mut(..most).filter(|buf| !buf.is_empty()) else {
            return Ok(0);
        };
        let read = loop {
            match self.inner.read(buf) {
                Ok(0) => break Err(ErrorKind::UnexpectedEof.into()),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                read => break read,
            }
        };
        match &read {
            Ok(n) => self.left = self.left.saturating_sub(*n as u64),
            Err(error) => drop(self.failed.set(error.kind())),
        }
        read
    }
}

/// `report.pdf`: the PDF cannot be read, by the failure's kind alone.
fn unread(kind: ErrorKind) -> Error {
    Error::new("report.pdf").arg("reason", format!("{kind:?}"))
}

/// An origin (RFC 6454): the scheme, the host, the port, lowercase, the port by the scheme's
/// default when absent.
pub fn origin(url: &str) -> Option<(String, String, u16)> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.contains('@') {
        return None;
    }
    let default = match scheme.as_str() {
        "https" => 443,
        "http" => 80,
        _ => return None,
    };
    // A bracketed IPv6 host keeps its colons; the port follows the bracket.
    let split = match authority.strip_prefix('[') {
        Some(rest) => {
            let end = rest.find(']')? + 2;
            (&authority[..end], authority[end..].strip_prefix(':'))
        }
        None => match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        },
    };
    let (host, port) = match split {
        (host, Some(port)) => (host, port.parse().ok()?),
        (host, None) => (host, default),
    };
    if host.is_empty() {
        return None;
    }
    Some((scheme, host.to_ascii_lowercase(), port))
}

/// Whether two addresses have one origin.
pub fn same_origin(a: &str, b: &str) -> bool {
    match (origin(a), origin(b)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// The PDF's upload, as the report's answer gives it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Upload {
    pub url: String,
    pub token: String,
    pub part_size: u64,
    pub parts: u32,
    pub expires: String,
}

/// The report's answer: `201` with its number, its private link and, with `pdf_size`, the
/// PDF's upload.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Answer {
    pub number: u64,
    pub status_url: String,
    #[serde(default)]
    pub pdf_upload: Option<Upload>,
}

/// The contract's error JSON.
#[derive(Deserialize)]
struct Refusal {
    error: String,
    #[serde(default)]
    field: Option<String>,
    #[serde(default)]
    message: String,
}

/// The report's answer that is no success: `report.refused`, as [`answered`] fills it.
pub fn refused(status: u16, retry: Option<&str>, body: &[u8]) -> Error {
    answered(Error::new("report.refused"), status, retry, body)
}

/// An answer to the PDF's upload that is no success: `report.upload`, as [`answered`] fills it.
/// The report is taken by then, so its text never says the report was refused.
fn upload_refused(status: u16, retry: Option<&str>, body: &[u8]) -> Error {
    answered(Error::new("report.upload"), status, retry, body)
}

/// `error` with the status and, from the contract's error JSON, its `error`, `field` and the
/// first characters of its `message`; a 429 adds its `Retry-After` as [`wait`] tells it:
/// `retry`, the unit, and `number`, how many; any other answer's `retry` is `none`.
fn answered(error: Error, status: u16, retry: Option<&str>, body: &[u8]) -> Error {
    let refusal = serde_json::from_slice::<Refusal>(body).ok();
    let (kind, field, message) = match refusal {
        Some(r) => (
            r.error,
            r.field.unwrap_or_default(),
            r.message.chars().take(limits::MESSAGE).collect(),
        ),
        None => (String::new(), String::new(), String::new()),
    };
    let (retry, number) = match retry.filter(|_| status == 429) {
        Some(retry) => wait(retry),
        None => ("none", None),
    };
    let error = error
        .arg("status", status)
        .arg("error", kind)
        .arg("field", field)
        .arg("message", message)
        .arg("retry", retry);
    match number {
        // The name by which the texts pick a plural form.
        Some(number) => error.arg("number", number),
        None => error,
    }
}

/// A `Retry-After` as a person reads it: its unit and how many,
/// rounded up, so that nobody comes too early; `later` with no number for a date, 0 or anything
/// else (RFC 9110, 10.2.3: a date or whole seconds; our service gives seconds).
fn wait(retry: &str) -> (&'static str, Option<u64>) {
    match retry.trim().parse::<u64>() {
        Err(_) | Ok(0) => ("later", None),
        Ok(seconds) if seconds < 120 => ("seconds", Some(seconds)),
        Ok(seconds) if seconds < 120 * 60 => ("minutes", Some(seconds.div_ceil(60))),
        Ok(seconds) => ("hours", Some(seconds.div_ceil(3600))),
    }
}

/// A failure to reach the service: `report.network` with the error's kind, never the system's
/// text, which may name a path or a host of the person's.
fn network(error: &ureq::Error) -> Error {
    let kind = match error {
        ureq::Error::Io(io) => format!("{:?}", io.kind()),
        other => format!("{other:?}")
            .split(['(', ' ', '{'])
            .next()
            .unwrap_or("Other")
            .to_string(),
    };
    Error::new("report.network").arg("reason", kind)
}

/// Whether the address is of this machine: no proxy is used for it.
fn loopback(address: &str) -> bool {
    origin(address).is_some_and(|(_, host, _)| {
        host == "localhost" || host == "[::1]" || host.starts_with("127.")
    })
}

/// The client of one service, shared by a report's calls: clones share its connections.
#[derive(Clone)]
pub struct Client(ureq::Agent);

/// The client: TLS by rustls on ring, the timeouts restarting at every write and read,
/// no redirect followed (a token never goes elsewhere), the environment's proxy but for this
/// machine, every status an answer.
pub fn agent(address: &str) -> Client {


    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(provider)
        .build();
    let proxy = if loopback(address) {
        None
    } else {
        ureq::Proxy::try_from_env()
    };
    let agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .proxy(proxy)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_per_write(Some(Duration::from_secs(30)))
        .timeout_per_read(Some(Duration::from_secs(60)))
        .build()
        .new_agent();
    Client(agent)
}

/// An answer's status, `Retry-After` and body (at most [`limits::ANSWER`] bytes).
fn answer(
    response: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<(u16, Option<String>, Vec<u8>), Error> {
    let mut response = response.map_err(|e| network(&e))?;
    let status = response.status().as_u16();
    let retry = response
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let body = response
        .body_mut()
        .with_config()
        .limit(limits::ANSWER)
        .read_to_vec()
        .map_err(|e| network(&e))?;
    Ok((status, retry, body))
}

/// `POST <origin>/v1/reports` with `parts`: `Content-Length`, never chunked; a body over
/// [`limits::BODY`] is `report.large` before anything connects. Once `out` is stopped, the body's
/// next read fails and the connection drops: `report.network`, the rest of the body unsent.
///
/// Once the body is whole the service may hold the report: only the contract's error JSON tells
/// that it does not (`report.refused`). Every other end without a readable `201` is
/// `report.unanswered`, its `reason` the connection's error or the status.
///
/// `key` goes in the header `Idempotency-Key`: a sending with a key the service has seen gets the
/// first one's answer, so `report.unanswered` tells whether one went.
pub fn post_report(
    agent: &Client,
    service: &Service,
    user_agent: &str,
    key: Option<&Key>,
    parts: Vec<Part>,
    out: &Out,
) -> Result<Answer, Error> {
    let boundary = boundary(&parts);
    let (body, length) = Body::new(parts, &boundary);
    if length > limits::BODY {
        return Err(Error::new("report.large")
            .arg("size", length)
            .arg("limit", limits::BODY));
    }
    let url = format!("{}/v1/reports", service.origin.trim_end_matches('/'));
    let mut request = agent.0.post(&url);
    if let Some(key) = key {
        request = request.header("Idempotency-Key", key.0.as_str());
    }
    let response = request
        .header("User-Agent", user_agent)
        .header("Accept", "application/json")
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .header("Content-Length", length.to_string())
        .send(ureq::SendBody::from_owned_reader(Counted {
            inner: body,
            left: length,
            out: out.clone(),
        }));
    let answer = answer(response);
    let whole = out.is_whole();
    let (status, retry, body) = answer.map_err(|error| match error.get("reason") {
        Some(reason) if whole => unanswered(reason, key.is_some()),
        _ => error,
    })?;
    if status == 201 {
        return serde_json::from_slice(&body).map_err(|_| match whole {
            true => unanswered(status, key.is_some()),
            false => refused(status, None, b""),
        });
    }
    if whole && serde_json::from_slice::<Refusal>(&body).is_err() {
        return Err(unanswered(status, key.is_some()));
    }
    Err(refused(status, retry.as_deref(), &body))
}

/// `report.unanswered`: the report went out whole and no number came, for `reason`; `keyed` when
/// it went with a key, so that sending it again stores no second report.
pub fn unanswered(reason: impl ToString, keyed: bool) -> Error {
    Error::new("report.unanswered")
        .arg("reason", reason.to_string())
        .arg("keyed", if keyed { "yes" } else { "no" })
}

/// `PUT <url>/parts/<n>`: part `n` of the PDF at `path`, read from `(n − 1) · part_size`. Once
/// `stop` stops, the part's next read fails and the connection drops, as in [`post_report`]. A
/// file that cannot be read, or ends before the part does, is `report.pdf`.
pub fn put_part(
    agent: &Client,
    upload: &Upload,
    path: &Path,
    size: u64,
    n: u32,
    stop: &JobStop,
) -> Result<(), Error> {
    let start = u64::from(n - 1) * upload.part_size;
    let length = upload.part_size.min(size.saturating_sub(start));
    let mut file = std::fs::File::open(path).map_err(|e| unread(e.kind()))?;
    file.seek(SeekFrom::Start(start))
        .map_err(|e| unread(e.kind()))?;
    let failed = Arc::default();
    let response = agent
        .0
        .put(format!("{}/parts/{n}", upload.url))
        .header("Authorization", format!("Bearer {}", upload.token))
        .header("Content-Length", length.to_string())
        .send(ureq::SendBody::from_owned_reader(Stoppable {
            inner: PartBody {
                inner: file,
                left: length,
                failed: Arc::clone(&failed),
            },
            stop: stop.clone(),
        }));
    if let (Err(_), Some(kind)) = (&response, failed.get()) {
        return Err(unread(*kind));
    }
    let (status, retry, body) = answer(response)?;
    if status != 200 {
        return Err(upload_refused(status, retry.as_deref(), &body));
    }
    Ok(())
}

/// `GET <url>`: the parts the service holds, to resume.
pub fn received(agent: &Client, upload: &Upload) -> Result<Vec<u32>, Error> {
    #[derive(Deserialize)]
    struct Held {
        received: Vec<u32>,
    }
    let response = agent
        .0
        .get(&upload.url)
        .header("Authorization", format!("Bearer {}", upload.token))
        .call();
    let (status, retry, body) = answer(response)?;
    if status != 200 {
        return Err(upload_refused(status, retry.as_deref(), &body));
    }
    serde_json::from_slice::<Held>(&body)
        .map(|held| held.received)
        .map_err(|_| upload_refused(status, None, b""))
}

/// `POST <url>/complete`: the service joins the parts.
pub fn complete(agent: &Client, upload: &Upload) -> Result<(), Error> {
    let response = agent
        .0
        .post(format!("{}/complete", upload.url))
        .header("Authorization", format!("Bearer {}", upload.token))
        .send_empty();
    let (status, retry, body) = answer(response)?;
    if status != 200 {
        return Err(upload_refused(status, retry.as_deref(), &body));
    }
    Ok(())
}

/// `DELETE <url>`: the upload canceled; its failure is the caller's to ignore.
pub fn cancel(agent: &Client, upload: &Upload) -> Result<(), Error> {
    let response = agent
        .0
        .delete(&upload.url)
        .header("Authorization", format!("Bearer {}", upload.token))
        .call();
    answer(response).map(|_| ())
}

/// The PDF's upload at another origin than the service's: nothing goes to it.
pub fn foreign_upload() -> Error {
    Error::new("report.upload")
        .arg("status", 201)
        .arg("error", "foreign_upload")
        .arg("field", "pdf_upload")
        .arg("message", "The upload's address is not the service's.")
        .arg("retry", "none")
}

/// An upload whose parts do not make up the PDF: the report is taken, and nothing is sent.
pub fn unfit_upload() -> Error {
    Error::new("report.upload")
        .arg("status", 201)
        .arg("error", "unfit_upload")
        .arg("field", "pdf_upload")
        .arg("message", "The upload's parts do not fit the PDF's size.")
        .arg("retry", "none")
}

/// Whether an upload's failure ends it: `401`, `409` or `422`; nothing resumes.
pub fn fatal(error: &Error) -> bool {
    error.code == "report.upload" && matches!(error.get("status"), Some("401" | "409" | "422"))
}

/// Whether `expires` (RFC 3339 in UTC, `2026-12-19T20:15:00Z`) has passed at `now`
/// (`crate::timing::utc`'s form): the two compared as text to the second, which orders them as
/// times; an `expires` of another form never passes.
pub fn expired(expires: &str, now: &str) -> bool {
    let shape = |text: &str| {
        let bytes = text.as_bytes();
        bytes.len() >= 19
            && bytes.iter().take(19).enumerate().all(|(i, b)| match i {
                4 | 7 => *b == b'-',
                10 => *b == b'T',
                13 | 16 => *b == b':',
                _ => b.is_ascii_digit(),
            })
    };
    shape(expires) && expires.ends_with('Z') && shape(now) && now.get(..19) >= expires.get(..19)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Of a Stop and the read that ends the body exactly one wins: stopped before it, that read
    /// fails and every later one, and the body is never whole; stopped after it, Stop learns that
    /// it lost.
    #[test]
    fn a_stop_or_the_last_read_wins() {
        /// Stops the body while its last bytes are read, past the reader's first look.
        struct Late(Out, bool);
        impl Read for Late {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.1 {
                    assert!(self.0.stop());
                }
                (&b"last"[..]).read(buf)
            }
        }
        let body = |stops: bool| {
            let out = Out::default();
            let inner = Late(out.clone(), stops);
            let left = 4;
            (
                Counted {
                    inner,
                    left,
                    out: out.clone(),
                },
                out,
            )
        };
        let mut bytes = [0; 8];
        let (mut read, out) = body(true);
        for _ in 0..2 {
            let error = read.read(&mut bytes).expect_err("stopped");
            assert_eq!(error.kind(), ErrorKind::ConnectionAborted);
        }
        assert!(!out.is_whole() && out.stop(), "Stop won");
        let (mut read, out) = body(false);
        assert_eq!(read.read(&mut bytes).expect("the last bytes"), 4);
        assert!(out.is_whole() && !out.stop(), "Stop lost");
    }

    /// a `Retry-After` in each unit, rounded up, the date of
    /// RFC 9110, 10.2.3, and no wait; and the whole text in both languages.
    #[test]
    fn a_retry_after_is_told_in_words() {
        for (retry, told) in [
            ("59", ("seconds", Some(59))),
            ("121", ("minutes", Some(3))),
            ("7200", ("hours", Some(2))),
            ("Fri, 31 Dec 1999 23:59:59 GMT", ("later", None)),
            ("0", ("later", None)),
        ] {
            assert_eq!(wait(retry), told, "{retry}");
        }
        let body = br#"{"error":"rate_limited","field":"ip","message":"Too many."}"#;
        let error = refused(429, Some("300"), body);
        let mut texts = crate::Texts::new();
        for (tag, table, text) in [
            (
                "en",
                crate::ENGLISH_TEXTS,
                "The report service refused the report: 429 rate_limited ip. Too many. \
                 Try again in 5 minutes, or save the report as a zip for the page.",
            ),
            (
                "ru",
                crate::RUSSIAN_TEXTS,
                "Сервер не принял отчёт: 429 rate_limited ip. Too many. \
                 Попробуйте снова через 5 минут или сохраните отчёт как zip и загрузите его \
                 на сайте.",
            ),
        ] {
            let language = crate::Language::new(tag);
            texts.add("view", &language, table).expect("View's texts");
            assert_eq!(texts.error(&language, &error), text);
        }
    }
}
