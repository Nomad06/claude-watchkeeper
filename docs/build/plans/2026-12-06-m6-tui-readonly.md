# M6: Terminal App (Read-Only)

Branch: `m6-tui-readonly` (stacked on `m5-notifications`, PR #8 target)

## Goal
Implement the read-only full-screen terminal UI (`watchkeeper` with no arguments) powered by `wk-tui` (`ratatui` + `crossterm`, zero async runtime) using generated tokens from `docs/design/tokens.json`.

## Architecture
1. **Tokens (`docs/design/tokens.json` + `crates/xtask`)**:
   - Give the `terminal.color.*.ansi256` values native plan Part A item 8 names distinct values, keeping the palette's order: `background` 233, `tab_bar` 234, `surface` 235, `border_faint` 236, `selection` 237, `border` 238, `meter_empty` 239. No two of background, surface and tab_bar match, and border_faint differs from selection, surface (tui/03 draws it on surface) and border.
   - Add `command_block`, `scrim`, `palette_border`, box glyphs (`┌─┐│└┘`), `dashed_rule` (`╌`), `sparkline` (`▁▂▃▄▅▆▇█`), and set the `meter_empty` glyph to `█` (item 8).
   - Generate `crates/wk-tui/src/tokens.rs` alongside `macos/Sources/WatchkeeperCore/Tokens.swift` via `cargo xtask tokens` (checked in CI via `--check`).
2. **Data & Fallback (`crates/wk-tui/src/{model,source}.rs`)**:
   - Subscribes to `agent.sock` on a std background thread and falls back seamlessly to direct reads via `wk_core` when no agent is running.
3. **Read-Only Screens & Responsive Widths (`crates/wk-tui/src/{state,render/*.rs}`)**:
   - `01-watch` (`>= 120` cols), `02-session` (without reply box pre-M9), `05-logbook`, `08-small-terminals` (`80..120` cols) and narrow (`< 80` cols), plus empty/problem states and read-only `Signals`/`Settings` tabs.
   - Supports `TrueColor`, `Ansi256`, and `NO_COLOR`.
4. **CLI & Budgets (`crates/watchkeeper`, `tests/perf.sh`)**:
   - `watchkeeper` (no args) launches `wk_tui::run` when attached to a TTY, or exits 1 with a helpful message otherwise.
   - `watchkeeper tui --render-once WxH` renders one frame from disk/agent for deterministic `tests/perf.sh` RSS verification (`<= 20 MiB` at `164x34`), while keeping release binary `<= 8 MiB` and `hook Stop` `<= 5 MiB`.
   - That RSS number is a one-shot measurement: a fresh process that loads the data once and draws one frame. It does not measure a running terminal app (event loop, agent subscription, transcript reads as the selection moves). A live session's RSS at 164×34 is checked by hand (see the PR's manual checklist) until `tests/perf.sh` can drive a pseudo-terminal.
