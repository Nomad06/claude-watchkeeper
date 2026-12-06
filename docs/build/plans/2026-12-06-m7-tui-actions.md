# M7: Terminal App (Actions)

Branch: `m7-tui-actions` (stacked on `m6-tui-readonly`, PR #9 target)

## Goal
Make every read-only key and interactive screen from M6 live and actionable (`jump`, `mute`, `pause`, `copy` with OSC 52 over SSH, `:` command palette, `?` help overlay, `3 Signals`, and `4 Settings & Doctor`), while keeping `r reply`, `Allow once`, `Deny`, and `03-permission-prompt` strictly gated behind M9.

## Architecture
1. **Clipboard (`crates/wk-tui/src/clipboard.rs`)**:
   - Uses `wk_core::jump::copy_text` (`pbcopy` / `wl-copy` / `xclip` / `xsel`) locally, falling back to an OSC 52 escape sequence (`\x1b]52;c;<b64>\x07`) on SSH sessions (`SSH_TTY` / `SSH_CONNECTION` / `SSH_CLIENT`) or when no local clipboard utility succeeds.
2. **Model & Source (`crates/wk-tui/src/{model,source}.rs`)**:
   - Extends `SignalsItem` with `last_test_at`, `scheduled[]`, `sent[]`, `quiet_catchup[]`.
   - Adds `SettingItem`, `DoctorCheckItem`, `DataStatsItem` + parsers (`config_list`, `doctor`, `data_stats`) and direct-file fallback loaders.
   - Dispatches M7 actions over `agent.sock` with local fallbacks (`state/muted/`, `state/pause_until`, `settings::write`, `jump::jump`, `jump::open_tab`).
3. **State & Renderers (`crates/wk-tui/src/{state,render/{signals,settings,overlay}}.rs`)**:
   - Screens `04-command-palette`, `06-signals`, `07-settings`, plus `?` Help overlay.
   - Strict mode isolation in `Filter`, `Palette`, and `ValueEdit`.
