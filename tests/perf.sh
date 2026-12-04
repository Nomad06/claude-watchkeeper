#!/usr/bin/env bash
# Budget check for the native hook (p50 <= 10 ms, max RSS <= 5 MiB), `status --tmux`
# (warm cache, p50 <= 50 ms) and the binary (<= 8 MiB).
# Measures the binary alone (WATCHKEEPER_SCRIPTS unset, so no dispatch.sh: that is
# bash until the M2 agent and is outside the hook budget).
# Fails (exit 1) if it cannot measure; it never passes silently.
set -u
cd "$(dirname "$0")/.." || exit 1

BIN="${WATCHKEEPER_BIN:-target/release/watchkeeper}"
RUNS=200
RSS_RUNS=20
MAX_MS=10
MAX_RSS=5242880     # 5 MiB
MAX_SIZE=8388608    # 8 MiB
MAX_BIG_RSS=50331648 # 48 MiB, for a ~10 MB last_assistant_message

die() { printf 'perf: FAIL %s\n' "$1" >&2; exit 1; }

[ -x "$BIN" ] || die "binary not found or not executable: $BIN"
command -v perl >/dev/null 2>&1 || die "perl is needed for timing"
TIME=/usr/bin/time
[ -x "$TIME" ] || die "$TIME is needed for max RSS (on Linux: apt-get install time)"

T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
export WATCHKEEPER_DIR="$T/wk"
mkdir -p "$T/home"
export HOME="$T/home" # no row may see the real home
unset WATCHKEEPER_ENFORCE WATCHKEEPER_CHILD WATCHKEEPER_FORCE WATCHKEEPER_SCRIPTS WATCHKEEPER_BASH_HOOK
mkdir -p "$WATCHKEEPER_DIR/sessions"
cat >"$WATCHKEEPER_DIR/sessions/perf-1.json" <<'JSON'
{"session_id":"perf-1","cwd":"/tmp/demo-project","state":"working","mission":"fix login redirect","started":1700000000,"updated":1700000100}
JSON
STDIN="$T/stop.json"
printf '%s\n' '{"session_id":"perf-1","cwd":"/tmp/demo-project","transcript_path":"/dev/null","hook_event_name":"Stop","stop_hook_active":false,"last_assistant_message":"Done.\n⟦mission: fix login redirect⟧ ⟦state: done⟧ ⟦next: review the change⟧"}' >"$STDIN"

"$BIN" hook Stop <"$STDIN" >/dev/null || die "warm-up run failed"

# measure LABEL STDIN_FILE ARGS...: prints one line and sets p50 (ms) and rss (bytes).
# p50 over RUNS runs, timed with perl (bash 3.2 has no EPOCHREALTIME); max RSS over
# RSS_RUNS runs: -l prints bytes (macOS), -v prints kbytes (GNU).
p50=0
rss=0
measure() {
  label=$1
  infile=$2
  shift 2
  p50=$(perl -MTime::HiRes=time -e '
    my ($in, $n, @cmd) = @ARGV; my @t;
    for (1 .. $n) {
      my $s = time;
      my $pid = fork();
      if (!$pid) {
        open(STDIN, "<", $in) or exit 2;
        open(STDOUT, ">", "/dev/null") or exit 2;
        exec(@cmd) or exit 2;
      }
      waitpid($pid, 0);
      exit 2 if $? != 0;
      push @t, (time - $s) * 1000;
    }
    @t = sort { $a <=> $b } @t;
    printf "%.2f\n", $t[int(@t / 2)];
  ' "$infile" "$RUNS" "$@") || die "timing run failed: $label"
  case "$p50" in ''|*[!0-9.]*) die "bad timing result: $p50" ;; esac
  rss=0
  i=0
  while [ "$i" -lt "$RSS_RUNS" ]; do
    i=$((i + 1))
    if [ "$(uname -s)" = Darwin ]; then
      "$TIME" -l "$@" <"$infile" >/dev/null 2>"$T/time.txt" || die "run failed: $label"
      v=$(awk '/maximum resident set size/ {print $1}' "$T/time.txt")
    else
      "$TIME" -v "$@" <"$infile" >/dev/null 2>"$T/time.txt" || die "run failed: $label"
      v=$(awk -F': ' '/Maximum resident set size/ {print $2 * 1024}' "$T/time.txt")
    fi
    case "$v" in ''|*[!0-9]*) die "could not read max RSS from $TIME" ;; esac
    [ "$v" -gt "$rss" ] && rss=$v
  done
  printf 'perf: %s p50 %s ms, max RSS %s B\n' "$label" "$p50" "$rss"
}

over_ms() { [ "$(perl -e 'print $ARGV[0] > $ARGV[1] ? 1 : 0' "$1" "$2")" = 1 ]; }
bad=0
check() { # check LABEL MAX_MS MAX_RSS (empty = report only), using p50 and rss
  if [ -n "$2" ] && over_ms "$p50" "$2"; then echo "perf: FAIL $1 p50 over budget ($2 ms)"; bad=1; fi
  if [ -n "$3" ] && [ "$rss" -gt "$3" ]; then echo "perf: FAIL $1 max RSS over budget ($3 B)"; bad=1; fi
}

measure "hook Stop" "$STDIN" "$BIN" hook Stop
check "hook Stop" "$MAX_MS" "$MAX_RSS"

# PostToolUse fast path: no "reason":"permission" in any session file
POST="$T/post.json"
printf '%s\n' '{"session_id":"perf-1","cwd":"/tmp/demo-project","hook_event_name":"PostToolUse","tool_name":"Read"}' >"$POST"
grep -rq '"reason":"permission"' "$WATCHKEEPER_DIR/sessions" && die "a session file holds a permission reason"
measure "hook PostToolUse" "$POST" "$BIN" hook PostToolUse
check "hook PostToolUse" "$MAX_MS" "$MAX_RSS"

START="$T/start.json"
printf '%s\n' '{"session_id":"perf-1","cwd":"/tmp/demo-project","hook_event_name":"SessionStart","source":"startup"}' >"$START"
measure "hook SessionStart (report only)" "$START" "$BIN" hook SessionStart

# status --tmux with a warm cache. HOME is an empty folder, never the real one; the
# warm-up and the loop share one WATCHKEEPER_NOW so the cache cannot age mid-loop.
mkdir -p "$T/bin"
cat >"$T/bin/claude" <<'SH'
#!/bin/sh
cat <<'JSON'
[{"pid":4201,"cwd":"/tmp/demo-project","kind":"interactive","sessionId":"aaaa0000-0000-4000-8000-000000000001","id":"aaaa","name":"demo","status":"waiting"}]
JSON
SH
chmod 755 "$T/bin/claude"
EMPTY="$T/empty"
: >"$EMPTY"
(
  export WATCHKEEPER_CLAUDE="$T/bin/claude" WATCHKEEPER_NOW=1764850000
  "$BIN" status >/dev/null || die "status warm-up failed"
  [ -f "$WATCHKEEPER_DIR/state/status.cache" ] || die "status wrote no cache"
  measure "status --tmux" "$EMPTY" "$BIN" status --tmux
  check "status --tmux" 50 ""
  echo "$p50 $rss $bad" >"$T/tmux.result"
) || exit 1
read -r p50 rss bad <"$T/tmux.result"

# one run with a ~10 MB last_assistant_message: stored, and bounded memory
BIG="$T/big.json"
perl -e 'print "{\"session_id\":\"perf-1\",\"cwd\":\"/tmp/demo-project\",\"hook_event_name\":\"Stop\",\"stop_hook_active\":false,\"last_assistant_message\":\"", "x" x 10000000, " done\\n\\u27e6mission: big input\\u27e7 \\u27e6state: done\\u27e7\"}\n"' >"$BIG"
if [ "$(uname -s)" = Darwin ]; then
  "$TIME" -l "$BIN" hook Stop <"$BIG" >/dev/null 2>"$T/time.txt" || die "10 MB run failed"
  big_rss=$(awk '/maximum resident set size/ {print $1}' "$T/time.txt")
else
  "$TIME" -v "$BIN" hook Stop <"$BIG" >/dev/null 2>"$T/time.txt" || die "10 MB run failed"
  big_rss=$(awk -F': ' '/Maximum resident set size/ {print $2 * 1024}' "$T/time.txt")
fi
case "$big_rss" in ''|*[!0-9]*) die "could not read max RSS of the 10 MB run" ;; esac
grep -q '"mission":"big input"' "$WATCHKEEPER_DIR/sessions/perf-1.json" || die "the 10 MB run did not store the session"

size=$(wc -c <"$BIN" | tr -d ' ')

printf 'perf: binary %s B (limit %s)\n' "$size" "$MAX_SIZE"
printf 'perf: 10 MB message max RSS %s B (limit %s)\n' "$big_rss" "$MAX_BIG_RSS"

[ "$big_rss" -gt "$MAX_BIG_RSS" ] && { echo "perf: FAIL 10 MB run over budget"; bad=1; }
[ "$size" -gt "$MAX_SIZE" ] && { echo "perf: FAIL binary size over budget"; bad=1; }
[ "$bad" = 0 ] || exit 1
echo "perf: ok"
