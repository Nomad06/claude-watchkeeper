# watchkeeper 1.0, native: Implementation Plan

> **For implementers:** work task by task, in order. Each step is one action with a checkable result. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the designed watchkeeper 1.0 (terminal app, macOS menu bar app, native notifications, Slack app mode) as native, memory-efficient software with no runtime dependencies such as SwiftBar or jq.

**Architecture:** One Rust binary, `watchkeeper`, provides the Claude Code hook, the one-shot commands, the full-screen terminal app and the background agent. The agent owns scheduling and serves `agent.sock`. `Watchkeeper.app` (Swift, AppKit with SwiftUI views) is a thin client of that socket and replaces the SwiftBar plugin. The bash scripts stay as the fallback for plugin-only installs: `scripts/watchkeeper.sh` hands over to the binary when it is installed.

**Tech Stack:**
- **Rust** (stable, 2021 edition) with `serde` + `serde_json` (`preserve_order`), `libc`, `ratatui` + `crossterm` (terminal app), `notify` (FSEvents/inotify), `ureq` with rustls (Slack), and `tungstenite` (Slack Socket Mode, M8). No async runtime.
- **Swift** 6, macOS 13+, AppKit + SwiftUI, Swift Package Manager. No third-party packages.

**Spec:**
- `docs/build/IMPLEMENTATION.md` (the original plan; this file overrides its decisions 2 and 3 and its milestone order)
- `docs/build/spec/*.md`
- `docs/design/` (screens + `tokens.json`)
- `CLAUDE.md`

## Global Constraints

- **No runtime dependencies** beyond what macOS or a stock Linux ships: `/bin/bash`, `curl`, `osascript`, `security`, `notify-send`.
  - SwiftBar goes away at M4.
  - jq goes away only when nothing calls it anymore. `dispatch.sh`, `logbook.sh` and the SwiftBar plugin all need it, so it can go once the agent (M2) is installed on Linux, or the agent and the app (M4) on macOS.
  - Adding a crate or a Swift package not listed above: ask first.
- **Memory and speed budgets**, checked by `tests/perf.sh` (from M0) and the M4 app check:
  - hook: max RSS ≤ 5 MB, p50 ≤ 10 ms
  - agent: idle RSS ≤ 10 MB, 0 % CPU while nothing is due
  - terminal app: RSS ≤ 20 MB at 164×34
  - `status --tmux`: ≤ 50 ms
  - release binary: ≤ 8 MB stripped
  - Watchkeeper.app: **provisional** ≤ 30 MB with the panel closed, ≤ 60 MB open. M4 starts by measuring an empty status-item app and resets these from that baseline.
- **Visual source of truth:** `docs/design/*/…html` + PNG. All colors, sizes, glyphs and keys come from `docs/design/tokens.json` through generated code (M4), never typed by hand.
- **Sample data** in the designs goes into test fixtures only.
- **Never fake a capability:** hide a control that can't work for that session now, or offer "Copy attach command". Reply, Allow once and Deny stay hidden until M9.
- **Privacy** (verbatim from `CLAUDE.md`):
  - Nothing new leaves the computer.
  - Slack gets only the folder name, mission, next step, times and the terminal tab label.
  - Secrets go only in the macOS Keychain or a 0600 file.
  - Never log reply text, prompts or transcripts.
  - Slack can't reply to sessions or approve commands.
  - **Plus:** the last reply, the question and the transcript tail are read from `transcript_path` when a surface asks. They are never copied into watchkeeper's files, keeping the README's promise of what a session file holds.
- **Compatibility:**
  - Session JSON additions are optional.
  - Config stays `key=value` with no spaces in values.
  - Files keep today's paths under `~/.claude/watchkeeper/` (`WATCHKEEPER_DIR` overrides).
  - Every milestone leaves old installs working: plugin only → bash scripts; binary without agent → `dispatch.sh` timers; agent without app → AppleScript notifications.
- **Words:** "needs you" in anything people read; folder name, never the full path; times `12m`, `1h 5m`.
- **Docs per PR:** `README.md` and `CHANGELOG.md` for anything a user can notice. Before saying done, list each "Done when" item with how it was checked.
- **Signing:** no Apple Developer ID yet. Ad-hoc sign the app. Native notification features sit behind `native_notifications=auto`, and the AppleScript fallback stays.

## Review Focus

1. **Hostile session ids and text.** A session id like `../escape`, `.hidden` or `a/b` is ignored without writing anything. Mission and next text containing control characters, `|`, `⟦`, or 10 kB of text is clipped and stored as plain text. *Tests:* M0 Task 4 and Task 6.
2. **Hooks racing on one session file.** 50 parallel hook runs on the same session leave valid JSON and never a half-written file. *Test:* M0 Task 6.
3. **Garbage on stdin.** Empty input, non-JSON, or a 10 MB `last_assistant_message`: the hook exits 0 and writes nothing for bad input. A 10 MB `last_assistant_message` is stored and the hook stays within 48 MiB of RSS (the budget is 5 MB for normal input); input over the 16 MiB cap writes nothing. *Test:* M0 Task 6, and `tests/perf.sh` for the 10 MB run.
4. **Claude Code missing, or `claude agents --json` changes shape.** Every surface shows the "needs fixing" state from `menubar/m5` with its fix. Nothing crashes and no session is lost. *Test:* M1 `doctor` and `sessions` fixtures.
5. **The Mac sleeps through a ping, or quiet hours cover one.** On wake, exactly one catch-up ping per still-waiting session; missed reminders are skipped. *Test:* M2 scheduler fake-clock cases (port of the bash "Mac slept 2 hours" test).

---

## Part A · Architecture

### Processes

```
Claude Code ──hooks.json──► scripts/watchkeeper.sh ──exec──► watchkeeper hook <Event>   (≤5 MB, exits)
                                 │ (no binary)                    │ writes sessions/<id>.json, events/*.jsonl
                                 └► bash + jq path (today)        │ pokes agent.sock, else dispatch.sh timers
                                                                  ▼
                               watchkeeper agent  (LaunchAgent / systemd user service, ≤10 MB)
                               one thread per job: fs watcher · scheduler (timer heap) · socket server · `claude agents` poller
                                                                  ▲ agent.sock (JSON lines, 0600)
                         ┌────────────────────────────────────────┴───────────────────┐
                Watchkeeper.app (Swift, LSUIElement)                    watchkeeper (TUI) / status / next / jump
                NSStatusItem + NSPanel(SwiftUI), settings window,
                UNUserNotificationCenter (when signed/authorized)
```

- **No async runtime.** The agent uses `std` threads and `mpsc` channels. The scheduler sleeps until the next due timer or a wake message.
- **`claude agents --json` starts a Node process** (≈100 MB for a moment), so the agent runs it at most every 30 s, and only while some session file is not `ended`. A connected client can ask for one refresh, at most every 5 s.
- **Mac app memory:** an AppKit lifecycle (`NSApplicationDelegate`), not the SwiftUI `App` lifecycle. The panel's `NSHostingView` is built on open and released on close.
- **Why `NSPanel` and not `MenuBarExtra`:** it gives the exact 400 pt width, 12 pt radius, border and colors from `tokens.json`, ⌥⌘W opening (Carbon `RegisterEventHotKey`, no Accessibility permission), and keyboard focus for the reply box.

### Repository layout (added over the milestones)

```
Cargo.toml                      workspace
crates/wk-core/                 library: paths, config, sessions, hook, footer, terminal, events, scheduler, logbook, copy, api types
crates/watchkeeper/             binary: CLI dispatch (hook, status, next, jump, config, doctor, agent, tui)
crates/wk-tui/                  terminal app (ratatui); tokens.rs generated
crates/xtask/                   `cargo xtask tokens`: generates tokens.rs and Tokens.swift from docs/design/tokens.json
macos/Package.swift             Watchkeeper.app sources (Sources/Watchkeeper), tests (Tests/WatchkeeperTests)
macos/bundle.sh                 builds the .app bundle (Info.plist LSUIElement=1), ad-hoc codesign
scripts/                        bash fallback (kept), watchkeeper.sh gains the hand-over shim
tests/run.sh                    bash suite; runs against the bash hook and, with WATCHKEEPER_BIN, the Rust hook
tests/perf.sh                   RSS and timing budgets
tests/fixtures/                 the designs' sample data (sessions, agents.json, events, logbook)
```

### Changes to IMPLEMENTATION.md decisions

| # | Was | Now |
|---|-----|-----|
| 1 | Hooks stay bash 3.2 | Hooks run in the Rust binary. The bash hook stays as the fallback and must keep passing `tests/run.sh`. |
| 2 | Go binary (Bubble Tea, Lip Gloss) | Rust binary (`ratatui`, `crossterm`). Same commands, same release targets and checksums. |
| 3 | SwiftUI `MenuBarExtra` | AppKit `NSStatusItem` + `NSPanel` hosting SwiftUI views. SwiftBar is removed at M4. |
| Open 2 | Apple Developer ID | Not yet. Ad-hoc signed builds; `native_notifications=auto\|off`; AppleScript fallback in releases. |

### What the design read changed

All 16 templates, `tokens.json` and the icons were read in full. These points change or extend the original plan.

1. **Appearance:**
   - The menu panel (`m2`–`m5`) and the settings window (`n1`) exist only in dark. They force `NSAppearance(named: .darkAqua)`, which matches the design exactly.
   - The status item follows the menu bar's own appearance (`statusItem.button.effectiveAppearance`): template parts, plus `color_on_light` vs `color_dark` for the stale age and the done check.
2. **The status item needs a drawn `NSImage`.** It is not a `MenuBarExtra` label, because the amber pill and the red `!` badge are not template colors.
3. **Missing tokens.** The templates use values that `tokens.json` lacks:
   - radii 4, 5, 6, 8, 14
   - button heights 24, 28, 32
   - colors `#2E2820`, `#6B6455`, `#5E574A`, `#4A443A`, `#6B5221`, `#D9C2BC`, `#4A2A25`, `#F4E4E0`
   - the card label style 11.5 / 600 / 0.04em
   
   M4 Task 1 adds them to `tokens.json` under named keys before generating code, so "values only from tokens" stays true.
4. **Data shapes, closed in M1's first task** (written into `spec/states-and-data.md` before code that emits them). Only the shapes are defined here; the ops come in item 5.
   - **Session:** adds the following to the §4 example:
     - `started_at`, `stamp`, `muted`, `logbook_due_at`
     - `pings.steps`: every step, as `{level, minutes, due, channels, sent_at?}`. Used by the `m3` ping tiles, the `tui/01` pings cell and the `tui/02` pings box.
     - `capabilities`: `{jump: method|null, reply: bool, answer: bool}`, so every surface hides controls the same way
     - `permission.always_rule` and `permission.rule_file`
   - **`last_reply`, `last_reply_at`, `question`:** filled from the transcript tail when read, never stored. `question` is the last sentence ending in `?`, at most 2 lines.
   - **`problems[]`:** `{id, severity: error|warn|info, title, detail, fix_command?, action: copy|doctor|slack_setup}`. Doctor checks use the same `level` scale plus `checked_at`.
   - **Logbook entry:** `{sid, folder, cwd, mission, state, reason, started_at, ended_at, resume_cmd, summary?: {goal, done, next, blocked}, summary_model?}`. `summary_model` is "Haiku" today, hard-coded in `logbook.sh`.
   - **Order inside a group:** first by `tokens.states.order` (needs you before blocked), then longest wait first. This explains the templates' docs 12m → billing 3m → infra ~41m. Where a template's done or idle order differs, the spec wins and the PR notes it.
5. **API gaps, closed in M2's first task** (written into `IMPLEMENTATION.md` §3 before any agent code).
   - **`signals`** gains:
     - `channels` with labels
     - `slack: {mode, connected, channel_name}`
     - `last_test_at`
     - `scheduled[]` as `{at, sid, folder, kind: ping|logbook, level, minutes, why}`
     - `sent[]` as `{at, sid, folder, state, wait, channels, answered_at?, is_test}`
     - `quiet_catchup[]`
   - **Events:** the agent also logs `state` changes it sees from `claude agents` (working and idle), for state history. `ping_sent` gains `minutes`, `state` and `wait`. There is a new `test_sent` kind.
   - **New ops:**
     - `history sid` (state segments for the `m3` bar and `tui/02`)
     - `transcript_tail sid turns`
     - `logbook_range from to` (per-day counts for the 14-day bars)
     - `logbook_search q days`
     - `logbook_path date`
     - `config_list` (value, default, group, description, changed) from one settings registry in `wk-core`; `config_reset key`
     - `rules_get` / `rules_set`
     - `notify_now sid` ("Notify me anyway" in `m5` quiet hours)
     - `ack id` (the Mac app took a `post_notification`)
     - `open_in_new_tab sid`
     - `data_stats`
     - M9: `answer` gains `reason?` (for "Deny and tell Claude why…")
6. **Undrawn parts the maintainer decides at M4's start.** Proposed defaults:
   - **Rows before M9:**
     - question row: "Jump to terminal" is primary, plus `⋯`
     - permission row: "Jump to terminal" (primary) + "Details"
     - Reply, Allow once and Deny are hidden
   - **`⋯` menu:**
     - Copy attach command
     - Copy resume command
     - Mute pings / Unmute pings
     - Open folder in Finder
   - **Muted rows:** a bell-slash after the age.
   - **Details before M9:** the `m3b` view without its answer buttons, with "Jump to the terminal instead" as the primary action.
   - **Status item precedence, first match wins:**
     1. needs fixing `!`
     2. paused bell + pill
     3. quiet moon + pill
     4. pill (+ longest wait if stale)
     5. done check + count
     6. plain count of open sessions
     7. anchor only
   - **Panel height:** at most 80 % of the screen's visible height; the session list scrolls and the header and footer stay fixed.
   - **"Open in Terminal" and "Resume in new tab":** use the terminal of the most recent session (its `terminal.program`), else Terminal.app.
   - **Settings panes General, Logbook, Status line and Doctor:** reuse the `n1` card, row, switch, stepper and segmented control components, with the keys `settings.md` places in each pane. No new visual language.
   - **Logbook card with `logbook_summary=basic`:** Goal = mission and Next = next; Done and Blocked are hidden; no "Summary written by" line.
   - **Hover, pressed and focus:** hover = `row_selected`; pressed = `control`; focus = 2 pt accent ring (`tokens.native.color.accent`, "focus ring").
   - **n1 "Send to" subtitle before M9:** "Banners with Jump and Mute buttons".
7. **Copy clashes**, resolved in favor of `spec/notifications.md`:
   - "Waiting {wait} · Next:", with the `·`
   - lowercase `{next}`
   - durations `1h 5m` everywhere, including the terminal app (templates show `~1h05`)
   - the m3 "Claude asked" card shows up to 4 lines (a screen); banners keep 2 lines
   - terminal labels as computed in M0 Task 5
   - "stale" means "hasn't changed for `stale_minutes`" (spec), not "nobody looked"
8. **Terminal app findings** (from the `tui/` templates):
   - **Tokens, fixed in M6's first task:**
     - In `ansi256`, `background`, `surface` and `tab_bar` are all 233, and `selection` and `border_faint` are both 235. They get distinct values so dialogs, tabs and the selected row keep their contrast.
     - New `terminal.color` tokens for the command block (`#0F0E0C`), the scrim (rendered as dimmed text, no alpha), and the palette border.
     - New glyph tokens: box `┌─┐│└┘`, dashed rule `╌`, sparkline `▁▂▃▄▅▆▇█`.
     - The meter's empty part is `█` in `meter_empty`, as drawn. Update `glyph.meter_empty`.
   - **Input modes:** keymaps are per mode (normal, filter, palette, value edit, reply, deny reason). Text-entry modes take every printable key, so digits, `q`, `d` and the screen letters stop being commands there.
   - **Missing keys:** `k` scrolls up in `02`, `⇧↵` adds a new line (M9), and `esc` in the reply box cancels the reply, not the screen. `?` opens a help overlay that lists the current mode's keys from `tokens.json`. The overlay isn't designed: build it in the `04` palette style.
   - **Before M9:**
     - `02` drops the reply box, and the transcript box takes its rows.
     - `03` opens from `↵` on a permission row only once M9 lands. Until then, `↵` jumps as everywhere else.
   - **Settings (`07`):** shows all 19 keys from `settings.md` in the groups watch / signals / logbook. The 7 keys the template lacks get descriptions in the same style. The list comes from the `config_list` registry.
   - **Doctor for 1.0:**
     - Drop the "jq" and "SwiftBar is running" checks once those are gone.
     - Add "agent running", "Watchkeeper.app running" (macOS) and "binary version matches the plugin".
     - Use Linux wording on Linux: "Desktop notifications", "secret file".
   - **Empty states:** no template draws them (no sessions, no entries, nothing scheduled or sent, agent down). They reuse `m5`'s copy, in the terminal style.

---

## Part B · Milestones

Each is one branch `m<N>-<slug>` and one PR, merged before the next starts. Every milestone gets its own detailed task plan (this file's format) at its start, written against the code as it is then. M0's is in Part C.

| New | Old | Milestone |
|-----|-----|-----------|
| M0 | M0 (part) | Rust core and hook |
| M1 | M0 (rest) + M1 | Sessions, one-shot commands, release, installer |
| M2 | M3 | The agent |
| M3 | M2 | Jump to a session |
| M4 | M6 | Watchkeeper.app: menu (SwiftBar removed) |
| M5 | M7 | Native notifications and the settings window |
| M6 | M4 | Terminal app, read-only |
| M7 | M5 | Terminal app, actions |
| M8 | M8 | Slack app mode |
| M9 | M9 | Reply and permission answers (spike first) |
| M10 | M10 | 1.0 |

### M0 · Rust core and hook
- Cargo workspace; `wk-core` covers config, footer parsing, hook state transitions, the `terminal` object, the events log and mute. The binary gets `watchkeeper hook <Event>`.
- The shim in `scripts/watchkeeper.sh` hands over to the binary.
- `dispatch.sh` honours mute.
- The docs switch from Go to Rust and Swift.
- **Done when:**
  - `cargo test` passes.
  - `tests/run.sh` passes with the bash hook and with `WATCHKEEPER_BIN=target/release/watchkeeper`, on Linux and on macOS (also with `/bin/bash`).
  - ShellCheck is clean.
  - `tests/perf.sh` meets the hook budget.
  - The SwiftBar menu looks exactly as before.

### M1 · Sessions, one-shot commands, release, installer
- **First task:** write the data shapes from Part A item 4 into `spec/states-and-data.md`.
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
- **First task:** write the API additions from Part A item 5 into `IMPLEMENTATION.md` §3.
- **No state of its own:** on start, the agent rebuilds its schedule from the session files (`stamp = updated_at`) and today's events (pings already sent). A restart by launchd (`KeepAlive`) or systemd (`Restart=on-failure`, after a crash or a kill) therefore loses nothing. That is also the fallback once jq is gone.
- **`watchkeeper agent`:**
  - watches `sessions/` and polls `claude agents` (rules above)
  - keeps the list
  - schedules pings per `spec/states-and-data.md` §6: `notify_steps`, `notify_on`, folder `rules`, `quiet_all_day`, quiet-hours catch-up, mute, pause, daily cap
  - writes `ping_*` and `muted` events
  - writes logbook entries (port of `logbook.sh write`, including `logbook_summary=ai` through `claude -p`)
  - sends AppleScript or `notify-send` desktop pings and Slack webhook messages (`ureq`, URL from Keychain or the 0600 file)
  - serves every op in `IMPLEMENTATION.md` §3 except `reply`/`answer`
- **Service:** LaunchAgent (`~/Library/LaunchAgents/io.github.nomad06.watchkeeper.plist`) or systemd user unit, installed by `install.sh`.
- **The hook:** if `agent.sock` answers within 50 ms, it sends `{"op":"changed","sid":…,"event":…}` instead of starting `dispatch.sh`.
- **Done when:**
  - With a fake clock, the agent sends the same pings as `dispatch.sh` for every case in `tests/run.sh`'s notifications section, plus new cases for steps, rules, quiet days and catch-up.
  - Killing the agent makes the hook fall back without losing a ping.
  - A restarted agent sends no duplicate ping.
  - Idle RSS ≤ 10 MB, 0 % CPU.
- **On Linux,** `install.sh` stops downloading jq once the binary and the agent are installed.

### M3 · Jump to a session
- Adapters per `IMPLEMENTATION.md` §6:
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
- **Start of milestone:** ask the maintainer about the undrawn parts in Part A item 6. Its defaults apply unless they say otherwise.
- **Tokens:** add the missing values from Part A item 3 to `tokens.json`; `cargo xtask tokens` then generates `Tokens.swift`. CI fails if it is stale.
- **Status item:** the icon in every state from `menubar/m1`, drawn per menu bar appearance:
  - template anchor
  - amber count pill (16 pt high, min 18 wide, radius 8, 11.5 bold)
  - the longest wait in orange once stale
  - done-only check
  - paused bell, quiet moon, red `!` badge for needs fixing
- **Panel** (400 pt, padding 16, radius 12):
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
  - RSS ≤ 30 MB with the panel closed, ≤ 60 MB open.

### M5 · Native notifications and the settings window
- **First step, a spike:** does `UNUserNotificationCenter` authorize an ad-hoc-signed app on macOS 13–27? Record the result in the PR.
- **If yes:** banners exactly per `spec/notifications.md` §2:
  - request and thread id `wk.<sid>`
  - state tile attachment from `notification.state_tile`
  - sound on the first ping only
  - categories without Reply, Allow once and Deny until M9
  - Time Sensitive only with the entitlement, so off for now
- **If no, or with `native_notifications=off`:** AppleScript.
- **Linux:** `notify-send` per §3.
- **Settings window (`n1`):** writes through `config_set`. Its preview follows `notify_detail`.
- `watchkeeper agent --demo <type>` triggers each `n2` banner.
- **Done when:** every `n2` banner type can be triggered and matches the board. Clicking jumps. Mute works from the banner.

### M6 · Terminal app, read-only
- `watchkeeper` with no arguments opens the app, fed by `agent.sock`, or by the files directly when no agent runs.
- **Match:** `tui/01`, `02` (transcript tail, no reply box), `05`, `08`.
- **Widths:** ≥ 120 columns → full table; 80–119 → compact; smaller → one line.
- `NO_COLOR` and the `ansi256` fallback, both from generated `tokens.rs`.
- **Done when:** golden buffers at 164×34 and 80×24 match the templates' layout with the same sample data, and RSS ≤ 20 MB.

### M7 · Terminal app, actions
- Keys per `tokens.json` → `terminal.keys`:
  - copy: `pbcopy`, `wl-copy`, `xclip`, or OSC 52 over SSH
  - mute, pause, jump, help
  - the `:` palette (`tui/04`)
- **Screens:** Signals (`tui/06`), Settings and doctor (`tui/07`).
- **Done when:** every key shown on 01, 02 and 04–08 does what its label says, except reply.

### M8 · Slack app mode
- Setup with webhook or app; the manifest is `spec/slack-app-manifest.yml`. Tokens go to the Keychain or a 0600 file.
- Threads, edits, the Mute button over Socket Mode (`tungstenite` + rustls), and `digest`, per `spec/notifications.md` §4. Store `slack_posted` events.
- **Done when:**
  - A recorded fake Slack API receives exactly the calls for one session's life: first ping, two reminders, answered (edit + thread reply), Mute button, digest.
  - Webhook mode is unchanged.

### M9 · Reply and permission answers
- **Spike, at most 2 days, written up in the PR:**
  - (a) keystrokes into the session's terminal
  - (b) a hook that decides the permission prompt
  - (c) `claude attach`
- Stop for the maintainer's decision.
- **Then:** build only what works, behind `reply=1`:
  - the agent's `reply` and `answer` ops
  - `tui/02` and `tui/03`
  - `menubar/m2` (Allow/Deny on rows) and `m3`
  - banner actions
- Log `reply_sent` and `prompt_answered` without the text.

### M10 · 1.0
- **README:** new screenshots, the three ways to watch, privacy section, FAQ.
- **Release notes:** migration from 0.2, `CHANGELOG.md`, the version in `.claude-plugin/plugin.json`.
- **Uninstall:** removes the app, binary, agent service and tokens; `--purge` also removes `events/`.
- **Done when:** a fresh Mac with only `/bin/bash`, `curl` and Claude Code installs with the one-liner and gets every feature without SwiftBar or jq.
  - On such a Mac, the bash timers can't run (they need jq). If the agent is down, it comes back through launchd's `KeepAlive` and catches up from the files, per M2.
  - The README says this.

---

## Part C · M0 tasks: Rust core and hook

Branch `m0-rust-core` from `main` (after `docs/build-plan` is merged).

### Task 1: Docs follow the native stack

**Files:**
- Modify: `docs/build/IMPLEMENTATION.md`: §1 table and diagram, §2 decisions 1–3 and open decision 2, §4 milestone headings and order per Part B.
- Modify: `CLAUDE.md`:
  - "Where things are": add `crates/`, `macos/`
  - rule 5: hooks run in Rust, with the bash fallback
  - rule 8 and "Commands": `cargo test`, `swift test --package-path macos`
- Modify: `docs/build/PROMPTS.md`: Go → Rust/Swift, new milestone numbers.

- [ ] **Step 1:** Make the edits. Each later milestone's text is the Part B text.
- [ ] **Step 2:** Check: `grep -rnE --exclude-dir=plans 'Go module|Bubble Tea|Lip Gloss|(^|[^a-z])go test|cmd/watchkeeper' CLAUDE.md docs/build` prints nothing. (A doc may still name `MenuBarExtra` as the rejected alternative.)
- [ ] **Step 3:** Commit: `docs: switch the build plan to Rust and Swift`.

### Task 2: Workspace and bash-compatible config reader

**Files:**
- Create: `Cargo.toml`, `crates/wk-core/Cargo.toml`, `crates/wk-core/src/lib.rs`, `crates/wk-core/src/paths.rs`, `crates/wk-core/src/config.rs`
- Create: `crates/watchkeeper/Cargo.toml`, `crates/watchkeeper/src/main.rs`
- Modify: `.gitignore` (add `/target`)

**Interfaces:**
- Produces:
  - `paths::root() -> PathBuf`: `$WATCHKEEPER_DIR`, else `$HOME/.claude/watchkeeper`
  - `Config::load(root: &Path) -> Config`
  - `Config::parse(text: &str) -> Config`
  - `Config::get(&self, key: &str) -> Option<&str>`: `None` when unset or empty
  - `Config::num(&self, key: &str, default: u64) -> u64`

- [ ] **Step 1: Write the failing test** in `config.rs`:

```rust
#[test]
fn reads_like_bash_conf() {
    let c = Config::parse("enforce_footer = 1\nquiet_hours=22-8 # night\nnotify=\"desktop,slack\"\r\n  notify_after=5\nnotify_after=7\nodd=a b\nempty=\nhash=a#b\n");
    assert_eq!(c.get("hash"), Some("a"));               // bash cuts at the first `#`, anywhere
    assert_eq!(c.get("enforce_footer"), Some("1"));
    assert_eq!(c.get("quiet_hours"), Some("22-8"));
    assert_eq!(c.get("notify"), Some("desktop,slack")); // `notify_after=` must not match `notify`
    assert_eq!(c.get("notify_after"), Some("7"));       // last line wins
    assert_eq!(c.get("odd"), Some("ab"));               // bash strips every space
    assert_eq!(c.get("empty"), None);
    assert_eq!(c.num("stale_minutes", 15), 15);
    assert_eq!(Config::parse("stale_minutes=1x").num("stale_minutes", 15), 15);
}
```

- [ ] **Step 2:** Run `cargo test -p wk-core config`. Expected: FAIL (`Config` not defined).
- [ ] **Step 3:** Implement. Per line:
  - strip leading whitespace
  - require `key`, optional whitespace, `=`, optional whitespace
  - cut the value at its first `#`
  - delete every `"`, `'`, space and `\r`
  
  The last matching line wins. Same as `conf` in `scripts/lib.sh`.
- [ ] **Step 4:** Run `cargo test -p wk-core config`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(core): workspace and config reader matching the bash one`.

### Task 3: Footer parsing and text clipping

**Files:** Create `crates/wk-core/src/footer.rs`.

**Interfaces:**
- Produces:
  - `clip(s: &str, n: usize) -> String`
  - `field(msg: &str, key: &str) -> Option<String>`: last `⟦key: …⟧`, clipped to 80
  - `state_of(msg: &str) -> Option<&'static str>`: one of `done`, `needs-you`, `blocked`, `working`, `unknown`

- [ ] **Step 1: Write the failing tests:**

```rust
#[test] fn clip_collapses_and_cuts() {
    assert_eq!(clip("Fix the   login\nredirect bug", 60), "Fix the login redirect bug");
    assert_eq!(clip(&"é".repeat(61), 60), format!("{}…", "é".repeat(59))); // counts chars, not bytes
}
#[test] fn last_footer_wins() {
    let m = "Done.\n\nExample in text: ⟦state: done⟧\n⟦mission: fix login redirect⟧ ⟦state: Needs-you (pick one)⟧ ⟦next: choose option A or B⟧";
    assert_eq!(state_of(m), Some("needs-you"));
    assert_eq!(field(m, "mission").as_deref(), Some("fix login redirect"));
    assert_eq!(field(m, "next").as_deref(), Some("choose option A or B"));
    assert_eq!(state_of("ok"), None);
    assert_eq!(state_of("⟦state: maybe⟧"), Some("unknown"));
}
```

- [ ] **Step 2:** Run `cargo test -p wk-core footer`. Expected: FAIL.
- [ ] **Step 3:** Implement by scanning strings, without the `regex` crate. `state_of` lowercases the field and takes the longest matching state prefix.
- [ ] **Step 4:** Run `cargo test -p wk-core footer`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(core): status footer parsing`.

### Task 4: Hook state transitions (port of the jq program in `scripts/watchkeeper.sh:54-92`)

**Files:** Create `crates/wk-core/src/hook.rs`.

**Interfaces:**
- Consumes: `footer::{clip, field, state_of}`.
- Produces:
  - `safe_sid(s: &str) -> bool`: false for empty, a `/` anywhere, or a leading `.`
  - `apply(old: &Map<String, Value>, input: &Value, event: &str, now: i64) -> Map<String, Value>`

- [ ] **Step 1: Write the failing tests.** One test per case of `tests/run.sh:32-78`, as data, for example:

```rust
#[test] fn permission_then_tool_ran() {
    let s = apply(&Map::new(), &json!({"session_id":"s-1","cwd":"/tmp/demo-project"}), "SessionStart", 100);
    assert_eq!(s["state"], "idle"); assert_eq!(s["started_at"], 100);
    let s = apply(&s, &json!({"session_id":"s-1","message":"Claude needs your permission to use Bash","notification_type":"permission_prompt"}), "Notification", 110);
    assert_eq!((s["state"].as_str(), s["reason"].as_str()), (Some("needs-you"), Some("permission")));
    let s = apply(&s, &json!({"session_id":"s-1","tool_name":"Bash"}), "PostToolUse", 120);
    assert_eq!(s["state"], "working"); assert!(s.get("reason").is_none());
    let same = apply(&s, &json!({"session_id":"s-1","notification_type":"idle_prompt","message":"waiting"}), "Notification", 130);
    assert_eq!(same, s); // unchanged, updated_at not bumped
}
#[test] fn unsafe_ids() { for id in ["", "../escape", ".x", "a/b"] { assert!(!safe_sid(id)); } assert!(safe_sid("7c2e91f0-4b1d")); }
```

Also cover:
- `mission_guess` takes the first prompt only, clipped to 60
- `Stop` sets `turn_ended_at`, `footer` true or false, keeps `mission` when the footer is missing, and gives `idle` without a footer
- `SessionEnd` sets `ended` and `ended_reason`
- an unknown event returns `old`

- [ ] **Step 2:** Run `cargo test -p wk-core hook`. Expected: FAIL.
- [ ] **Step 3:** Implement `apply`, branch by branch as in the jq program. Keep key order (`serde_json` `preserve_order`) so files diff cleanly against bash output.
- [ ] **Step 4:** Run `cargo test -p wk-core hook`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(core): hook state transitions`.

### Task 5: Terminal object, events log, mute

**Files:**
- Create: `crates/wk-core/src/terminal.rs`, `crates/wk-core/src/events.rs`
- Modify: `scripts/dispatch.sh` (`check`: skip `notify` when `$ROOT/state/muted/$sid` exists)
- Modify: `tests/run.sh` (a muted case in the notifications section)

**Interfaces:**
- Produces:
  - `terminal_info(env: &dyn Fn(&str) -> Option<String>, tty: Option<String>) -> Map<String, Value>`: fields per `spec/states-and-data.md` §3; `label` from the rules below
  - `events::append(root: &Path, at: i64, kind: &str, fields: Map<String, Value>) -> io::Result<()>`: one line in `events/YYYY-MM-DD.jsonl` (local date via `libc::localtime_r`), a single `write` with `O_APPEND`, skipped if the line exceeds 4000 bytes
  - `mute_path(root: &Path, sid: &str) -> PathBuf`: `state/muted/<sid>`

- [ ] **Step 1: Write the failing tests:**

```rust
#[test] fn iterm_label() {
    let env = |k: &str| match k { "TERM_PROGRAM" => Some("iTerm.app".into()), "ITERM_SESSION_ID" => Some("w0t2p0:6F1C".into()), _ => None };
    let t = terminal_info(&env, Some("/dev/ttys004".into()));
    assert_eq!(t["label"], "iTerm2 · tab 3"); assert_eq!(t["iterm_session"], "w0t2p0:6F1C"); assert_eq!(t["tty"], "/dev/ttys004");
}
#[test] fn tmux_pane_only_inside_tmux() {
    let env = |k: &str| (k == "TMUX_PANE").then(|| "%12".to_string());
    assert!(terminal_info(&env, None).get("tmux_pane").is_none());
}
#[test] fn events_are_lines() {
    let d = tempdir(); events::append(d.path(), 1764847200, "state", json!({"sid":"s-1","state":"needs-you","reason":"question"}).as_object().unwrap().clone()).unwrap();
    let line = std::fs::read_to_string(only_file(d.path().join("events"))).unwrap();
    let v: Value = serde_json::from_str(line.trim_end()).unwrap();
    assert_eq!((v["at"].as_i64(), v["kind"].as_str()), (Some(1764847200), Some("state")));
}
```

`tty` source: the caller runs `ps -o tty=,ppid= -p <pid>`, starting from the hook's parent and going up at most 3 ancestors. It takes the first tty that isn't `??` or `?` and prefixes it with `/dev/`.

Labels: `iTerm.app` → `iTerm2 · tab {t+1}` from `w<w>t<t>p<p>`; `Apple_Terminal` → `Terminal`; `WezTerm` → `WezTerm · pane {WEZTERM_PANE}`; `ghostty` → `Ghostty`; `vscode` → `VS Code`; kitty → `kitty · window {KITTY_WINDOW_ID}`. Inside tmux, the caller replaces the label with `tmux {#S}:{#I}` from `tmux display-message -p -t $TMUX_PANE '#S:#I'`, which is shown in `menubar/n3` as "In tmux work:3".

`tempdir` and `only_file` are test helpers in `crates/wk-core/src/testutil.rs` (under `#[cfg(test)]`, no dev-dependency).

- [ ] **Step 2:** Run `cargo test -p wk-core terminal events`. Expected: FAIL.
- [ ] **Step 3:** Implement. Add the bash mute check and its test in `tests/run.sh`: `touch "$W/state/muted/s-9"`, then `check s-9 … notify 1` records no send.
- [ ] **Step 4:** Run `cargo test -p wk-core && tests/run.sh`. Expected: PASS, including the new muted case.
- [ ] **Step 5:** Commit: `feat(core): terminal info, events log, mute`.

### Task 6: `watchkeeper hook <Event>`

**Files:**
- Create: `crates/watchkeeper/src/hook_cmd.rs`
- Create: `crates/watchkeeper/tests/hook_cli.rs`

**Interfaces:**
- Consumes: Tasks 2–5.
- Produces: `watchkeeper hook <Event>`, with the same stdin, stdout, files and exit code as `scripts/watchkeeper.sh`. In addition:
  - writes `terminal` at `SessionStart`
  - appends a `state` event when `state` changed
  - removes the mute file at `SessionEnd`
- Environment: `WATCHKEEPER_SCRIPTS` (folder of `dispatch.sh`, set by the shim).

Behaviour, in order (mirrors the bash script):
1. `WATCHKEEPER_CHILD` set: drain stdin, exit 0.
2. `PostToolUse`: exit 0 unless some `sessions/*.json` contains `"reason":"permission"` (with optional spaces).
3. Read stdin, at most 16 MB, then parse. Invalid JSON or an unsafe id: exit 0, write nothing.
4. `apply`, then write the file (temp file `<sid>.json.<pid>`, then rename).
5. For `Stop`, `Notification` and `SessionEnd`, when the compact JSON changed and `CLAUDE_CODE_ENTRYPOINT` doesn't start with `sdk` (or `WATCHKEEPER_FORCE` is set): run `/bin/bash $WATCHKEEPER_SCRIPTS/dispatch.sh schedule <sid> <event>` in the foreground, with stdio sent to null, and wait. This is what `scripts/watchkeeper.sh:103` does, and `tests/run.sh:254` depends on it. `dispatch.sh` detaches its own timers.
6. `SessionStart`:
   - remove `disabled`
   - delete session files older than 7 days
   - print the footer rule (exact text of `scripts/watchkeeper.sh:117-126`) unless the run is `sdk*` and `WATCHKEEPER_FORCE` is unset
7. `Stop` with `enforce_footer` (or `WATCHKEEPER_ENFORCE`) not 0, `stop_hook_active` not true, and no footer in the message: print `{"decision":"block","reason":"Add the session status footer line (⟦mission: …⟧ ⟦state: …⟧ ⟦next: …⟧) and nothing else."}`.

- [ ] **Step 1: Write the failing integration tests** in `hook_cli.rs`, each running the built binary with a temp `WATCHKEEPER_DIR`:
  - `garbage_stdin_writes_nothing`: inputs `""`, `"not json"`, and a 10 MB `last_assistant_message`. Exit 0; no `sessions/*.json` for bad input; the big one is stored with `mission` ≤ 60 chars.
  - `parallel_hooks_leave_valid_json`: 50 threads run `Stop` and `PostToolUse` on `s-1`. Afterwards `sessions/s-1.json` parses, and no `*.json.*` temp files remain.
  - `hostile_text_stays_text`: a `Stop` message ending `⟦mission: a|b\u{7}c ⟦x⟧` stores `mission == "a|b\u{7}c ⟦x"` in a file that parses. Display layers clean control characters, not the hook.
- [ ] **Step 2:** Run `cargo test -p watchkeeper --test hook_cli`. Expected: FAIL.
- [ ] **Step 3:** Implement `hook_cmd::run(event: &str) -> i32` and wire `main.rs`: `watchkeeper hook <Event>`. Unknown subcommands print usage and exit 2.
- [ ] **Step 4:** Run `cargo test`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat: watchkeeper hook`.

### Task 7: Shim, parity run, budgets, CI

**Files:**
- Modify: `scripts/watchkeeper.sh` (after the `WATCHKEEPER_CHILD` line)
- Create: `tests/perf.sh`
- Modify: `.github/workflows/ci.yml`

- [ ] **Step 1:** Add the shim:

```bash
WK_BIN="${WATCHKEEPER_BIN:-${WATCHKEEPER_DIR:-$HOME/.claude/watchkeeper}/bin/watchkeeper}"
if [ -z "${WATCHKEEPER_BASH_HOOK:-}" ] && [ -f "$WK_BIN" ] && [ -x "$WK_BIN" ]; then
  shopt -s execfail   # a binary that can't start falls through to the bash hook below
  WATCHKEEPER_SCRIPTS="$(cd "$(dirname "$0")" && pwd)" exec "$WK_BIN" hook "${1:-}"
  shopt -u execfail
fi
```

- [ ] **Step 2:** Run the parity check. `cargo build --release && WATCHKEEPER_BIN="$PWD/target/release/watchkeeper" tests/run.sh` must print 0 failures, and so must `tests/run.sh` alone (bash path). On macOS, also run both with `/bin/bash tests/run.sh`.
  - Only one bash assertion changes, because the Rust hook creates `events/`. `tests/run.sh:76` ("unsafe session id ignored") becomes: no `escape*` file anywhere under `$WATCHKEEPER_DIR` or its parent, and `ls "$WATCHKEEPER_DIR"` shows nothing besides `sessions` and `events`.
- [ ] **Step 3:** Write `tests/perf.sh`:
  - runs `watchkeeper hook Stop` 200 times on a fixture
  - prints p50 and max RSS (`/usr/bin/time -l` on macOS, `-v` on Linux)
  - exits 1 above 10 ms p50 or 5 MB RSS
- [ ] **Step 4:** Extend CI:
  - a `rust` job (ubuntu + macOS): `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo build --release`
  - then `WATCHKEEPER_BIN=… tests/run.sh` (macOS also `/bin/bash`) and `tests/perf.sh`
  - ShellCheck now covers `tests/perf.sh`
- [ ] **Step 5:** Check by hand which terminal variables reach `SessionStart` in iTerm2, Terminal.app, tmux, WezTerm, Ghostty and VS Code (`cat sessions/<id>.json | jq .terminal`). Put the table in the PR.
- [ ] **Step 6:** Commit: `feat: hand the hook over to the binary; parity and budget checks in CI`.
