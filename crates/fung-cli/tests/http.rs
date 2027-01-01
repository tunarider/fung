//! The `http` client and server against fake peers: status, headers and
//! body, the three ways a body ends (`Content-Length`, chunked, the
//! connection closing), responses without a body, multi-byte text split
//! across reads, the request the client writes, timeouts, refused
//! connections, bad URLs, argument errors, malformed responses,
//! redirects, proxies, and the server's answers to raw requests.
//!
//! The fake server is plain `std::net` code in this test: it reads one
//! request (headers and a `Content-Length` body), records its raw bytes,
//! and answers with a scripted reply. What the client printed (stdout,
//! stderr, exit status) and the requests it wrote are kept in
//! `expected/http/`, with each port replaced by its name (`$PORT0`, ...).
//! The client asks for no compression (06 "fung HTTP 약속"); no reply here
//! is compressed.
//!
//! Redirect and proxy servers route by the request target, so one server
//! can redirect several times, and a fake proxy can play many hosts: names
//! such as `example.test` are never resolved, only written into the
//! request line the proxy reads. Proxy variables are set on the child
//! processes alone (`run_env`, which also removes any the test process
//! has). https through a proxy goes through a fake proxy's tunnel to a
//! TLS server (`common::tls_server`).
//!
//! The server's answers to raw requests are kept the same way, with the
//! value of `Date` masked.
//!
//! After a deliberate change: `FUNG_EXPECTED=bless cargo test -p fung-cli
//! --test http` rewrites the files (review the diff).

mod common;

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::expected::{self, Entry};
use common::fung_bin;

/// What the fake server does once it has read a request.
#[derive(Clone)]
enum Reply {
    /// Writes the bytes, then ends its side of the connection.
    Bytes(Vec<u8>),
    /// Writes the bytes, then waits for the client to give up (it never
    /// sends the rest).
    Hold(Vec<u8>),
    /// Writes the bytes, then the byte `a` until the client goes away.
    Endless(Vec<u8>),
    /// Waits, then gives the reply (Task 4: redirects share the timeout).
    Slow(Duration, Box<Reply>),
    /// The reply for the request target (the second word of the request
    /// line: a path, an absolute URL through a proxy, or `host:port` of a
    /// CONNECT); `*` is the reply for any other target (Task 4).
    Routes(Arc<Vec<(String, Reply)>>),
    /// A proxy's tunnel: answers the CONNECT with 200, then carries bytes
    /// both ways between the client and 127.0.0.1:<port> (Task 4).
    Tunnel(u16),
}

/// A fake server on a port of its own; it serves until the test ends.
struct Fake {
    port: u16,
    requests: Arc<Mutex<Vec<Vec<u8>>>>,
    /// Words replaced in the replies (Task 4: other servers' ports).
    words: Words,
}

type Words = Arc<Mutex<Vec<(String, String)>>>;

impl Fake {
    fn start(reply: Reply) -> Fake {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        let words: Words = Arc::new(Mutex::new(vec![("SELFPORT".to_string(), port.to_string())]));
        let w = words.clone();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(s) = s else { return };
                let (reply, seen, w) = (reply.clone(), seen.clone(), w.clone());
                std::thread::spawn(move || answer(s, &reply, &seen, &w));
            }
        });
        Fake {
            port,
            requests,
            words,
        }
    }

    /// The requests read so far, emptied.
    fn take(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.requests.lock().unwrap())
    }
}

/// Reads one request, records it, and replies (with the server's words
/// replaced: `SELFPORT` is its own port). A client that hangs never holds
/// a thread past 60 s.
fn answer(mut s: TcpStream, reply: &Reply, seen: &Mutex<Vec<Vec<u8>>>, words: &Words) {
    s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    s.set_write_timeout(Some(Duration::from_secs(60))).unwrap();
    let mut req = Vec::new();
    let mut buf = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = req.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        match s.read(&mut buf) {
            Ok(0) | Err(_) => {
                seen.lock().unwrap().push(req);
                return;
            }
            Ok(n) => req.extend_from_slice(&buf[..n]),
        }
    };
    let head = String::from_utf8_lossy(&req[..head_end]).to_lowercase();
    let body_len: usize = head
        .lines()
        .find_map(|l| l.strip_prefix("content-length:"))
        .map_or(0, |v| v.trim().parse().unwrap());
    while req.len() < head_end + body_len {
        match s.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => req.extend_from_slice(&buf[..n]),
        }
    }
    let target = String::from_utf8_lossy(&req)
        .split(' ')
        .nth(1)
        .unwrap_or("")
        .to_string();
    seen.lock().unwrap().push(req);
    give(&mut s, reply, &target, words);
}

/// `b` with the words replaced.
fn local(b: &[u8], words: &Words) -> Vec<u8> {
    let mut s = String::from_utf8_lossy(b).into_owned();
    for (k, v) in words.lock().unwrap().iter() {
        s = s.replace(k, v);
    }
    s.into_bytes()
}

/// Writes the reply to a request for `target`.
fn give(s: &mut TcpStream, reply: &Reply, target: &str, words: &Words) {
    match reply {
        Reply::Slow(d, r) => {
            std::thread::sleep(*d);
            give(s, r, target, words);
        }
        Reply::Routes(rs) => {
            let r = rs
                .iter()
                .find(|(t, _)| t == target)
                .or_else(|| rs.iter().find(|(t, _)| t == "*"))
                .map(|(_, r)| r.clone())
                .unwrap_or_else(|| ok("HTTP/1.1 500 No Route\r\nContent-Length: 0\r\n\r\n"));
            give(s, &r, target, words);
        }
        Reply::Tunnel(to) => {
            let _ = s.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n");
            let Ok(up) = TcpStream::connect(("127.0.0.1", *to)) else {
                return;
            };
            let (mut a, mut b) = (s.try_clone().unwrap(), up.try_clone().unwrap());
            let t = std::thread::spawn(move || {
                let _ = std::io::copy(&mut a, &mut b);
                let _ = b.shutdown(Shutdown::Write);
            });
            let (mut up, mut down) = (up, s.try_clone().unwrap());
            let _ = std::io::copy(&mut up, &mut down);
            let _ = down.shutdown(Shutdown::Write);
            let _ = t.join();
        }
        Reply::Bytes(b) => {
            let b = &local(b, words);
            let _ = s.write_all(b);
            let _ = s.shutdown(Shutdown::Write);
            drain(s);
        }
        Reply::Hold(b) => {
            let _ = s.write_all(&local(b, words));
            drain(s);
        }
        Reply::Endless(b) => {
            let _ = s.write_all(&local(b, words));
            let chunk = vec![b'a'; 64 * 1024];
            while s.write_all(&chunk).is_ok() {}
        }
    }
}

/// Reads until the client closes (so closing here never resets a
/// connection with unread data).
fn drain(s: &mut TcpStream) {
    let mut buf = [0u8; 4096];
    while matches!(s.read(&mut buf), Ok(n) if n > 0) {}
}

fn bytes(s: &str) -> Vec<u8> {
    s.as_bytes().to_vec()
}

/// A program with `URL` standing for `http://127.0.0.1:<port>`, and the
/// server's reply.
struct Case {
    prog: &'static str,
    reply: Reply,
}

fn case(prog: &'static str, reply: Reply) -> Case {
    Case { prog, reply }
}

fn ok(s: &str) -> Reply {
    Reply::Bytes(bytes(s))
}

/// "한글" is ED 95 9C EA B8 80: each chunk below cuts a character.
fn hangul_chunks() -> Vec<u8> {
    let mut b = bytes("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n");
    for part in [
        &[0xED, 0x95][..],
        &[0x9C, 0xEA][..],
        &[0xB8][..],
        &[0x80, b'!'][..],
    ] {
        b.extend_from_slice(format!("{:x}\r\n", part.len()).as_bytes());
        b.extend_from_slice(part);
        b.extend_from_slice(b"\r\n");
    }
    b.extend_from_slice(b"0\r\n\r\n");
    b
}

fn cases() -> Vec<Case> {
    // `Connection: close` (kept in the headers the client prints, LB31): a
    // `Bytes` reply ends the connection after answering
    let simple = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 2\r\n\r\nok";
    vec![
        // status, headers (lower case, sorted, repeated names joined), body
        case(
            r#"print(http.get(URL + "/a/b?x=1&y=2#frag"))"#,
            ok(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nX-Multi: a\r\nx-multi: b\r\nX-Sp:   v w  \r\nx-lower:x\r\nContent-Length: 5\r\n\r\nhello",
            ),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\n\r\nnot found"),
        ),
        case(
            r#"print(http.get(URL + "/"))"#,
            ok("HTTP/1.1 200\r\nContent-Length: 0\r\n\r\n"),
        ),
        case(
            r#"print(http.get(URL + "/"))"#,
            ok("HTTP/1.1 599 Odd\r\nContent-Length: 1\r\nContent-Length: 1\r\n\r\nx"),
        ),
        // chunked, with an extension and a trailer
        case(
            r#"print(http.get(URL))"#,
            ok(
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 99\r\n\r\n5\r\nhello\r\n7;ext=1\r\n, world\r\n0\r\nX-Trailer: t\r\n\r\n",
            ),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.1 200 OK\r\nTransfer-Encoding: Chunked\r\n\r\nA\r\n0123456789\r\n0\r\n\r\n"),
        ),
        case(r#"print(http.get(URL))"#, Reply::Bytes(hangul_chunks())),
        // until the connection closes
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.1 200 OK\r\nX: 1\r\n\r\n한글 body until close"),
        ),
        case(r#"print(http.get(URL))"#, ok("HTTP/1.0 200 OK\r\n\r\nold")),
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 2\r\n\r\nok"),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.0 200 OK\r\nConnection: keep-alive\r\nContent-Length: 2\r\n\r\nok"),
        ),
        // no body: HEAD, 1xx, 204, 304
        case(
            r#"print(http.request("HEAD", URL))"#,
            ok("HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n"),
        ),
        case(
            r#"print(http.request("HEAD", URL))"#,
            ok("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n"),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.1 204 No Content\r\nX: y\r\n\r\n"),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.1 304 Not Modified\r\nContent-Length: 10\r\n\r\n"),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok(
                "HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 103 Early Hints\r\nLink: x\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok",
            ),
        ),
        // what the client writes: the user's Host and User-Agent over its
        // own, its own Content-Length (bytes; the user's is E0403), the
        // user's other headers in canonical form, in the map's order
        case(
            r#"print(http.post(URL + "/up", "한글 본문", headers: {"content-type": "text/plain; charset=utf-8", "user-agent": "fung-test", "x-b": "2", "X-A": " 1 ", "host": "evil.example", "x-yz_w": "u"}))"#,
            ok(simple),
        ),
        case(
            r#"print(http.post(URL, nil), http.post(URL, ""))"#,
            ok(simple),
        ),
        case(
            r#"print(http.request("PUT", URL + "/x", "body"))
print(http.request("DELETE", URL))
print(http.request("PATCH", URL))
print(http.request("PURGE", URL, "", headers: {"User-Agent": ""}))
print(http.request("get", URL, headers: {"accept-encoding": "identity"}))
print(http.request("GET", URL, "x"))"#,
            ok(simple),
        ),
        case(
            r#"print(http.get(URL + "/검색/a b?q=한글&r=a b"))"#,
            ok(simple),
        ),
        case(r#"print(http.get(URL + "/a%20b/%41%zz"))"#, ok(simple)),
        case(r#"print(http.get(URL + "/a%2Fb/c(d)!*'~"))"#, ok(simple)),
        // re-encoding a path keeps the escapes it already has
        case(
            r#"print(http.get(URL + "/a b/%2F%41%e2%82%ac"))"#,
            ok(simple),
        ),
        case(r#"print(http.get("HTTP://127.0.0.1:PORT?"))"#, ok(simple)),
        // userinfo becomes Basic authorization unless the user set one
        case(
            r#"print(http.get("http://user:pass@127.0.0.1:PORT/a"))
print(http.get("http://us%20er@127.0.0.1:PORT/b"))
print(http.get("http://only@127.0.0.1:PORT/c"))
print(http.get("http://u:@127.0.0.1:PORT/d"))
print(http.get("http://u:p%3Aw@127.0.0.1:PORT/e", headers: {"authorization": "Bearer t"}))
print(http.get("http://u:p@127.0.0.1:PORT/f", headers: {"Authorization": ""}))
print(http.get("http://%ED%95%9C:%EA%B8%80@127.0.0.1:PORT/g"))"#,
            ok(simple),
        ),
        // an empty port is no port (RFC 3986 3.2.3)
        case(r#"print(http.get("http://127.0.0.1:/x"))"#, ok(simple)),
        // a chunk size's leading zeros count as digits: 16 digits are
        // fine, 17 are too many
        case(
            r#"print(http.get(URL))"#,
            ok(
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0000000000000002\r\nab\r\n0\r\n\r\n",
            ),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok(
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n00000000000000002\r\nab\r\n0\r\n\r\n",
            ),
        ),
        // trailer lines are checked as header lines
        case(
            r#"print(http.get(URL))"#,
            ok(
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nab\r\n0\r\nbad trailer\r\n\r\n",
            ),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok(
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nab\r\n0\r\n folded: x\r\n\r\n",
            ),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok(
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nab\r\n0\r\nX: 1\r\nY: 2\r\n",
            ),
        ),
        // folded header lines
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.1 200 OK\r\nX-Fold: a\r\n  b\r\n\tc  \r\nContent-Length: 0\r\n\r\n"),
        ),
        // malformed responses: an Err, never a hang or a panic
        case(r#"print(http.get(URL))"#, ok("garbage\r\n\r\n")),
        case(r#"print(http.get(URL))"#, ok("HTTP/1.1 abc OK\r\n\r\n")),
        case(r#"print(http.get(URL))"#, ok("HTTP/1.1 20 OK\r\n\r\n")),
        case(r#"print(http.get(URL))"#, ok("HTP/1.1 200 OK\r\n\r\n")),
        case(r#"print(http.get(URL))"#, ok("")),
        case(r#"print(http.get(URL))"#, ok("HTTP/1.1 200 OK\r\n")),
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.1 200 OK\r\nBad header\r\n\r\n"),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.1 200 OK\r\n Folded: x\r\n\r\n"),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.1 200 OK\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nab"),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.1 200 OK\r\nContent-Length: abc\r\n\r\nab"),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.1 200 OK\r\nContent-Length: +2\r\n\r\nab"),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip\r\n\r\nab"),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\nab\r\n0\r\n\r\n"),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n\r\nab\r\n0\r\n\r\n"),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok(
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n11111111111111111\r\nab\r\n0\r\n\r\n",
            ),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabcX\r\n0\r\n\r\n"),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\nab\r\n0\r\n\r\n"),
        ),
        // a chunk-size line fits 4096 bytes with its LF, or is too long;
        // a stream that ends inside one
        case(
            r#"print(http.get(URL))"#,
            ok(&format!(
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2;{}\r\nab\r\n0\r\n\r\n",
                "e".repeat(4092)
            )),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok(&format!(
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2;{}\r\nab\r\n0\r\n\r\n",
                "e".repeat(4093)
            )),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2;e"),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nab"),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nab\r\n"),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nab\r\n0\r\n"),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc"),
        ),
        case(
            r#"print(http.get(URL))"#,
            ok("HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n"),
        ),
        case(
            r#"print(http.get(URL))"#,
            Reply::Endless(bytes("HTTP/1.1 200 OK\r\nX-Endless: ")),
        ),
        case(
            r#"print(http.get(URL))"#,
            Reply::Endless(bytes(
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n",
            )),
        ),
        // the timeout covers the whole request, the body included
        case(
            r#"print(http.get(URL, timeout: 300ms))"#,
            Reply::Hold(Vec::new()),
        ),
        case(
            r#"print(http.get(URL, timeout: 300ms))"#,
            Reply::Hold(bytes("HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc")),
        ),
        case(
            r#"print(http.get(URL, timeout: 300ms))"#,
            Reply::Hold(bytes(
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n",
            )),
        ),
        case(r#"print(http.get(URL, timeout: nil))"#, ok(simple)),
        // a task blocked in a request is cancelled; exit ends a blocked one
        case(
            r#"scope(fn(s):
  t = spawn(s, () => http.get(URL))
  print(timeout(() => await(t), 200ms))
  cancel(t)
  print(await(t))
  t2 = spawn(s, () => http.get(URL, timeout: nil))
  print(timeout(() => await(t2), 100ms))
  exit(3)
;;)"#,
            Reply::Hold(Vec::new()),
        ),
        // a tab in a header value is sent (a bad name or value is E0403:
        // `the_method_and_headers_go_as_written`)
        case(
            r#"print(http.get(URL, headers: {"x": "tab\tok"}))"#,
            ok(simple),
        ),
    ]
}

/// Programs that need no server: bad URLs and refused connections
/// (`REFUSED` is a port nothing listens on).
const NO_SERVER: &[&str] = &[
    r#"print(http.get("http://127.0.0.1:REFUSED/"))"#,
    r#"print(http.post("http://127.0.0.1:REFUSED/x", "b", timeout: 5s))"#,
    r#"print(http.request("delete", "http://127.0.0.1:REFUSED/"))"#,
    r#"print(http.get("ftp://x/"))"#,
    r#"print(http.get("::bad"))"#,
    r#"print(http.get("http://[::1"))"#,
    r#"print(http.get("x"))"#,
    r#"print(http.get(""))"#,
    r#"print(http.get("http://a b/"))"#,
    r#"print(http.get("http:///path"))"#,
    r#"print(http.get("http:foo"))"#,
    r#"print(http.get("http://x:y/"))"#,
    r#"print(http.get("http://127.0.0.1:99999/"))"#,
    r#"print(http.get("http://127.0.0.1:99999999999999999999999/"))"#,
    r#"print(http.get("http://%zz/"))"#,
    r#"print(http.get("http://x/%zz"))"#,
    r#"print(http.get("http://x/#%zz"))"#,
    r#"print(http.get("http://x/\u{1}"))"#,
    r#"print(http.get("a:b/c"))"#,
    r#"print(http.get("1http://x/"))"#,
    r#"print(http.get("/relative"))"#,
    r#"print(http.get("http://[::1]x/"))"#,
    r#"print(http.get("http://a[::1]/"))"#,
    r#"print(http.get("http://[nope]/"))"#,
    r#"print(http.get("http://[127.0.0.1]/"))"#,
    r#"print(http.get("http://u@[::1]:REFUSED/"))"#,
    r#"print(http.get("http://u:secret@127.0.0.1:REFUSED/"))"#,
    r#"print(http.get("http://us%20er:secret@127.0.0.1:REFUSED/"))"#,
    // an IPv6 zone is kept, shown as %25 (never dialled: the port is bad)
    r#"print(http.get("http://[fe80::1%25en0]:99999/"))"#,
    r#"print(http.get("https://127.0.0.1:/"))"#,
];

/// Argument errors: E0403 at the user's call (the URL is read before the
/// headers' values). `(program, the error and excerpt, the call path)`.
/// The `http` functions are fung functions, and their frames are left out
/// of the call path like every built-in function's (VA19). A note says
/// whose parameter the error names (D200).
const ARG_ERRORS: &[(&str, &str, &str)] = &[
    (
        "print(1)\nhttp.get(1)",
        "error[E0403]: argument `url` must be str, got int\n  --> -e:3:10\n  |\n3 | http.get(1)\n  |          ^\n  |\n  note: `url` is a parameter of `get`\n",
        "",
    ),
    (
        "fn f() = print(http.post(\"x\", 1))\nf()",
        "error[E0403]: argument `body` must be str | nil, got int\n  --> -e:2:31\n  |\n2 | fn f() = print(http.post(\"x\", 1))\n  |                               ^\n  |\n  note: `body` is a parameter of `post`\n",
        "",
    ),
    (
        "http.get(\"http://x\", headers: {a: 1})",
        "error[E0403]: argument `headers` must be a map of strings, got a map holding int\n  --> -e:2:9\n  |\n2 | http.get(\"http://x\", headers: {a: 1})\n  |         ^\n  |\n  note: `headers` is a parameter of `get`\n",
        "   -e:2       <entry>\n",
    ),
    (
        "http.get(\"http://x\", headers: 1)",
        "error[E0403]: argument `headers` must be map, got int\n  --> -e:2:31\n  |\n2 | http.get(\"http://x\", headers: 1)\n  |                               ^\n  |\n  note: `headers` is a parameter of `get`\n",
        "",
    ),
    (
        "http.get(\"http://x\", timeout: 1)",
        "error[E0403]: argument `timeout` must be dur | nil, got int\n  --> -e:2:31\n  |\n2 | http.get(\"http://x\", timeout: 1)\n  |                               ^\n  |\n  note: `timeout` is a parameter of `get`\n",
        "",
    ),
    (
        "http.request(1, \"x\")",
        "error[E0403]: argument `method` must be str, got int\n  --> -e:2:14\n  |\n2 | http.request(1, \"x\")\n  |              ^\n  |\n  note: `method` is a parameter of `request`\n",
        "",
    ),
    (
        "http.request(\"GET\", 1)",
        "error[E0403]: argument `url` must be str, got int\n  --> -e:2:21\n  |\n2 | http.request(\"GET\", 1)\n  |                     ^\n  |\n  note: `url` is a parameter of `request`\n",
        "",
    ),
    (
        "http.request(\"GET\", \"x\", 1)",
        "error[E0403]: argument `body` must be str | nil, got int\n  --> -e:2:26\n  |\n2 | http.request(\"GET\", \"x\", 1)\n  |                          ^\n  |\n  note: `body` is a parameter of `request`\n",
        "",
    ),
    // `serve` (Task 5); `ready` is `fn | nil`, checked at the call (L13)
    (
        "http.serve(1, r => r)",
        "error[E0403]: argument `addr` must be str, got int\n  --> -e:2:12\n  |\n2 | http.serve(1, r => r)\n  |            ^\n  |\n  note: `addr` is a parameter of `serve`\n",
        "",
    ),
    (
        "http.serve(\"a\", 1)",
        "error[E0403]: argument `handler` must be fn, got int\n  --> -e:2:17\n  |\n2 | http.serve(\"a\", 1)\n  |                 ^\n  |\n  note: `handler` is a parameter of `serve`\n",
        "",
    ),
    (
        "http.serve(\"a\", r => r, ready: 1)",
        "error[E0403]: argument `ready` must be fn | nil, got int\n  --> -e:2:32\n  |\n2 | http.serve(\"a\", r => r, ready: 1)\n  |                                ^\n  |\n  note: `ready` is a parameter of `serve`\n",
        "",
    ),
    // the call itself is wrong: caught when the file is compiled (D43),
    // so there is no call path and the exit code is 2; so is a literal
    // argument its parameter's annotation refuses (D113, above)
    (
        "http.get()",
        "error[E0407]: missing argument `url`\n  --> -e:2:9\n  |\n2 | http.get()\n  |         ^\n  |\n  note: `url` is a parameter of `get`\n",
        "",
    ),
    (
        "http.get(\"x\", nope: 1)",
        "error[E0406]: get has no argument named `nope`\n  --> -e:2:9\n  |\n2 | http.get(\"x\", nope: 1)\n  |         ^\n  |\n",
        "",
    ),
];

/// Programs without a server whose output is kept as it is.
const PLAIN: &[&str] = &[
    "http.get(\"::bad\", headers: {a: 1})",
    "print(http, http.get, http.post, http.request, type_of(http.get))",
];

type Out = (String, String, Option<i32>);

/// How long one run may take: a hang is a failure, not a stuck test.
const CHILD_LIMIT: Duration = Duration::from_secs(30);

fn run(bin: &Path, src: &str) -> Out {
    let o = run_env(bin, src, &[]);
    assert!(
        o.1 != RAN_OVER,
        "{} ran over {CHILD_LIMIT:?} on:\n{src}",
        bin.display()
    );
    o
}

/// The standard error of a run killed at `CHILD_LIMIT`.
const RAN_OVER: &str = "<killed: ran over the limit>";

/// The variables the client reads to choose a proxy: a run sees only
/// those it is given.
const PROXY_VARS: &[&str] = &[
    "HTTP_PROXY",
    "http_proxy",
    "HTTPS_PROXY",
    "https_proxy",
    "NO_PROXY",
    "no_proxy",
    "REQUEST_METHOD",
    // and the ones that choose the trusted roots (a run trusts the
    // system's unless it is given them)
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
];

/// `run` with environment variables set on the child alone.
fn run_env(bin: &Path, src: &str, env: &[(String, String)]) -> Out {
    let mut cmd = std::process::Command::new(bin);
    cmd.env("TZ", common::TZ);
    for v in PROXY_VARS {
        cmd.env_remove(v);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    // killed and waited for if anything below panics
    let mut child = common::Reaped::new(
        common::spawn(
            cmd.args(["-e", src])
                .current_dir(common::repo())
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped()),
        )
        .unwrap(),
    );
    // The pipes are read on threads while the child runs, so a child
    // writing more than a pipe holds cannot block waiting for us.
    let drain = |p: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut b = Vec::new();
            if let Some(mut p) = p {
                let _ = p.read_to_end(&mut b);
            }
            String::from_utf8_lossy(&b).into_owned()
        })
    };
    let out = drain(child.stdout.take().map(|p| Box::new(p) as _));
    let err = drain(child.stderr.take().map(|p| Box::new(p) as _));
    let start = std::time::Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait().unwrap() {
            break Some(st);
        }
        if start.elapsed() > CHILD_LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    // the child is gone, so the pipes end (unless a grandchild holds
    // them: this runner starts none; no other test's child inherits
    // them, as every start goes through `common::spawn`)
    let (out, err) = (out.join().unwrap(), err.join().unwrap());
    match status {
        Some(st) => (out, err, st.code()),
        None => (String::new(), RAN_OVER.to_string(), None),
    }
}

/// The number of cases of each kind (a case left out by mistake fails).
const CLIENT_CASES: usize = 65;
const NO_SERVER_CASES: usize = 30;
const ARG_ERROR_CASES: usize = 13;
const PLAIN_CASES: usize = 2;

/// The version of the binary under test (`fung version`), which the
/// client names in `User-Agent`; the expected outputs show it as
/// `$VERSION`, so a build with `FUNG_BUILD_VERSION` set matches them too.
fn fung_version() -> &'static str {
    static V: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    V.get_or_init(|| {
        let o = common::output(std::process::Command::new(fung_bin()).arg("version")).unwrap();
        let text = String::from_utf8(o.stdout).unwrap();
        text.trim().strip_prefix("fung ").unwrap().to_string()
    })
}

/// `b` with every `from` replaced by `to`, byte for byte.
fn replace_bytes(b: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}

/// A run's entry: the program as written (before ports are filled in),
/// the variables it was given, its output, and each request every server
/// got (`request <server>.<n>`), with the ports replaced by their names.
fn entry(
    label: String,
    program: &str,
    env: &[(String, String)],
    out: &Out,
    servers: &[Vec<Vec<u8>>],
    ports: &[(u16, String)],
) -> Entry {
    let ports: Vec<(u16, &str)> = ports.iter().map(|(p, n)| (*p, n.as_str())).collect();
    let agent = format!("User-Agent: fung/{}", fung_version()).into_bytes();
    let p = |b: &[u8]| {
        let b = expected::replace_ports(b, &ports);
        replace_bytes(&b, &agent, b"User-Agent: fung/$VERSION")
    };
    let mut e = Entry::new(label).field("program", program);
    if !env.is_empty() {
        let vars: Vec<String> = env.iter().map(|(k, v)| format!("{k}={v}")).collect();
        e = e.field("env", vars.join("\n"));
    }
    e = e
        .field("stdout", p(out.0.as_bytes()))
        .field("stderr", p(out.1.as_bytes()))
        .field("exit", out.2.map_or("none".to_string(), |c| c.to_string()));
    for (s, reqs) in servers.iter().enumerate() {
        for (n, r) in reqs.iter().enumerate() {
            e = e.field(&format!("request {s}.{n}"), p(r));
        }
    }
    e
}

const CLIENT_HEADER: &str =
    "The `http` client against a fake server (crates/fung-cli/tests/http.rs,
`cases`, then `NO_SERVER` and `PLAIN`). `URL` in a program is
\"http://127.0.0.1:PORT\"; `$PORT` is the server's port, `$REFUSED` one nothing
listens on. `request 0.<n>`: the raw requests the server got.
After a deliberate change: FUNG_EXPECTED=bless cargo test -p fung-cli --test http";

#[test]
fn http_client_matches_the_expected_output() {
    let bin = fung_bin();
    let cases = cases();
    assert_eq!(cases.len(), CLIENT_CASES, "the number of cases");
    assert_eq!(NO_SERVER.len(), NO_SERVER_CASES, "the number of cases");
    assert_eq!(ARG_ERRORS.len(), ARG_ERROR_CASES, "the number of cases");
    assert_eq!(PLAIN.len(), PLAIN_CASES, "the number of cases");
    let mut got = Vec::new();
    for (i, c) in cases.iter().enumerate() {
        let fake = Fake::start(c.reply.clone());
        let src = format!(
            "import http\n{}",
            c.prog
                .replace("URL", &format!("\"http://127.0.0.1:{}\"", fake.port))
                .replace("PORT", &fake.port.to_string())
        );
        let ports = [(fake.port, "$PORT".to_string())];
        let label = format!("server {i:02}");
        let out = run(&bin, &src);
        got.push(entry(label, c.prog, &[], &out, &[fake.take()], &ports));
    }
    let refused = refused_port();
    for (i, prog) in NO_SERVER.iter().enumerate() {
        let src = format!(
            "import http\n{}",
            prog.replace("REFUSED", &refused.to_string())
        );
        let ports = [(refused, "$REFUSED".to_string())];
        let label = format!("no server {i:02}");
        got.push(entry(label, prog, &[], &run(&bin, &src), &[], &ports));
    }
    for (i, prog) in PLAIN.iter().enumerate() {
        let src = format!("import http\n{prog}");
        let label = format!("plain {i}");
        got.push(entry(label, prog, &[], &run(&bin, &src), &[], &[]));
    }
    expected::verify("http/client.txt", CLIENT_HEADER, 64 * 1024, &got);
}

#[test]
fn argument_errors_point_at_the_call() {
    let bin = fung_bin();
    let mut failures = Vec::new();
    for (prog, head, frames) in ARG_ERRORS {
        let src = format!("import http\n{prog}");
        let (path, code) = if frames.is_empty() {
            ("", 2)
        } else {
            (" call path (innermost first):\n", 1)
        };
        let want = (
            if prog.starts_with("print(1)") && !frames.is_empty() {
                "1\n"
            } else {
                ""
            }
            .to_string(),
            format!("{head}{path}{frames}"),
            Some(code),
        );
        let r = run(&bin, &src);
        if r != want {
            failures.push(format!("{src}\n  got:  {r:?}\n  want: {want:?}"));
        }
    }
    // A user function whose last call is `http.get` gives its frame to
    // it (a tail call to a fung function), but the frame is remembered
    // (L8): the error points at that call, and the path keeps `g`.
    let src = "import http\nfn g(x) = http.get(x)\nfn h() = print(g(1))\nh()";
    let want = format!(
        "error[E0403]: argument `url` must be str, got int\n  --> -e:2:19\n  |\n2 | fn g(x) = http.get(x)\n  |                   ^\n  |\n  note: `url` is a parameter of `get`\n call path (innermost first):\n{}",
        "   -e:2       g\n   -e:3       h\n   -e:4       <entry>\n"
    );
    let r = run(&bin, src);
    if r != (String::new(), want.clone(), Some(1)) {
        failures.push(format!("tail call: {r:?}\n  want: {want:?}"));
    }
    report(failures);
}

/// A name that does not resolve. The system resolver words it as `no
/// such host` here; a box without DNS, or another resolver, may word it
/// differently, and then only the failed lookup is checked.
#[test]
fn no_such_host_is_an_error() {
    let src = "import http\nprint(http.get(\"http://nosuchhost.invalid/x\"))";
    let r = run(&fung_bin(), src);
    if !r.0.contains(": no such host\"") {
        eprintln!("no_such_host_is_an_error: the resolver said {r:?}");
        assert!(
            r.0.contains("cannot request `http://nosuchhost.invalid/x`: "),
            "{r:?}"
        );
        return;
    }
    let want = "Err({kind: 'network, message: \"cannot request `http://nosuchhost.invalid/x`: no such host\"})\n";
    assert_eq!(r, (want.to_string(), String::new(), Some(0)));
}

/// The request names fung in `User-Agent` (`fung/<version>`) and sends
/// the user's headers in the map's order, their names made canonical.
#[test]
fn requests_name_fung_and_keep_the_header_order() {
    let bin = fung_bin();
    let version = fung_version();
    let fake = Fake::start(ok("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n"));
    let src = format!(
        "import http\nprint(http.get(\"http://127.0.0.1:{}/\", headers: {{\"x-b\": \"1\", \"X-A\": \"2\"}})!.status)",
        fake.port
    );
    assert_eq!(run(&bin, &src), ("200\n".into(), String::new(), Some(0)));
    let req = String::from_utf8(fake.take().remove(0)).unwrap();
    assert!(
        req.contains(&format!("\r\nUser-Agent: fung/{version}\r\n")),
        "{req}"
    );
    let (b, a) = (req.find("\r\nX-B: 1\r\n"), req.find("\r\nX-A: 2\r\n"));
    assert!(b.is_some() && a.is_some() && b < a, "{req}");
}

/// A user's non-empty `Host` replaces the one the client writes, also
/// after a redirect to the same `host:port`; a redirect to another one
/// drops it.
#[test]
fn a_users_host_header_replaces_the_written_one() {
    let other = Fake::start(ok("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"));
    let fake = Fake::start(Reply::Routes(Arc::new(vec![
        ("/same".to_string(), redirect(302, "/end")),
        (
            "/away".to_string(),
            redirect(302, &format!("http://127.0.0.1:{}/x", other.port)),
        ),
        ("*".to_string(), named("end")),
    ])));
    let src = format!(
        "import http\nh = {{Host: \"example.test\"}}\nprint(http.get(\"http://127.0.0.1:{p}/same\", headers: h)!.status)\nprint(http.get(\"http://127.0.0.1:{p}/away\", headers: h)!.status)",
        p = fake.port
    );
    assert_eq!(
        run(&fung_bin(), &src),
        ("200\n200\n".into(), String::new(), Some(0))
    );
    let hosts = |reqs: Vec<Vec<u8>>| -> Vec<Vec<String>> {
        reqs.iter()
            .map(|r| {
                String::from_utf8_lossy(r)
                    .lines()
                    .filter_map(|l| l.strip_prefix("Host: ").map(str::to_string))
                    .collect()
            })
            .collect()
    };
    let want = vec![vec!["example.test".to_string()]; 3];
    assert_eq!(hosts(fake.take()), want);
    assert_eq!(
        hosts(other.take()),
        vec![vec![format!("127.0.0.1:{}", other.port)]]
    );
}

/// Credentials belong to an origin, the scheme, host and port together
/// (LB2): a redirect from https to http, or to another port of the same
/// host, drops Authorization and Cookie, as curl does.
#[test]
fn a_redirect_to_another_origin_drops_the_credentials() {
    let creds = |reqs: Vec<Vec<u8>>| -> Vec<bool> {
        reqs.iter()
            .map(|r| {
                let r = String::from_utf8_lossy(r);
                r.contains("\r\nAuthorization: ") || r.contains("\r\nCookie: ")
            })
            .collect()
    };
    let h = r#"{Authorization: "Bearer t", Cookie: "c=1"}"#;
    // another port of the same host
    let other = Fake::start(ok("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"));
    let first = Fake::start(Reply::Routes(Arc::new(vec![
        ("/same".to_string(), redirect(302, "/end")),
        (
            "/port".to_string(),
            redirect(302, &format!("http://127.0.0.1:{}/x", other.port)),
        ),
        ("*".to_string(), named("end")),
    ])));
    let src = format!(
        "import http\nh = {h}\nprint(http.get(\"http://127.0.0.1:{p}/same\", headers: h)!.status)\nprint(http.get(\"http://127.0.0.1:{p}/port\", headers: h)!.status)",
        p = first.port
    );
    assert_eq!(
        run(&fung_bin(), &src),
        ("200\n200\n".into(), String::new(), Some(0))
    );
    assert_eq!(
        creds(first.take()),
        [true, true, true],
        "the same origin keeps them"
    );
    assert_eq!(creds(other.take()), [false], "another port drops them");
    // from https down to http
    let plain = Fake::start(ok("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"));
    let to = format!("http://localhost:{}/x", plain.port);
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tls");
    let port = common::tls_server::start(
        &data.join("localhost.pem"),
        &data.join("localhost.key"),
        Arc::new(move |_: &[u8]| {
            format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\n\r\n")
                .into_bytes()
        }),
    );
    let src = format!(
        "import http\nprint(http.get(\"https://localhost:{port}/a\", headers: {h})!.status)"
    );
    let ca = data.join("ca.pem").to_string_lossy().into_owned();
    let o = run_env(&fung_bin(), &src, &[("SSL_CERT_FILE".to_string(), ca)]);
    assert_eq!((o.0.as_str(), o.1.as_str()), ("200\n", ""));
    assert_eq!(creds(plain.take()), [false], "https to http drops them");
}

/// A refused connection is its reason alone after the URL.
#[test]
fn a_refused_connection_gives_its_reason() {
    let port = refused_port();
    let src = format!("import http\nprint(http.get(\"http://127.0.0.1:{port}/x\"))");
    let want = format!(
        "Err({{kind: 'network, message: \"cannot request `http://127.0.0.1:{port}/x`: connection refused\"}})\n"
    );
    assert_eq!(run(&fung_bin(), &src), (want, String::new(), Some(0)));
}

/// An error never shows the URL's password (it goes to logs): the URL is
/// written as the redirect errors write it, `user:***@`, whether the
/// request failed or the URL could not be read. A URL without a password
/// is shown as given.
#[test]
fn errors_hide_the_password_in_the_url() {
    let port = refused_port();
    let src = format!(
        "import http\nprint(http.get(\"http://ann:s3cret@127.0.0.1:{port}/x\"))\n\
         print(http.get(\"http://ann:s3cret@host:no/\"))\n\
         print(http.get(\"http://ann@127.0.0.1:{port}/x\"))"
    );
    let (out, err, code) = run(&fung_bin(), &src);
    assert_eq!((err.as_str(), code), ("", Some(0)));
    assert!(!out.contains("s3cret"), "{out}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines[0],
        format!(
            "Err({{kind: 'network, message: \"cannot request `http://ann:***@127.0.0.1:{port}/x`: connection refused\"}})"
        )
    );
    assert!(
        lines[1].contains("`http://ann:***@host:no/`"),
        "{}",
        lines[1]
    );
    assert!(
        lines[2].contains(&format!("`http://ann@127.0.0.1:{port}/x`")),
        "{}",
        lines[2]
    );
}

/// The request's `timeout` covers the TLS handshake as it covers the
/// rest: a server that never answers the hello is a timeout when the
/// request's time is up, with no shorter limit of the handshake's own.
#[test]
fn the_request_timeout_covers_a_slow_handshake() {
    // the kernel accepts for it; nothing ever answers
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let src = format!("import http\nprint(http.get(\"https://127.0.0.1:{port}/\", timeout: 11s))");
    let start = std::time::Instant::now();
    let r = run(&fung_bin(), &src);
    let took = start.elapsed();
    drop(l);
    let want = format!(
        "Err({{kind: 'timeout, message: \"request to `https://127.0.0.1:{port}/` timed out\"}})\n"
    );
    assert_eq!(r, (want, String::new(), Some(0)));
    assert!(took >= Duration::from_secs(11), "{took:?}");
}

/// A shorter deadline around a request wins over the request's own
/// `timeout` (concurrency v2, L2): the outer `timeout` answers.
#[test]
fn an_outer_timeout_is_shorter_than_the_requests() {
    // the kernel accepts for it; nothing ever answers
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let src = format!(
        "import http\nprint(timeout(() => http.get(\"http://127.0.0.1:{port}/\", timeout: 10s), 100ms))"
    );
    let start = std::time::Instant::now();
    let r = run(&fung_bin(), &src);
    let took = start.elapsed();
    drop(l);
    assert_eq!(
        r,
        (
            "Err({kind: 'timeout, message: \"timed out after 100ms\"})\n".into(),
            String::new(),
            Some(0)
        )
    );
    assert!(took < Duration::from_secs(2), "{took:?}");
}

/// A redirect's body is not read: the client closes the connection and
/// goes to the next URL at once, even when the body stalls.
#[test]
fn a_stalled_redirect_body_is_not_waited_for() {
    let fake = Fake::start(Reply::Routes(Arc::new(vec![
        (
            "/start".to_string(),
            Reply::Hold(bytes(
                "HTTP/1.1 302 Found\r\nLocation: /end\r\nContent-Length: 100\r\n\r\nabc",
            )),
        ),
        (
            "/end".to_string(),
            ok("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"),
        ),
    ])));
    let src = format!(
        "import http\nr = http.get(\"http://127.0.0.1:{}/start\", timeout: 5s)!\nprint(r.status, r.body)",
        fake.port
    );
    let start = std::time::Instant::now();
    let r = run(&fung_bin(), &src);
    let took = start.elapsed();
    assert_eq!(r, ("200 ok\n".into(), String::new(), Some(0)));
    assert!(took < Duration::from_secs(4), "{took:?}");
}

/// A body may hold at most 64 MiB (06: no unbounded memory, so an
/// endless body is an error, not a hang). The limit holds for
/// a body read to the end of the connection, a declared length and a
/// chunk size, without reading what is past it.
#[test]
fn bodies_past_the_limit_are_errors() {
    let bin = fung_bin();
    let cases = [
        Reply::Endless(bytes("HTTP/1.1 200 OK\r\n\r\n")),
        Reply::Hold(bytes("HTTP/1.1 200 OK\r\nContent-Length: 67108865\r\n\r\n")),
        Reply::Hold(bytes(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\na\r\n4000000\r\n",
        )),
    ];
    for reply in cases {
        let fake = Fake::start(reply);
        let url = format!("http://127.0.0.1:{}/", fake.port);
        let got = run(&bin, &format!("import http\nprint(http.get(\"{url}\"))"));
        let want = format!(
            "Err({{kind: 'io, message: \"cannot request `{url}`: response body longer than 67108864 bytes\"}})\n"
        );
        assert_eq!(got, (want, String::new(), Some(0)));
    }
}

/// Release only (a debug build says nothing about the shape): the
/// continuation lines of one header gather in linear time: the pieces are
/// joined once, not grown line by line (400,000 lines took 7.8 s that
/// way; under 1 s joined once).
///
/// The bound is on the shape, not on the clock: a fixed limit failed a
/// linear build on a machine busy with other tests (4.3 s against 4 s).
/// Eight times the lines take about eight times as long when the
/// gathering is linear and 64 times when it is quadratic, so the ratio
/// is held under 22, about the geometric middle (each side may be off by
/// a factor of 2.8 before the test says the wrong thing). The start-up
/// cost every run pays only lowers the ratio, and the best of three runs
/// of each size is used, so a burst of load on one run moves neither
/// side much.
#[cfg(not(debug_assertions))]
#[test]
fn many_folded_lines_stay_linear() {
    let bin = fung_bin();
    let time = |lines: usize| {
        let mut reply = bytes("HTTP/1.1 200 OK\r\nX-Fold: a\r\n");
        reply.extend(b" b\r\n".repeat(lines));
        reply.extend_from_slice(b"Content-Length: 0\r\n\r\n");
        let fake = Fake::start(Reply::Bytes(reply));
        let src = format!(
            "import http\nr = http.get(\"http://127.0.0.1:{}/\")!\nprint(r.status, len(r.headers[\"x-fold\"]))",
            fake.port
        );
        let want = (format!("200 {}\n", 2 * lines + 1), String::new(), Some(0));
        (0..3)
            .map(|_| {
                let start = std::time::Instant::now();
                let got = run(&bin, &src);
                let took = start.elapsed();
                assert_eq!(got, want, "{lines} lines");
                took
            })
            .min()
            .unwrap()
    };
    let small = time(50_000);
    let large = time(400_000);
    let ratio = large.as_secs_f64() / small.as_secs_f64();
    eprintln!("folded lines: 50,000 {small:?}, 400,000 {large:?}, ratio {ratio:.1}");
    assert!(
        ratio < 22.0,
        "8 times the lines took {ratio:.1} times as long ({small:?} -> {large:?}): not linear"
    );
}

// ---- Task 4: redirects and proxies ------------------------------------

/// A redirect (`Connection: close`, as every framed `Bytes` reply a
/// program asks for more than once says: the fake server ends each
/// connection after its answer).
fn redirect(code: u16, loc: &str) -> Reply {
    ok(&format!(
        "HTTP/1.1 {code} Moved\r\nLocation: {loc}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
    ))
}

/// A 200 answer whose body is `name`.
fn named(name: &str) -> Reply {
    ok(&format!(
        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{name}",
        name.len()
    ))
}

fn routes(rs: Vec<(&str, Reply)>) -> Reply {
    Reply::Routes(Arc::new(
        rs.into_iter().map(|(t, r)| (t.to_string(), r)).collect(),
    ))
}

/// A program run against several fake servers with environment variables
/// set on the child alone. In the program and the variables' values,
/// `PORTn` is server n's port, `URL` is `"http://127.0.0.1:PORT0"`, and
/// the test's own words (`REFUSED`, `TLSPORT`, ...) are filled in first.
struct Multi {
    prog: String,
    servers: Vec<Reply>,
    env: Vec<(String, String)>,
}

fn multi(prog: &str, servers: Vec<Reply>, env: &[(&str, &str)]) -> Multi {
    Multi {
        prog: prog.to_string(),
        servers,
        env: env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
    }
}

fn fill(s: &str, ports: &[u16], words: &[(&str, String)]) -> String {
    let mut s = s.replace("URL", "\"http://127.0.0.1:PORT0\"");
    for (k, v) in words {
        s = s.replace(k, v);
    }
    for (i, p) in ports.iter().enumerate().rev() {
        s = s.replace(&format!("PORT{i}"), &p.to_string());
    }
    s
}

/// A port nothing listens on, on 127.0.0.1 and ::1. It comes from below
/// the systems' ephemeral ranges (Linux from 32768, macOS from 49152):
/// the fake servers of the tests running beside this one bind port 0, so
/// the system never hands them this port. One that had been free and
/// was let go could be (a CI run got a fake server's 403 from it).
///
/// It is chosen once for the whole test binary: finding it binds the
/// port for a moment, and a test doing that while the child of the test
/// beside it connects to the same port made that connection end in
/// "connection reset by peer" instead of "connection refused".
fn refused_port() -> u16 {
    static PORT: std::sync::OnceLock<u16> = std::sync::OnceLock::new();
    *PORT.get_or_init(|| {
        let start = 20_000 + (std::process::id() % 5_000) as u16;
        (start..30_000)
            .chain(20_000..start)
            .find(|&p| {
                TcpListener::bind(("127.0.0.1", p)).is_ok() && TcpListener::bind(("::1", p)).is_ok()
            })
            .expect("a free port below the ephemeral range")
    })
}

/// Runs each case against its fake servers: the entries for an
/// expected-output file. Words that
/// are ports (`REFUSED`, `TLSPORT`, ...) appear in the entries as `$WORD`,
/// server n's port as `$PORTn`.
fn run_cases(cases: Vec<Multi>, words: &[(&str, String)]) -> Vec<Entry> {
    let bin = fung_bin();
    let mut words = words.to_vec();
    words.push(("REFUSED", refused_port().to_string()));
    let mut got = Vec::new();
    for (i, c) in cases.into_iter().enumerate() {
        let fakes: Vec<Fake> = c.servers.into_iter().map(Fake::start).collect();
        let ports: Vec<u16> = fakes.iter().map(|f| f.port).collect();
        for f in &fakes {
            let mut w = f.words.lock().unwrap();
            w.extend(words.iter().map(|(k, v)| (k.to_string(), v.clone())));
            for (i, p) in ports.iter().enumerate().rev() {
                w.push((format!("PORT{i}"), p.to_string()));
            }
        }
        let src = format!("import http\n{}", fill(&c.prog, &ports, &words));
        let env: Vec<(String, String)> = c
            .env
            .iter()
            .map(|(k, v)| (k.clone(), fill(v, &ports, &words)))
            .chain(
                words
                    .iter()
                    .filter(|(k, _)| k.starts_with("SSL_"))
                    .map(|(k, v)| (k.to_string(), v.clone())),
            )
            .collect();
        let names: Vec<(u16, String)> = ports
            .iter()
            .enumerate()
            .map(|(i, p)| (*p, format!("$PORT{i}")))
            .chain(
                words
                    .iter()
                    .filter_map(|(k, v)| Some((v.parse().ok()?, format!("${k}")))),
            )
            .collect();
        let label = format!("case {i:02}");
        let out = run_env(&bin, &src, &env);
        assert!(out.1 != RAN_OVER, "ran over {CHILD_LIMIT:?} on:\n{src}");
        let reqs: Vec<Vec<Vec<u8>>> = fakes.iter().map(|f| f.take()).collect();
        got.push(entry(label, &c.prog, &c.env, &out, &reqs, &names));
    }
    got
}

fn report(failures: Vec<String>) {
    assert!(
        failures.is_empty(),
        "{} differences:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// The whole matrix of methods each redirect code is tried with: what
/// the second request is (method, body, `Content-Length`, the body's
/// headers) shows in the requests the server got.
const METHODS: &str = r#"print(http.get(URL + "/start"))
print(http.post(URL + "/start", "한글 data", headers: {"content-type": "text/plain", "content-language": "ko", "content-encoding": "identity", "content-location": "/x", "x-keep": "1"}))
print(http.request("HEAD", URL + "/start"))
print(http.request("PUT", URL + "/start", "b"))
print(http.request("DELETE", URL + "/start"))
print(http.request("POST", URL + "/start"))
print(http.request("GET", URL + "/start", "get body"))"#;

/// `/r/0` redirects to `/r/1` and so on up to `/r/<last>`, which answers.
fn chain(last: usize) -> Reply {
    let mut rs: Vec<(String, Reply)> = (0..last)
        .map(|i| (format!("/r/{i}"), redirect(302, &format!("/r/{}", i + 1))))
        .collect();
    rs.push((format!("/r/{last}"), named("end")));
    Reply::Routes(Arc::new(rs))
}

/// Locations resolved against `/a/b/s<i>?k=v` (RFC 3986 5.2).
const LOCATIONS: &[&str] = &[
    "end",
    "../x",
    "../../../../y",
    "./z?q=1",
    "?only=query",
    "/abs/./p/../q",
    "//127.0.0.1:SELFPORT/net",
    "http://127.0.0.1:SELFPORT/full?a=b",
    "HTTP://127.0.0.1:SELFPORT/upper",
    "/a b/검색?q=한 글",
    ".",
    "..",
    "/x/.",
    "c/..",
    "/%41%2F/",
    "http://u:p%20w@127.0.0.1:SELFPORT/userinfo",
    "#frag",
];

fn redirect_cases() -> Vec<Multi> {
    let mut v = Vec::new();
    for code in [301, 302, 303, 307, 308] {
        v.push(multi(
            METHODS,
            vec![routes(vec![
                ("/start", redirect(code, "/end")),
                ("*", named("end")),
            ])],
            &[],
        ));
    }
    // codes that are not followed, and 3xx answers without a Location
    v.push(multi(
        r#"print(http.get(URL + "/300"))
print(http.get(URL + "/304"))
print(http.get(URL + "/305"))
print(http.get(URL + "/306"))
print(http.get(URL + "/309"))
print(http.get(URL + "/none"))
print(http.get(URL + "/empty"))
print(http.request("HEAD", URL + "/none"))"#,
        vec![routes(vec![
            ("/300", redirect(300, "/end")),
            ("/304", redirect(304, "/end")),
            ("/305", redirect(305, "/end")),
            ("/306", redirect(306, "/end")),
            ("/309", redirect(309, "/end")),
            // `Connection: close`: the HEAD request leaves `found` unread
            // on the connection, which the client closes
            (
                "/none",
                ok("HTTP/1.1 302 Found\r\nConnection: close\r\nContent-Length: 5\r\n\r\nfound"),
            ),
            (
                "/empty",
                ok(
                    "HTTP/1.1 301 Moved\r\nLocation: \r\nX: y\r\nConnection: close\r\nContent-Length: 2\r\n\r\nno",
                ),
            ),
            ("*", named("end")),
        ])],
        &[],
    ));
    // relative and absolute Locations
    let mut rs: Vec<(String, Reply)> = LOCATIONS
        .iter()
        .enumerate()
        .map(|(i, l)| (format!("/a/b/s{i}?k=v"), redirect(302, l)))
        .collect();
    rs.push(("*".to_string(), named("end")));
    let prog: Vec<String> = (0..LOCATIONS.len())
        .map(|i| format!("print(http.get(URL + \"/a/b/s{i}?k=v\"))"))
        .collect();
    v.push(Multi {
        prog: prog.join("\n"),
        servers: vec![Reply::Routes(Arc::new(rs))],
        env: Vec::new(),
    });
    // Locations that fail: they do not parse, or the next request gets
    // no answer
    v.push(multi(
        r#"print(http.get(URL + "/bad1"))
print(http.get("http://u:secret@127.0.0.1:PORT0/bad2"))
print(http.post(URL + "/bad3", "x"))
print(http.get(URL + "/bad4"))
print(http.get(URL + "/bad5"))"#,
        vec![
            routes(vec![
                ("/bad1", redirect(302, "http://[::1")),
                ("/bad2", redirect(302, "/%zz")),
                ("/bad3", redirect(307, "ftp://x/y")),
                ("/bad4", redirect(302, "http:opaque")),
                ("/bad5", redirect(302, "http://127.0.0.1:PORT1/gone")),
                ("*", named("end")),
            ]),
            // reads the request and ends the connection without answering
            // (a server the test holds: a refused port could be taken)
            Reply::Bytes(Vec::new()),
        ],
        &[],
    ));
    // the body of a redirect is never read: an endless one, one cut short
    v.push(multi(
        r#"print(http.get(URL + "/endless"))
print(http.get(URL + "/short"))
print(http.get(URL + "/chunks"))"#,
        vec![routes(vec![
            (
                "/endless",
                Reply::Endless(bytes("HTTP/1.1 302 Found\r\nLocation: /end\r\n\r\n")),
            ),
            (
                "/short",
                ok("HTTP/1.1 301 Moved\r\nLocation: /end\r\nContent-Length: 10\r\n\r\nabc"),
            ),
            (
                "/chunks",
                ok(
                    "HTTP/1.1 303 See\r\nLocation: /end\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n",
                ),
            ),
            ("*", named("end")),
        ])],
        &[],
    ));
    // a redirect's body is not read: a stalled one, one without a
    // length, a chunked one and a long one all go on to the target at
    // once
    v.push(multi(
        r#"print(http.get(URL + "/hold", timeout: 2s))
print(http.get(URL + "/holdnolen", timeout: 2s))
print(http.get(URL + "/holdchunks", timeout: 2s))
print(http.get(URL + "/holdlong", timeout: 2s))
print(http.get(URL + "/badhold", timeout: 2s))
print(http.request("HEAD", URL + "/headchunks", timeout: 2s))"#,
        vec![routes(vec![
            (
                "/hold",
                Reply::Hold(bytes(
                    "HTTP/1.1 302 Found\r\nLocation: /end\r\nContent-Length: 10\r\n\r\nabc",
                )),
            ),
            (
                "/holdnolen",
                Reply::Hold(bytes("HTTP/1.1 302 Found\r\nLocation: /end\r\n\r\nabc")),
            ),
            (
                "/holdchunks",
                Reply::Hold(bytes(
                    "HTTP/1.1 307 Temp\r\nLocation: /end\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n",
                )),
            ),
            (
                "/holdlong",
                Reply::Hold(bytes(
                    "HTTP/1.1 302 Found\r\nLocation: /end\r\nContent-Length: 5000\r\n\r\nabc",
                )),
            ),
            // a bad Location fails at once, whatever the body does
            (
                "/badhold",
                Reply::Hold(bytes(
                    "HTTP/1.1 302 Found\r\nLocation: http://[::1\r\nContent-Length: 10\r\n\r\nabc",
                )),
            ),
            // a HEAD answer has no body (`Connection: close`: the fake
            // server ends the connection)
            (
                "/headchunks",
                Reply::Hold(bytes(
                    "HTTP/1.1 302 Found\r\nLocation: /end\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n",
                )),
            ),
            ("*", named("end")),
        ])],
        &[],
    ));
    // ten redirects are followed, the eleventh is an error; a loop
    v.push(multi(
        r#"print(http.get(URL + "/r/0"))"#,
        vec![chain(10)],
        &[],
    ));
    v.push(multi(
        r#"print(http.request("HEAD", URL + "/r/0"))"#,
        vec![chain(11)],
        &[],
    ));
    // `redirects` sets the limit (D73): 0 follows none and gives the
    // redirect itself, n follows n and the next is an error
    v.push(multi(
        r#"print(http.get(URL + "/r/0", redirects: 0))
print(http.get(URL + "/r/0", redirects: 2))
print(http.get(URL + "/r/0", redirects: 1))"#,
        vec![chain(2)],
        &[],
    ));
    v.push(multi(
        r#"print(http.post(URL + "/loop", "x"))"#,
        vec![routes(vec![("*", redirect(307, "/loop"))])],
        &[],
    ));
    // Referer: none is added (LB24), one the user set goes as given (an
    // empty one too); userinfo becomes Basic authorization on every
    // request whose URL holds it
    v.push(multi(
        r#"print(http.get("http://u:p@127.0.0.1:PORT0/start?q=1#frag"))
print(http.get(URL + "/start?q=1", headers: {"referer": "mine"}))
print(http.get(URL + "/start?q=1", headers: {"Referer": ""}))"#,
        vec![routes(vec![
            ("/start?q=1", redirect(302, "/next")),
            ("/next", redirect(301, "/last")),
            ("*", named("end")),
        ])],
        &[],
    ));
    // the timeout covers every request together: each answer comes in
    // time for it alone, not both
    v.push(multi(
        r#"print(http.get(URL + "/slow1", timeout: 1500ms))
print(http.get(URL + "/slow1", timeout: 5s))"#,
        vec![routes(vec![
            (
                "/slow1",
                Reply::Slow(Duration::from_secs(1), Box::new(redirect(302, "/slow2"))),
            ),
            (
                "*",
                Reply::Slow(Duration::from_secs(1), Box::new(named("late"))),
            ),
        ])],
        &[],
    ));
    // Another port of the same host drops the sensitive headers, and so
    // does another host (localhost is not 127.0.0.1), also when a later
    // redirect comes back (LB2: they belong to the first URL's origin).
    // Proxy-Authorization goes to no server at all (LB30: no proxy here).
    v.push(multi(
        r#"h = {"authorization": "Bearer t", "cookie": "c=1", "cookie2": "x", "www-authenticate": "w", "proxy-authorization": "p", "proxy-authenticate": "pa", "x-other": "o"}
print(http.get(URL + "/port", headers: h))
print(http.get(URL + "/host", headers: h))"#,
        vec![
            routes(vec![
                ("/port", redirect(302, "http://127.0.0.1:PORT1/p")),
                ("/host", redirect(307, "http://localhost:PORT1/h")),
                ("*", named("back")),
            ]),
            routes(vec![
                ("/h", redirect(302, "http://127.0.0.1:PORT0/back")),
                ("*", named("other")),
            ]),
        ],
        &[],
    ));
    // Host names through a proxy (it never resolves them): subdomains keep
    // the headers, case does not matter, another port or host drops them
    // (LB2: the credentials belong to the first URL's origin)
    let hs = r#"{"authorization": "Bearer t", "cookie": "c=1", "content-type": "text/plain", "x-other": "o"}"#;
    v.push(multi(
        &format!(
            r#"h = {hs}
print(http.post("http://example.test/start", "body", headers: h))
print(http.get("http://EXAMPLE.test/s2", headers: h))
print(http.get("http://example.test/s3", headers: h))
print(http.get("http://u:p@example.test/s4", headers: h))
print(http.get("http://192.0.2.1/s5", headers: h))
print(http.request("PUT", "http://example.test/s6", "b", headers: h))"#
        ),
        vec![routes(vec![
            (
                "http://example.test/start",
                redirect(307, "http://sub.example.test/a"),
            ),
            (
                "http://sub.example.test/a",
                redirect(308, "http://example.test:8080/b"),
            ),
            (
                "http://example.test:8080/b",
                redirect(307, "http://other.test/c"),
            ),
            (
                "http://other.test/c",
                redirect(307, "http://example.test/d"),
            ),
            (
                "http://EXAMPLE.test/s2",
                redirect(302, "http://example.TEST/x"),
            ),
            (
                "http://example.test/s3",
                redirect(302, "http://notexample.test/x"),
            ),
            (
                "http://example.test/s4",
                redirect(302, "http://u2:p2@other.test/x"),
            ),
            (
                "http://192.0.2.1/s5",
                redirect(302, "http://192.0.2.1:8080/x"),
            ),
            (
                "http://example.test/s6",
                redirect(307, "http://xexample.test/x"),
            ),
            ("*", named("end")),
        ])],
        &[("HTTP_PROXY", "http://127.0.0.1:PORT0")],
    ));
    v
}

const REDIRECT_CASES: usize = 18;

#[test]
fn redirects_match_the_expected_output() {
    let cases = redirect_cases();
    assert_eq!(cases.len(), REDIRECT_CASES, "the number of cases");
    let got = run_cases(cases, &[]);
    expected::verify(
        "http/redirects.txt",
        &multi_header("Redirects", "redirect_cases"),
        64 * 1024,
        &got,
    );
}

/// The header of a file of `run_cases` entries.
fn multi_header(what: &str, cases: &str) -> String {
    format!(
        "{what}: the `http` client against fake servers (crates/fung-cli/tests/http.rs,
`{cases}`).
`URL` in a program is \"http://127.0.0.1:PORT0\"; `PORTn` and `$PORTn` are server
n's port, `REFUSED` one nothing listens on. `request <s>.<n>`: the raw requests
server s got.
After a deliberate change: FUNG_EXPECTED=bless cargo test -p fung-cli --test http"
    )
}

/// A proxy that names itself in its answer: a 403 whose reason and body
/// are `name` (a request through it is `Ok` with that body, a CONNECT
/// through it fails with that reason). `Connection: close`, as for
/// `redirect`: several requests go through one proxy.
fn proxy_named(name: &str) -> Reply {
    ok(&format!(
        "HTTP/1.1 403 {name}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{name}",
        name.len()
    ))
}

fn proxy_cases() -> Vec<Multi> {
    let through = r#"print(http.get("http://u:p@example.test/a?b#c", headers: {"cookie": "x", "x-z": "z"}))
print(http.post("http://example.test:8080/p", "한"))
print(http.get("http://[2001:db8::1]:81/"))
print(http.get("http://[fe80::1%25en0]:81/z"))
print(http.get("http://example.test/검색?q=a b"))"#;
    let echo = || routes(vec![("*", named("via proxy"))]);
    vec![
        // http: the absolute URL goes to the proxy
        multi(
            through,
            vec![echo()],
            &[("HTTP_PROXY", "http://127.0.0.1:PORT0")],
        ),
        // the proxy's userinfo becomes Proxy-Authorization
        multi(
            through,
            vec![echo()],
            &[("HTTP_PROXY", "http://pu:p%20w@127.0.0.1:PORT0")],
        ),
        // a proxy without a scheme is http; its path is not used
        multi(
            r#"print(http.get("http://example.test/a"))"#,
            vec![echo()],
            &[("http_proxy", "127.0.0.1:PORT0")],
        ),
        multi(
            r#"print(http.get("http://example.test/a"))"#,
            vec![echo()],
            &[("HTTP_PROXY", "http://127.0.0.1:PORT0/ignored?x=1")],
        ),
        // failures: refused, a bad port, a CGI program
        multi(
            r#"print(http.get("http://example.test/a"))"#,
            vec![],
            &[("HTTP_PROXY", "http://127.0.0.1:REFUSED")],
        ),
        multi(
            r#"print(http.get("http://example.test/a"))"#,
            vec![],
            &[("HTTP_PROXY", "http://127.0.0.1:99999")],
        ),
        multi(
            r#"print(http.get("http://example.test/a"))
print(http.get(URL + "/loopback"))
print(http.get("https://example.test/a"))"#,
            vec![named("direct"), proxy_named("Forbidden")],
            &[
                ("HTTP_PROXY", "http://127.0.0.1:PORT1"),
                ("HTTPS_PROXY", "http://127.0.0.1:PORT1"),
                ("REQUEST_METHOD", "GET"),
            ],
        ),
        // loopback hosts and localhost never use the proxy; LOCALHOST does
        // (the name is compared as written)
        multi(
            r#"print(http.get("http://127.0.0.1:PORT1/a"))
print(http.get("http://localhost:PORT1/b"))
print(http.get("http://[::1]:REFUSED/c"))
print(http.get("http://LOCALHOST:PORT1/d"))"#,
            vec![proxy_named("proxy"), named("direct")],
            &[("HTTP_PROXY", "http://127.0.0.1:PORT0"), ("NO_PROXY", "")],
        ),
        // upper case first; an empty upper-case value counts as unset
        multi(
            r#"print(http.get("http://example.test/"), http.get("https://example.test/"))"#,
            vec![proxy_named("A"), proxy_named("B")],
            &[
                ("HTTP_PROXY", "http://127.0.0.1:PORT0"),
                ("http_proxy", "http://127.0.0.1:PORT1"),
                ("HTTPS_PROXY", "http://127.0.0.1:PORT1"),
                ("https_proxy", "http://127.0.0.1:PORT0"),
            ],
        ),
        multi(
            r#"print(http.get("http://example.test/"), http.get("https://example.test/"))"#,
            vec![proxy_named("A"), proxy_named("B")],
            &[
                ("HTTP_PROXY", ""),
                ("http_proxy", "http://127.0.0.1:PORT1"),
                ("https_proxy", "http://127.0.0.1:PORT0"),
            ],
        ),
        multi(
            r#"print(http.get("http://example.test/"), http.get("http://other.test/"))"#,
            vec![proxy_named("A")],
            &[
                ("HTTP_PROXY", "http://127.0.0.1:PORT0"),
                ("NO_PROXY", "other.test:1"),
                ("no_proxy", "example.test"),
            ],
        ),
        // https: CONNECT host:port (with Proxy-Authorization), and how a
        // proxy's refusal reads
        multi(
            r#"print(http.get("https://example.test/a"))
print(http.get("https://[2001:db8::1]:8443/b"))
print(http.get("https://u:p@example.test:444/c"))"#,
            vec![proxy_named("Forbidden")],
            &[("HTTPS_PROXY", "http://pu:pp@127.0.0.1:PORT0")],
        ),
        multi(
            r#"print(http.get("https://example.test/a"))
print(http.get("https://example.test/b"))
print(http.get("https://example.test/c"))
print(http.get("https://example.test/d"))
print(http.get("https://example.test/e"))
print(http.get("https://example.test/f"))
print(http.get("https://example.test/g", timeout: 300ms))"#,
            vec![routes(vec![
                ("example.test:443", ok("HTTP/1.1 407\r\n\r\n")),
                ("*", ok("")),
            ])],
            &[("HTTPS_PROXY", "127.0.0.1:PORT0")],
        ),
        multi(
            r#"print(http.get("https://example.test/a"))"#,
            vec![ok("garbage\r\n\r\n")],
            &[("HTTPS_PROXY", "127.0.0.1:PORT0")],
        ),
        multi(
            r#"print(http.get("https://example.test/a"))"#,
            vec![ok("HTTP/1.1 200 OK\r\nBad header\r\n\r\n")],
            &[("HTTPS_PROXY", "127.0.0.1:PORT0")],
        ),
        multi(
            r#"print(http.get("https://example.test/a"))"#,
            vec![ok(
                "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 3\r\n\r\nbad",
            )],
            &[("HTTPS_PROXY", "127.0.0.1:PORT0")],
        ),
        multi(
            r#"print(http.get("https://example.test/a", timeout: 300ms))"#,
            vec![Reply::Hold(Vec::new())],
            &[("HTTPS_PROXY", "127.0.0.1:PORT0")],
        ),
        multi(
            r#"print(http.get("https://example.test/a"))"#,
            vec![],
            &[("HTTPS_PROXY", "http://127.0.0.1:REFUSED")],
        ),
    ]
}

const PROXY_CASES: usize = 18;

#[test]
fn proxies_match_the_expected_output() {
    let cases = proxy_cases();
    assert_eq!(cases.len(), PROXY_CASES, "the number of cases");
    let got = run_cases(cases, &[]);
    expected::verify(
        "http/proxies.txt",
        &multi_header("Proxies", "proxy_cases"),
        64 * 1024,
        &got,
    );
}

/// Variables, then (url, "proxy" | "direct") pairs.
type NoProxyRow = (
    &'static [(&'static str, &'static str)],
    &'static [(&'static str, &'static str)],
);

/// Which requests go through the proxy for a NO_PROXY value:
/// `(variables, [(url, "proxy" | "direct")])`.
/// Each table row is one run; its requests run at once, each telling by
/// the proxy's answer whether it went through the proxy (a direct one to
/// these hosts fails or times out; 3 s leaves the proxied ones a wide
/// margin). `HTTP_PROXY` and `HTTPS_PROXY` are
/// always the proxy.
const NO_PROXY_TABLE: &[NoProxyRow] = &[
    (
        &[],
        &[
            ("http://example.test/", "proxy"),
            ("https://example.test/", "proxy"),
            ("http://192.0.2.1/", "proxy"),
            ("http://LOCALHOST:REFUSED/", "proxy"),
            ("http://127.0.0.1:REFUSED/", "direct"),
            ("http://127.1.2.3:REFUSED/", "direct"),
            ("http://[::1]:REFUSED/", "direct"),
            ("http://[::ffff:127.0.0.1]:REFUSED/", "direct"),
            ("http://localhost:REFUSED/", "direct"),
        ],
    ),
    (
        &[("NO_PROXY", "*")],
        &[
            ("http://example.test/", "direct"),
            ("https://example.test/", "direct"),
            ("http://192.0.2.1/", "direct"),
        ],
    ),
    (
        &[("NO_PROXY", "example.test")],
        &[
            ("http://example.test/", "direct"),
            ("http://sub.example.test/", "direct"),
            ("http://notexample.test/", "proxy"),
            ("https://example.test:8443/", "direct"),
            ("http://192.0.2.1/", "proxy"),
        ],
    ),
    (
        &[("NO_PROXY", ".example.test")],
        &[
            ("http://example.test/", "proxy"),
            ("http://sub.example.test/", "direct"),
            ("http://a.b.example.test/", "direct"),
        ],
    ),
    (
        &[("NO_PROXY", "*.example.test")],
        &[
            ("http://example.test/", "proxy"),
            ("http://sub.example.test/", "direct"),
        ],
    ),
    (
        &[("NO_PROXY", "example.test:8080")],
        &[
            ("http://example.test:8080/", "direct"),
            ("http://example.test/", "proxy"),
            ("http://sub.example.test:8080/", "direct"),
        ],
    ),
    (
        &[("NO_PROXY", "example.test:80")],
        &[
            ("http://example.test/", "direct"),
            ("https://example.test/", "proxy"),
            ("http://example.test:80/", "direct"),
        ],
    ),
    (
        &[("NO_PROXY", "EXAMPLE.Test")],
        &[("http://Example.TEST/", "direct")],
    ),
    (
        &[("NO_PROXY", " other.test , example.test ,")],
        &[
            ("http://example.test/", "direct"),
            ("http://other.test/", "direct"),
            ("http://third.test/", "proxy"),
        ],
    ),
    (
        &[("NO_PROXY", "192.0.2.1")],
        &[
            ("http://192.0.2.1/", "direct"),
            ("http://192.0.2.10/", "proxy"),
            ("http://[::ffff:192.0.2.1]/", "direct"),
            ("http://example.test/", "proxy"),
        ],
    ),
    (
        &[("NO_PROXY", "192.0.2.1:8080")],
        &[
            ("http://192.0.2.1:8080/", "direct"),
            ("http://192.0.2.1/", "proxy"),
        ],
    ),
    (
        &[("NO_PROXY", "192.0.2.0/24")],
        &[
            ("http://192.0.2.77/", "direct"),
            ("http://198.51.100.1/", "proxy"),
            ("http://[::ffff:192.0.2.5]/", "direct"),
        ],
    ),
    (
        &[(
            "NO_PROXY",
            "192.0.2.0/0024,198.51.100.0/99999999999999999999",
        )],
        &[
            ("http://192.0.2.5/", "direct"),
            ("http://198.51.100.1/", "proxy"),
        ],
    ),
    (
        &[("NO_PROXY", "2001:db8::1")],
        &[
            ("http://[2001:db8::1]/", "direct"),
            ("http://[2001:db8::2]/", "proxy"),
            ("http://[2001:db8:0:0:0:0:0:1]:81/", "direct"),
        ],
    ),
    (
        &[("NO_PROXY", "[2001:db8::1]:8080")],
        &[
            ("http://[2001:db8::1]:8080/", "direct"),
            ("http://[2001:db8::1]/", "proxy"),
        ],
    ),
    (
        &[("NO_PROXY", "2001:db8::/32")],
        &[
            ("http://[2001:db8:1::5]/", "direct"),
            ("http://[2001:db9::1]/", "proxy"),
            ("http://192.0.2.1/", "proxy"),
        ],
    ),
    (
        &[("NO_PROXY", "::ffff:192.0.2.0/120,198.51.100.0/24")],
        &[
            ("http://192.0.2.5/", "direct"),
            ("http://[::ffff:198.51.100.7]/", "direct"),
            ("http://[2001:db8::5]/", "proxy"),
        ],
    ),
    (
        &[("NO_PROXY", "::/0")],
        &[
            ("http://192.0.2.1/", "proxy"),
            ("http://[2001:db8::5]/", "direct"),
        ],
    ),
    (
        &[("NO_PROXY", ":80,192.0.2.01,example.test.,[2001:db8::1]")],
        &[
            ("http://example.test/", "proxy"),
            ("http://192.0.2.1/", "proxy"),
            ("http://[2001:db8::1]/", "proxy"),
        ],
    ),
    (
        &[("NO_PROXY", "localhost")],
        &[("http://LOCALHOST:REFUSED/", "direct")],
    ),
    (
        &[("no_proxy", "example.test")],
        &[("http://example.test/", "direct")],
    ),
    (
        &[("NO_PROXY", ""), ("no_proxy", "example.test")],
        &[("http://example.test/", "direct")],
    ),
    (
        &[("NO_PROXY", "other.test"), ("no_proxy", "example.test")],
        &[
            ("http://example.test/", "proxy"),
            ("http://other.test/", "direct"),
        ],
    ),
];

const NO_PROXY_ROWS: usize = 23;

#[test]
fn no_proxy_patterns_choose_the_proxy() {
    assert_eq!(NO_PROXY_TABLE.len(), NO_PROXY_ROWS, "the number of rows");
    let bin = fung_bin();
    let refused = refused_port().to_string();
    let mut failures = Vec::new();
    for (vars, urls) in NO_PROXY_TABLE {
        let proxy = Fake::start(proxy_named("via-proxy"));
        let list: Vec<String> = urls
            .iter()
            .map(|(u, _)| format!("{:?}", u.replace("REFUSED", &refused)))
            .collect();
        let src = format!(
            "import http\nfn probe(u) = match http.get(u, timeout: 3s):\n  Ok(r)  => r.body == \"via-proxy\" then \"proxy\" else \"direct\"\n  Err(e) => \"via-proxy\" in e.message then \"proxy\" else \"direct\"\n;;\nprint(scope(fn(s):\n  ts = map([{}], u => spawn(s, () => probe(u)))\n  join(map(ts, t => await(t)!), \" \")\n;;)!)",
            list.join(", ")
        );
        let addr = format!("http://127.0.0.1:{}", proxy.port);
        let mut env = vec![
            ("HTTP_PROXY".to_string(), addr.clone()),
            ("HTTPS_PROXY".to_string(), addr),
        ];
        env.extend(vars.iter().map(|(k, v)| (k.to_string(), v.to_string())));
        let want: Vec<&str> = urls.iter().map(|(_, w)| *w).collect();
        let want = (format!("{}\n", want.join(" ")), String::new(), Some(0));
        let r = run_env(&bin, &src, &env);
        if r != want {
            failures.push(format!(
                "{vars:?} {urls:?}\n  got:  {r:?}\n  want: {want:?}"
            ));
        }
    }
    report(failures);
}

/// What the TLS server answers: a redirect to `?to=`, else what it got:
/// the request line, the host (the request target's, else the `Host`
/// header's), the other headers but `Accept-Encoding` (names in canonical
/// form, sorted, repeated ones joined), and the body. One request per
/// connection, as the client makes.
fn tls_echo(req: &[u8]) -> Vec<u8> {
    let head_end = req
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map_or(req.len(), |i| i + 4);
    let head = String::from_utf8_lossy(&req[..head_end]).into_owned();
    let body = &req[head_end..];
    let mut lines = head.split("\r\n");
    let first: Vec<&str> = lines.next().unwrap_or("").split(' ').collect();
    let (method, target, proto) = (first[0], first[1], first[2]);
    let mut headers: Vec<(String, Vec<String>)> = Vec::new();
    for l in lines.filter(|l| !l.is_empty()) {
        let (k, v) = l.split_once(':').unwrap();
        let k = canonical(k);
        let v = v.trim().to_string();
        match headers.iter_mut().find(|(n, _)| *n == k) {
            Some((_, vs)) => vs.push(v),
            None => headers.push((k, vec![v])),
        }
    }
    let host_header = headers
        .iter()
        .find(|(k, _)| k == "Host")
        .map(|(_, v)| v[0].clone())
        .unwrap_or_default();
    let host = match target.split_once("://") {
        Some((_, rest)) => rest.split(['/', '?']).next().unwrap().to_string(),
        None => host_header,
    };
    let query = target.split_once('?').map_or("", |(_, q)| q);
    let to = query
        .split('&')
        .find_map(|kv| kv.strip_prefix("to="))
        .unwrap_or("");
    if !to.is_empty() {
        return format!(
            "HTTP/1.1 302 Found\r\nConnection: close\r\nLocation: {to}\r\nContent-Length: 0\r\n\r\n"
        )
        .into_bytes();
    }
    headers.retain(|(k, _)| k != "Host" && k != "Accept-Encoding");
    headers.sort();
    let mut text = format!("{method} {target} {proto} host={host}\n").into_bytes();
    for (k, vs) in &headers {
        text.extend_from_slice(format!("{k}: {}\n", vs.join(", ")).as_bytes());
    }
    text.extend_from_slice(body);
    let mut out = format!(
        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\n\r\n",
        text.len()
    )
    .into_bytes();
    out.extend(text);
    out
}

/// A header name in canonical form: `x-h` is `X-H`.
fn canonical(name: &str) -> String {
    let mut up = true;
    name.chars()
        .map(|c| {
            let c = if up {
                c.to_ascii_uppercase()
            } else {
                c.to_ascii_lowercase()
            };
            up = c == '-';
            c
        })
        .collect()
}

/// A TLS server presenting `<cert>.pem` and answering with `tls_echo`;
/// its port.
fn tls_server(cert: &str) -> u16 {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tls");
    common::tls_server::start(
        &data.join(format!("{cert}.pem")),
        &data.join(format!("{cert}.key")),
        Arc::new(tls_echo),
    )
}

/// What https says when the roots are missing or unreadable (L12 H, I):
/// the certificate variables replace the system's store, and a store with
/// no roots (a `scratch` container) or a variable naming a file that
/// cannot be read is said so, not as an unknown authority.
#[test]
fn missing_roots_are_named() {
    let tmp = std::env::temp_dir().join(format!("fung-http-roots-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("empty")).unwrap();
    std::fs::create_dir_all(tmp.join("certs")).unwrap();
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tls");
    std::fs::copy(data.join("ca.pem"), tmp.join("certs/ca.pem")).unwrap();
    std::fs::write(tmp.join("garbage.pem"), "not a certificate\n").unwrap();
    let port = tls_server("localhost");
    let src = format!(
        "import http\nprint(match http.get(\"https://localhost:{port}/\"):\n  Ok(v) => v.status\n  Err(e) => e.message\n;;)"
    );
    let at = |p: &str| tmp.join(p).to_string_lossy().into_owned();
    let cases: Vec<(&str, String, String)> = vec![
        (
            "SSL_CERT_FILE",
            at("missing.pem"),
            format!(
                "no root certificates found (cannot read SSL_CERT_FILE `{}`: no such file or directory)",
                at("missing.pem")
            ),
        ),
        (
            "SSL_CERT_FILE",
            at("garbage.pem"),
            "no root certificates found (none in SSL_CERT_FILE)".into(),
        ),
        (
            "SSL_CERT_DIR",
            at("empty"),
            "no root certificates found (none in SSL_CERT_DIR)".into(),
        ),
        ("SSL_CERT_DIR", at("certs"), "200".into()),
        (
            "SSL_CERT_FILE",
            data.join("other-ca.pem").to_string_lossy().into_owned(),
            "unknown certificate authority".into(),
        ),
    ];
    for (var, value, want) in cases {
        let o = run_env(&fung_bin(), &src, &[(var.to_string(), value.clone())]);
        let want = format!("cannot request `https://localhost:{port}/`: {want}\n");
        let want = if want.ends_with(": 200\n") {
            "200\n".to_string()
        } else {
            want
        };
        assert_eq!(o.0, want, "{var}={value}: {}", o.1);
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

/// The client's message for `src`'s request (the `Err`'s message, or
/// the status), run with `env`.
fn client_says(src_url_call: &str, env: &[(String, String)]) -> String {
    let src = format!(
        "import http\nprint(match {src_url_call}:\n  Ok(v) => v.status\n  Err(e) => e.message\n;;)"
    );
    let o = run_env(&fung_bin(), &src, env);
    assert_eq!(o.1, "", "{src_url_call}");
    o.0.trim_end().to_string()
}

/// A host goes out in ASCII (L13 H7): a non-ASCII name, written or
/// escaped, is refused with the way out (punycode) instead of sent in
/// other bytes, and a bracketed address that is no IPv6 address is
/// refused before any lookup. Shown URLs escape their fragment and show a
/// UTF-8 user name decoded (H8).
#[test]
fn hosts_that_cannot_go_out_are_refused() {
    let cases = [
        (
            "http.get(\"http://例え.jp/\")",
            "cannot request `http://例え.jp/`: invalid URL: non-ASCII host `例え.jp` (write it in punycode, `xn--…`)",
        ),
        (
            "http.get(\"http://ex%C3%A9.com/\")",
            "cannot request `http://ex%C3%A9.com/`: invalid URL: non-ASCII host `exé.com` (write it in punycode, `xn--…`)",
        ),
        (
            "http.get(\"http://[1:2]:1/\")",
            "cannot request `http://[1:2]:1/`: invalid URL: invalid IP address `1:2`",
        ),
        (
            "http.get(\"http://u%C3%A9:pw@127.0.0.1:1/#a b\")",
            "cannot request `http://ué:***@127.0.0.1:1/#a%20b`: connection refused",
        ),
    ];
    for (call, want) in cases {
        assert_eq!(client_says(call, &[]), want);
    }
}

/// A proxy of a scheme the client does not speak is refused (L13 H6),
/// not taken for an http proxy on port 80.
#[test]
fn an_unknown_proxy_scheme_is_refused() {
    assert_eq!(
        client_says(
            "http.get(\"http://example.test/\")",
            &[("HTTP_PROXY".into(), "foo://127.0.0.1".into())]
        ),
        "cannot request `http://example.test/`: proxy `127.0.0.1`: unsupported proxy scheme `foo`"
    );
}

/// A proxy variable that does not read as a URL is an error for the
/// requests that would use it (LB25), not a direct connection or a host
/// read from the wrong part; requests that do not use the proxy (a
/// loopback host here) are not affected. The message names the variable
/// read.
#[test]
fn an_invalid_proxy_is_an_error() {
    let direct = Fake::start(ok("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"));
    // (variable, value, the value as the error shows it, why)
    for (var, value, shown, why) in [
        (
            "HTTP_PROXY",
            "http://%zz",
            "http://%zz",
            "invalid escape `%zz`",
        ),
        (
            "http_proxy",
            "http://a b:3128",
            "http://a b:3128",
            "invalid character ` ` in host",
        ),
        (
            "HTTP_PROXY",
            "http://[::1:3128",
            "http://[::1:3128",
            "missing `]` in host",
        ),
        ("HTTP_PROXY", "http://", "http://", "no host"),
        ("HTTP_PROXY", "http://:3128", "http://:3128", "no host"),
        // a scheme without `//` is no host named `http:`
        (
            "HTTP_PROXY",
            "http:/proxy:3128",
            "http:/proxy:3128",
            "missing `//` after `http:`",
        ),
        // the password is hidden, whether the value parses or not
        (
            "HTTP_PROXY",
            "http://u:hunter2@%zz",
            "http://u:***@%zz",
            "invalid escape `%zz`",
        ),
        (
            "HTTP_PROXY",
            "u:hunter2@[::1:3128",
            "u:***@[::1:3128",
            "missing `]` in host",
        ),
        (
            "HTTP_PROXY",
            "http://u:hunter2@",
            "http://u:***@",
            "no host",
        ),
        (
            "HTTP_PROXY",
            "http://u:hunter2@:3128",
            "http://u:***@:3128",
            "no host",
        ),
        (
            "HTTP_PROXY",
            "http:/u:hunter2@proxy",
            "http:/u:***@proxy",
            "missing `//` after `http:`",
        ),
    ] {
        let env = [(var.to_string(), value.to_string())];
        let got = client_says("http.get(\"http://example.test/x\")", &env);
        assert_eq!(
            got,
            format!("cannot request `http://example.test/x`: invalid {var} `{shown}`: {why}"),
            "{var}={value}"
        );
        assert!(!got.contains("hunter2"), "{got}");
        assert_eq!(
            client_says(
                &format!("http.get(\"http://127.0.0.1:{}/x\")", direct.port),
                &env
            ),
            "200",
            "{var}={value}"
        );
    }
    assert_eq!(direct.take().len(), 11);
    // a valid proxy's failure names its host alone
    let got = client_says(
        "http.get(\"http://example.test/x\")",
        &[(
            "HTTP_PROXY".to_string(),
            format!("http://u:hunter2@127.0.0.1:{}", refused_port()),
        )],
    );
    assert!(
        got.ends_with(": connection refused") && !got.contains("hunter2"),
        "{got}"
    );
    // HTTPS_PROXY likewise, for https requests only
    let env = [
        ("HTTPS_PROXY".to_string(), "http://%zz".to_string()),
        ("HTTP_PROXY".to_string(), "127.0.0.1:1".to_string()),
    ];
    assert_eq!(
        client_says("http.get(\"https://example.test/x\")", &env),
        "cannot request `https://example.test/x`: invalid HTTPS_PROXY `http://%zz`: invalid escape `%zz`"
    );
}

/// Redirects add no `Referer` (LB24, D23): the URL before can hold
/// secrets (an OAuth `code`, a signed query) and a fragment, and a client
/// library is no browser. A `Referer` the user sets goes as any header.
#[test]
fn redirects_add_no_referer() {
    let end = Fake::start(ok("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"));
    let first = Fake::start(Reply::Routes(Arc::new(vec![
        ("/same".to_string(), redirect(302, "/end")),
        (
            "/away?access_token=SECRET".to_string(),
            redirect(302, &format!("http://127.0.0.1:{}/landing", end.port)),
        ),
        ("*".to_string(), named("end")),
    ])));
    let src = format!(
        "import http\nprint(http.get(\"http://127.0.0.1:{p}/same#frag\")!.status)\nprint(http.get(\"http://127.0.0.1:{p}/away?access_token=SECRET#frag\")!.status)\nprint(http.get(\"http://127.0.0.1:{p}/same\", headers: {{Referer: \"mine\"}})!.status)",
        p = first.port
    );
    assert_eq!(
        run(&fung_bin(), &src),
        ("200\n200\n200\n".into(), String::new(), Some(0))
    );
    let referers = |reqs: Vec<Vec<u8>>| -> Vec<Vec<String>> {
        reqs.iter()
            .map(|r| {
                String::from_utf8_lossy(r)
                    .split("\r\n")
                    .filter_map(|l| l.strip_prefix("Referer: ").map(str::to_string))
                    .collect()
            })
            .collect()
    };
    let none: Vec<String> = vec![];
    assert_eq!(
        referers(first.take()),
        [
            none.clone(),
            none.clone(),
            none.clone(),
            vec!["mine".to_string()],
            vec!["mine".to_string()]
        ]
    );
    assert_eq!(referers(end.take()), [none]);
}

/// A user's `Proxy-Authorization` is for the proxy alone (LB30, RFC 9110
/// 11.7.2): through an http proxy it goes once (the user's own, over the
/// proxy URL's userinfo, as `Authorization` over the URL's), over a
/// tunnel only on the CONNECT, and without a proxy nowhere.
#[test]
fn a_users_proxy_authorization_goes_to_the_proxy_alone() {
    let lines = |r: &[u8]| -> Vec<String> {
        String::from_utf8_lossy(r)
            .split("\r\n")
            .filter(|l| l.starts_with("Proxy-Authorization: "))
            .map(str::to_string)
            .collect()
    };
    let call =
        "http.get(\"http://example.test/x\", headers: {\"Proxy-Authorization\": \"Basic USERS\"})";
    for (proxy_user, want) in [("", "Basic USERS"), ("u:p@", "Basic USERS")] {
        let proxy = Fake::start(proxy_named("via"));
        let env = [(
            "HTTP_PROXY".to_string(),
            format!("http://{proxy_user}127.0.0.1:{}", proxy.port),
        )];
        assert_eq!(client_says(call, &env), "403", "{proxy_user}");
        let got = proxy.take();
        assert_eq!(got.len(), 1);
        assert_eq!(
            lines(&got[0]),
            [format!("Proxy-Authorization: {want}")],
            "{proxy_user}"
        );
    }
    // the proxy URL's userinfo alone, as before
    let proxy = Fake::start(proxy_named("via"));
    let env = [(
        "HTTP_PROXY".to_string(),
        format!("http://u:p@127.0.0.1:{}", proxy.port),
    )];
    assert_eq!(
        client_says("http.get(\"http://example.test/x\")", &env),
        "403"
    );
    assert_eq!(lines(&proxy.take()[0]), ["Proxy-Authorization: Basic dTpw"]);
    // no proxy: not sent
    let direct = Fake::start(ok("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"));
    assert_eq!(
        client_says(
            &format!(
                "http.get(\"http://127.0.0.1:{}/x\", headers: {{\"Proxy-Authorization\": \"Basic USERS\"}})",
                direct.port
            ),
            &[]
        ),
        "200"
    );
    assert_eq!(lines(&direct.take()[0]), Vec::<String>::new());
    // https: on the CONNECT, not inside the tunnel
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tls");
    let tunnel = Fake::start(Reply::Tunnel(tls_server("wrongname")));
    let src = "import http\nr = http.get(\"https://wrong.example/x\", headers: {\"Proxy-Authorization\": \"Basic USERS\"})!\nprint(r.status)\nprint(\"Proxy-Authorization\" in r.body)";
    let o = run_env(
        &fung_bin(),
        src,
        &[
            (
                "HTTPS_PROXY".to_string(),
                format!("http://u:p@127.0.0.1:{}", tunnel.port),
            ),
            (
                "SSL_CERT_FILE".to_string(),
                data.join("ca.pem").to_string_lossy().into_owned(),
            ),
        ],
    );
    assert_eq!((o.0.as_str(), o.1.as_str()), ("200\nfalse\n", ""));
    let got = tunnel.take();
    assert_eq!(lines(&got[0]), ["Proxy-Authorization: Basic USERS"]);
}

/// A user's `Proxy-Authorization` stays behind once a redirect leaves the
/// first URL's origin, as the other credentials do (`_sensitive`): the
/// proxy can differ from hop to hop (http and https have their own), so
/// the next request falls back to the proxy URL's userinfo, or none. A
/// redirect within the origin keeps it.
#[test]
fn a_users_proxy_authorization_stays_behind_on_another_origin() {
    let proxy = Fake::start(routes(vec![
        ("http://example.test/same", redirect(302, "/end")),
        (
            "http://example.test/away",
            redirect(302, "http://other.test/end"),
        ),
        ("*", proxy_named("via")),
    ]));
    let sent = |reqs: Vec<Vec<u8>>| -> Vec<Vec<String>> {
        reqs.iter()
            .map(|r| {
                String::from_utf8_lossy(r)
                    .split("\r\n")
                    .filter_map(|l| l.strip_prefix("Proxy-Authorization: ").map(str::to_string))
                    .collect()
            })
            .collect()
    };
    let call = |path: &str| {
        format!(
            "http.get(\"http://example.test/{path}\", headers: {{\"Proxy-Authorization\": \"Basic USERS\"}})"
        )
    };
    for (user, fallback) in [("", vec![]), ("u:p@", vec!["Basic dTpw".to_string()])] {
        let env = [(
            "HTTP_PROXY".to_string(),
            format!("http://{user}127.0.0.1:{}", proxy.port),
        )];
        assert_eq!(client_says(&call("same"), &env), "403");
        assert_eq!(client_says(&call("away"), &env), "403");
        let users = vec!["Basic USERS".to_string()];
        assert_eq!(
            sent(proxy.take()),
            [users.clone(), users.clone(), users, fallback],
            "{user}"
        );
    }
}

/// `max_body` bounds the answer a request reads (L13 H10); it is a count.
#[test]
fn max_body_bounds_the_answer() {
    let f = Fake::start(ok(
        "HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\n01234567890123456789",
    ));
    let url = format!("http://127.0.0.1:{}/", f.port);
    assert_eq!(
        client_says(&format!("http.get(\"{url}\", max_body: 20)"), &[]),
        "200"
    );
    let f = Fake::start(ok(
        "HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\n01234567890123456789",
    ));
    let url = format!("http://127.0.0.1:{}/", f.port);
    assert_eq!(
        client_says(&format!("http.get(\"{url}\", max_body: 19)"), &[]),
        format!("cannot request `{url}`: response body longer than 19 bytes")
    );
    let o = run(
        &fung_bin(),
        "import http\nhttp.get(\"http://x/\", max_body: -1)",
    );
    assert!(
        o.1.starts_with("error[E0403]: argument `max_body` must be a non-negative int"),
        "{}",
        o.1
    );
}

/// The kind of a failed request tells a mistake from a failure worth
/// another try (D70): the syntax of a URL, scheme, address or proxy value
/// is `'invalid`, a transport failure `'network`, an answer past
/// `max_body` `'io` (as any outside text over its limit, 11-10 D22). The
/// server's address is checked the same way.
#[test]
fn failure_kinds_tell_mistakes_from_failures() {
    let kind = |call: &str, env: &[(String, String)]| {
        let src = format!(
            "import http\nprint(match {call}:\n  Ok(v) => v.status\n  Err(e) => e.kind\n;;)"
        );
        let o = run_env(&fung_bin(), &src, env);
        assert_eq!(o.1, "", "{call}");
        o.0.trim_end().to_string()
    };
    let port = refused_port();
    let f = Fake::start(ok(
        "HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\n01234567890123456789",
    ));
    let proxy = [("HTTP_PROXY".to_string(), "http:/proxy:3128".to_string())];
    for (call, env, want) in [
        (
            format!("http.get(\"http://127.0.0.1:{port}/\")"),
            &[][..],
            "'network",
        ),
        ("http.get(\"ftp://x/\")".to_string(), &[][..], "'invalid"),
        ("http.get(\"http://\")".to_string(), &[][..], "'invalid"),
        ("http.get(\"x\")".to_string(), &[][..], "'invalid"),
        (
            "http.get(\"http://exa mple.com/\")".to_string(),
            &[][..],
            "'invalid",
        ),
        (
            "http.get(\"http://127.0.0.1:99999/\")".to_string(),
            &[][..],
            "'invalid",
        ),
        (
            "http.get(\"http://example.com/\")".to_string(),
            &proxy[..],
            "'invalid",
        ),
        (
            format!("http.get(\"http://127.0.0.1:{}/\", max_body: 3)", f.port),
            &[][..],
            "'io",
        ),
        (
            "http.serve(\"a\", _ => \"\")".to_string(),
            &[][..],
            "'invalid",
        ),
        (
            "http.serve(\"127.0.0.1:99999\", _ => \"\")".to_string(),
            &[][..],
            "'invalid",
        ),
    ] {
        assert_eq!(kind(&call, env), want, "{call}");
    }
}

/// A CONNECT answered with any 2xx is the tunnel (L13 H9, RFC 9110
/// 9.3.6), its framing headers ignored.
#[test]
fn any_2xx_answer_to_connect_is_the_tunnel() {
    let target = tls_server("localhost");
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy = l.local_addr().unwrap().port();
    // the proxy's thread carries bytes until the TLS server closes; it
    // is not waited for (as the fake proxy's are not)
    std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut head = Vec::new();
        let mut b = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") && s.read(&mut b).unwrap() == 1 {
            head.push(b[0]);
        }
        s.write_all(b"HTTP/1.1 204 Tunnel\r\nContent-Length: 5\r\n\r\n")
            .unwrap();
        let up = TcpStream::connect(("127.0.0.1", target)).unwrap();
        let (mut a, mut bb) = (s.try_clone().unwrap(), up.try_clone().unwrap());
        let t = std::thread::spawn(move || {
            let _ = std::io::copy(&mut a, &mut bb);
            let _ = bb.shutdown(Shutdown::Write);
        });
        let (mut up, mut down) = (up, s);
        let _ = std::io::copy(&mut up, &mut down);
        let _ = down.shutdown(Shutdown::Write);
        let _ = t.join();
    });
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tls");
    let got = client_says(
        &format!("http.get(\"https://localhost:{target}/\")"),
        &[
            ("HTTPS_PROXY".into(), format!("http://127.0.0.1:{proxy}")),
            (
                "SSL_CERT_FILE".into(),
                data.join("ca.pem").to_string_lossy().into_owned(),
            ),
        ],
    );
    assert_eq!(got, "200");
}

/// A server may answer before the request is all sent and close (RFC
/// 9112 9.6): the answer is read although the write failed (L13 H5).
/// The server reads the head, answers 413, then closes with the body
/// unread, which resets the connection under the client's write.
#[test]
fn an_early_answer_is_read_after_a_failed_write() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let h = std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut head = Vec::new();
        let mut b = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") && s.read(&mut b).unwrap() == 1 {
            head.push(b[0]);
        }
        s.write_all(b"HTTP/1.1 413 Content Too Large\r\nContent-Length: 4\r\nConnection: close\r\n\r\nbig\n")
            .unwrap();
        // the answer is on its way before the close resets the rest
        std::thread::sleep(Duration::from_millis(100));
    });
    let got = client_says(
        &format!("http.post(\"http://127.0.0.1:{port}/\", repeat(\"x\", 64000000))"),
        &[],
    );
    h.join().unwrap();
    assert_eq!(got, "413");
}

const TUNNEL_CASES: usize = 3;

/// https through a proxy's CONNECT tunnel: the fake proxy records the
/// CONNECT and carries the bytes to a TLS server for `wrong.example`
/// (a name no one resolves: only the proxy's tunnel reaches it), trusted
/// through `SSL_CERT_FILE`. What the server got comes back in the body.
/// Also: redirects inside the tunnel (no Referer, LB24), a
/// name the certificate does not hold, and an http request through an
/// https proxy (a TLS server for localhost answering the absolute URL).
#[test]
fn https_through_a_proxy_matches_the_expected_output() {
    let tmp = std::env::temp_dir().join(format!("fung-http-tunnel-{}", std::process::id()));
    std::fs::create_dir_all(tmp.join("certs")).unwrap();
    let (wrong, local) = (tls_server("wrongname"), tls_server("localhost"));
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tls");
    let words = [
        ("TLSPORT", wrong.to_string()),
        ("LOCALTLS", local.to_string()),
        (
            "SSL_CERT_FILE",
            data.join("ca.pem").to_string_lossy().into_owned(),
        ),
        (
            "SSL_CERT_DIR",
            tmp.join("certs").to_string_lossy().into_owned(),
        ),
    ];
    let show =
        "fn show(r) = match r:\n  Ok(v)  => \"${v.status} ${v.body}\"\n  Err(e) => e.message\n;;\n";
    let tunnel = || Reply::Tunnel(wrong);
    let cases = vec![
        multi(
            &format!(
                r#"{show}print(show(http.get("https://wrong.example:TLSPORT/a?b=1", headers: {{"x-h": "1", "cookie": "c"}})))
print(show(http.post("https://u:p@wrong.example/p", "한글")))
print(show(http.get("https://wrong.example/r?to=/final")))
print(show(http.get("https://wrong.example/r?to=http://127.0.0.1:PORT1/x")))
print(show(http.get("https://wrong.example/r?to=https://wrong.example:8443/y", headers: {{"authorization": "a"}})))"#
            ),
            vec![tunnel(), named("plain")],
            &[("HTTPS_PROXY", "http://pu:pp@127.0.0.1:PORT0")],
        ),
        multi(
            &format!(r#"{show}print(show(http.get("https://other.example/")))"#),
            vec![tunnel()],
            &[("HTTPS_PROXY", "127.0.0.1:PORT0")],
        ),
        multi(
            &format!(
                r#"{show}print(show(http.get("http://example.test/a?b", headers: {{"x-h": "1"}})))"#
            ),
            vec![],
            &[("HTTP_PROXY", "https://pu:pp@localhost:LOCALTLS")],
        ),
    ];
    assert_eq!(cases.len(), TUNNEL_CASES, "the number of cases");
    let got = run_cases(cases, &words);
    let _ = std::fs::remove_dir_all(&tmp);
    expected::verify(
        "http/tunnel.txt",
        &multi_header(
            "https through a proxy",
            "https_through_a_proxy_matches_the_expected_output",
        ),
        64 * 1024,
        &got,
    );
}

/// SOCKS proxies and https through an https proxy (TLS inside TLS) are
/// not supported.
#[test]
fn unsupported_proxies_are_errors() {
    let bin = fung_bin();
    let cases = [
        (
            "HTTP_PROXY",
            "socks5://127.0.0.1:1080",
            "http://example.test/",
            "socks5 proxies are not supported",
        ),
        (
            "HTTPS_PROXY",
            "https://127.0.0.1:1",
            "https://example.test/",
            "https through an https proxy is not supported",
        ),
    ];
    for (var, proxy, url, why) in cases {
        let src = format!("import http\nprint(http.get(\"{url}\"))");
        let got = run_env(&bin, &src, &[(var.to_string(), proxy.to_string())]);
        let at = proxy.split("://").nth(1).unwrap();
        let want = format!(
            "Err({{kind: 'invalid, message: \"cannot request `{url}`: proxy `{at}`: {why}\"}})\n"
        );
        assert_eq!(got, (want, String::new(), Some(0)));
    }
}

// ---- The server (Task 5) ---------------------------------------------
//
// Raw requests go to a fung server running `SERVER`, and its answers
// are kept byte for byte, the value of `Date` aside (checked for its
// form, then masked). Each request says `Connection: close` unless
// noted: the server answers one request per connection (06 "fung HTTP
// 약속"); `keep_alive_answers_say_connection_close` checks the answers
// without it.

/// The program the server runs. The handler's path names what it
/// answers; `/count` prints, so a request that must not reach the
/// handler (413) shows in the standard output if it does.
const SERVER: &str = r#"import http
import json
fn handle(req) = match req.path:
  "/text"      => "hello"
  "/map"       => {status: 201, headers: {"x-b": "2", "X-A": "1", "x-c": ""}, body: "made"}
  "/typed"     => {headers: {"content-type": "application/json"}, body: "{}"}
  "/empty"     => {status: 404}
  "/hangul"    => "안녕하세요, 한글 본문"
  "/count"     => fn(): print("called ${req.method}"); "counted" ;;()
  "/fail"      => fail("bug ${req.method}")
  "/badtype"   => 42
  "/badstatus" => {status: "200"}
  "/range"     => {status: 600}
  "/badbody"   => {body: 1}
  "/badheader" => {headers: {"x-a": 1}}
  "/badlength" => {headers: {"content-length": "3"}, body: "hello"}
  "/te"        => {headers: {"transfer-encoding": "chunked"}, body: "hello"}
  "/trailer"   => {headers: {trailer: "x-t"}, body: "t"}
  "/twice"     => {headers: {"X-A": "1", "x-a": "2"}}
  "/headlength" => {headers: {"content-length": "5"}}
  "/headers"   => {headers: {"x-sp": "  d  ", "date": "Mon, 01 Jan 2001 00:00:00 GMT"}, body: "h"}
  "/close"     => {headers: {connection: "close"}, body: "c"}
  "/keep"      => {headers: {connection: "keep-alive"}, body: "k"}
  "/length"    => {headers: {"content-length": "1"}, body: "l"}
  "/nocontent" => {status: 204, body: "x"}
  "/notmod"    => {status: 304, headers: {etag: "e"}, body: "x"}
  "/early"     => {status: 103, headers: {link: "</a>"}, body: "x"}
  "/switch"    => {status: 101}
  "/odd"       => {status: 299, body: "odd"}
  "/quit"      => exit(3)
  p when starts_with(p, "/echo") or p == "" or p == "*" => json.stringify(as_json(req))
  _            => {status: 404, body: "no such page"}
;;
# JSON has no tuples (D80): the pairs go as lists
fn lists(ps) = map(ps, ((k, v)) => [k, v])
fn as_json(req) = put(put(req, "query_pairs", lists(req.query_pairs)), "header_lines", lists(req.header_lines))
print(http.serve("127.0.0.1:0", handle, ready: a => print(a)))
"#;

/// A running server: the child, its address, and its standard output
/// after the address (read by a thread). Dropping it, as a panicking
/// test does, kills the server and waits for it.
struct Served {
    child: common::Reaped,
    addr: String,
    out: std::thread::JoinHandle<String>,
}

/// Starts `bin -e src` and reads the address it prints when ready.
fn serve(bin: &Path, src: &str) -> Served {
    serve_args(bin, &["-e", src])
}

/// Starts `bin args` and reads the address in the first line it prints
/// (the line itself, or the host and port of an `http://` URL in it).
fn serve_args(bin: &Path, args: &[&str]) -> Served {
    use std::io::BufRead;
    let mut child = common::Reaped::new(
        common::spawn(
            std::process::Command::new(bin)
                .env("TZ", common::TZ)
                .args(args)
                .current_dir(common::repo())
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped()),
        )
        .unwrap(),
    );
    let mut lines = std::io::BufReader::new(child.stdout.take().unwrap());
    let (tx, rx) = std::sync::mpsc::channel();
    let out = std::thread::spawn(move || {
        let mut first = String::new();
        lines.read_line(&mut first).unwrap();
        let first = first.trim_end();
        let addr = match first.split_once("http://") {
            Some((_, url)) => url.split('/').next().unwrap(),
            None => first,
        };
        tx.send(addr.to_string()).unwrap();
        let mut rest = String::new();
        let _ = lines.read_to_string(&mut rest);
        rest
    });
    let addr = match rx.recv_timeout(CHILD_LIMIT) {
        Ok(a) => a,
        // dropping `child` kills it
        Err(_) => panic!("{} did not start serving", bin.display()),
    };
    Served { child, addr, out }
}

impl Served {
    /// Ends a server that would serve on: (stdout after the address,
    /// stderr).
    fn kill(mut self) -> (String, String) {
        let _ = self.child.kill();
        let o = self.finish();
        (o.0, o.1)
    }

    /// Waits for the server to end (a request ends it), killing it after
    /// `CHILD_LIMIT`: (stdout after the address, stderr, exit code).
    fn finish(mut self) -> Out {
        let start = std::time::Instant::now();
        while self.child.try_wait().unwrap().is_none() {
            if start.elapsed() > CHILD_LIMIT {
                let _ = self.child.kill();
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let status = self.child.wait().unwrap();
        let mut err = String::new();
        self.child
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut err)
            .unwrap();
        (self.out.join().unwrap(), err, status.code())
    }
}

/// Sends `req` (from a thread, so a big one cannot block the reading)
/// and reads the answer to the end of the connection. `half_close` ends
/// the sending side after the request.
fn exchange(addr: &str, req: Vec<u8>, half_close: bool) -> Vec<u8> {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let mut w = s.try_clone().unwrap();
    let writer = std::thread::spawn(move || {
        // a server that answers early may close before all of it is sent
        let _ = w.write_all(&req);
        if half_close {
            let _ = w.shutdown(Shutdown::Write);
        }
    });
    let mut got = Vec::new();
    let mut buf = [0u8; 65536];
    loop {
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => got.extend_from_slice(&buf[..n]),
            Err(e) => {
                got.extend_from_slice(format!("<{}>", e.kind()).as_bytes());
                break;
            }
        }
    }
    writer.join().unwrap();
    got
}

/// The answer with each `Date` value checked for its form
/// (`Mon, 02 Jan 2006 15:04:05 GMT`) and replaced by `<date>`; a handler's
/// own `Date` (2001) is kept.
fn mask_date(b: &[u8]) -> String {
    let text = String::from_utf8_lossy(b).into_owned();
    let mut out = String::new();
    let mut rest = text.as_str();
    while let Some(i) = rest.find("\r\nDate: ") {
        let start = i + "\r\nDate: ".len();
        let end = start + rest[start..].find("\r\n").unwrap_or(rest.len() - start);
        let v = &rest[start..end];
        out.push_str(&rest[..start]);
        if v.contains("2001") {
            out.push_str(v);
        } else {
            let form = v.len() == 29
                && v.ends_with(" GMT")
                && v.as_bytes()[3] == b','
                && v[17..25].chars().filter(|c| *c == ':').count() == 2;
            out.push_str(if form { "<date>" } else { v });
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// `GET <target>` with a Host and `Connection: close`.
fn get(target: &str) -> Vec<u8> {
    format!("GET {target} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").into_bytes()
}

/// A chunked body: each piece one chunk (sizes in hex), then the end and
/// a trailer.
fn chunked(pieces: &[&[u8]]) -> Vec<u8> {
    let mut b = Vec::new();
    for p in pieces {
        b.extend_from_slice(format!("{:x}\r\n", p.len()).as_bytes());
        b.extend_from_slice(p);
        b.extend_from_slice(b"\r\n");
    }
    b.extend_from_slice(b"0\r\nX-Trailer: t\r\n\r\n");
    b
}

/// The requests the server gets, in order: (raw bytes, end the sending
/// side after them). The last one (`/quit`) ends the server.
fn server_requests() -> Vec<(Vec<u8>, bool)> {
    let post = |path: &str, head: &str, body: &[u8]| {
        let mut b = format!("POST {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n{head}\r\n")
            .into_bytes();
        b.extend_from_slice(body);
        b
    };
    let han = "한".as_bytes();
    let big = 16 * 1024 * 1024 + 1;
    // chunked bodies of 1 MiB chunks plus `extra` bytes
    let mib_chunks = |n: usize, extra: usize| {
        let mut b: Vec<u8> = Vec::new();
        for size in std::iter::repeat_n(1024 * 1024, n).chain((extra > 0).then_some(extra)) {
            b.extend_from_slice(format!("{size:x}\r\n").as_bytes());
            b.extend(std::iter::repeat_n(b'x', size));
            b.extend_from_slice(b"\r\n");
        }
        b.extend_from_slice(b"0\r\n\r\n");
        b
    };
    // 9999 `&`: 10000 pairs (the server's limit), then 10001 (400, LB22)
    let many = "a=1&".repeat(9999);
    let raw = |s: &str| (s.as_bytes().to_vec(), false);
    let mut v: Vec<(Vec<u8>, bool)> = vec![
        // answers
        (get("/text"), false),
        (get("/map"), false),
        (get("/typed"), false),
        (get("/empty"), false),
        (get("/hangul"), false),
        (get("/count"), false),
        (get("/headers"), false),
        (get("/close"), false),
        (get("/keep"), false),
        (get("/length"), false),
        (get("/nocontent"), false),
        (get("/notmod"), false),
        (get("/early"), false),
        (get("/switch"), false),
        (get("/odd"), false),
        (get("/nowhere"), false),
        raw("HEAD /text HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"),
        raw("HEAD /empty HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"),
        raw("GET /text HTTP/1.0\r\n\r\n"),
        // what the handler gets
        (
            get("/echo?a=1&b=x+y&a=2&c=%41&d;e=1&%ED%95%9C=%ED%95%9C&&e=&f&%41=%2B"),
            false,
        ),
        // a bad escape in the query is 400, as in the path (LB27)
        (get("/echo?a=1&c=%41%zz"), false),
        (get("/echo%20x/%ED%95%9C/a+b"), false),
        (get("/echo?"), false),
        (get(&format!("/echo?{many}b=2")), false),
        (get(&format!("/echo?{many}a=1&b=2")), false),
        raw(
            "GET /echo HTTP/1.1\r\nHost: x\r\nX-Foo: a\r\nx-foo: b\r\nPragma: no-cache\r\nX-Folded: one\r\n  two\r\nX-Empty:\r\nConnection: close\r\n\r\n",
        ),
        raw("GET http://example.com/echo/abs?q=1 HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"),
        raw("OPTIONS * HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"),
        raw("GET /echo\r\nHost: x\r\n\r\n"),
        raw("GET /echo HTTP/1.1\nHost: x\nConnection: close\n\n"),
        (post("/echo", "Content-Length: 5\r\n", b"hello"), false),
        raw("HEAD /echo HTTP/1.1\r\nHost: x\r\nConnection: close\r\nContent-Length: 2\r\n\r\nhi"),
        (post("/echo", "Content-Length: 0\r\n", b""), false),
        (post("/echo", "", b""), false),
        (
            post(
                "/echo",
                "Transfer-Encoding: chunked\r\nContent-Length: 99\r\n",
                &chunked(&[b"ab", &han[..1], &han[1..], b"c"]),
            ),
            false,
        ),
        (
            post(
                "/echo",
                "Content-Length: 3\r\nContent-Length: 3\r\n",
                b"abc",
            ),
            false,
        ),
        (
            post(
                "/echo",
                "Expect: 100-continue\r\nContent-Length: 2\r\n",
                b"hi",
            ),
            false,
        ),
        (post("/echo", "Expect: 100-Continue, x\r\n", b""), false),
        (post("/echo", "Expect: x\r\n", b""), false),
        raw("POST /echo HTTP/1.0\r\nExpect: 100-continue\r\nContent-Length: 2\r\n\r\nhi"),
        raw("POST /echo HTTP/1.0\r\nTransfer-Encoding: chunked\r\nContent-Length: 2\r\n\r\nhi"),
        // the handler fails: 500 and a line on stderr
        (get("/fail"), false),
        (get("/badtype"), false),
        (get("/badstatus"), false),
        (get("/range"), false),
        (get("/badbody"), false),
        (get("/badheader"), false),
        // the server frames the answer (L13): a length that is not the
        // body's, a transfer coding, a trailer or a connection option
        // of the handler's is a bad answer, as is a name given twice
        // (case aside); a length without a body is the GET's for HEAD
        (get("/badlength"), false),
        (get("/te"), false),
        (get("/trailer"), false),
        (get("/twice"), false),
        raw("HEAD /headlength HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"),
        (get("/headlength"), false),
        raw("HEAD /fail HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"),
        // malformed requests: the server's own answers, the handler not
        // called
        raw("GARBAGE\r\n\r\n"),
        raw("\r\nGET /count HTTP/1.1\r\nHost: x\r\n\r\n"),
        raw("GE T /count HTTP/1.1\r\nHost: x\r\n\r\n"),
        raw("G(T /count HTTP/1.1\r\nHost: x\r\n\r\n"),
        raw("GET /count HTTP/1.x\r\nHost: x\r\n\r\n"),
        raw("GET /count HTTP/2.0\r\nHost: x\r\n\r\n"),
        // the HTTP/2 connection preface: an HTTP/1.1 server's answer is
        // 505 (L13 H13)
        raw("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n"),
        raw("GET /count HTTP/0.9\r\nHost: x\r\n\r\n"),
        raw("GET count HTTP/1.1\r\nHost: x\r\n\r\n"),
        raw("GET /count%zz HTTP/1.1\r\nHost: x\r\n\r\n"),
        raw("GET /count\u{1} HTTP/1.1\r\nHost: x\r\n\r\n"),
        raw("GET  HTTP/1.1\r\nHost: x\r\n\r\n"),
        raw("GET /count HTTP/1.1\r\n\r\n"),
        raw("GET /count HTTP/1.1\r\nHost: a b\r\n\r\n"),
        raw("GET /count HTTP/1.1\r\nHost: x\r\nHost: y\r\n\r\n"),
        raw("GET /count HTTP/1.1\r\nHost: x\r\nX Y: 1\r\n\r\n"),
        raw("GET /count HTTP/1.1\r\nHost: x\r\nBad header\r\n\r\n"),
        raw("GET /count HTTP/1.1\r\n Host: x\r\n\r\n"),
        raw("GET /count HTTP/1.1\r\nHost: x\r\nX: a\u{1}b\r\n\r\n"),
        raw("GET /count HTTP/1.1\r\nHost: x\r\nContent-Length: abc\r\n\r\n"),
        raw("GET /count HTTP/1.1\r\nHost: x\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\n"),
        raw("GET /count HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: gzip\r\n\r\n"),
        raw(
            "GET /count HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\nTransfer-Encoding: chunked\r\n\r\n",
        ),
        raw(
            "POST /count HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\nTrailer: Content-Length\r\n\r\n0\r\n\r\n",
        ),
        (raw("GET /count HTTP/1.1\r\nHost: x\r\n").0, true),
        (raw("GET /count HTTP/1.1\r\nHost: x\r\nX-A: 1").0, true),
        (raw("GET /count HTT").0, true),
        (raw("").0, true),
        // bodies that cannot be read: 400, the handler not called
        (post("/count", "Content-Length: 5\r\n", b"abc"), true),
        (
            post(
                "/count",
                "Transfer-Encoding: chunked\r\n",
                b"zz\r\nab\r\n0\r\n\r\n",
            ),
            false,
        ),
        (
            post(
                "/count",
                "Transfer-Encoding: chunked\r\n",
                b"2\r\nabX\r\n0\r\n\r\n",
            ),
            false,
        ),
        (
            post(
                "/count",
                "Transfer-Encoding: chunked\r\n",
                b"2\nab\r\n0\r\n\r\n",
            ),
            false,
        ),
        (
            post("/count", "Transfer-Encoding: chunked\r\n", b"2\r\nab"),
            true,
        ),
        // past the 16 MB limit: 413, the handler not called
        (
            post(
                "/count",
                &format!("Content-Length: {big}\r\n"),
                &vec![b'x'; big],
            ),
            false,
        ),
        (
            post(
                "/count",
                "Transfer-Encoding: chunked\r\n",
                &mib_chunks(17, 0),
            ),
            false,
        ),
        (
            post(
                "/count",
                "Transfer-Encoding: chunked\r\n",
                &mib_chunks(16, 1),
            ),
            false,
        ),
        (
            post(
                "/count",
                "Transfer-Encoding: chunked\r\n",
                &mib_chunks(16, 0),
            ),
            false,
        ),
        (
            post(
                "/count",
                &format!("Content-Length: {}\r\n", big - 1),
                &vec![b'x'; big - 1],
            ),
            false,
        ),
        // header lines past the limits: 431
        (
            raw(&format!(
                "GET /count HTTP/1.1\r\nHost: x\r\nX: {}\r\n\r\n",
                "a".repeat(1100 * 1024)
            ))
            .0,
            false,
        ),
        // 500 values in all pass, 501 do not
        (
            raw(&format!(
                "GET /count HTTP/1.1\r\nHost: x\r\nConnection: close\r\n{}\r\n",
                "X: 1\r\n".repeat(499)
            ))
            .0,
            false,
        ),
        (
            raw(&format!(
                "GET /count HTTP/1.1\r\nHost: x\r\nConnection: close\r\n{}\r\n",
                "X: 1\r\n".repeat(498)
            ))
            .0,
            false,
        ),
    ];
    // the end: exit in the handler answers 503, not reported
    v.push((get("/quit"), false));
    v
}

const SERVER_REQUESTS: usize = 96;

const SERVER_HEADER: &str =
    "The `http` server's answers to raw requests (crates/fung-cli/tests/http.rs,
`server_requests`, the server running `SERVER`), in order; `<date>` is a `Date`
value. The last entry is the server's output after its address and its exit.
After a deliberate change: FUNG_EXPECTED=bless cargo test -p fung-cli --test http";

/// The answers the server makes itself: a status without a standard
/// reason phrase has an empty one, a request it cannot read gets
/// `<code> <reason>` as its body, and a request head may hold 1 MiB (its
/// lines with their CRLFs and the blank line).
#[test]
fn the_servers_own_answers() {
    let src = "import http\nfn handle(req) = match req.path:\n  \"/odd\"    => {status: 599, body: \"x\"}\n  \"/teapot\" => {status: 418, body: \"x\"}\n  _         => \"ok\"\n;;\nprint(http.serve(\"127.0.0.1:0\", handle, ready: a => print(a)))";
    let srv = serve(&fung_bin(), src);
    let odd = String::from_utf8(exchange(&srv.addr, get("/odd"), false)).unwrap();
    assert!(odd.starts_with("HTTP/1.1 599 \r\n"), "{odd}");
    // 418 is "(Unused)" in the IANA registry: no reason phrase
    let teapot = String::from_utf8(exchange(&srv.addr, get("/teapot"), false)).unwrap();
    assert!(teapot.starts_with("HTTP/1.1 418 \r\n"), "{teapot}");
    let bad = String::from_utf8(exchange(&srv.addr, b"GARBAGE\r\n\r\n".to_vec(), false)).unwrap();
    assert!(bad.starts_with("HTTP/1.1 400 Bad Request\r\n"), "{bad}");
    assert!(bad.ends_with("\r\n\r\n400 Bad Request\n"), "{bad}");
    // a head of `total` bytes in all
    let head = |total: usize| {
        let start = "GET /x HTTP/1.1\r\nHost: x\r\nConnection: close\r\nX: ";
        let pad = total - start.len() - "\r\n\r\n".len();
        format!("{start}{}\r\n\r\n", "a".repeat(pad)).into_bytes()
    };
    let fits = String::from_utf8(exchange(&srv.addr, head(1 << 20), true)).unwrap();
    assert!(
        fits.starts_with("HTTP/1.1 200 OK\r\n"),
        "{}",
        &fits[..fits.len().min(200)]
    );
    let over = String::from_utf8(exchange(&srv.addr, head((1 << 20) + 1), true)).unwrap();
    assert!(
        over.starts_with("HTTP/1.1 431 Request Header Fields Too Large\r\n")
            && over.ends_with("\r\n\r\n431 Request Header Fields Too Large\n"),
        "{over}"
    );
    srv.kill();
}

/// A server's answers to `reqs` and how it ended, as entries.
fn server_entries(bin: &Path, reqs: &[(Vec<u8>, bool)]) -> Vec<Entry> {
    let s = serve(bin, SERVER);
    let mut out: Vec<Entry> = reqs
        .iter()
        .enumerate()
        .map(|(i, (r, half))| {
            let answer = mask_date(&exchange(&s.addr, r.clone(), *half));
            Entry::new(format!("request {i:02}"))
                .field("request", r.clone())
                .field("half close", if *half { "yes" } else { "no" })
                .field("answer", answer)
        })
        .collect();
    let end = s.finish();
    out.push(
        Entry::new("the end")
            .field("stdout", end.0)
            .field("stderr", end.1)
            .field("exit", end.2.map_or("none".to_string(), |c| c.to_string())),
    );
    out
}

#[test]
fn http_server_matches_the_expected_output() {
    let reqs = server_requests();
    assert_eq!(reqs.len(), SERVER_REQUESTS, "the number of requests");
    let got = server_entries(&fung_bin(), &reqs);
    let first = got[0].get("answer").unwrap();
    assert!(
        first.starts_with(b"HTTP/1.1 200 OK\r\n"),
        "{}",
        String::from_utf8_lossy(first)
    );
    assert_eq!(got.last().unwrap().get("exit"), Some(&b"3"[..]));
    expected::verify("http/server.txt", SERVER_HEADER, 16 * 1024, &got);
}

const KEEP_ALIVE_HEADER: &str =
    "The `http` server's answers to requests without `Connection: close`
(crates/fung-cli/tests/http.rs, `keep_alive_answers_say_connection_close`); the
server answers one request per connection and says so. `<date>` is a `Date`
value. The last entry is the server's output after its address and its exit.
After a deliberate change: FUNG_EXPECTED=bless cargo test -p fung-cli --test http";

/// Without `Connection: close` the server still answers one request per
/// connection and says `Connection: close` (06 "fung HTTP 약속"); to an
/// HTTP/1.0 request asking to keep the connection it says nothing about
/// it, as to any HTTP/1.0 request. Each answer is read by its
/// `Content-Length`.
#[test]
fn keep_alive_answers_say_connection_close() {
    let read_one = |addr: &str, req: &str| {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        s.write_all(req.as_bytes()).unwrap();
        let mut got = Vec::new();
        let mut b = [0u8; 4096];
        loop {
            let n = s.read(&mut b).unwrap();
            assert!(n > 0, "the connection ended early: {got:?}");
            got.extend_from_slice(&b[..n]);
            let text = String::from_utf8_lossy(&got).into_owned();
            if let Some(end) = text.find("\r\n\r\n") {
                let len: usize = text
                    .lines()
                    .find_map(|l| l.strip_prefix("Content-Length: "))
                    .map_or(0, |v| v.trim().parse().unwrap());
                if got.len() >= end + 4 + len {
                    return mask_date(&got);
                }
            }
        }
    };
    let reqs: Vec<String> = ["/text", "/empty", "/fail"]
        .iter()
        .map(|t| format!("GET {t} HTTP/1.1\r\nHost: x\r\n\r\n"))
        .chain(["GET /text HTTP/1.0\r\nConnection: keep-alive\r\n\r\n".to_string()])
        .collect();
    let entries = |bin: &Path| {
        let s = serve(bin, SERVER);
        let mut out: Vec<Entry> = reqs
            .iter()
            .enumerate()
            .map(|(i, req)| {
                let answer = read_one(&s.addr, req);
                Entry::new(format!("request {i}"))
                    .field("request", req.as_str())
                    .field("answer", answer)
            })
            .collect();
        exchange(&s.addr, get("/quit"), false);
        let end = s.finish();
        out.push(
            Entry::new("the end")
                .field("stdout", end.0)
                .field("stderr", end.1)
                .field("exit", end.2.map_or("none".to_string(), |c| c.to_string())),
        );
        out
    };
    let got = entries(&fung_bin());
    assert_eq!(got.len(), 5, "the number of cases");
    expected::verify("http/keep-alive.txt", KEEP_ALIVE_HEADER, 64 * 1024, &got);
}

/// A client that sends part of its headers and then nothing: after 10 s
/// (the server's fixed header timeout) the server closes the connection
/// without an answer. The limit is not made shorter for tests.
#[test]
fn a_slow_client_is_cut_off_after_ten_seconds() {
    let s = serve(&fung_bin(), SERVER);
    let start = std::time::Instant::now();
    let got = exchange(
        &s.addr,
        b"GET /count HTTP/1.1\r\nHost: x\r\n".to_vec(),
        false,
    );
    let took = start.elapsed();
    exchange(&s.addr, get("/quit"), false);
    let end = s.finish();
    assert_eq!(got, Vec::<u8>::new());
    assert!(
        took >= Duration::from_millis(9500) && took < Duration::from_secs(15),
        "took {took:?}"
    );
    assert_eq!(
        end,
        (String::new(), String::new(), Some(3)),
        "the handler was called"
    );
}

const STATIC_HEADER: &str =
    "`examples/static.fung` serving a small tree (crates/fung-cli/tests/http.rs,
`the_http_examples_run`): its answers, `<date>` a `Date` value, and its log
of those requests. `$DIR` is the tree.
After a deliberate change: FUNG_EXPECTED=bless cargo test -p fung-cli --test http";

/// The examples that serve and fetch. `static.fung` answers requests,
/// logging a line for each (kept in `expected/http/static.txt`);
/// `checkurls.fung` (`conc.pmap`) reads from it. `api.fung` (an atom) is
/// run by its `test` block (`tools_expected.rs`,
/// `test_matches_the_expected_output_on_the_repository`).
#[test]
fn the_http_examples_run() {
    let bin = fung_bin();
    let tmp = std::env::temp_dir().join(format!("fung-static-{}", std::process::id()));
    std::fs::create_dir_all(tmp.join("docs")).unwrap();
    std::fs::write(tmp.join("index.html"), "<h1>hi</h1>").unwrap();
    std::fs::write(tmp.join("docs/a.txt"), "안녕, 한글\n").unwrap();
    std::fs::write(tmp.join("data.json"), r#"{"b":1,"a":2}"#).unwrap();
    let dir = tmp.to_string_lossy().into_owned();
    let static_args = [
        "run",
        "examples/static.fung",
        dir.as_str(),
        "--addr",
        "127.0.0.1:0",
    ];
    let reqs = [
        get("/"),
        get("/docs/a.txt"),
        get("/data.json"),
        get("/nope.html"),
        get("/../etc/passwd"),
        b"POST / HTTP/1.1\r\nHost: x\r\nConnection: close\r\nContent-Length: 1\r\n\r\nx".to_vec(),
        b"HEAD /docs/a.txt HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n".to_vec(),
    ];
    let subs = [(dir.as_str(), "$DIR")];
    let answers = |bin: &Path| {
        let s = serve_args(bin, &static_args);
        let got: Vec<Entry> = reqs
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let answer = mask_date(&exchange(&s.addr, r.clone(), false));
                Entry::new(format!("request {i}"))
                    .field("request", r.clone())
                    .field("answer", expected::replace(answer.as_bytes(), &subs))
            })
            .collect();
        (got, s)
    };
    // the log lines of these requests (later ones are checkurls')
    let log = |log: (String, String)| {
        let first: Vec<&str> = log.0.lines().take(reqs.len()).collect();
        Entry::new("log")
            .field(
                "stdout",
                expected::replace(first.join("\n").as_bytes(), &subs),
            )
            .field("stderr", expected::replace(log.1.as_bytes(), &subs))
    };
    let (mut got, r_server) = answers(&bin);
    let answer = String::from_utf8_lossy(got[1].get("answer").unwrap()).into_owned();
    assert!(answer.contains("안녕, 한글"), "{answer}");
    // checkurls (conc.pmap over http.get) against the server
    let base = format!("http://{}", r_server.addr);
    let urls = [format!("{base}/data.json"), format!("{base}/nope")];
    let mut cmd = std::process::Command::new(&bin);
    cmd.args(["run", "examples/checkurls.fung"])
        .args(&urls)
        .current_dir(common::repo());
    let o = common::output(&mut cmd).unwrap();
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2, "{out}");
    assert!(
        lines[0].starts_with("ok   200 ") && lines[0].ends_with(&format!("{} b,a", urls[0])),
        "{out}"
    );
    assert!(
        lines[1].starts_with("FAIL 404 ") && lines[1].ends_with(&format!("{} ", urls[1])),
        "{out}"
    );
    assert_eq!(o.status.code(), Some(1));
    let r_log = r_server.kill();
    assert_eq!(r_log.0.lines().count(), reqs.len() + 2, "{}", r_log.0);
    assert_eq!(r_log.1, "");
    got.push(log(r_log));
    assert_eq!(got.len(), reqs.len() + 1, "the number of cases");
    let _ = std::fs::remove_dir_all(&tmp);
    expected::verify("http/static.txt", STATIC_HEADER, 64 * 1024, &got);
}

const BIND_HEADER: &str = "`http.serve` failing to bind (crates/fung-cli/tests/http.rs,
`serve_bind_failures_match_the_expected_output`); `$PORT` is a port in use.
After a deliberate change: FUNG_EXPECTED=bless cargo test -p fung-cli --test http";

/// Binding fails: an address in use, a bad port, a name with no port, a
/// port name. `ready` is not called then.
#[test]
fn serve_bind_failures_match_the_expected_output() {
    let bin = fung_bin();
    let held = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = held.local_addr().unwrap().port();
    let addrs = [
        "127.0.0.1:PORT",
        "127.0.0.1:99999",
        "nope",
        "127.0.0.1:x",
        "a:b:c",
    ];
    let mut got = Vec::new();
    for (i, addr) in addrs.iter().enumerate() {
        let prog =
            format!("print(http.serve(\"{addr}\", r => r, ready: a => print(\"ready\", a)))");
        let src = format!("import http\n{}", prog.replace("PORT", &port.to_string()));
        let ports = [(port, "$PORT".to_string())];
        let label = format!("bind {i}");
        got.push(entry(label, &prog, &[], &run(&bin, &src), &[], &ports));
    }
    drop(held);
    assert_eq!(got.len(), 5, "the number of cases");
    expected::verify("http/bind.txt", BIND_HEADER, 64 * 1024, &got);
}

/// A test that panics leaves no server behind: `Served` (and every child
/// these tests start, through `common::Reaped`) kills and waits for its
/// process when dropped during the unwinding.
#[test]
fn a_panicking_test_leaves_no_server_behind() {
    let (tx, rx) = std::sync::mpsc::channel();
    let panicked = std::thread::spawn(move || {
        let s = serve(&fung_bin(), SERVER);
        tx.send(s.child.id()).unwrap();
        panic!("on purpose, with the server running");
    })
    .join();
    assert!(panicked.is_err());
    let pid = rx.recv().unwrap();
    // `kill -0` fails for a process that no longer exists (it was
    // waited for, so not even a zombie is left)
    let alive = common::spawn(
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null()),
    )
    .and_then(|mut c| c.wait())
    .unwrap()
    .success();
    assert!(!alive, "the server {pid} is still running");
}

/// The query goes out escaped as the path does (LB1, RFC 3986 3.4,
/// RFC 9112 3.2): the characters a query may hold and valid `%XX` as
/// written, any other byte (a space, UTF-8) as `%XX`. A stray `%` is
/// refused, as in the path (D75).
#[test]
fn the_query_is_escaped_in_the_request_line() {
    let fake = Fake::start(ok("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n"));
    let src = format!(
        "import http\nu = \"http://127.0.0.1:{}\"\nprint(http.get(u + \"/a b?x=1 HTTP/1.0 2\")!.status)\nprint(http.get(u + \"/p?q=한글&r=%41&s=a/b?c:d@e!\\$'()*+,;=-._~[]\")!.status)\nprint(http.get(u + \"/p?\")!.status)\nprint(http.get(u + \"/p?r=%zz\"))\nprint(http.get(u + \"/p?r=%\"))",
        fake.port
    );
    assert_eq!(
        run(&fung_bin(), &src),
        (
            format!(
                "200\n200\n200\nErr({{kind: 'invalid, message: \"cannot request `http://127.0.0.1:{0}/p?r=%zz`: invalid URL: invalid escape `%zz`\"}})\nErr({{kind: 'invalid, message: \"cannot request `http://127.0.0.1:{0}/p?r=%`: invalid URL: invalid escape `%`\"}})\n",
                fake.port
            ),
            String::new(),
            Some(0)
        )
    );
    let lines: Vec<String> = fake
        .take()
        .iter()
        .map(|r| {
            String::from_utf8_lossy(r)
                .lines()
                .next()
                .unwrap()
                .to_string()
        })
        .collect();
    assert_eq!(
        lines,
        [
            "GET /a%20b?x=1%20HTTP/1.0%202 HTTP/1.1",
            "GET /p?q=%ED%95%9C%EA%B8%80&r=%41&s=a/b?c:d@e!$'()*+,;=-._~%5B%5D HTTP/1.1",
            "GET /p? HTTP/1.1",
        ]
    );
}

/// `timeout` follows the prelude's `timeout` (LB5): `0s` times out at
/// once, a negative one is E0403 (SP15, D11), `nil` sets no limit of the
/// request's own.
#[test]
fn a_timeout_of_zero_times_out_at_once() {
    let fake = Fake::start(ok("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"));
    let src = format!(
        "import http\nu = \"http://127.0.0.1:{}/\"\nprint(http.get(u, timeout: 0s))\nprint(http.get(u, timeout: nil)!.body)\nhttp.get(u, timeout: -1s)",
        fake.port
    );
    let want = format!(
        "Err({{kind: 'timeout, message: \"request to `http://127.0.0.1:{p}/` timed out\"}})\n",
        p = fake.port
    );
    let (out, err, code) = run(&fung_bin(), &src);
    assert_eq!((out, code), (format!("{want}ok\n"), Some(1)));
    assert!(
        err.starts_with("error[E0403]: argument `timeout` must be a non-negative dur, got -1s\n"),
        "{err}"
    );
    // nothing was sent for the one that timed out, or the negative one
    assert_eq!(fake.take().len(), 1);
}

/// A port and a Content-Length may have leading zeros on the wire
/// (RFC 3986 3.2.3, RFC 9110 8.6): `http` reads them as digits, not by
/// `parse_int`'s literal rules, which refuse them (SP14, D12).
#[test]
fn wire_numbers_may_have_leading_zeros() {
    let fake = Fake::start(ok("HTTP/1.1 200 OK\r\nContent-Length: 002\r\n\r\nok"));
    let src = format!(
        "import http\nprint(http.get(\"http://127.0.0.1:0{}/\")!.body)",
        fake.port
    );
    assert_eq!(
        run(&fung_bin(), &src),
        ("ok\n".to_string(), String::new(), Some(0))
    );
    assert_eq!(fake.take().len(), 1);
}

/// A status line is `HTTP/1.x`, a space and three digits from 100 to 599
/// (LB14, RFC 9112 4, RFC 9110 15).
#[test]
fn status_lines_need_three_digits_and_http_1() {
    for (line, why) in [
        ("HTTP/1.1 +20 OK", "invalid status code `+20`"),
        ("HTTP/1.1 999 X", "invalid status code `999`"),
        ("HTTP/1.1 099 X", "invalid status code `099`"),
        ("HTTP/1.1 2x0 X", "invalid status code `2x0`"),
        ("HTTP/2.0 200 OK", "invalid HTTP version `HTTP/2.0`"),
        ("HTTP/0.9 200 OK", "invalid HTTP version `HTTP/0.9`"),
    ] {
        let fake = Fake::start(ok(&format!("{line}\r\nContent-Length: 0\r\n\r\n")));
        let src = format!(
            "import http\nprint(http.get(\"http://127.0.0.1:{}/\"))",
            fake.port
        );
        let want = format!(
            "Err({{kind: 'network, message: \"cannot request `http://127.0.0.1:{}/`: {why}\"}})\n",
            fake.port
        );
        assert_eq!(
            run(&fung_bin(), &src),
            (want, String::new(), Some(0)),
            "{line}"
        );
    }
}

/// The server's checks of 2026-11-08: a handler's header name that is no
/// token or a value with a control character is a bad answer (LB3), as
/// is a 1xx status (LB12); the handler sees `host` (LB4); an HTTP/1.0
/// request with Transfer-Encoding is 400 (LB13); a body too large is 413
/// before any `100 Continue`, and HTTP/1.0's Expect is ignored (LB16); a
/// query of more than 10000 pairs is 400 (LB22). A key of the answer map
/// other than status, body and headers is a bad answer (D67).
#[test]
fn the_server_checks_answers_and_requests() {
    let src = r#"import http
import json
fn handle(req) = match req.path:
  "/badname"  => {headers: {"X Bad": "1", "X-Ok": "2"}}
  "/badvalue" => {headers: {"X-A": "a\r\nSet-Cookie: evil=1"}}
  "/nul"      => {headers: {"X-N": "n\u{0}ul"}}
  "/early"    => {status: 103, headers: {link: "</a>"}, body: "x"}
  "/unknown"  => {statu: 404, boddy: "x"}
  "/host"     => json.stringify(req.headers)
  _           => "body ${byte_len(req.body)}"
;;
print(http.serve("127.0.0.1:0", handle, ready: a => print(a)))"#;
    let srv = serve(&fung_bin(), src);
    let status = |req: &[u8], half: bool| {
        let got = String::from_utf8_lossy(&exchange(&srv.addr, req.to_vec(), half)).into_owned();
        got.lines().next().unwrap_or("").to_string()
    };
    for path in ["/badname", "/badvalue", "/nul", "/early", "/unknown"] {
        assert_eq!(
            status(&get(path), false),
            "HTTP/1.1 500 Internal Server Error",
            "{path}"
        );
    }
    let host = String::from_utf8(exchange(&srv.addr, get("/host"), false)).unwrap();
    assert!(
        host.ends_with(r#"{"connection":"close","host":"x"}"#),
        "{host}"
    );
    assert_eq!(
        status(
            b"POST /te HTTP/1.0\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n",
            false
        ),
        "HTTP/1.1 400 Bad Request"
    );
    let big = String::from_utf8(exchange(
        &srv.addr,
        b"POST /big HTTP/1.1\r\nHost: x\r\nExpect: 100-continue\r\nContent-Length: 20000000\r\n\r\n".to_vec(),
        true,
    ))
    .unwrap();
    assert!(big.starts_with("HTTP/1.1 413 "), "{big}");
    assert_eq!(
        status(
            b"POST /x HTTP/1.0\r\nExpect: something\r\nContent-Length: 2\r\n\r\nhi",
            false
        ),
        "HTTP/1.0 200 OK"
    );
    let many = format!("/q?{}b=2", "a=1&".repeat(10000));
    assert_eq!(status(&get(&many), false), "HTTP/1.1 400 Bad Request");
    let (_, err) = srv.kill();
    for why in [
        "header name `X Bad` is not a token",
        "header `X-A` has a control character in its value",
        "header `X-N` has a control character in its value",
        "`status` must be between 200 and 599, got 103",
        "unknown key `statu`, expected status, body or headers",
    ] {
        assert!(
            err.contains(&format!("http: bad handler response: {why}\n")),
            "{why}: {err}"
        );
    }
}

/// A response's headers are what came (LB31, LB26): `header_lines` keeps
/// each line in order with its name as written, and the `headers` map
/// joins them without adding (`Pragma` makes no `cache-control`) or
/// taking out (`Connection`, `Transfer-Encoding`) any.
#[test]
fn a_response_keeps_its_headers_as_received() {
    let bin = fung_bin();
    let lines = Fake::start(ok(
        "HTTP/1.1 200 OK\r\nSet-Cookie: a=1; Expires=Wed, 21 Oct 2026 07:28:00 GMT\r\nset-cookie: b=2\r\nPragma: no-cache\r\nConnection: close, Upgrade\r\nContent-Length: 0\r\n\r\n",
    ));
    let src = format!(
        "import http\nr = http.get(\"http://127.0.0.1:{}/\")!\nprint(r.header_lines)\nprint(r.headers)",
        lines.port
    );
    let want = concat!(
        "[(\"Set-Cookie\", \"a=1; Expires=Wed, 21 Oct 2026 07:28:00 GMT\"), (\"set-cookie\", \"b=2\"), (\"Pragma\", \"no-cache\"), (\"Connection\", \"close, Upgrade\"), (\"Content-Length\", \"0\")]\n",
        "{connection: \"close, Upgrade\", \"content-length\": \"0\", pragma: \"no-cache\", \"set-cookie\": \"a=1; Expires=Wed, 21 Oct 2026 07:28:00 GMT, b=2\"}\n",
    );
    assert_eq!(run(&bin, &src), (want.into(), String::new(), Some(0)));
    let chunks = Fake::start(ok(
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nTrailer: X-T\r\n\r\n2\r\nok\r\n0\r\nX-T: t\r\n\r\n",
    ));
    let src = format!(
        "import http\nr = http.get(\"http://127.0.0.1:{}/\")!\nprint(r.headers, r.body)",
        chunks.port
    );
    let want = "{trailer: \"X-T\", \"transfer-encoding\": \"chunked\"} ok\n";
    assert_eq!(run(&bin, &src), (want.into(), String::new(), Some(0)));
    // chunked with a Content-Length too: both stay in the map, and the body
    // is framed by the chunks
    let both = Fake::start(ok(
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 99\r\n\r\n2\r\nok\r\n0\r\n\r\n",
    ));
    let src = format!(
        "import http\nr = http.get(\"http://127.0.0.1:{}/\")!\nprint(r.headers, r.body)",
        both.port
    );
    let want = "{\"content-length\": \"99\", \"transfer-encoding\": \"chunked\"} ok\n";
    assert_eq!(run(&bin, &src), (want.into(), String::new(), Some(0)));
}

/// An HTTP/1.0 response with a transfer coding has broken framing (LB33,
/// RFC 9112 6.1), as the server rules for a request.
#[test]
fn a_transfer_coding_in_an_http_1_0_response_is_an_error() {
    let fake = Fake::start(ok(
        "HTTP/1.0 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 3\r\n\r\n2\r\nok\r\n0\r\n\r\n",
    ));
    let url = format!("http://127.0.0.1:{}/", fake.port);
    let src = format!("import http\nprint(http.get(\"{url}\"))");
    let want = format!(
        "Err({{kind: 'network, message: \"cannot request `{url}`: Transfer-Encoding in an HTTP/1.0 response\"}})\n"
    );
    assert_eq!(run(&fung_bin(), &src), (want, String::new(), Some(0)));
}

/// The method goes as written (RFC 9110 9.1: it is case-sensitive); an
/// empty one, a method that is no token, two header names that differ
/// only in case, and a framing header (Content-Length, Transfer-Encoding,
/// Trailer) are E0403 before anything is sent (LB34, D27).
#[test]
fn the_method_and_headers_go_as_written() {
    let bin = fung_bin();
    let fake = Fake::start(ok("HTTP/1.1 204 No Content\r\n\r\n"));
    let url = format!("http://127.0.0.1:{}/", fake.port);
    let src = format!("import http\nprint(http.request(\"propfind\", \"{url}\")!.status)");
    assert_eq!(run(&bin, &src), ("204\n".into(), String::new(), Some(0)));
    let req = String::from_utf8(fake.take().remove(0)).unwrap();
    assert!(req.starts_with("propfind / HTTP/1.1\r\n"), "{req}");
    for (call, why) in [
        (
            format!("http.request(\"\", \"{url}\")"),
            "argument `method` must be a token (RFC 9110 5.6.2), got \"\"",
        ),
        (
            format!("http.request(\"G T\", \"{url}\")"),
            "argument `method` must be a token (RFC 9110 5.6.2), got \"G T\"",
        ),
        (
            format!("http.get(\"{url}\", headers: {{\"x-a\": \"1\", \"X-A\": \"2\"}})"),
            "argument `headers` must be a map without names that differ only in case, got `x-a` and `X-A`",
        ),
        (
            format!("http.get(\"{url}\", headers: {{\"a b\": \"x\"}})"),
            "argument `headers` must be a map whose names are tokens (RFC 9110 5.6.2), got the name \"a b\"",
        ),
        (
            format!("http.get(\"{url}\", headers: {{\"\": \"x\"}})"),
            "argument `headers` must be a map whose names are tokens (RFC 9110 5.6.2), got the name \"\"",
        ),
        // no header line can be smuggled in a value (CRLF injection)
        (
            format!("http.get(\"{url}\", headers: {{\"X\": \"a\\r\\nSet-Cookie: evil=1\"}})"),
            "argument `headers` must be a map whose values have no control characters but tab, got \"a\\r\\nSet-Cookie: evil=1\" for `X`",
        ),
        (
            format!("http.get(\"{url}\", headers: {{\"X\": \"n\\u{{0}}ul\"}})"),
            "argument `headers` must be a map whose values have no control characters but tab, got \"n\\u{0}ul\" for `X`",
        ),
        // the client frames the body itself (LB34, D27): a framing header
        // of the user's is no longer left out without a word
        (
            format!("http.post(\"{url}\", \"abc\", headers: {{\"content-length\": \"1\"}})"),
            "argument `headers` must be a map without Content-Length, Transfer-Encoding or Trailer (the request frames its body itself), got `content-length`",
        ),
        (
            format!(
                "http.post(\"{url}\", \"abc\", headers: {{\"Transfer-Encoding\": \"chunked\"}})"
            ),
            "argument `headers` must be a map without Content-Length, Transfer-Encoding or Trailer (the request frames its body itself), got `Transfer-Encoding`",
        ),
        (
            format!("http.get(\"{url}\", headers: {{\"trailer\": \"X\"}})"),
            "argument `headers` must be a map without Content-Length, Transfer-Encoding or Trailer (the request frames its body itself), got `trailer`",
        ),
        // an argument, whatever the scheme
        (
            "http.get(\"ftp://x/\", headers: {\"a b\": \"x\"})".to_string(),
            "argument `headers` must be a map whose names are tokens (RFC 9110 5.6.2), got the name \"a b\"",
        ),
    ] {
        let (out, err, code) = run(&bin, &format!("import http\nprint({call})"));
        assert_eq!((out.as_str(), code), ("", Some(1)), "{call}: {err}");
        assert!(
            err.starts_with(&format!("error[E0403]: {why}\n")),
            "{call}: {err}"
        );
    }
    assert!(fake.take().is_empty());
}

/// The handler's request holds what came (LB26, LB27, LB31, LB32): the
/// target as written, the query's pairs in order with repeats, the header
/// lines as written, a header map without additions, and the host of an
/// absolute-form target in place of `Host`. A bad escape in the query is
/// 400, as in the path.
#[test]
fn the_handler_gets_the_request_as_received() {
    let src = r#"import http
import json
fn pairs_of(ps) = map(ps, ((k, v)) => [k, v])
fn handle(req) = json.stringify({target: req.target, host: req.host, path: req.path, query: req.query, query_pairs: pairs_of(req.query_pairs), header_lines: pairs_of(req.header_lines), headers: req.headers})
print(http.serve("127.0.0.1:0", handle, ready: a => print(a)))"#;
    let srv = serve(&fung_bin(), src);
    let body = |req: &[u8]| {
        let got = String::from_utf8_lossy(&exchange(&srv.addr, req.to_vec(), false)).into_owned();
        match got.split_once("\r\n\r\n") {
            Some((head, body)) if head.starts_with("HTTP/1.1 200 ") => body.to_string(),
            _ => got,
        }
    };
    assert_eq!(
        body(b"GET /a%2Fb?x=1&x=2&y=%41&z=1;2 HTTP/1.1\r\nHost: h\r\nCookie: a=1\r\ncookie: b=2\r\nPragma: no-cache\r\nConnection: close\r\n\r\n"),
        concat!(
            r#"{"target":"/a%2Fb?x=1&x=2&y=%41&z=1;2","host":"h","path":"/a/b","query":{"x":"2","y":"A","z":"1;2"},"#,
            r#""query_pairs":[["x","1"],["x","2"],["y","A"],["z","1;2"]],"#,
            r#""header_lines":[["Host","h"],["Cookie","a=1"],["cookie","b=2"],["Pragma","no-cache"],["Connection","close"]],"#,
            r#""headers":{"connection":"close","cookie":"a=1, b=2","host":"h","pragma":"no-cache"}}"#
        )
    );
    assert_eq!(
        body(b"GET http://other:8080/x?q=1 HTTP/1.1\r\nHost: h\r\nConnection: close\r\n\r\n"),
        concat!(
            r#"{"target":"http://other:8080/x?q=1","host":"other:8080","path":"/x","query":{"q":"1"},"query_pairs":[["q","1"]],"#,
            r#""header_lines":[["Host","h"],["Connection","close"]],"headers":{"connection":"close","host":"h"}}"#
        )
    );
    // an authority form (CONNECT's) has no path
    for (method, target, host, path) in [
        ("GET", "http://other", "other", "/"),
        ("GET", "http://other?q=1", "other", "/"),
        ("CONNECT", "other:443", "other:443", ""),
    ] {
        let got = body(
            format!("{method} {target} HTTP/1.1\r\nHost: h\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        );
        assert!(
            got.contains(&format!(r#""host":"{host}","path":"{path}""#)),
            "{target}: {got}"
        );
    }
    assert!(
        body(b"GET /x HTTP/1.0\r\n\r\n").contains(r#""host":null,"#),
        "no Host"
    );
    // a version other than 1.x is 505 before its framing is read
    let v2 = String::from_utf8_lossy(&exchange(
        &srv.addr,
        b"GET / HTTP/0.9\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec(),
        false,
    ))
    .into_owned();
    assert!(v2.starts_with("HTTP/1.1 505 "), "{v2}");
    let te = body(b"POST /x HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n2\r\nok\r\n0\r\n\r\n");
    assert!(te.contains(r#""transfer-encoding":"chunked""#), "{te}");
    // a bad escape in the query, and an absolute form with an empty host
    // or with userinfo (RFC 9110 4.2.1, 4.2.4), are 400
    for target in [
        "/a?k=%zz&k=2",
        "/a?%zz=1",
        "/a?k=%2",
        "http:///x",
        "http://:80/x",
        "http://u@other/x",
        "http://u:p@other/x",
    ] {
        let got = String::from_utf8_lossy(&exchange(&srv.addr, get(target), false)).into_owned();
        assert!(
            got.starts_with("HTTP/1.1 400 Bad Request\r\n"),
            "{target}: {got}"
        );
    }
}
