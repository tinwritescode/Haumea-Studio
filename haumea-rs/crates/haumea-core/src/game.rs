use crate::col::{ColModel, RayHit, parse_col_archive};
use crate::ide::{ModelDef, parse_ide};
use crate::img::{ImgArchive, ImgError};
use crate::ipl::{InteriorEntry, IplInstance, parse_binary_ipl, parse_ipl_enex, parse_text_ipl};
use crate::math::{Vec3, rw_quat_to_basis};
use crate::rw::{DecodedTexture, DffModel, RwError, parse_dff, parse_txd};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

const WORLD_MIN: f64 = -20_000.0;
const WORLD_SPAN: f64 = 40_000.0;
const SECTOR_GRID: usize = 240;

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
    pub col_count: usize,
    pub interior_count: usize,
    pub has_samp_assets: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextureCatalogEntry {
    pub model: i32,
    pub txd: String,
    pub texture: String,
    pub samp: bool,
    pub custom: bool,
    pub tstudio_index: u32,
}

#[derive(Debug, Clone)]
pub struct WorldRayHit {
    pub hit: RayHit,
    pub world_index: usize,
    pub model_id: i32,
    pub model_name: String,
}

#[derive(Debug)]
pub struct GameMount {
    game_dir: PathBuf,
    models: HashMap<i32, ModelDef>,
    model_name_to_id: HashMap<String, i32>,
    txd_parents: HashMap<String, String>,
    world_instances: Vec<IplInstance>,
    sectors: HashMap<(usize, usize), Vec<usize>>,
    interiors: Vec<InteriorEntry>,
    collisions_by_name: HashMap<String, ColModel>,
    collisions_by_id: HashMap<i32, ColModel>,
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
        let mut interiors = Vec::new();
        let mut archives = Vec::new();
        let mut collisions_by_name = HashMap::new();
        let mut collisions_by_id = HashMap::new();

        for rel in ["models/gta3.img", "models/gta_int.img"] {
            if let Some(p) = resolve_case_insensitive(&game_dir, rel)
                && let Ok(img) = ImgArchive::open(&p)
            {
                archives.push(img);
            }
        }

        let mut dat_paths = Vec::new();
        if let Some(def_dat) = resolve_case_insensitive(&game_dir, "data/default.dat") {
            dat_paths.push(def_dat);
        }
        dat_paths.push(gta_dat);

        let mut loaded_ipl_stems = Vec::new();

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
                match directive.to_ascii_uppercase().as_str() {
                    "IDE" => {
                        if let Some(target) = parts.next()
                            && let Some(resolved) =
                                resolve_case_insensitive(&game_dir, &target.replace('\\', "/"))
                            && let Ok(text) = fs::read_to_string(&resolved)
                        {
                            let ide = parse_ide(&text);
                            for m in ide.models {
                                models.insert(m.id, m);
                            }
                            for (child, parent) in ide.txd_parents {
                                txd_parents.insert(
                                    child.to_ascii_lowercase(),
                                    parent.to_ascii_lowercase(),
                                );
                            }
                        }
                    }
                    "IPL" => {
                        if let Some(target) = parts.next()
                            && let Some(resolved) =
                                resolve_case_insensitive(&game_dir, &target.replace('\\', "/"))
                            && let Ok(text) = fs::read_to_string(&resolved)
                        {
                            if let Some(stem) = resolved.file_stem().and_then(|s| s.to_str()) {
                                loaded_ipl_stems.push(stem.to_ascii_lowercase());
                            }
                            world_instances.extend(parse_text_ipl(&text));
                            interiors.extend(parse_ipl_enex(&text, interiors.len()));
                        }
                    }
                    "COLFILE" => {
                        // COLFILE <level> <path>
                        let _level = parts.next();
                        if let Some(target) = parts.next()
                            && let Some(resolved) =
                                resolve_case_insensitive(&game_dir, &target.replace('\\', "/"))
                            && let Ok(bytes) = fs::read(&resolved)
                            && let Ok(cols) = parse_col_archive(&bytes)
                        {
                            insert_cols(cols, &mut collisions_by_name, &mut collisions_by_id);
                        }
                    }
                    "IMG" | "CDIMAGE" => {
                        if let Some(target) = parts.next()
                            && let Some(resolved) =
                                resolve_case_insensitive(&game_dir, &target.replace('\\', "/"))
                            && let Ok(img) = ImgArchive::open(&resolved)
                        {
                            archives.push(img);
                        }
                    }
                    _ => {}
                }
            }
        }

        // Load streamed binary IPLs (`*_streamN.ipl`) and `.col` entries from IMG archives
        for img in &archives {
            for entry in img.entries() {
                let lower = entry.name.to_ascii_lowercase();
                if lower.ends_with(".col") {
                    if let Ok(Some(bytes)) = img.get(&entry.name)
                        && let Ok(cols) = parse_col_archive(&bytes)
                    {
                        insert_cols(cols, &mut collisions_by_name, &mut collisions_by_id);
                    }
                } else if lower.ends_with(".ipl")
                    && lower.contains("_stream")
                    && let Ok(Some(bytes)) = img.get(&entry.name)
                    && let Ok(insts) = parse_binary_ipl(&bytes)
                {
                    world_instances.extend(insts);
                }
            }
        }

        // SA-MP assets (SAMP/SAMP.img, SAMP/SAMP.ide, SAMP/SAMP.col, SAMP/SAMP.ipl)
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
        if let Some(samp_col_path) = resolve_case_insensitive(&game_dir, "SAMP/SAMP.col")
            && let Ok(bytes) = fs::read(&samp_col_path)
            && let Ok(cols) = parse_col_archive(&bytes)
        {
            insert_cols(cols, &mut collisions_by_name, &mut collisions_by_id);
            has_samp_assets = true;
        }
        if let Some(samp_ipl_path) = resolve_case_insensitive(&game_dir, "SAMP/SAMP.ipl")
            && let Ok(text) = fs::read_to_string(&samp_ipl_path)
        {
            world_instances.extend(parse_text_ipl(&text));
        }

        let mut model_name_to_id = HashMap::with_capacity(models.len());
        for m in models.values() {
            model_name_to_id.insert(m.model_name.to_ascii_lowercase(), m.id);
        }

        // Build 240x240 sector spatial index for fast neighborhood queries
        let mut sectors: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
        for (idx, inst) in world_instances.iter().enumerate() {
            let cell = sector_coord(inst.position.x, inst.position.y);
            sectors.entry(cell).or_default().push(idx);
        }

        Ok(Self {
            game_dir,
            models,
            model_name_to_id,
            txd_parents,
            world_instances,
            sectors,
            interiors,
            collisions_by_name,
            collisions_by_id,
            archives,
            has_samp_assets,
        })
    }

    pub fn game_dir(&self) -> &Path {
        &self.game_dir
    }

    pub fn summary(&self) -> GameSummary {
        GameSummary {
            game_dir: self.game_dir.display().to_string(),
            model_count: self.models.len(),
            world_instance_count: self.world_instances.len(),
            img_archive_count: self.archives.len(),
            col_count: self.collisions_by_name.len().max(self.collisions_by_id.len()),
            interior_count: self.interiors.len(),
            has_samp_assets: self.has_samp_assets,
        }
    }

    pub fn get_model(&self, model_id: i32) -> Option<&ModelDef> {
        self.models.get(&model_id)
    }

    pub fn resolve_model_query(&self, query: &str) -> Option<&ModelDef> {
        if let Ok(id) = query.trim().parse::<i32>() {
            return self.models.get(&id);
        }
        let lower = query.trim().to_ascii_lowercase();
        let id = self.model_name_to_id.get(&lower)?;
        self.models.get(id)
    }

    pub fn get_collision(&self, model_id: i32) -> Option<&ColModel> {
        if let Some(col) = self.collisions_by_id.get(&model_id) {
            return Some(col);
        }
        let def = self.models.get(&model_id)?;
        self.collisions_by_name
            .get(&def.model_name.to_ascii_lowercase())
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

    pub fn search_textures(&self, query: &str, limit: usize) -> Vec<TextureCatalogEntry> {
        let q = query.trim().to_ascii_lowercase();
        let mut seen_txds: HashMap<String, i32> = HashMap::new();
        let mut models_sorted: Vec<&ModelDef> = self.models.values().collect();
        models_sorted.sort_by_key(|m| m.id);
        for m in models_sorted {
            seen_txds
                .entry(m.txd_name.to_ascii_lowercase())
                .or_insert(m.id);
        }

        let mut results = Vec::new();
        let mut txd_list: Vec<(String, i32)> = seen_txds.into_iter().collect();
        txd_list.sort_by_key(|a| a.1);

        for (txd_lower, model_id) in txd_list {
            if results.len() >= limit {
                break;
            }
            let Ok(Some(bytes)) = self.read_archive_file(&format!("{txd_lower}.txd")) else {
                continue;
            };
            let Ok(txd) = parse_txd(&bytes) else {
                continue;
            };
            for tex in txd.textures {
                if q.is_empty()
                    || tex.name.to_ascii_lowercase().contains(&q)
                    || txd_lower.contains(&q)
                {
                    results.push(TextureCatalogEntry {
                        model: model_id,
                        txd: txd_lower.clone(),
                        texture: tex.name,
                        samp: model_id >= 18631,
                        custom: model_id < 0,
                        tstudio_index: 0,
                    });
                    if results.len() >= limit {
                        break;
                    }
                }
            }
        }
        results
    }

    pub fn interiors(&self) -> &[InteriorEntry] {
        &self.interiors
    }

    pub fn world_instances(&self) -> &[IplInstance] {
        &self.world_instances
    }

    /// Queries world IPL instances inside a 2D circle using the 240×240 sector grid.
    pub fn world_instances_in_radius(
        &self,
        x: f64,
        y: f64,
        radius: f64,
    ) -> Vec<(usize, &IplInstance)> {
        let (sx0, sy0) = sector_coord(x - radius, y - radius);
        let (sx1, sy1) = sector_coord(x + radius, y + radius);
        let r2 = radius * radius;
        let mut out = Vec::new();
        for sx in sx0..=sx1 {
            for sy in sy0..=sy1 {
                if let Some(indices) = self.sectors.get(&(sx, sy)) {
                    for &idx in indices {
                        let inst = &self.world_instances[idx];
                        let dx = inst.position.x - x;
                        let dy = inst.position.y - y;
                        if dx * dx + dy * dy <= r2 {
                            out.push((idx, inst));
                        }
                    }
                }
            }
        }
        out
    }

    /// Raycasts a world-space segment `(start -> end)` against native GTA world COL geometry.
    pub fn raycast_world(&self, start: Vec3, end: Vec3) -> Option<WorldRayHit> {
        let delta = Vec3::new(end.x - start.x, end.y - start.y, end.z - start.z);
        let dist = (delta.x * delta.x + delta.y * delta.y + delta.z * delta.z).sqrt();
        if dist < 1e-6 {
            return None;
        }
        let dir = Vec3::new(delta.x / dist, delta.y / dist, delta.z / dist);
        let mid_x = (start.x + end.x) * 0.5;
        let mid_y = (start.y + end.y) * 0.5;
        let query_r = dist * 0.5 + 120.0;

        let mut best: Option<WorldRayHit> = None;
        let mut best_t = dist;

        for (idx, inst) in self.world_instances_in_radius(mid_x, mid_y, query_r) {
            let Some(col) = self.get_collision(inst.model_id) else {
                continue;
            };
            let basis = rw_quat_to_basis(inst.rotation);
            let rel = Vec3::new(
                start.x - inst.position.x,
                start.y - inst.position.y,
                start.z - inst.position.z,
            );
            // Transform ray into model-local coordinates using transpose of orthonormal basis
            let local_origin = Vec3::new(
                rel.x * basis.right.x + rel.y * basis.right.y + rel.z * basis.right.z,
                rel.x * basis.up.x + rel.y * basis.up.y + rel.z * basis.up.z,
                rel.x * basis.at.x + rel.y * basis.at.y + rel.z * basis.at.z,
            );
            let local_dir = Vec3::new(
                dir.x * basis.right.x + dir.y * basis.right.y + dir.z * basis.right.z,
                dir.x * basis.up.x + dir.y * basis.up.y + dir.z * basis.up.z,
                dir.x * basis.at.x + dir.y * basis.at.y + dir.z * basis.at.z,
            );
            if let Some(local_hit) = col.raycast_local(local_origin, local_dir, best_t) {
                best_t = local_hit.t;
                let world_point = Vec3::new(
                    start.x + dir.x * local_hit.t,
                    start.y + dir.y * local_hit.t,
                    start.z + dir.z * local_hit.t,
                );
                let ln = local_hit.normal;
                let world_normal = Vec3::new(
                    basis.right.x * ln.x + basis.up.x * ln.y + basis.at.x * ln.z,
                    basis.right.y * ln.x + basis.up.y * ln.y + basis.at.y * ln.z,
                    basis.right.z * ln.x + basis.up.z * ln.y + basis.at.z * ln.z,
                );
                best = Some(WorldRayHit {
                    hit: RayHit {
                        t: local_hit.t,
                        point: world_point,
                        normal: world_normal,
                    },
                    world_index: idx,
                    model_id: inst.model_id,
                    model_name: if inst.model_name.is_empty() {
                        self.get_model(inst.model_id)
                            .map(|m| m.model_name.clone())
                            .unwrap_or_default()
                    } else {
                        inst.model_name.clone()
                    },
                });
            }
        }

        best
    }

    /// Probes downward from `(x, y, z + 50)` to find the highest world collision surface.
    pub fn ground_z_at(&self, x: f64, y: f64, ref_z: f64) -> Option<(f64, Vec3)> {
        let top = Vec3::new(x, y, ref_z + 50.0);
        let bottom = Vec3::new(x, y, ref_z - 200.0);
        self.raycast_world(top, bottom)
            .map(|w| (w.hit.point.z, w.hit.normal))
    }

    fn read_archive_file(&self, filename: &str) -> Result<Option<Vec<u8>>, GameError> {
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

fn insert_cols(
    cols: Vec<ColModel>,
    by_name: &mut HashMap<String, ColModel>,
    by_id: &mut HashMap<i32, ColModel>,
) {
    for col in cols {
        if col.model_id > 0 {
            by_id.insert(col.model_id, col.clone());
        }
        if !col.name.is_empty() {
            by_name.insert(col.name.to_ascii_lowercase(), col);
        }
    }
}

fn sector_coord(x: f64, y: f64) -> (usize, usize) {
    let norm = |v: f64| -> usize {
        let f = ((v - WORLD_MIN) / WORLD_SPAN).clamp(0.0, 0.999_999);
        (f * SECTOR_GRID as f64) as usize
    };
    (norm(x), norm(y))
}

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
