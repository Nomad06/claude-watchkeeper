#!/usr/bin/env bash
# tests/guard.sh: the fail-closed test guard (ruling R2-1). Source it right after
# the harness's cd and call guard_env there, then call guard_fakes before the
# first run that can start the agent, a sender or a terminal tool.
# A temporary HOME doesn't isolate launchd, systemd, notifications, the Keychain,
# a tmux server, terminal windows or the clipboard, so every tool that could
# reach them must be a fake in the test's folder.

TERMINAL_TOOLS="tmux wezterm kitty open pbcopy wl-copy xclip xsel"
# defaults, pkill and pgrep: install.sh reads SwiftBar's settings and stops the menu bar apps.
GUARDED_TOOLS="osascript notify-send curl security claude launchctl systemctl defaults pkill pgrep $TERMINAL_TOOLS"
# Set by the caller's own terminal; a hook reads them and may ask that terminal.
TERMINAL_VARS="TMUX TMUX_PANE TERM_PROGRAM ITERM_SESSION_ID TERM_SESSION_ID WEZTERM_PANE WEZTERM_UNIX_SOCKET KITTY_WINDOW_ID KITTY_LISTEN_ON WAYLAND_DISPLAY DISPLAY"

# A Slack Web API base nothing listens on: no test can reach slack.com (rule 8).
# A test with a fake Slack sets its own loopback base for that run.
DEAD_SLACK_API="http://127.0.0.1:9/api"

# guard_env: unset every terminal variable, so a run inside the developer's own
# tmux or terminal records nothing of it and never asks it anything; point
# Slack at a dead loopback port.
guard_env() {
  local name
  for name in $TERMINAL_VARS; do
    unset "$name"
  done
  export WATCHKEEPER_SLACK_API_BASE="$DEAD_SLACK_API"
}

# terminal_fakes DIR LOG: a fake in DIR for each terminal tool. Each appends its
# arguments to LOG/NAME and exits 0; the clipboard tools also append their stdin
# to LOG/NAME.in.
terminal_fakes() {
  local dir="${1:-}" log="${2:-}" name
  if [ -z "$dir" ] || [ -z "$log" ]; then
    echo "guard: terminal_fakes needs a folder of fakes and a log folder" >&2
    exit 1
  fi
  mkdir -p "$dir" "$log" || exit 1
  for name in $TERMINAL_TOOLS; do
    {
      printf '#!/bin/bash\n'
      printf 'printf "%%s\\n" "$*" >>%q\n' "$log/$name"
      case "$name" in
        pbcopy|wl-copy|xclip|xsel) printf 'cat >>%q\n' "$log/$name.in" ;;
      esac
      printf 'exit 0\n'
    } >"$dir/$name" || exit 1
    chmod 755 "$dir/$name" || exit 1
  done
}

# guard_fakes DIR: exit 1 unless secrets use the file, every guarded tool resolves
# inside DIR, WATCHKEEPER_CLAUDE is a fake in DIR (the binary looks for claude in
# HOME and system folders before PATH), HOME is inside DIR's parent, the test's
# temp folder (ruling R2-24), no terminal variable is set and Slack's API base is
# a loopback address (guard_env).
guard_fakes() {
  local dir="${1:-}" root name found
  dir="${dir%/}"
  if [ -z "$dir" ]; then
    echo "guard: no folder of fakes given" >&2
    exit 1
  fi
  root=$(dirname "$dir")
  if [ "${WATCHKEEPER_SECRET_BACKEND:-}" != file ]; then
    echo "guard: WATCHKEEPER_SECRET_BACKEND is not file" >&2
    exit 1
  fi
  case "${WATCHKEEPER_CLAUDE:-}" in
    "$dir"/*) ;;
    *)
      echo "guard: WATCHKEEPER_CLAUDE is ${WATCHKEEPER_CLAUDE:-unset}, not a fake in $dir" >&2
      exit 1
      ;;
  esac
  case "${HOME:-}" in
    "$root"/*) ;;
    *)
      echo "guard: HOME is ${HOME:-unset}, not under $root" >&2
      exit 1
      ;;
  esac
  for name in $GUARDED_TOOLS; do
    found=$(command -v "$name" 2>/dev/null || true)
    case "$found" in
      "$dir"/*) ;;
      *)
        echo "guard: $name resolves to ${found:-nothing}, not a fake" >&2
        exit 1
        ;;
    esac
  done
  for name in $TERMINAL_VARS; do
    if [ -n "${!name:-}" ]; then
      echo "guard: $name is set" >&2
      exit 1
    fi
  done
  case "${WATCHKEEPER_SLACK_API_BASE:-}" in
    *@*) ;;
    http://127.0.0.1:*) return 0 ;;
  esac
  echo "guard: WATCHKEEPER_SLACK_API_BASE is ${WATCHKEEPER_SLACK_API_BASE:-unset}, not a loopback address" >&2
  exit 1
}
