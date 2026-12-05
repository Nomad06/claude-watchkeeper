#!/usr/bin/env bash
# tests/guard.sh: the fail-closed test guard (ruling R2-1). Source it, then call
# guard_fakes before the first run that can start the agent or a sender.
# A temporary HOME doesn't isolate launchd, systemd, notifications or the
# Keychain, so every tool they could reach must be a fake in the test's folder.

GUARDED_TOOLS="osascript notify-send curl security claude launchctl systemctl"

guard_fakes() {  # guard_fakes DIR: exit 1 unless secrets use the file and every guarded tool resolves inside DIR
  local dir="${1:-}" name found
  dir="${dir%/}"
  if [ -z "$dir" ]; then
    echo "guard: no folder of fakes given" >&2
    exit 1
  fi
  if [ "${WATCHKEEPER_SECRET_BACKEND:-}" != file ]; then
    echo "guard: WATCHKEEPER_SECRET_BACKEND is not file" >&2
    exit 1
  fi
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
