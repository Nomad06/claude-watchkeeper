# M7: Terminal App (Actions)

Branch: `m7-tui-actions` (stacked on `m6-tui-readonly`, PR #9 target)

## Goal
Make the M6 keys and screens act (`jump`, `mute`, `pause`, copy with OSC 52 over SSH, the `:` command palette, the `?` Help overlay, `3 Signals` and `4 Settings & Doctor`). `r reply`, `Allow once`, `Deny` and `03-permission-prompt` stay behind M9. This file describes what the code does.

## Architecture
1. **Clipboard (`crates/wk-tui/src/clipboard.rs`)**
   - Copies with `wk_core::jump::copy_text` (`pbcopy` / `wl-copy` / `xclip` / `xsel`). Over SSH (`SSH_TTY` / `SSH_CONNECTION` / `SSH_CLIENT`), or when no local tool works, it writes an OSC 52 sequence (`\x1b]52;c;<base64>\x07`).
   - Only the UI thread copies, through the `Action::Copy` the event loop handles; tests inject the copy. The source thread asks for a copy with `SourceEvent::Copy`.
2. **Model (`crates/wk-tui/src/model.rs`)**
   - `SignalsItem` has `last_test_at`, `slack_stored_in`, `scheduled[]`, `sent[]` and `quiet_catchup[]`.
   - `SettingItem`, `DoctorCheckItem` and `DataStatsItem` come with parsers for `config_list`, `doctor` and `data_stats`.
   - Offline loaders use the same wk_core code the agent uses:
     - `settings::ALL` / `describe`
     - `usage::data_stats`
     - `logbook::entries` / `search_last_days`
3. **Source (`crates/wk-tui/src/source.rs`)**
   - Every action asks the agent over `agent.sock` (§3 ops only). An answer of `ok:false` shows the agent's message, or plain words mapped from its error code (the Mac app's toast words). Without the agent:
     - **mute / pause:** written to `state/muted/<sid>` / `state/pause_until` only when the agent didn't answer.
     - **config set / reset:** `settings::write`, the CLI's validator.
     - **jump:** none. The source asks the UI thread to copy the attach command, or says the agent can't be reached.
     - **resume in a new tab:** none. `↵` shows only where `open_in_new_tab` with `check: true` said yes.
     - **doctor:** none. The doctor box says the agent is down and that `watchkeeper doctor` runs the checks in a shell.
     - **test notification:** none. `t` shows only while the agent can send one.
     - **logbook search:** the agent's `logbook_search`, else `wk_core::logbook::search_last_days` on the files.
4. **State and renderers (`crates/wk-tui/src/{state,render/*}.rs`)**
   - **Screens:** `04-command-palette`, `06-signals`, `07-settings` and the `?` Help overlay.
   - **Keys:** every bar, chip and Help row goes through `visible_keys` / `AppState::key_works`, so a key is shown only when it works now. Below 80 columns only the list's own keys work and no overlay is drawn.
   - **Text entry:** filter, palette, logbook search and value edit modes take every key as text. While the filter, the search or a value edit has the keys, `key_works` says no to every key and the bar (`bar_keys`) names only what `↵` and `esc` do there.
   - **Signals:** the Slack preview comes from `wk_core::notify::words`. The ping track draws exactly the configured steps. The strip uses the Mac app's paused, daily-limit, quiet and agent-down words.
   - **Layout (06, 07):** the templates' grids. Boxes are as tall as their rows (`render::stack`, `render::titled_box`), a blank row apart when they fit; a box that doesn't fit is left out, a long list ends in "··· N more" (`render::fit_rows`), and a row too long ends in `…`. Settings shows "deleted after N days" from `wk_core::sessions::SESSION_FILE_DAYS`, which the hook's prune uses too.
   - **Toasts** expire after 3 seconds.

## Tests
- `crates/wk-tui/src/{state,source}.rs` unit tests.
- `crates/wk-tui/src/testutil.rs` has an in-process fake agent (a `UnixListener` thread) and short temporary roots.
- `crates/wk-tui/tests/goldens.rs`: goldens built from the design's sample data in the API's shape (fixtures only), plus cell checks of each screen's grid and colours.
