#!/usr/bin/env bash
# tests/guard.sh: the fail-closed test guard (ruling R2-1). Source it, then call
# guard_fakes before the first run that can start the agent or a sender.
# A temporary HOME doesn't isolate launchd, systemd, notifications or the
# Keychain, so every tool they could reach must be a fake in the test's folder.

GUARDED_TOOLS="osascript notify-send curl security claude launchctl systemctl"

# guard_fakes DIR: exit 1 unless secrets use the file, every guarded tool resolves
# inside DIR, WATCHKEEPER_CLAUDE is a fake in DIR (the binary looks for claude in
# HOME and system folders before PATH), and HOME is inside DIR's parent, the
# test's temp folder (ruling R2-24).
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
}
