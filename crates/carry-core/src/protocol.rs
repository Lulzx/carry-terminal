use crate::{AgentEvent, LayoutNode, PaneId, Session, SessionId, WorkUnit, WorkUnitId};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io;
use thiserror::Error;

pub const PROTOCOL_VERSION: u16 = 1;
pub const MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Envelope<T> {
    pub protocol_version: u16,
    pub sequence: u64,
    pub body: T,
}

impl<T> Envelope<T> {
    pub fn new(sequence: u64, body: T) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION,
            sequence,
            body,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    Hello {
        client_name: String,
    },
    ListWorkspace,
    Attach {
        session_id: SessionId,
    },
    Detach {
        session_id: SessionId,
    },
    Input {
        session_id: SessionId,
        bytes: Vec<u8>,
    },
    Resize {
        session_id: SessionId,
        rows: u16,
        cols: u16,
    },
    Focus {
        work_unit_id: WorkUnitId,
        session_id: SessionId,
    },
    RefreshGitContext {
        work_unit_id: WorkUnitId,
    },
    UpdateLayout {
        work_unit_id: WorkUnitId,
        layout: LayoutNode,
    },
    Launch(LaunchRequest),
    Stop {
        session_id: SessionId,
        force: bool,
    },
    MarkSeen {
        session_id: SessionId,
    },
    NextAttention {
        after: Option<SessionId>,
    },
    Ping,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LaunchRequest {
    pub work_unit_id: WorkUnitId,
    pub label: String,
    pub command: Vec<String>,
    pub cwd: std::path::PathBuf,
    pub provider: crate::Provider,
    pub restart_policy: crate::RestartPolicy,
    pub visibility: crate::Visibility,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    Hello {
        daemon_version: String,
        protocol_version: u16,
    },
    WorkspaceSnapshot {
        work_units: Vec<WorkUnit>,
        sessions: Vec<Session>,
    },
    TerminalSnapshot(TerminalSnapshot),
    TerminalOutput {
        session_id: SessionId,
        sequence: u64,
        bytes: Vec<u8>,
    },
    SessionChanged(Session),
    WorkUnitChanged(WorkUnit),
    Attention(AgentEvent),
    AttentionTarget {
        session_id: Option<SessionId>,
    },
    Ack,
    Error {
        code: String,
        message: String,
        recoverable: bool,
    },
    Pong,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TerminalSnapshot {
    pub session_id: SessionId,
    pub pane_id: PaneId,
    pub sequence: u64,
    pub rows: u16,
    pub cols: u16,
    pub cursor: CursorSnapshot,
    pub modes: TerminalModes,
    pub title: String,
    pub palette: PaletteSnapshot,
    pub scrollback: Vec<TerminalRow>,
    pub viewport: Vec<TerminalRow>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TerminalRow {
    pub cells: Vec<TerminalCell>,
    pub wrapped: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TerminalCell {
    pub text: String,
    pub width: u8,
    pub style: CellStyle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CellStyle {
    pub foreground: u32,
    pub background: u32,
    pub flags: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CursorSnapshot {
    pub row: u16,
    pub col: u16,
    pub visible: bool,
    pub shape: CursorShape,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CursorShape {
    Block,
    Bar,
    Underline,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TerminalModes {
    pub alternate_screen: bool,
    pub bracketed_paste: bool,
    pub application_cursor: bool,
    pub mouse_mode: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PaletteSnapshot {
    pub foreground: u32,
    pub background: u32,
    pub cursor: u32,
    pub indexed: Vec<u32>,
}

#[derive(Debug, Error)]
pub enum FrameError {
    #[error("messagepack encode failed: {0}")]
    Encode(#[from] rmp_serde::encode::Error),
    #[error("messagepack decode failed: {0}")]
    Decode(#[from] rmp_serde::decode::Error),
    #[error("frame is {actual} bytes, maximum is {maximum}")]
    TooLarge { actual: usize, maximum: usize },
    #[error("frame is truncated")]
    Truncated,
    #[error("unsupported protocol version {0}")]
    UnsupportedVersion(u16),
}

pub fn encode_frame<T: Serialize>(message: &T) -> Result<Vec<u8>, FrameError> {
    let payload = rmp_serde::to_vec_named(message)?;
    if payload.len() > MAX_FRAME_BYTES {
        return Err(FrameError::TooLarge {
            actual: payload.len(),
            maximum: MAX_FRAME_BYTES,
        });
    }
    let mut frame = Vec::with_capacity(payload.len() + 4);
    frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    frame.extend_from_slice(&payload);
    Ok(frame)
}

pub fn decode_frame<T: DeserializeOwned>(frame: &[u8]) -> Result<T, FrameError> {
    let length = frame
        .get(..4)
        .ok_or(FrameError::Truncated)
        .map(|bytes| u32::from_be_bytes(bytes.try_into().expect("four byte prefix")) as usize)?;
    if length > MAX_FRAME_BYTES {
        return Err(FrameError::TooLarge {
            actual: length,
            maximum: MAX_FRAME_BYTES,
        });
    }
    let payload = frame.get(4..4 + length).ok_or(FrameError::Truncated)?;
    Ok(rmp_serde::from_slice(payload)?)
}

pub fn io_invalid_data(error: FrameError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messagepack_frame_roundtrips() {
        let message = Envelope::new(42, ClientMessage::Ping);
        let encoded = encode_frame(&message).unwrap();
        let decoded: Envelope<ClientMessage> = decode_frame(&encoded).unwrap();
        assert_eq!(message, decoded);
    }

    #[test]
    fn truncated_frame_is_rejected() {
        assert!(matches!(
            decode_frame::<Envelope<ClientMessage>>(&[0, 0, 0, 8, 1]),
            Err(FrameError::Truncated)
        ));
    }
}
