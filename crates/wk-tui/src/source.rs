//! Background agent subscription with seamless direct-file fallback.

use crate::model::{
    self, format_ymd, parse_history, parse_logbook_entries, parse_logbook_range, parse_problems,
    parse_sessions, parse_signals, parse_snapshot, parse_transcript_tail, shift_ymd, AppData,
    HistorySegmentItem, LogbookDayItem, LogbookEntryItem, ProblemItem, SessionItem, SignalsItem,
    TranscriptTurnItem,
};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, Sender},
    Arc,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use wk_core::{client, config::Config};

const AGENT_BUDGET: Duration = Duration::from_millis(300);

#[derive(Debug, Clone)]
pub enum SourceEvent {
    Snapshot(AppData),
    Sessions(Vec<SessionItem>),
    Signals(SignalsItem),
    Problems(Vec<ProblemItem>),
    Connected(bool),
    Detail {
        sid: String,
        history: Vec<HistorySegmentItem>,
        turns: Vec<TranscriptTurnItem>,
    },
    /// The last reply of `sid` as its transcript has it: when and its footer.
    Preview {
        sid: String,
        at: Option<i64>,
        footer: Option<String>,
    },
    Logbook {
        date: String,
        entries: Vec<LogbookEntryItem>,
        range: Vec<LogbookDayItem>,
        path: String,
        days_kept: u64,
        after_min: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceCmd {
    LoadDetail(String),
    LoadPreview(String),
    LoadLogbook(String),
    Refresh,
}

pub struct LiveSource {
    cmd_tx: Sender<SourceCmd>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl LiveSource {
    pub fn start(root: PathBuf, tx: Sender<SourceEvent>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let (cmd_tx, cmd_rx) = mpsc::channel::<SourceCmd>();
        let stop_bg = Arc::clone(&stop);
        let root_bg = root.clone();
        let tx_bg = tx.clone();

        let handle = thread::spawn(move || run_loop(root_bg, tx_bg, cmd_rx, stop_bg));
        Self {
            cmd_tx,
            stop,
            handle: Some(handle),
        }
    }

    pub fn send(&self, cmd: SourceCmd) {
        let _ = self.cmd_tx.send(cmd);
    }
}

impl Drop for LiveSource {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

pub fn load_detail(
    root: &Path,
    sid: &str,
    now: i64,
    tz_offset: Option<i32>,
) -> (Vec<HistorySegmentItem>, Vec<TranscriptTurnItem>) {
    let hist = client::request(
        root,
        &json!({"op": "history", "id": 10, "sid": sid}),
        AGENT_BUDGET,
    )
    .filter(|r| r.get("ok").and_then(Value::as_bool) == Some(true))
    .map(|r| parse_history(&r));
    let turns = agent_turns(root, sid, model::DETAIL_TURNS);

    match (hist, turns) {
        (Some(h), Some(t)) => (h, t),
        _ => model::load_session_detail_from_files(root, sid, now, tz_offset),
    }
}

/// `transcript_tail` with `detail` from the agent; `None` when it can't answer.
fn agent_turns(root: &Path, sid: &str, n: usize) -> Option<Vec<TranscriptTurnItem>> {
    client::request(
        root,
        &json!({"op": "transcript_tail", "id": 11, "sid": sid, "turns": n, "detail": true}),
        AGENT_BUDGET,
    )
    .filter(|r| r.get("ok").and_then(Value::as_bool) == Some(true))
    .map(|r| parse_transcript_tail(&r))
}

/// The Watch detail box's footer: the last turn only, no state history.
/// `(when the reply was written, its footer)`, or nothing when the last turn
/// isn't a reply with text.
pub fn load_preview(root: &Path, sid: &str) -> (Option<i64>, Option<String>) {
    let turns = agent_turns(root, sid, model::PREVIEW_TURNS)
        .unwrap_or_else(|| model::load_turns_from_files(root, sid, model::PREVIEW_TURNS));
    turns
        .into_iter()
        .last()
        .filter(|t| t.role == "assistant" && !t.text.trim().is_empty())
        .map_or((None, None), |t| (t.at, t.footer))
}

pub fn load_logbook(
    root: &Path,
    date: &str,
    now: i64,
    tz_offset: Option<i32>,
) -> (Vec<LogbookEntryItem>, Vec<LogbookDayItem>, String, u64, u64) {
    let entries_req = client::request(
        root,
        &json!({"op": "logbook", "id": 20, "date": date}),
        AGENT_BUDGET,
    );
    if let Some(ref er) = entries_req {
        if er.get("ok").and_then(Value::as_bool) == Some(true) {
            let entries = parse_logbook_entries(&er["entries"]);
            let today = format_ymd(now, tz_offset);
            let from = shift_ymd(&today, -13);
            let range = client::request(
                root,
                &json!({"op": "logbook_range", "id": 21, "from": from, "to": today}),
                AGENT_BUDGET,
            )
            .filter(|r| r.get("ok").and_then(Value::as_bool) == Some(true))
            .map(|r| parse_logbook_range(&r))
            .unwrap_or_default();
            let path = client::request(
                root,
                &json!({"op": "logbook_path", "id": 22, "date": date}),
                AGENT_BUDGET,
            )
            .and_then(|r| r.get("path").and_then(Value::as_str).map(str::to_string))
            .unwrap_or_else(|| wk_core::logbook::day_path(root, date).display().to_string());
            let cfg = Config::load(root);
            let days_kept = cfg
                .get("logbook_days")
                .and_then(|v| v.parse::<u64>().ok())
                .filter(|&v| v > 0)
                .unwrap_or(30);
            let after_min = cfg
                .get("logbook_after")
                .and_then(|v| v.parse::<u64>().ok())
                .filter(|&v| v > 0)
                .unwrap_or(60);
            return (entries, range, path, days_kept, after_min);
        }
    }
    model::load_logbook_from_files(root, date, now, tz_offset)
}

fn try_subscribe(root: &Path) -> Option<(BufReader<UnixStream>, UnixStream)> {
    let sock = client::sock_path(root);
    let stream = UnixStream::connect(sock).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_millis(250)))
        .ok()?;
    let mut writer = stream.try_clone().ok()?;
    // RF-25: the terminal app shows no banners, so the agent posts none to
    // it and never waits for its ack.
    writeln!(writer, r#"{{"op":"subscribe","id":1,"banners":false}}"#).ok()?;
    writer.flush().ok()?;
    Some((BufReader::new(stream), writer))
}

fn handle_cmds(root: &Path, tx: &Sender<SourceEvent>, cmd_rx: &Receiver<SourceCmd>) {
    while let Ok(cmd) = cmd_rx.try_recv() {
        let now = wk_core::now();
        match cmd {
            SourceCmd::LoadDetail(sid) => {
                let (history, turns) = load_detail(root, &sid, now, None);
                let _ = tx.send(SourceEvent::Detail {
                    sid,
                    history,
                    turns,
                });
            }
            SourceCmd::LoadPreview(sid) => {
                let (at, footer) = load_preview(root, &sid);
                let _ = tx.send(SourceEvent::Preview { sid, at, footer });
            }
            SourceCmd::LoadLogbook(date) => {
                let (entries, range, path, days_kept, after_min) =
                    load_logbook(root, &date, now, None);
                let _ = tx.send(SourceEvent::Logbook {
                    date,
                    entries,
                    range,
                    path,
                    days_kept,
                    after_min,
                });
            }
            SourceCmd::Refresh => {
                if let Some(snap) =
                    client::request(root, &json!({"op": "snapshot", "id": 2}), AGENT_BUDGET)
                {
                    if snap.get("ok").and_then(Value::as_bool) == Some(true) {
                        let _ = tx.send(SourceEvent::Snapshot(parse_snapshot(&snap)));
                        continue;
                    }
                }
                let _ = tx.send(SourceEvent::Snapshot(model::load_from_files(root, now)));
            }
        }
    }
}

fn run_loop(
    root: PathBuf,
    tx: Sender<SourceEvent>,
    cmd_rx: Receiver<SourceCmd>,
    stop: Arc<AtomicBool>,
) {
    // Immediate initial load from agent or direct files so first paint is instant.
    let now = wk_core::now();
    if let Some(snap) = client::request(&root, &json!({"op": "snapshot", "id": 1}), AGENT_BUDGET) {
        if snap.get("ok").and_then(Value::as_bool) == Some(true) {
            let _ = tx.send(SourceEvent::Connected(true));
            let _ = tx.send(SourceEvent::Snapshot(parse_snapshot(&snap)));
        } else {
            let _ = tx.send(SourceEvent::Connected(false));
            let _ = tx.send(SourceEvent::Snapshot(model::load_from_files(&root, now)));
        }
    } else {
        let _ = tx.send(SourceEvent::Connected(false));
        let _ = tx.send(SourceEvent::Snapshot(model::load_from_files(&root, now)));
    }

    let today = format_ymd(now, None);
    let (entries, range, path, days_kept, after_min) = load_logbook(&root, &today, now, None);
    let _ = tx.send(SourceEvent::Logbook {
        date: today,
        entries,
        range,
        path,
        days_kept,
        after_min,
    });

    while !stop.load(Ordering::Relaxed) {
        handle_cmds(&root, &tx, &cmd_rx);

        if let Some((mut reader, _writer)) = try_subscribe(&root) {
            let _ = tx.send(SourceEvent::Connected(true));
            let mut line = String::new();
            while !stop.load(Ordering::Relaxed) {
                handle_cmds(&root, &tx, &cmd_rx);
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => {
                        let _ = tx.send(SourceEvent::Connected(false));
                        break;
                    }
                    Ok(_) => {
                        if let Ok(v) = serde_json::from_str::<Value>(&line) {
                            match v.get("event").and_then(Value::as_str) {
                                Some("sessions") => {
                                    let _ = tx.send(SourceEvent::Sessions(parse_sessions(
                                        &v["sessions"],
                                    )));
                                }
                                Some("signals") => {
                                    let _ =
                                        tx.send(SourceEvent::Signals(parse_signals(&v["signals"])));
                                }
                                Some("problems") => {
                                    let _ = tx.send(SourceEvent::Problems(parse_problems(
                                        &v["problems"],
                                    )));
                                }
                                _ => {}
                            }
                        }
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) =>
                    {
                        continue;
                    }
                    Err(_) => {
                        let _ = tx.send(SourceEvent::Connected(false));
                        break;
                    }
                }
            }
        } else {
            // Direct-file polling fallback every 2s until the agent socket comes back.
            let _ = tx.send(SourceEvent::Connected(false));
            let next_poll = Instant::now() + Duration::from_secs(2);
            while !stop.load(Ordering::Relaxed) && Instant::now() < next_poll {
                handle_cmds(&root, &tx, &cmd_rx);
                thread::sleep(Duration::from_millis(100));
            }
            if !stop.load(Ordering::Relaxed) {
                let data = model::load_from_files(&root, wk_core::now());
                let _ = tx.send(SourceEvent::Snapshot(data));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    /// RF-25: the terminal app shows no banners, so it subscribes with
    /// `banners: false` and the agent never waits for its ack.
    #[test]
    fn the_subscribe_line_asks_for_no_banners() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        // A short /tmp root, so `agent.sock` fits `sun_path`.
        let root = PathBuf::from(format!("/tmp/wk-tui-sub-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let listener = UnixListener::bind(client::sock_path(&root)).unwrap();
        let sub = try_subscribe(&root);
        let (conn, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(conn).read_line(&mut line).unwrap();
        drop(sub);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(
            serde_json::from_str::<Value>(&line).unwrap(),
            json!({"op": "subscribe", "id": 1, "banners": false})
        );
    }
}
