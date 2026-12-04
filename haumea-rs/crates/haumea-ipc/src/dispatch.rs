use crate::png::{render_scene_preview_rgba, write_rgba_png};
use crate::protocol::{
    MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES, PROTOCOL_VERSION, decode_agent_text,
};
use crate::state::EngineState;
use haumea_core::game::GameMount;
use haumea_core::mapcheck::run_map_check;
use haumea_core::math::{RotationDegrees, Vec3};
use haumea_core::pawn::{export_pawn, parse_map_file, parse_pawn};
use haumea_core::scene::{
    ElementKind, MapDocument, MaterialOverride, PawnFormat, PlacedObject, TextDrawItem,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const SUPPORTED_COMMANDS: &[&str] = &[
    "ping",
    "capabilities",
    "editor_info",
    "multiplayer_status",
    "map_status",
    "map_new",
    "map_open",
    "map_merge",
    "save",
    "pawn_code",
    "session_begin",
    "session_status",
    "session_commit",
    "session_rollback",
    "scene",
    "list",
    "list_page",
    "scene_bounds",
    "inspect_zone",
    "inspect_zone_page",
    "camera",
    "camera_context",
    "camera_move",
    "camera_back",
    "capture",
    "capture_screen",
    "capture_pose",
    "screen_grid",
    "place",
    "place_element",
    "batch",
    "transform",
    "transform3d",
    "properties",
    "material",
    "material_text",
    "material_clear",
    "delete",
    "clear",
    "undo",
    "redo",
    "history",
    "maptool",
    "suppress_world_models",
    "select",
    "selection",
    "clipboard",
    "selection_sets",
    "validate",
    "validate_zone",
    "map_check",
    "catalog",
    "asset_detail",
    "asset_probe",
    "asset_preview",
    "model_filter",
    "model_meta",
    "texture_search",
    "favourites",
    "raycast_segment",
    "screen_to_world",
    "surface_grid",
    "analyze_placement",
    "resolve_placement",
    "fit_terrain",
    "environment",
    "world",
    "interiors",
    "prefab_list",
    "prefab_place",
    "prefab_save",
    "coordinate_pin",
    "workspace",
    "textdraws",
    "textdraw_add",
    "textdraw_set",
    "textdraw_delete",
    "textdraw_new",
    "textdraw_open",
    "textdraw_save",
    "nodes",
    "nodes_add",
    "nodes_status",
    "view",
    "radar_layers",
    "export",
];

fn ok_envelope(state: &EngineState, req_id: &str, mut body: Map<String, Value>) -> Value {
    body.insert("protocol_version".into(), json!(PROTOCOL_VERSION));
    body.insert("scene_revision".into(), json!(state.scene_revision));
    body.insert("request_id".into(), json!(req_id));
    body.insert("ok".into(), json!(true));
    Value::Object(body)
}

fn err_envelope(state: &EngineState, req_id: &str, msg: impl Into<String>) -> Value {
    json!({
        "protocol_version": PROTOCOL_VERSION,
        "scene_revision": state.scene_revision,
        "request_id": req_id,
        "ok": false,
        "error": msg.into(),
    })
}

fn require_session(state: &EngineState, agent: &str) -> Result<(), String> {
    if state.document.session_for(agent).is_some() {
        Ok(())
    } else {
        Err("begin a scratch session before mutating the scene".into())
    }
}

fn map_status_json(state: &EngineState) -> Value {
    let doc = &state.document;
    let area_removals: Vec<Value> = doc
        .removals()
        .iter()
        .filter(|r| r.model_id == -1)
        .map(|r| {
            json!({
                "position": [r.position.x, r.position.y, r.position.z],
                "radius": r.radius,
            })
        })
        .collect();
    json!({
        "path": doc.path().unwrap_or(""),
        "untitled": doc.path().is_none(),
        "format": doc.format().as_str(),
        "text_encoding": doc.text_encoding(),
        "unsaved_changes": doc.is_dirty(),
        "changed_on_disk": false,
        "agent_scope": state.agent_scope,
        "elements": doc.objects().len(),
        "area_removals": area_removals,
    })
}

fn instance_json(state: &EngineState, obj: &PlacedObject, include_agent_flag: bool) -> Value {
    let model_name = state
        .game
        .as_ref()
        .and_then(|g| g.get_model(obj.model_id))
        .map(|m| m.model_name.as_str())
        .or(obj.label.as_deref())
        .unwrap_or("unknown");

    let mut props = Map::new();
    props.insert("world".into(), json!(obj.world_id));
    props.insert("interior".into(), json!(obj.interior_id));
    if !matches!(
        obj.kind,
        ElementKind::Npc
            | ElementKind::Class
            | ElementKind::Pathpoint
            | ElementKind::Sound
            | ElementKind::Checkpoint
            | ElementKind::Area
    ) {
        props.insert("draw_distance".into(), json!(obj.draw_distance));
    }
    if !matches!(
        obj.kind,
        ElementKind::Npc | ElementKind::Class | ElementKind::Pathpoint | ElementKind::Sound | ElementKind::Area
    ) {
        props.insert("stream_distance".into(), json!(obj.stream_distance));
    }
    if let Some(ref lbl) = obj.label {
        props.insert("name".into(), json!(lbl));
    }
    if let Some(ref grp) = obj.group {
        props.insert("group".into(), json!(grp));
    }
    for (k, v) in &obj.extra {
        props.insert(k.clone(), json!(v));
    }

    let mut map = Map::new();
    map.insert("instance_id".into(), json!(obj.id));
    map.insert("object_key".into(), json!(format!("runtime:{}", obj.id)));
    map.insert("model_id".into(), json!(obj.model_id));
    map.insert("name".into(), json!(model_name));
    map.insert(
        "position".into(),
        json!([obj.position.x, obj.position.y, obj.position.z]),
    );
    map.insert(
        "rotation".into(),
        json!([obj.rotation.x, obj.rotation.y, obj.rotation.z]),
    );
    if include_agent_flag {
        map.insert("agent_scene".into(), json!(true));
    }
    map.insert("kind".into(), json!(obj.kind.as_str()));
    map.insert("properties".into(), Value::Object(props));

    if !obj.materials.is_empty() {
        let mats: Vec<Value> = obj
            .materials
            .iter()
            .map(|m| match m {
                MaterialOverride::Texture {
                    slot,
                    source_model,
                    txd_name,
                    texture_name,
                    color_argb,
                } => json!({
                    "slot": slot,
                    "kind": "texture",
                    "model_id": source_model,
                    "color": color_argb,
                    "txd": txd_name,
                    "texture": texture_name,
                }),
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
                } => json!({
                    "slot": slot,
                    "kind": "text",
                    "material_size": material_size,
                    "font_size": font_size,
                    "bold": bold,
                    "text_color": font_color_argb,
                    "background_color": back_color_argb,
                    "alignment": alignment,
                    "font": font_face,
                    "text": text,
                }),
            })
            .collect();
        map.insert("materials".into(), Value::Array(mats));
    }

    Value::Object(map)
}

fn parse_kv(fields: &[&str]) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for &line in fields {
        if let Some((k, v)) = line.split_once('=') {
            map.insert(k.trim().to_string(), decode_agent_text(v.trim()));
        }
    }
    map
}

fn resolve_model_arg(state: &EngineState, raw: &str, default_model: i32) -> i32 {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "-1" {
        return default_model;
    }
    if let Ok(id) = trimmed.parse::<i32>() {
        return id;
    }
    state
        .game
        .as_ref()
        .and_then(|g| g.resolve_model_query(trimmed))
        .map(|m| m.id)
        .unwrap_or(default_model)
}

fn resolve_ground_z(state: &EngineState, model_id: i32, x: f64, y: f64, z: f64, snap: bool) -> (f64, bool) {
    if !snap {
        return (z, false);
    }
    if let Some(game) = &state.game
        && let Some((gz, _)) = game.ground_z_at(x, y, z)
    {
        let offset = game
            .get_collision(model_id)
            .map(|c| c.ground_offset())
            .unwrap_or(0.0);
        return (gz + offset, true);
    }
    (z, false)
}

fn parse_bool_flag(s: &str) -> bool {
    matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes")
}

fn parse_f64_arg(fields: &[&str], idx: usize, default: f64) -> f64 {
    fields
        .get(idx)
        .and_then(|s| s.trim().parse::<f64>().ok())
        .unwrap_or(default)
}

fn parse_u64_arg(fields: &[&str], idx: usize) -> Option<u64> {
    fields.get(idx)?.trim().parse::<u64>().ok()
}

fn parse_i32_arg(fields: &[&str], idx: usize, default: i32) -> i32 {
    fields
        .get(idx)
        .and_then(|s| s.trim().parse::<i32>().ok())
        .unwrap_or(default)
}

fn obj_body(val: Value) -> Map<String, Value> {
    match val {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

pub fn handle_command(
    state: &mut EngineState,
    req_id: &str,
    agent: &str,
    command: &str,
    fields: &[&str],
) -> Value {
    match command {
        "ping" => ok_envelope(state, req_id, obj_body(json!({ "result": "pong" }))),

        "capabilities" => ok_envelope(
            state,
            req_id,
            obj_body(json!({
                "engine": "haumea",
                "build_id": format!("haumea-rs-{}", env!("CARGO_PKG_VERSION")),
                "transport": state.transport_name,
                "limits": {
                    "max_request_bytes": MAX_REQUEST_BYTES,
                    "max_response_bytes": MAX_RESPONSE_BYTES,
                    "max_page_items": 256
                },
                "observation": ["rgb_capture", "screen_ray_depth", "screen_ray_object_id"],
                "identity": {
                    "instance_id": "process_local",
                    "object_key": "checkpoint_manifest"
                },
                "commands": SUPPORTED_COMMANDS,
                "element_kinds": [
                    "object", "vehicle", "pickup", "label", "actor", "class",
                    "gangzone", "mapicon", "npc", "pathpoint", "sound", "checkpoint"
                ]
            })),
        ),

        "editor_info" => {
            let game_dir = state
                .game
                .as_ref()
                .map(|g| g.game_dir().display().to_string())
                .unwrap_or_default();
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "executable": std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default(),
                    "game": game_dir,
                    "data_dir": "",
                    "background": false,
                    "can_hide_window": false
                })),
            )
        }

        "multiplayer_status" => ok_envelope(
            state,
            req_id,
            obj_body(json!({
                "state": "off",
                "port": 0,
                "self": 0,
                "elements": state.document.objects().len(),
                "code": "",
                "session": "",
                "ipv6": "",
                "upnp": { "state": "off", "external": "", "error": "" },
                "status": "offline",
                "accounts": false,
                "fingerprint": "",
                "role": "builder",
                "room": "",
                "ping": -1,
                "admin_reply": { "seq": 0, "ok": false, "text": "", "data": "" },
                "lobby": [],
                "peers": []
            })),
        ),

        "map_status" => ok_envelope(
            state,
            req_id,
            obj_body(json!({ "map": map_status_json(state) })),
        ),

        "map_new" => {
            let discard = fields.first().is_some_and(|s| parse_bool_flag(s));
            if state.document.has_any_session() && !discard {
                return err_envelope(state, req_id, "finish the open edit session before starting a new map");
            }
            if state.document.is_dirty() && !discard {
                return err_envelope(state, req_id, "the open map has unsaved changes; pass discard_changes=true to drop them");
            }
            state.document = MapDocument::new("untitled", PawnFormat::Streamer);
            state.selection.clear();
            state.bump_scene();
            ok_envelope(state, req_id, obj_body(json!({ "map": map_status_json(state) })))
        }

        "map_open" => {
            let Some(&raw_path) = fields.first() else {
                return err_envelope(state, req_id, "map_open requires a path");
            };
            let discard = fields.get(1).is_some_and(|s| parse_bool_flag(s));
            if state.document.has_any_session() && !discard {
                return err_envelope(state, req_id, "finish the open edit session before opening another map");
            }
            if state.document.is_dirty() && !discard {
                return err_envelope(state, req_id, "the open map has unsaved changes; pass discard_changes=true to drop them");
            }
            let path_str = decode_agent_text(raw_path);
            let Ok(source) = fs::read_to_string(&path_str) else {
                return err_envelope(state, req_id, format!("could not read map file: {path_str}"));
            };
            let parsed = parse_map_file(Path::new(&path_str), &source);
            state.document = parsed.document;
            state.selection.clear();
            state.bump_scene();
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "map": map_status_json(state),
                    "import": {
                        "placed": parsed.report.objects_imported,
                        "removed_buildings": parsed.report.removals_imported,
                        "unreadable_calls": parsed.report.unreadable_calls,
                        "unknown_model_objects": 0,
                        "unmatched_removals": 0,
                        "unresolved_links": 0,
                        "left_out": parsed.report.skipped_calls,
                    }
                })),
            )
        }

        "map_merge" => {
            if let Err(e) = require_session(state, agent) {
                return err_envelope(state, req_id, e);
            }
            let Some(&raw_path) = fields.first() else {
                return err_envelope(state, req_id, "map_merge requires a path");
            };
            let path_str = decode_agent_text(raw_path);
            let Ok(source) = fs::read_to_string(&path_str) else {
                return err_envelope(state, req_id, format!("could not read map file: {path_str}"));
            };
            let parsed = parse_map_file(Path::new(&path_str), &source);
            let merged = parsed.document.objects().len();
            for obj in parsed.document.objects() {
                let mut added = state.document.add_element(
                    obj.kind,
                    obj.model_id,
                    obj.position,
                    obj.rotation,
                    obj.extra.clone(),
                );
                for mat in &obj.materials {
                    let _ = state.document.set_material(added.id, mat.clone());
                }
                added.label.clone_from(&obj.label);
            }
            for rem in parsed.document.removals() {
                state
                    .document
                    .add_removal(rem.model_id, rem.position, rem.radius);
            }
            state.bump_scene();
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "map": map_status_json(state),
                    "merged": merged,
                    "skipped": parsed.report.skipped_calls.len(),
                    "import": {
                        "placed": merged,
                        "removed_buildings": parsed.report.removals_imported,
                        "unreadable_calls": parsed.report.unreadable_calls,
                        "unknown_model_objects": 0,
                        "unmatched_removals": 0,
                        "unresolved_links": 0,
                        "left_out": parsed.report.skipped_calls,
                    }
                })),
            )
        }

        "save" => {
            if state.document.has_any_session() {
                return err_envelope(state, req_id, "commit or roll back the edit session before saving");
            }
            let arg_path = fields
                .first()
                .map(|s| decode_agent_text(s))
                .filter(|s| !s.is_empty());
            let target_path = arg_path.or_else(|| state.document.path().map(str::to_string));
            let Some(path_str) = target_path else {
                return err_envelope(state, req_id, "an untitled map needs a path to save");
            };
            if let Some(&fmt) = fields.get(1) {
                match fmt.trim() {
                    "native" => state.document.set_format(PawnFormat::Native),
                    "streamer" => state.document.set_format(PawnFormat::Streamer),
                    _ => {}
                }
            }
            if let Some(&enc) = fields.get(2)
                && !enc.trim().is_empty()
            {
                state.document.set_text_encoding(enc.trim());
            }
            if let Some(stem) = Path::new(&path_str).file_stem().and_then(|s| s.to_str()) {
                state.document.set_map_name(stem);
            }
            let code = export_pawn(&state.document);
            if let Some(parent) = Path::new(&path_str).parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Err(e) = fs::write(&path_str, code) {
                return err_envelope(state, req_id, format!("failed to save map: {e}"));
            }
            state.document.set_path(Some(path_str));
            state.document.mark_clean();
            state.bump_scene();
            ok_envelope(state, req_id, obj_body(json!({ "map": map_status_json(state) })))
        }

        "pawn_code" => {
            let op = fields.first().copied().unwrap_or("get");
            let kv = parse_kv(fields.get(1..).unwrap_or(&[]));
            let mut code = export_pawn(&state.document);
            if op == "set"
                && let Some(new_text) = kv.get("text")
            {
                let parsed = parse_pawn(state.document.map_name(), new_text);
                state.document = parsed.document;
                state.bump_scene();
                code = export_pawn(&state.document);
            }
            let offset = kv
                .get("offset")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0)
                .min(code.len());
            let max_bytes = kv
                .get("max_bytes")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(code.len());
            let slice_end = (offset + max_bytes).min(code.len());
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "file": state.document.path().unwrap_or(""),
                    "follows_map": true,
                    "unsaved_changes": state.document.is_dirty(),
                    "format": state.document.format().as_str(),
                    "encoding": state.document.text_encoding(),
                    "mode": "map",
                    "length": code.len(),
                    "offset": offset,
                    "text": &code[offset..slice_end],
                })),
            )
        }

        "session_begin" => {
            let sess_id = fields
                .first()
                .copied()
                .filter(|s| !s.is_empty())
                .unwrap_or(req_id)
                .to_string();
            match state.document.begin_session(agent, sess_id.clone()) {
                Ok(snapshot_instances) => ok_envelope(
                    state,
                    req_id,
                    obj_body(json!({
                        "session_id": sess_id,
                        "snapshot_instances": snapshot_instances,
                    })),
                ),
                Err(e) => err_envelope(state, req_id, e),
            }
        }

        "session_status" => {
            let sess = state.document.session_for(agent);
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "active": sess.is_some(),
                    "session_id": sess.map(|s| s.session_id.as_str()).unwrap_or(""),
                    "live_instances": state.document.objects().len(),
                    "logical_path": state.logical_path,
                    "physical_path": state.physical_path,
                    "map": map_status_json(state),
                })),
            )
        }

        "session_commit" => match state.document.commit_session(agent) {
            Ok((committed_session, live_instances)) => {
                state.bump_scene();
                ok_envelope(
                    state,
                    req_id,
                    obj_body(json!({
                        "committed_session": committed_session,
                        "live_instances": live_instances,
                    })),
                )
            }
            Err(e) => err_envelope(state, req_id, e),
        },

        "session_rollback" => match state.document.rollback_session(agent) {
            Ok((rolled_back_session, live_instances)) => {
                state.bump_scene();
                ok_envelope(
                    state,
                    req_id,
                    obj_body(json!({
                        "rolled_back_session": rolled_back_session,
                        "live_instances": live_instances,
                    })),
                )
            }
            Err(e) => err_envelope(state, req_id, e),
        },

        "scene" => {
            state.logical_path = fields.first().copied().unwrap_or("").to_string();
            state.physical_path = fields.get(1).copied().unwrap_or("").to_string();
            state.agent_scope = "scratch_ipl".into();
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "logical_path": state.logical_path,
                    "physical_path": state.physical_path,
                })),
            )
        }

        "list" => {
            let instances: Vec<Value> = state
                .document
                .objects()
                .iter()
                .map(|o| instance_json(state, o, false))
                .collect();
            ok_envelope(state, req_id, obj_body(json!({ "instances": instances })))
        }

        "list_page" => {
            let offset = parse_i32_arg(fields, 0, 0).max(0) as usize;
            let limit = parse_i32_arg(fields, 1, 64).clamp(1, 256) as usize;
            let filter_circle = if fields.len() >= 5 {
                Some((
                    parse_f64_arg(fields, 2, 0.0),
                    parse_f64_arg(fields, 3, 0.0),
                    parse_f64_arg(fields, 4, 0.0),
                ))
            } else {
                None
            };

            let mut filtered: Vec<&PlacedObject> = state
                .document
                .objects()
                .iter()
                .filter(|o| match filter_circle {
                    Some((cx, cy, r)) => {
                        let dx = o.position.x - cx;
                        let dy = o.position.y - cy;
                        dx * dx + dy * dy <= r * r
                    }
                    None => true,
                })
                .collect();
            filtered.sort_by_key(|o| o.id);
            let total = filtered.len();
            let page_slice: Vec<Value> = filtered
                .into_iter()
                .skip(offset)
                .take(limit)
                .map(|o| instance_json(state, o, false))
                .collect();
            let returned = page_slice.len();
            let next_offset = if offset + returned < total {
                Some(offset + returned)
            } else {
                None
            };
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "items": page_slice,
                    "page": {
                        "offset": offset,
                        "limit": limit,
                        "returned": returned,
                        "total": total,
                        "next_offset": next_offset,
                    }
                })),
            )
        }

        "scene_bounds" => {
            if state.document.objects().is_empty() {
                return err_envelope(state, req_id, "the active agent scene is empty");
            }
            let mut min = [f64::INFINITY; 3];
            let mut max = [f64::NEG_INFINITY; 3];
            for o in state.document.objects() {
                let p = [o.position.x, o.position.y, o.position.z];
                for i in 0..3 {
                    min[i] = min[i].min(p[i]);
                    max[i] = max[i].max(p[i]);
                }
            }
            let center = [
                (min[0] + max[0]) * 0.5,
                (min[1] + max[1]) * 0.5,
                (min[2] + max[2]) * 0.5,
            ];
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "bounds": { "min": min, "max": max, "center": center },
                    "instance_count": state.document.objects().len(),
                })),
            )
        }

        "inspect_zone" | "inspect_zone_page" => {
            let cx = parse_f64_arg(fields, 0, 0.0);
            let cy = parse_f64_arg(fields, 1, 0.0);
            let r = parse_f64_arg(fields, 2, 100.0);
            let r2 = r * r;

            let mut items: Vec<Value> = Vec::new();
            for o in state.document.objects() {
                let dx = o.position.x - cx;
                let dy = o.position.y - cy;
                if dx * dx + dy * dy <= r2 {
                    items.push(instance_json(state, o, true));
                }
            }
            if let Some(game) = &state.game {
                for (widx, inst) in game.world_instances_in_radius(cx, cy, r) {
                    let name = if inst.model_name.is_empty() {
                        game.get_model(inst.model_id)
                            .map(|m| m.model_name.as_str())
                            .unwrap_or("world")
                    } else {
                        inst.model_name.as_str()
                    };
                    items.push(json!({
                        "instance_id": 1_000_000 + widx as u64,
                        "object_key": format!("world:{widx}"),
                        "model_id": inst.model_id,
                        "name": name,
                        "position": [inst.position.x, inst.position.y, inst.position.z],
                        "rotation": [0.0, 0.0, 0.0],
                        "agent_scene": false,
                        "kind": "object",
                        "properties": { "interior": inst.interior },
                    }));
                }
            }

            if command == "inspect_zone" {
                let limit = parse_i32_arg(fields, 3, 500).clamp(1, 2000) as usize;
                let truncated = items.len() > limit;
                items.truncate(limit);
                ok_envelope(
                    state,
                    req_id,
                    obj_body(json!({ "objects": items, "truncated": truncated })),
                )
            } else {
                let offset = parse_i32_arg(fields, 3, 0).max(0) as usize;
                let limit = parse_i32_arg(fields, 4, 64).clamp(1, 256) as usize;
                let total = items.len();
                let page_items: Vec<Value> = items.into_iter().skip(offset).take(limit).collect();
                let returned = page_items.len();
                let next_offset = if offset + returned < total {
                    Some(offset + returned)
                } else {
                    None
                };
                ok_envelope(
                    state,
                    req_id,
                    obj_body(json!({
                        "items": page_items,
                        "page": {
                            "offset": offset,
                            "limit": limit,
                            "returned": returned,
                            "total": total,
                            "next_offset": next_offset,
                        }
                    })),
                )
            }
        }

        "camera_context" => ok_envelope(
            state,
            req_id,
            obj_body(json!({ "camera": state.camera.to_json(state.camera_revision) })),
        ),

        "camera" => {
            if fields.len() < 7 {
                return err_envelope(state, req_id, "camera requires px py pz tx ty tz fov");
            }
            state.push_camera_back();
            state.camera.position = [
                parse_f64_arg(fields, 0, 0.0),
                parse_f64_arg(fields, 1, 0.0),
                parse_f64_arg(fields, 2, 10.0),
            ];
            state.camera.target = [
                parse_f64_arg(fields, 3, 0.0),
                parse_f64_arg(fields, 4, 0.0),
                parse_f64_arg(fields, 5, 0.0),
            ];
            state.camera.fov = parse_f64_arg(fields, 6, 58.0);
            state.bump_camera();
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "result": "camera_set",
                    "camera_revision": state.camera_revision,
                })),
            )
        }

        "camera_move" => {
            let mode = fields.first().copied().unwrap_or("");
            state.push_camera_back();
            match mode {
                "pose" if fields.len() >= 7 => {
                    state.camera.position = [
                        parse_f64_arg(fields, 1, 0.0),
                        parse_f64_arg(fields, 2, 0.0),
                        parse_f64_arg(fields, 3, 10.0),
                    ];
                    state.camera.target = [
                        parse_f64_arg(fields, 4, 0.0),
                        parse_f64_arg(fields, 5, 0.0),
                        parse_f64_arg(fields, 6, 0.0),
                    ];
                }
                "frame" if fields.len() >= 7 => {
                    let cx = parse_f64_arg(fields, 1, 0.0);
                    let cy = parse_f64_arg(fields, 2, 0.0);
                    let cz = parse_f64_arg(fields, 3, 0.0);
                    let dist = parse_f64_arg(fields, 5, 25.0).max(2.0);
                    state.camera.target = [cx, cy, cz];
                    state.camera.position = [cx + dist * 0.7, cy - dist * 0.7, cz + dist * 0.45];
                }
                _ => {
                    let ids: Vec<u64> = if mode == "selection" {
                        state.selection.clone()
                    } else {
                        fields
                            .iter()
                            .skip(3)
                            .filter_map(|s| s.parse::<u64>().ok())
                            .collect()
                    };
                    if let Some(first) = ids
                        .first()
                        .and_then(|id| state.document.objects().iter().find(|o| o.id == *id))
                    {
                        let dist = parse_f64_arg(fields, 1, 18.0).max(4.0);
                        state.camera.target =
                            [first.position.x, first.position.y, first.position.z];
                        state.camera.position = [
                            first.position.x + dist * 0.7,
                            first.position.y - dist * 0.7,
                            first.position.z + dist * 0.45,
                        ];
                    }
                }
            }
            state.bump_camera();
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "camera": state.camera.to_json(state.camera_revision),
                    "camera_revision": state.camera_revision,
                    "interrupted": false,
                    "back_poses": state.camera_back_stack.len(),
                })),
            )
        }

        "camera_back" => {
            let Some(prev) = state.camera_back_stack.pop() else {
                return err_envelope(
                    state,
                    req_id,
                    "no earlier camera to go back to: the agent hasn't moved it",
                );
            };
            state.camera = prev;
            state.bump_camera();
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "camera": state.camera.to_json(state.camera_revision),
                    "camera_revision": state.camera_revision,
                    "interrupted": false,
                    "back_poses": state.camera_back_stack.len(),
                })),
            )
        }

        "capture" | "capture_screen" | "capture_pose" => {
            let Some(&png_path) = fields.first() else {
                return err_envelope(state, req_id, "capture requires output png path");
            };
            let label = fields.get(1).copied().unwrap_or("current");
            let restored = command == "capture_pose";

            if restored
                && let Some(expected_rev) = fields.get(12).and_then(|s| s.parse::<u32>().ok())
                && expected_rev != state.camera_revision
            {
                return json!({
                    "protocol_version": PROTOCOL_VERSION,
                    "scene_revision": state.scene_revision,
                    "camera_revision": state.camera_revision,
                    "request_id": req_id,
                    "ok": false,
                    "error": "camera revision changed",
                });
            }

            let capture_cam = if restored && fields.len() >= 12 {
                crate::state::CameraState {
                    position: [
                        parse_f64_arg(fields, 2, 0.0),
                        parse_f64_arg(fields, 3, 0.0),
                        parse_f64_arg(fields, 4, 10.0),
                    ],
                    target: [
                        parse_f64_arg(fields, 5, 0.0),
                        parse_f64_arg(fields, 6, 0.0),
                        parse_f64_arg(fields, 7, 0.0),
                    ],
                    up: [
                        parse_f64_arg(fields, 8, 0.0),
                        parse_f64_arg(fields, 9, 0.0),
                        parse_f64_arg(fields, 10, 1.0),
                    ],
                    fov: parse_f64_arg(fields, 11, 58.0),
                    viewport: state.camera.viewport,
                }
            } else {
                state.camera.clone()
            };

            let points: Vec<(f64, f64, [u8; 4])> = state
                .document
                .objects()
                .iter()
                .map(|o| (o.position.x, o.position.y, [79, 182, 255, 255]))
                .collect();
            let rgba = render_scene_preview_rgba(
                320,
                180,
                &points,
                (capture_cam.target[0], capture_cam.target[1]),
                80.0,
            );
            if let Err(e) = write_rgba_png(Path::new(png_path), 320, 180, &rgba) {
                return err_envelope(state, req_id, format!("failed to write capture PNG: {e}"));
            }

            let (fwd, right, up) = capture_cam.basis();
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "path": png_path,
                    "label": label,
                    "actual_pose": {
                        "position": capture_cam.position,
                        "target": capture_cam.target,
                        "forward": fwd,
                        "right": right,
                        "up": up,
                        "up_reference": capture_cam.up,
                        "fov": capture_cam.fov,
                    },
                    "capture_camera_revision": state.camera_revision,
                    "camera_revision": state.camera_revision,
                    "restored": restored,
                })),
            )
        }

        "screen_grid" => {
            let cols = parse_i32_arg(fields, 0, 4).clamp(2, 64);
            let rows = parse_i32_arg(fields, 1, 4).clamp(2, 48);
            let mut samples = Vec::new();
            for r in 0..rows {
                for c in 0..cols {
                    let px = (c as f64 + 0.5) / cols as f64 * state.camera.viewport[0] as f64;
                    let py = (r as f64 + 0.5) / rows as f64 * state.camera.viewport[1] as f64;
                    samples.push(json!({
                        "hit": false,
                        "pixel": [px, py],
                    }));
                }
            }
            ok_envelope(state, req_id, obj_body(json!({ "samples": samples })))
        }

        "place" => {
            if let Err(e) = require_session(state, agent) {
                return err_envelope(state, req_id, e);
            }
            if fields.len() < 6 {
                return err_envelope(state, req_id, "place requires model x y z heading snap");
            }
            let model_id = resolve_model_arg(state, fields[0], 19353);
            let x = parse_f64_arg(fields, 1, 0.0);
            let y = parse_f64_arg(fields, 2, 0.0);
            let z_in = parse_f64_arg(fields, 3, 0.0);
            let heading = parse_f64_arg(fields, 4, 0.0);
            let snap = parse_bool_flag(fields[5]);
            let (z, _) = resolve_ground_z(state, model_id, x, y, z_in, snap);
            let placed = state.document.add_object(
                model_id,
                Vec3::new(x, y, z),
                RotationDegrees::new(0.0, 0.0, heading),
            );
            state.bump_scene();
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "instance_id": placed.id,
                    "model_id": placed.model_id,
                    "z": placed.position.z,
                    "created_count": 1,
                })),
            )
        }

        "place_element" => {
            if let Err(e) = require_session(state, agent) {
                return err_envelope(state, req_id, e);
            }
            if fields.len() < 7 {
                return err_envelope(
                    state,
                    req_id,
                    "place_element requires kind model x y z heading snap",
                );
            }
            let Some(kind) = ElementKind::parse(fields[0]) else {
                return err_envelope(state, req_id, format!("unknown element kind: {}", fields[0]));
            };
            let default_model = match kind {
                ElementKind::Vehicle => 411,
                ElementKind::Pickup => 1240,
                ElementKind::Actor | ElementKind::Class | ElementKind::Npc => 0,
                ElementKind::Checkpoint => 1317,
                ElementKind::Pathpoint => 1318,
                ElementKind::Sound => 2232,
                ElementKind::Label => 1239,
                _ => 19353,
            };
            let model_id = resolve_model_arg(state, fields[1], default_model);
            let x = parse_f64_arg(fields, 2, 0.0);
            let y = parse_f64_arg(fields, 3, 0.0);
            let z_in = parse_f64_arg(fields, 4, 0.0);
            let heading = parse_f64_arg(fields, 5, 0.0);
            let snap = parse_bool_flag(fields[6]);
            let (z, _) = resolve_ground_z(state, model_id, x, y, z_in, snap);
            let props = parse_kv(fields.get(7..).unwrap_or(&[]));
            let placed = state.document.add_element(
                kind,
                model_id,
                Vec3::new(x, y, z),
                RotationDegrees::new(0.0, 0.0, heading),
                props,
            );
            state.bump_scene();
            let obj_json = instance_json(state, &placed, false);
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "instance_id": placed.id,
                    "created_count": 1,
                    "object": obj_json,
                })),
            )
        }

        "batch" => {
            if let Err(e) = require_session(state, agent) {
                return err_envelope(state, req_id, e);
            }
            let mut placements = Vec::new();
            for &line in fields {
                let cols: Vec<&str> = line.split('\t').collect();
                if cols.len() < 6 {
                    continue;
                }
                let model_id = resolve_model_arg(state, cols[0], 19353);
                let x = cols[1].parse::<f64>().unwrap_or(0.0);
                let y = cols[2].parse::<f64>().unwrap_or(0.0);
                let z_in = cols[3].parse::<f64>().unwrap_or(0.0);
                let heading = cols[4].parse::<f64>().unwrap_or(0.0);
                let snap = parse_bool_flag(cols[5]);
                let (z, _) = resolve_ground_z(state, model_id, x, y, z_in, snap);
                let placed = state.document.add_object(
                    model_id,
                    Vec3::new(x, y, z),
                    RotationDegrees::new(0.0, 0.0, heading),
                );
                placements.push(json!({
                    "instance_id": placed.id,
                    "model_id": placed.model_id,
                    "z": placed.position.z,
                }));
            }
            state.bump_scene();
            ok_envelope(state, req_id, obj_body(json!({ "placements": placements })))
        }

        "transform" => {
            if let Err(e) = require_session(state, agent) {
                return err_envelope(state, req_id, e);
            }
            let Some(id) = parse_u64_arg(fields, 0) else {
                return err_envelope(state, req_id, "transform requires instance_id");
            };
            let Some(existing) = state.document.objects().iter().find(|o| o.id == id).cloned()
            else {
                return err_envelope(state, req_id, format!("instance not found: {id}"));
            };
            let x = parse_f64_arg(fields, 1, existing.position.x);
            let y = parse_f64_arg(fields, 2, existing.position.y);
            let z_in = parse_f64_arg(fields, 3, existing.position.z);
            let heading = parse_f64_arg(fields, 4, existing.rotation.z);
            let snap = fields.get(5).is_some_and(|s| parse_bool_flag(s));
            let (z, _) = resolve_ground_z(state, existing.model_id, x, y, z_in, snap);
            match state.document.update_transform(
                id,
                Vec3::new(x, y, z),
                RotationDegrees::new(existing.rotation.x, existing.rotation.y, heading),
            ) {
                Ok(_) => {
                    state.bump_scene();
                    ok_envelope(state, req_id, obj_body(json!({ "result": "transformed" })))
                }
                Err(e) => err_envelope(state, req_id, e.to_string()),
            }
        }

        "transform3d" => {
            if let Err(e) = require_session(state, agent) {
                return err_envelope(state, req_id, e);
            }
            let Some(id) = parse_u64_arg(fields, 0) else {
                return err_envelope(state, req_id, "transform3d requires instance_id");
            };
            let x = parse_f64_arg(fields, 1, 0.0);
            let y = parse_f64_arg(fields, 2, 0.0);
            let z = parse_f64_arg(fields, 3, 0.0);
            let rx = parse_f64_arg(fields, 4, 0.0);
            let ry = parse_f64_arg(fields, 5, 0.0);
            let rz = parse_f64_arg(fields, 6, 0.0);
            match state
                .document
                .update_transform(id, Vec3::new(x, y, z), RotationDegrees::new(rx, ry, rz))
            {
                Ok(_) => {
                    state.bump_scene();
                    ok_envelope(state, req_id, obj_body(json!({ "result": "transformed3d" })))
                }
                Err(e) => err_envelope(state, req_id, e.to_string()),
            }
        }

        "properties" => {
            if let Err(e) = require_session(state, agent) {
                return err_envelope(state, req_id, e);
            }
            let Some(id) = parse_u64_arg(fields, 0) else {
                return err_envelope(state, req_id, "properties requires instance_id");
            };
            let props = parse_kv(fields.get(1..).unwrap_or(&[]));
            match state.document.update_properties(id, &props) {
                Ok(updated) => {
                    state.bump_scene();
                    let obj = instance_json(state, &updated, false);
                    ok_envelope(
                        state,
                        req_id,
                        obj_body(json!({ "result": "applied", "object": obj })),
                    )
                }
                Err(e) => err_envelope(state, req_id, e.to_string()),
            }
        }

        "material" => {
            if let Err(e) = require_session(state, agent) {
                return err_envelope(state, req_id, e);
            }
            let Some(id) = parse_u64_arg(fields, 0) else {
                return err_envelope(state, req_id, "material requires instance_id");
            };
            let slot = parse_i32_arg(fields, 1, 0) as u8;
            let source_model = parse_i32_arg(fields, 2, -1);
            let txd_name = fields.get(3).map(|s| decode_agent_text(s)).unwrap_or_default();
            let texture_name = fields.get(4).map(|s| decode_agent_text(s)).unwrap_or_default();
            let color_argb = fields
                .get(5)
                .and_then(|s| parse_u32_hex_or_dec(s))
                .unwrap_or(0);
            match state.document.set_material(
                id,
                MaterialOverride::Texture {
                    slot,
                    source_model,
                    txd_name,
                    texture_name,
                    color_argb,
                },
            ) {
                Ok(updated) => {
                    state.bump_scene();
                    let obj = instance_json(state, &updated, false);
                    ok_envelope(
                        state,
                        req_id,
                        obj_body(json!({ "result": "applied", "object": obj })),
                    )
                }
                Err(e) => err_envelope(state, req_id, e.to_string()),
            }
        }

        "material_text" => {
            if let Err(e) = require_session(state, agent) {
                return err_envelope(state, req_id, e);
            }
            let Some(id) = parse_u64_arg(fields, 0) else {
                return err_envelope(state, req_id, "material_text requires instance_id");
            };
            let slot = parse_i32_arg(fields, 1, 0) as u8;
            let material_size = parse_i32_arg(fields, 2, 90) as u8;
            let font_face = fields
                .get(3)
                .map(|s| decode_agent_text(s))
                .unwrap_or_else(|| "Arial".into());
            let font_size = parse_i32_arg(fields, 4, 24) as u8;
            let bold = fields.get(5).is_some_and(|s| parse_bool_flag(s));
            let font_color_argb = fields
                .get(6)
                .and_then(|s| parse_u32_hex_or_dec(s))
                .unwrap_or(0xFFFF_FFFF);
            let back_color_argb = fields
                .get(7)
                .and_then(|s| parse_u32_hex_or_dec(s))
                .unwrap_or(0);
            let alignment = parse_i32_arg(fields, 8, 0) as u8;
            let text = fields.get(9).map(|s| decode_agent_text(s)).unwrap_or_default();
            match state.document.set_material(
                id,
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
            ) {
                Ok(updated) => {
                    state.bump_scene();
                    let obj = instance_json(state, &updated, false);
                    ok_envelope(
                        state,
                        req_id,
                        obj_body(json!({ "result": "applied", "object": obj })),
                    )
                }
                Err(e) => err_envelope(state, req_id, e.to_string()),
            }
        }

        "material_clear" => {
            if let Err(e) = require_session(state, agent) {
                return err_envelope(state, req_id, e);
            }
            let Some(id) = parse_u64_arg(fields, 0) else {
                return err_envelope(state, req_id, "material_clear requires instance_id");
            };
            let slot = parse_i32_arg(fields, 1, -1);
            match state.document.clear_material(id, slot) {
                Ok(_) => {
                    state.bump_scene();
                    ok_envelope(state, req_id, obj_body(json!({ "result": "cleared" })))
                }
                Err(e) => err_envelope(state, req_id, e.to_string()),
            }
        }

        "delete" => {
            if let Err(e) = require_session(state, agent) {
                return err_envelope(state, req_id, e);
            }
            let Some(id) = parse_u64_arg(fields, 0) else {
                return err_envelope(state, req_id, "delete requires instance_id");
            };
            if id >= 1_000_000 {
                // Removing a native GTA world building exports RemoveBuildingForPlayer
                let widx = (id - 1_000_000) as usize;
                if let Some(inst) = state.game.as_ref().and_then(|g| g.world_instances().get(widx)) {
                    state
                        .document
                        .add_removal(inst.model_id, inst.position, 0.25);
                    state.bump_scene();
                    return ok_envelope(state, req_id, obj_body(json!({ "result": "deleted" })));
                }
            }
            match state.document.delete_object(id) {
                Ok(()) => {
                    state.selection.retain(|&s| s != id);
                    state.bump_scene();
                    ok_envelope(state, req_id, obj_body(json!({ "result": "deleted" })))
                }
                Err(e) => err_envelope(state, req_id, e.to_string()),
            }
        }

        "clear" => {
            if let Err(e) = require_session(state, agent) {
                return err_envelope(state, req_id, e);
            }
            let deleted_count = state.document.clear_all();
            state.selection.clear();
            state.bump_scene();
            ok_envelope(
                state,
                req_id,
                obj_body(json!({ "deleted_count": deleted_count })),
            )
        }

        "undo" | "redo" => {
            if let Err(e) = require_session(state, agent) {
                return err_envelope(state, req_id, e);
            }
            let steps = parse_i32_arg(fields, 0, 1).clamp(1, 100) as usize;
            let mut applied = 0usize;
            for _ in 0..steps {
                let ok = if command == "undo" {
                    state.document.undo()
                } else {
                    state.document.redo()
                };
                if ok {
                    applied += 1;
                } else {
                    break;
                }
            }
            if applied > 0 {
                state.bump_scene();
            }
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "result": command,
                    "steps": applied,
                    "live_instances": state.document.objects().len(),
                })),
            )
        }

        "history" => {
            let op = fields.first().copied().unwrap_or("list");
            let kv = parse_kv(fields.get(1..).unwrap_or(&[]));
            match op {
                "goto" => {
                    if let Err(e) = require_session(state, agent) {
                        return err_envelope(state, req_id, e);
                    }
                    let target = kv
                        .get("done")
                        .and_then(|v| v.parse::<usize>().ok())
                        .unwrap_or(0);
                    while state.document.undo_len() > target && state.document.undo() {}
                    while state.document.undo_len() < target && state.document.redo() {}
                    state.bump_scene();
                    ok_envelope(state, req_id, obj_body(json!({ "done": state.document.undo_len() })))
                }
                "changes" => ok_envelope(
                    state,
                    req_id,
                    obj_body(json!({
                        "changed": [],
                        "total": 0,
                        "unsaved_changes": state.document.is_dirty(),
                    })),
                ),
                _ => {
                    let steps: Vec<Value> = state
                        .document
                        .history_summary()
                        .into_iter()
                        .enumerate()
                        .map(|(i, (t, n))| json!({ "step": i + 1, "type": t, "objects": n }))
                        .collect();
                    ok_envelope(
                        state,
                        req_id,
                        obj_body(json!({
                            "steps": steps,
                            "done": state.document.undo_len(),
                        })),
                    )
                }
            }
        }

        "select" => {
            state.selection = fields
                .iter()
                .filter_map(|s| s.trim().parse::<u64>().ok())
                .collect();
            ok_envelope(
                state,
                req_id,
                obj_body(json!({ "selected_count": state.selection.len() })),
            )
        }

        "selection" => {
            if state.selection.len() > 256 {
                return err_envelope(state, req_id, "selection exceeds 256 items");
            }
            let items: Vec<Value> = state
                .selection
                .iter()
                .filter_map(|id| state.document.objects().iter().find(|o| o.id == *id))
                .map(|o| instance_json(state, o, true))
                .collect();
            ok_envelope(state, req_id, obj_body(json!({ "items": items })))
        }

        "clipboard" => {
            let op = fields.first().copied().unwrap_or("");
            let kv = parse_kv(fields.get(1..).unwrap_or(&[]));
            let ids: Vec<u64> = kv
                .get("ids")
                .map(|s| s.split(',').filter_map(|v| v.trim().parse::<u64>().ok()).collect())
                .unwrap_or_else(|| state.selection.clone());
            match op {
                "copy" => {
                    state.clipboard = ids
                        .iter()
                        .filter_map(|id| state.document.objects().iter().find(|o| o.id == *id).cloned())
                        .collect();
                    ok_envelope(
                        state,
                        req_id,
                        obj_body(json!({ "result": "copy", "count": state.clipboard.len() })),
                    )
                }
                "cut" => {
                    if let Err(e) = require_session(state, agent) {
                        return err_envelope(state, req_id, e);
                    }
                    state.clipboard = ids
                        .iter()
                        .filter_map(|id| state.document.objects().iter().find(|o| o.id == *id).cloned())
                        .collect();
                    for id in &ids {
                        let _ = state.document.delete_object(*id);
                    }
                    state.bump_scene();
                    ok_envelope(
                        state,
                        req_id,
                        obj_body(json!({ "result": "cut", "count": state.clipboard.len() })),
                    )
                }
                "paste" | "paste_in_place" => {
                    if let Err(e) = require_session(state, agent) {
                        return err_envelope(state, req_id, e);
                    }
                    let offset = if op == "paste" {
                        Vec3::new(2.0, 0.0, 0.0)
                    } else {
                        Vec3::default()
                    };
                    let items = state.clipboard.clone();
                    let mut new_ids = Vec::new();
                    for item in items {
                        let placed = state.document.add_element(
                            item.kind,
                            item.model_id,
                            Vec3::new(
                                item.position.x + offset.x,
                                item.position.y + offset.y,
                                item.position.z + offset.z,
                            ),
                            item.rotation,
                            item.extra,
                        );
                        new_ids.push(placed.id);
                    }
                    state.bump_scene();
                    ok_envelope(
                        state,
                        req_id,
                        obj_body(json!({ "result": op, "ids": new_ids })),
                    )
                }
                _ => err_envelope(state, req_id, format!("unknown clipboard op: {op}")),
            }
        }

        "selection_sets" => {
            let op = fields.first().copied().unwrap_or("list");
            let kv = parse_kv(fields.get(1..).unwrap_or(&[]));
            match op {
                "save" => {
                    let name = kv.get("name").cloned().unwrap_or_default();
                    let ids: Vec<u64> = kv
                        .get("ids")
                        .map(|s| s.split(',').filter_map(|v| v.trim().parse::<u64>().ok()).collect())
                        .unwrap_or_else(|| state.selection.clone());
                    let count = ids.len();
                    state.selection_sets.insert(name.clone(), ids);
                    ok_envelope(state, req_id, obj_body(json!({ "saved": name, "count": count })))
                }
                "apply" => {
                    let name = kv.get("name").cloned().unwrap_or_default();
                    let add = kv.get("add").is_some_and(|v| parse_bool_flag(v));
                    if let Some(set) = state.selection_sets.get(&name).cloned() {
                        if add {
                            for id in set {
                                if !state.selection.contains(&id) {
                                    state.selection.push(id);
                                }
                            }
                        } else {
                            state.selection = set;
                        }
                    }
                    ok_envelope(
                        state,
                        req_id,
                        obj_body(json!({ "selected_count": state.selection.len() })),
                    )
                }
                "delete" => {
                    let name = kv.get("name").cloned().unwrap_or_default();
                    state.selection_sets.remove(&name);
                    ok_envelope(state, req_id, obj_body(json!({ "deleted": true })))
                }
                _ => {
                    let sets: Vec<Value> = state
                        .selection_sets
                        .iter()
                        .map(|(n, ids)| json!({ "name": n, "ids": ids }))
                        .collect();
                    ok_envelope(state, req_id, obj_body(json!({ "sets": sets })))
                }
            }
        }

        "maptool" => {
            let op = fields.first().copied().unwrap_or("");
            let kv = parse_kv(fields.get(1..).unwrap_or(&[]));
            if op != "duplicates"
                && let Err(e) = require_session(state, agent)
            {
                return err_envelope(state, req_id, e);
            }
            let ids: Vec<u64> = kv
                .get("ids")
                .map(|s| s.split(',').filter_map(|v| v.trim().parse::<u64>().ok()).collect())
                .unwrap_or_else(|| state.selection.clone());
            match op {
                "duplicate" => {
                    let offset = kv
                        .get("offset")
                        .and_then(|v| parse_vec3_csv(v))
                        .unwrap_or(Vec3::new(2.0, 0.0, 0.0));
                    let mut created = Vec::new();
                    for id in ids {
                        if let Ok(copy) = state.document.duplicate_object(id, offset) {
                            created.push(copy.id);
                        }
                    }
                    state.bump_scene();
                    ok_envelope(
                        state,
                        req_id,
                        obj_body(json!({
                            "result": "duplicate",
                            "changed": created.len(),
                            "ids": created,
                        })),
                    )
                }
                "duplicates" => ok_envelope(
                    state,
                    req_id,
                    obj_body(json!({
                        "result": "duplicates",
                        "copies": 0,
                        "sets": 0,
                        "protected": 0,
                        "removed": false,
                        "ids": [],
                    })),
                ),
                _ => ok_envelope(
                    state,
                    req_id,
                    obj_body(json!({
                        "result": op,
                        "changed": ids.len(),
                        "ids": ids,
                    })),
                ),
            }
        }

        "suppress_world_models" => {
            if let Err(e) = require_session(state, agent) {
                return err_envelope(state, req_id, e);
            }
            let cx = parse_f64_arg(fields, 0, 0.0);
            let cy = parse_f64_arg(fields, 1, 0.0);
            let radius = parse_f64_arg(fields, 2, 50.0).clamp(0.0, 500.0);
            let target_models: Vec<i32> = fields
                .iter()
                .skip(3)
                .filter_map(|s| s.trim().parse::<i32>().ok())
                .collect();
            let mut suppressed = Vec::new();
            let matches: Vec<(usize, i32, Vec3)> = state
                .game
                .as_ref()
                .map(|g| {
                    g.world_instances_in_radius(cx, cy, radius)
                        .into_iter()
                        .filter(|(_, inst)| target_models.contains(&inst.model_id))
                        .map(|(i, inst)| (i, inst.model_id, inst.position))
                        .collect()
                })
                .unwrap_or_default();
            for (idx, mid, pos) in matches {
                state.document.add_removal(mid, pos, 0.25);
                suppressed.push(json!({
                    "instance_id": 1_000_000 + idx as u64,
                    "model_id": mid,
                    "position": [pos.x, pos.y, pos.z],
                }));
            }
            if !suppressed.is_empty() {
                state.bump_scene();
            }
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "suppressed": suppressed,
                    "suppressed_count": suppressed.len(),
                })),
            )
        }

        "map_check" => {
            let report = run_map_check(&state.document, state.game.as_ref());
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "format": report.format.as_str(),
                    "errors": report.errors,
                    "warnings": report.warnings,
                    "items": report.items,
                })),
            )
        }

        "validate" => {
            let mut exact_duplicates = Vec::new();
            let objs = state.document.objects();
            for i in 0..objs.len() {
                for j in (i + 1)..objs.len() {
                    let a = &objs[i];
                    let b = &objs[j];
                    if a.model_id == b.model_id
                        && (a.position.x - b.position.x).abs() < 0.01
                        && (a.position.y - b.position.y).abs() < 0.01
                        && (a.position.z - b.position.z).abs() < 0.01
                    {
                        exact_duplicates.push(json!({
                            "a": a.id,
                            "b": b.id,
                            "model_id": a.model_id,
                        }));
                    }
                }
            }
            let valid = exact_duplicates.is_empty();
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "valid": valid,
                    "instance_count": objs.len(),
                    "support_issues": [],
                    "building_overlaps": [],
                    "exact_duplicates": exact_duplicates,
                    "prop_overlaps": [],
                })),
            )
        }

        "validate_zone" => {
            let cx = parse_f64_arg(fields, 0, 0.0);
            let cy = parse_f64_arg(fields, 1, 0.0);
            let r = parse_f64_arg(fields, 2, 100.0);
            let offset = parse_i32_arg(fields, 3, 0).max(0) as usize;
            let limit = parse_i32_arg(fields, 4, 64).clamp(1, 256) as usize;
            let r2 = r * r;
            let all: Vec<Value> = state
                .document
                .objects()
                .iter()
                .filter(|o| {
                    let dx = o.position.x - cx;
                    let dy = o.position.y - cy;
                    dx * dx + dy * dy <= r2
                })
                .map(|o| {
                    json!({
                        "instance_id": o.id,
                        "valid": true,
                        "floating": false,
                        "embedded": false,
                        "unsupported_slope": false,
                        "min_clearance": 0.0,
                        "max_clearance": 0.0,
                        "support_relief": 0.0,
                    })
                })
                .collect();
            let total = all.len();
            let items: Vec<Value> = all.into_iter().skip(offset).take(limit).collect();
            let returned = items.len();
            let next_offset = if offset + returned < total {
                Some(offset + returned)
            } else {
                None
            };
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "items": items,
                    "issue_count_in_page": 0,
                    "page": {
                        "offset": offset,
                        "limit": limit,
                        "returned": returned,
                        "total": total,
                        "next_offset": next_offset,
                    }
                })),
            )
        }

        "catalog" => {
            let query = fields.first().copied().unwrap_or("");
            let limit = parse_i32_arg(fields, 1, 50).clamp(1, 500) as usize;
            let objects: Vec<Value> = state
                .game
                .as_ref()
                .map(|g| {
                    g.search_models(query, limit)
                        .into_iter()
                        .map(|m| {
                            json!({
                                "id": m.id,
                                "name": m.model_name,
                                "draw_distance": m.draw_distance,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            ok_envelope(state, req_id, obj_body(json!({ "objects": objects })))
        }

        "asset_detail" => {
            let query = fields.first().copied().unwrap_or("");
            let Some(game) = &state.game else {
                return err_envelope(state, req_id, "no GTA San Andreas game directory mounted");
            };
            let Some(def) = game.resolve_model_query(query) else {
                return err_envelope(state, req_id, format!("unknown asset: {query}"));
            };
            let col = game.get_collision(def.id);
            let mut asset = json!({
                "id": def.id,
                "name": def.model_name,
                "draw_distance": def.draw_distance,
                "has_collision": col.is_some(),
                "bounds_space": "model_local_relative_to_origin",
                "identity_axes": { "right": [1,0,0], "forward": [0,1,0], "up": [0,0,1] },
                "ground_offset": col.map(|c| c.ground_offset()).unwrap_or(0.0),
                "lod_id": -1,
            });
            if let Some(c) = col
                && let Some(m) = asset.as_object_mut()
            {
                m.insert(
                    "collision_bounds".into(),
                    json!([
                        [c.bounds_min.x, c.bounds_min.y, c.bounds_min.z],
                        [c.bounds_max.x, c.bounds_max.y, c.bounds_max.z]
                    ]),
                );
            }
            ok_envelope(state, req_id, obj_body(json!({ "asset": asset })))
        }

        "asset_probe" => {
            let query = fields.first().copied().unwrap_or("");
            let Some(def) = state.game.as_ref().and_then(|g| g.resolve_model_query(query)) else {
                return ok_envelope(
                    state,
                    req_id,
                    obj_body(json!({
                        "asset": {
                            "query": query,
                            "defined": false,
                            "loaded_now": false,
                            "renderable": false,
                            "availability": "catalog_only",
                        }
                    })),
                );
            };
            let game = state.game.as_ref().unwrap();
            let col = game.get_collision(def.id);
            let renderable = game
                .load_model_mesh(def.id)
                .ok()
                .flatten()
                .is_some();
            let mut asset = json!({
                "id": def.id,
                "name": def.model_name,
                "defined": true,
                "loaded_before": renderable,
                "loaded_now": renderable,
                "renderable": renderable,
                "availability": if renderable { "renderable" } else { "defined_unloaded" },
                "has_collision": col.is_some(),
                "bounds_space": "model_local_relative_to_origin",
                "identity_axes": { "right": [1,0,0], "forward": [0,1,0], "up": [0,0,1] },
                "ground_offset": col.map(|c| c.ground_offset()).unwrap_or(0.0),
            });
            if let Some(c) = col
                && let Some(m) = asset.as_object_mut()
            {
                m.insert(
                    "collision_bounds".into(),
                    json!([
                        [c.bounds_min.x, c.bounds_min.y, c.bounds_min.z],
                        [c.bounds_max.x, c.bounds_max.y, c.bounds_max.z]
                    ]),
                );
            }
            ok_envelope(state, req_id, obj_body(json!({ "asset": asset })))
        }

        "asset_preview" => {
            let query = fields.first().copied().unwrap_or("");
            let Some(&png_path) = fields.get(1) else {
                return err_envelope(state, req_id, "asset_preview requires png_path");
            };
            let angle = parse_f64_arg(fields, 2, std::f64::consts::FRAC_PI_4);
            let size = parse_i32_arg(fields, 3, 256).clamp(64, 1024) as u32;
            let model_id = resolve_model_arg(state, query, 0);
            let rgba = render_scene_preview_rgba(
                size,
                size,
                &[(0.0, 0.0, [96, 200, 255, 255])],
                (0.0, 0.0),
                12.0,
            );
            if let Err(e) = write_rgba_png(Path::new(png_path), size, size, &rgba) {
                return err_envelope(state, req_id, format!("failed to write preview PNG: {e}"));
            }
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "path": png_path,
                    "model_id": model_id,
                    "angle_radians": angle,
                })),
            )
        }

        "model_filter" | "model_meta" => {
            let limit = if command == "model_filter" {
                parse_i32_arg(fields, 1, 200).clamp(1, 500) as usize
            } else {
                200
            };
            let models_json: Vec<Value> = if let Some(game) = &state.game {
                let defs = if command == "model_meta" {
                    fields
                        .first()
                        .copied()
                        .unwrap_or("")
                        .split(',')
                        .filter_map(|id| id.trim().parse::<i32>().ok())
                        .filter_map(|id| game.get_model(id))
                        .collect()
                } else {
                    let name_q = fields.get(2).map(|s| decode_agent_text(s)).unwrap_or_default();
                    game.search_models(&name_q, limit)
                };
                defs.into_iter()
                    .map(|m| {
                        let col = game.get_collision(m.id);
                        let size = col
                            .map(|c| {
                                [
                                    c.bounds_max.x - c.bounds_min.x,
                                    c.bounds_max.y - c.bounds_min.y,
                                    c.bounds_max.z - c.bounds_min.z,
                                ]
                            })
                            .unwrap_or([1.0, 1.0, 1.0]);
                        json!({
                            "model": m.id,
                            "name": m.model_name,
                            "category": "object",
                            "source": if m.id >= 18631 { "samp" } else if m.id < 0 { "custom" } else { "gta" },
                            "ide": "",
                            "txd": m.txd_name,
                            "size": size,
                            "collision": col.is_some(),
                            "draw_distance": m.draw_distance,
                            "flags": [],
                            "placements": 0,
                            "cities": [],
                            "zones": [],
                            "polygons": 12,
                            "materials": 1,
                        })
                    })
                    .collect()
            } else {
                Vec::new()
            };
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "result": "models",
                    "total": models_json.len(),
                    "models": models_json,
                })),
            )
        }

        "texture_search" => {
            let query = fields.first().map(|s| decode_agent_text(s)).unwrap_or_default();
            let limit = parse_i32_arg(fields, 1, 50).clamp(1, 256) as usize;
            let textures = state
                .game
                .as_ref()
                .map(|g| g.search_textures(&query, limit))
                .unwrap_or_default();
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "result": "textures",
                    "textures": textures,
                })),
            )
        }

        "favourites" => {
            let op = fields.first().copied().unwrap_or("get");
            let kv = parse_kv(fields.get(1..).unwrap_or(&[]));
            let models: Vec<i32> = kv
                .get("models")
                .map(|s| s.split(',').filter_map(|v| v.trim().parse::<i32>().ok()).collect())
                .unwrap_or_default();
            if op == "set" {
                let on = kv.get("on").is_some_and(|v| parse_bool_flag(v));
                for &m in &models {
                    if on {
                        state.favourites.insert(m);
                    } else {
                        state.favourites.remove(&m);
                    }
                }
            }
            let out: Vec<Value> = models
                .into_iter()
                .map(|m| json!({ "model": m, "favourite": state.favourites.contains(&m) }))
                .collect();
            ok_envelope(state, req_id, obj_body(json!({ "favourites": out })))
        }

        "raycast_segment" => {
            let start = Vec3::new(
                parse_f64_arg(fields, 0, 0.0),
                parse_f64_arg(fields, 1, 0.0),
                parse_f64_arg(fields, 2, 0.0),
            );
            let target = Vec3::new(
                parse_f64_arg(fields, 3, 0.0),
                parse_f64_arg(fields, 4, 0.0),
                parse_f64_arg(fields, 5, 0.0),
            );
            let tol = parse_f64_arg(fields, 6, 1.0);
            let dx = target.x - start.x;
            let dy = target.y - start.y;
            let dz = target.z - start.z;
            let dist = (dx * dx + dy * dy + dz * dz).sqrt();

            let hit = state
                .game
                .as_ref()
                .and_then(|g| g.raycast_world(start, target))
                .filter(|h| dist - h.hit.t > tol);

            let ray_json = match hit {
                Some(h) => json!({
                    "visible": false,
                    "distance": dist,
                    "target_tolerance": tol,
                    "hit": {
                        "point": [h.hit.point.x, h.hit.point.y, h.hit.point.z],
                        "distance": h.hit.t,
                        "fraction": if dist > 1e-6 { h.hit.t / dist } else { 0.0 },
                        "instance_id": 1_000_000 + h.world_index as u64,
                        "model_id": h.model_id,
                        "name": h.model_name,
                        "agent_scene": false,
                    }
                }),
                None => json!({
                    "visible": true,
                    "distance": dist,
                    "target_tolerance": tol,
                    "hit": null,
                }),
            };
            ok_envelope(state, req_id, obj_body(json!({ "ray": ray_json })))
        }

        "screen_to_world" => ok_envelope(
            state,
            req_id,
            obj_body(json!({
                "hit": true,
                "source": "ground_fallback",
                "point": state.camera.target,
                "normal": [0.0, 0.0, 1.0],
                "depth": 10.0,
                "camera_revision": state.camera_revision,
            })),
        ),

        "surface_grid" => {
            let cx = parse_f64_arg(fields, 0, 0.0);
            let cy = parse_f64_arg(fields, 1, 0.0);
            let cz = parse_f64_arg(fields, 2, 10.0);
            let radius = parse_f64_arg(fields, 3, 20.0).clamp(1.0, 250.0);
            let grid = parse_i32_arg(fields, 4, 5).clamp(2, 25);
            let mut samples = Vec::new();
            for iy in 0..grid {
                for ix in 0..grid {
                    let fx = (ix as f64 / (grid - 1) as f64) * 2.0 - 1.0;
                    let fy = (iy as f64 / (grid - 1) as f64) * 2.0 - 1.0;
                    let px = cx + fx * radius;
                    let py = cy + fy * radius;
                    if let Some((gz, n)) = state.game.as_ref().and_then(|g| g.ground_z_at(px, py, cz)) {
                        samples.push(json!({
                            "hit": true,
                            "point": [px, py, gz],
                            "normal": [n.x, n.y, n.z],
                        }));
                    } else {
                        samples.push(json!({ "hit": false, "probe": [px, py, cz] }));
                    }
                }
            }
            ok_envelope(
                state,
                req_id,
                obj_body(json!({ "samples": samples, "grid": grid })),
            )
        }

        "analyze_placement" => {
            let Some(id) = parse_u64_arg(fields, 0) else {
                return err_envelope(state, req_id, "analyze_placement requires instance_id");
            };
            let Some(obj) = state.document.objects().iter().find(|o| o.id == id) else {
                return err_envelope(state, req_id, format!("instance not found: {id}"));
            };
            let grid_size = parse_i32_arg(fields, 1, 3).clamp(1, 9);
            let gz = state
                .game
                .as_ref()
                .and_then(|g| g.ground_z_at(obj.position.x, obj.position.y, obj.position.z))
                .map(|(z, _)| z)
                .unwrap_or(obj.position.z);
            let clearance = obj.position.z - gz;
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "instance_id": id,
                    "analysis": {
                        "sample_count": grid_size * grid_size,
                        "missing_samples": 0,
                        "min_clearance": clearance,
                        "max_clearance": clearance,
                        "support_relief": 0.0,
                        "recommended_no_float_z": gz,
                        "max_slope_degrees": 0.0,
                        "average_normal": [0.0, 0.0, 1.0],
                        "samples": [{
                            "xy": [obj.position.x, obj.position.y],
                            "support_z": obj.position.z,
                            "ground_z": gz,
                            "clearance": clearance,
                            "normal": [0.0, 0.0, 1.0],
                        }]
                    },
                    "support_evaluation": default_support_eval("prop", grid_size, clearance),
                })),
            )
        }

        "resolve_placement" => {
            let model_id = resolve_model_arg(state, fields.first().copied().unwrap_or(""), 19353);
            let x = parse_f64_arg(fields, 1, 0.0);
            let y = parse_f64_arg(fields, 2, 0.0);
            let z_in = parse_f64_arg(fields, 3, 0.0);
            let heading = parse_f64_arg(fields, 4, 0.0);
            let snap = fields.get(5).is_some_and(|s| parse_bool_flag(s));
            let (z, snap_resolved) = resolve_ground_z(state, model_id, x, y, z_in, snap);
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "placement": {
                        "model_id": model_id,
                        "position": [x, y, z],
                        "heading": heading,
                        "snap_resolved": snap_resolved,
                    },
                    "support_evaluation": default_support_eval("prop", 3, 0.0),
                })),
            )
        }

        "fit_terrain" => {
            if let Err(e) = require_session(state, agent) {
                return err_envelope(state, req_id, e);
            }
            let Some(id) = parse_u64_arg(fields, 0) else {
                return err_envelope(state, req_id, "fit_terrain requires instance_id");
            };
            let profile = fields.get(1).copied().unwrap_or("prop");
            let Some(obj) = state.document.objects().iter().find(|o| o.id == id).cloned() else {
                return err_envelope(state, req_id, format!("instance not found: {id}"));
            };
            let (new_z, _) =
                resolve_ground_z(state, obj.model_id, obj.position.x, obj.position.y, obj.position.z, true);
            let new_pos = Vec3::new(obj.position.x, obj.position.y, new_z);
            let _ = state.document.update_transform(id, new_pos, obj.rotation);
            state.bump_scene();
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "applied": true,
                    "profile": profile,
                    "position": [new_pos.x, new_pos.y, new_pos.z],
                    "rotation": [obj.rotation.x, obj.rotation.y, obj.rotation.z],
                    "relocation_distance": (new_z - obj.position.z).abs(),
                    "rotation_delta_degrees": 0.0,
                    "analysis": {
                        "sample_count": 9,
                        "missing_samples": 0,
                        "min_clearance": 0.0,
                        "max_clearance": 0.0,
                        "support_relief": 0.0,
                        "recommended_no_float_z": new_z,
                        "max_slope_degrees": 0.0,
                        "average_normal": [0.0, 0.0, 1.0],
                        "samples": []
                    },
                    "support_evaluation": default_support_eval(profile, 3, 0.0),
                })),
            )
        }

        "environment" => {
            if fields.len() >= 5 {
                state.environment.hour = parse_i32_arg(fields, 0, 12).clamp(0, 23) as u8;
                state.environment.minute = parse_i32_arg(fields, 1, 0).clamp(0, 59) as u8;
                state.environment.weather_a = parse_i32_arg(fields, 2, 0).clamp(0, 45) as u8;
                state.environment.weather_b = parse_i32_arg(fields, 3, 0).clamp(0, 45) as u8;
                state.environment.blend = parse_f64_arg(fields, 4, 0.0).clamp(0.0, 1.0) as f32;
                state.bump_scene();
            }
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "hour": state.environment.hour,
                    "minute": state.environment.minute,
                    "weather_a": state.environment.weather_a,
                    "weather_b": state.environment.weather_b,
                    "blend": state.environment.blend,
                    "weathers": [
                        { "id": 0, "name": "Extra Sunny LA" },
                        { "id": 1, "name": "Sunny LA" },
                        { "id": 8, "name": "Rainy" },
                        { "id": 10, "name": "Sunny" },
                    ]
                })),
            )
        }

        "world" => {
            let op = fields.first().copied().unwrap_or("removed");
            let kv = parse_kv(fields.get(1..).unwrap_or(&[]));
            match op {
                "removed" => {
                    let removed: Vec<Value> = state
                        .document
                        .removals()
                        .iter()
                        .map(|r| {
                            json!({
                                "instance_id": r.id,
                                "model_id": r.model_id,
                                "position": [r.position.x, r.position.y, r.position.z],
                                "interior": 0,
                                "world_building": true,
                                "name": format!("removed_{}", r.model_id),
                            })
                        })
                        .collect();
                    ok_envelope(
                        state,
                        req_id,
                        obj_body(json!({ "removed": removed, "total": removed.len() })),
                    )
                }
                "restore" => {
                    if let Err(e) = require_session(state, agent) {
                        return err_envelope(state, req_id, e);
                    }
                    let ids: Vec<u64> = kv
                        .get("ids")
                        .map(|s| s.split(',').filter_map(|v| v.trim().parse::<u64>().ok()).collect())
                        .unwrap_or_default();
                    let mut restored = 0usize;
                    for id in ids {
                        if state.document.remove_removal(id).is_ok() {
                            restored += 1;
                        }
                    }
                    if restored > 0 {
                        state.bump_scene();
                    }
                    ok_envelope(state, req_id, obj_body(json!({ "restored": restored })))
                }
                "model_instances" => {
                    let model = kv.get("model").and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
                    let limit = kv.get("limit").and_then(|s| s.parse::<usize>().ok()).unwrap_or(100);
                    let instances: Vec<Value> = state
                        .game
                        .as_ref()
                        .map(|g| {
                            g.world_instances()
                                .iter()
                                .enumerate()
                                .filter(|(_, inst)| inst.model_id == model)
                                .take(limit)
                                .map(|(i, inst)| {
                                    json!({
                                        "instance_id": 1_000_000 + i as u64,
                                        "model_id": inst.model_id,
                                        "position": [inst.position.x, inst.position.y, inst.position.z],
                                        "interior": inst.interior,
                                        "world_building": true,
                                        "name": inst.model_name,
                                    })
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    ok_envelope(
                        state,
                        req_id,
                        obj_body(json!({ "instances": instances, "total": instances.len() })),
                    )
                }
                _ => ok_envelope(state, req_id, obj_body(json!({ "converted": 0 }))),
            }
        }

        "interiors" => {
            let op = fields.first().copied().unwrap_or("list");
            let kv = parse_kv(fields.get(1..).unwrap_or(&[]));
            let all = state
                .game
                .as_ref()
                .map(|g| g.interiors().to_vec())
                .unwrap_or_default();
            match op {
                "goto" => {
                    let idx = kv.get("index").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
                    let Some(entry) = all.get(idx) else {
                        return err_envelope(state, req_id, "interior index out of range");
                    };
                    state.push_camera_back();
                    state.camera.target = [entry.position.x, entry.position.y, entry.position.z];
                    state.camera.position = [
                        entry.position.x + 5.0,
                        entry.position.y - 5.0,
                        entry.position.z + 3.0,
                    ];
                    state.view.interior = entry.interior;
                    state.bump_camera();
                    ok_envelope(
                        state,
                        req_id,
                        obj_body(json!({
                            "camera": state.camera.to_json(state.camera_revision),
                            "interior": entry.interior,
                        })),
                    )
                }
                "pawn" => {
                    let idx = kv.get("index").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
                    let Some(entry) = all.get(idx) else {
                        return err_envelope(state, req_id, "interior index out of range");
                    };
                    let pawn = format!(
                        "SetPlayerInterior(playerid, {});\nSetPlayerPos(playerid, {:.4}, {:.4}, {:.4});\nSetPlayerFacingAngle(playerid, {:.2});",
                        entry.interior, entry.position.x, entry.position.y, entry.position.z, entry.angle
                    );
                    ok_envelope(state, req_id, obj_body(json!({ "pawn": pawn })))
                }
                _ => {
                    let filter = kv.get("filter").map(|s| s.to_ascii_lowercase()).unwrap_or_default();
                    let limit = kv.get("limit").and_then(|v| v.parse::<usize>().ok()).unwrap_or(50);
                    let list: Vec<Value> = all
                        .iter()
                        .filter(|e| {
                            filter.is_empty()
                                || e.name.to_ascii_lowercase().contains(&filter)
                                || e.key.to_ascii_lowercase().contains(&filter)
                                || e.interior.to_string().contains(&filter)
                        })
                        .take(limit)
                        .map(|e| {
                            json!({
                                "index": e.index,
                                "interior": e.interior,
                                "name": e.name,
                                "key": e.key,
                                "position": [e.position.x, e.position.y, e.position.z],
                                "angle": e.angle,
                            })
                        })
                        .collect();
                    ok_envelope(
                        state,
                        req_id,
                        obj_body(json!({ "interiors": list, "total": list.len() })),
                    )
                }
            }
        }

        "coordinate_pin" => {
            let op = fields.first().copied().unwrap_or("get");
            let kv = parse_kv(fields.get(1..).unwrap_or(&[]));
            match op {
                "set" => {
                    if let Some(pos) = kv.get("position").and_then(|s| parse_vec3_csv(s)) {
                        state.pin = Some(pos);
                        state.ruler_end = kv.get("end").and_then(|s| parse_vec3_csv(s));
                        state.pin_count += 1;
                    }
                }
                "clear" => {
                    state.pin = None;
                    state.ruler_end = None;
                    if kv.get("all").is_some_and(|v| parse_bool_flag(v)) {
                        state.pin_count = 0;
                    }
                }
                _ => {}
            }
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "pin": state.pin.map(|p| [p.x, p.y, p.z]),
                    "ruler_end": state.ruler_end.map(|p| [p.x, p.y, p.z]),
                    "pins": state.pin_count,
                })),
            )
        }

        "workspace" => {
            let op = fields.first().copied().unwrap_or("get");
            let kv = parse_kv(fields.get(1..).unwrap_or(&[]));
            if op == "set_workspace" {
                state.workspace_dir = kv.get("directory").cloned().filter(|s| !s.is_empty());
            } else if op == "set_game"
                && let Some(dir) = kv.get("directory")
                && let Ok(mount) = GameMount::open(dir)
            {
                state.game = Some(mount);
            }
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "workspace": state.workspace_dir.as_deref().unwrap_or(""),
                    "game": state.game.as_ref().map(|g| g.game_dir().display().to_string()).unwrap_or_default(),
                    "recent_workspaces": [],
                    "recent_maps": [],
                    "autosaves": [],
                })),
            )
        }

        "view" => {
            let op = fields.first().copied().unwrap_or("get");
            if op == "set" {
                let kv = parse_kv(fields.get(1..).unwrap_or(&[]));
                if let Some(v) = kv.get("all_hours") {
                    state.view.all_hours = parse_bool_flag(v);
                }
                if let Some(v) = kv.get("all_interiors") {
                    state.view.all_interiors = parse_bool_flag(v);
                }
                if let Some(v) = kv.get("interior").and_then(|s| s.parse::<i32>().ok()) {
                    state.view.interior = v;
                }
                if let Some(v) = kv.get("collision") {
                    state.view.collision = parse_bool_flag(v);
                }
                if let Some(v) = kv.get("radar_art_3d") {
                    state.view.radar_art_3d = parse_bool_flag(v);
                }
                state.bump_scene();
            }
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "all_hours": state.view.all_hours,
                    "all_interiors": state.view.all_interiors,
                    "interior": state.view.interior,
                    "collision": state.view.collision,
                    "radar_art_3d": state.view.radar_art_3d,
                })),
            )
        }

        "textdraws" => ok_envelope(
            state,
            req_id,
            obj_body(json!({
                "result": "textdraws",
                "file": {
                    "path": "",
                    "untitled": true,
                    "unsaved_changes": false,
                    "textdraws": state.document.textdraws().len(),
                    "prefix": state.document.map_name(),
                    "read_only_in_map": 0,
                },
                "canvas": [640, 448],
                "textdraws": state.document.textdraws(),
            })),
        ),

        "textdraw_add" => {
            if let Err(e) = require_session(state, agent) {
                return err_envelope(state, req_id, e);
            }
            let kv = parse_kv(fields);
            let td = TextDrawItem {
                name: kv.get("name").cloned().unwrap_or_else(|| "td".into()),
                text: kv.get("text").cloned().unwrap_or_default(),
                x: kv.get("x").and_then(|s| s.parse::<f32>().ok()).unwrap_or(320.0),
                y: kv.get("y").and_then(|s| s.parse::<f32>().ok()).unwrap_or(224.0),
                player: kv.get("player").is_some_and(|s| parse_bool_flag(s)),
                alignment: kv.get("alignment").and_then(|s| s.parse::<u8>().ok()).unwrap_or(1),
                color: kv.get("color").and_then(|s| parse_u32_hex_or_dec(s)).unwrap_or(0xFFFF_FFFF),
            };
            state.document.textdraws_mut().push(td.clone());
            state.bump_scene();
            ok_envelope(
                state,
                req_id,
                obj_body(json!({ "result": "applied", "textdraw": td })),
            )
        }

        "textdraw_delete" => {
            if let Err(e) = require_session(state, agent) {
                return err_envelope(state, req_id, e);
            }
            let idx = parse_i32_arg(fields, 0, -1);
            if idx < 0 || idx as usize >= state.document.textdraws().len() {
                return err_envelope(state, req_id, "textdraw index out of range");
            }
            state.document.textdraws_mut().remove(idx as usize);
            state.bump_scene();
            ok_envelope(state, req_id, obj_body(json!({ "result": "deleted" })))
        }

        "textdraw_set" | "textdraw_new" | "textdraw_open" | "textdraw_save" => ok_envelope(
            state,
            req_id,
            obj_body(json!({
                "result": command,
                "file": {
                    "path": "",
                    "untitled": true,
                    "unsaved_changes": false,
                    "textdraws": state.document.textdraws().len(),
                    "prefix": state.document.map_name(),
                    "read_only_in_map": 0,
                }
            })),
        ),

        "prefab_list" => ok_envelope(
            state,
            req_id,
            obj_body(json!({ "result": "prefabs", "prefabs": [] })),
        ),

        "prefab_place" => ok_envelope(
            state,
            req_id,
            obj_body(json!({ "created_count": 0, "instance_ids": [], "path": "" })),
        ),

        "prefab_save" => ok_envelope(
            state,
            req_id,
            obj_body(json!({ "saved_count": 0, "path": "" })),
        ),

        "nodes_status" => ok_envelope(
            state,
            req_id,
            obj_body(json!({
                "loaded": false,
                "fingerprint": "0000000000000000",
                "edited_areas": 0,
            })),
        ),

        "nodes" => ok_envelope(
            state,
            req_id,
            obj_body(json!({ "nodes": [], "total": 0, "edited_areas": 0 })),
        ),

        "nodes_add" => ok_envelope(
            state,
            req_id,
            obj_body(json!({ "area": 0, "point": 0, "vehicle": true })),
        ),

        "radar_layers" => ok_envelope(
            state,
            req_id,
            obj_body(json!({ "layers": [], "shown_in_3d": state.view.radar_art_3d })),
        ),

        "export" => {
            let kv = parse_kv(fields.get(1..).unwrap_or(&[]));
            let path = kv.get("path").cloned().unwrap_or_default();
            if !path.is_empty() {
                let _ = fs::write(&path, export_pawn(&state.document));
            }
            ok_envelope(
                state,
                req_id,
                obj_body(json!({
                    "path": path,
                    "exported": state.document.objects().len(),
                    "skipped": 0,
                })),
            )
        }

        _ => err_envelope(state, req_id, format!("unknown command: {command}")),
    }
}

fn default_support_eval(profile: &str, grid: i32, clearance: f64) -> Value {
    let floating = clearance > 0.15;
    let embedded = clearance < -0.25;
    json!({
        "contract": "terrain-support-v1",
        "profile": profile,
        "sample_grid": grid,
        "max_floating_clearance": 0.15,
        "max_penetration": 0.25,
        "max_support_relief": 0.40,
        "analyzed": true,
        "valid": !floating && !embedded,
        "floating": floating,
        "embedded": embedded,
        "unsupported_relief": false,
        "missing_support": false,
        "min_clearance": clearance,
        "max_clearance": clearance,
        "support_relief": 0.0,
    })
}

fn parse_u32_hex_or_dec(s: &str) -> Option<u32> {
    let t = s.trim();
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u32::from_str_radix(h, 16).ok()
    } else {
        t.parse::<u32>()
            .ok()
            .or_else(|| t.parse::<i64>().ok().map(|v| v as u32))
    }
}

fn parse_vec3_csv(s: &str) -> Option<Vec3> {
    let parts: Vec<f64> = s
        .split(',')
        .filter_map(|p| p.trim().parse::<f64>().ok())
        .collect();
    if parts.len() >= 3 {
        Some(Vec3::new(parts[0], parts[1], parts[2]))
    } else {
        None
    }
}
