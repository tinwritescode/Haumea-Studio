import { useEffect, useRef } from "react";
import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import { TransformControls } from "three/examples/jsm/controls/TransformControls.js";
import {
  fetchModelMeshBinary,
  fetchModelTextureBinary,
  isTauriRuntime,
} from "../api";
import {
  type GizmoMode,
  type PlacedObject,
  type RotationDegrees,
  type Vec3,
  argbToHexColor,
  sampEulerToThreeQuaternion,
  threeQuaternionToSampEuler,
} from "../domain";

interface SceneViewportProps {
  objects: readonly PlacedObject[];
  selectedId: number | null;
  gizmoMode: GizmoMode;
  gameMountedVersion: number;
  onSelect: (id: number | null) => void;
  onCommitTransform: (id: number, position: Vec3, rotation: RotationDegrees) => void;
}

interface CachedModelAsset {
  geometry: THREE.BufferGeometry;
  texture: THREE.DataTexture | null;
}

function colorForModelId(modelId: number): number {
  const h = ((modelId * 2654435761) >>> 0) & 0xffffff;
  const r = 80 + (h & 0x7f);
  const g = 80 + ((h >> 8) & 0x7f);
  const b = 80 + ((h >> 16) & 0x7f);
  return (r << 16) | (g << 8) | b;
}

function resolveTintHex(obj: PlacedObject): string | null {
  for (const mat of obj.materials) {
    if (mat.kind === "texture") {
      const hex = argbToHexColor(mat.color_argb);
      if (hex !== null) return hex;
    }
  }
  return null;
}

export function SceneViewport({
  objects,
  selectedId,
  gizmoMode,
  gameMountedVersion,
  onSelect,
  onCommitTransform,
}: SceneViewportProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const meshMapRef = useRef<Map<number, THREE.Mesh>>(new Map());
  const assetCacheRef = useRef<Map<number, CachedModelAsset | null>>(new Map());
  const transformRef = useRef<TransformControls | null>(null);
  const sceneRef = useRef<THREE.Scene | null>(null);
  const cameraRef = useRef<THREE.PerspectiveCamera | null>(null);
  const orbitRef = useRef<OrbitControls | null>(null);
  const fallbackGeoRef = useRef<THREE.BoxGeometry | null>(null);

  const onSelectRef = useRef(onSelect);
  onSelectRef.current = onSelect;
  const onCommitRef = useRef(onCommitTransform);
  onCommitRef.current = onCommitTransform;
  const selectedIdRef = useRef(selectedId);
  selectedIdRef.current = selectedId;

  // Reset cached RenderWare assets whenever a new GTA SA directory is mounted
  useEffect(() => {
    for (const cached of assetCacheRef.current.values()) {
      cached?.geometry.dispose();
      cached?.texture?.dispose();
    }
    assetCacheRef.current.clear();
  }, [gameMountedVersion]);

  // Initialize Three.js Z-up WebGL2 viewport once
  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;

    const scene = new THREE.Scene();
    scene.background = new THREE.Color(0x131720);
    sceneRef.current = scene;

    const camera = new THREE.PerspectiveCamera(
      60,
      Math.max(1, container.clientWidth) / Math.max(1, container.clientHeight),
      0.1,
      5000,
    );
    // Right-handed Z-up (matching GTA San Andreas)
    camera.up.set(0, 0, 1);
    camera.position.set(14, -18, 12);
    cameraRef.current = camera;

    const renderer = new THREE.WebGLRenderer({ antialias: true });
    renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
    renderer.setSize(container.clientWidth, container.clientHeight);
    container.appendChild(renderer.domElement);

    const orbit = new OrbitControls(camera, renderer.domElement);
    orbit.enableDamping = true;
    orbit.dampingFactor = 0.08;
    orbit.target.set(0, 0, 1);
    orbitRef.current = orbit;

    const transform = new TransformControls(camera, renderer.domElement);
    transform.setMode("translate");
    transform.addEventListener("dragging-changed", (event) => {
      orbit.enabled = !event.value;
      if (!event.value && transform.object) {
        const activeId = selectedIdRef.current;
        if (activeId !== null) {
          const p = transform.object.position;
          const rot = threeQuaternionToSampEuler(transform.object.quaternion);
          onCommitRef.current(activeId, { x: p.x, y: p.y, z: p.z }, rot);
        }
      }
    });
    scene.add(transform.getHelper());
    transformRef.current = transform;

    // Ground grid rotated into XY plane (Z-up)
    const grid = new THREE.GridHelper(200, 100, 0x3b4d6b, 0x1f2735);
    grid.rotation.x = Math.PI / 2;
    scene.add(grid);
    scene.add(new THREE.AxesHelper(6));

    // Three-point studio lighting
    scene.add(new THREE.AmbientLight(0xdce6ff, 0.7));
    const sun = new THREE.DirectionalLight(0xfff5e0, 1.15);
    sun.position.set(45, -35, 70);
    scene.add(sun);

    const fallbackGeo = new THREE.BoxGeometry(1.6, 1.6, 1.6);
    fallbackGeoRef.current = fallbackGeo;

    // Raycast click picking (distinguishing click from orbit drag)
    const raycaster = new THREE.Raycaster();
    const pointer = new THREE.Vector2();
    let downX = 0;
    let downY = 0;

    const handlePointerDown = (e: PointerEvent) => {
      downX = e.clientX;
      downY = e.clientY;
    };

    const handlePointerUp = (e: PointerEvent) => {
      if (e.button !== 0 || transform.dragging) return;
      if (Math.hypot(e.clientX - downX, e.clientY - downY) > 4) return;
      const rect = renderer.domElement.getBoundingClientRect();
      pointer.x = ((e.clientX - rect.left) / rect.width) * 2 - 1;
      pointer.y = -((e.clientY - rect.top) / rect.height) * 2 + 1;
      raycaster.setFromCamera(pointer, camera);

      const meshes = Array.from(meshMapRef.current.values());
      const hits = raycaster.intersectObjects(meshes, false);
      const firstHit = hits[0]?.object;
      if (firstHit) {
        for (const [id, mesh] of meshMapRef.current.entries()) {
          if (mesh === firstHit) {
            onSelectRef.current(id);
            return;
          }
        }
      }
      onSelectRef.current(null);
    };

    renderer.domElement.addEventListener("pointerdown", handlePointerDown);
    renderer.domElement.addEventListener("pointerup", handlePointerUp);

    // WASD + QE fly camera movement
    const keys = new Set<string>();
    const onKeyDown = (e: KeyboardEvent) => {
      if (
        e.target instanceof HTMLInputElement ||
        e.target instanceof HTMLTextAreaElement ||
        e.target instanceof HTMLSelectElement
      ) {
        return;
      }
      keys.add(e.key.toLowerCase());
    };
    const onKeyUp = (e: KeyboardEvent) => keys.delete(e.key.toLowerCase());
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);

    const resizeObserver = new ResizeObserver(() => {
      const w = Math.max(1, container.clientWidth);
      const h = Math.max(1, container.clientHeight);
      camera.aspect = w / h;
      camera.updateProjectionMatrix();
      renderer.setSize(w, h);
    });
    resizeObserver.observe(container);

    const forward = new THREE.Vector3();
    const right = new THREE.Vector3();
    const move = new THREE.Vector3();
    let rafId = 0;

    const animate = () => {
      rafId = requestAnimationFrame(animate);
      const speed = keys.has("shift") ? 0.65 : 0.2;
      move.set(0, 0, 0);
      camera.getWorldDirection(forward);
      right.crossVectors(forward, camera.up).normalize();

      if (keys.has("w")) move.addScaledVector(forward, speed);
      if (keys.has("s")) move.addScaledVector(forward, -speed);
      if (keys.has("d")) move.addScaledVector(right, speed);
      if (keys.has("a")) move.addScaledVector(right, -speed);
      if (keys.has("e")) move.z += speed;
      if (keys.has("q")) move.z -= speed;

      if (move.lengthSq() > 0) {
        camera.position.add(move);
        orbit.target.add(move);
      }

      orbit.update();
      renderer.render(scene, camera);
    };
    animate();

    return () => {
      cancelAnimationFrame(rafId);
      resizeObserver.disconnect();
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
      renderer.domElement.removeEventListener("pointerdown", handlePointerDown);
      renderer.domElement.removeEventListener("pointerup", handlePointerUp);
      transform.dispose();
      orbit.dispose();
      fallbackGeo.dispose();
      for (const mesh of meshMapRef.current.values()) {
        if (mesh.material instanceof THREE.Material) {
          mesh.material.dispose();
        }
      }
      meshMapRef.current.clear();
      for (const cached of assetCacheRef.current.values()) {
        cached?.geometry.dispose();
        cached?.texture?.dispose();
      }
      assetCacheRef.current.clear();
      renderer.dispose();
      renderer.domElement.remove();
    };
  }, []);

  // Sync gizmo mode
  useEffect(() => {
    transformRef.current?.setMode(gizmoMode);
  }, [gizmoMode]);

  // Sync scene objects & stream real HM3D/HMTX assets from Rust when available
  useEffect(() => {
    const scene = sceneRef.current;
    const fallbackGeo = fallbackGeoRef.current;
    if (!scene || !fallbackGeo) return;

    const liveIds = new Set(objects.map((o) => o.id));
    for (const [id, mesh] of meshMapRef.current.entries()) {
      if (!liveIds.has(id)) {
        if (transformRef.current?.object === mesh) {
          transformRef.current.detach();
        }
        scene.remove(mesh);
        if (mesh.material instanceof THREE.Material) {
          mesh.material.dispose();
        }
        meshMapRef.current.delete(id);
      }
    }

    let cancelled = false;

    const loadAssetForModel = async (modelId: number): Promise<CachedModelAsset | null> => {
      if (!isTauriRuntime()) return null;
      if (assetCacheRef.current.has(modelId)) {
        return assetCacheRef.current.get(modelId) ?? null;
      }
      // Mark pending as null so duplicate objects don't re-fetch simultaneously
      assetCacheRef.current.set(modelId, null);
      const [meshData, texData] = await Promise.all([
        fetchModelMeshBinary(modelId),
        fetchModelTextureBinary(modelId),
      ]);
      if (!meshData) return null;

      const geo = new THREE.BufferGeometry();
      geo.setAttribute("position", new THREE.BufferAttribute(meshData.positions, 3));
      geo.setAttribute("normal", new THREE.BufferAttribute(meshData.normals, 3));
      geo.setAttribute("uv", new THREE.BufferAttribute(meshData.uvs, 2));
      if (meshData.hasColors) {
        geo.setAttribute("color", new THREE.BufferAttribute(meshData.colors, 4, true));
      }
      geo.setIndex(new THREE.BufferAttribute(meshData.indices, 1));
      geo.computeBoundingBox();

      let texture: THREE.DataTexture | null = null;
      if (texData) {
        texture = new THREE.DataTexture(
          texData.rgba,
          texData.width,
          texData.height,
          THREE.RGBAFormat,
        );
        texture.wrapS = THREE.RepeatWrapping;
        texture.wrapT = THREE.RepeatWrapping;
        texture.needsUpdate = true;
      }

      const cached: CachedModelAsset = { geometry: geo, texture };
      assetCacheRef.current.set(modelId, cached);
      return cached;
    };

    for (const obj of objects) {
      let mesh = meshMapRef.current.get(obj.id);
      const isSelected = obj.id === selectedId;
      const tintHex = resolveTintHex(obj);
      const baseColor = tintHex ?? colorForModelId(obj.model_id);

      if (!mesh) {
        const mat = new THREE.MeshStandardMaterial({
          color: baseColor,
          roughness: 0.72,
          metalness: 0.08,
        });
        mesh = new THREE.Mesh(fallbackGeo, mat);
        scene.add(mesh);
        meshMapRef.current.set(obj.id, mesh);
      }

      mesh.position.set(obj.position.x, obj.position.y, obj.position.z);
      mesh.quaternion.copy(sampEulerToThreeQuaternion(obj.rotation));

      if (mesh.material instanceof THREE.MeshStandardMaterial) {
        mesh.material.color.set(baseColor);
        mesh.material.emissive.setHex(isSelected ? 0x1d4ed8 : 0x000000);
        mesh.material.emissiveIntensity = isSelected ? 0.35 : 0;
      }

      const targetMesh = mesh;
      void loadAssetForModel(obj.model_id).then((asset) => {
        if (cancelled || !asset) return;
        targetMesh.geometry = asset.geometry;
        if (targetMesh.material instanceof THREE.MeshStandardMaterial) {
          targetMesh.material.map = asset.texture;
          targetMesh.material.vertexColors =
            asset.geometry.getAttribute("color") !== undefined && tintHex === null;
          if (asset.texture && tintHex === null) {
            targetMesh.material.color.setHex(0xffffff);
          }
          targetMesh.material.needsUpdate = true;
        }
      });
    }

    // Attach TransformControls gizmo to the selected object
    if (selectedId !== null) {
      const target = meshMapRef.current.get(selectedId);
      if (target) {
        transformRef.current?.attach(target);
      } else {
        transformRef.current?.detach();
      }
    } else {
      transformRef.current?.detach();
    }

    return () => {
      cancelled = true;
    };
  }, [objects, selectedId, gameMountedVersion]);

  // Focus camera when double-clicking or initial load finds off-origin map
  useEffect(() => {
    if (objects.length === 0 || !cameraRef.current || !orbitRef.current) return;
    const first = objects[0];
    if (!first) return;
    const dist = orbitRef.current.target.distanceTo(
      new THREE.Vector3(first.position.x, first.position.y, first.position.z),
    );
    if (dist > 150) {
      orbitRef.current.target.set(first.position.x, first.position.y, first.position.z);
      cameraRef.current.position.set(
        first.position.x + 14,
        first.position.y - 18,
        first.position.z + 10,
      );
    }
  }, [objects.length]);

  return (
    <div className="viewport-shell">
      <div ref={containerRef} className="viewport-canvas" />
      <div className="viewport-hud">
        <span>Z-Up (GTA SA)</span>
        <span>Orbit: LMB/RMB · Fly: WASD + Q/E · Gizmo: Move/Rotate</span>
      </div>
    </div>
  );
}
