# Claude Watchkeeper ⚓

**Never lose track of a Claude Code session again.**

You start a few Claude Code sessions, give each one a task, switch to something else… and an hour later you no longer know which one is waiting for you, which one finished long ago, and what each one was even for.

Watchkeeper keeps watch for you from one fast native command and background agent:

- **Every session states its mission and need.** Claude ends each reply with a short status line:

  ```
  ⟦mission: fix login redirect⟧ ⟦state: needs-you⟧ ⟦next: confirm the fix⟧
  ```

- **Three ways to watch:**
  1. **Menu bar app (`Watchkeeper.app`, macOS 13+):** native popover (`⌥⌘W`), permission cards, state timeline, logbook, and Dark Settings window.
  2. **Terminal app & CLI (`watchkeeper`, macOS & Linux):** full-screen interactive TUI (`Watch`, `Logbook`, `Signals`, `Settings`) plus `status`, `status --tmux`, `status --prompt`, `jump`, and `next`.
  3. **Notifications:** native Mac banners (`UNUserNotificationCenter`), Linux `notify-send`, Slack incoming webhooks, and interactive Slack App Mode threads + digest.

---

## Install (about a minute)

Open a terminal, paste this line, and press Enter:

```bash
curl -fsSL https://raw.githubusercontent.com/Nomad06/claude-watchkeeper/main/install.sh | bash
```

**Fresh Mac with only `/bin/bash`, `curl`, and Claude Code:** the one-liner installs the plugin, the `watchkeeper` command, the background agent (a `launchd` LaunchAgent) and `Watchkeeper.app` (`~/Applications/Watchkeeper.app`), with no SwiftBar and no `jq`. The bash timers, which send pings when the agent isn't running, need `jq`, so they can't run on such a Mac. If the agent goes down (it crashed or was killed), `launchd` starts it again (`KeepAlive`), and it catches up from the saved session files.

What the installer sets up:

1. Checks that [Claude Code](https://claude.com/claude-code) is installed.
2. Adds the `watchkeeper` plugin to Claude Code.
3. Downloads the checksum-verified `watchkeeper` binary (checked against the release's published `SHA256SUMS`) into `~/.claude/watchkeeper/bin` and links `~/.local/bin/watchkeeper`.
4. Starts `watchkeeper agent` as a login service (`LaunchAgent` on macOS, `systemd --user` on Linux; pass `--no-agent` to use the bash timers instead).
5. On macOS, downloads `Watchkeeper.app` (verified against `SHA256SUMS`) into `~/Applications/Watchkeeper.app` and removes any legacy SwiftBar watchkeeper stub (pass `--no-menubar` to skip the app).
6. Asks how you want to be notified (`Mac notifications`, `Mac + Slack`, `Slack only`, `No notifications`, or interactive `Slack app` mode).

> On Linux, `Watchkeeper.app` is skipped automatically; hooks, `watchkeeper` TUI/CLI, `notify-send`, Slack, and the `systemd` agent all work natively. When the computer has no `jq` and the agent runs, the installer doesn't download `jq`, so there are no bash timers: if the agent crashes, `systemd` starts it again (`Restart=on-failure`) and it catches up from the files. If your data directory path exceeds 92 bytes (too long for a Unix domain socket path), the installer falls back to downloading a verified private `jq` for the bash timers.

<details>
<summary>Prefer installing from inside Claude Code (status lines only)?</summary>

```
/plugin marketplace add Nomad06/claude-watchkeeper
/plugin install watchkeeper@claude-watchkeeper
```
</details>

---

## Three ways to watch

Screenshots are from the design, with sample data.

### 1. Menu bar app (`Watchkeeper.app`, macOS 13+)

Lives in your menu bar with instant status counts and opens with a click or `⌥⌘W`:

| Menu bar icon | Logbook |
|---|---|
| ![Menu bar icon states](docs/design/menubar/screenshots/m1-icon.png) | ![Menu bar logbook view](docs/design/menubar/screenshots/m4-logbook.png) |

- Jump straight to the session's `tmux`, `iTerm2`, `Terminal`, `WezTerm`, or `kitty` tab, or copy `claude attach <id>` elsewhere.
- Browse the 14-day Logbook chart, search closed sessions, resume a closed session in a new tab, and configure all notifications live with a real-time Mac/Slack banner preview.

### 2. Terminal app & CLI (`watchkeeper`)

Run `watchkeeper` with no arguments inside any terminal (`macOS` or `Linux`, works over SSH, adapts to `< 80`, `80–119`, and `≥ 120` column layouts, and respects `NO_COLOR`):

| Logbook (`05`) | Signals (`06`) |
|---|---|
| ![TUI Logbook screen](docs/design/tui/screenshots/05-logbook.png) | ![TUI Signals screen](docs/design/tui/screenshots/06-signals.png) |

- **Keys:** `1`–`4` switch views (`Watch`, `Logbook`, `Signals`, `Settings`), `:` opens the Command Palette, `?` opens keyboard help, `↑`/`↓` (`j`/`k`) move selection or scroll, `↵` jumps to the terminal (or resumes a closed session in a new tab from the Logbook), `o` opens session detail (`^j` jump), `n` jumps to the longest-waiting session, `p` pauses pings for 1h, `m` mutes a session, `a`/`y` copy attach/resume commands (`pbcopy`/`wl-copy`/`xclip` locally or OSC 52 over SSH), `/` filters or searches, `g` toggles Watch grouping (`state`/`folder`), and `q` quits.

CLI commands (scriptable with `--json` where shown):

```bash
watchkeeper                    # open the full-screen terminal UI
watchkeeper status             # sessions waiting or blocked (use --all or --json)
watchkeeper next               # jump to the session waiting longest
watchkeeper jump <sid|folder>  # focus the session's terminal tab/pane
watchkeeper sessions --json    # every open session, capabilities, and last question
watchkeeper config list        # list all 19 settings (supports get KEY / set KEY VALUE)
watchkeeper doctor [--json]    # verify hooks, agent, app, Slack credentials, and tools
watchkeeper agent              # background notification/logbook daemon (agent.sock)
```

Status bar & shell prompt snippets (reads from a ≤ 10s local cache, never spawns `claude`):

```bash
set -g status-right '#(watchkeeper status --tmux)'             # tmux
setopt PROMPT_SUBST; PROMPT+='$(watchkeeper status --prompt)'    # zsh
PS1='$(watchkeeper status --prompt=bash) '"$PS1"                # bash
```

| Glyph | State | Meaning |
|---|---|---|
| `▲` | needs you | waiting on your answer or permission prompt |
| `■` | blocked | cannot continue without something from you |
| `✓` | done | finished its turn |
| `○` | idle | open, nothing running |
| `●` | working | actively running |

A `~` prefix means nobody has interacted with the session for longer than `stale_minutes` (default `15`).

**Jump support by terminal:**

| Terminal | `jump` / `next` | `open_in_new_tab` |
|---|---|---|
| `tmux` | switches client, window, pane | `tmux new-window` |
| `iTerm2` (macOS) | selects session tab & activates | fallback resume cmd |
| `WezTerm` | activates pane (+ activates app on macOS) | `wezterm cli spawn` |
| `kitty` (`listen_on`) | focuses window (+ activates app on macOS) | `kitty @ launch` |
| `Terminal.app` (macOS) | selects matching TTY tab & activates | fallback resume cmd |
| Ghostty, Warp, VS Code, SSH without sockets | activates app (macOS) + copies `claude attach` | fallback resume cmd |

### 3. Notifications (Mac, Linux & Slack)

- **Mac banners (`UNUserNotificationCenter`) & Linux `notify-send`:** fires after `notify_after` minutes (default `10`), with reminders at `30` and `90` minutes (`notify_steps` lets you customize per-step channels + Time Sensitive/focus). Mac banners go away as soon as you answer the session in its terminal, and offer **Jump** and **Mute** (a permission prompt offers **Show**; a finished turn offers **Jump** and **Logbook**). Set `native_notifications=off` for basic AppleScript notifications, or `notify_done=1` to also alert on finished turns.

- **Slack Webhook (`slack_mode=webhook`, default):** posts alerts to a single channel with no threads or interactive controls.
- **Slack App Mode (`slack_mode=app`):** create a Slack app from [docs/build/spec/slack-app-manifest.yml](docs/build/spec/slack-app-manifest.yml) and connect via outbound Socket Mode (zero open ports): sends reminders in-thread, edits the original alert once answered, offers a **Mute this session** button, and optionally posts a daily Logbook digest (`digest=HH:MM`). Slack never receives transcripts, file paths, or any control to reply or approve commands.

Change notification settings any time from `Watchkeeper.app` → **Settings** or:

```bash
curl -fsSL https://raw.githubusercontent.com/Nomad06/claude-watchkeeper/main/install.sh | bash -s -- --notifications
```

---

## Migrating from 0.2

Watchkeeper `1.0` upgrades existing `0.2.x` installs in place:

1. **Run the one-line installer again** (same command above).
2. **Legacy SwiftBar cleanup:** the installed `watchkeeper.30s.sh` SwiftBar plugin stub is removed automatically (`SwiftBar.app` itself is kept under `--yes` and only removed if you confirm interactively).
3. **Settings & history preserved:** your `~/.claude/watchkeeper/config`, `sessions/`, daily `logbook/`, and macOS Keychain `slack-webhook` stay intact and continue working unchanged.
4. **New opt-in features stay off by default:** `slack_mode` stays `webhook` and `digest` stays `off` until you opt in.
5. **`jq` and the bash timers:** the upgrade keeps the `jq` your 0.2 install used (your own, or the private copy in `~/.claude/watchkeeper/bin`), so the bash timers stay as the fallback. On a Mac with no `jq` at all, the bash timers can't run after the upgrade: if the agent goes down (it crashed or was killed), `launchd` starts it again (`KeepAlive`) and it catches up from the saved session files.
6. **Uninstalling later:** a plain `--uninstall` (without `--purge`) also removes the `notify=` line from `config` (the rest of the file stays), so the next install sets up notifications again.

---

## Logbook

When a session ends or sits idle for `logbook_after` minutes (default `60`), Watchkeeper writes a structured entry to `~/.claude/watchkeeper/logbook/YYYY-MM-DD.md` containing folder, mission, state, next step, and exact `cd … && claude -r …` resume command (retained `logbook_days=30` days). Set `logbook_summary=ai` to let Claude Haiku add a 4-line summary (`Goal` / `Done` / `Next` / `Blocked`).

---

## Privacy

- **Nothing new leaves your computer.** No account, no server, no analytics. Watchkeeper uses the network only for what you turn on: Slack messages (a webhook, or app mode's outbound Socket Mode connection) and the AI logbook summary (`logbook_summary=ai`). The installer downloads from GitHub only: this repository, the `watchkeeper` binary and `Watchkeeper.app.zip` from its releases (checked against the published `SHA256SUMS` before anything is replaced) and, only when needed, the official `jq` release (checked against its published SHA-256).
- **What Slack receives:** the folder name, what the session is waiting for (needs you, blocked, wants to run a command, or finished), the mission and next step from Claude's status line, and times (how long a session has waited, when it was answered). App mode adds the terminal tab label (for example `In iTerm2 · tab 3`), and its daily summary lists each session's folder, mission, next step and state. The **Mute this session** button carries the session's id, so the agent knows which session to mute. Slack never receives your prompts, the transcript, your code or file paths. The status line is written by Claude, so it can mention what you are working on: `notify_detail=minimal` leaves out the mission and next step.
- **Slack can't reply to a session or approve a command.** Its only button is Mute.
- **Secrets** (the Slack webhook link and the app tokens) live in the macOS Keychain, or on Linux in `0600` files under `~/.claude/watchkeeper/secrets/`. They are never written to `config` and never passed on a command line. `--uninstall` deletes them.
- **What stays on your computer:**
  - One small file per session in `~/.claude/watchkeeper/sessions/`: the mission, state and next step from the status line, the session's folder and transcript paths, its terminal (app, tab label, tty, and the pane, window and socket ids that Jump needs), timestamps, and the first 60 characters of your first prompt (a stand-in mission until Claude writes one). A file that hasn't changed for 8 days is deleted at the next session start.
  - The events log (`events/`, one file per day): states, folder names, times and which pings went out, plus, in Slack app mode, the channel id and message timestamp (`ts`) of each post, so reminders and edits find it. Never your prompts, Claude's replies or the transcript. Day files older than `logbook_days` (at least 8) are deleted at a session start.
  - The logbook: the folder's full path, mission (or that stand-in), state, next step and the resume command (`cd <path> && claude -r <id>`). Days older than `logbook_days` are deleted when a new entry is written.
  - The agent writes no log file of its own (its output goes to `/dev/null`).
- **The AI summary** (off unless you set `logbook_summary=ai`) sends the last part of the session's transcript to Claude Haiku through your own Claude Code (`claude -p`, with session saving off) and writes its four lines into the logbook.
- **Local only:** the agent answers only on `agent.sock` in `~/.claude/watchkeeper/`, a socket only your user can open (mode `0600`). It listens on no network port.
- The menu bar app, the terminal app and the notifications show what your sessions are about. Keep that in mind when sharing your screen.

---

## Uninstall

```bash
curl -fsSL https://raw.githubusercontent.com/Nomad06/claude-watchkeeper/main/install.sh | bash -s -- --uninstall
```

This removes `~/Applications/Watchkeeper.app`, the `watchkeeper` command and its `~/.local/bin/watchkeeper` link, the agent's login service, the Claude Code plugin, your Slack webhook link and app tokens (from the Keychain and from `~/.claude/watchkeeper/secrets/`), and the `notify=` line in `config`. It keeps your sessions, events, logbook, the rest of `config`, and the private `jq` if the installer added one.

Pass `--purge` to also delete the whole `~/.claude/watchkeeper/` folder (`sessions/`, `events/`, `logbook/`, `config`, and the private `jq`):

```bash
curl -fsSL https://raw.githubusercontent.com/Nomad06/claude-watchkeeper/main/install.sh | bash -s -- --uninstall --purge
```

To pause Watchkeeper inside Claude Code without uninstalling, run `/plugin`.

---

## Settings reference (`~/.claude/watchkeeper/config`)

All 19 `key=value` settings (view/edit anytime with `watchkeeper config list` or **Watchkeeper › Settings**):

| Group | Key | Default | Meaning |
|---|---|---|---|
| Watch | `stale_minutes` | `15` | Minutes before showing `~` stale indicator |
| Watch | `enforce_footer` | `0` | `1` = ask Claude once when a session drops the status line |
| Signals | `notify` | `desktop` | `desktop`, `slack`, `desktop,slack`, or `none` |
| Signals | `notify_on` | `question,permission,blocked` | States that trigger notifications |
| Signals | `notify_after` | `10` | Minutes before the first ping |
| Signals | `notify_repeat` | `30,90` | Reminder intervals in minutes |
| Signals | `notify_steps` | `""` | Explicit ladder (e.g. `10:desktop,30:desktop+slack,90:desktop+slack+focus`) |
| Signals | `notify_done` | `0` | `1` = also notify when a turn finishes |
| Signals | `notify_detail` | `mission` | `mission` or `minimal` (folder + wait only) |
| Signals | `notify_daily_max` | `20` | Daily ping cap |
| Signals | `quiet_hours` | `""` | Quiet window, e.g. `22-8` (caught up afterward) |
| Signals | `quiet_all_day` | `""` | Comma-separated quiet weekdays, e.g. `sat,sun` |
| Signals | `notify_sound` | `Glass` | macOS notification sound (`none` for silent) |
| Signals | `native_notifications` | `auto` | `auto`, `on`, or `off` |
| Signals | `slack_mode` | `webhook` | `webhook` or `app` |
| Logbook | `logbook_after` | `60` | Idle minutes before writing a logbook entry |
| Logbook | `logbook_days` | `30` | Days to keep daily logbook and event logs |
| Logbook | `logbook_summary` | `basic` | `basic` or `ai` (4-line Haiku summary) |
| Logbook | `digest` | `off` | `off` or `HH:MM` daily Slack App summary time |

---

## FAQ

**Do I need SwiftBar or `jq`?**
No. On macOS, `Watchkeeper.app` replaces SwiftBar completely, and the native `watchkeeper` binary + `launchd` agent run without `jq`. Without `jq` there are no bash fallback timers: if the agent goes down (it crashed or was killed), `launchd` starts it again (`KeepAlive`) and it catches up from the saved session files.

**I don't see anything in the menu bar.**
On notched MacBooks, menu bar items can hide behind the notch. Check that `Watchkeeper.app` is running (`~/Applications/Watchkeeper.app`), or press `⌥⌘W` to open the popover.

**Will hooks slow down Claude Code or break `claude -p` scripts?**
No. Hooks target `< 10 ms` p50 and fail open after a bounded `50 ms` agent wait without ever blocking Claude Code. Non-interactive (`claude -p` / SDK) sessions never receive the status-line prompt.

**What happens after my Mac wakes from sleep?**
Each waiting session sends at most one catch-up ping (capped by `notify_daily_max`), never a burst of missed reminders.

**Can I reply to a session or answer a permission prompt from Watchkeeper?**
Not in 1.0.

**Can I run Watchkeeper on Linux / over SSH?**
Yes. Hooks, the background `systemd --user` agent, the `watchkeeper` TUI/CLI (including OSC 52 clipboard over SSH and `tmux` jump), `notify-send`, and Slack work on Linux without `Watchkeeper.app`.

---

## How it works

```
Claude Code hooks ─────────┐
(SessionStart, Prompt,     │
 Notification, Tool, Stop) ├──► ~/.claude/watchkeeper/sessions/<id>.json ──┬──► Watchkeeper.app (menu bar)
claude agents --json ──────┼───────────────────────────────────────────────┼──► watchkeeper (TUI & CLI)
                           └──► watchkeeper agent (agent.sock + scheduler) ┴──► Mac / Linux / Slack + Logbook
```

- `crates/watchkeeper`, `crates/wk-core`, `crates/wk-tui`: single native static/release Rust binary (`hook`, `agent`, `status`, `next`, `jump`, `sessions`, `config`, `doctor`, and full-screen `ratatui` TUI).
- `macos/`: native Swift/AppKit + SwiftUI menu bar app (`Watchkeeper.app`) communicating over `~/.claude/watchkeeper/agent.sock`.
- `scripts/`: POSIX/bash 3.2 hook shim (`watchkeeper.sh`), interactive notification setup (`setup.sh`), and fallback bash helpers (`dispatch.sh`, `logbook.sh`, `lib.sh`).
- `install.sh`: installer, upgrader, `--notifications` wizard, and `--uninstall [--purge]`.

---

## Contributing & License

Run all tests locally without network or a live Claude Code install:

```bash
cargo xtask tokens --check && cargo test
swift test --package-path macos
bash tests/run.sh && HOME="$(mktemp -d)" bash tests/install.sh && bash tests/perf.sh
```

[MIT](LICENSE). Unofficial community project, not affiliated with or endorsed by Anthropic. "Claude" is a trademark of Anthropic.
