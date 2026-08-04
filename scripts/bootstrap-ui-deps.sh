#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
vendor_root="${repo_root}/.context/vendor"
mkdir -p "${vendor_root}"

download_archive() {
  local name="$1"
  local url="$2"
  local expected_sha="$3"
  local destination="${vendor_root}/${name}"
  if [[ -f "${destination}/.carry-ready" ]]; then
    return
  fi
  local staging
  staging="$(mktemp -d "${vendor_root}/.${name}.XXXXXX")"
  local archive="${staging}/${name}.tar.gz"
  curl --fail --location --silent --show-error "${url}" --output "${archive}"
  echo "${expected_sha}  ${archive}" | shasum -a 256 --check
  tar -xzf "${archive}" -C "${staging}" --strip-components=1
  rm "${archive}"
  touch "${staging}/.carry-ready"
  if [[ -e "${destination}" ]]; then
    echo "Refusing to replace incomplete dependency: ${destination}" >&2
    exit 1
  fi
  mv "${staging}" "${destination}"
}

download_archive \
  "zed" \
  "https://github.com/zed-industries/zed/archive/cff3ac6f93f506330034652f0d2389591bfb45a0.tar.gz" \
  "48deb7585eed56e248a0e238a62f577b76e3e21bec9328aaf635bb5823dd91d4"
download_archive \
  "gpui-component" \
  "https://github.com/longbridge/gpui-component/archive/6cfdf7d683f83d229946e0419bae534627c6b15a.tar.gz" \
  "f183157420b1f095e2ed6bb8a881f10122cd28a9e65e604cec5c83363df3a25d"
download_archive \
  "gpui-ghostty" \
  "https://github.com/Xuanwo/gpui-ghostty/archive/e3025981c6211dd7db2a825dc364ffb5d342f45e.tar.gz" \
  "b407ceefd5d0467ece482c031326dd4aec55bbff60a062b93b2553bdf2b045e0"

if [[ ! -f "${vendor_root}/zed/.carry-apache-runtime" ]]; then
  patch --dry-run --silent --directory "${vendor_root}/zed" --strip=1 \
    < "${repo_root}/patches/zed-apache-runtime.patch"
  patch --directory "${vendor_root}/zed" --strip=1 \
    < "${repo_root}/patches/zed-apache-runtime.patch"
  touch "${vendor_root}/zed/.carry-apache-runtime"
fi

if [[ ! -f "${vendor_root}/gpui-component/.carry-local-paths" ]]; then
  patch --dry-run --silent --directory "${vendor_root}/gpui-component" --strip=1 \
    < "${repo_root}/patches/gpui-component-local.patch"
  patch --directory "${vendor_root}/gpui-component" --strip=1 \
    < "${repo_root}/patches/gpui-component-local.patch"
  touch "${vendor_root}/gpui-component/.carry-local-paths"
fi
if [[ ! -f "${vendor_root}/gpui-ghostty/.carry-local-paths" ]]; then
  patch --dry-run --silent --directory "${vendor_root}/gpui-ghostty" --strip=1 \
    < "${repo_root}/patches/gpui-ghostty-local.patch"
  patch --directory "${vendor_root}/gpui-ghostty" --strip=1 \
    < "${repo_root}/patches/gpui-ghostty-local.patch"
  touch "${vendor_root}/gpui-ghostty/.carry-local-paths"
fi

ghostty_destination="${vendor_root}/gpui-ghostty/vendor/ghostty"
if [[ ! -f "${ghostty_destination}/.carry-ready" ]]; then
  if [[ -e "${ghostty_destination}" ]]; then
    rmdir "${ghostty_destination}" 2>/dev/null || {
      echo "Refusing to replace incomplete Ghostty dependency: ${ghostty_destination}" >&2
      exit 1
    }
  fi
  ghostty_staging="$(mktemp -d "${vendor_root}/.ghostty.XXXXXX")"
  ghostty_archive="${ghostty_staging}/ghostty.tar.gz"
  curl --fail --location --silent --show-error \
    "https://github.com/ghostty-org/ghostty/archive/6d2dd585a5d87fa745d48188dd096ca6e63014d0.tar.gz" \
    --output "${ghostty_archive}"
  echo "684c62a62ee4e90d4238be4c8e039751b57ffa5ddb34c8990104761c0918916c  ${ghostty_archive}" \
    | shasum -a 256 --check
  tar -xzf "${ghostty_archive}" -C "${ghostty_staging}" --strip-components=1
  rm "${ghostty_archive}"
  touch "${ghostty_staging}/.carry-ready"
  mv "${ghostty_staging}" "${ghostty_destination}"
fi

zig_root="${repo_root}/.context/zig/0.14.1"
if [[ ! -x "${zig_root}/zig" ]]; then
  case "$(uname -m)" in
    arm64)
      zig_archive="zig-aarch64-macos-0.14.1.tar.xz"
      zig_sha="39f3dc5e79c22088ce878edc821dedb4ca5a1cd9f5ef915e9b3cc3053e8faefa"
      ;;
    x86_64)
      zig_archive="zig-x86_64-macos-0.14.1.tar.xz"
      zig_sha="b0f8bdfb9035783db58dd6c19d7dea89892acc3814421853e5752fe4573e5f43"
      ;;
    *)
      echo "Unsupported architecture: $(uname -m)" >&2
      exit 1
      ;;
  esac
  zig_staging="$(mktemp -d "${repo_root}/.context/zig.XXXXXX")"
  zig_download="${zig_staging}/${zig_archive}"
  curl --fail --location --silent --show-error \
    "https://ziglang.org/download/0.14.1/${zig_archive}" \
    --output "${zig_download}"
  echo "${zig_sha}  ${zig_download}" | shasum -a 256 --check
  mkdir -p "${zig_root}"
  tar -xJf "${zig_download}" -C "${zig_root}" --strip-components=1
fi

mkdir -p "${repo_root}/.context/zig"
ln -sfn "${zig_root}/zig" "${repo_root}/.context/zig/zig"

sdk_root="${repo_root}/.context/sdk/MacOSX11.3.sdk"
if [[ ! -d "${sdk_root}/usr" ]]; then
  sdk_staging="$(mktemp -d "${repo_root}/.context/sdk.XXXXXX")"
  sdk_download="${sdk_staging}/MacOSX11.3.sdk.tar.xz"
  curl --fail --location --silent --show-error \
    "https://github.com/phracker/MacOSX-SDKs/releases/download/11.3/MacOSX11.3.sdk.tar.xz" \
    --output "${sdk_download}"
  echo "cd4f08a75577145b8f05245a2975f7c81401d75e9535dcffbb879ee1deefcbf4  ${sdk_download}" \
    | shasum -a 256 --check
  mkdir -p "${repo_root}/.context/sdk"
  tar -xJf "${sdk_download}" -C "${repo_root}/.context/sdk"
fi
echo "Carry UI dependencies are ready."
