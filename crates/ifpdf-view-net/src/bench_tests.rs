//! The other side of the tests, all on this machine: a server that speaks TLS for `office.test`,
//! a proxy that notes what it is asked, and the roots of the test authority.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{
    DigitallySignedStruct, Error, RootCertStore, ServerConfig, ServerConnection, SignatureScheme,
    StreamOwned,
};

use crate::trust::{self, System};

const ROOT: &[u8] = include_bytes!("../tests/authority/root.der");
const OFFICE: &[u8] = include_bytes!("../tests/authority/office.der");
const KEY: &[u8] = include_bytes!("../tests/authority/office.key.der");

/// What the server answers to every request.
pub(crate) const BODY: &str = "of the office";

/// Serves every connection to a new port by `serve`, each on a thread of its own.
pub(crate) fn listen(serve: impl Fn(TcpStream) + Send + Sync + 'static) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let serve = Arc::new(serve);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let serve = Arc::clone(&serve);
            thread::spawn(move || serve(stream));
        }
    });
    port
}

/// A request's head, to its empty line; empty for one that is no text, a TLS client's hello.
pub(crate) fn head(stream: &mut impl Read) -> String {
    let mut head = Vec::new();
    let mut byte = [0];
    while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
        if !byte[0].is_ascii() || byte[0] == 0x16 {
            return String::new();
        }
        head.push(byte[0]);
    }
    String::from_utf8(head).unwrap()
}

/// The server of `office.test`, its certificate signed by the test authority.
pub(crate) fn office() -> u16 {
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(KEY));
    let config = ServerConfig::builder_with_provider(trust::provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![CertificateDer::from(OFFICE)], key)
        .unwrap();
    let config = Arc::new(config);
    listen(move |stream| {
        let conn = ServerConnection::new(Arc::clone(&config)).unwrap();
        let mut stream = StreamOwned::new(conn, stream);
        if head(&mut stream).is_empty() {
            return;
        }
        let length = BODY.len();
        let answer = format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n{BODY}");
        let _ = stream.write_all(answer.as_bytes());
        stream.conn.send_close_notify();
        let _ = stream.flush();
    })
}

/// What an HTTP proxy does with a `CONNECT`.
#[derive(Clone, Copy)]
pub(crate) enum Does {
    /// Joins it to this port, whatever the host asked for.
    Joins(u16),
    /// The same, this long after it was asked.
    JoinsAfter(Duration, u16),
    /// Answers with this status.
    Answers(u16),
}

/// An HTTP proxy: its port and the heads it was sent.
pub(crate) fn proxy(does: Does) -> (u16, Arc<Mutex<Vec<String>>>) {
    let heads: Arc<Mutex<Vec<String>>> = Arc::default();
    let noted = Arc::clone(&heads);
    let port = listen(move |mut stream| {
        let asked = head(&mut stream);
        noted.lock().unwrap().push(asked);
        match does {
            Does::Answers(status) => {
                let _ = write!(stream, "HTTP/1.1 {status} No\r\nContent-Length: 0\r\n\r\n");
            }
            Does::Joins(port) | Does::JoinsAfter(_, port) => {
                if let Does::JoinsAfter(wait, _) = does {
                    thread::sleep(wait);
                }
                let server = TcpStream::connect(("127.0.0.1", port)).unwrap();
                let _ = stream.write_all(b"HTTP/1.1 200 Joined\r\n\r\n");
                let pipe = |mut from: TcpStream, mut to: TcpStream| {
                    let _ = std::io::copy(&mut from, &mut to);
                    let _ = to.shutdown(Shutdown::Write);
                };
                let back = (server.try_clone().unwrap(), stream.try_clone().unwrap());
                thread::spawn(move || pipe(back.0, back.1));
                pipe(stream, server);
            }
        }
    });
    (port, heads)
}

/// What a SOCKS5 proxy answers.
#[derive(Clone, Copy)]
pub(crate) enum Socks {
    /// It asks for a name and a password and refuses them.
    Password,
    /// It takes no method, then this reply of RFC 1928, section 6.
    Reply(u8),
}

pub(crate) fn socks(does: Socks) -> u16 {
    listen(move |mut stream| {
        let mut read = |count: usize| {
            let mut bytes = vec![0; count];
            stream.read_exact(&mut bytes).map(|()| bytes)
        };
        // The version and how many methods, then the methods.
        let Ok(count) = read(2).map(|b| usize::from(b[1])) else {
            return;
        };
        let _ = read(count);
        match does {
            Socks::Password => {
                stream.write_all(&[5, 2]).unwrap();
                // Read whole: a socket closed with bytes unread drops the answer too.
                let mut asked = [0; 256];
                let _ = stream.read(&mut asked);
                let _ = stream.write_all(&[1, 1]);
            }
            Socks::Reply(reply) => {
                stream.write_all(&[5, 0]).unwrap();
                let mut asked = [0; 256];
                let _ = stream.read(&mut asked);
                let _ = stream.write_all(&[5, reply, 0, 1, 0, 0, 0, 0, 0, 0]);
            }
        }
    })
}

/// A system that trusts the certificate `root` alone.
fn trusts(root: &'static [u8]) -> System {
    Box::new(move || {
        let mut roots = RootCertStore::empty();
        roots.add(CertificateDer::from(root))?;
        let verifier =
            WebPkiServerVerifier::builder_with_provider(Arc::new(roots), trust::provider());
        Ok(verifier.build().unwrap())
    })
}

/// A system with the test authority among its roots.
pub(crate) fn with_authority() -> System {
    trusts(ROOT)
}

/// The system without it: the real one, but on Windows, which may ask the network for a root it
/// does not know.
pub(crate) fn without_authority() -> System {
    match cfg!(windows) {
        true => trusts(OFFICE),
        false => trust::system(),
    }
}

/// A system that cannot judge: its verifier answers with a failure of its own, or there is none.
pub(crate) fn cannot_judge(has_verifier: bool) -> System {
    Box::new(move || match has_verifier {
        true => Ok(Arc::new(Fails)),
        false => Err(fault()),
    })
}

fn fault() -> Error {
    Error::General("no judgment".to_string())
}

#[derive(Debug)]
struct Fails;

impl ServerCertVerifier for Fails {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        Err(fault())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(fault())
    }

    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(fault())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        Vec::new()
    }
}
