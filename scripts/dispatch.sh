#!/usr/bin/env bash
# dispatch.sh: timers for "call forwarding" (notifications) and the logbook.
#
#   dispatch.sh schedule SID EVENT     called by the hook after a state change
#   dispatch.sh watchkeeper-timer ...  a sleeping timer (started by schedule)
#   dispatch.sh check SID STAMP KIND LEVEL
#   dispatch.sh test-notify            send a test message to every configured channel
#   dispatch.sh pause MINUTES | resume
#
# A timer remembers the session's updated_at ("stamp") from when it was set. When it
# fires it acts only if the stamp is unchanged, i.e. nothing happened in between:
# replying to a session therefore cancels its pending notifications.
#
# Settings (~/.claude/watchkeeper/config):
#   notify=desktop,slack   channels; "none" turns notifications off (default: desktop)
#   notify_after=10        minutes a session waits on you before the first message
#   notify_repeat=30,90    reminders, in minutes since it started waiting
#   notify_done=0          1 = also tell you when a session finished
#   notify_detail=mission  mission: folder, mission, next step; minimal: folder only
#   notify_daily_max=20    at most this many messages a day
#   quiet_hours=           e.g. 22-8: no messages in that window
#   logbook_after=60       idle minutes before a session gets a logbook entry

set -u
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=scripts/lib.sh
. "$HERE/lib.sh"
SELF="$HERE/dispatch.sh"

safe_id() { case "$1" in ''|*[!A-Za-z0-9._-]*|.*) return 1 ;; esac; }

spawn_timer() {  # spawn_timer SID STAMP KIND LEVEL DUE
  if [ -n "${WATCHKEEPER_SYNC:-}" ]; then echo "timer $*" >>"$WATCHKEEPER_SYNC"; return 0; fi
  # Own process group + no hangup: survives the hook, the session and Ctrl+C in its terminal.
  ( set -m; nohup /bin/bash "$SELF" watchkeeper-timer "$@" >/dev/null 2>&1 </dev/null & ) >/dev/null 2>&1
}

ladder() {  # minutes of each notification level, one per line
  { conf_num notify_after 10; echo; conf notify_repeat "30,90" | tr ',' '\n'; echo; } | grep -E '^[0-9]+$' | sort -n -u
}

notify_worthy() {  # notify_worthy STATE
  case "$1" in
    needs-you|blocked) return 0 ;;
    done) [ "$(conf notify_done 0)" = 1 ] ;;
    *) return 1 ;;
  esac
}

claim() {  # claim SID STAMP KEY: take a step in the shared ping ledger. 1 only when it was taken already; a ledger that can't be written fails open (rule 6)
  local file="$ROOT/state/pings/$1@$2@$3"
  mkdir -p "$ROOT/state/pings" 2>/dev/null
  ( set -C; printf '%s bash\n' "$(now)" >"$file" ) 2>/dev/null && return 0
  [ -e "$file" ] && return 1
  return 0
}

schedule() {  # schedule SID EVENT
  local sid="$1" ev="$2" f stamp state first
  safe_id "$sid" || return 0
  [ -e "$ROOT/disabled" ] && return 0
  f="$ROOT/sessions/$sid.json"; [ -f "$f" ] || return 0
  stamp=$(jq -r '.updated_at // empty' "$f"); state=$(jq -r '.state // empty' "$f")
  case "$stamp" in ''|*[!0-9]*) return 0 ;; esac
  case "$ev" in
    Stop|Notification)
      if [ -n "$(channels)" ] && notify_worthy "$state"; then
        first=$(ladder | head -1)
        [ -n "$first" ] && spawn_timer "$sid" "$stamp" notify 1 $((stamp + first * 60))
      fi
      if [ "$ev" = Stop ]; then
        spawn_timer "$sid" "$stamp" logbook 0 $((stamp + $(conf_num logbook_after 60) * 60))
      fi
      ;;
    SessionEnd)
      claim "$sid" "$stamp" e || return 0
      if [ -n "${WATCHKEEPER_SYNC:-}" ]; then echo "logbook $sid ended" >>"$WATCHKEEPER_SYNC"
      else ( set -m; nohup /bin/bash "$HERE/logbook.sh" write "$sid" ended >/dev/null 2>&1 </dev/null & ) >/dev/null 2>&1
      fi
      ;;
  esac
}

timer() {  # timer SID STAMP KIND LEVEL DUE
  trap '' HUP
  local due="$5" n s
  safe_id "$1" || return 0
  case "$due" in ''|*[!0-9]*) return 0 ;; esac
  while :; do
    # Something happened (reply, new state, session gone, uninstalled): this timer is moot.
    [ -e "$ROOT/disabled" ] && return 0
    [ "$(jq -r '.updated_at // empty' "$ROOT/sessions/$1.json" 2>/dev/null)" = "$2" ] || return 0
    n=$(now); [ "$n" -ge "$due" ] && break
    s=$((due - n)); [ "$s" -gt 60 ] && s=60     # short naps: catches up quickly after the Mac wakes
    sleep "$s"
  done
  check "$1" "$2" "$3" "$4"
}

in_quiet_hours() {
  local q from to h; q=$(conf quiet_hours)
  case "$q" in [0-9]*-[0-9]*) ;; *) return 1 ;; esac
  from=${q%-*}; to=${q#*-}; h=$(date -r "$(now)" +%H 2>/dev/null || date -d "@$(now)" +%H); h=$((10#$h))
  if [ "$from" -le "$to" ]; then [ "$h" -ge "$from" ] && [ "$h" -lt "$to" ]
  else [ "$h" -ge "$from" ] || [ "$h" -lt "$to" ]; fi
}

may_send() {  # pause, quiet hours and the daily cap
  local p day count
  p=$(cat "$ROOT/state/pause_until" 2>/dev/null)
  case "$p" in ''|*[!0-9]*) ;; *) [ "$(now)" -lt "$p" ] && return 1 ;; esac
  in_quiet_hours && return 1
  day=$(date -r "$(now)" +%Y%m%d 2>/dev/null || date -d "@$(now)" +%Y%m%d)
  count=0; [ -f "$ROOT/state/sent-$day" ] && count=$(wc -l <"$ROOT/state/sent-$day" | tr -d ' ')
  [ "${count:-0}" -lt "$(conf_num notify_daily_max 20)" ]
}

record_send() {
  local day; day=$(date -r "$(now)" +%Y%m%d 2>/dev/null || date -d "@$(now)" +%Y%m%d)
  mkdir -p "$ROOT/state"; echo "$(now)" >>"$ROOT/state/sent-$day"
  find "$ROOT/state" -name 'sent-*' -mtime +3 -delete 2>/dev/null
  find "$ROOT/state/pings" -type f -mtime +8 -delete 2>/dev/null
}

send() {  # send TITLE PLAIN_BODY SLACK_TEXT
  local ch ok=1
  for ch in $(channels); do
    case "$ch" in
      desktop) notify_desktop "$1" "$2" && ok=0 ;;
      slack)   notify_slack "$3" && ok=0 ;;
    esac
  done
  return $ok
}

message() {  # message SESSION_FILE -> prints 3 lines: title, plain body, slack text
  local mins=$(( ($(now) - $(jq -r '.updated_at' "$1")) / 60 ))
  jq -r --arg detail "$(conf notify_detail mission)" --argjson mins "$mins" '
    def clean: tostring | gsub("[[:cntrl:]]"; " ");
    def esc: clean | gsub("&"; "&amp;") | gsub("<"; "&lt;") | gsub(">"; "&gt;");
    ((.cwd // "") | split("/") | map(select(. != "")) | last // "session") as $folder
    | (if .state == "blocked" then {icon: "⛔", what: "is blocked"}
       elif .state == "done" then {icon: "✅", what: "finished"}
       else {icon: "✋", what: "needs you"} end) as $s
    | (if $mins >= 60 then "\($mins / 60 | floor)h" + (if $mins % 60 > 0 then " \($mins % 60)m" else "" end) else "\($mins)m" end) as $ago
    | (if $detail == "minimal" then null else (.mission // .mission_guess // null) end) as $mission
    | (if $detail == "minimal" then null else (.mission // null) end) as $smission   # Slack: status-line text only, never your prompt
    | (if $detail == "minimal" then null else (.next // null) end) as $next
    | "\($s.icon) Claude \($s.what) · \($folder | clean)",
      ([($mission | if . then clean else empty end), "waiting \($ago)", ($next | if . then "next: " + clean else empty end)] | join(" — ")),
      ("\($s.icon) *\($folder | esc)*" + (if $smission then " · " + ($smission | esc) else "" end)
        + " — \($s.what), waiting \($ago)" + (if $next then "\nNext: " + ($next | esc) else "" end))
  ' "$1"
}

check() {  # check SID STAMP KIND LEVEL
  local sid="$1" stamp="$2" kind="$3" level="$4" f cur state title body slack
  safe_id "$sid" || return 0
  f="$ROOT/sessions/$sid.json"; [ -f "$f" ] || return 0
  [ -e "$ROOT/disabled" ] && return 0
  cur=$(jq -r '.updated_at // empty' "$f")
  [ "$cur" = "$stamp" ] || return 0                 # something happened since: cancelled
  state=$(jq -r '.state // empty' "$f")
  case "$kind" in
    notify)
      notify_worthy "$state" || return 0
      [ -e "$ROOT/state/muted/$sid" ] && return 0     # muted session: no ping, no reminder
      [ -n "$(channels)" ] || return 0
      claim "$sid" "$stamp" "n$level" || return 0
      if may_send; then
        { IFS= read -r title; IFS= read -r body; slack=$(cat); } < <(message "$f")
        send "$title" "$body" "$slack" && record_send
      fi
      # Next reminder: the first level still in the future (after a long sleep, skip the missed ones).
      local i=0 m
      for m in $(ladder); do
        i=$((i + 1))
        if [ "$i" -gt "$level" ] && [ $((stamp + m * 60)) -gt "$(now)" ]; then
          spawn_timer "$sid" "$stamp" notify "$i" $((stamp + m * 60)); break
        fi
      done
      ;;
    logbook)
      case "$state" in working) return 0 ;; esac
      claim "$sid" "$stamp" l || return 0
      if [ -n "${WATCHKEEPER_SYNC:-}" ]; then echo "logbook $sid idle" >>"$WATCHKEEPER_SYNC"
      else /bin/bash "$HERE/logbook.sh" write "$sid" idle; fi
      ;;
  esac
}

claim_cmd() {  # claim_cmd SID STAMP KEY: refuses anything that is not a ledger name
  safe_id "$1" || return 1
  case "$2" in ''|*[!0-9]*) return 1 ;; esac
  case "$3" in
    l|e) ;;
    n*|q*) case "${3#?}" in ''|*[!0-9]*) return 1 ;; esac ;;
    *) return 1 ;;
  esac
  claim "$1" "$2" "$3"
}

test_notify() {
  local ch rc=0 any=0
  for ch in $(channels); do
    any=1
    case "$ch" in
      desktop) if notify_desktop "⚓ Watchkeeper" "Test notification: this is how a waiting session will look."; then echo "desktop: sent"; else echo "desktop: failed"; rc=1; fi ;;
      slack)   if notify_slack "⚓ *Watchkeeper* is connected. You will get a message here when a Claude Code session waits for you."; then echo "slack: sent"; else echo "slack: failed"; rc=1; fi ;;
    esac
  done
  [ "$any" = 1 ] || { echo "notifications are off"; return 1; }
  return $rc
}

case "${1:-}" in
  schedule)          schedule "${2:-}" "${3:-}" ;;
  watchkeeper-timer) shift; timer "$@" ;;
  check)             shift; check "$@" ;;
  claim)             claim_cmd "${2:-}" "${3:-}" "${4:-}" ;;
  test-notify)       test_notify ;;
  pause)             mkdir -p "$ROOT/state"; echo $(( $(now) + ${2:-60} * 60 )) >"$ROOT/state/pause_until" ;;
  resume)            rm -f "$ROOT/state/pause_until" ;;
  *)                 echo "usage: dispatch.sh schedule|check|claim|test-notify|pause|resume" >&2; exit 2 ;;
esac
