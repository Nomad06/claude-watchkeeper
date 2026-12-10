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

**Fresh Mac with only `/bin/bash`, `curl`, and Claude Code:** the one-liner installs the plugin, the `watchkeeper` command, the background agent (a `launchd` LaunchAgent) and, on macOS 13 or later, `Watchkeeper.app` (`~/Applications/Watchkeeper.app`), with no SwiftBar and no `jq`. The bash timers, which send pings when the agent isn't running, need `jq`, so they can't run on such a Mac. If the agent goes down (it crashed or was killed), `launchd` starts it again (`KeepAlive`), and it catches up from the saved session files.

What the installer sets up:

1. Checks that [Claude Code](https://claude.com/claude-code) is installed.
2. Adds the `watchkeeper` plugin to Claude Code.
3. Downloads the checksum-verified `watchkeeper` binary (checked against the release's published `SHA256SUMS`) into `~/.claude/watchkeeper/bin` and links `~/.local/bin/watchkeeper`. If that fails, the bash scripts keep working, without the menu bar app: the app reads sessions from the agent, which is part of the command.
4. Starts `watchkeeper agent` as a login service (`LaunchAgent` on macOS, `systemd --user` on Linux; pass `--no-agent` to use the bash timers instead, with no menu bar app).
5. On macOS 13 or later, with the agent running, downloads `Watchkeeper.app` (verified against `SHA256SUMS`) into `~/Applications/Watchkeeper.app`. Once the app is in place it removes the old SwiftBar watchkeeper plugin file, and if SwiftBar is installed it asks whether to move it to the Trash (Enter keeps it). Pass `--no-menubar` to skip the app.
6. Asks how you want to be notified (`Mac notifications`, `Mac + Slack`, `Slack only`, `No notifications`, or interactive `Slack app` mode).

The menu bar app needs macOS 13 or later and the watchkeeper agent; without them you still get the status lines, notifications and the logbook.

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

Lives in your menu bar and opens with a click or `⌥⌘W`. The anchor icon counts the sessions that need you or are blocked, shows the longest wait once nobody has looked for 15 minutes, and turns red only when something needs fixing:

| Menu bar icon | Logbook |
|---|---|
| ![Menu bar icon states](docs/design/menubar/screenshots/m1-icon.png) | ![Menu bar logbook view](docs/design/menubar/screenshots/m4-logbook.png) |

- Pick a session to see its last reply and next step, jump straight to its `tmux`, `iTerm2`, `Terminal`, `WezTerm`, or `kitty` tab, or mute its pings. Where Jump can't work, copy `claude attach <id>` instead.
- The Logbook tab (`⌘2`) shows a 14-day chart: pick a day, select an entry to copy its resume command or resume it in a new tab (tmux, WezTerm and kitty), and search 30 days with `⌘F`.
- Right-click the icon for *Pause 1 hour*, *Open in Terminal*, *Settings…* and *Start at login*. While the agent is down, *Pause 1 hour* and *Settings…* are greyed out.
- *Settings…* (or the sliders button in the panel) opens the Settings window: channels, sound, triggers, quiet hours and quiet days, the reminder timeline, the daily limit, folder rules, and a live Mac/Slack banner preview.

### 2. Terminal app & CLI (`watchkeeper`)

Run `watchkeeper` with no arguments inside any terminal (`macOS` or `Linux`, works over SSH, adapts to `≥ 120`, `80–119` and `< 80` column layouts, the last with the session list, `↵` jump and `q` quit, and respects `NO_COLOR`):

| Logbook (`05`) | Signals (`06`) |
|---|---|
| ![TUI Logbook screen](docs/design/tui/screenshots/05-logbook.png) | ![TUI Signals screen](docs/design/tui/screenshots/06-signals.png) |

- **Keys:** `1`–`4` switch views (`Watch`, `Logbook`, `Signals`, `Settings`), `:` opens the Command Palette, `?` opens keyboard help, `↑`/`↓` (`j`/`k`) move selection or scroll, `↵` jumps to the terminal (or resumes a Logbook entry in a new tab), `o` opens session detail (`Esc` back, `^j` jump), `n` jumps to the session that has waited longest, `p` pauses pings for 1h, `m` mutes a session, `a`/`y` copy the whole attach/resume command (`pbcopy`/`wl-copy`/`xclip` locally or OSC 52 over SSH), `/` filters sessions (in the Logbook it searches the last `logbook_days` days; `Esc` goes back to the day), `←`/`→` switch Logbook days, `g` toggles Watch grouping (`state`/`folder`), and `q` quits. `3 Signals` turns channels, `notify_detail` and `notify_done` on and off, sends a test, and shows what Slack would receive the way pings go out right now (with the agent down in Slack app mode, what the bash timers would send); `4 Settings` edits values with the same checks as `config set` and runs the doctor again.
- **Session screen (`o`):** the current exchange of the transcript, with the tools each reply called and what came back, and each reply's status footer; `k` shows earlier turns, one at a time. The side boxes show the session, its state history, the pings still due and how to pick it up later.
- **A key shows only when it works for that session right now:** no jump keys for a terminal that can't be focused (copy the attach command instead), no new tab without the agent or where it says it won't open, and no doctor re-run (`r`) or test (`t`) while the agent is stopped (run `watchkeeper doctor` in a shell). While you type a filter, a search or a value, the key bar shows only what `↵` and `Esc` do there. Below 80 columns only the session list's keys work.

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

Status bar & shell prompt snippets (reads from a ≤ 10s local cache, never waits for `claude`):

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
| `Terminal.app` (macOS) | selects the session's tab & activates, only while Claude Code's session list (`claude agents`) shows the session (a reused tty could be someone else's tab); otherwise activates Terminal + copies `claude attach` | fallback resume cmd |
| Ghostty, Warp (macOS) | activates app + copies `claude attach` | fallback resume cmd |
| VS Code, others, Linux without a display | copies `claude attach` (or prints it when there is no clipboard) | fallback resume cmd |

tmux and WezTerm check that the pane still has the tty recorded when the session started, so a restarted server can't send you to someone else's pane. A session with no recorded tty jumps there only while `claude agents` shows it; otherwise you get the fallback. For kitty, enable remote control with `listen_on` (`allow_remote_control yes` and e.g. `listen_on unix:/tmp/kitty`).

Jump from the menu bar, a banner or the terminal app goes through the agent, whose `PATH` is fixed: the folders of `claude` and `node`, then `~/.local/bin`, `/opt/homebrew/bin` (macOS), `/usr/local/bin` and the system folders. A `tmux`, `wezterm` or `kitty` installed anywhere else isn't found there; `watchkeeper jump` in your shell uses your own `PATH`.

The first jump into iTerm2 or Terminal makes macOS ask, once, whether it may control that app (Automation). If you refuse, `jump` says so and where to allow it: System Settings › Privacy & Security › Automation.

### 3. Notifications (Mac, Linux & Slack)

A *ping* is one message Watchkeeper sends: a Mac banner, a Linux notification or a Slack message. *Reminders* are the later pings for the same wait. The Mac app calls these settings *Notifications*; the terminal app calls them *Signals*.

- **Mac banners (`UNUserNotificationCenter`):** fire after `notify_after` minutes (default `10`), with silent reminders at `30` and `90` minutes that replace the earlier banner ("Last reminder at 15:50"); `notify_steps` sets the channels for each step. A banner offers **Jump** and **Mute** (a permission prompt shows its command and offers **Show**; a finished turn offers **Jump** and **Logbook**). Jump appears only for a session whose terminal Watchkeeper can bring forward; otherwise the banner offers **Copy attach command**, and clicking it opens the session in the panel. Pings that fall due together (for example when quiet hours end or the Mac wakes) come as one silent "3 sessions need you" banner instead of one each; clicking it opens the panel, and later reminders come one by one again. Answering a session removes its banners, also when you answered while Watchkeeper wasn't running. `native_notifications=off` (or no running app) gives basic AppleScript notifications, and `notify_done=1` also alerts on finished turns. Try them with `watchkeeper agent --demo all`.
- **Linux `notify-send`:** the same words (`{mission} · waiting {wait}`). A reminder replaces the session's earlier notification where `notify-send` supports it (libnotify 0.7.11 from 2022 and newer); older versions show a new one. A session Watchkeeper can bring forward gets a Jump button where `notify-send` supports actions (`--action`, libnotify 0.7.10 and newer; a tmux or WezTerm session needs the tty recorded when it started). If `notify-send` doesn't report the notification's id within a second, later notifications come without the button until the agent restarts, so reminders keep replacing.
- **Slack Webhook (`slack_mode=webhook`, default):** posts alerts to a single channel with no threads or interactive controls.
- **Slack App Mode (`slack_mode=app`):** create a Slack app from [docs/build/spec/slack-app-manifest.yml](docs/build/spec/slack-app-manifest.yml) and connect via outbound Socket Mode (zero open ports): sends reminders in-thread, edits the original alert once answered, adds a **Mute this session** button to a session that needs you or is blocked while that connection is up (otherwise, and with `notify_detail=minimal`, the message goes out without it), and optionally posts a daily Logbook digest (`digest=HH:MM`). The setup checks the app-level token with Slack and forgets the tokens if Slack refuses it. Use one Slack app per computer. A webhook link you already set up stays, even when the app setup fails: while the agent isn't running, the bash timers still send through it, and `watchkeeper doctor` tells you whether they have one. Slack never receives transcripts, file paths, the command a permission prompt asks about, or any control to reply or approve commands.

Change notification settings any time from `Watchkeeper.app` → **Settings** (while the agent runs) or:

```bash
curl -fsSL https://raw.githubusercontent.com/Nomad06/claude-watchkeeper/main/install.sh | bash -s -- --notifications
```

Send a test from Settings (*Send test*). To pause pings for an hour, right-click the icon → *Pause 1 hour*, or use *Pause 1 hour* at the bottom of the list.

---

## Migrating from 0.2

Watchkeeper `1.0` upgrades existing `0.2.x` installs in place:

1. **Run the one-line installer again** (same command above).
2. **Legacy SwiftBar menu:** the SwiftBar menu no longer lists sessions; it shows one line that says what this Mac needs for `Watchkeeper.app`. The installer removes the `watchkeeper.30s.sh` SwiftBar plugin file once the app is in place (`SwiftBar.app` itself is kept under `--yes` and only moved to the Trash if you confirm interactively). On macOS 12, or with `--no-agent`, there is no menu bar app and the SwiftBar line stays; notifications and the logbook keep working.
3. **Settings & history preserved:** your `~/.claude/watchkeeper/config`, `sessions/`, daily `logbook/`, and macOS Keychain `slack-webhook` stay intact and continue working unchanged.
4. **New opt-in features stay off by default:** `slack_mode` stays `webhook` and `digest` stays `off` until you opt in.
5. **`jq` and the bash timers:** the upgrade keeps the `jq` your 0.2 install used (your own, or the private copy in `~/.claude/watchkeeper/bin`), so the bash timers stay as the fallback. On a Mac with no `jq` at all, the bash timers can't run after the upgrade: if the agent goes down (it crashed or was killed), `launchd` starts it again (`KeepAlive`) and it catches up from the saved session files.
6. **Uninstalling later:** a plain `--uninstall` (without `--purge`) also removes the `notify=` line from `config` (the rest of the file stays), so the next install sets up notifications again.

---

## Logbook

When a session ends or sits idle for `logbook_after` minutes (default `60`), Watchkeeper writes a structured entry to `~/.claude/watchkeeper/logbook/YYYY-MM-DD.md` containing folder, mission, state, next step, and exact `cd … && claude -r …` resume command (retained `logbook_days=30` days). Browse it in the menu bar's Logbook tab or the terminal app's `2 Logbook`. Set `logbook_summary=ai` to let Claude Haiku add a 4-line summary (`Goal` / `Done` / `Next` / `Blocked`).

---

## Privacy

- **Nothing new leaves your computer.** No account, no server, no analytics. Watchkeeper uses the network only for what you turn on: Slack messages (a webhook, or app mode's outbound Socket Mode connection) and the AI logbook summary (`logbook_summary=ai`). The installer downloads from GitHub only: this repository, the `watchkeeper` binary and `Watchkeeper.app.zip` from its releases (checked against the published `SHA256SUMS` before anything is replaced) and, only when needed (on macOS unless the agent and `Watchkeeper.app` are both installed, on Linux without the agent), the official `jq` release (checked against its published SHA-256).
- **What Slack receives:** the folder name, what the session is waiting for (needs you, blocked, wants to run a command, or finished), the mission and next step from Claude's status line, and times (how long a session has waited). App mode adds the terminal tab label (for example `In iTerm2 · tab 3`) for a session that needs you or is blocked, when you answered, when the last reminder comes, and a daily summary that lists each session's folder, mission, next step and state. The **Mute this session** button carries a random token, never the session id; the agent looks the token up in its own events log. Slack never receives your prompts, the transcript, your code, file paths, or the command a permission prompt asks about. The status line is written by Claude, so it can mention what you are working on: `notify_detail=minimal` sends only the folder name, what it is waiting for, and the waiting time (and, in app mode, those times): no mission, no next step, no terminal tab, no Mute button, and the daily summary lists only the folders and which are still open.
- **Slack can't reply to a session or approve a command.** Its only button is Mute.
- **Secrets** (the Slack webhook link and the app tokens) live in the macOS Keychain, or on Linux in `0600` files under `~/.claude/watchkeeper/secrets/`. They are never written to `config` and never passed on a command line. `--uninstall` deletes them.
- **What stays on your computer:**
  - One small file per session in `~/.claude/watchkeeper/sessions/`: the mission, state and next step from the status line, the session's folder and transcript paths, its terminal (app, tab label, tty, and the pane, window and socket ids that Jump needs), timestamps, and the first 60 characters of your first prompt (a stand-in mission until Claude writes one). A file that hasn't changed for 8 days is deleted at the next session start.
  - The events log (`events/`, one file per day): session ids, states, folder names, times and which pings went out, plus, in Slack app mode, the channel id and message timestamp (`ts`) of each post and its Mute button's token, so reminders, edits and Mute find it. Never your prompts, Claude's replies or the transcript. Day files older than `logbook_days` (at least 8) are deleted at a session start.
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

This takes `Watchkeeper.app` out of Login Items and removes it from `~/Applications` and `/Applications` (an app of that name that isn't ours is left alone), and removes the `watchkeeper` command and its `~/.local/bin/watchkeeper` link, the agent's login service, the Claude Code plugin, your Slack webhook link and app tokens (from the Keychain and from `~/.claude/watchkeeper/secrets/`), and the `notify=` line in `config`. It keeps your sessions, events, logbook, the rest of `config`, and the private `jq` if the installer added one.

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
| Signals | `notify_steps` | `""` | Explicit ladder (e.g. `10:desktop,30:desktop+slack`) |
| Signals | `notify_done` | `0` | `1` = also notify when a turn finishes |
| Signals | `notify_detail` | `mission` | `mission` or `minimal` (folder, what it waits for, and the wait only) |
| Signals | `notify_daily_max` | `20` | Daily ping cap |
| Signals | `quiet_hours` | `""` | Quiet window, e.g. `22-8` (caught up afterward) |
| Signals | `quiet_all_day` | `""` | Comma-separated quiet weekdays, e.g. `sat,sun` |
| Signals | `notify_sound` | `Glass` | macOS notification sound (`none` for silent) |
| Signals | `native_notifications` | `auto` | `auto` or `off` |
| Signals | `slack_mode` | `webhook` | `webhook` or `app` |
| Logbook | `logbook_after` | `60` | Idle minutes before writing a logbook entry |
| Logbook | `logbook_days` | `30` | Days to keep daily logbook and event logs |
| Logbook | `logbook_summary` | `basic` | `basic` or `ai` (4-line Haiku summary) |
| Logbook | `digest` | `off` | `off` or `HH:MM` daily Slack App summary time |

`notify_on`, `notify_steps`, `quiet_all_day` and the per-folder `rules` need the agent: the bash timers (with `--no-agent`, or while the agent is down) ignore them.

---

## FAQ

**Do I need SwiftBar or `jq`?**
No. On macOS, `Watchkeeper.app` replaces SwiftBar completely, and the native `watchkeeper` binary + `launchd` agent run without `jq`. Without `jq` there are no bash fallback timers: if the agent goes down (it crashed or was killed), `launchd` starts it again (`KeepAlive`) and it catches up from the saved session files.

**I don't see anything in the menu bar.**
The app needs macOS 13 or later and the watchkeeper agent. On notched MacBooks, menu bar items can hide behind the notch. Check that `Watchkeeper.app` is running (`~/Applications/Watchkeeper.app`), or press `⌥⌘W` to open the popover.

**I ran the installer again with `--no-agent`, and the menu bar says the agent is not running.**
The app stays and shows "The watchkeeper agent is not running" until the agent runs again. Run the installer without `--no-agent`, or quit the app and move `~/Applications/Watchkeeper.app` to the Trash.

**I don't get Mac notifications.**
Open Watchkeeper → sliders (Settings) → Notifications → *Send test*. If nothing appears, open **System Settings → Notifications**, find **Watchkeeper** and allow notifications. Without the app (or with `native_notifications=off`) the banners come from AppleScript: then find *Script Editor* there and allow it. Also check that Focus / Do Not Disturb is off: this build can't break through Focus. A reminder step saved as Through Focus says "Marked Through Focus (needs a signed app)" in Settings: Time Sensitive banners need a Developer ID signed app.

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
(SessionStart, Prompt,     ├──► ~/.claude/watchkeeper/sessions/<id>.json ──┐
 Notification, Tool, Stop) │                                               ├──► watchkeeper agent ──┬──► Watchkeeper.app (menu bar)
Claude's status line ──────┘                                               │    (agent.sock +       ├──► watchkeeper (terminal app & CLI)
claude agents --json (Claude Code's own list) ─────────────────────────────┘     scheduler)         └──► Mac / Linux / Slack + logbook
```

Without the agent, the bash timers send the notifications and write the logbook, the terminal app reads the session files itself, and there is no menu bar app.

- `crates/watchkeeper`, `crates/wk-core`, `crates/wk-tui`: single native static/release Rust binary (`hook`, `agent`, `status`, `next`, `jump`, `sessions`, `config`, `doctor`, and full-screen `ratatui` TUI).
- `macos/`: native Swift/AppKit + SwiftUI menu bar app (`Watchkeeper.app`) that gets everything from the agent over `~/.claude/watchkeeper/agent.sock`.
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
