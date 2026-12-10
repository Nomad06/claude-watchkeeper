//! Background agent subscription with seamless direct-file fallback & M7 action handlers.

use crate::model::{
    self, format_ymd, parse_config_list, parse_data_stats, parse_doctor, parse_history,
    parse_logbook_entries, parse_logbook_range, parse_problems, parse_sessions, parse_signals,
    parse_snapshot, parse_transcript_tail, shift_ymd, AppData, DataStatsItem, DoctorCheckItem,
    HistorySegmentItem, LinkCheck, LogbookDayItem, LogbookEntryItem, ProblemItem, SessionItem,
    SettingItem, SignalsItem, TranscriptTurnItem,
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
    /// The entries of `date` asked by `LoadToday`.
    TodayEntries {
        date: String,
        entries: Vec<LogbookEntryItem>,
    },
    /// The answer to `SearchLogbook { q, .. }`.
    LogbookFound {
        q: String,
        entries: Vec<LogbookEntryItem>,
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
    /// The answer to `CheckNewTab`.
    NewTabCheck {
        sid: String,
        ok: bool,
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
    /// Today's entries (`date`), for the palette, without changing the
    /// day the Logbook shows.
    LoadToday(String),
    /// `logbook_search` over the last `days` days (§3); the files with no agent.
    SearchLogbook {
        q: String,
        days: u64,
    },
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
    /// Would `ResumeInNewTab` work for `sid`? (`open_in_new_tab` with `check`.)
    CheckNewTab(String),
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
        Self::start_with_check(root, tx, model::real_link_check)
    }

    /// `start` with the webhook link check passed in (RF-31), so a test can
    /// pass one that starts no process (RF-1).
    pub fn start_with_check(root: PathBuf, tx: Sender<SourceEvent>, check: LinkCheck) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let (cmd_tx, cmd_rx) = mpsc::channel::<SourceCmd>();
        let stop_bg = Arc::clone(&stop);
        let root_bg = root.clone();
        let tx_bg = tx.clone();

        let handle = thread::spawn(move || run_loop(root_bg, tx_bg, cmd_rx, stop_bg, check));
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

/// One day's entries: the agent's `logbook`, else the files.
pub fn load_entries(root: &Path, date: &str) -> Vec<LogbookEntryItem> {
    client::request(
        root,
        &json!({"op": "logbook", "id": 23, "date": date}),
        AGENT_BUDGET,
    )
    .filter(|r| r.get("ok").and_then(Value::as_bool) == Some(true))
    .map_or_else(
        || parse_logbook_entries(&Value::Array(wk_core::logbook::entries(root, date))),
        |r| parse_logbook_entries(&r["entries"]),
    )
}

/// The agent's `logbook_search`; with no answer, the same wk_core search on
/// the files, counting back from `now` (the shared clock).
pub fn search_entries(root: &Path, q: &str, days: u64, now: i64) -> Vec<LogbookEntryItem> {
    let days = days.clamp(1, 366);
    client::request(
        root,
        &json!({"op": "logbook_search", "id": 24, "q": q, "days": days}),
        AGENT_BUDGET,
    )
    .filter(|r| r.get("ok").and_then(Value::as_bool) == Some(true))
    .map_or_else(
        || {
            let found = wk_core::logbook::search_last_days(root, now, days as i64, q);
            parse_logbook_entries(&Value::Array(found))
        },
        |r| parse_logbook_entries(&r["entries"]),
    )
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

fn push_snapshot(root: &Path, tx: &Sender<SourceEvent>, now: i64, check: LinkCheck) {
    if let Some(snap) = client::request(root, &json!({"op": "snapshot", "id": 2}), AGENT_BUDGET) {
        if snap.get("ok").and_then(Value::as_bool) == Some(true) {
            let _ = tx.send(SourceEvent::Snapshot(agent_snapshot(root, &snap)));
            return;
        }
    }
    let _ = tx.send(SourceEvent::Snapshot(model::load_from_files_with_check(
        root, now, check,
    )));
}

/// The agent's snapshot, its sessions with their status-line missions.
fn agent_snapshot(root: &Path, snap: &Value) -> AppData {
    let mut data = parse_snapshot(snap);
    model::fill_status_missions(root, &mut data.sessions);
    data
}

/// The agent's sessions, with the status-line mission from each session file
/// (RF-33): the agent's `mission` may be a guess that Slack never gets.
fn agent_sessions(root: &Path, v: &Value) -> Vec<SessionItem> {
    let mut list = parse_sessions(v);
    model::fill_status_missions(root, &mut list);
    list
}

// Toast words, as the Mac app says them (`Copy.swift`).
const AGENT_UNREACHABLE: &str = "Couldn't reach the watchkeeper agent";
const CHECKS_DONE: &str = "Checks done";
const CHECKS_FAILED: &str = "Couldn't run the checks";
const JUMP_DETACHED: &str = "No tmux client is attached";
const JUMP_GONE: &str = "That session is no longer open";
const JUMP_DENIED: &str = "Allow Automation in System Settings › Privacy & Security › Automation";
const JUMP_FAILED: &str = "Couldn't switch to the terminal";
const RESUME_TAB_RUNNING: &str = "That session is already running";
const RESUME_TAB_FAILED: &str = "Couldn't resume in a new tab";
const TEST_NO_LINK: &str = "Slack isn't set up: run install.sh --notifications";
const TEST_FAILED: &str = "Couldn't send the test";
const MUTE_FAILED: &str = "Couldn't change mute";
const PAUSE_FAILED: &str = "Couldn't pause pings";
const RESUME_FAILED: &str = "Couldn't resume pings";

/// What the agent said to one request.
enum Answer {
    Ok(Value),
    /// `ok: false`: its code, and its message when it sent one.
    Failed {
        code: String,
        message: Option<String>,
    },
    /// No agent, or no answer in time.
    None,
}

fn ask(root: &Path, req: &Value, budget: Duration) -> Answer {
    match client::request(root, req, budget) {
        Some(r) if r.get("ok").and_then(Value::as_bool) == Some(true) => Answer::Ok(r),
        Some(r) => Answer::Failed {
            code: r
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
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

fn execute_cmd(root: &Path, tx: &Sender<SourceEvent>, cmd: SourceCmd, check: LinkCheck) {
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
        SourceCmd::LoadToday(date) => {
            let entries = load_entries(root, &date);
            let _ = tx.send(SourceEvent::TodayEntries { date, entries });
        }
        SourceCmd::SearchLogbook { q, days } => {
            let entries = search_entries(root, &q, days, now);
            let _ = tx.send(SourceEvent::LogbookFound { q, entries });
        }
        SourceCmd::LoadSettings => {
            send_settings(root, tx);
            let _ = tx.send(SourceEvent::DataStats(load_data_stats(root)));
        }
        SourceCmd::RunDoctor => {
            match ask(root, &json!({"op": "doctor", "id": 32}), ACTION_BUDGET) {
                Answer::Ok(rep) => {
                    let (checked_at, checks) = parse_doctor(&rep);
                    let _ = tx.send(SourceEvent::Doctor { checked_at, checks });
                    let _ = tx.send(SourceEvent::DataStats(load_data_stats(root)));
                    send_settings(root, tx);
                    feedback(tx, CHECKS_DONE, false);
                }
                Answer::Failed { .. } => feedback(tx, CHECKS_FAILED, true),
                // Up but slow (the checks can take seconds), or not there.
                Answer::None if client::sock_path(root).exists() => {
                    feedback(tx, CHECKS_FAILED, true);
                }
                Answer::None => feedback(tx, AGENT_UNREACHABLE, true),
            }
        }
        SourceCmd::Refresh => {
            push_snapshot(root, tx, now, check);
        }
        SourceCmd::Jump { sid, attach } => {
            match ask(
                root,
                &json!({"op": "jump", "id": 40, "sid": sid}),
                ACTION_BUDGET,
            ) {
                Answer::Ok(rep) => {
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
                Answer::Failed { code, message } => {
                    let words = match code.as_str() {
                        "detached" => JUMP_DETACHED,
                        "gone" | "not_found" => JUMP_GONE,
                        "denied" => JUMP_DENIED,
                        _ => JUMP_FAILED,
                    };
                    feedback(tx, message.unwrap_or_else(|| words.into()), true);
                    return;
                }
                Answer::None => {}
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
                Answer::Ok(_) => {}
                Answer::Failed { message, .. } => {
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
            push_snapshot(root, tx, now, check);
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
                Answer::Ok(_) => {}
                Answer::Failed { message, .. } => {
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
            push_snapshot(root, tx, now, check);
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
        SourceCmd::ResumeInNewTab { sid, .. } => {
            let req = json!({"op": "open_in_new_tab", "id": 43, "sid": sid});
            match ask(root, &req, ACTION_BUDGET) {
                Answer::Ok(rep) => {
                    let method = rep.get("method").and_then(Value::as_str).unwrap_or("tab");
                    feedback(tx, format!("Opened in new {method}"), false);
                }
                Answer::Failed { code, .. } if code == "running" => {
                    feedback(tx, RESUME_TAB_RUNNING, true);
                }
                Answer::Failed { code, .. } if code == "not_found" => {
                    feedback(tx, JUMP_GONE, true);
                }
                Answer::Failed { .. } => feedback(tx, RESUME_TAB_FAILED, true),
                Answer::None => feedback(tx, AGENT_UNREACHABLE, true),
            }
        }
        SourceCmd::CheckNewTab(sid) => {
            let req = json!({"op": "open_in_new_tab", "id": 47, "sid": sid, "check": true});
            let ok = matches!(ask(root, &req, AGENT_BUDGET), Answer::Ok(_));
            let _ = tx.send(SourceEvent::NewTabCheck { sid, ok });
        }
        SourceCmd::TestNotify { channel } => {
            let req = json!({"op": "test_notify", "id": 44, "channel": channel});
            match ask(root, &req, ACTION_BUDGET) {
                Answer::Ok(_) => {
                    let sent = match channel.as_str() {
                        "slack" => "Slack test message sent",
                        _ if jump::Host::here().mac => "Mac test notification sent",
                        _ => "Desktop test notification sent",
                    };
                    feedback(tx, sent, false);
                    push_snapshot(root, tx, now, check);
                }
                Answer::Failed { code, .. } if code == "no_link" => {
                    feedback(tx, TEST_NO_LINK, true);
                }
                Answer::Failed { .. } => feedback(tx, TEST_FAILED, true),
                Answer::None => feedback(tx, AGENT_UNREACHABLE, true),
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
                    push_snapshot(root, tx, now, check);
                    feedback(tx, format!("Saved {key}"), false);
                } else {
                    let msg = rep
                        .get("message")
                        .and_then(Value::as_str)
                        .map_or_else(|| format!("Couldn't save {key}"), String::from);
                    let _ = tx.send(SourceEvent::ConfigError { key, message: msg });
                }
                return;
            }
            match settings::write(root, &key, &value) {
                Ok(_) => {
                    send_settings(root, tx);
                    push_snapshot(root, tx, now, check);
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
                    push_snapshot(root, tx, now, check);
                    feedback(tx, format!("Reset {key} to default"), false);
                } else {
                    let message = rep
                        .get("message")
                        .and_then(Value::as_str)
                        .map_or_else(|| format!("Couldn't reset {key}"), String::from);
                    let _ = tx.send(SourceEvent::ConfigError { key, message });
                }
                return;
            }
            if let Some(st) = settings::find(&key) {
                match settings::write(root, &key, st.default) {
                    Ok(_) => {
                        send_settings(root, tx);
                        push_snapshot(root, tx, now, check);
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

fn handle_cmds(
    root: &Path,
    tx: &Sender<SourceEvent>,
    cmd_rx: &Receiver<SourceCmd>,
    check: LinkCheck,
) {
    while let Ok(cmd) = cmd_rx.try_recv() {
        execute_cmd(root, tx, cmd, check);
    }
}

fn run_loop(
    root: PathBuf,
    tx: Sender<SourceEvent>,
    cmd_rx: Receiver<SourceCmd>,
    stop: Arc<AtomicBool>,
    check: LinkCheck,
) {
    let now = wk_core::now();
    if let Some(snap) = client::request(&root, &json!({"op": "snapshot", "id": 1}), AGENT_BUDGET) {
        if snap.get("ok").and_then(Value::as_bool) == Some(true) {
            let _ = tx.send(SourceEvent::Connected(true));
            let _ = tx.send(SourceEvent::Snapshot(agent_snapshot(&root, &snap)));
        } else {
            let _ = tx.send(SourceEvent::Connected(false));
            let _ = tx.send(SourceEvent::Snapshot(model::load_from_files_with_check(
                &root, now, check,
            )));
        }
    } else {
        let _ = tx.send(SourceEvent::Connected(false));
        let _ = tx.send(SourceEvent::Snapshot(model::load_from_files_with_check(
            &root, now, check,
        )));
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
        handle_cmds(&root, &tx, &cmd_rx, check);

        if let Some((mut reader, _writer)) = try_subscribe(&root) {
            let _ = tx.send(SourceEvent::Connected(true));
            let mut line = String::new();
            while !stop.load(Ordering::Relaxed) {
                handle_cmds(&root, &tx, &cmd_rx, check);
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
                                    let _ = tx.send(SourceEvent::Sessions(agent_sessions(
                                        &root,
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
                handle_cmds(&root, &tx, &cmd_rx, check);
                thread::sleep(Duration::from_millis(100));
            }
            if !stop.load(Ordering::Relaxed) {
                let data = model::load_from_files_with_check(&root, wk_core::now(), check);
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

    fn events_of(root: &Path, cmd: SourceCmd) -> Vec<SourceEvent> {
        let (tx, rx) = mpsc::channel();
        execute_cmd(root, &tx, cmd, crate::model::real_link_check);
        drop(tx);
        rx.into_iter().collect()
    }

    fn feedback_of(evs: &[SourceEvent]) -> Option<(String, bool)> {
        evs.iter().find_map(|e| match e {
            SourceEvent::ActionFeedback { message, is_error } => Some((message.clone(), *is_error)),
            _ => None,
        })
    }

    /// I4: `/` asks the agent's `logbook_search` for the configured days;
    /// with no agent it reads the files through the same wk_core search.
    #[test]
    fn search_asks_the_agent_then_the_files() {
        let t = crate::testutil::TempRoot::new();
        let found = |root: &Path| {
            events_of(
                root,
                SourceCmd::SearchLogbook {
                    q: "bill".into(),
                    days: 14,
                },
            )
            .into_iter()
            .find_map(|e| match e {
                SourceEvent::LogbookFound { q, entries } => {
                    Some((q, entries.into_iter().map(|e| e.sid).collect::<Vec<_>>()))
                }
                _ => None,
            })
        };
        let agent = crate::testutil::FakeAgent::start(t.path(), |req| {
            Some(json!({"id": req["id"], "ok": true, "entries": [
                {"sid": "from-agent", "folder": "billing", "cwd": "/x/billing",
                 "state": "done", "reason": "ended", "ended_at": 100,
                 "resume_cmd": "claude -r from-agent"}
            ]}))
        });
        assert_eq!(
            found(t.path()),
            Some(("bill".into(), vec!["from-agent".into()]))
        );
        let req = &agent.requests()[0];
        assert_eq!(
            (&req["op"], &req["q"], &req["days"]),
            (&json!("logbook_search"), &json!("bill"), &json!(14))
        );
        drop(agent);
        let _ = std::fs::remove_file(client::sock_path(t.path()));

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        let day = wk_core::localtime::local_day(now);
        t.put(
            &format!("logbook/data/{day}/from-file.json"),
            r#"{"session_id":"from-file","cwd":"/x/billing","folder":"billing","state":"done","ended_at":5}"#,
        );
        assert_eq!(
            found(t.path()),
            Some(("bill".into(), vec!["from-file".into()]))
        );
    }

    /// m-4: the file search counts days back from the shared clock it is
    /// given (`wk_core::now()`, so `WATCHKEEPER_NOW`), not the wall clock.
    #[test]
    fn the_file_search_uses_the_clock_it_is_given() {
        let t = crate::testutil::TempRoot::new();
        let frozen = 1_700_000_000; // November 2023, far from the wall clock
        let day = wk_core::localtime::local_day(frozen);
        t.put(
            &format!("logbook/data/{day}/frozen.json"),
            r#"{"session_id":"frozen","cwd":"/x/billing","folder":"billing","state":"done","ended_at":5}"#,
        );
        let sids: Vec<String> = search_entries(t.path(), "bill", 14, frozen)
            .into_iter()
            .map(|e| e.sid)
            .collect();
        assert_eq!(sids, vec!["frozen".to_string()]);
    }

    /// I3: the new-tab check asks `open_in_new_tab` with `check: true` (it
    /// runs nothing) and passes on whether it would work.
    #[test]
    fn the_new_tab_check_runs_nothing() {
        let t = crate::testutil::TempRoot::new();
        let agent = crate::testutil::FakeAgent::start(t.path(), |req| {
            let ok = req["sid"] == "s-ok";
            Some(if ok {
                json!({"id": req["id"], "ok": true, "method": "tmux"})
            } else {
                json!({"id": req["id"], "ok": false, "error": "unsupported"})
            })
        });
        let check = |sid: &str| {
            events_of(t.path(), SourceCmd::CheckNewTab(sid.into()))
                .into_iter()
                .find_map(|e| match e {
                    SourceEvent::NewTabCheck { sid, ok } => Some((sid, ok)),
                    _ => None,
                })
        };
        assert_eq!(check("s-ok"), Some(("s-ok".into(), true)));
        assert_eq!(check("s-no"), Some(("s-no".into(), false)));
        for r in agent.requests() {
            assert_eq!(r["op"], "open_in_new_tab");
            assert_eq!(r["check"], true, "{r}");
        }
        drop(agent);
        let _ = std::fs::remove_file(client::sock_path(t.path()));
        assert_eq!(check("s-ok"), Some(("s-ok".into(), false)));
    }

    /// M2: an agent's error code reads as plain words, its message is kept,
    /// and a doctor that doesn't answer isn't blamed on a stopped agent.
    #[test]
    fn errors_read_as_plain_words() {
        let t = crate::testutil::TempRoot::new();
        let code = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let c = std::sync::Arc::clone(&code);
        let _agent = crate::testutil::FakeAgent::start(t.path(), move |req| {
            let code = c.lock().unwrap().clone();
            match (req["op"].as_str(), code.as_str()) {
                (Some("doctor"), "silent") => None,
                (Some("config_reset"), _) => Some(
                    json!({"id": req["id"], "ok": false, "error": "invalid", "message": "can't write the config"}),
                ),
                (Some(_), "") => None,
                _ => Some(json!({"id": req["id"], "ok": false, "error": code})),
            }
        });
        let said = |err: &str, cmd: SourceCmd| {
            *code.lock().unwrap() = err.to_string();
            feedback_of(&events_of(t.path(), cmd))
        };
        let jump = || SourceCmd::Jump {
            sid: "s1".into(),
            attach: None,
        };
        let tab = || SourceCmd::ResumeInNewTab {
            sid: "s1".into(),
            resume_cmd: String::new(),
        };
        let test = || SourceCmd::TestNotify {
            channel: "slack".into(),
        };
        let cases = [
            ("detached", jump(), "No tmux client is attached"),
            ("gone", jump(), "That session is no longer open"),
            (
                "denied",
                jump(),
                "Allow Automation in System Settings › Privacy & Security › Automation",
            ),
            ("failed", jump(), "Couldn't switch to the terminal"),
            ("running", tab(), "That session is already running"),
            ("unsupported", tab(), "Couldn't resume in a new tab"),
            (
                "no_link",
                test(),
                "Slack isn't set up: run install.sh --notifications",
            ),
            ("failed", test(), "Couldn't send the test"),
            ("failed", SourceCmd::RunDoctor, "Couldn't run the checks"),
            ("silent", SourceCmd::RunDoctor, "Couldn't run the checks"),
        ];
        for (err, cmd, words) in cases {
            assert_eq!(
                said(err, cmd.clone()),
                Some((words.to_string(), true)),
                "{err} {cmd:?}"
            );
        }
        *code.lock().unwrap() = "x".into();
        let evs = events_of(
            t.path(),
            SourceCmd::ConfigReset {
                key: "notify".into(),
            },
        );
        assert!(
            evs.iter()
                .any(|e| matches!(e, SourceEvent::ConfigError { key, message }
                if key == "notify" && message == "can't write the config")),
            "{evs:?}"
        );
    }

    /// M2: with no agent at all, the doctor says it couldn't reach it.
    #[test]
    fn a_doctor_without_an_agent_says_so() {
        let t = crate::testutil::TempRoot::new();
        assert_eq!(
            feedback_of(&events_of(t.path(), SourceCmd::RunDoctor)),
            Some(("Couldn't reach the watchkeeper agent".to_string(), true))
        );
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

    /// RF-33: sessions from the agent carry the session file's status-line
    /// mission for the Slack preview, since the agent's `mission` may be a
    /// guess; the list keeps the agent's.
    #[test]
    fn agent_sessions_carry_the_status_line_mission() {
        let t = crate::testutil::TempRoot::new();
        t.put(
            "sessions/s-guess.json",
            r#"{"session_id":"s-guess","mission_guess":"fix the login page"}"#,
        );
        t.put(
            "sessions/s-set.json",
            r#"{"session_id":"s-set","mission":"ship the login fix"}"#,
        );
        let session = |sid: &str, mission: &str| {
            json!({"sid": sid, "folder": "app", "cwd": "/x/app", "group": 1,
                   "state": "needs-you", "reason": "question", "mission": mission})
        };
        let sessions = json!([
            session("s-guess", "fix the login page"),
            session("s-set", "ship the login fix"),
            session("../s-set", "ship the login fix"),
        ]);
        let snap = sessions.clone();
        let _agent = crate::testutil::FakeAgent::start(t.path(), move |req| {
            Some(json!({"id": req["id"], "ok": true, "sessions": snap,
                        "signals": {}, "problems": []}))
        });
        let (tx, rx) = mpsc::channel();
        push_snapshot(t.path(), &tx, 0, crate::model::real_link_check);
        drop(tx);
        let data = rx
            .into_iter()
            .find_map(|e| match e {
                SourceEvent::Snapshot(d) => Some(d),
                _ => None,
            })
            .unwrap();
        let check = |list: &[crate::model::SessionItem]| {
            let m = |sid: &str| {
                let s = list.iter().find(|s| s.sid == sid).unwrap();
                (s.mission.clone(), s.status_mission.clone())
            };
            assert_eq!(m("s-guess"), ("fix the login page".into(), None));
            assert_eq!(
                m("s-set"),
                (
                    "ship the login fix".into(),
                    Some("ship the login fix".into())
                )
            );
            assert_eq!(m("../s-set").1, None, "not a session file name");
        };
        check(&data.sessions);
        // The agent's `sessions` events go the same way.
        check(&agent_sessions(t.path(), &sessions));
    }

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
