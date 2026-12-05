#!/usr/bin/env bash
# watchkeeper.sh: Claude Code hook that keeps one small JSON file per session
# in ~/.claude/watchkeeper/sessions/<session_id>.json up to date.
#
# Called with the hook event name as $1 (see hooks/hooks.json):
#   SessionStart       record the session; add the status-footer rule (not in `claude -p` runs)
#   UserPromptSubmit   state = working
#   Notification       permission prompt -> state = needs-you
#   PostToolUse        clear the permission state once the tool ran (fast no-op otherwise)
#   Stop               read the footer ⟦mission⟧ ⟦state⟧ ⟦next⟧ from Claude's last reply
#   SessionEnd         state = ended
# After Stop, Notification and SessionEnd it asks dispatch.sh to set timers for
# notifications ("call forwarding") and the logbook.
#
# Settings: ~/.claude/watchkeeper/config, one "key=value" per line:
#   enforce_footer=1      if a reply lacks the footer, ask Claude once to add it
# Environment knobs (win over the config file):
#   WATCHKEEPER_DIR       data folder (default ~/.claude/watchkeeper)
#   WATCHKEEPER_ENFORCE=1 same as enforce_footer=1
#   WATCHKEEPER_FORCE=1   add the footer rule even in `claude -p` / SDK runs
#   WATCHKEEPER_CHILD=1   do nothing (for hooks that start their own `claude -p`)
#
# Nothing here talks to the network. Output goes to stdout only on purpose:
# SessionStart context and the optional Stop "block" answer. Anything printed
# on UserPromptSubmit would be added to Claude's context, so that stays silent.

set -u
[ -n "${WATCHKEEPER_CHILD:-}" ] && { cat >/dev/null; exit 0; }

# Hand over to the native binary when there is one (WATCHKEEPER_BASH_HOOK=1 forces this script).
WK_BIN="${WATCHKEEPER_BIN:-${WATCHKEEPER_DIR:-$HOME/.claude/watchkeeper}/bin/watchkeeper}"
if [ -z "${WATCHKEEPER_BASH_HOOK:-}" ] && [ -f "$WK_BIN" ] && [ -x "$WK_BIN" ]; then
  shopt -s execfail   # a binary that can't start falls through to the bash hook below
  # shellcheck disable=SC2093
  WATCHKEEPER_SCRIPTS="$(cd "$(dirname "$0")" && pwd)" exec "$WK_BIN" hook "${1:-}"
  shopt -u execfail
fi

ROOT="${WATCHKEEPER_DIR:-$HOME/.claude/watchkeeper}"
DIR="$ROOT/sessions"
export PATH="$ROOT/bin:$PATH:/usr/bin:/opt/homebrew/bin:/usr/local/bin"   # jq fallback locations
event="${1:-}"

conf() {  # conf KEY: value from the config file, "" if unset
  sed -n "s/^[[:space:]]*$1[[:space:]]*=[[:space:]]*//p" "$ROOT/config" 2>/dev/null | tail -1 | sed 's/[[:space:]]*#.*$//' | tr -d "\"' \r"
}

# PostToolUse fires on every tool call: leave before parsing anything unless
# some session is waiting on a permission prompt.
if [ "$event" = PostToolUse ]; then
  grep -lq '"reason": *"permission"' "$DIR"/*.json 2>/dev/null || { cat >/dev/null; exit 0; }
fi

input=$(cat)
command -v jq >/dev/null || exit 0
sid=$(jq -r '.session_id // empty' <<<"$input" 2>/dev/null)
case "$sid" in ''|*/*|.*) exit 0 ;; esac          # missing or unsafe as a file name
mkdir -p "$DIR"
f="$DIR/$sid.json"
old=$(cat "$f" 2>/dev/null); [ -n "$old" ] || old='{}'
now=$(date +%s)

new=$(jq -c -n --argjson old "$old" --argjson in "$input" --arg ev "$event" --argjson now "$now" '
  def clip(n): if type == "string" then (gsub("\\s+"; " ") | ltrimstr(" ") | rtrimstr(" ")
                 | if length > n then .[0:n-1] + "…" else . end) else . end;
  def field(k): [scan("⟦" + k + ":\\s*([^⟧]*)⟧")] | last | if . == null then null else .[0] | clip(80) end;

  ($old + {session_id: $in.session_id, cwd: ($in.cwd // $old.cwd),
           transcript_path: ($in.transcript_path // $old.transcript_path), updated_at: $now}) as $b

  | if $ev == "SessionStart" then
      $b + {state: ($old.state // "idle"), started_at: ($old.started_at // $now), source: $in.source} | del(.reason)

    elif $ev == "UserPromptSubmit" then
      $b + {state: "working", turn_started_at: $now}
      + (if ($old.mission_guess // null) == null then {mission_guess: ($in.prompt | clip(60))} else {} end)
      | del(.reason)

    elif $ev == "Notification" then
      if (($in.notification_type // "") == "permission_prompt") or (($in.message // "") | test("permission"; "i"))
      then $b + {state: "needs-you", reason: "permission", notified_at: $now}
      else $old end

    elif $ev == "PostToolUse" then
      if $old.reason == "permission" then $b + {state: "working"} | del(.reason) else $old end

    elif $ev == "Stop" then
      ($in.last_assistant_message // "") as $msg
      | ($msg | field("state") | if . == null then null
          else ((ascii_downcase | capture("^(?<s>done|needs-you|blocked|working)") | .s) // "unknown") end) as $st
      | $b + {turn_ended_at: $now, footer: ($st != null)}
      + (($msg | field("mission")) as $m | if $m then {mission: ($m | clip(60))} else {} end)
      + (($msg | field("next"))    as $n | if $n then {next: $n} else {} end)
      + {state: (if ($st // "") | test("^(done|needs-you|blocked|working)$") then $st else "idle" end)}
      | del(.reason)

    elif $ev == "SessionEnd" then
      $b + {state: "ended", ended_reason: $in.reason} | del(.reason)

    else $old end
' 2>/dev/null) || exit 0

# Scripted `claude -p` runs carry "sdk": true; any other event clears it (as the native hook does).
entry="${CLAUDE_CODE_ENTRYPOINT:-cli}"
if [ "${entry#sdk}" != "$entry" ] && [ -z "${WATCHKEEPER_FORCE:-}" ]; then
  new=$(jq -c '. + {sdk: true}' <<<"$new" 2>/dev/null) || exit 0
else
  new=$(jq -c 'del(.sdk)' <<<"$new" 2>/dev/null) || exit 0
fi

tmp="$f.$$"
printf '%s\n' "$new" >"$tmp" && mv -f "$tmp" "$f"

# Notifications and logbook: let the dispatcher set its timers, but only when this
# event really changed the session (Claude Code repeats some notifications).
case "$event" in
  Stop|Notification|SessionEnd)
    # scripted `claude -p` runs: no reminders, no logbook
    if [ "$new" != "$(jq -c . <<<"$old" 2>/dev/null)" ] && { [ "${entry#sdk}" = "$entry" ] || [ -n "${WATCHKEEPER_FORCE:-}" ]; }; then
      /bin/bash "$(cd "$(dirname "$0")" && pwd)/dispatch.sh" schedule "$sid" "$event" >/dev/null 2>&1 </dev/null
    fi
    ;;
esac

case "$event" in
  SessionEnd)
    rm -f "$ROOT/state/muted/$sid"                    # mute lasts until the session ends
    ;;
  SessionStart)
    rm -f "$ROOT/disabled"                            # left by the uninstaller; we are installed again
    find "$DIR" -name '*.json' -mtime +7 -delete 2>/dev/null
    # `claude -p` and SDK runs report CLAUDE_CODE_ENTRYPOINT=sdk-*; their output is
    # often read by scripts, so they do not get the footer rule.
    entry="${CLAUDE_CODE_ENTRYPOINT:-cli}"
    if [ "${entry#sdk}" = "$entry" ] || [ -n "${WATCHKEEPER_FORCE:-}" ]; then
      cat <<'EOF'
## Session status footer (watchkeeper)
End every reply to the user with exactly one final line, outside any code block:
⟦mission: <what this whole session is for, ≤6 words, keep it stable>⟧ ⟦state: done|needs-you|blocked|working⟧ ⟦next: <≤10 words>⟧
- done: the task you were given is finished
- needs-you: you asked the user a question or need a decision or approval
- blocked: you cannot continue without something external (access, a fix elsewhere)
- working: you will continue on your own (e.g. a background task is still running)
Write this line in plain words even in terse or compressed reply styles. Never compress, translate or drop it.
EOF
    fi
    ;;
  Stop)
    enforce="${WATCHKEEPER_ENFORCE:-$(conf enforce_footer)}"
    if [ -n "$enforce" ] && [ "$enforce" != 0 ] \
       && [ "$(jq -r '.stop_hook_active // false' <<<"$input")" != true ] \
       && ! jq -r '.last_assistant_message // ""' <<<"$input" | grep -qE '⟦(mission|state|next):'; then
      jq -nc '{decision: "block", reason: "Add the session status footer line (⟦mission: …⟧ ⟦state: …⟧ ⟦next: …⟧) and nothing else."}'
    fi
    ;;
esac
exit 0
