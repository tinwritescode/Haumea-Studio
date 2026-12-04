# Haumea Studio — C++ Audit & Rust + Tauri v2 Porting Architecture

> **Status**: Architecture review complete; Phase 1 vertical-slice MVP scaffolded under [`haumea-rs/`](../haumea-rs/).  
> **License note**: `Haumea-Studio`, `librwgta`, and `miniLZO` are **GPL-2.0-or-later** ([`LICENSE`](../LICENSE)). Any direct port or derivative work in this repository inherits GPL-2.0-or-later unless cleanly reimplemented from public specifications.

---

## 1. Current C++ Codebase Audit

The existing editor spans **~217k LOC** in `tools/haumea/` plus `src/` (`librwgta`), the `librw` submodule (MIT), and `tools/agent/` (~1 MB Python Namaka MCP server).

| Subsystem | C++ Owners | Key Responsibilities | Port Complexity |
|---|---|---|---|
| **Asset Loading** | `cdimage.cpp`, `fileloader.cpp`, `iplstore.cpp`, `txdstore.cpp`, `objectdef.cpp`, `collision.cpp`, `samp_loader.cpp`, `custommodels.cpp` | IMG v1/v2 (`VER2`), miniLZO (`0x67A3A1CE`), `gta.dat`/`default.dat`, IDE (`objs`/`tobj`/`anim`/`cars`/`peds`/`txdp`), text & binary `bnry` IPL + `_streamN` LOD coupling, COL1–4, SA-MP `SAMP.img` & 0.3.DL `artconfig.txt` | **High** (binary formats + RW 3.x quirks) |
| **3D Engine & Picking** | `librw`, `src/rwgta.h`, `renderer.cpp`, `camera.cpp`, `buildingpipe.cpp`, `main.cpp` | RenderWare DFF/TXD streaming, day/night building pipe, `LitObjectRenderCB` for unprelit SA-MP/tinted models, 240×240 sector frustum culling, opaque/transparent passes, GPU color-code picking + COL raycast | **Very High** |
| **Scene & Document Model** | `haumea.h`, `haumea.cpp`, `objectinst.cpp`, `documentxml.cpp`, `editorxml.cpp` | `ObjectInst` (`±20,000` sector grid), 128-step undo/redo, lossless Euler cache (`m_sourceDegrees[3]`), paired `.pwn.xml` sidecar with SHA-256 reconciliation | **Medium** |
| **Pawn & Foreign I/O** | `objectinst.cpp`, `mapimport.cpp`, `tstudio.cpp`, `encoding.cpp`, `pawneditor.cpp` | 60+ SA-MP/streamer/open.mp Pawn calls (native & streamer), `#define` arithmetic expressions, MTA `.map`, text `.ipl`, Texture Studio SQLite `.db`, CP1252/UTF-8 | **Medium–High** |
| **UI & Gizmos** | `gui.cpp` (~17.8k LOC), `texbrowser.cpp`, `modelquery.cpp`, `shortcuts.cpp`, `startscreen.cpp`, `i18n.cpp` | Dear ImGui docking workspace, ImGuizmo TRS gizmo, Asset/Texture browsers, marquee/brush select, keybinds, localization | **High** (UI volume, clean in React) |
| **SA-MP Specialists** | `materialtext.cpp`, `textdraws_ui.cpp`, `checkpoints.cpp`, `vehiclemods.cpp`, `radarart.cpp`, `trains.cpp`, `interiors.cpp`, `sapaths.cpp`, `rec.cpp` | 640×448 TextDraw designer, material text baking, vehicle tuning/paintjobs, radar art gangzones, train tracks, interiors (`enex`), open.mp NPC paths & `NODES*.DAT` | **High** (breadth) |
| **Map Tools & Check** | `maptools.cpp`, `alignmentmath.h`, `coordinatepin.cpp`, `mapcheck.cpp` | Array/ring/mirror/scatter tools, pin/ruler alignment, limit & broken-asset checker | **Low–Medium** |
| **Namaka IPC & MCP** | `agentbridge.cpp` (~6.8k LOC), `tools/agent/` | `HAUMEA_IPC/1` 4-byte length-prefixed Unix/TCP framed protocol + scratch sessions | **Medium** (Python MCP stays untouched!) |
| **Multiplayer & Ops** | `multiplayer.cpp`, `mprelay.cpp`, `testserver.cpp`, `updater.cpp` | Monocypher encrypted live-collab relay, built-in `omp-server` test runner, updater | **Medium–High** |

---

## 2. Target Architecture: Rust Core + Tauri v2 + WebGL2/WebGPU

```text
┌───────────────────────────────────────────────────────────────────────────┐
│  apps/desktop (WebView: React 19 + Strict TypeScript + Three.js WebGL2)   │
│  • Docking layout: Toolbar | Scene Outliner | 3D Viewport | Inspector     │
│  • Z-up GTA camera (Orbit + WASD Fly), raycast picking, TransformControls │
│  • Binary mesh/texture consumer (TypedArrays -> BufferGeometry / DataTex) │
│  • Zod boundary validation on all Tauri IPC payloads                      │
└───────────────────┬───────────────────────────────────┬───────────────────┘
                    │ Tauri v2 JSON invoke()            │ Binary IPC Response
                    │ (commands, scene diffs, pawn I/O) │ (raw mesh/tex bytes)
┌───────────────────▼───────────────────────────────────▼───────────────────┐
│  apps/desktop/src-tauri (Thin Tauri v2 Shell — State & Commands)          │
│  • Holds AppState (Mutex<EditorState>: GameMount + MapDocument + Cache)   │
│  • Zero domain math or parsing logic — delegates everything to core       │
└───────────────────┬───────────────────────────────────────────────────────┘
                    │
┌───────────────────▼───────────────────────────────────────────────────────┐
│  crates/haumea-core (Pure Rust Domain Library — Zero UI/Tauri Deps)       │
│  • math.rs   : SA-MP Rz*Rx*Ry Euler <-> RW conjugated Quaternion          │
│  • img.rs    : IMG v1 (.dir/.img) & v2 (VER2) archive index + reader      │
│  • ide.rs    : IDE parser (objs, tobj, anim, cars, peds, txdp)            │
│  • ipl.rs    : Text IPL & Binary IPL (bnry) parser + LOD index fields     │
│  • rw.rs     : RenderWare 3.x DFF (Clump/Geometry/BinMesh) & TXD decoder  │
│                (BGRA8/RGBA8/RGB565/PAL8 + pure-Rust DXT1/DXT3/DXT5)       │
│  • game.rs   : GTA SA + SA-MP directory loader (gta.dat, SAMP.img/ide)    │
│  • scene.rs  : MapDocument, PlacedObject, RemovedBuilding, UndoStack      │
│  • pawn.rs   : Pawn parser + lossless native/streamer emitter             │
└───────────────────────────────────────────────────────────────────────────┘
```

### Why This Boundary Works
1. **Zero JSON bottleneck for 3D geometry**: Meshes and decoded RGBA8 textures cross the Tauri boundary as packed little-endian binary buffers (`tauri::ipc::Response`), turning straight into `Float32Array` / `Uint32Array` / `Uint8Array` in WebView memory without base64 or JSON float parsing.
2. **Testability without a GUI**: `haumea-core` compiles and runs in milliseconds under `cargo test`, validated directly against Haumea's own synthetic GTA SA generator (`tools/haumea/tests/fixture/make_game.py`) and golden Pawn maps (`tools/haumea/tests/pawn/maps/`).
3. **Namaka compatibility preserved**: Implementing `HAUMEA_IPC/1` directly in the Rust backend (Phase 3) lets the existing Python `tools/agent/` MCP suite connect unmodified.

---

## 3. Critical Domain Invariants (Must Not Regress)

1. **Right-handed Z-up world (`+X` East, `+Y` North, `+Z` Up)** across Rust core and Three.js (`camera.up.set(0, 0, 1)`).
2. **RW Conjugated Quaternions**: GTA SA IPLs and `ObjectInst::m_rotation` store the **conjugate** `(−x, −y, −z, w)` relative to the world rotation matrix (`haumea.cpp:952–993`, `objectinst.cpp:845–863`).
3. **SA-MP Euler Order (`R = Rz * Rx * Ry`)**: Y (roll) first, X (pitch) second, Z (yaw) third — **never** standard XYZ/ZYX (`haumea.cpp:1220–1252`). Untouched imported objects keep `source_degrees: Option<[f64; 3]>` verbatim so round-tripping `hv_rotation.pwn` never drifts at gimbal lock (`±90°`).
4. **Native IPL Heading-Only Quirk**: For native IPL instances with `|qx| <= 0.05 && |qy| <= 0.05`, GTA SA ignores X/Y tilt and applies only Z heading (`objectinst.cpp:847–859`).
5. **Texture Compatibility**: Old SA TXDs include `PAL8`, `BGRA8`, `RGB565`, and non-multiple-of-4 DXT mipmaps that break WebGL2 compressed uploads. Decoding to RGBA8 in Rust guarantees identical rendering across macOS WKWebView, Windows WebView2, and Linux WebKitGTK.
6. **Material Color Lighting Quirk**: Setting any non-zero ARGB tint on an object disables vertex pre-lighting (`rpGEOMETRYPRELIT`) and switches to dynamic lighting (`objectinst.cpp:1006–1083`).

---

## 4. Phased Porting Roadmap

| Phase | Scope | Exit Gate |
|---|---|---|
| **Phase 1 (MVP — Implemented in `haumea-rs/`)** | Pure-Rust `haumea-core` (`math`, `img`, `ide`, `ipl`, `rw` DFF+TXD, `game`, `scene` + undo, `pawn` native/streamer I/O) + Tauri v2 React/Three.js desktop app with Z-up viewport, binary mesh/texture streaming, gizmo edit, outliner, inspector, and Pawn import/export | `cargo test` green against `make_game.py` synthetic GTA SA & `hv_native`/`hv_streamer`/`hv_rotation`/`hv_removals` maps; `tsc --noEmit`, `vitest`, `vite build`, and `cargo check` for Tauri shell all green |
| **Phase 2 (World Scale & Rendering)** | 240×240 sector spatial index, `_streamN.ipl` LOD↔HD switching, COL1–4 raycast + ground snap, WebGPU renderer path (reversed-Z depth), material text baking, SA-MP 0.3.DL `artconfig.txt` custom models | Full Los Santos loads at 60 FPS inside Tauri with accurate LOD swapping and raycast snapping |
| **Phase 3 (Full SA-MP / open.mp Parity & Namaka)** | All 60+ Pawn calls (vehicles, actors, pickups, 3D labels, gangzones, checkpoints, dynamic areas, NPC paths), paired `.pwn.xml` sidecar, Map Check validator, `HAUMEA_IPC/1` Rust socket server for Namaka MCP | All `tools/haumea/tests/pawn/maps/*.pwn` roundtrip identically and compile clean with `pawncc` |
| **Phase 4 (Advanced Studio Features)** | 640×448 TextDraw editor, `NODES*.DAT` path node editor, radar art, built-in `omp-server` runner, encrypted multiplayer relay | Feature parity with C++ Haumea Studio |
