#!/usr/bin/env bash
# setup.sh: choose how watchkeeper tells you that a session is waiting for you.
#
#   setup.sh            ask (reads your answers from the terminal)
#   setup.sh --default  Mac/desktop notifications, no questions (keeps an existing choice)
#
# Saves "notify=..." in ~/.claude/watchkeeper/config. A Slack webhook link is kept in
# the macOS Keychain (Linux: a file only you can read), never in the config file.

set -u
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=scripts/lib.sh
. "$HERE/lib.sh"
TTY="${WATCHKEEPER_TTY:-/dev/tty}"          # tests feed answers from a file

if [ -t 1 ]; then B=$'\033[1m'; G=$'\033[32m'; Y=$'\033[33m'; N=$'\033[0m'; else B=""; G=""; Y=""; N=""; fi
ok()   { printf '  %s✓%s %s\n' "$G" "$N" "$*"; }
warn() { printf '  %s!%s %s\n' "$Y" "$N" "$*"; }
can_ask() { [ -r "$TTY" ] && (: <"$TTY") 2>/dev/null; }
answer() { local a=""; IFS= read -r a <&3 || true; printf '%s' "$a" | tr -d ' \r'; }

if is_mac; then DESK="Mac notifications"; else DESK="Desktop notifications"; fi

use_default() {
  [ -n "$(conf notify)" ] || conf_set notify desktop
  ok "Notifications: $(describe)"
}

describe() {
  case "$(channels | paste -sd, -)" in
    desktop)       echo "$DESK" ;;
    desktop,slack) echo "$DESK + Slack" ;;
    slack)         echo "Slack" ;;
    *)             echo "off" ;;
  esac
}

ask_slack_url() {  # reads the webhook link (hidden), checks and stores it
  local url tries=0
  cat <<EOF

  ${B}Connect Slack${N} (about 2 minutes, done once)
  Watchkeeper posts through a Slack "incoming webhook": a private link that can
  only post into the one channel you pick.
    1. Open https://api.slack.com/apps and click  Create New App → From scratch
       (any name, e.g. "Watchkeeper", in your workspace).
    2. Click  Incoming Webhooks , switch it on, then  Add New Webhook to Workspace
       and pick where messages go (a private channel, or your own DM).
    3. Copy the link that starts with  https://hooks.slack.com/
  If your workspace doesn't allow new apps, ask your Slack admin, or choose Mac
  notifications only for now.

EOF
  while [ $tries -lt 3 ]; do
    tries=$((tries + 1))
    printf '  Paste the link and press Enter (it stays hidden): '
    url=""; IFS= read -rs url <&3 || true; echo
    url=$(printf '%s' "$url" | tr -d ' \r')
    if ! valid_slack_url "$url"; then
      warn "That doesn't look like a Slack webhook link (it must start with https://hooks.slack.com/)."
      continue
    fi
    printf '%s\n' "$url" | secret_set slack-webhook || { warn "Could not save the link."; return 1; }
    printf '  Sending a test message…\n'
    if notify_slack "⚓ *Watchkeeper* is connected. You will get a message here when a Claude Code session waits for you."; then
      ok "Slack works: check your channel for the test message"
      return 0
    fi
    secret_del slack-webhook
    warn "Slack did not accept that link. Check that you copied all of it."
  done
  return 1
}

interactive() {
  local choice want
  exec 3<"$TTY"                               # one handle for all answers
  cat <<EOF

  ${B}Notifications${N}
  Watchkeeper can tell you when a Claude Code session has been waiting for you
  for $(conf_num notify_after 10) minutes (a question, a permission prompt, or it is blocked).

    1) $DESK (recommended)
    2) $DESK + a Slack message
    3) Slack message only
    4) No notifications

EOF
  printf '  Choose 1-4 [1]: '
  choice=$(answer)
  case "$choice" in
    ''|1) want=desktop ;;
    2)    want=desktop,slack ;;
    3)    want=slack ;;
    4)    want=none ;;
    *)    warn "Unknown choice, using 1."; want=desktop ;;
  esac

  case "$want" in
    *slack*)
      if ! ask_slack_url; then
        warn "Slack is not set up. Using $DESK for now; run this setup again any time."
        secret_del slack-webhook; want=desktop
      fi ;;
    *) secret_del slack-webhook ;;                      # switching Slack off: forget the link
  esac
  conf_set notify "$want"

  case "$want" in
    *desktop*)
      notify_desktop "⚓ Watchkeeper" "Notifications are on. This is how a waiting session will look." \
        && ok "Sent a test notification" || warn "Could not show a notification on this computer."
      if is_mac; then
        printf '    If it did not appear: System Settings → Notifications → Script Editor → Allow Notifications.\n'
      fi ;;
  esac
  case "$want" in
    *slack*)
      printf '    Slack messages show the folder name, the session'"'"'s mission and next step.\n'
      printf '    For the folder name only, add the line  notify_detail=minimal  to %s/config\n' "$ROOT" ;;
  esac
  ok "Notifications: $(describe)"
}

case "${1:-}" in
  --default) use_default ;;
  "")        if can_ask; then interactive; else use_default; fi ;;
  *)         echo "usage: setup.sh [--default]" >&2; exit 2 ;;
esac
