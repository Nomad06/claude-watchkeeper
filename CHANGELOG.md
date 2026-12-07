# Changelog

## Unreleased

- **Native macOS menu bar app (`Watchkeeper.app`):** replaces the SwiftBar plugin. One universal app for Apple silicon and Intel Macs on macOS 13 or later, reading sessions from the agent. The anchor icon counts the sessions that need you and turns red only for errors or when the agent is unreachable; info and warning problems show a quiet card in the panel. The panel follows the designs: Sessions and Logbook tabs, a session's detail and its permission prompt (Jump or Copy attach command until reply arrives in M9), 14 days of logbook bars, search over 30 days, and `⌥⌘W` to open it. Right-click offers Pause 1 hour, Open in Terminal, Settings… (which shows the settings command until the settings window arrives) and Start at login.
- **Install change for the app:** the installer puts `Watchkeeper.app` in `~/Applications` only when the agent runs and on macOS 13 or later (`--no-agent` installs no app and says so). It removes the old SwiftBar plugin file only once the app is in place, and asks (Enter means No) before moving SwiftBar.app to the Trash. On macOS without jq it gets jq unless the app is installed, as `watchkeeper doctor` expects. `--uninstall` takes the app out of Login Items and removes it from `~/Applications` and `/Applications`. Old SwiftBar installs no longer list sessions: SwiftBar shows one line that says what the Mac needs for the app (macOS 13 or later, the agent, or running the installer again). `watchkeeper doctor` checks `Watchkeeper.app`.
- The agent's logbook answer carries each entry's next step, so the menu bar shows it for basic summaries too.
- `watchkeeper jump <sid|folder>` and `watchkeeper next` bring a session's tmux pane, iTerm2 or Terminal tab, WezTerm pane or kitty window to the front. Terminal, and a tmux or WezTerm session with no recorded tty, need Claude Code's session list (`claude agents`) to show the session. Other terminals: the app comes forward and the attach command is copied. The first jump into iTerm2 or Terminal makes macOS ask once for Automation access.
- **Changed:** `watchkeeper next` now jumps to the session it prints, and exits 1 when it can't switch (before, it only printed the session and always exited 0). A script that runs `next` will now switch panes.
- The agent now serves `jump` and `open_in_new_tab` (resumes a closed session in a new tab for tmux, WezTerm and kitty; other terminals answer `unsupported`).
- **Install change:** the installer runs the watchkeeper agent as a login service (a LaunchAgent on macOS, a systemd user service on Linux); `--no-agent` leaves it out and `--uninstall` removes it. The service's `PATH` starts with the folders of `claude` and `node`, so a Claude Code installed with npm runs under it (for AI summaries and the session list). On Linux, with the command and the agent running, jq is no longer downloaded. The notification setup sends its Slack test message without jq, and the bash scripts save settings through the `watchkeeper` command (under its lock) when it is installed.
- The hook hands each session change to the running agent and waits at most 50 ms for its answer. When the agent is missing, dead or hung, the bash timers (`dispatch.sh`) take the change as before, so no ping is lost.
- The agent answers the rest of its socket API: mute, pause and resume, a test ping, "notify me anyway", settings, folder rules, the logbook, a session's state history and last turns, and data usage. `watchkeeper doctor` shows whether the agent runs, and on Linux with the agent installed it no longer asks for jq. Settings and rules are written under a lock, so two writers never lose a change.
- `watchkeeper agent` runs as a background service: it sends pings and writes the logbook as files change, and answers on `agent.sock`, a socket only you can use. One agent runs per data folder. An agent started right after another was killed waits up to 2 s for the old lock to go, instead of exiting as "already running" when no agent answers.
- The watchkeeper agent schedules pings like the bash timers, plus steps, folder rules, quiet days and a catch-up after quiet hours.
- Reminders show waits as `1h 6m`. A reminder is never sent twice, even when two timers race.
- New settings `notify_on` (what pings), `notify_steps` (a ping for each step, like `10:desktop,30:desktop+slack`) and `quiet_all_day` (days with no pings). The agent reads them, and a per-folder `rules` file; the bash timers don't. `config list` clips a long value to fit its column.
- `config list` now describes `quiet_hours=22:00-08:00` as "no pings from 22:00 to 08:00".
- The installer downloads the `watchkeeper` command from the GitHub release, checks its SHA-256 and links it into `~/.local/bin`; `--uninstall` removes it. If the download or check fails, the bash scripts keep working.
- `watchkeeper doctor` (add `--json` for scripts) checks Claude Code, jq, the plugin, the binary, the menu bar, notifications and the Slack link, and prints the command that fixes each problem. It exits 1 when a check fails.
- `watchkeeper config list`, `get KEY` and `set KEY VALUE` read and change the 15 settings. `set` checks the value, keeps your comments, order and other lines, and writes the file in one step.
- `watchkeeper status --tmux` and `--prompt` print "needs you", blocked, done and stale counts for tmux and shell prompts from a 10 s cache, refreshed in the background.
- `watchkeeper status` (add `--all` for every session, `--json` for scripts) and `watchkeeper next` show your sessions and the one that has waited longest, in the terminal.
- `watchkeeper sessions --json` prints every session in the spec §4 shape.
- `watchkeeper --version` prints the version. Usage errors exit 1 (not 2).
- The events log is kept `logbook_days` days (default 30); older day files are removed at SessionStart.
- The native hook runs `/bin/ps` (not the one on `PATH`) and gives `ps` and `tmux` 250 ms, so a stuck tmux can't stall a session start.
- **Native hook.** The hook runs as a native binary when one is at `~/.claude/watchkeeper/bin/watchkeeper` (or `WATCHKEEPER_BIN`). Without it, the bash hook runs as before. `WATCHKEEPER_BASH_HOOK=1` forces bash.
- A native binary that can't start now falls back to the bash hook, and the bash hook clears a session's mute at SessionEnd like the binary does.
- **Muted sessions.** A session muted with a file at `state/muted/<id>` gets no reminders.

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
