# Prompts for Claude Code

Paste these into Claude Code, one at a time, in the repo. Start with prompt 0. Then run one milestone per session: start a fresh session for each, so the context stays clean. Merge the PR before the next milestone.

Every prompt relies on `CLAUDE.md` in the repo root, which Claude Code loads automatically.

---

## 0 · Read everything and check the plan (no code)

```
Read CLAUDE.md, docs/build/IMPLEMENTATION.md, docs/build/plans/2026-12-04-native-plan.md
and every file in docs/build/spec/.
Look at docs/design/tui/screenshots/overview.png and docs/design/menubar/screenshots/overview.png,
then open docs/design/index.html's screens you need.
Then read the code: hooks/hooks.json, scripts/*.sh, menubar/watchkeeper.30s.sh, install.sh, tests/run.sh.

Do not write code yet. Reply with:
1. The target architecture in about 10 lines, in your own words (one Rust binary, a Swift menu bar app).
2. Every place where the docs disagree with the code, or with each other.
3. Your questions for me, including the open decisions in IMPLEMENTATION.md §2.
4. The plan for M0 as a checklist.
```

---

## M0 · Rust core and hook

```
Implement milestone M0 ("Rust core and hook") from docs/build/IMPLEMENTATION.md.

Before coding: read CLAUDE.md, the M0 section, docs/build/plans/2026-12-04-native-plan.md
(Part A for the design decisions) and docs/build/spec/states-and-data.md.
Write the detailed task plan for M0 first (or use the one in the plan file), and show it to me.

Notes:
- Cargo workspace: wk-core (config, footer, hook transitions, terminal object, events, mute) and
  the watchkeeper binary with `watchkeeper hook <Event>`.
- scripts/watchkeeper.sh hands over to the binary when it exists; the bash hook stays as the fallback.
- Write the golden test for the SwiftBar menu first, on fixture data, and keep it passing.
- Check by hand which terminal variables reach the SessionStart hook (iTerm2, Terminal.app, tmux,
  WezTerm, Ghostty, VS Code, whichever you can). Put the table in the PR.
- Hostile input: bad session ids, control characters, garbage on stdin, 50 parallel hooks on one file.

Before you say done:
- cargo test passes; bash tests/run.sh passes with the bash hook and with
  WATCHKEEPER_BIN=target/release/watchkeeper; ShellCheck is clean; tests/perf.sh meets the hook budget.
- List each "Done when" item and how you checked it.
- Update CHANGELOG.md. Open a PR "M0: Rust core and hook" from branch m0-rust-core.
```

---

## M1 · Sessions, one-shot commands, release, installer

```
Implement milestone M1 from docs/build/IMPLEMENTATION.md.

Before coding: read CLAUDE.md, the M1 section, docs/build/plans/2026-12-04-native-plan.md (Part A),
docs/build/spec/settings.md and states-and-data.md §4. Open docs/design/tui/08-small-terminals.html
and its screenshot. Write the detailed task plan for M1 first and show it to me, including the crate layout.

Notes:
- The first task writes the data shapes into spec/states-and-data.md, before code that emits them.
- wk-core::sessions must give the same results as menubar/watchkeeper.30s.sh on fixtures: add a parity test.
- wk-core::transcript reads only the last 256 kB of transcript_path and stores nothing.
- config set must keep comments, order and unknown keys, and refuse values the bash reader can't read.
- The release workflow builds 4 targets with SHA256SUMS; install.sh verifies like it does for jq.
  install.sh is an install change: ask me before merging.

Before you say done: cargo test, cargo clippy --all-targets -- -D warnings and bash tests/run.sh pass;
`watchkeeper status` output matches the shell window in tui/08 for the fixture data (paste both).
Release dry run: 4 binaries under 8 MB. Update README and CHANGELOG. PR "M1: sessions and commands".
```

---

## M2 · The agent

```
Implement milestone M2 from docs/build/IMPLEMENTATION.md, with §3 (local API) and
docs/build/spec/states-and-data.md §6 (ping scheduling) and settings.md §2–3 (notify_steps, rules).

Before coding: read CLAUDE.md, the M2 section and docs/build/plans/2026-12-04-native-plan.md (Part A).
Write the detailed task plan for M2 first and show it to me. The first task writes the API
additions (Part A item 5) into IMPLEMENTATION.md §3.

Notes:
- Port scripts/dispatch.sh behaviour first, with its existing tests as the expected results
  (fake clock), then add steps, rules, quiet_all_day and the quiet-hours catch-up.
- No async runtime: std threads and mpsc channels. The agent keeps no state of its own: it rebuilds
  from session files and today's events on start.
- The hook skips bash timers only when agent.sock answers; killing the agent must not lose a ping.
- Install as a LaunchAgent / systemd user service; uninstall removes it.

Before you say done: all tests pass, including new scheduling tests; idle RSS <= 10 MB and 0 % CPU;
show me an events log from a simulated day. PR "M2: agent".
```

---

## M3 · Jump to a session

```
Implement milestone M3 from docs/build/IMPLEMENTATION.md, using the adapter table in §6.

Before coding: read CLAUDE.md, the M3 section and docs/build/plans/2026-12-04-native-plan.md (Part A).
Write the detailed task plan for M3 first.

Notes:
- Tests use fake tmux, osascript, wezterm and kitty on PATH that record their arguments.
- Unsupported terminals: bring the app forward and copy the attach command, and say so.
- Each session's capabilities.jump names the adapter that works, or null.
- `watchkeeper jump <sid|folder>` and `next`, and the agent's `jump` and `open_in_new_tab` ops. The SwiftBar plugin doesn't change: it goes away at M4.

Before you say done: tests pass; give me a manual checklist per terminal to try; PR "M3: jump to session".
```

---

## M4 · Watchkeeper.app: menu

```
Implement milestone M4 from docs/build/IMPLEMENTATION.md.
Screens: docs/design/menubar/m1-icon, m2-sessions, m3-session-and-permission, m4-logbook, m5-edge-states
(HTML + PNG). Values: tokens.json → native and states. Icons: docs/design/icons/.

Before coding: read CLAUDE.md, the M4 section and docs/build/plans/2026-12-04-native-plan.md
(Part A items 1–3 and 6 especially). Write the detailed task plan for M4 first.
Start with the RSS baseline, then ask me about the undrawn parts in Part A item 6.

Notes:
- Swift package in macos/, macOS 13+. AppKit lifecycle (NSApplicationDelegate), an NSStatusItem with a
  drawn NSImage, and an NSPanel hosting SwiftUI views. Not MenuBarExtra, because its label can't draw the amber pill. The app is a client of agent.sock.
- Panel and settings are dark only; the status item follows the menu bar's appearance.
- Add the missing tokens to tokens.json, then generate Tokens.swift with `cargo xtask tokens`.
- Hide Reply, Allow once and Deny until M9. Show only actions that work.
- The scenery in the screens (desktop color, menu bar strip, clock) is mock only.
- VoiceOver labels and full keyboard use. The pulse stops with Reduce Motion.
- install.sh removes the SwiftBar plugin stub and asks before uninstalling SwiftBar (an install change: ask me).

Before you say done: swift test --package-path macos passes, with snapshot tests for each m1–m5 state.
If you can run it on a Mac, take screenshots at the template sizes and compare; otherwise give me a
checklist to compare by hand. Report RSS closed and open. PR "M4: menu bar app".
```

---

## M5 · Native notifications and the settings window

```
Implement milestone M5 from docs/build/IMPLEMENTATION.md.
Follow docs/build/spec/notifications.md §2–3 word for word. Screens: docs/design/menubar/n1, n2.

Before coding: read CLAUDE.md, the M5 section and docs/build/plans/2026-12-04-native-plan.md (Part A).
Write the detailed task plan for M5 first.

Notes:
- Start with the spike: does UNUserNotificationCenter authorize an ad-hoc-signed app on macOS 13–27?
  We have no Apple Developer ID. Write the result in the PR and tell me before building further.
- Keep native banners behind native_notifications=auto|off; the AppleScript fallback stays.
- Request id and thread id wk.<sid>, so reminders replace the earlier banner.
- Sound only on the first ping. Time Sensitive needs the entitlement: keep it off.
- Add `watchkeeper agent --demo <type>` to trigger each banner type for checking.

Before you say done: list every banner type from n2 with how to trigger it. PR "M5: notifications and settings".
```

---

## M6 · Terminal app, read-only

```
Implement milestone M6 from docs/build/IMPLEMENTATION.md.

Before coding: read CLAUDE.md, the M6 section and docs/build/plans/2026-12-04-native-plan.md
(Part A item 8 especially). Write the detailed task plan for M6 first. The first task fixes the terminal tokens.

Open, side by side, the HTML and PNG of docs/design/tui/01-watch, 02-session, 05-logbook, 08-small-terminals.
Colors, glyphs and layout rules come from docs/design/tokens.json → terminal, through generated tokens.rs.

Notes:
- ratatui and crossterm. The fixtures must hold exactly the templates' sample data, so golden screens can be compared.
- No reply box yet (M9): leave it out, don't show a disabled one.
- NO_COLOR and 256-color fallback.

Before you say done: golden tests at 164x34 and 80x24 pass; RSS <= 20 MB; list every visual difference
from the templates you could not remove and why. PR "M6: terminal app".
```

---

## M7 · Terminal app, actions

```
Implement milestone M7 from docs/build/IMPLEMENTATION.md.
Screens: docs/design/tui/04-command-palette, 06-signals, 07-settings (HTML + PNG). Keys: tokens.json → terminal.keys.

Before coding: read CLAUDE.md, the M7 section and docs/build/plans/2026-12-04-native-plan.md (Part A item 8).
Write the detailed task plan for M7 first.

Before you say done: for every key shown on screens 01, 02 and 04–08, say what it does now
(reply stays for M9). Tests pass. PR "M7: terminal app actions".
```

---

## M8 · Slack app mode

```
Implement milestone M8 from docs/build/IMPLEMENTATION.md, following docs/build/spec/notifications.md §4
and docs/build/spec/slack-app-manifest.yml. Screen: docs/design/menubar/n3-slack-messages.

Before coding: read CLAUDE.md, the M8 section and docs/build/plans/2026-12-04-native-plan.md (Part A).
Write the detailed task plan for M8 first.

Notes:
- Check the manifest and API calls against Slack's current docs; tell me anything that changed.
- Socket Mode with tungstenite + rustls. Tokens go to the Keychain or a 0600 file.
- Tests use a recorded fake Slack API. No network.
- Webhook mode must keep working unchanged.

Before you say done: show the exact sequence of API calls for one session's life
(first ping, reminders, answered, mute, digest). PR "M8: Slack app mode".
```

---

## M9 · Reply and permission answers

```
Start milestone M9 from docs/build/IMPLEMENTATION.md with the spike only. Do not build UI yet.

First read CLAUDE.md, the M9 section and docs/build/plans/2026-12-04-native-plan.md (Part A).

Try (a) keystrokes into the session's terminal, (b) a hook that decides permission prompts,
(c) claude attach, on the current Claude Code version. Write up what works, per terminal and version,
with risks, and recommend one approach. Then stop and wait for my decision.
```

After the decision:

```
Write the detailed task plan for M9 first. Then build M9 with the approach we chose, behind reply=1, in:
the agent (reply/answer ops), tui/02 and tui/03, menubar/m2 (Allow/Deny on rows), menubar/m3,
and the Mac banner actions.
Show exactly what will be sent before sending. Log reply_sent / prompt_answered without text.
Where it doesn't work, hide the controls and offer the attach command. PR "M9: reply and answers".
```

---

## M10 · Release 1.0

```
Implement milestone M10 from docs/build/IMPLEMENTATION.md. Read CLAUDE.md and
docs/build/plans/2026-12-04-native-plan.md first, and write the detailed task plan for M10.

Scope: README with the new screenshots and privacy section, migration notes from 0.2, CHANGELOG,
version bump, uninstall and --purge. Check a fresh Mac with only /bin/bash, curl and Claude Code.
PR "M10: 1.0".
```

---

## Handy follow-ups

**Visual check**
```
Compare <screen> with docs/design/<path>.html and its PNG at the same size. List every difference
in layout, spacing, color, words and states, then fix them. Values only from tokens.json.
```

**Review before merge**
```
Review this PR against CLAUDE.md and the milestone's "Done when" list in IMPLEMENTATION.md.
Check privacy (nothing new leaves the computer), compatibility (old installs keep working),
bash 3.2, and that no control is shown that can't work. Report problems; don't fix yet.
```
