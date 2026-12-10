# CLAUDE.md — watchkeeper

Claude Watchkeeper tracks every Claude Code session: what it is for, whether it needs the user, and what comes next. It sends a notification when a session has waited too long, and keeps a daily logbook.

## Where things are

- `hooks/hooks.json` → `scripts/watchkeeper.sh`: hooks that write `~/.claude/watchkeeper/sessions/<id>.json`. The script hands over to the Rust binary (`watchkeeper hook <event>`) and stays as the bash fallback.
- `crates/`: the Rust workspace: `wk-core` (library) and `watchkeeper` (the binary: hook, CLI, terminal app, agent)
- `macos/`: Watchkeeper.app, a Swift package (AppKit status item and panel, SwiftUI views)
- `scripts/dispatch.sh`: notification timers (bash); `scripts/logbook.sh`: the logbook; `scripts/lib.sh`: config, secrets, senders
- `menubar/watchkeeper.30s.sh`: a stub for old SwiftBar installs that points to the installer (the Mac app replaced the SwiftBar menu at M4)
- `install.sh`: install, notifications setup, uninstall; `tests/run.sh`: tests (no network, no real Claude Code)

## What we are building

- `docs/build/IMPLEMENTATION.md`: the plan. Work through milestones M0–M10 in order, one PR each: M0 Rust core and hook, M1 sessions/commands/release/installer, M2 agent, M3 jump, M4 menu bar app, M5 native notifications and settings window, M6 terminal app read-only, M7 terminal app actions, M8 Slack app mode, M9 reply (spike first), M10 1.0.
- `docs/build/spec/`: exact states, data files, notification words and settings.
- `docs/design/`: the screens. They are the visual source of truth: HTML templates plus PNGs in `screenshots/`. Open `docs/design/index.html` for all of them.
- `docs/design/tokens.json`: every color, size, glyph and key. Use these values; don't pick your own.
- `docs/build/PROMPTS.md`: the prompt used for each milestone.
- `docs/build/plans/2026-12-04-native-plan.md`: architecture, design decisions and the exact memory and speed budgets.

## Rules

1. **One milestone at a time.** Branch `m<N>-<slug>` from `main`, one PR, and don't start the next milestone unless asked.
2. **Look before building UI.** Open the screen's HTML and PNG and match order, words, spacing, colors and states. All names, times and numbers in the designs are sample data: put them in test fixtures, never in code.
3. **Never fake a capability.** Show a control only if it works for that session right now. Otherwise hide it, or offer "Copy attach command". This matters most for Reply, Allow once and Deny (M9) and for Jump in unsupported terminals.
4. **Keep the privacy promises.**
   - Nothing new leaves the computer.
   - Slack gets only the folder name, mission, next step, times and the terminal tab label.
   - Secrets go only in the macOS Keychain or a 0600 file.
   - Never log reply text, prompts or transcripts.
   - Slack can't reply to sessions or approve commands.
5. **Hooks run in the Rust binary** (`watchkeeper hook <event>`). `scripts/watchkeeper.sh` hands over to it and stays as the bash 3.2 fallback (macOS `/bin/bash`): fast, never blocking Claude Code, ShellCheck clean.
6. **Stay compatible.**
   - New JSON fields are optional.
   - Config stays `key=value` with no spaces in values, and every write goes through `watchkeeper config set` (from M1).
   - Old installs must keep working at every milestone: no binary means the bash hook scripts, no agent means `dispatch.sh` timers, no Mac app means AppleScript notifications, and before M4 the menu stays SwiftBar.
7. **Ask first** before you:
   - change a file format existing installs use
   - change install or uninstall
   - add a dependency
   - add anything that sends input into a session
   - decide an "Open" item in IMPLEMENTATION.md §2
8. **Test everything.** `cargo test`, `cargo clippy --all-targets -- -D warnings`, `bash tests/run.sh` (against the bash hook, and with `WATCHKEEPER_BIN=target/release/watchkeeper`; CI also runs it with macOS `/bin/bash`), and `swift test --package-path macos` (from M4). No network, no real Slack, no real Claude Code. UI work gets golden or snapshot tests from the design's sample data.
9. **Before saying done:** run all tests and list each "Done when" item with how you checked it. Name any visual difference from the design you couldn't remove. Update `README.md` and `CHANGELOG.md` for user-visible changes.
10. **Words:**
    - Write "needs you" (not needs-you) in anything people read.
    - Use the folder name, never the full path.
    - Times look like `12m`, `1h 5m`.
11. **Memory and speed budgets** (checked by `tests/perf.sh`): hook ≤ 5 MB, agent idle ≤ 10 MB, terminal app ≤ 20 MB, release binary ≤ 8 MB, and more. Exact numbers are in `docs/build/plans/2026-12-04-native-plan.md`.

## Commands

```bash
cargo test
cargo clippy --all-targets -- -D warnings
bash tests/run.sh                                            # bash hook
bash tests/install.sh                                        # installer
WATCHKEEPER_BIN=target/release/watchkeeper bash tests/run.sh # Rust hook
shellcheck scripts/*.sh menubar/*.sh macos/*.sh install.sh tests/run.sh tests/install.sh
swift test --package-path macos                              # from M4
```
