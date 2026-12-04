use serde::{Deserialize, Serialize};
use thiserror::Error;

const RW_STRUCT: u32 = 0x01;
const RW_STRING: u32 = 0x02;
const RW_EXTENSION: u32 = 0x03;
const RW_TEXTURE: u32 = 0x06;
const RW_MATERIAL: u32 = 0x07;
const RW_MATERIAL_LIST: u32 = 0x08;
const RW_FRAME_LIST: u32 = 0x0E;
const RW_GEOMETRY: u32 = 0x0F;
const RW_CLUMP: u32 = 0x10;
const RW_TEXTURE_NATIVE: u32 = 0x15;
const RW_TEXTURE_DICT: u32 = 0x16;
const RW_GEOMETRY_LIST: u32 = 0x1A;
const RW_BIN_MESH: u32 = 0x050E;
const RW_ROCKSTAR_NODE_NAME: u32 = 0x0253_F2FE;

#[derive(Debug, Error)]
pub enum RwError {
    #[error("unexpected EOF while reading RenderWare stream")]
    UnexpectedEof,
    #[error("invalid chunk: {0}")]
    InvalidChunk(String),
    #[error("unsupported texture format: {0}")]
    UnsupportedTextureFormat(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DffMaterial {
    pub color: [u8; 4],
    pub texture_name: Option<String>,
    pub mask_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DffSubmesh {
    pub material_index: u32,
    pub indices: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DffGeometry {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub colors: Vec<[u8; 4]>,
    pub materials: Vec<DffMaterial>,
    pub submeshes: Vec<DffSubmesh>,
    pub bounding_sphere: [f32; 4],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DffModel {
    pub frame_names: Vec<String>,
    pub geometries: Vec<DffGeometry>,
}

#[derive(Debug, Clone)]
pub struct DecodedTexture {
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGBA8 (`width * height * 4` bytes).
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, Default)]
pub struct TxdArchive {
    pub textures: Vec<DecodedTexture>,
}

impl TxdArchive {
    pub fn find(&self, name: &str) -> Option<&DecodedTexture> {
        self.textures
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(name))
    }
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], RwError> {
        let end = self.pos.checked_add(len).ok_or(RwError::UnexpectedEof)?;
        if end > self.data.len() {
            return Err(RwError::UnexpectedEof);
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn read_u8(&mut self) -> Result<u8, RwError> {
        Ok(self.take(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16, RwError> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }

    fn read_u32(&mut self) -> Result<u32, RwError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn read_f32(&mut self) -> Result<f32, RwError> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn read_chunk(&mut self) -> Result<(u32, &'a [u8], u32), RwError> {
        let kind = self.read_u32()?;
        let size = self.read_u32()? as usize;
        let version = self.read_u32()?;
        let payload = self.take(size)?;
        Ok((kind, payload, version))
    }
}

fn unpack_rw_library_version(stamp: u32) -> u32 {
    if (stamp & 0xFFFF_0000) != 0 {
        (((stamp >> 14) & 0x3FF00) + 0x30000) | ((stamp >> 16) & 0x3F)
    } else {
        stamp << 8
    }
}

fn read_cstr(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

pub fn parse_dff(bytes: &[u8]) -> Result<DffModel, RwError> {
    let mut cur = Cursor::new(bytes);
    let (kind, clump_payload, _) = cur.read_chunk()?;
    if kind != RW_CLUMP {
        return Err(RwError::InvalidChunk(format!(
            "expected Clump (0x10), got 0x{kind:X}"
        )));
    }

    let mut frame_names = Vec::new();
    let mut geometries = Vec::new();
    let mut inner = Cursor::new(clump_payload);
    while inner.remaining() >= 12 {
        let (child_kind, child_payload, _) = inner.read_chunk()?;
        match child_kind {
            RW_FRAME_LIST => frame_names = parse_frame_list(child_payload)?,
            RW_GEOMETRY_LIST => geometries = parse_geometry_list(child_payload)?,
            _ => {}
        }
    }

    Ok(DffModel {
        frame_names,
        geometries,
    })
}

fn parse_frame_list(payload: &[u8]) -> Result<Vec<String>, RwError> {
    let mut cur = Cursor::new(payload);
    let mut names = Vec::new();
    while cur.remaining() >= 12 {
        let (kind, body, _) = cur.read_chunk()?;
        if kind == RW_EXTENSION {
            let mut ext = Cursor::new(body);
            let mut found = None;
            while ext.remaining() >= 12 {
                let (ext_kind, ext_body, _) = ext.read_chunk()?;
                if ext_kind == RW_ROCKSTAR_NODE_NAME {
                    found = Some(read_cstr(ext_body));
                }
            }
            names.push(found.unwrap_or_default());
        }
    }
    Ok(names)
}

fn parse_geometry_list(payload: &[u8]) -> Result<Vec<DffGeometry>, RwError> {
    let mut cur = Cursor::new(payload);
    let mut out = Vec::new();
    while cur.remaining() >= 12 {
        let (kind, body, version) = cur.read_chunk()?;
        if kind == RW_GEOMETRY {
            out.push(parse_geometry(body, version)?);
        }
    }
    Ok(out)
}

fn parse_geometry(payload: &[u8], rw_stamp: u32) -> Result<DffGeometry, RwError> {
    let mut cur = Cursor::new(payload);
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut colors = Vec::new();
    let mut fallback_tris: Vec<(u16, [u32; 3])> = Vec::new();
    let mut materials = Vec::new();
    let mut submeshes = Vec::new();
    let mut bounding_sphere = [0.0f32; 4];

    while cur.remaining() >= 12 {
        let (kind, body, version) = cur.read_chunk()?;
        match kind {
            RW_STRUCT => {
                let mut s = Cursor::new(body);
                let format = s.read_u32()?;
                let num_tris = s.read_u32()? as usize;
                let num_verts = s.read_u32()? as usize;
                let _num_morphs = s.read_u32()?;

                let lib_ver = unpack_rw_library_version(if version != 0 { version } else { rw_stamp });
                if lib_ver < 0x34000 {
                    let _ambient = s.read_f32()?;
                    let _specular = s.read_f32()?;
                    let _diffuse = s.read_f32()?;
                }

                let is_native = (format & 0x0100_0000) != 0;
                if !is_native {
                    if (format & 0x08) != 0 {
                        colors.reserve(num_verts);
                        for _ in 0..num_verts {
                            let c = s.take(4)?;
                            colors.push([c[0], c[1], c[2], c[3]]);
                        }
                    }

                    let mut uv_sets = ((format >> 16) & 0xFF) as usize;
                    if uv_sets == 0 {
                        if (format & 0x80) != 0 {
                            uv_sets = 2;
                        } else if (format & 0x04) != 0 {
                            uv_sets = 1;
                        }
                    }
                    for set_idx in 0..uv_sets {
                        for _ in 0..num_verts {
                            let u = s.read_f32()?;
                            let v = s.read_f32()?;
                            if set_idx == 0 {
                                uvs.push([u, v]);
                            }
                        }
                    }

                    fallback_tris.reserve(num_tris);
                    for _ in 0..num_tris {
                        let v2 = s.read_u16()? as u32;
                        let v1 = s.read_u16()? as u32;
                        let mat_id = s.read_u16()?;
                        let v3 = s.read_u16()? as u32;
                        fallback_tris.push((mat_id, [v1, v2, v3]));
                    }
                }

                // Morph target 0
                bounding_sphere = [s.read_f32()?, s.read_f32()?, s.read_f32()?, s.read_f32()?];
                let has_verts = s.read_u32()? != 0;
                let has_normals = s.read_u32()? != 0;
                if has_verts {
                    positions.reserve(num_verts);
                    for _ in 0..num_verts {
                        positions.push([s.read_f32()?, s.read_f32()?, s.read_f32()?]);
                    }
                }
                if has_normals {
                    normals.reserve(num_verts);
                    for _ in 0..num_verts {
                        normals.push([s.read_f32()?, s.read_f32()?, s.read_f32()?]);
                    }
                }
            }
            RW_MATERIAL_LIST => {
                materials = parse_material_list(body)?;
            }
            RW_EXTENSION => {
                let mut ext = Cursor::new(body);
                while ext.remaining() >= 12 {
                    let (ext_kind, ext_body, _) = ext.read_chunk()?;
                    if ext_kind == RW_BIN_MESH {
                        submeshes = parse_bin_mesh(ext_body)?;
                    }
                }
            }
            _ => {}
        }
    }

    if submeshes.is_empty() && !fallback_tris.is_empty() {
        let mut by_mat: std::collections::BTreeMap<u32, Vec<u32>> = std::collections::BTreeMap::new();
        for (mat_id, tri) in fallback_tris {
            by_mat.entry(mat_id as u32).or_default().extend_from_slice(&tri);
        }
        submeshes = by_mat
            .into_iter()
            .map(|(material_index, indices)| DffSubmesh {
                material_index,
                indices,
            })
            .collect();
    }

    Ok(DffGeometry {
        positions,
        normals,
        uvs,
        colors,
        materials,
        submeshes,
        bounding_sphere,
    })
}

fn parse_material_list(payload: &[u8]) -> Result<Vec<DffMaterial>, RwError> {
    let mut cur = Cursor::new(payload);
    let mut mats = Vec::new();
    while cur.remaining() >= 12 {
        let (kind, body, _) = cur.read_chunk()?;
        if kind == RW_MATERIAL {
            mats.push(parse_material(body)?);
        }
    }
    Ok(mats)
}

fn parse_material(payload: &[u8]) -> Result<DffMaterial, RwError> {
    let mut cur = Cursor::new(payload);
    let mut color = [255u8; 4];
    let mut texture_name = None;
    let mut mask_name = None;

    while cur.remaining() >= 12 {
        let (kind, body, _) = cur.read_chunk()?;
        match kind {
            RW_STRUCT if body.len() >= 8 => {
                color = [body[4], body[5], body[6], body[7]];
            }
            RW_TEXTURE => {
                let mut tex = Cursor::new(body);
                let mut str_idx = 0;
                while tex.remaining() >= 12 {
                    let (tk, tb, _) = tex.read_chunk()?;
                    if tk == RW_STRING {
                        let s = read_cstr(tb);
                        if str_idx == 0 && !s.is_empty() {
                            texture_name = Some(s);
                        } else if str_idx == 1 && !s.is_empty() {
                            mask_name = Some(s);
                        }
                        str_idx += 1;
                    }
                }
            }
            _ => {}
        }
    }

    Ok(DffMaterial {
        color,
        texture_name,
        mask_name,
    })
}

fn parse_bin_mesh(payload: &[u8]) -> Result<Vec<DffSubmesh>, RwError> {
    let mut s = Cursor::new(payload);
    let flags = s.read_u32()?;
    let is_strip = (flags & 1) != 0;
    let num_splits = s.read_u32()? as usize;
    let _total_indices = s.read_u32()?;

    let mut out = Vec::with_capacity(num_splits);
    for _ in 0..num_splits {
        let count = s.read_u32()? as usize;
        let material_index = s.read_u32()?;
        let mut raw = Vec::with_capacity(count);
        for _ in 0..count {
            raw.push(s.read_u32()?);
        }
        let indices = if is_strip {
            let mut tris = Vec::with_capacity(count.saturating_sub(2) * 3);
            for i in 0..raw.len().saturating_sub(2) {
                let (a, b, c) = if i % 2 == 0 {
                    (raw[i], raw[i + 1], raw[i + 2])
                } else {
                    (raw[i], raw[i + 2], raw[i + 1])
                };
                if a != b && b != c && a != c {
                    tris.extend_from_slice(&[a, b, c]);
                }
            }
            tris
        } else {
            raw
        };
        out.push(DffSubmesh {
            material_index,
            indices,
        });
    }
    Ok(out)
}

pub fn parse_txd(bytes: &[u8]) -> Result<TxdArchive, RwError> {
    let mut cur = Cursor::new(bytes);
    let (kind, payload, _) = cur.read_chunk()?;
    if kind != RW_TEXTURE_DICT {
        return Err(RwError::InvalidChunk(format!(
            "expected TextureDictionary (0x16), got 0x{kind:X}"
        )));
    }

    let mut textures = Vec::new();
    let mut inner = Cursor::new(payload);
    while inner.remaining() >= 12 {
        let (child_kind, child_payload, _) = inner.read_chunk()?;
        if child_kind == RW_TEXTURE_NATIVE
            && let Ok(tex) = parse_texture_native(child_payload)
        {
            textures.push(tex);
        }
    }

    Ok(TxdArchive { textures })
}

fn parse_texture_native(payload: &[u8]) -> Result<DecodedTexture, RwError> {
    let mut cur = Cursor::new(payload);
    while cur.remaining() >= 12 {
        let (kind, body, _) = cur.read_chunk()?;
        if kind != RW_STRUCT {
            continue;
        }
        let mut s = Cursor::new(body);
        let platform_id = s.read_u32()?;
        if platform_id != 8 && platform_id != 9 {
            return Err(RwError::UnsupportedTextureFormat(format!(
                "non-PC platform id {platform_id}"
            )));
        }
        let _filter_flags = s.read_u32()?;
        let name = read_cstr(s.take(32)?);
        let _mask_name = read_cstr(s.take(32)?);
        let raster_format = s.read_u32()?;
        let d3d_or_alpha = s.read_u32()?;
        let width = s.read_u16()? as u32;
        let height = s.read_u16()? as u32;
        let depth = s.read_u8()?;
        let _num_levels = s.read_u8()?;
        let _raster_type = s.read_u8()?;
        let flags_or_comp = s.read_u8()?;

        let is_pal8 = (raster_format & 0x2000) != 0;
        let palette = if is_pal8 {
            Some(s.take(256 * 4)?)
        } else {
            None
        };

        let data_size = s.read_u32()? as usize;
        let pixel_bytes = s.take(data_size)?;

        let rgba = decode_pc_raster(
            platform_id,
            raster_format,
            d3d_or_alpha,
            flags_or_comp,
            depth,
            width,
            height,
            palette,
            pixel_bytes,
        )?;

        return Ok(DecodedTexture {
            name,
            width,
            height,
            rgba,
        });
    }
    Err(RwError::InvalidChunk("TextureNative missing Struct".into()))
}

#[allow(clippy::too_many_arguments)]
fn decode_pc_raster(
    platform_id: u32,
    raster_format: u32,
    d3d_or_alpha: u32,
    flags_or_comp: u8,
    depth: u8,
    width: u32,
    height: u32,
    palette: Option<&[u8]>,
    data: &[u8],
) -> Result<Vec<u8>, RwError> {
    if let Some(pal) = palette {
        let mut out = vec![0u8; (width * height * 4) as usize];
        for (i, &idx) in data.iter().take((width * height) as usize).enumerate() {
            let p = idx as usize * 4;
            out[i * 4..i * 4 + 4].copy_from_slice(&pal[p..p + 4]);
        }
        return Ok(out);
    }

    // D3D9 FourCC compression (`DXT1`, `DXT3`, `DXT5`) or D3D8 compression byte (1, 3, 5)
    let is_dxt1 = (platform_id == 9 && d3d_or_alpha == u32::from_le_bytes(*b"DXT1"))
        || (platform_id == 8 && flags_or_comp == 1);
    let is_dxt3 = (platform_id == 9 && d3d_or_alpha == u32::from_le_bytes(*b"DXT3"))
        || (platform_id == 8 && flags_or_comp == 3);
    let is_dxt5 = (platform_id == 9 && d3d_or_alpha == u32::from_le_bytes(*b"DXT5"))
        || (platform_id == 8 && flags_or_comp == 5);

    if is_dxt1 {
        return Ok(decode_dxt1(data, width, height));
    }
    if is_dxt3 {
        return Ok(decode_dxt3(data, width, height));
    }
    if is_dxt5 {
        return Ok(decode_dxt5(data, width, height));
    }

    let pixel_count = (width * height) as usize;
    let mut out = vec![255u8; pixel_count * 4];
    let fmt_bits = raster_format & 0x0F00;

    match depth {
        32 => {
            let force_opaque = fmt_bits == 0x0600 || (platform_id == 9 && d3d_or_alpha == 22);
            for (i, px) in data.as_chunks::<4>().0.iter().take(pixel_count).enumerate() {
                // PC D3D8/D3D9 32-bit rasters store BGRA
                out[i * 4] = px[2];
                out[i * 4 + 1] = px[1];
                out[i * 4 + 2] = px[0];
                out[i * 4 + 3] = if force_opaque { 255 } else { px[3] };
            }
            Ok(out)
        }
        24 => {
            for (i, px) in data.as_chunks::<3>().0.iter().take(pixel_count).enumerate() {
                out[i * 4] = px[2];
                out[i * 4 + 1] = px[1];
                out[i * 4 + 2] = px[0];
                out[i * 4 + 3] = 255;
            }
            Ok(out)
        }
        16 => {
            for (i, px) in data.as_chunks::<2>().0.iter().take(pixel_count).enumerate() {
                let v = u16::from_le_bytes([px[0], px[1]]);
                let (r, g, b, a) = match fmt_bits {
                    0x0100 => (
                        (((v >> 10) & 0x1F) * 255 / 31) as u8,
                        (((v >> 5) & 0x1F) * 255 / 31) as u8,
                        ((v & 0x1F) * 255 / 31) as u8,
                        if (v & 0x8000) != 0 { 255 } else { 0 },
                    ),
                    0x0300 => (
                        (((v >> 8) & 0x0F) * 17) as u8,
                        (((v >> 4) & 0x0F) * 17) as u8,
                        ((v & 0x0F) * 17) as u8,
                        (((v >> 12) & 0x0F) * 17) as u8,
                    ),
                    _ => {
                        let (r, g, b) = unpack_rgb565(v);
                        (r, g, b, 255)
                    }
                };
                out[i * 4..i * 4 + 4].copy_from_slice(&[r, g, b, a]);
            }
            Ok(out)
        }
        _ => Err(RwError::UnsupportedTextureFormat(format!(
            "depth={depth} fmt=0x{raster_format:X} d3d=0x{d3d_or_alpha:X}"
        ))),
    }
}

fn unpack_rgb565(c: u16) -> (u8, u8, u8) {
    let r = (((c >> 11) & 0x1F) * 255 / 31) as u8;
    let g = (((c >> 5) & 0x3F) * 255 / 63) as u8;
    let b = ((c & 0x1F) * 255 / 31) as u8;
    (r, g, b)
}

fn decode_dxt_color_block(block: &[u8], allow_transparent_1bit: bool) -> [[u8; 4]; 16] {
    let c0 = u16::from_le_bytes([block[0], block[1]]);
    let c1 = u16::from_le_bytes([block[2], block[3]]);
    let (r0, g0, b0) = unpack_rgb565(c0);
    let (r1, g1, b1) = unpack_rgb565(c1);

    let palette: [[u8; 4]; 4] = if c0 > c1 || !allow_transparent_1bit {
        [
            [r0, g0, b0, 255],
            [r1, g1, b1, 255],
            [
                ((2 * r0 as u16 + r1 as u16) / 3) as u8,
                ((2 * g0 as u16 + g1 as u16) / 3) as u8,
                ((2 * b0 as u16 + b1 as u16) / 3) as u8,
                255,
            ],
            [
                ((r0 as u16 + 2 * r1 as u16) / 3) as u8,
                ((g0 as u16 + 2 * g1 as u16) / 3) as u8,
                ((b0 as u16 + 2 * b1 as u16) / 3) as u8,
                255,
            ],
        ]
    } else {
        [
            [r0, g0, b0, 255],
            [r1, g1, b1, 255],
            [
                ((r0 as u16 + r1 as u16) / 2) as u8,
                ((g0 as u16 + g1 as u16) / 2) as u8,
                ((b0 as u16 + b1 as u16) / 2) as u8,
                255,
            ],
            [0, 0, 0, 0],
        ]
    };

    let indices = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);
    let mut pixels = [[0u8; 4]; 16];
    for (i, px) in pixels.iter_mut().enumerate() {
        let code = ((indices >> (i * 2)) & 0x3) as usize;
        *px = palette[code];
    }
    pixels
}

fn blit_4x4(out: &mut [u8], width: u32, height: u32, bx: u32, by: u32, pixels: &[[u8; 4]; 16]) {
    for py in 0..4 {
        let y = by * 4 + py;
        if y >= height {
            continue;
        }
        for px in 0..4 {
            let x = bx * 4 + px;
            if x >= width {
                continue;
            }
            let dst = ((y * width + x) * 4) as usize;
            out[dst..dst + 4].copy_from_slice(&pixels[(py * 4 + px) as usize]);
        }
    }
}

pub fn decode_dxt1(data: &[u8], width: u32, height: u32) -> Vec<u8> {
    let mut out = vec![0u8; (width * height * 4) as usize];
    let bw = width.div_ceil(4);
    let bh = height.div_ceil(4);
    for by in 0..bh {
        for bx in 0..bw {
            let off = ((by * bw + bx) * 8) as usize;
            if off + 8 > data.len() {
                break;
            }
            let pixels = decode_dxt_color_block(&data[off..off + 8], true);
            blit_4x4(&mut out, width, height, bx, by, &pixels);
        }
    }
    out
}

pub fn decode_dxt3(data: &[u8], width: u32, height: u32) -> Vec<u8> {
    let mut out = vec![0u8; (width * height * 4) as usize];
    let bw = width.div_ceil(4);
    let bh = height.div_ceil(4);
    for by in 0..bh {
        for bx in 0..bw {
            let off = ((by * bw + bx) * 16) as usize;
            if off + 16 > data.len() {
                break;
            }
            let alpha_bits = u64::from_le_bytes(data[off..off + 8].try_into().unwrap());
            let mut pixels = decode_dxt_color_block(&data[off + 8..off + 16], false);
            for (i, px) in pixels.iter_mut().enumerate() {
                let a4 = ((alpha_bits >> (i * 4)) & 0x0F) as u8;
                px[3] = a4 * 17;
            }
            blit_4x4(&mut out, width, height, bx, by, &pixels);
        }
    }
    out
}

pub fn decode_dxt5(data: &[u8], width: u32, height: u32) -> Vec<u8> {
    let mut out = vec![0u8; (width * height * 4) as usize];
    let bw = width.div_ceil(4);
    let bh = height.div_ceil(4);
    for by in 0..bh {
        for bx in 0..bw {
            let off = ((by * bw + bx) * 16) as usize;
            if off + 16 > data.len() {
                break;
            }
            let a0 = data[off];
            let a1 = data[off + 1];
            let mut lut = [0u8; 8];
            lut[0] = a0;
            lut[1] = a1;
            if a0 > a1 {
                for k in 1..=6 {
                    lut[k + 1] = (((7 - k) as u16 * a0 as u16 + k as u16 * a1 as u16) / 7) as u8;
                }
            } else {
                for k in 1..=4 {
                    lut[k + 1] = (((5 - k) as u16 * a0 as u16 + k as u16 * a1 as u16) / 5) as u8;
                }
                lut[6] = 0;
                lut[7] = 255;
            }
            let mut alpha_idx_bits: u64 = 0;
            for b in 0..6 {
                alpha_idx_bits |= (data[off + 2 + b] as u64) << (b * 8);
            }
            let mut pixels = decode_dxt_color_block(&data[off + 8..off + 16], false);
            for (i, px) in pixels.iter_mut().enumerate() {
                let code = ((alpha_idx_bits >> (i * 3)) & 0x7) as usize;
                px[3] = lut[code];
            }
            blit_4x4(&mut out, width, height, bx, by, &pixels);
        }
    }
    out
}

/// Packs the primary DFF geometry into a zero-JSON little-endian binary buffer (`HM3D`) for Tauri IPC:
/// - `[0..4]`: magic `b"HM3D"`
/// - `[4..8]`: `vertex_count: u32`
/// - `[8..12]`: `index_count: u32`
/// - `[12..16]`: flags (`bit 0 = has_colors`, `bit 1 = has_uvs`, `bit 2 = has_normals`, rest 0)
/// - `[16..32]`: `bounding_sphere: [f32; 4]`
/// - followed by `positions ([f32;3])`, `normals ([f32;3])`, `uvs ([f32;2])`, `colors ([u8;4])`, `indices (u32)`.
pub fn encode_mesh_binary(model: &DffModel) -> Vec<u8> {
    let Some(geom) = model.geometries.first() else {
        let mut empty = Vec::with_capacity(32);
        empty.extend_from_slice(b"HM3D");
        empty.extend_from_slice(&[0u8; 28]);
        return empty;
    };

    let vert_count = geom.positions.len();
    let indices: Vec<u32> = geom
        .submeshes
        .iter()
        .flat_map(|s| s.indices.iter().copied())
        .collect();
    let idx_count = indices.len();

    let flags: u32 = (u32::from(!geom.colors.is_empty()))
        | (u32::from(!geom.uvs.is_empty()) << 1)
        | (u32::from(!geom.normals.is_empty()) << 2);

    let total_bytes = 32 + vert_count * (12 + 12 + 8 + 4) + idx_count * 4;
    let mut buf = Vec::with_capacity(total_bytes);
    buf.extend_from_slice(b"HM3D");
    buf.extend_from_slice(&(vert_count as u32).to_le_bytes());
    buf.extend_from_slice(&(idx_count as u32).to_le_bytes());
    buf.extend_from_slice(&flags.to_le_bytes());
    for f in geom.bounding_sphere {
        buf.extend_from_slice(&f.to_le_bytes());
    }

    for p in &geom.positions {
        for c in p {
            buf.extend_from_slice(&c.to_le_bytes());
        }
    }
    for i in 0..vert_count {
        let n = geom.normals.get(i).copied().unwrap_or([0.0, 0.0, 1.0]);
        for c in n {
            buf.extend_from_slice(&c.to_le_bytes());
        }
    }
    for i in 0..vert_count {
        let uv = geom.uvs.get(i).copied().unwrap_or([0.0, 0.0]);
        buf.extend_from_slice(&uv[0].to_le_bytes());
        buf.extend_from_slice(&uv[1].to_le_bytes());
    }
    for i in 0..vert_count {
        let c = geom.colors.get(i).copied().unwrap_or([255, 255, 255, 255]);
        buf.extend_from_slice(&c);
    }
    for idx in indices {
        buf.extend_from_slice(&idx.to_le_bytes());
    }
    buf
}
