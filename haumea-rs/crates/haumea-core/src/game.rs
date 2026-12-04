use crate::ide::{ModelDef, parse_ide};
use crate::img::{ImgArchive, ImgError};
use crate::ipl::{IplInstance, parse_text_ipl};
use crate::rw::{DecodedTexture, DffModel, RwError, parse_dff, parse_txd};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum GameError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("not a valid GTA San Andreas directory (missing data/gta.dat): {0}")]
    InvalidGameDir(PathBuf),
    #[error("IMG archive error: {0}")]
    Img(#[from] ImgError),
    #[error("RenderWare parse error: {0}")]
    Rw(#[from] RwError),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameSummary {
    pub game_dir: String,
    pub model_count: usize,
    pub world_instance_count: usize,
    pub img_archive_count: usize,
    pub has_samp_assets: bool,
}

#[derive(Debug)]
pub struct GameMount {
    game_dir: PathBuf,
    models: HashMap<i32, ModelDef>,
    txd_parents: HashMap<String, String>,
    world_instances: Vec<IplInstance>,
    archives: Vec<ImgArchive>,
    has_samp_assets: bool,
}

impl GameMount {
    pub fn open(game_dir: impl AsRef<Path>) -> Result<Self, GameError> {
        let game_dir = game_dir.as_ref().to_path_buf();
        let gta_dat = resolve_case_insensitive(&game_dir, "data/gta.dat")
            .ok_or_else(|| GameError::InvalidGameDir(game_dir.clone()))?;

        let mut models = HashMap::new();
        let mut txd_parents = HashMap::new();
        let mut world_instances = Vec::new();
        let mut archives = Vec::new();

        // Standard GTA SA archives
        for rel in ["models/gta3.img", "models/gta_int.img"] {
            if let Some(p) = resolve_case_insensitive(&game_dir, rel)
                && let Ok(img) = ImgArchive::open(&p)
            {
                archives.push(img);
            }
        }

        // Load default.dat + gta.dat directives
        let mut dat_paths = Vec::new();
        if let Some(def_dat) = resolve_case_insensitive(&game_dir, "data/default.dat") {
            dat_paths.push(def_dat);
        }
        dat_paths.push(gta_dat);

        for dat_path in dat_paths {
            let content = fs::read_to_string(&dat_path)?;
            for raw_line in content.lines() {
                let line = raw_line.split('#').next().unwrap_or("").trim();
                if line.is_empty() {
                    continue;
                }
                let mut parts = line.split_whitespace();
                let Some(directive) = parts.next() else {
                    continue;
                };
                let Some(target) = parts.next() else {
                    continue;
                };
                let rel = target.replace('\\', "/");
                let Some(resolved) = resolve_case_insensitive(&game_dir, &rel) else {
                    continue;
                };

                match directive.to_ascii_uppercase().as_str() {
                    "IDE" => {
                        if let Ok(text) = fs::read_to_string(&resolved) {
                            let ide = parse_ide(&text);
                            for m in ide.models {
                                models.insert(m.id, m);
                            }
                            for (child, parent) in ide.txd_parents {
                                txd_parents
                                    .insert(child.to_ascii_lowercase(), parent.to_ascii_lowercase());
                            }
                        }
                    }
                    "IPL" => {
                        if let Ok(text) = fs::read_to_string(&resolved) {
                            world_instances.extend(parse_text_ipl(&text));
                        }
                    }
                    "IMG" | "CDIMAGE" => {
                        if let Ok(img) = ImgArchive::open(&resolved) {
                            archives.push(img);
                        }
                    }
                    _ => {}
                }
            }
        }

        // SA-MP assets (SAMP/SAMP.img, SAMP/SAMP.ide, SAMP/SAMP.ipl)
        let mut has_samp_assets = false;
        if let Some(samp_img_path) = resolve_case_insensitive(&game_dir, "SAMP/SAMP.img")
            && let Ok(img) = ImgArchive::open(&samp_img_path)
        {
            archives.push(img);
            has_samp_assets = true;
        }
        if let Some(samp_ide_path) = resolve_case_insensitive(&game_dir, "SAMP/SAMP.ide")
            && let Ok(text) = fs::read_to_string(&samp_ide_path)
        {
            let ide = parse_ide(&text);
            for m in ide.models {
                models.insert(m.id, m);
            }
            has_samp_assets = true;
        }
        if let Some(samp_ipl_path) = resolve_case_insensitive(&game_dir, "SAMP/SAMP.ipl")
            && let Ok(text) = fs::read_to_string(&samp_ipl_path)
        {
            world_instances.extend(parse_text_ipl(&text));
        }

        Ok(Self {
            game_dir,
            models,
            txd_parents,
            world_instances,
            archives,
            has_samp_assets,
        })
    }

    pub fn summary(&self) -> GameSummary {
        GameSummary {
            game_dir: self.game_dir.display().to_string(),
            model_count: self.models.len(),
            world_instance_count: self.world_instances.len(),
            img_archive_count: self.archives.len(),
            has_samp_assets: self.has_samp_assets,
        }
    }

    pub fn get_model(&self, model_id: i32) -> Option<&ModelDef> {
        self.models.get(&model_id)
    }

    pub fn search_models(&self, query: &str, limit: usize) -> Vec<&ModelDef> {
        let q = query.trim().to_ascii_lowercase();
        let mut matched: Vec<&ModelDef> = self
            .models
            .values()
            .filter(|m| {
                q.is_empty()
                    || m.id.to_string().contains(&q)
                    || m.model_name.to_ascii_lowercase().contains(&q)
                    || m.txd_name.to_ascii_lowercase().contains(&q)
            })
            .collect();
        matched.sort_by_key(|m| m.id);
        matched.truncate(limit);
        matched
    }

    pub fn world_instances(&self) -> &[IplInstance] {
        &self.world_instances
    }

    fn read_archive_file(&self, filename: &str) -> Result<Option<Vec<u8>>, GameError> {
        // Check newest / SA-MP archives first so overrides win
        for img in self.archives.iter().rev() {
            if let Some(data) = img.get(filename)? {
                return Ok(Some(data));
            }
        }
        Ok(None)
    }

    pub fn load_model_mesh(&self, model_id: i32) -> Result<Option<DffModel>, GameError> {
        let Some(def) = self.models.get(&model_id) else {
            return Ok(None);
        };
        let dff_name = format!("{}.dff", def.model_name);
        let Some(bytes) = self.read_archive_file(&dff_name)? else {
            return Ok(None);
        };
        Ok(Some(parse_dff(&bytes)?))
    }

    pub fn load_texture(
        &self,
        txd_name: &str,
        texture_name: &str,
    ) -> Result<Option<DecodedTexture>, GameError> {
        let mut current = txd_name.to_ascii_lowercase();
        let mut hops = 0;
        while hops < 8 {
            hops += 1;
            let file_name = format!("{current}.txd");
            if let Some(bytes) = self.read_archive_file(&file_name)? {
                let txd = parse_txd(&bytes)?;
                if let Some(tex) = txd.find(texture_name) {
                    return Ok(Some(tex.clone()));
                }
            }
            if let Some(parent) = self.txd_parents.get(&current) {
                current = parent.clone();
            } else {
                break;
            }
        }
        Ok(None)
    }
}

/// Resolves a slash-separated relative path case-insensitively (for Linux/macOS with Windows GTA paths).
fn resolve_case_insensitive(root: &Path, rel: &str) -> Option<PathBuf> {
    let direct = root.join(rel);
    if direct.exists() {
        return Some(direct);
    }
    let mut cur = root.to_path_buf();
    for segment in rel.split('/').filter(|s| !s.is_empty()) {
        let next = cur.join(segment);
        if next.exists() {
            cur = next;
            continue;
        }
        let entries = fs::read_dir(&cur).ok()?;
        let found = entries.flatten().find(|e| {
            e.file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(segment)
        })?;
        cur = found.path();
    }
    Some(cur)
}
