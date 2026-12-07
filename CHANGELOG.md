# Changelog

## 1.0.0 (unreleased)

### Highlights
- **One native command, `watchkeeper`.** It runs the hooks, a background agent that sends the pings and writes the logbook, the terminal app, and the `status`, `next`, `jump`, `sessions`, `config` and `doctor` commands. With the command and the agent installed, `jq` isn't needed.
- **`Watchkeeper.app`, a native macOS 13+ menu bar app,** replaces SwiftBar: sessions at a glance, session detail with its state history, a 14-day logbook with search, `⌥⌘W` from any app, native Mac banners and a Settings window.
- **A full-screen terminal app:** run `watchkeeper` with no arguments, on macOS or Linux, also over SSH.
- **Slack app mode (`slack_mode=app`)** beside the webhook: reminders in the message's thread, the message updates when you answer, a Mute button, and an optional daily logbook summary.

### Migrating from 0.2
- Run the one-line installer again to upgrade in place. It removes the old SwiftBar plugin file and keeps your `config`, `sessions/`, `logbook/` and Keychain Slack link.
- New features (`slack_mode=app`, `digest`) stay off until you turn them on.
- The upgrade keeps the `jq` your 0.2 install used, so the bash timers stay as the fallback. A Mac with no `jq` at all has no bash timers: if the agent goes down (it crashed or was killed), launchd starts it again (`KeepAlive`) and it catches up from the saved session files.
- A plain `--uninstall` still removes the `notify=` line from `config`, and now also removes `Watchkeeper.app`, the `watchkeeper` command, the agent's login service and the Slack app tokens. `--purge` also deletes the new `events/` folder.

### Menu bar app and Mac notifications
- `Watchkeeper.app` installs into `~/Applications`. It shows a status badge, Sessions and Logbook tabs, session detail with the permission card and state history, a 14-day logbook chart with search, `⌥⌘W`, and a Start at login switch. `watchkeeper doctor` checks it.
- Native Mac banners (`UNUserNotificationCenter`) with Jump, Mute, Show and Logbook actions and the `notify_sound` sound (default `Glass`). A banner goes away as soon as you answer the session. If the app doesn't show a banner within 2 seconds, the AppleScript banner is used; `native_notifications=off` always uses it. `watchkeeper agent --demo <type>` shows a sample banner.
- The Settings window: channels, triggers, quiet hours and quiet days, reminder steps, the daily limit, folder rules, a live Mac and Slack preview, and the General, Logbook, Status line and Doctor sections.

### Terminal app
- `watchkeeper` with no arguments opens Watch, Logbook, Signals and Settings, fed live by the agent or read from the files when no agent runs. It fits the window (a full table from 120 columns, a compact view from 80, one line per session below that) and follows `NO_COLOR`.
- `↵` or `Ctrl-J` jumps to the session's terminal, `n` to the session that has waited longest; `p` pauses pings, `m` mutes a session, `a`/`y` copy the attach or resume command (`pbcopy`, `wl-copy` or `xclip`, or OSC 52 over SSH), `:` opens the command palette and `?` the help. Signals turns channels, `notify_detail` and `notify_done` on and off, pauses pings and sends a test. Settings edits values with the same checks as `config set`, resets a default, opens the file and runs the doctor again.

### Slack
- App mode: create a Slack app from `docs/build/spec/slack-app-manifest.yml`, then pick choice 5 or 6 in `install.sh --notifications`. The bot token, app token and channel live in the Keychain (or `0600` files on Linux), and `doctor` checks them. Messages name the terminal tab (`In <tab>`) and carry a **Mute this session** button, which works over an outbound Socket Mode connection, so no port is opened. Reminders go into the message's thread, the message is edited when you answer, and `digest=HH:MM` posts a daily summary. Webhook mode is unchanged.

### Commands
- `watchkeeper status` (`--all` for every session, `--json` for scripts) lists your sessions; `status --tmux` and `--prompt` print needs you, blocked, done and stale counts for tmux and shell prompts from a 10 s cache.
- `watchkeeper next` jumps to the session that has waited longest; `watchkeeper jump <sid|folder>` brings a session's tmux pane, iTerm2 or Terminal tab, WezTerm pane or kitty window to the front. In other terminals the app comes forward and `claude attach …` is copied. Resuming a closed session in a new tab works in tmux, WezTerm and kitty; elsewhere you get the resume command.
- `watchkeeper sessions --json` prints every session. `watchkeeper config list`, `get KEY` and `set KEY VALUE` read and change the 19 settings; `set` checks the value and keeps your comments, order and other lines. `watchkeeper doctor` (`--json` for scripts) checks Claude Code, jq, the plugin, the command, the agent, the menu bar app, notifications and Slack, prints the command that fixes each problem, and exits 1 when a check fails. `watchkeeper --version` prints the version; usage errors exit 1.

### Agent and pings
- The installer runs `watchkeeper agent` as a login service (a LaunchAgent on macOS, a systemd user service on Linux); `--no-agent` leaves it out. Its `PATH` starts with the folders of `claude` and `node`, so a Claude Code installed with npm works for AI summaries and the session list.
- The hook hands each session change to the agent and waits at most 50 ms for its answer. When the agent is missing, stopped or hung, the bash timers (`dispatch.sh`, which need `jq`) take the change as before.
- The agent schedules pings like the bash timers, plus new settings `notify_on` (what pings), `notify_steps` (a ping for each step, like `10:desktop,30:desktop+slack`) and `quiet_all_day` (days with no pings), per-folder rules, and one catch-up ping when quiet hours end. A reminder is never sent twice. Waits read like `1h 6m`.
- One agent runs per data folder, and it answers only on `agent.sock`, a socket only you can use. Settings and folder rules are written under a lock, so two writers never lose a change.
- When the computer has no `jq`, the installer no longer downloads it once the agent runs (on macOS, also with `Watchkeeper.app` or `--no-menubar`), unless the data folder's path is too long for the agent's socket.

### Hooks
- The hook runs as the native command when it is installed at `~/.claude/watchkeeper/bin/watchkeeper`. Without it, or when it can't start, the bash hook runs as before; `WATCHKEEPER_BASH_HOOK=1` forces bash.
- The native hook gives `ps` and `tmux` 250 ms, so a stuck tmux can't stall a session start.
- The events log is kept `logbook_days` days (default 30). A muted session gets no reminders.

### Install and uninstall
- The installer downloads the `watchkeeper` command and `Watchkeeper.app` from the GitHub release and checks each against the published `SHA256SUMS` before anything is replaced. If a download or check fails, the bash scripts keep working.
- A fresh Mac with only `/bin/bash`, `curl` and Claude Code gets every feature, with no SwiftBar and no `jq`.
- A plain `--uninstall` removes `Watchkeeper.app`, the `watchkeeper` command and its link, the agent's login service, the plugin, the Slack link and app tokens (Keychain and files) and the `notify=` line. `--purge` also deletes `sessions/`, `events/`, `logbook/` and `config`.

## 0.2.0

- **Notifications.** A session that waits for you (question, permission prompt, blocked) sends a Mac notification after 10 minutes, with reminders after 30 and 90. Replying cancels them. Optional Slack messages through an incoming webhook; the link is kept in the macOS Keychain.
- **Setup during install** asks how you want to be notified. Change it later from the menu bar or with `install.sh --notifications`.
- **Logbook.** One entry per session in `~/.claude/watchkeeper/logbook/YYYY-MM-DD.md`, with the command that resumes it. Optional 4-line AI summary (`logbook_summary=ai`, off by default).
- **Menu bar:** 🔔 Notifications (status, test, pause for 1 hour, settings) and 📓 Logbook (open today or yesterday, copy the resume command of a recently closed session).
- Limits so you are never flooded: a daily cap, quiet hours, and at most one message per waiting session after the Mac wakes up.
- Uninstall stops pending reminders and deletes the Slack link.

## 0.1.0

- Status line at the end of every reply: mission, state, next step.
- Menu-bar overview of all Claude Code sessions (SwiftBar).
- One-line installer and uninstaller.
