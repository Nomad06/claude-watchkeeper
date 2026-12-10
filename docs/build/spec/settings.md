# Spec: settings

Every setting, where it lives, its default, and which control shows it. Screens: `docs/design/menubar/n1-notification-settings.html` (Mac settings window) and `docs/design/tui/07-settings.html` (terminal app).

The config file is `~/.claude/watchkeeper/config`: `key=value` lines and `#` comments. The bash reader (`conf` in `scripts/lib.sh`) strips spaces and quotes from values, so **no value may contain a space**. Every writer (bash, Rust, Swift) goes through one validated path: `watchkeeper config set` (M1), which also keeps comments and unknown keys.

## 1. Existing keys (keep names and meaning)

| Key | Default | Values | Shown in |
|-----|---------|--------|----------|
| `stale_minutes` | `15` | minutes | Settings › General |
| `enforce_footer` | `0` | `0` / `1` | Settings › Status line |
| `notify` | `desktop` | `desktop`, `slack`, `desktop,slack`, `none`; also the legacy `macos` (counts as `desktop`), in any order and with repeats; `both` is refused | N1 "Send to" switches |
| `notify_after` | `10` | minutes | N1 Reminders, first step (when `notify_steps` is unset) |
| `notify_repeat` | `30,90` | minutes, comma separated | N1 Reminders, later steps (when `notify_steps` is unset) |
| `notify_done` | `0` | `0` / `1` | N1 "finishes" |
| `notify_detail` | `mission` | `mission` / `minimal` | N1 "What a message shows" |
| `notify_daily_max` | `20` | number | N1 "At most per day" |
| `quiet_hours` | empty | `22-8` (hours); new writers may use `22:00-08:00` and readers must accept both | N1 Quiet hours |
| `logbook_after` | `60` | idle minutes | Settings › Logbook |
| `logbook_days` | `30` | days | Settings › Logbook |
| `logbook_summary` | `basic` | `basic` / `ai` | Settings › Logbook |

## 2. New keys

| Key | Default | Values | Shown in | Milestone |
|-----|---------|--------|----------|-----------|
| `notify_on` | `question,permission,blocked` | any of those, comma separated | N1 "Ping me when a session" (finishes stays `notify_done`) | M2 |
| `notify_steps` | unset → built from `notify_after`, `notify_repeat` and `notify` | `10:desktop,30:desktop+slack,90:desktop+slack+focus` | N1 Reminders editor | M2 |
| `notify_sound` | `Glass` | a system sound name, or `none` | N1 "Sound" | M5 |
| `native_notifications` | `auto` | `auto` / `off` | the terminal app's Settings (from M7) and `watchkeeper config set`; not in the Mac app's Settings window (`off` = AppleScript notifications instead of Mac app banners) | M5 |
| `quiet_all_day` | empty | days, e.g. `sat,sun` | N1 day chips (highlighted = quiet all day) | M2 |
| `slack_mode` | `webhook` | `webhook` / `app` | Slack setup | M8 |
| `digest` | `off` | `HH:MM` or `off` | Settings › Logbook | M8 |
| `reply` | `0` | `0` / `1` | Settings › General (hidden until M9 works) | M9 |

Accepted values and error words for the three M2 keys (`watchkeeper config set` and the agent's `config_set` use the same ones):

| Key | Accepts | Error words |
|-----|---------|-------------|
| `notify_on` | a comma list of `question`, `permission`, `blocked`, in any order, repeats allowed; an empty or invalid stored value means all three | `Use question, permission or blocked, separated by commas` |
| `notify_steps` | a comma list of `M:CH[+CH…]`: `M` is a whole number of at most 9 digits (stored without leading zeros), `CH` is `desktop`, `slack` or `focus`, with at least one of `desktop` or `slack`, and no minute twice | `Use steps like 10:desktop,30:desktop+slack` |
| `quiet_all_day` | a comma list of `mon`…`sun` | `Use days like sat,sun` |

Channels in a step, and in a folder rule, are always intersected with `notify`, the master switch: `notify=none` pings nothing.

How `notify_steps` works:
- Each step is `minutes:channels`. Channels are joined with `+`; `focus` marks a step that breaks through Focus.
- If it's unset, the steps are built from the old keys: `notify_after:{notify}` followed by each `notify_repeat` value with `{notify}`.
- Saving in the N1 editor writes `notify_steps` and leaves the old keys as they are.

## 3. Folder rules (`~/.claude/watchkeeper/rules`, new in M2)

One rule per line. `#` starts a comment. Fields are separated by whitespace (M2).

```
# folder   when    channels
infra      now     desktop,slack
site       never
```

- `folder` is the folder name (the last part of the session's path): any run of non-space characters, where `*` matches any run of characters. Matching is case-sensitive.
- `when` is `now` or `never`. The channels are optional (default: `notify`).
- `now` means one step at 0 minutes, using the given channels.
- `never` means no pings for that folder; the menu still shows the session.
- A line that doesn't parse is ignored.
- `rules_set` (the agent) refuses such a line with `Use a folder name or pattern, then now or never, then optional channels like desktop,slack`.
- The first matching line wins.
- Shown in N1 under "Rules for some folders".

## 4. Secrets
- Slack webhook link (today): name `slack-webhook`.
- Slack app tokens (M8): `slack-bot-token` (`xoxb-…`), `slack-app-token` (`xapp-…`), `slack-channel` (channel ID).
- Storage: macOS Keychain, or on Linux a file only the user can read (`secret_get` / `secret_set` in `scripts/lib.sh`).
- Never write a secret to the config file, a log, the events log, or a command line.

## 5. How each surface edits settings
- **Terminal app (07):** shows every key in its group. Editing goes through `watchkeeper config set KEY VALUE`, which validates. Changed-from-default keys get a dot. `d` resets to the default.
- **Mac settings window (N1):** each control maps to a key above. It writes through the agent (`config_set`). The preview at the bottom follows `notify_detail` live.
- **Validation errors** appear next to the control, in words: "Use minutes between 1 and 600". Never save a value the bash reader can't read.
