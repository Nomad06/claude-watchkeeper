#!/usr/bin/env bash
# Self-contained tests for the hook and the menu-bar script.
# No Claude Code, no network, made-up data only. Run:  tests/run.sh
set -u
cd "$(dirname "$0")/.." || exit 1
# The test guard (ruling R2-1): the caller's terminal variables never reach a hook or a tool.
# shellcheck source=tests/guard.sh
. tests/guard.sh
guard_env

T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
export WATCHKEEPER_DIR="$T/wk"
export WATCHKEEPER_SYNC="$T/sync.log"      # timers are recorded here instead of started
export WATCHKEEPER_SECRET_BACKEND=file     # never touch the real Keychain
HOOK=scripts/watchkeeper.sh
if [ -n "${WATCHKEEPER_BIN:-}" ] && { [ ! -f "$WATCHKEEPER_BIN" ] || [ ! -x "$WATCHKEEPER_BIN" ]; }; then
  echo "tests/run.sh: WATCHKEEPER_BIN is not an executable file: $WATCHKEEPER_BIN" >&2
  exit 1
fi
MENU=menubar/watchkeeper.30s.sh
pass=0; fail=0

check() {  # check NAME ACTUAL EXPECTED
  if [ "$2" = "$3" ]; then pass=$((pass + 1))
  else fail=$((fail + 1)); printf 'FAIL %s\n  expected: %s\n  actual:   %s\n' "$1" "$3" "$2"; fi
}
contains() {  # contains NAME HAYSTACK NEEDLE
  if grep -qF -- "$3" <<<"$2"; then pass=$((pass + 1))
  else fail=$((fail + 1)); printf 'FAIL %s\n  missing: %s\n  in:\n%s\n' "$1" "$3" "$2"; fi
}
ev() {  # ev EVENT EXTRA_JSON [SESSION_ID]: run the hook, print its stdout
  jq -nc --arg ev "$1" --arg sid "${3:-s-1}" --argjson x "$2" \
    '{session_id: $sid, cwd: "/tmp/demo-project", transcript_path: "/dev/null", hook_event_name: $ev} + $x' \
    | "${BASH:-bash}" "$HOOK" "$1"
}
st() { jq -r "$1" "$WATCHKEEPER_DIR/sessions/s-1.json"; }

# ---------------------------------------------------------------- hook
out=$(CLAUDE_CODE_ENTRYPOINT=cli ev SessionStart '{"source":"startup"}')
contains "interactive session gets the footer rule" "$out" "⟦mission:"
check "claude -p gets no footer rule" "$(CLAUDE_CODE_ENTRYPOINT=sdk-cli ev SessionStart '{"source":"startup"}' | wc -l | tr -d ' ')" "0"
check "forced footer rule" "$(CLAUDE_CODE_ENTRYPOINT=sdk-cli WATCHKEEPER_FORCE=1 ev SessionStart '{}' | grep -c '⟦mission:')" "1"
check "state after start" "$(st .state)" "idle"
if [ -n "${WATCHKEEPER_BIN:-}" ]; then
  check "hook path is the binary" "$([ -d "$WATCHKEEPER_DIR/events" ] && echo events || echo none)" "events"
else
  check "hook path is bash" "$([ -d "$WATCHKEEPER_DIR/events" ] && echo events || echo none)" "none"
fi

check "prompt hook prints nothing" "$(ev UserPromptSubmit '{"prompt":"Fix the   login\nredirect bug"}' | wc -c | tr -d ' ')" "0"
check "prompt -> working" "$(st .state)" "working"
check "mission guess from first prompt" "$(st .mission_guess)" "Fix the login redirect bug"
ev UserPromptSubmit '{"prompt":"second prompt"}' >/dev/null
check "mission guess keeps the first prompt" "$(st .mission_guess)" "Fix the login redirect bug"

ev Notification '{"message":"Claude needs your permission to use Bash","notification_type":"permission_prompt"}' >/dev/null
check "permission prompt -> needs-you" "$(st '.state + "/" + .reason')" "needs-you/permission"
ev PostToolUse '{"tool_name":"Bash"}' >/dev/null
check "tool ran -> working again" "$(st '.state + "/" + (.reason // "-")')" "working/-"
ev Notification '{"message":"Claude is waiting for your input","notification_type":"idle_prompt"}' >/dev/null
check "idle notification changes nothing" "$(st .state)" "working"

msg=$'Done.\n\nExample in text: ⟦state: done⟧\n⟦mission: fix login redirect⟧ ⟦state: Needs-you (pick one)⟧ ⟦next: choose option A or B⟧'
ev Stop "$(jq -nc --arg m "$msg" '{stop_hook_active: false, last_assistant_message: $m}')" >/dev/null
check "footer parsed (last one wins)" "$(st '[.state, .mission, .next, .footer] | map(tostring) | join("|")')" \
      "needs-you|fix login redirect|choose option A or B|true"

check "no footer -> idle" "$(ev Stop '{"stop_hook_active":false,"last_assistant_message":"ok"}' >/dev/null; st '.state + "|" + (.footer | tostring)')" "idle|false"
check "mission kept when footer missing" "$(st .mission)" "fix login redirect"
out=$(WATCHKEEPER_ENFORCE=1 ev Stop '{"stop_hook_active":false,"last_assistant_message":"ok"}')
check "enforce asks for the footer" "$(jq -r .decision <<<"$out")" "block"
check "enforce asks only once" "$(WATCHKEEPER_ENFORCE=1 ev Stop '{"stop_hook_active":true,"last_assistant_message":"ok"}' | wc -c | tr -d ' ')" "0"

printf 'enforce_footer = 1\n' >"$WATCHKEEPER_DIR/config"
check "enforce via config file" "$(ev Stop '{"stop_hook_active":false,"last_assistant_message":"ok"}' | jq -r .decision)" "block"
printf 'enforce_footer=0\n' >"$WATCHKEEPER_DIR/config"
check "enforce_footer=0 is off" "$(ev Stop '{"stop_hook_active":false,"last_assistant_message":"ok"}' | wc -c | tr -d ' ')" "0"
rm -f "$WATCHKEEPER_DIR/config"

before=$(cat "$WATCHKEEPER_DIR/sessions/s-1.json")
ev PostToolUse '{"tool_name":"Read"}' >/dev/null
check "tool hook is a no-op when nothing waits" "$(cat "$WATCHKEEPER_DIR/sessions/s-1.json")" "$before"

ev SessionEnd '{"reason":"prompt_input_exit"}' >/dev/null
check "session end" "$(st '.state + "|" + .ended_reason')" "ended|prompt_input_exit"

ev Stop '{}' "../escape" >/dev/null
check "unsafe session id ignored" "$(find "$WATCHKEEPER_DIR" "$(dirname "$WATCHKEEPER_DIR")" -name 'escape*' 2>/dev/null | wc -l | tr -d ' ')|$(find "$WATCHKEEPER_DIR" -mindepth 1 -maxdepth 1 ! -name sessions ! -name events ! -name state | wc -l | tr -d ' ')" "0|0"
# a binary that cannot start falls back to the bash hook: still tracked, exit 0
mkdir -p "$T/notabin"; printf '\000\001\002garbage\000' >"$T/garbage-bin"; chmod +x "$T/garbage-bin"
for bad in "$T/notabin" "$T/garbage-bin"; do
  WATCHKEEPER_BIN="$bad" ev Stop '{"stop_hook_active":false,"last_assistant_message":"⟦state: done⟧"}' "s-broken" >/dev/null 2>&1
  rc=$?
  check "broken binary $(basename "$bad"): exit 0" "$rc" "0"
  check "broken binary $(basename "$bad"): session still written" "$(jq -r .state "$WATCHKEEPER_DIR/sessions/s-broken.json" 2>/dev/null)" "done"
  rm -f "$WATCHKEEPER_DIR/sessions/s-broken.json"
done

# SessionEnd clears the mute marker
mkdir -p "$WATCHKEEPER_DIR/state/muted"; touch "$WATCHKEEPER_DIR/state/muted/s-mute"
ev SessionEnd '{"reason":"other"}' "s-mute" >/dev/null
check "session end clears the mute marker" "$([ -e "$WATCHKEEPER_DIR/state/muted/s-mute" ] && echo kept || echo gone)" "gone"

WATCHKEEPER_CHILD=1 ev Stop '{}' "s-child" >/dev/null
check "WATCHKEEPER_CHILD does nothing" "$([ -e "$WATCHKEEPER_DIR/sessions/s-child.json" ] && echo yes || echo no)" "no"

# ---------------------------------------------------------------- menu bar
H="$T/home"; mkdir -p "$H/.claude/sessions" "$H/.claude/projects/-home-u-api" "$T/bin"
now=$(date +%s)
cat >"$T/bin/claude" <<'EOF'
#!/bin/bash
[ "$1 $2" = "agents --json" ] || exit 1
cat "$FAKE_AGENTS"
EOF
chmod +x "$T/bin/claude"
cat >"$T/agents.json" <<'EOF'
[{"pid":101,"cwd":"/home/u/web-app","kind":"interactive","sessionId":"m-1","name":"web-app-1a","status":"idle"},
 {"pid":102,"cwd":"/home/u/api","kind":"interactive","sessionId":"m-2","name":"api-2b","status":"busy"},
 {"pid":103,"cwd":"/home/u/docs","kind":"interactive","sessionId":"m-3","name":"docs-3c","status":"waiting"},
 {"id":"abcd1234","cwd":"/home/u/infra","kind":"background","sessionId":"m-4","name":"Nightly job","state":"blocked"},
 {"pid":105,"cwd":"/home/u/cli","kind":"interactive","sessionId":"m-5","name":"cli-5e","status":"idle"}]
EOF
jq -nc --argjson t $((now - 1200)) '{state: "done", mission: "fix login redirect", next: "open PR", turn_ended_at: $t}' \
  >"$WATCHKEEPER_DIR/sessions/m-1.json"
jq -nc --argjson t $((now - 120)) '{state: "working", mission: "long migration", turn_ended_at: $t}' \
  >"$WATCHKEEPER_DIR/sessions/m-5.json"
printf '%s\n' '{"type":"user","isMeta":true,"message":{"content":"<command-name>/clear</command-name>"}}' \
  '{"type":"user","message":{"content":[{"type":"text","text":"Διόρθωσε το τεστ επανασύνδεσης στο api, αποτυγχάνει κάθε δεύτερη φορά που τρέχει"}]}}' \
  >"$H/.claude/projects/-home-u-api/m-2.jsonl"

menu() { HOME="$H" FAKE_AGENTS="$T/agents.json" WATCHKEEPER_CLAUDE="$T/bin/claude" "$MENU"; }
out=$(menu)
check "menu title counts" "$(head -1 <<<"$out")" "✋2 ✅1 ⚙️2 🕸1"
contains "done session with age and mission" "$out" "✅ 20m  web-app · fix login redirect"
contains "next step in submenu" "$out" "--next: open PR"
contains "waiting session needs you" "$out" "✋ docs · docs-3c"
contains "blocked background session" "$out" "⛔ infra · Nightly job"
contains "attach command for background session" "$out" "claude attach abcd1234"
contains "purpose from first prompt, cut on a character" "$out" "api · Διόρθωσε το τεστ επανασύνδεσης στο api, αποτυγχάνει κάθε δε…"
check "needs-you sorted first" "$(sed -n 3p <<<"$out" | cut -c1-4)" "✋ do"

printf 'stale_minutes="30"\n' >"$WATCHKEEPER_DIR/config"
check "stale_minutes from config" "$(menu | head -1)" "✋2 ✅1 ⚙️2"
printf 'stale_minutes=abc\n' >"$WATCHKEEPER_DIR/config"
check "bad stale_minutes falls back to 15" "$(menu | head -1)" "✋2 ✅1 ⚙️2 🕸1"
rm -f "$WATCHKEEPER_DIR/config"

# Hostile values must never become SwiftBar options (bash=... runs a program on click)
cat >"$T/evil.json" <<'EOF'
[{"pid":201,"cwd":"/home/u/x | bash=/tmp/pwn terminal=false","kind":"interactive","sessionId":"m-9 bash=/tmp/pwn","name":"evil\n| bash=/tmp/pwn","status":"idle"},
 {"pid":202,"cwd":"/home/u/ok","kind":"interactive","sessionId":"m-8","name":"ok-8","status":"idle"}]
EOF
jq -nc '{state: "done", mission: "a\n| bash=/tmp/pwn", next: "b | bash=/tmp/pwn\u001b[31m", turn_ended_at: "1; rm -rf /"}' \
  >"$WATCHKEEPER_DIR/sessions/m-8.json"
out=$(HOME="$H" FAKE_AGENTS="$T/evil.json" WATCHKEEPER_CLAUDE="$T/bin/claude" "$MENU")
check "no injected option after a real separator" "$(awk -F'|' 'NF > 1 { for (i = 2; i <= NF; i++) if ($i ~ /pwn/) n++ } END { print n + 0 }' <<<"$out")" "0"
check "no line starts with an injected separator" "$(grep -c '^[[:space:]]*|' <<<"$out")" "0"
check "unsafe session id gets no copy action" "$(grep -c 'param2=m-9' <<<"$out")" "0"
check "safe session id keeps its copy action" "$(grep -c 'param2=m-8 ' <<<"$out")" "1"
check "no raw escape characters" "$(printf '%s' "$out" | LC_ALL=C tr -d '\n\t' | LC_ALL=C grep -c "$(printf '\033')")" "0"

printf '[]' >"$T/empty.json"
check "no sessions" "$(HOME="$H" FAKE_AGENTS="$T/empty.json" WATCHKEEPER_CLAUDE="$T/bin/claude" "$MENU" | head -1)" "⚓"
check "old Claude Code" "$(HOME="$H" WATCHKEEPER_CLAUDE=/usr/bin/false "$MENU" | head -1)" "⚓ !"

# ---------------------------------------------------------------- sessions parity with the menu
# `watchkeeper sessions --json` must tell the same story as the menu: the title
# counts and one row per session (group, minutes, folder, mission). Deliberate
# differences it does not compare:
#   - the order inside a group (Decision 1: the menu keeps `claude agents` order);
#   - the age of a ⏳ row (the menu shows one for a file that says working while
#     the agent isn't busy, never for ⚙️; the JSON can't tell them apart), so the
#     minutes of group 4 rows are blanked on both sides;
#   - the file fallback when `claude` fails (Decision 3: the menu shows a problem);
#   - WATCHKEEPER_NOW in the hook (the hook always uses the clock).
if [ -z "${WATCHKEEPER_BIN:-}" ]; then
  echo "skip: sessions parity needs WATCHKEEPER_BIN"
else
  # The menu title rebuilt from the JSON: ✋ group 1, ✅ 2, ⚙️ 4, 💤 3, 🕸 stale.
  json_title() {
    jq -r '. as $all | def n($g): $all | map(select(.group == $g)) | length;
           [[n(1), "\u270b"], [n(2), "\u2705"], [n(4), "\u2699\ufe0f"], [n(3), "\ud83d\udca4"]]
           | map(select(.[0] > 0) | "\(.[1])\(.[0])") as $parts
           | ($all | map(select(.stale)) | length) as $stale
           | ($parts + (if $stale > 0 then ["\ud83d\udd78\($stale)"] else [] end)) | join(" ") | if . == "" then "\u2693" else . end'
  }
  # The JSON as group|minutes|folder|mission, the mission as the menu prints it.
  json_rows() {  # json_rows NOW
    jq -r --argjson now "$1" 'def clean: gsub("[[:cntrl:]]"; " ") | gsub("[|]"; "∣");
      .[] | [.group, (if .group == 4 or .since == null then "" else (($now - .since) / 60 | floor) end), (.folder | clean),
             ((if .reason == "permission" then "permission? · " else "" end) + (.mission | clean))]
      | map(tostring) | join("|")'
  }
  # The menu session lines (between the first two "---") as group|minutes|folder|mission.
  menu_rows() {
    awk 'NR <= 2 { next } /^---$/ { exit } { print }' | grep -v '^--' | jq -Rr '
      . as $line | sub(" \\| font=Menlo size=12.*$"; "") as $body | $body[0:1] as $icon | ($body | sub("^[^ ]+ "; "")) as $rest
      | (if ($rest | test("^[0-9]+h[0-9]{2}m  ")) then ($rest | capture("^(?<h>[0-9]+)h(?<m>[0-9]{2})m  (?<r>.*)$") | [((.h | tonumber) * 60 + (.m | tonumber)), .r])
         elif ($rest | test("^[0-9]+m  ")) then ($rest | capture("^(?<m>[0-9]+)m  (?<r>.*)$") | [(.m | tonumber), .r])
         else [null, $rest] end) as [$min, $r]
      | (if $icon == "✋" or $icon == "⛔" then 1 elif $icon == "✅" then 2 elif $icon == "💤" then 3
         elif $icon == "⚙" then 4 elif $icon == "⏳" then (if ($line | test("color=#c80")) then 3 else 4 end) else 4 end) as $group
      | ($r | split(" · ")) as $parts
      | [$group, (if $group == 4 or $min == null then "" else $min end), $parts[0], ($parts[1:] | join(" · "))] | map(tostring) | join("|")'
  }
  parity() {  # parity NAME HOME DATA CLAUDE AGENTS NOW EXPECTED_TITLE
    local menu_out json_out
    menu_out=$(HOME="$2" WATCHKEEPER_DIR="$3" WATCHKEEPER_CLAUDE="$4" FAKE_AGENTS="$5" WATCHKEEPER_NOW="$6" "$MENU")
    json_out=$(HOME="$2" WATCHKEEPER_DIR="$3" WATCHKEEPER_CLAUDE="$4" FAKE_AGENTS="$5" WATCHKEEPER_NOW="$6" "$WATCHKEEPER_BIN" sessions --json)
    check "$1: menu title" "$(head -1 <<<"$menu_out")" "$7"
    check "$1: title from the JSON" "$(json_title <<<"$json_out")" "$(head -1 <<<"$menu_out")"
    check "$1: same rows" "$(json_rows "$6" <<<"$json_out" | LC_ALL=C sort)" "$(menu_rows <<<"$menu_out" | LC_ALL=C sort)"
    check "$1: rows are not empty" "$([ -n "$(menu_rows <<<"$menu_out")" ] && echo rows || echo none)" "rows"
  }
  rm -f "$WATCHKEEPER_DIR/config"
  parity "parity (menu fixture)" "$H" "$WATCHKEEPER_DIR" "$T/bin/claude" "$T/agents.json" "$now" "✋2 ✅1 ⚙️2 🕸1"
  cp -R tests/fixtures/design "$T/design"
  NOW_D=$(sed -n 's/^WATCHKEEPER_NOW=//p' "$T/design/fixture.env")
  parity "parity (design fixture)" "$T/design/home" "$T/design/wk" "$T/bin/claude" "$T/design/agents.json" "$NOW_D" "✋3 ✅2 ⚙️2 💤1 🕸4"
fi

# ---------------------------------------------------------------- notifications
D=scripts/dispatch.sh; L=scripts/logbook.sh; W="$WATCHKEEPER_DIR"
mkdir -p "$T/fake"
cat >"$T/fake/curl" <<'EOF'
#!/bin/bash
# records argv and the --config text from stdin; answers like Slack
printf '%s\n' "$@" >"$FAKE_OUT/curl.args"; cat >"$FAKE_OUT/curl.config"
prev=""; for a in "$@"; do [ "$prev" = "--data-binary" ] && printf '%s' "$a" >"$FAKE_OUT/slack.json"; prev="$a"; done
echo slack >>"$FAKE_OUT/sends"
printf '%s' "${FAKE_CODE:-200}"
EOF
cat >"$T/fake/osascript" <<'EOF'
#!/bin/bash
printf '%s\n' "$@" >"$FAKE_OUT/osascript.args"
echo desktop >>"$FAKE_OUT/sends"
EOF
cp "$T/fake/osascript" "$T/fake/notify-send"
# The test guard's other fakes (tests/guard.sh): they record their arguments and exit 0.
for name in security claude launchctl systemctl; do
  printf '#!/bin/bash\nprintf "%%s\\n" "$*" >>"$FAKE_OUT/%s.calls"\n' "$name" >"$T/fake/$name"
done
chmod +x "$T/fake/"*
export FAKE_OUT="$T/out"; mkdir -p "$FAKE_OUT"
terminal_fakes "$T/fake" "$FAKE_OUT"
run() { PATH="$T/fake:$PATH" "$@"; }
reset_out() { rm -f "$FAKE_OUT"/* "$WATCHKEEPER_SYNC"; rm -rf "$W/state/pings"; }
desk() { if [ "$(uname -s)" = Darwin ]; then cat "$FAKE_OUT/osascript.args" 2>/dev/null; else cat "$FAKE_OUT/notify-send.args" 2>/dev/null; fi; }
[ "$(uname -s)" = Darwin ] || cp "$T/fake/osascript" "$T/fake/notify-send" && sed -i.bak 's/osascript.args/notify-send.args/' "$T/fake/notify-send"

S0=1000000
session() {  # session ID STATE [extra json]
  local x="${3:-}"; [ -n "$x" ] || x='{}'
  jq -nc --arg id "$1" --arg st "$2" --argjson t "$S0" --argjson x "$x" \
    '{session_id: $id, cwd: "/home/u/api", state: $st, updated_at: $t, turn_ended_at: $t, started_at: ($t - 600),
      mission: "fix flaky test", next: "choose A or B", transcript_path: "/nonexistent"} + $x' >"$W/sessions/$1.json"
}
# The guard (rulings R2-1, R2-24): from here on a temp HOME and the fake claude.
# Each check below breaks one thing, with everything else valid, so each can fail.
mkdir -p "$T/home"
export HOME="$T/home"
export WATCHKEEPER_CLAUDE="$T/fake/claude"
guard_try() {  # guard_try [PATH]: guard_fakes, the fakes first on PATH by default; prints "EXIT|STDERR"
  local p="${1:-$T/fake:$PATH}" err code
  err=$( (PATH="$p"; guard_fakes "$T/fake") 2>&1 )
  code=$?
  printf '%s|%s' "$code" "$err"
}
guard_fails() {  # guard_fails NAME MESSAGE RESULT: RESULT is exit 1 with MESSAGE
  check "guard fails closed: $1" "${3%%|*}" "1"
  contains "guard fails closed: $1, the reason" "$3" "$2"
}
check "guard passes with every fake in place" "$(guard_try)" "0|"
guard_fails "Keychain backend" "guard: WATCHKEEPER_SECRET_BACKEND is not file" "$(unset WATCHKEEPER_SECRET_BACKEND; guard_try)"
guard_fails "no fake claude" "guard: WATCHKEEPER_CLAUDE is unset" "$(unset WATCHKEEPER_CLAUDE; guard_try)"
guard_fails "HOME outside the temp folder" "guard: HOME is /, not under" "$(HOME=/; guard_try)"
guard_fails "real tools on PATH" "guard: osascript resolves to" "$(guard_try /usr/bin:/bin)"
mv "$T/fake/tmux" "$T/tmux.aside"
guard_fails "no tmux fake" "guard: tmux resolves to" "$(guard_try)"
mv "$T/tmux.aside" "$T/fake/tmux"
guard_fails "TMUX set" "guard: TMUX is set" "$(TMUX=/x,1,0 guard_try)"
PATH="$T/fake:$PATH" guard_fakes "$T/fake"

printf 'https://hooks.slack.com/services/T000/B000/secretTOKEN\n' | bash -c '. scripts/lib.sh; secret_set slack-webhook'
printf 'notify=desktop,slack\n' >"$W/config"

reset_out; session d-1 needs-you; run "$D" schedule d-1 Stop
contains "Stop schedules the first notification" "$(cat "$WATCHKEEPER_SYNC")" "timer d-1 $S0 notify 1 $((S0 + 600))"
contains "Stop schedules the logbook" "$(cat "$WATCHKEEPER_SYNC")" "timer d-1 $S0 logbook 0 $((S0 + 3600))"

reset_out; WATCHKEEPER_NOW=$((S0 + 600)) run "$D" check d-1 "$S0" notify 1
contains "desktop notification title" "$(desk)" "✋ Claude needs you · api"
contains "desktop notification body" "$(desk)" "fix flaky test — waiting 10m — next: choose A or B"
check "slack text" "$(jq -r .text "$FAKE_OUT/slack.json")" $'✋ *api* · fix flaky test — needs you, waiting 10m\nNext: choose A or B'
check "webhook URL not on curl's command line" "$(grep -c 'hooks.slack.com' "$FAKE_OUT/curl.args")" "0"
contains "webhook URL passed on stdin" "$(cat "$FAKE_OUT/curl.config")" 'url = "https://hooks.slack.com/services/T000/B000/secretTOKEN"'
contains "next reminder scheduled" "$(cat "$WATCHKEEPER_SYNC")" "timer d-1 $S0 notify 2 $((S0 + 1800))"
check "osascript gets text as arguments" "$( [ "$(uname -s)" = Darwin ] && sed -n 7p "$FAKE_OUT/osascript.args" || echo '✋ Claude needs you · api')" "✋ Claude needs you · api"

reset_out; session d-1 needs-you '{"updated_at": 1000500}'
WATCHKEEPER_NOW=$((S0 + 600)) run "$D" check d-1 "$S0" notify 1
check "a reply in between cancels the timer" "$(ls "$FAKE_OUT" | wc -l | tr -d ' ')" "0"

reset_out; session d-1 needs-you '{"mission": "<!channel> & co", "next": null}'
WATCHKEEPER_NOW=$((S0 + 600)) run "$D" check d-1 "$S0" notify 1
check "slack escaping, no @channel" "$(jq -r .text "$FAKE_OUT/slack.json")" "✋ *api* · &lt;!channel&gt; &amp; co — needs you, waiting 10m"

reset_out; session d-1 needs-you; printf 'notify=desktop,slack\nnotify_detail=minimal\n' >"$W/config"
WATCHKEEPER_NOW=$((S0 + 4000)) run "$D" check d-1 "$S0" notify 3
check "minimal detail hides mission and next" "$(jq -r .text "$FAKE_OUT/slack.json")" "✋ *api* — needs you, waiting 1h 6m"
check "no reminder after the last level" "$(cat "$WATCHKEEPER_SYNC" 2>/dev/null | wc -l | tr -d ' ')" "0"

reset_out; printf 'notify=desktop\nnotify_daily_max=0\n' >"$W/config"
WATCHKEEPER_NOW=$((S0 + 600)) run "$D" check d-1 "$S0" notify 1
check "daily cap" "$(desk | wc -l | tr -d ' ')" "0"

# Muted session: the same ping that is sent otherwise is not sent, and no reminder is scheduled
reset_out; printf 'notify=desktop\n' >"$W/config"; session s-9 needs-you
WATCHKEEPER_NOW=$((S0 + 600)) run "$D" check s-9 "$S0" notify 1
check "unmuted session: ping sent" "$(desk | grep -c 'Claude needs you')" "1"
check "unmuted session: reminder scheduled" "$(wc -l <"$WATCHKEEPER_SYNC" | tr -d ' ')" "1"
reset_out; mkdir -p "$W/state/muted"; touch "$W/state/muted/s-9"
WATCHKEEPER_NOW=$((S0 + 600)) run "$D" check s-9 "$S0" notify 1
check "muted session: no ping" "$(desk | wc -l | tr -d ' ')" "0"
check "muted session: no reminder" "$(cat "$WATCHKEEPER_SYNC" 2>/dev/null | wc -l | tr -d ' ')" "0"
rm -f "$W/state/muted/s-9"

reset_out; printf 'notify=desktop\n' >"$W/config"; WATCHKEEPER_NOW=$S0 run "$D" pause 60
WATCHKEEPER_NOW=$((S0 + 600)) run "$D" check d-1 "$S0" notify 1
check "paused" "$(desk | wc -l | tr -d ' ')" "0"
run "$D" resume

h=$(date -r "$((S0 + 600))" +%H 2>/dev/null || date -d "@$((S0 + 600))" +%H); h=$((10#$h))
reset_out; printf 'notify=desktop\nquiet_hours=%d-%d\n' "$h" $(( (h + 1) % 24 )) >"$W/config"
WATCHKEEPER_NOW=$((S0 + 600)) run "$D" check d-1 "$S0" notify 1
check "quiet hours" "$(desk | wc -l | tr -d ' ')" "0"

reset_out; printf 'notify=desktop\n' >"$W/config"; session d-2 "done"; run "$D" schedule d-2 Stop
check "finished sessions are quiet by default" "$(grep -c notify "$WATCHKEEPER_SYNC")" "0"
reset_out; printf 'notify=desktop\nnotify_done=1\n' >"$W/config"; run "$D" schedule d-2 Stop
check "notify_done=1" "$(grep -c notify "$WATCHKEEPER_SYNC")" "1"
reset_out; printf 'notify=none\n' >"$W/config"; run "$D" schedule d-1 Stop
check "notify=none" "$(grep -c notify "$WATCHKEEPER_SYNC")" "0"

reset_out; printf 'notify=slack\n' >"$W/config"
printf 'https://evil.example.com/hook\n' | bash -c '. scripts/lib.sh; secret_set slack-webhook'
WATCHKEEPER_NOW=$((S0 + 600)) run "$D" check d-1 "$S0" notify 1
check "only Slack webhook URLs are used" "$([ -e "$FAKE_OUT/curl.args" ] && echo called || echo skipped)" "skipped"

# The Slack payload is built without jq: json_text writes the JSON string
out=$( . scripts/lib.sh; json_text "$(printf 'a"b\\c\nd\te\001f')" )
check "json_text escapes" "$out" '"a\"b\\c\nd\tef"'
check "json_text reads back without the control character" "$(printf '{"t":%s}' "$out" | jq -r .t)" "$(printf 'a"b\\c\nd\tef')"
out=$( . scripts/lib.sh; json_text "$(printf 'r\r✋ api <x> & é')"$'\n' )
check "json_text: CR, a last newline and UTF-8" "$out" '"r\r✋ api <x> & é\n"'
check "json_text: empty" "$( . scripts/lib.sh; json_text '' )" '""'

# Settings with comments after the value
mkdir -p "$W/secrets"; echo https://hooks.slack.com/services/T000/B000/secretTOKEN >"$W/secrets/slack-webhook"
reset_out; session c-1 needs-you; printf 'notify=desktop,slack   # desktop, slack\nnotify_detail=minimal   # folder only\n' >"$W/config"
WATCHKEEPER_NOW=$((S0 + 600)) run "$D" check c-1 "$S0" notify 1
check "inline comments ignored: minimal detail" "$(jq -r .text "$FAKE_OUT/slack.json")" "✋ *api* — needs you, waiting 10m"
printf 'enforce_footer=0  # 1: ask once\n' >"$W/config"
check "inline comments ignored: enforce_footer=0" "$(ev Stop '{"stop_hook_active":false,"last_assistant_message":"no footer"}' c-2 | wc -c | tr -d ' ')" "0"

# Slack never gets the first-prompt guess, the local notification may
reset_out; session g-1 needs-you '{"mission": null, "mission_guess": "my secret prompt text"}'; printf 'notify=desktop,slack\n' >"$W/config"
WATCHKEEPER_NOW=$((S0 + 600)) run "$D" check g-1 "$S0" notify 1
check "Slack: no prompt text" "$(jq -r .text "$FAKE_OUT/slack.json")" $'✋ *api* — needs you, waiting 10m\nNext: choose A or B'
contains "desktop: guess shown locally" "$(desk)" "my secret prompt text"

# Timers stop early once the session changed (perl alarm: fail instead of hanging)
check "timer exits on a changed session" "$(WATCHKEEPER_NOW=$S0 perl -e 'alarm 5; exec @ARGV' "$D" watchkeeper-timer g-1 123 notify 1 $((S0 + 99999)); echo rc=$?)" "rc=0"

# Scripted claude -p runs: no reminders, no logbook
reset_out; printf 'notify=desktop\n' >"$W/config"
CLAUDE_CODE_ENTRYPOINT=sdk-cli ev Stop '{"stop_hook_active":false,"last_assistant_message":"⟦mission: x⟧ ⟦state: needs-you⟧ ⟦next: y⟧"}' p-1 >/dev/null
CLAUDE_CODE_ENTRYPOINT=sdk-cli ev SessionEnd '{}' p-1 >/dev/null
check "claude -p: no timers or logbook" "$(cat "$WATCHKEEPER_SYNC" 2>/dev/null | wc -l | tr -d ' ')" "0"

# Mac slept 2 hours: one message on wake, missed reminders skipped
reset_out; session w-1 needs-you; printf 'notify=desktop\n' >"$W/config"
WATCHKEEPER_NOW=$((S0 + 7200)) run "$D" check w-1 "$S0" notify 1
check "after a long sleep: one message" "$(desk | grep -c 'Claude needs you')" "1"
check "after a long sleep: no overdue reminders" "$(cat "$WATCHKEEPER_SYNC" 2>/dev/null | wc -l | tr -d ' ')" "0"
reset_out; WATCHKEEPER_NOW=$((S0 + 1000)) run "$D" check w-1 "$S0" notify 1 >/dev/null
check "after a short sleep: next reminder kept" "$(cat "$WATCHKEEPER_SYNC")" "timer w-1 $S0 notify 2 $((S0 + 1800))"

# hook -> dispatcher: an unchanged repeat notification sets no new timer
reset_out; printf 'notify=desktop\n' >"$W/config"
CLAUDE_CODE_ENTRYPOINT=cli ev Stop '{"stop_hook_active":false,"last_assistant_message":"⟦mission: x⟧ ⟦state: needs-you⟧ ⟦next: y⟧"}' h-1 >/dev/null
check "hook Stop sets timers" "$(grep -c 'timer h-1' "$WATCHKEEPER_SYNC")" "2"
reset_out; ev Notification '{"message":"Claude is waiting for your input","notification_type":"idle_prompt"}' h-1 >/dev/null
check "repeated idle notification sets none" "$(cat "$WATCHKEEPER_SYNC" 2>/dev/null | wc -l | tr -d ' ')" "0"

# ---------------------------------------------------------------- ping ledger (dispatch.sh)
reset_out; printf 'notify=desktop\n' >"$W/config"; session d-1 needs-you
WATCHKEEPER_NOW=$((S0 + 600)) run "$D" check d-1 "$S0" notify 1
check "a claimed step is sent once" "$(desk | grep -c 'Claude needs you')" "1"
check "the claim holds the time" "$(cat "$W/state/pings/d-1@$S0@n1")" "$((S0 + 600)) bash"
rm -f "$FAKE_OUT/osascript.args" "$FAKE_OUT/notify-send.args"
WATCHKEEPER_NOW=$((S0 + 600)) run "$D" check d-1 "$S0" notify 1
check "a claimed step is not sent again" "$(find "$FAKE_OUT" \( -name osascript.args -o -name notify-send.args \) | wc -l | tr -d ' ')" "0"
check "a claimed step sets one timer only" "$(grep -c 'timer d-1' "$WATCHKEEPER_SYNC")" "1"

reset_out; session d-1 "done"
WATCHKEEPER_NOW=$((S0 + 3600)) run "$D" check d-1 "$S0" logbook 0
WATCHKEEPER_NOW=$((S0 + 3600)) run "$D" check d-1 "$S0" logbook 0
check "logbook step taken once" "$(grep -c 'logbook d-1 idle' "$WATCHKEEPER_SYNC")" "1"

run "$D" claim c-9 "$S0" n1; rc1=$?
run "$D" claim c-9 "$S0" n1; rc2=$?
check "claim: first takes, second does not" "$rc1$rc2" "01"
run "$D" claim c-9 "$S0" ../x; rc3=$?
run "$D" claim c-9 "../$S0" n1; rc4=$?
run "$D" claim c-9 "$S0" n1x; rc5=$?
run "$D" claim c-9 "$S0" n; rc6=$?
check "claim refuses names that are not ledger keys" "$rc3$rc4$rc5$rc6|$(find "$W/state" -name '*x*' | wc -l | tr -d ' ')" "1111|0"

# SessionEnd takes the ended entry once
reset_out; session d-3 ended; run "$D" schedule d-3 SessionEnd; run "$D" schedule d-3 SessionEnd
check "SessionEnd: ended entry written once" "$(grep -c 'logbook d-3 ended' "$WATCHKEEPER_SYNC")" "1"
check "SessionEnd: the e claim is in the ledger" "$(find "$W/state/pings" -name "d-3@$S0@e" | wc -l | tr -d ' ')" "1"

# An unwritable ledger fails open: the ping still goes out
reset_out; printf 'notify=desktop\n' >"$W/config"; session d-1 needs-you
mkdir -p "$W/state/pings"; chmod 555 "$W/state/pings"
if [ -w "$W/state/pings" ]; then echo "skip: ledger unwritable case (running as root)"; else
  WATCHKEEPER_NOW=$((S0 + 600)) run "$D" check d-1 "$S0" notify 1
  check "unwritable ledger: ping still sent" "$(desk | grep -c 'Claude needs you')" "1"
fi
chmod 755 "$W/state/pings"

# The bash hook marks scripted runs and clears the mark on other events
if :; then
  CLAUDE_CODE_ENTRYPOINT=sdk-cli ev Stop '{"stop_hook_active":false,"last_assistant_message":"ok"}' k-1 >/dev/null
  check "bash hook: sdk run marked" "$(jq -r '.sdk' "$W/sessions/k-1.json")" "true"
  CLAUDE_CODE_ENTRYPOINT=cli ev UserPromptSubmit '{"prompt":"go"}' k-1 >/dev/null
  check "bash hook: mark cleared on a cli event" "$(jq -r 'has("sdk")' "$W/sessions/k-1.json")" "false"
fi

reset_out; session d-1 needs-you
WATCHKEEPER_NOW=$((S0 + 600)) run "$D" check d-1 "$S0" notify 2
check "each level has its own claim" "$(find "$W/state/pings" -type f -name "d-1@$S0@n2" | wc -l | tr -d ' ')" "1"
reset_out

# ---------------------------------------------------------------- logbook
reset_out; session l-1 "done" '{"cwd": "/home/u/it'"'"'s; rm -rf ~"}'
WATCHKEEPER_NOW=$((S0 + 100)) "$L" write l-1 idle
WATCHKEEPER_NOW=$((S0 + 200)) "$L" write l-1 ended
md=$(cat "$(WATCHKEEPER_NOW=$((S0 + 200)) "$L" path)")
check "one entry per session" "$(grep -c '^## ' <<<"$md")" "1"
contains "entry heading" "$md" "· it's; rm -rf ~ — fix flaky test"
contains "entry state and next" "$md" "- **State:** done · **Next:** choose A or B"
check "resume command is safely quoted" "$("$L" resume l-1)" "cd '/home/u/it'\''s; rm -rf ~' && claude -r l-1"
check "resume command survives the shell" "$(bash -c "$("$L" resume l-1 | sed 's/ && claude -r l-1$//; s/^cd /printf %s /')")" "/home/u/it's; rm -rf ~"
check "recent entries" "$("$L" recent 5 | jq -r .session_id)" "l-1"

cat >"$T/fake/claude-ai" <<'EOF'
#!/bin/bash
printf '%s\n' "$@" >"$FAKE_OUT/claude.args"; echo "child=${WATCHKEEPER_CHILD:-}" >"$FAKE_OUT/claude.env"; cat >/dev/null
printf 'Goal: fix the test\nDone: found the race\nNext: add a lock\nBlocked: nothing\n'
EOF
chmod +x "$T/fake/claude-ai"
printf '%s\n' '{"type":"user","message":{"content":"please fix the flaky test"}}' '{"type":"assistant","message":{"content":[{"type":"text","text":"Found a race."}]}}' >"$T/transcript.jsonl"
session l-2 "done" "{\"transcript_path\": \"$T/transcript.jsonl\"}"
printf 'logbook_summary=ai\n' >"$W/config"
WATCHKEEPER_CLAUDE="$T/fake/claude-ai" WATCHKEEPER_NOW=$((S0 + 300)) "$L" write l-2 ended
md=$(cat "$(WATCHKEEPER_NOW=$((S0 + 300)) "$L" path)")
contains "AI summary in the entry" "$md" "> Done: found the race"
contains "AI summary uses a small model" "$(cat "$FAKE_OUT/claude.args")" "haiku"
contains "AI summary saves no session" "$(cat "$FAKE_OUT/claude.args")" "--no-session-persistence"
check "AI summary does not trigger watchkeeper again" "$(cat "$FAKE_OUT/claude.env")" "child=1"
rm -f "$W/config"

# ---------------------------------------------------------------- agent parity (dispatch.sh and logbook.sh against agent --once)
# Each case runs dispatch.sh once and `agent --once` once, each from its own
# empty data folder (prep) and the guard's fakes. Compared: the desktop
# arguments and curl's config byte for byte, the Slack JSON, the sends, and
# dispatch.sh's timers against the agent's signals.scheduled. TZ is UTC here,
# so the quiet hour and the quiet day are the same on every machine.
if [ -z "${WATCHKEEPER_BIN:-}" ]; then
  echo "skip: agent parity needs WATCHKEEPER_BIN"
else
  W_WAS="$W"
  unset TZ_WAS
  if [ -n "${TZ+x}" ]; then TZ_WAS="$TZ"; fi
  export TZ=UTC
  SLACK_URL=https://hooks.slack.com/services/T000/B000/secretTOKEN
  if [ "$(uname -s)" = Darwin ]; then DESK=osascript.args; else DESK=notify-send.args; fi

  prep() {  # prep CONFIG: an empty data folder with the agent's baseline, the Slack link and CONFIG
    rm -rf "$T/pw"; W="$T/pw"; export WATCHKEEPER_DIR="$W"
    mkdir -p "$W/sessions" "$W/state" "$W/secrets"
    echo 0 >"$W/state/agent_since"
    (umask 077; printf '%s\n' "$SLACK_URL" >"$W/secrets/slack-webhook")
    printf '%b\n' "$1" >"$W/config"
    reset_out
  }
  ag() {  # ag NOW: one agent tick with the guard's fakes; never the real claude, never the real HOME
    HOME="$T/home" WATCHKEEPER_CLAUDE="${AG_CLAUDE:-$T/fake/claude}" WATCHKEEPER_NOW="$1" run "$WATCHKEEPER_BIN" agent --once
  }
  keep() {  # keep DIR: this run's fake outputs, timers and logbook
    rm -rf "$1"; mkdir -p "$1"
    cp -R "$FAKE_OUT/." "$1/"
    if [ -f "$WATCHKEEPER_SYNC" ]; then cp "$WATCHKEEPER_SYNC" "$1/sync.log"; fi
    if [ -d "$W/logbook" ]; then cp -R "$W/logbook" "$1/logbook"; fi
  }
  pair() {  # pair CONFIG SETUP NOW DISPATCH_ARGS...: dispatch.sh into $T/pb, then the agent into $T/pa
    local cfg="$1" setup="$2" now="$3"
    shift 3
    prep "$cfg"; "$setup"; WATCHKEEPER_NOW="$now" run "$D" "$@"; keep "$T/pb"
    prep "$cfg"; "$setup"; ag "$now" >"$FAKE_OUT/signals.json"; keep "$T/pa"
  }
  same() {  # same NAME FILE: the agent's FILE is dispatch.sh's, byte for byte (missing on both fails)
    if [ -f "$T/pb/$2" ] && cmp -s "$T/pb/$2" "$T/pa/$2"; then pass=$((pass + 1))
    else fail=$((fail + 1)); printf 'FAIL %s\n  dispatch.sh: %s\n  agent:       %s\n' "$1" "$(cat "$T/pb/$2" 2>/dev/null)" "$(cat "$T/pa/$2" 2>/dev/null)"; fi
  }
  sends() { if [ -f "$T/$1/sends" ]; then wc -l <"$T/$1/sends" | tr -d ' '; else echo 0; fi; }
  slackjson() { if [ -f "$T/$1/slack.json" ]; then jq -S . "$T/$1/slack.json"; fi; }
  stext() { if [ -f "$T/$1/slack.json" ]; then jq -r .text "$T/$1/slack.json"; fi; }
  timers() { awk -v k="$1" '$1 == "timer" && $4 == k { print $2, $5, $6 }' "$T/pb/sync.log" 2>/dev/null | LC_ALL=C sort; }
  rows() { jq -r --arg k "$1" '.scheduled[] | select(.kind == $k) | "\(.sid) \(.level) \(.at)"' "$T/pa/signals.json" | LC_ALL=C sort; }
  skips() { jq -r 'select(.kind == "ping_skipped") | .why' "$W"/events/*.jsonl 2>/dev/null; }

  d1() { session d-1 needs-you; }
  pair 'notify=desktop,slack' d1 "$S0" schedule d-1 Stop
  check "agent parity, Stop: nothing sent" "$(sends pa)|$(sends pb)" "0|0"
  check "agent parity, Stop: the first ping" "$(rows ping)" "$(timers notify)"
  check "agent parity, Stop: the logbook" "$(rows logbook)" "$(timers logbook)"
  check "agent parity, Stop: rows" "$(rows ping)|$(rows logbook)" "d-1 1 $((S0 + 600))|d-1 0 $((S0 + 3600))"

  pair 'notify=desktop,slack' d1 $((S0 + 600)) check d-1 "$S0" notify 1
  check "agent parity, first ping: sends" "$(sends pa)|$(sends pb)" "2|2"
  same "agent parity, first ping: channels in order" sends
  same "agent parity, first ping: desktop arguments" "$DESK"
  same "agent parity, first ping: curl config" curl.config
  check "agent parity, first ping: Slack JSON" "$(slackjson pa)" "$(slackjson pb)"
  check "agent parity, first ping: next" "$(rows ping)" "$(timers notify)"
  check "agent parity, first ping: level 2 next" "$(rows ping)" "d-1 2 $((S0 + 1800))"

  d1_reply() { session d-1 needs-you '{"updated_at": 1000500}'; }
  pair 'notify=desktop,slack' d1_reply $((S0 + 600)) check d-1 "$S0" notify 1
  check "agent parity, a reply cancels" "$(sends pa)|$(sends pb)|$(rows ping)" "0|0|"

  d1_esc() { session d-1 needs-you '{"mission": "<!channel> & co", "next": null}'; }
  pair 'notify=desktop,slack' d1_esc $((S0 + 600)) check d-1 "$S0" notify 1
  check "agent parity, Slack escaping" "$(stext pa)" "$(stext pb)"
  check "agent parity, Slack escaping: text" "$(stext pa)" "✋ *api* · &lt;!channel&gt; &amp; co — needs you, waiting 10m"

  cfg3='notify=desktop,slack\nnotify_detail=minimal\nnotify_repeat=30,60'
  prep "$cfg3"; d1; WATCHKEEPER_NOW=$((S0 + 4000)) run "$D" check d-1 "$S0" notify 3; keep "$T/pb"
  prep "$cfg3"; d1; mkdir -p "$W/state/pings"
  printf '%s bash\n' $((S0 + 600)) >"$W/state/pings/d-1@$S0@n1"
  printf '%s bash\n' $((S0 + 1800)) >"$W/state/pings/d-1@$S0@n2"
  ag $((S0 + 4000)) >"$FAKE_OUT/signals.json"; keep "$T/pa"
  check "agent parity, minimal level 3" "$(stext pa)" "$(stext pb)"
  check "agent parity, minimal level 3: text" "$(stext pa)" "✋ *api* — needs you, waiting 1h 6m"
  check "agent parity, minimal level 3: no later ping" "$(rows ping)|$(timers notify)" "|"

  pair 'notify=desktop\nnotify_daily_max=0' d1 $((S0 + 600)) check d-1 "$S0" notify 1
  check "agent parity, daily cap" "$(sends pa)|$(sends pb)" "0|0"
  check "agent parity, daily cap: next" "$(rows ping)|$(timers notify)" "d-1 2 $((S0 + 1800))|d-1 2 $((S0 + 1800))"

  s9() { session s-9 needs-you; }
  pair 'notify=desktop' s9 $((S0 + 600)) check s-9 "$S0" notify 1
  check "agent parity, unmuted: one send" "$(sends pa)|$(sends pb)" "1|1"
  same "agent parity, unmuted: desktop arguments" "$DESK"
  check "agent parity, unmuted: level 2 next" "$(rows ping)" "$(timers notify)"
  check "agent parity, unmuted: rows" "$(rows ping)" "s-9 2 $((S0 + 1800))"
  s9_muted() { session s-9 needs-you; mkdir -p "$W/state/muted"; touch "$W/state/muted/s-9"; }
  pair 'notify=desktop' s9_muted $((S0 + 600)) check s-9 "$S0" notify 1
  check "agent parity, muted: no send, nothing next" "$(sends pa)|$(sends pb)|$(rows ping)|$(timers notify)" "0|0||"

  d1_paused() { session d-1 needs-you; WATCHKEEPER_NOW=$S0 run "$D" pause 60; }
  pair 'notify=desktop' d1_paused $((S0 + 600)) check d-1 "$S0" notify 1
  check "agent parity, paused" "$(sends pa)|$(sends pb)" "0|0"
  check "agent parity, paused: next" "$(rows ping)|$(timers notify)" "d-1 2 $((S0 + 1800))|d-1 2 $((S0 + 1800))"

  h=$(date -r "$((S0 + 600))" +%H 2>/dev/null || date -d "@$((S0 + 600))" +%H); h=$((10#$h))
  quiet_end=$(( ((S0 + 600) / 3600 + 1) * 3600 ))
  pair "notify=desktop\nquiet_hours=$h-$(( (h + 1) % 24 ))" d1 $((S0 + 600)) check d-1 "$S0" notify 1
  check "agent parity, quiet hours" "$(sends pa)|$(sends pb)" "0|0"
  check "agent parity, quiet hours: catch-up when quiet ends" "$(jq -r '.quiet_catchup[] | "\(.sid) \(.at)"' "$T/pa/signals.json")" "d-1 $quiet_end"
  # The one designed difference: the agent also lists the catch-up; dispatch.sh has no catch-up.
  check "agent parity, quiet hours: next step as dispatch.sh" \
    "$(jq -r '.scheduled[] | select(.kind == "ping" and .why != "catch_up") | "\(.sid) \(.level) \(.at)"' "$T/pa/signals.json")" "$(timers notify)"
  check "agent parity, quiet hours: rows" "$(rows ping | tr '\n' ';')|$(timers notify | tr '\n' ';')" \
    "d-1 1 $quiet_end;d-1 2 $((S0 + 1800));|d-1 2 $((S0 + 1800));"

  d2() { session d-2 "done"; }
  count() { grep -c . || true; }
  pair 'notify=desktop' d2 "$S0" schedule d-2 Stop
  check "agent parity, done is quiet by default" "$(rows ping | count)|$(timers notify | count)" "0|0"
  pair 'notify=desktop\nnotify_done=1' d2 "$S0" schedule d-2 Stop
  check "agent parity, notify_done=1" "$(rows ping | count)|$(timers notify | count)" "1|1"
  check "agent parity, notify_done=1: the same step" "$(rows ping)" "$(timers notify)"
  pair 'notify=none' d1 "$S0" schedule d-1 Stop
  check "agent parity, notify=none" "$(rows ping | count)|$(timers notify | count)" "0|0"
  pair 'notify=desktop\nnotify_done=1' d2 $((S0 + 600)) check d-2 "$S0" notify 1
  check "agent parity, finished: one send" "$(sends pa)|$(sends pb)" "1|1"
  same "agent parity, finished: desktop arguments" "$DESK"
  check "agent parity, finished: reminders as dispatch.sh" "$(rows ping)|$(timers notify)" "d-2 2 $((S0 + 1800))|d-2 2 $((S0 + 1800))"

  d1_evil() { session d-1 needs-you; printf 'https://evil.example.com/hook\n' >"$W/secrets/slack-webhook"; }
  pair 'notify=slack' d1_evil $((S0 + 600)) check d-1 "$S0" notify 1
  ran() { if [ -e "$1" ]; then echo ran; else echo no; fi; }
  check "agent parity, evil link: curl never runs" "$(ran "$T/pa/curl.args")|$(ran "$T/pb/curl.args")" "no|no"

  c1() { session c-1 needs-you; }
  pair 'notify=desktop,slack   # desktop, slack\nnotify_detail=minimal   # folder only' c1 $((S0 + 600)) check c-1 "$S0" notify 1
  check "agent parity, inline comments" "$(stext pa)" "$(stext pb)"
  check "agent parity, inline comments: text" "$(stext pa)" "✋ *api* — needs you, waiting 10m"

  g1() { session g-1 needs-you '{"mission": null, "mission_guess": "my secret prompt text"}'; }
  pair 'notify=desktop,slack' g1 $((S0 + 600)) check g-1 "$S0" notify 1
  same "agent parity, prompt text: desktop arguments" "$DESK"
  check "agent parity, prompt text: Slack" "$(stext pa)" "$(stext pb)"
  check "agent parity, prompt text: not in Slack" "$(stext pa)" $'✋ *api* — needs you, waiting 10m\nNext: choose A or B'

  prep 'notify=desktop'
  CLAUDE_CODE_ENTRYPOINT=sdk-cli ev Stop '{"stop_hook_active":false,"last_assistant_message":"⟦mission: x⟧ ⟦state: needs-you⟧ ⟦next: y⟧"}' p-1 >/dev/null
  CLAUDE_CODE_ENTRYPOINT=sdk-cli ev SessionEnd '{}' p-1 >/dev/null
  ag $(( $(date +%s) + 7200 )) >"$FAKE_OUT/signals.json"; keep "$T/pa"
  check "agent parity, claude -p: marked" "$(jq -r .sdk "$W/sessions/p-1.json")" "true"
  check "agent parity, claude -p: no ping, nothing scheduled, no logbook" \
    "$(sends pa)|$(jq -c '[.scheduled[] | select(.sid == "p-1")]' "$T/pa/signals.json")|$(find "$W" -path '*logbook*' -type f | wc -l | tr -d ' ')" "0|[]|0"

  w1() { session w-1 needs-you; }
  pair 'notify=desktop' w1 $((S0 + 7200)) check w-1 "$S0" notify 1
  check "agent parity, long sleep: one message" "$(sends pa)|$(sends pb)" "1|1"
  same "agent parity, long sleep: desktop arguments" "$DESK"
  check "agent parity, long sleep: no overdue reminders" "$(rows ping)|$(timers notify)" "|"
  pair 'notify=desktop' w1 $((S0 + 1000)) check w-1 "$S0" notify 1
  check "agent parity, short sleep: one message" "$(sends pa)|$(sends pb)" "1|1"
  check "agent parity, short sleep: next reminder kept" "$(rows ping)|$(timers notify)" "w-1 2 $((S0 + 1800))|w-1 2 $((S0 + 1800))"

  # The logbook: an idle entry, then the ended one (logbook.sh write against two ticks).
  l1() { session l-1 "done" '{"cwd": "/home/u/it'"'"'s; rm -rf ~"}'; }
  l1_ends() {
    jq -c --argjson t $((S0 + 150)) '.state = "ended" | .updated_at = $t' "$W/sessions/l-1.json" >"$W/sessions/l-1.next"
    mv "$W/sessions/l-1.next" "$W/sessions/l-1.json"
  }
  lday=$(basename "$(WATCHKEEPER_NOW=$((S0 + 200)) "$L" path)")
  prep ''; l1
  WATCHKEEPER_NOW=$((S0 + 100)) "$L" write l-1 idle; l1_ends
  WATCHKEEPER_NOW=$((S0 + 200)) "$L" write l-1 ended; keep "$T/pb"
  prep 'logbook_after=1'; l1
  ag $((S0 + 100)) >/dev/null; l1_ends
  ag $((S0 + 200)) >"$FAKE_OUT/signals.json"; keep "$T/pa"
  same "agent parity, logbook: the day's markdown" "logbook/$lday"
  contains "agent parity, logbook: the ended entry" "$(cat "$T/pa/logbook/$lday")" "- **State:** ended · **Next:** choose A or B"
  check "agent parity, logbook: recent reads the agent's entry" "$("$L" recent 5 | jq -r .session_id)" "l-1"

  l2() { session l-2 ended "{\"transcript_path\": \"$T/transcript.jsonl\"}"; }
  prep 'logbook_summary=ai'; l2
  WATCHKEEPER_CLAUDE="$T/fake/claude-ai" WATCHKEEPER_NOW=$((S0 + 300)) "$L" write l-2 ended; keep "$T/pb"
  prep 'logbook_summary=ai'; l2
  AG_CLAUDE="$T/fake/claude-ai" ag $((S0 + 300)) >"$FAKE_OUT/signals.json"; keep "$T/pa"
  same "agent parity, AI summary: the day's markdown" "logbook/$lday"
  contains "agent parity, AI summary: in the entry" "$(cat "$T/pa/logbook/$lday")" "> Done: found the race"
  same "agent parity, AI summary: claude arguments" claude.args
  contains "agent parity, AI summary: a small model" "$(cat "$T/pa/claude.args")" "haiku"
  contains "agent parity, AI summary: no session saved" "$(cat "$T/pa/claude.args")" "--no-session-persistence"
  check "agent parity, AI summary: no watchkeeper inside" "$(cat "$T/pa/claude.env")" "child=1"

  # New in the agent: steps, folder rules, quiet days, the catch-up after quiet hours.
  prep 'notify=desktop,slack\nnotify_steps=0:desktop,5:desktop+slack'; d1
  ag "$S0" >"$FAKE_OUT/signals.json"; keep "$T/pa"
  check "agent steps: the first on the desktop only" "$(tr '\n' ' ' <"$T/pa/sends")" "desktop "
  rm -f "$FAKE_OUT"/*
  ag $((S0 + 300)) >"$FAKE_OUT/signals.json"; keep "$T/pa"
  check "agent steps: the second on both" "$(tr '\n' ' ' <"$T/pa/sends")" "desktop slack "

  prep 'notify=desktop'; d1; printf 'api never\n' >"$W/rules"
  ag $((S0 + 600)) >"$FAKE_OUT/signals.json"; keep "$T/pa"
  check "agent rules: never" "$(sends pa)|$(skips)" "0|rule"

  wd=$(date -r "$((S0 + 600))" +%w 2>/dev/null || date -d "@$((S0 + 600))" +%w)
  case "$wd" in
    0) wday=sun ;; 1) wday=mon ;; 2) wday=tue ;; 3) wday=wed ;; 4) wday=thu ;; 5) wday=fri ;; *) wday=sat ;;
  esac
  prep "notify=desktop\nquiet_all_day=$wday"; d1
  ag $((S0 + 600)) >"$FAKE_OUT/signals.json"; keep "$T/pa"
  check "agent quiet day" "$(sends pa)|$(skips)" "0|quiet_hours"

  prep "notify=desktop,slack\nquiet_hours=$h-$(( (h + 1) % 24 ))"; d1
  ag $((S0 + 600)) >"$FAKE_OUT/signals.json"; keep "$T/pa"
  check "agent catch-up: nothing in quiet hours" "$(sends pa)" "0"
  rm -f "$FAKE_OUT"/*
  ag "$quiet_end" >"$FAKE_OUT/signals.json"; keep "$T/pa"
  check "agent catch-up: one ping when quiet ends" "$(tr '\n' ' ' <"$T/pa/sends")" "desktop slack "
  check "agent catch-up: the same text, the new wait" "$(stext pa)" \
    "$(printf '✋ *api* · fix flaky test — needs you, waiting %dm\nNext: choose A or B' $(( (quiet_end - S0) / 60 )))"
  rm -f "$FAKE_OUT"/*
  ag "$quiet_end" >"$FAKE_OUT/signals.json"; keep "$T/pa"
  check "agent catch-up: once" "$(sends pa)" "0"

  W="$W_WAS"; export WATCHKEEPER_DIR="$W"
  if [ -n "${TZ_WAS+x}" ]; then export TZ="$TZ_WAS"; else unset TZ; fi
  reset_out
fi

# ---------------------------------------------------------------- notification setup
SETUP=scripts/setup.sh
cnf() { sed -n "s/^$1=//p" "$W/config" 2>/dev/null; }
answer() { printf '%s\n' "$@" >"$T/answers"; }
URL=https://hooks.slack.com/services/T1/B1/abcDEF123
reset_out; rm -f "$W/config"; answer 1
WATCHKEEPER_TTY="$T/answers" run "$SETUP" >/dev/null
check "setup 1: desktop" "$(cnf notify)" "desktop"
contains "setup 1: sends a test notification" "$(desk)" "Notifications are on"

reset_out; answer 2 "$URL"
WATCHKEEPER_TTY="$T/answers" run "$SETUP" >/dev/null
check "setup 2: desktop and slack" "$(cnf notify)" "desktop,slack"
check "setup 2: link saved privately" "$(ls -l "$W/secrets/slack-webhook" | cut -c1-10)" "-rw-------"
check "setup 2: link not in config" "$(grep -c hooks.slack "$W/config")" "0"
contains "setup 2: Slack test message" "$(jq -r .text "$FAKE_OUT/slack.json")" "Watchkeeper* is connected"

reset_out; answer 3 "http://hooks.slack.com/services/x" "https://hooks.slack.com.evil.example/services/x" "https://hooks.slack.com/services/x\"y"
WATCHKEEPER_TTY="$T/answers" run "$SETUP" >/dev/null
check "setup 3 with bad links: falls back to desktop" "$(cnf notify)" "desktop"
check "setup 3 with bad links: nothing sent" "$([ -e "$FAKE_OUT/curl.args" ] && echo sent || echo none)" "none"
check "setup 3 with bad links: old link forgotten" "$([ -e "$W/secrets/slack-webhook" ] && echo kept || echo gone)" "gone"

reset_out; answer 3 "$URL" "$URL" "$URL"
FAKE_CODE=404 WATCHKEEPER_TTY="$T/answers" run "$SETUP" >/dev/null
check "setup 3, Slack refuses: falls back" "$(cnf notify)" "desktop"
check "setup 3, Slack refuses: link not kept" "$([ -e "$W/secrets/slack-webhook" ] && echo kept || echo gone)" "gone"

reset_out; answer 3 "$URL"
WATCHKEEPER_TTY="$T/answers" run "$SETUP" >/dev/null
check "setup 3: slack only" "$(cnf notify)" "slack"
answer 4
WATCHKEEPER_TTY="$T/answers" run "$SETUP" >/dev/null
check "setup 4: off" "$(cnf notify)" "none"
check "setup 4: Slack link deleted" "$([ -e "$W/secrets/slack-webhook" ] && echo kept || echo gone)" "gone"
WATCHKEEPER_TTY=/nonexistent run "$SETUP" >/dev/null
check "no terminal: keeps the choice" "$(cnf notify)" "none"
printf 'stale_minutes=20\n' >"$W/config"
run "$SETUP" --default >/dev/null
check "--default: desktop, other settings kept" "$(cnf notify),$(cnf stale_minutes)" "desktop,20"
rm -f "$W/config"

# ---------------------------------------------------------------- menu: notifications and logbook
mkdir -p "$H/.local/bin"
for b in pbcopy open; do printf '#!/bin/bash\n{ [ $# -gt 0 ] && printf "%%s " "$@"; cat 2>/dev/null; } >"$FAKE_OUT/%s.out" </dev/stdin\n' "$b" >"$H/.local/bin/$b"; done
chmod +x "$H/.local/bin/"*
reset_out; out=$(menu)
contains "menu: notifications default" "$out" "🔔 Notifications: Mac"
contains "menu: test notification item" "$out" "param1=test-notify"
contains "menu: settings open in a terminal" "$out" "param1=setup terminal=true"
contains "menu: closed session in logbook" "$out" "--it's; rm -rf ~ · fix flaky test | bash="
contains "menu: logbook resume action" "$out" "param1=copy-resume param2=l-1 "
printf 'notify=desktop,slack\n' >"$W/config"; contains "menu: Mac + Slack" "$(menu)" "🔔 Notifications: Mac + Slack"
printf 'notify=none\n' >"$W/config"; out=$(menu)
contains "menu: notifications off" "$out" "🔔 Notifications: off"
check "menu: no test item when off" "$(grep -c 'param1=test-notify' <<<"$out")" "0"
rm -f "$W/config"
HOME="$H" "$MENU" pause; out=$(menu)
contains "menu: paused" "$out" "🔕 Notifications paused until"
contains "menu: resume item" "$out" "param1=unpause"
HOME="$H" "$MENU" unpause; contains "menu: resumed" "$(menu)" "🔔 Notifications: Mac"
HOME="$H" "$MENU" copy-resume l-1
check "menu: copies the resume command" "$(cat "$FAKE_OUT/pbcopy.out")" "cd '/home/u/it'\''s; rm -rf ~' && claude -r l-1"
reset_out; HOME="$H" "$MENU" copy-resume '../x'
check "menu: unsafe id copies nothing" "$([ -e "$FAKE_OUT/pbcopy.out" ] && echo copied || echo none)" "none"
HOME="$H" "$MENU" log 'x; rm'
check "menu: bad day opens nothing" "$([ -e "$FAKE_OUT/open.out" ] && echo opened || echo none)" "none"

# ---------------------------------------------------------------- conf_set goes through the binary (ruling R2-29)
# Whenever the binary is installed (a regular executable file, whatever its version, the same
# rule as the hook's handover), bash writes go through it and take its config lock.
PV=$(jq -r .version .claude-plugin/plugin.json)
CS="$T/confset"
cs_set() { ( unset WATCHKEEPER_BIN; WATCHKEEPER_DIR="$CS"; . scripts/lib.sh; conf_set "$@" ); }
cs_bin() {  # cs_bin VERSION: a binary in $CS/bin that records every call and reports VERSION
  mkdir -p "$CS/bin"
  printf '#!/bin/sh\nprintf "%%s|%%s\\n" "$WATCHKEEPER_DIR" "$*" >>"%s/calls"\nif [ "$1" = --version ]; then echo "watchkeeper %s"; fi\n' \
    "$CS" "$1" >"$CS/bin/watchkeeper"
  chmod +x "$CS/bin/watchkeeper"
}
cs_lock() { if [ -e "$CS/state/config.lock" ]; then echo lock; else echo none; fi; }
cs_fresh() { rm -rf "$CS"; mkdir -p "$CS"; printf 'stale_minutes=20\n' >"$CS/config"; }
cs_fresh; cs_bin "$PV"
cs_set notify slack
check "conf_set: hands off to the binary, no version asked" "$(cat "$CS/calls" 2>/dev/null)" "$CS|config set notify slack"
check "conf_set: no bash write beside it" "$(cat "$CS/config")" "stale_minutes=20"
cs_fresh; cs_bin 0.0.1
cs_set notify slack
check "conf_set: a binary of another version gets the write" "$(cat "$CS/calls" 2>/dev/null)" "$CS|config set notify slack"
check "conf_set: another version, no bash write beside it" "$(cat "$CS/config")" "stale_minutes=20"
cs_fresh; mkdir -p "$CS/bin"; printf '#!/bin/sh\necho ran >>"%s/calls"\n' "$CS" >"$CS/bin/watchkeeper"; chmod -x "$CS/bin/watchkeeper"
cs_set notify slack
check "conf_set: a binary that can't run is not used" "$(cat "$CS/calls" 2>/dev/null)" ""
check "conf_set: a binary that can't run, bash writes" "$(cat "$CS/config")" "$(printf 'stale_minutes=20\nnotify=slack')"
cs_fresh
cs_set notify slack
check "conf_set: no binary, bash writes as before" "$(cat "$CS/config")" "$(printf 'stale_minutes=20\nnotify=slack')"
check "conf_set: no binary, no lock file" "$(cs_lock)" "none"
if [ -n "${WATCHKEEPER_BIN:-}" ]; then
  cs_fresh
  ( WATCHKEEPER_DIR="$CS"; . scripts/lib.sh; conf_set notify slack )
  check "conf_set: WATCHKEEPER_BIN takes the config lock" "$(cs_lock)" "lock"
  check "conf_set: WATCHKEEPER_BIN writes the value" "$(cat "$CS/config")" "$(printf 'stale_minutes=20\nnotify=slack')"
else
  echo "skip: conf_set through the real binary (needs WATCHKEEPER_BIN)"
fi

# ---------------------------------------------------------------- config get/set parity (native binary only)
if [ -n "${WATCHKEEPER_BIN:-}" ]; then
  CW="$T/cfgwk"; rm -rf "$CW"; mkdir -p "$CW"
  printf '\tnotify = "desktop,slack"\t# both\r\nstale_minutes=20 # x\nquiet_hours=22-8\nodd=a\tb\n' >"$CW/config"
  cfgbash() {  # cfgbash KEY DEFAULT: what the bash scripts read
    ( WATCHKEEPER_DIR="$CW"; . scripts/lib.sh; conf "$@" )
  }
  cfgbin() { WATCHKEEPER_DIR="$CW" "$WATCHKEEPER_BIN" config "$@"; }
  while IFS='|' read -r k d; do
    check "config get $k matches conf" "$(cfgbin get "$k")" "$(cfgbash "$k" "$d")"
  done <<'KEYS'
stale_minutes|15
enforce_footer|0
notify|desktop
notify_on|question,permission,blocked
notify_after|10
notify_repeat|30,90
notify_steps|
notify_done|0
notify_detail|mission
notify_daily_max|20
quiet_hours|
quiet_all_day|
logbook_after|60
logbook_days|30
logbook_summary|basic
KEYS
  cfgbin set notify slack; cfgbin set quiet_hours 22:00-07:00
  cfgbin set notify_steps 010:desktop+slack; cfgbin set notify_on blocked,question
  check "config set notify_steps read by conf" "$(cfgbash notify_steps '')" "10:desktop+slack"
  check "config set notify_on read by conf" "$(cfgbash notify_on '')" "blocked,question"
  check "config set notify read by conf" "$(cfgbash notify desktop)" "slack"
  check "config set quiet_hours read by conf" "$(cfgbash quiet_hours '')" "22-7"
  check "config set keeps the comment" "$(grep -c '# both' "$CW/config")" "1"
  check "config set keeps unknown lines" "$(grep -c '^odd=' "$CW/config")" "1"
  cp "$CW/config" "$T/cfg.before"
  cfgbin set stale_minutes "5 6" 2>/dev/null
  check "refused config set exits 1" "$?" "1"
  check "refused config set leaves the file" "$(cmp "$T/cfg.before" "$CW/config" && echo same)" "same"
  cfgbin set notify macos; check "config set notify macos exits 0" "$?" "0"
  check "channels reads macos as desktop" "$( WATCHKEEPER_DIR="$CW"; . scripts/lib.sh; channels )" "desktop"
else
  echo "skip: config parity (needs WATCHKEEPER_BIN)"
fi

printf '\n%d passed, %d failed\n' "$pass" "$fail"
[ "$fail" = 0 ]
