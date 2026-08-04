use anyhow::Context;
use carry_core::{AdapterCapabilities, DiscoveredConversation, Provider, SessionState};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub trait AgentAdapter: Send + Sync {
    fn provider(&self) -> Provider;
    fn capabilities(&self) -> AdapterCapabilities;
    fn discover(&self) -> anyhow::Result<Vec<DiscoveredConversation>>;
}

pub struct CodexAdapter {
    database: PathBuf,
}

impl CodexAdapter {
    pub fn from_home(home: &Path) -> Self {
        Self {
            database: home.join(".codex/state_5.sqlite"),
        }
    }
}

impl AgentAdapter for CodexAdapter {
    fn provider(&self) -> Provider {
        Provider::Codex
    }

    fn capabilities(&self) -> AdapterCapabilities {
        AdapterCapabilities::DISCOVER
            | AdapterCapabilities::LAUNCH
            | AdapterCapabilities::RESUME
            | AdapterCapabilities::STRUCTURED_EVENTS
            | AdapterCapabilities::APPROVALS
            | AdapterCapabilities::INTERRUPT
    }

    fn discover(&self) -> anyhow::Result<Vec<DiscoveredConversation>> {
        if !self.database.exists() {
            return Ok(Vec::new());
        }
        let connection = Connection::open_with_flags(
            &self.database,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        let mut statement = connection.prepare(
            "SELECT id, COALESCE(NULLIF(name, ''), NULLIF(title, ''), NULLIF(preview, ''), 'Untitled task'),
                    cwd, COALESCE(updated_at_ms, updated_at * 1000)
             FROM threads WHERE archived=0 ORDER BY recency_at_ms DESC LIMIT 1000",
        )?;
        let rows = statement.query_map([], |row| {
            let id: String = row.get(0)?;
            let title: String = row.get(1)?;
            let cwd: String = row.get(2)?;
            let updated_ms: i64 = row.get(3)?;
            Ok(DiscoveredConversation {
                provider: Provider::Codex,
                conversation_id: id.clone(),
                title,
                cwd: PathBuf::from(cwd),
                updated_at: DateTime::from_timestamp_millis(updated_ms)
                    .unwrap_or(DateTime::<Utc>::UNIX_EPOCH),
                live_state: None,
                safe_live_attach: false,
                resume_command: vec!["codex".into(), "resume".into(), id],
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }
}

pub struct ClaudeAdapter {
    sessions_dir: PathBuf,
}

impl ClaudeAdapter {
    pub fn from_home(home: &Path) -> Self {
        Self {
            sessions_dir: home.join(".claude/sessions"),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeSessionRecord {
    session_id: String,
    cwd: PathBuf,
    name: Option<String>,
    status: Option<String>,
    updated_at: Option<i64>,
    pid: Option<u32>,
}

impl AgentAdapter for ClaudeAdapter {
    fn provider(&self) -> Provider {
        Provider::Claude
    }

    fn capabilities(&self) -> AdapterCapabilities {
        AdapterCapabilities::DISCOVER
            | AdapterCapabilities::LAUNCH
            | AdapterCapabilities::RESUME
            | AdapterCapabilities::STRUCTURED_EVENTS
            | AdapterCapabilities::APPROVALS
            | AdapterCapabilities::INTERRUPT
    }

    fn discover(&self) -> anyhow::Result<Vec<DiscoveredConversation>> {
        if !self.sessions_dir.exists() {
            return Ok(Vec::new());
        }
        let mut conversations = Vec::new();
        for entry in fs::read_dir(&self.sessions_dir)? {
            let path = entry?.path();
            if path.extension().and_then(|value| value.to_str()) != Some("json") {
                continue;
            }
            let Ok(record) = fs::read_to_string(&path).and_then(|json| {
                serde_json::from_str::<ClaudeSessionRecord>(&json).map_err(std::io::Error::other)
            }) else {
                continue;
            };
            let live = record.pid.is_some_and(process_is_alive);
            let live_state = live.then_some(match record.status.as_deref() {
                Some("busy") => SessionState::Running,
                Some("waiting") | Some("input") => SessionState::WaitingInput,
                Some("idle") | Some("shell") => SessionState::Idle,
                _ => SessionState::Running,
            });
            let updated_at = record
                .updated_at
                .and_then(DateTime::from_timestamp_millis)
                .or_else(|| {
                    path.metadata()
                        .ok()?
                        .modified()
                        .ok()
                        .map(DateTime::<Utc>::from)
                })
                .unwrap_or(DateTime::<Utc>::UNIX_EPOCH);
            conversations.push(DiscoveredConversation {
                provider: Provider::Claude,
                conversation_id: record.session_id.clone(),
                title: record.name.unwrap_or_else(|| "Claude session".into()),
                cwd: record.cwd,
                updated_at,
                live_state,
                // Discovery proves liveness, but Carry does not steal another TUI's transport.
                safe_live_attach: false,
                resume_command: vec!["claude".into(), "--resume".into(), record.session_id],
            });
        }
        conversations.sort_by_key(|item| std::cmp::Reverse(item.updated_at));
        Ok(conversations)
    }
}

pub fn discover_all(home: &Path) -> anyhow::Result<Vec<DiscoveredConversation>> {
    let adapters: [&dyn AgentAdapter; 2] = [
        &CodexAdapter::from_home(home),
        &ClaudeAdapter::from_home(home),
    ];
    let mut all = Vec::new();
    for adapter in adapters {
        all.extend(
            adapter
                .discover()
                .with_context(|| format!("discover {:?} conversations", adapter.provider()))?,
        );
    }
    all.sort_by_key(|item| std::cmp::Reverse(item.updated_at));
    Ok(all)
}

fn process_is_alive(pid: u32) -> bool {
    unsafe { libc::kill(pid as i32, 0) == 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;
    use tempfile::tempdir;

    #[test]
    fn discovers_codex_threads_read_only() {
        let home = tempdir().unwrap();
        let codex = home.path().join(".codex");
        fs::create_dir_all(&codex).unwrap();
        let database = codex.join("state_5.sqlite");
        let connection = Connection::open(database).unwrap();
        connection.execute_batch("CREATE TABLE threads(id TEXT, name TEXT, title TEXT, preview TEXT, cwd TEXT, updated_at_ms INTEGER, updated_at INTEGER, archived INTEGER, recency_at_ms INTEGER);").unwrap();
        connection.execute("INSERT INTO threads VALUES (?1, '', 'Fix terminal', '', '/tmp/project', 1000, 1, 0, 1000)", params!["thread-1"]).unwrap();
        drop(connection);
        let found = CodexAdapter::from_home(home.path()).discover().unwrap();
        assert_eq!(found[0].conversation_id, "thread-1");
        assert_eq!(found[0].resume_command, ["codex", "resume", "thread-1"]);
    }
}
