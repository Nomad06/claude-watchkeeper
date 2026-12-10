#!/usr/bin/env bash
# lib.sh: shared helpers for watchkeeper scripts. Source it; it defines functions only.
#
# Settings live in ~/.claude/watchkeeper/config as "key=value" lines.
# Secrets (the Slack webhook URL) live in the macOS Keychain, or on Linux in a
# file only you can read. They never appear on a command line or in a log.

ROOT="${WATCHKEEPER_DIR:-$HOME/.claude/watchkeeper}"
export PATH="$ROOT/bin:$PATH:/usr/bin:/bin:/opt/homebrew/bin:/usr/local/bin"
KEYCHAIN_SERVICE="claude-watchkeeper"

now() { echo "${WATCHKEEPER_NOW:-$(date +%s)}"; }   # tests set WATCHKEEPER_NOW

conf() {  # conf KEY [DEFAULT]: value from the config file
  local v
  v=$(sed -n "s/^[[:space:]]*$1[[:space:]]*=[[:space:]]*//p" "$ROOT/config" 2>/dev/null | tail -1 | sed 's/[[:space:]]*#.*$//' | tr -d "\"' \r")
  printf '%s' "${v:-${2:-}}"
}

conf_num() {  # conf_num KEY DEFAULT: a whole number, else DEFAULT
  local v; v=$(conf "$1" "$2")
  case "$v" in ''|*[!0-9]*) v="$2" ;; esac
  printf '%s' "$v"
}

conf_set() {  # conf_set KEY VALUE: replace or add one line, keep the rest
  # An installed binary (the hook's rule: a regular executable file) takes the config lock the
  # agent uses; its refusal is returned. Without it there is no agent to race, so bash writes.
  local bin="${WATCHKEEPER_BIN:-$ROOT/bin/watchkeeper}"
  if [ -f "$bin" ] && [ -x "$bin" ]; then
    WATCHKEEPER_DIR="$ROOT" "$bin" config set "$1" "$2" </dev/null
    return
  fi
  mkdir -p "$ROOT"
  local tmp="$ROOT/config.$$"
  { grep -v "^[[:space:]]*$1[[:space:]]*=" "$ROOT/config" 2>/dev/null; printf '%s=%s\n' "$1" "$2"; } >"$tmp"
  mv -f "$tmp" "$ROOT/config"
}

is_mac() { [ "$(uname -s)" = Darwin ]; }
use_keychain() { is_mac && [ "${WATCHKEEPER_SECRET_BACKEND:-}" != file ]; }

valid_slack_url() {  # only Slack's own webhook hosts, plain characters only
  printf '%s' "$1" | grep -qE '^https://hooks\.slack\.com/(services|workflows|triggers)/[A-Za-z0-9/_-]+$'
}

valid_slack_bot_token() {  # xoxb-..., safe ASCII characters only
  printf '%s' "$1" | grep -qE '^xoxb-[A-Za-z0-9._-]{6,250}$'
}

valid_slack_app_token() {  # xapp-..., safe ASCII characters only
  printf '%s' "$1" | grep -qE '^xapp-[A-Za-z0-9._-]{6,250}$'
}

valid_slack_channel() {  # C/G/D channel ID
  printf '%s' "$1" | grep -qE '^[CGD][A-Z0-9]{6,23}$'
}

secret_get() {  # secret_get NAME
  if use_keychain; then
    security find-generic-password -s "$KEYCHAIN_SERVICE" -a "$1" -w 2>/dev/null
  else
    cat "$ROOT/secrets/$1" 2>/dev/null
  fi
}

secret_set() {  # secret_set NAME  (value on stdin; must be plain [A-Za-z0-9:/._-])
  local v; IFS= read -r v || true
  printf '%s' "$v" | grep -qE '^[A-Za-z0-9:/._-]+$' || return 1
  if use_keychain; then
    # `security -i` reads the command from stdin, so the value never shows in `ps`.
    printf 'add-generic-password -U -s %s -a %s -w %s\n' "$KEYCHAIN_SERVICE" "$1" "$v" | security -i >/dev/null 2>&1
  else
    (umask 077; mkdir -p "$ROOT/secrets" && printf '%s\n' "$v" >"$ROOT/secrets/$1")
  fi
}

secret_del() {  # secret_del NAME
  if use_keychain; then security delete-generic-password -s "$KEYCHAIN_SERVICE" -a "$1" >/dev/null 2>&1; fi
  rm -f "$ROOT/secrets/$1"
}

# ---------------------------------------------------------------- channels

notify_desktop() {  # notify_desktop TITLE BODY
  if is_mac; then
    # Text goes in as arguments, never into the AppleScript source.
    osascript -e 'on run argv' -e 'display notification (item 2 of argv) with title (item 1 of argv) sound name "Glass"' \
      -e 'end run' "$1" "$2" >/dev/null 2>&1
  elif command -v notify-send >/dev/null 2>&1; then
    notify-send "$1" "$2" >/dev/null 2>&1
  else
    return 1
  fi
}

slack_escape() { jq -Rr 'gsub("&"; "&amp;") | gsub("<"; "&lt;") | gsub(">"; "&gt;")'; }

json_text() {  # json_text STRING: STRING as a JSON string literal; other control characters are dropped
  local tab=$'\t' cr=$'\r' nl=$'\002' s
  # Drop C0 bytes except tab, LF and CR; LF becomes \002 so sed sees one line, then each is escaped.
  s=$(printf '%s' "$1" | LC_ALL=C tr -d '\001-\010\013\014\016-\037' | LC_ALL=C tr '\n' '\002' \
        | LC_ALL=C sed -e 's/\\/\\\\/g' -e 's/"/\\"/g' -e "s/$tab/\\\\t/g" -e "s/$cr/\\\\r/g" -e "s/$nl/\\\\n/g")
  printf '"%s"' "$s"
}

notify_slack() {  # notify_slack TEXT  (Slack mrkdwn; caller escapes user text)
  local url payload code
  url=$(secret_get slack-webhook) || return 1
  valid_slack_url "$url" || return 1
  payload=$(printf '{"text":%s,"unfurl_links":false,"unfurl_media":false}' "$(json_text "$1")")
  # The URL goes to curl on stdin (--config -), so it is not visible in `ps`.
  code=$(printf 'url = "%s"\n' "$url" | curl -sS -m 15 -o /dev/null -w '%{http_code}' --config - \
           -H 'Content-Type: application/json' --data-binary "$payload" 2>/dev/null) || return 1
  [ "$code" = 200 ]
}

slack_api_base() {  # the Slack Web API base; WATCHKEEPER_SLACK_API_BASE (a test's fake Slack) only on loopback
  local b="${WATCHKEEPER_SLACK_API_BASE:-}"
  if [ -z "$b" ]; then printf 'https://slack.com/api'; return 0; fi
  case "$b" in *@*|*[[:space:]]*|*'"'*|*\\*) return 1 ;; esac
  case "$b" in
    http://127.0.0.1:*|http://localhost:*|http://\[::1\]:*) printf '%s' "${b%/}" ;;
    *) return 1 ;;                            # refused, never silently swapped for slack.com
  esac
}

slack_api() {  # slack_api METHOD TOKEN JSON: one Web API call; true only when Slack answers "ok": true
  local base resp code ok=1
  base=$(slack_api_base) || return 1
  resp=$(mktemp) || return 1
  # Token and URL go to curl on stdin (--config -), never on argv.
  code=$(printf 'url = "%s/%s"\nheader = "Authorization: Bearer %s"\n' "$base" "$1" "$2" \
           | curl -sS -m 15 -o "$resp" -w '%{http_code}' --config - \
               -H 'Content-Type: application/json; charset=utf-8' --data-binary "$3" 2>/dev/null) || code=""
  if [ "$code" = 200 ] && grep -q '"ok"[[:space:]]*:[[:space:]]*true' "$resp"; then ok=0; fi
  rm -f "$resp"
  return $ok
}

notify_slack_app() {  # notify_slack_app TEXT  (Slack app mode test message via chat.postMessage)
  local bot_token channel payload
  bot_token=$(secret_get slack-bot-token) || return 1
  channel=$(secret_get slack-channel) || return 1
  valid_slack_bot_token "$bot_token" || return 1
  valid_slack_channel "$channel" || return 1
  payload=$(printf '{"channel":%s,"text":%s,"unfurl_links":false,"unfurl_media":false}' "$(json_text "$channel")" "$(json_text "$1")")
  slack_api chat.postMessage "$bot_token" "$payload"
}

slack_app_token_ok() {  # Slack accepts the stored app-level token for Socket Mode (apps.connections.open)
  local app_token
  app_token=$(secret_get slack-app-token) || return 1
  valid_slack_app_token "$app_token" || return 1
  slack_api apps.connections.open "$app_token" '{}'
}

channels() {  # configured channels, one per line: desktop, slack
  local c; c=$(conf notify desktop)
  printf '%s\n' "$c" | tr ',' '\n' | sed 's/^macos$/desktop/' | grep -E '^(desktop|slack)$' | sort -u
}
