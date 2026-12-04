use haumea_core::game::{GameMount, GameSummary};
use haumea_core::ide::ModelDef;
use haumea_core::ipl::IplInstance;
use haumea_core::mapcheck::{MapCheckReport, run_map_check};
use haumea_core::math::{RotationDegrees, Vec3};
use haumea_core::pawn::{PawnImportReport, export_pawn, parse_map_file, parse_pawn};
use haumea_core::rw::encode_mesh_binary;
use haumea_core::scene::{
    ElementKind, MapDocument, MaterialOverride, PawnFormat, PlacedObject, SceneSnapshot,
};
use haumea_ipc::protocol::default_unix_socket_path;
use haumea_ipc::{EngineState, IpcServerHandle, TransportConfig, start_ipc_server};
use serde::Serialize;
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::ipc::Response;
use tauri::{Emitter, Manager, State};

struct AppState {
    engine: Arc<Mutex<EngineState>>,
    _ipc: Mutex<Option<IpcServerHandle>>,
}

#[derive(Debug, Serialize)]
struct ImportPawnResponse {
    scene: SceneSnapshot,
    report: PawnImportReport,
}

fn default_starter_state() -> EngineState {
    let mut engine = EngineState {
        document: MapDocument::new("grove_starter", PawnFormat::Streamer),
        ..EngineState::default()
    };
    engine.document.insert_imported_object(PlacedObject {
        id: 0,
        kind: ElementKind::Object,
        model_id: 19353,
        position: Vec3::new(0.0, 0.0, 1.5),
        rotation: RotationDegrees::new(0.0, 0.0, 0.0),
        source_degrees: Some([0.0, 0.0, 0.0]),
        draw_distance: 300.0,
        stream_distance: 300.0,
        world_id: -1,
        interior_id: -1,
        label: Some("wall_north".into()),
        group: Some("Starter".into()),
        materials: Vec::new(),
        extra: BTreeMap::new(),
    });
    engine.document.insert_imported_object(PlacedObject {
        id: 0,
        kind: ElementKind::Object,
        model_id: 1271,
        position: Vec3::new(3.0, -2.0, 0.5),
        rotation: RotationDegrees::new(0.0, 0.0, 35.0),
        source_degrees: Some([0.0, 0.0, 35.0]),
        draw_distance: 300.0,
        stream_distance: 300.0,
        world_id: -1,
        interior_id: -1,
        label: Some("crate_a".into()),
        group: Some("Starter".into()),
        materials: Vec::new(),
        extra: BTreeMap::new(),
    });
    engine
}

#[tauri::command]
fn mount_game(path: String, state: State<'_, AppState>) -> Result<GameSummary, String> {
    let mount = GameMount::open(&path).map_err(|e| e.to_string())?;
    let summary = mount.summary();
    let mut guard = state.engine.lock().map_err(|e| e.to_string())?;
    guard.game = Some(mount);
    guard.bump_scene();
    Ok(summary)
}

#[tauri::command]
fn get_game_summary(state: State<'_, AppState>) -> Result<Option<GameSummary>, String> {
    let guard = state.engine.lock().map_err(|e| e.to_string())?;
    Ok(guard.game.as_ref().map(GameMount::summary))
}

#[tauri::command]
fn search_models(
    query: String,
    limit: usize,
    state: State<'_, AppState>,
) -> Result<Vec<ModelDef>, String> {
    let guard = state.engine.lock().map_err(|e| e.to_string())?;
    let Some(game) = &guard.game else {
        return Ok(Vec::new());
    };
    Ok(game
        .search_models(&query, limit.min(200))
        .into_iter()
        .cloned()
        .collect())
}

#[tauri::command]
fn get_world_instances_near(
    x: f64,
    y: f64,
    radius: f64,
    limit: usize,
    state: State<'_, AppState>,
) -> Result<Vec<IplInstance>, String> {
    let guard = state.engine.lock().map_err(|e| e.to_string())?;
    let Some(game) = &guard.game else {
        return Ok(Vec::new());
    };
    Ok(game
        .world_instances_in_radius(x, y, radius)
        .into_iter()
        .take(limit.min(500))
        .map(|(_, inst)| inst.clone())
        .collect())
}

#[tauri::command]
fn get_model_mesh_binary(model_id: i32, state: State<'_, AppState>) -> Result<Response, String> {
    let guard = state.engine.lock().map_err(|e| e.to_string())?;
    let Some(game) = &guard.game else {
        return Ok(Response::new(Vec::new()));
    };
    let Some(model) = game
        .load_model_mesh(model_id)
        .map_err(|e| e.to_string())?
    else {
        return Ok(Response::new(Vec::new()));
    };
    Ok(Response::new(encode_mesh_binary(&model)))
}

#[tauri::command]
fn get_model_texture_binary(model_id: i32, state: State<'_, AppState>) -> Result<Response, String> {
    let guard = state.engine.lock().map_err(|e| e.to_string())?;
    let Some(game) = &guard.game else {
        return Ok(Response::new(Vec::new()));
    };
    let Some(def) = game.get_model(model_id) else {
        return Ok(Response::new(Vec::new()));
    };
    let Some(dff) = game
        .load_model_mesh(model_id)
        .map_err(|e| e.to_string())?
    else {
        return Ok(Response::new(Vec::new()));
    };
    let tex_name = dff
        .geometries
        .first()
        .and_then(|g| g.materials.first())
        .and_then(|m| m.texture_name.as_deref());
    let Some(tex_name) = tex_name else {
        return Ok(Response::new(Vec::new()));
    };
    let Some(tex) = game
        .load_texture(&def.txd_name, tex_name)
        .map_err(|e| e.to_string())?
    else {
        return Ok(Response::new(Vec::new()));
    };

    let mut buf = Vec::with_capacity(12 + tex.rgba.len());
    buf.extend_from_slice(b"HMTX");
    buf.extend_from_slice(&tex.width.to_le_bytes());
    buf.extend_from_slice(&tex.height.to_le_bytes());
    buf.extend_from_slice(&tex.rgba);
    Ok(Response::new(buf))
}

#[tauri::command]
fn get_scene(state: State<'_, AppState>) -> Result<SceneSnapshot, String> {
    let guard = state.engine.lock().map_err(|e| e.to_string())?;
    Ok(guard.document.snapshot())
}

#[tauri::command]
fn check_map(state: State<'_, AppState>) -> Result<MapCheckReport, String> {
    let guard = state.engine.lock().map_err(|e| e.to_string())?;
    Ok(run_map_check(&guard.document, guard.game.as_ref()))
}

#[tauri::command]
fn new_map(
    map_name: String,
    format: PawnFormat,
    state: State<'_, AppState>,
) -> Result<SceneSnapshot, String> {
    let mut guard = state.engine.lock().map_err(|e| e.to_string())?;
    guard.document = MapDocument::new(map_name, format);
    guard.bump_scene();
    Ok(guard.document.snapshot())
}

#[tauri::command]
fn set_map_format(
    format: PawnFormat,
    state: State<'_, AppState>,
) -> Result<SceneSnapshot, String> {
    let mut guard = state.engine.lock().map_err(|e| e.to_string())?;
    guard.document.set_format(format);
    guard.bump_scene();
    Ok(guard.document.snapshot())
}

#[tauri::command]
fn import_pawn(
    map_name: String,
    source: String,
    state: State<'_, AppState>,
) -> Result<ImportPawnResponse, String> {
    let parsed = parse_pawn(&map_name, &source);
    let mut guard = state.engine.lock().map_err(|e| e.to_string())?;
    guard.document = parsed.document;
    guard.bump_scene();
    Ok(ImportPawnResponse {
        scene: guard.document.snapshot(),
        report: parsed.report,
    })
}

#[tauri::command]
fn import_pawn_file(
    path: String,
    state: State<'_, AppState>,
) -> Result<ImportPawnResponse, String> {
    let source = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let parsed = parse_map_file(Path::new(&path), &source);
    let mut guard = state.engine.lock().map_err(|e| e.to_string())?;
    guard.document = parsed.document;
    guard.bump_scene();
    Ok(ImportPawnResponse {
        scene: guard.document.snapshot(),
        report: parsed.report,
    })
}

#[tauri::command]
fn export_pawn_code(state: State<'_, AppState>) -> Result<String, String> {
    let guard = state.engine.lock().map_err(|e| e.to_string())?;
    Ok(export_pawn(&guard.document))
}

#[tauri::command]
fn save_pawn_file(path: String, state: State<'_, AppState>) -> Result<SceneSnapshot, String> {
    let mut guard = state.engine.lock().map_err(|e| e.to_string())?;
    let code = export_pawn(&guard.document);
    fs::write(&path, code).map_err(|e| e.to_string())?;
    guard.document.set_path(Some(path));
    guard.document.mark_clean();
    guard.bump_scene();
    Ok(guard.document.snapshot())
}

#[tauri::command]
fn add_object(
    model_id: i32,
    position: Vec3,
    rotation: RotationDegrees,
    state: State<'_, AppState>,
) -> Result<SceneSnapshot, String> {
    let mut guard = state.engine.lock().map_err(|e| e.to_string())?;
    guard.document.add_object(model_id, position, rotation);
    guard.bump_scene();
    Ok(guard.document.snapshot())
}

#[tauri::command]
fn update_object_transform(
    id: u64,
    position: Vec3,
    rotation: RotationDegrees,
    state: State<'_, AppState>,
) -> Result<SceneSnapshot, String> {
    let mut guard = state.engine.lock().map_err(|e| e.to_string())?;
    guard
        .document
        .update_transform(id, position, rotation)
        .map_err(|e| e.to_string())?;
    guard.bump_scene();
    Ok(guard.document.snapshot())
}

#[tauri::command]
fn set_object_material(
    id: u64,
    material: MaterialOverride,
    state: State<'_, AppState>,
) -> Result<SceneSnapshot, String> {
    let mut guard = state.engine.lock().map_err(|e| e.to_string())?;
    guard
        .document
        .set_material(id, material)
        .map_err(|e| e.to_string())?;
    guard.bump_scene();
    Ok(guard.document.snapshot())
}

#[tauri::command]
fn duplicate_object(
    id: u64,
    offset: Vec3,
    state: State<'_, AppState>,
) -> Result<SceneSnapshot, String> {
    let mut guard = state.engine.lock().map_err(|e| e.to_string())?;
    guard
        .document
        .duplicate_object(id, offset)
        .map_err(|e| e.to_string())?;
    guard.bump_scene();
    Ok(guard.document.snapshot())
}

#[tauri::command]
fn delete_object(id: u64, state: State<'_, AppState>) -> Result<SceneSnapshot, String> {
    let mut guard = state.engine.lock().map_err(|e| e.to_string())?;
    guard
        .document
        .delete_object(id)
        .map_err(|e| e.to_string())?;
    guard.bump_scene();
    Ok(guard.document.snapshot())
}

#[tauri::command]
fn undo_scene(state: State<'_, AppState>) -> Result<SceneSnapshot, String> {
    let mut guard = state.engine.lock().map_err(|e| e.to_string())?;
    guard.document.undo();
    guard.bump_scene();
    Ok(guard.document.snapshot())
}

#[tauri::command]
fn redo_scene(state: State<'_, AppState>) -> Result<SceneSnapshot, String> {
    let mut guard = state.engine.lock().map_err(|e| e.to_string())?;
    guard.document.redo();
    guard.bump_scene();
    Ok(guard.document.snapshot())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let args: Vec<String> = env::args().collect();
    let mut game_dir: Option<String> = env::var("HAUMEA_GAME_DIR").ok();
    let mut open_map: Option<String> = None;
    let mut agent_socket: Option<PathBuf> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--game" if i + 1 < args.len() => {
                game_dir = Some(args[i + 1].clone());
                i += 2;
            }
            "--open" if i + 1 < args.len() => {
                open_map = Some(args[i + 1].clone());
                i += 2;
            }
            "--agent-socket" if i + 1 < args.len() => {
                agent_socket = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--pawn-roundtrip" if i + 2 < args.len() => {
                let source = fs::read_to_string(&args[i + 1]).expect("read input pawn");
                let parsed = parse_map_file(Path::new(&args[i + 1]), &source);
                fs::write(&args[i + 2], export_pawn(&parsed.document)).expect("write output pawn");
                return;
            }
            _ => i += 1,
        }
    }

    let mut initial = default_starter_state();
    if let Some(ref gd) = game_dir
        && let Ok(mount) = GameMount::open(gd)
    {
        initial.game = Some(mount);
    }
    if let Some(ref mp) = open_map
        && let Ok(source) = fs::read_to_string(mp)
    {
        initial.document = parse_map_file(Path::new(mp), &source).document;
    }

    let engine = Arc::new(Mutex::new(initial));
    let engine_for_setup = Arc::clone(&engine);

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState {
            engine,
            _ipc: Mutex::new(None),
        })
        .setup(move |app| {
            let handle = app.handle().clone();
            if let Ok(mut guard) = engine_for_setup.lock() {
                guard.on_change = Some(Arc::new(move || {
                    let _ = handle.emit("haumea://scene-changed", ());
                }));
            }
            let transport = if let (Ok(port_str), Ok(token)) = (
                env::var("HAUMEA_ENGINE_TCP_PORT"),
                env::var("HAUMEA_ENGINE_TOKEN"),
            ) && let Ok(port) = port_str.parse::<u16>()
            {
                TransportConfig::Tcp { port, token }
            } else {
                TransportConfig::Unix(agent_socket.unwrap_or_else(default_unix_socket_path))
            };
            if let Ok(ipc_handle) = start_ipc_server(Arc::clone(&engine_for_setup), transport)
                && let Ok(mut slot) = app.state::<AppState>()._ipc.lock()
            {
                *slot = Some(ipc_handle);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            mount_game,
            get_game_summary,
            search_models,
            get_world_instances_near,
            get_model_mesh_binary,
            get_model_texture_binary,
            get_scene,
            check_map,
            new_map,
            set_map_format,
            import_pawn,
            import_pawn_file,
            export_pawn_code,
            save_pawn_file,
            add_object,
            update_object_transform,
            set_object_material,
            duplicate_object,
            delete_object,
            undo_scene,
            redo_scene,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Haumea Studio RS");
}
