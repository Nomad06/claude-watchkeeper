//! Slack Web API (`chat.postMessage`, `chat.update`, `apps.connections.open`)
//! and Socket Mode client (`tungstenite` over `rustls` + `ring` + `webpki-roots`).
//!
//! Plaintext `http://` and `ws://` are refused unless `WATCHKEEPER_SLACK_API_BASE`
//! is set AND the host is loopback (`127.0.0.1`, `[::1]`, `localhost`) for tests.

use super::Msg;
use serde_json::{json, Value};
use std::io::{self, ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Once, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use wk_core::fmt::clean;
use wk_core::logbook::safe_id;
use wk_core::notify::SlackAppCreds;

const DEFAULT_API_BASE: &str = "https://slack.com/api";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const IO_TIMEOUT: Duration = Duration::from_secs(15);
const WS_POLL_TIMEOUT: Duration = Duration::from_millis(200);
const MAX_HTTP_BYTES: usize = 1 << 20;
const SLACK_STACK: usize = 1024 * 1024;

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

fn api_base_from(override_val: Option<&str>) -> String {
    override_val
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_API_BASE)
        .trim_end_matches('/')
        .to_string()
}

pub(crate) fn api_base() -> String {
    let env_val = std::env::var("WATCHKEEPER_SLACK_API_BASE").ok();
    api_base_from(env_val.as_deref())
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
pub(crate) fn post_json(method: &str, token: &str, payload: &Value) -> Result<Value, String> {
    let base_override = std::env::var("WATCHKEEPER_SLACK_API_BASE").ok();
    let base = api_base_from(base_override.as_deref());
    let url = format!("{base}/{method}");
    let allow_plain = base_override
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    let ep = parse_endpoint(&url, allow_plain)?;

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
    let v = post_json("chat.postMessage", bot_token, payload)?;
    v.get("ts")
        .and_then(Value::as_str)
        .map(String::from)
        .ok_or_else(|| "missing ts in Slack response".to_string())
}

pub(crate) fn chat_update(bot_token: &str, payload: &Value) -> Result<(), String> {
    let _ = post_json("chat.update", bot_token, payload)?;
    Ok(())
}

pub(crate) fn apps_connections_open(app_token: &str) -> Result<String, String> {
    let v = post_json("apps.connections.open", app_token, &json!({}))?;
    v.get("url")
        .and_then(Value::as_str)
        .map(String::from)
        .ok_or_else(|| "missing url in apps.connections.open".to_string())
}

pub(crate) struct SocketModeHandle {
    creds: SlackAppCreds,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl SocketModeHandle {
    pub fn spawn(creds: SlackAppCreds, tx: Sender<Msg>) -> Option<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let creds_bg = creds.clone();
        let join = thread::Builder::new()
            .name("slack-socket".into())
            .stack_size(SLACK_STACK)
            .spawn(move || socket_mode_loop(&creds_bg, &stop_bg, &tx))
            .ok()?;
        Some(Self {
            creds,
            stop,
            join: Some(join),
        })
    }

    pub fn matches(&self, other: &SlackAppCreds) -> bool {
        &self.creds == other
    }

    pub fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for SocketModeHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

fn sleep_stop(stop: &AtomicBool, total: Duration) {
    let step = Duration::from_millis(50);
    let mut left = total;
    while !left.is_zero() && !stop.load(Ordering::Relaxed) {
        let d = left.min(step);
        thread::sleep(d);
        left -= d;
    }
}

fn socket_mode_loop(creds: &SlackAppCreds, stop: &AtomicBool, tx: &Sender<Msg>) {
    let mut backoff_secs = 1u64;
    while !stop.load(Ordering::Relaxed) {
        let loopback = api_base().starts_with("http://");
        if let Ok(wss_url) = apps_connections_open(&creds.app_token) {
            let reconnected = run_one_socket(&wss_url, loopback, stop, tx);
            if reconnected {
                backoff_secs = 1;
            }
        }
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let delay = if loopback {
            Duration::from_millis(100)
        } else {
            let d = Duration::from_secs(backoff_secs);
            backoff_secs = (backoff_secs * 2).min(60);
            d
        };
        sleep_stop(stop, delay);
    }
}

fn run_one_socket(wss_url: &str, allow_plain: bool, stop: &AtomicBool, tx: &Sender<Msg>) -> bool {
    let Ok(ep) = parse_endpoint(wss_url, allow_plain) else {
        return false;
    };
    let Ok(stream) = MaybeTls::connect(&ep, WS_POLL_TIMEOUT) else {
        return false;
    };
    let Ok((mut ws, _)) = tungstenite::client(wss_url, stream) else {
        return false;
    };

    let mut clean_hello = false;
    while !stop.load(Ordering::Relaxed) {
        match ws.read() {
            Ok(tungstenite::Message::Text(txt)) => {
                clean_hello = true;
                let Ok(v) = serde_json::from_str::<Value>(&txt) else {
                    continue;
                };
                if let Some(eid) = v.get("envelope_id").and_then(Value::as_str) {
                    let ack = json!({ "envelope_id": eid }).to_string();
                    if ws.send(tungstenite::Message::Text(ack)).is_err() {
                        break;
                    }
                }
                if v.get("type").and_then(Value::as_str) == Some("disconnect") {
                    break;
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
    let _ = ws.close(None);
    clean_hello
}

fn parse_mute_envelope(v: &Value) -> Option<Msg> {
    if v.get("type").and_then(Value::as_str) != Some("interactive") {
        return None;
    }
    let payload = v.get("payload")?;
    if payload.get("type").and_then(Value::as_str) != Some("block_actions") {
        return None;
    }
    let actions = payload.get("actions")?.as_array()?;
    let sid = actions
        .iter()
        .find(|a| a.get("action_id").and_then(Value::as_str) == Some("mute_session"))
        .and_then(|a| a.get("value").and_then(Value::as_str))
        .filter(|s| safe_id(s))?;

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
        sid: sid.to_string(),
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
    fn chunked_decoder_parses_valid_and_rejects_truncated() {
        let raw = b"d\r\n{\"ok\":true,\"t\r\n5\r\ns\":1}\r\n0\r\n\r\n";
        let out = decode_chunked(raw).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "{\"ok\":true,\"ts\":1}");
        assert!(decode_chunked(b"5\r\nabc").is_err());
    }

    #[test]
    fn mute_envelope_validates_sid_and_extracts_target() {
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
                "actions": [{ "action_id": "mute_session", "value": "sid-1" }]
            }
        });
        match parse_mute_envelope(&good) {
            Some(Msg::SlackMute {
                sid,
                channel,
                ts,
                original_text,
            }) => {
                assert_eq!(sid, "sid-1");
                assert_eq!(channel.as_deref(), Some("C0123456"));
                assert_eq!(ts.as_deref(), Some("1700.1"));
                assert_eq!(original_text.as_deref(), Some("✋ *docs*"));
            }
            _ => panic!("expected SlackMute"),
        }

        let bad_sid = json!({
            "type": "interactive",
            "payload": {
                "type": "block_actions",
                "actions": [{ "action_id": "mute_session", "value": "../etc/passwd" }]
            }
        });
        assert!(parse_mute_envelope(&bad_sid).is_none());
    }
}
