#!/usr/bin/env bash
# Claude Watchkeeper installer
#
#   curl -fsSL https://raw.githubusercontent.com/Nomad06/claude-watchkeeper/main/install.sh | bash
#
# Options (when piping, put them after `bash -s --`):
#   --yes          don't ask anything
#   --no-menubar   only the Claude Code plugin, no Watchkeeper.app menu-bar app
#   --no-agent     don't run the watchkeeper agent as a login service; pings use the bash timers,
#                  and no Watchkeeper.app menu bar app is installed (it needs the agent)
#   --uninstall    remove watchkeeper (keeps saved session data unless --purge)
#   --purge        with --uninstall: also delete saved session data, events, and logbook
#   --notifications  only change how you get notified (Mac, Slack, off)
#
# What it changes:
#   - Claude Code: adds the "claude-watchkeeper" plugin source and the "watchkeeper" plugin
#   - ~/.claude/watchkeeper/: session status files, events, the logbook, settings, plus a private copy of jq if needed
#     (skipped when the agent runs and the data folder's path fits its socket, on Linux or with
#     Watchkeeper.app on macOS; a Mac with --no-menubar or --no-agent gets jq)
#   - ~/.claude/watchkeeper/bin/watchkeeper: the watchkeeper command (downloaded, checked against its SHA-256),
#     linked from ~/.local/bin/watchkeeper unless you already have a file of that name there
#   - the watchkeeper agent, a login service that sends the pings:
#     ~/Library/LaunchAgents/io.github.nomad06.watchkeeper.plist on macOS,
#     ~/.config/systemd/user/watchkeeper-agent.service on Linux
#   - macOS menu bar: installs Watchkeeper.app into ~/Applications/Watchkeeper.app
#   - macOS Keychain: your Slack webhook link, only if you turn on Slack messages
# No account, no telemetry. The installer downloads the watchkeeper command from this project's GitHub releases.
# After installing, the only network use is the Slack messages you turn on.

set -euo pipefail

REPO="Nomad06/claude-watchkeeper"
MARKET="claude-watchkeeper"
PLUGIN="watchkeeper@$MARKET"
WK_HOME="${WATCHKEEPER_DIR:-$HOME/.claude/watchkeeper}"
APP_NAME="Watchkeeper.app"
APP_ZIP="Watchkeeper.app.zip"
APP_PATH="$HOME/Applications/$APP_NAME"
SYS_APPS="${WATCHKEEPER_SYSTEM_APPS:-/Applications}"   # override only for tests
TRASH_DIR="${WATCHKEEPER_TRASH_DIR:-$HOME/.Trash}"     # override only for tests
APP_BUNDLE_ID="io.github.nomad06.watchkeeper.app"
APP_MIN_MACOS=13
SWIFTBAR_ID="${WATCHKEEPER_SWIFTBAR_ID:-com.ameba.SwiftBar}"   # legacy cleanup / tests only
STUB="watchkeeper.30s.sh"
STUB_MARK="installed-by: claude-watchkeeper"
JQ_VERSION="1.7.1"
WK_VERSION="1.0.0"
RELEASE_URL="${WATCHKEEPER_RELEASE_URL:-https://github.com/$REPO/releases/download/v$WK_VERSION}"   # override only for tests
INSTALL_URL="https://raw.githubusercontent.com/$REPO/main/install.sh"
LAUNCHD_LABEL="io.github.nomad06.watchkeeper"
PLIST="$HOME/Library/LaunchAgents/$LAUNCHD_LABEL.plist"
UNIT="$HOME/.config/systemd/user/watchkeeper-agent.service"

if [ -t 1 ]; then B=$'\033[1m'; G=$'\033[32m'; Y=$'\033[33m'; R=$'\033[31m'; N=$'\033[0m'; else B=""; G=""; Y=""; R=""; N=""; fi
step() { printf '\n%s▸ %s%s\n' "$B" "$*" "$N"; }
ok()   { printf '  %s✓%s %s\n' "$G" "$N" "$*"; }
warn() { printf '  %s!%s %s\n' "$Y" "$N" "$*"; }
die()  {
  trap - ERR
  printf '\n  %s✗ %s%s\n' "$R" "$*" "$N" >&2
  printf '  Need help? Open an issue: https://github.com/%s/issues\n\n' "$REPO" >&2
  exit 1
}

usage() {
  cat <<EOF
Claude Watchkeeper installer

  Install:    curl -fsSL $INSTALL_URL | bash
  Uninstall:  curl -fsSL $INSTALL_URL | bash -s -- --uninstall

  Notifications: curl -fsSL $INSTALL_URL | bash -s -- --notifications

Options: --yes  --no-menubar  --no-agent  --notifications  --uninstall  --purge (with --uninstall: also delete saved data)
  --no-agent: don't run the watchkeeper agent as a login service; pings use the bash timers,
              and no Watchkeeper.app menu bar app is installed (it needs the agent).
EOF
}

ask_no() {  # ask_no "question": Enter means no
  local a=""
  if (: </dev/tty) 2>/dev/null; then
    printf '  %s [y/N] ' "$1"
    read -r a </dev/tty || a=""
  fi
  case "$a" in [yY]*) return 0 ;; *) return 1 ;; esac
}

ask() {  # ask "question": Enter means yes
  [ "$YES" = 1 ] && return 0
  local a=""
  if (: </dev/tty) 2>/dev/null; then
    printf '  %s [Y/n] ' "$1"
    read -r a </dev/tty || a=""
  fi
  case "$a" in [nN]*) return 1 ;; *) return 0 ;; esac
}

sha256() { if command -v shasum >/dev/null 2>&1; then shasum -a 256 "$1"; else sha256sum "$1"; fi | awk '{print $1}'; }

find_claude() {
  local c
  for c in "$(command -v claude 2>/dev/null || true)" "$HOME/.local/bin/claude" "$HOME/.claude/local/claude" \
           /opt/homebrew/bin/claude /usr/local/bin/claude; do
    if [ -n "$c" ] && [ -x "$c" ]; then echo "$c"; return 0; fi
  done
  return 1
}

jq_works() { [ -n "$1" ] && [ -x "$1" ] && "$1" -n 1 >/dev/null 2>&1; }

find_jq() {
  local j rest
  if [ -n "${WATCHKEEPER_JQ_DIRS:-}" ]; then   # tests only: these folders and ours, no PATH lookup
    rest="$WATCHKEEPER_JQ_DIRS:$WK_HOME/bin"
    while [ -n "$rest" ]; do
      j="${rest%%:*}/jq"
      case "$rest" in *:*) rest="${rest#*:}" ;; *) rest="" ;; esac
      if jq_works "$j"; then echo "$j"; return 0; fi
    done
    return 1
  fi
  for j in "$(command -v jq 2>/dev/null || true)" /usr/bin/jq /opt/homebrew/bin/jq /usr/local/bin/jq "$WK_HOME/bin/jq"; do
    if jq_works "$j"; then echo "$j"; return 0; fi
  done
  return 1
}

install_jq() {  # official jq release binary, checked against its published SHA-256
  local os arch asset base tmp want have
  case "$(uname -s)" in Darwin) os=macos ;; Linux) os=linux ;; *) return 1 ;; esac
  case "$(uname -m)" in arm64|aarch64) arch=arm64 ;; x86_64|amd64) arch=amd64 ;; *) return 1 ;; esac
  asset="jq-$os-$arch"
  base="https://github.com/jqlang/jq/releases/download/jq-$JQ_VERSION"
  tmp=$(mktemp -d)
  curl -fsSL "$base/$asset" -o "$tmp/$asset" || return 1
  curl -fsSL "$base/sha256sum.txt" -o "$tmp/sums" || return 1
  want=$(awk -v a="$asset" '$2 == a || $2 == "*" a {print $1}' "$tmp/sums")
  have=$(sha256 "$tmp/$asset")
  [ -n "$want" ] && [ "$want" = "$have" ] || return 1
  mkdir -p "$WK_HOME/bin"
  cp "$tmp/$asset" "$WK_HOME/bin/jq"
  chmod 755 "$WK_HOME/bin/jq"
  rm -rf "$tmp"
}

wk_asset() {  # release file name for this computer, or return 1
  local os arch
  case "$(uname -s)" in Darwin) os=darwin ;; Linux) os=linux ;; *) return 1 ;; esac
  case "$(uname -m)" in arm64|aarch64) arch=arm64 ;; x86_64|amd64) arch=amd64 ;; *) return 1 ;; esac
  echo "watchkeeper-$os-$arch"
}

bin_version() {  # bin_version FILE: the version FILE reports, or nothing
  [ -x "$1" ] || return 0
  "$1" --version </dev/null 2>/dev/null | awk 'NR == 1 {print $2}' || true
}

skip_binary() {  # skip_binary MESSAGE: warn, and never leave a stale binary or our link behind
  local bin link
  bin="$WK_HOME/bin/watchkeeper"
  link="$HOME/.local/bin/watchkeeper"
  warn "$1"
  if [ -e "$bin" ] || [ -L "$bin" ]; then
    if [ "$(bin_version "$bin")" != "$WK_VERSION" ]; then
      remove_agent
      rm -f "$bin" || true
      if [ -L "$link" ] && [ "$(readlink "$link")" = "$bin" ]; then rm -f "$link" || true; fi
    fi
  fi
  return 0
}

link_binary() {
  local bin dir link
  bin="$WK_HOME/bin/watchkeeper"
  dir="$HOME/.local/bin"
  link="$dir/watchkeeper"
  if { [ ! -e "$link" ] && [ ! -L "$link" ]; } || { [ -L "$link" ] && [ "$(readlink "$link")" = "$bin" ]; }; then
    # shellcheck disable=SC2088 # the tilde is user-facing text, not a path to expand
    { mkdir -p "$dir" && ln -sfn "$bin" "$link"; } \
      || { warn "Could not link ~/.local/bin/watchkeeper; run $bin instead."; return 0; }
  else
    # shellcheck disable=SC2088 # the tilde is user-facing text, not a path to expand
    warn "~/.local/bin/watchkeeper exists and isn't watchkeeper's; left as is."
  fi
  case ":$PATH:" in
    *":$dir:"*) ;;
    *)
      # shellcheck disable=SC2088 # the tilde is user-facing text, not a path to expand
      warn "Add ~/.local/bin to your PATH to use the watchkeeper command."
      ;;
  esac
}

bin_fail() {  # bin_fail MESSAGE: drop the download folder and any half-copied file, then skip_binary
  if [ -n "${WK_TMP:-}" ]; then rm -rf "$WK_TMP" || true; fi
  WK_TMP=""
  rm -f "$WK_HOME/bin/watchkeeper.new" || true
  skip_binary "$1"
}

install_binary() {  # always returns 0: without the binary, hooks keep running in bash
  local asset tmp want have
  WK_TMP=""
  trap 'if [ -n "${WK_TMP:-}" ]; then rm -rf "$WK_TMP"; fi' EXIT   # an abort or Ctrl-C leaves no download folder
  asset=$(wk_asset) || { bin_fail "No watchkeeper binary for this computer; hooks keep running in bash."; return 0; }
  tmp=$(mktemp -d) || { bin_fail "Could not download the watchkeeper binary; hooks keep running in bash."; return 0; }
  WK_TMP="$tmp"
  { curl -fsSL "$RELEASE_URL/$asset" -o "$tmp/$asset" && curl -fsSL "$RELEASE_URL/SHA256SUMS" -o "$tmp/sums"; } \
    || { bin_fail "Could not download the watchkeeper binary; hooks keep running in bash."; return 0; }
  want=$(awk -v a="$asset" '$2 == a || $2 == "*" a {print $1}' "$tmp/sums") || want=""
  have=$(sha256 "$tmp/$asset") || have=""
  { [ -n "$want" ] && [ "$want" = "$have" ]; } \
    || { bin_fail "The downloaded binary did not match its checksum; not installed."; return 0; }
  chmod 755 "$tmp/$asset" \
    || { bin_fail "The downloaded binary did not start; not installed."; return 0; }
  [ "$(bin_version "$tmp/$asset")" = "$WK_VERSION" ] \
    || { bin_fail "The downloaded binary did not start; not installed."; return 0; }
  { mkdir -p "$WK_HOME/bin" && cp "$tmp/$asset" "$WK_HOME/bin/watchkeeper.new" && mv -f "$WK_HOME/bin/watchkeeper.new" "$WK_HOME/bin/watchkeeper"; } \
    || { bin_fail "Could not install the watchkeeper binary; hooks keep running in bash."; return 0; }
  rm -rf "$tmp" || true
  WK_TMP=""
  trap - EXIT
  ok "watchkeeper $WK_VERSION installed"
  link_binary
  return 0
}

remove_binary() {
  local bin link
  bin="$WK_HOME/bin/watchkeeper"
  link="$HOME/.local/bin/watchkeeper"
  if [ -L "$link" ] && [ "$(readlink "$link")" = "$bin" ]; then rm -f "$link"; fi
  rm -f "$bin" "$bin.new"
}

# ------------------------------------------------------------------ the agent as a login service
xml_esc() { printf '%s' "$1" | LC_ALL=C sed -e 's/&/\&amp;/g' -e 's/</\&lt;/g' -e 's/>/\&gt;/g'; }
unit_esc() { printf '%s' "$1" | LC_ALL=C sed -e 's/%/%%/g'; }   # systemd reads % as a specifier

# launchd and systemd start the agent with a bare PATH, and an npm claude is a
# `#!/usr/bin/env node` script, so the folders of our claude and of node come first (ruling R2-34).
service_path() {  # service_path DIR...: claude's folder, node's, then DIR..., each once; absolute folders only
  local node="" out="" d
  node=$(command -v node 2>/dev/null || true)
  if [ -n "$node" ]; then node=$(dirname "$node"); fi
  for d in "$(dirname "$CLAUDE_BIN")" "$node" "$@"; do
    case "$d" in /*) ;; *) continue ;; esac
    case "$d" in *:*) continue ;; esac   # a folder with : can't be in PATH
    case ":$out:" in *":$d:"*) ;; *) out="${out:+$out:}$d" ;; esac
  done
  printf '%s' "$out"
}

plist_text() {
  local wk claude path
  wk=$(xml_esc "$WK_HOME"); claude=$(xml_esc "$CLAUDE_BIN")
  path=$(xml_esc "$(service_path "$HOME/.local/bin" /opt/homebrew/bin /usr/local/bin /usr/bin /bin /usr/sbin /sbin)")
  cat <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>$LAUNCHD_LABEL</string>
  <key>ProgramArguments</key><array><string>$wk/bin/watchkeeper</string><string>agent</string></array>
  <key>EnvironmentVariables</key><dict>
    <key>WATCHKEEPER_DIR</key><string>$wk</string>
    <key>WATCHKEEPER_CLAUDE</key><string>$claude</string>
    <key>PATH</key><string>$path</string>
  </dict>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>ProcessType</key><string>Standard</string>
  <key>StandardOutPath</key><string>/dev/null</string>
  <key>StandardErrorPath</key><string>/dev/null</string>
</dict>
</plist>
EOF
}

unit_text() {
  local wk claude path
  wk=$(unit_esc "$WK_HOME"); claude=$(unit_esc "$CLAUDE_BIN")
  path=$(unit_esc "$(service_path "$HOME/.local/bin" /usr/local/bin /usr/bin /bin)")
  cat <<EOF
[Unit]
Description=Claude Watchkeeper agent

[Service]
ExecStart="$wk/bin/watchkeeper" agent
Environment="WATCHKEEPER_DIR=$wk" "WATCHKEEPER_CLAUDE=$claude" "PATH=$path"
Restart=on-failure
RestartSec=2
StandardOutput=null
StandardError=null

[Install]
WantedBy=default.target
EOF
}

write_service() {  # write_service FILE TEXT: a temp file beside FILE, mode 0644, then mv
  local tmp="$1.tmp.$$"
  if { mkdir -p "$(dirname "$1")" && printf '%s\n' "$2" >"$tmp" && chmod 644 "$tmp" && mv -f "$tmp" "$1"; } 2>/dev/null; then
    return 0
  fi
  rm -f "$tmp" 2>/dev/null || true
  return 1
}

install_agent() {  # always returns 0, and sets AGENT_OK=1 once the agent runs as a login service
  local uid text
  [ "$(bin_version "$WK_HOME/bin/watchkeeper")" = "$WK_VERSION" ] || return 0   # no binary, no agent
  case "$(uname -s)" in
    Darwin)
      uid=$(id -u 2>/dev/null) || uid=""
      text=$(plist_text) || text=""
      if [ -z "$text" ] || ! write_service "$PLIST" "$text"; then
        warn "Could not start the watchkeeper agent; pings use the bash timers."
        return 0
      fi
      launchctl bootout "gui/$uid/$LAUNCHD_LABEL" >/dev/null 2>&1 || true
      if launchctl bootstrap "gui/$uid" "$PLIST" >/dev/null 2>&1; then
        ok "watchkeeper agent started"
        AGENT_OK=1
      else
        warn "Could not start the watchkeeper agent; pings use the bash timers."
      fi
      ;;
    Linux)
      if ! systemctl --user show-environment >/dev/null 2>&1; then
        warn "No systemd user session; pings use the bash timers."
        return 0
      fi
      text=$(unit_text) || text=""
      if [ -n "$text" ] && write_service "$UNIT" "$text" \
         && systemctl --user daemon-reload >/dev/null 2>&1 \
         && systemctl --user enable watchkeeper-agent.service >/dev/null 2>&1 \
         && systemctl --user restart watchkeeper-agent.service >/dev/null 2>&1 \
         && systemctl --user is-active --quiet watchkeeper-agent.service >/dev/null 2>&1; then
        ok "watchkeeper agent started"
        AGENT_OK=1
      else
        warn "Could not start the watchkeeper agent; pings use the bash timers."
      fi
      ;;
  esac
  return 0
}

remove_agent() {  # always returns 0: stop the login service and remove its file
  case "$(uname -s)" in
    Darwin)
      launchctl bootout "gui/$(id -u)/$LAUNCHD_LABEL" >/dev/null 2>&1 || true
      rm -f "$PLIST" 2>/dev/null || true
      ;;
    Linux)
      systemctl --user disable --now watchkeeper-agent.service >/dev/null 2>&1 || true
      rm -f "$UNIT" 2>/dev/null || true
      systemctl --user daemon-reload >/dev/null 2>&1 || true
      ;;
  esac
  return 0
}

path_bytes() { printf '%s' "$1" | wc -c | tr -d ' '; }

get_jq() {  # download jq into $WK_HOME/bin, or stop
  printf '  Downloading jq (a small JSON tool watchkeeper needs)…\n'
  install_jq || die "Could not download jq. Install it yourself (brew install jq) and run this again."
  JQ="$WK_HOME/bin/jq"
  ok "jq installed into $WK_HOME/bin"
}

find_app() {
  local d
  for d in "$SYS_APPS/$APP_NAME" "$APP_PATH"; do
    if [ -d "$d" ]; then echo "$d"; return 0; fi
  done
  return 1
}

is_our_app() {  # is_our_app DIR: DIR is a Watchkeeper.app this installer put there
  grep -qs "<string>$APP_BUNDLE_ID</string>" "$1/Contents/Info.plist"
}

macos_major() {  # the macOS major version, or 0 if unknown
  local v
  v=$(sw_vers -productVersion 2>/dev/null || true)
  v="${v%%.*}"
  case "$v" in ''|*[!0-9]*) echo 0 ;; *) echo "$v" ;; esac
}

swiftbar_plugin_dir() {  # legacy SwiftBar folder, or "" if none
  local d
  d=$(defaults read "$SWIFTBAR_ID" PluginDirectory 2>/dev/null || true)
  d="${d/#\~/$HOME}"
  if [ -n "$d" ] && [ -d "$d" ]; then echo "$d"; fi
}

cleanup_swiftbar_stub() {
  local pd sb="" found=0
  pd=$(swiftbar_plugin_dir)
  if [ -n "$pd" ] && grep -qs "$STUB_MARK" "$pd/$STUB" 2>/dev/null; then
    rm -f "$pd/$STUB"
    open -g "swiftbar://refreshallplugins" >/dev/null 2>&1 || true
    ok "Legacy SwiftBar menu-bar plugin removed"
    found=1
  fi
  # Offer to remove SwiftBar only to those who used it for Watchkeeper.
  [ "$found" = 1 ] || return 0
  for pd in "$SYS_APPS/SwiftBar.app" "$HOME/Applications/SwiftBar.app"; do
    if [ -d "$pd" ]; then sb="$pd"; break; fi
  done
  # SwiftBar may serve other plugins: only offer, never under --yes, and Enter keeps it.
  if [ -n "$sb" ] && [ "$YES" = 0 ] && (: </dev/tty) 2>/dev/null; then
    printf '  Watchkeeper no longer needs SwiftBar. Removing it quits SwiftBar, and any other SwiftBar plugins stop too.\n'
    if ask_no "Quit SwiftBar and move SwiftBar.app to the Trash?"; then
      move_to_trash "$sb"
    fi
  fi
}

move_to_trash() {  # move_to_trash PATH: into the Trash under a free name (never deletes)
  local name dest
  name=$(basename "$1")
  dest="$TRASH_DIR/$name"
  if [ -e "$dest" ]; then dest="$TRASH_DIR/${name%.app} $(date +%H.%M.%S).app"; fi
  pkill -x SwiftBar >/dev/null 2>&1 || true
  if mkdir -p "$TRASH_DIR" && mv "$1" "$dest"; then
    ok "$name moved to the Trash"
  else
    warn "Could not move $1 to the Trash; it is still there."
  fi
}

install_app() {  # always returns 0; sets APP_OK=1 once Watchkeeper.app is installed
  local tmp want have
  tmp=$(mktemp -d) || { warn "Could not create temp dir for $APP_NAME."; return 0; }
  if ! { curl -fsSL "$RELEASE_URL/$APP_ZIP" -o "$tmp/$APP_ZIP" && curl -fsSL "$RELEASE_URL/SHA256SUMS" -o "$tmp/sums"; }; then
    rm -rf "$tmp"
    warn "Could not download $APP_NAME."
    return 0
  fi
  want=$(awk -v a="$APP_ZIP" '$2 == a || $2 == "*" a {print $1}' "$tmp/sums") || want=""
  have=$(sha256 "$tmp/$APP_ZIP") || have=""
  if [ -z "$want" ] || [ "$want" != "$have" ]; then
    rm -rf "$tmp"
    warn "Downloaded $APP_NAME did not match its checksum; not installed."
    return 0
  fi
  mkdir -p "$tmp/unpacked" "$HOME/Applications"
  if command -v ditto >/dev/null 2>&1; then
    ditto -x -k "$tmp/$APP_ZIP" "$tmp/unpacked" || { rm -rf "$tmp"; warn "Could not unpack $APP_NAME."; return 0; }
  else
    unzip -q "$tmp/$APP_ZIP" -d "$tmp/unpacked" || { rm -rf "$tmp"; warn "Could not unpack $APP_NAME."; return 0; }
  fi
  if [ ! -d "$tmp/unpacked/$APP_NAME" ]; then
    rm -rf "$tmp"
    warn "$APP_ZIP did not contain $APP_NAME."
    return 0
  fi
  if [ -z "${WATCHKEEPER_NO_LAUNCH:-}" ]; then
    pkill -x Watchkeeper >/dev/null 2>&1 || true
  fi
  rm -rf "$APP_PATH"
  mv "$tmp/unpacked/$APP_NAME" "$APP_PATH"
  rm -rf "$tmp"
  [ -d "$APP_PATH" ] && APP_OK=1
  ok "$APP_NAME installed into ~/Applications"
  return 0
}

has_marketplace() {  # Claude Code already knows the plugin source (no jq needed)
  local known="$HOME/.claude/plugins/known_marketplaces.json"
  [ -f "$known" ] || return 1
  grep -Eq "\"$MARKET\"[[:space:]]*:" "$known"
}

plugin_dir() {  # where Claude Code keeps the plugin source (has scripts/ and menubar/)
  local loc j
  j=$(find_jq || true)
  if [ -n "$j" ]; then
    loc=$("$j" -r --arg m "$MARKET" '.[$m].installLocation // empty' "$HOME/.claude/plugins/known_marketplaces.json" 2>/dev/null || true)
    if [ -n "$loc" ] && [ -f "$loc/scripts/setup.sh" ]; then echo "$loc"; return 0; fi
  fi
  if [ -x "$WK_HOME/bin/watchkeeper" ]; then
    loc=$("$WK_HOME/bin/watchkeeper" plugin-dir </dev/null 2>/dev/null || true)
    if [ -n "$loc" ] && [ -f "$loc/scripts/setup.sh" ]; then echo "$loc"; return 0; fi
  fi
  if [ -n "${SOURCE_DIR:-}" ] && [ -f "$SOURCE_DIR/scripts/setup.sh" ]; then echo "$SOURCE_DIR"; return 0; fi
  return 1
}

run_setup() {  # run_setup [--default]
  local d
  d=$(plugin_dir) || { warn "Could not find the watchkeeper files; run the installer again."; return 0; }
  WATCHKEEPER_DIR="$WK_HOME" /bin/bash "$d/scripts/setup.sh" "$@" </dev/null || warn "Notification setup did not finish; run it again with --notifications."
}

do_notifications() {
  step "Notification settings"
  if [ "$YES" = 1 ]; then run_setup --default; else run_setup; fi
  printf '
'
}

# ------------------------------------------------------------------ uninstall
do_uninstall() {
  step "Removing Claude Watchkeeper"
  local c pd d bin sname
  # Pending reminders: stop them now, and make any that survive stay quiet.
  pkill -f "dispatch.sh watchkeeper-timer" >/dev/null 2>&1 || true
  if [ -d "$WK_HOME" ]; then : >"$WK_HOME/disabled"; fi
  # Slack secrets: always removed, so tokens and links never outlive the app.
  if [ "$(uname -s)" = Darwin ] && [ "${WATCHKEEPER_SECRET_BACKEND:-}" != file ]; then
    if security delete-generic-password -s claude-watchkeeper -a slack-webhook >/dev/null 2>&1; then ok "Slack link removed from the Keychain"; fi
    for sname in slack-bot-token slack-app-token slack-channel; do
      if security delete-generic-password -s claude-watchkeeper -a "$sname" >/dev/null 2>&1; then ok "$sname removed from the Keychain"; fi
    done
  fi
  rm -f "$WK_HOME/secrets/slack-webhook" \
        "$WK_HOME/secrets/slack-bot-token" \
        "$WK_HOME/secrets/slack-app-token" \
        "$WK_HOME/secrets/slack-channel"
  if [ -f "$WK_HOME/config" ]; then
    grep -v '^[[:space:]]*notify[[:space:]]*=' "$WK_HOME/config" >"$WK_HOME/config.tmp" || true
    mv -f "$WK_HOME/config.tmp" "$WK_HOME/config"
  fi
  if c=$(find_claude); then
    if "$c" plugin uninstall "$PLUGIN" </dev/null >/dev/null 2>&1; then ok "Plugin removed"; else ok "Plugin was not installed"; fi
    "$c" plugin marketplace remove "$MARKET" </dev/null >/dev/null 2>&1 || true
  fi
  if [ "$(uname -s)" = Darwin ]; then
    if [ -z "${WATCHKEEPER_NO_LAUNCH:-}" ]; then
      pkill -x Watchkeeper >/dev/null 2>&1 || true
    fi
    # The app in ~/Applications, and the copy in /Applications that "Start at login" asks for.
    for d in "$APP_PATH" "$SYS_APPS/$APP_NAME"; do
      [ -d "$d" ] || continue
      if ! is_our_app "$d"; then
        warn "$d is not Watchkeeper's app; left alone."
        continue
      fi
      # Take it out of Login Items first; the app does that itself and quits. An app from
      # before that option would start for real and keep the uninstaller waiting, so only
      # an app that knows it is asked.
      bin="$d/Contents/MacOS/Watchkeeper"
      if grep -qs -- "--unregister-login-item" "$bin"; then
        "$bin" --unregister-login-item </dev/null >/dev/null 2>&1 || true
      fi
      if rm -rf "$d" 2>/dev/null && [ ! -e "$d" ]; then
        ok "$APP_NAME removed from ${d%/*}"
      else
        warn "Could not remove $d. Drag it to the Trash."
      fi
    done
    pd=$(swiftbar_plugin_dir)
    if [ -n "$pd" ] && grep -qs "$STUB_MARK" "$pd/$STUB" 2>/dev/null; then
      rm -f "$pd/$STUB"
      open -g "swiftbar://refreshallplugins" >/dev/null 2>&1 || true
      ok "Menu-bar item removed"
    fi
  fi
  remove_agent
  ok "watchkeeper agent removed"
  remove_binary
  ok "watchkeeper command removed"
  if [ "$PURGE" = 1 ]; then
    rm -rf "${WK_HOME:?}"
    ok "Saved session data, events, and logbook deleted"
  elif [ -d "$WK_HOME" ]; then
    ok "Saved session data, events, and logbook kept in $WK_HOME (add --purge to delete them)"
  fi
  printf '\n  Done. Sessions that are open right now stop reporting after a restart.\n\n'
}

# ------------------------------------------------------------------ install
do_install() {
  local os source here
  os="$(uname -s)"
  case "$os" in
    Darwin) ;;
    Linux)  MENUBAR=0; warn "Linux: installing the Claude Code part only (the menu bar is macOS-only)." ;;
    *)      die "Sorry, only macOS and Linux are supported." ;;
  esac

  # Plugin source: a local copy when run as ./install.sh from a download, else GitHub.
  source="${WATCHKEEPER_SOURCE:-}"
  if [ -z "$source" ] && [ -f "${BASH_SOURCE[0]:-}" ]; then
    here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
    if [ -f "$here/.claude-plugin/marketplace.json" ]; then source="$here"; fi
  fi
  source="${source:-$REPO}"
  SOURCE_DIR=""; [ -d "$source" ] && SOURCE_DIR="$source"
  mkdir -p "$WK_HOME"; rm -f "$WK_HOME/disabled"

  step "Checking your setup"
  CLAUDE_BIN=$(find_claude) || die "Claude Code is not installed. Install it first (https://claude.com/claude-code), then run this again."
  ok "Claude Code $("$CLAUDE_BIN" --version </dev/null 2>/dev/null | awk '{print $1}')"
  "$CLAUDE_BIN" plugin --help </dev/null >/dev/null 2>&1 \
    || die "Your Claude Code is too old for plugins. Run  claude update  and try again."

  if JQ=$(find_jq); then
    ok "jq found"
  else
    JQ=""                                     # decided after the agent and menu-bar app steps
  fi

  step "Adding the watchkeeper plugin to Claude Code"
  local list
  if has_marketplace; then
    "$CLAUDE_BIN" plugin marketplace update "$MARKET" </dev/null >/dev/null 2>&1 \
      || warn "Could not refresh the plugin source; keeping the copy you have."
  else
    "$CLAUDE_BIN" plugin marketplace add "$source" </dev/null >/dev/null \
      || die "Claude Code could not add the plugin source ($source)."
  fi
  list=$("$CLAUDE_BIN" plugin list </dev/null 2>/dev/null || true)
  if grep -qF "$PLUGIN" <<<"$list"; then
    "$CLAUDE_BIN" plugin update "$PLUGIN" </dev/null >/dev/null 2>&1 || true
    "$CLAUDE_BIN" plugin enable "$PLUGIN" </dev/null >/dev/null 2>&1 || true
    ok "Plugin updated"
  else
    "$CLAUDE_BIN" plugin install "$PLUGIN" </dev/null >/dev/null || die "Claude Code could not install the plugin."
    ok "Plugin installed"
  fi

  step "Installing the watchkeeper command"
  install_binary

  if [ "$NO_AGENT" = 1 ]; then
    remove_agent
  else
    step "Starting the watchkeeper agent"
    install_agent
  fi

  if [ "$MENUBAR" = 1 ]; then
    step "Installing Watchkeeper.app"
    if [ "$AGENT_OK" != 1 ]; then
      # The app reads sessions from the agent; without it the menu would only say so.
      if [ "$NO_AGENT" = 1 ]; then
        warn "Watchkeeper.app needs the watchkeeper agent, so --no-agent installs no menu bar app."
        warn "Notifications still work. Run this installer again without --no-agent for the menu bar."
      else
        warn "Watchkeeper.app needs the watchkeeper agent, which isn't running, so it was not installed."
        warn "Notifications still work. Run this installer again once the agent runs, for the menu bar."
      fi
      MENUBAR=0
    elif [ "$(macos_major)" -lt "$APP_MIN_MACOS" ]; then
      warn "Watchkeeper.app needs macOS $APP_MIN_MACOS or later, so it was not installed. Notifications still work."
      MENUBAR=0
    elif [ "$(path_bytes "$WK_HOME")" -gt 92 ]; then
      # The app reaches the agent only through agent.sock, which can't be made there.
      warn "The data folder path is too long for the agent's socket, so Watchkeeper.app was not installed."
      warn "Notifications still work."
      MENUBAR=0
    else
      if ! "$CLAUDE_BIN" agents --json </dev/null >/dev/null 2>&1; then
        warn "This Claude Code version can't list its sessions yet, so Watchkeeper will ask you to update."
        warn "Run  claude update  when you can."
      fi
      install_app
      if [ "$APP_OK" = 0 ] && find_app >/dev/null 2>&1; then
        APP_OK=1
      fi
      if [ "$APP_OK" = 1 ]; then
        # Only now: the app takes over from the old SwiftBar menu.
        cleanup_swiftbar_stub
        if [ -z "${WATCHKEEPER_NO_LAUNCH:-}" ]; then
          open "$APP_PATH" >/dev/null 2>&1 || open -a Watchkeeper >/dev/null 2>&1 || true
        fi
        ok "Watchkeeper.app is ready: look for the anchor icon at the top right of your screen"
      else
        MENUBAR=0
      fi
    fi
  fi

  # Without jq: binary + running agent cover everything on Linux, and on macOS once Watchkeeper.app
  # is installed (the doctor's rule, spec §7), as long as agent.sock fits in 104 bytes.
  if [ -z "$JQ" ]; then
    if [ "$AGENT_OK" = 1 ] && [ "$(path_bytes "$WK_HOME")" -le 92 ] \
       && { [ "$os" != Darwin ] || [ "$APP_OK" = 1 ]; }; then
      ok "jq is not needed: the watchkeeper command and agent do its work"
    else
      if [ "$AGENT_OK" = 1 ] && [ "$(path_bytes "$WK_HOME")" -gt 92 ]; then
        warn "The data folder path is too long for the agent's socket; getting jq for the bash timers."
      fi
      get_jq
    fi
  fi

  if [ -z "$(sed -n 's/^[[:space:]]*notify[[:space:]]*=//p' "$WK_HOME/config" 2>/dev/null)" ]; then
    do_notifications
  fi

  cat <<EOF

${G}${B}All set!${N}

  ${B}What happens now${N}
  • Each NEW Claude Code session ends its replies with a status line, for example:
      ⟦mission: fix login redirect⟧ ⟦state: needs-you⟧ ⟦next: confirm the fix⟧
  • Sessions that are open right now: restart them (or resume with  claude -r ) to join in.
  • A session that waits for you 10+ minutes sends a notification (see "Change notifications" below).
  • A daily logbook lists every session with the command to resume it: $WK_HOME/logbook/
EOF
  if [ "$MENUBAR" = 1 ]; then
    cat <<EOF
  • The Watchkeeper menu-bar icon shows how many sessions need you, are done, or are working.
    Click it (or press ⌥⌘W) to jump to sessions or browse the logbook.
  • To start Watchkeeper.app automatically at login: right-click the icon → Start at login.
EOF
  fi
  cat <<EOF

  Change notifications:  curl -fsSL $INSTALL_URL | bash -s -- --notifications
  Turn it off any time:  /plugin  inside Claude Code
  Remove everything:     curl -fsSL $INSTALL_URL | bash -s -- --uninstall

EOF
}

main() {
  YES=0; MENUBAR=1; MODE=install; PURGE=0; NO_AGENT=0; AGENT_OK=0; APP_OK=0
  local a
  for a in "$@"; do
    case "$a" in
      -y|--yes)     YES=1 ;;
      --no-menubar) MENUBAR=0 ;;
      --no-agent)   NO_AGENT=1 ;;
      --uninstall)  MODE=uninstall ;;
      --notifications|--setup-notify) MODE=notifications ;;
      --purge)      PURGE=1 ;;
      -h|--help)    usage; exit 0 ;;
      *)            usage >&2; die "Unknown option: $a" ;;
    esac
  done
  trap 'die "Something went wrong (line $LINENO)."' ERR
  case "$MODE" in
    uninstall)     do_uninstall ;;
    notifications) SOURCE_DIR=""
                   if [ -f "${BASH_SOURCE[0]:-}" ]; then SOURCE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"; fi
                   do_notifications ;;
    *)             do_install ;;
  esac
}

# Everything above only defines functions, so a half-downloaded script does nothing.
main "$@"
