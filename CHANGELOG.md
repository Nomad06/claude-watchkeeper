# Changelog

## Unreleased

- **Native Mac notifications and Settings window (`Watchkeeper.app`):** adds native `UNUserNotificationCenter` notification banners (`n2`) driven by `agent.sock` `post_notification` / `withdraw_notification` events (with state attachment tiles, `Jump` / `Mute` / `Show` / `Logbook` actions, `notify_sound` default `Glass`, `native_notifications` `auto|off`, 2-second ack with `osascript` fallback, and automatic removal when answered), `watchkeeper agent --demo <type>` for exercising banners with neutral example words, and the dark `Settings` window (`n1`: channels, triggers, quiet hours/days, reminder timeline, daily limits, per-folder rules, live Mac/Slack banner preview, General, Logbook, Status line, and Doctor sections).
  - Banner words follow the spec: reminders say "Last reminder at {time}" (left out on the last step), permission banners show the command, and on a Mac, pings that fall due together (for example when quiet hours end or the Mac wakes) come as one silent "N sessions need you" banner instead of one each; each still counts as sent.
  - The AppleScript fallback plays the sound only on the first ping or a Through Focus step, like the app's banners.
  - Jump only where it works: a session without a jump method gets *Copy attach command* (or Mute only), and a jump that falls back opens the panel so its message is seen.
  - A banner is never delivered twice: posts carry a deadline, the app drops late ones and removes a banner whose ack came after the AppleScript fallback; `--demo all` posts every banner, then waits once.
  - Banners of sessions answered while the agent or app was down are removed when the app sees the session working again.
  - Linux: body `{mission} · waiting {wait}`, a reminder replaces the earlier notification (`notify-send -p/-r`, libnotify 0.7.11 from 2022 and newer), and a Jump button for a session that can jump where `notify-send` lists `--action` (turned off until the agent restarts when `notify-send` doesn't report the id in time, so reminders keep replacing).
  - Settings: errors show next to their control and a refused value is put back; a reminder step needs Mac or Slack and two steps can't share a minute; "Through Focus" and "Change channel…" are hidden until they can work; a folder rule without channels uses `notify` and stays that way; the preview uses one of your waiting sessions.

- **Native macOS menu bar app (`Watchkeeper.app`):** replaces the SwiftBar plugin with a native macOS 13+ AppKit/SwiftUI `NSStatusItem` + `NSPanel` client of `agent.sock` (status precedence badge, Sessions/Logbook tabs, session detail with permission card & state timeline, 14-day logbook chart & search, `⌥⌘W` hotkey, and login item toggle). `install.sh` installs `Watchkeeper.app` into `~/Applications`, cleans up any legacy SwiftBar plugin stub, skips `jq` on macOS once the binary, agent, and app are all installed, and `watchkeeper doctor` now checks `Watchkeeper.app`.
- `watchkeeper jump <sid|folder>` and `watchkeeper next` bring a session's tmux pane, iTerm2 or Terminal tab, WezTerm pane or kitty window to the front. Other terminals: the app comes forward and the attach command is copied.
- The agent now serves `jump` and `open_in_new_tab` (resumes a closed session in a new tab for tmux, WezTerm and kitty; elsewhere offers the resume command).
- **Install change:** the installer runs the watchkeeper agent as a login service (a LaunchAgent on macOS, a systemd user service on Linux); `--no-agent` leaves it out and `--uninstall` removes it. The service's `PATH` starts with the folders of `claude` and `node`, so a Claude Code installed with npm runs under it (for AI summaries and the session list). On Linux, with the command and the agent running, jq is no longer downloaded. The notification setup sends its Slack test message without jq, and the bash scripts save settings through the `watchkeeper` command (under its lock) when it is installed.
- The hook hands each session change to the running agent and waits at most 50 ms for its answer. When the agent is missing, dead or hung, the bash timers (`dispatch.sh`) take the change as before, so no ping is lost.
- The agent answers the rest of its socket API: mute, pause and resume, a test ping, "notify me anyway", settings, folder rules, the logbook, a session's state history and last turns, and data usage. `watchkeeper doctor` shows whether the agent runs, and on Linux with the agent installed it no longer asks for jq. Settings and rules are written under a lock, so two writers never lose a change.
- `watchkeeper agent` runs as a background service: it sends pings and writes the logbook as files change, and answers on `agent.sock`, a socket only you can use. One agent runs per data folder.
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
