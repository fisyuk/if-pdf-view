//! The readers of the system's proxy. No setting of this
//! computer is read or changed.

use super::list::entries;


#[test]
fn the_list_of_windows() {
    let www = "https://www.office.test/";
    for (list, exceptions, address, expected) in [
        ("a.test:8080", "", www, &["http://a.test:8080"][..]),
        (
            "a.test:1;b.test:2 c.test",
            "",
            www,
            &["http://a.test:1", "http://b.test:2", "http://c.test"],
        ),
        (
            "http=a.test:1;HTTPS=b.test:2;c.test:3",
            "",
            www,
            &["http://b.test:2"],
        ),
        ("http=a.test:1;c.test:3", "", www, &["http://c.test:3"]),
        ("http=a.test:1;socks=b.test:2", "", www, &[]),
        ("https=https://a.test:1", "", www, &["http://a.test:1"]),
        ("http://a.test:1", "", www, &["http://a.test:1"]),
        ("socks5://a.test:1", "", www, &[]),
        ("a.test:1", "*.Office.test", www, &["direct://"]),
        ("a.test:1", "x.test;www.*.test", www, &["direct://"]),
        ("a.test:1", "office.test", www, &["http://a.test:1"]),
        ("a.test:1", "<local>", www, &["http://a.test:1"]),
        (
            "a.test:1",
            "x.test <local>",
            "https://intranet:444/",
            &["direct://"],
        ),
        (
            "a.test:1",
            "*.test",
            "https://www.office.test:444/",
            &["direct://"],
        ),
    ] {
        let found = entries(list, exceptions, address);
        assert_eq!(found, expected, "{list} but {exceptions} for {address}");
    }
}

/// A script's server on this machine; without a text it never answers. A system may try TLS
/// first, though the address is `http` (seen on macOS 27): that connection is closed at once.
#[cfg(any(windows, target_os = "macos"))]
fn script(text: Option<&'static str>) -> String {
    use std::io::Write as _;
    let port = crate::bench_tests::listen(move |mut stream| {
        if crate::bench_tests::head(&mut stream).is_empty() {
            return;
        }
        let Some(text) = text else {
            loop {
                std::thread::park();
            }
        };
        let length = text.len();
        let kind = "application/x-ns-proxy-autoconfig";
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\n\
             Connection: close\r\n\r\n{text}"
        );
    });
    format!("http://127.0.0.1:{port}/proxy.pac")
}



#[cfg(target_os = "macos")]
#[test]
fn the_proxies_of_macos() {
    use std::time::{Duration, Instant};

    use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFString, CFType};

    use super::macos::by_settings;

    let limit = Duration::from_secs(5);
    let yes = CFNumber::new_i32(1);
    let port = CFNumber::new_i32(8080);
    let server = CFString::from_static_str("a.test");
    let exceptions = ["*.office.test", "10.0.0.0/8"].map(CFString::from_static_str);
    let exceptions = CFArray::from_retained_objects(&exceptions);
    // The keys of `CFProxySupport.h`.
    let keys =
        ["HTTPSEnable", "HTTPSProxy", "HTTPSPort", "ExceptionsList"].map(CFString::from_static_str);
    let values: [&CFType; 4] = [&yes, &server, &port, exceptions.as_ref()];
    let manual = CFDictionary::from_slices(&keys.each_ref().map(|key| &**key), &values);
    for (address, expected) in [
        ("https://www.far.test/", "http://a.test:8080"),
        ("https://www.office.test/", "direct://"),
        ("https://10.1.2.3/", "direct://"),
    ] {
        let found = by_settings(manual.as_opaque(), address, limit);
        assert_eq!(found, [expected], "{address}");
    }

    let by_script = |script: &str, limit| {
        let script = CFString::from_str(script);
        let keys = ["ProxyAutoConfigEnable", "ProxyAutoConfigURLString"];
        let keys = keys.map(CFString::from_static_str);
        let values: [&CFType; 2] = [&yes, &script];
        let settings = CFDictionary::from_slices(&keys.each_ref().map(|key| &**key), &values);
        by_settings(settings.as_opaque(), "https://www.far.test/", limit)
    };
    let text = "function FindProxyForURL(url, host) {
        return host == 'www.far.test' ? 'PROXY a.test:8080; SOCKS b.test:1080; DIRECT' : 'DIRECT';
    }";
    let found = by_script(&script(Some(text)), limit);
    let expected = ["http://a.test:8080", "socks5h://b.test:1080", "direct://"];
    // The system may end its list by a "direct" of its own.
    assert_eq!(found[..3], expected, "{found:?}");
    let short = Duration::from_millis(300);
    let start = Instant::now();
    let found = by_script(&script(None), short);
    assert!(found.iter().all(|entry| entry == "direct://"), "{found:?}");
    assert!(start.elapsed() < limit, "the server that hangs is left");
}


#[cfg(windows)]
#[test]
fn the_script_of_windows() {
    use super::windows::by_script;

    let text = "function FindProxyForURL(url, host) {
        return host == 'www.far.test' ? 'PROXY a.test:8080; PROXY b.test:1' : 'DIRECT';
    }";
    let script = script(Some(text));
    let found = |address| by_script(false, Some(&script), address);
    assert_eq!(
        found("https://www.far.test/"),
        Some(vec![
            "http://a.test:8080".to_string(),
            "http://b.test:1".to_string()
        ])
    );
    assert_eq!(
        found("https://www.office.test/"),
        Some(vec!["direct://".to_string()])
    );
}
