#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source_svg="${repo_root}/assets/CarryIcon.svg"
output="${repo_root}/target/Carry.icns"
staging="$(mktemp -d /tmp/carry-icon.XXXXXX)"
trap 'rm -rf "${staging}"' EXIT

base_png="${staging}/CarryIcon.png"
qlmanage -t -s 1024 -o "${staging}" "${source_svg}" >/dev/null 2>&1
mv "${staging}/CarryIcon.svg.png" "${base_png}"

iconset="${staging}/Carry.iconset"
mkdir -p "${iconset}" "$(dirname "${output}")"
for size in 16 32 128 256 512; do
  sips -z "${size}" "${size}" "${base_png}" --out "${iconset}/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z "${double}" "${double}" "${base_png}" --out "${iconset}/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "${iconset}" -o "${output}"
echo "Built ${output}"
