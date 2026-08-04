#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
app_bundle="${repo_root}/target/Carry.app"

"${repo_root}/scripts/bootstrap-ui-deps.sh"
cargo build --manifest-path "${repo_root}/Cargo.toml" -p carry-daemon --release
ZIG="${repo_root}/scripts/zig-0.14-wrapper.sh" \
  cargo build --manifest-path "${repo_root}/crates/carry-app/Cargo.toml" --release
swift build --package-path "${repo_root}/native/carry-menu" -c release
"${repo_root}/scripts/build-icon.sh"

if [[ -e "${app_bundle}" ]]; then
  old_bundle_root="$(mktemp -d /tmp/carry-old-app.XXXXXX)"
  mv "${app_bundle}" "${old_bundle_root}/Carry.app"
  /usr/bin/trash "${old_bundle_root}"
fi
mkdir -p "${app_bundle}/Contents/MacOS" "${app_bundle}/Contents/Helpers" "${app_bundle}/Contents/Resources/LaunchAgents"
cp "${repo_root}/packaging/Carry.app/Contents/Info.plist" "${app_bundle}/Contents/Info.plist"
cp "${repo_root}/target/Carry.icns" "${app_bundle}/Contents/Resources/Carry.icns"
cp "${repo_root}/crates/carry-app/target/release/carry" "${app_bundle}/Contents/MacOS/carry"
cp "${repo_root}/target/release/carryd" "${app_bundle}/Contents/Helpers/carryd"
cp "${repo_root}/native/carry-menu/.build/release/carry-menu" "${app_bundle}/Contents/Helpers/carry-menu"
cp "${repo_root}/packaging/dev.lulzx.carry.daemon.plist" "${app_bundle}/Contents/Resources/LaunchAgents/dev.lulzx.carry.daemon.plist"
cp "${repo_root}/packaging/dev.lulzx.carry.menu.plist" "${app_bundle}/Contents/Resources/LaunchAgents/dev.lulzx.carry.menu.plist"
cp "${repo_root}/THIRD_PARTY_NOTICES.md" "${app_bundle}/Contents/Resources/THIRD_PARTY_NOTICES.md"
mkdir -p "${app_bundle}/Contents/Resources/Licenses"
cp "${repo_root}/.context/vendor/zed/assets/fonts/ibm-plex-sans/license.txt" \
  "${app_bundle}/Contents/Resources/Licenses/IBM-Plex-Sans.txt"
cp "${repo_root}/.context/vendor/zed/assets/fonts/lilex/OFL.txt" \
  "${app_bundle}/Contents/Resources/Licenses/Lilex.txt"

plutil -lint "${app_bundle}/Contents/Info.plist" >/dev/null
signing_identity="${CARRY_SIGNING_IDENTITY:--}"
codesign --force --deep --sign "${signing_identity}" "${app_bundle}"
echo "Built ${app_bundle}"
