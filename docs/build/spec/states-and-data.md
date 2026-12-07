# Spec: states and data

What every surface (menu bar app, terminal app, notifications, CLI) agrees on. If code and this file disagree, fix the code or update this file in the same PR.

Marks: **(today)** exists in the repo now. **(new)** is added by the plan in `../IMPLEMENTATION.md`. **(M2)** is added or changed by the agent milestone.

## 1. Session states

| State | Glyph / icon | Comes from |
|-------|--------------|-----------|
| needs you | `▲` / `icons/state-needs-you.svg` | status line says `needs-you`; or a `Notification` hook (a question, or a permission prompt: `reason: permission`); or `claude agents` reports `waiting` **(today)** |
| blocked | `■` / `icons/state-blocked.svg` | status line says `blocked`; or `claude agents` reports `blocked` **(today)** |
| done | `✓` / `icons/state-done.svg` | status line says `done` **(today)** |
| working | `●` / `icons/state-working.svg` | `claude agents` reports `busy` **(today)** |
| idle | `○` / `icons/state-idle.svg` | no status line, or it says working but nothing is happening **(today)** |

**Stale** is a modifier, not a state: a session that isn't working and hasn't changed for `stale_minutes` (default 15). Surfaces show the age in orange; the terminal app also prefixes it with `~` (for example `~41m`).

**Groups and order** (same everywhere):
1. needs you + blocked
2. done
3. idle
4. working

Inside a group:
1. first by `tokens.json` → `states.order` (needs you before blocked)
2. then longest wait first (oldest `since`), with an unknown `since` last
3. then `sid`

The menu script keeps `claude agents` order inside a group; this rule wins (native plan, Part A item 4).

The group numbers are 1–4: the JSON `group` field, the Rust code and all text use them. The menu script numbers its buckets 0–3 internally (`b0`–`b3`); that numbering stays inside the script.

**Counts**:
- The menu bar's amber number is the size of group 1.
- "Longest wait" is the oldest session in group 1, shown once it is stale.

**The `reason` field** distinguishes a permission prompt (`permission`) from a question. Surfaces show "permission?" or "Wants to run …" for it.

The source of truth for how the state is computed today is `scripts/watchkeeper.sh` (hook side) and `menubar/watchkeeper.30s.sh` (merge with `claude agents --json` and `~/.claude/sessions/<pid>.json`). M1 moves the merge into `wk-core::sessions` with the same results.

## 2. Files under `~/.claude/watchkeeper/` (`WATCHKEEPER_DIR` overrides)

| Path | What | |
|------|------|--|
| `config` | `key=value` lines, `#` comments. Values may not contain spaces (the reader strips them). See `settings.md`. | today |
| `sessions/<session_id>.json` | one file per session, written by the hook (write to a temp file, then rename). Fields include `session_id`, `cwd`, `transcript_path`, `state`, `reason`, `mission`, `next`, `mission_guess`, `started_at`, `updated_at`, `turn_ended_at`, `source`. **(M2)** The optional `sdk` is `true` for a `claude -p` run: the hook writes it when the entrypoint starts with `sdk` and `WATCHKEEPER_FORCE` is unset, and removes it on any other event, so a scripted session later resumed in the terminal pings again. The agent never pings for or logs a session that carries it. Read `scripts/watchkeeper.sh` for the full list before changing it. | today |
| `state/pause_until` | epoch seconds; pings paused until then | today |
| `state/sent-YYYYMMDD` | one line per ping sent that day (daily cap), kept 3 days | today |
| `logbook/YYYY-MM-DD.md` and `logbook/data/YYYY-MM-DD/<sid>.json` | the logbook | today |
| `sessions/<id>.json` → `terminal` | where the session runs (below) | new |
| `events/YYYY-MM-DD.jsonl` | append-only event log (below), kept `logbook_days` (at least 8 days, so the agent's duplicate check never loses a file), pruned by the hook at `SessionStart` (M1) and **(M2)** by the agent once a day | new |
| `state/muted/<sid>` | pings muted for one session; removed at `SessionEnd` | new |
| `rules` | per-folder notification rules (see `settings.md`) | new |
| `agent.sock` | local API of the background agent, mode 0600 | new |
| `state/status.cache` | counts for `status --tmux` and `--prompt` (M1) | new |
| `bin/watchkeeper` | the binary, owned by `install.sh` (M1) | new |
| `state/pings/<sid>@<stamp>@<key>` | the ping ledger (§6.7), written by the agent and by `dispatch.sh`; files older than 8 days are removed | M2 |
| `state/agent_since` | epoch seconds of the agent's first start, written once (§6.1) | M2 |
| `state/agent.lock` | the agent's single-instance lock | M2 |
| `state/digest-YYYYMMDD` | that day's Slack daily summary, taken by the agent (`O_EXCL`): `{at}` while sending, then `{at} sent`, `{at} empty` or `{at} failed:<n>`. A failed send is tried again 5 minutes later, 3 tries in all. A claim left at `{at}` by a killed agent is removed at the next agent start, so that day's summary is sent then. Kept 8 days. | M8 |

Secrets never live in these files. Today the Slack webhook link is in the macOS Keychain, or on Linux in a file only the user can read. The new Slack app tokens go to the same place.

## 3. `terminal` object (new, written at `SessionStart`)

Recorded from the environment the hook inherits from Claude Code. Every field is optional.

```json
"terminal": {
  "program": "iTerm.app",            // TERM_PROGRAM
  "tty": "/dev/ttys004",             // tty of the Claude Code process
  "tmux_pane": "%12",                // TMUX_PANE (only when TMUX is set)
  "iterm_session": "w0t2p0:6F1C…",   // ITERM_SESSION_ID
  "apple_terminal_session": "…",     // TERM_SESSION_ID
  "wezterm_pane": "3",               // WEZTERM_PANE
  "kitty_window": "1",               // KITTY_WINDOW_ID
  "tmux_socket": "/tmp/tmux-501/default", // $TMUX up to its first comma (only when TMUX is set) (M3)
  "kitty_listen_on": "unix:/tmp/kitty",   // KITTY_LISTEN_ON (M3)
  "label": "iTerm2 · tab 3"          // human label shown in the UI; computed, may be refined later
}
```

Check by hand in M0 that each variable really reaches the hook in that terminal. Write down what you find in the PR.

## 4. The session list (new)

`watchkeeper sessions --json` (M1) and the agent's `snapshot` (M2) return the same shape: one object per session, already sorted. The example below is a shape example: one object shows every field.

```json
{
  "sid": "7c2e91f0-4b1d-4e8a-9c3f-2d61b0a7e5c4",
  "short": "7c2e",
  "name": "docs",
  "folder": "docs",
  "cwd": "/Users/you/code/docs",
  "group": 1,
  "state": "needs-you",
  "reason": "question",
  "mission": "update API reference",
  "next": "approve the new endpoint table",
  "since": 1764847200,
  "stale": false,
  "muted": false,
  "started_at": 1764845400,
  "stamp": 1764847200,
  "logbook_due_at": 1764850800,
  "terminal": { "label": "iTerm2 · tab 3", "program": "iTerm.app", "tmux_pane": null },
  "capabilities": { "jump": null, "reply": false, "answer": false },
  "pings": {
    "sent": [ { "level": 1, "at": 1764847800, "channels": ["desktop", "slack"] } ],
    "next": { "level": 2, "due": 1764849000 },
    "steps": [
      { "level": 1, "minutes": 10, "due": 1764847800, "channels": ["desktop", "slack"], "sent_at": 1764847800 },
      { "level": 2, "minutes": 30, "due": 1764849000, "channels": ["desktop", "slack"] },
      { "level": 3, "minutes": 90, "due": 1764852600, "channels": ["desktop", "slack"] }
    ]
  },
  "permission": { "tool": "Bash", "input": "npm run migrate -- --env=staging", "always_rule": "Bash(npm run migrate:*)", "rule_file": ".claude/settings.local.json" },
  "last_reply": "I've regenerated the endpoint table …",
  "last_reply_at": 1764847195,
  "question": "Should I mark the old ones deprecated, or remove them from the reference?"
}
```

| Field | Type | Always present | Source | Milestone |
|-------|------|----------------|--------|-----------|
| `sid` | string | yes | `claude agents` `sessionId`; when `claude agents` fails, the session file's name (`sessions/<sid>.json`) | M1 |
| `short` | string or null | yes | `claude agents` `id` | M1 |
| `name` | string | yes | `claude agents` `name`; when `claude agents` lists the session without a `name`, `"?"`; when `claude agents` fails, `folder` | M1 |
| `folder` | string | yes | last non-empty component of `cwd` | M1 |
| `cwd` | string | yes | `claude agents` `cwd`, else `""`; the session file's `cwd` only when `claude agents` fails | M1 |
| `group` | number 1–4 | yes | §1 | M1 |
| `state` | `needs-you` \| `blocked` \| `done` \| `idle` \| `working` | yes | §1 and the merge rule below | M1 |
| `reason` | string | yes | session file | M1 |
| `mission` | string | yes | session file, transcript, `name` | M1 |
| `next` | string or null | yes | session file `next` | M1 |
| `since` | number or null | yes | session file and `~/.claude/sessions/<pid>.json` | M1 |
| `stale` | boolean | yes | `since`, `stale_minutes`, `group` | M1 |
| `muted` | boolean | yes | `state/muted/<sid>` | M1 |
| `started_at` | number or null | yes | session file | M1 |
| `terminal` | object or null | yes | session file `terminal` | M1 |
| `capabilities` | object | yes | M3: `jump`; M9: `reply`, `answer` | M1 |
| `stamp` | number | no | session file `updated_at`, only in group 1 | M1 |
| `logbook_due_at` | number | no | agent | M2 |
| `pings` | object | no | agent | M2 |
| `permission` | object | no | transcript (`tool`, `input`); `always_rule` and `rule_file` in M9 | M1, M9 |
| `last_reply` | string | no | transcript tail | M1 |
| `last_reply_at` | number | no | transcript tail | M1 |
| `question` | string | no | transcript tail | M1 |

Rules:

- **Always present:** `sid`, `short`, `name`, `folder`, `cwd`, `group`, `state`, `reason`, `mission`, `next`, `since`, `stale`, `muted`, `started_at`, `terminal`, `capabilities`. `short`, `next`, `since`, `started_at` and `terminal` may be `null`.
- **Optional** (absent until known, or until their milestone):
  - `stamp` (M1): the session file's `updated_at` while the session is in group 1.
  - `logbook_due_at` and `pings` (M2), filled by the agent:
    - **`logbook_due_at`:** `stamp + logbook_after·60` while an idle entry is pending.
    - **`pings`,** present when the session has a live chain for its stamp:
      - `steps` follows the step list. `due = stamp + minutes·60`; `sent_at` is the ledger time of a step whose outcome is `sent:…` or `bash` (taken by `dispatch.sh`).
      - `next` is the step the chain fires next, or `null`.
      - `sent` is `[{level, at, channels}]` from the same ledger records (`channels` is `[]` for `dispatch.sh`'s).
  - `permission`: M1 fills `tool` and `input` from the transcript, only when `reason` is `permission`; `always_rule` and `rule_file` come in M9.
  - `last_reply`, `last_reply_at`, `question` (M1): from the transcript tail; filled by `sessions --json`, `status --json` and the agent's `snapshot` only.
- `group`: 1–4, the §1 numbering (1 needs you + blocked, 2 done, 3 idle, 4 working).
- `state`: JSON values use hyphens (`needs-you`); `tokens.json` keys use underscores (`needs_you`, `blocked`, `done`, `idle`, `working`). Map by replacing `-` with `_`. The §1 order rule reads `tokens.json` → `states.order` through that mapping.
- `state` and `group` when a session file and a `claude agents` entry are merged: port the branches of `menubar/watchkeeper.30s.sh` lines 101-109, first match wins. `wstate` is the session file's `state`, `st` the agent's `status` (else `state`, else `unknown`):
  1. `wstate` is `needs-you`: needs you, group 1
  2. `st` is `waiting`: needs you, group 1
  3. `wstate` or `st` is `blocked`: blocked, group 1
  4. `st` is `busy`: working, group 4
  5. `wstate` is `done`: done, group 2
  6. `wstate` is `working`: working, group 4, but idle, group 3, when `stale` (it says working but nothing happens)
  7. otherwise: idle, group 3
- `reason`: `permission` when the session file says so; `question` for any other needs you; `""` otherwise.
- `name`, `cwd` and `folder` follow the menu script (lines 70-71) for a session `claude agents` lists:
  - `name`: the agent's `name`, else `"?"`
  - `cwd`: the agent's `cwd`, else `""`
  - `folder`: the last non-empty component of `cwd`, else `"?"`

  A session read from its file alone (the fallback when `claude agents` fails) takes `cwd` from the file, and its `name` is its folder.
- `short`: the `claude agents` `id` when it matches `[A-Za-z0-9._-]+`, else `null`.
- `terminal`: the session file's `terminal`, reduced to `label`, `program` and `tmux_pane` (each a string or `null`); `null` when the file has none. Other keys the hook stores (`tty`, terminal session ids) stay on disk. Later milestones may add optional keys.
- `since`: the newer of:
  - the session file's `notified_at` when `reason` is `permission`, else its `turn_ended_at`
  - `~/.claude/sessions/<pid>.json` → `statusUpdatedAt` / 1000
- `mission`, first that applies:
  1. the session file's `mission`, else its `mission_guess` (jq `//`)
  2. if that is empty, the transcript's first prompt
  3. else `name`
- `stale`: `since` is known, `(now − since) / 60 ≥ stale_minutes`, and `group ≠ 4`.
- `capabilities.jump`: `tmux`, `iterm2`, `terminal`, `wezterm`, `kitty` or `null`. It comes from the recorded `terminal`, the platform and the tools on `PATH`, never by starting a process. It is `null` without a session file, for an ended session, and for terminals that only have the fallback (`IMPLEMENTATION.md` §6). `reply` and `answer`: `false` until M9.
- `last_reply`: the last assistant text, with footer lines removed, at most 2000 characters (cut at the start with `…`). `last_reply_at` is its time.
- `question`: the last sentence ending in `?` of that text, outside code fences, at most 2 lines, clipped to 200 characters.
- None of `last_reply`, `last_reply_at`, `question` or `permission` is ever stored.
- Which command prints what:
  - `watchkeeper sessions --json` prints the array.
  - `watchkeeper status --json` prints `{"sessions": [...], "problems": [...]}`.
  - The M2 `snapshot` adds `signals`.

Surfaces must cope with a missing optional field by hiding the part that needs it.

## 5. Events log (new)

`events/YYYY-MM-DD.jsonl`, one JSON object per line, appended with `>>`. Keep each line under 4 KB so appends stay atomic. Keep files for max(`logbook_days`, 8) days (M2: at least 8, so the agent's duplicate check never loses a file).

| kind | fields | written by |
|------|--------|-----------|
| `state` | `sid`, `state`, `reason` | hook, on a change only; (M2) also the agent, for the `working` and `idle` changes it sees in `claude agents` |
| `ping_scheduled` | `sid`, `folder`, `stamp`, `level`, `due`, `channels` (M2: `folder` and `stamp` added) | agent |
| `ping_sent` | `sid`, `folder`, `stamp`, `level`, `minutes`, `state`, `wait`, `channels`, `catch_up?` (M2). `channels` lists the channels that accepted it. | agent |
| `ping_skipped` | `sid`, `folder`, `stamp`, `level`, `why`: `paused` / `quiet_hours` / `daily_cap` / `muted` / `rule` / `failed` (M2), `catch_up?` (M2) | agent |
| `test_sent` | `channel`, `ok` (M2) | agent |
| `logbook` | `sid`, `stamp`, `reason` (M2: `stamp` and `reason` added) | agent (M2) |
| `muted` | `sid`, `on` | agent |
| `reply_sent` | `sid`, `via`: `tui` / `menu` / `banner` (never the text) | agent (M9) |
| `prompt_answered` | `sid`, `choice`: `allow_once` / `always_allow` / `deny` | agent (M9) |
| `slack_posted` | `sid`, `stamp`, `channel`, `ts`, `thread_ts`, `folder`, `state`, `reason`, `first_wait`, `token?` (app mode, so updates can find the message). `token` is the random value of the message's Mute button, present only when the button was posted; a click is mapped back to `sid` through this event, so the session id never goes to Slack. | agent (M8) |
| `slack_answered` | `sid`, `stamp`, `ts` (the first message was edited and the thread told) | agent (M8) |
| `digest_sent` | `date`, `count`, `ok` | agent (M8) |

`dispatch.sh` writes no events; it writes the ledger. The agent counts its own `ping_*` and `logbook` events as taken steps, so a wiped ledger never re-sends (§6.7).

Every line has `at` (epoch seconds) and `kind`. The state history (Session screen), the sent and scheduled lists (Signals, menu), and the daily summary are all read from here.

## 6. How pings are scheduled

Before M2 this lived only in `scripts/dispatch.sh` (sleeping background timers). From M2 the agent owns it, and `dispatch.sh` stays as the fallback when no agent is running. The agent's rules (M2) are:

1. **Who pings.** A session pings only when all of these hold:
   - it carries no `sdk` mark (§2)
   - its stamp (`updated_at`) is not older than `state/agent_since`, so old files at install are left to `dispatch.sh` and nothing bursts; after that, every restart catches up everything since
   - its stamp is within 7 days (604800 s) of now, so a crashed session left waiting for a week stays quiet, and the ledger's prune can never re-arm it
   - its last write was a `Stop` (`turn_ended_at == updated_at`) or a permission prompt (`reason: permission` and `notified_at == updated_at`), which are the moments the hook calls `dispatch.sh`; a resume or compact on a waiting session pings nothing
   - the trigger is on in `notify_on`: needs you gives `question` or `permission`, blocked gives `blocked`; or the session is done and `notify_done=1` (`finishes`, which ignores `notify_on`)
2. **The steps,** first that applies:
   - a folder rule's `now` gives one step at 0 minutes, on the rule's channels
   - else a valid `notify_steps`
   - else `notify_after` plus `notify_repeat` (sorted, repeats dropped)

   Channels are always intersected with `notify`, the master switch, so `notify=none` pings nothing (Decision 10). `finishes` uses the same steps, reminders included, as `dispatch.sh` does.
3. **The chain.** It is `dispatch.sh`'s: fire the first step not yet taken, late if need be. After a step is taken at `t` (sent or skipped), the next is the first later step due after `t`. So after a sleep there is one ping, and missed reminders are skipped. At most one action per session per tick. Muting does not stop the chain: a muted step is skipped and logged, and unmuting resumes at the next step still ahead. (`dispatch.sh` stops for good at the first muted step.)
4. **Conditions at due time, in order:**
   - the session still has the same stamp (any state change cancels everything)
   - it isn't muted
   - no folder rule says `never`
   - pings aren't paused
   - it isn't quiet hours or a quiet day (`quiet_all_day`)
   - the daily cap isn't reached (`state/sent-YYYYMMDD` lines)

   The first one that fails skips the step, logs `ping_skipped` with its `why`, and takes the step. Muted and `never` sessions are not listed in `signals.scheduled`.
5. **Quiet catch-up.** Skipped pings are not lost to quiet hours. When quiet hours or a quiet day end, a session that is still waiting gets **one** catch-up ping, and only if its latest step was skipped for quiet. It uses that step's channels. Mute, rules, pause and the daily cap still apply. A step that comes due exactly when quiet ends takes its place. Steps skipped for pause or the daily cap are not caught up.
6. **The logbook.** An idle entry is written at `stamp + logbook_after·60` after a `Stop`, unless the state is `working` or `ended`. An ended entry is written as soon as the state is `ended`. Each is taken once, through the ledger.
7. **The ledger.**
   - It lives at `state/pings/<sid>@<stamp>@<key>`. The `key` is `n<level>` (a step), `q<level>` (the quiet catch-up for that step), `l` (the idle logbook entry), `e` (the ended entry) or (M8) `sa` (the Slack "answered" edit of an app-mode thread).
   - **Taking a step** means creating its file exclusively (`O_EXCL`; bash `set -C`). The agent writes `{at}`, then replaces it with `{at} {outcome}` once settled. `dispatch.sh` writes `{at} bash` and never settles. Both senders take a step before they send or write, so they never both act.
   - The outcome is `sent:desktop`, `sent:slack` or `sent:desktop+slack`; `failed`, `paused`, `quiet_hours`, `daily_cap`, `muted` or `rule` (the skip reasons); `skipped` (the session changed before the send); `bash`; or `done` (a logbook entry the agent wrote, or a Slack thread marked answered). An `sa` claim whose send failed holds `failed:<n>:<answered_at>:<left>`: `n` tries so far, the time the agent first saw the answer, and the parts still owed (`edit`, `reply` or `edit+reply`). The agent tries only those parts again 5 minutes later, 3 tries in all, and the edit's chip and the reply always show the answer's time and wait. `sa` is taken only once the session got a real answer (it is no longer waiting, and not ended or gone).
   - **Events count too.** The agent also reads the `ping_sent`, `ping_skipped` and `logbook` events it wrote (every daily events file from the oldest live stamp's local day through today). Each event for `(sid, stamp, level)` counts as a taken step, and a `ping_*` event with `catch_up: true` counts as that level's catch-up. A missing or wiped ledger therefore never re-sends.
   - **A kill between claim and send:** at service start the agent removes its own unsettled claims (content `{at}` alone) for live sessions, (M8) every unsettled `sa` claim and an unsettled `state/digest-YYYYMMDD`, and those are taken again in the first tick. `dispatch.sh` claims are never retried, and `agent --once` never retries.
   - **Pruning:** once a day the agent removes every file of a `(sid, stamp)` that is neither a live session's (its session file there with that `updated_at`) nor (M8) a Slack thread's (a `slack_posted` event of the last week for that `sid` and `stamp`). It keeps every key of such a pair. Both the agent and `dispatch.sh` remove files older than 8 days.
8. **The fallback.** While no agent runs, `dispatch.sh` takes steps through the same ledger. It does not read the M2 keys (`notify_on`, `notify_steps`, `quiet_all_day`, `rules`): it pings by `notify_after` and `notify_repeat`, even for a `never` folder.

Finished sessions (the earlier §6.5, kept): `finishes` (`notify_done=1`) is one ping when a session becomes done. Never reminders.

Open (M2): both senders still send reminders for a finished session, as `dispatch.sh` always has. Switching both to 'once' together is an open item for the maintainer.

## 7. Problems and doctor checks

`problems[]` (in `status --json`): `{id, severity: error|warn|info, title, detail, fix_command?, action: copy|doctor|slack_setup}`. The M1 problems:

| id | severity | title | detail | fix_command | action |
|----|----------|-------|--------|-------------|--------|
| `claude_missing` | error | Claude Code not found | Install it, then run the watchkeeper installer again. | — | doctor |
| `claude_cannot_list` | error | Claude Code can't list sessions | Update Claude Code, then open this menu again. | `claude update` | copy |
| `sessions_before_install` | info | {n} sessions started before install (`1 session …` for one) | They show up fully after a restart, or resume them with claude -r. | — | doctor |

`doctor` returns `{checked_at, checks: [{id, ok, level: ok|info|warn|error, title, detail, fix_command?}]}`. `checked_at` is a number, epoch seconds, like `since` and `started_at`. `ok` is `level == "ok"`.

In the table: `{root}` is the data folder (`WATCHKEEPER_DIR`, else `~/.claude/watchkeeper`); `{home}` is the user's home folder (`HOME`). The plugin folder is the first entry's `installPath` for `watchkeeper@claude-watchkeeper` in `{home}/.claude/plugins/installed_plugins.json` (the installed copy). `{plugin version}` is `version` in its `.claude-plugin/plugin.json`. The plugin is off only when `{home}/.claude/settings.json` has `enabledPlugins["watchkeeper@claude-watchkeeper"]` set to `false`; a missing key or file means on. `{version}` of `watchkeeper` is the version compiled into the binary (the crate version). `{n} hooks` counts the hook commands in the plugin's `hooks/hooks.json` (every object in a `hooks` array under an event).

The checks, in order, with their exact words (the `doctor` command implements them; `copy.rs` holds the words):

| id | runs when | ok: title · detail | otherwise |
|----|-----------|--------------------|-----------|
| `claude` | always | `Claude Code lists sessions` · `claude agents` | error `Claude Code not found` · `Install it, then run the watchkeeper installer again.`; error `Claude Code can't list sessions` · `Update Claude Code, then run the checks again.`, fix `claude update` |
| `jq` | always, except on Linux when `{root}/bin/watchkeeper` and the systemd unit exist, or on macOS when `{root}/bin/watchkeeper`, the launchd plist, and `Watchkeeper.app` exist | `jq` · the path found: `PATH`, `/usr/bin/jq`, `/opt/homebrew/bin/jq`, `/usr/local/bin/jq`, `{root}/bin/jq` (as `find_jq` in `install.sh`) | error `jq is missing` · `Run the watchkeeper installer again.` |
| `plugin` | always | `plugin watchkeeper {version}` · `{n} hooks` | error `watchkeeper plugin not found` · `Run the watchkeeper installer again.` (no installed entry, no file, bad JSON); error `plugin watchkeeper is off` · `Switch it on again.`, fix `claude plugin enable watchkeeper@claude-watchkeeper` |
| `binary` | always | `watchkeeper {version}` · `hooks run in the binary` when `{root}/bin/watchkeeper` is an executable file, else `hooks run in bash` | warn `watchkeeper {version} doesn't match the plugin {plugin version}` · `Run the watchkeeper installer again.` (no compare without the plugin) |
| `agent` (M2) | `{root}/bin/watchkeeper` is an executable file | `agent {version}` · `running`. The agent answers `version` within 200 ms. | warn, when the service file exists: `agent is not running` · `Pings use the bash timers until it starts again.`, fix `launchctl kickstart gui/$(id -u)/{label}` on macOS or `systemctl --user start watchkeeper-agent.service` on Linux; info, without the service file: `agent not installed` · `Pings use the bash timers. Run the watchkeeper installer again to add it.` |
| `menu_bar` | macOS, and `/Applications/Watchkeeper.app` or `{home}/Applications/Watchkeeper.app` exists | `menu bar` · `Watchkeeper.app is running` (`/usr/bin/pgrep -x Watchkeeper` exits 0) | warn `menu bar` · `Watchkeeper.app is not running. Open it from Applications.` |
| `desktop` | always | macOS `Mac notifications` · `on`; Linux `Desktop notifications` · `on` | info, same title · `off` when `notify` has no `desktop` (`macos` counts as `desktop`); Linux warn `Desktop notifications` · `notify-send is missing` |
| `slack` | `notify` has `slack` | `Slack link` · `in Keychain`, or `in a secret file` | error `Slack link is missing` · `Run the installer with --notifications to connect it again.`; warn `Slack link` · `the secret file can be read by others`, fix `chmod 600 {path}` |
| `slack` (M8, `slack_mode=app`, in place of the row above) | `notify` has `slack` | `Slack app` · `in Keychain`, or `in a secret file` (bot token, app-level token and channel all found) | error `Slack app tokens are missing` · `Run the installer with --notifications to connect it again.`; warn `Slack app` · `the secret file can be read by others`, fix `chmod 600 {path}` |
| `slack_fallback` (M8) | `notify` has `slack` and `slack_mode=app` | `Slack link for the bash timers` · `in Keychain`, or `in a secret file` | with the `agent` check ok: info `No Slack link for the bash timers` · `While the agent is down, Slack gets no pings. To add one, run the installer with --notifications, choose 2 or 3, then 5 or 6.`; otherwise (no binary, or the agent not running): warn `No Slack link for the bash timers` · `The agent is not running, so Slack gets no pings. Start it, or add a link: run the installer with --notifications, choose 2 or 3, then 5 or 6.`; warn `Slack link for the bash timers` · `the secret file can be read by others`, fix `chmod 600 {path}` |
| `before_install` | the `sessions_before_install` problem is in the list | — | info `{n} sessions started before install` (`1 session …`) · `They show up fully after a restart, or resume them with claude -r.` |

In the `agent` row, `{label}` is the LaunchAgent label from `IMPLEMENTATION.md` §4 M2. The service file is `{home}/Library/LaunchAgents/{label}.plist`, or `{home}/.config/systemd/user/watchkeeper-agent.service`.

The `before_install` check and the `sessions_before_install` problem use the same detail. The `claude` check's detail differs from the `claude_cannot_list` problem's on purpose: the menu says "open this menu again", `doctor` says "run the checks again".

## 8. Logbook entry

The target shape, written by the M2 agent: `{sid, folder, cwd, mission, state, reason, next?, started_at, ended_at, resume_cmd, summary?: {goal, done, next, blocked}, summary_model?}`. `next` is there when the session had one; the Mac app's basic summary (`logbook_summary=basic`) shows it as "Next" (M4).

New in this shape: `sid` (today `session_id`), `resume_cmd`, `summary` as an object, and `summary_model`. `summary_model` names the model that wrote the summary; `logbook.sh` stores no such label (it runs `claude -p --model haiku`, `scripts/logbook.sh` line 32).

Today (`logbook.sh`, lines 77-82) writes `logbook/data/YYYY-MM-DD/<sid>.json` with: `session_id`, `cwd`, `mission`, `mission_guess`, `next`, `state`, `started_at`, `folder`, `ended_at`, `reason`, and `summary` as a plain string (only when `logbook_summary=ai`). It has no `resume_cmd` and no `summary_model`. Readers must accept both shapes until the agent takes over.

On disk until M4 (M2): today's keys, plus the optional `sid`, `resume_cmd` and `summary_model`. `summary` stays text. The `logbook` op returns the shape above, with `summary` parsed from the `Goal:`, `Done:`, `Next:` and `Blocked:` lines.
