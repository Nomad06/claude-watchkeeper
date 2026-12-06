mod common;

use common::{short_tempdir, Fakes, KillOnDrop};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
struct RecordedCall {
    method: String,
    auth: String,
    body: Value,
}

struct FakeSlackServer {
    port: u16,
    calls: Arc<Mutex<Vec<RecordedCall>>>,
    ws_acks: Arc<Mutex<Vec<Value>>>,
    ws_push_tx: Mutex<Option<mpsc::Sender<Value>>>,
    ws_connected: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl FakeSlackServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();

        let calls = Arc::new(Mutex::new(Vec::new()));
        let ws_acks = Arc::new(Mutex::new(Vec::new()));
        let ws_connected = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let seq = Arc::new(AtomicU64::new(0));
        let (push_tx, push_rx) = mpsc::channel::<Value>();
        let push_rx = Arc::new(Mutex::new(Some(push_rx)));

        let calls_bg = Arc::clone(&calls);
        let acks_bg = Arc::clone(&ws_acks);
        let conn_bg = Arc::clone(&ws_connected);
        let stop_bg = Arc::clone(&stop);

        let join = thread::spawn(move || {
            let mut handlers = Vec::new();
            while !stop_bg.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let calls_h = Arc::clone(&calls_bg);
                        let acks_h = Arc::clone(&acks_bg);
                        let conn_h = Arc::clone(&conn_bg);
                        let stop_h = Arc::clone(&stop_bg);
                        let seq_h = Arc::clone(&seq);
                        let rx_h = Arc::clone(&push_rx);
                        handlers.push(thread::spawn(move || {
                            handle_conn(
                                stream, port, &calls_h, &acks_h, &conn_h, &stop_h, &seq_h, &rx_h,
                            );
                        }));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
            for h in handlers {
                let _ = h.join();
            }
        });

        Self {
            port,
            calls,
            ws_acks,
            ws_push_tx: Mutex::new(Some(push_tx)),
            ws_connected,
            stop,
            join: Some(join),
        }
    }

    fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}/api", self.port)
    }

    fn calls(&self) -> Vec<RecordedCall> {
        self.calls.lock().unwrap().clone()
    }

    fn acks(&self) -> Vec<Value> {
        self.ws_acks.lock().unwrap().clone()
    }

    fn push_ws(&self, envelope: Value) {
        if let Some(tx) = self.ws_push_tx.lock().unwrap().as_ref() {
            let _ = tx.send(envelope);
        }
    }
}

impl Drop for FakeSlackServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_conn(
    mut stream: TcpStream,
    port: u16,
    calls: &Mutex<Vec<RecordedCall>>,
    ws_acks: &Mutex<Vec<Value>>,
    ws_connected: &AtomicBool,
    stop: &AtomicBool,
    seq: &AtomicU64,
    push_rx: &Mutex<Option<mpsc::Receiver<Value>>>,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut peek = [0u8; 8];
    let n = stream.peek(&mut peek).unwrap_or(0);
    if peek[..n].starts_with(b"GET /ws") {
        let Ok(mut ws) = tungstenite::accept(stream) else {
            return;
        };
        let _ = ws
            .get_mut()
            .set_read_timeout(Some(Duration::from_millis(30)));
        ws_connected.store(true, Ordering::Relaxed);
        let _ = ws.send(tungstenite::Message::Text(
            json!({ "type": "hello", "num_connections": 1 }).to_string(),
        ));
        let rx = push_rx.lock().unwrap().take();
        while !stop.load(Ordering::Relaxed) {
            if let Some(rx) = &rx {
                while let Ok(env) = rx.try_recv() {
                    let _ = ws.send(tungstenite::Message::Text(env.to_string()));
                }
            }
            match ws.read() {
                Ok(tungstenite::Message::Text(txt)) => {
                    if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                        ws_acks.lock().unwrap().push(v);
                    }
                }
                Ok(tungstenite::Message::Close(_)) => break,
                Ok(_) => {}
                Err(tungstenite::Error::Io(e))
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock
                            | std::io::ErrorKind::TimedOut
                            | std::io::ErrorKind::Interrupted
                    ) =>
                {
                    continue;
                }
                Err(_) => break,
            }
        }
        let _ = ws.close(None);
        return;
    }

    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    let mut hdr_end = None;
    while raw.len() < 1 << 20 {
        let Ok(r) = stream.read(&mut buf) else {
            return;
        };
        if r == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..r]);
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            hdr_end = Some(pos);
            break;
        }
    }
    let Some(hdr_end) = hdr_end else {
        return;
    };
    let hdrs = String::from_utf8_lossy(&raw[..hdr_end]).into_owned();
    let mut lines = hdrs.lines();
    let req_line = lines.next().unwrap_or("");
    let path = req_line.split_whitespace().nth(1).unwrap_or("").to_string();
    let mut auth = String::new();
    let mut content_len = 0usize;
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            if k.trim().eq_ignore_ascii_case("authorization") {
                auth = v.trim().to_string();
            } else if k.trim().eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse().unwrap_or(0);
            }
        }
    }
    while raw.len() < hdr_end + 4 + content_len {
        let Ok(r) = stream.read(&mut buf) else {
            break;
        };
        if r == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..r]);
    }
    let body_bytes = &raw[hdr_end + 4..(hdr_end + 4 + content_len).min(raw.len())];
    let body: Value = serde_json::from_slice(body_bytes).unwrap_or(Value::Null);
    let method = path.strip_prefix("/api/").unwrap_or(&path).to_string();
    calls.lock().unwrap().push(RecordedCall {
        method: method.clone(),
        auth,
        body,
    });

    let resp = match method.as_str() {
        "chat.postMessage" => {
            let n = seq.fetch_add(1, Ordering::Relaxed) + 1;
            json!({ "ok": true, "ts": format!("1764850000.{n:04}") })
        }
        "chat.update" => json!({ "ok": true }),
        "apps.connections.open" => json!({
            "ok": true,
            "url": format!("ws://127.0.0.1:{port}/ws"),
        }),
        _ => json!({ "ok": false, "error": "unknown_method" }),
    };
    let resp_bytes = resp.to_string().into_bytes();
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        resp_bytes.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&resp_bytes);
    let _ = stream.flush();
}

fn write_secret(dir: &Path, name: &str, val: &str) {
    let sec = dir.join("secrets");
    std::fs::create_dir_all(&sec).unwrap();
    let p = sec.join(name);
    std::fs::write(&p, format!("{val}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
}

fn seed_app_secrets(data: &Path) {
    write_secret(data, "slack-bot-token", "xoxb-111-222-test-bot-token");
    write_secret(data, "slack-app-token", "xapp-1-A111-222-test-app-token");
    write_secret(data, "slack-channel", "C0123456789");
}

#[test]
fn full_session_lifecycle_first_ping_two_reminders_answered_and_digest() {
    let srv = FakeSlackServer::start();
    let tmp = short_tempdir();
    let fakes = Fakes::new(tmp.path());
    let data = fakes.data();
    std::fs::create_dir_all(data.join("sessions")).unwrap();
    std::fs::create_dir_all(data.join("state")).unwrap();
    std::fs::write(data.join("state/agent_since"), "0\n").unwrap();
    std::fs::write(
        data.join("config"),
        "notify=slack\nslack_mode=app\nnotify_steps=10:slack,30:slack,90:slack\ndigest=18:00\n",
    )
    .unwrap();
    seed_app_secrets(&data);

    // Thursday 2025-12-04 00:00:00 UTC; S0 = 14:20:00 UTC.
    let day0 = 1_764_806_400_i64;
    let s0 = day0 + 14 * 3600 + 20 * 60;
    std::fs::write(
        data.join("sessions/s-docs.json"),
        json!({
            "session_id": "s-docs",
            "cwd": "/private/secret/workspace/docs",
            "state": "needs-you",
            "reason": "question",
            "mission": "update API reference",
            "next": "approve endpoint table",
            "mission_guess": "SECRET_FIRST_PROMPT",
            "started_at": day0 + 7200,
            "updated_at": s0,
            "turn_ended_at": s0,
            "terminal": { "label": "iTerm2 · tab 3" }
        })
        .to_string(),
    )
    .unwrap();

    let run_once = |now: i64| {
        let out = fakes
            .cmd(&["agent", "--once"])
            .env("WATCHKEEPER_NOW", now.to_string())
            .env("WATCHKEEPER_SLACK_API_BASE", srv.base_url())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "agent --once failed at {now}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };

    // 1. First ping (+10m at 14:30)
    run_once(s0 + 10 * 60);
    // 2. First reminder (+30m at 14:50; last reminder is at 14:20 + 90m = 15:50)
    run_once(s0 + 30 * 60);
    // 3. Second (final) reminder (+90m at 15:50)
    run_once(s0 + 90 * 60);

    // 4. User answers session (+98m at 15:58 -> working)
    std::fs::write(
        data.join("sessions/s-docs.json"),
        json!({
            "session_id": "s-docs",
            "cwd": "/private/secret/workspace/docs",
            "state": "working",
            "mission": "update API reference",
            "next": "approve endpoint table",
            "mission_guess": "SECRET_FIRST_PROMPT",
            "started_at": day0 + 7200,
            "updated_at": s0 + 98 * 60,
            "turn_ended_at": s0,
            "terminal": { "label": "iTerm2 · tab 3" }
        })
        .to_string(),
    )
    .unwrap();
    run_once(s0 + 98 * 60);

    // 5. Daily digest at 18:00 with a finished logbook entry + live open session
    let lb_dir = data.join("logbook/data/2025-12-04");
    std::fs::create_dir_all(&lb_dir).unwrap();
    std::fs::write(
        lb_dir.join("s-api.json"),
        json!({
            "sid": "s-api",
            "folder": "api",
            "cwd": "/private/secret/workspace/api",
            "mission": "fix flaky test",
            "mission_guess": "SECRET_API_PROMPT",
            "next": "open the PR",
            "state": "done",
            "reason": "ended",
            "started_at": day0 + 3600,
        })
        .to_string(),
    )
    .unwrap();
    run_once(day0 + 18 * 3600);
    // Running again at 18:05 must NOT send a second digest for the same day.
    run_once(day0 + 18 * 3600 + 300);

    let calls = srv.calls();
    let methods: Vec<&str> = calls.iter().map(|c| c.method.as_str()).collect();
    assert_eq!(
        methods,
        [
            "chat.postMessage", // first ping
            "chat.postMessage", // reminder 1
            "chat.postMessage", // reminder 2
            "chat.update",      // answered edit
            "chat.postMessage", // answered thread reply
            "chat.postMessage", // digest
        ]
    );
    for c in &calls {
        assert_eq!(c.auth, "Bearer xoxb-111-222-test-bot-token");
        let serialized = c.body.to_string();
        assert!(!serialized.contains("SECRET_FIRST_PROMPT"));
        assert!(!serialized.contains("SECRET_API_PROMPT"));
        assert!(!serialized.contains("/private/secret"));
    }

    let first_ts = "1764850000.0001";
    assert_eq!(calls[0].body["channel"], "C0123456789");
    assert_eq!(
        calls[0].body["blocks"][0]["text"]["text"],
        "✋ *docs* · update API reference — needs you, waiting 10m\nNext: approve endpoint table"
    );
    assert_eq!(
        calls[0].body["blocks"][1]["elements"][0]["text"],
        "In iTerm2 · tab 3"
    );
    assert_eq!(
        calls[0].body["blocks"][2]["elements"][0]["text"]["text"],
        "Mute this session"
    );

    assert_eq!(calls[1].body["thread_ts"], first_ts);
    assert_eq!(
        calls[1].body["text"],
        "Still waiting · 30m. Last reminder at 15:50."
    );

    assert_eq!(calls[2].body["thread_ts"], first_ts);
    assert_eq!(calls[2].body["text"], "Still waiting · 1h 30m.");

    assert_eq!(calls[3].body["ts"], first_ts);
    assert_eq!(
        calls[3].body["blocks"][1]["elements"][0]["text"],
        "✓ Answered at 15:58, after 1h 38m"
    );
    assert!(calls[3].body["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .all(|b| b["type"] != "actions"));

    assert_eq!(calls[4].body["thread_ts"], first_ts);
    assert_eq!(
        calls[4].body["text"],
        "✅ Answered after 1h 38m. No more pings for this one."
    );

    assert_eq!(
        calls[5].body["blocks"][0]["text"]["text"],
        "📓 *Logbook · Thu 4 Dec* — 2 sessions, 1 done, 1 still open"
    );
    assert_eq!(
        calls[5].body["blocks"][1]["text"]["text"],
        "✅ *api* — fix flaky test → open the PR\n✋ *docs* — update API reference · still open"
    );
    assert_eq!(
        calls[5].body["blocks"][2]["elements"][0]["text"],
        "Daily summary at 18:00 · turn it off in Settings › Logbook"
    );

    // Check slack_posted event recorded ts and thread_ts
    let ev_text = std::fs::read_to_string(data.join("events/2025-12-04.jsonl")).unwrap();
    let posted: Value = ev_text
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|v| v["kind"] == "slack_posted")
        .expect("slack_posted event");
    assert_eq!(posted["sid"], "s-docs");
    assert_eq!(posted["ts"], first_ts);
    assert_eq!(posted["thread_ts"], first_ts);
}

#[test]
fn socket_mode_mute_button_mutes_session_and_updates_message() {
    let srv = FakeSlackServer::start();
    let tmp = short_tempdir();
    let fakes = Fakes::new(tmp.path());
    let data = fakes.data();
    std::fs::create_dir_all(data.join("sessions")).unwrap();
    std::fs::create_dir_all(data.join("state")).unwrap();
    std::fs::write(data.join("state/agent_since"), "0\n").unwrap();
    std::fs::write(
        data.join("config"),
        "notify=slack\nslack_mode=app\nnotify_steps=0:slack,1:slack\n",
    )
    .unwrap();
    seed_app_secrets(&data);

    let now = 1_764_850_000_i64;
    let s0 = now - 600;
    std::fs::write(
        data.join("sessions/s-infra.json"),
        json!({
            "session_id": "s-infra",
            "cwd": "/tmp/infra",
            "state": "blocked",
            "mission": "nightly backup",
            "next": "S3 write access",
            "updated_at": s0,
            "turn_ended_at": s0,
            "terminal": { "label": "tmux work:3" }
        })
        .to_string(),
    )
    .unwrap();

    let mut c = fakes.cmd(&["agent"]);
    c.env("WATCHKEEPER_NOW", now.to_string())
        .env("WATCHKEEPER_SLACK_API_BASE", srv.base_url())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let _guard = KillOnDrop(c.spawn().unwrap());

    // Wait for Socket Mode to connect AND first ping to arrive.
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if srv.ws_connected.load(Ordering::Relaxed)
            && srv.calls().iter().any(|c| c.method == "chat.postMessage")
        {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert!(
        srv.ws_connected.load(Ordering::Relaxed),
        "Socket Mode never connected"
    );
    let first = srv
        .calls()
        .into_iter()
        .find(|c| c.method == "chat.postMessage")
        .expect("first chat.postMessage");
    assert!(srv
        .calls()
        .iter()
        .any(|c| c.method == "apps.connections.open"
            && c.auth == "Bearer xapp-1-A111-222-test-app-token"));

    // Push interactive Mute button click over Socket Mode.
    srv.push_ws(json!({
        "envelope_id": "env-mute-1",
        "type": "interactive",
        "payload": {
            "type": "block_actions",
            "channel": { "id": "C0123456789" },
            "container": { "message_ts": "1764850000.0001", "channel_id": "C0123456789" },
            "message": {
                "ts": "1764850000.0001",
                "blocks": first.body["blocks"]
            },
            "actions": [{
                "action_id": "mute_session",
                "value": "s-infra"
            }]
        }
    }));

    // Wait for envelope ack, mute file, and chat.update.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mute_file = data.join("state/muted/s-infra");
    while Instant::now() < deadline {
        let acked = srv.acks().iter().any(|a| a["envelope_id"] == "env-mute-1");
        let updated = srv.calls().iter().any(|c| c.method == "chat.update");
        if acked && mute_file.exists() && updated {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert!(
        srv.acks().iter().any(|a| a["envelope_id"] == "env-mute-1"),
        "missing envelope ack"
    );
    assert!(mute_file.exists(), "state/muted/s-infra was not created");
    let upd = srv
        .calls()
        .into_iter()
        .find(|c| c.method == "chat.update")
        .expect("missing chat.update after mute");
    assert!(upd.body["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .all(|b| b["type"] != "actions"));
    assert_eq!(
        upd.body["blocks"][1]["elements"][0]["text"],
        "🔕 Muted — no more pings for this session."
    );
    let ev_text = std::fs::read_to_string(data.join("events/2025-12-04.jsonl")).unwrap();
    assert!(ev_text.contains("\"kind\":\"muted\"") && ev_text.contains("\"on\":true"));

    // Reminder step (1m = +60s) must be skipped as muted and never call chat.postMessage again.
    let count_before = srv.calls().len();
    let out = fakes
        .cmd(&["agent", "--once"])
        .env("WATCHKEEPER_NOW", (now + 60).to_string())
        .env("WATCHKEEPER_SLACK_API_BASE", srv.base_url())
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(srv.calls().len(), count_before);
}

#[test]
fn webhook_mode_unchanged() {
    let srv = FakeSlackServer::start();
    let tmp = short_tempdir();
    let fakes = Fakes::new(tmp.path());
    let data = fakes.data();
    std::fs::create_dir_all(data.join("sessions")).unwrap();
    std::fs::create_dir_all(data.join("state")).unwrap();
    std::fs::write(data.join("state/agent_since"), "0\n").unwrap();
    std::fs::write(data.join("config"), "notify=slack\nslack_mode=webhook\n").unwrap();
    write_secret(
        &data,
        "slack-webhook",
        "https://hooks.slack.com/services/T0/B0/SECRET",
    );

    let now = 1_764_850_000_i64;
    let s0 = now - 600;
    std::fs::write(
        data.join("sessions/s-web.json"),
        json!({
            "session_id": "s-web",
            "cwd": "/tmp/api",
            "state": "needs-you",
            "mission": "fix test",
            "next": "choose A",
            "updated_at": s0,
            "turn_ended_at": s0,
        })
        .to_string(),
    )
    .unwrap();

    let out = fakes
        .cmd(&["agent", "--once"])
        .env("WATCHKEEPER_NOW", now.to_string())
        .env("WATCHKEEPER_SLACK_API_BASE", srv.base_url())
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(
        srv.calls().is_empty(),
        "webhook mode must never hit Slack App API"
    );
    let curl_calls = fakes.calls_of("curl").join("\n");
    assert!(curl_calls.contains("✋ *api* · fix test — needs you, waiting 10m\\nNext: choose A"));
}
