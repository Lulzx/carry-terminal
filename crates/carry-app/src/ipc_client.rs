use anyhow::Context;
use carry_core::{
    ClientMessage, Envelope, MAX_FRAME_BYTES, PROTOCOL_VERSION, ServerMessage, encode_frame,
};
use directories::BaseDirs;
use parking_lot::Mutex;
use std::{
    fs::OpenOptions,
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

#[derive(Clone)]
pub struct IpcClient {
    outgoing: mpsc::Sender<ClientMessage>,
    incoming: Arc<Mutex<mpsc::Receiver<ServerMessage>>>,
}

impl IpcClient {
    pub fn connect_or_launch_default() -> anyhow::Result<Self> {
        let dirs = BaseDirs::new().context("unable to locate Carry application support")?;
        let data_dir = dirs.data_dir().join("Carry");
        let socket_path = data_dir.join("carryd.sock");
        if let Ok(client) = Self::connect(socket_path.clone()) {
            return Ok(client);
        }

        std::fs::create_dir_all(&data_dir)?;
        let daemon_path = bundled_daemon_path().context(
            "carryd is not running and the bundled helper could not be located; rebuild Carry.app",
        )?;
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(data_dir.join("carryd.log"))?;
        let mut child = Command::new(&daemon_path)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log.try_clone()?))
            .stderr(Stdio::from(log))
            .spawn()
            .with_context(|| format!("launch bundled daemon {}", daemon_path.display()))?;

        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if let Ok(client) = Self::connect(socket_path.clone()) {
                return Ok(client);
            }
            if let Some(status) = child.try_wait()? {
                anyhow::bail!(
                    "carryd exited before opening its socket ({status}); see {}",
                    data_dir.join("carryd.log").display()
                );
            }
            if Instant::now() >= deadline {
                anyhow::bail!(
                    "timed out waiting for carryd; see {}",
                    data_dir.join("carryd.log").display()
                );
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    pub fn connect(socket_path: PathBuf) -> anyhow::Result<Self> {
        let (outgoing_tx, outgoing_rx) = mpsc::channel::<ClientMessage>();
        let (incoming_tx, incoming_rx) = mpsc::channel::<ServerMessage>();
        let initial = UnixStream::connect(&socket_path)
            .with_context(|| format!("connect to {}", socket_path.display()))?;
        initial.set_read_timeout(Some(Duration::from_secs(1)))?;
        let mut reader = initial.try_clone()?;
        let mut writer = initial;
        let sequence = Arc::new(AtomicU64::new(1));

        let read_tx = incoming_tx.clone();
        std::thread::Builder::new()
            .name("carry-ipc-reader".into())
            .spawn(move || {
                loop {
                    let mut length = [0u8; 4];
                    match reader.read_exact(&mut length) {
                        Ok(()) => {}
                        Err(error)
                            if matches!(
                                error.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                            ) =>
                        {
                            continue;
                        }
                        Err(_) => break,
                    }
                    let length = u32::from_be_bytes(length) as usize;
                    if length > MAX_FRAME_BYTES {
                        break;
                    }
                    let mut payload = vec![0; length];
                    if reader.read_exact(&mut payload).is_err() {
                        break;
                    }
                    let Ok(envelope) = rmp_serde::from_slice::<Envelope<ServerMessage>>(&payload)
                    else {
                        continue;
                    };
                    if envelope.protocol_version == PROTOCOL_VERSION {
                        let _ = read_tx.send(envelope.body);
                    }
                }
            })?;

        std::thread::Builder::new()
            .name("carry-ipc-writer".into())
            .spawn(move || {
                while let Ok(message) = outgoing_rx.recv() {
                    let envelope = Envelope::new(sequence.fetch_add(1, Ordering::Relaxed), message);
                    let Ok(frame) = encode_frame(&envelope) else {
                        continue;
                    };
                    if writer.write_all(&frame).is_err() {
                        break;
                    }
                }
            })?;

        let client = Self {
            outgoing: outgoing_tx,
            incoming: Arc::new(Mutex::new(incoming_rx)),
        };
        client.send(ClientMessage::Hello {
            client_name: "Carry.app".into(),
        });
        client.send(ClientMessage::ListWorkspace);
        Ok(client)
    }

    pub fn disconnected() -> Self {
        let (outgoing, _) = mpsc::channel();
        let (_, incoming) = mpsc::channel();
        Self {
            outgoing,
            incoming: Arc::new(Mutex::new(incoming)),
        }
    }

    pub fn send(&self, message: ClientMessage) {
        let _ = self.outgoing.send(message);
    }

    pub fn drain(&self) -> Vec<ServerMessage> {
        let receiver = self.incoming.lock();
        std::iter::from_fn(|| receiver.try_recv().ok()).collect()
    }
}

fn bundled_daemon_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("CARRY_DAEMON_PATH").map(PathBuf::from)
        && path.is_file()
    {
        return Some(path);
    }
    let executable = std::env::current_exe().ok()?;
    let contents = executable.parent()?.parent()?;
    let helper = contents.join("Helpers/carryd");
    helper.is_file().then_some(helper)
}
