import { describe, expect, it } from "vitest";
import {
  SceneSnapshotSchema,
  argbToHexColor,
  decodeHm3dMesh,
  decodeHmtxTexture,
  sampEulerToThreeQuaternion,
  threeQuaternionToSampEuler,
} from "./domain";

describe("SA-MP Euler Rz*Rx*Ry <-> Three.js Quaternion", () => {
  it("roundtrips arbitrary and gimbal-lock rotations identically", () => {
    const cases = [
      { x: 0, y: 0, z: 0 },
      { x: 15, y: 25, z: 35 },
      { x: -40, y: 60, z: 135 },
      { x: 89.9999, y: -45.2, z: -90 },
    ];
    for (const deg of cases) {
      const q1 = sampEulerToThreeQuaternion(deg);
      const back = threeQuaternionToSampEuler(q1);
      const q2 = sampEulerToThreeQuaternion(back);
      // Quaternions q and -q represent the same rotation
      const dot = Math.abs(q1.dot(q2));
      expect(dot).toBeGreaterThan(0.99999);
    }
  });
});

describe("Binary HM3D / HMTX decoders", () => {
  it("decodes packed HM3D mesh buffer", () => {
    // 3 vertices, 3 indices => 32 + 3*36 + 3*4 = 152 bytes
    const buf = new ArrayBuffer(152);
    const view = new DataView(buf);
    view.setUint8(0, "H".charCodeAt(0));
    view.setUint8(1, "M".charCodeAt(0));
    view.setUint8(2, "3".charCodeAt(0));
    view.setUint8(3, "D".charCodeAt(0));
    view.setUint32(4, 3, true);
    view.setUint32(8, 3, true);
    view.setUint32(12, 1, true);
    view.setFloat32(32, 1.5, true); // v0.x
    view.setUint32(32 + 3 * 36 + 8, 2, true); // idx[2] = 2

    const mesh = decodeHm3dMesh(buf);
    expect(mesh).not.toBeNull();
    expect(mesh?.positions[0]).toBeCloseTo(1.5);
    expect(mesh?.indices[2]).toBe(2);
    expect(mesh?.hasColors).toBe(true);
  });

  it("decodes packed HMTX RGBA8 texture buffer", () => {
    const buf = new ArrayBuffer(12 + 4 * 4);
    const view = new DataView(buf);
    view.setUint8(0, "H".charCodeAt(0));
    view.setUint8(1, "M".charCodeAt(0));
    view.setUint8(2, "T".charCodeAt(0));
    view.setUint8(3, "X".charCodeAt(0));
    view.setUint32(4, 2, true);
    view.setUint32(8, 2, true);
    view.setUint8(12, 255);
    view.setUint8(15, 255);

    const tex = decodeHmtxTexture(buf);
    expect(tex).not.toBeNull();
    expect(tex?.width).toBe(2);
    expect(tex?.height).toBe(2);
    expect(tex?.rgba[0]).toBe(255);
  });
});

describe("Boundary validation & helpers", () => {
  it("validates SceneSnapshot and parses ARGB colors", () => {
    const parsed = SceneSnapshotSchema.parse({
      map_name: "demo",
      format: "streamer",
      objects: [],
      removals: [],
      can_undo: false,
      can_redo: false,
      dirty: false,
    });
    expect(parsed.map_name).toBe("demo");
    expect(argbToHexColor(0)).toBeNull();
    expect(argbToHexColor(0xffff0088)).toBe("#ff0088");
  });
});
