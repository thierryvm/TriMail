//! One-shot HTTP listener on the loopback interface that receives the
//! authorization code at the end of the PKCE sign-in (see ADR 0004).
//!
//! Rules enforced here:
//! - bound to `127.0.0.1` on a port chosen by the OS, never `0.0.0.0`, and
//!   to `[::1]` on the same port: the redirect URI says `localhost`, which a
//!   browser may resolve to either address, so no other local process may
//!   hold the IPv6 side and catch the code. Whether IPv6 is usable is probed
//!   once, on a port of its own; when it is, any failure to bind `[::1]` on
//!   the chosen port (taken, or denied because another process holds the
//!   wildcard `[::]` there) starts the whole bind over on a new port, and
//!   gives up after a few tries. Only when the IPv6 loopback cannot be used
//!   at all does IPv4 alone suffice, since nobody can listen there either;
//! - only `GET /` with a `Host` of `localhost:<port>`, `127.0.0.1:<port>` or
//!   `[::1]:<port>` is considered (protection against DNS rebinding);
//! - a request whose `state` does not match is answered and ignored;
//! - one connection gets a bounded time, so a slow client cannot stall it;
//! - the first valid answer (code or error) ends the wait, with a deadline;
//! - the page sent back is static and never echoes the request.

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddrV4, SocketAddrV6, TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use oauth2::AuthorizationCode;
use zeroize::{Zeroize, Zeroizing};

/// Largest request read from the browser, in bytes.
const MAX_REQUEST_LEN: usize = 8 * 1024;

/// How long one connection may take to send its request.
const IO_TIMEOUT: Duration = Duration::from_secs(5);

/// Pause between two checks for a new connection.
const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// Ports tried while `[::1]` cannot be bound on the port picked for IPv4.
const BIND_ATTEMPTS: usize = 8;

/// Longest OAuth error code relayed to the user.
const MAX_ERROR_CODE_LEN: usize = 64;

const SECURITY_HEADERS: &str = "Content-Type: text/html; charset=utf-8\r\n\
Cache-Control: no-store\r\n\
Connection: close\r\n\
Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\n\
Referrer-Policy: no-referrer\r\n\
X-Content-Type-Options: nosniff\r\n";

const PAGE_SUCCESS: &str = "<!doctype html><html lang=\"fr\"><head><meta charset=\"utf-8\">\
<title>TriMail</title><style>body{font-family:sans-serif;margin:3em}</style></head>\
<body><h1>Connexion réussie</h1><p>Tu peux fermer cet onglet et revenir au terminal.</p>\
</body></html>";

const PAGE_FAILURE: &str = "<!doctype html><html lang=\"fr\"><head><meta charset=\"utf-8\">\
<title>TriMail</title><style>body{font-family:sans-serif;margin:3em}</style></head>\
<body><h1>Connexion interrompue</h1><p>Reviens au terminal pour voir ce qui s'est passé.</p>\
</body></html>";

/// Why the code could not be received. Variants never carry the code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LoopbackError {
    /// The local port could not be opened.
    #[error("impossible d'ouvrir un port local pour recevoir la réponse ({0})")]
    Bind(ErrorKind),
    /// Waiting for connections failed.
    #[error("erreur réseau locale pendant l'attente de la réponse ({0})")]
    Io(ErrorKind),
    /// No answer came before the deadline.
    #[error("pas de réponse du navigateur dans le délai imparti")]
    Timeout,
    /// Microsoft returned an error (consent refused, for example).
    #[error("Microsoft a refusé la connexion (code : {0})")]
    Denied(String),
}

fn bind_err(e: std::io::Error) -> LoopbackError {
    LoopbackError::Bind(e.kind())
}

/// The listener, bound and waiting for the browser to come back.
#[derive(Debug)]
pub struct Listener {
    v4: TcpListener,
    /// `None` only when the IPv6 loopback cannot be used on this system.
    v6: Option<TcpListener>,
    port: u16,
}

impl Listener {
    /// Binds `127.0.0.1` on a port chosen by the OS, and `[::1]` on the
    /// same port.
    ///
    /// # Errors
    ///
    /// Returns [`LoopbackError::Bind`] when no port can be opened.
    pub fn bind() -> Result<Self, LoopbackError> {
        // Decided once, on a port of its own: an error on a specific port
        // must never be read as "no IPv6 here", or a process squatting the
        // wildcard `[::]` on that port would receive the redirect.
        let ipv6_usable =
            TcpListener::bind(SocketAddrV6::new(Ipv6Addr::LOCALHOST, 0, 0, 0)).is_ok();
        for _ in 0..BIND_ATTEMPTS {
            let v4 =
                TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)).map_err(bind_err)?;
            let port = v4.local_addr().map_err(bind_err)?.port();
            if let Some(listener) = Self::complete(v4, port, ipv6_usable, TcpListener::bind)? {
                return Ok(listener);
            }
        }
        Err(LoopbackError::Bind(ErrorKind::AddrInUse))
    }

    /// Adds `[::1]` on `port` to an IPv4 listener already bound there.
    /// `Ok(None)` means this port cannot be used safely: try another one.
    fn complete(
        v4: TcpListener,
        port: u16,
        ipv6_usable: bool,
        bind_v6: impl FnOnce(SocketAddrV6) -> std::io::Result<TcpListener>,
    ) -> Result<Option<Self>, LoopbackError> {
        let v6 = if ipv6_usable {
            match bind_v6(SocketAddrV6::new(Ipv6Addr::LOCALHOST, port, 0, 0)) {
                Ok(v6) => Some(v6),
                // Taken, or denied (Windows WSAEACCES when another process
                // holds `[::]` on this port): fail closed for this port.
                Err(_) => return Ok(None),
            }
        } else {
            // The IPv6 loopback cannot be used at all, so no one else can
            // listen there either; the browser falls back to 127.0.0.1.
            None
        };
        v4.set_nonblocking(true).map_err(bind_err)?;
        if let Some(v6) = &v6 {
            v6.set_nonblocking(true).map_err(bind_err)?;
        }
        Ok(Some(Self { v4, v6, port }))
    }

    fn sockets(&self) -> impl Iterator<Item = &TcpListener> {
        std::iter::once(&self.v4).chain(self.v6.as_ref())
    }

    /// The port the listener is bound to.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The redirect URI registered in Entra, with this listener's port.
    #[must_use]
    pub fn redirect_uri(&self) -> String {
        format!("http://localhost:{}", self.port)
    }

    /// Blocks until a valid answer arrives or `timeout` runs out, then
    /// closes the listener. Requests that are not the redirect (wrong path,
    /// wrong host, other method) get a 4xx and are otherwise ignored.
    ///
    /// # Errors
    ///
    /// Returns [`LoopbackError`] on timeout, an error sent back by
    /// Microsoft, or a socket failure. A request with a wrong `state` is
    /// answered with a 400 and ignored, so a local page cannot end the wait.
    pub fn wait_for_code(
        self,
        expected_state: &str,
        timeout: Duration,
    ) -> Result<AuthorizationCode, LoopbackError> {
        let deadline = Instant::now() + timeout;
        loop {
            let mut idle = true;
            for socket in self.sockets() {
                match socket.accept() {
                    Ok((stream, _)) => {
                        idle = false;
                        if Instant::now() >= deadline {
                            return Err(LoopbackError::Timeout);
                        }
                        if let Some(result) = self.handle(stream, expected_state, deadline) {
                            return result;
                        }
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                    // A peer that reset before being accepted (browser
                    // preconnect, stray RST) must not end the wait.
                    Err(e)
                        if matches!(
                            e.kind(),
                            ErrorKind::Interrupted
                                | ErrorKind::ConnectionReset
                                | ErrorKind::ConnectionAborted
                        ) =>
                    {
                        idle = false;
                    }
                    Err(e) => return Err(LoopbackError::Io(e.kind())),
                }
            }
            if idle {
                if Instant::now() >= deadline {
                    return Err(LoopbackError::Timeout);
                }
                thread::sleep(POLL_INTERVAL);
            }
        }
    }

    /// Serves one connection. `None` means "not the redirect, keep waiting".
    ///
    /// The whole connection gets at most [`IO_TIMEOUT`], and never runs past
    /// the global `deadline`, so a client that trickles bytes cannot hold
    /// the single-threaded listener.
    fn handle(
        &self,
        mut stream: TcpStream,
        expected_state: &str,
        deadline: Instant,
    ) -> Option<Result<AuthorizationCode, LoopbackError>> {
        let conn_deadline = deadline.min(Instant::now() + IO_TIMEOUT);
        // A connection that misbehaves is dropped; it must not end the wait.
        if stream.set_nonblocking(false).is_err() {
            return None;
        }
        // The request line carries the authorization code: the buffer is
        // wiped when it goes out of scope, on every path.
        let raw = read_request(&mut stream, conn_deadline)?;
        // The answer must not outlive the connection's own deadline either.
        let write_budget = conn_deadline
            .saturating_duration_since(Instant::now())
            .max(Duration::from_millis(1));
        if stream.set_write_timeout(Some(write_budget)).is_err() {
            return None;
        }
        match evaluate(&raw, self.port, expected_state) {
            Outcome::Ignore(status) => {
                respond(&mut stream, status, PAGE_FAILURE);
                None
            }
            Outcome::Code(code) => {
                respond(&mut stream, "200 OK", PAGE_SUCCESS);
                Some(Ok(AuthorizationCode::new(code)))
            }
            Outcome::Fail(err) => {
                respond(&mut stream, "400 Bad Request", PAGE_FAILURE);
                Some(Err(err))
            }
        }
    }
}

/// What to do with one request.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// Not the redirect: answer with this status and keep waiting.
    Ignore(&'static str),
    /// The authorization code.
    Code(String),
    /// The redirect, but the sign-in failed.
    Fail(LoopbackError),
}

/// Size of one read from the socket.
const READ_CHUNK: usize = 1024;

/// Reads the request head, up to [`MAX_REQUEST_LEN`] bytes, before
/// `deadline`. Each read waits only for the time left, so the total time
/// spent on one connection is bounded however the bytes are spaced.
///
/// The buffer is sized up front so it never moves (a move would leave an
/// unwiped copy of the code behind), and both it and the read chunk are
/// wiped when dropped.
fn read_request(stream: &mut TcpStream, deadline: Instant) -> Option<Zeroizing<Vec<u8>>> {
    let mut buf = Zeroizing::new(Vec::with_capacity(MAX_REQUEST_LEN + READ_CHUNK));
    let mut chunk = Zeroizing::new([0_u8; READ_CHUNK]);
    loop {
        let remaining = deadline.checked_duration_since(Instant::now())?;
        if remaining.is_zero() {
            return None;
        }
        stream.set_read_timeout(Some(remaining)).ok()?;
        let n = stream.read(chunk.as_mut_slice()).ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(chunk.get(..n)?);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
        if buf.len() > MAX_REQUEST_LEN {
            return None;
        }
    }
    Some(buf)
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let response = format!(
        "HTTP/1.1 {status}\r\n{SECURITY_HEADERS}Content-Length: {}\r\n\r\n{body}",
        body.len()
    );
    // The browser may already be gone; nothing useful to do on failure.
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

/// Decides what a raw request means. Pure, so it can be tested.
fn evaluate(raw: &[u8], port: u16, expected_state: &str) -> Outcome {
    let Ok(text) = std::str::from_utf8(raw) else {
        return Outcome::Ignore("400 Bad Request");
    };
    let mut lines = text.split("\r\n");
    let Some(request_line) = lines.next() else {
        return Outcome::Ignore("400 Bad Request");
    };
    let mut parts = request_line.split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Outcome::Ignore("400 Bad Request");
    };
    if !version.starts_with("HTTP/1.") {
        return Outcome::Ignore("400 Bad Request");
    }
    if !host_is_allowed(lines.take_while(|l| !l.is_empty()), port) {
        return Outcome::Ignore("400 Bad Request");
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != "/" {
        return Outcome::Ignore("404 Not Found");
    }
    if method != "GET" {
        return Outcome::Ignore("405 Method Not Allowed");
    }
    let Some(params) = parse_query(query) else {
        return Outcome::Ignore("400 Bad Request");
    };
    let get = |name: &str| {
        params
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    };
    // Without a state this cannot be the redirect (favicon probes, etc.).
    let Some(state) = get("state") else {
        return Outcome::Ignore("400 Bad Request");
    };
    // A wrong state is not ours: answer and keep waiting, so a page that
    // guesses the port cannot abort a sign-in in progress.
    if !constant_time_eq(state.as_bytes(), expected_state.as_bytes()) {
        return Outcome::Ignore("400 Bad Request");
    }
    if let Some(error) = get("error") {
        return Outcome::Fail(LoopbackError::Denied(safe_error_code(error)));
    }
    match get("code") {
        Some(code) if !code.is_empty() => Outcome::Code(code.to_owned()),
        _ => Outcome::Fail(LoopbackError::Denied("missing_code".to_owned())),
    }
}

/// Accepts exactly one `Host` header equal to `localhost:<port>`,
/// `127.0.0.1:<port>` or `[::1]:<port>` (case-insensitive name and host).
fn host_is_allowed<'a>(headers: impl Iterator<Item = &'a str>, port: u16) -> bool {
    let mut hosts = headers.filter_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("host")
            .then(|| value.trim())
    });
    let (Some(host), None) = (hosts.next(), hosts.next()) else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    host == format!("localhost:{port}")
        || host == format!("127.0.0.1:{port}")
        || host == format!("[::1]:{port}")
}

/// Decoded query parameters. They include the authorization code and the
/// state, so every key and value is wiped when the list is dropped.
struct QueryParams(Vec<(String, String)>);

impl Drop for QueryParams {
    fn drop(&mut self) {
        for (key, value) in &mut self.0 {
            key.zeroize();
            value.zeroize();
        }
    }
}

impl std::ops::Deref for QueryParams {
    type Target = [(String, String)];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// Splits and decodes a query string. Returns `None` when a value is badly
/// encoded or a parameter appears twice (parameter pollution).
fn parse_query(query: &str) -> Option<QueryParams> {
    let mut params = QueryParams(Vec::new());
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let key = percent_decode(k)?;
        let duplicate = params.iter().any(|(existing, _)| *existing == key);
        // Pushed before any early return, so the drop wipes them too.
        params.0.push((key, String::new()));
        let value = percent_decode(v)?;
        if let Some(last) = params.0.last_mut() {
            last.1 = value;
        }
        if duplicate {
            return None;
        }
    }
    Some(params)
}

/// Decodes `application/x-www-form-urlencoded` text (`%XX` and `+`).
fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        match b {
            b'%' => {
                let hi = hex_value(*bytes.get(i + 1)?)?;
                let lo = hex_value(*bytes.get(i + 2)?)?;
                out.push(hi << 4 | lo);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            _ => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out)
        .map_err(|err| err.into_bytes().zeroize())
        .ok()
}

fn hex_value(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Keeps an OAuth error code only if it looks like one (`[a-z_]`), so a
/// forged request cannot print arbitrary text in the terminal.
fn safe_error_code(raw: &str) -> String {
    if !raw.is_empty()
        && raw.len() <= MAX_ERROR_CODE_LEN
        && raw.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
    {
        raw.to_owned()
    } else {
        "unknown_error".to_owned()
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0_u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;

    const PORT: u16 = 51_234;
    const STATE: &str = "s7aTe-xyz";

    fn request(target: &str, host: &str) -> Vec<u8> {
        format!("GET {target} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: test\r\n\r\n").into_bytes()
    }

    fn eval(target: &str, host: &str) -> Outcome {
        evaluate(&request(target, host), PORT, STATE)
    }

    #[test]
    fn accepts_code_with_matching_state() {
        let out = eval("/?code=M.C5_abc%2Bdef&state=s7aTe-xyz", "localhost:51234");
        assert_eq!(out, Outcome::Code("M.C5_abc+def".to_owned()));
    }

    #[test]
    fn accepts_numeric_loopback_host() {
        let out = eval("/?state=s7aTe-xyz&code=abc", "127.0.0.1:51234");
        assert_eq!(out, Outcome::Code("abc".to_owned()));
    }

    #[test]
    fn accepts_ipv6_loopback_host() {
        let out = eval("/?state=s7aTe-xyz&code=abc", "[::1]:51234");
        assert_eq!(out, Outcome::Code("abc".to_owned()));
    }

    #[test]
    fn ignores_mismatched_state() {
        let out = eval("/?code=abc&state=other", "localhost:51234");
        assert_eq!(out, Outcome::Ignore("400 Bad Request"));
        let out = eval("/?error=access_denied&state=other", "localhost:51234");
        assert_eq!(out, Outcome::Ignore("400 Bad Request"));
    }

    #[test]
    fn ignores_foreign_host_dns_rebinding() {
        for host in [
            "evil.example:51234",
            "localhost:1",
            "localhost",
            "127.0.0.2:51234",
            "[::2]:51234",
            "[::1]:1",
            "::1:51234",
        ] {
            let out = eval("/?code=abc&state=s7aTe-xyz", host);
            assert_eq!(out, Outcome::Ignore("400 Bad Request"), "{host}");
        }
    }

    #[test]
    fn ignores_duplicate_host_headers() {
        let raw =
            b"GET /?code=a&state=s7aTe-xyz HTTP/1.1\r\nHost: localhost:51234\r\nHost: evil\r\n\r\n";
        assert_eq!(
            evaluate(raw, PORT, STATE),
            Outcome::Ignore("400 Bad Request")
        );
    }

    #[test]
    fn ignores_other_paths_and_methods() {
        assert_eq!(
            eval("/favicon.ico", "localhost:51234"),
            Outcome::Ignore("404 Not Found")
        );
        let raw = b"POST /?code=a&state=s7aTe-xyz HTTP/1.1\r\nHost: localhost:51234\r\n\r\n";
        assert_eq!(
            evaluate(raw, PORT, STATE),
            Outcome::Ignore("405 Method Not Allowed")
        );
        assert_eq!(
            eval("/", "localhost:51234"),
            Outcome::Ignore("400 Bad Request")
        );
    }

    #[test]
    fn ignores_duplicate_parameters() {
        let out = eval("/?code=a&code=b&state=s7aTe-xyz", "localhost:51234");
        assert_eq!(out, Outcome::Ignore("400 Bad Request"));
    }

    #[test]
    fn relays_only_safe_error_codes() {
        let out = eval("/?error=access_denied&state=s7aTe-xyz", "localhost:51234");
        assert_eq!(
            out,
            Outcome::Fail(LoopbackError::Denied("access_denied".to_owned()))
        );
        let out = eval("/?error=%1B%5B31mpwned&state=s7aTe-xyz", "localhost:51234");
        assert_eq!(
            out,
            Outcome::Fail(LoopbackError::Denied("unknown_error".to_owned()))
        );
    }

    #[test]
    fn percent_decoding() {
        assert_eq!(percent_decode("a%20b+c").as_deref(), Some("a b c"));
        assert_eq!(percent_decode("%e2%82%ac").as_deref(), Some("€"));
        assert_eq!(percent_decode("%"), None);
        assert_eq!(percent_decode("%4"), None);
        assert_eq!(percent_decode("%zz"), None);
        assert_eq!(percent_decode("%ff"), None); // not UTF-8
    }

    #[test]
    fn redirect_uri_uses_localhost_and_bound_port() {
        let listener = Listener::bind().unwrap();
        assert_eq!(
            listener.redirect_uri(),
            format!("http://localhost:{}", listener.port())
        );
        let v4 = listener.v4.local_addr().unwrap();
        assert_eq!(v4.ip(), std::net::IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_eq!(v4.port(), listener.port());
        if let Some(v6) = &listener.v6 {
            let v6 = v6.local_addr().unwrap();
            assert_eq!(v6.ip(), std::net::IpAddr::V6(Ipv6Addr::LOCALHOST));
            assert_eq!(v6.port(), listener.port());
        }
    }

    #[test]
    fn ipv6_side_cannot_be_taken_by_another_process() {
        let listener = Listener::bind().unwrap();
        if listener.v6.is_none() {
            return; // no IPv6 loopback on this machine
        }
        let port = listener.port();
        assert!(TcpListener::bind((Ipv6Addr::LOCALHOST, port)).is_err());
        assert!(TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_err());
    }

    #[test]
    fn port_is_dropped_when_ipv6_loopback_bind_fails_for_any_reason() {
        // Windows answers WSAEACCES (PermissionDenied), not AddrInUse, when
        // another process holds `[::]` on the port with SO_EXCLUSIVEADDRUSE
        // or under another account. Neither error may leave IPv4 alone.
        for kind in [
            ErrorKind::PermissionDenied,
            ErrorKind::AddrInUse,
            ErrorKind::AddrNotAvailable,
        ] {
            let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let port = v4.local_addr().unwrap().port();
            let out = Listener::complete(v4, port, true, |_| Err(kind.into())).unwrap();
            assert!(
                out.is_none(),
                "{kind:?} must not give an IPv4-only listener"
            );
        }
    }

    #[test]
    fn ipv4_alone_only_when_ipv6_loopback_is_unusable() {
        let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = v4.local_addr().unwrap().port();
        let out = Listener::complete(v4, port, false, |_| panic!("must not bind [::1]"));
        let listener = out.unwrap().unwrap();
        assert!(listener.v6.is_none());
        assert_eq!(listener.port(), port);
    }

    #[test]
    fn end_to_end_over_ipv6_loopback() {
        let listener = Listener::bind().unwrap();
        if listener.v6.is_none() {
            return; // no IPv6 loopback on this machine
        }
        let port = listener.port();
        let client = thread::spawn(move || {
            let mut s = TcpStream::connect((Ipv6Addr::LOCALHOST, port)).unwrap();
            let req = format!(
                "GET /?code=v6-code&state=s7aTe-xyz HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n"
            );
            s.write_all(req.as_bytes()).unwrap();
            let mut resp = String::new();
            s.read_to_string(&mut resp).unwrap();
            assert!(resp.starts_with("HTTP/1.1 200"));
        });
        let code = listener
            .wait_for_code(STATE, Duration::from_secs(10))
            .unwrap();
        client.join().unwrap();
        assert_eq!(code.secret(), "v6-code");
    }

    #[test]
    fn end_to_end_over_a_real_socket() {
        let listener = Listener::bind().unwrap();
        let port = listener.port();
        let client = thread::spawn(move || {
            // A stray probe first, then the real redirect.
            for target in ["/favicon.ico", "/?code=the-code&state=s7aTe-xyz"] {
                let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
                let req = format!("GET {target} HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n");
                s.write_all(req.as_bytes()).unwrap();
                let mut resp = String::new();
                s.read_to_string(&mut resp).unwrap();
                assert!(!resp.contains("the-code"), "response must not echo input");
            }
        });
        let code = listener
            .wait_for_code(STATE, Duration::from_secs(10))
            .unwrap();
        client.join().unwrap();
        assert_eq!(code.secret(), "the-code");
    }

    #[test]
    fn slow_client_is_dropped_at_the_deadline() {
        let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = server.local_addr().unwrap().port();
        let client = thread::spawn(move || {
            let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
            // Trickle bytes and never finish the request head.
            for _ in 0..20 {
                if s.write_all(b"G").is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
        });
        let (mut stream, _) = server.accept().unwrap();
        let start = Instant::now();
        let out = read_request(&mut stream, start + Duration::from_millis(200));
        assert!(out.is_none());
        assert!(start.elapsed() < Duration::from_millis(800));
        drop(stream);
        client.join().unwrap();
    }

    #[test]
    fn times_out_without_answer() {
        let listener = Listener::bind().unwrap();
        let out = listener.wait_for_code(STATE, Duration::from_millis(100));
        assert_eq!(out.err(), Some(LoopbackError::Timeout));
    }
}
