# Claude Watchkeeper ⚓

**Never lose track of a Claude Code session again.**

You start a few Claude Code sessions, give each one a task, switch to something else… and an hour later you no longer know which one is waiting for you, which one finished long ago, and what each one was even for.

Watchkeeper keeps watch for you:

- **Each session says what it's for and what it needs.** Claude ends every reply with one short status line:

  ```
  ⟦mission: fix login redirect⟧ ⟦state: needs-you⟧ ⟦next: confirm the fix⟧
  ```

- **Your Mac's menu bar shows all sessions at a glance**, whatever app you're in:

  ```
  ✋2 ✅1 ⚙️2 🕸1                       ← always visible in the menu bar
  ───────────────────────────────────
  ✋ 12m  docs     · update API reference
  ⛔      infra    · nightly backup job
  ✅ 20m  web-app  · fix login redirect
  ⚙️      api      · flaky reconnect test
  ```

  ✋ needs you · ⛔ blocked · ✅ done · ⚙️ working · 💤 idle · orange = nobody looked for 15+ minutes

## Install (about a minute)

Open the **Terminal** app, paste this line, and press Enter:

```bash
curl -fsSL https://raw.githubusercontent.com/Nomad06/claude-watchkeeper/main/install.sh | bash
```

The installer:

1. checks that Claude Code is installed,
2. adds the watchkeeper plugin to Claude Code,
3. installs [SwiftBar](https://swiftbar.app), a free open-source menu-bar app, if you don't have it (it asks first),
4. adds the watchkeeper item to your menu bar.

New Claude Code sessions report right away. Sessions that were already open join after you restart them (or resume them with `claude -r`).

**You need:** a Mac and [Claude Code](https://claude.com/claude-code). If the menu bar says Claude Code is too old, run `claude update`.
On Linux the status lines work, but the menu bar is macOS-only.

<details>
<summary>Prefer installing from inside Claude Code?</summary>

Type these two commands in Claude Code. This adds the status lines only, without the menu bar:

```
/plugin marketplace add Nomad06/claude-watchkeeper
/plugin install watchkeeper@claude-watchkeeper
```
</details>

## Uninstall

```bash
curl -fsSL https://raw.githubusercontent.com/Nomad06/claude-watchkeeper/main/install.sh | bash -s -- --uninstall
```

Add `--purge` at the end to also delete the saved session data. SwiftBar stays installed; drag it from Applications to the Trash if you don't use it for anything else.
To switch watchkeeper off without uninstalling, use `/plugin` inside Claude Code.

## Privacy

- **Everything stays on your computer.** No account, no server, no analytics. After installing, watchkeeper makes no network requests at all.
- It keeps one small file per session in `~/.claude/watchkeeper/sessions/`: the mission, state and next step from the status line, the session's folder and transcript paths, timestamps, and the first 60 characters of your first prompt. Files older than 7 days are deleted automatically.
- The menu shows what your sessions are about. Keep that in mind when sharing your screen.
- The installer downloads only from official sources: this repository, SwiftBar (via Homebrew, or its official GitHub release, checked against GitHub's SHA-256 checksum when one is published) and, only if your Mac has no `jq`, the official jq release, checked against its published SHA-256 checksum.

## Settings

Optional. Create the file `~/.claude/watchkeeper/config` with any of these lines:

```
stale_minutes=30     # mark a session orange after this many idle minutes (default 15)
enforce_footer=1     # if Claude forgets the status line, ask it once to add it
```

## FAQ

**I don't see anything in the menu bar.**
On MacBooks with a notch, extra icons can hide behind it: quit a few menu-bar apps or use a menu-bar manager. Also check that SwiftBar is running (open it from Applications).

**It's gone after a restart.**
Click the SwiftBar icon → Preferences → turn on *Launch at Login*.

**Will the status line break my scripts that use `claude -p`?**
No. Non-interactive runs (`claude -p` and the SDK) don't get the status line.

**Does it cost tokens?**
About 25 output tokens per reply for the status line. Watchkeeper makes no extra model calls.

**A session shows ✋ but I don't see a question.**
It may be waiting on a permission prompt; the menu says `permission?` in that case.

## How it works

```
Claude Code hooks ─────────┐
(session start, prompt,    │
 permission prompt, stop)  ├──► ~/.claude/watchkeeper/sessions/<id>.json ──┐
Claude's status line ──────┘                                              ├──► menu bar (SwiftBar)
claude agents --json  (Claude Code's own list of live sessions) ──────────┘
```

- `scripts/watchkeeper.sh`: one hook script for all events. At session start it asks Claude to write the status line; at the end of each reply it reads it.
- `menubar/watchkeeper.30s.sh`: the SwiftBar plugin. It refreshes every 30 seconds. A session waiting on you (permission prompt, question or `blocked`) is always shown first.
- `install.sh`: the installer.

## Roadmap

- **Call forwarding:** a Slack message when a session has waited for you too long.
- **Logbook:** a short handoff note per session, so you can pick work up the next day.
- **Jump to session:** click a menu item to bring its terminal tab to the front.

Ideas and pull requests are welcome.

## Contributing

```bash
tests/run.sh    # no Claude Code or network needed
```

Shell scripts target the bash 3.2 that ships with macOS. CI runs ShellCheck and the tests on macOS and Linux.

## License

[MIT](LICENSE). Unofficial community project, not affiliated with or endorsed by Anthropic. "Claude" is a trademark of Anthropic.
