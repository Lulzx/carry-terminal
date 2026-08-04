use crc32fast::Hasher;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const MAGIC: &[u8; 8] = b"CARRYJ01";
const MAX_RECORD_SIZE: usize = 32 * 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum JournalRecord {
    Output { sequence: u64, bytes: Vec<u8> },
    Resize { sequence: u64, rows: u16, cols: u16 },
    Marker { sequence: u64, label: String },
}

pub struct TerminalJournal {
    path: PathBuf,
    file: File,
}

impl TerminalJournal {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let is_new = !path.exists() || path.metadata()?.len() == 0;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .read(true)
            .open(&path)?;
        if is_new {
            file.write_all(MAGIC)?;
            file.sync_data()?;
        }
        Ok(Self { path, file })
    }

    pub fn append(&mut self, record: &JournalRecord) -> anyhow::Result<()> {
        let encoded = rmp_serde::to_vec_named(record)?;
        let compressed = zstd::stream::encode_all(encoded.as_slice(), 3)?;
        if compressed.len() > MAX_RECORD_SIZE {
            anyhow::bail!("journal record exceeds {MAX_RECORD_SIZE} bytes");
        }
        let mut hasher = Hasher::new();
        hasher.update(&compressed);
        self.file
            .write_all(&(compressed.len() as u32).to_be_bytes())?;
        self.file.write_all(&hasher.finalize().to_be_bytes())?;
        self.file.write_all(&compressed)?;
        self.file.flush()?;
        Ok(())
    }

    pub fn recover(path: impl AsRef<Path>) -> anyhow::Result<Vec<JournalRecord>> {
        let mut file = File::open(path)?;
        let mut magic = [0u8; 8];
        file.read_exact(&mut magic)?;
        if &magic != MAGIC {
            anyhow::bail!("invalid terminal journal header");
        }
        let mut records = Vec::new();
        loop {
            let mut header = [0u8; 8];
            match file.read_exact(&mut header) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => break,
                Err(error) => return Err(error.into()),
            }
            let length = u32::from_be_bytes(header[..4].try_into().unwrap()) as usize;
            let expected_crc = u32::from_be_bytes(header[4..].try_into().unwrap());
            if length > MAX_RECORD_SIZE {
                anyhow::bail!("journal record length is invalid");
            }
            let mut compressed = vec![0; length];
            if let Err(error) = file.read_exact(&mut compressed) {
                if error.kind() == io::ErrorKind::UnexpectedEof {
                    break;
                }
                return Err(error.into());
            }
            let mut hasher = Hasher::new();
            hasher.update(&compressed);
            if hasher.finalize() != expected_crc {
                break;
            }
            let decoded = zstd::stream::decode_all(compressed.as_slice())?;
            records.push(rmp_serde::from_slice(&decoded)?);
        }
        Ok(records)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn discards_partial_final_record() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("terminal.journal");
        let record = JournalRecord::Output {
            sequence: 1,
            bytes: b"ready\n".to_vec(),
        };
        TerminalJournal::open(&path)
            .unwrap()
            .append(&record)
            .unwrap();
        OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(&[0, 0, 4])
            .unwrap();
        assert_eq!(TerminalJournal::recover(&path).unwrap(), vec![record]);
    }
}
