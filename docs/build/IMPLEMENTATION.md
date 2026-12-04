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
| **Hooks** (today, bash) | Claude Code hooks that record each session's state, mission and next step | macOS, Linux | — |
| **`watchkeeper` binary** (new, Go) | One-shot commands (`status`, `next`, `jump`, `config`, `doctor`), the full-screen **terminal app**, and `watchkeeper agent`, a background service that schedules and sends notifications and serves a local API | macOS, Linux | `tui/01`–`08` |
| **Watchkeeper.app** (new, Swift) | Menu bar icon and menu, settings window, native notifications with buttons. A client of the agent. Replaces the SwiftBar plugin. | macOS 13+ | `menubar/m1`–`m5`, `n1`, `n2` |
| **Slack** (today: webhook; new: app mode) | Messages in one channel; in app mode, threads, edits, a Mute button and a daily summary | any | `menubar/n3` |

```
Claude Code ──hooks──► scripts/watchkeeper.sh ──► sessions/<id>.json (+terminal)
                                     └─────────► events/YYYY-MM-DD.jsonl
                                                         │
                                  watchkeeper agent ◄────┘  (watches files, claude agents --json)
                                  │  schedules pings: notify_steps, rules, quiet hours, cap, pause, mute
                                  │  sends: Slack (webhook or app + Socket Mode), Linux D-Bus,
                                  │         Mac → Watchkeeper.app (fallback: AppleScript)
                                  └─ agent.sock (JSON lines, 0600)
                                        ▲                 ▲
                          Watchkeeper.app (menu,     watchkeeper tui / status / next
                          settings, banners)         (terminal app, one-shot commands)
```

Fallbacks, so nothing breaks while parts are missing:
- No agent running → the hook keeps using `scripts/dispatch.sh` timers, as today.
- No Mac app → the agent sends AppleScript notifications, as today.
- No Go binary → the SwiftBar plugin keeps working, as today.

## 2. Decisions

Already decided (follow them):
1. Hooks stay in bash, compatible with macOS `/bin/bash` 3.2, fast, never blocking Claude Code.
2. The `watchkeeper` binary is Go: Bubble Tea and Lip Gloss for the terminal app. It is one static binary per platform, published on GitHub Releases with SHA-256 checksums. `install.sh` downloads and verifies it the same way it does jq.
3. The Mac app is Swift and SwiftUI (`MenuBarExtra` with the window style, AppKit where needed). It is a client: no scheduling logic, it asks the agent.
4. The agent owns notification scheduling once it is running. `dispatch.sh` stays as the fallback, and its behaviour defines the expected results for the agent's tests.
5. One color meaning everywhere: amber = needs you (this replaces the menu bar's red). Values come from `tokens.json`.
6. Slack can never reply to a session or approve a command. Its only button is "Mute this session".
7. The privacy promises in the README stay true. Slack gets the folder name, mission, next step, times and the terminal tab label, nothing else.

Open: ask the maintainer, don't decide alone:
1. **Reply and permission answers** (M9): how text and answers reach a session. Run the spike first. Never fake this UI.
2. **Apple Developer ID** for signing and notarizing Watchkeeper.app. Native notifications and Time Sensitive need a signed app.
3. **Distribution of the app:** a Homebrew cask, `install.sh`, or both.
4. **Names:** "Signals" and "pings" in the terminal app versus "notifications" and "reminders" in the README. The designs use both; pick one pair per surface and record it in the README.

## 3. Local API (`agent.sock`)

Unix domain socket at `~/.claude/watchkeeper/agent.sock`, mode 0600, newline-delimited JSON. Requests carry an `id`, and responses echo it.

| Request `op` | Fields | Response |
|--------------|--------|----------|
| `snapshot` | — | `{sessions: [...], signals: {paused_until, quiet_until, sent_today, daily_max, scheduled: [...], sent: [...]}, problems: [...]}` |
| `subscribe` | — | stream of `{event: "sessions" \| "signals" \| "problems" \| "post_notification" \| "withdraw_notification", ...}` |
| `jump` | `sid` | `{ok, method}` |
| `mute` | `sid`, `on` | `{ok}` |
| `pause` / `resume` | `minutes` | `{ok, paused_until}` |
| `test_notify` | `channel` | `{ok, error?}` |
| `config_get` / `config_set` | `key`, `value` | `{ok, value \| error}` (same validation as the CLI) |
| `doctor` | — | `{checks: [{id, ok, title, detail, fix?}]}` |
| `logbook` | `date` | `{entries: [...]}` |
| `resume_command` / `attach_command` | `sid` | `{command}` |
| `reply` | `sid`, `text` | M9 only; `{ok}` or `{error: "unsupported"}` |
| `answer` | `sid`, `choice` | M9 only; same as `reply` |

The session objects and the `problems` list follow `spec/states-and-data.md`. `post_notification` carries the fields from `spec/notifications.md` (`id`, `thread`, `title`, `subtitle`, `body`, `category`, `sound`, `level`, `state`). The Mac app acknowledges it. If no client acknowledges within 2 seconds, the agent uses the AppleScript fallback.

## 4. Milestones

Each milestone is one branch and one PR that can ship on its own. Don't start the next one until the current PR is merged or the maintainer says so. Each has the screens to match, what "done" means, and the tests required.

### M0 · Groundwork in bash (no UI change)
- `scripts/sessions.sh list [--json]`: move the merge and grouping from `menubar/watchkeeper.30s.sh` into it; the menu bar calls it. Add a golden test that the menu bar's output is byte-identical before and after on fixture data.
- Events log helper in `lib.sh` (`event KIND JSON`); the hook writes `state` events on change; `dispatch.sh` writes `ping_*` events.
- `terminal` object at `SessionStart` (spec §3). Check by hand which variables reach the hook in iTerm2, Terminal.app, tmux, WezTerm, Ghostty and VS Code; note the results in the PR.
- Mute: `state/muted/<sid>`, honoured by `dispatch.sh`, cleared at `SessionEnd`.
- Read the new config keys with defaults (`settings.md` §2) without using them yet.
- **Done when:** `bash tests/run.sh` passes on Linux and on macOS with `/bin/bash`; ShellCheck is clean; the menu bar looks exactly as before.

### M1 · The `watchkeeper` binary and one-shot commands
- Go module (`cmd/watchkeeper`, `internal/...`). `internal/sessions` reproduces `sessions.sh list --json`; a parity test runs both on the same fixtures and compares the output.
- Commands:
  - `status`, with `--all`, `--json`, `--tmux` and `--prompt`; the last two read a 10-second cache
  - `next`
  - `config get|set|list`, validated per `settings.md`, keeping comments and unknown keys
  - `doctor`, with the checks shown in `tui/07` and `menubar/m5`
- Release workflow: darwin-arm64, darwin-amd64, linux-amd64, linux-arm64, plus checksums.
- `install.sh` installs and verifies the binary, links it into `~/.local/bin`, and `--uninstall` removes it.
- **Match:** `tui/08` (shell part).
- **Done when:** `watchkeeper status` prints what `tui/08` shows for the fixture data, and `go test ./...` passes in CI.

### M2 · Jump to a session
- Terminal adapters (spec: the proposal table in `IMPLEMENTATION.md` §6): tmux, iTerm2 (AppleScript by session id), Terminal.app (by tty), WezTerm, kitty (with remote control turned on). Anything else: bring the app to the front and copy the attach command.
- `watchkeeper jump <sid|folder>` and `next`. Interim: the SwiftBar plugin's session items call `watchkeeper jump`.
- **Done when:** jump works in each listed terminal (manual checklist in the PR); tests use fake `tmux`, `osascript` and `wezterm` on the PATH that record their arguments.

### M3 · The agent
- `watchkeeper agent`, installed as a LaunchAgent (macOS) or systemd user service (Linux) by `install.sh`. It:
  - watches the files
  - polls `claude agents --json`
  - keeps the session list
  - schedules pings per `spec/states-and-data.md` §6, with `notify_steps`, `notify_on`, folder rules, `quiet_all_day` and the quiet-hours catch-up
  - sends desktop (AppleScript on Mac until M7, D-Bus on Linux) and Slack webhook messages
  - writes events and serves `agent.sock`
- The hook skips the bash timers when `agent.sock` answers.
- **Done when:** with a fake clock, the agent sends the same pings as `dispatch.sh` for the existing test cases, plus new tests for steps, rules, quiet days and catch-up. Killing the agent makes the hook fall back without losing a ping.

### M4 · Terminal app, read-only
- `watchkeeper` with no arguments opens the full-screen app, fed by the agent (or by reading the files directly when no agent runs).
- **Match:** `tui/01` Watch (with the detail pane), `tui/02` Session (transcript tail parser, no reply yet), `tui/05` Logbook, `tui/08` 80×24 layout. Layout: 120 columns or more → full table; 80–119 → compact; smaller → one line.
- Support `NO_COLOR` and a 256-color fallback (`tokens.json` → `terminal.color.*.ansi256`).
- **Done when:** golden tests at 164×34 and 80×24 match the templates' layout with the same sample data (fixtures in `tests/fixtures/`).

### M5 · Terminal app, actions
- Keys from `tokens.json` → `terminal.keys`: copy attach and resume commands (pbcopy, wl-copy, xclip, or OSC 52 over SSH), mute, pause, jump, help (`?`).
- **Match:** `tui/04` palette, `tui/06` Signals, `tui/07` Settings and doctor. Screen `tui/03` waits for M9.
- **Done when:** every key shown on 01, 02, 04–08 does what its label says, except reply.

### M6 · Watchkeeper.app: menu
- Menu bar icon with every state in `menubar/m1`:
  - template anchor (`docs/design/icons/anchor.svg`)
  - amber count pill
  - the longest wait once stale
  - done-only, paused, quiet and needs-fixing badges
- Menu:
  - `m2`: sessions grouped, with the row actions that work now (Jump to terminal, Mute pings, Details, Pause 1 hour, Open in Terminal); Reply, Allow and Deny are hidden until M9
  - `m3`: session detail, without the reply box until M9
  - `m4`: logbook
  - `m5`: edge states
- Global shortcut ⌥⌘W, login item, right-click menu (pause 1 hour, open in Terminal, settings).
- `install.sh` offers to switch from SwiftBar and removes the plugin stub when the app is installed.
- **Done when:** side by side with the screenshots at the same size, the app matches spacing, type, colors and copy. VoiceOver reads every row as "docs, needs you, 12 minutes, update API reference". Everything works by keyboard.

### M7 · Native notifications and the settings window
- `UNUserNotificationCenter` categories and banners exactly per `spec/notifications.md` §2:
  - request id and thread `wk.<sid>`, so reminders replace earlier banners
  - a state tile attachment
  - sound on the first ping only
  - Time Sensitive on "Through Focus" steps (needs the entitlement)
- Linux notifications per §3.
- **Match:** `menubar/n2`, and `menubar/n1`, the settings window, which writes through `config_set`; its preview follows `notify_detail`.
- **Done when:** each banner type on `n2` can be triggered from a debug command (`watchkeeper agent --demo <type>`) and looks like the board. Clicking jumps. Mute works from the banner.

### M8 · Slack app mode
- Setup: choose webhook or app.
  - App mode shows the manifest (`spec/slack-app-manifest.yml`) and asks for the bot token, app-level token and channel, stored as secrets.
  - It sends a test message.
- Threads, edits and the Mute button over Socket Mode, plus the daily summary (`digest`), per `spec/notifications.md` §4. Store each first message's `ts` in the events log (`slack_posted`).
- **Match:** `menubar/n3`.
- **Done when:** a recorded fake Slack API (no network in tests) receives exactly the calls for: first ping, two reminders in the thread, an edit plus a thread reply on answer, a Mute button event and a digest. Webhook mode is unchanged.

### M9 · Reply and permission answers (spike first)
1. **Spike, at most 2 days, written up in the PR:** try each way on current Claude Code:
   - (a) keystrokes into the session's terminal (`tmux send-keys`, iTerm2 `write text`, WezTerm `send-text`, kitty `send-text`)
   - (b) a hook that decides the permission prompt (PreToolUse decisions, or any hook Claude Code now offers for the permission dialog), waiting for an answer from the agent
   - (c) `claude attach`
   
   Record what works, per terminal and Claude Code version.
2. Build only what works reliably, behind `reply=1` (default `0`):
   - the agent's `reply` and `answer` ops
   - the reply box in `tui/02` and `menubar/m3`
   - the permission dialog in `tui/03` and `menubar/m3`
   - the Reply, Allow once and Deny actions in Mac banners
   - the Allow once / Deny buttons on `m2` rows
3. Show exactly what will be sent before sending. Log `reply_sent` and `prompt_answered` without the text. Nothing from Slack.
- **Done when:** replying and "allow once" work in tmux (and any other terminal the spike proved). Everywhere else the controls are hidden and the attach command is offered.

### M10 · 1.0
- README:
  - new screenshots (`docs/design/*/screenshots/`)
  - the three ways to watch: menu bar app, terminal app, notifications
  - an updated privacy section
  - FAQ
- Migration notes from 0.2, `CHANGELOG.md`, the version in `.claude-plugin/plugin.json`.
- Uninstall removes the app, binary, agent service and tokens; `--purge` also removes `events/`.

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
- **Performance:** a hook adds under 50 ms typical; `status --tmux` answers under 50 ms; the agent stays idle (no busy loops); the menu opens instantly from the agent's snapshot.
- **Privacy:** nothing new leaves the computer. Secrets only in Keychain or a 0600 file. Never log reply text, prompts or transcripts.
- **Compatibility:** session JSON additions are optional; config stays `key=value` without spaces; existing installs keep working at every milestone.
- **Tests:** bash in `tests/run.sh` (bash 3.2 on macOS CI), Go with `go test ./...` and golden screens, Swift with unit tests for view models and snapshot tests for views. No network and no real Claude Code in tests.
- **Docs:** each PR updates the README and `CHANGELOG.md` for anything a user can notice.

## 6. Jump adapters (reference for M2)

| Terminal | How | Needs |
|----------|-----|-------|
| tmux (any emulator, also over SSH) | `switch-client`, `select-window`, `select-pane` with the recorded pane id | `tmux_pane` |
| iTerm2 | AppleScript: find the session whose unique id matches `ITERM_SESSION_ID`, select it, activate | `iterm_session` |
| Terminal.app | AppleScript: find the tab whose `tty` matches | `tty` |
| WezTerm | `wezterm cli activate-pane --pane-id` | `wezterm_pane` |
| kitty | `kitty @ focus-window --match id:` | remote control on |
| Ghostty, VS Code, Warp, others | bring the app to the front, copy the attach command, say so | — |

## 7. Risks

| Risk | What to do |
|------|------------|
| `claude agents --json` changes shape | one parser, a doctor check, and the "update Claude Code" state from `m5` |
| Terminal variables don't reach hooks | check by hand in M0; fall back to tty matching |
| Claude Code's prompt UI changes, breaking key-based answers | M9 stays off by default; check the version; prefer a hook-based answer if the spike shows it works |
| Unsigned app can't post rich notifications | resolve open decision 2 before M7; until then the AppleScript fallback |
| Two writers of the same file | events are append-only short lines; session files keep write-then-rename; config only through `config set` |
