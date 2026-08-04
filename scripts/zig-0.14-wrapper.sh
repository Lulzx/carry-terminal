#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export SDKROOT="${repo_root}/.context/sdk/MacOSX11.3.sdk"
export MACOSX_DEPLOYMENT_TARGET="11.0"
export PATH="${repo_root}/scripts/tool-wrapper:${PATH}"
exec "${repo_root}/.context/zig/zig" "$@"
