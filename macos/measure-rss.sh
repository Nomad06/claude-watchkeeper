#!/usr/bin/env bash
# Measure Watchkeeper.app's memory against its budget (IMPLEMENTATION §4 M4): RSS <= 30 MB with
# the panel closed, <= 60 MB open.
#
# Part 1 is the M4 baseline: WatchkeeperBaseline, an empty status-item app (AppKit only, no
# SwiftUI), then WatchkeeperBaselinePanel, the same app with one SwiftUI panel opened and closed.
# Part 2 is Watchkeeper.app itself: closed, open, closed again.
#
# Both parts put an item in the menu bar, so they need a logged-in Mac: run this by hand, not in
# CI. Part 2 asks you to open and close the panel, and works best with the agent running.
#
# Usage: bash macos/measure-rss.sh [path/to/Watchkeeper.app]
# With no path it measures the Watchkeeper that is running, or builds one and starts it.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CLOSED_MAX_MB=30
OPEN_MAX_MB=60
SETTLE=3

[ "$(uname -s)" = Darwin ] || { echo "measure-rss: macOS only" >&2; exit 2; }
(: </dev/tty) 2>/dev/null || { echo "measure-rss: needs a terminal (it asks you to open the panel)" >&2; exit 2; }

STARTED=""   # processes this script started; it stops them on exit
WORK=""
cleanup() {
  local p
  for p in $STARTED; do kill "$p" 2>/dev/null || true; done
  if [ -n "$WORK" ]; then rm -rf "$WORK"; fi
}
trap cleanup EXIT

rss_mb() {  # rss_mb PID: resident memory in MB, one decimal (ps reports KB)
  local kb
  kb=$(ps -o rss= -p "$1" | tr -d ' ' || true)
  [ -n "$kb" ] || { echo "measure-rss: process $1 has quit" >&2; exit 1; }
  awk -v kb="$kb" 'BEGIN { printf "%.1f", kb / 1024 }'
}

bad=0
report() {  # report LABEL PID [BUDGET_MB]
  local mb
  mb=$(rss_mb "$2")
  if [ -z "${3:-}" ]; then
    printf '  %-38s %6s MB\n' "$1" "$mb"
  elif awk -v a="$mb" -v b="$3" 'BEGIN { exit !(a > b) }'; then
    printf '  %-38s %6s MB  FAIL (budget %s MB)\n' "$1" "$mb" "$3"
    bad=1
  else
    printf '  %-38s %6s MB  ok (budget %s MB)\n' "$1" "$mb" "$3"
  fi
}

stop() {  # stop PID
  kill "$1" 2>/dev/null || true
  wait "$1" 2>/dev/null || true
}

echo "Building the baseline apps (release)..."
swift build -c release --package-path "$ROOT/macos" --product WatchkeeperBaseline >/dev/null
swift build -c release --package-path "$ROOT/macos" --product WatchkeeperBaselinePanel >/dev/null
BIN_DIR="$(swift build -c release --package-path "$ROOT/macos" --show-bin-path)"
BASE="$BIN_DIR/WatchkeeperBaseline"
BASE_PANEL="$BIN_DIR/WatchkeeperBaselinePanel"
[ -x "$BASE" ] || { echo "measure-rss: missing $BASE" >&2; exit 1; }
[ -x "$BASE_PANEL" ] || { echo "measure-rss: missing $BASE_PANEL" >&2; exit 1; }

echo "Baseline (no Watchkeeper code):"
"$BASE" &
pid=$!
STARTED="$STARTED $pid"
sleep "$SETTLE"
report "status item only" "$pid"
stop "$pid"

"$BASE_PANEL" &   # the panel is open for the first 4 seconds
pid=$!
STARTED="$STARTED $pid"
sleep 2
report "status item + SwiftUI panel, open" "$pid"
sleep 5
report "status item + SwiftUI panel, closed" "$pid"
stop "$pid"

APP="${1:-}"
pid=""
if [ -z "$APP" ]; then
  pid=$(pgrep -x Watchkeeper | head -n1 || true)
fi
if [ -n "$pid" ]; then
  echo "Watchkeeper.app (already running, pid $pid):"
else
  if [ -z "$APP" ]; then
    echo "Building Watchkeeper.app..."
    WORK=$(mktemp -d)
    bash "$ROOT/macos/bundle.sh" --out "$WORK" >/dev/null
    APP="$WORK/Watchkeeper.app"
  fi
  [ -x "$APP/Contents/MacOS/Watchkeeper" ] || { echo "measure-rss: no app at $APP" >&2; exit 1; }
  "$APP/Contents/MacOS/Watchkeeper" &
  pid=$!
  STARTED="$STARTED $pid"
  echo "Watchkeeper.app (started, pid $pid):"
  sleep "$SETTLE"
fi

report "panel closed" "$pid" "$CLOSED_MAX_MB"
printf '  Open the panel (click the anchor or press Option-Command-W), go through Sessions,\n'
printf '  one session and the Logbook, leave it open, then press Enter here. '
read -r _ </dev/tty
report "panel open" "$pid" "$OPEN_MAX_MB"
printf '  Close the panel (Esc), then press Enter here. '
read -r _ </dev/tty
sleep 2
report "panel closed again" "$pid" "$CLOSED_MAX_MB"

if [ "$bad" = 1 ]; then
  echo "measure-rss: over budget"
  exit 1
fi
echo "measure-rss: within budget"
