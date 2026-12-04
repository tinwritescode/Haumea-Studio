use haumea_core::game::{GameMount, GameSummary};
use haumea_core::ide::ModelDef;
use haumea_core::ipl::IplInstance;
use haumea_core::math::{RotationDegrees, Vec3};
use haumea_core::pawn::{PawnImportReport, export_pawn, parse_pawn};
use haumea_core::rw::encode_mesh_binary;
use haumea_core::scene::{MapDocument, MaterialOverride, PawnFormat, SceneSnapshot};
use serde::Serialize;
use std::fs;
use std::path::Path;
use std::sync::Mutex;
use tauri::State;
use tauri::ipc::Response;

struct EditorState {
    game: Option<GameMount>,
    document: MapDocument,
}

impl Default for EditorState {
    fn default() -> Self {
        let mut document = MapDocument::new("grove_starter", PawnFormat::Streamer);
        // Seed a small starter scene so the viewport is immediately interactive before opening a map
        document.insert_imported_object(haumea_core::scene::PlacedObject {
            id: 0,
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
        });
        document.insert_imported_object(haumea_core::scene::PlacedObject {
            id: 0,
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
        });
        Self {
            game: None,
            document,
        }
    }
}

struct AppState(Mutex<EditorState>);

#[derive(Debug, Serialize)]
struct ImportPawnResponse {
    scene: SceneSnapshot,
    report: PawnImportReport,
}

#[tauri::command]
fn mount_game(path: String, state: State<'_, AppState>) -> Result<GameSummary, String> {
    let mount = GameMount::open(&path).map_err(|e| e.to_string())?;
    let summary = mount.summary();
    let mut guard = state.0.lock().map_err(|e| e.to_string())?;
    guard.game = Some(mount);
    Ok(summary)
}

#[tauri::command]
fn get_game_summary(state: State<'_, AppState>) -> Result<Option<GameSummary>, String> {
    let guard = state.0.lock().map_err(|e| e.to_string())?;
    Ok(guard.game.as_ref().map(GameMount::summary))
}

#[tauri::command]
fn search_models(
    query: String,
    limit: usize,
    state: State<'_, AppState>,
) -> Result<Vec<ModelDef>, String> {
    let guard = state.0.lock().map_err(|e| e.to_string())?;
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
    let guard = state.0.lock().map_err(|e| e.to_string())?;
    let Some(game) = &guard.game else {
        return Ok(Vec::new());
    };
    let r2 = radius * radius;
    Ok(game
        .world_instances()
        .iter()
        .filter(|inst| {
            let dx = inst.position.x - x;
            let dy = inst.position.y - y;
            dx * dx + dy * dy <= r2
        })
        .take(limit.min(500))
        .cloned()
        .collect())
}

/// Returns a packed `HM3D` little-endian binary buffer (zero JSON overhead) for a GTA/SA-MP model.
#[tauri::command]
fn get_model_mesh_binary(model_id: i32, state: State<'_, AppState>) -> Result<Response, String> {
    let guard = state.0.lock().map_err(|e| e.to_string())?;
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

/// Returns a packed `HMTX` binary buffer (`b"HMTX" + width:u32 + height:u32 + RGBA8`) for a model's primary texture.
#[tauri::command]
fn get_model_texture_binary(model_id: i32, state: State<'_, AppState>) -> Result<Response, String> {
    let guard = state.0.lock().map_err(|e| e.to_string())?;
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
    let guard = state.0.lock().map_err(|e| e.to_string())?;
    Ok(guard.document.snapshot())
}

#[tauri::command]
fn new_map(
    map_name: String,
    format: PawnFormat,
    state: State<'_, AppState>,
) -> Result<SceneSnapshot, String> {
    let mut guard = state.0.lock().map_err(|e| e.to_string())?;
    guard.document = MapDocument::new(map_name, format);
    Ok(guard.document.snapshot())
}

#[tauri::command]
fn set_map_format(
    format: PawnFormat,
    state: State<'_, AppState>,
) -> Result<SceneSnapshot, String> {
    let mut guard = state.0.lock().map_err(|e| e.to_string())?;
    guard.document.set_format(format);
    Ok(guard.document.snapshot())
}

#[tauri::command]
fn import_pawn(
    map_name: String,
    source: String,
    state: State<'_, AppState>,
) -> Result<ImportPawnResponse, String> {
    let parsed = parse_pawn(&map_name, &source);
    let mut guard = state.0.lock().map_err(|e| e.to_string())?;
    guard.document = parsed.document;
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
    let map_name = Path::new(&path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("imported_map")
        .to_string();
    let parsed = parse_pawn(&map_name, &source);
    let mut guard = state.0.lock().map_err(|e| e.to_string())?;
    guard.document = parsed.document;
    Ok(ImportPawnResponse {
        scene: guard.document.snapshot(),
        report: parsed.report,
    })
}

#[tauri::command]
fn export_pawn_code(state: State<'_, AppState>) -> Result<String, String> {
    let guard = state.0.lock().map_err(|e| e.to_string())?;
    Ok(export_pawn(&guard.document))
}

#[tauri::command]
fn save_pawn_file(path: String, state: State<'_, AppState>) -> Result<SceneSnapshot, String> {
    let mut guard = state.0.lock().map_err(|e| e.to_string())?;
    let code = export_pawn(&guard.document);
    fs::write(&path, code).map_err(|e| e.to_string())?;
    guard.document.mark_clean();
    Ok(guard.document.snapshot())
}

#[tauri::command]
fn add_object(
    model_id: i32,
    position: Vec3,
    rotation: RotationDegrees,
    state: State<'_, AppState>,
) -> Result<SceneSnapshot, String> {
    let mut guard = state.0.lock().map_err(|e| e.to_string())?;
    guard.document.add_object(model_id, position, rotation);
    Ok(guard.document.snapshot())
}

#[tauri::command]
fn update_object_transform(
    id: u64,
    position: Vec3,
    rotation: RotationDegrees,
    state: State<'_, AppState>,
) -> Result<SceneSnapshot, String> {
    let mut guard = state.0.lock().map_err(|e| e.to_string())?;
    guard
        .document
        .update_transform(id, position, rotation)
        .map_err(|e| e.to_string())?;
    Ok(guard.document.snapshot())
}

#[tauri::command]
fn set_object_material(
    id: u64,
    material: MaterialOverride,
    state: State<'_, AppState>,
) -> Result<SceneSnapshot, String> {
    let mut guard = state.0.lock().map_err(|e| e.to_string())?;
    guard
        .document
        .set_material(id, material)
        .map_err(|e| e.to_string())?;
    Ok(guard.document.snapshot())
}

#[tauri::command]
fn duplicate_object(
    id: u64,
    offset: Vec3,
    state: State<'_, AppState>,
) -> Result<SceneSnapshot, String> {
    let mut guard = state.0.lock().map_err(|e| e.to_string())?;
    guard
        .document
        .duplicate_object(id, offset)
        .map_err(|e| e.to_string())?;
    Ok(guard.document.snapshot())
}

#[tauri::command]
fn delete_object(id: u64, state: State<'_, AppState>) -> Result<SceneSnapshot, String> {
    let mut guard = state.0.lock().map_err(|e| e.to_string())?;
    guard
        .document
        .delete_object(id)
        .map_err(|e| e.to_string())?;
    Ok(guard.document.snapshot())
}

#[tauri::command]
fn undo_scene(state: State<'_, AppState>) -> Result<SceneSnapshot, String> {
    let mut guard = state.0.lock().map_err(|e| e.to_string())?;
    guard.document.undo();
    Ok(guard.document.snapshot())
}

#[tauri::command]
fn redo_scene(state: State<'_, AppState>) -> Result<SceneSnapshot, String> {
    let mut guard = state.0.lock().map_err(|e| e.to_string())?;
    guard.document.redo();
    Ok(guard.document.snapshot())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState(Mutex::new(EditorState::default())))
        .invoke_handler(tauri::generate_handler![
            mount_game,
            get_game_summary,
            search_models,
            get_world_instances_near,
            get_model_mesh_binary,
            get_model_texture_binary,
            get_scene,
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
