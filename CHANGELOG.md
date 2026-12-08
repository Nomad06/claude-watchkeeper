# Changelog

## Unreleased

- **Terminal app, actions (`watchkeeper`):** every key the screens `01`, `02` and `04`–`08` show now works (reply waits for M9): `↵`/`Ctrl-J`/`n` jump to a session's terminal, `p` pause or resume pings, `m` mute or unmute a session, `a`/`y` copy the attach or resume command (`pbcopy`/`wl-copy`/`xclip` locally, OSC 52 over SSH), `:` command palette (`04`), `?` help, `3 Signals` (`06`: channels, `notify_detail`, `notify_done`, pause, a test ping, the Slack setup command) and `4 Settings & Doctor` (`07`: edit with the same checks as `watchkeeper config set`, `d` back to default, `o` open the config file, `r` run the doctor again, disk usage). In the Logbook, `↵` resumes an entry in a new tab, `y` copies its resume command and `o` opens the day's file.
  - Key bars and chips use the designs' words (`n next waiting`, `p pause pings`, `^j jump to terminal`, `a copy attach`, `y copy resume`, `m mute pings`, `: commands`), the Watch detail box and the Logbook entry have their action chips, and the Session screen's pings say "m mutes this session".
  - The copy keys copy the whole command (full path, whole session id), never the shortened form on screen; "pick it up later" keeps their column and wraps a long command beside it, or shows the labels with their copy keys when the panel is too small.
  - Controls that can't work right now are hidden and do nothing (in bars, chips, the palette and `?` Help):
    - the jump keys for a session whose terminal can't be focused (a palette session then copies its attach command)
    - `n` when the session that has waited longest can't be jumped to
    - `a` without a short id
    - `↵` in the Logbook unless the agent says a new tab works for that entry (`open_in_new_tab` with `check: true`, which opens nothing)
    - `y` and `o` on a day without entries, and `o` while search results are listed
    - `r` (run the checks) and `t` (send a test) while the agent is stopped; the doctor box then says `watchkeeper doctor` runs the checks in a shell. `t` is also hidden when no channel is on (the test goes to the first enabled channel)
    - `o` in Settings until the config file exists
  - Below 80 columns only the list's own keys work (`↑↓`, `↵ jump` where it works, `q`); the other tabs, `o`, the palette and Help do nothing there.
  - The toast after `o` names the file the short way (`~/…` or `…/name`). Toasts go away after 3 seconds. Errors read as plain words (the Mac app's), keep the agent's message, and a doctor that doesn't answer isn't blamed on a stopped agent.
  - Mute and pause write their files directly only when the agent didn't answer; when it answers with an error, the error shows. `↵` on an unchanged value writes nothing.
  - The command palette (`04`) is drawn on the design's grid. It lists 4 sessions it can act on, in the Watch order, then "··· N more sessions"; actions; and today's ended sessions, newest first. It counts sessions plus actions. "Open today's logbook" opens today.
  - Logbook `/` searches the last `logbook_days` days (the agent's `logbook_search`, or the logbook files when the agent is stopped); `esc` goes back to the day.
  - Signals (`06`):
    - "what Slack receives" shows what the agent would send for a session that needs you (the same words, following `notify_detail`), or neutral words when none waits.
    - The reminder track shows exactly your steps.
    - Scheduled and sent rows use the design's words, newest first; step and idle times read like every other time (`1h 30m`, `idle 1h`).
    - The line under the tabs says when pings are paused, past the daily limit, quiet, or the agent is stopped (the Mac app's words).
  - Signals (`06`) and Settings (`07`) are drawn on the designs' grids. Each box is as tall as its rows; a box that doesn't fit is left out rather than cut, and a long list ends in "··· N more". At 80 columns the scheduled reason, the sent channels, the setting descriptions and the data notes give way to the other columns, a long name ends in `…`, and the doctor shows the checks that need you first. Settings marks a changed value with `•`, shows the value being edited in an outlined field, and the doctor box wraps a warning's detail under it.
  - While a filter, a search or a value takes your typing, the key bar shows only what `↵` and `esc` do there, since the other keys type.
  - `?` Help at 80×24 lists every global key.
  - The `notify_done` and `notify_detail` toggles change on screen only after the save succeeds.

- **Terminal app, read-only (`watchkeeper`):** running `watchkeeper` with no arguments opens a full-screen `ratatui` + `crossterm` terminal UI (`01-watch`, `02-session` without reply box pre-M9, `05-logbook`, and responsive compact `80×24` / `< 80` layouts) fed over `agent.sock` with seamless direct-file fallback, generated tokens (`cargo xtask tokens` -> `crates/wk-tui/src/tokens.rs`), `ansi256` + `NO_COLOR` support, and `< 20 MiB` RSS at `164×34` (one `--render-once` frame). The Session screen shows the current exchange with tool calls and their results (`23 matches`, `+84 −31`, `✓ built in 9.2s`), each reply's status footer and whether every reply had one; `transcript_tail` takes an optional `detail` flag for this. Folders, resume lines and the files in tool rows show `~/code/docs` under the home folder and `…/docs` outside it, never a full path. Quitting by `SIGTERM`, `SIGHUP` or a crash gives the terminal back (main screen, cursor shown). With the terminal app open and no Mac app running, AppleScript banners come at once, not 2 s late: the terminal app subscribes with the new optional `banners: false`, so the agent no longer posts it banners or waits for its ack. A client that leaves the field out still gets them, as before.

- **Native Mac notifications and Settings window (`Watchkeeper.app`):** adds native `UNUserNotificationCenter` notification banners (`n2`) driven by `agent.sock` `post_notification` / `withdraw_notification` events (with state attachment tiles, `Jump` / `Mute` / `Show` / `Logbook` actions, `notify_sound` default `Glass`, `native_notifications` `auto|off`, 2-second ack with `osascript` fallback, and automatic removal when answered), `watchkeeper agent --demo <type>` for exercising banners with neutral example words, and the dark `Settings` window (`n1`: channels, triggers, quiet hours/days, reminder timeline, daily limits, per-folder rules, live Mac/Slack banner preview, General, Logbook, Status line, and Doctor sections).
  - Banner words follow the spec: reminders say "Last reminder at {time}" (left out on the last step), permission banners show the command, and on a Mac, pings that fall due together (for example when quiet hours end or the Mac wakes) come as one silent "N sessions need you" banner instead of one each; each still counts as sent.
  - The AppleScript fallback plays the sound only on the first ping or a Through Focus step, like the app's banners.
  - Jump only where it works: a session without a jump method gets *Copy attach command* (or Mute only), and a jump that falls back opens the panel so its message is seen.
  - A banner is never delivered twice: posts carry a deadline, the app drops late ones and removes a banner whose ack came after the AppleScript fallback; `--demo all` posts every banner, then waits once.
  - Banners of sessions answered while the agent or app was down are removed when the app sees the session working again.
  - Linux: body `{mission} · waiting {wait}`, a reminder replaces the earlier notification (`notify-send -p/-r`, libnotify 0.7.11 from 2022 and newer), and a Jump button for a session that can jump (a tmux or WezTerm session needs its recorded tty) where `notify-send` lists `--action` (turned off until the agent restarts when `notify-send` doesn't report the id in time, so reminders keep replacing).
  - Settings: errors show next to their control and a refused value is put back; a reminder step needs Mac or Slack and two steps can't share a minute; "Through Focus" and "Change channel…" are hidden until they can work; a folder rule without channels uses `notify` and stays that way; the preview uses one of your waiting sessions.

- **Native macOS menu bar app (`Watchkeeper.app`):** replaces the SwiftBar plugin. One universal app for Apple silicon and Intel Macs on macOS 13 or later, reading sessions from the agent. The anchor icon counts the sessions that need you and turns red only for errors or when the agent is unreachable; info and warning problems show a quiet card in the panel. The panel follows the designs: Sessions and Logbook tabs, a session's detail and its permission prompt (Jump or Copy attach command until reply arrives in M9), 14 days of logbook bars, search over 30 days, and `⌥⌘W` to open it. Right-click offers Pause 1 hour, Open in Terminal, Settings… (which opens the settings window) and Start at login; while the agent is down, Pause 1 hour and Settings… are greyed out and the panel has no settings button. The quiet-hours card's *Change hours* opens the settings window on Notifications, and the daily-limit card says to raise the limit in Settings.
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
