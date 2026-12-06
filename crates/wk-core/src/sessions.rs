//! The session list: the session files merged with `claude agents`, with the
//! state rules, groups, order and stale flag of `menubar/watchkeeper.30s.sh`
//! (lines 54-128). Spec: `states-and-data.md` §1 and §4.

use crate::agents::Agent;
use crate::config::Config;
use crate::hook::safe_sid;
use crate::jq::{alt, text};
use crate::paths::mute_path;
use crate::problems::{self, Problem};
use crate::transcript::{first_prompt, locate, read_tail, Tail};
use serde_json::{json, Map, Value};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The most bytes read from a session file or a `<pid>.json`.
const MAX_FILE: u64 = 1 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    NeedsYou,
    Blocked,
    Done,
    Idle,
    Working,
}

impl State {
    /// The JSON value.
    pub fn word(self) -> &'static str {
        match self {
            State::NeedsYou => "needs-you",
            State::Blocked => "blocked",
            State::Done => "done",
            State::Idle => "idle",
            State::Working => "working",
        }
    }

    /// The index in `tokens.json` → `states.order`.
    pub fn order(self) -> u8 {
        match self {
            State::NeedsYou => 0,
            State::Blocked => 1,
            State::Done => 2,
            State::Idle => 3,
            State::Working => 4,
        }
    }

    /// Spec §1: 1 needs you + blocked, 2 done, 3 idle, 4 working. (The menu
    /// script numbers its buckets 0-3.)
    pub fn group(self) -> u8 {
        match self {
            State::NeedsYou | State::Blocked => 1,
            State::Done => 2,
            State::Idle => 3,
            State::Working => 4,
        }
    }
}

/// The menu's display state (lines 101-110), first match wins. `raw_stale` is
/// the stale test before the group is known.
pub fn classify(file_state: &str, agent_status: &str, raw_stale: bool) -> State {
    match (file_state, agent_status) {
        ("needs-you", _) | (_, "waiting") => State::NeedsYou,
        ("blocked", _) | (_, "blocked") => State::Blocked,
        (_, "busy") => State::Working,
        ("done", _) => State::Done,
        ("working", _) if !raw_stale => State::Working,
        _ => State::Idle,
    }
}

pub struct Inputs<'a> {
    pub root: &'a Path,
    pub claude_home: Option<&'a Path>,
    pub now: i64,
    pub stale_minutes: u64,
    pub read_tail: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Terminal {
    pub label: Option<String>,
    pub program: Option<String>,
    pub tmux_pane: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Session {
    pub sid: String,
    pub short: Option<String>,
    pub name: String,
    pub folder: String,
    pub cwd: String,
    pub state: State,
    pub reason: &'static str,
    pub mission: String,
    pub next: Option<String>,
    pub since: Option<i64>,
    pub stale: bool,
    pub muted: bool,
    pub started_at: Option<i64>,
    pub stamp: Option<i64>,
    pub terminal: Option<Terminal>,
    pub has_file: bool,
    /// The session file says `ended` (the hook saw `SessionEnd`). Not in the
    /// JSON; a crowded agent view leaves these out first (ruling R2-33).
    pub ended: bool,
    pub target: Option<crate::jump::Target>,
    /// True when the last `claude agents` poll succeeded and listed this sid.
    pub listed: bool,
    pub jump: Option<crate::jump::Method>,
    pub reply_capable: bool,
    pub answer_capable: bool,
    pub tail: Tail,
}

impl Session {
    /// Spec §4, in its key order.
    pub fn to_json(&self) -> Value {
        let opt = |v: &Option<String>| v.as_deref().map_or(Value::Null, Value::from);
        let mut m = Map::new();
        m.insert("sid".into(), self.sid.as_str().into());
        m.insert("short".into(), opt(&self.short));
        m.insert("name".into(), self.name.as_str().into());
        m.insert("folder".into(), self.folder.as_str().into());
        m.insert("cwd".into(), self.cwd.as_str().into());
        m.insert("group".into(), self.state.group().into());
        m.insert("state".into(), self.state.word().into());
        m.insert("reason".into(), self.reason.into());
        m.insert("mission".into(), self.mission.as_str().into());
        m.insert("next".into(), opt(&self.next));
        m.insert("since".into(), self.since.into());
        m.insert("stale".into(), self.stale.into());
        m.insert("muted".into(), self.muted.into());
        m.insert("started_at".into(), self.started_at.into());
        if let Some(stamp) = self.stamp {
            m.insert("stamp".into(), stamp.into());
        }
        let terminal = self.terminal.as_ref().map_or(Value::Null, |t| {
            json!({"label": opt(&t.label), "program": opt(&t.program), "tmux_pane": opt(&t.tmux_pane)})
        });
        m.insert("terminal".into(), terminal);
        m.insert(
            "capabilities".into(),
            json!({
                "jump": self.jump.map(crate::jump::Method::word),
                "reply": self.reply_capable,
                "answer": self.answer_capable
            }),
        );
        if self.reason == "permission" {
            if let Some(t) = &self.tail.pending_tool {
                let mut pm = Map::new();
                pm.insert("tool".into(), t.tool.as_str().into());
                pm.insert("input".into(), t.input.as_str().into());
                if let Some(rule) = crate::reply::always_rule(&t.tool, &t.input) {
                    pm.insert("always_rule".into(), rule.into());
                }
                pm.insert("rule_file".into(), crate::reply::RULE_FILE.into());
                m.insert("permission".into(), Value::Object(pm));
            }
        }
        if let Some(r) = &self.tail.last_reply {
            m.insert("last_reply".into(), r.as_str().into());
        }
        if let Some(at) = self.tail.last_reply_at {
            m.insert("last_reply_at".into(), at.into());
        }
        if let Some(q) = &self.tail.question {
            m.insert("question".into(), q.as_str().into());
        }
        Value::Object(m)
    }
}

#[derive(Debug, Clone)]
pub struct List {
    pub sessions: Vec<Session>,
    pub problems: Vec<Problem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub needs_you: usize,
    pub blocked: usize,
    pub done: usize,
    pub idle: usize,
    pub working: usize,
    pub stale: usize,
}

impl List {
    pub fn counts(&self) -> Counts {
        let mut c = Counts::default();
        for s in &self.sessions {
            match s.state {
                State::NeedsYou => c.needs_you += 1,
                State::Blocked => c.blocked += 1,
                State::Done => c.done += 1,
                State::Idle => c.idle += 1,
                State::Working => c.working += 1,
            }
            if s.stale {
                c.stale += 1;
            }
        }
        c
    }

    /// The session in group 1 with the oldest `since`; one with an unknown
    /// `since` only when no other is known.
    pub fn longest_wait(&self) -> Option<&Session> {
        self.sessions
            .iter()
            .filter(|s| s.state.group() == 1)
            .min_by_key(|s| (s.since.is_none(), s.since))
    }
}

/// `WATCHKEEPER_STALE_MIN` when it is not empty (its value when all digits,
/// else 15), else `stale_minutes` from the config (menu lines 21-22).
pub fn stale_minutes(env: &dyn Fn(&str) -> Option<String>, cfg: &Config) -> u64 {
    match env("WATCHKEEPER_STALE_MIN").filter(|v| !v.is_empty()) {
        Some(v) if v.bytes().all(|b| b.is_ascii_digit()) => v.parse().unwrap_or(15),
        Some(_) => 15,
        None => cfg.num("stale_minutes", 15),
    }
}

/// One session per agent; when `claude agents` failed, every session file that
/// isn't `ended`, with the problem.
pub fn build(inp: &Inputs, agents: Result<Vec<Agent>, Problem>) -> List {
    let dir = inp.root.join("sessions");
    let mut sessions = Vec::new();
    let mut problems = Vec::new();
    match agents {
        Ok(agents) => {
            let mut missing = 0;
            for a in agents {
                let file = if safe_sid(&a.sid) {
                    read_object(&dir.join(format!("{}.json", a.sid)))
                } else {
                    None
                };
                if file.is_none() {
                    missing += 1;
                }
                let cwd = a.cwd.unwrap_or_default();
                let base = Base {
                    folder: folder_of(&cwd),
                    name: a.name.unwrap_or_else(|| "?".into()),
                    cwd,
                    sid: a.sid,
                    short: a.short,
                    pid: a.pid,
                    status: a.status,
                    listed: true,
                };
                sessions.push(session(inp, base, file));
            }
            if missing > 0 {
                problems.push(problems::before_install(missing));
            }
        }
        Err(problem) => {
            problems.push(problem);
            for (sid, file) in session_files(&dir) {
                if text(file.get("state")).as_deref() == Some("ended") {
                    continue;
                }
                let cwd = file
                    .get("cwd")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let folder = folder_of(&cwd);
                let base = Base {
                    name: folder.clone(),
                    folder,
                    cwd,
                    sid,
                    short: None,
                    pid: None,
                    status: String::new(),
                    listed: false,
                };
                sessions.push(session(inp, base, Some(file)));
            }
        }
    }
    sessions.sort_by(|a, b| sort_key(a).cmp(&sort_key(b)));
    List { sessions, problems }
}

/// Spec §1: group, then `states.order`, then the oldest `since` (unknown last), then `sid`.
fn sort_key(s: &Session) -> (u8, u8, bool, Option<i64>, &str) {
    (
        s.state.group(),
        s.state.order(),
        s.since.is_none(),
        s.since,
        &s.sid,
    )
}

/// What a session takes from `claude agents`, or from its file alone.
struct Base {
    sid: String,
    short: Option<String>,
    name: String,
    folder: String,
    cwd: String,
    pid: Option<u32>,
    status: String,
    listed: bool,
}

/// The menu loop body (lines 78-112) for one session.
fn session(inp: &Inputs, base: Base, file: Option<Map<String, Value>>) -> Session {
    let has_file = file.is_some();
    let file = file.unwrap_or_default();
    let get = |k: &str| file.get(k);

    let file_state = text(get("state")).unwrap_or_default();
    let permission = text(get("reason")).as_deref() == Some("permission");
    let mut mission = text(alt(get("mission"), get("mission_guess"))).unwrap_or_default();
    let next = text(get("next")).filter(|n| !n.is_empty());
    let mut since = epoch(get(if permission {
        "notified_at"
    } else {
        "turn_ended_at"
    }));

    // The newer of watchkeeper's time and Claude Code's own (line 95).
    if let (Some(pid), Some(home)) = (base.pid, inp.claude_home) {
        let ms = read_object(&home.join(format!("sessions/{pid}.json")))
            .and_then(|o| epoch(o.get("statusUpdatedAt")));
        if let Some(s) = ms.map(|ms| ms / 1000) {
            if since.is_none_or(|t| s > t) {
                since = Some(s);
            }
        }
    }

    let recorded = get("transcript_path").and_then(Value::as_str);
    let mut found: Option<Option<PathBuf>> = None;
    let mut transcript = || {
        found
            .get_or_insert_with(|| inp.claude_home.and_then(|h| locate(h, &base.sid, recorded)))
            .clone()
    };
    if mission.is_empty() {
        if let Some(p) = transcript() {
            mission = first_prompt(&p).unwrap_or_default();
        }
    }
    if mission.is_empty() {
        mission = base.name.clone();
    }
    let mut tail = Tail::default();
    if inp.read_tail {
        if let Some(p) = transcript() {
            tail = read_tail(&p);
        }
    }

    let stale_minutes = i64::try_from(inp.stale_minutes).unwrap_or(i64::MAX);
    let raw_stale = since.is_some_and(|s| inp.now.saturating_sub(s) / 60 >= stale_minutes);
    let state = classify(&file_state, &base.status, raw_stale);
    let reason = if permission {
        "permission"
    } else if state == State::NeedsYou {
        "question"
    } else {
        ""
    };
    let terminal_obj = get("terminal").and_then(Value::as_object);
    let target = terminal_obj.map(crate::jump::Target::from_terminal);
    let terminal = terminal_obj.map(|t| {
        let s = |k: &str| t.get(k).and_then(Value::as_str).map(String::from);
        Terminal {
            label: s("label"),
            program: s("program"),
            tmux_pane: s("tmux_pane"),
        }
    });

    Session {
        muted: safe_sid(&base.sid) && mute_path(inp.root, &base.sid).exists(),
        stale: raw_stale && state.group() != 4,
        stamp: if state.group() == 1 {
            epoch(get("updated_at"))
        } else {
            None
        },
        started_at: epoch(get("started_at")),
        sid: base.sid,
        short: base.short,
        name: base.name,
        folder: base.folder,
        cwd: base.cwd,
        state,
        reason,
        mission,
        next,
        since,
        terminal,
        has_file,
        ended: file_state == "ended",
        target,
        listed: base.listed,
        jump: None,
        reply_capable: false,
        answer_capable: false,
        tail,
    }
}

/// The last non-empty component of `cwd`; `None` when there is none. The one
/// copy of this rule: callers pick their own fallback (`?`, `session`).
pub fn folder_name(cwd: &str) -> Option<&str> {
    cwd.split('/').rfind(|c| !c.is_empty())
}

fn folder_of(cwd: &str) -> String {
    folder_name(cwd).unwrap_or("?").to_string()
}

/// Epoch seconds as the menu reads them: a JSON integer or a digits-only string.
pub(crate) fn epoch(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => n.as_u64().and_then(|n| i64::try_from(n).ok()),
        Value::String(s) if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => {
            s.parse().ok()
        }
        _ => None,
    }
}

/// A regular file's JSON object: `None` when there is no regular file, an empty
/// object when it can't be read or isn't an object (as jq fails on it).
fn read_object(path: &Path) -> Option<Map<String, Value>> {
    if !path.is_file() {
        return None;
    }
    let mut buf = Vec::new();
    let read = std::fs::File::open(path).and_then(|f| f.take(MAX_FILE + 1).read_to_end(&mut buf));
    if read.is_err() || buf.len() as u64 > MAX_FILE {
        return Some(Map::new());
    }
    match serde_json::from_slice(&buf) {
        Ok(Value::Object(m)) => Some(m),
        _ => Some(Map::new()),
    }
}

/// Every `sessions/<sid>.json`, without the hook's temp files (`<sid>.json.<pid>`).
fn session_files(dir: &Path) -> Vec<(String, Map<String, Value>)> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    rd.flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let sid = name.strip_suffix(".json").filter(|s| safe_sid(s))?;
            Some((sid.to_string(), read_object(&e.path())?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::parse;
    use crate::problems::claude_cannot_list;
    use crate::testutil::{tempdir, TempDir};
    use State::*;

    const NOW: i64 = 1_800_000_000;

    #[test]
    fn folder_name_shared() {
        assert_eq!(folder_name("/home/u/api/"), Some("api"));
        assert_eq!(folder_name("/home/u/api"), Some("api"));
        assert_eq!(folder_name("/"), None);
        assert_eq!(folder_name(""), None);
        assert_eq!(folder_of(""), "?");
    }

    struct Fx {
        _d: TempDir,
        root: PathBuf,
        home: PathBuf,
    }

    impl Fx {
        fn new() -> Fx {
            let d = tempdir();
            let root = d.path().join("wk");
            let home = d.path().join("home/.claude");
            std::fs::create_dir_all(root.join("sessions")).unwrap();
            std::fs::create_dir_all(home.join("sessions")).unwrap();
            Fx { _d: d, root, home }
        }

        fn inputs(&self) -> Inputs<'_> {
            Inputs {
                root: &self.root,
                claude_home: Some(&self.home),
                now: NOW,
                stale_minutes: 15,
                read_tail: false,
            }
        }

        fn file(&self, sid: &str, v: Value) {
            std::fs::write(
                self.root.join(format!("sessions/{sid}.json")),
                v.to_string(),
            )
            .unwrap();
        }

        fn status_updated(&self, pid: u32, ms: i64) {
            std::fs::write(
                self.home.join(format!("sessions/{pid}.json")),
                json!({ "statusUpdatedAt": ms }).to_string(),
            )
            .unwrap();
        }

        fn transcript(&self, project: &str, sid: &str, lines: &[Value]) -> PathBuf {
            let dir = self.home.join("projects").join(project);
            std::fs::create_dir_all(&dir).unwrap();
            let p = dir.join(format!("{sid}.jsonl"));
            let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
            std::fs::write(&p, text).unwrap();
            p
        }
    }

    fn agents(v: Value) -> Vec<Agent> {
        parse(v.to_string().as_bytes()).unwrap()
    }

    fn sids(list: &List) -> Vec<&str> {
        list.sessions.iter().map(|s| s.sid.as_str()).collect()
    }

    fn by_sid<'a>(list: &'a List, sid: &str) -> &'a Session {
        list.sessions.iter().find(|s| s.sid == sid).unwrap()
    }

    #[test]
    fn classify_table() {
        let cases = [
            // 1. file needs-you
            ("needs-you", "idle", false, NeedsYou),
            // 2. agent waiting
            ("", "waiting", false, NeedsYou),
            ("done", "waiting", true, NeedsYou),
            // needs you beats blocked, from either side
            ("needs-you", "blocked", false, NeedsYou),
            ("blocked", "waiting", false, NeedsYou),
            // 3. file or agent blocked
            ("blocked", "idle", false, Blocked),
            ("", "blocked", false, Blocked),
            ("done", "blocked", false, Blocked),
            // 4. agent busy
            ("idle", "busy", false, Working),
            ("", "busy", true, Working),
            // 5. file done
            ("done", "idle", false, Done),
            ("done", "", true, Done),
            // 6. file working: idle once stale
            ("working", "idle", false, Working),
            ("working", "idle", true, Idle),
            // 7. anything else
            ("idle", "idle", false, Idle),
            ("", "unknown", false, Idle),
            ("ended", "", false, Idle),
            // busy against the file
            ("needs-you", "busy", false, NeedsYou),
            ("done", "busy", false, Working),
            ("blocked", "busy", false, Blocked),
            ("working", "busy", true, Working),
        ];
        for (file, agent, stale, want) in cases {
            assert_eq!(
                classify(file, agent, stale),
                want,
                "{file:?} {agent:?} {stale}"
            );
        }
        let all = [NeedsYou, Blocked, Done, Idle, Working];
        let words: Vec<&str> = all.iter().map(|s| s.word()).collect();
        assert_eq!(words, ["needs-you", "blocked", "done", "idle", "working"]);
        let order: Vec<u8> = all.iter().map(|s| s.order()).collect();
        assert_eq!(order, [0, 1, 2, 3, 4]);
        let groups: Vec<u8> = all.iter().map(|s| s.group()).collect();
        assert_eq!(groups, [1, 1, 2, 3, 4]);
    }

    /// The menu fixture of `tests/run.sh` (lines 113-126).
    fn menu_fx() -> (Fx, Vec<Agent>) {
        let fx = Fx::new();
        let a = parse(
            br#"[{"pid":101,"cwd":"/home/u/web-app","kind":"interactive","sessionId":"m-1","name":"web-app-1a","status":"idle"},
 {"pid":102,"cwd":"/home/u/api","kind":"interactive","sessionId":"m-2","name":"api-2b","status":"busy"},
 {"pid":103,"cwd":"/home/u/docs","kind":"interactive","sessionId":"m-3","name":"docs-3c","status":"waiting"},
 {"id":"abcd1234","cwd":"/home/u/infra","kind":"background","sessionId":"m-4","name":"Nightly job","state":"blocked"},
 {"pid":105,"cwd":"/home/u/cli","kind":"interactive","sessionId":"m-5","name":"cli-5e","status":"idle"}]"#,
        )
        .unwrap();
        fx.file(
            "m-1",
            json!({"state": "done", "mission": "fix login redirect", "next": "open PR", "turn_ended_at": NOW - 1200}),
        );
        fx.file(
            "m-5",
            json!({"state": "working", "mission": "long migration", "turn_ended_at": NOW - 120}),
        );
        fx.transcript(
            "-home-u-api",
            "m-2",
            &[
                json!({"type":"user","isMeta":true,"message":{"content":"<command-name>/clear</command-name>"}}),
                json!({"type":"user","message":{"content":[{"type":"text","text":"Διόρθωσε το τεστ επανασύνδεσης στο api, αποτυγχάνει κάθε δεύτερη φορά που τρέχει"}]}}),
            ],
        );
        (fx, a)
    }

    #[test]
    fn menu_fixture() {
        let (fx, a) = menu_fx();
        let list = build(&fx.inputs(), Ok(a.clone()));
        let c = list.counts();
        // The menu title: ✋2 ✅1 ⚙️2 🕸1
        assert_eq!(c.needs_you + c.blocked, 2);
        assert_eq!((c.done, c.working, c.idle, c.stale), (1, 2, 0, 1));
        assert_eq!((c.needs_you, c.blocked), (1, 1));

        let web = by_sid(&list, "m-1");
        assert_eq!(web.folder, "web-app");
        assert_eq!(web.state, Done);
        assert_eq!(web.since, Some(NOW - 1200));
        assert!(web.stale);
        assert_eq!(web.mission, "fix login redirect");
        assert_eq!(web.next.as_deref(), Some("open PR"));

        let api = by_sid(&list, "m-2");
        assert_eq!(api.state, Working);
        assert_eq!(
            api.mission,
            "Διόρθωσε το τεστ επανασύνδεσης στο api, αποτυγχάνει κάθε δε…"
        );

        let docs = by_sid(&list, "m-3");
        assert_eq!((docs.state, docs.reason), (NeedsYou, "question"));
        assert_eq!(docs.mission, "docs-3c");

        let infra = by_sid(&list, "m-4");
        assert_eq!(infra.short.as_deref(), Some("abcd1234"));
        assert_eq!((infra.state, infra.name.as_str()), (Blocked, "Nightly job"));

        let cli = by_sid(&list, "m-5");
        assert_eq!(
            (cli.state, cli.since, cli.stale),
            (Working, Some(NOW - 120), false)
        );

        // Groups in spec order; m-2 has no since, so it is last among the working.
        assert_eq!(sids(&list), ["m-3", "m-4", "m-1", "m-5", "m-2"]);
        // m-2, m-3 and m-4 have no session file.
        assert_eq!(list.problems.len(), 1);
        assert_eq!(list.problems[0].title, "3 sessions started before install");

        // stale_minutes=30: the menu title loses 🕸1.
        let inp = Inputs {
            stale_minutes: 30,
            ..fx.inputs()
        };
        let c = build(&inp, Ok(a)).counts();
        assert_eq!(
            (c.needs_you + c.blocked, c.done, c.working, c.stale),
            (2, 1, 2, 0)
        );
    }

    /// `raw_stale` reaches `classify`, and `stale` is never set in group 4
    /// (menu L108 and L115).
    #[test]
    fn stale_wiring() {
        let fx = Fx::new();
        fx.file(
            "w1",
            json!({"state": "working", "turn_ended_at": NOW - 1200}),
        );
        fx.status_updated(302, (NOW - 1200) * 1000);
        fx.file(
            "n3",
            json!({"state": "needs-you", "turn_ended_at": NOW - 1200}),
        );
        let list = build(
            &fx.inputs(),
            Ok(agents(json!([
                {"sessionId": "w1", "status": "idle"},
                {"sessionId": "b2", "status": "busy", "pid": 302},
                {"sessionId": "n3", "status": "busy"}
            ]))),
        );
        let got = |sid| {
            let s = by_sid(&list, sid);
            (s.state, s.since, s.stale)
        };
        // Says working, nothing happened for 20m: idle and stale.
        assert_eq!(got("w1"), (Idle, Some(NOW - 1200), true));
        // Busy is working, never stale.
        assert_eq!(got("b2"), (Working, Some(NOW - 1200), false));
        // Needs you beats busy, and is stale.
        assert_eq!(got("n3"), (NeedsYou, Some(NOW - 1200), true));
        assert_eq!(list.counts().stale, 2);
    }

    /// `ended` comes from the session file alone; it is not in the JSON.
    #[test]
    fn ended_marks_an_ended_file() {
        let fx = Fx::new();
        fx.file("e", json!({"state": "ended", "cwd": "/w/e"}));
        fx.file("w", json!({"state": "working", "cwd": "/w/w"}));
        let list = build(
            &fx.inputs(),
            Ok(agents(json!([
                {"sessionId": "e", "status": "idle"},
                {"sessionId": "w", "status": "busy"},
                {"sessionId": "x", "status": "idle"}
            ]))),
        );
        let ended = |sid| by_sid(&list, sid).ended;
        assert_eq!((ended("e"), ended("w"), ended("x")), (true, false, false));
        assert!(by_sid(&list, "e").to_json().get("ended").is_none());
    }

    #[test]
    fn fallback_when_claude_fails() {
        let fx = Fx::new();
        fx.file(
            "a",
            json!({"state": "needs-you", "cwd": "/w/a", "turn_ended_at": NOW - 60}),
        );
        fx.file("b", json!({"state": "done", "cwd": "/w/b"}));
        fx.file("c", json!({"state": "ended", "cwd": "/w/c"}));
        // A hook temp file is not a session.
        std::fs::write(
            fx.root.join("sessions/d.json.4242"),
            json!({"state": "needs-you"}).to_string(),
        )
        .unwrap();
        let list = build(&fx.inputs(), Err(claude_cannot_list()));
        assert_eq!(list.problems.len(), 1);
        assert_eq!(list.problems[0].id, "claude_cannot_list");
        assert_eq!(sids(&list), ["a", "b"]);
        assert_eq!(by_sid(&list, "a").state, NeedsYou);
        assert_eq!(by_sid(&list, "b").state, Done);
        assert!(list
            .sessions
            .iter()
            .all(|s| s.has_file && s.short.is_none()));
    }

    #[test]
    fn order_inside_groups() {
        let fx = Fx::new();
        let files = [
            ("d20", "done", Some(NOW - 1200)),
            ("n3", "needs-you", Some(NOW - 180)),
            ("du", "done", None),
            ("b41", "blocked", Some(NOW - 2460)),
            ("d65b", "done", Some(NOW - 3900)),
            ("bu", "blocked", None),
            ("nu", "needs-you", None),
            ("n12", "needs-you", Some(NOW - 720)),
            ("d65a", "done", Some(NOW - 3900)),
        ];
        let mut list_agents = Vec::new();
        for (sid, state, since) in files {
            let mut f = json!({ "state": state });
            if let Some(t) = since {
                f["turn_ended_at"] = json!(t);
            }
            fx.file(sid, f);
            list_agents.push(json!({"sessionId": sid, "status": "idle"}));
        }
        let list = build(&fx.inputs(), Ok(agents(Value::Array(list_agents))));
        // Spec §1: `states.order` comes before `since`, so needs you with an
        // unknown `since` (nu) is last among needs you, still before blocked.
        assert_eq!(
            sids(&list),
            ["n12", "n3", "nu", "b41", "bu", "d65a", "d65b", "d20", "du"]
        );
        // Longest wait: the oldest in group 1, which is not the first row.
        assert_eq!(list.longest_wait().map(|s| s.sid.as_str()), Some("b41"));
        assert!(list.problems.is_empty());

        // Unknown since only when nothing else is known; none without group 1.
        fx.file("x", json!({"state": "needs-you"}));
        let one = build(
            &fx.inputs(),
            Ok(agents(json!([{"sessionId": "du"}, {"sessionId": "x"}]))),
        );
        assert_eq!(one.longest_wait().map(|s| s.sid.as_str()), Some("x"));
        let none = build(&fx.inputs(), Ok(agents(json!([{"sessionId": "du"}]))));
        assert!(none.longest_wait().is_none());
    }

    #[test]
    fn since_takes_newer() {
        let fx = Fx::new();
        fx.file("p1", json!({"state": "idle", "turn_ended_at": NOW - 600}));
        fx.status_updated(201, (NOW - 60) * 1000);
        fx.file(
            "p2",
            json!({"state": "needs-you", "reason": "permission", "notified_at": NOW - 30, "turn_ended_at": NOW - 10}),
        );
        fx.file("p3", json!({"state": "done", "turn_ended_at": "12x"}));
        fx.file("p4", json!({"state": "done", "turn_ended_at": "1234"}));
        fx.file("p5", json!({"state": "done", "turn_ended_at": NOW - 30}));
        fx.status_updated(205, (NOW - 600) * 1000);
        fx.file("p6", json!({"state": "done", "turn_ended_at": -5}));
        fx.status_updated(207, (NOW - 90) * 1000 + 999);
        let list = build(
            &fx.inputs(),
            Ok(agents(json!([
                {"sessionId": "p1", "pid": 201},
                {"sessionId": "p2"},
                {"sessionId": "p3"},
                {"sessionId": "p4"},
                {"sessionId": "p5", "pid": 205},
                {"sessionId": "p6"},
                {"sessionId": "p7", "pid": 207}
            ]))),
        );
        let since = |sid| by_sid(&list, sid).since;
        assert_eq!(since("p1"), Some(NOW - 60));
        assert_eq!(since("p2"), Some(NOW - 30));
        assert_eq!(by_sid(&list, "p2").reason, "permission");
        assert_eq!(since("p3"), None);
        assert_eq!(since("p4"), Some(1234));
        assert_eq!(since("p5"), Some(NOW - 30));
        assert_eq!(since("p6"), None);
        assert_eq!(since("p7"), Some(NOW - 90));
    }

    #[test]
    fn hostile_ids() {
        let fx = Fx::new();
        // Planted one level above sessions/ and above state/muted/.
        std::fs::write(
            fx.root.join("x.json"),
            json!({"state": "needs-you", "mission": "PLANTED", "turn_ended_at": NOW - 5000})
                .to_string(),
        )
        .unwrap();
        std::fs::create_dir_all(fx.root.join("state/muted")).unwrap();
        std::fs::write(fx.root.join("state/x"), "").unwrap();
        let list = build(
            &fx.inputs(),
            Ok(agents(
                json!([{"sessionId": "../x", "status": "idle", "name": "evil"}]),
            )),
        );
        let s = &list.sessions[0];
        assert_ne!(s.mission, "PLANTED");
        assert_eq!(s.mission, "evil");
        assert_eq!(
            (s.state, s.since, s.has_file, s.muted),
            (Idle, None, false, false)
        );
        assert_eq!(list.problems[0].id, "sessions_before_install");

        let a = agents(json!([{"sessionId": "s", "id": "a b"}, {"sessionId": "t", "id": "../a"}]));
        assert_eq!((a[0].short.as_deref(), a[1].short.as_deref()), (None, None));
    }

    #[test]
    fn name_and_folder_like_menu() {
        let fx = Fx::new();
        fx.file("f2", json!({"state": "done", "cwd": "/w/from-file"}));
        let list = build(
            &fx.inputs(),
            Ok(agents(json!([
                {"sessionId": "q1", "status": "idle"},
                {"sessionId": "f2", "status": "idle", "name": "n2"},
                {"sessionId": "q3", "cwd": "/w/p/", "name": ""},
                {"sessionId": "q4", "cwd": "/"}
            ]))),
        );
        let q1 = by_sid(&list, "q1");
        assert_eq!(
            (
                q1.name.as_str(),
                q1.folder.as_str(),
                q1.cwd.as_str(),
                q1.mission.as_str()
            ),
            ("?", "?", "", "?")
        );
        // A listed session takes cwd from the agent only.
        let f2 = by_sid(&list, "f2");
        assert_eq!((f2.folder.as_str(), f2.cwd.as_str()), ("?", ""));
        let q3 = by_sid(&list, "q3");
        assert_eq!((q3.name.as_str(), q3.folder.as_str()), ("", "p"));
        assert_eq!(by_sid(&list, "q4").folder, "?");

        let fx = Fx::new();
        fx.file("f1", json!({"state": "done", "cwd": "/w/proj"}));
        let list = build(&fx.inputs(), Err(claude_cannot_list()));
        let f1 = by_sid(&list, "f1");
        assert_eq!(
            (f1.folder.as_str(), f1.name.as_str(), f1.cwd.as_str()),
            ("proj", "proj", "/w/proj")
        );
    }

    #[test]
    fn stale_minutes_env() {
        let cfg = Config::parse("stale_minutes=20\n");
        let with = |v: Option<&'static str>, cfg: &Config| {
            stale_minutes(
                &move |k| {
                    (k == "WATCHKEEPER_STALE_MIN")
                        .then(|| v.map(String::from))
                        .flatten()
                },
                cfg,
            )
        };
        assert_eq!(with(Some("30"), &cfg), 30);
        assert_eq!(with(Some("abc"), &cfg), 15);
        assert_eq!(with(Some(""), &cfg), 20);
        assert_eq!(with(None, &cfg), 20);
        assert_eq!(with(None, &Config::parse("stale_minutes=1x\n")), 15);
        assert_eq!(with(None, &Config::default()), 15);
    }

    #[test]
    fn session_json_shape() {
        let fx = Fx::new();
        fx.file(
            "j1",
            json!({"state": "needs-you", "reason": "permission", "mission": "ship it", "next": "say yes",
                   "notified_at": NOW - 120, "started_at": NOW - 3600, "updated_at": NOW - 120,
                   "transcript_path": "/nonexistent/j1.jsonl",
                   "terminal": {"program": "TestTerm", "tty": "/dev/ttys999", "label": "tab 2"}}),
        );
        fx.transcript(
            "p",
            "j1",
            &[
                json!({"type":"assistant","timestamp":"2027-01-15T08:00:00Z","message":{"content":[
                {"type":"text","text":"Ready. Run the migration now?"},
                {"type":"tool_use","id":"t1","name":"Bash","input":{"command":"make migrate"}}]}}),
            ],
        );
        std::fs::create_dir_all(fx.root.join("state/muted")).unwrap();
        std::fs::write(fx.root.join("state/muted/j1"), "").unwrap();
        let inp = Inputs {
            read_tail: true,
            ..fx.inputs()
        };
        let a = agents(json!([
            {"sessionId": "j1", "id": "j1short", "name": "proj-1", "cwd": "/w/proj", "status": "idle"},
            {"sessionId": "j2", "status": "busy"}
        ]));
        let list = build(&inp, Ok(a.clone()));
        let at = crate::transcript::parse_rfc3339("2027-01-15T08:00:00Z").unwrap();
        let j = list.sessions[0].to_json();
        let keys: Vec<&str> = j.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            [
                "sid",
                "short",
                "name",
                "folder",
                "cwd",
                "group",
                "state",
                "reason",
                "mission",
                "next",
                "since",
                "stale",
                "muted",
                "started_at",
                "stamp",
                "terminal",
                "capabilities",
                "permission",
                "last_reply",
                "last_reply_at",
                "question"
            ]
        );
        // Compared as text: `Value` equality ignores key order.
        assert_eq!(
            j.to_string(),
            json!({
                "sid": "j1", "short": "j1short", "name": "proj-1", "folder": "proj", "cwd": "/w/proj",
                "group": 1, "state": "needs-you", "reason": "permission", "mission": "ship it",
                "next": "say yes", "since": NOW - 120, "stale": false, "muted": true,
                "started_at": NOW - 3600, "stamp": NOW - 120,
                "terminal": {"label": "tab 2", "program": "TestTerm", "tmux_pane": null},
                "capabilities": {"jump": null, "reply": false, "answer": false},
                "permission": {
                    "tool": "Bash",
                    "input": "make migrate",
                    "always_rule": "Bash(make migrate:*)",
                    "rule_file": ".claude/settings.local.json"
                },
                "last_reply": "Ready. Run the migration now?",
                "last_reply_at": at,
                "question": "Run the migration now?"
            })
            .to_string()
        );

        let k = list.sessions[1].to_json();
        assert_eq!(
            k.to_string(),
            json!({
                "sid": "j2", "short": null, "name": "?", "folder": "?", "cwd": "", "group": 4,
                "state": "working", "reason": "", "mission": "?", "next": null, "since": null,
                "stale": false, "muted": false, "started_at": null, "terminal": null,
                "capabilities": {"jump": null, "reply": false, "answer": false}
            })
            .to_string()
        );

        // Without read_tail no transcript text is read.
        let quiet = build(&fx.inputs(), Ok(a));
        let q = quiet.sessions[0].to_json();
        for k in ["permission", "last_reply", "last_reply_at", "question"] {
            assert!(q.get(k).is_none(), "{k}");
        }
    }
}
