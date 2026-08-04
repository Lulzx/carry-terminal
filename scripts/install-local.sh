#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
"${repo_root}/scripts/build-app.sh"

ditto "${repo_root}/target/Carry.app" "/Applications/Carry.app"
launch_agents="${HOME}/Library/LaunchAgents"
mkdir -p "${launch_agents}"
cp "/Applications/Carry.app/Contents/Resources/LaunchAgents/dev.lulzx.carry.daemon.plist" "${launch_agents}/dev.lulzx.carry.daemon.plist"
cp "/Applications/Carry.app/Contents/Resources/LaunchAgents/dev.lulzx.carry.menu.plist" "${launch_agents}/dev.lulzx.carry.menu.plist"

launchctl bootout "gui/${UID}/dev.lulzx.carry.daemon" 2>/dev/null || true
launchctl bootout "gui/${UID}/dev.lulzx.carry.menu" 2>/dev/null || true
launchctl bootstrap "gui/${UID}" "${launch_agents}/dev.lulzx.carry.daemon.plist"
launchctl bootstrap "gui/${UID}" "${launch_agents}/dev.lulzx.carry.menu.plist"
open "/Applications/Carry.app"
echo "Installed Carry.app and enabled its login helpers."
