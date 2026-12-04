#!/usr/bin/env bash
# Tests for install.sh: download, verify and link the watchkeeper command, and remove it again.
# Everything runs in a temporary HOME with fake claude, curl, pkill, security, open, defaults,
# pgrep, brew and launchctl. No network, no real Claude Code, no real Keychain. Run:  tests/install.sh
# WATCHKEEPER_RELEASE_DIR=<dir with the four binaries and SHA256SUMS> tests the real release files.
set -u
cd "$(dirname "$0")/.." || exit 1
REPO_DIR=$PWD

# ---------------------------------------------------------------- guards (nothing below runs before these)
ENV_RELEASE_DIR="${WATCHKEEPER_RELEASE_DIR:-}"
T=$(mktemp -d) || exit 1
{ [ -n "$T" ] && [ -d "$T" ]; } || exit 1
trap 'if [ -n "$T" ]; then rm -rf "$T"; fi' EXIT
export HOME="$T/home"
export WATCHKEEPER_DIR="$HOME/.claude/watchkeeper"
export WATCHKEEPER_SECRET_BACKEND=file
export WATCHKEEPER_SOURCE="$REPO_DIR"
export WATCHKEEPER_SYNC="$T/sync.log"
case "$WATCHKEEPER_DIR" in
  "$T"/*) ;;
  *) echo "tests/install.sh: refusing to run outside a temporary folder" >&2; exit 1 ;;
esac
mkdir -p "$HOME" "$T/calls" "$T/fakebin"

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
for name in pkill security open defaults pgrep launchctl; do fake "$name" 0; done
fake brew 1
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

# ---------------------------------------------------------------- release files
WK_VERSION=$(sed -n 's/^WK_VERSION="\(.*\)"/\1/p' install.sh)
case "$(uname -s)" in Darwin) os=darwin ;; Linux) os=linux ;; *) echo "unsupported OS"; exit 1 ;; esac
case "$(uname -m)" in arm64|aarch64) arch=arm64 ;; *) arch=amd64 ;; esac
ASSET="watchkeeper-$os-$arch"
sum() { if command -v shasum >/dev/null 2>&1; then shasum -a 256 "$1"; else sha256sum "$1"; fi; }
if [ -n "$ENV_RELEASE_DIR" ]; then
  REL="$ENV_RELEASE_DIR"
  REAL=1
else
  REL="$T/release"
  REAL=0
  mkdir -p "$REL"
  printf '#!/bin/sh\nif [ "${1:-}" = --version ]; then echo "watchkeeper %s"; fi\n' "$WK_VERSION" > "$REL/$ASSET"
  chmod 755 "$REL/$ASSET"
  (cd "$REL" && sum "$ASSET" > SHA256SUMS)
fi
if [ ! -f "$REL/$ASSET" ] || [ ! -f "$REL/SHA256SUMS" ]; then
  echo "tests/install.sh: $REL has no $ASSET and SHA256SUMS" >&2
  exit 1
fi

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

# ---------------------------------------------------------------- 1 fresh install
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
  guard
  rm -rf "${T:?}/home/.claude/watchkeeper/events"
  start_hook
  check "real binary: hook writes events/" "$(has "$WK/events")" "yes"
fi

# ---------------------------------------------------------------- 3 tampered binary
fresh
guard
rm -rf "${T:?}/tampered"
mkdir -p "$T/tampered"
cp "$REL/$ASSET" "$REL/SHA256SUMS" "$T/tampered/"
printf 'x' >> "$T/tampered/$ASSET"
plant 0.0.1
run_install "$T/tampered"
check "tampered: exit code" "$RC" "0"
contains "tampered: says so" "$OUT" "did not match its checksum"
check "tampered: stub removed" "$(has "$WK/bin/watchkeeper")" "no"
check "tampered: link removed" "$(has "$LINK")" "no"

# ---------------------------------------------------------------- 4 failed download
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
fresh
run_install "$REL"
run_install "$REL" --uninstall --purge
check "purge: exit code" "$RC" "0"
check "purge: data folder gone" "$(has "$WK")" "no"
check "purge: link gone" "$(has "$LINK")" "no"

printf '%s passed, %s failed\n' "$pass" "$fail"
[ "$fail" -eq 0 ]
