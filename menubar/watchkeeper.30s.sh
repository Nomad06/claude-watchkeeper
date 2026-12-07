#!/usr/bin/env bash
# <xbar.title>Claude Watchkeeper</xbar.title>
# <xbar.desc>Watchkeeper moved to Watchkeeper.app. Run the installer again.</xbar.desc>
# <swiftbar.hideRunInTerminal>true</swiftbar.hideRunInTerminal>
# <swiftbar.hideDisablePlugin>true</swiftbar.hideDisablePlugin>
#
# Compatibility stub. Until M4 the macOS menu bar was this SwiftBar plugin; now it is
# Watchkeeper.app. The SwiftBar launcher that older installers wrote runs this file from the
# plugin source after every plugin update, so the file stays: it shows one line that says what
# this Mac needs for the app. The installer installs Watchkeeper.app and then removes the launcher.
# Shell builtins and sw_vers only: no jq, no claude, nothing read but the agent's LaunchAgent
# file, nothing written.

# The old menu's click actions (copy, pause, setup, ...) do nothing now.
if [ "$#" -gt 0 ]; then exit 0; fi

REPO="https://github.com/Nomad06/claude-watchkeeper"

major=""
if command -v sw_vers >/dev/null 2>&1; then
  major=$(sw_vers -productVersion 2>/dev/null)
  major="${major%%.*}"
fi
case "$major" in ''|*[!0-9]*) major="" ;; esac

if [ -n "$major" ] && [ "$major" -lt 13 ]; then
  line="Watchkeeper.app needs macOS 13 or later. Notifications keep working."
elif [ ! -f "$HOME/Library/LaunchAgents/io.github.nomad06.watchkeeper.plist" ]; then
  line="Watchkeeper.app needs the watchkeeper agent: run the installer again without --no-agent"
else
  line="Watchkeeper is now Watchkeeper.app: run the installer again to get it"
fi

printf '%s\n' '⚓'
printf '%s\n' '---'
printf '%s | href=%s\n' "$line" "$REPO"
