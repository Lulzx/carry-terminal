use crate::{
    adapters::{AgentAdapter, ClaudeAdapter, discover_all},
    journal::{JournalRecord, TerminalJournal},
    pty::{PtyEvent, PtySession},
    store::Store,
};
use anyhow::Context;
use carry_core::{
    AttentionItem, ClientMessage, Envelope, LaunchRequest, ProcessIdentity, RestartPolicy,
    ServerMessage, Session, SessionId, SessionState, WorkUnit, WorkUnitId,
};
use chrono::Utc;
use parking_lot::{Mutex, RwLock};
use serde::Serialize;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::sync::{broadcast, mpsc};

pub struct DaemonState {
    store: Store,
    journal_dir: PathBuf,
    status_path: PathBuf,
    work_units: Arc<RwLock<HashMap<WorkUnitId, WorkUnit>>>,
    sessions: Arc<RwLock<HashMap<SessionId, Session>>>,
    ptys: Arc<RwLock<HashMap<SessionId, Arc<PtySession>>>>,
    journals: Arc<Mutex<HashMap<SessionId, TerminalJournal>>>,
    restart_attempts: Arc<Mutex<HashMap<SessionId, u16>>>,
    events: broadcast::Sender<Envelope<ServerMessage>>,
    sequence: Arc<AtomicU64>,
    pty_events: mpsc::UnboundedSender<PtyEvent>,
}

impl DaemonState {
    pub fn new(store: Store, journal_dir: PathBuf) -> anyhow::Result<Self> {
        let work_units = store
            .load_work_units()?
            .into_iter()
            .map(|unit| (unit.id, unit))
            .collect();
        let sessions = store
            .load_sessions()?
            .into_iter()
            .map(|session| (session.id, session))
            .collect();
        std::fs::create_dir_all(&journal_dir)?;
        let (events, _) = broadcast::channel(4096);
        let (pty_events, receiver) = mpsc::unbounded_channel();
        let status_path = journal_dir
            .parent()
            .unwrap_or(&journal_dir)
            .join("status.json");
        let state = Self {
            store,
            journal_dir,
            status_path,
            work_units: Arc::new(RwLock::new(work_units)),
            sessions: Arc::new(RwLock::new(sessions)),
            ptys: Arc::new(RwLock::new(HashMap::new())),
            journals: Arc::new(Mutex::new(HashMap::new())),
            restart_attempts: Arc::new(Mutex::new(HashMap::new())),
            events,
            sequence: Arc::new(AtomicU64::new(1)),
            pty_events,
        };
        state.import_discovered_conversations();
        state.write_status_projection();
        state.start_pty_event_loop(receiver);
        Ok(state)
    }

    fn start_pty_event_loop(&self, mut receiver: mpsc::UnboundedReceiver<PtyEvent>) {
        let sessions = self.sessions.clone();
        let work_units = self.work_units.clone();
        let ptys = self.ptys.clone();
        let journals = self.journals.clone();
        let store = self.store.clone();
        let events = self.events.clone();
        let sequence = self.sequence.clone();
        let status_path = self.status_path.clone();
        let restart_attempts = self.restart_attempts.clone();
        let pty_events = self.pty_events.clone();
        tokio::spawn(async move {
            while let Some(event) = receiver.recv().await {
                match event {
                    PtyEvent::Output { session_id, bytes } => {
                        let seq = sequence.fetch_add(1, Ordering::Relaxed);
                        if let Some(journal) = journals.lock().get_mut(&session_id) {
                            let _ = journal.append(&JournalRecord::Output {
                                sequence: seq,
                                bytes: bytes.clone(),
                            });
                        }
                        let _ = events.send(Envelope::new(
                            seq,
                            ServerMessage::TerminalOutput {
                                session_id,
                                sequence: seq,
                                bytes,
                            },
                        ));
                    }
                    PtyEvent::Exited {
                        session_id,
                        success,
                    } => {
                        ptys.write().remove(&session_id);
                        let mut restart = None;
                        if let Some(session) = sessions.write().get_mut(&session_id) {
                            if !success
                                && let RestartPolicy::RestartOnFailure {
                                    max_attempts,
                                    backoff_ms,
                                } = session.restart_policy
                            {
                                let mut attempts = restart_attempts.lock();
                                let attempt = attempts.entry(session_id).or_insert(0);
                                if *attempt < max_attempts {
                                    *attempt += 1;
                                    session.state = SessionState::Restarting;
                                    restart = Some((
                                        backoff_ms.saturating_mul(u64::from(*attempt)),
                                        LaunchRequest {
                                            work_unit_id: session.work_unit_id,
                                            label: session.label.clone(),
                                            command: session.command.clone(),
                                            cwd: session.cwd.clone(),
                                            provider: session.provider.clone(),
                                            restart_policy: session.restart_policy.clone(),
                                            visibility: session.visibility,
                                        },
                                    ));
                                } else {
                                    session.state = SessionState::Failed;
                                }
                            } else {
                                session.state = if success {
                                    SessionState::CompletedUnseen
                                } else {
                                    SessionState::Failed
                                };
                            }
                            session.process = None;
                            session.last_state_change = Utc::now();
                            let _ = store.save_session(session);
                            let seq = sequence.fetch_add(1, Ordering::Relaxed);
                            let _ = events.send(Envelope::new(
                                seq,
                                ServerMessage::SessionChanged(session.clone()),
                            ));
                        }
                        write_status_projection(&status_path, &sessions.read(), &work_units.read());
                        if let Some((delay_ms, request)) = restart {
                            let sessions = sessions.clone();
                            let ptys = ptys.clone();
                            let store = store.clone();
                            let events = events.clone();
                            let sequence = sequence.clone();
                            let pty_events = pty_events.clone();
                            let status_path = status_path.clone();
                            let work_units = work_units.clone();
                            tokio::spawn(async move {
                                tokio::time::sleep(std::time::Duration::from_millis(delay_ms))
                                    .await;
                                let result = PtySession::spawn(session_id, &request, pty_events);
                                let mut changed = None;
                                if let Some(session) = sessions.write().get_mut(&session_id) {
                                    match result {
                                        Ok(pty) => {
                                            session.process =
                                                pty.pid().map(|pid| ProcessIdentity {
                                                    pid,
                                                    started_at: Utc::now(),
                                                    executable: PathBuf::from(
                                                        request
                                                            .command
                                                            .first()
                                                            .cloned()
                                                            .unwrap_or_default(),
                                                    ),
                                                });
                                            session.state = SessionState::Running;
                                            ptys.write().insert(session_id, pty.clone());
                                            pty.start_reading();
                                        }
                                        Err(error) => {
                                            session.state = SessionState::Failed;
                                            session.last_summary =
                                                Some(format!("Restart failed: {error}"));
                                        }
                                    }
                                    session.last_state_change = Utc::now();
                                    let _ = store.save_session(session);
                                    changed = Some(session.clone());
                                }
                                if let Some(session) = changed {
                                    let seq = sequence.fetch_add(1, Ordering::Relaxed);
                                    let _ = events.send(Envelope::new(
                                        seq,
                                        ServerMessage::SessionChanged(session),
                                    ));
                                }
                                write_status_projection(
                                    &status_path,
                                    &sessions.read(),
                                    &work_units.read(),
                                );
                            });
                        }
                    }
                    PtyEvent::ReadFailed {
                        session_id,
                        message,
                    } => {
                        tracing::warn!(%session_id, %message, "PTY reader failed");
                    }
                }
            }
        });
    }

    pub async fn restore_after_login(&self) -> anyhow::Result<()> {
        let resumable: Vec<_> = self
            .sessions
            .read()
            .values()
            .filter(|session| matches!(session.restart_policy, RestartPolicy::ResumeOnLogin))
            .filter(|session| !session.command.is_empty() && session.cwd.exists())
            .cloned()
            .collect();
        for old in resumable {
            let request = LaunchRequest {
                work_unit_id: old.work_unit_id,
                label: old.label,
                command: old.command,
                cwd: old.cwd,
                provider: old.provider,
                restart_policy: old.restart_policy,
                visibility: old.visibility,
            };
            if let Err(error) = self.launch_with_id(old.id, request).await {
                tracing::warn!(session_id=%old.id, %error, "unable to resume session after login");
            }
        }
        Ok(())
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Envelope<ServerMessage>> {
        self.events.subscribe()
    }

    pub fn merge_work_units(&self, discovered: Vec<WorkUnit>) {
        let mut units = self.work_units.write();
        for unit in discovered {
            if units.contains_key(&unit.id) {
                continue;
            }
            let _ = self.store.save_work_unit(&unit);
            units.insert(unit.id, unit.clone());
            let seq = self.next_sequence();
            let _ = self
                .events
                .send(Envelope::new(seq, ServerMessage::WorkUnitChanged(unit)));
        }
        drop(units);
        self.import_discovered_conversations();
        self.write_status_projection();
    }

    pub fn workspace_snapshot(&self) -> ServerMessage {
        ServerMessage::WorkspaceSnapshot {
            work_units: self.work_units.read().values().cloned().collect(),
            sessions: self.sessions.read().values().cloned().collect(),
        }
    }

    pub async fn handle(&self, message: ClientMessage) -> ServerMessage {
        match self.try_handle(message).await {
            Ok(message) => message,
            Err(error) => ServerMessage::Error {
                code: "request_failed".into(),
                message: error.to_string(),
                recoverable: true,
            },
        }
    }

    async fn try_handle(&self, message: ClientMessage) -> anyhow::Result<ServerMessage> {
        match message {
            ClientMessage::Hello { .. } => Ok(ServerMessage::Hello {
                daemon_version: env!("CARGO_PKG_VERSION").into(),
                protocol_version: carry_core::PROTOCOL_VERSION,
            }),
            ClientMessage::ListWorkspace => {
                self.refresh_claude_states();
                Ok(self.workspace_snapshot())
            }
            ClientMessage::Launch(request) => {
                self.launch_with_id(SessionId::new(), request).await?;
                Ok(ServerMessage::Ack)
            }
            ClientMessage::Input { session_id, bytes } => {
                self.ptys
                    .read()
                    .get(&session_id)
                    .context("session is not running")?
                    .write(&bytes)?;
                Ok(ServerMessage::Ack)
            }
            ClientMessage::Resize {
                session_id,
                rows,
                cols,
            } => {
                self.ptys
                    .read()
                    .get(&session_id)
                    .context("session is not running")?
                    .resize(rows, cols)?;
                let seq = self.next_sequence();
                if let Some(journal) = self.journals.lock().get_mut(&session_id) {
                    journal.append(&JournalRecord::Resize {
                        sequence: seq,
                        rows,
                        cols,
                    })?;
                }
                Ok(ServerMessage::Ack)
            }
            ClientMessage::Detach { .. } => Ok(ServerMessage::Ack),
            ClientMessage::Attach { session_id } => {
                let records = self.replay(session_id)?;
                let bytes = records
                    .into_iter()
                    .filter_map(|record| match record {
                        JournalRecord::Output { bytes, .. } => Some(bytes),
                        _ => None,
                    })
                    .flatten()
                    .collect();
                Ok(ServerMessage::TerminalOutput {
                    session_id,
                    sequence: self.next_sequence(),
                    bytes,
                })
            }
            ClientMessage::Stop { session_id, .. } => {
                self.ptys
                    .read()
                    .get(&session_id)
                    .context("session is not running")?
                    .stop()?;
                Ok(ServerMessage::Ack)
            }
            ClientMessage::MarkSeen { session_id } => {
                self.update_state(session_id, SessionState::Idle)?;
                Ok(ServerMessage::Ack)
            }
            ClientMessage::Focus {
                work_unit_id,
                session_id: _,
            } => {
                let mut units = self.work_units.write();
                let unit = units.get_mut(&work_unit_id).context("unknown work unit")?;
                unit.last_focused_at = Utc::now();
                self.store.save_work_unit(unit)?;
                Ok(ServerMessage::Ack)
            }
            ClientMessage::RefreshGitContext { work_unit_id } => {
                let changed = {
                    let mut units = self.work_units.write();
                    let unit = units.get_mut(&work_unit_id).context("unknown work unit")?;
                    crate::index::refresh_git_context(unit);
                    self.store.save_work_unit(unit)?;
                    unit.clone()
                };
                let seq = self.next_sequence();
                let _ = self.events.send(Envelope::new(
                    seq,
                    ServerMessage::WorkUnitChanged(changed.clone()),
                ));
                Ok(ServerMessage::WorkUnitChanged(changed))
            }
            ClientMessage::UpdateLayout {
                work_unit_id,
                layout,
            } => {
                let mut units = self.work_units.write();
                let unit = units.get_mut(&work_unit_id).context("unknown work unit")?;
                unit.layout = layout;
                self.store.save_work_unit(unit)?;
                Ok(ServerMessage::Ack)
            }
            ClientMessage::NextAttention { after } => Ok(ServerMessage::AttentionTarget {
                session_id: self.next_attention(after),
            }),
            ClientMessage::Ping => Ok(ServerMessage::Pong),
        }
    }

    async fn launch_with_id(
        &self,
        session_id: SessionId,
        request: LaunchRequest,
    ) -> anyhow::Result<()> {
        let work_unit = self
            .work_units
            .read()
            .get(&request.work_unit_id)
            .cloned()
            .context("unknown work unit")?;
        if !request.cwd.exists() {
            anyhow::bail!(
                "working directory does not exist: {}",
                request.cwd.display()
            );
        }
        let mut session = Session {
            id: session_id,
            work_unit_id: request.work_unit_id,
            parent_session_id: None,
            provider: request.provider.clone(),
            label: request.label.clone(),
            command: request.command.clone(),
            profile: None,
            cwd: request.cwd.clone(),
            process: None,
            conversation_id: None,
            terminal_id: carry_core::PaneId::new(),
            restart_policy: request.restart_policy.clone(),
            state: SessionState::Starting,
            visibility: request.visibility,
            last_summary: Some(format!("Running in {}", work_unit.title)),
            last_state_change: Utc::now(),
        };
        self.store.save_session(&session)?;
        self.journals.lock().insert(
            session_id,
            TerminalJournal::open(self.journal_path(session_id))?,
        );
        self.sessions.write().insert(session_id, session.clone());
        let pty = match PtySession::spawn(session_id, &request, self.pty_events.clone()) {
            Ok(pty) => pty,
            Err(error) => {
                session.state = SessionState::Failed;
                session.last_summary = Some(format!("Launch failed: {error}"));
                session.last_state_change = Utc::now();
                self.sessions.write().insert(session_id, session.clone());
                self.store.save_session(&session)?;
                self.write_status_projection();
                return Err(error);
            }
        };
        session.process = pty.pid().map(|pid| ProcessIdentity {
            pid,
            started_at: Utc::now(),
            executable: PathBuf::from(request.command.first().cloned().unwrap_or_default()),
        });
        session.state = SessionState::Running;
        session.last_state_change = Utc::now();
        self.store.save_session(&session)?;
        self.sessions.write().insert(session_id, session.clone());
        self.ptys.write().insert(session_id, pty.clone());
        pty.start_reading();
        let seq = self.next_sequence();
        let _ = self
            .events
            .send(Envelope::new(seq, ServerMessage::SessionChanged(session)));
        self.write_status_projection();
        Ok(())
    }

    fn update_state(&self, session_id: SessionId, state: SessionState) -> anyhow::Result<()> {
        let mut sessions = self.sessions.write();
        let session = sessions.get_mut(&session_id).context("unknown session")?;
        session.state = state;
        session.last_state_change = Utc::now();
        self.store.save_session(session)?;
        drop(sessions);
        self.write_status_projection();
        Ok(())
    }

    fn next_attention(&self, after: Option<SessionId>) -> Option<SessionId> {
        let units = self.work_units.read();
        let mut queue: Vec<_> = self
            .sessions
            .read()
            .values()
            .filter_map(|session| {
                session.state.attention_priority()?;
                let unit = units.get(&session.work_unit_id)?;
                Some(AttentionItem {
                    session_id: session.id,
                    work_unit_id: session.work_unit_id,
                    state: session.state,
                    waiting_since: session.last_state_change,
                    last_focused_at: unit.last_focused_at,
                })
            })
            .collect();
        queue.sort();
        if queue.is_empty() {
            return None;
        }
        let index = after
            .and_then(|id| queue.iter().position(|item| item.session_id == id))
            .map(|index| (index + 1) % queue.len())
            .unwrap_or(0);
        Some(queue[index].session_id)
    }

    fn replay(&self, session_id: SessionId) -> anyhow::Result<Vec<JournalRecord>> {
        let path = self.journal_path(session_id);
        if !path.exists() {
            return Ok(Vec::new());
        }
        TerminalJournal::recover(path)
    }

    fn journal_path(&self, session_id: SessionId) -> PathBuf {
        self.journal_dir.join(format!("{session_id}.journal"))
    }

    fn next_sequence(&self) -> u64 {
        self.sequence.fetch_add(1, Ordering::Relaxed)
    }

    fn import_discovered_conversations(&self) {
        let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
            return;
        };
        let discovered = match discover_all(&home) {
            Ok(discovered) => discovered,
            Err(error) => {
                tracing::warn!(%error, "provider session discovery failed");
                return;
            }
        };
        self.merge_discovered(discovered);
    }

    fn refresh_claude_states(&self) {
        let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
            return;
        };
        let adapter = ClaudeAdapter::from_home(&home);
        if let Ok(discovered) = adapter.discover() {
            self.merge_discovered(discovered);
        }
    }

    fn merge_discovered(&self, discovered: Vec<carry_core::DiscoveredConversation>) {
        let mut units = self.work_units.write();
        let mut sessions = self.sessions.write();
        for conversation in discovered {
            let work_unit = units
                .values_mut()
                .filter(|unit| conversation.cwd.starts_with(&unit.worktree_root))
                .max_by_key(|unit| unit.worktree_root.components().count());
            let Some(work_unit) = work_unit else {
                continue;
            };
            let identity = format!(
                "{:?}:{}",
                conversation.provider, conversation.conversation_id
            );
            let session_id = SessionId(uuid::Uuid::new_v5(
                &uuid::Uuid::NAMESPACE_URL,
                identity.as_bytes(),
            ));
            let terminal_id = carry_core::PaneId(uuid::Uuid::new_v5(
                &uuid::Uuid::NAMESPACE_OID,
                identity.as_bytes(),
            ));
            let state = conversation.live_state.unwrap_or(SessionState::Stopped);
            if let Some(session) = sessions.get_mut(&session_id) {
                if session.state != state {
                    session.state = state;
                    session.last_state_change = conversation.updated_at;
                    session.last_summary = Some(if conversation.safe_live_attach {
                        "Live provider transport is attachable".into()
                    } else {
                        "Provider session discovered · resume in Carry".into()
                    });
                    let _ = self.store.save_session(session);
                    let seq = self.next_sequence();
                    let _ = self.events.send(Envelope::new(
                        seq,
                        ServerMessage::SessionChanged(session.clone()),
                    ));
                }
                continue;
            }
            let session = Session {
                id: session_id,
                work_unit_id: work_unit.id,
                parent_session_id: None,
                provider: conversation.provider,
                label: conversation.title,
                command: conversation.resume_command,
                profile: Some("provider-resume".into()),
                cwd: conversation.cwd,
                process: None,
                conversation_id: Some(conversation.conversation_id),
                terminal_id,
                restart_policy: RestartPolicy::Never,
                state,
                visibility: carry_core::Visibility::Detached,
                last_summary: Some("Provider session discovered · resume in Carry".into()),
                last_state_change: conversation.updated_at,
            };
            if !work_unit.session_ids.contains(&session_id) {
                work_unit.session_ids.push(session_id);
                let _ = self.store.save_work_unit(work_unit);
            }
            let _ = self.store.save_session(&session);
            sessions.insert(session_id, session);
        }
    }

    fn write_status_projection(&self) {
        write_status_projection(
            &self.status_path,
            &self.sessions.read(),
            &self.work_units.read(),
        );
    }
}

#[derive(Serialize)]
struct MenuStatusProjection {
    actionable_count: usize,
    updated_at: chrono::DateTime<Utc>,
    items: Vec<MenuAttentionItem>,
    live_processes: Vec<String>,
}

#[derive(Serialize)]
struct MenuAttentionItem {
    session_id: String,
    work_unit: String,
    label: String,
    state: String,
    summary: Option<String>,
    waiting_since: chrono::DateTime<Utc>,
}

fn write_status_projection(
    path: &std::path::Path,
    sessions: &HashMap<SessionId, Session>,
    work_units: &HashMap<WorkUnitId, WorkUnit>,
) {
    let mut items: Vec<_> = sessions
        .values()
        .filter(|session| session.state.attention_priority().is_some())
        .map(|session| MenuAttentionItem {
            session_id: session.id.to_string(),
            work_unit: work_units
                .get(&session.work_unit_id)
                .map(|unit| unit.title.clone())
                .unwrap_or_else(|| "Unknown work unit".into()),
            label: session.label.clone(),
            state: format!("{:?}", session.state),
            summary: session.last_summary.clone(),
            waiting_since: session.last_state_change,
        })
        .collect();
    items.sort_by_key(|item| {
        let priority = match item.state.as_str() {
            "WaitingApproval" | "WaitingInput" => 0,
            "Failed" | "Restarting" => 1,
            "Blocked" | "Disconnected" => 2,
            _ => 3,
        };
        (priority, item.waiting_since)
    });
    let live_processes = sessions
        .values()
        .filter(|session| session.process.is_some())
        .map(|session| {
            format!(
                "{} ({})",
                session.label,
                session
                    .process
                    .as_ref()
                    .map(|process| process.pid)
                    .unwrap_or_default()
            )
        })
        .collect();
    let projection = MenuStatusProjection {
        actionable_count: sessions
            .values()
            .filter(|session| session.state.requires_human())
            .count(),
        updated_at: Utc::now(),
        items,
        live_processes,
    };
    let Some(parent) = path.parent() else {
        return;
    };
    if std::fs::create_dir_all(parent).is_err() {
        return;
    }
    let temporary = path.with_extension("json.tmp");
    let Ok(json) = serde_json::to_vec(&projection) else {
        return;
    };
    if std::fs::write(&temporary, json).is_ok() {
        let _ = std::fs::rename(temporary, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use carry_core::{LayoutNode, Provider, Visibility};
    use tempfile::tempdir;

    #[tokio::test]
    async fn daemon_owned_pty_can_detach_and_replay() {
        let root = tempdir().unwrap();
        let database = root.path().join("carry.sqlite3");
        let store = Store::open(&database).unwrap();
        let work_unit_id = WorkUnitId::new();
        store
            .save_work_unit(&WorkUnit {
                id: work_unit_id,
                title: "PTY fixture".into(),
                repository_root: None,
                worktree_root: root.path().to_path_buf(),
                branch: None,
                dirty_files: 0,
                pull_request: None,
                session_ids: Vec::new(),
                layout: LayoutNode::Empty,
                memory_refs: Vec::new(),
                last_focused_at: Utc::now(),
                pinned: false,
            })
            .unwrap();
        let state = DaemonState::new(store, root.path().join("journals")).unwrap();
        let mut events = state.subscribe();
        let response = state
            .handle(ClientMessage::Launch(LaunchRequest {
                work_unit_id,
                label: "fixture".into(),
                command: vec![
                    "/bin/sh".into(),
                    "-lc".into(),
                    "printf 'daemon-owned-pty\\n'".into(),
                ],
                cwd: root.path().to_path_buf(),
                provider: Provider::Generic,
                restart_policy: RestartPolicy::Never,
                visibility: Visibility::Focus,
            }))
            .await;
        assert!(matches!(response, ServerMessage::Ack));

        let (session_id, output) = tokio::time::timeout(std::time::Duration::from_secs(3), async {
            let mut session_id = None;
            let mut output = Vec::new();
            while session_id.is_none()
                || !output
                    .windows(16)
                    .any(|window| window == b"daemon-owned-pty")
            {
                match events.recv().await.unwrap().body {
                    ServerMessage::SessionChanged(session) => session_id = Some(session.id),
                    ServerMessage::TerminalOutput { bytes, .. } => output.extend(bytes),
                    _ => {}
                }
            }
            (session_id.unwrap(), output)
        })
        .await
        .unwrap();
        assert!(String::from_utf8_lossy(&output).contains("daemon-owned-pty"));

        let replay = state.handle(ClientMessage::Attach { session_id }).await;
        let ServerMessage::TerminalOutput { bytes, .. } = replay else {
            panic!("expected replay");
        };
        assert!(String::from_utf8_lossy(&bytes).contains("daemon-owned-pty"));
    }
}
