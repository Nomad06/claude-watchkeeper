//! The scheduler: a pure function from the sessions, the ledger records and
//! the settings to what to send now and what comes next. No IO, no clock.

use crate::config::Config;
use crate::ledger::{Key, Record};
use crate::localtime::Tm;
use crate::quiet::Quiet;
use crate::rules::{self, FolderRule, When};
use crate::sessions;
use crate::steps::{self, Channel, Step};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

const WEEK: i64 = 604_800;

#[derive(Debug, Clone)]
pub struct Watch {
    pub sid: String,
    pub folder: String,
    pub state: String,
    pub reason: String,
    pub stamp: i64,
    pub turn_ended_at: Option<i64>,
    pub notified_at: Option<i64>,
    pub sdk: bool,
    pub raw: Map<String, Value>,
}

impl Watch {
    /// `None` unless `updated_at` is an integer or an all-digits string.
    pub fn from_file(sid: &str, m: &Map<String, Value>) -> Option<Watch> {
        let stamp = sessions::epoch(m.get("updated_at"))?;
        let text = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let cwd = m.get("cwd").and_then(Value::as_str).unwrap_or("");
        Some(Watch {
            sid: sid.to_string(),
            folder: sessions::folder_name(cwd).unwrap_or("session").to_string(),
            state: text("state"),
            reason: text("reason"),
            stamp,
            turn_ended_at: sessions::epoch(m.get("turn_ended_at")),
            notified_at: sessions::epoch(m.get("notified_at")),
            sdk: m.get("sdk") == Some(&Value::Bool(true)),
            raw: m.clone(),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Question,
    Permission,
    Blocked,
    Finishes,
    CatchUp,
}

impl Trigger {
    pub fn word(self) -> &'static str {
        match self {
            Trigger::Question => "question",
            Trigger::Permission => "permission",
            Trigger::Blocked => "blocked",
            Trigger::Finishes => "finishes",
            Trigger::CatchUp => "catch_up",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipWhy {
    Muted,
    Rule,
    Paused,
    QuietHours,
    DailyCap,
}

impl SkipWhy {
    pub fn word(self) -> &'static str {
        match self {
            SkipWhy::Muted => "muted",
            SkipWhy::Rule => "rule",
            SkipWhy::Paused => "paused",
            SkipWhy::QuietHours => "quiet_hours",
            SkipWhy::DailyCap => "daily_cap",
        }
    }
}

pub struct Inputs<'a> {
    pub now: i64,
    pub cfg: &'a Config,
    pub rules: &'a [FolderRule],
    pub disabled: bool,
    pub paused_until: Option<i64>,
    pub sent_today: u64,
    pub agent_since: i64,
    pub local: &'a dyn Fn(i64) -> Tm,
    pub muted: &'a dyn Fn(&str) -> bool,
    pub records: &'a dyn Fn(&str, i64) -> Vec<Record>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Ping {
        sid: String,
        stamp: i64,
        key: Key,
        level: u32,
        minutes: u64,
        trigger: Trigger,
        channels: Vec<Channel>,
    },
    Skip {
        sid: String,
        stamp: i64,
        key: Key,
        level: u32,
        why: SkipWhy,
    },
    Logbook {
        sid: String,
        stamp: i64,
        ended: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Scheduled {
    pub at: i64,
    pub sid: String,
    pub folder: String,
    pub kind: &'static str,
    pub level: u32,
    pub minutes: u64,
    pub why: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChainStep {
    pub level: u32,
    pub minutes: u64,
    pub due: i64,
    pub channels: Vec<Channel>,
    pub sent_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Chain {
    pub steps: Vec<ChainStep>,
    pub next: Option<(u32, i64)>,
    pub sent: Vec<(u32, i64, Vec<Channel>)>,
}

#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub actions: Vec<Action>,
    pub scheduled: Vec<Scheduled>,
    pub chains: BTreeMap<String, Chain>,
    pub logbook_due: BTreeMap<String, i64>,
    pub quiet_until: Option<i64>,
    pub catchups: Vec<Scheduled>,
    pub wake_at: Option<i64>,
}

struct Ctx<'a, 'b> {
    inp: &'a Inputs<'b>,
    quiet_now: bool,
    max: u64,
    planned: u64,
    /// Due times of muted and `never` sessions: they wake the agent, nothing more.
    wake: Vec<i64>,
}

impl Ctx<'_, '_> {
    /// The first reason not to send: muted, a `never` rule, paused, quiet, the daily cap.
    fn gate(&self, w: &Watch, rule: Option<&FolderRule>, with_quiet: bool) -> Option<SkipWhy> {
        let inp = self.inp;
        if (inp.muted)(&w.sid) {
            Some(SkipWhy::Muted)
        } else if rule.is_some_and(|r| r.when == When::Never) {
            Some(SkipWhy::Rule)
        } else if inp.paused_until.is_some_and(|p| p > inp.now) {
            Some(SkipWhy::Paused)
        } else if with_quiet && self.quiet_now {
            Some(SkipWhy::QuietHours)
        } else if inp.sent_today + self.planned >= self.max {
            Some(SkipWhy::DailyCap)
        } else {
            None
        }
    }
}

fn step_level(r: &Record) -> Option<u32> {
    match r.key {
        Key::Step(n) => Some(n),
        _ => None,
    }
}

/// What to do now and what comes next, from the inputs alone.
///
/// The catch-up after quiet hours rests on the settled `quiet_hours` outcome of
/// the latest step record, so a caller that plans again after taking claims must
/// re-read the ledger, with skips settled, and not just add `{at}` records.
pub fn plan(inp: &Inputs, watches: &[Watch]) -> Plan {
    let mut p = Plan::default();
    if inp.disabled {
        return p;
    }
    let quiet = Quiet::from_cfg(inp.cfg);
    let quiet_now = quiet.at(&(inp.local)(inp.now));
    if quiet_now {
        p.quiet_until = quiet.end_after(inp.now, inp.local);
    }
    let mut cx = Ctx {
        inp,
        quiet_now,
        max: inp.cfg.num("notify_daily_max", 20),
        planned: 0,
        wake: Vec::new(),
    };
    let mut ws: Vec<&Watch> = watches.iter().collect();
    ws.sort_by(|a, b| a.sid.cmp(&b.sid));
    for w in ws {
        if w.sdk || w.stamp < inp.agent_since || inp.now.saturating_sub(w.stamp) > WEEK {
            continue;
        }
        let recs = (inp.records)(&w.sid, w.stamp);
        plan_ping(&mut cx, &mut p, w, &recs);
        plan_logbook(inp, &mut p, w, &recs);
    }
    p.wake_at = p
        .scheduled
        .iter()
        .chain(p.catchups.iter())
        .map(|s| s.at)
        .chain(cx.wake.iter().copied())
        .filter(|at| *at > inp.now)
        .min();
    p
}

fn trigger_of(cfg: &Config, w: &Watch) -> Option<Trigger> {
    let on = steps::triggers(cfg);
    match w.state.as_str() {
        "needs-you" if w.reason == "permission" => on.permission.then_some(Trigger::Permission),
        "needs-you" => on.question.then_some(Trigger::Question),
        "blocked" => on.blocked.then_some(Trigger::Blocked),
        "done" => (cfg.get("notify_done") == Some("1")).then_some(Trigger::Finishes),
        _ => None,
    }
}

/// `minutes` as seconds; saturates instead of overflowing.
fn secs(minutes: u64) -> i64 {
    i64::try_from(minutes)
        .unwrap_or(i64::MAX)
        .saturating_mul(60)
}

/// The channels a settled step really used: `sent:desktop+slack`, or `[]` for
/// `bash` (`dispatch.sh`). `None` for any other outcome or none yet.
fn sent_channels(r: &Record) -> Option<Vec<Channel>> {
    let o = r.outcome.as_deref()?;
    if o == "bash" {
        return Some(vec![]);
    }
    Some(
        o.strip_prefix("sent:")?
            .split('+')
            .filter_map(|c| match c {
                "desktop" => Some(Channel::Desktop),
                "slack" => Some(Channel::Slack),
                _ => None,
            })
            .collect(),
    )
}

fn plan_ping(cx: &mut Ctx, p: &mut Plan, w: &Watch, recs: &[Record]) {
    let inp = cx.inp;
    let Some(trigger) = trigger_of(inp.cfg, w) else {
        return;
    };
    let pingable = w.turn_ended_at == Some(w.stamp)
        || (w.reason == "permission" && w.notified_at == Some(w.stamp));
    if !pingable {
        return;
    }
    let rule = rules::find(inp.rules, &w.folder);
    let list: Vec<Step> = steps::for_folder(inp.cfg, rule.filter(|r| r.when == When::Now));
    if list.is_empty() {
        return;
    }
    // A level comes from the ledger and may be past the current list (the
    // settings changed since): look it up, never index with it.
    let step = |level: u32| -> Option<&Step> { list.get((level as usize).checked_sub(1)?) };
    let due_of =
        |level: u32| -> Option<i64> { Some(w.stamp.saturating_add(secs(step(level)?.minutes))) };
    let taken: Vec<&Record> = recs
        .iter()
        .filter(|r| step_level(r).is_some_and(|n| n >= 1))
        .collect();
    let last = taken.iter().max_by_key(|r| (step_level(r), r.at)).copied();
    let last_level = last.and_then(step_level);
    let next: Option<u32> = match last {
        None => Some(1),
        Some(l) => {
            let k = last_level.unwrap_or(0);
            (k.saturating_add(1)..=list.len() as u32).find(|j| due_of(*j).is_some_and(|d| d > l.at))
        }
    };
    let next_due = next.and_then(due_of);

    let mut sent: Vec<(u32, i64, Vec<Channel>)> = taken
        .iter()
        .filter_map(|r| Some((step_level(r)?, r.at, sent_channels(r)?)))
        .collect();
    sent.sort_by_key(|s| s.0);
    let muted_or_never = (inp.muted)(&w.sid) || rule.is_some_and(|r| r.when == When::Never);
    p.chains.insert(
        w.sid.clone(),
        Chain {
            steps: list
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let level = i as u32 + 1;
                    ChainStep {
                        level,
                        minutes: s.minutes,
                        due: due_of(level).unwrap_or(w.stamp),
                        channels: s.channels.clone(),
                        sent_at: taken
                            .iter()
                            .find(|r| step_level(r) == Some(level) && sent_channels(r).is_some())
                            .map(|r| r.at),
                    }
                })
                .collect(),
            next: if muted_or_never {
                None
            } else {
                next.zip(next_due)
            },
            sent,
        },
    );

    let ping = |key: Key, level: u32, trigger: Trigger| {
        let s = step(level)?;
        Some(Action::Ping {
            sid: w.sid.clone(),
            stamp: w.stamp,
            key,
            level,
            minutes: s.minutes,
            trigger,
            channels: s.channels.clone(),
        })
    };
    let skip = |key: Key, level: u32, why: SkipWhy| Action::Skip {
        sid: w.sid.clone(),
        stamp: w.stamp,
        key,
        level,
        why,
    };

    let quiet_skipped = last.filter(|l| l.outcome.as_deref() == Some("quiet_hours"));
    let caught_up = |k: u32| recs.iter().any(|r| r.key == Key::CatchUp(k));
    // The level a catch-up would be for: one the current list still has.
    let catch_level = quiet_skipped
        .and(last_level)
        .filter(|k| step(*k).is_some() && !caught_up(*k));

    if let Some((n, _)) = next.zip(next_due).filter(|(_, d)| *d <= inp.now) {
        match cx.gate(w, rule, true) {
            Some(why) => p.actions.push(skip(Key::Step(n), n, why)),
            None => {
                if let Some(a) = ping(Key::Step(n), n, trigger) {
                    cx.planned += 1;
                    p.actions.push(a);
                }
            }
        }
        return;
    }
    if let Some(k) = catch_level.filter(|_| !cx.quiet_now) {
        match cx.gate(w, rule, false) {
            Some(why) => p.actions.push(skip(Key::CatchUp(k), k, why)),
            None => {
                if let Some(a) = ping(Key::CatchUp(k), k, Trigger::CatchUp) {
                    cx.planned += 1;
                    p.actions.push(a);
                }
            }
        }
        return;
    }
    // Waiting for quiet to end; a step due by then takes the catch-up's place.
    let pending = catch_level
        .zip(p.quiet_until)
        .filter(|(_, at)| cx.quiet_now && next_due.is_none_or(|d| d > *at));
    if muted_or_never {
        // Not listed, but the agent still wakes to skip and log the step.
        cx.wake.extend(next_due);
        cx.wake.extend(pending.map(|(_, at)| at));
        return;
    }
    let entry = |at: i64, level: u32, why: &'static str| Scheduled {
        at,
        sid: w.sid.clone(),
        folder: w.folder.clone(),
        kind: "ping",
        level,
        minutes: step(level).map_or(0, |s| s.minutes),
        why,
    };
    if let Some((n, d)) = next.zip(next_due) {
        p.scheduled.push(entry(d, n, trigger.word()));
    }
    if let Some((k, at)) = pending {
        let c = entry(at, k, "catch_up");
        p.scheduled.push(c.clone());
        p.catchups.push(c);
    }
}

fn plan_logbook(inp: &Inputs, p: &mut Plan, w: &Watch, recs: &[Record]) {
    let has = |k: Key| recs.iter().any(|r| r.key == k);
    if w.state == "ended" {
        if !has(Key::Ended) {
            p.actions.push(Action::Logbook {
                sid: w.sid.clone(),
                stamp: w.stamp,
                ended: true,
            });
        }
        return;
    }
    if w.state == "working" || w.turn_ended_at != Some(w.stamp) || has(Key::Logbook) {
        return;
    }
    let minutes = inp.cfg.num("logbook_after", 60);
    let due = w.stamp.saturating_add(secs(minutes));
    if due <= inp.now {
        p.actions.push(Action::Logbook {
            sid: w.sid.clone(),
            stamp: w.stamp,
            ended: false,
        });
    } else {
        p.scheduled.push(Scheduled {
            at: due,
            sid: w.sid.clone(),
            folder: w.folder.clone(),
            kind: "logbook",
            level: 0,
            minutes,
            why: "idle",
        });
        p.logbook_due.insert(w.sid.clone(), due);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::localtime::utc;
    use serde_json::json;
    use Channel::{Desktop, Slack};

    const S0: i64 = 1_000_000;
    const MON_8: i64 = 1_765_180_800;

    struct Fx {
        now: i64,
        cfg: String,
        rules: Vec<FolderRule>,
        disabled: bool,
        paused: Option<i64>,
        sent_today: u64,
        since: i64,
        muted: bool,
        recs: Vec<Record>,
        /// The stamp the records belong to; the watch's own when `None`.
        rec_stamp: Option<i64>,
        file: Value,
    }

    fn fx(now: i64) -> Fx {
        Fx {
            now,
            cfg: "notify=desktop,slack\n".into(),
            rules: vec![],
            disabled: false,
            paused: None,
            sent_today: 0,
            since: 0,
            muted: false,
            recs: vec![],
            rec_stamp: None,
            file: json!({"state":"needs-you","cwd":"/home/u/api","updated_at":S0,"turn_ended_at":S0}),
        }
    }

    fn rec(key: Key, at: i64, outcome: Option<&str>) -> Record {
        Record {
            key,
            at,
            outcome: outcome.map(String::from),
        }
    }

    impl Fx {
        fn cfg(mut self, t: &str) -> Self {
            self.cfg.push_str(t);
            self.cfg.push('\n');
            self
        }
        fn file(mut self, k: &str, v: Value) -> Self {
            self.file[k] = v;
            self
        }
        fn rec(mut self, key: Key, at: i64, outcome: Option<&str>) -> Self {
            self.recs.push(rec(key, at, outcome));
            self
        }
        fn plan(&self) -> Plan {
            let w = Watch::from_file("s1", self.file.as_object().unwrap()).unwrap();
            self.plan_for(&[w])
        }
        fn plan_for(&self, ws: &[Watch]) -> Plan {
            let cfg = Config::parse(&self.cfg);
            let recs = self.recs.clone();
            let muted = self.muted;
            let own = self.file["updated_at"].as_i64().unwrap_or(0);
            let rec_stamp = self.rec_stamp.unwrap_or(own);
            plan(
                &Inputs {
                    now: self.now,
                    cfg: &cfg,
                    rules: &self.rules,
                    disabled: self.disabled,
                    paused_until: self.paused,
                    sent_today: self.sent_today,
                    agent_since: self.since,
                    local: &utc,
                    muted: &move |sid| muted && sid == "s1",
                    records: &move |sid, stamp| {
                        if sid == "s1" && stamp == rec_stamp {
                            recs.clone()
                        } else {
                            vec![]
                        }
                    },
                },
                ws,
            )
        }
    }

    fn ping(key: Key, trigger: Trigger, level: u32, minutes: u64, chs: &[Channel]) -> Action {
        Action::Ping {
            sid: "s1".into(),
            stamp: S0,
            key,
            level,
            minutes,
            trigger,
            channels: chs.to_vec(),
        }
    }

    fn skip(key: Key, level: u32, why: SkipWhy) -> Action {
        Action::Skip {
            sid: "s1".into(),
            stamp: S0,
            key,
            level,
            why,
        }
    }

    fn pings(p: &Plan) -> Vec<(i64, u32, &'static str)> {
        p.scheduled
            .iter()
            .filter(|s| s.kind == "ping")
            .map(|s| (s.at, s.level, s.why))
            .collect()
    }

    #[test]
    fn dispatch_cases() {
        // needs-you, before the first step
        let p = fx(S0).plan();
        assert!(p.actions.is_empty());
        assert_eq!(pings(&p), [(S0 + 600, 1, "question")]);
        assert!(p.scheduled.iter().any(|s| s.kind == "logbook"
            && s.level == 0
            && s.at == S0 + 3600
            && s.minutes == 60
            && s.why == "idle"));
        assert_eq!(p.logbook_due["s1"], S0 + 3600);
        assert_eq!(p.wake_at, Some(S0 + 600));

        // first step due, then the next one scheduled
        let due = S0 + 600;
        let p = fx(due).plan();
        assert_eq!(
            p.actions,
            [ping(
                Key::Step(1),
                Trigger::Question,
                1,
                10,
                &[Desktop, Slack]
            )]
        );
        let p = fx(due).rec(Key::Step(1), due, None).plan();
        assert!(p.actions.is_empty());
        assert_eq!(pings(&p), [(S0 + 1800, 2, "question")]);
        assert_eq!(p.wake_at, Some(S0 + 1800));
        assert_eq!(p.chains["s1"].next, Some((2, S0 + 1800)));
        // An unsettled claim is not "sent" (spec states-and-data §4).
        assert!(p.chains["s1"].sent.is_empty());
        assert_eq!(p.chains["s1"].steps[0].sent_at, None);

        // a later event: this stamp is not a stop
        let p = fx(due).file("updated_at", json!(S0 + 500)).plan();
        assert!(p.actions.is_empty() && pings(&p).is_empty());

        // gates
        let p = fx(due).cfg("notify_daily_max=0").plan();
        assert_eq!(p.actions, [skip(Key::Step(1), 1, SkipWhy::DailyCap)]);
        let mut m = fx(due);
        m.muted = true;
        let p = m.plan();
        assert_eq!(p.actions, [skip(Key::Step(1), 1, SkipWhy::Muted)]);
        assert!(pings(&p).is_empty());
        let mut m = fx(due);
        m.paused = Some(S0 + 3600);
        assert_eq!(m.plan().actions, [skip(Key::Step(1), 1, SkipWhy::Paused)]);
        // S0 + 600 is 13:56 UTC
        let p = fx(due).cfg("quiet_hours=13-14").plan();
        assert_eq!(p.actions, [skip(Key::Step(1), 1, SkipWhy::QuietHours)]);

        // done
        let done = |now| fx(now).file("state", json!("done"));
        let p = done(due).plan();
        assert!(p.actions.is_empty() && p.chains.is_empty() && pings(&p).is_empty());
        let p = done(due).cfg("notify_done=1").plan();
        assert_eq!(
            p.actions,
            [ping(
                Key::Step(1),
                Trigger::Finishes,
                1,
                10,
                &[Desktop, Slack]
            )]
        );
        let p = done(due)
            .cfg("notify_done=1")
            .rec(Key::Step(1), due, None)
            .plan();
        assert_eq!(pings(&p), [(S0 + 1800, 2, "finishes")]);

        // notify=none
        let p = fx(due).cfg("notify=none").plan();
        assert!(p.actions.is_empty() && pings(&p).is_empty() && p.chains.is_empty());

        // slept through all of it
        let p = fx(S0 + 7200).cfg("logbook_after=9999").plan();
        assert_eq!(
            p.actions,
            [ping(
                Key::Step(1),
                Trigger::Question,
                1,
                10,
                &[Desktop, Slack]
            )]
        );
        let p = fx(S0 + 7200)
            .cfg("logbook_after=9999")
            .rec(Key::Step(1), S0 + 7200, None)
            .plan();
        assert!(p.actions.is_empty() && pings(&p).is_empty());
        assert_eq!(p.chains["s1"].next, None);

        // short sleep
        let p = fx(S0 + 1000).plan();
        assert_eq!(p.actions.len(), 1);
        let p = fx(S0 + 1000).rec(Key::Step(1), S0 + 1000, None).plan();
        assert_eq!(pings(&p), [(S0 + 1800, 2, "question")]);
    }

    #[test]
    fn disabled_is_empty() {
        let mut f = fx(S0 + 600);
        assert_eq!(f.plan().actions.len(), 1);
        f.disabled = true;
        let p = f.plan();
        assert!(p.actions.is_empty() && p.scheduled.is_empty() && p.wake_at.is_none());
    }

    #[test]
    fn notify_steps_drive_the_chain() {
        let f = || fx(S0).cfg("notify_steps=0:desktop,5:desktop+slack");
        assert_eq!(
            f().plan().actions,
            [ping(Key::Step(1), Trigger::Question, 1, 0, &[Desktop])]
        );
        let p = f().rec(Key::Step(1), S0, None).plan();
        assert_eq!(pings(&p), [(S0 + 300, 2, "question")]);
        let p = fx(S0 + 300)
            .cfg("notify_steps=0:desktop,5:desktop+slack")
            .rec(Key::Step(1), S0, None)
            .plan();
        assert_eq!(
            p.actions,
            [ping(
                Key::Step(2),
                Trigger::Question,
                2,
                5,
                &[Desktop, Slack]
            )]
        );
    }

    #[test]
    fn rules_now_and_never() {
        let mut f = fx(S0 + 10);
        f.rules = rules::parse("api now slack\n");
        let p = f.plan();
        assert_eq!(
            p.actions,
            [ping(Key::Step(1), Trigger::Question, 1, 0, &[Slack])]
        );
        let mut f = fx(S0 + 600);
        f.rules = rules::parse("ap* never\n");
        let p = f.plan();
        assert_eq!(p.actions, [skip(Key::Step(1), 1, SkipWhy::Rule)]);
        let mut f = fx(S0);
        f.rules = rules::parse("ap* never\n");
        assert!(pings(&f.plan()).is_empty());
    }

    #[test]
    fn notify_on_filters() {
        let due = S0 + 600;
        let blocked = |now| fx(now).file("state", json!("blocked"));
        let p = fx(due).cfg("notify_on=blocked").plan();
        assert!(p.chains.is_empty() && p.actions.is_empty());
        let p = blocked(due).cfg("notify_on=blocked").plan();
        assert_eq!(
            p.actions,
            [ping(
                Key::Step(1),
                Trigger::Blocked,
                1,
                10,
                &[Desktop, Slack]
            )]
        );
        let p = fx(due).cfg("notify_on=permission").plan();
        assert!(p.chains.is_empty());
        let p = fx(due)
            .cfg("notify_on=permission")
            .file("reason", json!("permission"))
            .plan();
        assert_eq!(p.actions.len(), 1);
        // Finishes ignores notify_on
        let p = fx(due)
            .cfg("notify_on=blocked\nnotify_done=1")
            .file("state", json!("done"))
            .plan();
        assert_eq!(p.actions.len(), 1);
    }

    #[test]
    fn quiet_days() {
        let sat_noon = 1_765_022_400;
        let at_sat = |extra: &str| {
            let mut f = fx(sat_noon).cfg(extra);
            f.file["updated_at"] = json!(sat_noon - 600);
            f.file["turn_ended_at"] = json!(sat_noon - 600);
            let w = Watch::from_file("s1", f.file.as_object().unwrap()).unwrap();
            f.plan_for(&[w])
        };
        let p = at_sat("quiet_all_day=sat,sun");
        assert_eq!(
            p.actions,
            [Action::Skip {
                sid: "s1".into(),
                stamp: sat_noon - 600,
                key: Key::Step(1),
                level: 1,
                why: SkipWhy::QuietHours
            }]
        );
        assert_eq!(p.quiet_until, Some(1_765_152_000));
        let p = at_sat("quiet_all_day=sat,sun\nquiet_hours=22-8");
        assert_eq!(p.quiet_until, Some(MON_8));
    }

    fn mon(stamp: i64) -> Fx {
        let mut f = fx(MON_8).cfg("quiet_hours=22-8");
        f.file["updated_at"] = json!(stamp);
        f.file["turn_ended_at"] = json!(stamp);
        f
    }

    fn mon_actions(f: &Fx, stamp: i64) -> Vec<Action> {
        let w = Watch::from_file("s1", f.file.as_object().unwrap()).unwrap();
        assert_eq!(w.stamp, stamp);
        f.plan_for(&[w]).actions
    }

    #[test]
    fn catch_up_once() {
        let st = 1_765_179_900; // 07:45
        let f = mon(st).rec(Key::Step(1), 1_765_180_500, Some("quiet_hours"));
        let acts = mon_actions(&f, st);
        assert_eq!(acts.len(), 1);
        assert!(matches!(
            &acts[0],
            Action::Ping {
                key: Key::CatchUp(1),
                trigger: Trigger::CatchUp,
                level: 1,
                ..
            }
        ));
        let f = f.rec(Key::CatchUp(1), MON_8, None);
        assert!(mon_actions(&f, st).is_empty());

        let st = 1_765_178_100; // 07:15
        let f = mon(st)
            .rec(Key::Step(1), 1_765_178_700, Some("quiet_hours"))
            .rec(Key::Step(2), 1_765_179_900, Some("quiet_hours"));
        let acts = mon_actions(&f, st);
        assert_eq!(acts.len(), 1);
        assert!(matches!(
            &acts[0],
            Action::Ping {
                key: Key::CatchUp(2),
                level: 2,
                minutes: 30,
                ..
            }
        ));
    }

    #[test]
    fn catch_up_respects_pause() {
        let st = 1_765_179_900;
        let mut f = mon(st).rec(Key::Step(1), 1_765_180_500, Some("quiet_hours"));
        f.paused = Some(MON_8 + 3600);
        let acts = mon_actions(&f, st);
        assert!(matches!(
            &acts[..],
            [Action::Skip {
                key: Key::CatchUp(1),
                why: SkipWhy::Paused,
                ..
            }]
        ));
    }

    #[test]
    fn pending_catch_up_waits_for_quiet_end() {
        // 06:00 Monday, quiet until 08:00; step 1 was skipped for quiet at 05:55.
        let now = MON_8 - 7200;
        let st = now - 600;
        // Level 2 is far past the end of quiet.
        let mut f = mon(st)
            .cfg("notify_steps=10:desktop,300:desktop\nlogbook_after=9999")
            .rec(Key::Step(1), now - 300, Some("quiet_hours"));
        f.now = now;
        let w = Watch::from_file("s1", f.file.as_object().unwrap()).unwrap();
        let p = f.plan_for(&[w]);
        assert!(p.actions.is_empty());
        assert_eq!(p.catchups.len(), 1);
        assert_eq!((p.catchups[0].at, p.catchups[0].why), (MON_8, "catch_up"));
        assert!(p.scheduled.iter().any(|s| s.why == "catch_up"));
        assert_eq!(p.quiet_until, Some(MON_8));
        assert_eq!(p.wake_at, Some(MON_8));
    }

    #[test]
    fn step_due_at_quiet_end_replaces_catch_up() {
        let st = 1_765_179_000; // 07:30
        let f = mon(st).rec(Key::Step(1), 1_765_179_600, Some("quiet_hours"));
        let acts = mon_actions(&f, st);
        assert!(matches!(
            &acts[..],
            [Action::Ping {
                key: Key::Step(2),
                ..
            }]
        ));
    }

    #[test]
    fn crosses_midnight() {
        let st = 1_765_151_700; // 23:55 Sunday
        let mut f = fx(st + 600);
        f.file["updated_at"] = json!(st);
        f.file["turn_ended_at"] = json!(st);
        let w = Watch::from_file("s1", f.file.as_object().unwrap()).unwrap();
        let p = f.plan_for(&[w]);
        assert!(matches!(&p.actions[..], [Action::Ping { level: 1, .. }]));
    }

    #[test]
    fn second_wait_same_day() {
        // Records are looked up by (sid, stamp): those of stamp S0 don't reach
        // a watch with stamp S0 + 5000, which starts at level 1.
        let mut f = fx(S0 + 5000 + 600)
            .file("updated_at", json!(S0 + 5000))
            .file("turn_ended_at", json!(S0 + 5000))
            .rec(Key::Step(1), S0 + 600, Some("sent:desktop"))
            .rec(Key::Step(2), S0 + 1800, Some("sent:desktop"))
            .rec(Key::Step(3), S0 + 5400, Some("sent:desktop"));
        f.rec_stamp = Some(S0);
        assert!(matches!(
            &f.plan().actions[..],
            [Action::Ping { level: 1, .. }]
        ));
        // Control: the same records on the watch's own stamp are taken.
        f.rec_stamp = None;
        assert!(f.plan().actions.is_empty());
    }

    #[test]
    fn only_stop_or_permission_triggers() {
        let p = fx(S0 + 600).file("turn_ended_at", json!(S0 - 100)).plan();
        assert!(p.chains.is_empty() && p.actions.is_empty());
        let p = fx(S0 + 600)
            .file("turn_ended_at", json!(S0 - 100))
            .file("reason", json!("permission"))
            .file("notified_at", json!(S0))
            .plan();
        assert!(matches!(
            &p.actions[..],
            [Action::Ping {
                trigger: Trigger::Permission,
                ..
            }]
        ));
    }

    #[test]
    fn sdk_never_pings() {
        assert_eq!(fx(S0 + 7200).plan().actions.len(), 2); // ping + logbook
        let p = fx(S0 + 7200).file("sdk", json!(true)).plan();
        assert!(p.actions.is_empty() && p.scheduled.is_empty() && p.logbook_due.is_empty());
    }

    #[test]
    fn agent_since_baseline() {
        let mut f = fx(S0 + 7200);
        assert_eq!(f.plan().actions.len(), 2); // ping + logbook
        f.since = S0;
        assert_eq!(f.plan().actions.len(), 2); // a stamp equal to the baseline counts
        f.since = S0 + 1;
        let p = f.plan();
        assert!(p.actions.is_empty() && p.scheduled.is_empty());
    }

    #[test]
    fn week_old_stamps_ignored() {
        let p = fx(S0 + 604_801).plan();
        assert!(p.actions.is_empty() && p.scheduled.is_empty());
        let p = fx(S0 + 604_800).plan();
        assert!(matches!(
            &p.actions[..],
            [Action::Ping { level: 1, .. }, ..]
        ));
        let p = fx(S0 + 604_801).file("state", json!("ended")).plan();
        assert!(p.actions.is_empty());
    }

    #[test]
    fn logbook_idle_and_ended() {
        let lb = |ended| Action::Logbook {
            sid: "s1".into(),
            stamp: S0,
            ended,
        };
        let p = fx(S0 + 3600).cfg("notify=none").plan();
        assert_eq!(p.actions, [lb(false)]);
        let p = fx(S0 + 3600)
            .cfg("notify=none")
            .rec(Key::Logbook, S0 + 3600, None)
            .plan();
        assert!(p.actions.is_empty());
        let p = fx(S0 + 60).file("state", json!("working")).plan();
        assert!(p.scheduled.is_empty() && p.logbook_due.is_empty());
        let p = fx(S0 + 60).file("state", json!("ended")).plan();
        assert_eq!(p.actions, [lb(true)]);
        let p = fx(S0 + 60)
            .file("state", json!("ended"))
            .rec(Key::Ended, S0, None)
            .plan();
        assert!(p.actions.is_empty());
    }

    #[test]
    fn bad_values_use_defaults() {
        let p = fx(S0 + 600).cfg("notify_after=1x").plan();
        assert!(matches!(&p.actions[..], [Action::Ping { minutes: 10, .. }]));
        let f = |sent| {
            let mut f = fx(S0 + 600).cfg("notify_daily_max=abc");
            f.sent_today = sent;
            f.plan().actions
        };
        assert!(matches!(&f(19)[..], [Action::Ping { .. }]));
        assert_eq!(f(20), [skip(Key::Step(1), 1, SkipWhy::DailyCap)]);
        let p = fx(S0 + 600).cfg("quiet_hours=22:30-8").plan();
        assert!(matches!(&p.actions[..], [Action::Ping { .. }]));
    }

    #[test]
    fn one_action_per_watch_and_cap_counts_this_tick() {
        let f = fx(S0 + 600).cfg("notify_daily_max=1");
        let mk = |sid: &str| Watch::from_file(sid, f.file.as_object().unwrap()).unwrap();
        let p = f.plan_for(&[mk("b"), mk("a")]);
        assert_eq!(p.actions.len(), 2);
        assert!(matches!(&p.actions[0], Action::Ping { sid, .. } if sid == "a"));
        assert!(matches!(
            &p.actions[1],
            Action::Skip { sid, why: SkipWhy::DailyCap, .. } if sid == "b"
        ));
    }

    #[test]
    fn wake_at_is_earliest_and_none_when_idle() {
        let p = fx(S0).plan();
        assert_eq!(p.wake_at, Some(S0 + 600));
        let p = fx(S0 + 30).cfg("logbook_after=1").plan();
        assert_eq!(p.wake_at, Some(S0 + 60));
        let p = fx(S0 + 7200)
            .cfg("notify=none")
            .rec(Key::Logbook, S0 + 3600, None)
            .plan();
        assert_eq!(p.wake_at, None);
    }

    #[test]
    fn plan_is_pure() {
        let f = fx(S0 + 600);
        let (a, b) = (f.plan(), f.plan());
        assert_eq!(a.actions.len(), 1);
        assert_eq!(a.actions, b.actions);
        assert_eq!(a.scheduled, b.scheduled);
        assert_eq!(a.wake_at, b.wake_at);
    }

    #[test]
    fn sent_means_sent() {
        let due = S0 + 600;
        let chain = |outcome: Option<&str>| {
            fx(due + 60)
                .rec(Key::Step(1), due, outcome)
                .plan()
                .chains
                .remove("s1")
                .unwrap()
        };
        let c = chain(Some("sent:desktop"));
        assert_eq!(c.sent, [(1, due, vec![Desktop])]);
        assert_eq!(c.steps[0].sent_at, Some(due));
        let c = chain(Some("sent:desktop+slack"));
        assert_eq!(c.sent, [(1, due, vec![Desktop, Slack])]);
        let c = chain(Some("bash"));
        assert_eq!(c.sent, [(1, due, vec![])]);
        assert_eq!(c.steps[0].sent_at, Some(due));
        for o in [
            None,
            Some("daily_cap"),
            Some("quiet_hours"),
            Some("failed"),
            Some("skipped"),
            Some("muted"),
        ] {
            let c = chain(o);
            assert!(c.sent.is_empty() && c.steps[0].sent_at.is_none(), "{o:?}");
            // The chain still moves on after a taken step.
            assert_eq!(c.next, Some((2, S0 + 1800)));
        }
    }

    #[test]
    fn third_level_from_notify_repeat() {
        // tests/run.sh: notify_repeat=30,60, two steps taken, now S0 + 4000.
        let f = || {
            fx(S0 + 4000)
                .cfg("notify_repeat=30,60\nlogbook_after=9999")
                .rec(Key::Step(1), S0 + 600, Some("sent:desktop"))
                .rec(Key::Step(2), S0 + 1800, Some("sent:desktop"))
        };
        assert_eq!(
            f().plan().actions,
            [ping(
                Key::Step(3),
                Trigger::Question,
                3,
                60,
                &[Desktop, Slack]
            )]
        );
        let p = f().rec(Key::Step(3), S0 + 4000, None).plan();
        assert!(p.actions.is_empty() && pings(&p).is_empty());
        assert_eq!(p.chains["s1"].next, None);
    }

    #[test]
    fn catch_up_uses_the_step_channels() {
        let st = 1_765_179_900;
        let f = mon(st)
            .cfg("notify_steps=10:desktop,30:desktop+slack,90:slack")
            .rec(Key::Step(1), 1_765_180_500, Some("quiet_hours"));
        let acts = mon_actions(&f, st);
        assert!(matches!(
            &acts[..],
            [Action::Ping { key: Key::CatchUp(1), channels, minutes: 10, .. }] if channels == &[Desktop]
        ));
    }

    #[test]
    fn catch_up_under_mute_rule_and_cap() {
        let st = 1_765_179_900;
        let base = || mon(st).rec(Key::Step(1), 1_765_180_500, Some("quiet_hours"));
        let why = |f: &Fx| match &mon_actions(f, st)[..] {
            [Action::Skip {
                key: Key::CatchUp(1),
                why,
                ..
            }] => *why,
            other => panic!("{other:?}"),
        };
        let mut f = base();
        f.muted = true;
        assert_eq!(why(&f), SkipWhy::Muted);
        let mut f = base();
        f.rules = rules::parse("api never\n");
        assert_eq!(why(&f), SkipWhy::Rule);
        let mut f = base();
        f.sent_today = 20;
        assert_eq!(why(&f), SkipWhy::DailyCap);
    }

    fn shrunk(now: i64, extra: &str) -> Plan {
        // Steps 1 and 2 were skipped for quiet; the list now has one step.
        let st = now - 3000;
        let mut f = mon(st)
            .cfg(extra)
            .rec(Key::Step(1), st + 600, Some("quiet_hours"))
            .rec(Key::Step(2), st + 1800, Some("quiet_hours"))
            .rec(Key::Step(0), st, Some("quiet_hours"));
        f.now = now;
        let w = Watch::from_file("s1", f.file.as_object().unwrap()).unwrap();
        f.plan_for(&[w])
    }

    #[test]
    fn shrinking_step_list_never_panics() {
        for extra in ["notify_steps=10:desktop", "logbook_after=9999"] {
            // Outside quiet hours (08:00): no catch-up for a level that is gone.
            let mut f = extra.to_string();
            if extra.starts_with("logbook") {
                f.push_str("\nnotify_steps=10:desktop");
            }
            let p = shrunk(MON_8, &f);
            assert!(p.actions.is_empty(), "{extra}: {:?}", p.actions);
            assert!(p.catchups.is_empty() && pings(&p).is_empty());
            assert_eq!(p.chains["s1"].next, None);
            // Inside quiet hours (06:00): nothing pending for it either.
            let p = shrunk(MON_8 - 7200, &f);
            assert!(p.actions.is_empty() && p.catchups.is_empty() && pings(&p).is_empty());
        }
        // A `now` rule leaves one step with no channel filter trouble.
        let mut f = fx(MON_8).cfg("quiet_hours=22-8");
        f.rules = rules::parse("api now\n");
        f.file["updated_at"] = json!(MON_8 - 3000);
        f.file["turn_ended_at"] = json!(MON_8 - 3000);
        f.recs = vec![
            rec(Key::Step(1), MON_8 - 2000, Some("quiet_hours")),
            rec(Key::Step(2), MON_8 - 1000, Some("quiet_hours")),
        ];
        assert!(f
            .plan()
            .actions
            .iter()
            .all(|a| matches!(a, Action::Logbook { .. })));
    }

    #[test]
    fn muted_and_never_still_wake_the_agent() {
        let recs = |f: Fx| {
            f.cfg("logbook_after=9999")
                .rec(Key::Step(1), S0 + 600, Some("muted"))
                .rec(Key::Step(2), S0 + 1800, Some("muted"))
        };
        // Step 3 (90 min) is due at S0 + 5400.
        let mut f = recs(fx(S0 + 4000));
        f.muted = true;
        let p = f.plan();
        assert!(p.actions.is_empty() && pings(&p).is_empty());
        assert_eq!(p.chains["s1"].next, None);
        assert_eq!(p.wake_at, Some(S0 + 5400));
        let mut f = recs(fx(S0 + 4000));
        f.rules = rules::parse("api never\n");
        let p = f.plan();
        assert!(pings(&p).is_empty());
        assert_eq!(p.wake_at, Some(S0 + 5400));
        // At the due time the step is skipped and logged.
        let mut f = recs(fx(S0 + 5400));
        f.muted = true;
        assert_eq!(f.plan().actions, [skip(Key::Step(3), 3, SkipWhy::Muted)]);
    }

    #[test]
    fn pending_catch_up_not_listed_when_a_step_takes_its_place() {
        // 06:00 Monday, quiet until 08:00. Level 2 is due 06:10: before quiet
        // ends, so the stale level-1 catch-up is not listed.
        let now = MON_8 - 7200;
        let st = now - 1200;
        let mut f = mon(st).rec(Key::Step(1), st + 600, Some("quiet_hours"));
        f.now = now;
        let w = Watch::from_file("s1", f.file.as_object().unwrap()).unwrap();
        let p = f.plan_for(&[w]);
        assert!(p.catchups.is_empty());
        assert!(!p.scheduled.iter().any(|s| s.why == "catch_up"));
        assert_eq!(pings(&p), [(st + 1800, 2, "question")]);
    }

    #[test]
    fn from_file_reads_stamps() {
        let m = |v: Value| Watch::from_file("x", v.as_object().unwrap());
        assert!(m(json!({"updated_at": "12x"})).is_none());
        assert!(m(json!({})).is_none());
        let w = m(json!({"updated_at": "123", "cwd": "/"})).unwrap();
        assert_eq!((w.stamp, w.folder.as_str()), (123, "session"));
    }
}
