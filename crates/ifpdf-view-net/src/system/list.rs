//! The list of proxies of Windows, `[<scheme>=][<scheme>://]<server>[:<port>]` apart by semicolons
//! or spaces
//! (<https://learn.microsoft.com/en-us/windows/win32/api/winhttp/ns-winhttp-winhttp_proxy_info>),
//! and the exceptions to it.

/// The entries for `address`: those of its scheme, then those without one, which serve all
/// schemes that have none of their own
/// (<https://learn.microsoft.com/en-us/windows/win32/wininet/enabling-internet-functionality>).
/// Empty when the list names none; `direct://` for an address among the `exceptions`.
pub(super) fn entries(list: &str, exceptions: &str, address: &str) -> Vec<String> {
    let Some((scheme, rest)) = address.split_once("://") else {
        return Vec::new();
    };
    if excepted(exceptions, host(rest)) {
        return vec!["direct://".to_string()];
    }
    let of = |wanted: Option<&str>| {
        parts(list)
            .filter_map(|part| match (part.split_once('='), wanted) {
                (Some((of, server)), Some(wanted)) => {
                    of.eq_ignore_ascii_case(wanted).then_some(server)
                }
                (None, None) => Some(part),
                _ => None,
            })
            .filter_map(entry)
            .collect::<Vec<String>>()
    };
    let own = of(Some(scheme));
    match own.is_empty() {
        true => of(None),
        false => own,
    }
}

fn parts(list: &str) -> impl Iterator<Item = &str> {
    list.split([';', ' ', '\t', '\r', '\n'])
        .filter(|part| !part.is_empty())
}

/// The server of a part as an entry. `http://` and `https://` before it do not say how the proxy is
/// reached: the page of [`entries`] has the requests of `HTTP=https://jericho:99` go through an
/// HTTP proxy. A server with another scheme before it is no proxy we can ask.
fn entry(server: &str) -> Option<String> {
    let server = match server.split_once("://") {
        Some((scheme, server)) => {
            let http = ["http", "https"]
                .iter()
                .any(|s| scheme.eq_ignore_ascii_case(s));
            http.then_some(server)?
        }
        None => server,
    };
    let server = server.trim_end_matches('/');
    (!server.is_empty()).then(|| format!("http://{server}"))
}

/// The host of `<host>[:<port>]/…`, an IPv6 address in its brackets.
fn host(rest: &str) -> &str {
    let authority = rest.split('/').next().unwrap_or_default();
    match authority.rsplit_once(':') {
        Some((host, port)) if port.bytes().all(|b| b.is_ascii_digit()) => host,
        _ => authority,
    }
}

/// Whether `host` is among the exceptions: `*` stands for any characters, `<local>` for a name
/// without a period.
fn excepted(exceptions: &str, host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    parts(exceptions).any(|exception| match exception.to_ascii_lowercase().as_str() {
        "<local>" => !host.contains(['.', ':']),
        exception => matches(exception, &host),
    })
}

/// Whether `text` is `pattern`, its `*` standing for any characters.
fn matches(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let Some(mut rest) = text.strip_prefix(parts.next().unwrap_or_default()) else {
        return false;
    };
    let Some(last) = parts.next_back() else {
        // No `*`: the whole.
        return rest.is_empty();
    };
    for part in parts {
        let Some((_, after)) = rest.split_once(part) else {
            return false;
        };
        rest = after;
    }
    rest.ends_with(last)
}
