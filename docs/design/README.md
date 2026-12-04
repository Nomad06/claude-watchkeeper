# watchkeeper design

Sixteen screens for watchkeeper 1.0, as static HTML (no build, no scripts) with a PNG of each. Open `index.html` to browse them. In each set, the tabs and highlighted rows link screens together.

The build plan is in `../build/IMPLEMENTATION.md`.

## Terminal app — `tui/` (1280×800, about 164×34 cells)

| File | Screen |
|------|--------|
| `01-watch.html` | Watch: every session, grouped; the selected one shows its last reply, next step and pings |
| `02-session.html` | Session: transcript tail, state history, pings, attach and resume, reply box |
| `03-permission-prompt.html` | Answer a permission prompt (overlay on Watch) |
| `04-command-palette.html` | `:` palette: jump, act, resume (overlay on Watch) |
| `05-logbook.html` | Logbook: days, entries, AI summary, 14-day overview |
| `06-signals.html` | Signals: channels, reminders, limits, scheduled and sent |
| `07-settings.html` | Settings: every config key, plus doctor |
| `08-small-terminals.html` | 80×24 layout, tmux status line, `status` and `next` |

## Menu bar app and notifications — `menubar/`

| File | Size | Screen |
|------|------|--------|
| `m1-icon.html` | 880×700 | Menu bar icon in every state, light and dark |
| `m2-sessions.html` | 480×820 | Menu: sessions with row actions |
| `m3-session-and-permission.html` | 940×820 | Menu: one session (reply box), and a permission prompt |
| `m4-logbook.html` | 480×820 | Menu: logbook |
| `m5-edge-states.html` | 1360×620 | Menu: nothing running, paused or daily limit, quiet hours, needs fixing |
| `n1-notification-settings.html` | 1040×1260 | Settings window, Notifications section |
| `n2-desktop-notifications.html` | 1280×1040 | Every Mac banner, dark appearance, Linux |
| `n3-slack-messages.html` | 1280×1120 | Every Slack message: threads, edits, folder only, daily summary |

The desktop color, the menu bar strip and clock, and the chat window around the Slack messages are scenery. Don't build them.

## Shared

- `tokens.json`: all values (colors with xterm-256 fallbacks, type, sizes, glyphs, keys, notification styles).
- `icons/`: the anchor (menu bar template icon, app icon glyph) and the five state glyphs as SVG.
- The menu and banners use the system font in the real app; the HTML uses Inter as a stand-in. Mono text is JetBrains Mono in the HTML, the terminal's font or SF Mono in the apps.

## Visual rules
- **One meaning per state, everywhere:**

  | State | Symbol | Color |
  |-------|--------|-------|
  | needs you | ▲ | amber |
  | blocked | ■ | salmon |
  | done | ✓ | green |
  | working | ● | cyan |
  | idle | ○ | grey |

  Stale is shown by the age in orange. Every state has a symbol and a word, never color alone.
- **Order everywhere:** needs you and blocked first, then done, idle, working; the longest wait comes first inside a group.
- **Amber marks the one thing to look at:** the count, the primary button, the active tab, the cursor.
- **Slack keeps emoji** (✋ ⛔ ✅ 📓), because there is no color there. Everything else uses the drawn symbols.
- **Sample data only:** every name, time and number here is made up.
