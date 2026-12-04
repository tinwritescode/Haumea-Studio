use crate::game::GameMount;
use crate::scene::{ElementKind, MapDocument, PawnFormat};
use serde::{Deserialize, Serialize};

pub const SA_MP_WORLD_BOUND: f64 = 20_000.0;
pub const MAX_NATIVE_OBJECTS: usize = 1000;
pub const MAX_VEHICLES: usize = 2000;
pub const MAX_PICKUPS: usize = 4096;
pub const MAX_GANGZONES: usize = 1024;
pub const MAX_MAPICONS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckSeverity {
    Error,
    Warning,
    Note,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapCheckItem {
    pub severity: CheckSeverity,
    pub category: String,
    pub text: String,
    pub instance_ids: Vec<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MapCheckReport {
    pub format: PawnFormat,
    pub errors: usize,
    pub warnings: usize,
    pub items: Vec<MapCheckItem>,
}

pub fn run_map_check(doc: &MapDocument, game: Option<&GameMount>) -> MapCheckReport {
    let mut items = Vec::new();
    let mut object_ids = Vec::new();
    let mut vehicle_ids = Vec::new();
    let mut pickup_ids = Vec::new();
    let mut gangzone_ids = Vec::new();
    let mut mapicon_ids = Vec::new();
    let mut checkpoint_ids = Vec::new();

    for obj in doc.objects() {
        match obj.kind {
            ElementKind::Object => object_ids.push(obj.id),
            ElementKind::Vehicle => vehicle_ids.push(obj.id),
            ElementKind::Pickup => pickup_ids.push(obj.id),
            ElementKind::Gangzone => gangzone_ids.push(obj.id),
            ElementKind::Mapicon => mapicon_ids.push(obj.id),
            ElementKind::Checkpoint => checkpoint_ids.push(obj.id),
            _ => {}
        }

        // Coordinate validity & bounds
        if !obj.position.x.is_finite()
            || !obj.position.y.is_finite()
            || !obj.position.z.is_finite()
        {
            items.push(MapCheckItem {
                severity: CheckSeverity::Error,
                category: "position".into(),
                text: format!("Element #{} has non-finite coordinates.", obj.id),
                instance_ids: vec![obj.id],
            });
        } else if obj.position.x.abs() > SA_MP_WORLD_BOUND
            || obj.position.y.abs() > SA_MP_WORLD_BOUND
        {
            items.push(MapCheckItem {
                severity: CheckSeverity::Warning,
                category: "position".into(),
                text: format!(
                    "Element #{} is outside the SA-MP world boundary (±20,000).",
                    obj.id
                ),
                instance_ids: vec![obj.id],
            });
        }

        // Unknown model check when game directory is mounted
        if matches!(obj.kind, ElementKind::Object | ElementKind::Vehicle)
            && let Some(mount) = game
            && obj.model_id >= 0
            && mount.get_model(obj.model_id).is_none()
        {
            items.push(MapCheckItem {
                severity: CheckSeverity::Warning,
                category: "model".into(),
                text: format!(
                    "Element #{} references model {} not found in loaded IDE files.",
                    obj.id, obj.model_id
                ),
                instance_ids: vec![obj.id],
            });
        }
    }

    if doc.format() == PawnFormat::Native && object_ids.len() > MAX_NATIVE_OBJECTS {
        items.push(MapCheckItem {
            severity: CheckSeverity::Error,
            category: "limits".into(),
            text: format!(
                "Native format supports at most {MAX_NATIVE_OBJECTS} objects (found {}); switch to streamer format.",
                object_ids.len()
            ),
            instance_ids: object_ids.iter().copied().take(16).collect(),
        });
    }

    if vehicle_ids.len() > MAX_VEHICLES {
        items.push(MapCheckItem {
            severity: CheckSeverity::Error,
            category: "limits".into(),
            text: format!(
                "SA-MP / open.mp supports at most {MAX_VEHICLES} vehicles (found {}).",
                vehicle_ids.len()
            ),
            instance_ids: vehicle_ids.iter().copied().take(16).collect(),
        });
    }

    if pickup_ids.len() > MAX_PICKUPS {
        items.push(MapCheckItem {
            severity: CheckSeverity::Error,
            category: "limits".into(),
            text: format!(
                "Pickup count {} exceeds limit {MAX_PICKUPS}.",
                pickup_ids.len()
            ),
            instance_ids: pickup_ids.iter().copied().take(16).collect(),
        });
    }

    if gangzone_ids.len() > MAX_GANGZONES {
        items.push(MapCheckItem {
            severity: CheckSeverity::Error,
            category: "limits".into(),
            text: format!(
                "GangZone count {} exceeds limit {MAX_GANGZONES}.",
                gangzone_ids.len()
            ),
            instance_ids: gangzone_ids.iter().copied().take(16).collect(),
        });
    }

    if doc.format() == PawnFormat::Native && mapicon_ids.len() > MAX_MAPICONS {
        items.push(MapCheckItem {
            severity: CheckSeverity::Warning,
            category: "limits".into(),
            text: format!(
                "Native map icons are capped at {MAX_MAPICONS} per player (found {}).",
                mapicon_ids.len()
            ),
            instance_ids: mapicon_ids.iter().copied().take(16).collect(),
        });
    }

    if doc.format() == PawnFormat::Native && !checkpoint_ids.is_empty() {
        items.push(MapCheckItem {
            severity: CheckSeverity::Error,
            category: "checkpoints".into(),
            text: "Dynamic checkpoints require streamer format (CreateDynamicCP / CreateDynamicRaceCP).".into(),
            instance_ids: checkpoint_ids,
        });
    }

    let errors = items
        .iter()
        .filter(|i| i.severity == CheckSeverity::Error)
        .count();
    let warnings = items
        .iter()
        .filter(|i| i.severity == CheckSeverity::Warning)
        .count();

    MapCheckReport {
        format: doc.format(),
        errors,
        warnings,
        items,
    }
}
