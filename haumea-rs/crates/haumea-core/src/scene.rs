use crate::math::{RotationDegrees, Vec3};
use serde::{Deserialize, Serialize};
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
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemovedBuilding {
    pub id: u64,
    /// `-1` removes all world buildings within `radius` of `position`.
    pub model_id: i32,
    pub position: Vec3,
    pub radius: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneSnapshot {
    pub map_name: String,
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
    AddRemoval(RemovedBuilding),
}

#[derive(Debug)]
pub struct MapDocument {
    map_name: String,
    format: PawnFormat,
    objects: Vec<PlacedObject>,
    removals: Vec<RemovedBuilding>,
    next_id: u64,
    undo_stack: Vec<UndoEntry>,
    redo_stack: Vec<UndoEntry>,
    dirty: bool,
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
            format,
            objects: Vec::new(),
            removals: Vec::new(),
            next_id: 1,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            dirty: false,
        }
    }

    pub fn snapshot(&self) -> SceneSnapshot {
        SceneSnapshot {
            map_name: self.map_name.clone(),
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

    pub fn format(&self) -> PawnFormat {
        self.format
    }

    pub fn map_name(&self) -> &str {
        &self.map_name
    }

    pub fn set_format(&mut self, format: PawnFormat) {
        if self.format != format {
            self.format = format;
            self.dirty = true;
        }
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
        let obj = PlacedObject {
            id: self.alloc_id(),
            model_id,
            position,
            rotation,
            source_degrees: None,
            draw_distance: 300.0,
            stream_distance: 300.0,
            world_id: -1,
            interior_id: -1,
            label: None,
            group: None,
            materials: Vec::new(),
        };
        self.objects.push(obj.clone());
        self.push_undo(UndoEntry::AddObject(obj.clone()));
        obj
    }

    /// Inserts an imported object without polluting the undo stack (used during file load).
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

    pub fn delete_object(&mut self, id: u64) -> Result<(), SceneError> {
        let Some(index) = self.objects.iter().position(|o| o.id == id) else {
            return Err(SceneError::NotFound(id));
        };
        let object = self.objects.remove(index);
        self.push_undo(UndoEntry::DeleteObject { index, object });
        Ok(())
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
            UndoEntry::AddRemoval(rem) => {
                self.removals.retain(|r| r.id != rem.id);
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
            UndoEntry::AddRemoval(rem) => {
                self.removals.push(rem.clone());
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
