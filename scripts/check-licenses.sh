#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
manifests=(
  "${repo_root}/Cargo.toml"
  "${repo_root}/crates/carry-app/Cargo.toml"
)

for manifest in "${manifests[@]}"; do
  cargo metadata --locked --format-version 1 --manifest-path "${manifest}" \
    | ruby -rjson -e '
      metadata = JSON.parse(STDIN.read)
      permissive = /(?:Apache-2\.0|MIT(?:-0)?|BSD-[23]-Clause|ISC|Zlib|MPL-2\.0|BSL-1\.0|CC0-1\.0|0BSD|Unlicense|NCSA|Unicode-3\.0)/
      approved_git = [
        "https://github.com/zed-industries/font-kit",
        "https://github.com/zed-industries/scap",
        "https://github.com/zed-industries/xim-rs.git",
      ]
      failures = []
      metadata.fetch("packages").each do |package|
        license = package["license"]
        failures << "#{package["name"]}: missing license expression" unless license&.match?(permissive)
        source = package["source"]
        next unless source&.start_with?("git+")
        url = source.delete_prefix("git+").split(/[?#]/).first
        failures << "#{package["name"]}: unapproved Git source #{url}" unless approved_git.include?(url)
      end
      abort failures.sort.join("\n") unless failures.empty?
      puts "Validated #{metadata.fetch("packages").length} package license records"
    '
done
