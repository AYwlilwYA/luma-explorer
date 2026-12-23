//! 终端图标唯一几何来源：标题栏徽标与可执行文件多尺寸 ICO 共用同一组归一化笔画。

pub const VIEWBOX: f32 = 22.0;

pub struct Frame {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub radius: f32,
    pub stroke: f32,
}

pub const FRAME: Frame = Frame { x: 1.5, y: 2.5, w: 19.0, h: 17.0, radius: 4.0, stroke: 1.5 };
pub const CHEVRON: &[(f32, f32)] = &[(4.7, 6.8), (9.3, 11.0), (4.7, 15.2)];
pub const UNDERSCORE: &[(f32, f32)] = &[(10.6, 15.0), (15.2, 15.0)];
pub const GLYPH_STROKE: f32 = 1.6;
pub const ICO_SIZES: &[u32] = &[16, 20, 24, 32, 40, 48, 64, 96, 128, 256];

pub const INK: [u8; 4] = [255, 255, 255, 255];
pub const ACCENT: [u8; 4] = [138, 203, 255, 255];
pub const EDGE: [u8; 4] = [8, 14, 22, 210];
pub const EDGE_EXTRA: f32 = 1.1;

#[derive(Clone, Copy)]
struct Point {
    x: f32,
    y: f32,
}

fn inside_rounded_rect(p: Point, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let qx = (p.x - cx).abs() - (w * 0.5 - r);
    let qy = (p.y - cy).abs() - (h * 0.5 - r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    outside + inside - r
}

fn segment_distance(p: Point, a: (f32, f32), b: (f32, f32)) -> f32 {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len2 = dx * dx + dy * dy;
    let t = if len2 > f32::EPSILON {
        (((p.x - a.0) * dx + (p.y - a.1) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let px = a.0 + dx * t - p.x;
    let py = a.1 + dy * t - p.y;
    (px * px + py * py).sqrt()
}

fn polyline_distance(p: Point, pts: &[(f32, f32)]) -> f32 {
    pts.windows(2)
        .map(|seg| segment_distance(p, seg[0], seg[1]))
        .fold(f32::MAX, f32::min)
}

fn premul_over(dst: &mut [f32; 4], src: [u8; 4]) {
    let sa = src[3] as f32 / 255.0;
    let inv = 1.0 - sa;
    for i in 0..3 {
        dst[i] = src[i] as f32 / 255.0 * sa + dst[i] * inv;
    }
    dst[3] = sa + dst[3] * inv;
}

fn hit(d: f32, stroke: f32) -> bool {
    d <= stroke * 0.5
}

fn sample(v: Point, dst: &mut [f32; 4]) {
    let frame_d = inside_rounded_rect(v, FRAME.x, FRAME.y, FRAME.w, FRAME.h, FRAME.radius).abs();
    let chevron_d = polyline_distance(v, CHEVRON);
    let under_d = polyline_distance(v, UNDERSCORE);
    let edge_hit = hit(frame_d, FRAME.stroke + EDGE_EXTRA * 2.0)
        || hit(chevron_d, GLYPH_STROKE + EDGE_EXTRA * 2.0)
        || hit(under_d, GLYPH_STROKE + EDGE_EXTRA * 2.0);
    if edge_hit {
        premul_over(dst, EDGE);
    }
    if hit(frame_d, FRAME.stroke) || hit(chevron_d, GLYPH_STROKE) {
        premul_over(dst, INK);
    }
    if hit(under_d, GLYPH_STROKE) {
        premul_over(dst, ACCENT);
    }
}

/// 透明背景的扁平终端图标，size×size 的直通 RGBA 像素（行优先）。
pub fn rasterize(size: u32) -> Vec<u8> {
    let size = size.max(1) as usize;
    let mut pixels = vec![0u8; size * size * 4];
    let scale = VIEWBOX / size as f32;
    let sub = 4usize;
    let samples = (sub * sub) as f32;
    for y in 0..size {
        for x in 0..size {
            let mut acc = [0f32; 4];
            for sy in 0..sub {
                for sx in 0..sub {
                    let p = Point {
                        x: (x as f32 + (sx as f32 + 0.5) / sub as f32) * scale,
                        y: (y as f32 + (sy as f32 + 0.5) / sub as f32) * scale,
                    };
                    // 每个子采样单独合成后再累加，否则 alpha 会在子采样内饱和成 1。
                    let mut s = [0f32; 4];
                    sample(p, &mut s);
                    for c in 0..4 {
                        acc[c] += s[c];
                    }
                }
            }
            let a = acc[3] / samples;
            let o = (y * size + x) * 4;
            if a > 0.0 {
                for c in 0..3 {
                    pixels[o + c] = ((acc[c] / samples) / a * 255.0).round().clamp(0.0, 255.0) as u8;
                }
                pixels[o + 3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    pixels
}

fn ico_entry(size: u32) -> (u32, Vec<u8>) {
    let pixels = rasterize(size);
    let w = size as usize;
    let mask_row = (w + 31) / 32 * 4;
    let xor_len = w * w * 4;
    let and_len = mask_row * w;
    let mut data = Vec::with_capacity(40 + xor_len + and_len);
    data.extend_from_slice(&40u32.to_le_bytes());
    data.extend_from_slice(&(size as i32).to_le_bytes());
    data.extend_from_slice(&((size as i32) * 2).to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&32u16.to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&((xor_len + and_len) as u32).to_le_bytes());
    data.extend_from_slice(&[0u8; 16]);
    for y in (0..w).rev() {
        for x in 0..w {
            let o = (y * w + x) * 4;
            data.push(pixels[o + 2]);
            data.push(pixels[o + 1]);
            data.push(pixels[o]);
            data.push(pixels[o + 3]);
        }
    }
    let mut mask = vec![0u8; and_len];
    for y in 0..w {
        for x in 0..w {
            let alpha = pixels[((w - 1 - y) * w + x) * 4 + 3];
            if alpha == 0 {
                mask[y * mask_row + x / 8] |= 0x80 >> (x % 8);
            }
        }
    }
    data.extend_from_slice(&mask);
    (data.len() as u32, data)
}

/// 多尺寸 ICO，全部尺寸由同一份几何渲染。
pub fn ico_bytes() -> Vec<u8> {
    let mut images = Vec::with_capacity(ICO_SIZES.len());
    for &size in ICO_SIZES {
        images.push(ico_entry(size));
    }
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (i, (len, _)) in images.iter().enumerate() {
        let size = ICO_SIZES[i];
        out.push(if size >= 256 { 0 } else { size as u8 });
        out.push(if size >= 256 { 0 } else { size as u8 });
        out.push(0);
        out.push(0);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += len;
    }
    for (_, data) in images {
        out.extend_from_slice(&data);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(pixels: &[u8], size: usize, x: usize, y: usize) -> u8 {
        pixels[(y * size + x) * 4 + 3]
    }

    #[test]
    fn transparent_corners_white_frame_and_dark_edge() {
        let pixels = rasterize(64);
        assert_eq!(alpha(&pixels, 64, 0, 0), 0);
        assert_eq!(alpha(&pixels, 64, 63, 63), 0);
        let opaque_white = pixels.chunks_exact(4).filter(|p| p[0] > 230 && p[1] > 230 && p[2] > 230 && p[3] > 200).count();
        let dark_edge = pixels.chunks_exact(4).filter(|p| p[0] < 90 && p[1] < 90 && p[2] < 90 && p[3] > 40).count();
        assert!(opaque_white > 150, "white strokes missing: {opaque_white}");
        assert!(dark_edge > 150, "dark edge missing: {dark_edge}");
        // 没有填充底板：内部中心区域应保持透明。
        assert_eq!(alpha(&pixels, 64, 32, 22), 0);
    }

    #[test]
    fn ico_has_all_sizes_and_valid_directory() {
        let bytes = ico_bytes();
        assert!(bytes.starts_with(&[0, 0, 1, 0]));
        assert_eq!(u16::from_le_bytes([bytes[4], bytes[5]]) as usize, ICO_SIZES.len());
        let mut seen = Vec::new();
        for i in 0..ICO_SIZES.len() {
            let e = 6 + i * 16;
            let size = if bytes[e] == 0 { 256 } else { bytes[e] as u32 };
            seen.push(size);
            let len = u32::from_le_bytes(bytes[e + 8..e + 12].try_into().unwrap()) as usize;
            let off = u32::from_le_bytes(bytes[e + 12..e + 16].try_into().unwrap()) as usize;
            assert!(off + len <= bytes.len());
            assert_eq!(&bytes[off..off + 4], &40u32.to_le_bytes());
        }
        assert_eq!(seen, ICO_SIZES.to_vec());
    }
}
