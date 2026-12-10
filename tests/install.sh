#!/usr/bin/env bash
# Tests for install.sh: download, verify and link the watchkeeper command, run the agent as a
# login service, and remove both again.
# Everything runs in a temporary HOME with fake claude, curl, pkill, security, defaults, pgrep,
# brew, launchctl, systemctl, osascript, notify-send, the terminal tools (open, tmux, pbcopy and
# the rest of tests/guard.sh's list) and uname (`uname -s` says $FAKE_UNAME_S, so each case picks
# macOS or Linux on any host). No network, no real Claude Code, Keychain, launchd, systemd,
# terminal or clipboard. Run:  tests/install.sh
# REAL=1 installs the real binary (${WATCHKEEPER_BIN:-target/release/watchkeeper}), and
# WATCHKEEPER_RELEASE_DIR=<dir with the binaries and SHA256SUMS> the real release files; both run
# only the cases for this host's OS.
set -u
cd "$(dirname "$0")/.." || exit 1
# shellcheck source=tests/guard.sh
. tests/guard.sh
guard_env
REPO_DIR=$PWD

# ---------------------------------------------------------------- guards (nothing below runs before these)
ENV_RELEASE_DIR="${WATCHKEEPER_RELEASE_DIR:-}"
ENV_REAL="${REAL:-0}"
HOST_OS=$(uname -s)
real_uname=$(command -v uname)
case "$HOST_OS" in Darwin|Linux) ;; *) echo "tests/install.sh: unsupported OS $HOST_OS" >&2; exit 1 ;; esac
T=$(mktemp -d) || exit 1
{ [ -n "$T" ] && [ -d "$T" ]; } || exit 1
S=""   # a short data-folder root under /tmp, so agent.sock fits (cases 14 and 20)
cleanup() {
  if [ -n "$T" ]; then rm -rf "$T"; fi
  case "$S" in /tmp/wk.??????) rm -rf "$S" ;; esac
}
trap cleanup EXIT
export HOME="$T/home"
export WATCHKEEPER_DIR="$HOME/.claude/watchkeeper"
export WATCHKEEPER_SECRET_BACKEND=file
export WATCHKEEPER_SOURCE="$REPO_DIR"
export WATCHKEEPER_SYNC="$T/sync.log"
export WATCHKEEPER_CLAUDE="$T/fakebin/claude"
export TMPDIR="$T/tmp"
export WATCHKEEPER_SYSTEM_APPS="$T/system-apps"   # never the real /Applications
export WATCHKEEPER_TRASH_DIR="$T/trash"
case "$WATCHKEEPER_SYSTEM_APPS" in
  "$T"/*) ;;
  *) echo "tests/install.sh: refusing to run with a real /Applications" >&2; exit 1 ;;
esac
case "$WATCHKEEPER_DIR" in
  "$T"/*) ;;
  *) echo "tests/install.sh: refusing to run outside a temporary folder" >&2; exit 1 ;;
esac
mkdir -p "$HOME" "$T/calls" "$T/fakebin" "$TMPDIR"

# ---------------------------------------------------------------- fakes, first on PATH
real_jq=$(command -v jq || true)
if [ -z "$real_jq" ]; then
  echo "tests/install.sh: jq is needed (the installer would download it otherwise)" >&2
  exit 1
fi
ln -s "$real_jq" "$T/fakebin/jq"

fake() {  # fake NAME EXIT_CODE: records its arguments under $T/calls/NAME
  printf '#!/bin/sh\nprintf "%%s\\n" "$*" >> "%s/calls/%s"\nexit %s\n' "$T" "$1" "$2" > "$T/fakebin/$1"
  chmod 755 "$T/fakebin/$1"
}
for name in pkill security defaults pgrep osascript notify-send; do fake "$name" 0; done
fake brew 1
for name in launchctl systemctl; do   # exit code from FAKE_LAUNCHCTL_RC / FAKE_SYSTEMCTL_RC, default 0
  rc_var="FAKE_$(printf '%s' "$name" | tr '[:lower:]' '[:upper:]')_RC"
  printf '#!/bin/sh\nprintf "%%s\\n" "$*" >> "%s/calls/%s"\nexit "${%s:-0}"\n' "$T" "$name" "$rc_var" > "$T/fakebin/$name"
done
cat > "$T/fakebin/uname" <<XEOF4
#!/bin/sh
if [ "\$*" = "-s" ]; then echo "\${FAKE_UNAME_S:-$HOST_OS}"; exit 0; fi
exec "$real_uname" "\$@"
XEOF4
cat > "$T/fakebin/sw_vers" <<XEOF6
#!/bin/sh
echo "\${FAKE_MACOS_VERSION:-14.5}"
XEOF6
chmod 755 "$T/fakebin/launchctl" "$T/fakebin/systemctl" "$T/fakebin/uname" "$T/fakebin/sw_vers"
cat > "$T/fakebin/claude" <<XEOF2
#!/bin/sh
printf '%s\n' "\$*" >> "$T/calls/claude"
case "\$1" in
  --version) echo "2.0.0 (Claude Code)" ;;
  agents) echo "[]" ;;
esac
exit 0
XEOF2
cat > "$T/fakebin/curl" <<XEOF3
#!/bin/sh
url=""; out=""
printf '%s\n' "\$*" >> "$T/calls/curl"
while [ \$# -gt 0 ]; do
  case "\$1" in
    -o) out="\$2"; shift ;;
    -*) ;;
    *) url="\$1" ;;
  esac
  shift
done
case "\$url" in
  file://*)
    src="\${url#file://}"
    [ -f "\$src" ] || exit 22
    cp "\$src" "\$out" ;;
  *) printf '%s\n' "\$url" >> "$T/net.log"; exit 22 ;;
esac
XEOF3
chmod 755 "$T/fakebin/claude" "$T/fakebin/curl"
export PATH="$T/fakebin:/usr/bin:/bin:/usr/sbin:/sbin"

# ---------------------------------------------------------------- the test guard (ruling R2-1)
# Every tool that could reach launchd, systemd, notifications, the Keychain, Claude Code, the
# network, a terminal or the clipboard must be a fake in $T/fakebin, and so must uname. Fails
# closed: nothing runs otherwise.
guard_uname() {
  local found
  found=$(command -v uname 2>/dev/null || true)
  case "$found" in
    "$T/fakebin"/*) ;;
    *) echo "guard: uname resolves to ${found:-nothing}, not a fake" >&2; exit 1 ;;
  esac
}
terminal_fakes "$T/fakebin" "$T/calls"
guard_fakes "$T/fakebin"
guard_uname

# ---------------------------------------------------------------- release files
WK_VERSION=$(sed -n 's/^WK_VERSION="\(.*\)"/\1/p' install.sh)
JQ_VERSION=$(sed -n 's/^JQ_VERSION="\(.*\)"/\1/p' install.sh)
case "$("$real_uname" -m)" in arm64|aarch64) arch=arm64 ;; *) arch=amd64 ;; esac
asset_for() {  # asset_for OS: the release file install.sh picks on OS
  case "$1" in Darwin) echo "watchkeeper-darwin-$arch" ;; *) echo "watchkeeper-linux-$arch" ;; esac
}
ASSET=$(asset_for "$HOST_OS")
sum() { if command -v shasum >/dev/null 2>&1; then shasum -a 256 "$@"; else sha256sum "$@"; fi; }
make_fake_app_zip() {
  local rel="$1" stage="$T/app-stage"
  rm -rf "$stage"
  mkdir -p "$stage/Watchkeeper.app/Contents/MacOS"
  printf '<plist><dict><key>CFBundleIdentifier</key><string>io.github.nomad06.watchkeeper.app</string></dict></plist>\n' \
    > "$stage/Watchkeeper.app/Contents/Info.plist"
  # Records how the installer runs it (uninstall: --unregister-login-item).
  printf '#!/bin/sh\n# knows --unregister-login-item\nprintf "%%s\\n" "$*" >> "%s/calls/watchkeeper-app"\nexit 0\n' "$T" \
    > "$stage/Watchkeeper.app/Contents/MacOS/Watchkeeper"
  chmod 755 "$stage/Watchkeeper.app/Contents/MacOS/Watchkeeper"
  if command -v ditto >/dev/null 2>&1; then
    ditto -c -k --keepParent "$stage/Watchkeeper.app" "$rel/Watchkeeper.app.zip"
  else
    (cd "$stage" && zip -qr "$rel/Watchkeeper.app.zip" Watchkeeper.app)
  fi
}
if [ -n "$ENV_RELEASE_DIR" ]; then
  REL="$ENV_RELEASE_DIR"
  REAL=1
elif [ "$ENV_REAL" = 1 ]; then
  real_bin="${WATCHKEEPER_BIN:-$REPO_DIR/target/release/watchkeeper}"
  if [ ! -f "$real_bin" ] || [ ! -x "$real_bin" ]; then
    echo "tests/install.sh: REAL=1 needs a release build at $real_bin (cargo build --release)" >&2
    exit 1
  fi
  REL="$T/release"
  REAL=1
  mkdir -p "$REL"
  cp "$real_bin" "$REL/$ASSET"
  make_fake_app_zip "$REL"
  (cd "$REL" && sum "$ASSET" Watchkeeper.app.zip > SHA256SUMS)
else
  # A stub for each OS, so a case can fake either one.
  REL="$T/release"
  REAL=0
  mkdir -p "$REL"
  for a in "$(asset_for Darwin)" "$(asset_for Linux)"; do
    printf '#!/bin/sh\nif [ "${1:-}" = --version ]; then echo "watchkeeper %s"; fi\n' "$WK_VERSION" > "$REL/$a"
    chmod 755 "$REL/$a"
  done
  make_fake_app_zip "$REL"
  (cd "$REL" && sum "$(asset_for Darwin)" "$(asset_for Linux)" Watchkeeper.app.zip > SHA256SUMS)
fi
if [ ! -f "$REL/$ASSET" ] || [ ! -f "$REL/SHA256SUMS" ]; then
  echo "tests/install.sh: $REL has no $ASSET and SHA256SUMS" >&2
  exit 1
fi
S=$(mktemp -d /tmp/wk.XXXXXX) || exit 1
case "$S" in /tmp/wk.??????) ;; *) rmdir "$S"; echo "tests/install.sh: unexpected short folder $S" >&2; exit 1 ;; esac

pass=0; fail=0
check() {  # check NAME ACTUAL EXPECTED
  if [ "$2" = "$3" ]; then pass=$((pass + 1))
  else fail=$((fail + 1)); printf 'FAIL %s\n  expected: %s\n  actual:   %s\n' "$1" "$3" "$2"; fi
}
contains() {  # contains NAME HAYSTACK NEEDLE
  if grep -qF -- "$3" <<<"$2"; then pass=$((pass + 1))
  else fail=$((fail + 1)); printf 'FAIL %s\n  missing: %s\n  in:\n%s\n' "$1" "$3" "$2"; fi
}

WK="$WATCHKEEPER_DIR"
LINK="$HOME/.local/bin/watchkeeper"
OUT=""; RC=0
guard() {  # abort unless every path we delete lives under the temporary folder
  case "$HOME" in "$T"/home) ;; *) echo "tests/install.sh: HOME escaped the temporary folder" >&2; exit 1 ;; esac
  case "$WATCHKEEPER_DIR" in "$T"/home/*) ;; *) echo "tests/install.sh: WATCHKEEPER_DIR escaped" >&2; exit 1 ;; esac
}
fresh() {  # an empty HOME whose config already has a notify setting, so no questions are asked
  guard
  rm -rf "${T:?}/home"
  mkdir -p "$WK"
  printf 'notify=desktop\n' > "$WK/config"
}
run_install() {  # run_install RELEASE_DIR [ARGS...]: installer output in $OUT, exit code in $RC
  local rel="$1"
  shift
  OUT=$(WATCHKEEPER_RELEASE_URL="file://$rel" bash "$REPO_DIR/install.sh" --yes --no-menubar "$@" </dev/null 2>&1)
  RC=$?
}
plant() {  # plant VERSION: a fake binary that reports VERSION, and our link to it
  mkdir -p "$WK/bin" "$HOME/.local/bin"
  printf '#!/bin/sh\necho "watchkeeper %s"\n' "$1" > "$WK/bin/watchkeeper"
  chmod 755 "$WK/bin/watchkeeper"
  ln -sfn "$WK/bin/watchkeeper" "$LINK"
}
start_hook() {  # SessionStart through the hook shim
  printf '{"session_id":"s-1","cwd":"/tmp/demo-project","transcript_path":"/dev/null","hook_event_name":"SessionStart"}' \
    | CLAUDE_CODE_ENTRYPOINT=cli bash "$REPO_DIR/scripts/watchkeeper.sh" SessionStart >/dev/null 2>&1
}
has() { if [ -e "$1" ] || [ -L "$1" ]; then echo yes; else echo no; fi; }
os_case() {  # os_case N OS: case N runs with `uname -s` saying OS; REAL=1 skips the other OS
  if [ "$REAL" = 1 ] && [ "$2" != "$HOST_OS" ]; then
    printf 'skip: case %s needs %s\n' "$1" "$2"
    return 1
  fi
  export FAKE_UNAME_S="$2"
  return 0
}
tampered() {  # tampered OS: $T/tampered, a copy of the release whose binary for OS fails its checksum
  local a
  a=$(asset_for "$1")
  guard
  rm -rf "${T:?}/tampered"
  mkdir -p "$T/tampered"
  cp "$REL/$a" "$REL/SHA256SUMS" "$T/tampered/"
  printf 'x' >> "$T/tampered/$a"
}
LABEL=io.github.nomad06.watchkeeper
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
UNIT="$HOME/.config/systemd/user/watchkeeper-agent.service"
UID_NOW=$(id -u)
JQ_URL="https://github.com/jqlang/jq/releases/download/jq-$JQ_VERSION/jq-linux-$arch"
calls() { cat "$T/calls/$1" 2>/dev/null; }
reset_calls() { rm -f "$T/calls/launchctl" "$T/calls/systemctl" "$T/net.log"; }
mode() { ls -l "$1" 2>/dev/null | cut -c1-10; }
run_at() {  # run_at DATA_DIR RELEASE_DIR [ARGS...]: run_install with the data folder in DATA_DIR
  local wk="$1" rel="$2"
  shift 2
  mkdir -p "$wk"
  if [ ! -f "$wk/config" ]; then printf 'notify=desktop\n' > "$wk/config"; fi   # no questions
  OUT=$(WATCHKEEPER_DIR="$wk" WATCHKEEPER_RELEASE_URL="file://$rel" bash "$REPO_DIR/install.sh" --yes --no-menubar "$@" </dev/null 2>&1)
  RC=$?
}
run_nojq() {  # run_nojq DATA_DIR RELEASE_DIR [ARGS...]: run_at with no jq on PATH or in the usual folders
  mkdir -p "$T/nojq"
  rm -f "$T/fakebin/jq"
  export WATCHKEEPER_JQ_DIRS="$T/nojq"
  run_at "$@"
  unset WATCHKEEPER_JQ_DIRS
  ln -s "$real_jq" "$T/fakebin/jq"
}
fits() {  # fits PATH: "fits" when PATH has at most 92 bytes, so PATH/agent.sock fits a socket address
  local n
  n=$(printf '%s' "$1" | wc -c | tr -d ' ')
  if [ "$n" -le 92 ]; then echo fits; else echo "$n bytes"; fi
}
yes_if() { if "$@" >/dev/null 2>&1; then echo yes; else echo no; fi; }
run_path() {  # run_path DIRS [ARGS...]: run_install with DIRS first on PATH
  local dirs="$1"
  shift
  OUT=$(PATH="$dirs:$PATH" WATCHKEEPER_RELEASE_URL="file://$REL" bash "$REPO_DIR/install.sh" --yes --no-menubar "$@" </dev/null 2>&1)
  RC=$?
}
own_claude() {  # own_claude DIR: the fake claude in a folder of its own, as npm or nvm puts it
  mkdir -p "$1"
  ln -sfn "$T/fakebin/claude" "$1/claude"
}
own_node() {  # own_node DIR: a node in a folder of its own
  mkdir -p "$1"
  printf '#!/bin/sh\nexit 0\n' > "$1/node"
  chmod 755 "$1/node"
}
plist_path() { sed -n 's|.*<key>PATH</key><string>\(.*\)</string>.*|\1|p' "$PLIST" 2>/dev/null; }
unit_path() { sed -n 's|.*"PATH=\([^"]*\)".*|\1|p' "$UNIT" 2>/dev/null; }
HOST_NODE=$(command -v node 2>/dev/null || true)   # a node on the test PATH spoils the no-node cases

# Cases 1-9 run on every host, with uname saying the host's OS.
# ---------------------------------------------------------------- 1 fresh install
os_case 1 "$HOST_OS"
fresh
run_install "$REL"
check "fresh: exit code" "$RC" "0"
check "fresh: binary version" "$("$WK/bin/watchkeeper" --version 2>/dev/null)" "watchkeeper $WK_VERSION"
check "fresh: link target" "$(readlink "$LINK" 2>/dev/null)" "$WK/bin/watchkeeper"
check "fresh: no leftover .new" "$(has "$WK/bin/watchkeeper.new")" "no"
check "fresh: no network" "$(has "$T/net.log")" "no"
contains "fresh: binary download uses -f" "$(grep -F "/$ASSET" "$T/calls/curl")" "-fsSL"

# ---------------------------------------------------------------- 2 the real binary runs the hook
if [ "$REAL" = 1 ]; then
  os_case 2 "$HOST_OS"
  guard
  rm -rf "${T:?}/home/.claude/watchkeeper/events"
  start_hook
  check "real binary: hook writes events/" "$(has "$WK/events")" "yes"
fi

# ---------------------------------------------------------------- 3 tampered binary
os_case 3 "$HOST_OS"
fresh
tampered "$HOST_OS"
plant 0.0.1
run_install "$T/tampered"
check "tampered: exit code" "$RC" "0"
contains "tampered: says so" "$OUT" "did not match its checksum"
check "tampered: stub removed" "$(has "$WK/bin/watchkeeper")" "no"
check "tampered: link removed" "$(has "$LINK")" "no"

# ---------------------------------------------------------------- 4 failed download
os_case 4 "$HOST_OS"
fresh
plant 0.0.1
run_install "$T/no-such-release"
check "download fails: exit code" "$RC" "0"
contains "download fails: says so" "$OUT" "Could not download the watchkeeper binary"
check "download fails: old stub removed" "$(has "$WK/bin/watchkeeper")" "no"
plant "$WK_VERSION"
run_install "$T/no-such-release"
check "download fails: current binary kept" "$("$WK/bin/watchkeeper" --version)" "watchkeeper $WK_VERSION"
check "download fails: current link kept" "$(readlink "$LINK")" "$WK/bin/watchkeeper"

# ---------------------------------------------------------------- 5 uninstall without --purge
os_case 5 "$HOST_OS"
fresh
run_install "$REL"
mkdir -p "$WK/sessions" "$WK/bin"
printf '{}\n' > "$WK/sessions/keep.json"
printf '#!/bin/sh\n' > "$WK/bin/jq"
run_install "$REL" --uninstall
check "uninstall: exit code" "$RC" "0"
check "uninstall: binary gone" "$(has "$WK/bin/watchkeeper")" "no"
check "uninstall: link gone" "$(has "$LINK")" "no"
check "uninstall: sessions kept" "$(has "$WK/sessions/keep.json")" "yes"
check "uninstall: jq kept" "$(has "$WK/bin/jq")" "yes"
check "uninstall: Keychain untouched" "$(has "$T/calls/security")" "no"
contains "uninstall: says so" "$OUT" "watchkeeper command removed"

# ---------------------------------------------------------------- 6 reinstall, download failing: the bash hook runs
os_case 6 "$HOST_OS"
guard
rm -rf "${T:?}/home/.claude/watchkeeper/events"
printf 'notify=desktop\n' > "$WK/config"
run_install "$T/no-such-release"
check "reinstall: exit code" "$RC" "0"
check "reinstall: no binary" "$(has "$WK/bin/watchkeeper")" "no"
start_hook
check "reinstall: bash hook ran (no events/)" "$(has "$WK/events")" "no"
check "reinstall: bash hook wrote the session" "$(has "$WK/sessions/s-1.json")" "yes"

# ---------------------------------------------------------------- 7 a user's own command is left alone
os_case 7 "$HOST_OS"
fresh
mkdir -p "$HOME/.local/bin"
printf '#!/bin/sh\necho mine\n' > "$LINK"
chmod 755 "$LINK"
cp "$LINK" "$T/mine"
run_install "$REL"
check "own command: exit code" "$RC" "0"
check "own command: same bytes" "$(cmp -s "$LINK" "$T/mine" && echo same || echo changed)" "same"
check "own command: not a symlink" "$([ -L "$LINK" ] && echo link || echo file)" "file"
# shellcheck disable=SC2088 # the tilde is user-facing text, not a path to expand
contains "own command: warned" "$OUT" "~/.local/bin/watchkeeper exists and isn't watchkeeper's; left as is."
check "own command: binary still installed" "$("$WK/bin/watchkeeper" --version)" "watchkeeper $WK_VERSION"

# ---------------------------------------------------------------- 9 a failing step still falls back to bash
os_case 9 "$HOST_OS"
fresh
plant 0.0.1
mkdir -p "$T/failbin"
printf '#!/bin/sh\nexit 1\n' > "$T/failbin/mv"
chmod 755 "$T/failbin/mv"
mkdir -p "$T/tmpd"
OUT=$(TMPDIR="$T/tmpd" PATH="$T/failbin:$PATH" WATCHKEEPER_RELEASE_URL="file://$REL" bash "$REPO_DIR/install.sh" --yes --no-menubar </dev/null 2>&1)
RC=$?
check "step fails: exit code" "$RC" "0"
contains "step fails: says so" "$OUT" "Could not install the watchkeeper binary"
check "step fails: no .new file" "$(has "$WK/bin/watchkeeper.new")" "no"
check "step fails: stale stub removed" "$(has "$WK/bin/watchkeeper")" "no"
check "step fails: stale link removed" "$(has "$LINK")" "no"
check "step fails: no download folder left" "$(find "$T/tmpd" -mindepth 1 | wc -l | tr -d ' ')" "0"

# ---------------------------------------------------------------- 8 --uninstall --purge
os_case 8 "$HOST_OS"
fresh
run_install "$REL"
run_install "$REL" --uninstall --purge
check "purge: exit code" "$RC" "0"
check "purge: data folder gone" "$(has "$WK")" "no"
check "purge: link gone" "$(has "$LINK")" "no"

# ---------------------------------------------------------------- 10 macOS: the agent runs as a LaunchAgent
if os_case 10 Darwin; then
  fresh
  reset_calls
  run_install "$REL"
  check "macOS service: exit code" "$RC" "0"
  check "macOS service: plist mode" "$(mode "$PLIST")" "-rw-r--r--"
  contains "macOS service: runs the agent" "$(cat "$PLIST" 2>/dev/null)" "<string>$WK/bin/watchkeeper</string><string>agent</string>"
  contains "macOS service: restarts only after a failure" "$(cat "$PLIST" 2>/dev/null)" "<key>SuccessfulExit</key><false/>"
  contains "macOS service: data folder" "$(cat "$PLIST" 2>/dev/null)" "<key>WATCHKEEPER_DIR</key><string>$WK</string>"
  contains "macOS service: the claude it found" "$(cat "$PLIST" 2>/dev/null)" "<key>WATCHKEEPER_CLAUDE</key><string>$T/fakebin/claude</string>"
  check "macOS service: bootstrap last" "$(calls launchctl | tail -n 1)" "bootstrap gui/$UID_NOW $PLIST"
  contains "macOS service: says so" "$OUT" "watchkeeper agent started"
  if [ "$HOST_OS" = Darwin ]; then
    check "macOS service: plutil accepts the plist" "$(yes_if plutil -lint -s "$PLIST")" "yes"
  fi
  # Paths are XML-escaped in the plist.
  run_at "$HOME/a&b<c>" "$REL"
  check "macOS service, odd path: exit code" "$RC" "0"
  contains "macOS service, odd path: escaped" "$(cat "$PLIST" 2>/dev/null)" "<string>$HOME/a&amp;b&lt;c&gt;/bin/watchkeeper</string>"
  if [ "$HOST_OS" = Darwin ]; then
    check "macOS service, odd path: plutil accepts the plist" "$(yes_if plutil -lint -s "$PLIST")" "yes"
  fi
  # launchd refuses the agent: a warning, the bash timers, and the install still finishes.
  fresh
  reset_calls
  export FAKE_LAUNCHCTL_RC=1
  run_install "$REL"
  unset FAKE_LAUNCHCTL_RC
  check "macOS service fails: exit code" "$RC" "0"
  contains "macOS service fails: bootstrap tried" "$(calls launchctl)" "bootstrap gui/$UID_NOW $PLIST"
  contains "macOS service fails: says so" "$OUT" "Could not start the watchkeeper agent; pings use the bash timers."
  check "macOS service fails: not started" "$(grep -c 'agent started' <<<"$OUT")" "0"
  contains "macOS service fails: install finishes" "$OUT" "All set!"
fi

# ---------------------------------------------------------------- 11 macOS reinstall: the old agent stops first
if os_case 11 Darwin; then
  fresh
  run_install "$REL"
  check "macOS reinstall: plist there" "$(has "$PLIST")" "yes"
  reset_calls
  run_install "$REL"
  check "macOS reinstall: exit code" "$RC" "0"
  check "macOS reinstall: bootout before bootstrap" "$(calls launchctl)" \
        "$(printf 'bootout gui/%s/%s\nbootstrap gui/%s %s' "$UID_NOW" "$LABEL" "$UID_NOW" "$PLIST")"
fi

# ---------------------------------------------------------------- 12 macOS uninstall
if os_case 12 Darwin; then
  fresh
  run_install "$REL"
  check "macOS uninstall: plist there" "$(has "$PLIST")" "yes"
  reset_calls
  run_install "$REL" --uninstall
  check "macOS uninstall: exit code" "$RC" "0"
  contains "macOS uninstall: bootout" "$(calls launchctl)" "bootout gui/$UID_NOW/$LABEL"
  check "macOS uninstall: plist gone" "$(has "$PLIST")" "no"
  contains "macOS uninstall: says so" "$OUT" "watchkeeper agent removed"
fi

# ---------------------------------------------------------------- 13 Linux: the agent runs as a systemd user service
if os_case 13 Linux; then
  fresh
  reset_calls
  run_install "$REL"
  check "Linux service: exit code" "$RC" "0"
  contains "Linux service: runs the agent" "$(cat "$UNIT" 2>/dev/null)" "ExecStart=\"$WK/bin/watchkeeper\" agent"
  contains "Linux service: restarts only after a failure" "$(cat "$UNIT" 2>/dev/null)" "Restart=on-failure"
  contains "Linux service: environment" "$(cat "$UNIT" 2>/dev/null)" "Environment=\"WATCHKEEPER_DIR=$WK\" \"WATCHKEEPER_CLAUDE=$T/fakebin/claude\""
  check "Linux service: systemctl calls" "$(calls systemctl)" "$(printf '%s\n' '--user show-environment' \
        '--user daemon-reload' '--user enable watchkeeper-agent.service' '--user restart watchkeeper-agent.service' \
        '--user is-active --quiet watchkeeper-agent.service')"
  contains "Linux service: says so" "$OUT" "watchkeeper agent started"
  # % is doubled in the unit, so systemd doesn't read it as a specifier.
  run_at "$HOME/a%b" "$REL"
  contains "Linux service, odd path: % doubled" "$(cat "$UNIT" 2>/dev/null)" "ExecStart=\"$HOME/a%%b/bin/watchkeeper\" agent"
fi

# ---------------------------------------------------------------- 14 Linux without jq, the agent running: no jq download
if os_case 14 Linux; then
  fresh
  reset_calls
  D14="$S/d14"
  check "Linux, no jq: the data path fits the socket" "$(fits "$D14")" "fits"
  run_nojq "$D14" "$REL"
  check "Linux, no jq: exit code" "$RC" "0"
  check "Linux, no jq: no jq installed" "$(has "$D14/bin/jq")" "no"
  check "Linux, no jq: no network" "$(has "$T/net.log")" "no"
  check "Linux, no jq: unit written" "$(has "$UNIT")" "yes"
  contains "Linux, no jq: says so" "$OUT" "jq is not needed"
fi

# ---------------------------------------------------------------- 15 Linux without jq, no systemd user session: jq after all
if os_case 15 Linux; then
  fresh
  reset_calls
  export FAKE_SYSTEMCTL_RC=1
  run_nojq "$WK" "$REL"
  unset FAKE_SYSTEMCTL_RC
  check "Linux, no systemd: exit code" "$RC" "1"
  contains "Linux, no systemd: jq download tried" "$(cat "$T/net.log" 2>/dev/null)" "$JQ_URL"
  contains "Linux, no systemd: says why" "$OUT" "No systemd user session; pings use the bash timers."
  contains "Linux, no systemd: says so" "$OUT" "Could not download jq"
fi

# ---------------------------------------------------------------- 16 Linux without jq, the binary download fails: jq after all
if os_case 16 Linux; then
  fresh
  reset_calls
  run_nojq "$WK" "$T/no-such-release"
  check "Linux, no binary: exit code" "$RC" "1"
  check "Linux, no binary: no unit" "$(has "$UNIT")" "no"
  contains "Linux, no binary: jq download tried" "$(cat "$T/net.log" 2>/dev/null)" "$JQ_URL"
fi

# ---------------------------------------------------------------- 17 --no-agent removes the service
if os_case 17 Linux; then
  fresh
  run_install "$REL"
  check "--no-agent: unit there before" "$(has "$UNIT")" "yes"
  reset_calls
  run_install "$REL" --no-agent
  check "--no-agent: exit code" "$RC" "0"
  check "--no-agent: unit gone" "$(has "$UNIT")" "no"
  contains "--no-agent: service stopped" "$(calls systemctl)" "--user disable --now watchkeeper-agent.service"
  check "--no-agent: nothing started" "$(calls systemctl | grep -c -- 'restart')" "0"
fi

# ---------------------------------------------------------------- 18 Linux uninstall
if os_case 18 Linux; then
  fresh
  run_install "$REL"
  check "Linux uninstall: unit there before" "$(has "$UNIT")" "yes"
  reset_calls
  run_install "$REL" --uninstall
  check "Linux uninstall: exit code" "$RC" "0"
  check "Linux uninstall: unit gone" "$(has "$UNIT")" "no"
  check "Linux uninstall: systemctl calls" "$(calls systemctl)" \
        "$(printf '%s\n' '--user disable --now watchkeeper-agent.service' '--user daemon-reload')"
  contains "Linux uninstall: says so" "$OUT" "watchkeeper agent removed"
fi

# ---------------------------------------------------------------- 19 a stale binary goes, and its service with it
if os_case 19 Linux; then
  fresh
  plant 0.0.1
  mkdir -p "$(dirname "$UNIT")"
  printf '[Service]\nExecStart=%s agent\n' "$WK/bin/watchkeeper" > "$UNIT"
  tampered Linux
  reset_calls
  run_install "$T/tampered"
  check "stale binary: exit code" "$RC" "0"
  check "stale binary: binary removed" "$(has "$WK/bin/watchkeeper")" "no"
  check "stale binary: unit removed" "$(has "$UNIT")" "no"
  contains "stale binary: service stopped" "$(calls systemctl)" "--user disable --now watchkeeper-agent.service"
fi

# ---------------------------------------------------------------- 20 Linux without jq, a 93-byte data path: jq after all (ruling R2-6)
if os_case 20 Linux; then
  fresh
  reset_calls
  D20="$S/$(printf '%*s' $((93 - ${#S} - 1)) '' | tr ' ' d)"
  check "93-byte path: built" "$(printf '%s' "$D20" | wc -c | tr -d ' ')" "93"
  check "93-byte path: too long for the socket" "$(fits "$D20")" "93 bytes"
  run_nojq "$D20" "$REL"
  check "93-byte path: exit code" "$RC" "1"
  contains "93-byte path: agent is active" "$(calls systemctl)" "--user is-active --quiet watchkeeper-agent.service"
  contains "93-byte path: agent started" "$OUT" "watchkeeper agent started"
  contains "93-byte path: says why" "$OUT" "too long for the agent's socket"
  contains "93-byte path: jq download tried" "$(cat "$T/net.log" 2>/dev/null)" "$JQ_URL"
fi

# ---------------------------------------------------------------- 22 macOS: the service PATH finds claude and node (ruling R2-34)
# launchd starts the agent with a bare PATH, and an npm claude is a `#!/usr/bin/env node` script.
if os_case 22 Darwin; then
  MAC_TAIL="$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
  fresh
  own_claude "$T/npm&a/bin"
  own_node "$T/node&b/bin"
  run_path "$T/npm&a/bin:$T/node&b/bin"
  check "macOS service PATH: exit code" "$RC" "0"
  contains "macOS service PATH: the claude it found" "$(cat "$PLIST" 2>/dev/null)" "<key>WATCHKEEPER_CLAUDE</key><string>$T/npm&amp;a/bin/claude</string>"
  check "macOS service PATH: claude's and node's folders first, escaped" "$(plist_path)" "$T/npm&amp;a/bin:$T/node&amp;b/bin:$MAC_TAIL"
  if [ "$HOST_OS" = Darwin ]; then
    check "macOS service PATH: plutil accepts the plist" "$(yes_if plutil -lint -s "$PLIST")" "yes"
  fi
  # nvm keeps node beside claude: that folder once.
  fresh
  own_claude "$T/nvm/bin"
  own_node "$T/nvm/bin"
  run_path "$T/nvm/bin"
  check "macOS service PATH, node beside claude: one folder" "$(plist_path)" "$T/nvm/bin:$MAC_TAIL"
  if [ -z "$HOST_NODE" ]; then
    fresh
    own_claude "$T/npm&a/bin"
    run_path "$T/npm&a/bin"
    check "macOS service PATH, no node: only claude's folder" "$(plist_path)" "$T/npm&amp;a/bin:$MAC_TAIL"
  else
    printf 'skip: case 22 no-node check, node is on the test PATH at %s\n' "$HOST_NODE"
  fi
fi

# ---------------------------------------------------------------- 23 Linux: the service PATH finds claude and node (ruling R2-34)
if os_case 23 Linux; then
  LINUX_TAIL="$HOME/.local/bin:/usr/local/bin:/usr/bin:/bin"
  fresh
  own_claude "$T/npm%a/bin"
  own_node "$T/node%b/bin"
  run_path "$T/npm%a/bin:$T/node%b/bin"
  check "Linux service PATH: exit code" "$RC" "0"
  check "Linux service PATH: claude's and node's folders first, % doubled" "$(unit_path)" "$T/npm%%a/bin:$T/node%%b/bin:$LINUX_TAIL"
  if [ -z "$HOST_NODE" ]; then
    fresh
    own_claude "$T/npm%a/bin"
    run_path "$T/npm%a/bin"
    check "Linux service PATH, no node: only claude's folder" "$(unit_path)" "$T/npm%%a/bin:$LINUX_TAIL"
    # claude in ~/.local/bin, which the service PATH has anyway: once.
    fresh
    own_claude "$HOME/.local/bin"
    run_path "$HOME/.local/bin"
    check "Linux service PATH, claude in ~/.local/bin: that folder once" "$(unit_path)" "$LINUX_TAIL"
  else
    printf 'skip: case 23 no-node checks, node is on the test PATH at %s\n' "$HOST_NODE"
  fi
fi

# ---------------------------------------------------------------- 24 macOS: Watchkeeper.app install, legacy SwiftBar cleanup, jq skip, uninstall
if os_case 24 Darwin; then
  fresh
  reset_calls
  APP_DST="$HOME/Applications/Watchkeeper.app"
  SB_PLUG="$HOME/.config/swiftbar"
  mkdir -p "$SB_PLUG" "$HOME/Applications/SwiftBar.app"
  printf '#!/bin/bash\n# installed-by: claude-watchkeeper\n' > "$SB_PLUG/watchkeeper.30s.sh"
  cat > "$T/fakebin/defaults" <<XEOF5
#!/bin/sh
if [ "\$1" = read ] && [ "\$3" = PluginDirectory ]; then echo "$SB_PLUG"; exit 0; fi
exit 0
XEOF5
  chmod 755 "$T/fakebin/defaults"

  run_menubar() {  # run_menubar DATA_DIR RELEASE_DIR [ARGS...]: install with the menu bar app
    local wk="$1" rel="$2"
    shift 2
    mkdir -p "$wk"
    if [ ! -f "$wk/config" ]; then printf 'notify=desktop\n' > "$wk/config"; fi
    OUT=$(WATCHKEEPER_NO_LAUNCH=1 WATCHKEEPER_DIR="$wk" WATCHKEEPER_RELEASE_URL="file://$rel" bash "$REPO_DIR/install.sh" --yes "$@" </dev/null 2>&1)
    RC=$?
  }
  plant_stub() { mkdir -p "$SB_PLUG"; printf '#!/bin/bash\n# installed-by: claude-watchkeeper\n' > "$SB_PLUG/watchkeeper.30s.sh"; }

  # The SwiftBar stub goes only once the app is in place (I5b): a failed download keeps it.
  rm -rf "${T:?}/tampered-app"
  mkdir -p "$T/tampered-app"
  cp "$REL/$ASSET" "$REL/Watchkeeper.app.zip" "$REL/SHA256SUMS" "$T/tampered-app/"
  printf 'corrupt' >> "$T/tampered-app/Watchkeeper.app.zip"
  run_menubar "$WK" "$T/tampered-app"
  check "macOS app fails: exit code" "$RC" "0"
  check "macOS app fails: SwiftBar stub kept" "$(has "$SB_PLUG/watchkeeper.30s.sh")" "yes"

  # --no-agent: no app (it would only say the agent is down), the SwiftBar stub stays (I5a).
  run_menubar "$WK" "$REL" --no-agent
  check "macOS --no-agent: exit code" "$RC" "0"
  check "macOS --no-agent: no app" "$(has "$APP_DST")" "no"
  check "macOS --no-agent: SwiftBar stub kept" "$(has "$SB_PLUG/watchkeeper.30s.sh")" "yes"
  contains "macOS --no-agent: says why" "$OUT" "--no-agent installs no menu bar app"

  # The agent didn't start: no app either.
  FAKE_LAUNCHCTL_RC=1 run_menubar "$WK" "$REL"
  check "macOS agent down: no app" "$(has "$APP_DST")" "no"
  contains "macOS agent down: says why" "$OUT" "which isn't running, so it was not installed"

  # macOS 12: no app (I6), a clear message.
  FAKE_MACOS_VERSION=12.7.4 run_menubar "$WK" "$REL"
  check "macOS 12: exit code" "$RC" "0"
  check "macOS 12: no app" "$(has "$APP_DST")" "no"
  check "macOS 12: SwiftBar stub kept" "$(has "$SB_PLUG/watchkeeper.30s.sh")" "yes"
  contains "macOS 12: says why" "$OUT" "needs macOS 13 or later"

  run_menubar "$WK" "$REL"
  check "macOS app: exit code" "$RC" "0"
  check "macOS app: installed in ~/Applications" "$(has "$APP_DST/Contents/MacOS/Watchkeeper")" "yes"
  check "macOS app: legacy SwiftBar stub removed" "$(has "$SB_PLUG/watchkeeper.30s.sh")" "no"
  check "macOS app: SwiftBar.app preserved under --yes" "$(has "$HOME/Applications/SwiftBar.app")" "yes"
  contains "macOS app: says ready" "$OUT" "Watchkeeper.app is ready"

  # Tampered Watchkeeper.app.zip warns and does not replace or crash
  rm -rf "$APP_DST"
  rm -rf "${T:?}/tampered-app"
  mkdir -p "$T/tampered-app"
  cp "$REL/$ASSET" "$REL/Watchkeeper.app.zip" "$REL/SHA256SUMS" "$T/tampered-app/"
  printf 'corrupt' >> "$T/tampered-app/Watchkeeper.app.zip"
  run_menubar "$WK" "$T/tampered-app"
  check "macOS tampered app: exit code" "$RC" "0"
  check "macOS tampered app: not installed" "$(has "$APP_DST")" "no"
  contains "macOS tampered app: warns checksum" "$OUT" "did not match its checksum"

  # A data folder path too long for agent.sock: the app couldn't reach the agent, so none.
  D24L="$S/$(printf '%*s' $((93 - ${#S} - 1)) '' | tr ' ' m)"
  check "macOS 93-byte path: built" "$(printf '%s' "$D24L" | wc -c | tr -d ' ')" "93"
  run_menubar "$D24L" "$REL"
  check "macOS 93-byte path: exit code" "$RC" "0"
  check "macOS 93-byte path: no app" "$(has "$APP_DST")" "no"
  contains "macOS 93-byte path: says why" "$OUT" "too long for the agent's socket, so Watchkeeper.app was not installed"

  # macOS without jq skips jq when binary + agent + Watchkeeper.app all succeed and socket fits
  D24="$S/d24"
  fresh
  reset_calls
  rm -f "$T/fakebin/jq"
  export WATCHKEEPER_JQ_DIRS="$T/nojq"
  mkdir -p "$T/nojq"
  run_menubar "$D24" "$REL"
  unset WATCHKEEPER_JQ_DIRS
  ln -s "$real_jq" "$T/fakebin/jq"
  check "macOS, no jq: exit code" "$RC" "0"
  check "macOS, no jq: no jq installed" "$(has "$D24/bin/jq")" "no"
  check "macOS, no jq: no network" "$(has "$T/net.log")" "no"
  contains "macOS, no jq: says not needed" "$OUT" "jq is not needed"

  # macOS with --no-menubar and no jq: jq after all, as the doctor expects (spec §7).
  D24b="$S/d24b"
  rm -f "$T/fakebin/jq" "$T/net.log"
  export WATCHKEEPER_JQ_DIRS="$T/nojq"
  run_menubar "$D24b" "$REL" --no-menubar
  unset WATCHKEEPER_JQ_DIRS
  ln -s "$real_jq" "$T/fakebin/jq"
  contains "macOS --no-menubar, no jq: jq download tried" "$(cat "$T/net.log" 2>/dev/null)" "jq-$JQ_VERSION"

  # Uninstall removes Watchkeeper.app from ~/Applications and /Applications, after taking it
  # out of Login Items; another app of that name is left alone (M10).
  plant_stub
  run_menubar "$WK" "$REL"
  check "macOS app again: installed" "$(has "$APP_DST")" "yes"
  mkdir -p "$WATCHKEEPER_SYSTEM_APPS"
  cp -R "$APP_DST" "$WATCHKEEPER_SYSTEM_APPS/"
  rm -f "$T/calls/watchkeeper-app"
  run_install "$REL" --uninstall
  check "macOS app uninstall: exit code" "$RC" "0"
  check "macOS app uninstall: app gone" "$(has "$APP_DST")" "no"
  check "macOS app uninstall: /Applications copy gone" "$(has "$WATCHKEEPER_SYSTEM_APPS/Watchkeeper.app")" "no"
  check "macOS app uninstall: login item removed by each copy" "$(calls watchkeeper-app)" \
    "$(printf '%s\n%s' --unregister-login-item --unregister-login-item)"
  mkdir -p "$WATCHKEEPER_SYSTEM_APPS/Watchkeeper.app/Contents"
  printf '<string>com.example.other</string>\n' > "$WATCHKEEPER_SYSTEM_APPS/Watchkeeper.app/Contents/Info.plist"
  run_install "$REL" --uninstall
  check "macOS uninstall: someone else's app kept" "$(has "$WATCHKEEPER_SYSTEM_APPS/Watchkeeper.app")" "yes"
  contains "macOS uninstall: says so" "$OUT" "is not Watchkeeper's app; left alone"
  rm -rf "${WATCHKEEPER_SYSTEM_APPS:?}/Watchkeeper.app"

  # An app from before --unregister-login-item would start for real and the uninstaller would
  # wait on it: it is removed without being started.
  OLD_APP="$WATCHKEEPER_SYSTEM_APPS/Watchkeeper.app"
  mkdir -p "$OLD_APP/Contents/MacOS"
  printf '<string>io.github.nomad06.watchkeeper.app</string>\n' > "$OLD_APP/Contents/Info.plist"
  printf '#!/bin/sh\nprintf "started\\n" >> "%s/calls/watchkeeper-app"\nexit 0\n' "$T" > "$OLD_APP/Contents/MacOS/Watchkeeper"
  chmod 755 "$OLD_APP/Contents/MacOS/Watchkeeper"
  rm -f "$T/calls/watchkeeper-app"
  run_install "$REL" --uninstall
  check "macOS uninstall, older app: not started" "$(has "$T/calls/watchkeeper-app")" "no"
  check "macOS uninstall, older app: removed" "$(has "$OLD_APP")" "no"
  fake defaults 0   # back to the plain recording fake (the guard needs one)
fi

# ---------------------------------------------------------------- 25 macOS: the SwiftBar prompt (I7, round 1)
# The functions run from a copy of install.sh without its last line (`main "$@"`), on a
# pseudo-terminal from `script`, with the fakes first on PATH (pkill, defaults, open).
if [ "$HOST_OS" = Darwin ] && command -v script >/dev/null 2>&1 && os_case 25 Darwin; then
  check "install.sh ends with main" "$(tail -n 1 "$REPO_DIR/install.sh")" 'main "$@"'
  sed '$d' "$REPO_DIR/install.sh" > "$T/install-lib.sh"
  pty_answer() {  # pty_answer ANSWER: cleanup_swiftbar_stub on a terminal, ANSWER typed at [y/N]
    local out="$T/pty.out"
    rm -f "$out"
    # The answer goes in once the prompt shows (or the run ends), within 10 s.
    { i=0
      while [ "$i" -lt 100 ] && ! grep -qs '\[y/N\]\|__done__' "$out"; do sleep 0.1; i=$((i + 1)); done
      printf '%s\n' "$1"
      sleep 1
    } | script -q /dev/null /bin/bash -c '. "$1"; YES=0; cleanup_swiftbar_stub; echo __done__' _ "$T/install-lib.sh" >"$out" 2>&1
    tr -d '\r' <"$out"
  }
  SB_PLUG="$HOME/.config/swiftbar"
  SB_APP="$HOME/Applications/SwiftBar.app"
  cat > "$T/fakebin/defaults" <<XEOF7
#!/bin/sh
if [ "\$1" = read ] && [ "\$3" = PluginDirectory ]; then echo "$SB_PLUG"; exit 0; fi
exit 0
XEOF7
  chmod 755 "$T/fakebin/defaults"
  sb_setup() {  # sb_setup [stub]: SwiftBar.app in ~/Applications, the Watchkeeper stub if asked
    rm -rf "$SB_PLUG" "$SB_APP" "$WATCHKEEPER_TRASH_DIR" "$T/calls/pkill"
    mkdir -p "$SB_PLUG" "$SB_APP"
    if [ "${1:-}" = stub ]; then printf '#!/bin/bash\n# installed-by: claude-watchkeeper\n' > "$SB_PLUG/watchkeeper.30s.sh"; fi
  }

  sb_setup stub
  OUT=$(pty_answer "")
  contains "SwiftBar prompt: asks [y/N]" "$OUT" "[y/N]"
  contains "SwiftBar prompt: says SwiftBar quits" "$OUT" "Quit SwiftBar"
  contains "SwiftBar prompt: says other plugins stop" "$OUT" "other SwiftBar plugins stop too"
  check "SwiftBar prompt, Enter: SwiftBar.app kept" "$(has "$SB_APP")" "yes"
  check "SwiftBar prompt, Enter: SwiftBar not quit" "$(calls pkill)" ""
  check "SwiftBar prompt, Enter: stub removed" "$(has "$SB_PLUG/watchkeeper.30s.sh")" "no"

  sb_setup stub
  OUT=$(pty_answer "y")
  check "SwiftBar prompt, y: SwiftBar.app moved" "$(has "$SB_APP")" "no"
  check "SwiftBar prompt, y: in the Trash" "$(has "$WATCHKEEPER_TRASH_DIR/SwiftBar.app")" "yes"
  check "SwiftBar prompt, y: SwiftBar quit" "$(calls pkill)" "-x SwiftBar"

  sb_setup
  OUT=$(pty_answer "y")
  check "SwiftBar prompt, no Watchkeeper stub: no question" "$(printf '%s' "$OUT" | grep -c 'y/N' || true)" "0"
  check "SwiftBar prompt, no Watchkeeper stub: SwiftBar.app kept" "$(has "$SB_APP")" "yes"

  # move_to_trash never overwrites: a second SwiftBar.app gets a free name.
  sb_setup
  mkdir -p "$WATCHKEEPER_TRASH_DIR/SwiftBar.app"
  bash -c '. "$1"; move_to_trash "$2"' _ "$T/install-lib.sh" "$SB_APP" >/dev/null 2>&1
  check "move_to_trash: moved" "$(has "$SB_APP")" "no"
  n=0
  for f in "$WATCHKEEPER_TRASH_DIR"/SwiftBar*.app; do [ -d "$f" ] && n=$((n + 1)); done
  check "move_to_trash: free name in the Trash" "$n" "2"
  rm -rf "$SB_PLUG" "$SB_APP" "$WATCHKEEPER_TRASH_DIR"
  fake defaults 0
fi

# ---------------------------------------------------------------- 21 the guard fails closed (every host)
os_case 21 "$HOST_OS"
err=$( (PATH=/usr/bin:/bin; guard_fakes "$T/fakebin") 2>&1 )
check "guard fails closed: real tools on PATH" "$?" "1"
contains "guard fails closed: real tools on PATH, the reason" "$err" "guard: osascript resolves to"
err=$( (WATCHKEEPER_SECRET_BACKEND=; guard_fakes "$T/fakebin") 2>&1 )
check "guard fails closed: Keychain backend" "$?" "1"
contains "guard fails closed: Keychain backend, the reason" "$err" "guard: WATCHKEEPER_SECRET_BACKEND is not file"
err=$( (PATH=/usr/bin:/bin; guard_uname) 2>&1 )
check "guard fails closed: real uname" "$?" "1"
contains "guard fails closed: real uname, the reason" "$err" "guard: uname resolves to"

printf '%s passed, %s failed\n' "$pass" "$fail"
[ "$fail" -eq 0 ]
