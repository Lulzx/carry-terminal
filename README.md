<div align="center">

# Carry

### Close the window. Work carries on.

**A persistent, agent-native terminal workspace for macOS.**

Carry keeps agents, shells, servers, tests, SSH sessions, and tools running—then brings you
back to the exact work that needs you.

[![macOS 14+](https://img.shields.io/badge/macOS-14%2B-282c33?style=flat-square&logo=apple&logoColor=white)](#requirements)
[![Rust 1.92](https://img.shields.io/badge/Rust-1.92-282c33?style=flat-square&logo=rust&logoColor=white)](rust-toolchain.toml)
[![Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-282c33?style=flat-square)](LICENSE)
[![CI](https://github.com/Lulzx/carry-terminal/actions/workflows/ci.yml/badge.svg)](https://github.com/Lulzx/carry-terminal/actions/workflows/ci.yml)
[![Developer preview](https://img.shields.io/badge/status-developer_preview-74ADE8?style=flat-square&labelColor=282c33)](#project-status)

[Quick start](#quick-start) · [How it works](#how-it-works) · [Keyboard](#keyboard-first-by-default) · [Architecture](docs/architecture.md)

</div>

---

Carry is not another terminal tab bar.

It treats a **live work unit** as the primary object: a project, its worktree and branch,
the agent conversations attached to it, its terminal panes, background services, attention
state, and saved layout. The application window is only a view into that workspace. The
workspace itself belongs to `carryd` and continues running when the window disappears.

<p align="center">
  <img src="docs/assets/carry-workspace.png" width="100%" alt="Carry showing a sample session that needs approval, a focused agent terminal, and persistent utility panes">
</p>

<p align="center"><sub>Attention on the left. The active agent in the center. Persistent processes on the right.</sub></p>

## Why Carry exists

Agentic development breaks the assumptions behind ordinary terminal applications:

- work continues after you stop looking at it;
- one task may fan out into dozens of workers;
- the important event is often a question or approval, not fresh output;
- switching projects destroys context faster than it saves time;
- a laptop restart should not turn your workspace into archaeology.

Carry makes those constraints part of the interface instead of leaving them to tab titles,
notifications, and memory.

## The workspace

| Surface | What it does |
|---|---|
| **Pulse Rail** | Puts **Needs You** and **Active** ahead of project hierarchy. Existing Codex and Claude conversations appear beside managed terminals. |
| **Focus Surface** | Gives one terminal or agent TUI the room. Returning to old work shows its objective, last state, branch, and resume action. |
| **Utility Dock** | Holds servers, tests, logs, SSH, and lazygit. Panes collapse into compact live strips instead of being terminated. |
| **Attention queue** | Orders approvals and questions before failures, blocked work, and unseen completions. `⌘⇧Space` summons the next actionable session globally. |
| **Menu-bar eye** | Shows only the count of sessions requiring a human—not every completion or line of output. |
| **Work-unit index** | Groups repositories, linked worktrees, sessions, memory references, and read-only pull-request context. |

The interface follows Zed's native desktop grammar: its pinned One Dark surface and text
tokens, IBM Plex Sans and Lilex typography, 24–28px tree rows, restrained radii, and
divider-led panel hierarchy. Carry adds its own attention model on top: blue marks focus,
green means live, and amber/red are reserved for states that need intervention. There are
no decorative dashboards competing with the terminal.

## What works today

Carry is a working developer preview, not a concept mockup.

- Native GPUI application composed with [GPUI Component](https://longbridge.github.io/gpui-component/).
- Ghostty VT emulation and rendering through [`gpui-ghostty`](https://github.com/Xuanwo/gpui-ghostty).
- Daemon-owned PTYs with input, output, resize, detach, reattach, and forced stop.
- SQLite WAL persistence for work units, sessions, layouts, restart policies, and events.
- Checksum-framed, zstd-compressed terminal journals with corrupt-tail recovery.
- `never`, `resume_on_login`, and bounded-backoff `restart_on_failure` policies.
- Read-only discovery of existing Codex tasks and Claude daemon sessions.
- Read-only local Git state plus on-demand `gh` PR, check, and review context.
- Swift menu-bar helper with an attention queue and global summon shortcut.
- Login restoration through separate daemon and menu launch agents.

> [!IMPORTANT]
> Closing Carry preserves running managed processes. Rebooting cannot preserve Unix
> processes; it reconstructs the saved workspace and restarts only panes whose explicit
> policy permits it. Non-restartable panes retain their journal and show as stopped.

## Quick start

### Requirements

- macOS 14 or newer
- Xcode and Xcode Command Line Tools
- Rust 1.92
- Swift 6
- `curl` and `xz`

### Build and run without installing

From a Carry source checkout:

```sh
./scripts/bootstrap-ui-deps.sh
./scripts/build-app.sh
open target/Carry.app
```

The resulting application bundle is `target/Carry.app`. The bootstrap is deterministic: it
downloads pinned source archives, verifies hashes, and patches their manifests to share one
compatible GPUI revision. Opening the bundle starts its bundled `carryd` helper when no daemon
is already available; closing the UI leaves that helper running.

### Install for login persistence

```sh
./scripts/install-local.sh
```

This builds and copies `Carry.app` to `/Applications`, installs the per-user
`dev.lulzx.carry.daemon` and `dev.lulzx.carry.menu` launch agents, starts both helpers, and opens Carry.

To remove the login helpers:

```sh
launchctl bootout "gui/${UID}/dev.lulzx.carry.daemon" 2>/dev/null || true
launchctl bootout "gui/${UID}/dev.lulzx.carry.menu" 2>/dev/null || true
rm -f ~/Library/LaunchAgents/dev.lulzx.carry.daemon.plist
rm -f ~/Library/LaunchAgents/dev.lulzx.carry.menu.plist
```

Then move `/Applications/Carry.app` to the Trash. Runtime history remains in
`~/Library/Application Support/Carry` until you remove it deliberately.

## Keyboard-first by default

| Shortcut | Action |
|---|---|
| `⌘N` | Create a managed shell in the current work unit |
| `⌘K` | Open the project and command palette |
| `⌘⇧Space` | Summon Carry to the highest-priority attention item; repeat to cycle |
| `⌘⌥←` / `⌘⌥→` | Move to the previous / next work unit |
| `⌘⌥↓` | Move to the next attention item |
| `⌘⌥↑` | Move to the previous attention item |
| `⌘\` | Toggle the Pulse Rail |
| `⌘⌥\` | Toggle the Utility Dock |
| `⌘W` | Detach the visible surface without stopping its process |
| `⌘C` / `⌘V` / `⌘A` | Terminal copy / paste / select all |

`⌘Q` closes the workspace UI while the daemon and menu helper remain alive. Use
**Quit Completely…** from the menu-bar eye when you intend to stop everything; Carry first
lists the managed processes that will be terminated.

## How it works

```mermaid
flowchart LR
    codex["Codex tasks"] --> adapters["Provider discovery"]
    claude["Claude sessions"] --> adapters
    programs["Shells · servers · SSH · lazygit"] --> daemon
    git["Local Git · gh CLI"] --> daemon
    adapters --> daemon["carryd\nPTY owner · state · attention"]
    daemon --> store["SQLite WAL\ncompressed journals"]
    daemon <-->|"MessagePack · Unix socket"| app["Carry.app\nGPUI · Ghostty renderer"]
    daemon --> projection["Secret-free status projection"]
    projection --> menu["carry-menu\nmenu bar · global hotkey"]
```

There are three intentionally separate processes:

1. **`Carry.app`** renders the workspace and terminals. It may come and go freely.
2. **`carryd`** owns managed PTYs, process lifecycle, persistence, restart policy, and the
   attention queue.
3. **`carry-menu`** stays lightweight, reads an atomic secret-free status projection, and
   opens the application directly at a target session.

The UI and daemon communicate over a versioned, length-prefixed MessagePack protocol on a
same-user Unix socket. See the [architecture document](docs/architecture.md) for protocol,
provider, restore, and corruption-recovery details.

## Persistence contract

| Event | What Carry guarantees |
|---|---|
| Close a terminal surface | The process stays alive; reattachment replays its journal. |
| Quit the main application | `carryd` and `carry-menu` remain active. |
| UI crash | Managed PTYs continue under the daemon. |
| Corrupt final journal record | Recovery discards the incomplete tail and preserves earlier records. |
| Log out or reboot | The work-unit registry, cwd, conversation identity, terminal history, and restart policy return after login. |
| Missing cwd, binary, credentials, or host | The pane remains visible in a recoverable error state instead of disappearing. |

## Provider behavior

Carry prefers explicit provider state and safe ownership boundaries:

- **Codex:** reads `~/.codex/state_5.sqlite` through a read-only SQLite connection and can
  resume a discovered task with `codex resume <thread>`.
- **Claude:** reads the daemon roster under `~/.claude/sessions`, validates process liveness,
  and resumes with `claude --resume <session>` when a live transport cannot be attached.
- **Everything else:** reports PTY and process lifecycle. Carry never scrapes arbitrary
  terminal prose to guess whether an approval is required.

Provider parsing failures degrade to generic terminal state; they never cost you the session.

## Data and security

All runtime data lives in:

```text
~/Library/Application Support/Carry/
├── carry.sqlite3            work units, sessions, layouts, events
├── journals/               compressed PTY output journals
├── carryd.sock              mode 0600 Unix socket
└── status.json             atomic, secret-free menu projection
```

- The daemon socket is `0600` and rejects clients with a different effective UID.
- Keystrokes and process environments are never written to terminal journals.
- Journals contain PTY output and resize markers only.
- GitHub access delegates to the authenticated `gh` process; Carry never stores its token.
- Provider stores are opened read-only for discovery.
- “Quit Completely…” presents the live process list before terminating anything.

## Development

```sh
# Core model, protocol, persistence, journals, and daemon-owned PTYs
cargo test -p carry-core -p carry-daemon

# GPUI application
cargo check --manifest-path crates/carry-app/Cargo.toml

# Native menu helper
swift build --package-path native/carry-menu

# Release bundle and ad-hoc local signature
./scripts/build-app.sh

# Open the real UI with synthetic, privacy-safe sample sessions
target/Carry.app/Contents/MacOS/carry --demo

# Validate the bundle
codesign --verify --deep --strict --verbose=2 target/Carry.app

# Repository policy and dependency licenses
cargo clippy --workspace --all-targets -- -D warnings
cargo deny check
./scripts/check-licenses.sh
```

### Repository map

```text
crates/carry-core/       shared domain types and IPC protocol
crates/carry-daemon/     PTY ownership, persistence, adapters, Git context
crates/carry-app/        GPUI Component workspace and Ghostty terminal surface
native/carry-menu/        Swift menu-bar and Carbon hotkey helper
packaging/               app metadata and launch-agent templates
patches/                 small, auditable upstream compatibility patches
scripts/                 deterministic bootstrap, build, and local install
docs/architecture.md     process, provider, persistence, and reboot contracts
```

<details>
<summary><strong>Why the build uses a private SDK wrapper</strong></summary>

The terminal stack currently pins Zig 0.14.1, which cannot parse the macOS 26 SDK's text
stubs. The bootstrap downloads and SHA-256-verifies a macOS 11.3 SDK, then exposes it only
to the Zig subprocess through a narrow `xcrun` wrapper. Rust, GPUI, and the final application
continue to compile against the installed Xcode SDK.

</details>

<details>
<summary><strong>Pinned compatibility point</strong></summary>

| Dependency | Revision |
|---|---|
| Zed / GPUI | `cff3ac6f93f506330034652f0d2389591bfb45a0` |
| GPUI Component | `6cfdf7d683f83d229946e0419bae534627c6b15a` |
| gpui-ghostty | `e3025981c6211dd7db2a825dc364ffb5d342f45e` |
| Ghostty core | `6d2dd585a5d87fa745d48188dd096ca6e63014d0` |
| Zig | `0.14.1` |

</details>

## Project status

Carry is an early, usable vertical slice. The process boundary and persistence model are in
place; the next milestones deepen terminal reconstruction and agent-native state.

- [x] Persistent daemon-owned PTYs
- [x] GPUI + GPUI Component workspace
- [x] Ghostty terminal rendering
- [x] Codex and Claude session discovery
- [x] Attention menu and global summon
- [x] Git/worktree and read-only PR context
- [x] Crash-safe SQLite and terminal journals
- [ ] Canonical daemon-side VT snapshots for instant cell-state reconstruction
- [ ] Structured real-time Codex approval proxy and managed Claude hooks
- [ ] Fully persisted interactive split editing
- [ ] Automated logout/reboot and provider-version compatibility matrix
- [ ] Apple Developer ID signing and notarization

If you are experimenting with GPUI, persistent terminals, or agent orchestration, bug reports
and narrowly scoped pull requests are welcome. Please include the macOS version, Xcode
version, provider version when relevant, and a minimal reproduction.

Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request. Security issues belong
in the private process described in [SECURITY.md](SECURITY.md), not in the public issue tracker.

## Acknowledgements

Carry stands on excellent upstream work:

- [Ghostty](https://ghostty.org/) for its terminal core.
- [`gpui-ghostty`](https://github.com/Xuanwo/gpui-ghostty) for proving Ghostty rendering in GPUI.
- [GPUI](https://www.gpui.rs/) for the native GPU-accelerated application framework.
- [GPUI Component](https://longbridge.github.io/gpui-component/) for the application UI toolkit.
- [Zed](https://zed.dev/) for the One Dark visual language used by the workspace chrome.

Carry is a new GPUI frontend—not a fork or reskin of Ghostty's SwiftUI application. Ghostty
is referenced only for attribution; Carry uses original product branding. Carry is not
affiliated with or endorsed by Zed Industries.

## License

[Apache License 2.0](LICENSE). Third-party license and attribution details are recorded in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
