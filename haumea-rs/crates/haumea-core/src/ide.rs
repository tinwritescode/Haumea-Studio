use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ModelKind {
    Object,
    TimedObject { time_on: u8, time_off: u8 },
    AnimatedObject { anim_name: String },
    Vehicle,
    Ped,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelDef {
    pub id: i32,
    pub model_name: String,
    pub txd_name: String,
    pub draw_distance: f32,
    pub flags: u32,
    pub kind: ModelKind,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct IdeFile {
    pub models: Vec<ModelDef>,
    pub txd_parents: Vec<(String, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IdeSection {
    None,
    Objs,
    Tobj,
    Anim,
    Cars,
    Peds,
    Txdp,
    Other,
}

pub fn parse_ide(source: &str) -> IdeFile {
    let mut out = IdeFile::default();
    let mut section = IdeSection::None;

    for raw_line in source.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if section == IdeSection::None {
            section = match line.to_ascii_lowercase().as_str() {
                "objs" => IdeSection::Objs,
                "tobj" => IdeSection::Tobj,
                "anim" => IdeSection::Anim,
                "cars" => IdeSection::Cars,
                "peds" => IdeSection::Peds,
                "txdp" => IdeSection::Txdp,
                _ => IdeSection::Other,
            };
            continue;
        }
        if line.eq_ignore_ascii_case("end") {
            section = IdeSection::None;
            continue;
        }

        let fields: Vec<&str> = line
            .split([',', '\t'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();

        match section {
            IdeSection::Objs => parse_obj_row(&fields, false, &mut out.models),
            IdeSection::Tobj => parse_obj_row(&fields, true, &mut out.models),
            IdeSection::Anim => parse_anim_row(&fields, &mut out.models),
            IdeSection::Cars => parse_simple_typed_row(&fields, ModelKind::Vehicle, &mut out.models),
            IdeSection::Peds => parse_simple_typed_row(&fields, ModelKind::Ped, &mut out.models),
            IdeSection::Txdp if fields.len() >= 2 => {
                out.txd_parents
                    .push((fields[0].to_string(), fields[1].to_string()));
            }
            IdeSection::None | IdeSection::Other | IdeSection::Txdp => {}
        }
    }

    out
}

fn parse_obj_row(fields: &[&str], timed: bool, models: &mut Vec<ModelDef>) {
    // SA format: id, model, txd, drawDist, flags [, timeOn, timeOff]
    // Older/multi-mesh format: id, model, txd, meshCount, drawDist..., flags [, timeOn, timeOff]
    if fields.len() < 5 {
        return;
    }
    let Ok(id) = fields[0].parse::<i32>() else {
        return;
    };
    let model_name = fields[1].to_string();
    let txd_name = fields[2].to_string();

    let min_tail = if timed { 3 } else { 1 };
    let (draw_distance, flags_idx) = if fields.len() >= 5 + min_tail {
        // Check if field 3 is a mesh count (small integer) followed by meshCount floats
        if let Ok(mesh_count) = fields[3].parse::<usize>()
            && (1..=4).contains(&mesh_count)
            && fields.len() >= 4 + mesh_count + min_tail
        {
            let dd = fields[4].parse::<f32>().unwrap_or(100.0);
            (dd, 4 + mesh_count)
        } else {
            (fields[3].parse::<f32>().unwrap_or(100.0), 4)
        }
    } else {
        (fields[3].parse::<f32>().unwrap_or(100.0), 4)
    };

    let flags = fields
        .get(flags_idx)
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);

    let kind = if timed {
        let time_on = fields
            .get(flags_idx + 1)
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(0);
        let time_off = fields
            .get(flags_idx + 2)
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(0);
        ModelKind::TimedObject { time_on, time_off }
    } else {
        ModelKind::Object
    };

    models.push(ModelDef {
        id,
        model_name,
        txd_name,
        draw_distance,
        flags,
        kind,
    });
}

fn parse_anim_row(fields: &[&str], models: &mut Vec<ModelDef>) {
    if fields.len() < 6 {
        return;
    }
    let Ok(id) = fields[0].parse::<i32>() else {
        return;
    };
    models.push(ModelDef {
        id,
        model_name: fields[1].to_string(),
        txd_name: fields[2].to_string(),
        draw_distance: fields[4].parse::<f32>().unwrap_or(100.0),
        flags: fields[5].parse::<u32>().unwrap_or(0),
        kind: ModelKind::AnimatedObject {
            anim_name: fields[3].to_string(),
        },
    });
}

fn parse_simple_typed_row(fields: &[&str], kind: ModelKind, models: &mut Vec<ModelDef>) {
    if fields.len() < 3 {
        return;
    }
    let Ok(id) = fields[0].parse::<i32>() else {
        return;
    };
    models.push(ModelDef {
        id,
        model_name: fields[1].to_string(),
        txd_name: fields[2].to_string(),
        draw_distance: 150.0,
        flags: 0,
        kind,
    });
}
