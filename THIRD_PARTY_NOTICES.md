# Third-party notices

Carry is Apache-2.0 licensed. Its terminal and native interface are built on these pinned
upstream projects:

- Ghostty terminal core — MIT License — https://github.com/ghostty-org/ghostty
- gpui-ghostty — Apache License 2.0 — https://github.com/Xuanwo/gpui-ghostty
- GPUI and its runtime support crates — Apache License 2.0 — https://github.com/zed-industries/zed
- GPUI Component — Apache License 2.0 — https://github.com/longbridge/gpui-component
- IBM Plex Sans — SIL Open Font License 1.1 — https://github.com/IBM/plex
- Lilex — SIL Open Font License 1.1 — https://github.com/mishamyrt/Lilex

The macOS SDK downloaded by the bootstrap is used as a local build input for the pinned Zig
compiler and is not redistributed in `Carry.app`.

The upstream Zed workspace is multi-licensed. Carry links only its Apache-2.0 GPUI runtime
subgraph. A small, auditable source patch replaces `sum_tree`'s GPL tracing facade with the
permissively licensed `tracing::instrument` attribute. GPL-only Zed crates are absent from
the production dependency graph.

The complete, reproducible Rust dependency inventory is recorded in `Cargo.lock` and
`crates/carry-app/Cargo.lock`. CI validates every resolved package against the repository's
license policy and rejects unknown, unlicensed, or disallowed dependencies. Packages that
offer a choice of licenses are consumed under a permissive option listed in `deny.toml`.

Carry does not modify or redistribute the downloaded macOS SDK. The SDK is used only as a
local compiler input. Upstream copyright notices remain with their respective projects.
The two UI fonts are embedded from the pinned Zed source archive; their original OFL license
texts are preserved there during the build and must accompany binary distributions.
