mod ipc_client;

use carry_core::{
    CheckState, ClientMessage, LaunchRequest, LayoutNode, PaneId, Provider, PullRequestContext,
    RestartPolicy, ReviewState, ServerMessage, Session, SessionId, SessionState, Visibility,
    WorkUnit, WorkUnitId,
};
use chrono::Utc;
use ghostty_vt::Rgb;
use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{
    Root, Theme, ThemeMode, TitleBar,
    button::Button,
    h_flex,
    resizable::{h_resizable, resizable_panel},
    scroll::ScrollableElement,
    v_flex,
};
use gpui_ghostty_terminal::{
    TerminalConfig, TerminalSession,
    view::{Copy, Paste, SelectAll, TerminalInput, TerminalView},
};
use ipc_client::IpcClient;
use std::sync::Arc;
use std::{
    borrow::Cow,
    collections::HashSet,
    path::PathBuf,
    time::{Duration, Instant},
};

actions!(
    carry,
    [
        NewSession,
        CommandPalette,
        TogglePulseRail,
        ToggleUtilityDock,
        PreviousWorkUnit,
        NextWorkUnit,
        PreviousAttention,
        NextAttention,
        SplitRight,
        SplitDown,
        DetachSurface,
        TerminateSurface,
    ]
);

// Zed One Dark, pinned with the GPUI source in .context/vendor/zed.
const EDITOR: u32 = 0x282c33;
const PANEL: u32 = 0x2f343e;
const TITLE_BAR: u32 = 0x3b414d;
const ELEMENT_HOVER: u32 = 0x363c46;
const ELEMENT_SELECTED: u32 = 0x454a56;
const BORDER: u32 = 0x464b57;
const BORDER_VARIANT: u32 = 0x363c46;
const TEXT: u32 = 0xdce0e5;
const MUTED: u32 = 0xa9afbc;
const PLACEHOLDER: u32 = 0x878a98;
const ACCENT: u32 = 0x74ade8;
const SUCCESS: u32 = 0xa1c181;
const AMBER: u32 = 0xdec184;
const RED: u32 = 0xd07277;

struct CarryWorkspace {
    ipc: IpcClient,
    work_units: Vec<WorkUnit>,
    sessions: Vec<Session>,
    selected_work_unit: Option<WorkUnitId>,
    selected_session: Option<SessionId>,
    input_session: Arc<parking_lot::RwLock<Option<SessionId>>>,
    terminal: Entity<TerminalView>,
    pulse_visible: bool,
    utility_visible: bool,
    collapsed: HashSet<SessionId>,
    command_palette: bool,
    disconnected: bool,
    workspace_loaded: bool,
    reentry_visible: bool,
    requested_session: Option<SessionId>,
    focus_handle: FocusHandle,
    last_workspace_refresh: Instant,
}

impl CarryWorkspace {
    fn new(
        ipc: IpcClient,
        startup_error: Option<String>,
        requested_session: Option<SessionId>,
        demo: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let ipc_for_input = ipc.clone();
        let ipc_for_resize = ipc.clone();
        let selected = Arc::new(parking_lot::RwLock::new(None::<SessionId>));
        let selected_for_input = selected.clone();
        let terminal = cx.new(|cx| {
            let focus = cx.focus_handle();
            let mut terminal_session = TerminalSession::new(TerminalConfig {
                default_fg: Rgb {
                    r: 0xab,
                    g: 0xb2,
                    b: 0xbf,
                },
                default_bg: Rgb {
                    r: 0x28,
                    g: 0x2c,
                    b: 0x34,
                },
                update_window_title: false,
                ..TerminalConfig::default()
            })
            .expect("initialize Ghostty terminal core");
            if let Some(error) = startup_error.as_deref() {
                terminal_session
                    .feed(format!("Carry could not start carryd:\r\n{error}\r\n").as_bytes())
                    .ok();
            } else {
                terminal_session
                    .feed(b"Carry is connecting to carryd...\r\n")
                    .ok();
            }
            let selected_for_resize = selected_for_input.clone();
            let input = TerminalInput::new(move |bytes| {
                if let Some(session_id) = *selected_for_input.read() {
                    ipc_for_input.send(ClientMessage::Input {
                        session_id,
                        bytes: bytes.to_vec(),
                    });
                }
            })
            .with_resize(move |cols, rows| {
                if let Some(session_id) = *selected_for_resize.read() {
                    ipc_for_resize.send(ClientMessage::Resize {
                        session_id,
                        rows,
                        cols,
                    });
                }
            });
            TerminalView::new_with_input(terminal_session, focus, input)
                .with_font(gpui::font(".ZedMono"))
        });
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        let mut workspace = Self {
            ipc,
            work_units: Vec::new(),
            sessions: Vec::new(),
            selected_work_unit: None,
            selected_session: None,
            input_session: selected,
            terminal,
            pulse_visible: true,
            utility_visible: true,
            collapsed: HashSet::new(),
            command_palette: false,
            disconnected: startup_error.is_some(),
            workspace_loaded: false,
            reentry_visible: true,
            requested_session,
            focus_handle,
            last_workspace_refresh: Instant::now(),
        };
        if demo {
            workspace.load_demo(cx);
        }
        workspace
    }

    fn load_demo(&mut self, cx: &mut Context<Self>) {
        let now = Utc::now();
        let unit_id = WorkUnitId::new();
        let focus_id = SessionId::new();
        let server_id = SessionId::new();
        let tests_id = SessionId::new();
        let recent_ids = [SessionId::new(), SessionId::new(), SessionId::new()];
        let root = PathBuf::from("~/work/sample-project");

        self.work_units = vec![WorkUnit {
            id: unit_id,
            title: "sample-project".into(),
            repository_root: Some(root.clone()),
            worktree_root: root.clone(),
            branch: Some("feature/persistent-agents".into()),
            dirty_files: 3,
            pull_request: Some(PullRequestContext {
                number: 42,
                url: "https://example.com/sample-project/pull/42".into(),
                title: "Keep agent sessions alive".into(),
                checks: CheckState::Passing,
                review: ReviewState::Approved,
                mergeable: Some(true),
                refreshed_at: now,
            }),
            session_ids: vec![focus_id, server_id, tests_id]
                .into_iter()
                .chain(recent_ids)
                .collect(),
            layout: LayoutNode::Empty,
            memory_refs: Vec::new(),
            last_focused_at: now,
            pinned: true,
        }];

        self.sessions = vec![
            demo_session(
                focus_id,
                unit_id,
                Provider::Codex,
                "Approve release plan",
                root.clone(),
                SessionState::WaitingApproval,
                Visibility::Focus,
                RestartPolicy::ResumeOnLogin,
                "Release plan is ready for approval",
                now - chrono::Duration::minutes(4),
            ),
            demo_session(
                server_id,
                unit_id,
                Provider::Generic,
                "dev server :5173",
                root.clone(),
                SessionState::Running,
                Visibility::Utility,
                RestartPolicy::RestartOnFailure {
                    max_attempts: 3,
                    backoff_ms: 1_000,
                },
                "Ready in 284 ms\nLocal: http://localhost:5173/",
                now - chrono::Duration::minutes(38),
            ),
            demo_session(
                tests_id,
                unit_id,
                Provider::Generic,
                "tests",
                root.clone(),
                SessionState::Running,
                Visibility::Utility,
                RestartPolicy::Never,
                "84 passed · watching for changes",
                now - chrono::Duration::minutes(12),
            ),
            demo_session(
                recent_ids[0],
                unit_id,
                Provider::Claude,
                "Verify restore behavior",
                root.clone(),
                SessionState::CompletedUnseen,
                Visibility::Detached,
                RestartPolicy::ResumeOnLogin,
                "Restore verification completed",
                now - chrono::Duration::hours(2),
            ),
            demo_session(
                recent_ids[1],
                unit_id,
                Provider::Codex,
                "Refine keyboard navigation",
                root.clone(),
                SessionState::Idle,
                Visibility::Detached,
                RestartPolicy::Never,
                "Keyboard pass completed",
                now - chrono::Duration::hours(5),
            ),
            demo_session(
                recent_ids[2],
                unit_id,
                Provider::Generic,
                "lazygit",
                root,
                SessionState::Stopped,
                Visibility::Detached,
                RestartPolicy::Never,
                "Exited successfully",
                now - chrono::Duration::days(1),
            ),
        ];

        self.selected_work_unit = Some(unit_id);
        self.selected_session = Some(focus_id);
        *self.input_session.write() = Some(focus_id);
        self.collapsed.insert(tests_id);
        self.workspace_loaded = true;
        self.disconnected = false;
        self.reentry_visible = true;
        self.terminal.update(cx, |terminal, cx| {
            terminal.queue_output_bytes(
                b"\x1b[2J\x1b[H\x1b[38;2;116;173;232m\xe2\x97\x8f\x1b[0m Resumed release preparation\r\n\r\n\x1b[38;2;171;178;191mI verified the persistent session handoff and restart policy.\r\nThe daemon stayed active while the workspace window was closed.\r\n\r\n\x1b[38;2;161;193;129m\xe2\x9c\x93\x1b[0m  terminal geometry restored\r\n\x1b[38;2;161;193;129m\xe2\x9c\x93\x1b[0m  background services reattached\r\n\x1b[38;2;161;193;129m\xe2\x9c\x93\x1b[0m  keyboard focus returned to the active prompt\r\n\r\n\x1b[38;2;222;193;132m!\x1b[0m  Release approval is the only remaining action.\r\n\r\nApprove the sample release plan?\r\n\r\n\x1b[38;2;116;173;232m\xe2\x80\xba\x1b[0m ",
                cx,
            )
        });
    }

    fn start_polling(entity: Entity<Self>, window: &mut Window, cx: &mut App) {
        window
            .spawn(cx, async move |cx| {
                loop {
                    Timer::after(Duration::from_millis(16)).await;
                    if entity.update(cx, |this, cx| this.poll(cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
    }

    fn poll(&mut self, cx: &mut Context<Self>) {
        if self.last_workspace_refresh.elapsed() >= Duration::from_secs(2) {
            self.ipc.send(ClientMessage::ListWorkspace);
            self.last_workspace_refresh = Instant::now();
        }
        let messages = self.ipc.drain();
        if messages.is_empty() {
            return;
        }
        for message in messages {
            self.apply_message(message, cx);
        }
        cx.notify();
    }

    fn apply_message(&mut self, message: ServerMessage, cx: &mut Context<Self>) {
        match message {
            ServerMessage::WorkspaceSnapshot {
                work_units,
                sessions,
            } => {
                let first_snapshot = !self.workspace_loaded;
                self.workspace_loaded = true;
                self.work_units = work_units;
                self.sessions = sessions;
                self.selected_work_unit = self
                    .selected_work_unit
                    .or_else(|| self.work_units.first().map(|unit| unit.id));
                self.selected_session = self.selected_session.or_else(|| {
                    self.sessions
                        .iter()
                        .find(|s| Some(s.work_unit_id) == self.selected_work_unit)
                        .map(|s| s.id)
                });
                let mut attached = false;
                if let Some(requested) = self.requested_session.take()
                    && self.sessions.iter().any(|session| session.id == requested)
                {
                    self.selected_session = Some(requested);
                    self.selected_work_unit = self
                        .sessions
                        .iter()
                        .find(|session| session.id == requested)
                        .map(|session| session.work_unit_id);
                    self.ipc.send(ClientMessage::Attach {
                        session_id: requested,
                    });
                    attached = true;
                }
                if first_snapshot && !attached {
                    self.terminal.update(cx, |terminal, cx| {
                        terminal.queue_output_bytes(b"\x1b[2J\x1b[H", cx)
                    });
                    if let Some(session_id) = self.selected_session {
                        self.ipc.send(ClientMessage::Attach { session_id });
                    } else {
                        self.terminal.update(cx, |terminal, cx| {
                            terminal.queue_output_bytes(
                                b"Carry is connected. Select a work unit and press Cmd+N to start a shell.\r\n",
                                cx,
                            )
                        });
                    }
                }
                *self.input_session.write() = self.selected_session;
                if let Some(session_id) = self.selected_session {
                    self.resize_session_to_terminal(session_id, cx);
                }
                if let Some(work_unit_id) = self.selected_work_unit {
                    self.ipc
                        .send(ClientMessage::RefreshGitContext { work_unit_id });
                }
                self.disconnected = false;
            }
            ServerMessage::TerminalOutput {
                session_id, bytes, ..
            } if Some(session_id) == self.selected_session => {
                self.terminal
                    .update(cx, |terminal, cx| terminal.queue_output_bytes(&bytes, cx));
            }
            ServerMessage::SessionChanged(session) => {
                let mut became_selected = false;
                if let Some(existing) = self.sessions.iter_mut().find(|item| item.id == session.id)
                {
                    *existing = session.clone();
                } else {
                    self.sessions.push(session.clone());
                    self.selected_session = Some(session.id);
                    *self.input_session.write() = Some(session.id);
                    self.selected_work_unit = Some(session.work_unit_id);
                    became_selected = true;
                }
                if became_selected {
                    self.resize_session_to_terminal(session.id, cx);
                }
            }
            ServerMessage::WorkUnitChanged(unit) => {
                if let Some(existing) = self.work_units.iter_mut().find(|item| item.id == unit.id) {
                    *existing = unit;
                } else {
                    let id = unit.id;
                    self.work_units.push(unit);
                    self.selected_work_unit.get_or_insert(id);
                }
            }
            ServerMessage::AttentionTarget {
                session_id: Some(id),
            } => self.select_session(id, cx),
            ServerMessage::Error { message, .. } => {
                self.terminal.update(cx, |terminal, cx| {
                    terminal
                        .queue_output_bytes(format!("\r\n[carryd] {message}\r\n").as_bytes(), cx)
                });
            }
            _ => {}
        }
    }

    fn select_session(&mut self, id: SessionId, cx: &mut Context<Self>) {
        if let Some(session) = self.sessions.iter().find(|session| session.id == id) {
            self.selected_session = Some(id);
            *self.input_session.write() = Some(id);
            self.selected_work_unit = Some(session.work_unit_id);
            self.reentry_visible = true;
            self.ipc.send(ClientMessage::Attach { session_id: id });
            self.resize_session_to_terminal(id, cx);
            cx.notify();
        }
    }

    fn select_work_unit(&mut self, id: WorkUnitId, cx: &mut Context<Self>) {
        self.selected_work_unit = Some(id);
        self.selected_session = self
            .sessions
            .iter()
            .find(|session| session.work_unit_id == id)
            .map(|session| session.id);
        *self.input_session.write() = self.selected_session;
        if let Some(session_id) = self.selected_session {
            self.ipc.send(ClientMessage::Attach { session_id });
            self.resize_session_to_terminal(session_id, cx);
        }
        self.command_palette = false;
        self.reentry_visible = true;
        self.ipc
            .send(ClientMessage::RefreshGitContext { work_unit_id: id });
        cx.notify();
    }

    fn resize_session_to_terminal(&self, session_id: SessionId, cx: &App) {
        let Some(session) = self
            .sessions
            .iter()
            .find(|session| session.id == session_id)
        else {
            return;
        };
        if !matches!(
            session.state,
            SessionState::Starting | SessionState::Running | SessionState::Restarting
        ) {
            return;
        }
        let (cols, rows) = self.terminal.read(cx).terminal_size();
        self.ipc.send(ClientMessage::Resize {
            session_id,
            rows,
            cols,
        });
    }

    fn new_session(&mut self, _: &NewSession, _: &mut Window, cx: &mut Context<Self>) {
        let Some(unit) = self
            .work_units
            .iter()
            .find(|unit| Some(unit.id) == self.selected_work_unit)
        else {
            return;
        };
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
        self.ipc.send(ClientMessage::Launch(LaunchRequest {
            work_unit_id: unit.id,
            label: "shell".into(),
            command: vec![shell, "-l".into()],
            cwd: unit.worktree_root.clone(),
            provider: Provider::Generic,
            restart_policy: RestartPolicy::Never,
            visibility: Visibility::Focus,
        }));
        self.command_palette = false;
        cx.notify();
    }

    fn resume_provider(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self
            .sessions
            .iter()
            .find(|session| Some(session.id) == self.selected_session)
            .cloned()
        else {
            return;
        };
        if session.visibility != Visibility::Detached || session.command.is_empty() {
            return;
        }
        self.ipc.send(ClientMessage::Launch(LaunchRequest {
            work_unit_id: session.work_unit_id,
            label: format!("resume · {}", session.label),
            command: session.command,
            cwd: session.cwd,
            provider: session.provider,
            restart_policy: RestartPolicy::Never,
            visibility: Visibility::Focus,
        }));
        cx.notify();
    }

    fn toggle_palette(&mut self, _: &CommandPalette, _: &mut Window, cx: &mut Context<Self>) {
        self.command_palette = !self.command_palette;
        cx.notify();
    }

    fn toggle_rail(&mut self, _: &TogglePulseRail, _: &mut Window, cx: &mut Context<Self>) {
        self.pulse_visible = !self.pulse_visible;
        cx.notify();
    }

    fn toggle_utility(&mut self, _: &ToggleUtilityDock, _: &mut Window, cx: &mut Context<Self>) {
        self.utility_visible = !self.utility_visible;
        cx.notify();
    }

    fn next_attention(&mut self, _: &NextAttention, _: &mut Window, _: &mut Context<Self>) {
        self.ipc.send(ClientMessage::NextAttention {
            after: self.selected_session,
        });
    }

    fn previous_attention(
        &mut self,
        _: &PreviousAttention,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut attention: Vec<_> = self
            .sessions
            .iter()
            .filter(|session| session.state.attention_priority().is_some())
            .map(|session| {
                (
                    session.state.attention_priority(),
                    session.last_state_change,
                    session.id,
                )
            })
            .collect();
        attention.sort();
        let current = self
            .selected_session
            .and_then(|id| attention.iter().position(|item| item.2 == id))
            .unwrap_or(0);
        if let Some((_, _, id)) =
            attention.get((current + attention.len().saturating_sub(1)) % attention.len().max(1))
        {
            self.select_session(*id, cx);
        }
    }

    fn detach_surface(&mut self, _: &DetachSurface, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(session_id) = self.selected_session {
            self.ipc.send(ClientMessage::Detach { session_id });
            self.selected_session = None;
            *self.input_session.write() = None;
            cx.notify();
        }
    }

    fn next_work_unit(&mut self, _: &NextWorkUnit, _: &mut Window, cx: &mut Context<Self>) {
        self.cycle_work_unit(1, cx);
    }

    fn previous_work_unit(&mut self, _: &PreviousWorkUnit, _: &mut Window, cx: &mut Context<Self>) {
        self.cycle_work_unit(-1, cx);
    }

    fn cycle_work_unit(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.work_units.is_empty() {
            return;
        }
        let current = self
            .selected_work_unit
            .and_then(|id| self.work_units.iter().position(|unit| unit.id == id))
            .unwrap_or(0) as isize;
        let next = (current + delta).rem_euclid(self.work_units.len() as isize) as usize;
        self.selected_work_unit = Some(self.work_units[next].id);
        if let Some(session) = self
            .sessions
            .iter()
            .find(|session| session.work_unit_id == self.work_units[next].id)
        {
            self.select_session(session.id, cx);
        }
        self.reentry_visible = true;
        cx.notify();
    }

    fn attention_count(&self) -> usize {
        self.sessions
            .iter()
            .filter(|session| session.state.requires_human())
            .count()
    }

    fn state_color(state: SessionState) -> Rgba {
        match state {
            SessionState::WaitingInput | SessionState::WaitingApproval => rgb(AMBER),
            SessionState::Failed | SessionState::Blocked | SessionState::Disconnected => rgb(RED),
            SessionState::Running | SessionState::Starting | SessionState::Restarting => {
                rgb(SUCCESS)
            }
            _ => rgb(PLACEHOLDER),
        }
    }

    fn header(&self) -> impl IntoElement {
        let unit = self
            .work_units
            .iter()
            .find(|unit| Some(unit.id) == self.selected_work_unit);
        let title = unit
            .map(|unit| unit.title.clone())
            .unwrap_or_else(|| "No work unit".into());
        let context = unit
            .map(|unit| {
                let mut value = format!(
                    "{}  ·  {}",
                    unit.branch.as_deref().unwrap_or("detached"),
                    unit.worktree_root.display()
                );
                if let Some(pull) = &unit.pull_request {
                    value.push_str(&format!(
                        "  ·  PR #{} · {:?} · {:?}",
                        pull.number, pull.checks, pull.review
                    ));
                }
                value
            })
            .unwrap_or_default();
        TitleBar::new().child(
            h_flex()
                .w_full()
                .h(px(34.))
                .px_3()
                .bg(rgb(TITLE_BAR))
                .border_b_1()
                .border_color(rgb(BORDER_VARIANT))
                .justify_between()
                .child(
                    h_flex()
                        .gap_3()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(TEXT))
                                .child(title),
                        )
                        .child(div().text_sm().text_color(rgb(MUTED)).child(context)),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(div().text_xs().text_color(rgb(MUTED)).child(format!(
                                "{} active",
                                self.sessions
                                    .iter()
                                    .filter(|s| matches!(s.state, SessionState::Running))
                                    .count()
                            )))
                        .child(
                            div()
                                .px_2()
                                .py_1()
                                .border_1()
                                .rounded(px(4.))
                                .border_color(rgb(BORDER_VARIANT))
                                .bg(rgb(PANEL))
                                .text_color(if self.attention_count() > 0 {
                                    rgb(AMBER)
                                } else {
                                    rgb(MUTED)
                                })
                                .child(format!("{} need you", self.attention_count())),
                        ),
                ),
        )
    }

    fn rail(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let waiting: Vec<_> = self
            .sessions
            .iter()
            .filter(|session| session.state.requires_human())
            .cloned()
            .collect();
        let active: Vec<_> = self
            .sessions
            .iter()
            .filter(|session| {
                matches!(
                    session.state,
                    SessionState::Running | SessionState::Starting | SessionState::Restarting
                )
            })
            .cloned()
            .collect();
        let mut recent: Vec<_> = self
            .sessions
            .iter()
            .filter(|session| {
                !session.state.requires_human()
                    && !matches!(
                        session.state,
                        SessionState::Running | SessionState::Starting | SessionState::Restarting
                    )
            })
            .cloned()
            .collect();
        recent.sort_by_key(|session| std::cmp::Reverse(session.last_state_change));
        let mut seen_recent = HashSet::new();
        recent.retain(|session| {
            seen_recent.insert((session.work_unit_id, session.label.to_lowercase()))
        });
        recent.truncate(10);
        let mut body = v_flex()
            .size_full()
            .overflow_y_scrollbar()
            .bg(rgb(PANEL))
            .border_r_1()
            .border_color(rgb(BORDER_VARIANT));
        body = body.child(section_label(
            "NEEDS YOU",
            waiting.len(),
            if waiting.is_empty() { MUTED } else { AMBER },
        ));
        for (index, session) in waiting.into_iter().enumerate() {
            body = body.child(self.session_row(session, index, cx));
        }
        body = body.child(section_label("ACTIVE", active.len(), SUCCESS));
        for (index, session) in active.into_iter().enumerate() {
            body = body.child(self.session_row(session, index + 1000, cx));
        }
        body = body.child(section_label("RECENT", recent.len(), MUTED));
        for (index, session) in recent.into_iter().enumerate() {
            body = body.child(self.session_row(session, index + 2000, cx));
        }
        body
    }

    fn session_row(
        &self,
        session: Session,
        index: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = session.id;
        let selected = Some(id) == self.selected_session;
        let unit = self
            .work_units
            .iter()
            .find(|unit| unit.id == session.work_unit_id)
            .map(|u| u.title.as_str())
            .unwrap_or("unknown");
        h_flex()
            .id(("session-row", index))
            .h(px(28.))
            .px_2()
            .gap_2()
            .cursor_pointer()
            .when(selected, |row| row.bg(rgb(ELEMENT_SELECTED)))
            .hover(|row| row.bg(rgb(ELEMENT_HOVER)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.select_session(id, cx)),
            )
            .child(
                div()
                    .size(px(5.))
                    .rounded_full()
                    .bg(Self::state_color(session.state)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .text_color(rgb(TEXT))
                    .truncate()
                    .child(session.label),
            )
            .child(
                div()
                    .max_w(px(88.))
                    .ml_auto()
                    .text_xs()
                    .text_color(rgb(PLACEHOLDER))
                    .truncate()
                    .child(unit.to_owned()),
            )
    }

    fn focus_surface(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = self
            .sessions
            .iter()
            .find(|session| Some(session.id) == self.selected_session);
        let can_resume = selected.is_some_and(|session| {
            session.visibility == Visibility::Detached && !session.command.is_empty()
        });
        v_flex()
            .size_full()
            .bg(rgb(EDITOR))
            .when(self.reentry_visible, |surface| {
                surface.child(
                    h_flex()
                        .min_h(px(40.))
                        .px_3()
                        .gap_3()
                        .border_b_1()
                        .border_color(rgb(BORDER_VARIANT))
                        .bg(rgb(PANEL))
                        .child(div().text_xs().text_color(rgb(ACCENT)).child("RE-ENTRY"))
                        .child(
                            v_flex()
                                .min_w_0()
                                .child(
                                    div().text_sm().text_color(rgb(TEXT)).truncate().child(
                                        selected
                                            .and_then(|s| s.last_summary.clone())
                                            .unwrap_or_else(|| {
                                                "Choose a work unit and press ⌘N".into()
                                            }),
                                    ),
                                )
                                .child(
                                    div().text_xs().text_color(rgb(MUTED)).child(
                                        selected
                                            .map(|s| {
                                                format!(
                                                    "{} · {:?} · {}",
                                                    s.cwd.display(),
                                                    s.state,
                                                    human_elapsed(s.last_state_change)
                                                )
                                            })
                                            .unwrap_or_default(),
                                    ),
                                ),
                        )
                        .when(can_resume, |capsule| {
                            capsule.child(
                                Button::new("resume-provider")
                                    .label("Resume in Carry")
                                    .on_click(cx.listener(Self::resume_provider)),
                            )
                        }),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .p_2()
                    .text_size(px(14.))
                    .bg(rgb(EDITOR))
                    .child(div().size_full().child(self.terminal.clone())),
            )
    }

    fn utility(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let utility: Vec<_> = self
            .sessions
            .iter()
            .filter(|session| session.visibility == Visibility::Utility)
            .cloned()
            .collect();
        let mut dock = v_flex()
            .size_full()
            .bg(rgb(PANEL))
            .border_l_1()
            .border_color(rgb(BORDER_VARIANT))
            .child(section_label("UTILITY DOCK", utility.len(), MUTED));
        if utility.is_empty() {
            dock = dock.child(
                v_flex()
                    .p_3()
                    .gap_2()
                    .text_color(rgb(MUTED))
                    .text_sm()
                    .child("No utility panes")
                    .child("Split a server, tests, logs, SSH, or lazygit here."),
            );
        }
        for (index, session) in utility.into_iter().enumerate() {
            let id = session.id;
            let collapsed = self.collapsed.contains(&id);
            dock = dock.child(
                v_flex()
                    .id(("utility", index))
                    .border_b_1()
                    .border_color(rgb(BORDER_VARIANT))
                    .child(
                        h_flex()
                            .h(px(28.))
                            .px_2()
                            .gap_2()
                            .cursor_pointer()
                            .hover(|row| row.bg(rgb(ELEMENT_HOVER)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if !this.collapsed.insert(id) {
                                        this.collapsed.remove(&id);
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(
                                div()
                                    .text_color(Self::state_color(session.state))
                                    .child(if collapsed { "▸" } else { "▾" }),
                            )
                            .child(div().text_sm().text_color(rgb(TEXT)).child(session.label))
                            .child(
                                div()
                                    .ml_auto()
                                    .text_xs()
                                    .text_color(rgb(MUTED))
                                    .child(human_elapsed(session.last_state_change)),
                            ),
                    )
                    .when(!collapsed, |pane| {
                        pane.child(
                            div()
                                .h(px(132.))
                                .p_3()
                                .bg(rgb(EDITOR))
                                .font_family(".ZedMono")
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .child(session.last_summary.unwrap_or_else(|| {
                                    "Terminal surface is attached to carryd".into()
                                })),
                        )
                    }),
            );
        }
        dock
    }

    fn status_bar(&self) -> impl IntoElement {
        let selected = self
            .sessions
            .iter()
            .find(|session| Some(session.id) == self.selected_session);
        let unit = self
            .work_units
            .iter()
            .find(|unit| Some(unit.id) == self.selected_work_unit);
        h_flex()
            .h(px(24.))
            .px_2()
            .gap_3()
            .border_t_1()
            .border_color(rgb(BORDER_VARIANT))
            .bg(rgb(TITLE_BAR))
            .text_xs()
            .text_color(rgb(MUTED))
            .child(
                selected
                    .map(|session| session.cwd.display().to_string())
                    .unwrap_or_else(|| {
                        if self.disconnected {
                            "carryd disconnected".into()
                        } else {
                            format!(
                                "{} work units indexed · press ⌘N for a shell",
                                self.work_units.len()
                            )
                        }
                    }),
            )
            .child(
                div().ml_auto().child(
                    selected
                        .map(|session| {
                            format!(
                                "{:?}  ·  {:?}  ·  {}  ·  {} dirty",
                                session.provider,
                                session.restart_policy,
                                human_elapsed(session.last_state_change),
                                unit.map(|unit| unit.dirty_files).unwrap_or_default()
                            )
                        })
                        .unwrap_or_else(|| {
                            format!(
                                "{} dirty",
                                unit.map(|unit| unit.dirty_files).unwrap_or_default()
                            )
                        }),
                ),
            )
    }

    fn palette(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut projects = v_flex().max_h(px(336.)).overflow_y_scrollbar();
        for (index, unit) in self.work_units.iter().take(100).enumerate() {
            let id = unit.id;
            let title = unit.title.clone();
            let branch = unit.branch.clone().unwrap_or_else(|| "detached".into());
            projects = projects.child(
                h_flex()
                    .id(("project-palette", index))
                    .h(px(28.))
                    .px_3()
                    .cursor_pointer()
                    .hover(|row| row.bg(rgb(ELEMENT_HOVER)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| this.select_work_unit(id, cx)),
                    )
                    .child(div().text_sm().text_color(rgb(TEXT)).child(title))
                    .child(
                        div()
                            .ml_auto()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(branch),
                    ),
            );
        }
        div()
            .absolute()
            .top(px(48.))
            .left_1_4()
            .right_1_4()
            .bg(rgb(PANEL))
            .border_1()
            .rounded(px(6.))
            .border_color(rgb(BORDER))
            .shadow_lg()
            .p_2()
            .child(
                div()
                    .h(px(36.))
                    .px_3()
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(rgb(BORDER_VARIANT))
                    .bg(rgb(EDITOR))
                    .text_color(rgb(PLACEHOLDER))
                    .child("Type a command, project, worktree, or profile…"),
            )
            .child(
                v_flex()
                    .pt_2()
                    .child(palette_row("New shell in current work unit", "⌘N"))
                    .child(palette_row("Jump to next item needing input", "⌘⌥↓"))
                    .child(palette_row("Toggle utility dock", "⌘⌥\\"))
                    .child(section_label("PROJECTS", self.work_units.len(), MUTED))
                    .child(projects),
            )
    }
}

impl Focusable for CarryWorkspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for CarryWorkspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let center = if self.pulse_visible || self.utility_visible {
            h_resizable("carry-main")
                .when(self.pulse_visible, |layout| {
                    layout.child(
                        resizable_panel()
                            .size(px(276.))
                            .size_range(px(220.)..px(420.))
                            .child(self.rail(cx)),
                    )
                })
                .child(
                    div()
                        .size_full()
                        .child(self.focus_surface(cx))
                        .into_any_element(),
                )
                .when(self.utility_visible, |layout| {
                    layout.child(
                        resizable_panel()
                            .size(px(320.))
                            .size_range(px(220.)..px(620.))
                            .child(self.utility(cx)),
                    )
                })
                .into_any_element()
        } else {
            self.focus_surface(cx).into_any_element()
        };
        v_flex()
            .key_context("Carry")
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(rgb(EDITOR))
            .font_family(".ZedSans")
            .text_color(rgb(TEXT))
            .on_action(cx.listener(Self::new_session))
            .on_action(cx.listener(Self::toggle_palette))
            .on_action(cx.listener(Self::toggle_rail))
            .on_action(cx.listener(Self::toggle_utility))
            .on_action(cx.listener(Self::next_attention))
            .on_action(cx.listener(Self::previous_attention))
            .on_action(cx.listener(Self::detach_surface))
            .on_action(cx.listener(Self::next_work_unit))
            .on_action(cx.listener(Self::previous_work_unit))
            .child(self.header())
            .child(div().flex_1().min_h_0().child(center))
            .child(self.status_bar())
            .when(self.command_palette, |root| root.child(self.palette(cx)))
    }
}

fn section_label(label: &'static str, count: usize, color: u32) -> impl IntoElement {
    h_flex()
        .h(px(24.))
        .px_2()
        .mt_1()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(color))
        .child(label)
        .child(
            div()
                .ml_auto()
                .text_color(rgb(MUTED))
                .child(count.to_string()),
        )
}

fn palette_row(label: &'static str, shortcut: &'static str) -> impl IntoElement {
    h_flex()
        .h(px(28.))
        .px_3()
        .hover(|row| row.bg(rgb(ELEMENT_HOVER)))
        .text_sm()
        .text_color(rgb(TEXT))
        .child(label)
        .child(
            div()
                .ml_auto()
                .text_xs()
                .text_color(rgb(MUTED))
                .child(shortcut),
        )
}

#[allow(clippy::too_many_arguments)]
fn demo_session(
    id: SessionId,
    work_unit_id: WorkUnitId,
    provider: Provider,
    label: &str,
    cwd: PathBuf,
    state: SessionState,
    visibility: Visibility,
    restart_policy: RestartPolicy,
    summary: &str,
    last_state_change: chrono::DateTime<Utc>,
) -> Session {
    Session {
        id,
        work_unit_id,
        parent_session_id: None,
        provider,
        label: label.into(),
        command: Vec::new(),
        profile: None,
        cwd,
        process: None,
        conversation_id: None,
        terminal_id: PaneId::new(),
        restart_policy,
        state,
        visibility,
        last_summary: Some(summary.into()),
        last_state_change,
    }
}

fn human_elapsed(time: chrono::DateTime<Utc>) -> String {
    let seconds = (Utc::now() - time).num_seconds().max(0);
    if seconds < 60 {
        format!("{seconds}s")
    } else if seconds < 3600 {
        format!("{}m", seconds / 60)
    } else {
        format!("{}h", seconds / 3600)
    }
}

fn main() {
    let arguments = std::env::args().skip(1).collect::<Vec<_>>();
    let demo = arguments.iter().any(|argument| argument == "--demo");
    let requested_session = arguments
        .windows(2)
        .find(|pair| pair[0] == "--session")
        .and_then(|pair| pair[1].parse().ok());
    Application::new()
        .with_assets(gpui_component_assets::Assets)
        .run(move |cx| {
            gpui_component::init(cx);
            cx.text_system()
                .add_fonts(vec![
                    Cow::Borrowed(include_bytes!(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/../../.context/vendor/zed/assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf"
                    ))),
                    Cow::Borrowed(include_bytes!(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/../../.context/vendor/zed/assets/fonts/ibm-plex-sans/IBMPlexSans-Bold.ttf"
                    ))),
                    Cow::Borrowed(include_bytes!(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/../../.context/vendor/zed/assets/fonts/lilex/Lilex-Regular.ttf"
                    ))),
                    Cow::Borrowed(include_bytes!(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/../../.context/vendor/zed/assets/fonts/lilex/Lilex-Bold.ttf"
                    ))),
                ])
                .expect("load Zed UI fonts");
            Theme::change(ThemeMode::Dark, None, cx);
            cx.activate(true);
            cx.bind_keys([
                KeyBinding::new("cmd-n", NewSession, None),
                KeyBinding::new("cmd-k", CommandPalette, None),
                KeyBinding::new("cmd-\\", TogglePulseRail, None),
                KeyBinding::new("cmd-alt-\\", ToggleUtilityDock, None),
                KeyBinding::new("cmd-alt-left", PreviousWorkUnit, None),
                KeyBinding::new("cmd-alt-right", NextWorkUnit, None),
                KeyBinding::new("cmd-alt-down", NextAttention, None),
                KeyBinding::new("cmd-alt-up", PreviousAttention, None),
                KeyBinding::new("cmd-w", DetachSurface, None),
                KeyBinding::new("cmd-a", SelectAll, None),
                KeyBinding::new("cmd-c", Copy, None),
                KeyBinding::new("cmd-v", Paste, None),
            ]);
            cx.spawn(async move |cx| {
                let options = WindowOptions {
                    titlebar: Some(TitleBar::title_bar_options()),
                    ..Default::default()
                };
                cx.open_window(options, |window, cx| {
                    let (ipc, startup_error) = if demo {
                        (IpcClient::disconnected(), None)
                    } else {
                        match IpcClient::connect_or_launch_default() {
                            Ok(ipc) => (ipc, None),
                            Err(error) => (IpcClient::disconnected(), Some(format!("{error:#}"))),
                        }
                    };
                    let workspace = cx.new(|cx| {
                        CarryWorkspace::new(
                            ipc,
                            startup_error,
                            requested_session,
                            demo,
                            window,
                            cx,
                        )
                    });
                    CarryWorkspace::start_polling(workspace.clone(), window, cx);
                    cx.new(|cx| Root::new(workspace, window, cx))
                })?;
                Ok::<_, anyhow::Error>(())
            })
            .detach();
        });
}
