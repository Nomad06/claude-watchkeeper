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
use wk_tui::source::{LiveSource, SourceCmd, SourceEvent};

/// The design fixture's clock (2025-12-04 14:32:08 UTC).
const NOW: i64 = 1_764_858_728;

/// RF-1: this file links wk-tui without `cfg(test)`, so the real webhook
/// link check (`security` on a Mac) is live here. `LiveSource` gets this
/// one instead: the secret file only, with a runner that refuses to start a
/// process.
fn file_link_check(root: &std::path::Path) -> Option<bool> {
    let no_process = |_: &wk_core::proc::Spec, _| -> Result<Vec<u8>, wk_core::proc::RunError> {
        panic!("a test started a process")
    };
    wk_core::notify::slack_link_known(&no_process, root, false)
}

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
    let _live = LiveSource::start_with_check(a.data(), tx, file_link_check);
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

fn wait_feedback(rx: &mpsc::Receiver<SourceEvent>, want_error: bool) -> String {
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        if let Ok(SourceEvent::ActionFeedback { message, is_error }) =
            rx.recv_timeout(Duration::from_millis(100))
        {
            assert_eq!(is_error, want_error, "{message}");
            return message;
        }
    }
    panic!("no action feedback");
}

fn shape_of(path: &std::path::Path) -> (Vec<u8>, u32) {
    use std::os::unix::fs::PermissionsExt;
    let bytes = std::fs::read(path).unwrap();
    let mode = std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    (bytes, mode)
}

/// The offline fallbacks for mute and pause write the same files as the
/// agent's own ops (rule 6): same paths, same bytes shape, same mode.
#[test]
fn offline_mute_and_pause_match_the_agents_writers() {
    // Agent side: the real ops over the guarded agent.
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        let data = f.data();
        std::fs::create_dir_all(data.join("sessions")).unwrap();
        std::fs::write(data.join("config"), "notify=desktop\n").unwrap();
        let s = json!({"session_id": "s-par", "cwd": "/home/u/app", "state": "needs-you",
            "reason": "question", "mission": "parity", "updated_at": NOW - 60,
            "turn_ended_at": NOW - 60, "started_at": NOW - 600, "transcript_path": "/dev/null"});
        std::fs::write(data.join("sessions/s-par.json"), s.to_string()).unwrap();
    });
    assert_eq!(
        a.request(&json!({"op": "mute", "id": 1, "sid": "s-par", "on": true}))["ok"],
        true
    );
    assert_eq!(
        a.request(&json!({"op": "pause", "id": 2, "minutes": 60}))["ok"],
        true
    );
    let agent_mute = shape_of(&a.data().join("state/muted/s-par"));
    let agent_pause = shape_of(&a.data().join("state/pause_until"));

    // Offline side: an empty data dir with no agent socket.
    let off = common::tempdir();
    let root = off.path().to_path_buf();
    std::fs::create_dir_all(root.join("sessions")).unwrap();
    let (tx, rx) = mpsc::channel();
    let live = LiveSource::start_with_check(root.clone(), tx, file_link_check);
    live.send(SourceCmd::ToggleMute {
        sid: "s-par".into(),
        on: true,
    });
    wait_feedback(&rx, false);
    live.send(SourceCmd::TogglePause { pause: true });
    wait_feedback(&rx, false);
    let off_mute = shape_of(&root.join("state/muted/s-par"));
    let off_pause = shape_of(&root.join("state/pause_until"));

    assert_eq!(off_mute, agent_mute, "mute file: bytes and mode");
    assert!(agent_mute.0.is_empty());
    // pause_until: `<epoch>\n`, mode equal; epoch differs only by the clock.
    assert_eq!(off_pause.1, agent_pause.1, "pause_until mode");
    for (bytes, _) in [&off_pause, &agent_pause] {
        let text = String::from_utf8(bytes.clone()).unwrap();
        assert!(
            text.ends_with('\n') && text.matches('\n').count() == 1,
            "{text:?}"
        );
        text.trim_end().parse::<i64>().expect("epoch seconds");
    }
    // Undo: both remove the same files.
    live.send(SourceCmd::ToggleMute {
        sid: "s-par".into(),
        on: false,
    });
    wait_feedback(&rx, false);
    live.send(SourceCmd::TogglePause { pause: false });
    wait_feedback(&rx, false);
    assert!(!root.join("state/muted/s-par").exists());
    assert!(!root.join("state/pause_until").exists());
}
