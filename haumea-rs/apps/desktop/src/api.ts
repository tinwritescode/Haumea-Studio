import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import { z } from "zod";
import {
  type DecodedHm3dMesh,
  type DecodedHmtxTexture,
  type GameSummary,
  GameSummarySchema,
  type ImportPawnResponse,
  ImportPawnResponseSchema,
  type MapCheckReport,
  MapCheckReportSchema,
  type MaterialOverride,
  type ModelDef,
  ModelDefSchema,
  type PawnFormat,
  type RotationDegrees,
  type SceneSnapshot,
  SceneSnapshotSchema,
  type Vec3,
  decodeHm3dMesh,
  decodeHmtxTexture,
} from "./domain";

export async function subscribeSceneChanges(onChange: () => void): Promise<() => void> {
  return listen("haumea://scene-changed", () => onChange());
}

export async function checkMap(): Promise<MapCheckReport> {
  return invokeParsed("check_map", {}, MapCheckReportSchema);
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

async function invokeParsed<T>(
  cmd: string,
  args: Record<string, unknown>,
  schema: z.ZodType<T, z.ZodTypeDef, unknown>,
): Promise<T> {
  const raw: unknown = await invoke(cmd, args);
  return schema.parse(raw);
}

export async function getScene(): Promise<SceneSnapshot> {
  return invokeParsed("get_scene", {}, SceneSnapshotSchema);
}

export async function getGameSummary(): Promise<GameSummary | null> {
  return invokeParsed("get_game_summary", {}, GameSummarySchema.nullable());
}

export async function pickAndMountGameDir(): Promise<GameSummary | null> {
  const selected = await open({
    directory: true,
    multiple: false,
    title: "Select GTA San Andreas Directory",
  });
  if (typeof selected !== "string") return null;
  return invokeParsed("mount_game", { path: selected }, GameSummarySchema);
}

export async function searchModels(query: string, limit = 80): Promise<ModelDef[]> {
  return invokeParsed("search_models", { query, limit }, z.array(ModelDefSchema));
}

export async function setMapFormat(format: PawnFormat): Promise<SceneSnapshot> {
  return invokeParsed("set_map_format", { format }, SceneSnapshotSchema);
}

export async function newMap(mapName: string, format: PawnFormat): Promise<SceneSnapshot> {
  return invokeParsed("new_map", { mapName, format }, SceneSnapshotSchema);
}

export async function pickAndImportPawnFile(): Promise<ImportPawnResponse | null> {
  const selected = await open({
    directory: false,
    multiple: false,
    title: "Open Pawn / MTA / IPL Map",
    filters: [{ name: "Map Files", extensions: ["pwn", "inc", "map", "ipl"] }],
  });
  if (typeof selected !== "string") return null;
  return invokeParsed("import_pawn_file", { path: selected }, ImportPawnResponseSchema);
}

export async function importPawnSource(
  mapName: string,
  source: string,
): Promise<ImportPawnResponse> {
  return invokeParsed("import_pawn", { mapName, source }, ImportPawnResponseSchema);
}

export async function exportPawnCode(): Promise<string> {
  return invokeParsed("export_pawn_code", {}, z.string());
}

export async function pickAndSavePawnFile(defaultName: string): Promise<SceneSnapshot | null> {
  const target = await save({
    title: "Save Pawn Map",
    defaultPath: `${defaultName}.pwn`,
    filters: [{ name: "Pawn Maps", extensions: ["pwn", "inc"] }],
  });
  if (typeof target !== "string") return null;
  return invokeParsed("save_pawn_file", { path: target }, SceneSnapshotSchema);
}

export async function addObject(params: {
  modelId: number;
  position: Vec3;
  rotation: RotationDegrees;
}): Promise<SceneSnapshot> {
  return invokeParsed(
    "add_object",
    {
      modelId: params.modelId,
      position: params.position,
      rotation: params.rotation,
    },
    SceneSnapshotSchema,
  );
}

export async function updateObjectTransform(params: {
  id: number;
  position: Vec3;
  rotation: RotationDegrees;
}): Promise<SceneSnapshot> {
  return invokeParsed(
    "update_object_transform",
    {
      id: params.id,
      position: params.position,
      rotation: params.rotation,
    },
    SceneSnapshotSchema,
  );
}

export async function setObjectMaterial(params: {
  id: number;
  material: MaterialOverride;
}): Promise<SceneSnapshot> {
  return invokeParsed(
    "set_object_material",
    { id: params.id, material: params.material },
    SceneSnapshotSchema,
  );
}

export async function duplicateObject(id: number, offset: Vec3): Promise<SceneSnapshot> {
  return invokeParsed("duplicate_object", { id, offset }, SceneSnapshotSchema);
}

export async function deleteObject(id: number): Promise<SceneSnapshot> {
  return invokeParsed("delete_object", { id }, SceneSnapshotSchema);
}

export async function undoScene(): Promise<SceneSnapshot> {
  return invokeParsed("undo_scene", {}, SceneSnapshotSchema);
}

export async function redoScene(): Promise<SceneSnapshot> {
  return invokeParsed("redo_scene", {}, SceneSnapshotSchema);
}

function toArrayBuffer(raw: unknown): ArrayBuffer | null {
  if (raw instanceof ArrayBuffer) return raw;
  if (raw instanceof Uint8Array) {
    const copy = new Uint8Array(raw.byteLength);
    copy.set(raw);
    return copy.buffer;
  }
  return null;
}

export async function fetchModelMeshBinary(modelId: number): Promise<DecodedHm3dMesh | null> {
  const buf = toArrayBuffer(await invoke("get_model_mesh_binary", { modelId }));
  return buf ? decodeHm3dMesh(buf) : null;
}

export async function fetchModelTextureBinary(
  modelId: number,
): Promise<DecodedHmtxTexture | null> {
  const buf = toArrayBuffer(await invoke("get_model_texture_binary", { modelId }));
  return buf ? decodeHmtxTexture(buf) : null;
}
