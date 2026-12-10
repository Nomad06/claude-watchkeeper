//! `claude agents` on demand (Decision 15, ruling R2-10): the poller thread,
//! when the next poll may run, and the `state` events a poll reveals.

use super::{Msg, STACK};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::io::BufRead;
use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};
use wk_core::sessions::State;
use wk_core::{agents, events, localtime, logbook};

/// Polls at most this often.
const EVERY: Duration = Duration::from_secs(30);
/// A `snapshot` keeps polls going this long.
const SNAPSHOT_WINDOW: Duration = Duration::from_secs(60);
/// A change to a live session file keeps polls going this long.
const CHANGE_WINDOW: Duration = Duration::from_secs(3600);

/// The poller: one `claude agents --json` per message, its result posted back.
pub(crate) fn spawn(tx: Sender<Msg>) -> std::io::Result<Sender<()>> {
    let (ptx, prx) = mpsc::channel::<()>();
    std::thread::Builder::new()
        .name("poller".into())
        .stack_size(STACK)
        .spawn(move || {
            for () in prx {
                let claude = crate::status_cmd::claude_program();
                let r = agents::fetch(&claude, agents::TIMEOUT);
                if tx.send(Msg::Polled(r)).is_err() {
                    return;
                }
            }
        })?;
    Ok(ptx)
}

/// What asks for a poll.
pub(crate) struct Demand {
    /// Some session file isn't `ended`.
    pub live: bool,
    pub subscribed: bool,
    pub snapshot_at: Option<Instant>,
    /// The last change to a session file that isn't `ended`.
    pub changed_at: Option<Instant>,
}

/// When the next poll may run: only while some session isn't ended AND (a
/// client is subscribed, or a snapshot came in the last 60 s, or a live
/// session file changed in the last 60 minutes), and 30 s after the last.
/// `None` when nothing asks for one. (`refresh` is the exception, handled
/// by the loop.)
pub(crate) fn due(d: &Demand, last: Option<Instant>, now: Instant) -> Option<Instant> {
    let within =
        |t: Option<Instant>, w: Duration| t.is_some_and(|t| now.saturating_duration_since(t) < w);
    let asked = d.subscribed
        || within(d.snapshot_at, SNAPSHOT_WINDOW)
        || within(d.changed_at, CHANGE_WINDOW);
    (d.live && asked).then(|| last.map_or(now, |t| t + EVERY))
}

fn today_file(root: &Path, now: i64) -> std::path::PathBuf {
    let tm = super::core::local(now);
    root.join(format!("events/{}.jsonl", localtime::ymd(&tm)))
}

/// The latest `state` per sid in today's events (the hook's and ours).
fn last_states(root: &Path, now: i64) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Ok(f) = std::fs::File::open(today_file(root, now)) else {
        return out;
    };
    for line in std::io::BufReader::new(f).lines().map_while(Result::ok) {
        if !line.contains("\"state\"") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if v.get("kind").and_then(Value::as_str) != Some("state") {
            continue;
        }
        if let (Some(sid), Some(state)) = (
            v.get("sid").and_then(Value::as_str),
            v.get("state").and_then(Value::as_str),
        ) {
            out.insert(sid.to_string(), state.to_string());
        }
    }
    out
}

/// After a poll: a `state` event for each session the merged list shows as
/// `working` or `idle` where today's events last said otherwise. The hook
/// logs the other states. Returns how many were written.
pub(crate) fn log_states(root: &Path, now: i64, list: &[(&str, State)]) -> usize {
    let mut last = last_states(root, now);
    let mut n = 0;
    for &(sid, state) in list {
        if !matches!(state, State::Working | State::Idle) || !logbook::safe_id(sid) {
            continue;
        }
        let word = state.word();
        if last.get(sid).map(String::as_str) == Some(word) {
            continue;
        }
        let mut f = Map::new();
        f.insert("sid".into(), sid.into());
        f.insert("state".into(), word.into());
        f.insert("reason".into(), "".into());
        if events::append(root, now, "state", f).is_ok() {
            last.insert(sid.to_string(), word.to_string());
            n += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demand(live: bool, subscribed: bool) -> Demand {
        Demand {
            live,
            subscribed,
            snapshot_at: None,
            changed_at: None,
        }
    }

    #[test]
    fn polls_only_while_live_and_asked() {
        let now = Instant::now();
        let s = Duration::from_secs;
        assert_eq!(due(&demand(true, true), None, now), Some(now));
        assert_eq!(
            due(&demand(true, true), Some(now - s(10)), now),
            Some(now + s(20))
        );
        // Every session ended: nothing asks, not even a subscriber.
        assert_eq!(due(&demand(false, true), None, now), None);
        // Live, but nobody asks.
        assert_eq!(due(&demand(true, false), None, now), None);
        let mut d = demand(true, false);
        d.snapshot_at = Some(now - s(59));
        assert_eq!(due(&d, None, now), Some(now));
        d.snapshot_at = Some(now - s(61));
        assert_eq!(due(&d, None, now), None);
        d.changed_at = Some(now - s(3599));
        assert_eq!(due(&d, None, now), Some(now));
        d.changed_at = Some(now - s(3601));
        assert_eq!(due(&d, None, now), None);
    }

    #[test]
    fn state_events_only_for_working_and_idle_changes() {
        let d = std::env::temp_dir().join(format!("wk-poll-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let now = 1_764_847_920;
        let hook = |sid: &str, state: &str| {
            let mut f = Map::new();
            f.insert("sid".into(), sid.into());
            f.insert("state".into(), state.into());
            f.insert("reason".into(), "question".into());
            events::append(&d, now - 60, "state", f).unwrap();
        };
        hook("a", "needs-you");
        hook("b", "working");
        let list = [
            ("a", State::Working),
            ("b", State::Working),
            ("c", State::Idle),
            ("d", State::NeedsYou),
            ("../x", State::Idle),
        ];
        assert_eq!(log_states(&d, now, &list), 2);
        let text = std::fs::read_to_string(today_file(&d, now)).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(
            lines[2],
            format!(r#"{{"at":{now},"kind":"state","sid":"a","state":"working","reason":""}}"#)
        );
        assert!(lines[3].contains(r#""sid":"c","state":"idle""#));
        assert_eq!(log_states(&d, now, &list), 0, "nothing new");
        // The hook logs needs-you; the next poll sees working again.
        hook("a", "needs-you");
        assert_eq!(log_states(&d, now, &list), 1);
        std::fs::remove_dir_all(d).unwrap();
    }
}
