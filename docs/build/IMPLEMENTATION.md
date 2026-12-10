# Implementation brief: watchkeeper 1.0

This is the plan for building the designed product on top of today's watchkeeper (0.2.0). It is written for Claude Code and for human contributors. Read it with:

- `CLAUDE.md` (repo root): the standing rules
- `docs/design/`: the screens. They are the visual source of truth: open the HTML or the PNG in `screenshots/`.
- `docs/design/tokens.json`: every color, size, glyph and key
- `docs/build/spec/states-and-data.md`, `notifications.md`, `settings.md`: exact behaviour and words
- `docs/build/PROMPTS.md`: one prompt per milestone, ready to paste

## 1. What we are building

Four parts that share one set of files under `~/.claude/watchkeeper/`.

| Part | What it is | Platforms | Screens |
|------|------------|-----------|---------|
| **Hooks** (Rust, with the bash scripts as fallback) | Claude Code hooks that record each session's state, mission and next step. They run as `watchkeeper hook <event>`; `scripts/watchkeeper.sh` hands over to the binary. | macOS, Linux | — |
| **`watchkeeper` binary** (new, Rust) | One Rust binary: the hook, the one-shot commands (`status`, `next`, `jump`, `config`, `doctor`), the full-screen **terminal app** (`ratatui`, `crossterm`), and `watchkeeper agent`, a background service that schedules and sends notifications and serves a local API | macOS, Linux | `tui/01`–`08` |
| **Watchkeeper.app** (new, Swift/AppKit) | An AppKit menu bar app: an `NSStatusItem` and an `NSPanel` that hosts SwiftUI views, plus a settings window and native notifications with buttons. A client of `agent.sock`. Replaces the SwiftBar plugin. | macOS 13+ | `menubar/m1`–`m5`, `n1`, `n2` |
| **Slack** (today: webhook; new: app mode) | Messages in one channel; in app mode, threads, edits, a Mute button and a daily summary | any | `menubar/n3` |

```
Claude Code ──hooks.json──► scripts/watchkeeper.sh ──exec──► watchkeeper hook <Event>   (≤5 MB, exits)
                                 │ (no binary)                    │ writes sessions/<id>.json, events/*.jsonl
                                 └► bash + jq path (today)        │ pokes agent.sock, else dispatch.sh timers
                                                                  ▼
                               watchkeeper agent  (LaunchAgent / systemd user service, ≤10 MB)
                               fs watcher · scheduler · socket server · `claude agents` poller
                                                                  ▲ agent.sock (JSON lines, 0600)
                         ┌────────────────────────────────────────┴───────────────────┐
                Watchkeeper.app (Swift, LSUIElement)                    watchkeeper (TUI) / status / next / jump
                NSStatusItem + NSPanel (SwiftUI views),
                settings window, native notifications
```

The agent sends: Slack (webhook, or app + Socket Mode), Linux `notify-send`, and on a Mac the app's native banners (fallback: AppleScript). It schedules pings from `notify_steps`, rules, quiet hours, the daily cap, pause and mute.

Fallbacks, so nothing breaks while parts are missing:
- No binary → the bash hook scripts keep working, as today.
- No agent running → the hook keeps using `scripts/dispatch.sh` timers, as today.
- No Mac app → the agent sends AppleScript notifications, as today.
- Before the Mac app (M4) → the SwiftBar plugin keeps working, as today.

## 2. Decisions

Already decided (follow them):
1. Hooks run in the Rust binary. The bash hook stays as the fallback, compatible with macOS `/bin/bash` 3.2, and must keep passing `tests/run.sh`. Hooks are fast and never block Claude Code.
2. The `watchkeeper` binary is Rust: `ratatui` and `crossterm` for the terminal app. It is one binary per platform (same commands, same release targets), published on GitHub Releases with SHA-256 checksums. `install.sh` downloads and verifies it the same way it does jq. No async runtime: the agent uses `std` threads.
3. The Mac app is Swift: an AppKit lifecycle with an `NSStatusItem` and an `NSPanel` that hosts SwiftUI views (not `MenuBarExtra`, because its label can't draw the amber pill). It is a client: no scheduling logic, it asks the agent. SwiftBar is removed at M4.
4. The agent owns notification scheduling once it is running. `dispatch.sh` stays as the fallback, and its behaviour defines the expected results for the agent's tests.
5. One color meaning everywhere: amber = needs you (this replaces the menu bar's red). Values come from `tokens.json`.
6. Slack can never reply to a session or approve a command. Its only button is "Mute this session".
7. The privacy promises in the README stay true. Slack gets the folder name, mission, next step, times and the terminal tab label, nothing else.

Open: ask the maintainer, don't decide alone:
1. **Reply and permission answers** (M9): how text and answers reach a session. Run the spike first. Never fake this UI. **Decided 2026-12-10** (the maintainer delegated the choice; see `plans/2026-12-07-m9-reply.md`): not in 1.0. Jump and "Copy attach command" only, `reply` and `answer` stay `unsupported`, and nothing types into a session. Revisit only after a hands-on trial with a real Claude Code, and with the maintainer's own approval for input into a session (rule 7).
2. **Apple Developer ID** for signing and notarizing Watchkeeper.app: not yet. Builds are ad-hoc signed, native notification features sit behind `native_notifications=auto|off`, and the AppleScript fallback stays in releases. Revisit when an ID exists. **Decided 2026-12-10** (the maintainer delegated the choice): no Developer ID for 1.0; ad-hoc signing as above.
3. **Distribution of the app:** a Homebrew cask, `install.sh`, or both. **Decided 2026-12-10** (the maintainer delegated the choice): `install.sh` only for 1.0. It downloads the app with `curl` and checks it against `SHA256SUMS`; a cask download is quarantined, and Gatekeeper then stops an ad-hoc signed app. Revisit with a Developer ID.
4. **Names:** "Signals" and "pings" in the terminal app versus "notifications" and "reminders" in the README. The designs use both; pick one pair per surface and record it in the README. **Decided 2026-12-10** (the maintainer delegated the choice): the words both designs already use, the same on every surface. A *ping* is one message Watchkeeper sends; *reminders* are the later pings for the same wait; *Notifications* is the Mac app's settings section, and *Signals* is the terminal app's view of the same settings. Recorded in the README, section 3 of "Three ways to watch".

## 3. Local API (`agent.sock`)

Unix domain socket at `~/.claude/watchkeeper/agent.sock`, mode 0600, newline-delimited JSON. Requests carry an `id`, and responses echo it.

**Transport (M2):**
- One request per line, and one response line with the same `id`.
- A success is `{id, ok:true, …}`, with the op's fields beside `ok`.
- An error is `{id, ok:false, error}`, where `error` is one of `bad_request`, `unknown_op`, `unsupported`, `not_found`, `invalid` (with a `message`), `busy`.
- `bad_request` has `id: null` when the line can't be read: it isn't a JSON object, it nests deeper than 32 levels, or it is longer than 64 KiB. A request without an `op` gets `bad_request` with its own `id`.
- An event is `{event: "<kind>", "<kind>": …}`, for example `{"event": "sessions", "sessions": […]}`.
- Limits:
  - request lines of at most 64 KiB; a longer one gets `bad_request`, and the connection closes
  - reply and event lines of at most 1 MiB. A line cut to fit carries `truncated: true`; a line that fits never has it.
    - `logbook`, `logbook_search`, `history` and `transcript_tail` leave out their oldest items.
    - `snapshot` and the `sessions` event never leave out a session that isn't ended. They first leave out sessions whose file says `ended`, oldest first (by `since`, else `started_at`). If that isn't enough, they clip each session's `last_reply` and `question` to 200 characters, keeping the end.
  - 16 connections (the 17th gets `busy`, with no `id`)
  - 30 s idle for a connection that doesn't subscribe
  - 64 queued lines per subscriber, then it is dropped
  - the peer's uid must be ours
- The socket mode is 0600.

The last column says when an op is served: `yes` means M2, and anything else names the milestone that serves it (`M9: unsupported` means the op answers `unsupported` until M9).

| op | fields | response | M2 |
|----|--------|----------|----|
| `version` | — | `{ok, version, pid, started_at}` | yes |
| `changed` | `sid`, `event` | `{ok}` (the hook; wakes the tick) | yes |
| `refresh` | — | `{ok}`: one `claude agents` poll, at most every 5 s; answered after its result is merged into the list (at once when throttled) | yes |
| `snapshot` | — | `{ok, sessions, signals, problems, truncated?}` | yes |
| `subscribe` | `banners?` | `{ok}`, then lines `{event: "sessions"\|"signals"\|"problems", <kind>: …}`, and `truncated` on a cut `sessions` line; `post_notification`/`withdraw_notification` from M5. `banners: false` (M6, the terminal app): the client shows no banners, so it gets no `post_notification`/`withdraw_notification` and no ack is waited for on its account; left out, the client counts as one that shows banners | yes |
| `jump` | `sid` | `{ok, method}`, with `method` one of `tmux`, `iterm2`, `terminal`, `wezterm`, `kitty`; or `method: "fallback"` with `app` (a name or `null`), `front` (bool), `command` (the attach command or `null`) and `copied` (bool). Errors: `not_found`, `unsupported`, `gone`, `denied`, `detached`, `failed` (§6) | M3 |
| `open_in_new_tab` | `sid`, `check?` | `{ok, method}`, with `method` one of `tmux`, `wezterm`, `kitty`. Errors: `not_found`, `unsupported`, `running`, `failed` (§6). `check: true` runs nothing and gives the answer a real call would give | M3 |
| `attach_command` | `sid` | `{command}`: `claude attach {short}` from the last poll, else `not_found` | yes |
| `resume_command` | `sid` | `{command}` | yes |
| `mute` | `sid`, `on` | `{ok}` | yes |
| `pause` | `minutes` (1–1440, default 60) | `{ok, paused_until}` | yes |
| `resume` | — | `{ok, paused_until: null}` | yes |
| `test_notify` | `channel` | `{ok, error?}`, with `error` one of `failed`, `no_link` | yes |
| `notify_now` | `sid` | `{ok, error?}`, with `error` one of `not_waiting`, `muted`, `rule`, `paused`, `daily_cap`, `failed`. A person pressed it, so it sends at once on the channels of the session's current step, in quiet hours too and whatever `notify_on` says | yes |
| `config_get` | `key` | `{ok, value}` | yes |
| `config_set` | `key`, `value` | `{ok, value}`, or `invalid` with `message` (the CLI's words) | yes |
| `config_list` | — | `{settings: [{key, value, default, group, description, changed}]}` | yes |
| `config_reset` | `key` | `{ok, value}` | yes |
| `rules_get` | — | `{rules: [{folder, when, channels}]}` | yes |
| `rules_set` | `rules` | `{ok}`, or `invalid` with `message` | yes |
| `doctor` | — | `{checked_at, checks}` (spec §7) | yes |
| `logbook` | `date` | `{entries, truncated?}` (spec §8) | yes |
| `logbook_range` | `from`, `to` (≤ 62 days) | `{days: [{date, entries, done, open}]}`: only the days with entries | yes |
| `logbook_search` | `q`, `days` | `{entries, truncated?}`: newest first, at most 100 | yes |
| `logbook_path` | `date` | `{path, exists}` | yes |
| `history` | `sid` | `{segments: [{state, from, to}], truncated?}`; the last `to` is `null` | yes |
| `transcript_tail` | `sid`, `turns` (1–50, default 10), `detail?` | `{turns: [{role, text, at}], truncated?}`; read, never stored. With `detail: true` (M6, the terminal app's session screen), an assistant message that only called tools is a turn too, and a turn may add `footer` (its last footer line, as written) and `tools: [{name, input, path?, error?, matches?, files?, added?, removed?, note?}]` | yes |
| `data_stats` | — | `{folders: [{name, files, bytes}], total_bytes}` | yes |
| `ack` | `notification_id` (the banner's `wk.…` id; the request's own `id` stays the transport's) | `{ok}`, or `{ok, late: true}` when the agent had already used the AppleScript fallback: the app then withdraws its banner | yes; no effect until M5 |
| `demo_notify` | `type`: a banner kind `watchkeeper agent --demo` takes, or `all` | `{ok}`, then the demo banners go out like real ones, built from fixed sample words | yes (M5) |
| `reply` | `sid`, `text` | — | M9: `unsupported` |
| `answer` | `sid`, `choice`, `reason?` | — | M9: `unsupported` |

`jump` focuses through the adapter `capabilities.jump` names, or runs the fallback and says what happened. An adapter that fails answers its error and does nothing else. Nothing is typed into a session: `attach_command` and `resume_command` only return text. `open_in_new_tab` follows the "New tab" column of §6. `reply` and `answer` stay `unsupported` until M9. `ack` is accepted and does nothing until M5, when `post_notification` first exists.

The `snapshot`'s `signals` (M2):

```json
{"paused_until": null, "quiet_until": null, "sent_today": 7, "daily_max": 20,
 "channels": [{"id": "desktop", "label": "Mac", "on": true}, {"id": "slack", "label": "Slack", "on": true}],
 "slack": {"mode": "webhook", "connected": true, "stored_in": "keychain", "channel_name": null},
 "last_test_at": 1764838920,
 "scheduled": [{"at": 1764848340, "sid": "…", "folder": "billing", "kind": "ping", "level": 1, "minutes": 10, "why": "permission"}],
 "sent": [{"at": 1764847800, "sid": "…", "folder": "docs", "state": "needs-you", "wait": 600, "channels": ["desktop", "slack"], "answered_at": 1764848400, "is_test": false}],
 "quiet_catchup": [{"at": 1764918000, "sid": "…", "folder": "docs"}]}
```

- `label` is `Mac` on macOS and `Desktop` on Linux.
- `connected` means the Slack link exists; it is never read for this.
- `stored_in` (optional) is `keychain` or `file`, from the secret backend, or `null` when not connected. The secret is never read for it.
- `why` is `question`, `permission`, `blocked`, `finishes`, `catch_up`, or `idle` (logbook).
- `wait` is in seconds.
- A test row has `sid`, `folder`, `state` and `wait` set to `null`, and `is_test: true`.
- `answered_at` is the first hook `state` event for that sid at or after `at` with another state.
- `sent` covers the local day of `now`.

The session objects and the `problems` list follow `spec/states-and-data.md`. `post_notification` (M5) carries the fields from `spec/notifications.md` (`id`, `thread`, `title`, `subtitle`, `body`, `category`, `sound`, `level`, `state`), plus `sid` (null for the several-at-once and test banners), `kind`, `wait`, `folder` and `deadline_ms` (after this time the app must not show the banner). Clients treat all five as optional. The Mac app acknowledges it. If no client acknowledges within 2 seconds, the agent uses the AppleScript fallback.

## 4. Milestones

Each milestone is one branch `m<N>-<slug>` and one PR that can ship on its own. Don't start the next one until the current PR is merged or the maintainer says so. Each has the screens to match, what "done" means, and the tests required. Each gets its own detailed task plan at its start, written against the code as it is then. Exact budgets and design decisions are in `docs/build/plans/2026-12-04-native-plan.md` (Part A).

| Milestone | What |
|-----------|------|
| M0 | Rust core and hook |
| M1 | Sessions, one-shot commands, release, installer |
| M2 | The agent |
| M3 | Jump to a session |
| M4 | Watchkeeper.app: menu (SwiftBar removed) |
| M5 | Native notifications and the settings window |
| M6 | Terminal app, read-only |
| M7 | Terminal app, actions |
| M8 | Slack app mode |
| M9 | Reply and permission answers (spike first) |
| M10 | 1.0 |

### M0 · Rust core and hook
- Cargo workspace. `wk-core` covers config, footer parsing, hook state transitions, the `terminal` object (spec §3), the events log and mute. The binary gets `watchkeeper hook <Event>`.
- Check by hand which terminal variables reach the hook in iTerm2, Terminal.app, tmux, WezTerm, Ghostty and VS Code; note the results in the PR.
- The shim in `scripts/watchkeeper.sh` hands over to the binary.
- `dispatch.sh` honours mute (`state/muted/<sid>`, cleared at `SessionEnd`).
- The docs switch from Go to Rust and Swift.
- **Done when:**
  - `cargo test` passes.
  - `tests/run.sh` passes with the bash hook and with `WATCHKEEPER_BIN=target/release/watchkeeper`, on Linux and on macOS (also with `/bin/bash`).
  - ShellCheck is clean.
  - `tests/perf.sh` meets the hook budget.
  - The SwiftBar menu looks exactly as before.

### M1 · Sessions, one-shot commands, release, installer
- **First task:** write the data shapes into `spec/states-and-data.md` (plan Part A item 4) before any code emits them.
- **Transcript reader:** `wk-core::transcript` reads the tail of `transcript_path` (bounded: the last 256 kB) and returns `last_reply`, `last_reply_at`, `question`, and the first-prompt fallback.
- **Session list:** `wk-core::sessions` merges `sessions/*.json`, `claude agents --json`, `~/.claude/sessions/<pid>.json` and the first-prompt fallback. It applies the state rules, groups, order and stale flag from `spec/states-and-data.md` §1 and §4, with the same results as `menubar/watchkeeper.30s.sh` on fixtures.
- **Commands:**
  - `watchkeeper status`, with `--all`, `--json`, `--tmux` and `--prompt` (the last two read a 10 s cache)
  - `next`
  - `config get|set|list`, validated per `settings.md` and keeping comments, order and unknown keys
  - `doctor`, with the checks shown in `tui/07` and `menubar/m5`
- **Release workflow:** darwin-arm64, darwin-amd64, linux-amd64, linux-arm64, plus `SHA256SUMS`.
- **`install.sh`:** downloads and verifies the binary into `~/.claude/watchkeeper/bin/` and links it into `~/.local/bin`. `--uninstall` removes it. jq stays: the bash timers and the SwiftBar plugin still need it. (An install change: ask before merging.)
- **`config set`:** refuses values containing a space or `#`, because the bash reader would cut them.
- **Match:** `tui/08`, the shell part (exact output format).
- **Done when:**
  - `watchkeeper status` prints what `tui/08` shows for the fixture data.
  - `sessions --json` equals the spec §4 example shape.
  - The release dry run produces 4 binaries under 8 MB.

### M2 · The agent
- **First task:** write the API additions (plan Part A item 5) into §3 of this file before any agent code.
- **No state of its own:** on start, the agent rebuilds its schedule from the session files (`stamp = updated_at`), the ping ledger (`state/pings/`) and today's events (pings already sent). A restart by launchd or systemd therefore loses nothing. That is also the fallback once jq is gone.
- **`watchkeeper agent`:**
  - watches `sessions/` and polls `claude agents` at most every 30 s, only while some session is not `ended`, and (a client is subscribed, or a `snapshot` came in the last 60 s, or a live session file changed in the last 60 minutes); `refresh` polls at once (at most every 5 s)
  - keeps the list
  - schedules pings per `spec/states-and-data.md` §6: `notify_steps`, `notify_on`, folder `rules`, `quiet_all_day`, quiet-hours catch-up, mute, pause, daily cap
  - writes `ping_*` and `muted` events
  - writes logbook entries (port of `logbook.sh write`, including `logbook_summary=ai` through `claude -p`)
  - sends AppleScript or `notify-send` desktop pings and Slack webhook messages (URL from Keychain or the 0600 file)
  - serves every op in §3 marked M2 (`jump` and `open_in_new_tab` come in M3, `reply` and `answer` in M9)
- **Service:** LaunchAgent (`~/Library/LaunchAgents/io.github.nomad06.watchkeeper.plist`) or systemd user unit, installed by `install.sh`.
  - **Restart policy (M2):** restart only after a crash or a kill, not after a clean exit (`KeepAlive` with `SuccessfulExit = false`; systemd `Restart=on-failure`, `RestartSec=2`). A second agent and a too-long socket path exit 0, and would otherwise restart forever.
- **`agent --once` (hidden):** runs one tick, prints `signals` and exits 0. It never polls `claude agents`. It is for tests, which drive a fixed clock (`WATCHKEEPER_NOW`) through it.
- **The hook:** if `agent.sock` answers within 50 ms, it sends `{"op":"changed","sid":…,"event":…}` instead of starting `dispatch.sh`.
- **Done when:**
  - With a fake clock, the agent sends the same pings as `dispatch.sh` for every case in `tests/run.sh`'s notifications section, plus new cases for steps, rules, quiet days and catch-up.
  - Killing the agent makes the hook fall back without losing a ping.
  - A restarted agent sends no duplicate ping.
  - Idle RSS ≤ 10 MB, 0 % CPU.
- **On Linux,** `install.sh` stops downloading jq once the binary and the agent are installed.

### M3 · Jump to a session
- Adapters per §6:
  - tmux: `switch-client`, `select-window`, `select-pane`
  - iTerm2: AppleScript by unique id
  - Terminal.app: by tty
  - WezTerm: `cli activate-pane`
  - kitty: `@ focus-window`
  - anything else: front app + copy the attach command, and say so
- `watchkeeper jump <sid|folder>`, `next`, and the agent's `jump` and `open_in_new_tab` ops.
- Each session's `capabilities.jump` names the adapter that works for it, or `null`.
- **Done when:**
  - Fake `tmux`, `osascript`, `wezterm` and `kitty` on `PATH` record the exact arguments.
  - The PR has a manual checklist per terminal.

### M4 · Watchkeeper.app: menu
- **First step, a baseline:** measure RSS for an empty status-item app (AppKit lifecycle, one `NSStatusItem`, no SwiftUI) and for the same app with one SwiftUI panel opened and closed. Set the app budgets from those numbers, plus room for the agent client.
- **Start of milestone:** ask the maintainer about the undrawn parts (plan Part A item 6). Its defaults apply unless they say otherwise.
- **Tokens:** add the missing values (plan Part A item 3) to `tokens.json`; `cargo xtask tokens` then generates `Tokens.swift`. CI fails if it is stale.
- **Status item:** the icon in every state from `menubar/m1`, drawn per menu bar appearance:
  - template anchor
  - amber count pill (16 pt high, min 18 wide, radius 8, 11.5 bold)
  - the longest wait in orange once stale
  - done-only check
  - paused bell, quiet moon, red `!` badge for needs fixing
- **Panel** (400 pt, padding 16, radius 12; an `NSPanel` hosting SwiftUI views):
  - `m2`: Sessions, grouped, with the row actions that work now
  - `m3`: session detail, without the reply box
  - `m4`: Logbook
  - `m5`: edge states (nothing running, paused or daily limit, quiet hours, needs fixing)
- **System:** ⌥⌘W, login item (`SMAppService`), right-click menu (Pause 1 hour, Open in Terminal, Settings…).
- **`install.sh`:** installs the app into `~/Applications`, removes the SwiftBar plugin stub, and asks before uninstalling SwiftBar itself. With the binary, the agent and the app all installed, it stops downloading jq.
- **Done when:**
  - Snapshot tests (`ImageRenderer` → PNG, compared with committed goldens) cover each `m1`–`m5` state with the fixture data.
  - Side by side with the screenshots at the same size, the PR lists every difference left (font stand-ins aside).
  - VoiceOver reads a row as "docs, needs you, 12 minutes, update API reference".
  - Everything works by keyboard.
  - The working pulse stops with Reduce Motion.
  - RSS ≤ 30 MB with the panel closed, ≤ 60 MB open (provisional, reset from the baseline).

### M5 · Native notifications and the settings window
- **First step, a spike:** does `UNUserNotificationCenter` authorize an ad-hoc-signed app on macOS 13–27? Record the result in the PR.
- **If yes:** banners exactly per `spec/notifications.md` §2:
  - request and thread id `wk.<sid>`
  - state tile attachment from `notification.state_tile`
  - sound on the first ping only
  - categories without Reply, Allow once and Deny until M9
  - Time Sensitive only with the entitlement, so off for now
- **If no, or with `native_notifications=off`:** AppleScript.
- **Linux:** `notify-send` per §3 of the spec.
- **Settings window (`n1`):** writes through `config_set`. Its preview follows `notify_detail`.
- `watchkeeper agent --demo <type>` triggers each `n2` banner.
- **Done when:** every `n2` banner type can be triggered and matches the board. Clicking jumps. Mute works from the banner.

### M6 · Terminal app, read-only
- `watchkeeper` with no arguments opens the app, fed by `agent.sock`, or by the files directly when no agent runs.
- **First task:** fix the terminal tokens (plan Part A item 8).
- **Match:** `tui/01`, `02` (transcript tail, no reply box), `05`, `08`.
- **Widths:** ≥ 120 columns → full table; 80–119 → compact; smaller → one line.
- `NO_COLOR` and the `ansi256` fallback, both from generated `tokens.rs`.
- **Done when:** golden buffers at 164×34 and 80×24 match the templates' layout with the same sample data, and RSS ≤ 20 MB.

### M7 · Terminal app, actions
- Keys per `tokens.json` → `terminal.keys`:
  - copy: `pbcopy`, `wl-copy`, `xclip`, or OSC 52 over SSH
  - mute, pause, jump, help
  - the `:` palette (`tui/04`)
- **Screens:** Signals (`tui/06`), Settings and doctor (`tui/07`). Screen `tui/03` waits for M9.
- **Done when:** every key shown on 01, 02 and 04–08 does what its label says, except reply.

### M8 · Slack app mode
- Setup with webhook or app; the manifest is `spec/slack-app-manifest.yml`. Tokens go to the Keychain or a 0600 file. A test message confirms it.
- Threads, edits, the Mute button over Socket Mode (`tungstenite` + rustls), and `digest`, per `spec/notifications.md` §4. Store `slack_posted` events with each first message's `ts`.
- **Match:** `menubar/n3`.
- **Done when:**
  - A recorded fake Slack API receives exactly the calls for one session's life: first ping, two reminders, answered (edit + thread reply), Mute button, digest.
  - Webhook mode is unchanged.

### M9 · Reply and permission answers
- **Spike, at most 2 days, written up in the PR:**
  - (a) keystrokes into the session's terminal (`tmux send-keys`, iTerm2 `write text`, WezTerm `send-text`, kitty `send-text`)
  - (b) a hook that decides the permission prompt
  - (c) `claude attach`
- Stop for the maintainer's decision.
- **Then:** build only what works, behind `reply=1` (default `0`):
  - the agent's `reply` and `answer` ops
  - `tui/02` and `tui/03`
  - `menubar/m2` (Allow/Deny on rows) and `m3`
  - banner actions
- Show exactly what will be sent before sending. Log `reply_sent` and `prompt_answered` without the text. Nothing from Slack.
- **Done when:** replying and "allow once" work in tmux (and any other terminal the spike proved). Everywhere else the controls are hidden and the attach command is offered.

### M10 · 1.0
- **README:** new screenshots (`docs/design/*/screenshots/`), the three ways to watch (menu bar app, terminal app, notifications), a privacy section, FAQ.
- **Release notes:** migration from 0.2, `CHANGELOG.md`, the version in `.claude-plugin/plugin.json`.
- **Uninstall:** removes the app, binary, agent service and tokens; `--purge` also removes `events/`.
- **Done when:** a fresh Mac with only `/bin/bash`, `curl` and Claude Code installs with the one-liner and gets every feature without SwiftBar or jq.
  - On such a Mac, the bash timers can't run (they need jq). If the agent is down, it comes back through launchd's `KeepAlive` and catches up from the files, per M2.
  - The README says this.

## 5. Rules for every milestone

- **Visual fidelity:**
  - Before building a screen, open its HTML template and PNG and read the values from `tokens.json`. Match the order, words, spacing and states.
  - The templates use Inter and JetBrains Mono as stand-ins; the Mac app uses the system font and SF Mono.
  - The terminal app uses the terminal's font and the colors from `tokens.json`.
- **Sample data:** every name, time and number in the designs is fake. Never hardcode it; put the same values into test fixtures instead.
- **Don't fake capabilities:** a control appears only if it works for that session right now. Otherwise hide it, or offer "Copy attach command".
- **States and words:** use exactly `spec/states-and-data.md` and `spec/notifications.md`.
- **Accessibility:**
  - Every state has a glyph or icon and a word.
  - Contrast follows the tokens.
  - Every control is reachable by keyboard and has a label.
  - Respect Reduce Motion (no pulse), `NO_COLOR`, and the system's light and dark appearance.
- **Performance:** the hook, agent, terminal app and `status --tmux` stay within the budgets in the plan file (hook ≤ 5 MB and p50 ≤ 10 ms; agent idle ≤ 10 MB with no busy loops; terminal app ≤ 20 MB; `status --tmux` ≤ 50 ms; release binary ≤ 8 MB). `tests/perf.sh` checks them. The menu opens instantly from the agent's snapshot.
- **Privacy:** nothing new leaves the computer. Secrets only in Keychain or a 0600 file. Never log reply text, prompts or transcripts.
- **Compatibility:** session JSON additions are optional; config stays `key=value` without spaces; existing installs keep working at every milestone.
- **Tests:** bash in `tests/run.sh` (bash 3.2 on macOS CI, against the bash hook and with `WATCHKEEPER_BIN` the Rust hook), Rust with `cargo test` and golden screens, Swift with `swift test --package-path macos` (unit tests for view models, snapshot tests for views). No network and no real Claude Code in tests.
- **Docs:** each PR updates the README and `CHANGELOG.md` for anything a user can notice.

## 6. Jump adapters (reference for M3)

| Terminal | How | Needs | From the agent | New tab |
|----------|-----|-------|----------------|---------|
| tmux (any emulator, also over SSH) | `tmux [-S socket] switch-client`, `select-window`, `select-pane` with the recorded pane id | `tmux_pane`, `tmux_socket` (when recorded) and `tmux` on `PATH`; and either a recorded `tty`, which the pane's tty must equal, else `gone`, or, with no `tty` recorded, the sid listed by a good poll | The client switches; the window hosting it may stay behind | `tmux new-window -c folder -- claude -r sid`; tmux expands `-c` as a format, so each `#` in the folder goes as `##` (a literal `#`). A folder that contains `#[` (tmux keeps a `#` run before `[` as it is) or ends in `;` (tmux splits commands there) can't reach tmux literally: `unsupported` |
| iTerm2 | AppleScript: find the session whose unique id matches, select it, activate | `iterm_session` (the part after the first `:`), macOS, `osascript` | Yes | `unsupported` |
| Terminal.app | AppleScript: find the tab whose `tty` matches | `tty`, macOS, `osascript`, and the sid listed by a good poll (a reused tty would match someone else's tab) | Yes, while the agent's last good poll, asked for at most 60 s ago, lists the sid | `unsupported` |
| WezTerm | `wezterm cli activate-pane --pane-id`; on macOS then `open -b` to bring the app to the front | `wezterm_pane`, `wezterm` on `PATH`; and either a recorded `tty`, which the pane's tty must equal, else `gone`, or, with no `tty` recorded, the sid listed by a good poll | Yes | `wezterm cli spawn --cwd folder -- claude -r sid` |
| kitty | `kitty @ --to socket focus-window --match id:`; on macOS then `open -b` | `kitty_window` and `kitty_listen_on`, `kitty` on `PATH` | Yes | `kitty @ --to socket launch --type=tab` |
| Ghostty, Warp | Fallback: bring the app to the front (macOS), copy the attach command, say so | nothing | Yes | `unsupported` |
| VS Code-family terminals, Linux, others | Fallback: copy the attach command and say so. VS Code forks share `TERM_PROGRAM=vscode` with no reliable bundle id, and Linux has no front-app call | nothing | Yes | `unsupported` |

`capabilities.jump` is the first match, from the recorded `terminal`, the platform and the tools on `PATH`, without starting a process:

1. A valid `tmux_pane`: `tmux` if `tmux` is found and either a valid `tty` is recorded or the sid is listed by a good poll, else `null`. A session recorded inside tmux never uses its emulator's ids.
2. `program` is `iTerm.app`, a valid unique id, macOS, `osascript` found: `iterm2`.
3. `program` is `Apple_Terminal`, a valid `tty`, macOS, `osascript` found, and the sid listed by a good poll: `terminal`.
4. `program` is `WezTerm`, a valid `wezterm_pane`, `wezterm` found, and either a valid `tty` or the sid listed by a good poll: `wezterm`.
5. A valid `kitty_window` and `kitty_listen_on`, `kitty` found: `kitty`.
6. Otherwise `null`: the fallback is not a capability, so a menu shows "Copy attach command" there, never "Jump to terminal".

"Listed by a good poll": in the CLI, its own `claude agents` run succeeded and lists the sid. In the agent, the last poll succeeded, lists the sid, and was asked for at most 60 s ago. An older poll can still answer `gone` or `running`, but lists nothing, so the fallback runs.

The fallback names exactly what happened (`app`, `front`, `command`, `copied`). The front app comes from this fixed table, by `open -b`, macOS only, never from a recorded name:

| Recorded | App | Bundle id |
|----------|-----|-----------|
| Apple_Terminal | Terminal | com.apple.Terminal |
| iTerm.app | iTerm2 | com.googlecode.iterm2 |
| WezTerm | WezTerm | com.github.wez.wezterm |
| a kitty window, no program | kitty | net.kovidgoyal.kitty |
| ghostty | Ghostty | com.mitchellh.ghostty |
| WarpTerminal | Warp | dev.warp.Warp-Stable |
| vscode, tmux, anything else | none | none |

The attach command is `claude attach {short}`. The clipboard tool is the first that applies, with the text on stdin:

1. macOS: `pbcopy`
2. A non-empty `WAYLAND_DISPLAY` and `wl-copy` found: `wl-copy`
3. A non-empty `DISPLAY` and `xclip` found: `xclip -selection clipboard`
4. A non-empty `DISPLAY` and `xsel` found: `xsel --clipboard --input`
5. Otherwise none.

With no app and no command to copy, `jump` answers `unsupported` and runs nothing.

An adapter that fails answers its error and does not fall back:

| Error | Meaning |
|-------|---------|
| not_found | no session matches |
| unsupported | no adapter, no fallback app and no command; or no new-tab method (`open_in_new_tab`) |
| gone | the session ended, the pane, tab or session isn't there, or its tty differs |
| denied | macOS refused Automation (error -1743) |
| detached | the tmux pane exists, but `switch-client` failed because no client is attached |
| failed | the tool is missing, timed out or returned anything else |
| running | `open_in_new_tab` only: the session is already running |

`open_in_new_tab` resumes a session that isn't running, in a new tab of the terminal recorded by the most recent session file that has a `terminal`. It never uses AppleScript, and runs a new process by argv without typing into anything. Answers, first that applies: `not_found` (an unsafe sid, or no logbook entry and no session file), `unsupported` (no new-tab method for that terminal, or tmux and a folder it can't take literally), `not_found` (the folder isn't an absolute existing folder), `running`, then run and answer `{ok, method}` or `failed`.

AppleScript gets only the unique id or the tty, as an argument.

## 7. Risks

| Risk | What to do |
|------|------------|
| `claude agents --json` changes shape | one parser, a doctor check, and the "update Claude Code" state from `m5` |
| Terminal variables don't reach hooks | check by hand in M0; fall back to tty matching |
| Claude Code's prompt UI changes, breaking key-based answers | M9 stays off by default; check the version; prefer a hook-based answer if the spike shows it works |
| Unsigned app can't post rich notifications | M5 starts with a spike; until a Developer ID exists, ad-hoc signing, `native_notifications=auto\|off` and the AppleScript fallback |
| Two writers of the same file | events are append-only short lines; session files keep write-then-rename; config only through `config set` |
