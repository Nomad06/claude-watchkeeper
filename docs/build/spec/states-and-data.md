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

Inside a group, the session that has waited longest comes first.

**Counts**:
- The menu bar's amber number is the size of group 1.
- "Longest wait" is the oldest session in group 1, shown once it is stale.

**The `reason` field** distinguishes a permission prompt (`permission`) from a question. Surfaces show "permission?" or "Wants to run …" for it.

The source of truth for how the state is computed today is `scripts/watchkeeper.sh` (hook side) and `menubar/watchkeeper.30s.sh` (merge with `claude agents --json` and `~/.claude/sessions/<pid>.json`). M0 moves the merge into `scripts/sessions.sh` without changing behaviour.

## 2. Files under `~/.claude/watchkeeper/` (`WATCHKEEPER_DIR` overrides)

| Path | What | |
|------|------|--|
| `config` | `key=value` lines, `#` comments. Values may not contain spaces (the reader strips them). See `settings.md`. | today |
| `sessions/<session_id>.json` | one file per session, written by the hook (write to a temp file, then rename). Fields include `session_id`, `cwd`, `transcript_path`, `state`, `reason`, `mission`, `next`, `mission_guess`, `started_at`, `updated_at`, `turn_ended_at`, `source`. Read `scripts/watchkeeper.sh` for the full list before changing it. | today |
| `state/pause_until` | epoch seconds; pings paused until then | today |
| `state/sent-YYYYMMDD` | one line per ping sent that day (daily cap), kept 3 days | today |
| `logbook/YYYY-MM-DD.md` and `logbook/data/YYYY-MM-DD/<sid>.json` | the logbook | today |
| `sessions/<id>.json` → `terminal` | where the session runs (below) | new |
| `events/YYYY-MM-DD.jsonl` | append-only event log (below) | new |
| `state/muted/<sid>` | pings muted for one session; removed at `SessionEnd` | new |
| `rules` | per-folder notification rules (see `settings.md`) | new |
| `agent.sock` | local API of the background agent, mode 0600 | new |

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

`scripts/sessions.sh list --json` (M0) and the agent's `snapshot` (M3) return the same shape: one object per session, already sorted.

```json
{
  "sid": "7c2e91f0-4b1d-4e8a-9c3f-2d61b0a7e5c4",
  "short": "7c2e",                     // for `claude attach`
  "name": "docs",                      // claude agents name, else folder
  "folder": "docs",
  "cwd": "/Users/you/code/docs",
  "group": 0,                          // 0 needs you+blocked, 1 done, 2 idle, 3 working
  "state": "needs-you",                // needs-you | blocked | done | idle | working
  "reason": "question",                // question | permission | "" 
  "mission": "update API reference",
  "next": "approve the new endpoint table",
  "since": 1764847200,                 // when the current state began (epoch s)
  "stale": false,
  "muted": false,
  "terminal": { "label": "iTerm2 · tab 3", "program": "iTerm.app", "tmux_pane": null },
  "pings": { "sent": [ { "level": 1, "at": 1764847800, "channels": ["desktop", "slack"] } ],
             "next": { "level": 2, "due": 1764849000 } },
  "permission": { "tool": "Bash", "input": "npm run migrate -- --env=staging" },   // only when reason = permission and known
  "last_reply": "I've regenerated the endpoint table …"                             // end of the last assistant message, local only
}
```

`pings`, `permission` and `last_reply` may be missing. Surfaces must cope with that by hiding the part that needs them.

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

Today this lives in `scripts/dispatch.sh` (sleeping background timers). From M3 the agent owns it, and `dispatch.sh` stays as the fallback when no agent is running.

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
