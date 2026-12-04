# Prompts for Claude Code

Paste these into Claude Code, one at a time, in the repo. Start with prompt 0. Then run one milestone per session: start a fresh session for each, so the context stays clean. Merge the PR before the next milestone.

Every prompt relies on `CLAUDE.md` in the repo root, which Claude Code loads automatically.

---

## 0 · Read everything and check the plan (no code)

```
Read CLAUDE.md, docs/build/IMPLEMENTATION.md and every file in docs/build/spec/.
Look at docs/design/tui/screenshots/overview.png and docs/design/menubar/screenshots/overview.png,
then open docs/design/index.html's screens you need.
Then read the code: hooks/hooks.json, scripts/*.sh, menubar/watchkeeper.30s.sh, install.sh, tests/run.sh.

Do not write code yet. Reply with:
1. The target architecture in about 10 lines, in your own words.
2. Every place where the docs disagree with the code, or with each other.
3. Your questions for me, including the open decisions in IMPLEMENTATION.md §2.
4. The plan for M0 as a checklist.
```

---

## M0 · Groundwork in bash

```
Implement milestone M0 ("Groundwork in bash") from docs/build/IMPLEMENTATION.md.

Before coding: re-read CLAUDE.md, the M0 section, and docs/build/spec/states-and-data.md.
Show me a short plan first.

Notes:
- Moving the merge logic out of menubar/watchkeeper.30s.sh must not change what the menu shows.
  Write the golden test first, on fixture data, and keep it passing.
- Check by hand which terminal variables reach the SessionStart hook (iTerm2, Terminal.app, tmux,
  WezTerm, Ghostty, VS Code — whichever you can). Put the table in the PR.

Before you say done:
- bash tests/run.sh passes; ShellCheck is clean; it works with /bin/bash 3.2 syntax.
- List each "Done when" item and how you checked it.
- Update CHANGELOG.md. Open a PR "M0: groundwork" from branch m0-groundwork.
```

---

## M1 · The watchkeeper binary and one-shot commands

```
Implement milestone M1 from docs/build/IMPLEMENTATION.md.

Before coding: re-read CLAUDE.md, the M1 section, docs/build/spec/settings.md and states-and-data.md §4.
Open docs/design/tui/08-small-terminals.html and its screenshot. Show me a plan, including the Go layout.

Notes:
- internal/sessions must give the same JSON as scripts/sessions.sh list --json: add a parity test.
- config set must keep comments, order and unknown keys, and refuse values the bash reader can't read.
- Release workflow builds 4 targets with SHA-256 checksums; install.sh verifies like it does for jq.

Before you say done: go test ./... and bash tests/run.sh pass; `watchkeeper status` output matches
the shell window in tui/08 for the fixture data (paste both). Update README and CHANGELOG. PR "M1: watchkeeper binary".
```

---

## M2 · Jump to a session

```
Implement milestone M2 from docs/build/IMPLEMENTATION.md, using the adapter table in §6.

Notes:
- Tests use fake tmux, osascript and wezterm on PATH that record their arguments.
- Unsupported terminals: bring the app forward and copy the attach command, and say so.
- Wire the SwiftBar plugin's session items to `watchkeeper jump`.

Before you say done: tests pass; give me a manual checklist per terminal to try; PR "M2: jump to session".
```

---

## M3 · The agent

```
Implement milestone M3 from docs/build/IMPLEMENTATION.md, with §3 (local API) and
docs/build/spec/states-and-data.md §6 (ping scheduling) and settings.md §2–3 (notify_steps, rules).

Notes:
- Port scripts/dispatch.sh behaviour first, with its existing tests as the expected results
  (fake clock), then add steps, rules, quiet_all_day and the quiet-hours catch-up.
- The hook skips bash timers only when agent.sock answers; killing the agent must not lose a ping.
- Install as a LaunchAgent / systemd user service; uninstall removes it.

Before you say done: all tests pass, including new scheduling tests; show me an events log
from a simulated day. PR "M3: agent".
```

---

## M4 · Terminal app, read-only

```
Implement milestone M4 from docs/build/IMPLEMENTATION.md.

Open, side by side, the HTML and PNG of docs/design/tui/01-watch, 02-session, 05-logbook, 08-small-terminals.
Colors, glyphs and layout rules come from docs/design/tokens.json → terminal.

Notes:
- The fixtures must hold exactly the templates' sample data, so golden screens can be compared.
- No reply box yet (M9): leave it out, don't show a disabled one.
- NO_COLOR and 256-color fallback.

Before you say done: golden tests at 164x34 and 80x24 pass; list every visual difference from the
templates you could not remove and why. PR "M4: terminal app".
```

---

## M5 · Terminal app, actions

```
Implement milestone M5 from docs/build/IMPLEMENTATION.md.
Screens: docs/design/tui/04-command-palette, 06-signals, 07-settings (HTML + PNG). Keys: tokens.json → terminal.keys.

Before you say done: for every key shown on screens 01, 02 and 04–08, say what it does now
(reply stays for M9). Tests pass. PR "M5: terminal app actions".
```

---

## M6 · Watchkeeper.app: menu

```
Implement milestone M6 from docs/build/IMPLEMENTATION.md.
Screens: docs/design/menubar/m1-icon, m2-sessions, m3-session-and-permission, m4-logbook, m5-edge-states
(HTML + PNG). Values: tokens.json → native and states. Icons: docs/design/icons/.

Notes:
- Swift + SwiftUI, macOS 13+, MenuBarExtra (window style). The app is a client of agent.sock.
- Hide Reply, Allow once and Deny until M9. Show only actions that work.
- The scenery in the screens (desktop color, menu bar strip, clock) is mock only.
- VoiceOver labels and full keyboard use.

Before you say done: unit tests for view models and snapshot tests for the main views pass.
If you can run it on a Mac, take screenshots at the template sizes and compare; otherwise give me a
checklist to compare by hand. PR "M6: menu bar app".
```

---

## M7 · Native notifications and the settings window

```
Implement milestone M7 from docs/build/IMPLEMENTATION.md.
Follow docs/build/spec/notifications.md §2–3 word for word. Screens: docs/design/menubar/n1, n2.

Notes:
- Request id and thread id wk.<sid>, so reminders replace the earlier banner.
- Sound only on the first ping or a "Through Focus" step. Time Sensitive needs the entitlement:
  if we can't sign yet, tell me and keep it behind a flag.
- Add `watchkeeper agent --demo <type>` to trigger each banner type for checking.

Before you say done: list every banner type from n2 with how to trigger it. PR "M7: notifications".
```

---

## M8 · Slack app mode

```
Implement milestone M8 from docs/build/IMPLEMENTATION.md, following docs/build/spec/notifications.md §4
and docs/build/spec/slack-app-manifest.yml. Screen: docs/design/menubar/n3-slack-messages.

Notes:
- Check the manifest and API calls against Slack's current docs; tell me anything that changed.
- Tests use a recorded fake Slack API. No network.
- Webhook mode must keep working unchanged.

Before you say done: show the exact sequence of API calls for one session's life
(first ping, reminders, answered, mute, digest). PR "M8: Slack app mode".
```

---

## M9 · Reply and permission answers

```
Start milestone M9 from docs/build/IMPLEMENTATION.md with the spike only. Do not build UI yet.

Try (a) keystrokes into the session's terminal, (b) a hook that decides permission prompts,
(c) claude attach — on the current Claude Code version. Write up what works, per terminal and version,
with risks, and recommend one approach. Then stop and wait for my decision.
```

After the decision:

```
Build M9 with the approach we chose, behind reply=1, in: the agent (reply/answer ops),
tui/02 and tui/03, menubar/m2 (Allow/Deny on rows), menubar/m3, and the Mac banner actions.
Show exactly what will be sent before sending. Log reply_sent / prompt_answered without text.
Where it doesn't work, hide the controls and offer the attach command. PR "M9: reply and answers".
```

---

## M10 · Release 1.0

```
Implement milestone M10 from docs/build/IMPLEMENTATION.md: README with the new screenshots and
privacy section, migration notes from 0.2, CHANGELOG, version bump, uninstall and --purge.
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
