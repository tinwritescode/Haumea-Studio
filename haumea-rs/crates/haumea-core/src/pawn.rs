use crate::math::{RotationDegrees, Vec3};
use crate::scene::{MapDocument, MaterialOverride, PawnFormat, PlacedObject};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt::Write;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PawnImportReport {
    pub objects_imported: usize,
    pub materials_imported: usize,
    pub removals_imported: usize,
    pub skipped_calls: Vec<String>,
}

pub struct PawnParseOutput {
    pub document: MapDocument,
    pub report: PawnImportReport,
}

pub fn parse_pawn(map_name: &str, source: &str) -> PawnParseOutput {
    let uses_streamer = source.contains("CreateDynamicObject")
        || source.contains("SetDynamicObjectMaterial")
        || source.contains("#include <streamer>");

    let mut document = MapDocument::new(
        map_name,
        if uses_streamer {
            PawnFormat::Streamer
        } else {
            PawnFormat::Native
        },
    );
    let mut report = PawnImportReport::default();
    let mut var_bindings: HashMap<String, u64> = HashMap::new();

    for raw_line in source.lines() {
        let (code_part, comment_part) = split_line_comment(raw_line);
        let code = code_part.trim();
        if code.is_empty() || code.starts_with('#') || code.starts_with("stock ") {
            continue;
        }

        let Some((lhs_var, func_name, args_str)) = parse_call_statement(code) else {
            continue;
        };
        let args = split_call_args(args_str);

        match func_name {
            "CreateObject" => {
                if let Some(obj) = parse_native_object(&args, comment_part) {
                    let id = document.insert_imported_object(obj);
                    if let Some(var) = lhs_var {
                        var_bindings.insert(var.to_string(), id);
                    }
                    report.objects_imported += 1;
                }
            }
            "CreateDynamicObject" => {
                if let Some(obj) = parse_streamer_object(&args, comment_part) {
                    let id = document.insert_imported_object(obj);
                    if let Some(var) = lhs_var {
                        var_bindings.insert(var.to_string(), id);
                    }
                    report.objects_imported += 1;
                }
            }
            "SetObjectMaterial" | "SetDynamicObjectMaterial" => {
                if let Some((var, mat)) = parse_material_call(&args)
                    && let Some(&obj_id) = var_bindings.get(var)
                    && let Some(obj) = document.objects_mut().iter_mut().find(|o| o.id == obj_id)
                {
                    obj.materials.retain(|m| m.slot() != mat.slot());
                    obj.materials.push(mat);
                    obj.materials.sort_by_key(MaterialOverride::slot);
                    report.materials_imported += 1;
                }
            }
            "SetObjectMaterialText" => {
                if let Some((var, mat)) = parse_material_text_call(&args, false)
                    && let Some(&obj_id) = var_bindings.get(var)
                    && let Some(obj) = document.objects_mut().iter_mut().find(|o| o.id == obj_id)
                {
                    obj.materials.retain(|m| m.slot() != mat.slot());
                    obj.materials.push(mat);
                    obj.materials.sort_by_key(MaterialOverride::slot);
                    report.materials_imported += 1;
                }
            }
            "SetDynamicObjectMaterialText" => {
                if let Some((var, mat)) = parse_material_text_call(&args, true)
                    && let Some(&obj_id) = var_bindings.get(var)
                    && let Some(obj) = document.objects_mut().iter_mut().find(|o| o.id == obj_id)
                {
                    obj.materials.retain(|m| m.slot() != mat.slot());
                    obj.materials.push(mat);
                    obj.materials.sort_by_key(MaterialOverride::slot);
                    report.materials_imported += 1;
                }
            }
            "RemoveBuildingForPlayer" => {
                // RemoveBuildingForPlayer(playerid, modelid, x, y, z, radius)
                if args.len() >= 6
                    && let (Some(model_id), Some(x), Some(y), Some(z), Some(radius)) = (
                        parse_i32(args[1]),
                        parse_f64(args[2]),
                        parse_f64(args[3]),
                        parse_f64(args[4]),
                        parse_f64(args[5]),
                    )
                {
                    document.insert_imported_removal(model_id, Vec3::new(x, y, z), radius as f32);
                    report.removals_imported += 1;
                }
            }
            other => {
                if other.starts_with("Create")
                    || other.starts_with("AddStatic")
                    || other.starts_with("AddPlayer")
                    || other.starts_with("GangZone")
                    || other.starts_with("NPC_")
                {
                    report.skipped_calls.push(other.to_string());
                }
            }
        }
    }

    PawnParseOutput { document, report }
}

pub fn export_pawn(doc: &MapDocument) -> String {
    let mut out = String::new();
    let ident = sanitize_ident(doc.map_name());

    let _ = writeln!(out, "// Generated by Haumea Studio (Rust core)");
    let _ = writeln!(out, "#tryinclude <open.mp>");
    let _ = writeln!(out, "#if !defined _INC_open_mp");
    let _ = writeln!(out, "    #include <a_samp>");
    let _ = writeln!(out, "#endif");
    if doc.format() == PawnFormat::Streamer {
        let _ = writeln!(out, "#include <streamer>");
    }
    let _ = writeln!(out);

    if !doc.removals().is_empty() {
        let _ = writeln!(out, "stock Haumea_{ident}_RemoveWorldObjectsForPlayer(playerid)");
        let _ = writeln!(out, "{{");
        for r in doc.removals() {
            let _ = writeln!(
                out,
                "\tRemoveBuildingForPlayer(playerid, {}, {:.6}, {:.6}, {:.6}, {:.2});",
                r.model_id, r.position.x, r.position.y, r.position.z, r.radius
            );
        }
        let _ = writeln!(out, "}}");
        let _ = writeln!(out);
    }

    let _ = writeln!(out, "stock Haumea_{ident}_CreateObjects()");
    let _ = writeln!(out, "{{");

    let needs_tmp = doc.objects().iter().any(|o| !o.materials.is_empty());
    if needs_tmp {
        match doc.format() {
            PawnFormat::Native => {
                let _ = writeln!(out, "\tnew tmpobjid;");
            }
            PawnFormat::Streamer => {
                let _ = writeln!(out, "\tnew STREAMER_TAG_OBJECT:tmpobjid;");
            }
        }
    }

    for obj in doc.objects() {
        let [rx, ry, rz] = obj
            .source_degrees
            .unwrap_or([obj.rotation.x, obj.rotation.y, obj.rotation.z]);
        let assign = if obj.materials.is_empty() {
            ""
        } else {
            "tmpobjid = "
        };
        let comment = format_object_comment(obj);

        match doc.format() {
            PawnFormat::Native => {
                if (obj.draw_distance - 0.0).abs() > 1e-3 && (obj.draw_distance - 300.0).abs() > 1e-3
                {
                    let _ = writeln!(
                        out,
                        "\t{assign}CreateObject({}, {:.6}, {:.6}, {:.6}, {:.6}, {:.6}, {:.6}, {:.2});{comment}",
                        obj.model_id,
                        obj.position.x,
                        obj.position.y,
                        obj.position.z,
                        rx,
                        ry,
                        rz,
                        obj.draw_distance
                    );
                } else {
                    let _ = writeln!(
                        out,
                        "\t{assign}CreateObject({}, {:.6}, {:.6}, {:.6}, {:.6}, {:.6}, {:.6});{comment}",
                        obj.model_id,
                        obj.position.x,
                        obj.position.y,
                        obj.position.z,
                        rx,
                        ry,
                        rz
                    );
                }
            }
            PawnFormat::Streamer => {
                let _ = writeln!(
                    out,
                    "\t{assign}CreateDynamicObject({}, {:.6}, {:.6}, {:.6}, {:.6}, {:.6}, {:.6}, {}, {}, -1, {:.2}, {:.2});{comment}",
                    obj.model_id,
                    obj.position.x,
                    obj.position.y,
                    obj.position.z,
                    rx,
                    ry,
                    rz,
                    obj.world_id,
                    obj.interior_id,
                    obj.stream_distance,
                    obj.draw_distance
                );
            }
        }

        for mat in &obj.materials {
            write_material_call(&mut out, doc.format(), mat);
        }
    }

    let _ = writeln!(out, "}}");
    out
}

fn write_material_call(out: &mut String, format: PawnFormat, mat: &MaterialOverride) {
    match (format, mat) {
        (
            PawnFormat::Native,
            MaterialOverride::Texture {
                slot,
                source_model,
                txd_name,
                texture_name,
                color_argb,
            },
        ) => {
            let _ = writeln!(
                out,
                "\tSetObjectMaterial(tmpobjid, {slot}, {source_model}, \"{}\", \"{}\", 0x{color_argb:08X});",
                escape_pawn_string(txd_name),
                escape_pawn_string(texture_name)
            );
        }
        (
            PawnFormat::Streamer,
            MaterialOverride::Texture {
                slot,
                source_model,
                txd_name,
                texture_name,
                color_argb,
            },
        ) => {
            let _ = writeln!(
                out,
                "\tSetDynamicObjectMaterial(tmpobjid, {slot}, {source_model}, \"{}\", \"{}\", 0x{color_argb:08X});",
                escape_pawn_string(txd_name),
                escape_pawn_string(texture_name)
            );
        }
        (
            PawnFormat::Native,
            MaterialOverride::Text {
                slot,
                text,
                material_size,
                font_face,
                font_size,
                bold,
                font_color_argb,
                back_color_argb,
                alignment,
            },
        ) => {
            let _ = writeln!(
                out,
                "\tSetObjectMaterialText(tmpobjid, \"{}\", {slot}, {material_size}, \"{}\", {font_size}, {}, 0x{font_color_argb:08X}, 0x{back_color_argb:08X}, {alignment});",
                escape_pawn_string(text),
                escape_pawn_string(font_face),
                u8::from(*bold)
            );
        }
        (
            PawnFormat::Streamer,
            MaterialOverride::Text {
                slot,
                text,
                material_size,
                font_face,
                font_size,
                bold,
                font_color_argb,
                back_color_argb,
                alignment,
            },
        ) => {
            let _ = writeln!(
                out,
                "\tSetDynamicObjectMaterialText(tmpobjid, {slot}, \"{}\", {material_size}, \"{}\", {font_size}, {}, 0x{font_color_argb:08X}, 0x{back_color_argb:08X}, {alignment});",
                escape_pawn_string(text),
                escape_pawn_string(font_face),
                u8::from(*bold)
            );
        }
    }
}

fn format_object_comment(obj: &PlacedObject) -> String {
    let mut parts = Vec::new();
    if let Some(label) = &obj.label
        && !label.is_empty()
    {
        parts.push(label.clone());
    }
    if let Some(group) = &obj.group
        && !group.is_empty()
    {
        parts.push(format!("@group(\"{}\")", escape_pawn_string(group)));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!(" // {}", parts.join(" "))
    }
}

fn sanitize_ident(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect();
    if cleaned.is_empty() || cleaned.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        format!("map_{cleaned}")
    } else {
        cleaned
    }
}

fn escape_pawn_string(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn split_line_comment(line: &str) -> (&str, Option<&str>) {
    let mut in_str = false;
    let mut escape = false;
    let bytes = line.as_bytes();
    for i in 0..bytes.len() {
        let c = bytes[i];
        if escape {
            escape = false;
            continue;
        }
        if in_str {
            if c == b'\\' {
                escape = true;
            } else if c == b'"' {
                in_str = false;
            }
        } else if c == b'"' {
            in_str = true;
        } else if c == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            return (&line[..i], Some(line[i + 2..].trim()));
        }
    }
    (line, None)
}

fn parse_call_statement(code: &str) -> Option<(Option<&str>, &str, &str)> {
    let stmt = code.trim().trim_end_matches(';').trim();
    let open = stmt.find('(')?;
    let close = stmt.rfind(')')?;
    if close <= open {
        return None;
    }
    let prefix = stmt[..open].trim();
    let args = &stmt[open + 1..close];

    if let Some(eq) = prefix.rfind('=') {
        let lhs_raw = prefix[..eq].trim();
        let func = prefix[eq + 1..].trim();
        // Extract variable identifier from e.g. `new STREAMER_TAG_OBJECT:tmp` or `new wall` or `tmp`
        let lhs_token = lhs_raw.split_whitespace().last().unwrap_or(lhs_raw);
        let var = lhs_token.rsplit(':').next().unwrap_or(lhs_token).trim();
        Some((Some(var), func, args))
    } else {
        Some((None, prefix, args))
    }
}

fn split_call_args(args: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut in_str = false;
    let mut escape = false;
    let mut depth = 0usize;

    for (i, ch) in args.char_indices() {
        if escape {
            escape = false;
            continue;
        }
        if in_str {
            if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '(' | '{' | '[' => depth += 1,
            ')' | '}' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                out.push(args[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    let tail = args[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

fn parse_native_object(args: &[&str], comment: Option<&str>) -> Option<PlacedObject> {
    if args.len() < 7 {
        return None;
    }
    let model_id = parse_i32(args[0])?;
    let x = parse_f64(args[1])?;
    let y = parse_f64(args[2])?;
    let z = parse_f64(args[3])?;
    let rx = parse_f64(args[4])?;
    let ry = parse_f64(args[5])?;
    let rz = parse_f64(args[6])?;
    let draw_distance = args.get(7).and_then(|s| parse_f64(s)).unwrap_or(300.0) as f32;
    let (label, group) = parse_comment_meta(comment);

    Some(PlacedObject {
        id: 0,
        model_id,
        position: Vec3::new(x, y, z),
        rotation: RotationDegrees::new(rx, ry, rz),
        source_degrees: Some([rx, ry, rz]),
        draw_distance,
        stream_distance: draw_distance,
        world_id: -1,
        interior_id: -1,
        label,
        group,
        materials: Vec::new(),
    })
}

fn parse_streamer_object(args: &[&str], comment: Option<&str>) -> Option<PlacedObject> {
    if args.len() < 7 {
        return None;
    }
    let model_id = parse_i32(args[0])?;
    let x = parse_f64(args[1])?;
    let y = parse_f64(args[2])?;
    let z = parse_f64(args[3])?;
    let rx = parse_f64(args[4])?;
    let ry = parse_f64(args[5])?;
    let rz = parse_f64(args[6])?;
    let world_id = args.get(7).and_then(|s| parse_i32(s)).unwrap_or(-1);
    let interior_id = args.get(8).and_then(|s| parse_i32(s)).unwrap_or(-1);
    let stream_distance = args
        .get(10)
        .and_then(|s| parse_f64(s))
        .unwrap_or(300.0) as f32;
    let draw_distance = args
        .get(11)
        .and_then(|s| parse_f64(s))
        .unwrap_or(300.0) as f32;
    let (label, group) = parse_comment_meta(comment);

    Some(PlacedObject {
        id: 0,
        model_id,
        position: Vec3::new(x, y, z),
        rotation: RotationDegrees::new(rx, ry, rz),
        source_degrees: Some([rx, ry, rz]),
        draw_distance,
        stream_distance,
        world_id,
        interior_id,
        label,
        group,
        materials: Vec::new(),
    })
}

fn parse_material_call<'a>(args: &[&'a str]) -> Option<(&'a str, MaterialOverride)> {
    // (objectid, materialindex, modelid, txdname, texturename, materialcolor = 0)
    if args.len() < 5 {
        return None;
    }
    let var = args[0].trim();
    let slot = parse_i32(args[1])? as u8;
    let source_model = parse_i32(args[2])?;
    let txd_name = parse_pawn_string(args[3])?;
    let texture_name = parse_pawn_string(args[4])?;
    let color_argb = args.get(5).and_then(|s| parse_u32(s)).unwrap_or(0);
    Some((
        var,
        MaterialOverride::Texture {
            slot,
            source_model,
            txd_name,
            texture_name,
            color_argb,
        },
    ))
}

fn parse_material_text_call<'a>(
    args: &[&'a str],
    is_streamer: bool,
) -> Option<(&'a str, MaterialOverride)> {
    // Native:   (obj, text, slot=0, size=90, font="Arial", fontsize=24, bold=1, fontcolor, backcolor, align)
    // Streamer: (obj, slot, text, size=90, font="Arial", fontsize=24, bold=1, fontcolor, backcolor, align)
    if args.len() < 3 {
        return None;
    }
    let var = args[0].trim();
    let (slot, text) = if is_streamer {
        (parse_i32(args[1])? as u8, parse_pawn_string(args[2])?)
    } else {
        (parse_i32(args[2])? as u8, parse_pawn_string(args[1])?)
    };
    let material_size = args.get(3).and_then(|s| parse_i32(s)).unwrap_or(90) as u8;
    let font_face = args
        .get(4)
        .and_then(|s| parse_pawn_string(s))
        .unwrap_or_else(|| "Arial".into());
    let font_size = args.get(5).and_then(|s| parse_i32(s)).unwrap_or(24) as u8;
    let bold = args.get(6).and_then(|s| parse_i32(s)).unwrap_or(1) != 0;
    let font_color_argb = args.get(7).and_then(|s| parse_u32(s)).unwrap_or(0xFFFF_FFFF);
    let back_color_argb = args.get(8).and_then(|s| parse_u32(s)).unwrap_or(0);
    let alignment = args.get(9).and_then(|s| parse_i32(s)).unwrap_or(0) as u8;

    Some((
        var,
        MaterialOverride::Text {
            slot,
            text,
            material_size,
            font_face,
            font_size,
            bold,
            font_color_argb,
            back_color_argb,
            alignment,
        },
    ))
}

fn parse_comment_meta(comment: Option<&str>) -> (Option<String>, Option<String>) {
    let Some(c) = comment else {
        return (None, None);
    };
    let group = extract_tag_value(c, "@group(");
    let label_raw = c.split('@').next().unwrap_or("").trim();
    let label = if label_raw.is_empty() {
        None
    } else {
        Some(label_raw.to_string())
    };
    (label, group)
}

fn extract_tag_value(text: &str, prefix: &str) -> Option<String> {
    let start = text.find(prefix)? + prefix.len();
    let rest = &text[start..];
    let end = rest.find(')')?;
    parse_pawn_string(rest[..end].trim())
}

fn parse_pawn_string(token: &str) -> Option<String> {
    let t = token.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        Some(t[1..t.len() - 1].replace("\\\"", "\"").replace("\\\\", "\\"))
    } else {
        None
    }
}

fn parse_i32(token: &str) -> Option<i32> {
    let t = token.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok().map(|v| v as i32)
    } else {
        t.parse::<i32>().ok()
    }
}

fn parse_u32(token: &str) -> Option<u32> {
    let t = token.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<u32>()
            .ok()
            .or_else(|| t.parse::<i32>().ok().map(|v| v as u32))
    }
}

fn parse_f64(token: &str) -> Option<f64> {
    let t = token.trim();
    if t == "STREAMER_OBJECT_SD" || t == "STREAMER_OBJECT_DD" {
        return Some(300.0);
    }
    t.parse::<f64>().ok()
}
