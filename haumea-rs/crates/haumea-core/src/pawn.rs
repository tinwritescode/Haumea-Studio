use crate::ipl::parse_text_ipl;
use crate::math::{RotationDegrees, Vec3, rw_quat_to_rotation_degrees};
use crate::scene::{ElementKind, MapDocument, MaterialOverride, PawnFormat, PlacedObject};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PawnImportReport {
    pub objects_imported: usize,
    pub materials_imported: usize,
    pub removals_imported: usize,
    pub unreadable_calls: usize,
    pub skipped_calls: Vec<String>,
}

pub struct PawnParseOutput {
    pub document: MapDocument,
    pub report: PawnImportReport,
}

/// Auto-detects file format (`.pwn`/`.inc`, MTA:SA `.map`, or text `.ipl`) and parses into a `MapDocument`.
pub fn parse_map_file(path: &Path, source: &str) -> PawnParseOutput {
    let map_name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("imported_map");
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let mut out = match ext.as_str() {
        "map" => parse_mta_map(map_name, source),
        "ipl" => parse_ipl_as_document(map_name, source),
        _ => parse_pawn(map_name, source),
    };
    out.document
        .set_path(Some(path.to_string_lossy().into_owned()));
    out
}

/// Parses an MTA:SA `.map` XML file (`<object>`, `<vehicle>`, `<removeWorldObject>`).
pub fn parse_mta_map(map_name: &str, source: &str) -> PawnParseOutput {
    let mut doc = MapDocument::new(map_name, PawnFormat::Streamer);
    let mut report = PawnImportReport::default();

    for raw_line in source.lines() {
        let line = raw_line.trim();
        if line.starts_with("<object ") {
            if let (Some(model), Some(x), Some(y), Some(z)) = (
                xml_attr(line, "model").and_then(|v| v.parse::<i32>().ok()),
                xml_attr(line, "posX").and_then(|v| v.parse::<f64>().ok()),
                xml_attr(line, "posY").and_then(|v| v.parse::<f64>().ok()),
                xml_attr(line, "posZ").and_then(|v| v.parse::<f64>().ok()),
            ) {
                let rx = xml_attr(line, "rotX")
                    .and_then(|v| v.parse::<f64>().ok())
                    .unwrap_or(0.0);
                let ry = xml_attr(line, "rotY")
                    .and_then(|v| v.parse::<f64>().ok())
                    .unwrap_or(0.0);
                let rz = xml_attr(line, "rotZ")
                    .and_then(|v| v.parse::<f64>().ok())
                    .unwrap_or(0.0);
                let interior = xml_attr(line, "interior")
                    .and_then(|v| v.parse::<i32>().ok())
                    .unwrap_or(-1);
                let world = xml_attr(line, "dimension")
                    .and_then(|v| v.parse::<i32>().ok())
                    .unwrap_or(-1);
                let label = xml_attr(line, "id").map(str::to_string);
                doc.insert_imported_object(PlacedObject {
                    id: 0,
                    kind: ElementKind::Object,
                    model_id: model,
                    position: Vec3::new(x, y, z),
                    rotation: RotationDegrees::new(rx, ry, rz),
                    source_degrees: Some([rx, ry, rz]),
                    draw_distance: 300.0,
                    stream_distance: 300.0,
                    world_id: world,
                    interior_id: interior,
                    label,
                    group: None,
                    materials: Vec::new(),
                    extra: BTreeMap::new(),
                });
                report.objects_imported += 1;
            }
        } else if line.starts_with("<vehicle ") {
            if let (Some(model), Some(x), Some(y), Some(z)) = (
                xml_attr(line, "model").and_then(|v| v.parse::<i32>().ok()),
                xml_attr(line, "posX").and_then(|v| v.parse::<f64>().ok()),
                xml_attr(line, "posY").and_then(|v| v.parse::<f64>().ok()),
                xml_attr(line, "posZ").and_then(|v| v.parse::<f64>().ok()),
            ) {
                let rz = xml_attr(line, "rotZ")
                    .and_then(|v| v.parse::<f64>().ok())
                    .unwrap_or(0.0);
                doc.insert_imported_object(PlacedObject {
                    id: 0,
                    kind: ElementKind::Vehicle,
                    model_id: model,
                    position: Vec3::new(x, y, z),
                    rotation: RotationDegrees::new(0.0, 0.0, rz),
                    source_degrees: Some([0.0, 0.0, rz]),
                    draw_distance: 300.0,
                    stream_distance: 300.0,
                    world_id: -1,
                    interior_id: 0,
                    label: xml_attr(line, "id").map(str::to_string),
                    group: None,
                    materials: Vec::new(),
                    extra: BTreeMap::new(),
                });
                report.objects_imported += 1;
            }
        } else if line.starts_with("<removeWorldObject ")
            && let (Some(model), Some(x), Some(y), Some(z), Some(radius)) = (
                xml_attr(line, "model").and_then(|v| v.parse::<i32>().ok()),
                xml_attr(line, "posX").and_then(|v| v.parse::<f64>().ok()),
                xml_attr(line, "posY").and_then(|v| v.parse::<f64>().ok()),
                xml_attr(line, "posZ").and_then(|v| v.parse::<f64>().ok()),
                xml_attr(line, "radius").and_then(|v| v.parse::<f32>().ok()),
            )
        {
            doc.insert_imported_removal(model, Vec3::new(x, y, z), radius);
            report.removals_imported += 1;
        }
    }

    PawnParseOutput {
        document: doc,
        report,
    }
}

fn parse_ipl_as_document(map_name: &str, source: &str) -> PawnParseOutput {
    let mut doc = MapDocument::new(map_name, PawnFormat::Streamer);
    let mut report = PawnImportReport::default();
    for inst in parse_text_ipl(source) {
        let rot = rw_quat_to_rotation_degrees(inst.rotation);
        doc.insert_imported_object(PlacedObject {
            id: 0,
            kind: ElementKind::Object,
            model_id: inst.model_id,
            position: inst.position,
            rotation: rot,
            source_degrees: None,
            draw_distance: 300.0,
            stream_distance: 300.0,
            world_id: -1,
            interior_id: inst.interior,
            label: if inst.model_name.is_empty() {
                None
            } else {
                Some(inst.model_name)
            },
            group: None,
            materials: Vec::new(),
            extra: BTreeMap::new(),
        });
        report.objects_imported += 1;
    }
    PawnParseOutput {
        document: doc,
        report,
    }
}

fn xml_attr<'a>(line: &'a str, attr: &str) -> Option<&'a str> {
    let needle = format!("{attr}=\"");
    let start = line.find(&needle)? + needle.len();
    let rest = &line[start..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

pub fn parse_pawn(map_name: &str, source: &str) -> PawnParseOutput {
    let uses_streamer = source.contains("CreateDynamicObject")
        || source.contains("SetDynamicObjectMaterial")
        || source.contains("CreateDynamicCP")
        || source.contains("CreateDynamicRaceCP")
        || source.contains("CreateDynamicPickup")
        || source.contains("CreateDynamicActor")
        || source.contains("CreateDynamic3DTextLabel")
        || source.contains("#include <streamer>");

    let mut document = MapDocument::new(
        map_name,
        if uses_streamer {
            PawnFormat::Streamer
        } else {
            PawnFormat::Native
        },
    );
    let mut report = PawnImportReport::default();
    let mut var_bindings: HashMap<String, u64> = HashMap::new();
    let mut path_names: HashMap<String, String> = HashMap::new();

    for raw_line in source.lines() {
        let (code_part, comment_part) = split_line_comment(raw_line);
        let code = code_part.trim();
        if code.is_empty() || code.starts_with('#') || code.starts_with("stock ") {
            continue;
        }

        let Some((lhs_var, func_name, args_str)) = parse_call_statement(code) else {
            continue;
        };
        let args = split_call_args(args_str);

        match func_name {
            "CreateObject" | "CreatePlayerObject" => {
                let offset = usize::from(func_name == "CreatePlayerObject");
                if let Some(obj) = parse_native_object(&args[offset.min(args.len())..], comment_part)
                {
                    let id = document.insert_imported_object(obj);
                    if let Some(var) = lhs_var {
                        var_bindings.insert(var.to_string(), id);
                    }
                    report.objects_imported += 1;
                }
            }
            "CreateDynamicObject" | "CreateDynamicObjectEx" => {
                if let Some(obj) = parse_streamer_object(&args, comment_part) {
                    let id = document.insert_imported_object(obj);
                    if let Some(var) = lhs_var {
                        var_bindings.insert(var.to_string(), id);
                    }
                    report.objects_imported += 1;
                }
            }
            "SetObjectMaterial" | "SetDynamicObjectMaterial" | "SetPlayerObjectMaterial" => {
                let offset = usize::from(func_name == "SetPlayerObjectMaterial");
                if let Some((var, mat)) = parse_material_call(&args[offset.min(args.len())..])
                    && let Some(&obj_id) = var_bindings.get(var)
                    && let Some(obj) = document.objects_mut().iter_mut().find(|o| o.id == obj_id)
                {
                    obj.materials.retain(|m| m.slot() != mat.slot());
                    obj.materials.push(mat);
                    obj.materials.sort_by_key(MaterialOverride::slot);
                    report.materials_imported += 1;
                }
            }
            "SetObjectMaterialText" | "SetPlayerObjectMaterialText" => {
                let offset = usize::from(func_name == "SetPlayerObjectMaterialText");
                if let Some((var, mat)) =
                    parse_material_text_call(&args[offset.min(args.len())..], false)
                    && let Some(&obj_id) = var_bindings.get(var)
                    && let Some(obj) = document.objects_mut().iter_mut().find(|o| o.id == obj_id)
                {
                    obj.materials.retain(|m| m.slot() != mat.slot());
                    obj.materials.push(mat);
                    obj.materials.sort_by_key(MaterialOverride::slot);
                    report.materials_imported += 1;
                }
            }
            "SetDynamicObjectMaterialText" => {
                if let Some((var, mat)) = parse_material_text_call(&args, true)
                    && let Some(&obj_id) = var_bindings.get(var)
                    && let Some(obj) = document.objects_mut().iter_mut().find(|o| o.id == obj_id)
                {
                    obj.materials.retain(|m| m.slot() != mat.slot());
                    obj.materials.push(mat);
                    obj.materials.sort_by_key(MaterialOverride::slot);
                    report.materials_imported += 1;
                }
            }
            "RemoveBuildingForPlayer" => {
                if args.len() >= 6
                    && let (Some(model_id), Some(x), Some(y), Some(z), Some(radius)) = (
                        parse_i32(args[1]),
                        parse_f64(args[2]),
                        parse_f64(args[3]),
                        parse_f64(args[4]),
                        parse_f64(args[5]),
                    )
                {
                    document.insert_imported_removal(model_id, Vec3::new(x, y, z), radius as f32);
                    report.removals_imported += 1;
                }
            }
            "AddStaticVehicle" | "AddStaticVehicleEx" | "CreateVehicle" => {
                if args.len() >= 7
                    && let (Some(model_id), Some(x), Some(y), Some(z), Some(angle)) = (
                        parse_i32(args[0]),
                        parse_f64(args[1]),
                        parse_f64(args[2]),
                        parse_f64(args[3]),
                        parse_f64(args[4]),
                    )
                {
                    let (label, group) = parse_comment_meta(comment_part);
                    let mut extra = BTreeMap::new();
                    extra.insert("color1".into(), args[5].to_string());
                    extra.insert("color2".into(), args[6].to_string());
                    if let Some(respawn) = args.get(7) {
                        extra.insert("respawn_delay".into(), (*respawn).to_string());
                    }
                    let id = document.insert_imported_object(PlacedObject {
                        id: 0,
                        kind: ElementKind::Vehicle,
                        model_id,
                        position: Vec3::new(x, y, z),
                        rotation: RotationDegrees::new(0.0, 0.0, angle),
                        source_degrees: Some([0.0, 0.0, angle]),
                        draw_distance: 300.0,
                        stream_distance: 300.0,
                        world_id: 0,
                        interior_id: 0,
                        label,
                        group,
                        materials: Vec::new(),
                        extra,
                    });
                    if let Some(var) = lhs_var {
                        var_bindings.insert(var.to_string(), id);
                    }
                    report.objects_imported += 1;
                }
            }
            "LinkVehicleToInterior" => {
                if args.len() >= 2
                    && let (Some(&id), Some(int_id)) =
                        (var_bindings.get(args[0].trim()), parse_i32(args[1]))
                    && let Some(obj) = document.objects_mut().iter_mut().find(|o| o.id == id)
                {
                    obj.interior_id = int_id;
                }
            }
            "SetVehicleVirtualWorld" => {
                if args.len() >= 2
                    && let (Some(&id), Some(vw)) =
                        (var_bindings.get(args[0].trim()), parse_i32(args[1]))
                    && let Some(obj) = document.objects_mut().iter_mut().find(|o| o.id == id)
                {
                    obj.world_id = vw;
                }
            }
            "SetVehicleNumberPlate" => {
                if args.len() >= 2
                    && let (Some(&id), Some(plate)) =
                        (var_bindings.get(args[0].trim()), parse_pawn_string(args[1]))
                    && let Some(obj) = document.objects_mut().iter_mut().find(|o| o.id == id)
                {
                    obj.extra.insert("plate".into(), plate);
                }
            }
            "CreatePickup" | "AddStaticPickup" | "CreateDynamicPickup" => {
                if args.len() >= 5
                    && let (Some(model_id), Some(ptype), Some(x), Some(y), Some(z)) = (
                        parse_i32(args[0]),
                        parse_i32(args[1]),
                        parse_f64(args[2]),
                        parse_f64(args[3]),
                        parse_f64(args[4]),
                    )
                {
                    let (label, group) = parse_comment_meta(comment_part);
                    let mut extra = BTreeMap::new();
                    extra.insert("pickup_type".into(), ptype.to_string());
                    let world_id = args.get(5).and_then(|s| parse_i32(s)).unwrap_or(-1);
                    let interior_id = args.get(6).and_then(|s| parse_i32(s)).unwrap_or(-1);
                    let id = document.insert_imported_object(PlacedObject {
                        id: 0,
                        kind: ElementKind::Pickup,
                        model_id,
                        position: Vec3::new(x, y, z),
                        rotation: RotationDegrees::default(),
                        source_degrees: None,
                        draw_distance: 100.0,
                        stream_distance: 100.0,
                        world_id,
                        interior_id,
                        label,
                        group,
                        materials: Vec::new(),
                        extra,
                    });
                    if let Some(var) = lhs_var {
                        var_bindings.insert(var.to_string(), id);
                    }
                    report.objects_imported += 1;
                }
            }
            "Create3DTextLabel" | "CreateDynamic3DTextLabel" => {
                if args.len() >= 6
                    && let (Some(text), Some(color), Some(x), Some(y), Some(z), Some(dd)) = (
                        parse_pawn_string(args[0]),
                        parse_u32(args[1]),
                        parse_f64(args[2]),
                        parse_f64(args[3]),
                        parse_f64(args[4]),
                        parse_f64(args[5]),
                    )
                {
                    let (label, group) = parse_comment_meta(comment_part);
                    let mut extra = BTreeMap::new();
                    extra.insert("text".into(), text);
                    extra.insert("color".into(), format!("0x{color:08X}"));
                    let id = document.insert_imported_object(PlacedObject {
                        id: 0,
                        kind: ElementKind::Label,
                        model_id: 1239,
                        position: Vec3::new(x, y, z),
                        rotation: RotationDegrees::default(),
                        source_degrees: None,
                        draw_distance: dd as f32,
                        stream_distance: dd as f32,
                        world_id: -1,
                        interior_id: -1,
                        label,
                        group,
                        materials: Vec::new(),
                        extra,
                    });
                    if let Some(var) = lhs_var {
                        var_bindings.insert(var.to_string(), id);
                    }
                    report.objects_imported += 1;
                }
            }
            "CreateActor" | "CreateDynamicActor" => {
                if args.len() >= 5
                    && let (Some(skin), Some(x), Some(y), Some(z), Some(angle)) = (
                        parse_i32(args[0]),
                        parse_f64(args[1]),
                        parse_f64(args[2]),
                        parse_f64(args[3]),
                        parse_f64(args[4]),
                    )
                {
                    let (label, group) = parse_comment_meta(comment_part);
                    let mut extra = BTreeMap::new();
                    extra.insert("skin".into(), skin.to_string());
                    let id = document.insert_imported_object(PlacedObject {
                        id: 0,
                        kind: ElementKind::Actor,
                        model_id: skin,
                        position: Vec3::new(x, y, z),
                        rotation: RotationDegrees::new(0.0, 0.0, angle),
                        source_degrees: Some([0.0, 0.0, angle]),
                        draw_distance: 200.0,
                        stream_distance: 200.0,
                        world_id: 0,
                        interior_id: -1,
                        label,
                        group,
                        materials: Vec::new(),
                        extra,
                    });
                    if let Some(var) = lhs_var {
                        var_bindings.insert(var.to_string(), id);
                    }
                    report.objects_imported += 1;
                }
            }
            "ApplyActorAnimation" | "ApplyDynamicActorAnimation" => {
                if args.len() >= 3
                    && let (Some(&id), Some(lib), Some(name)) = (
                        var_bindings.get(args[0].trim()),
                        parse_pawn_string(args[1]),
                        parse_pawn_string(args[2]),
                    )
                    && let Some(obj) = document.objects_mut().iter_mut().find(|o| o.id == id)
                {
                    obj.extra.insert("anim_lib".into(), lib);
                    obj.extra.insert("anim_name".into(), name);
                }
            }
            "AddPlayerClass" | "AddPlayerClassEx" => {
                let off = usize::from(func_name == "AddPlayerClassEx");
                if args.len() >= off + 5
                    && let (Some(skin), Some(x), Some(y), Some(z), Some(angle)) = (
                        parse_i32(args[off]),
                        parse_f64(args[off + 1]),
                        parse_f64(args[off + 2]),
                        parse_f64(args[off + 3]),
                        parse_f64(args[off + 4]),
                    )
                {
                    let mut extra = BTreeMap::new();
                    extra.insert("skin".into(), skin.to_string());
                    if off == 1 {
                        extra.insert("team".into(), args[0].to_string());
                    }
                    document.insert_imported_object(PlacedObject {
                        id: 0,
                        kind: ElementKind::Class,
                        model_id: skin,
                        position: Vec3::new(x, y, z),
                        rotation: RotationDegrees::new(0.0, 0.0, angle),
                        source_degrees: Some([0.0, 0.0, angle]),
                        draw_distance: 0.0,
                        stream_distance: 0.0,
                        world_id: 0,
                        interior_id: 0,
                        label: None,
                        group: None,
                        materials: Vec::new(),
                        extra,
                    });
                    report.objects_imported += 1;
                }
            }
            "GangZoneCreate" => {
                if args.len() >= 4
                    && let (Some(minx), Some(miny), Some(maxx), Some(maxy)) = (
                        parse_f64(args[0]),
                        parse_f64(args[1]),
                        parse_f64(args[2]),
                        parse_f64(args[3]),
                    )
                {
                    let mut extra = BTreeMap::new();
                    extra.insert("min_x".into(), format!("{minx:.6}"));
                    extra.insert("min_y".into(), format!("{miny:.6}"));
                    extra.insert("max_x".into(), format!("{maxx:.6}"));
                    extra.insert("max_y".into(), format!("{maxy:.6}"));
                    let (comment_label, group) = parse_comment_meta(comment_part);
                    let id = document.insert_imported_object(PlacedObject {
                        id: 0,
                        kind: ElementKind::Gangzone,
                        model_id: 0,
                        position: Vec3::new((minx + maxx) * 0.5, (miny + maxy) * 0.5, 0.0),
                        rotation: RotationDegrees::default(),
                        source_degrees: None,
                        draw_distance: 0.0,
                        stream_distance: 0.0,
                        world_id: -1,
                        interior_id: -1,
                        label: comment_label.or_else(|| lhs_var.map(str::to_string)),
                        group,
                        materials: Vec::new(),
                        extra,
                    });
                    if let Some(var) = lhs_var {
                        var_bindings.insert(var.to_string(), id);
                    }
                    report.objects_imported += 1;
                }
            }
            "GangZoneShowForPlayer" | "GangZoneShowForAll" => {
                let idx = usize::from(func_name == "GangZoneShowForPlayer");
                if args.len() >= idx + 2
                    && let (Some(&id), Some(color)) =
                        (var_bindings.get(args[idx].trim()), parse_u32(args[idx + 1]))
                    && let Some(obj) = document.objects_mut().iter_mut().find(|o| o.id == id)
                {
                    obj.extra.insert("color".into(), format!("0x{color:08X}"));
                }
            }
            "SetPlayerMapIcon" | "CreateDynamicMapIcon" => {
                let (x_i, type_i) = if func_name == "SetPlayerMapIcon" {
                    (2, 5)
                } else {
                    (0, 3)
                };
                if args.len() > type_i
                    && let (Some(x), Some(y), Some(z), Some(icon_type)) = (
                        parse_f64(args[x_i]),
                        parse_f64(args[x_i + 1]),
                        parse_f64(args[x_i + 2]),
                        parse_i32(args[type_i]),
                    )
                {
                    let mut extra = BTreeMap::new();
                    extra.insert("icon_type".into(), icon_type.to_string());
                    if let Some(col) = args.get(type_i + 1).and_then(|s| parse_u32(s)) {
                        extra.insert("color".into(), format!("0x{col:08X}"));
                    }
                    document.insert_imported_object(PlacedObject {
                        id: 0,
                        kind: ElementKind::Mapicon,
                        model_id: icon_type,
                        position: Vec3::new(x, y, z),
                        rotation: RotationDegrees::default(),
                        source_degrees: None,
                        draw_distance: 200.0,
                        stream_distance: 200.0,
                        world_id: -1,
                        interior_id: -1,
                        label: None,
                        group: None,
                        materials: Vec::new(),
                        extra,
                    });
                    report.objects_imported += 1;
                }
            }
            "CreateDynamicCP" | "CreateDynamicRaceCP" => {
                let is_race = func_name == "CreateDynamicRaceCP";
                let (x, y, z, size) = if is_race && args.len() >= 8 {
                    (
                        parse_f64(args[1]),
                        parse_f64(args[2]),
                        parse_f64(args[3]),
                        parse_f64(args[7]),
                    )
                } else if !is_race && args.len() >= 4 {
                    (
                        parse_f64(args[0]),
                        parse_f64(args[1]),
                        parse_f64(args[2]),
                        parse_f64(args[3]),
                    )
                } else {
                    (None, None, None, None)
                };
                if let (Some(x), Some(y), Some(z), Some(size)) = (x, y, z, size) {
                    let mut extra = BTreeMap::new();
                    extra.insert("size".into(), format!("{size:.2}"));
                    extra.insert(
                        "checkpoint_kind".into(),
                        if is_race { "race" } else { "normal" }.into(),
                    );
                    if is_race {
                        extra.insert("race_type".into(), args[0].to_string());
                        extra.insert("next_x".into(), args[4].to_string());
                        extra.insert("next_y".into(), args[5].to_string());
                        extra.insert("next_z".into(), args[6].to_string());
                    }
                    let (comment_label, group) = parse_comment_meta(comment_part);
                    document.insert_imported_object(PlacedObject {
                        id: 0,
                        kind: ElementKind::Checkpoint,
                        model_id: 1317,
                        position: Vec3::new(x, y, z),
                        rotation: RotationDegrees::default(),
                        source_degrees: None,
                        draw_distance: 0.0,
                        stream_distance: 200.0,
                        world_id: -1,
                        interior_id: -1,
                        label: comment_label.or_else(|| lhs_var.map(str::to_string)),
                        group,
                        materials: Vec::new(),
                        extra,
                    });
                    report.objects_imported += 1;
                }
            }
            "PlayAudioStreamForPlayer" | "PlayerPlaySound" => {
                if func_name == "PlayAudioStreamForPlayer"
                    && args.len() >= 6
                    && let (Some(url), Some(x), Some(y), Some(z), Some(dist)) = (
                        parse_pawn_string(args[1]),
                        parse_f64(args[2]),
                        parse_f64(args[3]),
                        parse_f64(args[4]),
                        parse_f64(args[5]),
                    )
                {
                    let mut extra = BTreeMap::new();
                    extra.insert("url".into(), url);
                    extra.insert("radius".into(), format!("{dist:.2}"));
                    document.insert_imported_object(PlacedObject {
                        id: 0,
                        kind: ElementKind::Sound,
                        model_id: 2232,
                        position: Vec3::new(x, y, z),
                        rotation: RotationDegrees::default(),
                        source_degrees: None,
                        draw_distance: 0.0,
                        stream_distance: 0.0,
                        world_id: -1,
                        interior_id: -1,
                        label: None,
                        group: None,
                        materials: Vec::new(),
                        extra,
                    });
                    report.objects_imported += 1;
                }
            }
            "NPC_CreatePath" => {
                if let Some(var) = lhs_var {
                    path_names.insert(var.to_string(), var.to_string());
                }
            }
            "NPC_AddPointToPath" => {
                if args.len() >= 4
                    && let (Some(x), Some(y), Some(z)) =
                        (parse_f64(args[1]), parse_f64(args[2]), parse_f64(args[3]))
                {
                    let path_var = args[0].trim();
                    let mut extra = BTreeMap::new();
                    extra.insert(
                        "path".into(),
                        path_names
                            .get(path_var)
                            .cloned()
                            .unwrap_or_else(|| path_var.to_string()),
                    );
                    if let Some(r) = args.get(4) {
                        extra.insert("stop_range".into(), (*r).to_string());
                    }
                    document.insert_imported_object(PlacedObject {
                        id: 0,
                        kind: ElementKind::Pathpoint,
                        model_id: 1318,
                        position: Vec3::new(x, y, z),
                        rotation: RotationDegrees::default(),
                        source_degrees: None,
                        draw_distance: 0.0,
                        stream_distance: 0.0,
                        world_id: -1,
                        interior_id: -1,
                        label: None,
                        group: None,
                        materials: Vec::new(),
                        extra,
                    });
                    report.objects_imported += 1;
                }
            }
            "NPC_Create" => {
                if let Some(npc_name) = args.first().and_then(|s| parse_pawn_string(s)) {
                    let mut extra = BTreeMap::new();
                    extra.insert("npc_name".into(), npc_name.clone());
                    let id = document.insert_imported_object(PlacedObject {
                        id: 0,
                        kind: ElementKind::Npc,
                        model_id: 0,
                        position: Vec3::default(),
                        rotation: RotationDegrees::default(),
                        source_degrees: None,
                        draw_distance: 0.0,
                        stream_distance: 0.0,
                        world_id: 0,
                        interior_id: 0,
                        label: Some(npc_name),
                        group: None,
                        materials: Vec::new(),
                        extra,
                    });
                    if let Some(var) = lhs_var {
                        var_bindings.insert(var.to_string(), id);
                    }
                    report.objects_imported += 1;
                }
            }
            "NPC_SetSkin" => {
                if args.len() >= 2
                    && let (Some(&id), Some(skin)) =
                        (var_bindings.get(args[0].trim()), parse_i32(args[1]))
                    && let Some(obj) = document.objects_mut().iter_mut().find(|o| o.id == id)
                {
                    obj.model_id = skin;
                    obj.extra.insert("skin".into(), skin.to_string());
                }
            }
            "NPC_SetPos" => {
                if args.len() >= 4
                    && let (Some(&id), Some(x), Some(y), Some(z)) = (
                        var_bindings.get(args[0].trim()),
                        parse_f64(args[1]),
                        parse_f64(args[2]),
                        parse_f64(args[3]),
                    )
                    && let Some(obj) = document.objects_mut().iter_mut().find(|o| o.id == id)
                {
                    obj.position = Vec3::new(x, y, z);
                }
            }
            "NPC_SetFacingAngle" => {
                if args.len() >= 2
                    && let (Some(&id), Some(ang)) =
                        (var_bindings.get(args[0].trim()), parse_f64(args[1]))
                    && let Some(obj) = document.objects_mut().iter_mut().find(|o| o.id == id)
                {
                    obj.rotation.z = ang;
                }
            }
            "CreateDynamicCircle"
            | "CreateDynamicCylinder"
            | "CreateDynamicSphere"
            | "CreateDynamicRectangle"
            | "CreateDynamicCuboid"
            | "CreateDynamicCube" => {
                if args.len() >= 3
                    && let (Some(x), Some(y)) = (parse_f64(args[0]), parse_f64(args[1]))
                {
                    let z = if func_name == "CreateDynamicCircle"
                        || func_name == "CreateDynamicRectangle"
                    {
                        0.0
                    } else {
                        parse_f64(args[2]).unwrap_or(0.0)
                    };
                    let mut extra = BTreeMap::new();
                    extra.insert("area_shape".into(), func_name.to_string());
                    let id = document.insert_imported_object(PlacedObject {
                        id: 0,
                        kind: ElementKind::Area,
                        model_id: 0,
                        position: Vec3::new(x, y, z),
                        rotation: RotationDegrees::default(),
                        source_degrees: None,
                        draw_distance: 0.0,
                        stream_distance: 0.0,
                        world_id: -1,
                        interior_id: -1,
                        label: lhs_var.map(str::to_string),
                        group: None,
                        materials: Vec::new(),
                        extra,
                    });
                    if let Some(var) = lhs_var {
                        var_bindings.insert(var.to_string(), id);
                    }
                    report.objects_imported += 1;
                }
            }
            other => {
                if other.starts_with("Create")
                    || other.starts_with("AddStatic")
                    || other.starts_with("AddPlayer")
                    || other.starts_with("GangZone")
                {
                    report.skipped_calls.push(other.to_string());
                }
            }
        }
    }

    PawnParseOutput { document, report }
}

pub fn export_pawn(doc: &MapDocument) -> String {
    let mut out = String::new();
    let ident = sanitize_ident(doc.map_name());

    let _ = writeln!(out, "// Generated by Haumea Studio (Rust core)");
    let _ = writeln!(out, "#tryinclude <open.mp>");
    let _ = writeln!(out, "#if !defined _INC_open_mp");
    let _ = writeln!(out, "    #include <a_samp>");
    let _ = writeln!(out, "#endif");
    if doc.format() == PawnFormat::Streamer {
        let _ = writeln!(out, "#include <streamer>");
    }
    let _ = writeln!(out);

    if !doc.removals().is_empty() {
        let _ = writeln!(
            out,
            "stock Haumea_{ident}_RemoveWorldObjectsForPlayer(playerid)"
        );
        let _ = writeln!(out, "{{");
        for r in doc.removals() {
            let _ = writeln!(
                out,
                "\tRemoveBuildingForPlayer(playerid, {}, {:.6}, {:.6}, {:.6}, {:.2});",
                r.model_id, r.position.x, r.position.y, r.position.z, r.radius
            );
        }
        let _ = writeln!(out, "}}");
        let _ = writeln!(out);
    }

    let _ = writeln!(out, "stock Haumea_{ident}_CreateObjects()");
    let _ = writeln!(out, "{{");

    let needs_tmp = doc
        .objects()
        .iter()
        .any(|o| o.kind == ElementKind::Object && !o.materials.is_empty());
    if needs_tmp {
        match doc.format() {
            PawnFormat::Native => {
                let _ = writeln!(out, "\tnew tmpobjid;");
            }
            PawnFormat::Streamer => {
                let _ = writeln!(out, "\tnew STREAMER_TAG_OBJECT:tmpobjid;");
            }
        }
    }

    let mut emitted_paths: HashMap<String, String> = HashMap::new();
    let mut npc_counter = 0usize;
    for obj in doc.objects() {
        write_element_call(&mut out, doc.format(), obj, &mut emitted_paths, &mut npc_counter);
    }

    let _ = writeln!(out, "}}");
    out
}

fn write_element_call(
    out: &mut String,
    format: PawnFormat,
    obj: &PlacedObject,
    emitted_paths: &mut HashMap<String, String>,
    npc_counter: &mut usize,
) {
    let comment = format_object_comment(obj);
    match obj.kind {
        ElementKind::Object => {
            let [rx, ry, rz] = obj
                .source_degrees
                .unwrap_or([obj.rotation.x, obj.rotation.y, obj.rotation.z]);
            let assign = if obj.materials.is_empty() {
                ""
            } else {
                "tmpobjid = "
            };
            match format {
                PawnFormat::Native => {
                    if (obj.draw_distance - 0.0).abs() > 1e-3
                        && (obj.draw_distance - 300.0).abs() > 1e-3
                    {
                        let _ = writeln!(
                            out,
                            "\t{assign}CreateObject({}, {:.6}, {:.6}, {:.6}, {:.6}, {:.6}, {:.6}, {:.2});{comment}",
                            obj.model_id,
                            obj.position.x,
                            obj.position.y,
                            obj.position.z,
                            rx,
                            ry,
                            rz,
                            obj.draw_distance
                        );
                    } else {
                        let _ = writeln!(
                            out,
                            "\t{assign}CreateObject({}, {:.6}, {:.6}, {:.6}, {:.6}, {:.6}, {:.6});{comment}",
                            obj.model_id,
                            obj.position.x,
                            obj.position.y,
                            obj.position.z,
                            rx,
                            ry,
                            rz
                        );
                    }
                }
                PawnFormat::Streamer => {
                    let _ = writeln!(
                        out,
                        "\t{assign}CreateDynamicObject({}, {:.6}, {:.6}, {:.6}, {:.6}, {:.6}, {:.6}, {}, {}, -1, {:.2}, {:.2});{comment}",
                        obj.model_id,
                        obj.position.x,
                        obj.position.y,
                        obj.position.z,
                        rx,
                        ry,
                        rz,
                        obj.world_id,
                        obj.interior_id,
                        obj.stream_distance,
                        obj.draw_distance
                    );
                }
            }
            for mat in &obj.materials {
                write_material_call(out, format, mat);
            }
        }
        ElementKind::Vehicle => {
            let c1 = obj.extra.get("color1").map(String::as_str).unwrap_or("-1");
            let c2 = obj.extra.get("color2").map(String::as_str).unwrap_or("-1");
            let respawn = obj
                .extra
                .get("respawn_delay")
                .map(String::as_str)
                .unwrap_or("-1");
            let _ = writeln!(
                out,
                "\tCreateVehicle({}, {:.6}, {:.6}, {:.6}, {:.6}, {c1}, {c2}, {respawn});{comment}",
                obj.model_id, obj.position.x, obj.position.y, obj.position.z, obj.rotation.z
            );
        }
        ElementKind::Pickup => {
            let ptype = obj
                .extra
                .get("pickup_type")
                .map(String::as_str)
                .unwrap_or("2");
            match format {
                PawnFormat::Native => {
                    let _ = writeln!(
                        out,
                        "\tCreatePickup({}, {ptype}, {:.6}, {:.6}, {:.6}, {});{comment}",
                        obj.model_id, obj.position.x, obj.position.y, obj.position.z, obj.world_id
                    );
                }
                PawnFormat::Streamer => {
                    let _ = writeln!(
                        out,
                        "\tCreateDynamicPickup({}, {ptype}, {:.6}, {:.6}, {:.6}, {}, {}, -1, {:.2});{comment}",
                        obj.model_id,
                        obj.position.x,
                        obj.position.y,
                        obj.position.z,
                        obj.world_id,
                        obj.interior_id,
                        obj.stream_distance
                    );
                }
            }
        }
        ElementKind::Label => {
            let text = obj.extra.get("text").map(String::as_str).unwrap_or("Label");
            let color = obj
                .extra
                .get("color")
                .map(String::as_str)
                .unwrap_or("0xFFFFFFFF");
            match format {
                PawnFormat::Native => {
                    let _ = writeln!(
                        out,
                        "\tCreate3DTextLabel(\"{}\", {color}, {:.6}, {:.6}, {:.6}, {:.2}, {}, 1);{comment}",
                        escape_pawn_string(text),
                        obj.position.x,
                        obj.position.y,
                        obj.position.z,
                        obj.draw_distance.max(10.0),
                        obj.world_id
                    );
                }
                PawnFormat::Streamer => {
                    let _ = writeln!(
                        out,
                        "\tCreateDynamic3DTextLabel(\"{}\", {color}, {:.6}, {:.6}, {:.6}, {:.2}, INVALID_PLAYER_ID, INVALID_VEHICLE_ID, 1, {}, {}, -1, {:.2});{comment}",
                        escape_pawn_string(text),
                        obj.position.x,
                        obj.position.y,
                        obj.position.z,
                        obj.draw_distance.max(10.0),
                        obj.world_id,
                        obj.interior_id,
                        obj.stream_distance.max(20.0)
                    );
                }
            }
        }
        ElementKind::Actor => {
            match format {
                PawnFormat::Native => {
                    let _ = writeln!(
                        out,
                        "\tCreateActor({}, {:.6}, {:.6}, {:.6}, {:.6});{comment}",
                        obj.model_id,
                        obj.position.x,
                        obj.position.y,
                        obj.position.z,
                        obj.rotation.z
                    );
                }
                PawnFormat::Streamer => {
                    let _ = writeln!(
                        out,
                        "\tCreateDynamicActor({}, {:.6}, {:.6}, {:.6}, {:.6}, 1, 100.00, {}, {}, -1, {:.2});{comment}",
                        obj.model_id,
                        obj.position.x,
                        obj.position.y,
                        obj.position.z,
                        obj.rotation.z,
                        obj.world_id,
                        obj.interior_id,
                        obj.stream_distance.max(200.0)
                    );
                }
            }
        }
        ElementKind::Class => {
            let _ = writeln!(
                out,
                "\tAddPlayerClass({}, {:.6}, {:.6}, {:.6}, {:.6}, 0, 0, 0, 0, 0, 0);{comment}",
                obj.model_id, obj.position.x, obj.position.y, obj.position.z, obj.rotation.z
            );
        }
        ElementKind::Gangzone => {
            let minx = obj
                .extra
                .get("min_x")
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(obj.position.x - 10.0);
            let miny = obj
                .extra
                .get("min_y")
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(obj.position.y - 10.0);
            let maxx = obj
                .extra
                .get("max_x")
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(obj.position.x + 10.0);
            let maxy = obj
                .extra
                .get("max_y")
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(obj.position.y + 10.0);
            let _ = writeln!(
                out,
                "\tGangZoneCreate({minx:.6}, {miny:.6}, {maxx:.6}, {maxy:.6});{comment}"
            );
        }
        ElementKind::Mapicon => {
            let icon_type = obj
                .extra
                .get("icon_type")
                .and_then(|s| s.parse::<i32>().ok())
                .unwrap_or(obj.model_id);
            let color = obj
                .extra
                .get("color")
                .map(String::as_str)
                .unwrap_or("0x00000000");
            let _ = writeln!(
                out,
                "\tCreateDynamicMapIcon({:.6}, {:.6}, {:.6}, {icon_type}, {color}, {}, {}, -1, {:.2});{comment}",
                obj.position.x,
                obj.position.y,
                obj.position.z,
                obj.world_id,
                obj.interior_id,
                obj.stream_distance.max(200.0)
            );
        }
        ElementKind::Checkpoint => {
            let size = obj.extra.get("size").map(String::as_str).unwrap_or("3.00");
            if obj.extra.get("checkpoint_kind").map(String::as_str) == Some("race") {
                let rtype = obj.extra.get("race_type").map(String::as_str).unwrap_or("0");
                let nx = obj.extra.get("next_x").map(String::as_str).unwrap_or("0.0");
                let ny = obj.extra.get("next_y").map(String::as_str).unwrap_or("0.0");
                let nz = obj.extra.get("next_z").map(String::as_str).unwrap_or("0.0");
                let _ = writeln!(
                    out,
                    "\tCreateDynamicRaceCP({rtype}, {:.6}, {:.6}, {:.6}, {nx}, {ny}, {nz}, {size});{comment}",
                    obj.position.x, obj.position.y, obj.position.z
                );
            } else {
                let _ = writeln!(
                    out,
                    "\tCreateDynamicCP({:.6}, {:.6}, {:.6}, {size}, {}, {}, -1, {:.2});{comment}",
                    obj.position.x,
                    obj.position.y,
                    obj.position.z,
                    obj.world_id,
                    obj.interior_id,
                    obj.stream_distance.max(200.0)
                );
            }
        }
        ElementKind::Npc => {
            let npc_name = obj
                .extra
                .get("npc_name")
                .or(obj.label.as_ref())
                .map(String::as_str)
                .unwrap_or("Bot");
            let idx = *npc_counter;
            *npc_counter += 1;
            let var = format!("npc_{idx}");
            let _ = writeln!(
                out,
                "\tnew {var} = NPC_Create(\"{}\");",
                escape_pawn_string(npc_name)
            );
            let _ = writeln!(out, "\tNPC_Spawn({var});");
            let _ = writeln!(out, "\tNPC_SetSkin({var}, {});", obj.model_id);
            let _ = writeln!(
                out,
                "\tNPC_SetPos({var}, {:.6}, {:.6}, {:.6});",
                obj.position.x, obj.position.y, obj.position.z
            );
            let _ = writeln!(out, "\tNPC_SetFacingAngle({var}, {:.6});", obj.rotation.z);
        }
        ElementKind::Pathpoint => {
            let path_key = obj
                .extra
                .get("path")
                .map(String::as_str)
                .unwrap_or("path_0")
                .to_string();
            let path_var = if let Some(v) = emitted_paths.get(&path_key) {
                v.clone()
            } else {
                let v = format!("npc_path_{}", emitted_paths.len());
                let _ = writeln!(out, "\tnew {v} = NPC_CreatePath();");
                emitted_paths.insert(path_key, v.clone());
                v
            };
            let stop = obj
                .extra
                .get("stop_range")
                .map(String::as_str)
                .unwrap_or("0.50");
            let _ = writeln!(
                out,
                "\tNPC_AddPointToPath({path_var}, {:.6}, {:.6}, {:.6}, {stop});",
                obj.position.x, obj.position.y, obj.position.z
            );
        }
        ElementKind::Sound => {
            let url = obj
                .extra
                .get("url")
                .map(String::as_str)
                .unwrap_or("http://example.com/audio.mp3");
            let radius = obj
                .extra
                .get("radius")
                .map(String::as_str)
                .unwrap_or("40.00");
            let _ = writeln!(
                out,
                "\tPlayAudioStreamForPlayer(0, \"{}\", {:.6}, {:.6}, {:.6}, {radius}, true);{comment}",
                escape_pawn_string(url),
                obj.position.x,
                obj.position.y,
                obj.position.z
            );
        }
        ElementKind::Area => {
            let radius = obj
                .extra
                .get("radius")
                .map(String::as_str)
                .unwrap_or("10.00");
            let _ = writeln!(
                out,
                "\tCreateDynamicSphere({:.6}, {:.6}, {:.6}, {radius}, {}, {});{comment}",
                obj.position.x, obj.position.y, obj.position.z, obj.world_id, obj.interior_id
            );
        }
    }
}

fn write_material_call(out: &mut String, format: PawnFormat, mat: &MaterialOverride) {
    match (format, mat) {
        (
            PawnFormat::Native,
            MaterialOverride::Texture {
                slot,
                source_model,
                txd_name,
                texture_name,
                color_argb,
            },
        ) => {
            let _ = writeln!(
                out,
                "\tSetObjectMaterial(tmpobjid, {slot}, {source_model}, \"{}\", \"{}\", 0x{color_argb:08X});",
                escape_pawn_string(txd_name),
                escape_pawn_string(texture_name)
            );
        }
        (
            PawnFormat::Streamer,
            MaterialOverride::Texture {
                slot,
                source_model,
                txd_name,
                texture_name,
                color_argb,
            },
        ) => {
            let _ = writeln!(
                out,
                "\tSetDynamicObjectMaterial(tmpobjid, {slot}, {source_model}, \"{}\", \"{}\", 0x{color_argb:08X});",
                escape_pawn_string(txd_name),
                escape_pawn_string(texture_name)
            );
        }
        (
            PawnFormat::Native,
            MaterialOverride::Text {
                slot,
                text,
                material_size,
                font_face,
                font_size,
                bold,
                font_color_argb,
                back_color_argb,
                alignment,
            },
        ) => {
            let _ = writeln!(
                out,
                "\tSetObjectMaterialText(tmpobjid, \"{}\", {slot}, {material_size}, \"{}\", {font_size}, {}, 0x{font_color_argb:08X}, 0x{back_color_argb:08X}, {alignment});",
                escape_pawn_string(text),
                escape_pawn_string(font_face),
                u8::from(*bold)
            );
        }
        (
            PawnFormat::Streamer,
            MaterialOverride::Text {
                slot,
                text,
                material_size,
                font_face,
                font_size,
                bold,
                font_color_argb,
                back_color_argb,
                alignment,
            },
        ) => {
            let _ = writeln!(
                out,
                "\tSetDynamicObjectMaterialText(tmpobjid, {slot}, \"{}\", {material_size}, \"{}\", {font_size}, {}, 0x{font_color_argb:08X}, 0x{back_color_argb:08X}, {alignment});",
                escape_pawn_string(text),
                escape_pawn_string(font_face),
                u8::from(*bold)
            );
        }
    }
}

fn format_object_comment(obj: &PlacedObject) -> String {
    let mut parts = Vec::new();
    if let Some(label) = &obj.label
        && !label.is_empty()
    {
        parts.push(label.clone());
    }
    if let Some(group) = &obj.group
        && !group.is_empty()
    {
        parts.push(format!("@group(\"{}\")", escape_pawn_string(group)));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!(" // {}", parts.join(" "))
    }
}

fn sanitize_ident(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() || cleaned.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        format!("map_{cleaned}")
    } else {
        cleaned
    }
}

fn escape_pawn_string(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn split_line_comment(line: &str) -> (&str, Option<&str>) {
    let mut in_str = false;
    let mut escape = false;
    let bytes = line.as_bytes();
    for i in 0..bytes.len() {
        let c = bytes[i];
        if escape {
            escape = false;
            continue;
        }
        if in_str {
            if c == b'\\' {
                escape = true;
            } else if c == b'"' {
                in_str = false;
            }
        } else if c == b'"' {
            in_str = true;
        } else if c == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            return (&line[..i], Some(line[i + 2..].trim()));
        }
    }
    (line, None)
}

fn parse_call_statement(code: &str) -> Option<(Option<&str>, &str, &str)> {
    let stmt = code.trim().trim_end_matches(';').trim();
    let open = stmt.find('(')?;
    let close = stmt.rfind(')')?;
    if close <= open {
        return None;
    }
    let prefix = stmt[..open].trim();
    let args = &stmt[open + 1..close];

    if let Some(eq) = prefix.rfind('=') {
        let lhs_raw = prefix[..eq].trim();
        let func = prefix[eq + 1..].trim();
        let lhs_token = lhs_raw.split_whitespace().last().unwrap_or(lhs_raw);
        let var = lhs_token.rsplit(':').next().unwrap_or(lhs_token).trim();
        Some((Some(var), func, args))
    } else {
        Some((None, prefix, args))
    }
}

fn split_call_args(args: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut in_str = false;
    let mut escape = false;
    let mut depth = 0usize;

    for (i, ch) in args.char_indices() {
        if escape {
            escape = false;
            continue;
        }
        if in_str {
            if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '(' | '{' | '[' => depth += 1,
            ')' | '}' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                out.push(args[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    let tail = args[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

fn parse_native_object(args: &[&str], comment: Option<&str>) -> Option<PlacedObject> {
    if args.len() < 7 {
        return None;
    }
    let model_id = parse_i32(args[0])?;
    let x = parse_f64(args[1])?;
    let y = parse_f64(args[2])?;
    let z = parse_f64(args[3])?;
    let rx = parse_f64(args[4])?;
    let ry = parse_f64(args[5])?;
    let rz = parse_f64(args[6])?;
    let draw_distance = args.get(7).and_then(|s| parse_f64(s)).unwrap_or(300.0) as f32;
    let (label, group) = parse_comment_meta(comment);

    Some(PlacedObject {
        id: 0,
        kind: ElementKind::Object,
        model_id,
        position: Vec3::new(x, y, z),
        rotation: RotationDegrees::new(rx, ry, rz),
        source_degrees: Some([rx, ry, rz]),
        draw_distance,
        stream_distance: draw_distance,
        world_id: -1,
        interior_id: -1,
        label,
        group,
        materials: Vec::new(),
        extra: BTreeMap::new(),
    })
}

fn parse_streamer_object(args: &[&str], comment: Option<&str>) -> Option<PlacedObject> {
    if args.len() < 7 {
        return None;
    }
    let model_id = parse_i32(args[0])?;
    let x = parse_f64(args[1])?;
    let y = parse_f64(args[2])?;
    let z = parse_f64(args[3])?;
    let rx = parse_f64(args[4])?;
    let ry = parse_f64(args[5])?;
    let rz = parse_f64(args[6])?;
    let world_id = args.get(7).and_then(|s| parse_i32(s)).unwrap_or(-1);
    let interior_id = args.get(8).and_then(|s| parse_i32(s)).unwrap_or(-1);
    let stream_distance = args.get(10).and_then(|s| parse_f64(s)).unwrap_or(300.0) as f32;
    let draw_distance = args.get(11).and_then(|s| parse_f64(s)).unwrap_or(300.0) as f32;
    let (label, group) = parse_comment_meta(comment);

    Some(PlacedObject {
        id: 0,
        kind: ElementKind::Object,
        model_id,
        position: Vec3::new(x, y, z),
        rotation: RotationDegrees::new(rx, ry, rz),
        source_degrees: Some([rx, ry, rz]),
        draw_distance,
        stream_distance,
        world_id,
        interior_id,
        label,
        group,
        materials: Vec::new(),
        extra: BTreeMap::new(),
    })
}

fn parse_material_call<'a>(args: &[&'a str]) -> Option<(&'a str, MaterialOverride)> {
    if args.len() < 5 {
        return None;
    }
    let var = args[0].trim();
    let slot = parse_i32(args[1])? as u8;
    let source_model = parse_i32(args[2])?;
    let txd_name = parse_pawn_string(args[3])?;
    let texture_name = parse_pawn_string(args[4])?;
    let color_argb = args.get(5).and_then(|s| parse_u32(s)).unwrap_or(0);
    Some((
        var,
        MaterialOverride::Texture {
            slot,
            source_model,
            txd_name,
            texture_name,
            color_argb,
        },
    ))
}

fn parse_material_text_call<'a>(
    args: &[&'a str],
    is_streamer: bool,
) -> Option<(&'a str, MaterialOverride)> {
    if args.len() < 3 {
        return None;
    }
    let var = args[0].trim();
    let (slot, text) = if is_streamer {
        (parse_i32(args[1])? as u8, parse_pawn_string(args[2])?)
    } else {
        (parse_i32(args[2])? as u8, parse_pawn_string(args[1])?)
    };
    let material_size = args.get(3).and_then(|s| parse_i32(s)).unwrap_or(90) as u8;
    let font_face = args
        .get(4)
        .and_then(|s| parse_pawn_string(s))
        .unwrap_or_else(|| "Arial".into());
    let font_size = args.get(5).and_then(|s| parse_i32(s)).unwrap_or(24) as u8;
    let bold = args.get(6).and_then(|s| parse_i32(s)).unwrap_or(1) != 0;
    let font_color_argb = args.get(7).and_then(|s| parse_u32(s)).unwrap_or(0xFFFF_FFFF);
    let back_color_argb = args.get(8).and_then(|s| parse_u32(s)).unwrap_or(0);
    let alignment = args.get(9).and_then(|s| parse_i32(s)).unwrap_or(0) as u8;

    Some((
        var,
        MaterialOverride::Text {
            slot,
            text,
            material_size,
            font_face,
            font_size,
            bold,
            font_color_argb,
            back_color_argb,
            alignment,
        },
    ))
}

fn parse_comment_meta(comment: Option<&str>) -> (Option<String>, Option<String>) {
    let Some(c) = comment else {
        return (None, None);
    };
    let group = extract_tag_value(c, "@group(");
    let label_raw = c.split('@').next().unwrap_or("").trim();
    let label = if label_raw.is_empty() {
        None
    } else {
        Some(label_raw.to_string())
    };
    (label, group)
}

fn extract_tag_value(text: &str, prefix: &str) -> Option<String> {
    let start = text.find(prefix)? + prefix.len();
    let rest = &text[start..];
    let end = rest.find(')')?;
    parse_pawn_string(rest[..end].trim())
}

fn parse_pawn_string(token: &str) -> Option<String> {
    let t = token.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        Some(t[1..t.len() - 1].replace("\\\"", "\"").replace("\\\\", "\\"))
    } else {
        None
    }
}

fn parse_i32(token: &str) -> Option<i32> {
    let t = token.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok().map(|v| v as i32)
    } else {
        t.parse::<i32>().ok()
    }
}

fn parse_u32(token: &str) -> Option<u32> {
    let t = token.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<u32>()
            .ok()
            .or_else(|| t.parse::<i32>().ok().map(|v| v as u32))
    }
}

fn parse_f64(token: &str) -> Option<f64> {
    let t = token.trim();
    if t.starts_with("STREAMER_") {
        return Some(300.0);
    }
    t.parse::<f64>().ok()
}
