use crate::math::{RwQuat, Vec3};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum IplError {
    #[error("invalid binary IPL: {0}")]
    InvalidBinary(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IplInstance {
    pub model_id: i32,
    pub model_name: String,
    pub interior: i32,
    pub position: Vec3,
    pub rotation: RwQuat,
    pub lod_index: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InteriorEntry {
    pub index: usize,
    pub interior: i32,
    pub name: String,
    pub key: String,
    pub position: Vec3,
    pub angle: f64,
}

pub fn parse_text_ipl(source: &str) -> Vec<IplInstance> {
    let mut out = Vec::new();
    let mut in_inst = false;

    for raw_line in source.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if !in_inst {
            if line.eq_ignore_ascii_case("inst") {
                in_inst = true;
            }
            continue;
        }
        if line.eq_ignore_ascii_case("end") {
            in_inst = false;
            continue;
        }

        let f: Vec<&str> = line
            .split([',', '\t'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if f.len() < 10 {
            continue;
        }
        let (Ok(model_id), Ok(interior)) = (f[0].parse::<i32>(), f[2].parse::<i32>()) else {
            continue;
        };
        let (Ok(px), Ok(py), Ok(pz)) = (
            f[3].parse::<f64>(),
            f[4].parse::<f64>(),
            f[5].parse::<f64>(),
        ) else {
            continue;
        };
        let (Ok(qx), Ok(qy), Ok(qz), Ok(qw)) = (
            f[6].parse::<f64>(),
            f[7].parse::<f64>(),
            f[8].parse::<f64>(),
            f[9].parse::<f64>(),
        ) else {
            continue;
        };
        let lod_index = f.get(10).and_then(|s| s.parse::<i32>().ok()).unwrap_or(-1);

        out.push(IplInstance {
            model_id,
            model_name: f[1].to_string(),
            interior,
            position: Vec3::new(px, py, pz),
            rotation: RwQuat::new(qx, qy, qz, qw),
            lod_index,
        });
    }

    out
}

/// Parses GTA SA `enex` (entrance/exit interior markers) from text IPL files.
pub fn parse_ipl_enex(source: &str, start_index: usize) -> Vec<InteriorEntry> {
    let mut out = Vec::new();
    let mut in_enex = false;

    for raw_line in source.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if !in_enex {
            if line.eq_ignore_ascii_case("enex") {
                in_enex = true;
            }
            continue;
        }
        if line.eq_ignore_ascii_case("end") {
            in_enex = false;
            continue;
        }
        let f: Vec<&str> = line.split(',').map(str::trim).collect();
        // enex: enterX, enterY, enterZ, enterAngle, sizeX, sizeY, sizeZ, exitX, exitY, exitZ, exitAngle, targetInt, flags, "NAME", ...
        if f.len() < 14 {
            continue;
        }
        let (Ok(ex), Ok(ey), Ok(ez), Ok(angle), Ok(interior)) = (
            f[7].parse::<f64>(),
            f[8].parse::<f64>(),
            f[9].parse::<f64>(),
            f[10].parse::<f64>(),
            f[11].parse::<i32>(),
        ) else {
            continue;
        };
        let key = f[13].trim_matches('"').to_string();
        out.push(InteriorEntry {
            index: start_index + out.len(),
            interior,
            name: key.clone(),
            key,
            position: Vec3::new(ex, ey, ez),
            angle,
        });
    }

    out
}

/// Parses GTA SA binary `bnry` IPL (`iplstore.cpp:78-181`, `haumea.h:1540-1547`).
pub fn parse_binary_ipl(bytes: &[u8]) -> Result<Vec<IplInstance>, IplError> {
    if bytes.len() < 0x20 || &bytes[0..4] != b"bnry" {
        return Err(IplError::InvalidBinary("missing bnry magic".into()));
    }
    let num_insts = i32::from_le_bytes(bytes[4..8].try_into().unwrap());
    if num_insts < 0 {
        return Err(IplError::InvalidBinary("negative instance count".into()));
    }
    let inst_offset = u32::from_le_bytes(bytes[0x1C..0x20].try_into().unwrap()) as usize;
    let count = num_insts as usize;
    let end = inst_offset
        .checked_add(count * 40)
        .ok_or_else(|| IplError::InvalidBinary("instance table overflow".into()))?;
    if end > bytes.len() {
        return Err(IplError::InvalidBinary("truncated instance table".into()));
    }

    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let base = inst_offset + i * 40;
        let f32_at = |off: usize| -> f64 {
            f32::from_le_bytes(bytes[base + off..base + off + 4].try_into().unwrap()) as f64
        };
        let i32_at = |off: usize| -> i32 {
            i32::from_le_bytes(bytes[base + off..base + off + 4].try_into().unwrap())
        };

        out.push(IplInstance {
            position: Vec3::new(f32_at(0), f32_at(4), f32_at(8)),
            rotation: RwQuat::new(f32_at(12), f32_at(16), f32_at(20), f32_at(24)),
            model_id: i32_at(28),
            model_name: String::new(),
            interior: i32_at(32),
            lod_index: i32_at(36),
        });
    }

    Ok(out)
}
