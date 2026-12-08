//! Background agent subscription with seamless direct-file fallback & M7 action handlers.

use crate::model::{
    self, format_ymd, parse_config_list, parse_data_stats, parse_doctor, parse_history,
    parse_logbook_entries, parse_logbook_range, parse_problems, parse_sessions, parse_signals,
    parse_snapshot, parse_transcript_tail, shift_ymd, AppData, DataStatsItem, DoctorCheckItem,
    HistorySegmentItem, LogbookDayItem, LogbookEntryItem, ProblemItem, SessionItem, SettingItem,
    SignalsItem, TranscriptTurnItem,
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
use wk_core::{client, config::Config, jump, paths, proc, settings};

const AGENT_BUDGET: Duration = Duration::from_millis(300);
const ACTION_BUDGET: Duration = Duration::from_secs(5);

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
    Settings(Vec<SettingItem>),
    /// Whether `<root>/config` exists (Settings `o`).
    ConfigFile(bool),
    Doctor {
        checked_at: i64,
        checks: Vec<DoctorCheckItem>,
    },
    DataStats(DataStatsItem),
    ActionFeedback {
        message: String,
        is_error: bool,
    },
    ConfigError {
        key: String,
        message: String,
    },
    /// Copy `text` on the UI thread (the event loop owns the clipboard and
    /// the terminal), then say "Copied {label}".
    Copy {
        label: String,
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceCmd {
    LoadDetail(String),
    LoadPreview(String),
    LoadLogbook(String),
    LoadSettings,
    RunDoctor,
    Refresh,
    /// Focus `sid`'s terminal; with no agent to answer, copy `attach`.
    Jump {
        sid: String,
        attach: Option<String>,
    },
    ToggleMute {
        sid: String,
        on: bool,
    },
    TogglePause {
        pause: bool,
    },
    ResumeInNewTab {
        sid: String,
        resume_cmd: String,
    },
    TestNotify {
        channel: String,
    },
    ConfigSet {
        key: String,
        value: String,
    },
    ConfigReset {
        key: String,
    },
    OpenFile(String),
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
            let (days_kept, after_min) = model::logbook_numbers(&Config::load(root));
            return (entries, range, path, days_kept, after_min);
        }
    }
    model::load_logbook_from_files(root, date, now, tz_offset)
}

pub fn load_settings(root: &Path) -> Vec<SettingItem> {
    if let Some(rep) = client::request(root, &json!({"op": "config_list", "id": 30}), AGENT_BUDGET)
    {
        if rep.get("ok").and_then(Value::as_bool) == Some(true) {
            return parse_config_list(&rep);
        }
    }
    model::load_settings_from_files(root)
}

/// The settings, and whether the config file they come from exists.
fn send_settings(root: &Path, tx: &Sender<SourceEvent>) {
    let _ = tx.send(SourceEvent::Settings(load_settings(root)));
    let _ = tx.send(SourceEvent::ConfigFile(root.join("config").is_file()));
}

pub fn load_data_stats(root: &Path) -> DataStatsItem {
    let mut stats = client::request(root, &json!({"op": "data_stats", "id": 31}), AGENT_BUDGET)
        .filter(|r| r.get("ok").and_then(Value::as_bool) == Some(true))
        .map_or_else(
            || model::load_data_stats_from_files(root),
            |r| parse_data_stats(&r),
        );
    stats.days_logged = wk_core::logbook::days(root).len() as u64;
    stats
}

fn push_snapshot(root: &Path, tx: &Sender<SourceEvent>, now: i64) {
    if let Some(snap) = client::request(root, &json!({"op": "snapshot", "id": 2}), AGENT_BUDGET) {
        if snap.get("ok").and_then(Value::as_bool) == Some(true) {
            let _ = tx.send(SourceEvent::Snapshot(parse_snapshot(&snap)));
            return;
        }
    }
    let _ = tx.send(SourceEvent::Snapshot(model::load_from_files(root, now)));
}

// Toast words, as the Mac app says them (`Copy.swift`).
const AGENT_UNREACHABLE: &str = "Couldn't reach the watchkeeper agent";
const MUTE_FAILED: &str = "Couldn't change mute";
const PAUSE_FAILED: &str = "Couldn't pause pings";
const RESUME_FAILED: &str = "Couldn't resume pings";

/// What the agent said to one request.
enum Answer {
    Ok,
    /// `ok: false`, with its message when it sent one.
    Failed {
        message: Option<String>,
    },
    /// No agent, or no answer in time.
    None,
}

fn ask(root: &Path, req: &Value, budget: Duration) -> Answer {
    match client::request(root, req, budget) {
        Some(r) if r.get("ok").and_then(Value::as_bool) == Some(true) => Answer::Ok,
        Some(r) => Answer::Failed {
            message: r
                .get("message")
                .and_then(Value::as_str)
                .filter(|m| !m.is_empty())
                .map(String::from),
        },
        None => Answer::None,
    }
}

fn feedback(tx: &Sender<SourceEvent>, message: impl Into<String>, is_error: bool) {
    let _ = tx.send(SourceEvent::ActionFeedback {
        message: message.into(),
        is_error,
    });
}

fn execute_cmd(root: &Path, tx: &Sender<SourceEvent>, cmd: SourceCmd) {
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
            let (entries, range, path, days_kept, after_min) = load_logbook(root, &date, now, None);
            let _ = tx.send(SourceEvent::Logbook {
                date,
                entries,
                range,
                path,
                days_kept,
                after_min,
            });
        }
        SourceCmd::LoadSettings => {
            send_settings(root, tx);
            let _ = tx.send(SourceEvent::DataStats(load_data_stats(root)));
        }
        SourceCmd::RunDoctor => {
            if let Some(rep) =
                client::request(root, &json!({"op": "doctor", "id": 32}), ACTION_BUDGET)
            {
                if rep.get("ok").and_then(Value::as_bool) == Some(true) {
                    let (checked_at, checks) = parse_doctor(&rep);
                    let _ = tx.send(SourceEvent::Doctor { checked_at, checks });
                    let _ = tx.send(SourceEvent::DataStats(load_data_stats(root)));
                    send_settings(root, tx);
                    feedback(tx, "Doctor checks updated", false);
                    return;
                }
            }
            feedback(
                tx,
                "Run `watchkeeper doctor` in shell (agent stopped)",
                false,
            );
        }
        SourceCmd::Refresh => {
            push_snapshot(root, tx, now);
        }
        SourceCmd::Jump { sid, attach } => {
            if let Some(rep) = client::request(
                root,
                &json!({"op": "jump", "id": 40, "sid": sid}),
                ACTION_BUDGET,
            ) {
                if rep.get("ok").and_then(Value::as_bool) == Some(true) {
                    let app = rep.get("app").and_then(Value::as_str).unwrap_or("terminal");
                    let copied = rep.get("copied").and_then(Value::as_bool).unwrap_or(false);
                    let msg = if copied {
                        format!("Opened {app}; attach command copied")
                    } else {
                        format!("Jumped to {app}")
                    };
                    feedback(tx, msg, false);
                    return;
                }
                let err = rep
                    .get("message")
                    .or_else(|| rep.get("error"))
                    .and_then(Value::as_str)
                    .unwrap_or("Couldn't jump");
                feedback(tx, err, true);
                return;
            }
            // No agent to answer: copy the attach command, on the UI thread.
            match attach {
                Some(text) => {
                    let _ = tx.send(SourceEvent::Copy {
                        label: "attach command".into(),
                        text,
                    });
                }
                None => feedback(tx, AGENT_UNREACHABLE, true),
            }
        }
        SourceCmd::ToggleMute { sid, on } => {
            let req = json!({"op": "mute", "id": 41, "sid": sid, "on": on});
            match ask(root, &req, AGENT_BUDGET) {
                Answer::Ok => {}
                Answer::Failed { message } => {
                    feedback(tx, message.unwrap_or_else(|| MUTE_FAILED.into()), true);
                    return;
                }
                // No agent: the mute file, as the agent writes it.
                Answer::None => {
                    let mp = paths::mute_path(root, &sid);
                    let res = if on {
                        mp.parent()
                            .map_or(Ok(()), std::fs::create_dir_all)
                            .and_then(|()| std::fs::write(&mp, b""))
                    } else {
                        match std::fs::remove_file(&mp) {
                            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                            _ => Ok(()),
                        }
                    };
                    if res.is_err() {
                        feedback(tx, MUTE_FAILED, true);
                        return;
                    }
                }
            }
            push_snapshot(root, tx, now);
            feedback(
                tx,
                if on {
                    "Session muted"
                } else {
                    "Session unmuted"
                },
                false,
            );
        }
        SourceCmd::TogglePause { pause } => {
            let req = if pause {
                json!({"op": "pause", "id": 42, "minutes": 60})
            } else {
                json!({"op": "resume", "id": 42})
            };
            let failed = if pause { PAUSE_FAILED } else { RESUME_FAILED };
            match ask(root, &req, AGENT_BUDGET) {
                Answer::Ok => {}
                Answer::Failed { message } => {
                    feedback(tx, message.unwrap_or_else(|| failed.into()), true);
                    return;
                }
                // No agent: `state/pause_until`, as the agent writes it.
                Answer::None => {
                    let p = root.join("state/pause_until");
                    let res = if pause {
                        let until = now + 3600;
                        p.parent()
                            .map_or(Ok(()), std::fs::create_dir_all)
                            .and_then(|()| std::fs::write(&p, format!("{until}\n")))
                    } else {
                        match std::fs::remove_file(&p) {
                            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                            _ => Ok(()),
                        }
                    };
                    if res.is_err() {
                        feedback(tx, failed, true);
                        return;
                    }
                }
            }
            push_snapshot(root, tx, now);
            feedback(
                tx,
                if pause {
                    "Paused pings for 1 hour"
                } else {
                    "Resumed pings"
                },
                false,
            );
        }
        SourceCmd::ResumeInNewTab { sid, resume_cmd } => {
            if let Some(rep) = client::request(
                root,
                &json!({"op": "open_in_new_tab", "id": 43, "sid": sid}),
                ACTION_BUDGET,
            ) {
                if rep.get("ok").and_then(Value::as_bool) == Some(true) {
                    let method = rep.get("method").and_then(Value::as_str).unwrap_or("tab");
                    feedback(tx, format!("Opened in new {method}"), false);
                    return;
                }
            }
            let _ = resume_cmd;
            feedback(tx, "Couldn't resume in a new tab", true);
        }
        SourceCmd::TestNotify { channel } => {
            if let Some(rep) = client::request(
                root,
                &json!({"op": "test_notify", "id": 44, "channel": channel}),
                ACTION_BUDGET,
            ) {
                if rep.get("ok").and_then(Value::as_bool) == Some(true) {
                    feedback(tx, format!("Sent {channel} test notification"), false);
                    push_snapshot(root, tx, now);
                } else {
                    let err = rep
                        .get("message")
                        .or_else(|| rep.get("error"))
                        .and_then(Value::as_str)
                        .unwrap_or("Test notification failed");
                    feedback(tx, err, true);
                }
            } else {
                feedback(tx, "Agent not running; couldn't send test", true);
            }
        }
        SourceCmd::ConfigSet { key, value } => {
            let reply = client::request(
                root,
                &json!({"op": "config_set", "id": 45, "key": key, "value": value}),
                AGENT_BUDGET,
            );
            if let Some(rep) = reply {
                if rep.get("ok").and_then(Value::as_bool) == Some(true) {
                    send_settings(root, tx);
                    push_snapshot(root, tx, now);
                    feedback(tx, format!("Saved {key}"), false);
                } else {
                    let msg = rep
                        .get("message")
                        .or_else(|| rep.get("error"))
                        .and_then(Value::as_str)
                        .unwrap_or("Invalid setting value")
                        .to_string();
                    let _ = tx.send(SourceEvent::ConfigError { key, message: msg });
                }
                return;
            }
            match settings::write(root, &key, &value) {
                Ok(_) => {
                    send_settings(root, tx);
                    push_snapshot(root, tx, now);
                    feedback(tx, format!("Saved {key}"), false);
                }
                Err(msg) => {
                    let _ = tx.send(SourceEvent::ConfigError { key, message: msg });
                }
            }
        }
        SourceCmd::ConfigReset { key } => {
            let reply = client::request(
                root,
                &json!({"op": "config_reset", "id": 46, "key": key}),
                AGENT_BUDGET,
            );
            if let Some(rep) = reply {
                if rep.get("ok").and_then(Value::as_bool) == Some(true) {
                    send_settings(root, tx);
                    push_snapshot(root, tx, now);
                    feedback(tx, format!("Reset {key} to default"), false);
                } else {
                    feedback(tx, format!("Couldn't reset {key}"), true);
                }
                return;
            }
            if let Some(st) = settings::find(&key) {
                match settings::write(root, &key, st.default) {
                    Ok(_) => {
                        send_settings(root, tx);
                        push_snapshot(root, tx, now);
                        feedback(tx, format!("Reset {key} to default"), false);
                    }
                    Err(msg) => feedback(tx, msg, true),
                }
            }
        }
        SourceCmd::OpenFile(path) => {
            let host = jump::Host::here();
            let opener = if host.mac { "open" } else { "xdg-open" };
            let ok = proc::run_spec(
                &proc::Spec {
                    program: opener,
                    args: &[&path],
                    stdin: None,
                    cwd: None,
                    env: &[],
                    quiet: true,
                },
                Duration::from_secs(2),
            )
            .is_ok();
            let home = std::env::var("HOME").ok();
            let (message, is_error) = open_file_feedback(&path, ok, home.as_deref());
            feedback(tx, message, is_error);
        }
    }
}

/// The toast after opening a file, with the path the short way (rule 10).
fn open_file_feedback(path: &str, ok: bool, home: Option<&str>) -> (String, bool) {
    let shown = crate::model::display_dir(path, home);
    if ok {
        (format!("Opened {shown}"), false)
    } else {
        (format!("Couldn't open {shown}"), true)
    }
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
        execute_cmd(root, tx, cmd);
    }
}

fn run_loop(
    root: PathBuf,
    tx: Sender<SourceEvent>,
    cmd_rx: Receiver<SourceCmd>,
    stop: Arc<AtomicBool>,
) {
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
    send_settings(&root, &tx);
    let _ = tx.send(SourceEvent::DataStats(load_data_stats(&root)));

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

    /// Rule 10: the toast after `o open file` names the file the short way.
    #[test]
    fn open_file_feedback_never_shows_the_full_path() {
        let home = Some("/home/you");
        let path = "/home/you/.config/wk/logbook/2026-12-04.md";
        assert_eq!(
            open_file_feedback(path, true, home),
            (
                "Opened ~/.config/wk/logbook/2026-12-04.md".to_string(),
                false
            )
        );
        assert_eq!(
            open_file_feedback("/srv/wk/config", false, home),
            ("Couldn't open …/config".to_string(), true)
        );
    }

    /// RF-25: the terminal app shows no banners, so it subscribes with
    /// `banners: false` and the agent never waits for its ack.
    fn events_of(root: &Path, cmd: SourceCmd) -> Vec<SourceEvent> {
        let (tx, rx) = mpsc::channel();
        execute_cmd(root, &tx, cmd);
        drop(tx);
        rx.into_iter().collect()
    }

    fn feedback_of(evs: &[SourceEvent]) -> Option<(String, bool)> {
        evs.iter().find_map(|e| match e {
            SourceEvent::ActionFeedback { message, is_error } => Some((message.clone(), *is_error)),
            _ => None,
        })
    }

    /// M3: with no agent to answer, a jump asks the UI thread to copy the
    /// attach command (it never touches the clipboard here), and a new tab
    /// copies nothing behind the user's back.
    #[test]
    fn no_answer_copies_through_the_ui_thread() {
        let t = crate::testutil::TempRoot::new();
        let evs = events_of(
            t.path(),
            SourceCmd::Jump {
                sid: "s1".into(),
                attach: Some("claude attach 7c2e".into()),
            },
        );
        assert!(
            evs.iter()
                .any(|e| matches!(e, SourceEvent::Copy { label, text }
                if label == "attach command" && text == "claude attach 7c2e")),
            "{evs:?}"
        );
        assert!(feedback_of(&evs).is_none(), "{evs:?}");
        let evs = events_of(
            t.path(),
            SourceCmd::ResumeInNewTab {
                sid: "s1".into(),
                resume_cmd: "cd x && claude -r s1".into(),
            },
        );
        assert!(
            !evs.iter().any(|e| matches!(e, SourceEvent::Copy { .. })),
            "{evs:?}"
        );
        assert!(feedback_of(&evs).is_some_and(|(_, err)| err), "{evs:?}");
    }

    /// M4: the files are written only when the agent didn't answer; an
    /// `ok:false` answer is shown, and nothing is written behind its back.
    #[test]
    fn mute_and_pause_fall_back_only_without_an_answer() {
        let t = crate::testutil::TempRoot::new();
        let agent = crate::testutil::FakeAgent::start(t.path(), |req| match req["op"].as_str() {
            Some("mute" | "pause" | "resume") => {
                Some(json!({"id": req["id"], "ok": false, "error": "failed"}))
            }
            _ => None,
        });
        let mute = events_of(
            t.path(),
            SourceCmd::ToggleMute {
                sid: "s1".into(),
                on: true,
            },
        );
        assert!(!paths::mute_path(t.path(), "s1").exists());
        assert!(feedback_of(&mute).is_some_and(|(_, err)| err), "{mute:?}");
        let pause = events_of(t.path(), SourceCmd::TogglePause { pause: true });
        assert!(!t.path().join("state/pause_until").exists());
        assert!(feedback_of(&pause).is_some_and(|(_, err)| err), "{pause:?}");
        assert_eq!(agent.ops(), ["mute", "pause"]);
        drop(agent);
        // No agent: the files, as the agent writes them.
        let _ = std::fs::remove_file(client::sock_path(t.path()));
        let mute = events_of(
            t.path(),
            SourceCmd::ToggleMute {
                sid: "s1".into(),
                on: true,
            },
        );
        assert!(paths::mute_path(t.path(), "s1").exists());
        assert_eq!(feedback_of(&mute), Some(("Session muted".into(), false)));
    }

    /// M7: loading the settings says whether the config file exists, from
    /// the source's own root.
    #[test]
    fn settings_load_says_whether_the_config_file_exists() {
        let t = crate::testutil::TempRoot::new();
        let exists = |evs: Vec<SourceEvent>| {
            evs.iter().find_map(|e| match e {
                SourceEvent::ConfigFile(b) => Some(*b),
                _ => None,
            })
        };
        assert_eq!(
            exists(events_of(t.path(), SourceCmd::LoadSettings)),
            Some(false)
        );
        t.put("config", "notify=desktop\n");
        assert_eq!(
            exists(events_of(t.path(), SourceCmd::LoadSettings)),
            Some(true)
        );
    }

    /// I10: the logbook row counts days, with the agent and without it.
    #[test]
    fn data_stats_count_logbook_days() {
        let t = crate::testutil::TempRoot::new();
        for (day, sid) in [
            ("2026-12-03", "a"),
            ("2026-12-03", "b"),
            ("2026-12-04", "c"),
        ] {
            t.put(&format!("logbook/data/{day}/{sid}.json"), "{}");
            t.put(&format!("logbook/{day}.md"), "# day\n");
        }
        let stats = load_data_stats(t.path());
        assert_eq!(stats.days_logged, 2);
        assert_eq!(
            stats
                .folders
                .iter()
                .find(|f| f.name == "logbook")
                .unwrap()
                .files,
            5
        );
    }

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
