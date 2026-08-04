use anyhow::Context;
use carry_core::{LaunchRequest, SessionId};
use parking_lot::Mutex;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    sync::Arc,
};
use tokio::sync::mpsc;

#[derive(Debug)]
pub enum PtyEvent {
    Output {
        session_id: SessionId,
        bytes: Vec<u8>,
    },
    Exited {
        session_id: SessionId,
        success: bool,
    },
    ReadFailed {
        session_id: SessionId,
        message: String,
    },
}

pub struct PtySession {
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: Mutex<Box<dyn Write + Send>>,
    child: Mutex<Box<dyn Child + Send + Sync>>,
    start_reader: Mutex<Option<std::sync::mpsc::Sender<()>>>,
}

impl PtySession {
    pub fn spawn(
        session_id: SessionId,
        request: &LaunchRequest,
        events: mpsc::UnboundedSender<PtyEvent>,
    ) -> anyhow::Result<Arc<Self>> {
        let pair = native_pty_system().openpty(PtySize {
            rows: 32,
            cols: 120,
            pixel_width: 0,
            pixel_height: 0,
        })?;
        let executable = request.command.first().context("command cannot be empty")?;
        let mut command = CommandBuilder::new(executable);
        command.args(request.command.iter().skip(1));
        command.cwd(&request.cwd);
        let environment = BTreeMap::from([
            ("TERM".to_owned(), "xterm-256color".to_owned()),
            ("COLORTERM".to_owned(), "truecolor".to_owned()),
            ("CARRY_SESSION_ID".to_owned(), session_id.to_string()),
        ]);
        for (key, value) in environment {
            command.env(key, value);
        }
        let child = pair.slave.spawn_command(command)?;
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;
        let (start_tx, start_rx) = std::sync::mpsc::channel();
        let session = Arc::new(Self {
            master: Mutex::new(pair.master),
            writer: Mutex::new(writer),
            child: Mutex::new(child),
            start_reader: Mutex::new(Some(start_tx)),
        });

        let weak = Arc::downgrade(&session);
        std::thread::Builder::new()
            .name(format!("carry-pty-{}", &session_id.to_string()[..8]))
            .spawn(move || {
                if start_rx.recv().is_err() {
                    return;
                }
                let mut buffer = vec![0; 64 * 1024];
                loop {
                    match reader.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(count) => {
                            let _ = events.send(PtyEvent::Output {
                                session_id,
                                bytes: buffer[..count].to_vec(),
                            });
                        }
                        Err(error) => {
                            let _ = events.send(PtyEvent::ReadFailed {
                                session_id,
                                message: error.to_string(),
                            });
                            break;
                        }
                    }
                }
                let success = weak
                    .upgrade()
                    .and_then(|session| session.child.lock().try_wait().ok().flatten())
                    .map(|status| status.success())
                    .unwrap_or(false);
                let _ = events.send(PtyEvent::Exited {
                    session_id,
                    success,
                });
            })?;
        Ok(session)
    }

    pub fn start_reading(&self) {
        if let Some(start) = self.start_reader.lock().take() {
            let _ = start.send(());
        }
    }

    pub fn write(&self, bytes: &[u8]) -> anyhow::Result<()> {
        self.writer.lock().write_all(bytes)?;
        self.writer.lock().flush()?;
        Ok(())
    }

    pub fn resize(&self, rows: u16, cols: u16) -> anyhow::Result<()> {
        self.master.lock().resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })?;
        Ok(())
    }

    pub fn stop(&self) -> anyhow::Result<()> {
        self.child.lock().kill()?;
        Ok(())
    }

    pub fn pid(&self) -> Option<u32> {
        self.child.lock().process_id()
    }
}
