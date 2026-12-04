# Spec: states and data

What every surface (menu bar app, terminal app, notifications, CLI) agrees on. If code and this file disagree, fix the code or update this file in the same PR.

Marks: **(today)** exists in the repo now. **(new)** is added by the plan in `../IMPLEMENTATION.md`.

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
| `sessions/<session_id>.json` | one file per session, written by the hook (write to a temp file, then rename). Fields include `session_id`, `cwd`, `transcript_path`, `state`, `reason`, `mission`, `next`, `mission_guess`, `started_at`, `updated_at`, `turn_ended_at`, `source`. Read `scripts/watchkeeper.sh` for the full list before changing it. | today |
| `state/pause_until` | epoch seconds; pings paused until then | today |
| `state/sent-YYYYMMDD` | one line per ping sent that day (daily cap), kept 3 days | today |
| `logbook/YYYY-MM-DD.md` and `logbook/data/YYYY-MM-DD/<sid>.json` | the logbook | today |
| `sessions/<id>.json` → `terminal` | where the session runs (below) | new |
| `events/YYYY-MM-DD.jsonl` | append-only event log (below), kept `logbook_days`, pruned by the hook at `SessionStart` (M1) | new |
| `state/muted/<sid>` | pings muted for one session; removed at `SessionEnd` | new |
| `rules` | per-folder notification rules (see `settings.md`) | new |
| `agent.sock` | local API of the background agent, mode 0600 | new |
| `state/status.cache` | counts for `status --tmux` and `--prompt` (M1) | new |
| `bin/watchkeeper` | the binary, owned by `install.sh` (M1) | new |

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
| `capabilities` | object | yes | fixed until M3 and M9 | M1 |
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
  - `logbook_due_at` and `pings` (M2).
  - `permission`: M1 fills `tool` and `input` from the transcript, only when `reason` is `permission`; `always_rule` and `rule_file` come in M9.
  - `last_reply`, `last_reply_at`, `question` (M1): from the transcript tail; filled by `sessions --json` and `status --json` only.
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
- `capabilities.jump`: the method name, or `null` (always `null` until M3). `reply` and `answer`: `false` until M9.
- `last_reply`: the last assistant text, with footer lines removed, at most 2000 characters (cut at the start with `…`). `last_reply_at` is its time.
- `question`: the last sentence ending in `?` of that text, outside code fences, at most 2 lines, clipped to 200 characters.
- None of `last_reply`, `last_reply_at`, `question` or `permission` is ever stored.
- Which command prints what:
  - `watchkeeper sessions --json` prints the array.
  - `watchkeeper status --json` prints `{"sessions": [...], "problems": [...]}`.
  - The M2 `snapshot` adds `signals`.

Surfaces must cope with a missing optional field by hiding the part that needs it.

## 5. Events log (new)

`events/YYYY-MM-DD.jsonl`, one JSON object per line, appended with `>>`. Keep each line under 4 KB so appends stay atomic. Keep files for `logbook_days`.

| kind | fields | written by |
|------|--------|-----------|
| `state` | `sid`, `state`, `reason` | hook, on a change only |
| `ping_scheduled` | `sid`, `level`, `due`, `stamp`, `channels` | agent (or dispatch.sh) |
| `ping_sent` | `sid`, `level`, `channels` | agent (or dispatch.sh) |
| `ping_skipped` | `sid`, `level`, `why`: `paused` / `quiet_hours` / `daily_cap` / `muted` / `rule` | agent (or dispatch.sh) |
| `logbook` | `sid` | logbook |
| `muted` | `sid`, `on` | agent |
| `reply_sent` | `sid`, `via`: `tui` / `menu` / `banner` (never the text) | agent (M9) |
| `prompt_answered` | `sid`, `choice`: `allow_once` / `always_allow` / `deny` | agent (M9) |
| `slack_posted` | `sid`, `ts`, `thread_ts` (app mode, so updates can find the message) | agent (M8) |

Every line has `at` (epoch seconds) and `kind`. The state history (Session screen), the sent and scheduled lists (Signals, menu), and the daily summary are all read from here.

## 6. How pings are scheduled

Today this lives in `scripts/dispatch.sh` (sleeping background timers). From M2 the agent owns it, and `dispatch.sh` stays as the fallback when no agent is running.

1. A session enters group 1 (needs you or blocked, or a permission prompt). Its `updated_at` becomes the **stamp**.
2. For each step in `notify_steps` (see `settings.md`; default steps come from `notify_after` and `notify_repeat`), schedule a ping at `stamp + minutes`.
3. When a step is due, the agent checks the conditions in order. The first one that fails skips the ping and logs `ping_skipped` with its `why`:
   - the session still has the same stamp (any state change cancels everything)
   - it isn't muted
   - no folder rule says never
   - pings aren't paused
   - it isn't quiet hours
   - the daily cap isn't reached
4. Quiet hours (new behaviour): skipped pings are not lost. When quiet hours end, each session that is still waiting gets **one** catch-up ping.
5. `finishes` (`notify_done=1`): one ping when a session becomes done. Never reminders.
6. A folder rule can replace the steps for that folder: `now` means a step at 0 minutes, `never` means no pings.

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
| `jq` | always | `jq` · the path found: `PATH`, `/usr/bin/jq`, `/opt/homebrew/bin/jq`, `/usr/local/bin/jq`, `{root}/bin/jq` (as `find_jq` in `install.sh`) | error `jq is missing` · `Run the watchkeeper installer again.` |
| `plugin` | always | `plugin watchkeeper {version}` · `{n} hooks` | error `watchkeeper plugin not found` · `Run the watchkeeper installer again.` (no installed entry, no file, bad JSON); error `plugin watchkeeper is off` · `Switch it on again.`, fix `claude plugin enable watchkeeper@claude-watchkeeper` |
| `binary` | always | `watchkeeper {version}` · `hooks run in the binary` when `{root}/bin/watchkeeper` is an executable file, else `hooks run in bash` | warn `watchkeeper {version} doesn't match the plugin {plugin version}` · `Run the watchkeeper installer again.` (no compare without the plugin) |
| `menu_bar` | macOS, and `/Applications/SwiftBar.app` or `{home}/Applications/SwiftBar.app` exists | `menu bar` · `SwiftBar is running` (`/usr/bin/pgrep -x SwiftBar` exits 0) | warn `menu bar` · `SwiftBar is not running. Open it from Applications.` |
| `desktop` | always | macOS `Mac notifications` · `on`; Linux `Desktop notifications` · `on` | info, same title · `off` when `notify` has no `desktop` (`macos` counts as `desktop`); Linux warn `Desktop notifications` · `notify-send is missing` |
| `slack` | `notify` has `slack` | `Slack link` · `in Keychain`, or `in a secret file` | error `Slack link is missing` · `Run the installer with --notifications to connect it again.`; warn `Slack link` · `the secret file can be read by others`, fix `chmod 600 {path}` |
| `before_install` | the `sessions_before_install` problem is in the list | — | info `{n} sessions started before install` (`1 session …`) · `They show up fully after a restart, or resume them with claude -r.` |

The `before_install` check and the `sessions_before_install` problem use the same detail. The `claude` check's detail differs from the `claude_cannot_list` problem's on purpose: the menu says "open this menu again", `doctor` says "run the checks again".

## 8. Logbook entry

The target shape, written by the M2 agent: `{sid, folder, cwd, mission, state, reason, started_at, ended_at, resume_cmd, summary?: {goal, done, next, blocked}, summary_model?}`.

New in this shape: `sid` (today `session_id`), `resume_cmd`, `summary` as an object, and `summary_model`. `summary_model` names the model that wrote the summary; `logbook.sh` stores no such label (it runs `claude -p --model haiku`, `scripts/logbook.sh` line 32).

Today (`logbook.sh`, lines 77-82) writes `logbook/data/YYYY-MM-DD/<sid>.json` with: `session_id`, `cwd`, `mission`, `mission_guess`, `next`, `state`, `started_at`, `folder`, `ended_at`, `reason`, and `summary` as a plain string (only when `logbook_summary=ai`). It has no `resume_cmd` and no `summary_model`. Readers must accept both shapes until the agent takes over.
