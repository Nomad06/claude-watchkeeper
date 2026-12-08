#!/usr/bin/env bash
# Budget check for the native hook (p50 <= 10 ms, max RSS <= 5 MiB), `status --tmux`
# (warm cache, p50 <= 50 ms), the binary (<= 8 MiB) and the idle agent (RSS <= 10 MiB,
# CPU <= 0.02 s over 10 s), also in Slack app mode with a Socket Mode connection up
# to a fake Slack on loopback.
# The hook rows measure the binary alone: WATCHKEEPER_SCRIPTS is unset, so the hook
# never starts dispatch.sh (bash, outside the hook budget). With an agent running,
# the poke (the handoff on agent.sock) is part of the budget. With a hung agent
# (SIGSTOP) every run waits out the handoff: 35 ms, inside a 50 ms bound that leaves
# room for macOS timer leeway on a new process (ruling R2-31). That row is a
# reported guard of 60 ms.
# The agent rows run behind the fail-closed guard (tests/guard.sh) on a short /tmp
# data folder; every agent this script starts is continued and killed on exit.
# Fails (exit 1) if it cannot measure; it never passes silently.
set -u
cd "$(dirname "$0")/.." || exit 1
# shellcheck source=tests/guard.sh
. tests/guard.sh
guard_env # no row sees the caller's terminal, so no hook asks its tmux for a label

BIN="${WATCHKEEPER_BIN:-target/release/watchkeeper}"
RUNS=200
RSS_RUNS=20
HUNG_RUNS=60         # plus its RSS runs, well under the agent's listen backlog (128)
MAX_MS=10
MAX_HUNG_MS=60       # the handoff (50 ms bound), then the fallback
MIN_HUNG_MS=35       # the hook's wait: a hung-agent run that took less never reached the agent
MAX_RSS=5242880      # 5 MiB
MAX_SIZE=8388608     # 8 MiB
MAX_BIG_RSS=50331648 # 48 MiB, for a ~10 MB last_assistant_message
MAX_IDLE_RSS=10485760 # 10 MiB
MAX_IDLE_CPU=0.02    # seconds of CPU over 10 s
MAX_TUI_RSS=20971520 # 20 MiB at 164x34
IDLE_NOW=1764850000

die() { printf 'perf: FAIL %s\n' "$1" >&2; exit 1; }

[ -x "$BIN" ] || die "binary not found or not executable: $BIN"
command -v perl >/dev/null 2>&1 || die "perl is needed for timing"
TIME=/usr/bin/time
[ -x "$TIME" ] || die "$TIME is needed for max RSS (on Linux: apt-get install time)"

# The agent this script started (one at a time) and its /tmp data folders. On any
# exit the agent is continued (it may be stopped), killed and reaped, and every
# temp folder is removed.
agent_pid=""
slack_pid=""
DATA_DIRS=""
T=""
cleanup() {
  if [ -n "$agent_pid" ]; then
    kill -CONT "$agent_pid" 2>/dev/null
    kill -KILL "$agent_pid" 2>/dev/null
    wait "$agent_pid" 2>/dev/null
    agent_pid=""
  fi
  if [ -n "$slack_pid" ]; then
    kill -KILL "$slack_pid" 2>/dev/null
    wait "$slack_pid" 2>/dev/null
    slack_pid=""
  fi
  for d in $DATA_DIRS; do rm -rf "$d"; done
  DATA_DIRS=""
  if [ -n "$T" ]; then rm -rf "$T"; fi
}
trap cleanup EXIT
trap 'cleanup; exit 1' INT TERM

T=$(mktemp -d) || die "mktemp failed"
export WATCHKEEPER_DIR="$T/wk"
mkdir -p "$T/home"
export HOME="$T/home" # no row may see the real home
unset WATCHKEEPER_ENFORCE WATCHKEEPER_CHILD WATCHKEEPER_FORCE WATCHKEEPER_SCRIPTS WATCHKEEPER_BASH_HOOK WATCHKEEPER_NOW
mkdir -p "$WATCHKEEPER_DIR/sessions"
SESSION="$WATCHKEEPER_DIR/sessions/perf-1.json"
cat >"$SESSION" <<'JSON'
{"session_id":"perf-1","cwd":"/tmp/demo-project","state":"working","mission":"fix login redirect","started":1700000000,"updated":1700000100}
JSON
STDIN="$T/stop.json"
printf '%s\n' '{"session_id":"perf-1","cwd":"/tmp/demo-project","transcript_path":"/dev/null","hook_event_name":"Stop","stop_hook_active":false,"last_assistant_message":"Done.\n⟦mission: fix login redirect⟧ ⟦state: done⟧ ⟦next: review the change⟧"}' >"$STDIN"

"$BIN" hook Stop <"$STDIN" >/dev/null || die "warm-up run failed"

# measure LABEL STDIN_FILE ARGS...: prints one line and sets p50 (ms) and rss (bytes).
# p50 over PERF_RUNS (default RUNS) runs, timed with perl (bash 3.2 has no
# EPOCHREALTIME); max RSS over RSS_RUNS runs: -l prints bytes (macOS), -v prints
# kbytes (GNU). PERF_RESET=FILE removes FILE before each run, so every Stop writes
# a new session file and takes the handoff path.
p50=0
rss=0
measure() {
  label=$1
  infile=$2
  shift 2
  p50=$(PERF_RESET="${PERF_RESET:-}" perl -MTime::HiRes=time -e '
    my ($in, $n, @cmd) = @ARGV; my @t;
    for (1 .. $n) {
      unlink $ENV{PERF_RESET} if $ENV{PERF_RESET};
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
  ' "$infile" "${PERF_RUNS:-$RUNS}" "$@") || die "timing run failed: $label"
  case "$p50" in ''|*[!0-9.]*) die "bad timing result: $p50" ;; esac
  rss=0
  i=0
  while [ "$i" -lt "$RSS_RUNS" ]; do
    i=$((i + 1))
    if [ -n "${PERF_RESET:-}" ]; then rm -f "$PERF_RESET"; fi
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

over() { [ "$(perl -e 'print $ARGV[0] > $ARGV[1] ? 1 : 0' "$1" "$2")" = 1 ]; } # over A B: A > B
bad=0
check() { # check LABEL MAX_MS MAX_RSS (empty = report only), using p50 and rss
  if [ -n "$2" ] && over "$p50" "$2"; then echo "perf: FAIL $1 p50 over budget ($2 ms)"; bad=1; fi
  if [ -n "$3" ] && [ "$rss" -gt "$3" ]; then echo "perf: FAIL $1 max RSS over budget ($3 B)"; bad=1; fi
}

# sock_fits DIR: DIR/agent.sock fits a socket address (<= 103 bytes), or the run fails.
sock_fits() {
  n=$(printf '%s/agent.sock' "$1" | wc -c | tr -d ' ')
  [ "$n" -le 103 ] || die "agent.sock path is $n bytes, over 103: $1/agent.sock"
}

# No socket: the hook finds no agent at once.
PERF_RESET="$SESSION" measure "hook Stop" "$STDIN" "$BIN" hook Stop
check "hook Stop" "$MAX_MS" "$MAX_RSS"

# A dead agent's socket: the connection is refused at once.
sock_fits "$WATCHKEEPER_DIR"
perl -MIO::Socket::UNIX -e 'IO::Socket::UNIX->new(Type => SOCK_STREAM(), Local => $ARGV[0], Listen => 1) or exit 1' \
  "$WATCHKEEPER_DIR/agent.sock" || die "could not create a stale agent.sock"
[ -S "$WATCHKEEPER_DIR/agent.sock" ] || die "no stale agent.sock"
PERF_RESET="$SESSION" measure "hook Stop, no agent (stale socket)" "$STDIN" "$BIN" hook Stop
check "hook Stop, no agent (stale socket)" "$MAX_MS" "$MAX_RSS"
rm -f "$WATCHKEEPER_DIR/agent.sock"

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

# ---------------------------------------------------------------- agent rows
# The fail-closed guard (ruling R2-1): recording fakes for every tool the agent or a
# sender could start, first on PATH; secrets in a file; HOME inside $T. Their claude
# lists no agents ($T/bin/claude above is the status row's). guard_fakes passes
# before any agent starts.
AB="$T/agentbin"
mkdir -p "$AB" "$T/calls"
for name in $GUARDED_TOOLS; do
  {
    printf '#!/bin/sh\n'
    printf 'printf "%%s\\n" "$*" >>"%s/calls/%s"\n' "$T" "$name"
    case "$name" in
      osascript|notify-send) printf 'printf "%%s\\n" "$*" >>"%s/sent.log"\n' "$T" ;;
      curl) printf 'cat >>"%s/calls/curl"\nprintf 200\n' "$T" ;;
      claude) printf 'if [ "${1:-}" = agents ]; then printf "[]\\n"; fi\n' ;;
    esac
    printf 'exit 0\n'
  } >"$AB/$name"
  chmod 755 "$AB/$name"
done
export WATCHKEEPER_SECRET_BACKEND=file
export WATCHKEEPER_CLAUDE="$AB/claude"
export PATH="$AB:$PATH"
guard_fakes "$AB"

# A stand-in dispatch.sh that only records, to tell a handoff from a fallback.
mkdir -p "$T/scripts"
printf '#!/bin/sh\necho "$*" >>"%s/fallback.log"\n' "$T" >"$T/scripts/dispatch.sh"

new_data() { # new_data: sets D to a new short data folder under /tmp, removed on exit
  D=$(mktemp -d /tmp/wk.XXXXXX) || die "mktemp failed"
  DATA_DIRS="$DATA_DIRS $D"
  sock_fits "$D"
}

agent_req() { # agent_req DIR JSON: one request on DIR/agent.sock, prints the reply line
  perl -MIO::Socket::UNIX -e '
    my ($path, $req) = @ARGV;
    $SIG{ALRM} = sub { exit 1 };
    alarm 5;
    my $s = IO::Socket::UNIX->new(Type => SOCK_STREAM(), Peer => $path) or exit 1;
    print $s "$req\n";
    my $line = <$s>;
    defined $line or exit 1;
    print $line;
  ' "$1/agent.sock" "$2"
}

wait_agent() { # wait_agent DIR: up to 5 s for DIR/agent.sock and a version reply from agent_pid
  i=0
  while [ "$i" -lt 50 ]; do
    kill -0 "$agent_pid" 2>/dev/null || die "the agent exited: $(cat "$T/agent.err")"
    if [ -S "$1/agent.sock" ] && agent_req "$1" '{"op":"version","id":0}' | grep -q "\"pid\":$agent_pid,"; then
      return 0
    fi
    sleep 0.1
    i=$((i + 1))
  done
  die "the agent did not answer on agent.sock within 5 s"
}

stop_agent() { # continue, end and reap agent_pid
  kill -CONT "$agent_pid" 2>/dev/null
  kill "$agent_pid" 2>/dev/null
  wait "$agent_pid" 2>/dev/null
  agent_pid=""
}

# hook Stop with the agent running: the agent answers the poke.
new_data
A=$D
WATCHKEEPER_DIR="$A" "$BIN" agent </dev/null >/dev/null 2>"$T/agent.err" &
agent_pid=$!
wait_agent "$A"
export WATCHKEEPER_DIR="$A"
rm -f "$T/fallback.log"
WATCHKEEPER_SCRIPTS="$T/scripts" "$BIN" hook Stop <"$STDIN" >/dev/null || die "warm-up run failed"
[ -e "$T/fallback.log" ] && die "the hook did not hand the change to the running agent"
PERF_RESET="$A/sessions/perf-1.json" measure "hook Stop, agent running" "$STDIN" "$BIN" hook Stop
check "hook Stop, agent running" "$MAX_MS" "$MAX_RSS"
kill -0 "$agent_pid" 2>/dev/null || die "the agent died during the agent-running row"

# hook Stop with the agent hung (Decision 26): every run waits out the handoff,
# then falls back. HUNG_RUNS + RSS_RUNS + 1 connections stay in the stopped agent's
# backlog, fewer than 128, so none is refused at once.
kill -STOP "$agent_pid" || die "could not stop the agent"
i=0
until ps -o stat= -p "$agent_pid" | tr -d ' ' | grep -q '^T'; do
  i=$((i + 1))
  [ "$i" -le 50 ] || die "the agent did not stop"
  sleep 0.1
done
rm -f "$A/sessions/perf-1.json" "$T/fallback.log"
WATCHKEEPER_SCRIPTS="$T/scripts" "$BIN" hook Stop <"$STDIN" >/dev/null || die "hung warm-up run failed"
[ -e "$T/fallback.log" ] || die "the hook did not fall back with a hung agent"
PERF_RUNS=$HUNG_RUNS PERF_RESET="$A/sessions/perf-1.json" measure "hook Stop, agent hung (SIGSTOP)" "$STDIN" "$BIN" hook Stop
printf 'perf: hook Stop, agent hung p50 %s ms (guard %s ms)\n' "$p50" "$MAX_HUNG_MS"
over "$MIN_HUNG_MS" "$p50" && die "the hung-agent runs did not wait for the agent (p50 $p50 ms)"
check "hook Stop, agent hung" "$MAX_HUNG_MS" "$MAX_RSS"
stop_agent

# agent idle: one ping sent, one snapshot, the session ended and its logbook entry
# written; then the agent must sleep.
new_data
I=$D
mkdir -p "$I/sessions" "$I/state"
printf 'notify=desktop\n' >"$I/config"
printf '0\n' >"$I/state/agent_since"
S0=$((IDLE_NOW - 600))
put_session() { # put_session JSON: idle-1's session file, through a rename as the hook does
  printf '%s\n' "$1" >"$I/sessions/idle-1.json.new"
  mv "$I/sessions/idle-1.json.new" "$I/sessions/idle-1.json"
}
put_session "{\"session_id\":\"idle-1\",\"cwd\":\"/tmp/demo-project\",\"state\":\"needs-you\",\"reason\":\"question\",\"updated_at\":$S0,\"turn_ended_at\":$S0,\"started_at\":$((S0 - 600)),\"mission\":\"fix login redirect\",\"transcript_path\":\"/dev/null\"}"
rm -f "$T/sent.log"
(PATH="$AB:/usr/bin:/bin"; guard_fakes "$AB") || die "guard failed for the idle agent"
PATH="$AB:/usr/bin:/bin" WATCHKEEPER_DIR="$I" WATCHKEEPER_NOW="$IDLE_NOW" "$BIN" agent </dev/null >/dev/null 2>"$T/agent.err" &
agent_pid=$!
wait_agent "$I"
i=0
until [ -s "$T/sent.log" ]; do
  i=$((i + 1))
  [ "$i" -le 100 ] || die "the idle agent sent no ping within 10 s"
  sleep 0.1
done
agent_req "$I" '{"op":"snapshot","id":1}' | grep -q '"ok":true' || die "no snapshot from the idle agent"
put_session "{\"session_id\":\"idle-1\",\"cwd\":\"/tmp/demo-project\",\"state\":\"ended\",\"ended_reason\":\"exit\",\"updated_at\":$IDLE_NOW,\"turn_ended_at\":$S0,\"started_at\":$((S0 - 600)),\"mission\":\"fix login redirect\",\"transcript_path\":\"/dev/null\"}"
sleep 5
ls "$I"/logbook/*.md >/dev/null 2>&1 || die "the idle agent wrote no logbook entry for the ended session"

cpu_ticks() { # cpu_ticks: agent_pid's CPU time so far, in 1/CPU_HZ s
  if [ "$(uname -s)" = Darwin ]; then
    ps -o time= -p "$agent_pid" | awk -F: '{ s = 0; for (i = 1; i <= NF; i++) s = s * 60 + $i; printf "%d\n", s * 100 + 0.5 }'
  else
    awk '{ print $14 + $15 }' "/proc/$agent_pid/stat"
  fi
}
if [ "$(uname -s)" = Darwin ]; then CPU_HZ=100; else CPU_HZ=$(getconf CLK_TCK); fi
idle_kb=$(ps -o rss= -p "$agent_pid" | tr -d ' ')
c1=$(cpu_ticks)
sleep 10
c2=$(cpu_ticks)
kill -0 "$agent_pid" 2>/dev/null || die "the idle agent died"
for v in "$idle_kb" "$c1" "$c2" "$CPU_HZ"; do
  case "$v" in ''|*[!0-9]*) die "could not read the idle agent's RSS or CPU time: $v" ;; esac
done
idle_rss=$((idle_kb * 1024))
idle_cpu=$(perl -e 'printf "%.2f", ($ARGV[1] - $ARGV[0]) / $ARGV[2]' "$c1" "$c2" "$CPU_HZ")
printf 'perf: agent idle RSS %s B, CPU %s s over 10 s\n' "$idle_rss" "$idle_cpu"
[ "$idle_rss" -gt "$MAX_IDLE_RSS" ] && { echo "perf: FAIL agent idle RSS over budget ($MAX_IDLE_RSS B)"; bad=1; }
over "$idle_cpu" "$MAX_IDLE_CPU" && { echo "perf: FAIL agent idle CPU over budget ($MAX_IDLE_CPU s)"; bad=1; }
stop_agent

# agent idle, Slack app mode (M8): a fake Slack on loopback answers
# apps.connections.open, upgrades one Socket Mode connection, says hello and then
# holds it open. The agent must sleep with that connection up, under the same
# budgets, and must not reconnect. Plain ws:// on loopback: the TLS state of a
# real wss:// connection is not in this row.
new_data
SA=$D
mkdir -p "$SA/state" "$SA/secrets"
printf 'notify=slack\nslack_mode=app\n' >"$SA/config"
printf '0\n' >"$SA/state/agent_since"
(
  umask 077
  printf 'xoxb-perf-000000\n' >"$SA/secrets/slack-bot-token"
  printf 'xapp-perf-000000\n' >"$SA/secrets/slack-app-token"
  printf 'C0PERF0001\n' >"$SA/secrets/slack-channel"
)
rm -f "$T/slack.port" "$T/slack.ws"
perl -MIO::Socket::INET -MDigest::SHA=sha1 -MMIME::Base64 -e '
  my ($portf, $wsf) = @ARGV;
  my $l = IO::Socket::INET->new(LocalAddr => "127.0.0.1", LocalPort => 0, Listen => 8, ReuseAddr => 1) or exit 1;
  my $port = $l->sockport;
  open(my $pf, ">", "$portf.new") or exit 1;
  print $pf "$port\n";
  close $pf;
  rename "$portf.new", $portf;
  while (my $c = $l->accept) {
    my $h = "";
    while ($h !~ /\r\n\r\n/) { my $n = sysread($c, my $b, 4096); last unless $n; $h .= $b; }
    if ($h =~ /^POST /) {
      my ($len) = $h =~ /Content-Length:\s*(\d+)/i;
      my (undef, $body) = split /\r\n\r\n/, $h, 2;
      $body = "" unless defined $body;
      while (length($body) < ($len || 0)) { my $n = sysread($c, my $b, 4096); last unless $n; $body .= $b; }
      my $r = "{\"ok\":true,\"url\":\"ws://127.0.0.1:$port/ws\"}";
      syswrite $c, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: " . length($r) . "\r\nConnection: close\r\n\r\n$r";
      close $c;
      next;
    }
    my ($key) = $h =~ /Sec-WebSocket-Key:\s*(\S+)/i;
    unless (defined $key) { close $c; next; }
    my $acc = encode_base64(sha1($key . "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"), "");
    my $hello = "{\"type\":\"hello\",\"num_connections\":1}";
    syswrite $c, "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: $acc\r\n\r\n" . chr(0x81) . chr(length $hello) . $hello;
    open(my $wf, ">>", $wsf) or exit 1;
    print $wf "hello\n";
    close $wf;
    1 while sysread($c, my $b, 4096);
    close $c;
  }
' "$T/slack.port" "$T/slack.ws" &
slack_pid=$!
i=0
until [ -s "$T/slack.port" ]; do
  i=$((i + 1))
  [ "$i" -le 50 ] || die "the fake Slack did not start"
  sleep 0.1
done
SLACK_BASE="http://127.0.0.1:$(cat "$T/slack.port")/api"
(PATH="$AB:/usr/bin:/bin"; WATCHKEEPER_SLACK_API_BASE="$SLACK_BASE"; guard_fakes "$AB") || die "guard failed for the app-mode agent"
PATH="$AB:/usr/bin:/bin" WATCHKEEPER_DIR="$SA" WATCHKEEPER_SLACK_API_BASE="$SLACK_BASE" "$BIN" agent </dev/null >/dev/null 2>"$T/agent.err" &
agent_pid=$!
wait_agent "$SA"
i=0
until [ -s "$T/slack.ws" ]; do
  i=$((i + 1))
  [ "$i" -le 100 ] || die "the app-mode agent opened no Socket Mode connection within 10 s"
  sleep 0.1
done
sleep 2
app_kb=$(ps -o rss= -p "$agent_pid" | tr -d ' ')
c1=$(cpu_ticks)
sleep 10
c2=$(cpu_ticks)
kill -0 "$agent_pid" 2>/dev/null || die "the app-mode agent died"
for v in "$app_kb" "$c1" "$c2"; do
  case "$v" in ''|*[!0-9]*) die "could not read the app-mode agent's RSS or CPU time: $v" ;; esac
done
app_rss=$((app_kb * 1024))
app_cpu=$(perl -e 'printf "%.2f", ($ARGV[1] - $ARGV[0]) / $ARGV[2]' "$c1" "$c2" "$CPU_HZ")
app_conns=$(wc -l <"$T/slack.ws" | tr -d ' ')
printf 'perf: agent idle, Slack app mode RSS %s B, CPU %s s over 10 s, %s connection(s)\n' "$app_rss" "$app_cpu" "$app_conns"
[ "$app_rss" -gt "$MAX_IDLE_RSS" ] && { echo "perf: FAIL agent idle (Slack app mode) RSS over budget ($MAX_IDLE_RSS B)"; bad=1; }
over "$app_cpu" "$MAX_IDLE_CPU" && { echo "perf: FAIL agent idle (Slack app mode) CPU over budget ($MAX_IDLE_CPU s)"; bad=1; }
[ "$app_conns" = 1 ] || { echo "perf: FAIL the app-mode agent reconnected ($app_conns connections)"; bad=1; }
stop_agent
kill -KILL "$slack_pid" 2>/dev/null
wait "$slack_pid" 2>/dev/null
slack_pid=""

# TUI 164x34 one-shot frame RSS budget (<= 20 MiB).
RSS_RUNS_SAVE=$RSS_RUNS
RSS_RUNS=5
PERF_RUNS=5 measure "TUI 164x34" /dev/null "$BIN" tui --render-once 164x34
RSS_RUNS=$RSS_RUNS_SAVE
check "TUI 164x34" "" "$MAX_TUI_RSS"

[ "$bad" = 0 ] || exit 1
echo "perf: ok"
