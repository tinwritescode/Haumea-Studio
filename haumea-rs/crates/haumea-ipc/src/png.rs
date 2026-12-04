use std::fs;
use std::path::Path;

/// Writes an uncompressed valid RGBA8 PNG file (zero external compression crates) so headless
/// captures and asset previews produce real readable PNGs for PIL and MCP Image responses.
pub fn write_rgba_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let stride = (width as usize) * 4;
    let mut scanlines = Vec::with_capacity((stride + 1) * (height as usize));
    for y in 0..(height as usize) {
        scanlines.push(0u8); // filter type 0 (None)
        let row_start = y * stride;
        let row_end = (row_start + stride).min(rgba.len());
        scanlines.extend_from_slice(&rgba[row_start..row_end]);
        if row_end - row_start < stride {
            scanlines.resize(scanlines.len() + (stride - (row_end - row_start)), 0);
        }
    }

    let zlib_stream = zlib_store(&scanlines);

    let mut png = Vec::with_capacity(64 + zlib_stream.len());
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
    write_chunk(&mut png, b"IHDR", &ihdr);
    write_chunk(&mut png, b"IDAT", &zlib_stream);
    write_chunk(&mut png, b"IEND", &[]);

    fs::write(path, png)
}

/// Renders a crisp 2D projected viewport preview (dark grid + placed objects + camera marker).
pub fn render_scene_preview_rgba(
    width: u32,
    height: u32,
    points: &[(f64, f64, [u8; 4])],
    center: (f64, f64),
    span: f64,
) -> Vec<u8> {
    let mut buf = vec![0u8; (width * height * 4) as usize];
    for y in 0..height {
        for x in 0..width {
            let idx = ((y * width + x) * 4) as usize;
            let grid = x % 32 == 0 || y % 32 == 0;
            buf[idx] = if grid { 28 } else { 18 };
            buf[idx + 1] = if grid { 36 } else { 23 };
            buf[idx + 2] = if grid { 48 } else { 32 };
            buf[idx + 3] = 255;
        }
    }

    let half_span = span.max(10.0) * 0.5;
    for &(px, py, color) in points {
        let nx = ((px - center.0) / half_span + 1.0) * 0.5;
        let ny = (1.0 - (py - center.1) / half_span) * 0.5;
        let sx = (nx * width as f64) as i32;
        let sy = (ny * height as f64) as i32;
        for dy in -3..=3 {
            for dx in -3..=3 {
                let x = sx + dx;
                let y = sy + dy;
                if x >= 0 && y >= 0 && (x as u32) < width && (y as u32) < height {
                    let idx = ((y as u32 * width + x as u32) * 4) as usize;
                    buf[idx..idx + 4].copy_from_slice(&color);
                }
            }
        }
    }
    buf
}

fn zlib_store(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + (data.len() / 65535 + 1) * 5 + 6);
    out.push(0x78); // CMF
    out.push(0x01); // FLG (no dict, fastest, 0x7801 % 31 == 0)

    let mut offset = 0usize;
    loop {
        let remaining = data.len() - offset;
        let chunk_len = remaining.min(65535);
        let is_final = offset + chunk_len >= data.len();
        out.push(u8::from(is_final));
        let len_u16 = chunk_len as u16;
        out.extend_from_slice(&len_u16.to_le_bytes());
        out.extend_from_slice(&(!len_u16).to_le_bytes());
        out.extend_from_slice(&data[offset..offset + chunk_len]);
        offset += chunk_len;
        if is_final {
            break;
        }
    }

    let adler = adler32(data);
    out.extend_from_slice(&adler.to_be_bytes());
    out
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + byte as u32) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

fn write_chunk(dst: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    dst.extend_from_slice(&(data.len() as u32).to_be_bytes());
    dst.extend_from_slice(tag);
    dst.extend_from_slice(data);
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in tag.iter().chain(data.iter()) {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = if (crc & 1) != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    dst.extend_from_slice(&(!crc).to_be_bytes());
}
