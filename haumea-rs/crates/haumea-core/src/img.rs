use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use thiserror::Error;

pub const SECTOR_SIZE: usize = 2048;
const MINILZO_MAGIC: u32 = 0x67A3_A1CE;

#[derive(Debug, Error)]
pub enum ImgError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid IMG archive header: {0}")]
    InvalidHeader(String),
    #[error("entry out of bounds: {0}")]
    OutOfBounds(String),
    #[error("miniLZO compressed IMG entries are not yet supported: {0}")]
    UnsupportedCompression(String),
}

#[derive(Debug, Clone)]
pub struct ImgEntry {
    pub name: String,
    pub offset_sectors: u32,
    pub size_sectors: u32,
}

#[derive(Debug)]
enum ImgStorage {
    Memory(Vec<u8>),
    File(PathBuf),
}

#[derive(Debug)]
pub struct ImgArchive {
    storage: ImgStorage,
    entries: Vec<ImgEntry>,
    index: HashMap<String, usize>,
}

impl ImgArchive {
    /// Opens a GTA SA `VER2` `.img` archive (or a v1 `.dir` + `.img` pair when `VER2` is absent).
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ImgError> {
        let path = path.as_ref().to_path_buf();
        let mut file = File::open(&path)?;
        let mut magic = [0u8; 8];
        let n = file.read(&mut magic)?;
        if n == 8 && &magic[0..4] == b"VER2" {
            let count = u32::from_le_bytes(magic[4..8].try_into().unwrap()) as usize;
            let mut dir_bytes = vec![0u8; count * 32];
            file.read_exact(&mut dir_bytes)?;
            let (entries, index) = parse_v2_directory(&dir_bytes, count);
            return Ok(Self {
                storage: ImgStorage::File(path),
                entries,
                index,
            });
        }

        // Fall back to IMG v1 (.dir sibling file)
        let dir_path = path.with_extension("dir");
        if dir_path.exists() {
            let dir_bytes = fs::read(&dir_path)?;
            let (entries, index) = parse_v1_directory(&dir_bytes);
            return Ok(Self {
                storage: ImgStorage::File(path),
                entries,
                index,
            });
        }

        Err(ImgError::InvalidHeader(format!(
            "expected VER2 header or sibling .dir for {}",
            path.display()
        )))
    }

    /// Parses an in-memory `VER2` IMG archive.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, ImgError> {
        if bytes.len() < 8 || &bytes[0..4] != b"VER2" {
            return Err(ImgError::InvalidHeader("missing VER2 magic".into()));
        }
        let count = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
        let dir_end = 8usize
            .checked_add(count * 32)
            .ok_or_else(|| ImgError::InvalidHeader("directory overflow".into()))?;
        if dir_end > bytes.len() {
            return Err(ImgError::InvalidHeader(
                "truncated VER2 directory table".into(),
            ));
        }
        let (entries, index) = parse_v2_directory(&bytes[8..dir_end], count);
        Ok(Self {
            storage: ImgStorage::Memory(bytes),
            entries,
            index,
        })
    }

    pub fn entries(&self) -> &[ImgEntry] {
        &self.entries
    }

    pub fn get(&self, name: &str) -> Result<Option<Vec<u8>>, ImgError> {
        let Some(&idx) = self.index.get(&name.to_ascii_lowercase()) else {
            return Ok(None);
        };
        let entry = &self.entries[idx];
        let byte_offset = entry.offset_sectors as u64 * SECTOR_SIZE as u64;
        let byte_len = entry.size_sectors as usize * SECTOR_SIZE;

        let buf = match &self.storage {
            ImgStorage::Memory(bytes) => {
                let start = byte_offset as usize;
                let end = start
                    .checked_add(byte_len)
                    .ok_or_else(|| ImgError::OutOfBounds(entry.name.clone()))?;
                if end > bytes.len() {
                    return Err(ImgError::OutOfBounds(entry.name.clone()));
                }
                bytes[start..end].to_vec()
            }
            ImgStorage::File(path) => {
                let mut file = File::open(path)?;
                file.seek(SeekFrom::Start(byte_offset))?;
                let mut data = vec![0u8; byte_len];
                file.read_exact(&mut data)?;
                data
            }
        };

        // shortcut: miniLZO decompression deferred to Phase 2 (pure-Rust lzokay)
        if buf.len() >= 4 && u32::from_le_bytes(buf[0..4].try_into().unwrap()) == MINILZO_MAGIC {
            return Err(ImgError::UnsupportedCompression(entry.name.clone()));
        }

        Ok(Some(buf))
    }
}

fn read_entry_name(slice: &[u8]) -> String {
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..end]).into_owned()
}

fn parse_v2_directory(dir_bytes: &[u8], count: usize) -> (Vec<ImgEntry>, HashMap<String, usize>) {
    let mut entries = Vec::with_capacity(count);
    let mut index = HashMap::with_capacity(count);
    for i in 0..count {
        let chunk = &dir_bytes[i * 32..(i + 1) * 32];
        let offset_sectors = u32::from_le_bytes(chunk[0..4].try_into().unwrap());
        let streaming_size = u16::from_le_bytes(chunk[4..6].try_into().unwrap());
        let archive_size = u16::from_le_bytes(chunk[6..8].try_into().unwrap());
        let size_sectors = if streaming_size != 0 {
            streaming_size as u32
        } else {
            archive_size as u32
        };
        let name = read_entry_name(&chunk[8..32]);
        index.insert(name.to_ascii_lowercase(), entries.len());
        entries.push(ImgEntry {
            name,
            offset_sectors,
            size_sectors,
        });
    }
    (entries, index)
}

fn parse_v1_directory(dir_bytes: &[u8]) -> (Vec<ImgEntry>, HashMap<String, usize>) {
    let count = dir_bytes.len() / 32;
    let mut entries = Vec::with_capacity(count);
    let mut index = HashMap::with_capacity(count);
    for i in 0..count {
        let chunk = &dir_bytes[i * 32..(i + 1) * 32];
        let offset_sectors = u32::from_le_bytes(chunk[0..4].try_into().unwrap());
        let size_sectors = u32::from_le_bytes(chunk[4..8].try_into().unwrap());
        let name = read_entry_name(&chunk[8..32]);
        index.insert(name.to_ascii_lowercase(), entries.len());
        entries.push(ImgEntry {
            name,
            offset_sectors,
            size_sectors,
        });
    }
    (entries, index)
}
