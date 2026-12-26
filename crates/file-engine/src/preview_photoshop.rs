//! Photoshop 只读合并画面。跳过图层区，按扫描线降采样，不展开图层。
use super::{Error, Preview, encode_rgba, raster_preview};
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

fn take<const N: usize>(r: &mut impl Read) -> Result<[u8; N], Error> {
    let mut b = [0; N];
    r.read_exact(&mut b).map_err(|_| Error::InvalidRecord)?;
    Ok(b)
}
fn short(r: &mut impl Read) -> Result<u16, Error> {
    Ok(u16::from_be_bytes(take(r)?))
}
fn length(r: &mut impl Read, large: bool) -> Result<u64, Error> {
    if large {
        Ok(u64::from_be_bytes(take(r)?))
    } else {
        Ok(u32::from_be_bytes(take(r)?) as u64)
    }
}
fn check(cancel: &AtomicBool) -> Result<(), Error> {
    if cancel.load(Relaxed) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}
fn end(r: &mut impl Seek, n: u64, limit: u64) -> Result<u64, Error> {
    r.stream_position()?
        .checked_add(n)
        .filter(|v| *v <= limit)
        .ok_or(Error::InvalidRecord)
}
#[derive(Default)]
struct Resources {
    thumbnail: Option<(u64, usize, bool)>,
    missing: bool,
}
fn resources(
    r: &mut (impl Read + Seek),
    limit: u64,
    cancel: &AtomicBool,
) -> Result<Resources, Error> {
    let mut out = Resources::default();
    for _ in 0..8192 {
        check(cancel)?;
        if r.stream_position()? == limit {
            return Ok(out);
        }
        if take::<4>(r)? != *b"8BIM" {
            return Err(Error::InvalidRecord);
        }
        let id = short(r)?;
        let name = take::<1>(r)?[0] as i64;
        r.seek(SeekFrom::Current(name + (name + 1) % 2))?;
        let n = length(r, false)?;
        let next = end(r, n + n % 2, limit)?;
        if id == 1057 && n >= 5 {
            out.missing = take::<5>(r)?[4] == 0;
        } else if matches!(id, 1033 | 1036) && (29..=4194304).contains(&n) && length(r, false)? == 1
        {
            out.thumbnail = Some((next - n % 2 - n + 28, n as usize - 28, id == 1033));
        }
        r.seek(SeekFrom::Start(next))?;
    }
    Err(Error::PreviewTooLarge)
}

pub(super) fn preview(
    mut r: impl Read + Seek,
    edge: u32,
    cancel: &AtomicBool,
) -> Result<Preview, Error> {
    check(cancel)?;
    let size = r.seek(SeekFrom::End(0))?;
    r.rewind()?;
    if take::<4>(&mut r)? != *b"8BPS" {
        return Err(Error::InvalidRecord);
    }
    let large = match short(&mut r)? {
        1 => false,
        2 => true,
        _ => return Err(Error::InvalidRecord),
    };
    if take::<6>(&mut r)? != [0; 6] {
        return Err(Error::InvalidRecord);
    }
    let channels = short(&mut r)? as usize;
    let h = length(&mut r, false)? as usize;
    let w = length(&mut r, false)? as usize;
    let depth = short(&mut r)?;
    let mode = short(&mut r)?;
    if !(1..=56).contains(&channels)
        || w.min(h) == 0
        || w.max(h) > if large { 300000 } else { 30000 }
    {
        return Err(Error::InvalidRecord);
    }
    let n = length(&mut r, false)?;
    let pos = end(&mut r, n, size)?;
    r.seek(SeekFrom::Start(pos))?;
    let n = length(&mut r, false)?;
    let pos = end(&mut r, n, size)?;
    let info = resources(&mut r, pos, cancel)?;
    let result = (|| {
        if info.missing {
            return Err(Error::PreviewUnavailable);
        }
        let n = length(&mut r, large)?;
        let pos = end(&mut r, n, size)?;
        let alpha = if n >= if large { 10 } else { 6 } {
            let layers = length(&mut r, large)?;
            layers >= 2 && layers <= n - if large { 8 } else { 4 } && (short(&mut r)? as i16) < 0
        } else {
            false
        };
        r.seek(SeekFrom::Start(pos))?;
        let compression = short(&mut r)?;
        tracing::debug!(large, w, h, depth, mode, compression, "Photoshop composite");
        let colors = match mode {
            1 => 1,
            3 => 3,
            4 => 4,
            _ => return Err(Error::PreviewUnavailable),
        };
        let planes = colors + usize::from(alpha);
        if channels < planes || !matches!(depth, 8 | 16) {
            return Err(Error::PreviewUnavailable);
        }
        let stride = depth as usize / 8;
        if (w as u64) * h as u64 * channels as u64 * stride as u64 > 384 * 1024 * 1024
            || h * channels > 2_000_000
        {
            return Err(Error::PreviewTooLarge);
        }
        let mut counts = vec![];
        if compression == 1 {
            counts.resize(channels * h * if large { 4 } else { 2 }, 0);
            r.read_exact(&mut counts)
                .map_err(|_| Error::InvalidRecord)?;
        }
        if compression > 3 {
            return Err(Error::PreviewUnavailable);
        }
        let mut stream: Box<dyn Read + '_> = if compression >= 2 {
            Box::new(flate2::read::ZlibDecoder::new(
                (&mut r).take(384 * 1024 * 1024),
            ))
        } else {
            Box::new(&mut r)
        };
        let scaled = |v: usize| ((v * edge as usize + w.max(h) / 2) / w.max(h)).clamp(1, v);
        let (tw, th) = (scaled(w), scaled(h));
        let mut rgba = vec![255; tw * th * 4];
        let mut row = vec![0; w * stride];
        let mut pack = vec![];
        for plane in 0..planes {
            let mut sums = vec![0u64; tw];
            let mut dest_y = 0;
            let mut first = 0;
            for y in 0..h {
                check(cancel)?;
                if compression == 1 {
                    let index = plane * h + y;
                    let unit = if large { 4 } else { 2 };
                    let mut record = &counts[index * unit..];
                    let len = if large {
                        length(&mut record, false)? as usize
                    } else {
                        short(&mut record)? as usize
                    };
                    if len > row.len() * 2 + 1024 {
                        return Err(Error::InvalidRecord);
                    }
                    pack.resize(len, 0);
                    stream
                        .read_exact(&mut pack)
                        .map_err(|_| Error::InvalidRecord)?;
                    unpack(&pack, &mut row)?;
                } else {
                    stream
                        .read_exact(&mut row)
                        .map_err(|_| Error::InvalidRecord)?;
                    if compression == 3 {
                        if stride == 1 {
                            for i in 1..row.len() {
                                row[i] = row[i].wrapping_add(row[i - 1]);
                            }
                        } else {
                            let mut prev = 0u16;
                            for b in row.chunks_exact_mut(2) {
                                prev = prev.wrapping_add(u16::from_be_bytes([b[0], b[1]]));
                                b.copy_from_slice(&prev.to_be_bytes());
                            }
                        }
                    }
                }
                for (x, sum) in sums.iter_mut().enumerate() {
                    let left = x * w / tw;
                    let right = (x + 1) * w / tw;
                    *sum += row[left * stride..right * stride]
                        .iter()
                        .step_by(stride)
                        .map(|v| u64::from(*v))
                        .sum::<u64>();
                }
                if y + 1 == (dest_y + 1) * h / th {
                    for (x, sum) in sums.iter_mut().enumerate() {
                        let samples = (((x + 1) * w / tw - x * w / tw) * (y + 1 - first)) as u64;
                        let value = ((*sum + samples / 2) / samples) as u8;
                        *sum = 0;
                        let i = (dest_y * tw + x) * 4;
                        let px = &mut rgba[i..i + 4];
                        match (colors, plane) {
                            (1, 0) => px[..3].fill(value),
                            (4, 3) => {
                                for c in &mut px[..3] {
                                    *c = ((u16::from(*c) * u16::from(value) + 127) / 255) as u8;
                                }
                            }
                            (_, p) if p == colors => px[3] = value,
                            _ => px[plane] = value,
                        }
                    }
                    first = y + 1;
                    dest_y += 1;
                }
            }
        }
        check(cancel)?;
        encode_rgba(&rgba, tw as u32, th as u32)
    })();
    check(cancel)?;
    match result {
        Ok(image) => Ok(image),
        Err(Error::Cancelled) => Err(Error::Cancelled),
        Err(e) => {
            let Some((offset, n, bgr)) = info.thumbnail else {
                return Err(e);
            };
            tracing::debug!(bgr, "Photoshop embedded thumbnail");
            r.seek(SeekFrom::Start(offset))?;
            let mut jpg = vec![0; n];
            r.read_exact(&mut jpg)?;
            let mut image = raster_preview(&jpg, "jpg", edge)?;
            if bgr
                && let Preview::Png {
                    bytes,
                    width,
                    height,
                    ..
                } = &image
            {
                let mut buffer = image::load_from_memory(bytes)
                    .map_err(|_| Error::InvalidRecord)?
                    .into_rgba8();
                for px in buffer.pixels_mut() {
                    px.0.swap(0, 2);
                }
                image = encode_rgba(&buffer, *width, *height)?;
            }
            if let Preview::Png {
                embedded_thumbnail, ..
            } = &mut image
            {
                *embedded_thumbnail = true;
            }
            check(cancel)?;
            Ok(image)
        }
    }
}

fn unpack(mut bytes: &[u8], mut out: &mut [u8]) -> Result<(), Error> {
    while let Some((&n, rest)) = bytes.split_first() {
        bytes = rest;
        if n == 128 {
            continue;
        }
        let len = if n < 128 {
            n as usize + 1
        } else {
            257 - n as usize
        };
        let (chunk, tail) = out.split_at_mut_checked(len).ok_or(Error::InvalidRecord)?;
        if n < 128 {
            let (src, rest) = bytes.split_at_checked(len).ok_or(Error::InvalidRecord)?;
            chunk.copy_from_slice(src);
            bytes = rest;
        } else {
            let (&v, rest) = bytes.split_first().ok_or(Error::InvalidRecord)?;
            chunk.fill(v);
            bytes = rest;
        }
        out = tail;
    }
    if out.is_empty() {
        Ok(())
    } else {
        Err(Error::InvalidRecord)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    fn header(mode: u16, channels: u16, depth: u16) -> Vec<u8> {
        let mut v = b"8BPS\0\x01\0\0\0\0\0\0".to_vec();
        v.extend(channels.to_be_bytes());
        v.extend(1u32.to_be_bytes());
        v.extend(2u32.to_be_bytes());
        v.extend(depth.to_be_bytes());
        v.extend(mode.to_be_bytes());
        v.extend([0; 12]);
        v
    }
    fn decode(v: Vec<u8>, edge: u32) -> Vec<u8> {
        let Preview::Png {
            bytes,
            embedded_thumbnail: false,
            ..
        } = preview(Cursor::new(v), edge, &AtomicBool::new(false)).unwrap()
        else {
            panic!()
        };
        image::load_from_memory(&bytes)
            .unwrap()
            .into_rgba8()
            .into_raw()
    }
    #[test]
    fn rgb_and_area_average() {
        let mut v = header(3, 3, 8);
        v.extend([0, 0, 255, 0, 0, 255, 10, 90]);
        assert_eq!(decode(v.clone(), 2), [255, 0, 10, 255, 0, 255, 90, 255]);
        assert_eq!(decode(v, 1), [128, 128, 50, 255]);
    }
    #[test]
    fn extra_channels_need_merged_transparency_flag() {
        let mut v = header(3, 4, 8);
        let data = [0, 0, 0, 0, 1, 1, 2, 2, 50, 70];
        let mut no_alpha = v.clone();
        no_alpha.extend(data);
        assert_eq!(decode(no_alpha, 2)[3], 255);
        v[37] = 6;
        v.extend([0, 0, 0, 2, 255, 255]);
        v.extend(data);
        assert_eq!(decode(v, 2), [0, 1, 2, 50, 0, 1, 2, 70]);
    }
    #[test]
    fn psb_rle_and_cmyk() {
        let mut v = header(4, 4, 8);
        v[5] = 2;
        v.extend([0, 0, 0, 0, 0, 1]);
        for _ in 0..4 {
            v.extend(2u32.to_be_bytes());
        }
        v.extend([255, 255, 255, 0, 255, 128, 255, 128]);
        assert_eq!(decode(v, 1), [128, 0, 64, 255]);
    }
    #[test]
    fn zip_prediction_16bit_grayscale() {
        for (compression, data) in [(3, [0x80, 0, 0xff, 0]), (2, [0x80, 0, 0x7f, 0])] {
            let mut v = header(1, 1, 16);
            v.extend([0, compression]);
            let mut encoder = flate2::write::ZlibEncoder::new(v, flate2::Compression::default());
            encoder.write_all(&data).unwrap();
            assert_eq!(
                decode(encoder.finish().unwrap(), 2),
                [128, 128, 128, 255, 127, 127, 127, 255]
            );
        }
    }
    #[test]
    fn broken_rows_bounds_and_cancellation() {
        let mut row = [0; 4];
        unpack(&[128, 1, 24, 25, 255, 28], &mut row).unwrap();
        assert_eq!(row, [24, 25, 28, 28]);
        for bytes in [&[254u8, 1][..], &[2, 1], &[240, 2], &[253, 2, 3]] {
            assert!(unpack(bytes, &mut row).is_err());
        }
        let mut v = header(3, 3, 8);
        v[34..].fill(255);
        assert!(matches!(
            preview(Cursor::new(&v), 8, &AtomicBool::new(false)),
            Err(Error::InvalidRecord)
        ));
        assert!(matches!(
            preview(Cursor::new(&v), 8, &AtomicBool::new(true)),
            Err(Error::Cancelled)
        ));
    }
    #[test]
    fn missing_composite_uses_marked_thumbnail() {
        let mut jpg = vec![];
        image::codecs::jpeg::JpegEncoder::new(&mut jpg)
            .encode(&[240, 0, 0], 1, 1, image::ExtendedColorType::Rgb8)
            .unwrap();
        let mut resources = b"8BIM\x04\x21\0\0\0\0\0\x05\0\0\0\x01\0\0".to_vec();
        resources.extend(b"8BIM\x04\x0c\0\0");
        resources.extend(((28 + jpg.len()) as u32).to_be_bytes());
        resources.extend(1u32.to_be_bytes());
        resources.extend([0; 24]);
        resources.extend(jpg);
        if resources.len() % 2 == 1 {
            resources.push(0);
        }
        let mut v = header(3, 3, 8);
        v.truncate(30);
        v.extend((resources.len() as u32).to_be_bytes());
        v.extend(resources);
        v.extend([0; 12]);
        assert!(matches!(
            preview(Cursor::new(v), 8, &AtomicBool::new(false)),
            Ok(Preview::Png {
                embedded_thumbnail: true,
                width: 1,
                ..
            })
        ));
    }
}
