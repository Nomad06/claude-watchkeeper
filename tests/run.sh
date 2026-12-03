#!/usr/bin/env bash
# Self-contained tests for the hook and the menu-bar script.
# No Claude Code, no network, made-up data only. Run:  tests/run.sh
set -u
cd "$(dirname "$0")/.." || exit 1

T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
export WATCHKEEPER_DIR="$T/wk"
HOOK=scripts/watchkeeper.sh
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
    | "$HOOK" "$1"
}
st() { jq -r "$1" "$WATCHKEEPER_DIR/sessions/s-1.json"; }

# ---------------------------------------------------------------- hook
out=$(CLAUDE_CODE_ENTRYPOINT=cli ev SessionStart '{"source":"startup"}')
contains "interactive session gets the footer rule" "$out" "⟦mission:"
check "claude -p gets no footer rule" "$(CLAUDE_CODE_ENTRYPOINT=sdk-cli ev SessionStart '{"source":"startup"}' | wc -l | tr -d ' ')" "0"
check "forced footer rule" "$(CLAUDE_CODE_ENTRYPOINT=sdk-cli WATCHKEEPER_FORCE=1 ev SessionStart '{}' | grep -c '⟦mission:')" "1"
check "state after start" "$(st .state)" "idle"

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
check "unsafe session id ignored" "$(ls "$WATCHKEEPER_DIR" | tr '\n' ' ')" "sessions "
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

printf '\n%d passed, %d failed\n' "$pass" "$fail"
[ "$fail" = 0 ]
