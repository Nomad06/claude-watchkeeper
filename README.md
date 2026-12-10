# Claude Watchkeeper ⚓

**Never lose track of a Claude Code session again.**

You start a few Claude Code sessions, give each one a task, switch to something else… and an hour later you no longer know which one is waiting for you, which one finished long ago, and what each one was even for.

Watchkeeper keeps watch for you:

- **Each session says what it's for and what it needs.** Claude ends every reply with one short status line:

  ```
  ⟦mission: fix login redirect⟧ ⟦state: needs-you⟧ ⟦next: confirm the fix⟧
  ```

- **Your Mac's menu bar shows all sessions at a glance**, whatever app you're in. The anchor icon counts the sessions that need you, and shows the longest wait once nobody has looked for 15 minutes. It turns red only when something needs fixing. Click it, or press `⌥⌘W`, for the list:

  ```
  ▲ docs     update API reference     needs you · 12m
  ■ infra    nightly backup job       blocked
  ✓ web-app  fix login redirect       done · 20m
  ● api      flaky reconnect test     working
  ```

  Pick a session to see its last reply and next step, jump to its terminal, or mute its pings. The Logbook tab (`⌘2`) shows what each day held.

- **It taps you on the shoulder.** When a session has waited for you for 10 minutes, you get a Mac notification, and if you like a Slack message too:

  ```
  ✋ api · fix flaky test — needs you, waiting 10m
  Next: choose A or B
  ```

- **A logbook remembers what you did.** Every session gets a short entry in a daily file, with the command that picks it up again:

  ```
  ## 14:02 → 15:40 · api — fix flaky test
  - State: done · Next: open the PR
  - Resume: cd '/Users/you/code/api' && claude -r 6f1c…
  ```

## Install (about a minute)

Open the **Terminal** app, paste this line, and press Enter:

```bash
curl -fsSL https://raw.githubusercontent.com/Nomad06/claude-watchkeeper/main/install.sh | bash
```

The installer:

1. checks that Claude Code is installed,
2. adds the watchkeeper plugin to Claude Code,
3. downloads the `watchkeeper` command (checked against its published SHA-256) into `~/.claude/watchkeeper/bin` and links it into `~/.local/bin`. If that fails, everything works as before with the bash scripts,
4. starts the watchkeeper agent as a login service (LaunchAgent on macOS, systemd user service on Linux). `--no-agent` leaves it out (`curl … | bash -s -- --no-agent`); pings then use the bash timers, and there is no menu bar app,
5. on macOS 13 or later, with the agent running, downloads `Watchkeeper.app` (checked against its published SHA-256) into `~/Applications/Watchkeeper.app`. Once the app is in place it removes the old SwiftBar watchkeeper plugin file, and if SwiftBar is installed it asks whether to move it to the Trash (Enter keeps it),
6. asks how you want to be notified: Mac notifications (the default), Mac + Slack, Slack only, or none.

New Claude Code sessions report right away. Sessions that were already open join after you restart them (or resume them with `claude -r`).

**You need:** a Mac and [Claude Code](https://claude.com/claude-code). The menu bar app needs macOS 13 or later and the watchkeeper agent; without them you still get the status lines, notifications and the logbook. If the menu bar says Claude Code is too old, run `claude update`.
On Linux the status lines work, but the menu bar is macOS-only.

**Used the SwiftBar menu before?** The SwiftBar menu no longer lists sessions: it shows one line that says what this Mac needs for `Watchkeeper.app`. Run the installer again: it installs the app and then removes the SwiftBar plugin file. On macOS 12, or with `--no-agent`, there is no menu bar app and the SwiftBar line stays; notifications and the logbook keep working.

If `Watchkeeper.app` is already installed and you run the installer again with `--no-agent`, the app stays and shows "The watchkeeper agent is not running" until the agent runs again. Run the installer without `--no-agent`, or quit the app and move `~/Applications/Watchkeeper.app` to the Trash.

<details>
<summary>Prefer installing from inside Claude Code?</summary>

Type these two commands in Claude Code. This adds the status lines only, without the menu bar:

```
/plugin marketplace add Nomad06/claude-watchkeeper
/plugin install watchkeeper@claude-watchkeeper
```
</details>

## Linux

With the command and the agent installed, jq isn't needed and isn't downloaded. Then there is no bash fallback: if the agent is down, pings wait until systemd restarts it, and it catches up from the files. If the data folder's path is longer than 92 bytes, the installer gets jq anyway, because the agent's socket can't be made there.

## Commands

These come with the `watchkeeper` binary. The installer downloads it and links it into `~/.local/bin` (add that folder to your `PATH` if it isn't there). Without it the plugin keeps working through the bash scripts and notifications work as before, but there is no menu bar app: the app reads sessions from the agent, which is part of the command.

```bash
watchkeeper status          # every session that needs you or is blocked, then more up to 4 rows
watchkeeper status --all    # every session
watchkeeper status --json   # {"sessions": [...], "problems": [...]} for scripts
watchkeeper next            # the session that has waited longest, and jumps to it
watchkeeper jump <sid|folder>   # bring the session's terminal to the front
watchkeeper sessions --json # every session, with the last reply and question
watchkeeper config list     # the 15 settings, with what each is now (--json for scripts)
watchkeeper config get KEY  # one value, or its default
watchkeeper config set KEY VALUE # check the value and save it
watchkeeper doctor [--json] # health checks, each with the command that fixes it, and whether the agent runs
watchkeeper agent           # the background service that sends pings and writes the logbook
```

`watchkeeper agent` is the background service that sends the pings and writes the logbook. The installer starts it; without it, the bash timers do both as before.

When the agent runs, the hook hands each change to it; when it doesn't, the bash timers work as before.

`config set` checks the value and keeps your comments. Editing the file by hand still works. Two changes at once (the command and the agent, say) both land: each write takes a lock first.

`watchkeeper doctor` shows whether the agent runs. When it is installed but stopped, the doctor prints the command that starts it again; until then, pings use the bash timers.

Three settings for the agent (from M2):

- `notify_on`: what pings, any of `question`, `permission`, `blocked` (default: all three).
- `notify_steps`: a ping for each step, like `10:desktop,30:desktop+slack`. Empty means built from `notify_after` and `notify_repeat`.
- `quiet_all_day`: days with no pings at all, like `sat,sun`.

The agent (M2) reads these three and the folder `rules` file. The bash timers (`dispatch.sh`) don't: they ping by `notify_after` and `notify_repeat`.

Something looks wrong? Run `watchkeeper doctor`.

## Terminal app & commands

Run `watchkeeper` with no arguments inside a terminal to open the full-screen terminal interface (`1 Watch`, `2 Logbook`, `3 Signals`, `4 Settings`), fed live by `agent.sock` or directly from `~/.claude/watchkeeper/` when no agent runs:

- **Responsive layout:** full table (`≥ 120` cols), compact waiting-first layout (`80–119` cols), and single-line narrow layout (`< 80` cols: the session list, `↵` jump and `q` quit).
- **Session screen:** the current exchange of the transcript, with the tools each reply called and what came back, and each reply's status footer; `k` shows earlier turns, one at a time. The side boxes show the session, its state history, the pings still due and how to pick it up later, with `a` and `y` to copy the attach and resume commands (the whole command, even where the screen shortens it).
- **Navigation & actions:** `1`–`4` switch tabs, `:` opens the command palette, `?` opens keyboard help, `↑`/`↓` (or `j`/`k`) move selection or scroll transcripts, `↵` jumps to the session's terminal (or resumes a Logbook entry in a new tab), `n` jumps to the session that has waited longest, `o` opens session detail (`Esc` back; `Ctrl-J` jump), `p` pauses pings for 1 hour, `m` mutes a session, `a`/`y` copy attach/resume commands (using `pbcopy`/`wl-copy`/`xclip` locally or OSC 52 over SSH), `/` filters sessions (in the Logbook it searches the last `logbook_days` days), `g` switches Watch grouping (`state`/`folder`), `←`/`→` switch Logbook days, `3 Signals` toggles channels/`notify_detail`/`notify_done` and sends tests, `4 Settings` edits values live and re-runs `doctor`, and `q` quits. A key shows only when it works for that session right now: no jump keys for a terminal that can't be focused (copy the attach command instead), no new tab where the agent says it won't open, and no doctor re-run or test notification while the agent is stopped (run `watchkeeper doctor` in a shell). While you type a filter, a search or a value, the key bar shows only what `↵` and `Esc` do there. Below 80 columns only the session list's keys work. Respects `NO_COLOR` and falls back to `ansi256` when `COLORTERM` isn't truecolor.

What `watchkeeper jump` and `next` do depends on the terminal where the session started:

| Terminal | `jump` / `next` |
|----------|-----------------|
| tmux | switches the client, window and pane to the session |
| iTerm2 (macOS) | selects the session's tab and brings the app forward |
| Terminal (macOS) | selects the session's tab and brings the app forward, only while Claude Code's session list (`claude agents`) shows the session (a reused tty could be someone else's tab); otherwise brings Terminal forward and copies `claude attach …` |
| WezTerm, kitty | activates the pane or window (`listen_on` socket needed for kitty) |
| Ghostty, Warp (macOS) | brings the app forward and copies `claude attach …` |
| VS Code, others, Linux without display | copies `claude attach …` (or prints it when no display is set) |

tmux and WezTerm check that the pane still has the tty recorded when the session started, so a restarted server can't send you to someone else's pane. A session with no recorded tty jumps there only while `claude agents` shows it; otherwise you get the fallback.

Note: for kitty, enable remote control with `listen_on` (`allow_remote_control yes` and e.g. `listen_on unix:/tmp/kitty`). From the background agent service, `tmux`, `wezterm` and `kitty` are found on the service `PATH` (`~/.local/bin`, `/opt/homebrew/bin`, `/usr/local/bin`); tools elsewhere still work from the `watchkeeper jump` CLI. The agent also serves `jump` and `open_in_new_tab` over `agent.sock` for the menu and other clients: resuming a closed session in a new tab works in tmux, WezTerm and kitty. Elsewhere `open_in_new_tab` answers `unsupported`, and `resume_command` gives the command to run yourself.

The first jump into iTerm2 or Terminal makes macOS ask, once, whether it may control that app (Automation). If you refuse, `jump` says so and where to allow it: System Settings › Privacy & Security › Automation.

Counts for a status bar or a prompt come from a cache that is at most 10 s old, so they never wait for Claude Code:

```bash
set -g status-right '#(watchkeeper status --tmux)'          # tmux.conf: ▲ needs you, ■ blocked, ✓ done, ~ not looked at
setopt PROMPT_SUBST; PROMPT+='$(watchkeeper status --prompt)' # zsh: ▲ and ■ counts
PS1='$(watchkeeper status --prompt=bash) '"$PS1"             # bash
```

Both print nothing when there is nothing to show, and `--prompt=plain` (or `NO_COLOR`) leaves out the colors.

Each row is a glyph, how long the session has been in its state, the folder and the mission:

| Glyph | State | Meaning |
|-------|-------|---------|
| ▲ | needs you | a question or a permission prompt is waiting |
| ■ | blocked | it can't go on without something from you |
| ✓ | done | it finished its turn |
| ○ | idle | open, nothing running |
| ● | working | busy right now |

A `~` before the time means nobody has looked at the session for a while. Colors follow `NO_COLOR` and `CLICOLOR_FORCE`; piped output has none.

## Uninstall

```bash
curl -fsSL https://raw.githubusercontent.com/Nomad06/claude-watchkeeper/main/install.sh | bash -s -- --uninstall
```

This stops the watchkeeper agent and removes its login service, takes `Watchkeeper.app` out of Login Items and removes it from `~/Applications` and `/Applications` (an app of that name that isn't ours is left alone), removes the `watchkeeper` command and its link in `~/.local/bin` (a file of that name that isn't ours is left alone), stops pending reminders and deletes your Slack webhook link and app tokens from the Keychain. Add `--purge` at the end to also delete the saved session data and the logbook.
To switch watchkeeper off without uninstalling, use `/plugin` inside Claude Code.

## Notifications

A session that waits for you (a question, a permission prompt, or it says it is blocked) sends a native Mac banner after 10 minutes, and silent reminders after 30 and 90 minutes that replace it ("Last reminder at 15:50"). The banner has Jump and Mute buttons; a permission prompt shows its command and a Show button. Jump appears only for a session whose terminal Watchkeeper can bring forward; otherwise the banner offers *Copy attach command*, and clicking it opens the session in the panel. Pings that fall due together (for example when quiet hours end or the Mac wakes) come as one silent "3 sessions need you" banner instead of one each; clicking it opens the panel, and later reminders come one by one again. Replying to a session removes its banners, also when you answered while Watchkeeper wasn't running. The sound is `notify_sound` (default `Glass`). Finished sessions stay quiet unless you ask for them (`notify_done=1`). `native_notifications=off` (or no running app) falls back to basic AppleScript banners.

On Linux the agent sends the same words through `notify-send` (`{mission} · waiting {wait}`), and a reminder replaces the session's earlier notification where `notify-send` supports it (libnotify 0.7.11 from 2022 and newer); older versions show a new one. The notification of a session Watchkeeper can bring forward has a Jump button where `notify-send` supports actions (`--action`, libnotify 0.7.10 and newer; a tmux or WezTerm session needs the tty recorded when it started, since the button outlives any session list); if `notify-send` doesn't report the notification's id within a second, later notifications come without the button until the agent restarts, so reminders keep replacing. Reply isn't offered on Linux.

Try the banners without a waiting session: `watchkeeper agent --demo all` (or one of `needs-you`, `question`, `permission`, `blocked`, `reminder`, `focus`, `finished`, `minimal`, `several`).

**Change the setup** any time: click Watchkeeper in the menu bar → sliders icon (top-right), or right-click it → *Settings…*, to open the **Settings** window (channels, sound, triggers, quiet hours & quiet days, reminder timeline, daily limits, folder rules, and live Mac/Slack preview), or run:

```bash
curl -fsSL https://raw.githubusercontent.com/Nomad06/claude-watchkeeper/main/install.sh | bash -s -- --notifications
```

You can also send a test notification from Settings (*Send test*). To pause pings for an hour, right-click the icon → *Pause 1 hour*, or use *Pause 1 hour* at the bottom of the list.

**Slack** supports two modes (pick either one during `install.sh --notifications`):

- **Webhook mode (default):** creates one "incoming webhook" URL (`https://hooks.slack.com/...`) that posts plain messages into a single channel with no threads, edits, or buttons.
- **App mode (`slack_mode=app`):** create a Slack app from [the manifest](docs/build/spec/slack-app-manifest.yml) at [api.slack.com/apps](https://api.slack.com/apps) (*Create New App → From a manifest*), invite `@Watchkeeper` to one channel, and paste your bot token (`xoxb-…`), app-level token (`xapp-…` for Socket Mode), and channel ID. The background agent holds an outbound Socket Mode connection (no public server needed), sends reminders into the session's thread, updates the original message when you answer, adds a **Mute this session** button while that connection is up (otherwise, and with `notify_detail=minimal`, the message goes out without it), and can post a daily Logbook summary when `digest=HH:MM` is set (e.g. `digest=18:00`). The setup checks the app-level token with Slack and forgets the tokens if Slack refuses it. Use one Slack app per computer. A webhook link you already set up stays, even when the app setup fails: while the agent isn't running, the bash timers still send through it, and `watchkeeper doctor` tells you whether they have one. Slack never receives your prompts, transcript, paths, the command a permission prompt asks about, or any control to reply or approve commands.

## Logbook

When a session ends, or sits idle for an hour, it gets an entry in `~/.claude/watchkeeper/logbook/YYYY-MM-DD.md`: when it ran, its folder, mission, state, next step, and the exact command to resume it. Open it from the menu bar's Logbook tab (`⌘2`): pick a day, select an entry to see it and copy its resume command, or search 30 days with `⌘F`. Entries are kept for 30 days.

Want a short summary of each session too? Add `logbook_summary=ai` to the settings. A small, fast Claude model (Haiku) then writes four lines (goal, done, next, blocked) from the end of the transcript. This is off by default because it uses your Claude plan.

## Privacy

- **Your data stays on your computer.** No account, no server, no analytics. Watchkeeper makes no network requests, except the Slack messages if you turn them on, and the AI summary if you turn it on.
- **What Slack receives:** the folder name, how long the session has waited, and the mission and next step from Claude's status line, as in the example above. In app mode the message also names the terminal tab (for example `In iTerm2 tab 3`), an answered message shows when you answered, a reminder says when the last one comes, and the daily summary lists the day's folders with their missions and next steps. Nothing else is sent: not your prompts, not the transcript, not your code, not the command a permission prompt asks about. The status line is written by Claude, so it can mention what you are working on. Add `notify_detail=minimal` to send only the folder name and the waiting time (and, in app mode, those times): no mission, no next step, no terminal tab, no Mute button; the daily summary then lists only the folders and which are still open.
- **Your Slack link** is a secret. It is stored in the macOS Keychain (on Linux, in a file only you can read), never in a settings file, never on a command line, and the uninstaller deletes it.
- **The AI summary** (off unless you turn it on) sends the last part of the session transcript to Claude, the same service the session itself already uses, with session saving turned off.
- It keeps one small file per session in `~/.claude/watchkeeper/sessions/`: the mission, state and next step from the status line, the session's folder and transcript paths, the terminal it runs in (app, tab label, tty, tmux pane and server socket, kitty socket), timestamps, and the first 60 characters of your first prompt. Files older than 7 days are deleted automatically. The logbook keeps entries for 30 days.
- The menu and notifications show what your sessions are about. Keep that in mind when sharing your screen.
- The agent answers only on `agent.sock`, a local socket in `~/.claude/watchkeeper/` that only you can read or write. It answers no other user and no network, and it writes no log file. Running it as a login service changes nothing about network use: it sends only the Slack messages and the AI summary you turn on, like the bash timers.
- The installer downloads only from official sources: this repository, the `watchkeeper` command and `Watchkeeper.app` from this project's GitHub releases (checked against the published SHA-256; if the check fails nothing is installed), and, only when needed as a fallback (on macOS unless the agent and `Watchkeeper.app` are both installed, on Linux without the agent), the official jq release, checked against its published SHA-256 checksum.

## Settings

Optional. Edit the file `~/.claude/watchkeeper/config` (one `key=value` per line). Defaults in brackets:

```
# Mark a session orange after this many idle minutes
stale_minutes=15
# 1 = if Claude forgets the status line, ask it once to add it
enforce_footer=0

# desktop, slack, desktop,slack or none (the setup writes this for you)
notify=desktop
# Minutes a session waits before the first notification
notify_after=10
# Reminders, in minutes since it started waiting
notify_repeat=30,90
# 1 = also notify when a session finishes
notify_done=0
# mission = folder, mission and next step; minimal = folder only
notify_detail=mission
# At most this many notifications a day
notify_daily_max=20
# For example 22-8: no notifications from 22:00 to 08:00 (empty = none)
quiet_hours=

# Idle minutes before an open session gets a logbook entry
logbook_after=60
# Days to keep the logbook
logbook_days=30
# ai = add a 4-line summary written by Claude Haiku
logbook_summary=basic
```

## FAQ

**I don't see anything in the menu bar.**
On MacBooks with a notch, extra icons can hide behind it: quit a few menu-bar apps or use a menu-bar manager. Also check that `Watchkeeper.app` is running (open it from Applications, or press `⌥⌘W`).

**It's gone after a restart.**
Right-click the Watchkeeper menu-bar icon → turn on *Start at login*.

**Will the status line break my scripts that use `claude -p`?**
No. Non-interactive runs (`claude -p` and the SDK) don't get the status line.

**Does it cost tokens?**
About 25 output tokens per reply for the status line. Watchkeeper makes no other model calls, unless you turn on `logbook_summary=ai` (one small Haiku call per session).

**I don't get Mac notifications.**
Open Watchkeeper → sliders (Settings) → Notifications → *Send test*. If nothing appears, open **System Settings → Notifications**, find **Watchkeeper** and allow notifications. Without the app (or with `native_notifications=off`) the banners come from AppleScript: then find *Script Editor* there and allow it. Also check that Focus / Do Not Disturb is off: this build can't break through Focus. A reminder step saved as Through Focus says "Marked Through Focus (needs a signed app)" in Settings: Time Sensitive banners need a Developer ID signed app.

**My Mac was asleep. Do I get a flood of messages?**
No. After waking up you get at most one message per waiting session, and never more than `notify_daily_max` a day.

**A session shows ✋ but I don't see a question.**
It may be waiting on a permission prompt. Click the session in the menu bar: it shows the command Claude wants to run, or `permission?` when Claude Code didn't say.

## How it works

```
Claude Code hooks ─────────┐
(session start, prompt,    │
 permission prompt, stop)  ├──► ~/.claude/watchkeeper/sessions/<id>.json ──┐
Claude's status line ──────┘                                                ├──► agent ──┬──► Watchkeeper.app (macOS menu bar, over agent.sock)
claude agents --json  (Claude Code's own list) ─────────────────────────────┘            └──► Mac / Slack notification, logbook entry
```

Without the agent, the bash timers send the notifications and write the logbook, and there is no menu bar app.

- `scripts/watchkeeper.sh`: one hook script for all events. At session start it asks Claude to write the status line; at the end of each reply it reads it.
- `macos/`: `Watchkeeper.app`, the native macOS menu-bar app connected to `agent.sock`: the Sessions and Logbook tabs and each session's detail, opened with `⌥⌘W`.
- `scripts/dispatch.sh`: after a state change it starts a small sleeping timer. When the timer is due and nothing happened in between, it sends the notification or writes the logbook entry; any reply cancels it.
- `scripts/logbook.sh`: writes the daily logbook. `scripts/setup.sh`: the notification setup. `scripts/lib.sh`: shared helpers (settings, Keychain, channels).
- `install.sh`: the installer.

## Roadmap

- **Reply and approve from the menu bar:** until then, the menu bar jumps to the session's terminal.
- **More places for the logbook:** for example a Notion page.

Ideas and pull requests are welcome.

## Contributing

```bash
tests/run.sh    # no Claude Code or network needed
```

Shell scripts target the bash 3.2 that ships with macOS. CI runs ShellCheck and the tests on macOS and Linux.

## License

[MIT](LICENSE). Unofficial community project, not affiliated with or endorsed by Anthropic. "Claude" is a trademark of Anthropic.
