use crate::math::Vec3;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ColError {
    #[error("unexpected EOF reading COL file")]
    UnexpectedEof,
    #[error("invalid COL FourCC: {0:?}")]
    InvalidMagic([u8; 4]),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ColSphere {
    pub center: Vec3,
    pub radius: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ColBox {
    pub min: Vec3,
    pub max: Vec3,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColModel {
    pub name: String,
    pub model_id: i32,
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
    pub bounds_center: Vec3,
    pub bounds_radius: f64,
    pub spheres: Vec<ColSphere>,
    pub boxes: Vec<ColBox>,
    pub vertices: Vec<Vec3>,
    pub faces: Vec<[usize; 3]>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayHit {
    pub t: f64,
    pub point: Vec3,
    pub normal: Vec3,
}

impl ColModel {
    /// Model-local ground offset (distance from origin to lowest collision point).
    pub fn ground_offset(&self) -> f64 {
        -self.bounds_min.z
    }

    /// Intersects a ray `origin + dir * t` (`t in [0, max_t]`) in **model-local space** against
    /// collision boxes, spheres, and triangles.
    pub fn raycast_local(&self, origin: Vec3, dir: Vec3, max_t: f64) -> Option<RayHit> {
        // Fast AABB reject
        ray_aabb(origin, dir, self.bounds_min, self.bounds_max, max_t)?;

        let mut best: Option<RayHit> = None;
        let mut limit = max_t;

        for b in &self.boxes {
            if let Some(hit) = ray_aabb(origin, dir, b.min, b.max, limit) {
                limit = hit.t;
                best = Some(hit);
            }
        }
        for s in &self.spheres {
            if let Some(hit) = ray_sphere(origin, dir, s.center, s.radius, limit) {
                limit = hit.t;
                best = Some(hit);
            }
        }
        for &[ia, ib, ic] in &self.faces {
            if let (Some(&a), Some(&b), Some(&c)) = (
                self.vertices.get(ia),
                self.vertices.get(ib),
                self.vertices.get(ic),
            ) && let Some(hit) = ray_triangle(origin, dir, a, b, c, limit)
            {
                limit = hit.t;
                best = Some(hit);
            }
        }

        // Fallback to overall bounds when a model only carries bounds
        if best.is_none()
            && self.boxes.is_empty()
            && self.spheres.is_empty()
            && self.faces.is_empty()
        {
            best = ray_aabb(origin, dir, self.bounds_min, self.bounds_max, max_t);
        }

        best
    }
}

/// Parses a concatenated GTA SA `.col` archive containing any mix of `COLL` (COL1),
/// `COL2`, `COL3`, and `COL4` entries (`tools/haumea/collision.cpp:1-300`).
pub fn parse_col_archive(bytes: &[u8]) -> Result<Vec<ColModel>, ColError> {
    let mut out = Vec::new();
    let mut pos = 0usize;

    while pos + 8 <= bytes.len() {
        let magic: [u8; 4] = bytes[pos..pos + 4].try_into().unwrap();
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body_start = pos + 8;
        let body_end = body_start.saturating_add(size).min(bytes.len());
        let body = &bytes[body_start..body_end];
        pos = body_end;

        let model = match &magic {
            b"COLL" => parse_col1(body)?,
            b"COL2" | b"COL3" | b"COL4" => parse_col234(body, &magic)?,
            [0, 0, 0, 0] => break,
            _ => return Err(ColError::InvalidMagic(magic)),
        };
        out.push(model);
    }

    Ok(out)
}

fn f32_le(b: &[u8], off: usize) -> Result<f64, ColError> {
    let slice = b.get(off..off + 4).ok_or(ColError::UnexpectedEof)?;
    Ok(f32::from_le_bytes(slice.try_into().unwrap()) as f64)
}

fn u32_le(b: &[u8], off: usize) -> Result<u32, ColError> {
    let slice = b.get(off..off + 4).ok_or(ColError::UnexpectedEof)?;
    Ok(u32::from_le_bytes(slice.try_into().unwrap()))
}

fn u16_le(b: &[u8], off: usize) -> Result<u16, ColError> {
    let slice = b.get(off..off + 2).ok_or(ColError::UnexpectedEof)?;
    Ok(u16::from_le_bytes(slice.try_into().unwrap()))
}

fn i16_le(b: &[u8], off: usize) -> Result<i16, ColError> {
    let slice = b.get(off..off + 2).ok_or(ColError::UnexpectedEof)?;
    Ok(i16::from_le_bytes(slice.try_into().unwrap()))
}

fn read_name(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

fn parse_col1(b: &[u8]) -> Result<ColModel, ColError> {
    if b.len() < 64 {
        return Err(ColError::UnexpectedEof);
    }
    let name = read_name(&b[0..22]);
    let model_id = u16_le(b, 22)? as i32;
    let bounds_radius = f32_le(b, 24)?;
    let bounds_center = Vec3::new(f32_le(b, 28)?, f32_le(b, 32)?, f32_le(b, 36)?);
    let bounds_min = Vec3::new(f32_le(b, 40)?, f32_le(b, 44)?, f32_le(b, 48)?);
    let bounds_max = Vec3::new(f32_le(b, 52)?, f32_le(b, 56)?, f32_le(b, 60)?);

    let mut cur = 64usize;
    let num_spheres = u32_le(b, cur)? as usize;
    cur += 4;
    let mut spheres = Vec::with_capacity(num_spheres);
    for _ in 0..num_spheres {
        let radius = f32_le(b, cur)?;
        let center = Vec3::new(f32_le(b, cur + 4)?, f32_le(b, cur + 8)?, f32_le(b, cur + 12)?);
        cur += 20; // radius + center + 4 surface bytes
        spheres.push(ColSphere { center, radius });
    }

    // Unknown lines section count (usually 0)
    let _num_unknown = u32_le(b, cur)?;
    cur += 4;

    let num_boxes = u32_le(b, cur)? as usize;
    cur += 4;
    let mut boxes = Vec::with_capacity(num_boxes);
    for _ in 0..num_boxes {
        let min = Vec3::new(f32_le(b, cur)?, f32_le(b, cur + 4)?, f32_le(b, cur + 8)?);
        let max = Vec3::new(
            f32_le(b, cur + 12)?,
            f32_le(b, cur + 16)?,
            f32_le(b, cur + 20)?,
        );
        cur += 28; // min + max + 4 surface bytes
        boxes.push(ColBox { min, max });
    }

    let num_verts = u32_le(b, cur)? as usize;
    cur += 4;
    let mut vertices = Vec::with_capacity(num_verts);
    for _ in 0..num_verts {
        vertices.push(Vec3::new(
            f32_le(b, cur)?,
            f32_le(b, cur + 4)?,
            f32_le(b, cur + 8)?,
        ));
        cur += 12;
    }

    let num_faces = u32_le(b, cur)? as usize;
    cur += 4;
    let mut faces = Vec::with_capacity(num_faces);
    for _ in 0..num_faces {
        let a = u32_le(b, cur)? as usize;
        let b_idx = u32_le(b, cur + 4)? as usize;
        let c = u32_le(b, cur + 8)? as usize;
        cur += 16; // 3 u32 + 4 surface bytes
        faces.push([a, b_idx, c]);
    }

    Ok(ColModel {
        name,
        model_id,
        bounds_min,
        bounds_max,
        bounds_center,
        bounds_radius,
        spheres,
        boxes,
        vertices,
        faces,
    })
}

fn parse_col234(b: &[u8], _magic: &[u8; 4]) -> Result<ColModel, ColError> {
    if b.len() < 100 {
        return Err(ColError::UnexpectedEof);
    }
    let name = read_name(&b[0..22]);
    let model_id = u16_le(b, 22)? as i32;
    let bounds_min = Vec3::new(f32_le(b, 24)?, f32_le(b, 28)?, f32_le(b, 32)?);
    let bounds_max = Vec3::new(f32_le(b, 36)?, f32_le(b, 40)?, f32_le(b, 44)?);
    let bounds_center = Vec3::new(f32_le(b, 48)?, f32_le(b, 52)?, f32_le(b, 56)?);
    let bounds_radius = f32_le(b, 60)?;

    let num_spheres = u16_le(b, 64)? as usize;
    let num_boxes = u16_le(b, 66)? as usize;
    let num_faces = u16_le(b, 68)? as usize;
    // Offsets in COL2/3/4 are relative to the start of the `size` field (+4 bytes before `body`)
    let rel_off = |raw: u32| -> usize { (raw as usize).saturating_sub(4) };
    let spheres_off = rel_off(u32_le(b, 76)?);
    let boxes_off = rel_off(u32_le(b, 80)?);
    let verts_off = rel_off(u32_le(b, 88)?);
    let faces_off = rel_off(u32_le(b, 92)?);

    let mut spheres = Vec::with_capacity(num_spheres);
    for i in 0..num_spheres {
        let o = spheres_off + i * 20;
        if o + 20 > b.len() {
            break;
        }
        let center = Vec3::new(f32_le(b, o)?, f32_le(b, o + 4)?, f32_le(b, o + 8)?);
        let radius = f32_le(b, o + 12)?;
        spheres.push(ColSphere { center, radius });
    }

    let mut boxes = Vec::with_capacity(num_boxes);
    for i in 0..num_boxes {
        let o = boxes_off + i * 28;
        if o + 28 > b.len() {
            break;
        }
        let min = Vec3::new(f32_le(b, o)?, f32_le(b, o + 4)?, f32_le(b, o + 8)?);
        let max = Vec3::new(f32_le(b, o + 12)?, f32_le(b, o + 16)?, f32_le(b, o + 20)?);
        boxes.push(ColBox { min, max });
    }

    let mut faces = Vec::with_capacity(num_faces);
    let mut max_vert_idx = 0usize;
    for i in 0..num_faces {
        let o = faces_off + i * 8;
        if o + 8 > b.len() {
            break;
        }
        let a = u16_le(b, o)? as usize;
        let b_idx = u16_le(b, o + 2)? as usize;
        let c = u16_le(b, o + 4)? as usize;
        max_vert_idx = max_vert_idx.max(a).max(b_idx).max(c);
        faces.push([a, b_idx, c]);
    }

    let num_verts = if faces.is_empty() { 0 } else { max_vert_idx + 1 };
    let mut vertices = Vec::with_capacity(num_verts);
    for i in 0..num_verts {
        let o = verts_off + i * 6;
        if o + 6 > b.len() {
            break;
        }
        vertices.push(Vec3::new(
            i16_le(b, o)? as f64 / 128.0,
            i16_le(b, o + 2)? as f64 / 128.0,
            i16_le(b, o + 4)? as f64 / 128.0,
        ));
    }

    Ok(ColModel {
        name,
        model_id,
        bounds_min,
        bounds_max,
        bounds_center,
        bounds_radius,
        spheres,
        boxes,
        vertices,
        faces,
    })
}

pub fn ray_aabb(origin: Vec3, dir: Vec3, min: Vec3, max: Vec3, max_t: f64) -> Option<RayHit> {
    let mut tmin = 0.0f64;
    let mut tmax = max_t;
    let mut hit_normal = Vec3::new(0.0, 0.0, 1.0);

    let axes = [
        (origin.x, dir.x, min.x, max.x, Vec3::new(-1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)),
        (origin.y, dir.y, min.y, max.y, Vec3::new(0.0, -1.0, 0.0), Vec3::new(0.0, 1.0, 0.0)),
        (origin.z, dir.z, min.z, max.z, Vec3::new(0.0, 0.0, -1.0), Vec3::new(0.0, 0.0, 1.0)),
    ];

    for (o, d, lo, hi, n_lo, n_hi) in axes {
        if d.abs() < 1e-12 {
            if o < lo || o > hi {
                return None;
            }
            continue;
        }
        let inv = 1.0 / d;
        let mut t1 = (lo - o) * inv;
        let mut t2 = (hi - o) * inv;
        let mut n = n_lo;
        if t1 > t2 {
            std::mem::swap(&mut t1, &mut t2);
            n = n_hi;
        }
        if t1 > tmin {
            tmin = t1;
            hit_normal = n;
        }
        tmax = tmax.min(t2);
        if tmin > tmax {
            return None;
        }
    }

    Some(RayHit {
        t: tmin,
        point: Vec3::new(
            origin.x + dir.x * tmin,
            origin.y + dir.y * tmin,
            origin.z + dir.z * tmin,
        ),
        normal: hit_normal,
    })
}

fn ray_sphere(origin: Vec3, dir: Vec3, center: Vec3, radius: f64, max_t: f64) -> Option<RayHit> {
    let oc = Vec3::new(origin.x - center.x, origin.y - center.y, origin.z - center.z);
    let a = dir.x * dir.x + dir.y * dir.y + dir.z * dir.z;
    let half_b = oc.x * dir.x + oc.y * dir.y + oc.z * dir.z;
    let c = oc.x * oc.x + oc.y * oc.y + oc.z * oc.z - radius * radius;
    let disc = half_b * half_b - a * c;
    if disc < 0.0 || a < 1e-12 {
        return None;
    }
    let sqrt_d = disc.sqrt();
    let mut t = (-half_b - sqrt_d) / a;
    if t < 0.0 {
        t = (-half_b + sqrt_d) / a;
    }
    if t < 0.0 || t > max_t {
        return None;
    }
    let point = Vec3::new(origin.x + dir.x * t, origin.y + dir.y * t, origin.z + dir.z * t);
    let inv_r = if radius > 1e-9 { 1.0 / radius } else { 1.0 };
    Some(RayHit {
        t,
        point,
        normal: Vec3::new(
            (point.x - center.x) * inv_r,
            (point.y - center.y) * inv_r,
            (point.z - center.z) * inv_r,
        ),
    })
}

fn ray_triangle(origin: Vec3, dir: Vec3, a: Vec3, b: Vec3, c: Vec3, max_t: f64) -> Option<RayHit> {
    let e1 = Vec3::new(b.x - a.x, b.y - a.y, b.z - a.z);
    let e2 = Vec3::new(c.x - a.x, c.y - a.y, c.z - a.z);
    let h = Vec3::new(
        dir.y * e2.z - dir.z * e2.y,
        dir.z * e2.x - dir.x * e2.z,
        dir.x * e2.y - dir.y * e2.x,
    );
    let det = e1.x * h.x + e1.y * h.y + e1.z * h.z;
    if det.abs() < 1e-9 {
        return None;
    }
    let inv_det = 1.0 / det;
    let s = Vec3::new(origin.x - a.x, origin.y - a.y, origin.z - a.z);
    let u = inv_det * (s.x * h.x + s.y * h.y + s.z * h.z);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = Vec3::new(
        s.y * e1.z - s.z * e1.y,
        s.z * e1.x - s.x * e1.z,
        s.x * e1.y - s.y * e1.x,
    );
    let v = inv_det * (dir.x * q.x + dir.y * q.y + dir.z * q.z);
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = inv_det * (e2.x * q.x + e2.y * q.y + e2.z * q.z);
    if t < 0.0 || t > max_t {
        return None;
    }
    let nx = e1.y * e2.z - e1.z * e2.y;
    let ny = e1.z * e2.x - e1.x * e2.z;
    let nz = e1.x * e2.y - e1.y * e2.x;
    let nlen = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-9);
    Some(RayHit {
        t,
        point: Vec3::new(origin.x + dir.x * t, origin.y + dir.y * t, origin.z + dir.z * t),
        normal: Vec3::new(nx / nlen, ny / nlen, nz / nlen),
    })
}
