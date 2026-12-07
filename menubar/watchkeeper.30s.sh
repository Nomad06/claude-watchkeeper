#!/usr/bin/env bash
# <xbar.title>Claude Watchkeeper</xbar.title>
# <xbar.desc>Watchkeeper moved to Watchkeeper.app. Run the installer again.</xbar.desc>
# <swiftbar.hideRunInTerminal>true</swiftbar.hideRunInTerminal>
# <swiftbar.hideDisablePlugin>true</swiftbar.hideDisablePlugin>
#
# Compatibility stub. Until M4 the macOS menu bar was this SwiftBar plugin; now it is
# Watchkeeper.app. The SwiftBar launcher that older installers wrote runs this file from the
# plugin source after every plugin update, so the file stays: it shows one line that points
# to the installer, which installs Watchkeeper.app and then removes the launcher.
# Shell builtins only: no jq, no claude, nothing read or written.

# The old menu's click actions (copy, pause, setup, ...) do nothing now.
if [ "$#" -gt 0 ]; then exit 0; fi

printf '%s\n' '⚓'
printf '%s\n' '---'
printf '%s\n' 'Watchkeeper is now Watchkeeper.app: run the installer again | href=https://github.com/Nomad06/claude-watchkeeper'
