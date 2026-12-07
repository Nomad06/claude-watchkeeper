# Changelog

## 1.0.0

### Highlights
- Native single binary (`watchkeeper`) handling hooks, background agent (`agent.sock`), status/prompt caching, terminal jumping, CLI diagnostics, and the full-screen `ratatui` TUI — zero runtime `jq` dependency when installed with the agent.
- Native macOS 13+ menu bar app (`Watchkeeper.app`) replacing SwiftBar, with dark popover, session timeline, logbook charts, global `⌥⌘W` shortcut, native `UNUserNotificationCenter` banners, and interactive Settings window.
- Slack App Mode (`slack_mode=app`) with Socket Mode (`rustls` + `ring`), threaded reminders, answered updates, Mute button, and daily Logbook digest alongside webhook mode.
- Opt-in replies and permission answers (`reply=1`, default `0`) across `tmux`, `iTerm2` (macOS), `WezTerm`, and `kitty` (`listen_on`), with confirmation previews, `.claude/settings.local.json` rule persistence, privacy redaction, and read-only `claude attach` fallback elsewhere.

### Migrating from 0.2
- Re-run `install.sh` to upgrade in place; any legacy SwiftBar watchkeeper plugin stub is cleaned up automatically.
- Existing `~/.claude/watchkeeper/config`, `sessions/`, `logbook/`, and Keychain Slack webhooks continue working unchanged. New features (`slack_mode=app`, `digest`, `reply=1`) remain opt-in and off by default.

### Details
- **Installer & uninstall (`install.sh`):** bumps release version to `1.0.0` across all crates, `.claude-plugin/plugin.json`, `Watchkeeper.app/Info.plist` (`macos/bundle.sh`), and `install.sh`; verifies fresh macOS `/bin/bash` installs without `jq` or SwiftBar, and confirms `--uninstall --purge` deletes `sessions/`, `events/`, `logbook/`, and all Slack secrets.
- **Opt-in replies & permission answers (`reply=1`, default `0`):** adds literal terminal adapters (`wk-core::reply`) for `tmux`, `iTerm2` (macOS), `WezTerm`, and `kitty` (`listen_on` required), keeping `Terminal.app`, Ghostty, Warp, and VS Code read-only (`claude attach`). Exposes `reply` and `answer` ops over `agent.sock` (strictly gated on `reply=1` and `via != "slack"`, computing `always_rule` server-side, atomically writing `.claude/settings.local.json` for `always_allow`, dismissing notifications cleanly, and logging `reply_sent`/`prompt_answered` with zero reply or deny-reason text). Adds the TUI reply composer (`02`) and permission prompt overlay (`03`), `Watchkeeper.app` `m2`/`m3` actions + **Settings › General** opt-in toggle, and macOS `WK_SESSION_REPLY` / `WK_PERMISSION_ANSWER` notification banner actions.

- **Slack app mode (`watchkeeper` agent & setup):** adds optional `slack_mode=app` using `docs/build/spec/slack-app-manifest.yml` (`slack-bot-token`, `slack-app-token`, and `slack-channel` stored in Keychain or `0600` files, configured via `install.sh --notifications` choices 5 & 6 and checked by `doctor`): posts Block Kit session alerts with `In <terminal>` context and a **Mute this session** button handled over outbound Socket Mode (`tungstenite` + `rustls`), sends reminders into the message's thread (`slack_posted` event), edits the message and replies in thread when answered, and posts a daily Slack summary when `digest=HH:MM` is set. Legacy `slack_mode=webhook` stays unchanged.

- **Terminal app, actions (`watchkeeper`):** wires every interactive action across screens `01`, `02`, `04`–`08`: `↵`/`Ctrl-J`/`n` jump to session terminal, `p` pause/resume pings, `m` mute/unmute, `a`/`y` clipboard copy (`pbcopy`/`wl-copy`/`xclip` locally, OSC 52 over SSH), `:` Command Palette (`04`), `?` Help overlay, `3 Signals` (`06`: toggle channels, `notify_detail`, `notify_done`, pause, test ping, Slack setup copy), and `4 Settings & Doctor` (`07`: inline `config_set` validation, `d` reset default, `o` open file, `r` doctor recheck + disk usage stats).

- **Terminal app, read-only (`watchkeeper`):** running `watchkeeper` with no arguments opens a full-screen `ratatui` + `crossterm` terminal UI (`01-watch`, `02-session` without reply box pre-M9, `05-logbook`, and responsive compact `80×24` / `< 80` layouts) fed over `agent.sock` with seamless direct-file fallback, generated tokens (`cargo xtask tokens` -> `crates/wk-tui/src/tokens.rs`), `ansi256` + `NO_COLOR` support, and `< 20 MiB` RSS at `164×34`.

- **Native Mac notifications and Settings window (`Watchkeeper.app`):** adds native `UNUserNotificationCenter` notification banners (`n2`) driven by `agent.sock` `post_notification` / `dismiss_notification` events (with state attachment tiles, `Jump` / `Mute` / `Show` / `Logbook` actions, `notify_sound` default `Glass`, `native_notifications` `auto|on|off`, 2-second ack with `osascript` fallback, and automatic dismissal when answered), `watchkeeper agent --demo <type>` for exercising banners, and the dark `Settings` window (`n1`: channels, triggers, quiet hours/days, reminder timeline, daily limits, per-folder rules, live Mac/Slack banner preview, General, Logbook, Status line, and Doctor sections).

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
