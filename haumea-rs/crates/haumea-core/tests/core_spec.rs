use haumea_core::game::GameMount;
use haumea_core::ide::{ModelKind, parse_ide};
use haumea_core::img::ImgArchive;
use haumea_core::ipl::{parse_binary_ipl, parse_text_ipl};
use haumea_core::math::{
    RotationDegrees, RwQuat, Vec3, ipl_quat_to_world_quat, rotation_degrees_to_basis,
    rotation_degrees_to_rw_quat, rw_quat_to_basis, rw_quat_to_rotation_degrees,
};
use haumea_core::pawn::{export_pawn, parse_pawn};
use haumea_core::rw::{decode_dxt1, decode_dxt5, encode_mesh_binary, parse_dff, parse_txd};
use haumea_core::scene::{MapDocument, MaterialOverride, PawnFormat};
use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    // haumea-rs/crates/haumea-core -> repo root is 3 levels up
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn approx(a: f64, b: f64, eps: f64) -> bool {
    (a - b).abs() <= eps
}

#[test]
fn samp_euler_rz_rx_ry_roundtrips_through_rw_conjugated_quaternion() {
    let cases = [
        RotationDegrees::new(0.0, 0.0, 0.0),
        RotationDegrees::new(15.0, 25.0, 35.0),
        RotationDegrees::new(-40.0, 60.0, 135.0),
        RotationDegrees::new(89.999992, -45.199764, -89.999961),
        RotationDegrees::new(-90.0, 30.0, 120.0),
        RotationDegrees::new(180.0, 90.0, 0.0),
    ];

    for deg in cases {
        let basis_orig = rotation_degrees_to_basis(deg);
        let q = rotation_degrees_to_rw_quat(deg);
        let basis_from_q = rw_quat_to_basis(q);

        // Basis must match to tight precision even at gimbal lock
        for (a, b) in [
            (basis_orig.right, basis_from_q.right),
            (basis_orig.up, basis_from_q.up),
            (basis_orig.at, basis_from_q.at),
        ] {
            assert!(approx(a.x, b.x, 1e-5), "deg={deg:?} a={a:?} b={b:?}");
            assert!(approx(a.y, b.y, 1e-5), "deg={deg:?} a={a:?} b={b:?}");
            assert!(approx(a.z, b.z, 1e-5), "deg={deg:?} a={a:?} b={b:?}");
        }

        // Round-tripped Euler angles must reconstruct the identical rotation basis
        let recovered = rw_quat_to_rotation_degrees(q);
        let basis_recovered = rotation_degrees_to_basis(recovered);
        for (a, b) in [
            (basis_orig.right, basis_recovered.right),
            (basis_orig.up, basis_recovered.up),
            (basis_orig.at, basis_recovered.at),
        ] {
            assert!(approx(a.x, b.x, 1e-4), "deg={deg:?} recovered={recovered:?}");
            assert!(approx(a.y, b.y, 1e-4), "deg={deg:?} recovered={recovered:?}");
            assert!(approx(a.z, b.z, 1e-4), "deg={deg:?} recovered={recovered:?}");
        }
    }

    // 90 deg yaw around +Z maps +X -> +Y, and RW stores the CONJUGATE (-z)
    let yaw90 = rotation_degrees_to_rw_quat(RotationDegrees::new(0.0, 0.0, 90.0));
    assert!(approx(yaw90.z, -std::f64::consts::FRAC_1_SQRT_2, 1e-6));
    assert!(approx(yaw90.w, std::f64::consts::FRAC_1_SQRT_2, 1e-6));
    let world_q = yaw90.to_world_quat();
    assert!(approx(world_q[2], std::f64::consts::FRAC_1_SQRT_2, 1e-6));
}

#[test]
fn ipl_heading_only_quirk_suppresses_small_xy_tilt() {
    let q = RwQuat::new(
        0.02,
        -0.03,
        -std::f64::consts::FRAC_1_SQRT_2,
        std::f64::consts::FRAC_1_SQRT_2,
    );
    let world = ipl_quat_to_world_quat(q);
    assert!(approx(world[0], 0.0, 1e-6));
    assert!(approx(world[1], 0.0, 1e-6));
    assert!(world[2].abs() > 0.6);
}

#[test]
fn img_v2_archive_parses_and_reads_entries_case_insensitively() {
    // Build a valid VER2 IMG archive with 1 sector header + 1 sector payload
    let mut bytes = vec![0u8; 4096];
    bytes[0..4].copy_from_slice(b"VER2");
    bytes[4..8].copy_from_slice(&1u32.to_le_bytes());
    // Entry 0: offset=1 sector, streaming_size=1, archive_size=0, name="Wall001.dff"
    bytes[8..12].copy_from_slice(&1u32.to_le_bytes());
    bytes[12..14].copy_from_slice(&1u16.to_le_bytes());
    bytes[14..16].copy_from_slice(&0u16.to_le_bytes());
    let name = b"Wall001.dff";
    bytes[16..16 + name.len()].copy_from_slice(name);
    bytes[2048..2053].copy_from_slice(b"HELLO");

    let archive = ImgArchive::from_bytes(bytes).expect("parse VER2 IMG");
    assert_eq!(archive.entries().len(), 1);
    let data = archive
        .get("wall001.dff")
        .expect("read entry")
        .expect("entry exists");
    assert_eq!(&data[0..5], b"HELLO");
    assert_eq!(data.len(), 2048);
}

#[test]
fn ide_parses_objs_tobj_anim_cars_peds_and_txdp() {
    let sample = r#"
# comment line
objs
1271, gunbox, gunbox, 40, 128
19353, wall001, all_walls, 100, 0
end
tobj
3555, compmedhos2_LAe, comedhos1_la, 80, 128, 20, 6
end
anim
1502, Gen_doorINT04, int_doors, door_anim, 50, 160
end
cars
411, infernus, infernus, car, INFERNUS, INFERNU, null, executive, 5, 0, 0, -1, 0.7, 0.7, 0
end
peds
280, lapd1, lapd1, COP, STAT_COP, swat, 1FFF, 0, null, 9,9, PED_TYPE_EMG, VOICE_EMG_LAPD1, VOICE_EMG_LAPD8
end
txdp
child_txd, parent_txd
end
"#;
    let ide = parse_ide(sample);
    assert_eq!(ide.models.len(), 6);
    assert_eq!(ide.models[0].id, 1271);
    assert_eq!(ide.models[0].kind, ModelKind::Object);
    assert_eq!(
        ide.models[2].kind,
        ModelKind::TimedObject {
            time_on: 20,
            time_off: 6
        }
    );
    assert_eq!(
        ide.models[3].kind,
        ModelKind::AnimatedObject {
            anim_name: "door_anim".to_string()
        }
    );
    assert_eq!(ide.models[4].kind, ModelKind::Vehicle);
    assert_eq!(ide.models[5].kind, ModelKind::Ped);
    assert_eq!(
        ide.txd_parents,
        vec![("child_txd".to_string(), "parent_txd".to_string())]
    );
}

#[test]
fn text_and_binary_ipl_parse_instances() {
    let text = r#"
inst
3563, LODpmedhos2_LAe, 0, 2063.132813, -1731.78125, 15.2734375, 0, 0, 0, 1, -1
3555, compmedhos2_LAe, 0, 2063.132813, -1731.78125, 15.2734375, 0, 0, 0, 1, 0
end
"#;
    let insts = parse_text_ipl(text);
    assert_eq!(insts.len(), 2);
    assert_eq!(insts[0].model_id, 3563);
    assert_eq!(insts[1].lod_index, 0);

    // Build a valid binary bnry IPL with 1 instance at offset 76
    let mut bin = vec![0u8; 76 + 40];
    bin[0..4].copy_from_slice(b"bnry");
    bin[4..8].copy_from_slice(&1i32.to_le_bytes()); // num_insts
    bin[0x1C..0x20].copy_from_slice(&76u32.to_le_bytes()); // inst_offset
    let o = 76;
    bin[o..o + 4].copy_from_slice(&100.0f32.to_le_bytes());
    bin[o + 4..o + 8].copy_from_slice(&(-200.0f32).to_le_bytes());
    bin[o + 8..o + 12].copy_from_slice(&15.5f32.to_le_bytes());
    bin[o + 12..o + 16].copy_from_slice(&0.0f32.to_le_bytes());
    bin[o + 16..o + 20].copy_from_slice(&0.0f32.to_le_bytes());
    bin[o + 20..o + 24].copy_from_slice(&0.0f32.to_le_bytes());
    bin[o + 24..o + 28].copy_from_slice(&1.0f32.to_le_bytes());
    bin[o + 28..o + 32].copy_from_slice(&1271i32.to_le_bytes());
    bin[o + 32..o + 36].copy_from_slice(&0i32.to_le_bytes());
    bin[o + 36..o + 40].copy_from_slice(&(-1i32).to_le_bytes());

    let parsed = parse_binary_ipl(&bin).expect("parse binary IPL");
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].model_id, 1271);
    assert!(approx(parsed[0].position.x, 100.0, 1e-4));
    assert!(approx(parsed[0].position.z, 15.5, 1e-4));
}

#[test]
fn dxt1_and_dxt5_decoders_produce_exact_rgba8_pixels() {
    // Solid red DXT1 block: color0 = RGB565(31, 0, 0) = 0xF800, color1 = 0x0000, all indices = 0
    let dxt1_block: [u8; 8] = [0x00, 0xF8, 0x00, 0x00, 0, 0, 0, 0];
    let rgba = decode_dxt1(&dxt1_block, 4, 4);
    assert_eq!(rgba.len(), 4 * 4 * 4);
    assert_eq!(&rgba[0..4], &[255, 0, 0, 255]);

    // DXT5 block with alpha0 = 128, alpha1 = 128, all alpha indices = 0, solid green RGB565(0,63,0) = 0x07E0
    let mut dxt5_block = [0u8; 16];
    dxt5_block[0] = 128;
    dxt5_block[1] = 128;
    dxt5_block[8] = 0xE0;
    dxt5_block[9] = 0x07;
    let rgba5 = decode_dxt5(&dxt5_block, 4, 4);
    assert_eq!(rgba5.len(), 4 * 4 * 4);
    assert_eq!(&rgba5[0..4], &[0, 255, 0, 128]);
}

#[test]
fn mounts_synthetic_gta_sa_fixture_and_parses_real_dff_and_txd() {
    let dir = tempfile::tempdir().expect("tempdir");
    let script = repo_root().join("tools/haumea/tests/fixture/make_game.py");
    let status = Command::new("python3")
        .arg(&script)
        .arg(dir.path())
        .status()
        .expect("run make_game.py");
    assert!(status.success(), "make_game.py failed");

    let mount = GameMount::open(dir.path()).expect("mount synthetic GTA SA");
    let summary = mount.summary();
    assert!(summary.model_count >= 50, "expected >=50 models, got {}", summary.model_count);
    assert!(summary.world_instance_count >= 3);
    assert!(summary.has_samp_assets);

    // Load a GTA object DFF (1271 = gunbox) and a SA-MP object DFF (19353 = wall001)
    let gunbox = mount
        .load_model_mesh(1271)
        .expect("load gunbox")
        .expect("gunbox mesh present");
    assert_eq!(gunbox.geometries.len(), 1);
    assert_eq!(gunbox.geometries[0].positions.len(), 24);
    assert_eq!(gunbox.geometries[0].submeshes[0].indices.len(), 36);
    assert_eq!(
        gunbox.geometries[0].materials[0].texture_name.as_deref(),
        Some("gunbox")
    );

    // Binary mesh encoding starts with magic "HM3D" and contains vertex/index payload
    let bin = encode_mesh_binary(&gunbox);
    assert_eq!(&bin[0..4], b"HM3D");
    assert!(bin.len() > 24 * 32);

    // Load TXD texture and verify RGBA8 output
    let tex = mount
        .load_texture("gunbox", "gunbox")
        .expect("load gunbox tex")
        .expect("gunbox tex present");
    assert_eq!(tex.width, 8);
    assert_eq!(tex.height, 8);
    assert_eq!(tex.rgba.len(), 8 * 8 * 4);

    // Verify SA-MP object from SAMP/SAMP.img
    let wall = mount
        .load_model_mesh(19353)
        .expect("load wall001")
        .expect("wall001 present");
    assert_eq!(wall.geometries[0].positions.len(), 24);

    // Verify prelit model (754 = sm_des_cactiigrp) carries vertex colors
    let cactus = mount
        .load_model_mesh(754)
        .expect("load cactus")
        .expect("cactus present");
    assert_eq!(cactus.geometries[0].colors.len(), 24);
    assert_eq!(cactus.geometries[0].colors[0], [230, 120, 40, 255]);

    // Sanity check direct parse_dff / parse_txd error path on truncated bytes
    assert!(parse_dff(&[0u8; 4]).is_err());
    assert!(parse_txd(&[0u8; 4]).is_err());
}

#[test]
fn pawn_parses_golden_maps_and_preserves_gimbal_lock_rotations_losslessly() {
    let maps_dir = repo_root().join("tools/haumea/tests/pawn/maps");

    // 1. hv_rotation.pwn — untouched rotations must survive verbatim across roundtrip
    let rot_src = std::fs::read_to_string(maps_dir.join("hv_rotation.pwn")).unwrap();
    let parsed_rot = parse_pawn("hv_rotation", &rot_src);
    assert_eq!(parsed_rot.report.objects_imported, 8);
    let exported_rot = export_pawn(&parsed_rot.document);
    assert!(exported_rot.contains("180.000000, 90.000000, 0.000000"));
    assert!(exported_rot.contains("89.999992, -45.199764, -89.999961"));
    assert!(exported_rot.contains("-89.999992, -44.349185, 90.850593"));
    // Idempotent second roundtrip
    let exported_rot_2 = export_pawn(&parse_pawn("hv_rotation", &exported_rot).document);
    assert_eq!(exported_rot, exported_rot_2);

    // 2. hv_native.pwn — objects, materials, material text, removals, vehicles, pickups, labels, actors, classes, gangzones, NPCs
    let native_src = std::fs::read_to_string(maps_dir.join("hv_native.pwn")).unwrap();
    let parsed_native = parse_pawn("hv_native", &native_src);
    assert_eq!(parsed_native.document.format(), PawnFormat::Native);
    assert!(parsed_native.report.objects_imported >= 18);
    assert_eq!(parsed_native.report.materials_imported, 2);
    assert_eq!(parsed_native.report.removals_imported, 1);
    let sign = &parsed_native.document.objects()[1];
    assert_eq!(sign.group.as_deref(), Some("Shop"));
    assert!(matches!(
        sign.materials.first(),
        Some(MaterialOverride::Text { text, .. }) if text == "OPEN"
    ));

    // 3. hv_streamer.pwn — streamer detection, checkpoints & SetDynamicObjectMaterial
    let streamer_src = std::fs::read_to_string(maps_dir.join("hv_streamer.pwn")).unwrap();
    let parsed_streamer = parse_pawn("hv_streamer", &streamer_src);
    assert_eq!(parsed_streamer.document.format(), PawnFormat::Streamer);
    assert!(parsed_streamer.report.objects_imported >= 20);
    assert_eq!(parsed_streamer.report.materials_imported, 2);
    let out1 = export_pawn(&parsed_streamer.document);
    assert!(out1.contains("#include <streamer>"));
    assert!(out1.contains("CreateDynamicObject("));
    assert!(out1.contains("SetDynamicObjectMaterial("));
    assert!(out1.contains("CreateDynamicCP("));
    assert!(out1.contains("CreateDynamicRaceCP("));
    let out2 = export_pawn(&parse_pawn("hv_streamer", &out1).document);
    assert_eq!(out1, out2);

    // 4. hv_removals.pwn — model -1 area removal + specific building removal
    let rem_src = std::fs::read_to_string(maps_dir.join("hv_removals.pwn")).unwrap();
    let parsed_rem = parse_pawn("hv_removals", &rem_src);
    assert_eq!(parsed_rem.report.removals_imported, 2);
    assert_eq!(parsed_rem.document.removals()[0].model_id, -1);
    assert_eq!(parsed_rem.document.removals()[1].model_id, 4206);
}

#[test]
fn scene_document_supports_edits_materials_duplicate_and_undo_redo() {
    let mut doc = MapDocument::new("plaza", PawnFormat::Streamer);
    let obj = doc.add_object(19353, Vec3::new(10.0, 20.0, 5.0), RotationDegrees::new(0.0, 0.0, 90.0));
    assert_eq!(doc.objects().len(), 1);
    assert!(doc.snapshot().can_undo);

    doc.update_transform(
        obj.id,
        Vec3::new(15.0, 25.0, 6.0),
        RotationDegrees::new(10.0, 0.0, 45.0),
    )
    .expect("update transform");
    assert_eq!(doc.objects()[0].position, Vec3::new(15.0, 25.0, 6.0));

    doc.set_material(
        obj.id,
        MaterialOverride::Texture {
            slot: 0,
            source_model: 19297,
            txd_name: "matcolours".into(),
            texture_name: "white".into(),
            color_argb: 0xFFFF0000,
        },
    )
    .expect("set material");
    assert_eq!(doc.objects()[0].materials.len(), 1);

    let copy = doc
        .duplicate_object(obj.id, Vec3::new(2.0, 0.0, 0.0))
        .expect("duplicate");
    assert_eq!(doc.objects().len(), 2);
    assert_eq!(copy.position, Vec3::new(17.0, 25.0, 6.0));

    assert!(doc.undo()); // undo duplicate
    assert_eq!(doc.objects().len(), 1);
    assert!(doc.undo()); // undo material
    assert!(doc.objects()[0].materials.is_empty());
    assert!(doc.undo()); // undo transform
    assert_eq!(doc.objects()[0].position, Vec3::new(10.0, 20.0, 5.0));

    assert!(doc.redo()); // redo transform
    assert_eq!(doc.objects()[0].position, Vec3::new(15.0, 25.0, 6.0));

    doc.delete_object(obj.id).expect("delete");
    assert!(doc.objects().is_empty());
    assert!(doc.undo()); // restore deleted object
    assert_eq!(doc.objects().len(), 1);
}

#[test]
fn col_raycast_interiors_mapcheck_mta_and_scratch_sessions_work() {
    use haumea_core::mapcheck::run_map_check;
    use haumea_core::pawn::parse_mta_map;
    use haumea_core::scene::ElementKind;
    use std::collections::BTreeMap;

    // 1. Mount synthetic GTA SA and verify COL1 loading + world raycast + enex interior
    let dir = tempfile::tempdir().expect("tempdir");
    let script = repo_root().join("tools/haumea/tests/fixture/make_game.py");
    assert!(
        Command::new("python3")
            .arg(&script)
            .arg(dir.path())
            .status()
            .unwrap()
            .success()
    );
    let mount = GameMount::open(dir.path()).expect("mount");
    assert!(mount.summary().col_count >= 40);
    assert_eq!(mount.interiors().len(), 1);
    assert_eq!(mount.interiors()[0].key, "AMMUN1");

    // Raycast straight down onto PershingPool_LAn (model 4206 @ 1479.55, -1639.61, 13.65)
    let ground = mount.ground_z_at(1479.55, -1639.61, 15.0);
    assert!(ground.is_some(), "expected COL hit on world building 4206");

    // 2. MTA .map XML import
    let mta = r#"
<map edf:definitions="editor_main">
  <object id="gate_1" model="980" posX="100.0" posY="200.0" posZ="12.5" rotX="0" rotY="0" rotZ="90" />
  <removeWorldObject id="rem_1" model="4206" posX="1479.55" posY="-1639.61" posZ="13.65" radius="5.0" />
</map>
"#;
    let parsed = parse_mta_map("mta_demo", mta);
    assert_eq!(parsed.report.objects_imported, 1);
    assert_eq!(parsed.report.removals_imported, 1);

    // 3. MapCheck catches checkpoint in native format + scratch session rollback restores cleanly
    let mut doc = MapDocument::new("check_test", PawnFormat::Native);
    doc.begin_session("agentA", "sess-1".into()).unwrap();
    doc.add_element(
        ElementKind::Checkpoint,
        1317,
        Vec3::new(0.0, 0.0, 5.0),
        RotationDegrees::default(),
        BTreeMap::new(),
    );
    let check = run_map_check(&doc, Some(&mount));
    assert_eq!(check.errors, 1);
    assert_eq!(check.items[0].category, "checkpoints");

    let (rolled_id, remaining) = doc.rollback_session("agentA").unwrap();
    assert_eq!(rolled_id, "sess-1");
    assert_eq!(remaining, 0);
}
