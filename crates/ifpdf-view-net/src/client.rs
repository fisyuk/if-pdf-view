//! The client: requests over HTTPS, through a proxy where there is one. The one file of View that
//! names the library of the network.

use std::fmt;
use std::io::{Read, Write as _};
use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, StreamOwned};
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::time;
use ureq::unversioned::transport::{
    Buffers, ConnectProxyConnector, ConnectionDetails, Connector, Either, LazyBuffers, NextTimeout,
    SocksConnector, TcpConnector, Transport, TransportAdapter,
};
use ureq::{AsSendBody, ProxyProtocol, SendBody, http};

use crate::choice::{self, Choice};
use crate::trust;

/// What names the program to a server and to a proxy: no version, no system.
pub const USER_AGENT: &str = "ifPDF-View";

/// How long each step of a request may take: the connection with its proxy and its TLS, each write,
/// each read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub connect: Duration,
    pub write: Duration,
    pub read: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
    /// RFC 5789.
    Patch,
    Delete,
}

/// Who on the way refused, so that asking again changes nothing until a person does something, but
/// for [`Blocked::ProxyLater`], which passes by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocked {
    /// The proxy asks for a name and a password, or did not take those it got.
    ProxyPassword,
    /// The proxy does not let the program through.
    Proxy,
    /// The proxy answered that it cannot make the connection now; a later try may pass.
    ProxyLater,
    /// Neither the built-in roots nor the system trust the certificate shown.
    Certificate,
}

/// Why there is no answer, by the failure's kind alone: the text of the system or the library may
/// name a host, a proxy or a password of the person's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    kind: String,
    useless: bool,
    blocked: Option<Blocked>,
}

impl Failure {
    /// The kind as one word, `ConnectionRefused` or `Timeout`.
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// Whether something answered, and the answer is of no use.
    pub fn useless(&self) -> bool {
        self.useless
    }

    pub fn blocked(&self) -> Option<Blocked> {
        self.blocked
    }

    /// `by_socks`: the request went by a SOCKS proxy, so the words of one may be in `error`.
    fn new(error: &ureq::Error, by_socks: bool) -> Failure {
        let kind = match error {
            ureq::Error::Io(io) => format!("{:?}", io.kind()),
            other => format!("{other:?}")
                .split(['(', ' ', '{'])
                .next()
                .unwrap_or("Other")
                .to_string(),
        };
        let blocked = match error {
            ureq::Error::ConnectProxyFailed(text) => match status(text) {
                Some(407) => Some(Blocked::ProxyPassword),
                // No later try cures these: no CONNECT, not this version of HTTP (RFC 9110, 15.6.2 and
                // 15.6.6), a person is to sign in to the network first (RFC 6585, 6).
                Some(501 | 505 | 511) => Some(Blocked::Proxy),
                // "Not now", which may pass (RFC 9110, 15.5.9 and 15.6; RFC 6585, 4).
                Some(408 | 429 | 500..=599) => Some(Blocked::ProxyLater),
                Some(400..=499) => Some(Blocked::Proxy),
                _ => None,
            },
            ureq::Error::Io(io) if refuses_certificate(io) => Some(Blocked::Certificate),
            // ureq tells a SOCKS proxy's reply by its words alone; the kind of the error holds others too.
            ureq::Error::Io(io) if by_socks => match io.to_string().as_str() {
                "no acceptable auth methods" | "password authentication failed" => {
                    Some(Blocked::ProxyPassword)
                }
                "connection not allowed by ruleset" => Some(Blocked::Proxy),
                _ => None,
            },
            _ => None,
        };
        Failure {
            kind,
            useless: matches!(
                error,
                ureq::Error::Protocol(_)
                    | ureq::Error::Http(_)
                    | ureq::Error::BadUri(_)
                    | ureq::Error::LargeResponseHeader(..)
            ),
            blocked,
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.kind)
    }
}

impl std::error::Error for Failure {}

/// The status in "proxy server responded 407/407".
fn status(text: &str) -> Option<u16> {
    text.split(|c: char| !c.is_ascii_digit())
        .find(|part| !part.is_empty())?
        .parse()
        .ok()
}

fn refuses_certificate(error: &std::io::Error) -> bool {
    let inner = error.get_ref().and_then(|e| e.downcast_ref());
    matches!(inner, Some(rustls::Error::InvalidCertificate(_)))
}

/// A server's answer; every status is one.
pub struct Answer(http::Response<ureq::Body>);

impl Answer {
    pub fn status(&self) -> u16 {
        self.0.status().as_u16()
    }

    /// The header `name`, when it is text.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.0.headers().get(name)?.to_str().ok()
    }

    /// The body whole, at most `limit` bytes of it. A break is a failure of its own kind, which
    /// [`Answer::reader`] cannot tell: a body that stops is `Timeout` here, `Other` there.
    pub fn whole(mut self, limit: u64) -> Result<Vec<u8>, Failure> {
        let body = self.0.body_mut().with_config().limit(limit);
        body.read_to_vec()
            .map_err(|error| Failure::new(&error, false))
    }

    /// The body as it comes.
    pub fn reader(self) -> impl Read {
        self.0.into_body().into_reader()
    }
}

/// A proxy to go through.
#[derive(Clone)]
pub(crate) struct Proxy(ureq::Proxy);

impl Proxy {
    /// The one the environment names, with its `NO_PROXY`.
    pub(crate) fn of_environment() -> Option<Proxy> {
        ureq::Proxy::try_from_env().map(Proxy)
    }

    /// The first of a system's entries (`system.rs`) whose kind is known here; none where "direct"
    /// comes before. One that names no server is passed over too.
    pub(crate) fn first(entries: &[String]) -> Option<Proxy> {
        for entry in entries {
            let Some((kind, server)) = entry.split_once("://") else {
                continue;
            };
            let scheme = match kind.to_ascii_lowercase().as_str() {
                "direct" => return None,
                "http" => "http",
                "https" => "https",
                // By the proxy's own names: an office's name server may not know outside ones.
                "socks" | "socks5" | "socks5h" => "socks5h",
                "socks4a" => "socks4a",
                "socks4" => "socks4",
                _ => continue,
            };
            if let Ok(proxy) = ureq::Proxy::new(&format!("{scheme}://{server}")) {
                return Some(Proxy(proxy));
            }
        }
        None
    }

    fn is_socks(&self) -> bool {
        matches!(
            self.0.protocol(),
            ProxyProtocol::Socks4
                | ProxyProtocol::Socks4A
                | ProxyProtocol::Socks5
                | ProxyProtocol::Socks5h
        )
    }
}

/// The client of one check, one try of a download or one sending; clones share it. No redirect is
/// followed.
#[derive(Clone)]
pub struct Client {
    agent: ureq::Agent,
    choice: Arc<Choice>,
}

impl Client {
    /// Cheap: neither the environment nor the system is read before the first request.
    pub fn new(limits: Limits) -> Client {
        Client::with(limits, choice::Sources::of_this_computer(), trust::system())
    }

    /// The tests give their own sources.
    pub(crate) fn with(limits: Limits, sources: choice::Sources, trust: trust::System) -> Client {
        let config = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .user_agent(USER_AGENT)
            .timeout_connect(Some(limits.connect))
            .timeout_per_write(Some(limits.write))
            .timeout_per_read(Some(limits.read))
            .build();
        let tls = Tls(trust::config(trust).ok());
        // The order of ureq's own chain (`DefaultConnector`), its TLS replaced by ours.
        let chain =
            ().chain(SocksConnector::default())
                .chain(ConnectProxyConnector::default())
                .chain(TcpConnector::default())
                .chain(tls);
        Client {
            agent: ureq::Agent::with_parts(config, chain, DefaultResolver::default()),
            choice: Arc::new(Choice::new(sources)),
        }
    }

    /// Sends a request and waits for the answer's head. A `body` has its length in `headers`; a
    /// `POST`, `PUT` or `PATCH` without one says it is empty.
    pub fn send(
        &self,
        method: Method,
        address: &str,
        headers: &[(&str, &str)],
        body: Option<Box<dyn Read>>,
    ) -> Result<Answer, Failure> {
        let mut request = http::Request::builder()
            .method(match method {
                Method::Get => http::Method::GET,
                Method::Post => http::Method::POST,
                Method::Put => http::Method::PUT,
                Method::Patch => http::Method::PATCH,
                Method::Delete => http::Method::DELETE,
            })
            .uri(address);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        match (body, method) {
            (Some(body), _) => self.run(address, request.body(SendBody::from_owned_reader(body))),
            (None, Method::Post | Method::Put | Method::Patch) => {
                self.run(address, request.body(&[0_u8; 0]))
            }
            (None, Method::Get | Method::Delete) => self.run(address, request.body(())),
        }
    }

    fn run(
        &self,
        address: &str,
        request: http::Result<http::Request<impl AsSendBody>>,
    ) -> Result<Answer, Failure> {
        let request = request.map_err(|error| Failure::new(&error.into(), false))?;
        let proxy = self.choice.proxy(address);
        let by_socks = proxy
            .as_ref()
            .is_some_and(|proxy| proxy.is_socks() && !proxy.0.is_no_proxy(request.uri()));
        let request = self
            .agent
            .configure_request(request)
            .proxy(proxy.map(|proxy| proxy.0))
            .build();
        self.agent
            .run(request)
            .map(Answer)
            .map_err(|error| Failure::new(&error, by_socks))
    }

    /// Ends the client's requests, one blocked on the socket or waiting for the system's settings
    /// at once; a later one fails. A wait for the host's roots of a Flatpak is not cut short: it
    /// ends at its own limit, 5 s.
    pub fn shutdown(&self) {
        self.agent.clone().shutdown();
        self.choice.end();
    }
}

/// The TLS of every connection, to a server and to an `https` proxy; none when it cannot be made.
struct Tls(Option<Arc<ClientConfig>>);

impl fmt::Debug for Tls {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Tls")
    }
}

impl<In: Transport> Connector<In> for Tls {
    type Out = Either<In, Stream>;

    fn connect(
        &self,
        details: &ConnectionDetails<'_>,
        chained: Option<In>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        let Some(transport) = chained else {
            return Ok(None);
        };
        if !details.needs_tls() || transport.is_tls() {
            return Ok(Some(Either::A(transport)));
        }
        let config = self
            .0
            .clone()
            .ok_or(ureq::Error::Tls("no TLS client can be made"))?;
        let host = details.uri.host().unwrap_or_default();
        let name = ServerName::try_from(host.trim_matches(['[', ']']))
            .map_err(|_| ureq::Error::Tls("the host's name is no name of a server"))?
            .to_owned();
        let mut conn = ClientConnection::new(config, name)
            .map_err(|error| ureq::Error::Io(std::io::Error::other(error)))?;
        let mut sock = TransportAdapter::new(transport.boxed(), details.current_time.clone());
        sock.set_timeout(left(details));
        conn.complete_io(&mut sock)?;
        let config = details.config;
        let buffers = LazyBuffers::new(config.input_buffer_size(), config.output_buffer_size());
        let stream = StreamOwned { conn, sock };
        Ok(Some(Either::B(Stream { buffers, stream })))
    }
}

/// What the steps before this one, a proxy's among them, left of the connection's limit: the
/// adapter counts from the moment it is set.
fn left(details: &ConnectionDetails<'_>) -> NextTimeout {
    let mut timeout = details.timeout;
    if let (time::Duration::Exact(limit), time::Instant::Exact(began), time::Instant::Exact(now)) =
        (timeout.after, details.now, (details.current_time)())
    {
        let spent = now.saturating_duration_since(began);
        timeout.after = limit.saturating_sub(spent).into();
    }
    timeout
}

struct Stream {
    buffers: LazyBuffers,
    stream: StreamOwned<ClientConnection, TransportAdapter>,
}

impl fmt::Debug for Stream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Stream")
    }
}

impl Transport for Stream {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        self.stream.get_mut().set_timeout(timeout);
        let output = self.buffers.output().get(..amount).unwrap_or_default();
        self.stream.write_all(output)?;
        // rustls takes the bytes though the socket refused their record, and tells it at the next
        // write alone.
        Ok(self.stream.flush()?)
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        self.stream.get_mut().set_timeout(timeout);
        let amount = self.stream.read(self.buffers.input_append_buf())?;
        self.buffers.input_appended(amount);
        Ok(amount > 0)
    }

    fn is_open(&mut self) -> bool {
        self.stream.get_mut().get_mut().is_open()
    }

    fn is_tls(&self) -> bool {
        true
    }
}

#[cfg(test)]
#[path = "client_tests.rs"]
mod tests;
