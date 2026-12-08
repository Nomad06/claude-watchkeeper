#!/usr/bin/env bash
# tests/simulate-day.sh: one made-up working day through `watchkeeper agent --once`.
# Three sessions change over 2026-12-04 (UTC); the agent runs every 5 minutes from
# 09:00 to 18:00. The script prints the day's events file and exits 1 unless the
# pings, skips and logbook entries are exactly the expected ones.
# Fakes only: no network, no real Claude Code, no real notifications. Run:
#   WATCHKEEPER_BIN=target/release/watchkeeper tests/simulate-day.sh
set -u
cd "$(dirname "$0")/.." || exit 1
# shellcheck source=tests/guard.sh
. tests/guard.sh
guard_env

if [ -z "${WATCHKEEPER_BIN:-}" ]; then
  echo "tests/simulate-day.sh: set WATCHKEEPER_BIN to the watchkeeper binary" >&2
  exit 1
fi
if [ ! -f "$WATCHKEEPER_BIN" ] || [ ! -x "$WATCHKEEPER_BIN" ]; then
  echo "tests/simulate-day.sh: WATCHKEEPER_BIN is not an executable file: $WATCHKEEPER_BIN" >&2
  exit 1
fi
case "$WATCHKEEPER_BIN" in
  /*) ;;
  *) WATCHKEEPER_BIN="$PWD/$WATCHKEEPER_BIN" ;;
esac

T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
export TZ=UTC

# ---------------------------------------------------------------- fakes and the guard
mkdir -p "$T/fake" "$T/home" "$T/calls"
for name in osascript notify-send curl security claude launchctl systemctl defaults pkill pgrep; do
  {
    printf '#!/bin/bash\n'
    printf 'printf "%%s\\n" "$*" >>"%s/calls/%s"\n' "$T" "$name"
    case "$name" in
      osascript|notify-send) printf 'printf "%%s\\n" "$*" >>"%s/sent.log"\n' "$T" ;;
      curl) printf 'cat >>"%s/calls/curl"\nprintf 200\n' "$T" ;;
      claude) printf 'if [ "${1:-}" = agents ]; then printf "[]\\n"; exit 0; fi\n'
              printf 'cat >/dev/null\nprintf "Goal: g\\nDone: d\\nNext: n\\nBlocked: none\\n"\n' ;;
    esac
  } >"$T/fake/$name"
  chmod +x "$T/fake/$name"
done
export PATH="$T/fake:$PATH"
export HOME="$T/home"
export WATCHKEEPER_SECRET_BACKEND=file
export WATCHKEEPER_CLAUDE="$T/fake/claude"
export WATCHKEEPER_DIR="$T/wk"
unset WATCHKEEPER_NOW
terminal_fakes "$T/fake" "$T/calls"
guard_fakes "$T/fake"

# ---------------------------------------------------------------- the data folder
W="$WATCHKEEPER_DIR"
mkdir -p "$W/sessions" "$W/state"
printf '0\n' >"$W/state/agent_since"
printf 'notify=desktop\nquiet_hours=12-13\nnotify_done=1\n' >"$W/config"

DAY=1796342400   # 2026-12-04 00:00 UTC
hm() { echo $((DAY + $1 * 3600 + $2 * 60)); }
put() {  # put SID STATE REASON UPDATED_AT TURN_ENDED_AT: a session file, as the hook writes it
  jq -n --arg sid "$1" --arg state "$2" --arg reason "$3" \
    --argjson at "$4" --argjson ended "$5" --argjson started "$(hm 9 0)" \
    '{session_id: $sid, cwd: ("/work/" + $sid), transcript_path: "/dev/null",
      state: $state, reason: $reason, mission: "sample mission", next: "sample next step",
      started_at: $started, updated_at: $at, turn_ended_at: $ended}' >"$W/sessions/$1.json.tmp"
  mv "$W/sessions/$1.json.tmp" "$W/sessions/$1.json"
}

# ---------------------------------------------------------------- the day
now=$(hm 9 0)
end=$(hm 18 0)
runs=0
while [ "$now" -le "$end" ]; do
  case "$(( (now - DAY) / 60 ))" in
    550) put docs needs-you question "$now" "$now" ;;            # 09:10 a question
    595) put docs working "" "$now" "$(hm 9 10)" ;;              # 09:55 a reply, no Stop
    630) put docs ended "" "$now" "$(hm 9 10)" ;;                # 10:30 the session ends
    660) put infra blocked blocked "$now" "$now" ;;              # 11:00 blocked all day
    900) put site "done" "" "$now" "$now" ;;                     # 15:00 done
  esac
  if ! WATCHKEEPER_NOW="$now" "$WATCHKEEPER_BIN" agent --once >"$T/signals.json"; then
    echo "FAIL agent --once at $now" >&2
    exit 1
  fi
  runs=$((runs + 1))
  now=$((now + 300))
done

EVENTS="$W/events/2026-12-04.jsonl"
if [ ! -f "$EVENTS" ]; then
  echo "FAIL no events file for 2026-12-04" >&2
  exit 1
fi
echo "--- $runs runs; events/2026-12-04.jsonl:"
cat "$EVENTS"

# ---------------------------------------------------------------- the checks
fail=0
actual=$(jq -r 'select(.kind == "ping_sent" or .kind == "ping_skipped" or .kind == "logbook")
  | [(.at | strftime("%H:%M")), .sid, .kind,
     (if .kind == "logbook" then .reason else (.level | tostring) end),
     (.why // empty), (if .catch_up == true then "catch_up" else empty end)]
  | join(" ")' "$EVENTS")
expected='09:20 docs ping_sent 1
09:40 docs ping_sent 2
10:30 docs logbook ended
11:10 infra ping_sent 1
11:30 infra ping_sent 2
12:00 infra logbook idle
12:30 infra ping_skipped 3 quiet_hours
13:00 infra ping_sent 3 catch_up
15:10 site ping_sent 1
15:30 site ping_sent 2
16:00 site logbook idle
16:30 site ping_sent 3'
if [ "$actual" != "$expected" ]; then
  fail=1
  echo "FAIL the day's pings, skips and logbook entries differ"
  diff <(printf '%s\n' "$expected") <(printf '%s\n' "$actual")
fi

twice=$(jq -rs '[.[] | select(.kind == "ping_scheduled") | [.sid, .stamp, .level]]
  | group_by(.) | map(select(length > 1) | .[0] | map(tostring) | join(" ")) | .[]' "$EVENTS")
if [ -n "$twice" ]; then
  fail=1
  printf 'FAIL announced more than once:\n%s\n' "$twice"
fi

unannounced=$(jq -rs '([.[] | select(.kind == "ping_scheduled") | [.sid, .stamp, .level]]) as $a
  | [.[] | select(.kind == "ping_sent" or .kind == "ping_skipped")
     | select([.sid, .stamp, .level] as $k | $a | index([$k]) | not)
     | "\(.sid) \(.stamp) \(.level)"] | .[]' "$EVENTS")
if [ -n "$unannounced" ]; then
  fail=1
  printf 'FAIL sent or skipped without a ping_scheduled:\n%s\n' "$unannounced"
fi

sends=0
if [ -f "$T/sent.log" ]; then
  sends=$(wc -l <"$T/sent.log" | tr -d ' ')
fi
if [ "$sends" != 8 ]; then
  fail=1
  echo "FAIL $sends desktop notifications, expected 8"
fi

for name in curl security launchctl systemctl; do
  if [ -e "$T/calls/$name" ]; then
    fail=1
    echo "FAIL $name was run"
  fi
done

if [ "$fail" != 0 ]; then
  exit 1
fi
echo "ok: the simulated day matches (12 events, 8 notifications, one ping_scheduled per step)"
