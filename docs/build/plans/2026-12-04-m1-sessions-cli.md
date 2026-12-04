# watchkeeper M1: Sessions, one-shot commands, release, installer

> **For implementers:** work task by task, in order. Each step is one action with a checkable result. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One merged list of Claude Code sessions in `wk-core` that gives the same results as today's SwiftBar menu, and the commands built on it: `status` (`--all`, `--json`, `--tmux`, `--prompt`), `next`, `sessions --json`, `config get|set|list` and `doctor`. Add a dry-run release of the four binaries, and an installer that downloads, verifies, links and removes the binary. Close the carry-overs from the M0 review.

**Architecture:**
- `wk-core` gains pure modules:
  - `proc`: child processes with a timeout
  - `transcript`: bounded reads of a transcript
  - `agents`: `claude agents --json`
  - `sessions`: merge, state rules, groups, order, stale
  - `problems` and `copy`: problem objects and the words surfaces share
  - `settings`: registry, validation, in-place edits
  - `doctor`: checks over an injected probe
  - `fmt` and `style`: ages, clean text, values from `tokens.json`
- The binary gains:
  - `status_cmd.rs`: `status`, `next`, `sessions`, the status cache, and `load_list`, the one loader (config, `claude agents`, the list) that `status`, `next`, `sessions`, the cache refresh and `doctor` share
  - `render.rs`: pure text renderers
  - `config_cmd.rs`, `doctor_cmd.rs`
- No agent yet: each command reads the files and runs `claude agents` itself. Every input is passed in (`now`, the root folders, the agents result), so tests drive the commands with fixtures, `WATCHKEEPER_NOW` and a fake `claude`.

Crate layout after M1:

```
crates/wk-core/src/        paths config footer hook terminal events                          (M0)
                           proc transcript agents sessions problems copy settings doctor fmt style   (M1)
crates/watchkeeper/src/    main hook_cmd footer_rule.txt                                     (M0)
                           status_cmd render config_cmd doctor_cmd                           (M1)
crates/watchkeeper/tests/  hook_cli.rs (M0); cli.rs sessions_cli.rs status_cli.rs config_cli.rs doctor_cli.rs common/ (M1)
tests/fixtures/design/     the tui/08 sample data and the expected outputs
tests/install.sh           installer tests (temp HOME, file:// release)
.github/workflows/release.yml   dry run
```

**Tech Stack:**
- Rust stable (2021 edition) with `serde_json` (`preserve_order`) and `libc`. No new crates: no `chrono`, `sha2`, `unicode-width` or argument parser.
- Bash 3.2 for scripts and tests.
- GitHub Actions for CI and the release dry run.

**Spec:**
- `docs/build/IMPLEMENTATION.md` §4 M1, and `docs/build/plans/2026-12-04-native-plan.md` Part B M1 and Part A items 4, 7 and 8
- `docs/build/spec/states-and-data.md` §1, §2, §4; `docs/build/spec/settings.md`
- Designs:
  - `docs/design/tui/08-small-terminals.html`: the shell and tmux panes
  - `docs/design/tui/07-settings.html`: the settings list and the doctor box
  - `docs/design/menubar/m5-edge-states.html`: "Needs fixing"
  - `docs/design/tokens.json`
- Parity references:
  - `menubar/watchkeeper.30s.sh`
  - `scripts/lib.sh` (`conf`, `conf_set`)
  - `install.sh`, `tests/run.sh`
- `CLAUDE.md`

Branch `m1-sessions-cli` is stacked on `m0-rust-core`, and the PR is based on `m0-rust-core`. PR title: "M1: sessions and commands".

## Global Constraints

- **Hard lines:**
  - **The release workflow is a dry run.** It builds the 4 targets and `SHA256SUMS` as workflow artifacts, with `permissions: contents: read`. No tag, no GitHub release, no publishing.
  - **Installer tests use a temp `HOME` and `WATCHKEEPER_DIR` only,** with a `file://` release and a fake `curl` that refuses every other URL. Fake `pkill`, `security`, `open`, `defaults` and `pgrep` keep them away from the real Keychain and running timers. They never touch the real `~/.claude`.
  - **Every test that lists sessions uses a fake `claude`,** on `PATH` or through `WATCHKEEPER_CLAUDE`, that answers `claude agents --json` from a fixture. No test calls the network or real Claude Code.
  - **Nothing sends input into a session.** `next` prints the session; jumping comes in M3.
- **Dependencies:** `serde_json` and `libc` only. Checksums are computed in bash with `shasum -a 256` or `sha256sum`, as for jq.
- **Budgets,** checked by `tests/perf.sh`:
  - hook `Stop`, and hook `PostToolUse` on its fast path: p50 ≤ 10 ms, max RSS ≤ 5 MiB
  - hook `SessionStart`: reported, no limit
  - `status --tmux` with a warm cache: p50 ≤ 50 ms
  - each release binary: ≤ 8 MiB (8388608 bytes), stripped
- **Exit codes:**
  - The binary never exits 2, which Claude Code reads from a hook as "blocking".
  - `hook` always exits 0.
  - Every other command exits 0 on success and 1 on any error, including an unknown command or flag.
  - The exception: `status --tmux` and `status --prompt` print nothing and exit 0 on every runtime problem (no cache, a bad cache, a refresh that can't start), so they never break a prompt or a status bar. A usage error (an unknown flag, `--prompt=<unknown>`) still exits 1.
- **Compatibility (rule 6):**
  - New JSON fields are optional. The hook's session files don't change in M1.
  - Config stays `key=value`. `config set` accepts every value the bash scripts read today (`macos`, `notify_repeat` in any order, `0` minutes) and refuses any value they would misread.
  - Old installs keep working: no binary → bash hooks; no agent → `dispatch.sh` timers; the menu stays SwiftBar; jq stays.
  - Uninstall without `--purge` keeps `sessions/`, `logbook/`, `events/`, `config` and `bin/jq`.
- **Privacy:**
  - `last_reply`, `question` and `permission` are read from the transcript when a command runs, and go to stdout only. Nothing under `~/.claude/watchkeeper/` stores them; the status cache holds counts.
  - The Slack secret is checked for existence, never read.
- **Words:**
  - "needs you" in prose; `needs-you` only as a JSON value
  - the folder name, never the full path, in text output
  - durations `12m`, `1h 5m`, `2h`, never `1h05` (Part A item 7)
- **Sample data:** the tui/08 names, missions and ages live only in `tests/fixtures/design/`.
- **Token values:** glyphs and colors come from `tokens.json` through `wk-core::style`. It is a hand-written table that a test compares with `tokens.json`; generated code replaces it in M4 and M6.
- **Test hooks:** `WATCHKEEPER_NOW` (epoch seconds) sets the clock for every command except `hook`, as in `scripts/lib.sh`. The hook keeps the system clock, like `scripts/watchkeeper.sh`. `WATCHKEEPER_STALE_MIN` overrides `stale_minutes` (a non-empty value that isn't all digits means 15), and `WATCHKEEPER_CLAUDE` names the `claude` to run, both as in the menu script (lines 17 and 21-22).

## Review Focus

1. **Claude Code missing, failing, hanging or changing shape.** `status`, `sessions` and `doctor` show the needs-fixing problem from `m5` with its fix. They still list every session file that isn't `ended`, and they return within the 10 s timeout. *Tests:* Task 4 `agents_shape_change`, `agents_fetch_errors` and `fallback_when_claude_fails`; Task 6 `status_shows_problem_and_files`; Task 9 `claude_missing_and_bad_shape`.
2. **Drift from the SwiftBar menu.** On two fixtures, the list has the same groups, states, stale flags, `since`, mission fallback and title counts as `menubar/watchkeeper.30s.sh`. *Test:* Task 5, the parity section of `tests/run.sh`.
3. **Text escaping its place:**
   - control or escape characters in a mission, next step, folder or name reach the terminal
   - tmux style codes reach the status bar
   - transcript text lands in a watchkeeper file
   
   *Tests:* Task 6 `hostile_text_is_cleaned`; Task 7 `tmux_prints_counts_only` and `cache_holds_counts_only`; Task 5 `sessions_json_stores_no_transcript_text`.
4. **Config writes that the bash reader misreads, or that lose part of the user's file.**
   - Refused: spaces, `#`, quotes, a newline, `22:30-08:00`, `both`.
   - Accepted: every value the bash scripts read today, such as `macos`, `90,30` and `0`.
   - Kept: comments, order, unknown keys, duplicate lines, CRLF line ends (when appending and when rewriting in place).
   
   *Tests:* Task 8 `set_*`, and the `conf` parity cases in `tests/run.sh`.
5. **A stale or unverified binary takes over the hook,** after:
   - a checksum mismatch
   - a failed download
   - a reinstall after an uninstall without `--purge`
   - an install where `~/.local/bin/watchkeeper` is the user's own file
   
   *Test:* Task 11, `tests/install.sh`.

## Decisions made for you

These are rule 7 "ask first" items and gaps the designs leave open. The maintainer wasn't available, so each was decided conservatively, and each says what it costs if it is wrong. The PR lists them for confirmation.

1. **Order inside a group follows the spec** (Part A item 4): longest wait first. So:
   - The done group lists `site` (1h 5m) before `web-app` (20m), and row 4 of the default `status` is `site`, where `tui/08` shows `web-app`.
   - The age column is 6 wide, because of `~1h 5m`.
   
   The golden differs from the template in those two points, and the PR shows both. *If wrong:* change one sort key and regenerate three goldens.
2. **Default `status` rows:** every needs-you and blocked session, then the next sessions in order up to 4 rows. The rest are counted in `… N more · watchkeeper status --all`. *If wrong:* change one constant.
3. **When `claude agents` fails, the list falls back to the session files that aren't `ended`,** plus the needs-fixing problem. The bash menu shows only the problem, but Review Focus 4 of the native plan asks that no session is lost. The timeout is 10 s. *If wrong:* after a crash of Claude Code, a ghost row stays until the hook's 7-day prune.
4. **`--tmux` and `--prompt` never block:**
   - A fresh cache (less than 10 s old) is printed.
   - A stale cache is printed, and one detached background run refreshes it (lock file).
   - No cache prints nothing.
   - The cache holds counts only.
   - `--prompt` writes zsh escapes (`%F{n}…%f`), as drawn. `--prompt=bash` wraps ANSI codes in `\001`/`\002`. `--prompt=plain` and `NO_COLOR` print plain text.
   - Neither prints a clock: the `│ 14:32` in the tmux pane is tmux's own.
   
   *If wrong:* the first prompt after a reboot shows no counts for about a second.
5. **`next` prints the session only** (`→ infra · nightly backup job — waited 41m`), without the "switching to tmux …" line: jumping is M3 and must not be faked. With nothing waiting it prints `Nothing needs you right now.` and exits 0.
6. **`config` covers the 12 keys of `settings.md` §1.** The 7 new keys arrive with their milestones.
   - Values must match `[A-Za-z0-9:,+._-]*` and the key's rule.
   - The rules accept every value the bash scripts read today (rule 6 wins over a tidier set): `macos` in `notify`, `notify_repeat` in any order and with repeats, `0` minutes, an empty value (the default).
   - `both` stays refused: no script reads it (`notify=both` sends nothing today). So the `notify` description reads `desktop, slack, desktop,slack or none`, where `tui/07` says `desktop, slack, both, or none`.
   - `quiet_hours` accepts `22:00-08:00` but stores `22-8`, and refuses minutes other than `:00`, because `dispatch.sh` reads whole hours only.
   - A set rewrites the key's last line in place, keeping its comment, or appends a line.
   
   *If wrong:* users can't pre-set M2 keys until M2, and one description word differs from `tui/07`.
7. **`doctor` checks only what M1 can know:**
   - "Mac notifications" reports `on` or `off`; `allowed` can't be read from a command.
   - There is no "Slack didn't accept the last message" check: nothing records sends until M2.
   - The SwiftBar check runs only when SwiftBar is installed.
   - The Slack link is checked for existence only.
   - A "binary" check compares the binary's version with the plugin's.
   - The exit code is 1 when any check is an error.
   
   *If wrong:* `tui/07` differs in one detail word.
8. **The hook owns `events/` retention in M1.** At `SessionStart`, next to the session prune, it deletes the `events/YYYY-MM-DD.jsonl` files older than `logbook_days`, going by the date in the name.
   - Why M1: the hook is the only writer of events today.
   - Installs without the agent (Linux before M2, or anyone who skips the agent) would otherwise grow the folder forever.
   - The M2 agent calls the same `events::prune`.
   
   *If wrong:* move one call.
9. **Release assets:**
   - raw binaries `watchkeeper-darwin-arm64`, `-darwin-amd64`, `-linux-amd64`, `-linux-arm64`, plus `SHA256SUMS` (lines `<sha256>  <name>`)
   - Linux binaries are static musl builds
   - native runners: `macos-latest` for both macOS targets, `ubuntu-latest`, `ubuntu-24.04-arm`
   - the workflow runs on pull requests and by hand
   
   *If wrong:* rename the assets in two files.
10. **Installer:**
    - It downloads `v$WK_VERSION`, which is pinned in `install.sh`; CI checks it equals the crate and plugin versions.
    - It verifies the checksum, runs `--version`, then renames the file into `bin/`.
    - Any failure warns and continues with the bash hooks. Before that, it removes a `bin/watchkeeper` whose version isn't `$WK_VERSION`.
    - It makes the `~/.local/bin/watchkeeper` symlink only if that name is free or already points at ours.
    - Uninstall removes the binary and the link, and keeps jq and the data.
    - Uninstall uses the Keychain only when `WATCHKEEPER_SECRET_BACKEND` isn't `file` (the rule in `lib.sh`).
    - Until a release is published, every real install takes the warning path.
    
    *If wrong:* this is an install change: the maintainer approves it before merge (rule 7).
11. **Versions:** the crates take the plugin's version (`0.2.0`), so `--version`, the doctor check and the installer agree. The release that first ships binaries bumps all three. *If wrong:* one CI check.
12. **The SwiftBar script reads `WATCHKEEPER_NOW`** (one line, the `lib.sh` convention), so the parity test has a fixed clock. Its output doesn't otherwise change.

---

## Tasks

### Task 1: Data shapes in the spec; M3 prompt fix

**Files:**
- Modify: `docs/build/spec/states-and-data.md`:
  - §1: the order rule
  - §2: the file table
  - §4: the session list
  - new §7: problems, and doctor checks with their exact words
  - new §8: the logbook entry
- Modify: `docs/build/IMPLEMENTATION.md` §3: the `doctor` row points to spec §7.
- Modify: `docs/build/PROMPTS.md`: the M3 prompt.

- [ ] **Step 1:** In §1 "Groups and order", replace the line about order inside a group with:
  1. first by `tokens.json` → `states.order` (needs you before blocked)
  2. then longest wait first (oldest `since`), with an unknown `since` last
  3. then `sid`
  
  Add: "The menu script keeps `claude agents` order inside a group; this rule wins (native plan, Part A item 4)."
  
  Keep §1's group numbers 1–4: the JSON `group` field, the Rust code and all text use them. Add: "The menu script numbers its buckets 0–3 internally (`b0`–`b3`); that numbering stays inside the script."
- [ ] **Step 2:** Rewrite §4.
  - Replace the commented example with valid JSON. The Task 5 test parses the first ```` ```json ```` block under `## 4.`. It is a shape example: one object shows every field.
  - Keep this key order:

```json
{
  "sid": "7c2e91f0-4b1d-4e8a-9c3f-2d61b0a7e5c4",
  "short": "7c2e",
  "name": "docs",
  "folder": "docs",
  "cwd": "/Users/you/code/docs",
  "group": 1,
  "state": "needs-you",
  "reason": "question",
  "mission": "update API reference",
  "next": "approve the new endpoint table",
  "since": 1764847200,
  "stale": false,
  "muted": false,
  "started_at": 1764845400,
  "stamp": 1764847200,
  "logbook_due_at": 1764850800,
  "terminal": { "label": "iTerm2 · tab 3", "program": "iTerm.app", "tmux_pane": null },
  "capabilities": { "jump": null, "reply": false, "answer": false },
  "pings": {
    "sent": [ { "level": 1, "at": 1764847800, "channels": ["desktop", "slack"] } ],
    "next": { "level": 2, "due": 1764849000 },
    "steps": [
      { "level": 1, "minutes": 10, "due": 1764847800, "channels": ["desktop", "slack"], "sent_at": 1764847800 },
      { "level": 2, "minutes": 30, "due": 1764849000, "channels": ["desktop", "slack"] },
      { "level": 3, "minutes": 90, "due": 1764852600, "channels": ["desktop", "slack"] }
    ]
  },
  "permission": { "tool": "Bash", "input": "npm run migrate -- --env=staging", "always_rule": "Bash(npm run migrate:*)", "rule_file": ".claude/settings.local.json" },
  "last_reply": "I've regenerated the endpoint table …",
  "last_reply_at": 1764847195,
  "question": "Should I mark the old ones deprecated, or remove them from the reference?"
}
```

  Below it, add a field table (field · type · always present · source · milestone) with these rules:
  - **Always present:** `sid`, `short`, `name`, `folder`, `cwd`, `group`, `state`, `reason`, `mission`, `next`, `since`, `stale`, `muted`, `started_at`, `terminal`, `capabilities`.
    - `short`, `next`, `since`, `started_at` and `terminal` may be `null`.
  - **Optional** (absent until known, or until their milestone):
    - `stamp` (M1): the session file's `updated_at` while the session is in group 1
    - `logbook_due_at` and `pings` (M2)
    - `permission` (M1 fills `tool` and `input` from the transcript, only when `reason` is `permission`; `always_rule` and `rule_file` come in M9)
    - `last_reply`, `last_reply_at`, `question` (M1, from the transcript tail; filled by `sessions --json` and `status --json` only)
  - `group`: 1–4, the §1 numbering (1 needs you + blocked, 2 done, 3 idle, 4 working).
  - `reason`: `permission` when the session file says so; `question` for any other needs-you; `""` otherwise.
  - `name`, `cwd` and `folder` follow the menu script (lines 70-71) for a session `claude agents` lists:
    - `name`: the agent's `name`, else `"?"`
    - `cwd`: the agent's `cwd`, else `""`
    - `folder`: the last non-empty component of `cwd`, else `"?"`
    
    A session read from its file alone (the fallback when `claude agents` fails) takes `cwd` from the file, and its `name` is its folder.
  - `short`: the `claude agents` `id` when it matches `[A-Za-z0-9._-]+`, else `null`.
  - `terminal`: the session file's `terminal`, reduced to `label`, `program` and `tmux_pane` (each a string or `null`); `null` when the file has none. Other keys the hook stores (`tty`, terminal session ids) stay on disk. Later milestones may add optional keys.
  - `since`: the newer of:
    - the session file's `notified_at` when `reason` is `permission`, else its `turn_ended_at`
    - `~/.claude/sessions/<pid>.json` → `statusUpdatedAt` / 1000
  - `mission`, first that applies:
    1. the session file's `mission`, else its `mission_guess` (jq `//`)
    2. if that is empty, the transcript's first prompt
    3. else `name`
  - `stale`: `since` is known, `(now − since) / 60 ≥ stale_minutes`, and `group ≠ 4`.
  - `capabilities.jump`: the method name, or `null` (always `null` until M3). `reply` and `answer`: `false` until M9.
  - `last_reply`: the last assistant text, with footer lines removed, at most 2000 characters (cut at the start with `…`). `last_reply_at` is its time.
  - `question`: the last sentence ending in `?` of that text, outside code fences, at most 2 lines, clipped to 200 characters.
  - None of `last_reply`, `last_reply_at`, `question` or `permission` is ever stored.
  - Which command prints what:
    - `watchkeeper sessions --json` prints the array.
    - `watchkeeper status --json` prints `{"sessions": [...], "problems": [...]}`.
    - The M2 `snapshot` adds `signals`.
- [ ] **Step 3:** Add §7 "Problems and doctor checks".
  - `problems[]`: `{id, severity: error|warn|info, title, detail, fix_command?, action: copy|doctor|slack_setup}`. The M1 problems:

    | id | severity | title | detail | fix_command | action |
    |----|----------|-------|--------|-------------|--------|
    | `claude_missing` | error | Claude Code not found | Install it, then run the watchkeeper installer again. | — | doctor |
    | `claude_cannot_list` | error | Claude Code can't list sessions | Update Claude Code, then open this menu again. | `claude update` | copy |
    | `sessions_before_install` | info | {n} sessions started before install (`1 session …` for one) | They show up fully after a restart, or resume them with claude -r. | — | doctor |

  - `doctor`: `{checked_at, checks: [{id, ok, level: ok|info|warn|error, title, detail, fix_command?}]}`. `ok` is `level == "ok"`.
  - The checks, in order, with their exact words (Task 9 implements them; `copy.rs` holds the words):

    | id | runs when | ok: title · detail | otherwise |
    |----|-----------|--------------------|-----------|
    | `claude` | always | `Claude Code lists sessions` · `claude agents` | error `Claude Code not found` · `Install it, then run the watchkeeper installer again.`; error `Claude Code can't list sessions` · `Update Claude Code, then run the checks again.`, fix `claude update` |
    | `jq` | always | `jq` · the path found: `PATH`, `/usr/bin/jq`, `/opt/homebrew/bin/jq`, `/usr/local/bin/jq`, `{root}/bin/jq` (as `find_jq` in `install.sh`) | error `jq is missing` · `Run the watchkeeper installer again.` |
    | `plugin` | always | `plugin watchkeeper {version}` · `{n} hooks` | error `watchkeeper plugin not found` · `Run the watchkeeper installer again.` |
    | `binary` | always | `watchkeeper {version}` · `hooks run in the binary` when `{root}/bin/watchkeeper` is an executable file, else `hooks run in bash` | warn `watchkeeper {version} doesn't match the plugin {plugin version}` · `Run the watchkeeper installer again.` (no compare without the plugin) |
    | `menu_bar` | macOS, and `/Applications/SwiftBar.app` or `{home}/Applications/SwiftBar.app` exists | `menu bar` · `SwiftBar is running` (`/usr/bin/pgrep -x SwiftBar` exits 0) | warn `menu bar` · `SwiftBar is not running. Open it from Applications.` |
    | `desktop` | always | macOS `Mac notifications` · `on`; Linux `Desktop notifications` · `on` | info, same title · `off` when `notify` has no `desktop` (`macos` counts as `desktop`); Linux warn `Desktop notifications` · `notify-send is missing` |
    | `slack` | `notify` has `slack` | `Slack link` · `in Keychain`, or `in a secret file` | error `Slack link is missing` · `Run the installer with --notifications to connect it again.`; warn `Slack link` · `the secret file can be read by others`, fix `chmod 600 {path}` |
    | `before_install` | the `sessions_before_install` problem is in the list | — | info `{n} sessions started before install` (`1 session …`) · `They show up fully after a restart, or resume them with claude -r.` |

  - The `before_install` check and the `sessions_before_install` problem use the same detail. The `claude` check's detail differs from the `claude_cannot_list` problem's on purpose: the menu says "open this menu again", `doctor` says "run the checks again".
  - In `IMPLEMENTATION.md` §3, the `doctor` response becomes `{checked_at, checks: [...]}` (spec §7).
- [ ] **Step 4:** Add §8 "Logbook entry": `{sid, folder, cwd, mission, state, reason, started_at, ended_at, resume_cmd, summary?: {goal, done, next, blocked}, summary_model?}`.
  - `summary_model` is "Haiku" today, hard-coded in `logbook.sh`.
  - Written by `logbook.sh` today, and by the agent from M2.
  
  In the §2 table:
  - The `events/` row says it is kept `logbook_days`, pruned by the hook at `SessionStart` (M1).
  - Add a row for `state/status.cache`: counts for `status --tmux` and `--prompt` (M1).
  - Add a row for `bin/watchkeeper`: the binary, owned by `install.sh` (M1).
- [ ] **Step 5:** In `PROMPTS.md` M3, replace "Wire the SwiftBar plugin's session items to `watchkeeper jump`." with: "`watchkeeper jump <sid|folder>` and `next`, and the agent's `jump` and `open_in_new_tab` ops. The SwiftBar plugin doesn't change: it goes away at M4."
- [ ] **Step 6:** Check.
  - `awk '/^## 4\./{f=1} f&&/^```json/{p=1;next} p&&/^```/{exit} p' docs/build/spec/states-and-data.md | jq -e 'type == "object"'` prints `true`.
  - `grep -n "SwiftBar plugin's session items" docs/build/PROMPTS.md` prints nothing.
- [ ] **Step 7:** Commit: `docs: session list, problems and doctor shapes for M1`.

### Task 2: M0 carry-overs: exit codes, bounded child processes, events retention, reader tests

**Files:**
- Create:
  - `crates/wk-core/src/proc.rs`
  - `crates/watchkeeper/tests/cli.rs`
- Modify:
  - `crates/watchkeeper/src/main.rs`, `crates/watchkeeper/src/hook_cmd.rs`
  - `crates/wk-core/src/{lib,paths,config,events}.rs`
  - `crates/watchkeeper/tests/hook_cli.rs`
  - both `Cargo.toml`s: version `0.2.0`, and `Cargo.lock` with them (`--locked` builds need it)
  - `CHANGELOG.md`

**Interfaces:**
- Produces:
  - `paths::root_from(env: &dyn Fn(&str) -> Option<OsString>) -> PathBuf`. `paths::root()` calls it with the process environment.
  - `paths::claude_home_from(env: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf>`: `$HOME/.claude`, or `None` when `HOME` is unset or empty. `paths::claude_home()` is the same with the process environment.
  - `wk_core::now_from(env: &dyn Fn(&str) -> Option<String>) -> i64`: `WATCHKEEPER_NOW` when it is non-empty and all digits, else the system clock. `wk_core::now()` calls it with the process environment. Every command uses it except `hook`, which keeps the system clock (as `scripts/watchkeeper.sh` does).
  - `proc::run(program: &str, args: &[&str], timeout: Duration) -> Result<Vec<u8>, RunError>`, with `pub enum RunError { NotFound, Failed, TimedOut }`:
    - stdin and stderr go to null; stdout is captured.
    - The child runs in its own process group. On timeout, it kills the group (`kill(-pid, SIGKILL)`), reaps the child and joins the reader.
    - stdout is read on a helper thread, so a full pipe can't stall the child, and capped at 4 MiB.
    - Only exit 0 is `Ok`.
  - `events::prune(root: &Path, now: i64, keep_days: u64) -> usize`:
    - Removes `events/YYYY-MM-DD.jsonl` files whose date is before the local date of `now − keep_days·86400`.
    - Leaves other names alone.
    - Returns how many it removed.
  - The CLI:
    - `watchkeeper --version` prints `watchkeeper 0.2.0` and a newline.
    - `help`, `-h` and `--help` print usage on stdout and exit 0.
    - A missing or unknown command prints usage on stderr and exits 1.

- [ ] **Step 1: Write the failing tests:**
  - `cli.rs`:
    - `bad_invocations_exit_1`: for args `[]` and `["bogus"]`, the exit code is 1, stderr starts with `usage: watchkeeper` and stdout is empty. Later tasks add rows.
    - `version_matches_plugin`: stdout equals `watchkeeper {v}\n`, where `v` is read from `.claude-plugin/plugin.json`.
    - `hook_stays_stable` (a regression test: it passes today and must keep passing): `hook` and `hook Bogus` with empty stdin both exit 0 and print nothing.
  - `lib.rs` `now_reads_digits_only`: `now_from` with `WATCHKEEPER_NOW=1764847920` gives 1764847920; with `""`, `"-5"`, `"12x"` or unset, it is within 5 s of `SystemTime::now()`.
  - `paths.rs`:
    - `root_prefers_dir_then_home`:
      - `{WATCHKEEPER_DIR=/x}` → `/x`
      - `{WATCHKEEPER_DIR="", HOME=/h}` → `/h/.claude/watchkeeper`
      - `{}` → `.claude/watchkeeper` (the hook refuses this case itself)
    - `claude_home_needs_home`: `{HOME=/h}` → `Some("/h/.claude")`; `{}` and `{HOME=""}` → `None`.
  - `config.rs`:
    - `missing_file_is_empty` (a regression test, like `hook_stays_stable`): `Config::load` on an empty temp dir gives `get("notify") == None` and `num("stale_minutes", 15) == 15`.
    - `tabs_like_bash`: `Config::parse("a=x\t# c\nb=x\ty\n\tc\t=\tz\nf=1\t\n")` gives `a == "x"`, `b == "x\ty"`, `c == "z"` and `f == "1\t"`. These values were measured with `conf` from `scripts/lib.sh`; today `a` comes out as `"x\t"`.
  - `proc.rs`:
    - `times_out_with_grandchild`: `/bin/sh -c "sleep 5; true"` with 200 ms gives `TimedOut` in under 1 s.
    - `not_found`: a program that doesn't exist gives `NotFound`.
    - `failed`: `/bin/sh -c "exit 3"` gives `Failed`.
    - `big_output_does_not_stall`: `/bin/sh -c "yes | head -c 300000"` gives `Ok` with 300000 bytes.
  - `events.rs` `prune_by_name`, with `keep_days` 30:
    - removed: the file for `now − 31` days
    - kept: the files for `now − 29` days and for `now`, `notes.txt` and `2026-1-1.jsonl`
    - the return value is 1
  - `hook_cli.rs`:
    - `session_start_prunes_events`: with config `logbook_days=30` and an events file 40 days old, the file is gone after `SessionStart`.
    - `tmux_label_times_out`: with `TMUX` and `TMUX_PANE=%1` set and a fake `tmux` on `PATH` that runs `sleep 5`, `SessionStart` exits within 1.5 s, and `terminal.label` doesn't start with `tmux`.
    - `ps_is_not_taken_from_path`: a fake `ps` on `PATH` that touches a marker file; after `SessionStart` the marker doesn't exist.
- [ ] **Step 2:** Run `cargo test`. Expected: FAIL (the two regression tests pass).
- [ ] **Step 3:** Implement.
  - `main.rs`: exit 1 where it exits 2 today.
  - The version bump: run `cargo build` so `Cargo.lock` takes `0.2.0`, and commit the lock file with it.
  - `config.rs`: when a `#` cuts the value, also drop the whitespace before it (bash runs `sed 's/[[:space:]]*#.*$//'`). Without a `#`, trailing tabs stay.
  - `hook_cmd.rs`:
    - `find_tty` uses `proc::run("/bin/ps", …, 250 ms)`, then `/usr/bin/ps` on `NotFound`.
    - The tmux label uses `proc::run("tmux", …, 250 ms)`.
    - Delete `run_capture`.
    - `SessionStart` calls `events::prune(&root, now, Config::load(&root).num("logbook_days", 30))` right after `prune_old`. `now` is the hook's own system clock, not `wk_core::now()`.
- [ ] **Step 4:** Run `cargo test`, then `cargo clippy --all-targets -- -D warnings`, then `cargo build --release && WATCHKEEPER_BIN=$PWD/target/release/watchkeeper bash tests/run.sh`. Expected: PASS, 0 failures.
- [ ] **Step 5:** CHANGELOG (Unreleased): `watchkeeper --version`; usage errors exit 1; the events log is kept `logbook_days` days.
- [ ] **Step 6:** Commit: `fix: exit 1 on usage errors; bounded ps and tmux calls; events retention`.

### Task 3: Transcript reader

**Files:** Create `crates/wk-core/src/transcript.rs`. Modify `crates/wk-core/src/lib.rs` (`pub mod transcript;`).

**Interfaces:**
- Consumes: `footer::clip`, `hook::safe_sid`.
- Produces:
  - `pub const TAIL_BYTES: u64 = 262_144;` and `pub const HEAD_LINES: usize = 400;`
  - `#[derive(Debug, Clone, PartialEq, Default)] pub struct Tail { pub last_reply: Option<String>, pub last_reply_at: Option<i64>, pub question: Option<String>, pub pending_tool: Option<PendingTool> }`
  - `#[derive(Debug, Clone, PartialEq)] pub struct PendingTool { pub tool: String, pub input: String }`
  - `pub fn read_tail(path: &Path) -> Tail`, built on `pub fn read_tail_from<R: Read + Seek>(r: R) -> Tail`. Any error gives `Tail::default()`.
  - `pub fn first_prompt(path: &Path) -> Option<String>`
  - `pub fn locate(claude_home: &Path, sid: &str, recorded: Option<&str>) -> Option<PathBuf>`
  - `pub fn question_of(text: &str) -> Option<String>`
  - `pub fn parse_rfc3339(s: &str) -> Option<i64>`

Rules:
- **`read_tail`:**
  - Seek to `len − TAIL_BYTES`, or 0. When it didn't start at 0, drop everything up to the first `\n`.
  - Parse each line as JSON, skipping lines that don't parse.
  - **`last_reply`:** the text of the last `type: "assistant"` entry that has text: `message.content` as a string, or its `type: "text"` blocks joined with `\n`.
    - Remove footer lines: a line that, trimmed, is only `⟦…⟧` groups and spaces.
    - Trim. Over 2000 characters, keep the last 1999 and put `…` in front.
  - **`last_reply_at`:** `parse_rfc3339` of that entry's `timestamp`.
  - **`question`:** `question_of` that text, before clipping.
  - **`pending_tool`:** the last `tool_use` block in an assistant entry whose `id` has no later `tool_result` block with that `tool_use_id`.
    - `tool` is its `name`.
    - `input` is the first string among `input.command`, `input.file_path`, `input.url` and `input.pattern`, else `""`. Collapse whitespace and clip to 80.
- **`first_prompt`** (the same rules as `first_prompt` in the menu script):
  - Read at most `HEAD_LINES` lines and `TAIL_BYTES` bytes from the start of the file.
  - Take the first entry with `type: "user"` where `isMeta` isn't true, using `message.content` as a string, or its first text block.
  - Skip it when it starts, after whitespace, with `<`, `[` or `Caveat:`.
  - Collapse whitespace, require more than 1 character, and clip to 60 (`footer::clip`).
  - The first prompt is in the head of the transcript, never in the tail, so this is a separate bounded read.
- **`locate`:**
  - `recorded` (the session file's `transcript_path`, which the hook stores), when it is a regular file.
  - Else the first match, sorted, of `claude_home/projects/*/<sid>.jsonl`.
  - `None` when `safe_sid(sid)` is false.
- **`question_of`:**
  - Drop fenced code blocks and footer lines.
  - Take the last `?`. Its sentence starts after the nearest earlier `.`, `!` or `?` followed by whitespace, or after a blank line.
  - Keep at most the sentence's last 2 lines, collapse whitespace, and clip to 200.
  - `None` without a `?`.
- **`parse_rfc3339`:** `YYYY-MM-DDTHH:MM:SS[.fraction](Z|±HH:MM)` → epoch seconds (days-from-civil arithmetic, no crate). Anything else → `None`.

- [ ] **Step 1: Write the failing tests** (files in a temp dir):
  - `tail_reads_last_reply_and_question`: an assistant entry with the text `"I've regenerated the endpoint table.\n\nShould I mark the old ones deprecated, or remove them from the reference?\n⟦mission: update API reference⟧ ⟦state: needs-you⟧ ⟦next: approve the new endpoint table⟧"` and the timestamp `"2026-12-04T14:20:00.000Z"`.
    - `last_reply` ends with `reference?` and has no `⟦`.
    - `last_reply_at == Some(1796394000)`.
    - `question == Some("Should I mark the old ones deprecated, or remove them from the reference?")`.
  - `pending_tool_without_result`:
    - An assistant `tool_use` with id `t1`, name `Bash` and input `{command: "npm run migrate"}` gives `Some(PendingTool { tool: "Bash", input: "npm run migrate" })`.
    - With a later user `tool_result` for `t1`, it gives `None`.
  - `tail_reads_at_most_256k`: `read_tail_from` over a reader that panics past `TAIL_BYTES + 1` bytes, with 50 MB of filler lines and a final assistant line, returns that line's text. A line cut at the seek point is skipped without a panic.
  - `first_prompt_like_menu`: a meta `/clear` entry, then the Greek prompt from `tests/run.sh:125`, gives `"Διόρθωσε το τεστ επανασύνδεσης στο api, αποτυγχάνει κάθε δε…"`.
  - `question_rules`:
    - no `?` → `None`
    - a `?` only inside a code fence → `None`
    - `"Done. Want A? Or B?"` → `"Or B?"`
    - a question over three lines keeps its last 2 lines
  - `rfc3339`:
    - `"1970-01-01T00:00:00Z"` → 0
    - `"2026-12-04T14:20:00.123+01:00"` → 1796390400
    - `"yesterday"` → `None`
- [ ] **Step 2:** Run `cargo test -p wk-core transcript`. Expected: FAIL.
- [ ] **Step 3:** Implement per the rules above.
- [ ] **Step 4:** Run `cargo test -p wk-core transcript`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(core): bounded transcript reader`.

### Task 4: Session list core (port of `menubar/watchkeeper.30s.sh:54-128`)

**Files:** Create `crates/wk-core/src/agents.rs`, `crates/wk-core/src/problems.rs`, `crates/wk-core/src/copy.rs`, `crates/wk-core/src/sessions.rs`. Modify `crates/wk-core/src/lib.rs` (the four `pub mod` lines).

**Interfaces:**
- Consumes:
  - `proc::{run, RunError}`
  - `transcript::{locate, read_tail, first_prompt, Tail}`
  - `config::Config`
  - `hook::safe_sid`
  - `paths::mute_path`
- Produces:
  - `Agent` and `Problem` derive `Clone` and `Debug`: `doctor` (Task 9) passes one fetch result to both `sessions::build` and `doctor::checks`.
  - **`agents`:**
    - `pub struct Agent { pub sid: String, pub pid: Option<u32>, pub name: Option<String>, pub cwd: Option<String>, pub short: Option<String>, pub status: String }`
    - `agents::parse(json: &[u8]) -> Result<Vec<Agent>, Problem>`
    - `agents::fetch(claude: &str, timeout: Duration) -> Result<Vec<Agent>, Problem>`
    - `agents::TIMEOUT: Duration = 10 s`
    - `agents::claude_program(env: &dyn Fn(&str) -> Option<String>) -> String`: `WATCHKEEPER_CLAUDE`, else `"claude"`
  - **`problems`:**
    - `#[derive(Debug, Clone, Copy, PartialEq, Eq)]` on `pub enum Severity { Error, Warn, Info }` and `pub enum Action { Copy, Doctor, SlackSetup }`
    - `pub struct Problem { pub id: &'static str, pub severity: Severity, pub title: String, pub detail: String, pub fix_command: Option<String>, pub action: Action }`
    - `Problem::to_json(&self) -> Value`, in the spec §7 key order
    - `problems::claude_missing()`, `problems::claude_cannot_list()`, `problems::before_install(n: usize)`
  - **`copy`:** `&'static str` constants for every user-facing string in spec §7. Here the problem words, among them `copy::BEFORE_INSTALL_DETAIL` (`They show up fully after a restart, or resume them with claude -r.`), which the `before_install` doctor check reuses. Task 9 adds the doctor words.
  - **`sessions`:**
    - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum State { NeedsYou, Blocked, Done, Idle, Working }`, with:
      - `word(self) -> &'static str`: `needs-you`, `blocked`, `done`, `idle`, `working`
      - `order(self) -> u8`: the index in `tokens.json` → `states.order`
      - `group(self) -> u8`: 1, 1, 2, 3, 4 (spec §1; the menu script's internal buckets are 0–3)
    - `sessions::classify(file_state: &str, agent_status: &str, raw_stale: bool) -> State`
    - `pub struct Inputs<'a> { pub root: &'a Path, pub claude_home: Option<&'a Path>, pub now: i64, pub stale_minutes: u64, pub read_tail: bool }`
    - `#[derive(Debug, Clone, PartialEq, Default)] pub struct Terminal { pub label: Option<String>, pub program: Option<String>, pub tmux_pane: Option<String> }`
    - `#[derive(Debug, Clone)] pub struct Session { pub sid: String, pub short: Option<String>, pub name: String, pub folder: String, pub cwd: String, pub state: State, pub reason: &'static str, pub mission: String, pub next: Option<String>, pub since: Option<i64>, pub stale: bool, pub muted: bool, pub started_at: Option<i64>, pub stamp: Option<i64>, pub terminal: Option<Terminal>, pub has_file: bool, pub tail: Tail }`
    - `Session::to_json(&self) -> Value`:
      - spec §4 key order
      - `terminal` is `{"label", "program", "tmux_pane"}` (each a string or `null`), or `null`
      - `capabilities` is `{"jump": null, "reply": false, "answer": false}`
      - `permission` only when `reason == "permission"` and `tail.pending_tool` is set
      - `last_reply`, `last_reply_at` and `question` only when they are set
    - `#[derive(Debug, Clone)] pub struct List { pub sessions: Vec<Session>, pub problems: Vec<Problem> }`
    - `sessions::build(inp: &Inputs, agents: Result<Vec<Agent>, Problem>) -> List`
    - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)] pub struct Counts { pub needs_you: usize, pub blocked: usize, pub done: usize, pub idle: usize, pub working: usize, pub stale: usize }`, with `List::counts(&self) -> Counts`
    - `List::longest_wait(&self) -> Option<&Session>`: the session in group 1 with the oldest `since`
    - `sessions::stale_minutes(env: &dyn Fn(&str) -> Option<String>, cfg: &Config) -> u64`, as the menu (lines 21-22):
      - `WATCHKEEPER_STALE_MIN` when it is non-empty: its value when all digits, else 15
      - else `cfg.num("stale_minutes", 15)`

Rules:
- **`agents::parse`:**
  - The top level must be a JSON array, else `claude_cannot_list`.
  - An element is used only if it is an object with a non-empty string `sessionId`.
  - `status` is `status`, else `state`, else `"unknown"`.
  - `pid` is set only for an integer ≥ 1.
  - `short` is set only when `id` matches `[A-Za-z0-9._-]+`.
- **`agents::fetch`:** runs `proc::run(claude, &["agents", "--json"], timeout)`.
  - `NotFound` → `claude_missing`
  - `Failed` or `TimedOut` → `claude_cannot_list`
  - `Ok` → `parse`
- **`build` with `Ok(agents)`:**
  - One session per agent, from the session file `sessions/<sid>.json` when `safe_sid(sid)` and the file exists. No other path is ever read for an agent.
  - Add `before_install(n)` when `n ≥ 1` agents have no session file.
- **`build` with `Err(problem)`:**
  - `problems = [problem]`.
  - The sessions are every `sessions/*.json` (not the temp files `*.json.<pid>`) whose `state` isn't `ended`, with agent status `""`.
- **`classify`, first match wins:**
  1. file `needs-you` → NeedsYou
  2. agent `waiting` → NeedsYou
  3. file `blocked`, or agent `blocked` → Blocked
  4. agent `busy` → Working
  5. file `done` → Done
  6. file `working` → Idle when `raw_stale`, else Working
  7. anything else → Idle
  
  `raw_stale` is the menu's `stale` before the group is known: `since` is known and `(now − since) / 60 ≥ stale_minutes`. The `stale` field is `raw_stale` and group ≠ 4.
- **`since`, `mission`, `reason`, `stale`, `name`, `cwd`, `folder`, `short`, `terminal`:** as in spec §4 (Task 1).
  - `since` takes a JSON integer or a digits-only string, as the menu's check does; anything else is ignored.
  - `statusUpdatedAt` comes from `claude_home/sessions/<pid>.json`.
  - `name`, `cwd` and `folder` match the menu (lines 70-71): from the agent only, with `"?"` defaults. Only the file fallback uses the file's `cwd`.
- **Other fields:**
  - `muted`: the mute file exists.
  - `stamp`: the session file's `updated_at` when in group 1.
  - `started_at`: from the session file. `terminal`: the session file's, projected to `label`, `program` and `tmux_pane`.
- **Transcript reads:**
  - `recorded` for `transcript::locate` is the session file's `transcript_path`.
  - The first prompt is read only when the mission needs it.
  - `read_tail` runs only when `inp.read_tail` is set and `locate` finds the transcript.
- **Sort:** spec §1 (Task 1).

- [ ] **Step 1: Write the failing tests.** Each uses temp dirs, and the agents are passed in as data.
  - `classify_table`: the 7 rules, plus "busy with a needs-you file → NeedsYou" and "busy with a done file → Working".
  - `menu_fixture`: the fixture from `tests/run.sh:113-126`, with `now` fixed.
    - The counts give the menu title `✋2 ✅1 ⚙️2 🕸1`: `needs_you + blocked == 2`, `done == 1`, `working == 2`, `idle == 0`, `stale == 1`.
    - web-app has `since == now − 1200` and is stale.
    - api's mission is the clipped Greek first prompt.
    - infra has `short == Some("abcd1234")`.
  - `fallback_when_claude_fails`: `Err(claude_cannot_list())` with three session files (needs-you, done, ended) gives 2 sessions, and `problems[0].id == "claude_cannot_list"`.
  - `agents_shape_change`:
    - `parse(b"{\"sessions\":[]}")` and `parse(b"not json")` give `Err` with id `claude_cannot_list`.
    - `parse(b"[1, {\"name\":\"x\"}, {\"sessionId\":\"a\"}]")` gives one agent with status `"unknown"`.
  - `agents_fetch_errors`:
    - `fetch("/nonexistent/claude", …)` gives `claude_missing`.
    - A script that sleeps 30 s, with a 300 ms timeout, gives `claude_cannot_list` within 1 s.
    - A script that exits 1 gives `claude_cannot_list`.
  - `order_inside_groups`:
    - needs-you 3m, blocked 41m, needs-you 12m → `[12m, 3m, 41m]`
    - done 20m, done 65m → `[65m, 20m]`
    - an unknown `since` sorts last in its group
  - `since_takes_newer`:
    - `turn_ended_at = now − 600` and `statusUpdatedAt = (now − 60)·1000` give `now − 60`.
    - With `reason: permission`, `notified_at` is used instead of `turn_ended_at`.
    - `"12x"` is ignored.
  - `hostile_ids`:
    - Plant `<root>/x.json` with `state: needs-you` and the mission `PLANTED`. An agent with `sessionId "../x"` gives a session without that mission, and no panic.
    - `id "a b"` gives `short == None`.
  - `name_and_folder_like_menu`:
    - an agent with no `name` and no `cwd`, and no session file → `name == "?"`, `folder == "?"`, `cwd == ""`, `mission == "?"`
    - with `Err(claude_cannot_list())`, a session file with `cwd: "/w/proj"` → `folder == "proj"` and `name == "proj"`
  - `stale_minutes_env`, with config `stale_minutes=20`:
    - env `"30"` → 30
    - env `"abc"` → 15, as the menu
    - env `""` or unset → 20
    - no env, config `"1x"` → 15
- [ ] **Step 2:** Run `cargo test -p wk-core`. Expected: FAIL.
- [ ] **Step 3:** Implement per the rules above.
- [ ] **Step 4:** Run `cargo test -p wk-core && cargo clippy --all-targets -- -D warnings`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(core): merged session list`.

### Task 5: `watchkeeper sessions --json`, the design fixture, parity with the menu

**Files:**
- Create:
  - `crates/watchkeeper/src/status_cmd.rs`: `sessions` for now
  - `crates/watchkeeper/tests/common/mod.rs`, `crates/watchkeeper/tests/sessions_cli.rs`
  - `tests/fixtures/design/` (below)
- Modify:
  - `crates/watchkeeper/src/main.rs`, `crates/watchkeeper/tests/cli.rs`
  - `menubar/watchkeeper.30s.sh`: `now=${WATCHKEEPER_NOW:-$(date +%s)}`
  - `tests/run.sh`: a new parity section
  - `CHANGELOG.md`

**Interfaces:**
- Consumes: Task 4.
- Produces:
  - `status_cmd::load_list(read_tail: bool) -> Loaded`, the one loader. `status`, `next`, `sessions`, `status --refresh-cache` and `doctor` all call it; none repeats its steps.
    - `pub struct Loaded { pub now: i64, pub root: PathBuf, pub cfg: Config, pub agents: Result<Vec<Agent>, Problem>, pub list: List }`
    - Steps: `wk_core::now()`, `paths::root()`, `paths::claude_home()`, `Config::load`, `sessions::stale_minutes`, `agents::fetch(&agents::claude_program(…), agents::TIMEOUT)`, then `sessions::build` with a clone of the agents result.
  - `watchkeeper sessions [--json]`: prints the spec §4 array, with the transcript tail; the flag is optional. Any other argument is a usage error.
  - `common::fixture() -> Fixture` (test helper):
    - copies `tests/fixtures/design` into a temp dir
    - writes a fake `bin/claude`: `[ "$1 $2" = "agents --json" ] || exit 1; cat "$FAKE_AGENTS"`
    - `Fixture::cmd(args) -> std::process::Command` sets `PATH=<bin>:/usr/bin:/bin`, `HOME=<tmp>/home`, `WATCHKEEPER_DIR=<tmp>/wk`, `WATCHKEEPER_NOW`, `FAKE_AGENTS` and `TZ=UTC`, and removes `WATCHKEEPER_CLAUDE`, `NO_COLOR`, `CLICOLOR_FORCE` and `COLORTERM`

The design fixture is the tui/08 sample data, with `NOW = 1764847920`:
- `tests/fixtures/design/fixture.env`: `WATCHKEEPER_NOW=1764847920`
- `agents.json`: 8 entries. Each `cwd` is `/Users/you/code/<folder>` and each `id` is the first 4 characters of its `sessionId`.
- `wk/sessions/<sid>.json`: one file per session except mobile, with `session_id`, `cwd`, `state`, `reason` (billing), `mission`, `next`, `started_at`, `updated_at`, `turn_ended_at`, `notified_at` (billing) and `terminal` (`program`, `label`; infra's label is `tmux ops:1`). docs's `terminal` also has `tty` and `iterm_session`, which the output must leave out (spec §4).
- `wk/config`: `notify=desktop,slack`, `quiet_hours=22-8`, `logbook_summary=ai` (the tui/07 sample; Task 8 uses it).
- `home/.claude/sessions/<pid>.json` for api and mobile.
- `home/.claude/projects/<dir>/<sid>.jsonl` for:
  - docs: the Task 3 question text, `timestamp` `2025-12-04T11:19:55Z`
  - billing: a pending Bash `tool_use` running `npm run migrate`
  - mobile: the first prompt `offline sync queue`
- `expected/`: goldens, written by hand from the table below, not copied from output.

| folder | agent status | file state, reason | mission | next | since (age) |
|--------|--------------|--------------------|---------|------|-------------|
| docs (sid `7c2e91f0-4b1d-4e8a-9c3f-2d61b0a7e5c4`) | idle | needs-you | update API reference | approve the new endpoint table | `turn_ended_at` NOW−720 (12m) |
| billing | waiting | needs-you, permission | upgrade Stripe SDK | — | `notified_at` NOW−180 (3m) |
| infra (background, `"state":"blocked"`) | blocked | blocked | nightly backup job | needs S3 write access | NOW−2460 (41m) |
| web-app | idle | done | fix login redirect | — | NOW−1200 (20m) |
| site | idle | done | pricing page copy | — | NOW−3900 (1h 5m) |
| data-pipeline | idle | idle | null date parsing | — | NOW−2880 (48m) |
| api | busy | working (`turn_ended_at` NOW−1000) | flaky reconnect test | — | `statusUpdatedAt` NOW−360 (6m) |
| mobile | busy | no file (started before install) | first prompt: offline sync queue | — | `statusUpdatedAt` NOW−120 (2m) |

The counts are `▲2 ■1 ✓2 ○1 ●2 ~4`, as in tui/08's header.

- [ ] **Step 1: Write the fixture and `expected/sessions.json`.** The expected array is in spec order: docs, billing, infra, site, web-app, data-pipeline, api, mobile.
  - docs has `question`, `last_reply`, `last_reply_at: 1764847195` and `stamp: 1764847200`.
  - billing has `permission: {"tool": "Bash", "input": "npm run migrate"}`.
  - mobile has `started_at: null` and `terminal: null`.
  - Each `terminal` has exactly `label`, `program` and `tmux_pane`.
- [ ] **Step 2: Write the failing tests** in `sessions_cli.rs`:
  - `sessions_json_golden`: stdout equals `expected/sessions.json`, compared as pretty-printed strings, so key order counts too.
  - `sessions_json_matches_spec_example`:
    - Parse the first ```` ```json ```` block under `## 4.` of `docs/build/spec/states-and-data.md`.
    - For every output object, recursively, each key exists in the example with the same JSON type. A `null` on either side matches any type.
    - The always-present keys from Task 1 are all there.
    - The output's key order is a subsequence of the example's.
  - `sessions_json_stores_no_transcript_text`: after `sessions --json`, no file under `WATCHKEEPER_DIR` contains `deprecated` or `npm run migrate`.
  - `sessions_via_path_and_without_claude`:
    - With `WATCHKEEPER_CLAUDE` unset, the fake on `PATH` is used: 8 sessions.
    - With `WATCHKEEPER_CLAUDE=/nonexistent/claude`, the exit code is 0 and there are 7 sessions, from the files.
  - `cli.rs` `bad_invocations_exit_1` gains `sessions --bogus`.
- [ ] **Step 3:** Run `cargo test -p watchkeeper --test sessions_cli`. Expected: FAIL.
- [ ] **Step 4:** Implement:
  - `status_cmd::load_list` and `status_cmd::sessions(args: &[String]) -> i32`, which calls `load_list(true)`
  - `main.rs` dispatch
  - the menu script's `now` line
- [ ] **Step 5:** Run `cargo test`. Expected: PASS.
- [ ] **Step 6: Parity section in `tests/run.sh`,** after the menu section.
  - It runs only when `WATCHKEEPER_BIN` is set; otherwise it prints `skip: sessions parity needs WATCHKEEPER_BIN`.
  - A comment at its top names the deliberate differences it doesn't compare: in-group order (Decision 1), the age of `⏳` rows (step 3 below), the file fallback when `claude` fails (Decision 3), and `WATCHKEEPER_NOW` in the hook (Global Constraints).
  - It runs on two fixtures:
    - the menu fixture already built there (same `$H`, `$T/agents.json`, `m-*` files)
    - the design fixture, copied to `$T/design`, with `WATCHKEEPER_NOW` from `fixture.env`
  - **Title:**
    1. Run the menu, and `"$WATCHKEEPER_BIN" sessions --json` with the same `HOME`, `WATCHKEEPER_DIR`, `WATCHKEEPER_CLAUDE` and `WATCHKEEPER_NOW`.
    2. From the JSON, build the menu title with jq: `✋{group 1}` `✅{group 2}` `⚙️{group 4}` `💤{group 3}` `🕸{stale}`, leaving out zero parts.
    3. Compare it with `menu | head -1`.
    
    Expected: `✋2 ✅1 ⚙️2 🕸1` (menu fixture) and `✋3 ✅2 ⚙️2 💤1 🕸4` (design fixture).
  - **Rows:**
    1. Turn each menu session line into `group|minutes|folder|mission`:
       - group from the icon: `✋`/`⛔` → 1, `✅` → 2, `💤` → 3, `⚙️` → 4, `⏳` → 3 with `color=#c80` on the line, else 4
       - minutes from the age (`7m`, `2h05m`)
       - the `permission? · ` prefix stays in the mission
    2. Build the same tuples from the JSON with jq. Minutes are `(now − since) / 60`, or empty when `since` is null. The mission is built as the menu prints it (lines 112 and 121): `permission? · ` in front when `reason` is `permission`, control characters turned into spaces, and `|` into `∣`.
    3. On both sides, blank the minutes of group 4 rows. The menu shows an age for a `⏳` row (file `working`, agent not busy, like the fixture's `m-5`) but none for `⚙️`, and the JSON can't tell them apart.
    4. Sort both lists and compare. In-group order isn't compared: the menu keeps `claude agents` order.
- [ ] **Step 7:** Run `cargo build --release && WATCHKEEPER_BIN=$PWD/target/release/watchkeeper bash tests/run.sh`, and on macOS also with `/bin/bash`. Then run `bash tests/run.sh`, which skips parity. Expected: 0 failures.
- [ ] **Step 8:** CHANGELOG (Unreleased): `watchkeeper sessions --json` prints every session in the spec §4 shape.
- [ ] **Step 9:** Commit: `feat: watchkeeper sessions --json, design fixture and menu parity`.

### Task 6: `status`, `status --all`, `status --json`, `next`

**Files:**
- Create:
  - `crates/wk-core/src/fmt.rs`, `crates/wk-core/src/style.rs`
  - `crates/watchkeeper/src/render.rs`
  - `crates/watchkeeper/tests/status_cli.rs`
  - `tests/fixtures/design/expected/{status.txt,status-all.txt,status-color.txt,next.txt}`
- Modify:
  - `crates/wk-core/src/lib.rs` (`pub mod fmt; pub mod style;`)
  - `crates/watchkeeper/src/status_cmd.rs`, `crates/watchkeeper/src/main.rs`
  - `crates/watchkeeper/tests/cli.rs`
  - `crates/watchkeeper/tests/common/mod.rs`: helpers to replace the agents answer, add a session file, and make the fake `claude` exit 1
  - `README.md`, `CHANGELOG.md`

**Interfaces:**
- Consumes: Tasks 4 and 5 (`status_cmd::load_list`).
- Produces:
  - **`fmt`:**
    - `fmt::age(secs: i64) -> String`: under 60 minutes `{m}m`; else `{h}h {m}m`, or `{h}h` when `m == 0`. A negative value gives `0m`.
    - `fmt::clean(s: &str) -> String`: each C0 control, DEL, C1 control, and bidi control (U+202A–U+202E, U+2066–U+2069) becomes a space.
    - `fmt::pad(s: &str, width: usize) -> String` and `fmt::right(s: &str, width: usize) -> String`: width counted in `char`s.
  - **`style`:**
    - `pub struct Color { pub hex: &'static str, pub ansi256: u8 }`
    - `style::{NEEDS_YOU, BLOCKED, DONE, IDLE, WORKING, STALE, TEXT_DIM}: Color`
    - `style::glyph(s: State) -> &'static str`, `style::STALE_GLYPH`, `style::ARROW`
  - **`render`:**
    - `pub enum Paint { Plain, Ansi256, TrueColor }`
    - `render::paint(env: &dyn Fn(&str) -> Option<String>, stdout_is_tty: bool) -> Paint`, the first that applies:
      - `NO_COLOR` set and non-empty → Plain
      - `CLICOLOR_FORCE=1`, or a tty → TrueColor when `COLORTERM` is `truecolor` or `24bit`, else Ansi256
      - anything else → Plain
    - `render::status_lines(list: &List, now: i64, all: bool, p: Paint) -> Vec<String>`
    - `render::next_line(s: Option<&Session>, now: i64, p: Paint) -> String`
  - **`status_cmd`:** `status(args: &[String]) -> i32` and `next(args: &[String]) -> i32`. Both get the list from `load_list` (`read_tail` only for `--json`).

Format, from the shell pane of `tui/08` (`white-space: pre` lines):
- **A row:** `{glyph} {pad(age_cell, W)} {pad(folder, F)}  {"permission? " if reason = permission}{mission}`.
  - `age_cell` is `"~"` when stale, plus `right(age(now − since), 3)`, or `""` when `since` is unknown.
  - `W` = max(4, the widest `age_cell` printed); `F` = the widest folder printed.
  - The folder is clipped to 20 characters with `…`.
  - Every printed folder, mission and name goes through `fmt::clean`.
- **Rows shown:** by default all of group 1, then the next sessions up to 4 rows in total. When `n > 0` sessions are left out, add `  … {n} more · watchkeeper status --all`. `--all` prints every session.
- **Colors** (none with `Paint::Plain`):
  - the glyph in its state's color
  - a stale age in `STALE`; a working session's age in `TEXT_DIM`; other ages uncolored
  - `permission?` in `NEEDS_YOU`
  - the `… more` line in `TEXT_DIM`
  
  The codes:
  - Ansi256: `\x1b[38;5;{n}m`
  - TrueColor: `\x1b[38;2;{r};{g};{b}m`
  - end of color: `\x1b[39m`; bold: `\x1b[1m` … `\x1b[22m`
  
  Padding stays outside the codes: a code wraps only the cell's text, and the spaces from `right()` and `pad()` sit before or after it. The infra row in Ansi256 starts `\x1b[38;5;209m■\x1b[39m \x1b[38;5;173m~41m\x1b[39m   infra`.
- **Problems:** error-severity problems print first, as `! {title} · {fix_command, else detail}`, with `!` in `BLOCKED`. Info problems are left to `doctor`.
- **Nothing to show** (no sessions, no problems): `No Claude Code sessions running` (the `m5` title). Exit 0.
- **`--json`:** `{"sessions": [...], "problems": [...]}`, built with `read_tail: true`. Plain `status` doesn't read transcript tails.
- **`next`:**
  - Pick `List::longest_wait()` and print `→ {folder, bold} · {mission}` followed by ` — waited {age}` in `TEXT_DIM`. There is no `~` here, as drawn.
  - With no session in group 1, print `Nothing needs you right now.`
  - Exit 0 in both cases.
- **Width:** padding counts characters, so wide characters (CJK, emoji) in a folder name misalign the columns. No width crate.

Goldens with the design fixture and `NO_COLOR=1`. Each file is exact, with a final newline.

`status.txt`:
```
▲ 12m    docs     update API reference
▲  3m    billing  permission? upgrade Stripe SDK
■ ~41m   infra    nightly backup job
✓ ~1h 5m site     pricing page copy
  … 4 more · watchkeeper status --all
```

`status-all.txt`:
```
▲ 12m    docs           update API reference
▲  3m    billing        permission? upgrade Stripe SDK
■ ~41m   infra          nightly backup job
✓ ~1h 5m site           pricing page copy
✓ ~20m   web-app        fix login redirect
○ ~48m   data-pipeline  null date parsing
●  6m    api            flaky reconnect test
●  2m    mobile         offline sync queue
```

`next.txt`: `→ infra · nightly backup job — waited 41m`

Compared with the template:
- Rows 1–3 keep its words and order.
- Row 4 and the column width follow Decision 1.

- [ ] **Step 1: Write the failing tests:**
  - `fmt` unit tests:
    - `age`: 0 → `0m`, 59 → `0m`, 720 → `12m`, 3900 → `1h 5m`, 7200 → `2h`, 90180 → `25h 3m`, −5 → `0m`
    - `clean("a\u{1b}[31mb\u{7}c\u{202e}d") == "a [31mb c d"`
    - `pad` and `right` count `é` as one character
  - `style_matches_tokens`: parse `docs/design/tokens.json` (`include_str!`). Each color equals `terminal.color.<name>.{hex, ansi256}`. The glyphs equal `states.<state>.glyph`, `states.stale.glyph` and `terminal.glyph.arrow`.
  - `status_cli.rs`, each run on the design fixture:
    - `status_golden`, `status_all_golden`, `next_golden`: `NO_COLOR=1`, exact bytes.
    - `status_color_golden`: the default `status` (not `--all`) with `CLICOLOR_FORCE=1` and no `COLORTERM`, so Ansi256 codes; compared with `status-color.txt`. Write that file by hand from the color rules, with the padding outside the codes.
    - `hostile_text_is_cleaned`, with two extra sessions:
      - one with the mission `"a\u001b]0;pwn\u0007b"` and an agent `cwd` of `"/tmp/x\u001b[2Jy"`
      - one with no mission, no transcript and the agent name `"n\u001b[2Jm\nx"`, so the mission falls back to the name and the name is printed
      
      Then:
      - `status --all` with `NO_COLOR=1` prints no `0x1B` and no `0x07` byte, and contains `n [2Jm x`.
      - With `CLICOLOR_FORCE=1`, every `0x1B` starts one of our codes: `\x1b[38;5;{n}m`, `\x1b[38;2;{r};{g};{b}m`, `\x1b[39m`, `\x1b[1m`, `\x1b[22m`. Check this with a hand-written scan; no regex crate, not even as a dev-dependency.
    - `status_shows_problem_and_files`: with a fake `claude` that exits 1:
      - the first line is `! Claude Code can't list sessions · claude update`, then the rows from the files, exit 0
      - `status --json` has `problems[0].id == "claude_cannot_list"`
    - `status_empty`: agents `[]` and no session files → `No Claude Code sessions running`.
    - `next_none`: nothing in group 1 → `Nothing needs you right now.`
  - `cli.rs` `bad_invocations_exit_1` gains `status --bogus` and `next extra`.
- [ ] **Step 2:** Run `cargo test`. Expected: FAIL.
- [ ] **Step 3:** Implement `fmt`, `style`, `render`, and `status` and `next` in `status_cmd.rs`, both on top of `load_list`.
- [ ] **Step 4:** Run `cargo test && cargo clippy --all-targets -- -D warnings`. Expected: PASS.
- [ ] **Step 5:** Docs.
  - README: a new section "Commands" with `watchkeeper status`, `status --all`, `status --json`, `next` and `sessions --json`, the needs-you/blocked/done/idle/working glyphs and their words, and a note that the commands come with the binary the installer adds. Tasks 7, 8, 9 and 11 extend this section.
  - CHANGELOG (Unreleased): `status` and `next`, in one line.
- [ ] **Step 6:** Commit: `feat: watchkeeper status and next`.

### Task 7: `status --tmux`, `status --prompt`, the 10 s cache, budgets

**Files:**
- Modify:
  - `crates/watchkeeper/src/status_cmd.rs`, `crates/watchkeeper/src/render.rs`
  - `crates/watchkeeper/tests/status_cli.rs`, `crates/watchkeeper/tests/cli.rs`
  - `crates/watchkeeper/tests/common/mod.rs`: the fake `claude` appends one line to `<tmp>/calls.log` per run, and sleeps `FAKE_SLEEP` seconds when that is set
  - `tests/perf.sh`, `README.md`, `CHANGELOG.md`
- Create: `tests/fixtures/design/expected/{tmux.txt,prompt-zsh.txt}`

**Interfaces:**
- Consumes: Task 6.
- Produces:
  - **The cache:**
    - `#[derive(Debug, Clone, Copy, PartialEq)] pub struct Cache { pub at: i64, pub counts: Counts, pub error: bool }`
    - `status_cmd::read_cache(root: &Path) -> Option<Cache>` and `status_cmd::write_cache(root: &Path, c: &Cache) -> io::Result<()>`
    - The file is `state/status.cache`, one line: `1 {at} {needs_you} {blocked} {done} {idle} {working} {stale} {error 0|1}\n`, written to a temp file and renamed. `at` is `Loaded.now`; `error` is set when the list has an error-severity problem.
    - `load_list` writes it after building the list, ignoring write errors. So every full run writes it: `status`, `status --json`, `next`, `sessions`, `doctor` and the refresh below.
  - **Renderers:**
    - `render::tmux_line(c: &Cache) -> String`
    - `render::prompt_line(c: &Cache, f: PromptFlavor) -> String`, with `pub enum PromptFlavor { Zsh, Bash, Plain }`
  - **The refresh:** `watchkeeper status --refresh-cache`, hidden and left out of the usage text. It calls `load_list(false)`, which writes the cache.

Behaviour of `--tmux` and `--prompt[=zsh|bash|plain]`:
- **Reading:**
  - If the cache is younger than 10 s (by `wk_core::now()`), print it.
  - Otherwise print the old cache, or nothing when there is none. Then start `current_exe() status --refresh-cache`:
    - detached: stdio to null, its own process group, never waited for
    - only if `state/status.lock` is missing or older than 30 s
  - The refresh:
    1. removes a lock older than 30 s
    2. takes the lock with `create_new`, or exits without running `claude`
    3. reads the cache again, and exits if it is fresh: another refresh just finished
    4. otherwise calls `load_list(false)` (which writes the cache) and removes the lock
    
    So readers that start refreshes at the same time still give one `claude agents` run.
  - **Lock age** is the lock file's mtime against `SystemTime::now()`, never `WATCHKEEPER_NOW`: under a fixed test clock in the past, a crashed lock must still expire. Cache freshness uses `wk_core::now()` against `at`.
  - These two flags never run `claude agents` in the foreground.
  - **Exit codes:** on every runtime problem (no cache, an unreadable or malformed cache, a missing root, a refresh that can't start) they print nothing and exit 0: they must never break a prompt or a status bar. An unknown flag or `--prompt=<unknown>` is a usage error: usage on stderr, exit 1.
  - They print nothing at all (not even a newline) when the line is empty, and a non-empty line ends with one newline.
- **tmux:**
  - parts in order: `▲{needs_you}` (`NEEDS_YOU`), `■{blocked}` (`BLOCKED`), `✓{done}` (`DONE`), `~{stale}` (`STALE`)
  - zero parts are left out
  - each part is `#[fg={hex}]{part}#[default]`; parts are joined with one space
  - a `!` in `BLOCKED` goes first when `error` is set
  - No session text ever reaches this line.
- **prompt:**
  - `▲{n}` and `■{n}` only, as drawn, plus the `!` on error.
  - Zsh: `%F{215}▲2%f %F{209}■1%f`.
  - Bash: the same parts as `\x01\x1b[38;5;{n}m\x02{part}\x01\x1b[39m\x02`.
  - Plain, or with `NO_COLOR`: `▲2 ■1`.

Goldens on the design fixture, with the cache warmed by `status`:
- `tmux.txt`: `#[fg=#F2B544]▲2#[default] #[fg=#F27A6D]■1#[default] #[fg=#95D08E]✓2#[default] #[fg=#E0884A]~4#[default]`
- `prompt-zsh.txt`: `%F{215}▲2%f %F{209}■1%f`

- [ ] **Step 1: Write the failing tests** in `status_cli.rs`. The fake `claude` appends one line to a call log per run.
  - `tmux_and_prompt_golden`: after `status`, `--tmux` equals `tmux.txt`, `--prompt` equals `prompt-zsh.txt`, and `--prompt=plain` prints `▲2 ■1`.
  - `tmux_prints_counts_only`: with session missions `#[fg=red]x` and `#(touch pwned)`, the `--tmux` output contains no `#(`, and every `#[` begins `#[fg=#` or `#[default]`.
  - `warm_cache_never_calls_claude`: after the warm-up `status`, 20 runs of `--tmux` add no line to the call log.
  - `stale_cache_refreshes_once`:
    - Setup: the cache's `at` is `NOW − 60`, and the fake `claude` sleeps 1 s.
    - 5 parallel `--tmux` runs each print the old counts and exit within 1 s.
    - Within 5 s, the cache's `at` becomes `NOW`, and the call log has exactly 1 line.
  - `cold_cache_prints_nothing`: without a cache, stdout is empty and the exit code is 0; the cache exists within 5 s.
  - `old_lock_expires_by_wall_clock`: a stale cache and a `state/status.lock` whose mtime is 60 s old by the wall clock (`File::set_modified`), with `WATCHKEEPER_NOW` from the fixture. One `--tmux` run still refreshes the cache within 5 s.
  - `runtime_problems_exit_0`: `--tmux` and `--prompt` with a malformed cache line, and with a `WATCHKEEPER_DIR` that doesn't exist, print nothing and exit 0.
  - `cache_holds_counts_only`: after `status`, `status --json` and `--tmux`, the cache is one line: `1`, then 8 space-separated whole numbers, then `\n`. Check it by splitting the line, without a regex crate. No file under `WATCHKEEPER_DIR/state/` contains a fixture mission, `deprecated` or `npm run migrate`. (The session files elsewhere hold the missions by design.)
  - `cli.rs` `bad_invocations_exit_1` gains `status --prompt=fish` and `status --tmux --bogus`.
- [ ] **Step 2:** Run `cargo test -p watchkeeper --test status_cli`. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run `cargo test`. Expected: PASS.
- [ ] **Step 5: `tests/perf.sh` rows.**
  - Refactor into `measure LABEL STDIN_FILE ARGS…`, which prints `perf: {label} p50 {ms} ms, max RSS {bytes} B` and sets `p50` and `rss` for the checks.
  - Rows:
    - `hook Stop`: as today; p50 ≤ 10 ms, RSS ≤ 5 MiB
    - `hook PostToolUse` fast path: stdin `{"session_id":"perf-1","cwd":"/tmp/demo-project","hook_event_name":"PostToolUse","tool_name":"Read"}`, with no `"reason":"permission"` in any session file; p50 ≤ 10 ms, RSS ≤ 5 MiB
    - `hook SessionStart`: reported, labelled `(report only)`
    - `status --tmux`: first one `status` run with a fake `claude` in `$T/bin` that prints one waiting session (fixture JSON), via `WATCHKEEPER_CLAUDE`, to warm the cache; then p50 ≤ 50 ms, RSS reported. The warm-up and the loop share one `WATCHKEEPER_NOW`, so a slow runner can't age the cache past 10 s and start refreshes in the middle of the loop. Both run with `HOME=$T/home` (an empty folder), so `claude_home` is never the real `~/.claude`.
  - The 10 MB `Stop` run and the size check stay.
- [ ] **Step 6:** Run `cargo build --release && WATCHKEEPER_BIN=$PWD/target/release/watchkeeper bash tests/perf.sh` and `shellcheck -S warning tests/perf.sh`. Expected: `perf: ok`, and no warnings.
- [ ] **Step 7:** Docs.
  - README "Commands": add `set -g status-right '#(watchkeeper status --tmux)'`, `PROMPT+='$(watchkeeper status --prompt)'` (zsh), and the bash line `PS1='$(watchkeeper status --prompt=bash) '"$PS1"`, each with one sentence.
  - CHANGELOG (Unreleased): one line.
- [ ] **Step 8:** Commit: `feat: status for tmux and shell prompts from a 10 s cache; perf rows`.

### Task 8: `config get|set|list`

**Files:**
- Create: `crates/wk-core/src/settings.rs`, `crates/watchkeeper/src/config_cmd.rs`, `crates/watchkeeper/tests/config_cli.rs`, `tests/fixtures/design/expected/config-list.txt`
- Modify: `crates/wk-core/src/lib.rs` (`pub mod settings;`), `crates/watchkeeper/src/main.rs`, `crates/watchkeeper/tests/cli.rs`, `tests/run.sh` (config parity section), `README.md` (Commands), `CHANGELOG.md`

**Interfaces:**
- Consumes: `config::Config`, `render::Paint`, `style`.
- Produces:
  - `pub enum Rule { Minutes, MinutesList, Bool, Count, Days, OneOf(&'static [&'static str]), Channels, QuietHours }`
  - `pub struct Setting { pub key: &'static str, pub default: &'static str, pub group: &'static str, pub rule: Rule }`
  - `settings::ALL: [Setting; 12]`, in `tui/07` order; `settings::find(key: &str) -> Option<&'static Setting>`
  - `settings::describe(s: &Setting, value: &str) -> String`: the description for the value as the bash scripts read it. Only `quiet_hours` and `logbook_summary` depend on the value:
    - `quiet_hours`: `no pings from {from:02}:00 to {to:02}:00` for `H-H` with `from ≠ to`; else `no quiet hours (e.g. 22-8)` (empty, `from = to`, or a form `dispatch.sh` can't read)
    - `logbook_summary`: `ai` → `Haiku writes a 4-line summary (uses your plan)`; any other value → `mission and next step only` (`logbook.sh` reads anything but `ai` as `basic`)
  - `settings::validate(key: &str, value: &str) -> Result<String, String>`: `Ok` carries the value to store; `Err` carries the words to show
  - `settings::set_in_text(text: &str, key: &str, value: &str) -> String`
  - The CLI:
    - `watchkeeper config get KEY`: prints the value as `Config` reads it, else the default.
    - `watchkeeper config set KEY VALUE`: prints nothing and exits 0. On error, the words go to stderr, the exit code is 1, and the file stays byte for byte the same.
    - `watchkeeper config list [--json]`.
    - An unknown key prints `unknown setting: KEY` to stderr and exits 1.

The registry (keys, defaults and descriptions from `settings.md` §1 and `tui/07`):

| key | default | group | rule | description |
|-----|---------|-------|------|-------------|
| `stale_minutes` | `15` | watch | Minutes | mark a session stale after this many minutes |
| `enforce_footer` | `0` | watch | Bool | 1 = if Claude forgets the status line, ask once |
| `notify` | `desktop` | signals | Channels | desktop, slack, desktop,slack or none |
| `notify_after` | `10` | signals | Minutes | minutes a session waits before the first ping |
| `notify_repeat` | `30,90` | signals | MinutesList | reminders, minutes since it started waiting |
| `notify_done` | `0` | signals | Bool | 1 = also ping when a session finishes |
| `notify_detail` | `mission` | signals | OneOf(mission, minimal) | mission, or minimal = folder only |
| `notify_daily_max` | `20` | signals | Count | at most this many pings a day |
| `quiet_hours` | `` | signals | QuietHours | `no pings from {HH}:00 to {HH}:00`, or `no quiet hours (e.g. 22-8)` (see `describe`) |
| `logbook_after` | `60` | logbook | Minutes | idle minutes before an open session gets an entry |
| `logbook_days` | `30` | logbook | Days | days to keep the logbook |
| `logbook_summary` | `basic` | logbook | OneOf(basic, ai) | `Haiku writes a 4-line summary (uses your plan)` for `ai`; `mission and next step only` for `basic` |

Validation accepts every value the bash scripts read today (`conf` and `conf_num` in `scripts/lib.sh`, `channels()` at `lib.sh:91-94`, `dispatch.sh`, `logbook.sh`, the menu) and refuses what they would misread. Each rule's error words are exact:
- **Every value** must match `[A-Za-z0-9:,+._-]*`, else `Use letters, digits and , : + . _ - only (no spaces or #)`.
- **Empty** is accepted for every key: `conf`, `conf_num` and `Config` all read it as the default.
- **Minutes:** a whole number of at most 9 digits, `0` included (`conf_num` and the menu take any digits), else `Use a whole number of minutes`.
- **MinutesList:** whole numbers of at most 9 digits, separated by commas, in any order and with repeats (`dispatch.sh` sorts them and drops repeats), else `Use whole numbers of minutes, separated by commas`.
- **Bool:** `0` or `1`, else `Use 0 or 1`. The scripts read other values differently per key (`notify_done=yes` is off, `enforce_footer=yes` is on), so they stay refused.
- **Count:** a whole number of at most 9 digits, else `Use a whole number`.
- **Days:** a whole number of at most 9 digits, else `Use a whole number of days`.
- **OneOf:** else `Use mission or minimal` (the options joined with ` or `). The scripts read any other value as the default, so it is a typo.
- **Channels:** `none` alone, or a comma list of `desktop`, `macos` (read as `desktop`) and `slack`, in any order and with repeats, else `Use desktop, slack, desktop,slack or none`. `both` is refused (no script reads it), and so is `none` next to another channel (the menu reads `none,slack` as off, `channels()` as Slack).
- **QuietHours:** `H-H` with hours 0–24 (`from = to` means no quiet hours, as in `dispatch.sh`); or `HH:00-HH:00`, stored as `H-H` (`22:00-08:00` → `22-8`), because `dispatch.sh` reads whole hours only. Anything else: `Use whole hours, like 22-8 or 22:00-08:00`.
- **Numbers** are stored without leading zeros (`015` → `15`, `22-08` → `22-8`): bash arithmetic would read `015` as octal. Other accepted values are stored as given.

`set_in_text`:
- **The key's line:** the last line that `conf` would read for the key (`^[[:space:]]*KEY[[:space:]]*=`) is rewritten as `{indent}KEY={value}{the original whitespace and #comment, if any}`, followed by the line's own ending (`\r\n` stays `\r\n`).
- **Earlier lines** for the same key stay as they are: the last line wins for every reader.
- **No line:** append `KEY=value` with the file's line ending (`\r\n` if its first line has one). Add a line ending first if the file lacks a final one.
- **Writing:** a missing file is created. Write `config.<pid>`, keep the old file's mode, then rename.
- **Defaults** are written as values, with no deletion; a reset is `config set KEY DEFAULT`.

`config list`, laid out like the `tui/07` grid (`2ch 18ch 15ch 1fr`, 1ch gaps):
- A row is `{• or space, padded to 2} {key padded to 18} {value padded to 15} {description}`.
- Each group starts with its name (`watch`, `signals`, `logbook`); there is a blank line between groups.
- When any key differs from its default, end with a blank line and `• changed from the default`.
- With paint, the `•` is in `NEEDS_YOU` and the group names and descriptions are in `TEXT_DIM`.
- A key is changed when the file has a value for it that differs from the default.
- `--json` prints `[{key, value, default, group, description, changed}]`.

`expected/config-list.txt` (design fixture config, `NO_COLOR=1`):
```
watch
   stale_minutes      15              mark a session stale after this many minutes
   enforce_footer     0               1 = if Claude forgets the status line, ask once

signals
•  notify             desktop,slack   desktop, slack, desktop,slack or none
   notify_after       10              minutes a session waits before the first ping
   notify_repeat      30,90           reminders, minutes since it started waiting
   notify_done        0               1 = also ping when a session finishes
   notify_detail      mission         mission, or minimal = folder only
   notify_daily_max   20              at most this many pings a day
•  quiet_hours        22-8            no pings from 22:00 to 08:00

logbook
   logbook_after      60              idle minutes before an open session gets an entry
   logbook_days       30              days to keep the logbook
•  logbook_summary    ai              Haiku writes a 4-line summary (uses your plan)

• changed from the default
```

- [ ] **Step 1: Write the failing tests:**
  - `settings.rs` unit tests:
    - `set_keeps_comments_order_unknown_keys`: on `"# my settings\nstale_minutes = 20  # mine\nfoo=bar\nnotify=desktop\n"`:
      - `set notify slack` changes only the last line, to `notify=slack`
      - `set stale_minutes 30` gives the line `stale_minutes=30  # mine` in place
    - `set_replaces_last_duplicate`: `"notify=desktop\nnotify=slack\n"` with `set notify none` → `"notify=desktop\nnotify=none\n"`.
    - `set_appends_and_keeps_crlf`:
      - `"a=1\r\n"` with `set notify_done 1` → `"a=1\r\nnotify_done=1\r\n"`
      - `"a=1"` with the same set → `"a=1\nnotify_done=1\n"`
    - `set_in_place_keeps_crlf`: `"notify=desktop\r\n"` with `set notify slack` → `"notify=slack\r\n"`.
    - `set_refuses`: each value gets its rule's exact words:
      - for `stale_minutes`: `"a b"`, `"a#b"`, `"\"5\""`, `"5\n"`, `"5\t"`, `"1x"`, `"-5"`, `"1234567890"`
      - for `notify`: `"both"`, `"none,slack"`, `"email"`
      - for `notify_done`: `"yes"`
      - for `quiet_hours`: `"22:30-08:00"`, `"22"`, `"25-8"`
    - `set_accepts_what_bash_reads`, each stored as given: `stale_minutes` `0`; `notify` `macos`, `slack,desktop` and `desktop,desktop`; `notify_repeat` `90,30,30`; `quiet_hours` `8-8`; `""` for every key.
    - `quiet_hours_normalized`: `22:00-08:00` → `22-8`; `22-08` → `22-8`; `22-8` → `22-8`; `015` for `notify_after` → `15`.
    - `describe_depends_on_value`, exact strings:
      - `quiet_hours`: `"22-8"` → `no pings from 22:00 to 08:00`; `"0-7"` → `no pings from 00:00 to 07:00`; `""` and `"8-8"` → `no quiet hours (e.g. 22-8)`
      - `logbook_summary`: `"ai"` → `Haiku writes a 4-line summary (uses your plan)`; `"basic"` and `"other"` → `mission and next step only`
      - `notify`: `"macos"` → `desktop, slack, desktop,slack or none`
  - `config_cli.rs`:
    - `list_golden`: `NO_COLOR=1`, the design fixture.
    - `get_default_and_value`: `get notify_after` prints `10`; `get notify` prints `desktop,slack`.
    - `set_refused_leaves_file`: the file's bytes are the same after a refused set, and the exit code is 1.
    - `unknown_key_refused`: `config set notify_on question` exits 1 with `unknown setting: notify_on`.
  - `cli.rs` `bad_invocations_exit_1` gains `config`, `config set notify` and `config frob`.
- [ ] **Step 2:** Run `cargo test`. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run `cargo test && cargo clippy --all-targets -- -D warnings`. Expected: PASS.
- [ ] **Step 5: Config parity in `tests/run.sh`** (only with `WATCHKEEPER_BIN`; otherwise print a skip line).
  - Use the file `printf '\tnotify = "desktop,slack"\t# both\r\nstale_minutes=20 # x\nquiet_hours=22-8\nodd=a\tb\n'`.
  - For each of the 12 keys, `config get KEY` equals `conf KEY DEFAULT` from `scripts/lib.sh`.
  - After `config set notify slack` and `config set quiet_hours 22:00-07:00`:
    - `conf notify` is `slack` and `conf quiet_hours` is `22-7`
    - `grep -c '# both'` is still 1, and the `odd=` line is still there
  - After a refused `config set stale_minutes "5 6"`, `cmp` shows the file unchanged.
  - `config set notify macos` exits 0, and `channels` from `scripts/lib.sh` then prints `desktop`.
- [ ] **Step 6:** Run `WATCHKEEPER_BIN=$PWD/target/release/watchkeeper bash tests/run.sh` (after `cargo build --release`). Expected: 0 failures.
- [ ] **Step 7:** Docs.
  - README "Commands": add `watchkeeper config list`, `config get KEY` and `config set KEY VALUE`, with "`config set` checks the value and keeps your comments. Editing the file by hand still works."
  - CHANGELOG (Unreleased): one line.
- [ ] **Step 8:** Commit: `feat: watchkeeper config get, set and list`.

### Task 9: `doctor`

**Files:**
- Create: `crates/wk-core/src/doctor.rs`, `crates/watchkeeper/src/doctor_cmd.rs`, `crates/watchkeeper/tests/doctor_cli.rs`
- Modify:
  - `crates/wk-core/src/lib.rs` (`pub mod doctor;`), `crates/wk-core/src/copy.rs`
  - `crates/watchkeeper/src/main.rs`
  - `crates/watchkeeper/tests/cli.rs`
  - `crates/watchkeeper/tests/common/mod.rs`: a doctor setup with `known_marketplaces.json` and the secret file (below)
  - `README.md` (Commands), `CHANGELOG.md`

**Interfaces:**
- Consumes: `agents`, `sessions::List`, `config::Config`, `proc::RunError`, `render::Paint`, `style`, `status_cmd::load_list`.
- Produces:
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Level { Ok, Info, Warn, Error }`
  - `#[derive(Debug, Clone)] pub struct Check { pub id: &'static str, pub level: Level, pub title: String, pub detail: String, pub fix_command: Option<String> }`, with `Check::to_json(&self) -> Value` (spec §7)
  - `pub struct Probe<'a> { pub env: &'a dyn Fn(&str) -> Option<String>, pub run: &'a dyn Fn(&str, &[&str]) -> Result<Vec<u8>, RunError>, pub exists: &'a dyn Fn(&Path) -> bool, pub mac: bool, pub root: &'a Path, pub home: &'a Path, pub version: &'a str }`. Every absolute-path lookup goes through `exists`: the `jq` candidates, `/Applications/SwiftBar.app`, `notify-send`. So the unit tests don't depend on the machine.
  - `doctor::checks(p: &Probe, agents: &Result<Vec<Agent>, Problem>, list: &List, cfg: &Config) -> Vec<Check>`
  - `watchkeeper doctor [--json]`. The exit code is 1 when any check is `Error`, else 0.

The checks, their order, when each runs, and their exact words are in spec §7 (Task 1 Step 3); copy them into `copy.rs` from there. The `before_install` detail is `copy::BEFORE_INSTALL_DETAIL` (Task 4). The rules below say how each check finds its answer.

- **`notify`** is read the way `channels()` in `lib.sh` reads it: split on commas, `macos` counts as `desktop`, `none` means no channel.
- **`plugin`:**
  - Read `{home}/.claude/plugins/known_marketplaces.json` → `["claude-watchkeeper"].installLocation`.
  - From there, read `.claude-plugin/plugin.json` → `version`.
  - `{n}` is the count of hook commands in `hooks/hooks.json` (6 today).
- **`slack`:**
  - Use the Keychain only when `mac` and `WATCHKEEPER_SECRET_BACKEND` isn't `file`: `security find-generic-password -s claude-watchkeeper -a slack-webhook`, without `-w`, exit 0 meaning it exists.
  - Otherwise check `{root}/secrets/slack-webhook`: it must exist, and any group or other permission bit gives the warning.
  - The secret's value is never read.
- **Text output** (the `tui/07` doctor box):
  - An ok check is one line: `✓  {title} {detail}`, with `✓` in `DONE` and the detail in `TEXT_DIM`.
  - Any other check is `!  {title}`, then `   {detail}`, then `   run: {fix_command}` when there is one. The `!` and the title are in `BLOCKED` for errors, and in `NEEDS_YOU` for warn and info.
  - (`tui/07` shows the info check "sessions started before install" with an amber `!`, so info and warn look the same in the terminal.)
- **`--json`:** `{"checked_at": now, "checks": [...]}`.

- [ ] **Step 1: Write the failing tests.**
  - Unit tests with a fake `Probe` (temp `root` and `home`; `run` records its calls):
    - `all_ok_mac`: the ids in order, all `ok`, except `before_install` (info, `1 session started before install`).
    - `claude_missing_and_bad_shape`: `claude_missing` and `claude_cannot_list` give the two `claude` errors; the second has fix `claude update`.
    - `slack_link_existence_only`:
      - no recorded call contains `-w`
      - with the file backend, mode 0644 → warn with the `chmod 600` fix
      - no file → error
    - `linux_wording`: with `mac: false`: `Desktop notifications`, `in a secret file`, and no `menu_bar` check.
    - `swiftbar_check_only_when_installed`.
    - `version_mismatch_warns`.
    - `desktop_reads_notify_like_bash`: `notify=macos` → `desktop` ok; `notify=none` → info `off`.
    - `before_install_shares_words`: the check's detail equals the `sessions_before_install` problem's detail, byte for byte.
  - `doctor_cli.rs` on the design fixture:
    - The setup (a `common/mod.rs` helper):
      - `HOME` has `known_marketplaces.json` pointing at the repo root
      - `WATCHKEEPER_SECRET_BACKEND=file`, with `wk/secrets/slack-webhook` at mode 0600
      - a fake `claude`
    - `doctor_json_shape`: `{checked_at, checks}`; the ids are in the spec §7 order; every check has `ok == (level == "ok")`.
    - `doctor_exit_codes`: a fake `claude` that exits 1 → exit 1; the full fixture → exit 0.
    - `doctor_text_lines`: the first line is `✓  Claude Code lists sessions claude agents` (`NO_COLOR=1`); the output contains `!  1 session started before install`.
  - `cli.rs` `bad_invocations_exit_1` gains `doctor --bogus`.
- [ ] **Step 2:** Run `cargo test`. Expected: FAIL.
- [ ] **Step 3:** Implement.
  - `doctor_cmd` builds the real `Probe` with `proc::run` and a 2 s timeout, `mac = cfg!(target_os = "macos")` and `version = env!("CARGO_PKG_VERSION")`.
  - It calls `status_cmd::load_list(false)` once and passes `loaded.agents`, `loaded.list` and `loaded.cfg` to `doctor::checks`, so `claude agents` runs once.
- [ ] **Step 4:** Run `cargo test && cargo clippy --all-targets -- -D warnings`. Expected: PASS.
- [ ] **Step 5:** Docs.
  - README "Commands": add `watchkeeper doctor [--json]`: "Something looks wrong? Run `watchkeeper doctor`."
  - CHANGELOG (Unreleased): one line.
- [ ] **Step 6:** Commit: `feat: watchkeeper doctor`.

### Task 10: Release workflow (dry run)

**Files:**
- Create: `.github/workflows/release.yml`
- Modify: `.github/workflows/ci.yml`

**Interfaces:**
- Produces:
  - The workflow artifact `release-dry-run`, with `watchkeeper-darwin-arm64`, `watchkeeper-darwin-amd64`, `watchkeeper-linux-amd64`, `watchkeeper-linux-arm64` and `SHA256SUMS`.
  - `SHA256SUMS` lines read `<sha256>  <asset>`, the format `install_jq` already parses.

- [ ] **Step 1: Write the failing check.** In `ci.yml`'s `test` job, add a step "Release workflow is a dry run":
  - `grep -q 'contents: read' .github/workflows/release.yml`
  - `! grep -nE 'contents: *write|action-gh-release|gh release|upload-release|tags:' .github/workflows/release.yml`
  
  Run both lines locally. Expected: FAIL (no file yet).
- [ ] **Step 2: Write `release.yml`.**
  - `on: [pull_request, workflow_dispatch]`; `permissions: contents: read`; a `concurrency` group per ref.
  - **Job `build`,** with a matrix of `{os, target, asset}`:
    - `macos-latest`, `aarch64-apple-darwin`, `watchkeeper-darwin-arm64`
    - `macos-latest`, `x86_64-apple-darwin`, `watchkeeper-darwin-amd64`
    - `ubuntu-latest`, `x86_64-unknown-linux-musl`, `watchkeeper-linux-amd64`
    - `ubuntu-24.04-arm`, `aarch64-unknown-linux-musl`, `watchkeeper-linux-arm64`
    
    Steps:
    1. checkout
    2. `rustup target add $target`
    3. Linux only: `sudo apt-get update -qq && sudo apt-get install -y musl-tools`
    4. `cargo build --release --locked --target $target`
    5. copy the binary to `dist/$asset`
    6. fail if it is larger than 8388608 bytes
    7. `file dist/$asset` names the expected architecture
    8. except on `darwin-amd64`, `dist/$asset --version` prints `watchkeeper <crate version>`
    9. `actions/upload-artifact` (name `$asset`, kept 7 days)
  - **Job `sums`** (needs `build`, `ubuntu-latest`):
    1. checkout (Task 11 runs `tests/install.sh` and `install.sh` here)
    2. download all four artifacts into `dist/`
    3. check there are exactly 4 files
    4. `(cd dist && sha256sum watchkeeper-* > SHA256SUMS && sha256sum -c SHA256SUMS)`
    5. print `ls -l dist` and `SHA256SUMS`
    6. upload `release-dry-run`
- [ ] **Step 3:** Run both check lines from Step 1 again. Expected: PASS. Run `cargo build --release --locked` on the host and check the size is ≤ 8388608. The workflow itself first runs when the PR is opened (see "Before the PR"); no task pushes.
- [ ] **Step 4:** Commit: `ci: release dry run for four targets with SHA256SUMS`.

### Task 11: Installer: download, verify and link the binary; uninstall removes it

An install change, in M1 scope and listed under Decisions (Decision 10): the PR asks the maintainer to approve it before merging (rule 7, Part B).

**Files:**
- Modify: `install.sh`
- Create: `tests/install.sh`
- Modify: `.github/workflows/ci.yml`:
  - run `tests/install.sh` (and on macOS also with `/bin/bash`)
  - add it to the ShellCheck list
  - a "versions agree" step
- Modify: `.github/workflows/release.yml`: the `sums` job runs `tests/install.sh` against `dist/`.
- Modify: `CLAUDE.md`, only its command lists so they stay true: the Commands block and the ShellCheck line gain `tests/install.sh`. Nothing else in it changes.
- Modify: `README.md` (Install, Uninstall, Privacy, Commands), `CHANGELOG.md`.

**Interfaces (in `install.sh`):**
- `WK_VERSION="0.2.0"` next to `JQ_VERSION`
- `RELEASE_URL="${WATCHKEEPER_RELEASE_URL:-https://github.com/$REPO/releases/download/v$WK_VERSION}"`: the override is only for tests, like `WATCHKEEPER_SWIFTBAR_ID`
- `wk_asset`: prints `watchkeeper-{darwin|linux}-{arm64|amd64}` from `uname -s` and `uname -m` (`arm64|aarch64` → `arm64`, `x86_64|amd64` → `amd64`); returns 1 for anything else
- `bin_version FILE`: prints the second word of `FILE --version`, or nothing
- `skip_binary MESSAGE`: the one failure path. It warns `MESSAGE`, then removes a `bin/watchkeeper` whose `bin_version` isn't `$WK_VERSION`, along with our `~/.local/bin` link (a current binary is kept), and returns 0.
- `install_binary`: always returns 0
- `link_binary`
- `remove_binary`

`install_binary`, in order. Every failure is `|| { skip_binary "…"; return 0; }`, so neither `set -e` nor the ERR trap fires, and a stale binary never stays behind.
1. No asset for this computer → `No watchkeeper binary for this computer; hooks keep running in bash.`
2. Download, with `curl -fsSL`, `$RELEASE_URL/$asset` and `$RELEASE_URL/SHA256SUMS` into a `mktemp -d` folder. A failure → `Could not download the watchkeeper binary; hooks keep running in bash.`
3. Read the expected sum with the same `awk` as `install_jq`, and compare it with `sha256`. Missing or different → `The downloaded binary did not match its checksum; not installed.`
4. `chmod 755`, then `bin_version` must equal `$WK_VERSION`, else `The downloaded binary did not start; not installed.`
5. `mkdir -p "$WK_HOME/bin"`, copy to `bin/watchkeeper.new`, then `mv -f` to `bin/watchkeeper`. Then `ok "watchkeeper $WK_VERSION installed"` and `link_binary`.

`link_binary`:
- If `~/.local/bin/watchkeeper` is missing, or is a symlink to `$WK_HOME/bin/watchkeeper`: `mkdir -p ~/.local/bin` and `ln -sfn`.
- Otherwise warn `~/.local/bin/watchkeeper exists and isn't watchkeeper's; left as is.`
- When `~/.local/bin` isn't on `PATH`, warn `Add ~/.local/bin to your PATH to use the watchkeeper command.`

`remove_binary`: removes `bin/watchkeeper`, and `~/.local/bin/watchkeeper` only if it is a symlink to it.

**Calls:**
- `do_install` calls `install_binary` in a new step, "Installing the watchkeeper command", after the plugin step.
- `do_uninstall` calls `remove_binary` before the purge check, then `ok "watchkeeper command removed"`.
- `do_uninstall` deletes the Keychain item only when `WATCHKEEPER_SECRET_BACKEND` isn't `file`, the `use_keychain` rule in `lib.sh`.
- The header comment's "What it changes" gains the binary and the link.

- [ ] **Step 1: Write `tests/install.sh`** (bash 3.2, ShellCheck clean).
  - **Guards:**
    - `T=$(mktemp -d)`; `HOME=$T/home`; `WATCHKEEPER_DIR=$HOME/.claude/watchkeeper`; `WATCHKEEPER_SECRET_BACKEND=file`; `WATCHKEEPER_SOURCE=$PWD`.
    - Abort unless `WATCHKEEPER_DIR` starts with `$T`.
    - Fail fast without `jq` (otherwise the installer would download it).
  - **Fakes,** first on `PATH`, each recording its arguments under `$T/calls/`:
    - `claude`: `--version` prints `2.0.0 (Claude Code)`; `plugin …` exits 0; `agents --json` prints `[]`.
    - `curl`: for a `file://` URL, copies the file to the `-o` target, or exits 22 when it is missing. Any other URL is appended to `$T/net.log`, then exit 22.
    - `pkill`, `security`, `open`, `defaults`, `pgrep`: exit 0.
  - **Release:** `WATCHKEEPER_RELEASE_DIR` when set (CI's real `dist/`). Otherwise `$T/release`, with `watchkeeper-$os-$arch`: a `#!/bin/sh` stub that prints `watchkeeper $WK_VERSION` for `--version`. The test reads `$WK_VERSION` from `install.sh`. Its `SHA256SUMS` is made with `shasum -a 256` or `sha256sum`.
  - **Every run:** `printf 'notify=desktop\n' > config` first, so the setup questions are skipped. Then `bash install.sh --yes --no-menubar` with `WATCHKEEPER_RELEASE_URL=file://$REL`.
  - **Cases:**
    1. **fresh install:**
       - exit 0
       - `bin/watchkeeper --version` is `watchkeeper $WK_VERSION`
       - `~/.local/bin/watchkeeper` is a symlink to it
       - no `bin/watchkeeper.new`
       - `$T/net.log` doesn't exist
    2. **real binary only** (`WATCHKEEPER_RELEASE_DIR` set): `SessionStart` through `scripts/watchkeeper.sh` creates `events/`, so the binary runs the hook.
    3. **tampered binary** (one byte appended, in a copied release), with a planted `bin/watchkeeper` stub that prints `watchkeeper 0.0.1` and our link to it:
       - exit 0
       - the output has `did not match its checksum`
       - the stub and the link are removed: no `bin/watchkeeper`
    4. **failed download** (release dir missing):
       - a planted stub printing `watchkeeper 0.0.1` is removed
       - a planted stub printing `watchkeeper $WK_VERSION` is kept
    5. **uninstall without `--purge`:**
       - `bin/watchkeeper` and the link are gone
       - `sessions/` and a planted `bin/jq` are kept
       - `security` was never called
    6. **reinstall after uninstall, download failing:**
       - no `bin/watchkeeper`
       - `SessionStart` through `scripts/watchkeeper.sh` creates no `events/`: the bash hook ran
    7. **a user's own `~/.local/bin/watchkeeper`** (a regular file): same bytes after install, and the warning was printed.
    8. **`--uninstall --purge`:** `WATCHKEEPER_DIR` and our link are gone.
  - Print `N passed, M failed` and exit 1 on any failure, like `tests/run.sh`.
- [ ] **Step 2:** Run `bash tests/install.sh`. Expected: FAIL (no binary support yet).
- [ ] **Step 3:** Implement the `install.sh` changes above.
- [ ] **Step 4:** Run `bash tests/install.sh` (on macOS also `/bin/bash tests/install.sh`), `bash tests/run.sh`, and `shellcheck -S warning -x install.sh tests/install.sh`. Expected: PASS, 0 failures, no warnings.
- [ ] **Step 5: CI.**
  - `ci.yml` `test` job: run `tests/install.sh`, and on macOS also `/bin/bash tests/install.sh`. The ShellCheck line gains `tests/install.sh`.
  - A "Versions agree" step: the `version` in `crates/watchkeeper/Cargo.toml`, `crates/wk-core/Cargo.toml` and `.claude-plugin/plugin.json`, and `WK_VERSION` in `install.sh`, are all equal.
  - `release.yml` `sums` job: after `SHA256SUMS`, run `WATCHKEEPER_RELEASE_DIR=$PWD/dist bash tests/install.sh`. It runs on Linux amd64, so case 2 runs the real binary.
- [ ] **Step 6:** Docs.
  - README Install: a new list item, "downloads the `watchkeeper` command (checked against its published SHA-256) into `~/.claude/watchkeeper/bin` and links it into `~/.local/bin`. If that fails, everything works as before with the bash scripts."
  - README Uninstall: it removes the command.
  - README Privacy: the installer's network use now includes the binary download from the project's GitHub releases.
  - README "Commands": say where the command comes from (the installer links it into `~/.local/bin`) and that without it the plugin keeps working through the bash scripts.
  - CLAUDE.md, the command lists only: `bash tests/install.sh` in Commands, and `tests/install.sh` on the ShellCheck line.
  - CHANGELOG (Unreleased): one line.
- [ ] **Step 7:** Commit: `feat(install): download, verify and link the watchkeeper command; uninstall removes it`.

---

## Before the PR

No task pushes or opens the PR. After the final review, the run controller pushes the branch and opens the PR, based on `m0-rust-core`. The `release (dry run)` run on that PR is then linked in its description.

- [ ] Run everything:
  - `cargo fmt --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `bash tests/run.sh`
  - `WATCHKEEPER_BIN=$PWD/target/release/watchkeeper bash tests/run.sh` (on macOS also both with `/bin/bash`)
  - `bash tests/install.sh`
  - `WATCHKEEPER_BIN=$PWD/target/release/watchkeeper bash tests/perf.sh`
  - `shellcheck -S warning -x install.sh scripts/*.sh menubar/watchkeeper.30s.sh tests/run.sh tests/perf.sh tests/install.sh`
- [ ] Check the SwiftBar menu by hand: it looks exactly as before (only the `WATCHKEEPER_NOW` line changed).
- [ ] In the PR, list each item with how it was checked:

| Item | Checked by |
|------|------------|
| Data shapes in `spec/states-and-data.md` first | Task 1, first commit on the branch |
| `wk-core::transcript`, last 256 kB, stores nothing | Task 3 `tail_reads_at_most_256k`; Task 5 `sessions_json_stores_no_transcript_text`; Task 7 `cache_holds_counts_only` |
| `wk-core::sessions` matches the menu script on fixtures | Task 4 `menu_fixture`; Task 5 parity section |
| `status` `--all` `--json` `--tmux` `--prompt` (10 s cache), `next` | Tasks 6 and 7 goldens and cache tests |
| `config get\|set\|list`, comments, order and unknown keys kept; space and `#` refused; every value bash reads accepted | Task 8 `set_*`, `describe_depends_on_value`, `list_golden`, `conf` parity |
| `doctor` with the `tui/07` and `m5` checks | Task 9 |
| **Done when:** `watchkeeper status` prints what `tui/08` shows for the fixture data | `status_golden`. Paste the template's 5 lines and ours; name the two differences (Decision 1) |
| **Done when:** `sessions --json` equals the spec §4 example shape | `sessions_json_matches_spec_example` |
| **Done when:** the release dry run gives 4 binaries under 8 MB | the `release (dry run)` run: link it, with the sizes and `SHA256SUMS` |
| `install.sh` downloads, verifies, links; `--uninstall` removes; jq stays | `tests/install.sh`, local and in the release job |
| M0 carry-overs: (a) exit 1 · (b) `bin/` ownership · (c) events retention · (d) perf rows · (e) `/bin/ps` and the tmux timeout · (f) reader tests · (g) M3 prompt | (a), (c), (e), (f) Task 2 · (b) Task 11 · (d) Task 7 · (g) Task 1 |
| Budgets: hook ≤ 5 MiB / ≤ 10 ms (Stop, PostToolUse), `status --tmux` ≤ 50 ms, binaries ≤ 8 MiB | `tests/perf.sh` output; release job |

- [ ] The PR description lists "Decisions made for you" for the maintainer to confirm. It flags Task 11 as an install change that needs approval before merge, and names the visual differences from `tui/08` and `tui/07` (Decisions 1, 6 and 7).
