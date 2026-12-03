#!/usr/bin/env bash
# <xbar.title>Claude Watchkeeper</xbar.title>
# <xbar.desc>Which Claude Code sessions need you, which are done, which you forgot.</xbar.desc>
# <xbar.dependencies>claude,jq</xbar.dependencies>
# <swiftbar.hideRunInTerminal>true</swiftbar.hideRunInTerminal>
# <swiftbar.hideDisablePlugin>true</swiftbar.hideDisablePlugin>
#
# SwiftBar menu-bar plugin (".30s." = refresh every 30 seconds). Reads only local data:
#   ~/.claude/watchkeeper/sessions/<id>.json   written by the watchkeeper hooks
#   `claude agents --json`                     Claude Code's list of live sessions
#   ~/.claude/sessions/<pid>.json              Claude Code internal file, idle time only
#   the session transcript                     first prompt, until the hooks know the mission

export PATH="$HOME/.claude/watchkeeper/bin:$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:${PATH:-}"
export LC_ALL="${LC_ALL:-en_US.UTF-8}"        # SwiftBar starts plugins without a locale
CLAUDE="${WATCHKEEPER_CLAUDE:-claude}"
ROOT="${WATCHKEEPER_DIR:-$HOME/.claude/watchkeeper}"
DATA="$ROOT/sessions"
conf() { sed -n "s/^[[:space:]]*$1[[:space:]]*=[[:space:]]*//p" "$ROOT/config" 2>/dev/null | tail -1 | tr -d "\"' \r"; }
STALE_MIN="${WATCHKEEPER_STALE_MIN:-$(conf stale_minutes)}"   # idle this long = "forgotten?"
case "$STALE_MIN" in ''|*[!0-9]*) STALE_MIN=15 ;; esac
US=$'\x1f'                                    # field separator (tabs collapse in `read`)
# Every value from outside goes through CLEAN before it reaches a menu line: SwiftBar
# reads "| key=value" as options (bash=... runs a program on click), and a line break
# starts a new menu line. So: control characters -> space, "|" -> look-alike "∣".
CLEAN='def clean: tostring | gsub("[[:cntrl:]]"; " ") | gsub("[|]"; "∣");'
SELF="${WATCHKEEPER_SELF:-$0}"                # file SwiftBar runs (the installed stub)

case "${1:-}" in copy) printf %s "${2:-}" | pbcopy; exit 0 ;; esac

problem() {  # menu-bar title, then a hint line
  echo "⚓ !"; echo "---"; echo "$1"; [ -n "${2:-}" ] && echo "$2"; echo "---"; echo "Refresh | refresh=true"; exit 0
}
command -v jq >/dev/null      || problem "jq is missing" "Run the watchkeeper installer again."
command -v "$CLAUDE" >/dev/null || problem "Claude Code not found" "Install it, then run the watchkeeper installer again."
json=$("$CLAUDE" agents --json 2>/dev/null) && jq -e 'type == "array"' <<<"$json" >/dev/null 2>&1 \
  || problem "This Claude Code version can't list sessions" "Update it: run  claude update  in a terminal."

now=$(date +%s)

age() {  # seconds epoch -> "7m" / "2h05m"
  local m=$(( (now - $1) / 60 ))
  if (( m < 60 )); then echo "${m}m"; else printf '%dh%02dm\n' $((m / 60)) $((m % 60)); fi
}

first_prompt() {  # fallback purpose: the first human prompt in the transcript
  local f; f=$(ls "$HOME"/.claude/projects/*/"$1".jsonl 2>/dev/null | head -1)
  [ -n "$f" ] || return 0
  head -n 400 "$f" | jq -rn "$CLEAN"' first(inputs | select(.type == "user" and (.isMeta | not))
      | (.message.content // "") | if type == "string" then . else (map(select(.type == "text") | .text) | first // "") end
      | select(test("\\A\\s*(<|\\[|Caveat:)") | not) | gsub("\\s+"; " ") | select(length > 1))
      | if length > 60 then .[0:59] + "…" else . end | clean' 2>/dev/null
}

rows=$(jq -r --arg us "$US" "$CLEAN"' .[] | [(.status // .state // "unknown"), (.pid // "-"), (.sessionId // ""), (.name // "?"),
         ((.cwd // "") | split("/") | map(select(. != "")) | last // "?"), (.id // "-")] | map(clean) | join($us)' <<<"$json")

# Groups, top to bottom: 0 needs you, 1 done, 2 idle, 3 working
b0=""; b1=""; b2=""; b3=""
n_need=0; n_done=0; n_idle=0; n_busy=0; n_stale=0; known=0

while IFS="$US" read -r st pid sid name repo short; do
  [ -n "$sid" ] || continue
  case "$sid" in *[!A-Za-z0-9._-]*|.*) safe_sid="" ;; *) safe_sid="$sid" ;; esac
  case "$short" in *[!A-Za-z0-9._-]*) short="-" ;; esac
  case "$pid" in *[!0-9]*) pid="-" ;; esac

  wstate=""; reason=""; mission=""; next=""; since=""
  wf="$DATA/$safe_sid.json"
  if [ -n "$safe_sid" ] && [ -f "$wf" ]; then
    known=$((known + 1))
    IFS="$US" read -r wstate reason mission next since < <(jq -r --arg us "$US" "$CLEAN"'
      [(.state // ""), (.reason // ""), (.mission // .mission_guess // ""), (.next // ""),
       ((if .reason == "permission" then .notified_at else .turn_ended_at end) // "")] | map(clean) | join($us)' "$wf" 2>/dev/null)
    case "$since" in *[!0-9]*) since="" ;; esac
  fi
  # Time of the last state change: the newer of watchkeeper's and Claude Code's own.
  if [ "$pid" != "-" ]; then
    ms=$(jq -r '.statusUpdatedAt // empty' "$HOME/.claude/sessions/$pid.json" 2>/dev/null)
    if [ -n "$ms" ] && { [ -z "$since" ] || (( ms / 1000 > since )); }; then since=$((ms / 1000)); fi
  fi
  [ -n "$mission" ] || { [ -n "$safe_sid" ] && mission=$(first_prompt "$safe_sid"); }
  [ -n "$mission" ] || mission="$name"
  stale=0; [ -n "$since" ] && (( (now - since) / 60 >= STALE_MIN )) && stale=1

  # Display state: waiting, a permission prompt or blocked beats "busy".
  if   [ "$wstate" = needs-you ];                       then icon="✋"; group=0
  elif [ "$st" = waiting ];                             then icon="✋"; group=0
  elif [ "$wstate" = blocked ] || [ "$st" = blocked ];  then icon="⛔"; group=0
  elif [ "$st" = busy ];                                then icon="⚙️"; group=3
  elif [ "$wstate" = "done" ];                            then icon="✅"; group=1
  elif [ "$wstate" = working ];                         then icon="⏳"; group=3
       (( stale )) && group=2                           # says "working" but nothing happens
  else                                                       icon="💤"; group=2
  fi
  case $group in 0) n_need=$((n_need+1)) ;; 1) n_done=$((n_done+1)) ;; 2) n_idle=$((n_idle+1)) ;; 3) n_busy=$((n_busy+1)) ;; esac
  [ "$reason" = permission ] && mission="permission? · $mission"

  ago=""; color=""
  if [ -n "$since" ] && { [ "$st" != busy ] || [ "$group" = 0 ]; }; then
    ago=$(age "$since")
    (( stale )) && { n_stale=$((n_stale+1)); color=" color=#c80"; }
  fi
  [ "$group" = 0 ] && color=" color=#d33"

  item="$icon ${ago:+$ago  }$repo · ${mission//|/∣} | font=Menlo size=12$color"$'\n'
  [ -n "$next" ] && item+="--next: ${next//|/∣}"$'\n'
  item+="--Session: $name ($st${wstate:+, reported: $wstate})"$'\n'
  [ -n "$safe_sid" ] && item+="--Copy session id | bash=\"$SELF\" param1=copy param2=$safe_sid terminal=false"$'\n'
  [ "$short" != "-" ] && item+="--Copy attach command | bash=\"$SELF\" param1=copy param2=\"claude attach $short\" terminal=false"$'\n'

  case $group in 0) b0+="$item" ;; 1) b1+="$item" ;; 2) b2+="$item" ;; 3) b3+="$item" ;; esac
done <<<"$rows"

title=""
(( n_need ))  && title+="✋$n_need "
(( n_done ))  && title+="✅$n_done "
(( n_busy ))  && title+="⚙️$n_busy "
(( n_idle ))  && title+="💤$n_idle "
(( n_stale )) && title+="🕸$n_stale"
title="${title% }"
echo "${title:-⚓}"
echo "---"
[ -n "$b0$b1$b2$b3" ] || echo "No Claude Code sessions running"
printf '%s' "$b0" "$b1" "$b2" "$b3"
echo "---"
echo "✋ needs you  ✅ done  💤 idle  ⚙️ working  orange: idle ≥ ${STALE_MIN}m | size=11"
[ -n "$b0$b1$b2$b3" ] && (( known == 0 )) && echo "Sessions started before installing show up fully after a restart | size=11 color=#888"
echo "Refresh | refresh=true"
