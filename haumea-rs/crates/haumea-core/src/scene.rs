use crate::math::{RotationDegrees, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use thiserror::Error;

pub const MAX_UNDO_STEPS: usize = 128;
pub const MAX_MATERIAL_SLOTS: u8 = 16;

#[derive(Debug, Error)]
pub enum SceneError {
    #[error("object instance not found: {0}")]
    NotFound(u64),
    #[error("material slot out of range (0..15): {0}")]
    InvalidMaterialSlot(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PawnFormat {
    #[default]
    Native,
    Streamer,
}

impl PawnFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Streamer => "streamer",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ElementKind {
    #[default]
    Object,
    Vehicle,
    Pickup,
    Label,
    Actor,
    Class,
    Gangzone,
    Mapicon,
    Npc,
    Pathpoint,
    Sound,
    Checkpoint,
    Area,
}

impl ElementKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Object => "object",
            Self::Vehicle => "vehicle",
            Self::Pickup => "pickup",
            Self::Label => "label",
            Self::Actor => "actor",
            Self::Class => "class",
            Self::Gangzone => "gangzone",
            Self::Mapicon => "mapicon",
            Self::Npc => "npc",
            Self::Pathpoint => "pathpoint",
            Self::Sound => "sound",
            Self::Checkpoint => "checkpoint",
            Self::Area => "area",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "object" => Some(Self::Object),
            "vehicle" => Some(Self::Vehicle),
            "pickup" => Some(Self::Pickup),
            "label" => Some(Self::Label),
            "actor" => Some(Self::Actor),
            "class" => Some(Self::Class),
            "gangzone" => Some(Self::Gangzone),
            "mapicon" => Some(Self::Mapicon),
            "npc" => Some(Self::Npc),
            "pathpoint" => Some(Self::Pathpoint),
            "sound" => Some(Self::Sound),
            "checkpoint" => Some(Self::Checkpoint),
            "area" => Some(Self::Area),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MaterialOverride {
    Texture {
        slot: u8,
        source_model: i32,
        txd_name: String,
        texture_name: String,
        color_argb: u32,
    },
    Text {
        slot: u8,
        text: String,
        material_size: u8,
        font_face: String,
        font_size: u8,
        bold: bool,
        font_color_argb: u32,
        back_color_argb: u32,
        alignment: u8,
    },
}

impl MaterialOverride {
    pub fn slot(&self) -> u8 {
        match self {
            Self::Texture { slot, .. } | Self::Text { slot, .. } => *slot,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlacedObject {
    pub id: u64,
    #[serde(default)]
    pub kind: ElementKind,
    pub model_id: i32,
    pub position: Vec3,
    pub rotation: RotationDegrees,
    /// Preserves exact imported Euler angles until the user edits rotation,
    /// avoiding gimbal-lock drift during Pawn roundtrip.
    pub source_degrees: Option<[f64; 3]>,
    pub draw_distance: f32,
    pub stream_distance: f32,
    pub world_id: i32,
    pub interior_id: i32,
    pub label: Option<String>,
    pub group: Option<String>,
    pub materials: Vec<MaterialOverride>,
    /// Extra kind-specific properties (vehicle colors/plate, label text/color, pickup type,
    /// actor anim/health, gangzone bounds/color, checkpoint size/type, NPC skin/path, etc.).
    #[serde(default)]
    pub extra: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemovedBuilding {
    pub id: u64,
    /// `-1` removes all world buildings within `radius` of `position`.
    pub model_id: i32,
    pub position: Vec3,
    pub radius: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextDrawItem {
    pub name: String,
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub player: bool,
    pub alignment: u8,
    pub color: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneSnapshot {
    pub map_name: String,
    pub path: Option<String>,
    pub format: PawnFormat,
    pub objects: Vec<PlacedObject>,
    pub removals: Vec<RemovedBuilding>,
    pub can_undo: bool,
    pub can_redo: bool,
    pub dirty: bool,
}

#[derive(Debug, Clone)]
enum UndoEntry {
    AddObject(PlacedObject),
    DeleteObject {
        index: usize,
        object: PlacedObject,
    },
    TransformObject {
        id: u64,
        before_pos: Vec3,
        before_rot: RotationDegrees,
        before_source_degrees: Option<[f64; 3]>,
        after_pos: Vec3,
        after_rot: RotationDegrees,
    },
    SetMaterials {
        id: u64,
        before: Vec<MaterialOverride>,
        after: Vec<MaterialOverride>,
    },
    SetExtra {
        id: u64,
        before_label: Option<String>,
        before_group: Option<String>,
        before_world: i32,
        before_interior: i32,
        before_draw: f32,
        before_stream: f32,
        before_extra: BTreeMap<String, String>,
        after_label: Option<String>,
        after_group: Option<String>,
        after_world: i32,
        after_interior: i32,
        after_draw: f32,
        after_stream: f32,
        after_extra: BTreeMap<String, String>,
    },
    AddRemoval(RemovedBuilding),
    DeleteRemoval {
        index: usize,
        removal: RemovedBuilding,
    },
}

#[derive(Debug, Clone)]
pub struct ScratchSession {
    pub session_id: String,
    pub snapshot_objects: Vec<PlacedObject>,
    pub snapshot_removals: Vec<RemovedBuilding>,
    pub snapshot_next_id: u64,
    pub snapshot_dirty: bool,
}

#[derive(Debug, Clone)]
pub struct MapDocument {
    map_name: String,
    path: Option<String>,
    format: PawnFormat,
    text_encoding: String,
    objects: Vec<PlacedObject>,
    removals: Vec<RemovedBuilding>,
    textdraws: Vec<TextDrawItem>,
    next_id: u64,
    undo_stack: Vec<UndoEntry>,
    redo_stack: Vec<UndoEntry>,
    dirty: bool,
    sessions: HashMap<String, ScratchSession>,
}

impl Default for MapDocument {
    fn default() -> Self {
        Self::new("untitled", PawnFormat::Streamer)
    }
}

impl MapDocument {
    pub fn new(map_name: impl Into<String>, format: PawnFormat) -> Self {
        Self {
            map_name: map_name.into(),
            path: None,
            format,
            text_encoding: "windows-1252".into(),
            objects: Vec::new(),
            removals: Vec::new(),
            textdraws: Vec::new(),
            next_id: 1,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            dirty: false,
            sessions: HashMap::new(),
        }
    }

    pub fn snapshot(&self) -> SceneSnapshot {
        SceneSnapshot {
            map_name: self.map_name.clone(),
            path: self.path.clone(),
            format: self.format,
            objects: self.objects.clone(),
            removals: self.removals.clone(),
            can_undo: !self.undo_stack.is_empty(),
            can_redo: !self.redo_stack.is_empty(),
            dirty: self.dirty,
        }
    }

    pub fn objects(&self) -> &[PlacedObject] {
        &self.objects
    }

    pub fn objects_mut(&mut self) -> &mut [PlacedObject] {
        &mut self.objects
    }

    pub fn removals(&self) -> &[RemovedBuilding] {
        &self.removals
    }

    pub fn textdraws(&self) -> &[TextDrawItem] {
        &self.textdraws
    }

    pub fn textdraws_mut(&mut self) -> &mut Vec<TextDrawItem> {
        &mut self.textdraws
    }

    pub fn format(&self) -> PawnFormat {
        self.format
    }

    pub fn map_name(&self) -> &str {
        &self.map_name
    }

    pub fn set_map_name(&mut self, name: impl Into<String>) {
        self.map_name = name.into();
    }

    pub fn path(&self) -> Option<&str> {
        self.path.as_deref()
    }

    pub fn set_path(&mut self, path: Option<String>) {
        self.path = path;
    }

    pub fn text_encoding(&self) -> &str {
        &self.text_encoding
    }

    pub fn set_text_encoding(&mut self, enc: impl Into<String>) {
        self.text_encoding = enc.into();
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn set_format(&mut self, format: PawnFormat) {
        if self.format != format {
            self.format = format;
            self.dirty = true;
        }
    }

    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    pub fn history_summary(&self) -> Vec<(String, usize)> {
        self.undo_stack
            .iter()
            .map(|e| {
                let kind = match e {
                    UndoEntry::AddObject(_) => "add",
                    UndoEntry::DeleteObject { .. } => "delete",
                    UndoEntry::TransformObject { .. } => "transform",
                    UndoEntry::SetMaterials { .. } => "material",
                    UndoEntry::SetExtra { .. } => "properties",
                    UndoEntry::AddRemoval(_) => "remove_building",
                    UndoEntry::DeleteRemoval { .. } => "restore_building",
                };
                (kind.to_string(), 1)
            })
            .collect()
    }

    pub fn has_any_session(&self) -> bool {
        !self.sessions.is_empty()
    }

    pub fn session_for(&self, agent: &str) -> Option<&ScratchSession> {
        self.sessions.get(agent)
    }

    pub fn begin_session(&mut self, agent: &str, session_id: String) -> Result<usize, String> {
        if self.sessions.contains_key(agent) {
            return Err("an edit session is already active for this agent".into());
        }
        let count = self.objects.len();
        self.sessions.insert(
            agent.to_string(),
            ScratchSession {
                session_id,
                snapshot_objects: self.objects.clone(),
                snapshot_removals: self.removals.clone(),
                snapshot_next_id: self.next_id,
                snapshot_dirty: self.dirty,
            },
        );
        Ok(count)
    }

    pub fn commit_session(&mut self, agent: &str) -> Result<(String, usize), String> {
        let Some(sess) = self.sessions.remove(agent) else {
            return Err("no active edit session to commit".into());
        };
        Ok((sess.session_id, self.objects.len()))
    }

    pub fn rollback_session(&mut self, agent: &str) -> Result<(String, usize), String> {
        let Some(sess) = self.sessions.remove(agent) else {
            return Err("no active edit session to roll back".into());
        };
        self.objects = sess.snapshot_objects;
        self.removals = sess.snapshot_removals;
        self.next_id = sess.snapshot_next_id;
        self.dirty = sess.snapshot_dirty;
        self.undo_stack.clear();
        self.redo_stack.clear();
        Ok((sess.session_id, self.objects.len()))
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn push_undo(&mut self, entry: UndoEntry) {
        self.undo_stack.push(entry);
        if self.undo_stack.len() > MAX_UNDO_STEPS {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        self.dirty = true;
    }

    pub fn add_object(
        &mut self,
        model_id: i32,
        position: Vec3,
        rotation: RotationDegrees,
    ) -> PlacedObject {
        self.add_element(ElementKind::Object, model_id, position, rotation, BTreeMap::new())
    }

    pub fn add_element(
        &mut self,
        kind: ElementKind,
        model_id: i32,
        position: Vec3,
        rotation: RotationDegrees,
        extra: BTreeMap<String, String>,
    ) -> PlacedObject {
        let label = extra.get("name").cloned();
        let group = extra.get("group").cloned();
        let world_id = extra
            .get("world")
            .and_then(|v| v.parse::<i32>().ok())
            .unwrap_or(-1);
        let interior_id = extra
            .get("interior")
            .and_then(|v| v.parse::<i32>().ok())
            .unwrap_or(-1);
        let draw_distance = extra
            .get("draw_distance")
            .and_then(|v| v.parse::<f32>().ok())
            .unwrap_or(300.0);
        let stream_distance = extra
            .get("stream_distance")
            .and_then(|v| v.parse::<f32>().ok())
            .unwrap_or(300.0);

        let obj = PlacedObject {
            id: self.alloc_id(),
            kind,
            model_id,
            position,
            rotation,
            source_degrees: None,
            draw_distance,
            stream_distance,
            world_id,
            interior_id,
            label,
            group,
            materials: Vec::new(),
            extra,
        };
        self.objects.push(obj.clone());
        self.push_undo(UndoEntry::AddObject(obj.clone()));
        obj
    }

    /// Inserts an imported element without polluting the undo stack (used during file load).
    pub fn insert_imported_object(&mut self, mut obj: PlacedObject) -> u64 {
        let id = self.alloc_id();
        obj.id = id;
        self.objects.push(obj);
        id
    }

    pub fn insert_imported_removal(&mut self, model_id: i32, position: Vec3, radius: f32) -> u64 {
        let id = self.alloc_id();
        self.removals.push(RemovedBuilding {
            id,
            model_id,
            position,
            radius,
        });
        id
    }

    pub fn add_removal(&mut self, model_id: i32, position: Vec3, radius: f32) -> RemovedBuilding {
        let rem = RemovedBuilding {
            id: self.alloc_id(),
            model_id,
            position,
            radius,
        };
        self.removals.push(rem.clone());
        self.push_undo(UndoEntry::AddRemoval(rem.clone()));
        rem
    }

    pub fn remove_removal(&mut self, id: u64) -> Result<(), SceneError> {
        let Some(index) = self.removals.iter().position(|r| r.id == id) else {
            return Err(SceneError::NotFound(id));
        };
        let removal = self.removals.remove(index);
        self.push_undo(UndoEntry::DeleteRemoval { index, removal });
        Ok(())
    }

    pub fn update_transform(
        &mut self,
        id: u64,
        position: Vec3,
        rotation: RotationDegrees,
    ) -> Result<PlacedObject, SceneError> {
        let Some(obj) = self.objects.iter_mut().find(|o| o.id == id) else {
            return Err(SceneError::NotFound(id));
        };
        let before_pos = obj.position;
        let before_rot = obj.rotation;
        let before_source_degrees = obj.source_degrees;

        obj.position = position;
        obj.rotation = rotation;
        obj.source_degrees = None;
        let updated = obj.clone();

        self.push_undo(UndoEntry::TransformObject {
            id,
            before_pos,
            before_rot,
            before_source_degrees,
            after_pos: position,
            after_rot: rotation,
        });
        Ok(updated)
    }

    pub fn update_properties(
        &mut self,
        id: u64,
        props: &BTreeMap<String, String>,
    ) -> Result<PlacedObject, SceneError> {
        let Some(obj) = self.objects.iter_mut().find(|o| o.id == id) else {
            return Err(SceneError::NotFound(id));
        };
        let before_label = obj.label.clone();
        let before_group = obj.group.clone();
        let before_world = obj.world_id;
        let before_interior = obj.interior_id;
        let before_draw = obj.draw_distance;
        let before_stream = obj.stream_distance;
        let before_extra = obj.extra.clone();

        for (k, v) in props {
            match k.as_str() {
                "name" => obj.label = if v.is_empty() { None } else { Some(v.clone()) },
                "group" => obj.group = if v.is_empty() { None } else { Some(v.clone()) },
                "world" => {
                    if let Ok(n) = v.parse::<i32>() {
                        obj.world_id = n;
                    }
                }
                "interior" => {
                    if let Ok(n) = v.parse::<i32>() {
                        obj.interior_id = n;
                    }
                }
                "draw_distance" => {
                    if let Ok(f) = v.parse::<f32>() {
                        obj.draw_distance = f;
                    }
                }
                "stream_distance" => {
                    if let Ok(f) = v.parse::<f32>() {
                        obj.stream_distance = f;
                    }
                }
                _ => {
                    obj.extra.insert(k.clone(), v.clone());
                }
            }
        }
        let updated = obj.clone();
        self.push_undo(UndoEntry::SetExtra {
            id,
            before_label,
            before_group,
            before_world,
            before_interior,
            before_draw,
            before_stream,
            before_extra,
            after_label: updated.label.clone(),
            after_group: updated.group.clone(),
            after_world: updated.world_id,
            after_interior: updated.interior_id,
            after_draw: updated.draw_distance,
            after_stream: updated.stream_distance,
            after_extra: updated.extra.clone(),
        });
        Ok(updated)
    }

    pub fn set_material(
        &mut self,
        id: u64,
        material: MaterialOverride,
    ) -> Result<PlacedObject, SceneError> {
        if material.slot() >= MAX_MATERIAL_SLOTS {
            return Err(SceneError::InvalidMaterialSlot(material.slot()));
        }
        let Some(obj) = self.objects.iter_mut().find(|o| o.id == id) else {
            return Err(SceneError::NotFound(id));
        };
        let before = obj.materials.clone();
        obj.materials.retain(|m| m.slot() != material.slot());
        obj.materials.push(material);
        obj.materials.sort_by_key(MaterialOverride::slot);
        let after = obj.materials.clone();
        let updated = obj.clone();

        self.push_undo(UndoEntry::SetMaterials { id, before, after });
        Ok(updated)
    }

    pub fn clear_material(&mut self, id: u64, slot: i32) -> Result<PlacedObject, SceneError> {
        let Some(obj) = self.objects.iter_mut().find(|o| o.id == id) else {
            return Err(SceneError::NotFound(id));
        };
        let before = obj.materials.clone();
        if slot < 0 {
            obj.materials.clear();
        } else {
            obj.materials.retain(|m| i32::from(m.slot()) != slot);
        }
        let after = obj.materials.clone();
        let updated = obj.clone();
        self.push_undo(UndoEntry::SetMaterials { id, before, after });
        Ok(updated)
    }

    pub fn delete_object(&mut self, id: u64) -> Result<(), SceneError> {
        let Some(index) = self.objects.iter().position(|o| o.id == id) else {
            return Err(SceneError::NotFound(id));
        };
        let object = self.objects.remove(index);
        self.push_undo(UndoEntry::DeleteObject { index, object });
        Ok(())
    }

    pub fn clear_all(&mut self) -> usize {
        let count = self.objects.len();
        self.objects.clear();
        self.removals.clear();
        self.dirty = true;
        count
    }

    pub fn duplicate_object(&mut self, id: u64, offset: Vec3) -> Result<PlacedObject, SceneError> {
        let Some(src) = self.objects.iter().find(|o| o.id == id).cloned() else {
            return Err(SceneError::NotFound(id));
        };
        let copy = PlacedObject {
            id: self.alloc_id(),
            position: Vec3::new(
                src.position.x + offset.x,
                src.position.y + offset.y,
                src.position.z + offset.z,
            ),
            ..src
        };
        self.objects.push(copy.clone());
        self.push_undo(UndoEntry::AddObject(copy.clone()));
        Ok(copy)
    }

    pub fn undo(&mut self) -> bool {
        let Some(entry) = self.undo_stack.pop() else {
            return false;
        };
        match &entry {
            UndoEntry::AddObject(obj) => {
                self.objects.retain(|o| o.id != obj.id);
            }
            UndoEntry::DeleteObject { index, object } => {
                let idx = (*index).min(self.objects.len());
                self.objects.insert(idx, object.clone());
            }
            UndoEntry::TransformObject {
                id,
                before_pos,
                before_rot,
                before_source_degrees,
                ..
            } => {
                if let Some(obj) = self.objects.iter_mut().find(|o| o.id == *id) {
                    obj.position = *before_pos;
                    obj.rotation = *before_rot;
                    obj.source_degrees = *before_source_degrees;
                }
            }
            UndoEntry::SetMaterials { id, before, .. } => {
                if let Some(obj) = self.objects.iter_mut().find(|o| o.id == *id) {
                    obj.materials = before.clone();
                }
            }
            UndoEntry::SetExtra {
                id,
                before_label,
                before_group,
                before_world,
                before_interior,
                before_draw,
                before_stream,
                before_extra,
                ..
            } => {
                if let Some(obj) = self.objects.iter_mut().find(|o| o.id == *id) {
                    obj.label = before_label.clone();
                    obj.group = before_group.clone();
                    obj.world_id = *before_world;
                    obj.interior_id = *before_interior;
                    obj.draw_distance = *before_draw;
                    obj.stream_distance = *before_stream;
                    obj.extra = before_extra.clone();
                }
            }
            UndoEntry::AddRemoval(rem) => {
                self.removals.retain(|r| r.id != rem.id);
            }
            UndoEntry::DeleteRemoval { index, removal } => {
                let idx = (*index).min(self.removals.len());
                self.removals.insert(idx, removal.clone());
            }
        }
        self.redo_stack.push(entry);
        self.dirty = true;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(entry) = self.redo_stack.pop() else {
            return false;
        };
        match &entry {
            UndoEntry::AddObject(obj) => {
                self.objects.push(obj.clone());
            }
            UndoEntry::DeleteObject { object, .. } => {
                self.objects.retain(|o| o.id != object.id);
            }
            UndoEntry::TransformObject {
                id,
                after_pos,
                after_rot,
                ..
            } => {
                if let Some(obj) = self.objects.iter_mut().find(|o| o.id == *id) {
                    obj.position = *after_pos;
                    obj.rotation = *after_rot;
                    obj.source_degrees = None;
                }
            }
            UndoEntry::SetMaterials { id, after, .. } => {
                if let Some(obj) = self.objects.iter_mut().find(|o| o.id == *id) {
                    obj.materials = after.clone();
                }
            }
            UndoEntry::SetExtra {
                id,
                after_label,
                after_group,
                after_world,
                after_interior,
                after_draw,
                after_stream,
                after_extra,
                ..
            } => {
                if let Some(obj) = self.objects.iter_mut().find(|o| o.id == *id) {
                    obj.label = after_label.clone();
                    obj.group = after_group.clone();
                    obj.world_id = *after_world;
                    obj.interior_id = *after_interior;
                    obj.draw_distance = *after_draw;
                    obj.stream_distance = *after_stream;
                    obj.extra = after_extra.clone();
                }
            }
            UndoEntry::AddRemoval(rem) => {
                self.removals.push(rem.clone());
            }
            UndoEntry::DeleteRemoval { removal, .. } => {
                self.removals.retain(|r| r.id != removal.id);
            }
        }
        self.undo_stack.push(entry);
        self.dirty = true;
        true
    }

    pub fn mark_clean(&mut self) {
        self.dirty = false;
    }
}
