//! The client against a server and a proxy of its own.
//!

use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::thread;
use std::time::{Duration, Instant};

use super::{Blocked, Client, Failure, Limits, Method, Proxy};
use crate::bench_tests::{
    BODY, Does, Socks, cannot_judge, head, listen, office, proxy, socks, with_authority,
    without_authority,
};
use crate::choice::Sources;
use crate::trust::System;

const LIMIT: Duration = Duration::from_secs(5);
const LIMITS: Limits = Limits {
    connect: LIMIT,
    write: LIMIT,
    read: LIMIT,
};

impl Proxy {
    /// The host of the proxy, for the tests of the choice.
    pub(crate) fn host(&self) -> &str {
        self.0.host()
    }
}

/// A client whose system names the proxy `by`.
fn client(by: String, trust: System) -> Client {
    limited(LIMITS, by, trust)
}

fn limited(limits: Limits, by: String, trust: System) -> Client {
    let sources = Sources {
        environment: Box::new(|| None),
        system: Arc::new(move |_, _, tell| tell(vec![by.clone()])),
        limit: LIMIT,
    };
    Client::with(limits, sources, trust)
}


#[test]
fn an_office_with_a_proxy_and_a_root_of_its_own() {
    let (port, heads) = proxy(Does::Joins(office()));
    let client = client(format!("http://127.0.0.1:{port}"), with_authority());
    let answer = client
        .send(Method::Get, "https://office.test/a", &[], None)
        .unwrap();
    assert_eq!(answer.status(), 200);
    assert_eq!(answer.whole(100).unwrap(), BODY.as_bytes());
    let heads = heads.lock().unwrap();
    let [head] = heads.as_slice() else {
        panic!("one connection: {heads:?}");
    };
    assert!(
        head.starts_with("CONNECT office.test:443 HTTP/1.1\r\n"),
        "{head}"
    );
    assert!(head.contains("\r\nUser-Agent: ifPDF-View\r\n"), "{head}");
}



#[test]
fn a_refusal_on_the_way() {
    let http = |status| ("http", proxy(Does::Answers(status)).0);
    let socks5 = |does| ("socks5h", socks(does));
    for (case, (scheme, port), blocked) in [
        ("407", http(407), Some(Blocked::ProxyPassword)),
        ("403", http(403), Some(Blocked::Proxy)),
        ("408", http(408), Some(Blocked::ProxyLater)),
        ("429", http(429), Some(Blocked::ProxyLater)),
        ("502", http(502), Some(Blocked::ProxyLater)),
        // No later try gives this proxy the method.
        ("501", http(501), Some(Blocked::Proxy)),
        (
            "a refused password",
            socks5(Socks::Password),
            Some(Blocked::ProxyPassword),
        ),
        ("not allowed", socks5(Socks::Reply(2)), Some(Blocked::Proxy)),
        ("no host", socks5(Socks::Reply(4)), None),
        (
            "a certificate",
            ("http", proxy(Does::Joins(office())).0),
            Some(Blocked::Certificate),
        ),
    ] {
        let by = format!("{scheme}://person:secret@127.0.0.1:{port}");
        let failure: Failure = client(by, without_authority())
            .send(Method::Get, "https://office.test/a", &[], None)
            .err()
            .unwrap_or_else(|| panic!("{case}: an answer"));
        assert_eq!(failure.blocked(), blocked, "{case}: {failure:?}");
        assert!(!failure.useless(), "{case}");
        let told = format!("{failure} {failure:?}");
        for word in ["office", "127.0.0.1", &port.to_string(), "person", "secret"] {
            assert!(!told.contains(word), "{case}: {told}");
        }
    }
}



#[test]
fn a_system_that_cannot_judge() {
    for has_verifier in [false, true] {
        let (port, _) = proxy(Does::Joins(office()));
        let by = format!("http://127.0.0.1:{port}");
        let failure = client(by, cannot_judge(has_verifier))
            .send(Method::Get, "https://office.test/a", &[], None)
            .err()
            .expect("refused");
        let blocked = failure.blocked();
        assert_eq!(blocked, Some(Blocked::Certificate), "{has_verifier}");
    }
}

/// `PATCH` (RFC 5789) arrives with its body and the length of it; without one it says it is empty.
#[test]
fn a_patch() {
    let (tells, told) = channel();
    let port = listen(move |mut stream| {
        let head = head(&mut stream).to_ascii_lowercase();
        let length = head
            .split_once("\r\ncontent-length: ")
            .and_then(|(_, rest)| rest.split_once('\r'))
            .and_then(|(length, _)| length.parse().ok());
        let mut body = vec![0; length.unwrap_or(0)];
        stream.read_exact(&mut body).unwrap();
        tells.send((head, length, body)).unwrap();
        let _ = stream.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
    });
    let client = client("direct://".to_string(), with_authority());
    let address = format!("http://127.0.0.1:{port}/a");
    for sent in [Some("changed"), None] {
        let length = sent.map(|sent| sent.len().to_string());
        let headers: Vec<_> = length
            .iter()
            .map(|length| ("Content-Length", length.as_str()))
            .collect();
        let body = sent.map(|sent| Box::new(sent.as_bytes()) as Box<dyn Read>);
        let answer = client
            .send(Method::Patch, &address, &headers, body)
            .unwrap();
        assert_eq!(answer.status(), 204, "{sent:?}");
        let (head, length, body) = told.recv_timeout(LIMIT).unwrap();
        assert!(head.starts_with("patch /a http/1.1\r\n"), "{head}");
        let sent = sent.unwrap_or_default().as_bytes();
        assert_eq!(length, Some(sent.len()), "{head}");
        assert_eq!(body, sent, "{head}");
    }
}

/// The limit of the connection holds a proxy's answer and the TLS after it together: a slow proxy
/// with a mute server behind it does not get the limit twice.
#[test]
fn a_slow_proxy_and_a_mute_server_share_the_limit() {
    let connect = Duration::from_secs(2);
    let slow = Duration::from_millis(1500);
    let mute = listen(|mut stream| {
        let _ = std::io::copy(&mut stream, &mut std::io::sink());
    });
    let (port, _) = proxy(Does::JoinsAfter(slow, mute));
    let limits = Limits { connect, ..LIMITS };
    let client = limited(limits, format!("http://127.0.0.1:{port}"), with_authority());
    let began = Instant::now();
    let answer = client.send(Method::Get, "https://office.test/a", &[], None);
    let took = began.elapsed();
    assert_eq!(answer.err().expect("no answer").kind(), "Timeout");
    assert!(took < connect + slow, "{took:?}");
}



#[test]
fn the_kinds_of_a_systems_proxy() {
    use ureq::ProxyProtocol::{Http, Https, Socks4, Socks4A, Socks5h};
    let one = |entry: &str| Proxy::first(&[entry.to_string()]);
    for (kind, protocol) in [
        ("http", Http),
        ("https", Https),
        ("socks", Socks5h),
        ("socks5", Socks5h),
        ("SOCKS5H", Socks5h),
        ("socks4a", Socks4A),
        ("socks4", Socks4),
    ] {
        let proxy = one(&format!("{kind}://a.test:8080")).expect(kind).0;
        assert_eq!(proxy.protocol(), protocol, "{kind}");
        assert_eq!((proxy.host(), proxy.port()), ("a.test", 8080), "{kind}");
    }
    for none in ["direct://", "quic://a.test:8080", "http://", "a.test:8080"] {
        assert!(one(none).is_none(), "{none}");
    }
    let first = |entries: &[&str]| {
        let entries: Vec<String> = entries.iter().map(|entry| entry.to_string()).collect();
        Proxy::first(&entries).map(|proxy| proxy.0.host().to_string())
    };
    assert_eq!(
        first(&["quic://a.test:1", "http://b.test:1", "http://c.test:1"]).as_deref(),
        Some("b.test")
    );
    assert_eq!(first(&["direct://", "http://b.test:1"]), None);
}



#[test]
fn the_end_of_a_client_ends_its_wait() {
    let (reads, reading) = channel();
    let sources = Sources {
        environment: Box::new(|| None),
        system: Arc::new(move |_, _, _| {
            reads.send(()).unwrap();
            loop {
                thread::park();
            }
        }),
        limit: Duration::from_secs(60),
    };
    let client = Client::with(LIMITS, sources, with_authority());
    let of_send = client.clone();
    let (ends, ended) = channel();
    thread::spawn(move || {
        let answer = of_send.send(Method::Get, "https://192.0.2.1/", &[], None);
        ends.send(answer.map(|_| ())).unwrap();
    });
    reading.recv_timeout(LIMIT).expect("the settings are read");
    client.shutdown();
    let answer = ended.recv_timeout(LIMIT).expect("the request ended");
    assert_eq!(answer.expect_err("ended").kind(), "NotConnected");
}
