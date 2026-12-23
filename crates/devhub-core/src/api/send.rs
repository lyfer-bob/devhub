//! HTTP/1.1 on a fresh connection per request, so every phase can be timed:
//! DNS → connect → TLS → waiting (TTFB) → download. Redirects are followed by hand.

use std::io::Read;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use url::Url;

use super::mask::sensitive_key;
use super::model::{Cookie, Timing, MAX_REDIRECTS, MAX_RESPONSE_BYTES, TIMEOUT_MS};
use super::resolve::Prepared;
use crate::dates;

pub struct RawResponse {
    pub status: u16,
    pub status_text: String,
    pub url: String,
    pub redirects: usize,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub truncated: bool,
    pub timing: Timing,
}

#[derive(Debug)]
pub struct SendFailure {
    pub message: String,
    pub code: Option<String>,
    pub timing: Option<Timing>,
}

fn fail(message: impl Into<String>, code: Option<&str>) -> SendFailure {
    SendFailure { message: message.into(), code: code.map(str::to_string), timing: None }
}

fn ms(d: Duration) -> f64 {
    ((d.as_secs_f64() * 1000.0) * 10.0).round() / 10.0
}

// ring (not aws-lc-rs): same provider reqwest already links, no C toolchain needed on Windows.
#[allow(deprecated)]
static TLS: LazyLock<Arc<rustls::ClientConfig>> = LazyLock::new(|| {
    let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    let cfg = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("tls versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    Arc::new(cfg)
});

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

struct Clock {
    t0: Instant,
    lookup: Option<Instant>,
    connect: Option<Instant>,
    tls: Option<Instant>,
    first: Option<Instant>,
    https: bool,
}

impl Clock {
    fn timing(&self) -> Timing {
        let end = Instant::now();
        let lookup = self.lookup.unwrap_or(self.t0);
        let connect = self.connect.unwrap_or(lookup);
        let tls = self.tls.unwrap_or(connect);
        let ttfb_start = if self.https { tls } else { connect };
        Timing {
            dns: ms(lookup - self.t0),
            connect: if self.connect.is_some() { ms(connect - lookup) } else { 0.0 },
            tls: if self.https && self.tls.is_some() { ms(tls - connect) } else { 0.0 },
            ttfb: self.first.map(|f| ms(f - ttfb_start)).unwrap_or(0.0),
            download: self.first.map(|f| ms(end - f)).unwrap_or(0.0),
            total: ms(end - self.t0),
        }
    }
}

fn io_code(e: &std::io::Error) -> Option<&'static str> {
    use std::io::ErrorKind as K;
    Some(match e.kind() {
        K::ConnectionRefused => "ECONNREFUSED",
        K::ConnectionReset => "ECONNRESET",
        K::ConnectionAborted => "ECONNABORTED",
        K::TimedOut => "ETIMEDOUT",
        K::AddrNotAvailable => "EADDRNOTAVAIL",
        K::NetworkUnreachable => "ENETUNREACH",
        K::HostUnreachable => "EHOSTUNREACH",
        K::UnexpectedEof | K::BrokenPipe => "ECONNRESET",
        _ => return None,
    })
}

fn tls_code(e: &std::io::Error) -> Option<&'static str> {
    let d = format!("{e:?}");
    Some(if d.contains("Expired") {
        "CERT_HAS_EXPIRED"
    } else if d.contains("NotValidForName") {
        "ERR_TLS_CERT_ALTNAME_INVALID"
    } else if d.contains("UnknownIssuer") {
        "UNABLE_TO_VERIFY_LEAF_SIGNATURE"
    } else {
        return io_code(e);
    })
}

fn is_token(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

/// Request head; refuses header names/values that could inject extra lines.
fn head(p: &Prepared) -> Result<Vec<u8>, SendFailure> {
    let mut target = p.url.path().to_string();
    if let Some(q) = p.url.query() {
        target.push('?');
        target.push_str(q);
    }
    let mut out = format!("{} {target} HTTP/1.1\r\n", p.method);
    let has = |n: &str| p.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(n));
    if !has("host") {
        let host = p.url.host_str().unwrap_or("");
        match p.url.port() {
            Some(port) => out += &format!("Host: {host}:{port}\r\n"),
            None => out += &format!("Host: {host}\r\n"),
        }
    }
    for (k, v) in &p.headers {
        if !is_token(k) {
            return Err(fail(format!("Header name must be a valid HTTP token [\"{k}\"]"), Some("ERR_INVALID_HTTP_TOKEN")));
        }
        if v.chars().any(|c| c == '\r' || c == '\n' || c == '\0' || (c as u32) > 0xff) {
            return Err(fail(format!("Invalid character in header content [\"{k}\"]"), Some("ERR_INVALID_CHAR")));
        }
        out += &format!("{k}: {v}\r\n");
    }
    if let Some(b) = &p.body {
        if !has("content-length") && !has("transfer-encoding") {
            out += &format!("Content-Length: {}\r\n", b.len());
        }
    }
    out += "Connection: close\r\n\r\n";
    // Header values above are checked to be latin1, as Node sends them.
    Ok(out.chars().map(|c| c as u32 as u8).collect())
}

async fn connect(p: &Prepared, clock: &mut Clock) -> Result<Box<dyn Io>, SendFailure> {
    let host = p.url.host().ok_or_else(|| fail(crate::i18n::t("URL has no host", "URL ไม่มี host"), Some("ERR_INVALID_URL")))?;
    let port = p.url.port_or_known_default().unwrap_or(80);
    let (addrs, name): (Vec<std::net::SocketAddr>, String) = match host {
        url::Host::Ipv4(ip) => (vec![(ip, port).into()], ip.to_string()),
        url::Host::Ipv6(ip) => (vec![(ip, port).into()], ip.to_string()),
        url::Host::Domain(d) => {
            let found = tokio::net::lookup_host((d, port))
                .await
                .map_err(|_| fail(format!("getaddrinfo ENOTFOUND {d}"), Some("ENOTFOUND")))?
                .collect::<Vec<_>>();
            clock.lookup = Some(Instant::now());
            if found.is_empty() {
                return Err(fail(format!("getaddrinfo ENOTFOUND {d}"), Some("ENOTFOUND")));
            }
            (found, d.to_string())
        }
    };
    let mut last: Option<std::io::Error> = None;
    let mut stream = None;
    for a in &addrs {
        match TcpStream::connect(a).await {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e) => last = Some(e),
        }
    }
    let Some(tcp) = stream else {
        let e = last.unwrap();
        let code = io_code(&e);
        let a = addrs[0];
        return Err(match code {
            Some(c) => fail(format!("connect {c} {}:{}", a.ip(), a.port()), Some(c)),
            None => fail(e.to_string(), None),
        });
    };
    let _ = tcp.set_nodelay(true);
    clock.connect = Some(Instant::now());
    if p.url.scheme() != "https" {
        return Ok(Box::new(tcp));
    }
    let server = rustls::pki_types::ServerName::try_from(name.clone()).map_err(|_| fail(crate::tr!("Invalid host name: {name}", "ชื่อโฮสต์ไม่ถูกต้อง: {name}"), None))?;
    let tls = tokio_rustls::TlsConnector::from(TLS.clone())
        .connect(server, tcp)
        .await
        .map_err(|e| fail(e.to_string(), tls_code(&e)))?;
    clock.tls = Some(Instant::now());
    Ok(Box::new(tls))
}

struct Head {
    status: u16,
    reason: String,
    headers: Vec<(String, String)>,
}

/// Reads until a full non-1xx response head is parsed; returns it plus any body bytes already read.
async fn read_head(io: &mut Box<dyn Io>, clock: &mut Clock) -> Result<(Head, Vec<u8>), SendFailure> {
    let mut buf: Vec<u8> = Vec::with_capacity(8192);
    let mut chunk = [0u8; 16384];
    loop {
        let mut hs = [httparse::EMPTY_HEADER; 128];
        let mut res = httparse::Response::new(&mut hs);
        match res.parse(&buf) {
            Ok(httparse::Status::Complete(n)) => {
                let status = res.code.unwrap_or(0);
                if (100..200).contains(&status) && status != 101 {
                    buf.drain(..n);
                    continue;
                }
                clock.first.get_or_insert_with(Instant::now);
                let head = Head {
                    status,
                    reason: res.reason.unwrap_or("").to_string(),
                    headers: res.headers.iter().map(|h| (h.name.to_string(), latin1(h.value))).collect(),
                };
                return Ok((head, buf[n..].to_vec()));
            }
            Ok(httparse::Status::Partial) => {}
            Err(e) => return Err(fail(format!("Parse Error: {e}"), Some("HPE_INVALID"))),
        }
        if buf.len() > 256 * 1024 {
            return Err(fail("Parse Error: Header overflow", Some("HPE_HEADER_OVERFLOW")));
        }
        let n = io.read(&mut chunk).await.map_err(|e| fail(e.to_string(), io_code(&e)))?;
        if n == 0 {
            return Err(fail("socket hang up", Some("ECONNRESET")));
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

/// Raw body (still encoded), capped. Returns (bytes, truncated).
async fn read_body(io: &mut Box<dyn Io>, mut buf: Vec<u8>, head: &Head, method: &str) -> Result<(Vec<u8>, bool), SendFailure> {
    let h = |n: &str| head.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)).map(|(_, v)| v.trim().to_lowercase());
    if method == "HEAD" || head.status == 204 || head.status == 304 {
        return Ok((vec![], false));
    }
    let cap = MAX_RESPONSE_BYTES;
    let mut chunk = vec![0u8; 65536];
    if h("transfer-encoding").is_some_and(|t| t.contains("chunked")) {
        let mut out = Vec::new();
        loop {
            // Need a full size line.
            let line_end = loop {
                if let Some(p) = buf.windows(2).position(|w| w == b"\r\n") {
                    break p;
                }
                let n = io.read(&mut chunk).await.map_err(|e| fail(e.to_string(), io_code(&e)))?;
                if n == 0 {
                    return Ok((out, false));
                }
                buf.extend_from_slice(&chunk[..n]);
            };
            let line = String::from_utf8_lossy(&buf[..line_end]).to_string();
            let size = usize::from_str_radix(line.split(';').next().unwrap_or("").trim(), 16)
                .map_err(|_| fail("Parse Error: Invalid character in chunk size", Some("HPE_INVALID_CHUNK_SIZE")))?;
            buf.drain(..line_end + 2);
            if size == 0 {
                return Ok((out, false));
            }
            while buf.len() < size + 2 {
                let n = io.read(&mut chunk).await.map_err(|e| fail(e.to_string(), io_code(&e)))?;
                if n == 0 {
                    let take = buf.len().min(size);
                    out.extend_from_slice(&buf[..take]);
                    return Ok((out, false));
                }
                buf.extend_from_slice(&chunk[..n]);
                if out.len() + buf.len() > cap + size + 2 {
                    break;
                }
            }
            let take = size.min(buf.len());
            out.extend_from_slice(&buf[..take]);
            buf.drain(..(take + 2).min(buf.len()));
            if out.len() > cap {
                out.truncate(cap);
                return Ok((out, true));
            }
        }
    }
    let want = h("content-length").and_then(|v| v.parse::<usize>().ok());
    loop {
        if want.is_some_and(|w| buf.len() >= w) {
            buf.truncate(want.unwrap());
            break;
        }
        if buf.len() > cap {
            buf.truncate(cap);
            return Ok((buf, true));
        }
        let n = io.read(&mut chunk).await.map_err(|e| fail(e.to_string(), io_code(&e)));
        match n {
            Ok(0) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            // Servers often reset after sending everything with Connection: close.
            Err(e) if want.is_none() && !buf.is_empty() => {
                let _ = e;
                break;
            }
            Err(e) => return Err(e),
        }
    }
    Ok((buf, false))
}

fn decode(raw: Vec<u8>, enc: &str, truncated: bool) -> Result<(Vec<u8>, bool), SendFailure> {
    let cap = MAX_RESPONSE_BYTES as u64;
    let mut out = Vec::new();
    let r: std::io::Result<usize> = match enc {
        "gzip" | "x-gzip" => flate2::read::MultiGzDecoder::new(&raw[..]).take(cap + 1).read_to_end(&mut out),
        "deflate" => {
            // Node's createInflate expects zlib-wrapped data.
            flate2::read::ZlibDecoder::new(&raw[..]).take(cap + 1).read_to_end(&mut out)
        }
        "br" => brotli_decompressor::Decompressor::new(&raw[..], 8192).take(cap + 1).read_to_end(&mut out),
        _ => return Ok((raw, truncated)),
    };
    match r {
        Ok(_) if out.len() as u64 > cap => {
            out.truncate(cap as usize);
            Ok((out, true))
        }
        Ok(_) => Ok((out, truncated)),
        Err(_) if truncated => Ok((out, true)),
        Err(e) => Err(fail(crate::tr!("Could not read the response: {e}", "อ่าน response ไม่ได้: {e}"), None)),
    }
}

async fn once_inner(p: &Prepared, clock: &mut Clock) -> Result<RawResponse, SendFailure> {
    let req_head = head(p)?;
    let mut io = connect(p, clock).await?;
    let mut msg = req_head;
    if let Some(b) = &p.body {
        msg.extend_from_slice(b);
    }
    io.write_all(&msg).await.map_err(|e| fail(e.to_string(), io_code(&e)))?;
    io.flush().await.map_err(|e| fail(e.to_string(), io_code(&e)))?;
    let (head, rest) = read_head(&mut io, clock).await?;
    let (raw, truncated) = read_body(&mut io, rest, &head, &p.method).await?;
    let enc = head.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-encoding")).map(|(_, v)| v.trim().to_lowercase()).unwrap_or_default();
    let (body, truncated) = decode(raw, &enc, truncated)?;
    Ok(RawResponse {
        status: head.status,
        status_text: head.reason,
        url: p.url.to_string(),
        redirects: 0,
        headers: head.headers,
        body,
        truncated,
        timing: clock.timing(),
    })
}

async fn once(p: &Prepared) -> Result<RawResponse, SendFailure> {
    let mut clock = Clock { t0: Instant::now(), lookup: None, connect: None, tls: None, first: None, https: p.url.scheme() == "https" };
    let r = tokio::time::timeout(Duration::from_millis(TIMEOUT_MS), once_inner(p, &mut clock)).await;
    match r {
        Ok(Ok(res)) => Ok(res),
        Ok(Err(mut e)) => {
            e.timing = Some(clock.timing());
            Err(e)
        }
        Err(_) => Err(SendFailure { message: crate::i18n::t("Timed out (60 s)", "หมดเวลา (60 วินาที)").into(), code: Some("ETIMEDOUT".into()), timing: Some(clock.timing()) }),
    }
}

fn origin(u: &Url) -> String {
    u.origin().ascii_serialization()
}

/// Send, following redirects like Postman (303, and 301/302 after POST, become GET).
/// Credentials are never forwarded to another origin; only http(s) targets are followed.
pub async fn send(p: Prepared) -> Result<RawResponse, SendFailure> {
    let mut cur = p;
    let mut total = 0.0;
    let mut hop = 0;
    loop {
        let mut res = once(&cur).await?;
        total += res.timing.total;
        let loc = res.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("location")).map(|(_, v)| v.clone());
        let next = loc.as_deref().and_then(|l| cur.url.join(l).ok()).filter(|u| u.scheme() == "http" || u.scheme() == "https");
        let follow = [301, 302, 303, 307, 308].contains(&res.status) && hop < MAX_REDIRECTS;
        let (true, Some(next)) = (follow, next) else {
            res.redirects = hop;
            res.timing.total = (total * 10.0f64).round() / 10.0;
            return Ok(res);
        };
        let to_get = res.status == 303 || ((res.status == 301 || res.status == 302) && cur.method == "POST");
        let same = origin(&next) == origin(&cur.url);
        let headers = cur
            .headers
            .into_iter()
            .filter(|(k, v)| {
                let l = k.to_lowercase();
                if to_get && (l == "content-type" || l == "content-length") {
                    return false;
                }
                same || !(sensitive_key(&l) || cur.secrets.iter().any(|s| v.contains(s.as_str())))
            })
            .collect();
        cur = Prepared { method: if to_get { "GET".into() } else { cur.method }, url: next, headers, body: if to_get { None } else { cur.body }, secrets: cur.secrets };
        hop += 1;
    }
}

pub fn parse_set_cookie(headers: &[(String, String)]) -> Vec<Cookie> {
    headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
        .map(|(_, v)| {
            let mut parts = v.split(';').map(str::trim);
            let pair = parts.next().unwrap_or("");
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            let mut c = Cookie { name: name.into(), value: value.into(), ..Default::default() };
            for a in parts {
                let (k, val) = a.split_once('=').unwrap_or((a, ""));
                match k.to_lowercase().as_str() {
                    "domain" => c.domain = Some(val.into()),
                    "path" => c.path = Some(val.into()),
                    "expires" => c.expires = Some(val.into()),
                    "max-age" => {
                        if c.expires.is_none() {
                            let secs = val.trim().parse::<f64>().unwrap_or(f64::NAN);
                            c.expires = Some(if secs.is_finite() {
                                let ms = (secs * 1000.0) as i64; // a huge number becomes i64::MAX
                                dates::http_date(dates::plus_ms(jiff::Timestamp::now(), ms))
                            } else {
                                "Invalid Date".into()
                            });
                        }
                    }
                    "httponly" => c.http_only = true,
                    "secure" => c.secure = true,
                    "samesite" => c.same_site = Some(val.into()),
                    _ => {}
                }
            }
            c
        })
        .collect()
}

static TEXTY: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^(text/|application/(json|xml|javascript|x-www-form-urlencoded|[\w.+-]+\+(json|xml)))|charset=").unwrap());

/// Text if the content type says so or the bytes decode as UTF-8 without NULs.
pub fn as_text(body: &[u8], content_type: &str) -> Option<String> {
    let ct = content_type.to_lowercase();
    if TEXTY.is_match(&ct) {
        return Some(String::from_utf8_lossy(body).into_owned());
    }
    if ct.starts_with("image/") || ct.starts_with("audio/") || ct.starts_with("video/") || ct == "application/pdf" || ct == "application/octet-stream" {
        return None;
    }
    if body[..body.len().min(8000)].contains(&0) {
        return None;
    }
    let s = String::from_utf8_lossy(body);
    if s.contains('\u{FFFD}') {
        None
    } else {
        Some(s.into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookies_and_text_detection() {
        let c = parse_set_cookie(&[
            ("Set-Cookie".into(), "sid=abc123; Path=/; HttpOnly; Secure; SameSite=Lax".into()),
            ("set-cookie".into(), "theme=dark; Max-Age=60".into()),
        ]);
        assert_eq!((c[0].name.as_str(), c[0].value.as_str(), c[0].path.as_deref(), c[0].http_only, c[0].secure), ("sid", "abc123", Some("/"), true, true));
        assert_eq!(c[0].same_site.as_deref(), Some("Lax"));
        assert!(c[1].expires.as_deref().unwrap().ends_with("GMT"));
        assert_eq!(as_text(b"{}", "application/json; charset=utf-8").as_deref(), Some("{}"));
        assert_eq!(as_text(&[0x89, 0x50, 0, 1], ""), None);
        assert_eq!(as_text(b"hi", "image/png"), None);
        assert_eq!(as_text(b"plain", "").as_deref(), Some("plain"));
    }

    /// The server chooses this number: a huge one must not crash the request.
    #[test]
    fn cookie_max_age_of_any_size() {
        let expires = |age: &str| parse_set_cookie(&[("Set-Cookie".into(), format!("a=1; Max-Age={age}"))])[0].expires.clone().unwrap();
        assert!(expires("60").ends_with(" GMT"));
        assert!(expires("1e300").ends_with(" 9999 22:00:00 GMT"), "{}", expires("1e300"));
        assert!(expires("-1e300").ends_with(" GMT"));
        assert_eq!(expires("soon"), "Invalid Date");
    }

    #[test]
    fn refuses_header_injection() {
        let p = Prepared { method: "GET".into(), url: Url::parse("http://x.test/a?b=1").unwrap(), headers: vec![("X".into(), "a\r\nHost: evil".into())], body: None, secrets: Default::default() };
        assert_eq!(head(&p).unwrap_err().code.as_deref(), Some("ERR_INVALID_CHAR"));
        let p = Prepared { headers: vec![("Bad Name".into(), "x".into())], ..p };
        assert_eq!(head(&p).unwrap_err().code.as_deref(), Some("ERR_INVALID_HTTP_TOKEN"));
        let p = Prepared { headers: vec![], body: Some(b"hi".to_vec()), ..p };
        assert_eq!(String::from_utf8(head(&p).unwrap()).unwrap(), "GET /a?b=1 HTTP/1.1\r\nHost: x.test\r\nContent-Length: 2\r\nConnection: close\r\n\r\n");
    }
}
