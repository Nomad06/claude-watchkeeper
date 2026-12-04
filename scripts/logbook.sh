#!/usr/bin/env bash
# logbook.sh: one short entry per session, so you can pick work up the next day.
#
#   logbook.sh write SID REASON   create or refresh the session's entry (REASON: ended, idle)
#   logbook.sh resume SID         print the command that resumes the session
#   logbook.sh path [DAYS_AGO]    print the markdown file for today (or N days ago)
#   logbook.sh recent [N]         latest N entries as JSON lines (for the menu bar)
#
# Files: ~/.claude/watchkeeper/logbook/YYYY-MM-DD.md, rebuilt from one JSON file per
# session in logbook/data/YYYY-MM-DD/. Kept logbook_days days (default 30).
# logbook_summary=ai adds a short summary written by a small Claude model from the end
# of the transcript (uses your Claude plan; off by default).

set -u
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=scripts/lib.sh
. "$HERE/lib.sh"
LOG="$ROOT/logbook"

safe_id() { case "$1" in ''|*[!A-Za-z0-9._-]*|.*) return 1 ;; esac; }
day_of() { date -r "$1" +%Y-%m-%d 2>/dev/null || date -d "@$1" +%Y-%m-%d; }

ai_summary() {  # ai_summary TRANSCRIPT: 4 short lines, or nothing
  local t="$1" claude tail
  [ -f "$t" ] || return 0
  claude="${WATCHKEEPER_CLAUDE:-$(command -v claude || echo "$HOME/.local/bin/claude")}"
  [ -x "$claude" ] || command -v "$claude" >/dev/null 2>&1 || return 0
  tail=$(tail -n 400 "$t" | jq -r 'select(.type == "user" or .type == "assistant")
          | (.message.content // "") | if type == "string" then . else (map(select(.type == "text") | .text) | join(" ")) end
          | select(length > 0) | gsub("\\s+"; " ") | .[0:600]' 2>/dev/null | tail -n 40 | tail -c 12000)
  [ -n "$tail" ] || return 0
  printf '%s\n' "$tail" | (cd "$ROOT" && WATCHKEEPER_CHILD=1 "$claude" -p --model haiku --no-session-persistence \
    "Below is the end of a coding session transcript. Write exactly four lines, plain text, no markdown:
Goal: <what the session was for>
Done: <what was finished>
Next: <what is left>
Blocked: <what blocks progress, or nothing>" 2>/dev/null) | head -n 4 | cut -c1-200
}

render() {  # render DAY: rebuild DAY.md from its JSON entries
  local day="$1" dir="$LOG/data/$1"
  if ! ls "$dir"/*.json >/dev/null 2>&1; then rm -f "$LOG/$day.md"; return 0; fi
  jq -s -r --arg day "$day" '
    def hm: if . then (strflocaltime("%H:%M")) else "?" end;
    def clean: tostring | gsub("[[:cntrl:]]"; " ");
    def q: "'"'"'" + (gsub("'"'"'"; "'"'"'\\'"'"''"'"'")) + "'"'"'";
    sort_by(.started_at // .ended_at)
    | "# Claude Code logbook · \($day)\n",
      (.[] |
        "## \(.started_at | hm) → \(.ended_at | hm) · \(.folder | clean) — \((.mission // .mission_guess // "untitled session") | clean)",
        "",
        "- **State:** \(.state // "?")" + (if .next then " · **Next:** " + (.next | clean) else "" end) + (if .reason == "idle" then " · _idle, still open_" else "" end),
        "- **Folder:** `\(.cwd | clean)`",
        "- **Resume:** `cd \(.cwd | q) && claude -r \(.session_id)`",
        (if .summary then "", (.summary | split("\n") | map("> " + clean) | join("\n")) else empty end),
        "")
  ' "$dir"/*.json >"$LOG/$day.md.tmp" && mv -f "$LOG/$day.md.tmp" "$LOG/$day.md"
}

write() {  # write SID REASON
  local sid="$1" reason="${2:-ended}" f t day old summary=""
  safe_id "$sid" || return 0
  f="$ROOT/sessions/$sid.json"; [ -f "$f" ] || return 0
  t=$(now); day=$(day_of "$t")
  mkdir -p "$LOG/data/$day"

  # One entry per session: drop an older copy (e.g. "idle" yesterday, "ended" today).
  for old in "$LOG"/data/*/"$sid.json"; do
    [ -f "$old" ] || continue
    [ "$old" = "$LOG/data/$day/$sid.json" ] && continue
    rm -f "$old"; render "$(basename "$(dirname "$old")")"
  done

  if [ "$(conf logbook_summary basic)" = ai ]; then
    summary=$(ai_summary "$(jq -r '.transcript_path // empty' "$f")")
  fi
  jq -c --argjson t "$t" --arg reason "$reason" --arg summary "$summary" '
    {session_id, cwd, mission, mission_guess, next, state, started_at,
     folder: ((.cwd // "") | split("/") | map(select(. != "")) | last // "session"),
     ended_at: (if $reason == "ended" then $t else (.turn_ended_at // $t) end),
     reason: $reason}
    + (if $summary != "" then {summary: $summary} else {} end)
  ' "$f" >"$LOG/data/$day/$sid.json.tmp" && mv -f "$LOG/data/$day/$sid.json.tmp" "$LOG/data/$day/$sid.json"
  render "$day"

  # Retention
  local keep; keep=$(conf_num logbook_days 30)
  find "$LOG" -name '*.md' -mtime +"$keep" -delete 2>/dev/null
  find "$LOG/data" -mindepth 1 -maxdepth 1 -type d -mtime +"$keep" -exec rm -rf {} + 2>/dev/null
}

resume() {  # resume SID: cd '<folder>' && claude -r <sid>
  local sid="$1" f
  safe_id "$sid" || return 1
  f=$(ls -t "$LOG"/data/*/"$sid.json" "$ROOT/sessions/$sid.json" 2>/dev/null | head -1)
  [ -n "$f" ] || return 1
  jq -r --arg sid "$sid" '"cd " + ("'"'"'" + ((.cwd // ".") | gsub("'"'"'"; "'"'"'\\'"'"''"'"'")) + "'"'"'") + " && claude -r " + $sid' "$f"
}

case "${1:-}" in
  write)  write "${2:-}" "${3:-ended}" ;;
  resume) resume "${2:-}" ;;
  path)   echo "$LOG/$(day_of $(( $(now) - ${2:-0} * 86400 ))).md" ;;
  recent) ls -t "$LOG"/data/*/*.json 2>/dev/null | head -n "${2:-8}" | while IFS= read -r e; do jq -c . "$e"; done ;;
  *)      echo "usage: logbook.sh write|resume|path|recent" >&2; exit 2 ;;
esac
