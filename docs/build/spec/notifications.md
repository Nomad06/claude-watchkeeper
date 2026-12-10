# Spec: notifications

Exact words, buttons and behaviour for every notification. Screens: `docs/design/menubar/n2-desktop-notifications.html` (Mac and Linux) and `n3-slack-messages.html` (Slack). Values: `docs/design/tokens.json` → `notification`.

Placeholders: `{folder}` is the session's folder name, `{mission}` and `{next}` come from the status line, `{wait}` is the waiting time, `{cmd}` is the command of a permission prompt: for a `Bash` call its command, for any other tool only the tool's name, so a file path never shows.

Formatting rules:
- Times are written `10m`, `1h 5m`.
- Leave out any part whose value is missing, together with its separator.
- With `notify_detail=minimal`, drop `{mission}`, `{next}` and `{cmd}` everywhere, and in Slack app mode the `In {terminal label}` context line and the Mute button: Slack gets only the folder name and the waiting time.

## 1. What triggers a ping

| Event | Trigger | Steps |
|-------|---------|-------|
| needs you | a question, or the status line says needs-you | `notify_steps` |
| permission | a permission prompt (`reason: permission`) | `notify_steps` |
| blocked | the status line says blocked | `notify_steps` |
| finished | becomes done, only if `notify_done=1` | once, no reminders |
| daily summary | `digest=HH:MM` (Slack only) | once a day |

Open (M2): both senders still send reminders for a finished session, as `dispatch.sh` always has. Switching both to 'once' together is an open item for the maintainer.

## 2. Mac banners (Watchkeeper.app, M5)

All banners share these settings:
- **App icon:** the anchor on `#1C1A17`.
- **State tile on the right:** an image attachment from `tokens.json` → `notification.state_tile`.
- **Request identifier:** `wk.<sid>`. A new banner for the same session replaces the earlier one.
- **Thread identifier:** `wk.<sid>`.
- **Clicking the banner body:** jumps to the session's terminal.

| Event | Title | Subtitle | Body | Actions | Sound | Level |
|-------|-------|----------|------|---------|-------|-------|
| needs you, first | `{folder} needs you` | `{mission}` | `Waiting {wait} · Next: {next}` | Reply*, Jump, Mute | `notify_sound` | active |
| needs you, question known | `{folder} needs you` | — | the question, from the last reply, max 2 lines | Reply*, Jump, Mute | as above | active |
| permission | `{folder} wants to run a command` | `{cmd}` (monospace if possible) | `{mission} · waiting {wait}` | Allow once*, Deny*, Show | as above | active |
| blocked | `{folder} is blocked` | `{mission}` | `Waiting {wait} · {next}` | Jump, Mute | as above | active |
| reminder | `{folder} is still waiting · {wait}` | `{mission}` | `Last reminder at {time}` (leave out on the last step) | same as the first ping | none | passive |
| last reminder with "Through Focus" | `{folder} has waited {wait}` with the label TIME SENSITIVE | — | `{mission} · {next}` | Jump, Mute | `notify_sound` | time-sensitive |
| finished | `{folder} finished` | `{mission}` | `Took {duration} · Next: {next}` | Jump, Logbook | `notify_sound` | passive |
| several at once | `{n} sessions need you` | — | `infra 41m · docs 12m · billing 3m` (longest first) | — | none | active |

\* Reply, Allow once and Deny appear only when replying works for that session (M9, `reply=1`). Before that, the categories leave them out. Never show a button that can't work.

Rules:
- Play a sound only on the first ping of a session, or on a step marked "Through Focus".
- Replying or answering anywhere (terminal, menu, banner) removes the session's delivered banners.
- When the app isn't running, the agent falls back to today's AppleScript notification (title and body only, no buttons).
- Dark appearance: same content, `tokens.json` → `notification.banner_dark`. The system draws the banner; the app only supplies content and the attachment.

## 3. Linux (agent, M5)

Sent with `notify-send` (no D-Bus library).

| Field | Content |
|-------|---------|
| App name | `Watchkeeper` |
| Summary | same as the Mac title |
| Body | `{mission} · waiting {wait}`; a finished turn: `{mission} · took {duration}` |
| Actions | `Jump`, only for a session that can jump right now and where `notify-send` lists `--action`. No `Reply`: a banner can't open a terminal window without guessing the emulator |
| Replaces | a session's earlier notification (use its notification id) |

## 4. Slack

Two modes. Both are opt-in, and the setup asks which one.

### Webhook mode (today, keep it)
One new message per ping: no threads, no edits, no buttons. Text as today:

```
✋ *{folder}* · {mission} — needs you, waiting {wait}
Next: {next}
```

Blocked uses `⛔` and `is blocked`. Finished uses `✅` and `finished`. Escape `&`, `<` and `>` in every value (`slack_escape` in `scripts/lib.sh`).

`{wait}` reads `10m`, `1h 6m`, `2h` (M2: `dispatch.sh` and the agent write it the same way).

### App mode (new, M8)
A Slack app with a bot token. Buttons work through Socket Mode, which the agent opens from your computer, so no public server is needed. The manifest is in `slack-app-manifest.yml`.

| Moment | What is posted | Where |
|--------|----------------|-------|
| first ping | `✋ *{folder}* · {mission} — needs you, waiting {wait}` / `Next: {next}` / context `In {terminal label}` / button `Mute this session` | new message in the channel |
| permission | `✋ *{folder}* · {mission} — wants to run a command, waiting {wait}` / `{cmd}` as code / context `Permission prompts are answered on your computer, never from Slack.` | new message |
| blocked | `⛔ *{folder}* · {mission} — blocked, waiting {wait}` / `Next: {next}` / context / button | new message |
| reminder | `Still waiting · {wait}. Last reminder at {time}.` | reply in that message's thread |
| answered | edit the first message (add the chip line `Answered at {time}, after {wait}`) and post `✅ Answered after {wait}. No more pings for this one.` in the thread | edit + thread |
| finished | `✅ *{folder}* · {mission} — finished after {duration}` / `Next: {next}` / context `Sent because "finishes" is turned on` | new message |
| daily summary | `📓 *Logbook · {Day D Mon}* — {n} sessions, {d} done, {o} still open`, then one line per entry: `{emoji} *{folder}* — {mission} → {next}` or `· still open` / context `Daily summary at {digest} · turn it off in Settings › Logbook` | new message |
| minimal detail | `✋ *{folder}* — needs you, waiting {wait}`, the header line only: no `In {terminal label}` context line and no button (`n3` "Folder only") | as above |

Button `Mute this session` mutes that session's pings, like `m` in the terminal app. It is the only Slack button. Slack can never reply to a session or approve a command.

The button works only while the agent's Socket Mode connection is up, so (M8) it is posted only when that connection has said hello, and only on the needs you and blocked first pings (never on a permission prompt or a finish, and never with `notify_detail=minimal`). Otherwise the message goes out without it. Its value is a random token that the agent maps back to the session through its own `slack_posted` event; the session id never goes to Slack.

When the answered edit, its thread reply or the daily summary fails, the agent tries the failed part again 5 minutes later, 3 tries in all; the chip and the reply still show the answer's time and wait. The daily summary counts ended sessions as done, and leaves out a folder whose rule is `never` or whose rule's channels leave out Slack.

In app mode the webhook link, if there is one, stays: the bash timers (no agent running) still send through it in webhook form. A failed app setup keeps it too, and Slack stays in webhook mode. `doctor` reports both.

Slack never receives prompts, the transcript, code, paths, or anything else not listed above. The context line names the terminal tab only (for example `In iTerm2 tab 3`), never a path.

## 5. Copy rules
- Use the folder name, never the full path.
- Write `needs you`, never `needs-you`, in anything people read.
- Never more than two lines of the last reply. Cut at a word boundary and add `…`.
- English only for now. Keep all strings in one place per codebase, so they can be translated later.
