use crate::DaemonState;
use anyhow::Context;
use carry_core::{ClientMessage, Envelope, MAX_FRAME_BYTES, ServerMessage, encode_frame};
use std::{path::Path, sync::Arc};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream},
    sync::mpsc,
};

pub async fn serve(state: Arc<DaemonState>, socket_path: &Path) -> anyhow::Result<()> {
    if socket_path.exists() {
        if std::os::unix::net::UnixStream::connect(socket_path).is_ok() {
            anyhow::bail!("carryd is already listening on {}", socket_path.display());
        }
        std::fs::remove_file(socket_path)
            .with_context(|| format!("remove stale socket {}", socket_path.display()))?;
    }
    if let Some(parent) = socket_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let listener = UnixListener::bind(socket_path)?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(socket_path, std::fs::Permissions::from_mode(0o600))?;
    tracing::info!(socket=%socket_path.display(), "carryd ready");

    loop {
        let (stream, _) = listener.accept().await?;
        if !same_uid(&stream) {
            tracing::warn!("rejected IPC client with mismatched UID");
            continue;
        }
        let state = state.clone();
        tokio::spawn(async move {
            if let Err(error) = handle_client(state, stream).await {
                tracing::debug!(%error, "IPC client disconnected");
            }
        });
    }
}

fn same_uid(stream: &UnixStream) -> bool {
    stream
        .peer_cred()
        .ok()
        .map(|credential| credential.uid())
        .is_some_and(|uid| uid == unsafe { libc::geteuid() })
}

async fn handle_client(state: Arc<DaemonState>, stream: UnixStream) -> anyhow::Result<()> {
    let (mut reader, mut writer) = stream.into_split();
    let (outgoing, mut outgoing_rx) = mpsc::channel::<Envelope<ServerMessage>>(512);
    let mut events = state.subscribe();
    let outgoing_events = outgoing.clone();
    let event_forwarder = tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(event) => {
                    if outgoing_events.send(event).await.is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            }
        }
    });
    let writer_task = tokio::spawn(async move {
        while let Some(message) = outgoing_rx.recv().await {
            let frame = encode_frame(&message).map_err(carry_core::io_invalid_data)?;
            writer.write_all(&frame).await?;
        }
        Ok::<_, std::io::Error>(())
    });

    loop {
        let mut length_bytes = [0u8; 4];
        if reader.read_exact(&mut length_bytes).await.is_err() {
            break;
        }
        let length = u32::from_be_bytes(length_bytes) as usize;
        if length > MAX_FRAME_BYTES {
            anyhow::bail!("incoming IPC frame is too large");
        }
        let mut payload = vec![0; length];
        reader.read_exact(&mut payload).await?;
        let envelope: Envelope<ClientMessage> = rmp_serde::from_slice(&payload)?;
        if envelope.protocol_version != carry_core::PROTOCOL_VERSION {
            anyhow::bail!("unsupported protocol version {}", envelope.protocol_version);
        }
        let response = state.handle(envelope.body).await;
        outgoing
            .send(Envelope::new(envelope.sequence, response))
            .await?;
    }
    event_forwarder.abort();
    drop(outgoing);
    writer_task.await??;
    Ok(())
}
