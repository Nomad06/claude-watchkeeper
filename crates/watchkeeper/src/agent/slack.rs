//! Slack Web API (`chat.postMessage`, `chat.update`, `apps.connections.open`)
//! and Socket Mode client (`tungstenite` over `rustls` + `ring` + `webpki-roots`).
//!
//! `WATCHKEEPER_SLACK_API_BASE` points the client at a fake Slack in tests. It
//! must name a loopback host (`127.0.0.1`, `[::1]`, `localhost`); any other
//! value is refused, never ignored. Plaintext `http://` and `ws://` are allowed
//! only to loopback hosts.

use super::Msg;
use serde_json::{json, Value};
use std::io::{self, ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, Once, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use tungstenite::handshake::HandshakeError;
use tungstenite::WebSocket;
use wk_core::fmt::clean;
use wk_core::notify::SlackAppCreds;

const DEFAULT_API_BASE: &str = "https://slack.com/api";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const IO_TIMEOUT: Duration = Duration::from_secs(15);
/// Each read of the Socket Mode handshake (TLS and the HTTP upgrade) waits at
/// most this long, then the handshake resumes; as a whole it gets `IO_TIMEOUT`.
const HANDSHAKE_READ: Duration = Duration::from_millis(500);
/// Once connected, a read waits at most this long, so the thread sees its stop
/// and recheck flags about once a second.
const WS_POLL_TIMEOUT: Duration = Duration::from_secs(1);
/// Without valid tokens, the socket thread looks again this often (or at once
/// after a config change).
const NO_CREDS_RETRY: Duration = Duration::from_secs(300);
const MAX_HTTP_BYTES: usize = 1 << 20;
const SLACK_STACK: usize = 1024 * 1024;
/// Bytes of randomness in a Mute button's token.
const TOKEN_BYTES: usize = 16;

static CRYPTO_INIT: Once = Once::new();
static TLS_CONFIG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();

pub(crate) fn tls_config() -> Arc<rustls::ClientConfig> {
    CRYPTO_INIT.call_once(|| {
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let _ = provider.install_default();
    });
    Arc::clone(TLS_CONFIG.get_or_init(|| {
        let roots =
            rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let cfg = rustls::ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth();
        Arc::new(cfg)
    }))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Endpoint {
    tls: bool,
    connect_host: String,
    server_host: String,
    host_header: String,
    port: u16,
    path: String,
}

/// Where the Web API is: Slack's, or a fake Slack on a loopback address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Api {
    base: String,
    /// A test's loopback override: plaintext allowed, quick reconnects.
    loopback: bool,
}

impl Api {
    /// From `WATCHKEEPER_SLACK_API_BASE`, else `https://slack.com/api`. In this
    /// crate's unit tests: the thread's `test_base`, else a dead loopback port.
    pub fn from_env() -> Result<Api, String> {
        Self::from_override(env_base().as_deref())
    }

    /// An override that doesn't name a loopback host is an error: falling back
    /// to slack.com would send a test's tokens out (rule 8).
    fn from_override(v: Option<&str>) -> Result<Api, String> {
        let Some(v) = v.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(Api {
                base: DEFAULT_API_BASE.into(),
                loopback: false,
            });
        };
        let base = v.trim_end_matches('/').to_string();
        let ep = parse_endpoint(&base, true)?;
        if !is_loopback_host(&ep.connect_host) {
            return Err("WATCHKEEPER_SLACK_API_BASE is not a loopback address".into());
        }
        Ok(Api {
            base,
            loopback: true,
        })
    }
}

#[cfg(not(test))]
fn env_base() -> Option<String> {
    std::env::var("WATCHKEEPER_SLACK_API_BASE").ok()
}

/// Unit tests never read the environment: a test that sends reaches its own
/// fake (`test_base::set`) or nothing (rule 8).
#[cfg(test)]
fn env_base() -> Option<String> {
    Some(test_base::get().unwrap_or_else(|| "http://127.0.0.1:9/api".into()))
}

#[cfg(test)]
pub(crate) mod test_base {
    use std::cell::RefCell;

    thread_local! {
        static BASE: RefCell<Option<String>> = const { RefCell::new(None) };
    }

    /// Points this thread's Slack calls at a fake on loopback (`None`: the
    /// dead default).
    pub(crate) fn set(base: Option<String>) {
        BASE.with(|b| *b.borrow_mut() = base);
    }

    pub(crate) fn get() -> Option<String> {
        BASE.with(|b| b.borrow().clone())
    }
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

fn parse_endpoint(url: &str, allow_loopback_plaintext: bool) -> Result<Endpoint, String> {
    let (tls, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("wss://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else if let Some(r) = url.strip_prefix("ws://") {
        (false, r)
    } else {
        return Err("unsupported URL scheme".into());
    };

    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if authority.is_empty() || authority.contains('@') {
        return Err("invalid URL authority".into());
    }

    let default_port: u16 = if tls { 443 } else { 80 };
    let (connect_host, server_host, host_header, port) =
        if let Some(inner) = authority.strip_prefix('[') {
            let Some((h, tail)) = inner.split_once(']') else {
                return Err("invalid IPv6 host".into());
            };
            let port = if let Some(p) = tail.strip_prefix(':') {
                p.parse::<u16>().map_err(|_| "invalid port".to_string())?
            } else if tail.is_empty() {
                default_port
            } else {
                return Err("invalid IPv6 authority".into());
            };
            let hh = if port == default_port {
                format!("[{h}]")
            } else {
                format!("[{h}]:{port}")
            };
            (h.to_string(), h.to_string(), hh, port)
        } else if let Some((h, p)) = authority.rsplit_once(':') {
            let port = p.parse::<u16>().map_err(|_| "invalid port".to_string())?;
            let hh = if port == default_port {
                h.to_string()
            } else {
                format!("{h}:{port}")
            };
            (h.to_string(), h.to_string(), hh, port)
        } else {
            (
                authority.to_string(),
                authority.to_string(),
                authority.to_string(),
                default_port,
            )
        };

    if connect_host.is_empty() {
        return Err("empty host".into());
    }
    if !tls && !(allow_loopback_plaintext && is_loopback_host(&connect_host)) {
        return Err("insecure URL refused".into());
    }

    Ok(Endpoint {
        tls,
        connect_host,
        server_host,
        host_header,
        port,
        path: path.to_string(),
    })
}

enum MaybeTls {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}

impl MaybeTls {
    fn connect(ep: &Endpoint, read_timeout: Duration) -> Result<Self, String> {
        let mut last_err = None;
        let addrs = (ep.connect_host.as_str(), ep.port)
            .to_socket_addrs()
            .map_err(|e| format!("resolve failed: {e}"))?;
        let mut stream = None;
        for addr in addrs {
            match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
                Ok(s) => {
                    stream = Some(s);
                    break;
                }
                Err(e) => last_err = Some(e),
            }
        }
        let tcp = stream.ok_or_else(|| {
            format!(
                "connect failed: {}",
                last_err.map_or_else(|| "no addresses".to_string(), |e| e.to_string())
            )
        })?;
        let _ = tcp.set_read_timeout(Some(read_timeout));
        let _ = tcp.set_write_timeout(Some(IO_TIMEOUT));
        if !ep.tls {
            return Ok(Self::Plain(tcp));
        }
        let name = rustls::pki_types::ServerName::try_from(ep.server_host.clone())
            .map_err(|_| "invalid TLS server name".to_string())?;
        let conn = rustls::ClientConnection::new(tls_config(), name)
            .map_err(|e| format!("TLS init failed: {e}"))?;
        Ok(Self::Tls(Box::new(rustls::StreamOwned::new(conn, tcp))))
    }

    fn set_read_timeout(&self, d: Duration) -> io::Result<()> {
        match self {
            Self::Plain(s) => s.set_read_timeout(Some(d)),
            Self::Tls(s) => s.sock.set_read_timeout(Some(d)),
        }
    }
}

impl Read for MaybeTls {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(buf),
            Self::Tls(s) => s.read(buf),
        }
    }
}

impl Write for MaybeTls {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(buf),
            Self::Tls(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(s) => s.flush(),
            Self::Tls(s) => s.flush(),
        }
    }
}

fn find_header_end(buf: &[u8]) -> Option<(usize, usize)> {
    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
        Some((pos, 4))
    } else {
        buf.windows(2).position(|w| w == b"\n\n").map(|p| (p, 2))
    }
}

fn decode_chunked(mut src: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let Some(pos) = src.windows(2).position(|w| w == b"\r\n") else {
            return Err("truncated chunk header".into());
        };
        let line = std::str::from_utf8(&src[..pos]).map_err(|_| "bad chunk size".to_string())?;
        let hex = line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(hex, 16).map_err(|_| "bad chunk hex".to_string())?;
        src = &src[pos + 2..];
        if size == 0 {
            return Ok(out);
        }
        if src.len() < size + 2 {
            return Err("truncated chunk data".into());
        }
        out.extend_from_slice(&src[..size]);
        src = &src[size + 2..];
    }
}

/// Sends a Slack Web API POST JSON request. Tokens are never included in error messages.
fn post_json(api: &Api, method: &str, token: &str, payload: &Value) -> Result<Value, String> {
    let url = format!("{}/{method}", api.base);
    let ep = parse_endpoint(&url, api.loopback)?;

    let body = serde_json::to_vec(payload).map_err(|e| format!("encode error: {e}"))?;
    let req = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        ep.path,
        ep.host_header,
        token,
        body.len()
    );

    let mut conn = MaybeTls::connect(&ep, IO_TIMEOUT)?;
    conn.write_all(req.as_bytes())
        .and_then(|()| conn.write_all(&body))
        .and_then(|()| conn.flush())
        .map_err(|e| format!("write error: {e}"))?;

    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        if raw.len() >= MAX_HTTP_BYTES {
            return Err("response too large".into());
        }
        match conn.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let take = n.min(MAX_HTTP_BYTES - raw.len());
                raw.extend_from_slice(&buf[..take]);
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            // Some TLS peers close TCP without close_notify after sending the full body.
            Err(e) if e.kind() == ErrorKind::UnexpectedEof && !raw.is_empty() => break,
            Err(e) => return Err(format!("read error: {e}")),
        }
    }

    let (hdr_end, sep_len) =
        find_header_end(&raw).ok_or_else(|| "malformed HTTP response".to_string())?;
    let hdr_str = std::str::from_utf8(&raw[..hdr_end]).map_err(|_| "invalid HTTP headers")?;
    let mut lines = hdr_str.lines();
    let status_line = lines.next().unwrap_or("");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| "missing HTTP status".to_string())?;
    if !(200..300).contains(&status) {
        return Err(format!("Slack HTTP {status}"));
    }

    let mut chunked = false;
    let mut content_len: Option<usize> = None;
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            if k.trim().eq_ignore_ascii_case("transfer-encoding")
                && v.to_ascii_lowercase().contains("chunked")
            {
                chunked = true;
            } else if k.trim().eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse().ok();
            }
        }
    }

    let raw_body = &raw[hdr_end + sep_len..];
    let decoded = if chunked {
        decode_chunked(raw_body)?
    } else if let Some(len) = content_len {
        if raw_body.len() < len {
            return Err("truncated HTTP body".into());
        }
        raw_body[..len].to_vec()
    } else {
        raw_body.to_vec()
    };

    let v: Value =
        serde_json::from_slice(&decoded).map_err(|_| "invalid Slack JSON".to_string())?;
    if v.get("ok") != Some(&Value::Bool(true)) {
        let err = v
            .get("error")
            .and_then(Value::as_str)
            .map(clean)
            .unwrap_or_else(|| "api_error".into());
        return Err(format!("Slack API error: {err}"));
    }
    Ok(v)
}

pub(crate) fn chat_post_message(bot_token: &str, payload: &Value) -> Result<String, String> {
    let v = post_json(&Api::from_env()?, "chat.postMessage", bot_token, payload)?;
    v.get("ts")
        .and_then(Value::as_str)
        .map(String::from)
        .ok_or_else(|| "missing ts in Slack response".to_string())
}

pub(crate) fn chat_update(bot_token: &str, payload: &Value) -> Result<(), String> {
    let _ = post_json(&Api::from_env()?, "chat.update", bot_token, payload)?;
    Ok(())
}

fn apps_connections_open(api: &Api, app_token: &str) -> Result<String, String> {
    let v = post_json(api, "apps.connections.open", app_token, &json!({}))?;
    v.get("url")
        .and_then(Value::as_str)
        .map(String::from)
        .ok_or_else(|| "missing url in apps.connections.open".to_string())
}

/// A Mute button's `value`: random hex, never the session id (rule 4). The
/// `slack_posted` event maps it back to the session. `None` when the system
/// has no randomness to give; the message then goes without the button.
pub(crate) fn mute_token() -> Option<String> {
    let mut b = [0u8; TOKEN_BYTES];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .ok()?;
    Some(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// A token `mute_token` could have made.
pub(crate) fn valid_mute_token(t: &str) -> bool {
    t.len() == TOKEN_BYTES * 2 && t.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whether the current Socket Mode connection is live: Slack sent its `hello`
/// (so the app-level token works) and it hasn't dropped since. The sender
/// checks it before it adds the Mute button (rule 3).
#[derive(Clone, Default)]
pub(crate) struct SocketLive(Arc<Mutex<Option<Arc<AtomicBool>>>>);

impl SocketLive {
    pub fn is_live(&self) -> bool {
        self.0
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|f| f.load(Ordering::Relaxed)))
            .unwrap_or(false)
    }

    fn point_at(&self, flag: Arc<AtomicBool>) {
        if let Ok(mut g) = self.0.lock() {
            *g = Some(flag);
        }
    }

    /// Forgets `flag` if it is still the current one.
    fn forget(&self, flag: &Arc<AtomicBool>) {
        if let Ok(mut g) = self.0.lock() {
            if g.as_ref().is_some_and(|f| Arc::ptr_eq(f, flag)) {
                *g = None;
            }
        }
    }
}

/// Reads the bot token, app-level token and channel. On macOS that runs
/// `security`, so only the socket thread calls it, never the main loop.
pub(crate) type CredsLoader = Arc<dyn Fn() -> Option<SlackAppCreds> + Send + Sync>;

/// The main loop's hold on the socket thread. Dropping it stops the thread
/// without waiting for it (see `Drop`).
pub(crate) struct SocketModeHandle {
    stop: Arc<AtomicBool>,
    recheck: Arc<AtomicBool>,
    live: Arc<AtomicBool>,
    shared: SocketLive,
}

impl SocketModeHandle {
    /// Starts the socket thread; it loads the credentials itself.
    pub fn spawn(
        api: Api,
        load: CredsLoader,
        shared: &SocketLive,
        tx: Sender<Msg>,
    ) -> Option<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let recheck = Arc::new(AtomicBool::new(false));
        let live = Arc::new(AtomicBool::new(false));
        let flags = Flags {
            stop: Arc::clone(&stop),
            recheck: Arc::clone(&recheck),
            live: Arc::clone(&live),
        };
        thread::Builder::new()
            .name("slack-socket".into())
            .stack_size(SLACK_STACK)
            .spawn(move || socket_mode_loop(&api, &*load, &flags, &tx))
            .ok()?;
        shared.point_at(Arc::clone(&live));
        Some(Self {
            stop,
            recheck,
            live,
            shared: shared.clone(),
        })
    }

    /// Asks the thread to read the credentials again and reconnect if they changed.
    pub fn recheck(&self) {
        self.recheck.store(true, Ordering::Relaxed);
    }
}

impl Drop for SocketModeHandle {
    /// Never joins: the thread may sit in DNS, a connect or a read. It sees the
    /// flag when that returns (each is bounded) and ends on its own. Its socket
    /// stops counting as live at once.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.live.store(false, Ordering::Relaxed);
        self.shared.forget(&self.live);
    }
}

struct Flags {
    stop: Arc<AtomicBool>,
    recheck: Arc<AtomicBool>,
    live: Arc<AtomicBool>,
}

impl Flags {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Sleeps up to `total`, waking early on stop or recheck.
    fn nap(&self, total: Duration) {
        let step = Duration::from_millis(50);
        let mut left = total;
        while !left.is_zero() && !self.stopped() && !self.recheck.load(Ordering::Relaxed) {
            let d = left.min(step);
            thread::sleep(d);
            left -= d;
        }
    }
}

fn socket_mode_loop(
    api: &Api,
    load: &(dyn Fn() -> Option<SlackAppCreds> + Send + Sync),
    flags: &Flags,
    tx: &Sender<Msg>,
) {
    let mut backoff_secs = 1u64;
    while !flags.stopped() {
        flags.recheck.store(false, Ordering::Relaxed);
        let Some(creds) = load() else {
            flags.nap(NO_CREDS_RETRY);
            continue;
        };
        if flags.stopped() {
            break;
        }
        if let Ok(wss_url) = apps_connections_open(api, &creds.app_token) {
            if run_one_socket(&wss_url, api.loopback, flags, tx, load, &creds) {
                backoff_secs = 1;
            }
        }
        flags.live.store(false, Ordering::Relaxed);
        if flags.stopped() {
            break;
        }
        let delay = if api.loopback {
            Duration::from_millis(100)
        } else {
            let d = Duration::from_secs(backoff_secs);
            backoff_secs = (backoff_secs * 2).min(60);
            d
        };
        flags.nap(delay);
    }
    flags.live.store(false, Ordering::Relaxed);
}

/// Opens the Socket Mode WebSocket. TCP, TLS and the HTTP upgrade read with
/// `HANDSHAKE_READ` steps until `IO_TIMEOUT` has passed: tungstenite treats a
/// timed-out read as an interrupted handshake, which is resumed, not dropped.
/// Only then does the socket switch to the short poll timeout (I1).
fn ws_connect(wss_url: &str, allow_plain: bool, stop: &AtomicBool) -> Option<WebSocket<MaybeTls>> {
    let ep = parse_endpoint(wss_url, allow_plain).ok()?;
    let stream = MaybeTls::connect(&ep, HANDSHAKE_READ).ok()?;
    let deadline = Instant::now() + IO_TIMEOUT;
    let mut round = tungstenite::client(wss_url, stream);
    let ws = loop {
        match round {
            Ok((ws, _)) => break ws,
            Err(HandshakeError::Interrupted(mid))
                if Instant::now() < deadline && !stop.load(Ordering::Relaxed) =>
            {
                round = mid.handshake();
            }
            Err(_) => return None,
        }
    };
    ws.get_ref().set_read_timeout(WS_POLL_TIMEOUT).ok()?;
    Some(ws)
}

/// One connection, until it drops, the thread stops, or a recheck finds other
/// credentials. True when Slack's `hello` arrived.
fn run_one_socket(
    wss_url: &str,
    allow_plain: bool,
    flags: &Flags,
    tx: &Sender<Msg>,
    load: &(dyn Fn() -> Option<SlackAppCreds> + Send + Sync),
    creds: &SlackAppCreds,
) -> bool {
    let Some(mut ws) = ws_connect(wss_url, allow_plain, &flags.stop) else {
        return false;
    };

    let mut hello = false;
    while !flags.stopped() {
        if flags.recheck.swap(false, Ordering::Relaxed) && load().as_ref() != Some(creds) {
            break;
        }
        match ws.read() {
            Ok(tungstenite::Message::Text(txt)) => {
                let Ok(v) = serde_json::from_str::<Value>(&txt) else {
                    continue;
                };
                if let Some(eid) = v.get("envelope_id").and_then(Value::as_str) {
                    let ack = json!({ "envelope_id": eid }).to_string();
                    if ws.send(tungstenite::Message::Text(ack)).is_err() {
                        break;
                    }
                }
                match v.get("type").and_then(Value::as_str) {
                    Some("hello") => {
                        hello = true;
                        flags.live.store(true, Ordering::Relaxed);
                    }
                    Some("disconnect") => break,
                    _ => {}
                }
                if let Some(mute) = parse_mute_envelope(&v) {
                    let _ = tx.send(mute);
                }
            }
            Ok(tungstenite::Message::Ping(d)) => {
                if ws.send(tungstenite::Message::Pong(d)).is_err() {
                    break;
                }
            }
            Ok(tungstenite::Message::Close(_)) => break,
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(_) => break,
        }
    }
    flags.live.store(false, Ordering::Relaxed);
    let _ = ws.close(None);
    hello
}

/// A `Mute this session` click: the button's token (never a session id) and
/// the message it sits on.
fn parse_mute_envelope(v: &Value) -> Option<Msg> {
    if v.get("type").and_then(Value::as_str) != Some("interactive") {
        return None;
    }
    let payload = v.get("payload")?;
    if payload.get("type").and_then(Value::as_str) != Some("block_actions") {
        return None;
    }
    let actions = payload.get("actions")?.as_array()?;
    let token = actions
        .iter()
        .find(|a| a.get("action_id").and_then(Value::as_str) == Some("mute_session"))
        .and_then(|a| a.get("value").and_then(Value::as_str))
        .filter(|s| valid_mute_token(s))?;

    let channel = payload
        .pointer("/channel/id")
        .or_else(|| payload.pointer("/container/channel_id"))
        .and_then(Value::as_str)
        .map(String::from);
    let ts = payload
        .pointer("/container/message_ts")
        .or_else(|| payload.pointer("/message/ts"))
        .and_then(Value::as_str)
        .map(String::from);
    let original_text = payload
        .pointer("/message/blocks/0/text/text")
        .or_else(|| payload.pointer("/message/text"))
        .and_then(Value::as_str)
        .map(String::from);

    Some(Msg::SlackMute {
        token: token.to_string(),
        channel,
        ts,
        original_text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_scheme_policy_allows_only_loopback_plaintext() {
        let tls = parse_endpoint("https://slack.com/api/chat.postMessage", false).unwrap();
        assert!(tls.tls && tls.port == 443 && tls.connect_host == "slack.com");

        assert!(parse_endpoint("http://slack.com/api/chat.postMessage", false).is_err());
        assert!(parse_endpoint("http://slack.com/api/chat.postMessage", true).is_err());
        assert!(parse_endpoint("ws://evil.example.com/ws", true).is_err());
        assert!(parse_endpoint("http://127.0.0.1:9999/api/x", false).is_err());

        let lb = parse_endpoint("http://127.0.0.1:9999/api/x", true).unwrap();
        assert!(!lb.tls && lb.port == 9999 && lb.path == "/api/x");
        let lb6 = parse_endpoint("ws://[::1]:8080/link", true).unwrap();
        assert!(!lb6.tls && lb6.connect_host == "::1" && lb6.port == 8080);
    }

    #[test]
    fn socket_handshake_survives_a_slow_upgrade_reply() {
        // The fake Slack answers the WebSocket upgrade after 1.5 s: longer than
        // any poll timeout, as on a high-latency link (I1).
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let srv = thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let slow = |_: &tungstenite::handshake::server::Request,
                        r: tungstenite::handshake::server::Response| {
                thread::sleep(Duration::from_millis(1500));
                Ok(r)
            };
            let mut ws = tungstenite::accept_hdr(s, slow).unwrap();
            let _ = ws.send(tungstenite::Message::Text(r#"{"type":"hello"}"#.into()));
            let _ = ws.read();
        });
        let stop = AtomicBool::new(false);
        let ws = ws_connect(&format!("ws://127.0.0.1:{port}/link"), true, &stop);
        let ws = ws.expect("the handshake gave up before the slow reply");
        // Distinct values, so the check below proves the switch to the poll
        // timeout once connected.
        assert_ne!(HANDSHAKE_READ, WS_POLL_TIMEOUT);
        assert!(
            HANDSHAKE_READ < Duration::from_millis(1500),
            "the reply must outlast a read"
        );
        match ws.get_ref() {
            MaybeTls::Plain(s) => assert_eq!(s.read_timeout().unwrap(), Some(WS_POLL_TIMEOUT)),
            MaybeTls::Tls(_) => panic!("plain loopback expected"),
        }
        drop(ws);
        srv.join().unwrap();
    }

    #[test]
    fn chunked_decoder_parses_valid_and_rejects_truncated() {
        let raw = b"d\r\n{\"ok\":true,\"t\r\n5\r\ns\":1}\r\n0\r\n\r\n";
        let out = decode_chunked(raw).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "{\"ok\":true,\"ts\":1}");
        assert!(decode_chunked(b"5\r\nabc").is_err());
    }

    #[test]
    fn mute_envelope_takes_a_token_never_a_session_id() {
        let token = "0123456789abcdef0123456789abcdef";
        let good = json!({
            "envelope_id": "env-1",
            "type": "interactive",
            "payload": {
                "type": "block_actions",
                "channel": { "id": "C0123456" },
                "message": {
                    "ts": "1700.1",
                    "blocks": [{ "type": "section", "text": { "type": "mrkdwn", "text": "✋ *docs*" } }]
                },
                "actions": [{ "action_id": "mute_session", "value": token }]
            }
        });
        match parse_mute_envelope(&good) {
            Some(Msg::SlackMute {
                token: t,
                channel,
                ts,
                original_text,
            }) => {
                assert_eq!(t, token);
                assert_eq!(channel.as_deref(), Some("C0123456"));
                assert_eq!(ts.as_deref(), Some("1700.1"));
                assert_eq!(original_text.as_deref(), Some("✋ *docs*"));
            }
            _ => panic!("expected SlackMute"),
        }

        for bad in [
            "../etc/passwd",
            "5e1f0c2a-7b3d-4e8f-9a1b-2c3d4e5f6a7b",
            "0123456789ABCDEF0123456789ABCDEF",
            "0123456789abcdef",
        ] {
            let v = json!({
                "type": "interactive",
                "payload": {
                    "type": "block_actions",
                    "actions": [{ "action_id": "mute_session", "value": bad }]
                }
            });
            assert!(parse_mute_envelope(&v).is_none(), "{bad}");
        }
    }

    #[test]
    fn mute_tokens_are_random_hex() {
        let a = mute_token().unwrap();
        let b = mute_token().unwrap();
        assert!(valid_mute_token(&a) && valid_mute_token(&b));
        assert_ne!(a, b);
    }

    #[test]
    fn unit_tests_never_default_to_slack_com() {
        // No WATCHKEEPER_SLACK_API_BASE here: a unit test that sends still
        // reaches only a dead loopback port (rule 8).
        test_base::set(None);
        let api = Api::from_env().unwrap();
        assert_eq!(api.base, "http://127.0.0.1:9/api");
        assert!(api.loopback);
        assert!(chat_update("xoxb-test-000000", &json!({})).is_err());
    }

    #[test]
    fn api_override_must_be_loopback() {
        let def = Api::from_override(None).unwrap();
        assert_eq!(def.base, "https://slack.com/api");
        assert!(!def.loopback);
        assert_eq!(Api::from_override(Some("  ")).unwrap(), def);
        let lb = Api::from_override(Some("http://127.0.0.1:9/api/")).unwrap();
        assert_eq!(lb.base, "http://127.0.0.1:9/api");
        assert!(lb.loopback);
        assert!(Api::from_override(Some("http://[::1]:8080/api")).is_ok());
        for bad in [
            "https://slack.com/api",
            "https://evil.example.com/api",
            "http://example.com/api",
            "http://127.0.0.1.example.com/api",
            "http://127.0.0.1:1@example.com/api",
            "ftp://127.0.0.1/api",
        ] {
            assert!(Api::from_override(Some(bad)).is_err(), "{bad}");
        }
    }

    /// A listener that accepts and never answers: a stalled Slack.
    fn blackhole() -> (std::net::TcpListener, Api) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Api {
            base: format!("http://127.0.0.1:{}/api", l.local_addr().unwrap().port()),
            loopback: true,
        };
        (l, api)
    }

    fn creds() -> SlackAppCreds {
        SlackAppCreds {
            bot_token: "xoxb-1-2-test".into(),
            app_token: "xapp-1-2-test".into(),
            channel: "C0123456789".into(),
        }
    }

    #[test]
    fn spawn_and_stop_never_wait_on_the_network_or_the_keychain() {
        let (_l, api) = blackhole();
        let (tx, _rx) = std::sync::mpsc::channel();
        let shared = SocketLive::default();
        // A Keychain that takes 3 s to answer.
        let slow: CredsLoader = Arc::new(|| {
            thread::sleep(Duration::from_secs(3));
            Some(creds())
        });
        let t = Instant::now();
        let h = SocketModeHandle::spawn(api.clone(), slow, &shared, tx.clone()).unwrap();
        assert!(t.elapsed() < Duration::from_millis(500), "spawn waited");
        drop(h);
        assert!(t.elapsed() < Duration::from_millis(500), "stop waited");

        // A thread stuck in apps.connections.open's read (up to 15 s).
        let quick: CredsLoader = Arc::new(|| Some(creds()));
        let h = SocketModeHandle::spawn(api, quick, &shared, tx).unwrap();
        thread::sleep(Duration::from_millis(300));
        let t = Instant::now();
        drop(h);
        assert!(
            t.elapsed() < Duration::from_millis(200),
            "stop joined the thread"
        );
        assert!(!shared.is_live());
    }

    #[test]
    fn live_only_after_hello_and_only_for_the_current_socket() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let api = Api {
            base: format!("http://127.0.0.1:{port}/api"),
            loopback: true,
        };
        let (hello_tx, hello_rx) = std::sync::mpsc::channel::<()>();
        let srv = thread::spawn(move || {
            // apps.connections.open, answered with the WebSocket URL, then
            // the WebSocket itself.
            loop {
                let (mut s, _) = l.accept().unwrap();
                let mut peek = [0u8; 4];
                let _ = s.peek(&mut peek);
                if &peek == b"POST" {
                    let mut req = Vec::new();
                    let mut buf = [0u8; 4096];
                    while !req.ends_with(b"{}") {
                        let n = s.read(&mut buf).unwrap();
                        if n == 0 {
                            break;
                        }
                        req.extend_from_slice(&buf[..n]);
                    }
                    let body = format!(r#"{{"ok":true,"url":"ws://127.0.0.1:{port}/link"}}"#);
                    let _ = write!(
                        s,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    continue;
                }
                let mut ws = tungstenite::accept(s).unwrap();
                hello_rx.recv().unwrap();
                ws.send(tungstenite::Message::Text(r#"{"type":"hello"}"#.into()))
                    .unwrap();
                let _ = ws.get_mut().set_read_timeout(Some(Duration::from_secs(3)));
                let _ = ws.read();
                return;
            }
        });
        let (tx, _rx) = std::sync::mpsc::channel();
        let shared = SocketLive::default();
        let load: CredsLoader = Arc::new(|| Some(creds()));
        let h = SocketModeHandle::spawn(api, load, &shared, tx).unwrap();
        thread::sleep(Duration::from_millis(500));
        assert!(!shared.is_live(), "live before hello");
        hello_tx.send(()).unwrap();
        let end = Instant::now() + Duration::from_secs(3);
        while !shared.is_live() && Instant::now() < end {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(shared.is_live(), "hello did not make the socket live");
        drop(h);
        assert!(!shared.is_live(), "a stopped socket still counts");
        srv.join().unwrap();
    }
}
