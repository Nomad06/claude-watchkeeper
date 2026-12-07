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

**Fresh Mac with only `/bin/bash`, `curl`, and Claude Code:** the one-liner installs the plugin, `watchkeeper` binary, background `launchd` agent, and `Watchkeeper.app` (`~/Applications/Watchkeeper.app`) without SwiftBar or `jq`. Because the legacy bash timers need `jq`, they do not run on a Mac without `jq` — if the background agent ever stops, `launchd` (`KeepAlive`) restarts it automatically and it catches up cleanly from the saved session files.

What the installer sets up:

1. Checks that [Claude Code](https://claude.com/claude-code) is installed.
2. Adds the `watchkeeper` plugin to Claude Code.
3. Downloads the signed release binary `watchkeeper` (verified against published `SHA256SUMS`) into `~/.claude/watchkeeper/bin` and links `~/.local/bin/watchkeeper`.
4. Starts `watchkeeper agent` as a login service (`LaunchAgent` on macOS, `systemd --user` on Linux; pass `--no-agent` to use the bash timers instead).
5. On macOS, downloads `Watchkeeper.app` (verified against `SHA256SUMS`) into `~/Applications/Watchkeeper.app` and removes any legacy SwiftBar watchkeeper stub (pass `--no-menubar` to skip the app).
6. Asks how you want to be notified (`Mac notifications`, `Mac + Slack`, `Slack only`, `No notifications`, or interactive `Slack app` mode).

> On Linux, `Watchkeeper.app` is skipped automatically; hooks, `watchkeeper` TUI/CLI, `notify-send`, Slack, and the `systemd` agent all work natively. Note that if your data directory path exceeds 92 bytes (too long for a Unix domain socket path), the installer falls back to downloading a verified private `jq` for the bash timers.

<details>
<summary>Prefer installing from inside Claude Code (status lines only)?</summary>

```
/plugin marketplace add Nomad06/claude-watchkeeper
/plugin install watchkeeper@claude-watchkeeper
```
</details>

---

## Three ways to watch

### 1. Menu bar app (`Watchkeeper.app`, macOS 13+)

Lives in your menu bar with instant status counts and opens with a click or `⌥⌘W`:

| Sessions & quick actions | Session detail & permission prompt | Notification Settings |
|---|---|---|
| ![Menu bar sessions view](docs/design/menubar/screenshots/m2-sessions.png) | ![Menu bar session detail and permission](docs/design/menubar/screenshots/m3-session-and-permission.png) | ![Menu bar settings window](docs/design/menubar/screenshots/n1-notification-settings.png) |

- Jump straight to the session's `tmux`, `iTerm2`, `Terminal`, `WezTerm`, or `kitty` tab, or copy `claude attach <id>` elsewhere.
- Browse the 14-day Logbook chart, search closed sessions, open stale sessions in a new tab, and configure all notifications live with a real-time Mac/Slack banner preview.
- With opt-in `reply=1`, reply directly to waiting sessions or click **Allow once**, **Always allow in `<folder>`**, or **Deny** with an optional explanation.

### 2. Terminal app & CLI (`watchkeeper`)

Run `watchkeeper` with no arguments inside any terminal (`macOS` or `Linux`, works over SSH, adapts to `< 80`, `80–119`, and `≥ 120` column layouts, and respects `NO_COLOR`):

| Watch (`01`) | Session detail (`02`) | Permission prompt (`03`) | Logbook (`05`) |
|---|---|---|---|
| ![TUI Watch screen](docs/design/tui/screenshots/01-watch.png) | ![TUI Session detail](docs/design/tui/screenshots/02-session.png) | ![TUI Permission prompt](docs/design/tui/screenshots/03-permission-prompt.png) | ![TUI Logbook screen](docs/design/tui/screenshots/05-logbook.png) |

- **Keys:** `1`–`4` switch views (`Watch`, `Logbook`, `Signals`, `Settings`), `:` opens the Command Palette, `?` opens keyboard help, `↑`/`↓` (`j`/`k`) move selection or scroll, `↵` jumps to the terminal (or opens the permission prompt when `reply=1`), `o` opens session detail (`^j` jump), `n` jumps to the longest-waiting session, `r` composes a reply (when `reply=1`), `p` pauses pings for 1h, `m` mutes a session, `a`/`y` copy attach/resume commands (`pbcopy`/`wl-copy`/`xclip` locally or OSC 52 over SSH), `/` filters or searches, `g` toggles Watch grouping (`state`/`folder`), and `q` quits.

CLI commands (scriptable with `--json` where shown):

```bash
watchkeeper                    # open the full-screen terminal UI
watchkeeper status             # sessions waiting or blocked (use --all or --json)
watchkeeper next               # jump to the session waiting longest
watchkeeper jump <sid|folder>  # focus the session's terminal tab/pane
watchkeeper sessions --json    # every open session, capabilities, and last question
watchkeeper config list        # list all 20 settings (supports get KEY / set KEY VALUE)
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

**Jump & opt-in reply support by terminal:**

| Terminal | `jump` / `next` | `open_in_new_tab` | Opt-in `reply=1` |
|---|---|---|---|
| `tmux` | switches client, window, pane | `tmux new-window` | `send-keys -l` + `Enter` |
| `iTerm2` (macOS) | selects session tab & activates | fallback resume cmd | `write text` via `osascript` `argv` |
| `WezTerm` | activates pane (+ activates app on macOS) | `wezterm cli spawn` | `wezterm cli send-text --no-paste` |
| `kitty` (`listen_on`) | focuses window (+ activates app on macOS) | `kitty @ launch` | `kitty @ send-text --stdin` |
| `Terminal.app` (macOS) | selects matching TTY tab & activates | fallback resume cmd | unsupported (`claude attach` offered) |
| Ghostty, Warp, VS Code, SSH without sockets | activates app (macOS) + copies `claude attach` | fallback resume cmd | unsupported (`claude attach` offered) |

### 3. Notifications (Mac, Linux & Slack)

![Mac notification banners](docs/design/menubar/screenshots/n2-desktop-notifications.png)

- **Mac banners (`UNUserNotificationCenter`) & Linux `notify-send`:** fires after `notify_after` minutes (default `10`), with reminders at `30` and `90` minutes (`notify_steps` lets you customize per-step channels + Time Sensitive/focus), plus automatic dismissal as soon as you reply. With `reply=1`, Mac banners include inline **Reply**, **Allow once**, and **Deny** actions on capable sessions. Set `native_notifications=off` for basic AppleScript notifications, or `notify_done=1` to also alert on finished turns.

![Slack app mode messages](docs/design/menubar/screenshots/n3-slack-messages.png)

- **Slack Webhook (`slack_mode=webhook`, default):** posts alerts to a single channel with no threads or interactive controls.
- **Slack App Mode (`slack_mode=app`):** create a Slack app from [docs/build/spec/slack-app-manifest.yml](docs/build/spec/slack-app-manifest.yml) and connect via outbound Socket Mode (zero open ports): sends reminders in-thread, edits the original alert once answered, offers a **Mute this session** button, and optionally posts a daily Logbook digest (`digest=HH:MM`). Slack never receives transcripts, file paths, or any control to reply or approve commands.

Change notification settings any time from `Watchkeeper.app` → **Settings** or:

```bash
curl -fsSL https://raw.githubusercontent.com/Nomad06/claude-watchkeeper/main/install.sh | bash -s -- --notifications
```

---

## Opt-in replies & permission answers (`reply=1`)

Disabled by default (`reply=0`). Enable it with `watchkeeper config set reply 1` or in **Watchkeeper › Settings › General**:

- Every send shows the exact text or rule and target terminal before executing.
- Choosing **Always allow** computes a project rule (e.g. `Bash(npm run migrate:*)`) server-side, atomically updates `<project>/.claude/settings.local.json` while preserving all existing keys, and approves the active prompt.
- Neither `reply_sent` nor `prompt_answered` events log the reply or deny-reason text (`{sid, via}` and `{sid, choice}` only).

---

## Migrating from 0.2

Watchkeeper `1.0` upgrades existing `0.2.x` installs in place:

1. **Run the one-line installer again** (same command above).
2. **Legacy SwiftBar cleanup:** any installed `watchkeeper.30s.sh` / `watchkeeper.10s.sh` SwiftBar plugin stub is removed automatically (`SwiftBar.app` itself is kept under `--yes` and only removed if you confirm interactively).
3. **Settings & history preserved:** your `~/.claude/watchkeeper/config`, `sessions/`, daily `logbook/`, and macOS Keychain `slack-webhook` stay intact and continue working unchanged.
4. **New opt-in features stay off by default:** `slack_mode` stays `webhook`, `digest` stays `off`, and `reply` stays `0` until you opt in.

---

## Logbook

When a session ends or sits idle for `logbook_after` minutes (default `60`), Watchkeeper writes a structured entry to `~/.claude/watchkeeper/logbook/YYYY-MM-DD.md` containing folder, mission, state, next step, and exact `cd … && claude -r …` resume command (retained `logbook_days=30` days). Set `logbook_summary=ai` to let Claude Haiku add a 4-line summary (`Goal` / `Done` / `Next` / `Blocked`).

---

## Privacy

- **Local-only by default:** no account, no analytics, no telemetry. Watchkeeper makes network connections only for Slack messages/Socket Mode if enabled, or Haiku logbook summaries (`logbook_summary=ai`) if enabled.
- **No transcripts or secrets leaked:** event logs never record reply text, deny reasons, or transcript turns. Slack messages contain only the folder name, wait time, mission, and next step (or folder + wait time only with `notify_detail=minimal`), and Slack has zero reply/approve capability.
- **Secrets stay locked down:** Slack webhooks and bot/app tokens live in the macOS Keychain (or `0600` files under `~/.claude/watchkeeper/secrets/` on Linux), never in config files or process command lines.
- **Private local IPC:** `agent.sock` lives under `~/.claude/watchkeeper/` with owner-only `0700`/`0600` permissions.
- **Verified downloads:** the installer verifies every downloaded binary and `Watchkeeper.app.zip` against published `SHA256SUMS` before replacing anything.

---

## Uninstall

Remove Watchkeeper cleanly (`Watchkeeper.app`, `watchkeeper` binary & `~/.local/bin/watchkeeper` link, background agent service, Claude Code plugin, and all stored Slack tokens):

```bash
curl -fsSL https://raw.githubusercontent.com/Nomad06/claude-watchkeeper/main/install.sh | bash -s -- --uninstall
```

Pass `--purge` to also delete `~/.claude/watchkeeper/` (`sessions/`, `events/`, `logbook/`, and `config`):

```bash
curl -fsSL https://raw.githubusercontent.com/Nomad06/claude-watchkeeper/main/install.sh | bash -s -- --uninstall --purge
```

To pause Watchkeeper inside Claude Code without uninstalling, run `/plugin`.

---

## Settings reference (`~/.claude/watchkeeper/config`)

All 20 `key=value` settings (view/edit anytime with `watchkeeper config list` or **Watchkeeper › Settings**):

| Group | Key | Default | Meaning |
|---|---|---|---|
| Watch | `stale_minutes` | `15` | Minutes before showing `~` stale indicator |
| Watch | `enforce_footer` | `0` | `1` = ask Claude once when a session drops the status line |
| Watch | `reply` | `0` | `1` = opt-in replies and permission answers in supported terminals |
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
No. On macOS, `Watchkeeper.app` replaces SwiftBar completely, and the native `watchkeeper` binary + `launchd` agent run without `jq`. Without `jq`, the bash fallback timers do not run if you ever kill the agent manually — `launchd` (`KeepAlive`) restarts the agent automatically and catches up from session files.

**I don't see anything in the menu bar.**
On notched MacBooks, menu bar items can hide behind the notch. Check that `Watchkeeper.app` is running (`~/Applications/Watchkeeper.app`), or press `⌥⌘W` to open the popover.

**Will hooks slow down Claude Code or break `claude -p` scripts?**
No. Hooks target `< 10 ms` p50 and fail open after a bounded `50 ms` agent wait without ever blocking Claude Code. Non-interactive (`claude -p` / SDK) sessions never receive the status-line prompt.

**What happens after my Mac wakes from sleep?**
Each waiting session sends at most one catch-up ping (capped by `notify_daily_max`), never a burst of missed reminders.

**Why aren't Reply / Allow / Deny buttons showing for my Terminal.app / Ghostty / VS Code session?**
With `reply=1`, Watchkeeper only enables direct input for terminals that expose a safe non-focus-stealing target API (`tmux`, `iTerm2` on macOS, `WezTerm`, and `kitty` with `listen_on`). Everywhere else, controls stay hidden and `Jump` / `claude attach` is offered instead.

**Can I run Watchkeeper on Linux / over SSH?**
Yes. Hooks, the background `systemd --user` agent, the `watchkeeper` TUI/CLI (including OSC 52 clipboard over SSH and `tmux` jump/reply), `notify-send`, and Slack work on Linux without `Watchkeeper.app`.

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
