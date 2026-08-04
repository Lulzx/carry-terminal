use anyhow::Context;
use carry_core::{AgentEvent, Session, SessionId, WorkUnit, WorkUnitId};
use parking_lot::Mutex;
use rusqlite::{Connection, OptionalExtension, params};
use std::{path::Path, sync::Arc};

#[derive(Clone)]
pub struct Store {
    connection: Arc<Mutex<Connection>>,
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> anyhow::Result<Self> {
        let connection = Connection::open(path)?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        let store = Self {
            connection: Arc::new(Mutex::new(connection)),
        };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&self) -> anyhow::Result<()> {
        self.connection.lock().execute_batch(
            "
            CREATE TABLE IF NOT EXISTS schema_migrations (
                version INTEGER PRIMARY KEY,
                applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
            );
            CREATE TABLE IF NOT EXISTS work_units (
                id TEXT PRIMARY KEY,
                worktree_root TEXT NOT NULL,
                last_focused_at TEXT NOT NULL,
                pinned INTEGER NOT NULL DEFAULT 0,
                payload BLOB NOT NULL
            );
            CREATE TABLE IF NOT EXISTS sessions (
                id TEXT PRIMARY KEY,
                work_unit_id TEXT NOT NULL,
                state TEXT NOT NULL,
                last_state_change TEXT NOT NULL,
                payload BLOB NOT NULL,
                FOREIGN KEY(work_unit_id) REFERENCES work_units(id) ON DELETE CASCADE
            );
            CREATE INDEX IF NOT EXISTS sessions_by_work_unit ON sessions(work_unit_id);
            CREATE INDEX IF NOT EXISTS sessions_by_state ON sessions(state);
            CREATE TABLE IF NOT EXISTS agent_events (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL,
                occurred_at TEXT NOT NULL,
                payload BLOB NOT NULL,
                FOREIGN KEY(session_id) REFERENCES sessions(id) ON DELETE CASCADE
            );
            INSERT OR IGNORE INTO schema_migrations(version) VALUES (1);
            ",
        )?;
        Ok(())
    }

    pub fn save_work_unit(&self, unit: &WorkUnit) -> anyhow::Result<()> {
        let payload = rmp_serde::to_vec_named(unit)?;
        self.connection.lock().execute(
            "INSERT INTO work_units(id, worktree_root, last_focused_at, pinned, payload)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
                worktree_root=excluded.worktree_root,
                last_focused_at=excluded.last_focused_at,
                pinned=excluded.pinned,
                payload=excluded.payload",
            params![
                unit.id.to_string(),
                unit.worktree_root.to_string_lossy(),
                unit.last_focused_at.to_rfc3339(),
                unit.pinned,
                payload,
            ],
        )?;
        Ok(())
    }

    pub fn load_work_units(&self) -> anyhow::Result<Vec<WorkUnit>> {
        let connection = self.connection.lock();
        let mut statement = connection
            .prepare("SELECT payload FROM work_units ORDER BY pinned DESC, last_focused_at DESC")?;
        let rows = statement.query_map([], |row| row.get::<_, Vec<u8>>(0))?;
        rows.map(|row| {
            let payload = row?;
            rmp_serde::from_slice(&payload)
                .context("work unit payload is invalid")
                .map_err(to_sql_error)
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(Into::into)
    }

    pub fn get_work_unit(&self, id: WorkUnitId) -> anyhow::Result<Option<WorkUnit>> {
        let payload = self
            .connection
            .lock()
            .query_row(
                "SELECT payload FROM work_units WHERE id=?1",
                [id.to_string()],
                |row| row.get::<_, Vec<u8>>(0),
            )
            .optional()?;
        payload
            .map(|bytes| rmp_serde::from_slice(&bytes).context("work unit payload is invalid"))
            .transpose()
    }

    pub fn save_session(&self, session: &Session) -> anyhow::Result<()> {
        let payload = rmp_serde::to_vec_named(session)?;
        self.connection.lock().execute(
            "INSERT INTO sessions(id, work_unit_id, state, last_state_change, payload)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
                work_unit_id=excluded.work_unit_id,
                state=excluded.state,
                last_state_change=excluded.last_state_change,
                payload=excluded.payload",
            params![
                session.id.to_string(),
                session.work_unit_id.to_string(),
                format!("{:?}", session.state),
                session.last_state_change.to_rfc3339(),
                payload,
            ],
        )?;
        Ok(())
    }

    pub fn load_sessions(&self) -> anyhow::Result<Vec<Session>> {
        let connection = self.connection.lock();
        let mut statement =
            connection.prepare("SELECT payload FROM sessions ORDER BY last_state_change DESC")?;
        let rows = statement.query_map([], |row| row.get::<_, Vec<u8>>(0))?;
        rows.map(|row| {
            let payload = row?;
            rmp_serde::from_slice(&payload)
                .context("session payload is invalid")
                .map_err(to_sql_error)
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(Into::into)
    }

    pub fn get_session(&self, id: SessionId) -> anyhow::Result<Option<Session>> {
        let payload = self
            .connection
            .lock()
            .query_row(
                "SELECT payload FROM sessions WHERE id=?1",
                [id.to_string()],
                |row| row.get::<_, Vec<u8>>(0),
            )
            .optional()?;
        payload
            .map(|bytes| rmp_serde::from_slice(&bytes).context("session payload is invalid"))
            .transpose()
    }

    pub fn save_event(&self, event: &AgentEvent) -> anyhow::Result<()> {
        self.connection.lock().execute(
            "INSERT OR REPLACE INTO agent_events(id, session_id, occurred_at, payload)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                event.id.to_string(),
                event.session_id.to_string(),
                event.occurred_at.to_rfc3339(),
                rmp_serde::to_vec_named(event)?,
            ],
        )?;
        Ok(())
    }
}

fn to_sql_error(error: anyhow::Error) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        0,
        rusqlite::types::Type::Blob,
        error.into_boxed_dyn_error(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use carry_core::{LayoutNode, WorkUnitId};
    use chrono::Utc;
    use tempfile::tempdir;

    #[test]
    fn work_units_survive_reopen() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("carry.sqlite3");
        let id = WorkUnitId::new();
        let unit = WorkUnit {
            id,
            title: "terminal core".into(),
            repository_root: Some(dir.path().to_path_buf()),
            worktree_root: dir.path().to_path_buf(),
            branch: Some("main".into()),
            dirty_files: 0,
            pull_request: None,
            session_ids: Vec::new(),
            layout: LayoutNode::Empty,
            memory_refs: Vec::new(),
            last_focused_at: Utc::now(),
            pinned: true,
        };
        Store::open(&path).unwrap().save_work_unit(&unit).unwrap();
        let restored = Store::open(&path)
            .unwrap()
            .get_work_unit(id)
            .unwrap()
            .unwrap();
        assert_eq!(restored, unit);
    }
}
