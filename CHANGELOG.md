# Changelog

## 1.0.0 (unreleased)

### Highlights
- **One native command, `watchkeeper`.** It runs the hooks, a background agent that sends the pings and writes the logbook, the terminal app, and the `status`, `next`, `jump`, `sessions`, `config` and `doctor` commands. With the command and the agent installed (on macOS, also `Watchkeeper.app`), `jq` isn't needed.
- **`Watchkeeper.app`, a native macOS 13+ menu bar app,** replaces SwiftBar: sessions at a glance, session detail with its state history, a 14-day logbook with search, `⌥⌘W` from any app, native Mac banners and a Settings window.
- **A full-screen terminal app:** run `watchkeeper` with no arguments, on macOS or Linux, also over SSH.
- **Slack app mode (`slack_mode=app`)** beside the webhook: reminders in the message's thread, the message updates when you answer, a Mute button, and an optional daily logbook summary.

### Migrating from 0.2
- Run the one-line installer again to upgrade in place. Once `Watchkeeper.app` is in place it removes the old SwiftBar plugin file, and it asks (Enter means No) before moving SwiftBar to the Trash. It keeps your `config`, `sessions/`, `logbook/` and Keychain Slack link.
- On macOS 12, or with `--no-agent`, there is no menu bar app: the SwiftBar menu shows one line that says what the Mac needs, and notifications and the logbook keep working.
- New features (`slack_mode=app`, `digest`) stay off until you turn them on.
- The upgrade keeps the `jq` your 0.2 install used, so the bash timers stay as the fallback. A Mac with no `jq` at all has no bash timers: if the agent goes down (it crashed or was killed), launchd starts it again (`KeepAlive`) and it catches up from the saved session files.
- A plain `--uninstall` still removes the `notify=` line from `config`, and now also removes `Watchkeeper.app`, the `watchkeeper` command, the agent's login service and the Slack app tokens. `--purge` also deletes the new `events/` folder.

### Menu bar app and Mac notifications
- `Watchkeeper.app` installs into `~/Applications` on macOS 13 or later, when the agent runs; one universal app for Apple silicon and Intel Macs. Its icon counts the sessions that need you or are blocked and turns red only when something needs fixing (an error, or the agent can't be reached); smaller problems show a quiet card in the panel. Cards also say when quiet hours or the daily limit hold pings back, and *Change hours* opens Settings. It has Sessions and Logbook tabs, session detail with the permission card and state history, a 14-day logbook chart with search over 30 days (each entry shows its next step), `⌥⌘W`, and a right-click menu with Pause 1 hour, Open in Terminal, Settings… and Start at login (Pause and Settings… need the agent). `watchkeeper doctor` checks it.
- Native Mac banners (`UNUserNotificationCenter`) with Jump, Mute, Show and Logbook actions and the `notify_sound` sound (default `Glass`). Jump shows only for a session whose terminal can be brought forward; otherwise the banner offers Copy attach command. Reminders are silent, replace the earlier banner and say when the last one comes. Pings that fall due together come as one silent "N sessions need you" banner. A banner goes away as soon as you answer the session, also when you answered while Watchkeeper wasn't running. If the app doesn't show a banner within 2 seconds, the AppleScript banner is used; `native_notifications=off` always uses it. The AppleScript banner follows the same sound rule as the app's. `watchkeeper agent --demo <type>` shows a sample banner.
- On Linux, `notify-send` shows `{mission} · waiting {wait}`, a reminder replaces the earlier notification (libnotify 0.7.11 and newer), and a session that can jump gets a Jump button where `notify-send` supports actions.
- The Settings window: channels, triggers, quiet hours and quiet days, reminder steps, the daily limit, folder rules, a live Mac and Slack preview, and the General, Logbook, Status line and Doctor sections. A value it can't save is put back, with the reason next to it. A reminder step needs Mac or Slack, and two steps can't share a minute. A folder rule with no channels of its own uses `notify`. "Through Focus" is hidden: Time Sensitive banners need a Developer ID signed app.

### Terminal app
- `watchkeeper` with no arguments opens Watch, Logbook, Signals and Settings, fed live by the agent or read from the files when no agent runs. It fits the window (a full table from 120 columns, a compact view from 80, and below that one line per session, where only the list's keys work) and follows `NO_COLOR`. On screen, folders and paths show as `~/…` or `…/name`, never in full. Quitting, even by `SIGTERM`, `SIGHUP` or a crash, gives the terminal back.
- `o` opens a session: the current exchange with the tools each reply called and what came back, and each reply's status line.
- `↵` or `Ctrl-J` jumps to the session's terminal, `n` to the session that has waited longest; `p` pauses pings and `m` mutes a session, also while the agent is stopped; `a`/`y` copy the whole attach or resume command, not the shortened one on screen (`pbcopy`, `wl-copy` or `xclip`, or OSC 52 over SSH), `:` opens the command palette (up to 4 sessions it can act on, then "N more", its actions, and the sessions that ended today) and `?` the help. In the Logbook, `↵` resumes an entry in a new tab where the agent says one can open, `y` copies its resume command, `o` opens the day's file, and `/` searches the last `logbook_days` days (`Esc` goes back to the day). Settings edits values with the same checks as `config set`, resets a default, opens the file, runs the doctor again and shows the disk usage. A key that can't work right now is hidden, such as re-running the doctor and the test ping while the agent is stopped. While you type a filter, a search or a value, the key bar shows only what `↵` and `Esc` do. Messages go away after 3 seconds, and errors read as plain words.
- Signals turns channels, `notify_detail` and `notify_done` on and off (a switch changes once the setting is saved), pauses pings, sends a test and shows the Slack setup command. The line under the tabs says when pings are paused, past the daily limit or in quiet hours, or that the agent is stopped. The Slack row says where the link or app tokens are kept, and the desktop channel is "Mac" on a Mac and "Desktop" elsewhere. "What Slack receives" shows what would go out for a session that needs you (or neutral words when none waits), following `notify_detail` and with only the mission from Claude's status line: in app mode, the app's own message without the Mute button; with the agent down in app mode, the webhook words when a webhook link is kept, "Slack messages wait for the agent" when there is none, and only the privacy line while that isn't known.

### Slack
- App mode: create a Slack app from `docs/build/spec/slack-app-manifest.yml`, then pick choice 5 or 6 in `install.sh --notifications`; the setup checks that Slack accepts the app-level token. The bot token, app token and channel live in the Keychain (or `0600` files on Linux), and `doctor` checks them. A message for a question or a blocked session names the terminal tab (`In <tab>`) and, while the outbound Socket Mode connection is up, carries a **Mute this session** button whose value is a random token, never the session id; no port is opened. A permission prompt's message has neither, and sends neither its command nor a file path.
- Reminders go into the message's thread; when you answer, the message is edited and a thread reply says so. `digest=HH:MM` posts a daily summary: ended sessions count as done, and folders whose rule turns Slack off are left out. A failed edit, thread reply or summary is tried again after 5 minutes, 3 tries in all, and what a crash cut off is sent when the agent starts again.
- With `notify_detail=minimal`, Slack gets only the folder name, what the session is waiting for and the waiting time: no mission, next step, terminal tab or Mute button, and the daily summary lists only the folders and which are still open.
- Choosing app mode, or an app setup that fails, keeps your webhook link for the bash timers; `doctor` reports both, and warns when the agent is down and there is no link. Webhook mode is unchanged.

### Commands
- `watchkeeper status` (`--all` for every session, `--json` for scripts) lists your sessions; `status --tmux` and `--prompt` print needs you, blocked, done and stale counts for tmux and shell prompts from a 10 s cache that refreshes in the background, so they never wait for `claude`.
- `watchkeeper next` jumps to the session that has waited longest; `watchkeeper jump <sid|folder>` brings a session's tmux pane, iTerm2 or Terminal tab, WezTerm pane or kitty window to the front. Both exit 1 when the session has ended or the switch fails. Terminal, and a tmux or WezTerm session with no recorded tty, need Claude Code's session list (`claude agents`) to show the session. When the session itself can't be brought forward, `claude attach …` is copied, or printed when there is no clipboard; on a Mac, Ghostty, Warp, and Terminal, iTerm2, WezTerm or kitty also come to the front. The first jump into iTerm2 or Terminal makes macOS ask once for Automation access. Resuming a closed session in a new tab works in tmux, WezTerm and kitty; elsewhere you get the resume command.
- `watchkeeper sessions --json` prints every session. `watchkeeper config list`, `get KEY` and `set KEY VALUE` read and change the 19 settings; `list` says what each value means, and `set` checks the value and keeps your comments, order and other lines. `watchkeeper doctor` (`--json` for scripts) checks Claude Code, jq (only where it is still needed), the plugin, the command, the agent, the menu bar app, notifications and Slack, prints the command that fixes each problem, and exits 1 when a check fails. `watchkeeper --version` prints the version; usage errors exit 1.

### Agent and pings
- The installer runs `watchkeeper agent` as a login service (a LaunchAgent on macOS, a systemd user service on Linux); `--no-agent` leaves it out. Its `PATH` starts with the folders of `claude` and `node`, so a Claude Code installed with npm works for AI summaries and the session list. After those it has only `~/.local/bin`, `/opt/homebrew/bin` (macOS), `/usr/local/bin` and the system folders, so Jump from the menu bar, a banner or the terminal app can't find a tmux, WezTerm or kitty installed anywhere else; `watchkeeper jump` in your shell can.
- The hook hands each session change to the agent and waits at most 50 ms for its answer. When the agent is missing, stopped or hung, the bash timers (`dispatch.sh`, which need `jq`) take the change as before.
- The agent schedules pings like the bash timers, plus new settings `notify_on` (what pings), `notify_steps` (a ping for each step, like `10:desktop,30:desktop+slack`) and `quiet_all_day` (days with no pings), per-folder rules, and one catch-up ping when quiet hours end. These need the agent: the bash timers ignore them. A reminder is never sent twice. Waits read like `1h 6m`.
- One agent runs per data folder, and it answers only on `agent.sock`, a socket only you can use. Settings and folder rules are written under a lock, so two writers never lose a change; with the command installed, the bash scripts save settings through it too.
- When the computer has no `jq`, the installer no longer downloads it once the agent runs (on macOS, only with `Watchkeeper.app` installed), unless the data folder's path is too long for the agent's socket. The notification setup sends its Slack test message without `jq`.

### Hooks
- The hook runs as the native command when it is installed at `~/.claude/watchkeeper/bin/watchkeeper` (or named by `WATCHKEEPER_BIN`). Without it, or when it can't start, the bash hook runs as before; `WATCHKEEPER_BASH_HOOK=1` forces bash.
- The native hook gives `ps` and `tmux` 250 ms, so a stuck tmux can't stall a session start.
- The events log is kept `logbook_days` days (default 30); older day files are removed at a session start. A muted session gets no reminders until it ends.

### Install and uninstall
- The installer downloads the `watchkeeper` command and `Watchkeeper.app` from the GitHub release and checks each against the published `SHA256SUMS` before anything is replaced, then links the command into `~/.local/bin` (unless another file of that name is there). If a download or check fails, the bash scripts keep working.
- A fresh Mac with only `/bin/bash`, `curl` and Claude Code gets every feature, with no SwiftBar and no `jq`.
- A plain `--uninstall` takes `Watchkeeper.app` out of Login Items and removes it from `~/Applications` and `/Applications` (another app of that name is left alone), and removes the `watchkeeper` command and its link, the agent's login service, the plugin, the Slack link and app tokens (Keychain and files) and the `notify=` line. `--purge` also deletes `sessions/`, `events/`, `logbook/` and `config`.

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
