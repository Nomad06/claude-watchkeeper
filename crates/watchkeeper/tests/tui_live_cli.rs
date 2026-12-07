//! The terminal app's `LiveSource` against a real `watchkeeper agent`. The
//! agent runs only through `AgentProc` (the fail-closed guard, ruling R2-1:
//! a short `/tmp` root, a temp `HOME`, file secrets and recording fakes for
//! every guarded tool), so its desktop notification reaches only a fake.
//! The offline half (no agent: straight from the files) is in
//! `crates/wk-tui/tests/goldens.rs`.
mod common;

use common::AgentProc;
use serde_json::json;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use wk_tui::source::{LiveSource, SourceEvent};

/// The design fixture's clock (2025-12-04 14:32:08 UTC).
const NOW: i64 = 1_764_858_728;

#[test]
fn live_source_reads_agent_socket() {
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        let data = f.data();
        std::fs::create_dir_all(data.join("sessions")).unwrap();
        std::fs::write(data.join("config"), "notify=desktop\n").unwrap();
        let s = json!({
            "session_id": "s-live",
            "cwd": "/home/u/app",
            "state": "needs-you",
            "reason": "question",
            "mission": "live socket check",
            "updated_at": NOW - 600,
            "turn_ended_at": NOW - 600,
            "started_at": NOW - 1200,
            "transcript_path": "/dev/null"
        });
        std::fs::write(data.join("sessions/s-live.json"), s.to_string()).unwrap();
    });
    let sock = wk_core::client::sock_path(&a.data());
    assert!(sock.exists(), "agent.sock did not appear");

    let (tx, rx) = mpsc::channel();
    let _live = LiveSource::start(a.data(), tx);
    let mut connected = false;
    let end = Instant::now() + Duration::from_secs(3);
    while Instant::now() < end {
        if let Ok(SourceEvent::Connected(true)) = rx.recv_timeout(Duration::from_millis(100)) {
            connected = true;
            break;
        }
    }
    assert!(connected, "LiveSource must connect when agent.sock is up");
}
