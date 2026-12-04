import { useCallback, useEffect, useState } from "react";
import {
  addObject,
  checkMap,
  deleteObject,
  duplicateObject,
  exportPawnCode,
  getGameSummary,
  getScene,
  importPawnSource,
  isTauriRuntime,
  pickAndImportPawnFile,
  pickAndMountGameDir,
  pickAndSavePawnFile,
  redoScene,
  searchModels,
  setMapFormat,
  setObjectMaterial,
  subscribeSceneChanges,
  undoScene,
  updateObjectTransform,
} from "./api";
import {
  type GameSummary,
  type GizmoMode,
  type MapCheckReport,
  type ModelDef,
  type PawnFormat,
  type PlacedObject,
  type RotationDegrees,
  type SceneSnapshot,
  type Vec3,
  argbToHexColor,
} from "./domain";
import { SceneViewport } from "./viewport/SceneViewport";

const BROWSER_PREVIEW_SCENE: SceneSnapshot = {
  map_name: "browser_preview",
  path: null,
  format: "streamer",
  objects: [
    {
      id: 1,
      kind: "object",
      model_id: 19353,
      position: { x: 0, y: 0, z: 1.5 },
      rotation: { x: 0, y: 0, z: 0 },
      source_degrees: [0, 0, 0],
      draw_distance: 300,
      stream_distance: 300,
      world_id: -1,
      interior_id: -1,
      label: "wall_preview",
      group: "Preview",
      materials: [],
      extra: {},
    },
  ],
  removals: [],
  can_undo: false,
  can_redo: false,
  dirty: false,
};

function hexToArgb(hex: string): number {
  const clean = hex.replace(/^#/, "");
  const rgb = Number.parseInt(clean, 16);
  if (Number.isNaN(rgb)) return 0;
  return (0xff000000 | (rgb & 0xffffff)) >>> 0;
}

export function App() {
  const tauri = isTauriRuntime();
  const [scene, setScene] = useState<SceneSnapshot>(BROWSER_PREVIEW_SCENE);
  const [game, setGame] = useState<GameSummary | null>(null);
  const [gameVersion, setGameVersion] = useState(0);
  const [selectedId, setSelectedId] = useState<number | null>(1);
  const [gizmoMode, setGizmoMode] = useState<GizmoMode>("translate");
  const [modelQuery, setModelQuery] = useState("");
  const [models, setModels] = useState<ModelDef[]>([]);
  const [quickModelId, setQuickModelId] = useState("19353");
  const [pawnModal, setPawnModal] = useState<{ mode: "export" | "import"; code: string } | null>(
    null,
  );
  const [mapCheck, setMapCheck] = useState<MapCheckReport | null>(null);
  const [status, setStatus] = useState<string>(
    tauri
      ? "Ready — Namaka IPC active. Mount GTA SA folder or open a .pwn / .map / .ipl file."
      : "Browser preview (run via Tauri for Rust core & Namaka IPC).",
  );

  useEffect(() => {
    if (!tauri) return;
    let active = true;
    let unlisten: (() => void) | null = null;
    const refresh = () => {
      void Promise.all([getScene(), getGameSummary()])
        .then(([s, g]) => {
          if (!active) return;
          setScene(s);
          setGame(g);
        })
        .catch((err: unknown) => {
          if (active) setStatus(`Sync error: ${String(err)}`);
        });
    };
    refresh();
    void subscribeSceneChanges(refresh).then((fn) => {
      if (active) unlisten = fn;
      else fn();
    });
    return () => {
      active = false;
      unlisten?.();
    };
  }, [tauri]);

  useEffect(() => {
    if (!tauri || !game) return;
    const handle = window.setTimeout(() => {
      void searchModels(modelQuery, 60)
        .then(setModels)
        .catch(() => {});
    }, 120);
    return () => window.clearTimeout(handle);
  }, [tauri, game, modelQuery]);

  const selectedObj: PlacedObject | null =
    scene.objects.find((o) => o.id === selectedId) ?? null;

  const handleMountGame = async () => {
    if (!tauri) return;
    try {
      const summary = await pickAndMountGameDir();
      if (!summary) return;
      setGame(summary);
      setGameVersion((v) => v + 1);
      setStatus(
        `Mounted ${summary.model_count} models (${summary.img_archive_count} IMG archives, SA-MP: ${summary.has_samp_assets ? "yes" : "no"}).`,
      );
    } catch (err: unknown) {
      setStatus(`Mount failed: ${String(err)}`);
    }
  };

  const handleOpenPawn = async () => {
    if (!tauri) return;
    try {
      const res = await pickAndImportPawnFile();
      if (!res) return;
      setScene(res.scene);
      setSelectedId(res.scene.objects[0]?.id ?? null);
      setStatus(
        `Imported ${res.report.objects_imported} objects, ${res.report.materials_imported} materials, ${res.report.removals_imported} removals.`,
      );
    } catch (err: unknown) {
      setStatus(`Open failed: ${String(err)}`);
    }
  };

  const handleSavePawn = async () => {
    if (!tauri) return;
    try {
      const next = await pickAndSavePawnFile(scene.map_name);
      if (!next) return;
      setScene(next);
      setStatus(`Saved ${next.map_name}.pwn`);
    } catch (err: unknown) {
      setStatus(`Save failed: ${String(err)}`);
    }
  };

  const handlePlaceModel = async (modelId: number) => {
    if (!tauri) return;
    const anchor = selectedObj?.position ?? { x: 0, y: 0, z: 1.5 };
    const next = await addObject({
      modelId,
      position: { x: anchor.x + 2, y: anchor.y, z: anchor.z },
      rotation: { x: 0, y: 0, z: 0 },
    });
    setScene(next);
    setSelectedId(next.objects[next.objects.length - 1]?.id ?? null);
    setStatus(`Placed model ${modelId}`);
  };

  const handleCommitTransform = useCallback(
    (id: number, position: Vec3, rotation: RotationDegrees) => {
      if (!tauri) {
        setScene((prev) => ({
          ...prev,
          objects: prev.objects.map((o) =>
            o.id === id ? { ...o, position, rotation, source_degrees: null } : o,
          ),
        }));
        return;
      }
      void updateObjectTransform({ id, position, rotation })
        .then(setScene)
        .catch((err: unknown) => setStatus(`Transform error: ${String(err)}`));
    },
    [tauri],
  );

  const handleFormatChange = async (format: PawnFormat) => {
    if (!tauri) return;
    const next = await setMapFormat(format);
    setScene(next);
  };

  const handleShowExport = async () => {
    if (!tauri) return;
    const code = await exportPawnCode();
    setPawnModal({ mode: "export", code });
  };

  const handleImportFromModal = async () => {
    if (!tauri || !pawnModal) return;
    const res = await importPawnSource(scene.map_name, pawnModal.code);
    setScene(res.scene);
    setSelectedId(res.scene.objects[0]?.id ?? null);
    setPawnModal(null);
    setStatus(`Imported ${res.report.objects_imported} objects from Pawn snippet.`);
  };

  const handleUndo = async () => {
    if (!tauri) return;
    setScene(await undoScene());
  };

  const handleRedo = async () => {
    if (!tauri) return;
    setScene(await redoScene());
  };

  const handleDuplicate = async () => {
    if (!tauri || !selectedObj) return;
    const next = await duplicateObject(selectedObj.id, { x: 2, y: 0, z: 0 });
    setScene(next);
    setSelectedId(next.objects[next.objects.length - 1]?.id ?? null);
  };

  const handleDelete = async () => {
    if (!tauri || !selectedObj) return;
    const next = await deleteObject(selectedObj.id);
    setScene(next);
    setSelectedId(null);
  };

  const handleTintChange = async (hex: string) => {
    if (!tauri || !selectedObj) return;
    const next = await setObjectMaterial({
      id: selectedObj.id,
      material: {
        kind: "texture",
        slot: 0,
        source_model: -1,
        txd_name: "none",
        texture_name: "none",
        color_argb: hexToArgb(hex),
      },
    });
    setScene(next);
  };

  const currentSlot0Tint =
    selectedObj?.materials.find((m) => m.slot === 0 && m.kind === "texture") ?? null;
  const currentTintHex =
    currentSlot0Tint && currentSlot0Tint.kind === "texture"
      ? (argbToHexColor(currentSlot0Tint.color_argb) ?? "#ffffff")
      : "#ffffff";

  return (
    <div className="studio-root">
      <header className="toolbar">
        <div className="toolbar-group">
          <strong className="brand">Haumea RS</strong>
          <span className="pill">{scene.map_name}{scene.dirty ? " *" : ""}</span>
          <button type="button" onClick={() => void handleMountGame()} disabled={!tauri}>
            {game ? `GTA SA (${game.model_count})` : "Mount GTA SA…"}
          </button>
          <button type="button" onClick={() => void handleOpenPawn()} disabled={!tauri}>
            Open .pwn
          </button>
          <button type="button" onClick={() => void handleSavePawn()} disabled={!tauri}>
            Save .pwn
          </button>
          <button type="button" onClick={() => void handleShowExport()} disabled={!tauri}>
            Pawn Code
          </button>
          <button
            type="button"
            onClick={() => {
              if (!tauri) return;
              void checkMap().then((report) => {
                setMapCheck(report);
                setStatus(
                  `Map Check: ${report.errors} errors, ${report.warnings} warnings (${report.format}).`,
                );
              });
            }}
            disabled={!tauri}
          >
            Map Check
          </button>
          <button
            type="button"
            onClick={() => setPawnModal({ mode: "import", code: "" })}
            disabled={!tauri}
          >
            Paste .pwn
          </button>
        </div>

        <div className="toolbar-group">
          <button
            type="button"
            className={gizmoMode === "translate" ? "active" : ""}
            onClick={() => setGizmoMode("translate")}
          >
            Move
          </button>
          <button
            type="button"
            className={gizmoMode === "rotate" ? "active" : ""}
            onClick={() => setGizmoMode("rotate")}
          >
            Rotate
          </button>
          <select
            aria-label="Pawn output format"
            value={scene.format}
            onChange={(e) => {
              const val = e.target.value;
              if (val === "native" || val === "streamer") {
                void handleFormatChange(val);
              }
            }}
          >
            <option value="streamer">Streamer (CreateDynamicObject)</option>
            <option value="native">Native (CreateObject)</option>
          </select>
          <button type="button" onClick={() => void handleUndo()} disabled={!scene.can_undo}>
            Undo
          </button>
          <button type="button" onClick={() => void handleRedo()} disabled={!scene.can_redo}>
            Redo
          </button>
        </div>
      </header>

      <main className="workspace">
        <aside className="panel panel-left">
          <section className="panel-section">
            <div className="section-header">
              <h2>Scene ({scene.objects.length})</h2>
            </div>
            <div className="quick-add">
              <input
                type="number"
                value={quickModelId}
                onChange={(e) => setQuickModelId(e.target.value)}
                placeholder="Model ID"
              />
              <button
                type="button"
                disabled={!tauri}
                onClick={() => {
                  const id = Number.parseInt(quickModelId, 10);
                  if (!Number.isNaN(id)) void handlePlaceModel(id);
                }}
              >
                + Place
              </button>
            </div>
            <ul className="item-list">
              {scene.objects.map((obj) => (
                <li key={obj.id}>
                  <button
                    type="button"
                    className={obj.id === selectedId ? "row selected" : "row"}
                    onClick={() => setSelectedId(obj.id)}
                  >
                    <span>#{obj.model_id}</span>
                    <span className="muted">{obj.label ?? `inst_${obj.id}`}</span>
                  </button>
                </li>
              ))}
            </ul>
            {scene.removals.length > 0 && (
              <div className="sublist">
                <h3>World Removals ({scene.removals.length})</h3>
                {scene.removals.map((r) => (
                  <div key={r.id} className="muted small">
                    model {r.model_id} @ ({r.position.x.toFixed(1)}, {r.position.y.toFixed(1)}) r=
                    {r.radius}
                  </div>
                ))}
              </div>
            )}
          </section>

          <section className="panel-section">
            <div className="section-header">
              <h2>Model Browser</h2>
            </div>
            <input
              type="search"
              placeholder={game ? "Filter ID / DFF / TXD…" : "Mount GTA SA to browse models"}
              value={modelQuery}
              onChange={(e) => setModelQuery(e.target.value)}
              disabled={!game}
            />
            <ul className="item-list">
              {models.map((m) => (
                <li key={m.id}>
                  <button
                    type="button"
                    className="row"
                    onClick={() => void handlePlaceModel(m.id)}
                  >
                    <span>{m.id}</span>
                    <span className="muted">{m.model_name}</span>
                  </button>
                </li>
              ))}
            </ul>
          </section>
        </aside>

        <section className="viewport-area">
          <SceneViewport
            objects={scene.objects}
            selectedId={selectedId}
            gizmoMode={gizmoMode}
            gameMountedVersion={gameVersion}
            onSelect={setSelectedId}
            onCommitTransform={handleCommitTransform}
          />
        </section>

        <aside className="panel panel-right">
          <div className="section-header">
            <h2>Inspector</h2>
          </div>
          {selectedObj ? (
            <div className="inspector-body">
              <div className="kv">
                <span>Instance</span>
                <strong>#{selectedObj.id} (Model {selectedObj.model_id})</strong>
              </div>
              {selectedObj.group && (
                <div className="kv">
                  <span>Group</span>
                  <span>{selectedObj.group}</span>
                </div>
              )}

              <h3>Position (GTA Z-Up)</h3>
              <div className="vec3-grid">
                {(["x", "y", "z"] as const).map((axis) => (
                  <label key={`pos-${axis}`}>
                    {axis.toUpperCase()}
                    <input
                      type="number"
                      step="0.25"
                      value={Number(selectedObj.position[axis].toFixed(3))}
                      onChange={(e) => {
                        const val = Number.parseFloat(e.target.value);
                        if (Number.isNaN(val)) return;
                        handleCommitTransform(
                          selectedObj.id,
                          { ...selectedObj.position, [axis]: val },
                          selectedObj.rotation,
                        );
                      }}
                    />
                  </label>
                ))}
              </div>

              <h3>Rotation (SA-MP Rz·Rx·Ry °)</h3>
              <div className="vec3-grid">
                {(["x", "y", "z"] as const).map((axis) => (
                  <label key={`rot-${axis}`}>
                    R{axis.toUpperCase()}
                    <input
                      type="number"
                      step="1"
                      value={Number(selectedObj.rotation[axis].toFixed(2))}
                      onChange={(e) => {
                        const val = Number.parseFloat(e.target.value);
                        if (Number.isNaN(val)) return;
                        handleCommitTransform(
                          selectedObj.id,
                          selectedObj.position,
                          { ...selectedObj.rotation, [axis]: val },
                        );
                      }}
                    />
                  </label>
                ))}
              </div>

              <h3>Material Slot 0 Tint</h3>
              <div className="kv">
                <span>Color ARGB</span>
                <input
                  type="color"
                  value={currentTintHex}
                  disabled={!tauri}
                  onChange={(e) => void handleTintChange(e.target.value)}
                />
              </div>

              <div className="action-row">
                <button type="button" onClick={() => void handleDuplicate()} disabled={!tauri}>
                  Duplicate
                </button>
                <button
                  type="button"
                  className="danger"
                  onClick={() => void handleDelete()}
                  disabled={!tauri}
                >
                  Delete
                </button>
              </div>
            </div>
          ) : (
            <p className="muted small">Click an object in the 3D viewport or scene outliner.</p>
          )}
        </aside>
      </main>

      <footer className="statusbar">{status}</footer>

      {mapCheck && (
        <div className="modal-backdrop" role="dialog" aria-modal="true">
          <div className="modal">
            <div className="section-header">
              <h2>
                Map Check — {mapCheck.errors} errors, {mapCheck.warnings} warnings ({mapCheck.format})
              </h2>
              <button type="button" onClick={() => setMapCheck(null)}>
                Close
              </button>
            </div>
            {mapCheck.items.length === 0 ? (
              <p className="muted">No issues found. Map is ready for open.mp / SA-MP.</p>
            ) : (
              <ul className="item-list">
                {mapCheck.items.map((item, idx) => (
                  <li key={idx} className="row">
                    <span>
                      [{item.severity.toUpperCase()}] ({item.category}) {item.text}
                    </span>
                  </li>
                ))}
              </ul>
            )}
          </div>
        </div>
      )}

      {pawnModal && (
        <div className="modal-backdrop" role="dialog" aria-modal="true">
          <div className="modal">
            <div className="section-header">
              <h2>{pawnModal.mode === "export" ? "Generated Pawn Code" : "Paste Pawn Code"}</h2>
              <button type="button" onClick={() => setPawnModal(null)}>
                Close
              </button>
            </div>
            <textarea
              value={pawnModal.code}
              readOnly={pawnModal.mode === "export"}
              onChange={(e) => setPawnModal({ ...pawnModal, code: e.target.value })}
              rows={18}
              placeholder="Paste CreateObject / CreateDynamicObject / RemoveBuildingForPlayer lines here…"
            />
            <div className="action-row">
              {pawnModal.mode === "export" ? (
                <button
                  type="button"
                  onClick={() => {
                    void navigator.clipboard.writeText(pawnModal.code);
                    setStatus("Copied Pawn code to clipboard.");
                  }}
                >
                  Copy
                </button>
              ) : (
                <button type="button" onClick={() => void handleImportFromModal()}>
                  Import into Scene
                </button>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
