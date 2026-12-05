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
    };
    let mut ws: Vec<&Watch> = watches.iter().collect();
    ws.sort_by(|a, b| a.sid.cmp(&b.sid));
    for w in ws {
        if w.sdk || w.stamp < inp.agent_since || inp.now - w.stamp > WEEK {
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
    let due_of = |level: u32| w.stamp + list[level as usize - 1].minutes as i64 * 60;
    let taken: Vec<&Record> = recs.iter().filter(|r| step_level(r).is_some()).collect();
    let last = taken.iter().max_by_key(|r| (step_level(r), r.at)).copied();
    let last_level = last.and_then(step_level);
    let next: Option<u32> = match last {
        None => Some(1),
        Some(l) => (last_level.unwrap_or(0) + 1..=list.len() as u32).find(|j| due_of(*j) > l.at),
    };

    let mut sent: Vec<(u32, i64, Vec<Channel>)> = taken
        .iter()
        .filter_map(|r| {
            let n = step_level(r)?;
            let chs = list.get(n as usize - 1).map(|s| s.channels.clone());
            Some((n, r.at, chs.unwrap_or_default()))
        })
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
                        due: due_of(level),
                        channels: s.channels.clone(),
                        sent_at: taken
                            .iter()
                            .find(|r| step_level(r) == Some(level))
                            .map(|r| r.at),
                    }
                })
                .collect(),
            next: if muted_or_never {
                None
            } else {
                next.map(|n| (n, due_of(n)))
            },
            sent,
        },
    );

    let ping = |key: Key, level: u32, trigger: Trigger| Action::Ping {
        sid: w.sid.clone(),
        stamp: w.stamp,
        key,
        level,
        minutes: list[level as usize - 1].minutes,
        trigger,
        channels: list[level as usize - 1].channels.clone(),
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

    if let Some(n) = next.filter(|n| due_of(*n) <= inp.now) {
        match cx.gate(w, rule, true) {
            Some(why) => p.actions.push(skip(Key::Step(n), n, why)),
            None => {
                cx.planned += 1;
                p.actions.push(ping(Key::Step(n), n, trigger));
            }
        }
        return;
    }
    if let (Some(_), Some(k)) = (quiet_skipped, last_level) {
        if !caught_up(k) && !cx.quiet_now {
            match cx.gate(w, rule, false) {
                Some(why) => p.actions.push(skip(Key::CatchUp(k), k, why)),
                None => {
                    cx.planned += 1;
                    p.actions.push(ping(Key::CatchUp(k), k, Trigger::CatchUp));
                }
            }
            return;
        }
    }
    if muted_or_never {
        return;
    }
    let entry = |at: i64, level: u32, why: &'static str| Scheduled {
        at,
        sid: w.sid.clone(),
        folder: w.folder.clone(),
        kind: "ping",
        level,
        minutes: list[level as usize - 1].minutes,
        why,
    };
    if let Some(n) = next {
        p.scheduled.push(entry(due_of(n), n, trigger.word()));
    }
    if let (Some(_), Some(k), Some(at)) = (quiet_skipped, last_level, p.quiet_until) {
        if !caught_up(k) && cx.quiet_now {
            let c = entry(at, k, "catch_up");
            p.scheduled.push(c.clone());
            p.catchups.push(c);
        }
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
    let due = w.stamp + minutes as i64 * 60;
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
                    muted: &move |_| muted,
                    records: &move |_, _| recs.clone(),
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
        assert_eq!(p.chains["s1"].sent, [(1, due, vec![Desktop, Slack])]);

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
        let mut f = mon(st).rec(Key::Step(1), now - 300, Some("quiet_hours"));
        f.now = now;
        let w = Watch::from_file("s1", f.file.as_object().unwrap()).unwrap();
        let p = f.plan_for(&[w]);
        assert!(p.actions.is_empty());
        assert_eq!(p.catchups.len(), 1);
        assert_eq!((p.catchups[0].at, p.catchups[0].why), (MON_8, "catch_up"));
        assert!(p.scheduled.iter().any(|s| s.why == "catch_up"));
        assert_eq!(p.quiet_until, Some(MON_8));
        assert_eq!(p.wake_at, Some(st + 1800));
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
        // The caller's `records` is keyed by (sid, stamp): the old stamp's
        // records don't reach a watch with a new stamp, which starts at level 1.
        let f = fx(S0 + 5000 + 600)
            .file("updated_at", json!(S0 + 5000))
            .file("turn_ended_at", json!(S0 + 5000));
        assert!(matches!(
            &f.plan().actions[..],
            [Action::Ping { level: 1, .. }]
        ));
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
        let p = fx(S0 + 7200)
            .cfg("logbook_after=9999")
            .file("sdk", json!(true))
            .plan();
        assert!(p.actions.is_empty() && p.scheduled.is_empty() && p.logbook_due.is_empty());
    }

    #[test]
    fn agent_since_baseline() {
        let mut f = fx(S0 + 7200);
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
        assert_eq!(a.actions, b.actions);
        assert_eq!(a.scheduled, b.scheduled);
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
