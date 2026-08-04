# Carry architecture

## Process ownership

```text
Carry.app (GPUI + GPUI Component + Ghostty renderer)
       │ versioned MessagePack / Unix socket
       ▼
carryd (PTY owner, session state, attention, persistence, Git context)
       │
       ├── SQLite WAL
       ├── compressed terminal journals
       └── managed child process trees

carry-menu (MenuBarExtra + Carbon global hotkey)
       └── reads the daemon's atomic, secret-free attention projection
```

`⌘Q` ends only `Carry.app`. `carryd` and `carry-menu` remain login-managed processes. The
menu's “Quit Completely…” action lists live managed processes before stopping the UI,
daemon, and helper.

## Reboot contract

A reboot cannot retain Unix processes. On login, launchd restores `carryd`, which loads the
work-unit tree, session metadata, collapsed/layout state, cwd, conversation identity, and
terminal journal. Only sessions marked `resume_on_login` restart automatically. A failed
restart becomes visible and actionable; missing cwd or executable state is retained instead
of silently discarded.

## Persistence

The SQLite store uses WAL, foreign keys, and explicit schema migrations. Work-unit and
session payloads are MessagePack, while query-critical identity/state columns remain
indexed. Terminal journals are append-only:

```text
CARRYJ01 | compressed_length:u32 | crc32:u32 | zstd(messagepack(record)) | ...
```

Recovery stops at an incomplete or checksum-invalid tail, preserving every prior record.
Carry does not journal keystrokes.

## Attention semantics

Priority is deterministic:

1. approval or question;
2. failed/restarting;
3. blocked/disconnected;
4. completed-unseen.

Ties use longest waiting time, then most recently focused work unit. The menu-bar eye count
includes only approval/question states; failures and completions remain in its menu without
inflating the actionable badge.

## Provider boundary

- Codex discovery reads `~/.codex/state_5.sqlite` with a read-only SQLite connection. Resume
  uses `codex resume <thread>`; managed remote sessions can evolve toward an app-server proxy.
- Claude discovery reads the daemon roster under `~/.claude/sessions`. It verifies PID
  liveness but never steals another TUI's transport; fallback resume is
  `claude --resume <session>`.
- Generic programs expose only explicit PTY/process lifecycle. Carry does not scrape arbitrary
  terminal text to guess approvals.

## Upstream compatibility

GPUI Component and gpui-ghostty are pinned at their shared GPUI revision. The dependency
bootstrap downloads source archives instead of full Git histories, applies two tiny local-path
manifest patches, and verifies Zig/SDK hashes. This makes the terminal/UI compatibility point
repeatable and keeps all upstream code outside the project source tree.
