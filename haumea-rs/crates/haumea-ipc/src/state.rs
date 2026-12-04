use haumea_core::game::GameMount;
use haumea_core::math::Vec3;
use haumea_core::scene::{MapDocument, PawnFormat, PlacedObject};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CameraState {
    pub position: [f64; 3],
    pub target: [f64; 3],
    pub up: [f64; 3],
    pub fov: f64,
    pub viewport: [u32; 2],
}

impl Default for CameraState {
    fn default() -> Self {
        Self {
            position: [14.0, -18.0, 12.0],
            target: [0.0, 0.0, 1.5],
            up: [0.0, 0.0, 1.0],
            fov: 58.0,
            viewport: [1280, 720],
        }
    }
}

impl CameraState {
    pub fn basis(&self) -> ([f64; 3], [f64; 3], [f64; 3]) {
        let f = normalize3([
            self.target[0] - self.position[0],
            self.target[1] - self.position[1],
            self.target[2] - self.position[2],
        ]);
        let r = normalize3(cross3(f, self.up));
        let u = normalize3(cross3(r, f));
        (f, r, u)
    }

    pub fn to_json(&self, camera_revision: u32) -> serde_json::Value {
        let (forward, right, up) = self.basis();
        let aspect = self.viewport[0] as f64 / self.viewport[1].max(1) as f64;
        serde_json::json!({
            "position": self.position,
            "target": self.target,
            "forward": forward,
            "right": right,
            "up": up,
            "fov": self.fov,
            "aspect_ratio": aspect,
            "viewport": self.viewport,
            "near_plane": 0.1,
            "far_plane": 4000.0,
            "projection": "perspective",
            "camera_revision": camera_revision,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnvironmentState {
    pub hour: u8,
    pub minute: u8,
    pub weather_a: u8,
    pub weather_b: u8,
    pub blend: f32,
}

impl Default for EnvironmentState {
    fn default() -> Self {
        Self {
            hour: 12,
            minute: 0,
            weather_a: 0,
            weather_b: 0,
            blend: 0.0,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ViewSettings {
    pub all_hours: bool,
    pub all_interiors: bool,
    pub interior: i32,
    pub collision: bool,
    pub radar_art_3d: bool,
}

pub type ChangeCallback = Arc<dyn Fn() + Send + Sync>;

pub struct EngineState {
    pub game: Option<GameMount>,
    pub workspace_dir: Option<String>,
    pub document: MapDocument,
    pub scene_revision: u32,
    pub camera_revision: u32,
    pub camera: CameraState,
    pub camera_back_stack: Vec<CameraState>,
    pub selection: Vec<u64>,
    pub selection_sets: BTreeMap<String, Vec<u64>>,
    pub clipboard: Vec<PlacedObject>,
    pub pin: Option<Vec3>,
    pub ruler_end: Option<Vec3>,
    pub pin_count: usize,
    pub environment: EnvironmentState,
    pub view: ViewSettings,
    pub favourites: BTreeSet<i32>,
    pub logical_path: String,
    pub physical_path: String,
    pub agent_scope: String,
    pub transport_name: String,
    pub on_change: Option<ChangeCallback>,
}

impl Default for EngineState {
    fn default() -> Self {
        Self {
            game: None,
            workspace_dir: None,
            document: MapDocument::new("untitled", PawnFormat::Streamer),
            scene_revision: 0,
            camera_revision: 0,
            camera: CameraState::default(),
            camera_back_stack: Vec::new(),
            selection: Vec::new(),
            selection_sets: BTreeMap::new(),
            clipboard: Vec::new(),
            pin: None,
            ruler_end: None,
            pin_count: 0,
            environment: EnvironmentState::default(),
            view: ViewSettings::default(),
            favourites: BTreeSet::new(),
            logical_path: String::new(),
            physical_path: String::new(),
            agent_scope: "pawn_map".into(),
            transport_name: "unix-stream-framed-v1".into(),
            on_change: None,
        }
    }
}

impl EngineState {
    pub fn bump_scene(&mut self) {
        self.scene_revision = self.scene_revision.wrapping_add(1);
        if let Some(cb) = &self.on_change {
            cb();
        }
    }

    pub fn bump_camera(&mut self) {
        self.camera_revision = self.camera_revision.wrapping_add(1);
        if let Some(cb) = &self.on_change {
            cb();
        }
    }

    pub fn push_camera_back(&mut self) {
        self.camera_back_stack.push(self.camera.clone());
        if self.camera_back_stack.len() > 10 {
            self.camera_back_stack.remove(0);
        }
    }
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize3(v: [f64; 3]) -> [f64; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 1e-9 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0, 1.0, 0.0]
    }
}
