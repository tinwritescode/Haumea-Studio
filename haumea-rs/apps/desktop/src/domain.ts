import * as THREE from "three";
import { z } from "zod";

export const Vec3Schema = z.object({
  x: z.number(),
  y: z.number(),
  z: z.number(),
});

export const RotationDegreesSchema = z.object({
  x: z.number(),
  y: z.number(),
  z: z.number(),
});

export const PawnFormatSchema = z.enum(["native", "streamer"]);

export const ElementKindSchema = z.enum([
  "object",
  "vehicle",
  "pickup",
  "label",
  "actor",
  "class",
  "gangzone",
  "mapicon",
  "npc",
  "pathpoint",
  "sound",
  "checkpoint",
  "area",
]);

export const MaterialOverrideSchema = z.discriminatedUnion("kind", [
  z.object({
    kind: z.literal("texture"),
    slot: z.number().int().min(0).max(15),
    source_model: z.number().int(),
    txd_name: z.string(),
    texture_name: z.string(),
    color_argb: z.number().int().nonnegative(),
  }),
  z.object({
    kind: z.literal("text"),
    slot: z.number().int().min(0).max(15),
    text: z.string(),
    material_size: z.number().int(),
    font_face: z.string(),
    font_size: z.number().int(),
    bold: z.boolean(),
    font_color_argb: z.number().int().nonnegative(),
    back_color_argb: z.number().int().nonnegative(),
    alignment: z.number().int(),
  }),
]);

export const PlacedObjectSchema = z.object({
  id: z.number().int().nonnegative(),
  kind: ElementKindSchema.default("object"),
  model_id: z.number().int(),
  position: Vec3Schema,
  rotation: RotationDegreesSchema,
  source_degrees: z.tuple([z.number(), z.number(), z.number()]).nullable(),
  draw_distance: z.number(),
  stream_distance: z.number(),
  world_id: z.number().int(),
  interior_id: z.number().int(),
  label: z.string().nullable(),
  group: z.string().nullable(),
  materials: z.array(MaterialOverrideSchema),
  extra: z.record(z.string(), z.string()).default({}),
});

export const RemovedBuildingSchema = z.object({
  id: z.number().int().nonnegative(),
  model_id: z.number().int(),
  position: Vec3Schema,
  radius: z.number(),
});

export const SceneSnapshotSchema = z.object({
  map_name: z.string(),
  path: z.string().nullable().default(null),
  format: PawnFormatSchema,
  objects: z.array(PlacedObjectSchema),
  removals: z.array(RemovedBuildingSchema),
  can_undo: z.boolean(),
  can_redo: z.boolean(),
  dirty: z.boolean(),
});

export const GameSummarySchema = z.object({
  game_dir: z.string(),
  model_count: z.number().int().nonnegative(),
  world_instance_count: z.number().int().nonnegative(),
  img_archive_count: z.number().int().nonnegative(),
  col_count: z.number().int().nonnegative().default(0),
  interior_count: z.number().int().nonnegative().default(0),
  has_samp_assets: z.boolean(),
});

export const MapCheckItemSchema = z.object({
  severity: z.enum(["error", "warning", "note"]),
  category: z.string(),
  text: z.string(),
  instance_ids: z.array(z.number().int().nonnegative()),
});

export const MapCheckReportSchema = z.object({
  format: PawnFormatSchema,
  errors: z.number().int().nonnegative(),
  warnings: z.number().int().nonnegative(),
  items: z.array(MapCheckItemSchema),
});

export const ModelKindSchema = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("object") }),
  z.object({
    kind: z.literal("timed_object"),
    time_on: z.number().int(),
    time_off: z.number().int(),
  }),
  z.object({ kind: z.literal("animated_object"), anim_name: z.string() }),
  z.object({ kind: z.literal("vehicle") }),
  z.object({ kind: z.literal("ped") }),
]);

export const ModelDefSchema = z.object({
  id: z.number().int(),
  model_name: z.string(),
  txd_name: z.string(),
  draw_distance: z.number(),
  flags: z.number().int().nonnegative(),
  kind: ModelKindSchema,
});

export const PawnImportReportSchema = z.object({
  objects_imported: z.number().int().nonnegative(),
  materials_imported: z.number().int().nonnegative(),
  removals_imported: z.number().int().nonnegative(),
  skipped_calls: z.array(z.string()),
});

export const ImportPawnResponseSchema = z.object({
  scene: SceneSnapshotSchema,
  report: PawnImportReportSchema,
});

export type Vec3 = z.infer<typeof Vec3Schema>;
export type RotationDegrees = z.infer<typeof RotationDegreesSchema>;
export type PawnFormat = z.infer<typeof PawnFormatSchema>;
export type ElementKind = z.infer<typeof ElementKindSchema>;
export type MaterialOverride = z.infer<typeof MaterialOverrideSchema>;
export type PlacedObject = z.infer<typeof PlacedObjectSchema>;
export type RemovedBuilding = z.infer<typeof RemovedBuildingSchema>;
export type SceneSnapshot = z.infer<typeof SceneSnapshotSchema>;
export type GameSummary = z.infer<typeof GameSummarySchema>;
export type MapCheckReport = z.infer<typeof MapCheckReportSchema>;
export type ModelDef = z.infer<typeof ModelDefSchema>;
export type PawnImportReport = z.infer<typeof PawnImportReportSchema>;
export type ImportPawnResponse = z.infer<typeof ImportPawnResponseSchema>;
export type GizmoMode = "translate" | "rotate";

export interface DecodedHm3dMesh {
  positions: Float32Array;
  normals: Float32Array;
  uvs: Float32Array;
  colors: Uint8Array;
  indices: Uint32Array;
  hasColors: boolean;
  boundingSphere: [number, number, number, number];
}

export interface DecodedHmtxTexture {
  width: number;
  height: number;
  rgba: Uint8Array;
}

const DEG2RAD = Math.PI / 180;
const RAD2DEG = 180 / Math.PI;

/**
 * Converts SA-MP Euler degrees (`R = Rz * Rx * Ry`) to a Three.js world quaternion.
 * Matches `haumea-core/src/math.rs::rotation_degrees_to_basis`.
 */
export function sampEulerToThreeQuaternion(rot: RotationDegrees): THREE.Quaternion {
  const sx = Math.sin(rot.x * DEG2RAD);
  const cx = Math.cos(rot.x * DEG2RAD);
  const sy = Math.sin(rot.y * DEG2RAD);
  const cy = Math.cos(rot.y * DEG2RAD);
  const sz = Math.sin(rot.z * DEG2RAD);
  const cz = Math.cos(rot.z * DEG2RAD);

  const m = new THREE.Matrix4().set(
    cz * cy - sz * sx * sy,
    -sz * cx,
    sz * sx * cy + cz * sy,
    0,
    cz * sx * sy + sz * cy,
    cz * cx,
    sz * sy - cz * sx * cy,
    0,
    -sy * cx,
    sx,
    cy * cx,
    0,
    0,
    0,
    0,
    1,
  );

  return new THREE.Quaternion().setFromRotationMatrix(m);
}

/**
 * Extracts SA-MP Euler degrees (`R = Rz * Rx * Ry`) from a Three.js world quaternion.
 * Matches `haumea-core/src/math.rs::rw_quat_to_rotation_degrees`.
 */
export function threeQuaternionToSampEuler(q: THREE.Quaternion): RotationDegrees {
  const m = new THREE.Matrix4().makeRotationFromQuaternion(q);
  const e = m.elements;
  // Column-major elements: right=(e0,e1,e2), up=(e4,e5,e6), at=(e8,e9,e10)
  const rightX = e[0] ?? 1;
  const rightY = e[1] ?? 0;
  const rightZ = e[2] ?? 0;
  const upX = e[4] ?? 0;
  const upY = e[5] ?? 1;
  const upZ = e[6] ?? 0;
  const atZ = e[10] ?? 1;

  const sinX = Math.max(-1, Math.min(1, upZ));
  const rx = Math.asin(sinX);

  let ry: number;
  let rz: number;
  if (Math.abs(sinX) < 0.99999) {
    ry = Math.atan2(-rightZ, atZ);
    rz = Math.atan2(-upX, upY);
  } else {
    ry = 0;
    rz = Math.atan2(rightY, rightX);
  }

  return {
    x: rx * RAD2DEG,
    y: ry * RAD2DEG,
    z: rz * RAD2DEG,
  };
}

/** Decodes an `HM3D` binary mesh buffer produced by `haumea-core::rw::encode_mesh_binary`. */
export function decodeHm3dMesh(buffer: ArrayBuffer): DecodedHm3dMesh | null {
  if (buffer.byteLength < 32) return null;
  const view = new DataView(buffer);
  const magic = String.fromCharCode(
    view.getUint8(0),
    view.getUint8(1),
    view.getUint8(2),
    view.getUint8(3),
  );
  if (magic !== "HM3D") return null;

  const vertCount = view.getUint32(4, true);
  const idxCount = view.getUint32(8, true);
  const flags = view.getUint32(12, true);
  if (vertCount === 0 || idxCount === 0) return null;

  const expectedLen = 32 + vertCount * 36 + idxCount * 4;
  if (buffer.byteLength < expectedLen) return null;

  const boundingSphere: [number, number, number, number] = [
    view.getFloat32(16, true),
    view.getFloat32(20, true),
    view.getFloat32(24, true),
    view.getFloat32(28, true),
  ];

  let offset = 32;
  const positions = new Float32Array(buffer.slice(offset, offset + vertCount * 12));
  offset += vertCount * 12;
  const normals = new Float32Array(buffer.slice(offset, offset + vertCount * 12));
  offset += vertCount * 12;
  const uvs = new Float32Array(buffer.slice(offset, offset + vertCount * 8));
  offset += vertCount * 8;
  const colors = new Uint8Array(buffer.slice(offset, offset + vertCount * 4));
  offset += vertCount * 4;
  const indices = new Uint32Array(buffer.slice(offset, offset + idxCount * 4));

  return {
    positions,
    normals,
    uvs,
    colors,
    indices,
    hasColors: (flags & 1) !== 0,
    boundingSphere,
  };
}

/** Decodes an `HMTX` binary RGBA8 texture buffer from Rust. */
export function decodeHmtxTexture(buffer: ArrayBuffer): DecodedHmtxTexture | null {
  if (buffer.byteLength < 12) return null;
  const view = new DataView(buffer);
  const magic = String.fromCharCode(
    view.getUint8(0),
    view.getUint8(1),
    view.getUint8(2),
    view.getUint8(3),
  );
  if (magic !== "HMTX") return null;

  const width = view.getUint32(4, true);
  const height = view.getUint32(8, true);
  const byteLen = width * height * 4;
  if (width === 0 || height === 0 || buffer.byteLength < 12 + byteLen) {
    return null;
  }

  return {
    width,
    height,
    rgba: new Uint8Array(buffer.slice(12, 12 + byteLen)),
  };
}

/** Converts SA-MP `0xAARRGGBB` tint to CSS `#rrggbb`, returning `null` when `0` (untinted). */
export function argbToHexColor(argb: number): string | null {
  if (argb === 0) return null;
  const rgb = argb & 0xffffff;
  return `#${rgb.toString(16).padStart(6, "0")}`;
}
