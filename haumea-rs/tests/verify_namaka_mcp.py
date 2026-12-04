#!/usr/bin/env python3
"""Real end-to-end verification of Haumea Studio RS against the unmodified Namaka MCP server."""
from __future__ import annotations

import asyncio
import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client


def extract_json(result) -> dict:
    is_err = getattr(result, "is_error", False) or getattr(result, "isError", False)
    assert not is_err, f"MCP tool returned error: {result.content}"
    structured = getattr(result, "structured_content", None) or getattr(result, "structuredContent", None)
    if structured is not None:
        if isinstance(structured, dict) and set(structured.keys()) == {"result"} and isinstance(structured["result"], dict):
            return structured["result"]
        return structured
    texts = [c.text for c in result.content if hasattr(c, "text")]
    raw = "\n".join(texts).strip()
    return json.loads(raw)


async def run_mcp_suite(repo_root: Path, haumea_bin: Path, game_dir: Path, tmp_dir: Path) -> None:
    sock_path = tmp_dir / "h.sock"
    state_dir = tmp_dir / "namaka-state"
    state_dir.mkdir(parents=True, exist_ok=True)

    engine_proc = subprocess.Popen(
        [
            str(haumea_bin),
            "--game",
            str(game_dir),
            "--agent-socket",
            str(sock_path),
        ],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    try:
        # Wait for Unix socket to appear
        deadline = time.monotonic() + 10.0
        while not sock_path.exists():
            if engine_proc.poll() is not None:
                out, err = engine_proc.communicate()
                raise RuntimeError(f"haumea-headless exited early: {out.decode()} {err.decode()}")
            if time.monotonic() > deadline:
                raise TimeoutError(f"Socket never appeared at {sock_path}")
            time.sleep(0.05)

        asset_db = tmp_dir / "assets.sqlite"
        # Build Namaka's offline SQLite IDE asset index from the synthetic GTA SA game dir
        subprocess.run(
            [
                sys.executable,
                str(repo_root / "tools" / "agent" / "haumeactl.py"),
                "--db",
                str(asset_db),
                "assets",
                "index",
                "--gta-dir",
                str(game_dir),
            ],
            check=True,
            stdout=subprocess.DEVNULL,
        )

        mcp_script = repo_root / "tools" / "agent" / "haumea_mcp.py"
        env = {
            **os.environ,
            "HAUMEA_ENGINE_SOCKET": str(sock_path),
            "HAUMEA_AGENT_STATE_DIR": str(state_dir),
            "HAUMEA_ASSET_DB": str(asset_db),
            "HAUMEA_DISCOVERY_DIR": str(tmp_dir / "discovery"),
        }
        # Deliberately do NOT set HAUMEA_NAMAKA_BACKGROUND=0 so we prove
        # editor_info.can_hide_window == false routes calls transparently!
        env.pop("HAUMEA_NAMAKA_BACKGROUND", None)

        server_params = StdioServerParameters(
            command=sys.executable,
            args=[str(mcp_script)],
            env=env,
        )

        async with stdio_client(server_params) as (read, write):
            async with ClientSession(read, write) as session:
                await session.initialize()
                tools_resp = await session.list_tools()
                tool_names = {t.name for t in tools_resp.tools}
                print(f"[MCP] Connected! Discovered {len(tool_names)} Namaka MCP tools.")
                assert "haumea_status" in tool_names
                assert "place_element" in tool_names

                # 1. haumea_status
                status = extract_json(await session.call_tool("haumea_status", {}))
                assert status["map"]["format"] == "streamer", status
                assert "camera_target" in status or "camera" in status, status
                print(f"[PASS] haumea_status (keys={sorted(status.keys())})")

                # 2. place_element across multiple SA-MP element kinds
                wall = extract_json(
                    await session.call_tool(
                        "place_element",
                        {
                            "kind": "object",
                            "model": 19353,
                            "x": 100.0,
                            "y": -200.0,
                            "z": 15.0,
                            "heading": 90.0,
                            "properties": {"name": "north_wall", "group": "Plaza"},
                        },
                    )
                )
                wall_id = wall["instance_id"]
                assert wall["object"]["properties"]["group"] == "Plaza"

                veh = extract_json(
                    await session.call_tool(
                        "place_element",
                        {"kind": "vehicle", "model": 411, "x": 105.0, "y": -200.0, "z": 15.0, "heading": 180.0},
                    )
                )
                assert veh["object"]["kind"] == "vehicle"

                cp = extract_json(
                    await session.call_tool(
                        "place_element",
                        {"kind": "checkpoint", "x": 110.0, "y": -200.0, "z": 15.0},
                    )
                )
                assert cp["object"]["kind"] == "checkpoint"
                print("[PASS] place_element (object + vehicle + checkpoint)")

                # 3. list_scene_objects
                listed = extract_json(await session.call_tool("list_scene_objects", {}))
                assert len(listed["items"]) == 3
                print("[PASS] list_scene_objects")

                # 4. move_element & set_object_material
                extract_json(
                    await session.call_tool(
                        "move_element",
                        {"instance_id": wall_id, "x": 102.5, "y": -198.0, "z": 16.0, "heading": 45.0},
                    )
                )
                mat = extract_json(
                    await session.call_tool(
                        "set_object_material",
                        {
                            "instance_id": wall_id,
                            "slot": 0,
                            "model_id": 19297,
                            "txd": "matcolours",
                            "texture": "white",
                            "color": "0xFFFF0000",
                        },
                    )
                )
                assert mat["object"]["materials"][0]["txd"] == "matcolours"
                print("[PASS] move_element & set_object_material")

                # 5. map_check & validate_scene
                chk = extract_json(await session.call_tool("map_check", {}))
                assert chk["errors"] == 0, chk
                val = extract_json(await session.call_tool("validate_scene", {}))
                assert val["valid"] is True, val
                print("[PASS] map_check & validate_scene")

                # 6. inspect_asset, search_textures, interiors, raycast_segment
                asset = extract_json(
                    await session.call_tool("inspect_asset", {"asset_id": 1271, "ensure_renderable": True})
                )
                probe = asset.get("runtime") or asset.get("engine") or asset
                assert probe.get("renderable") is True, asset
                assert probe.get("has_collision") is True, asset

                texs = extract_json(await session.call_tool("search_textures", {"query": "gunbox"}))
                assert any(t["texture"] == "gunbox" for t in texs["textures"]), texs

                ints = extract_json(await session.call_tool("interiors", {"action": "list", "filter": "AMMUN"}))
                assert len(ints["interiors"]) >= 1

                ray = extract_json(
                    await session.call_tool(
                        "raycast_segment",
                        {
                            "start_x": 1479.55,
                            "start_y": -1639.61,
                            "start_z": 40.0,
                            "target_x": 1479.55,
                            "target_y": -1639.61,
                            "target_z": 0.0,
                            "target_tolerance": 0.5,
                        },
                    )
                )
                ray_obj = ray.get("ray") or ray
                assert ray_obj["visible"] is False, ray
                assert ray_obj["hit"]["model_id"] == 4206, ray
                print("[PASS] inspect_asset, search_textures, interiors, raycast_segment")

                # 7. coordinate_pin & undo/redo
                pin = extract_json(
                    await session.call_tool(
                        "coordinate_pin", {"action": "set", "position": [100.0, -200.0, 15.0]}
                    )
                )
                assert pin["pin"] == [100.0, -200.0, 15.0]
                extract_json(await session.call_tool("undo_edit", {"steps": 1}))
                extract_json(await session.call_tool("redo_edit", {"steps": 1}))
                print("[PASS] coordinate_pin & undo_edit / redo_edit")

                # 8. save_map commits session and writes valid Pawn
                out_pwn = tmp_dir / "mcp_saved.pwn"
                saved = extract_json(
                    await session.call_tool("save_map", {"path": str(out_pwn), "format": "streamer"})
                )
                assert saved["map"]["unsaved_changes"] is False
                pwn_text = out_pwn.read_text(encoding="utf-8")
                assert "CreateDynamicObject(19353, 102.500000, -198.000000, 16.000000" in pwn_text
                assert "SetDynamicObjectMaterial(" in pwn_text
                assert "CreateVehicle(411," in pwn_text
                assert "CreateDynamicCP(" in pwn_text
                print("[PASS] save_map (auto-commit + Pawn export)")

                # 9. open_map on golden hv_rotation.pwn + rollback test
                rot_map = repo_root / "tools" / "haumea" / "tests" / "pawn" / "maps" / "hv_rotation.pwn"
                opened = extract_json(
                    await session.call_tool("open_map", {"path": str(rot_map), "discard_changes": True})
                )
                assert opened["import"]["placed"] == 8
                items_before = extract_json(await session.call_tool("list_scene_objects", {}))["items"]
                first_id = items_before[0]["instance_id"]
                extract_json(await session.call_tool("delete_element", {"instance_id": first_id}))
                extract_json(await session.call_tool("finish_edit_session", {"commit": False}))
                items_after = extract_json(await session.call_tool("list_scene_objects", {}))["items"]
                assert len(items_after) == 8
                print("[PASS] open_map & finish_edit_session(commit=False) rollback")
    finally:
        engine_proc.terminate()
        try:
            engine_proc.wait(timeout=3)
        except subprocess.TimeoutExpired:
            engine_proc.kill()


def run_cli_roundtrips(repo_root: Path, haumea_bin: Path, tmp_dir: Path) -> None:
    maps_dir = repo_root / "tools" / "haumea" / "tests" / "pawn" / "maps"
    d1, d2 = tmp_dir / "rt_v1", tmp_dir / "rt_v2"
    d1.mkdir(exist_ok=True)
    d2.mkdir(exist_ok=True)
    for name in ("hv_rotation.pwn", "hv_native.pwn", "hv_streamer.pwn", "hv_removals.pwn"):
        src = maps_dir / name
        v1 = d1 / name
        v2 = d2 / name
        subprocess.run([str(haumea_bin), "--pawn-roundtrip", str(src), str(v1)], check=True)
        subprocess.run([str(haumea_bin), "--pawn-roundtrip", str(v1), str(v2)], check=True)
        assert v1.read_text() == v2.read_text(), f"non-idempotent CLI roundtrip on {name}"
    print("[PASS] CLI --pawn-roundtrip idempotent on all 4 golden Pawn maps")


def main() -> None:
    repo_root = Path(sys.argv[1]).resolve()
    haumea_bin = Path(sys.argv[2]).resolve()

    with tempfile.TemporaryDirectory(prefix="hm_") as raw_tmp:
        tmp_dir = Path(raw_tmp)
        game_dir = tmp_dir / "gta"
        subprocess.run(
            [sys.executable, str(repo_root / "tools" / "haumea" / "tests" / "fixture" / "make_game.py"), str(game_dir)],
            check=True,
        )
        run_cli_roundtrips(repo_root, haumea_bin, tmp_dir)
        asyncio.run(run_mcp_suite(repo_root, haumea_bin, game_dir, tmp_dir))
    print("\nALL REAL NAMAKA MCP + CLI BACKWARD-COMPATIBILITY CHECKS PASSED!")


if __name__ == "__main__":
    main()
