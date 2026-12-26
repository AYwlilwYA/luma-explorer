//! 在后台预览线程使用系统解码器和相机内嵌 JPEG。
use super::{Error, Preview, encode_rgba, raster_preview, raw_extension};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::Interface;

pub(super) fn supports(ext: &str) -> bool {
    raw_extension(ext) || matches!(ext, "heic" | "heif" | "heics" | "heifs" | "hif" | "avif")
}

pub(super) fn preview(data: &[u8], ext: &str, edge: u32, cancel: &AtomicBool) -> Result<Preview, Error> {
    if cancel.load(Relaxed) { return Err(Error::Cancelled); }
    if raw_extension(ext) {
        for jpg in embedded_images(data) {
            if cancel.load(Relaxed) { return Err(Error::Cancelled); }
            if let Ok(preview) = raster_preview(jpg, "jpg", edge) {
                tracing::debug!(format = ext, source = "camera-jpeg", "decoded embedded preview");
                return Ok(preview);
            }
        }
    }
    let result = wic(data, edge, cancel);
    tracing::debug!(format = ext, source = "wic", decoded = result.is_ok(), "system image preview");
    result
}

fn wic(data: &[u8], edge: u32, cancel: &AtomicBool) -> Result<Preview, Error> {
    decode(data, edge, cancel, None)
}

pub(super) fn tiff_page(data: &[u8], edge: u32, page: u16, cancel: &AtomicBool) -> Result<Preview, Error> {
    match decode(data, edge, cancel, Some(page)) {
        Err(Error::PreviewUnavailable) if page == 0 && !cancel.load(Relaxed) => raster_preview(data, "tiff", edge),
        result => result,
    }
}

fn decode(data: &[u8], edge: u32, cancel: &AtomicBool, page: Option<u16>) -> Result<Preview, Error> {
    if cancel.load(Relaxed) { return Err(Error::Cancelled); }
    let _sta = crate::shell::Sta::enter().map_err(|_| Error::PreviewUnavailable)?;
    let unavailable = |_| Error::PreviewUnavailable;
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
            .map_err(unavailable)?;
        let stream = SHCreateMemStream(Some(data)).ok_or(Error::PreviewUnavailable)?;
        let decoder = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .map_err(unavailable)?;
        if let Some(page) = page {
            if decoder.GetContainerFormat().map_err(unavailable)? != GUID_ContainerFormatTiff {
                return Err(Error::InvalidRecord);
            }
            let count = decoder.GetFrameCount().map_err(unavailable)?;
            if u32::from(page) >= count { return Err(Error::InvalidInput); }
            if count > u32::from(u16::MAX) + 1 { return Err(Error::PreviewTooLarge); }
            // 封面和缩略图可能始终对应第一页，只解码目标帧。
            let frame = decoder.GetFrame(u32::from(page)).map_err(unavailable)?;
            let source = frame.cast().map_err(unavailable)?;
            let mut result = render_source(&factory, &source, edge, cancel)?;
            if let Preview::Png { pdf_page_count, .. } = &mut result {
                *pdf_page_count = (count > 1).then_some(count);
            }
            tracing::debug!(page, count, "TIFF page ready");
            return Ok(result);
        }
        let mut failure = Error::PreviewUnavailable;
        let mut try_source = |source: windows::core::Result<IWICBitmapSource>| {
            let source = source.ok()?;
            match render_source(&factory, &source, edge, cancel) {
                Ok(preview) => Some(Ok(preview)),
                Err(Error::Cancelled) => Some(Err(Error::Cancelled)),
                Err(Error::PreviewTooLarge) => { failure = Error::PreviewTooLarge; None }
                Err(_) => None,
            }
        };
        if let Some(result) = try_source(decoder.GetPreview()) { return result; }
        if let Ok(frame) = decoder.GetFrame(0) {
            if let Some(result) = try_source(frame.cast()) { return result; }
            if let Some(result) = try_source(frame.GetThumbnail()) { return result; }
        }
        if let Some(result) = try_source(decoder.GetThumbnail()) { return result; }
        Err(failure)
    }
}

fn render_source(
    factory: &IWICImagingFactory, source: &IWICBitmapSource, edge: u32, cancel: &AtomicBool,
) -> Result<Preview, Error> {
    if cancel.load(Relaxed) { return Err(Error::Cancelled); }
    let unavailable = |_| Error::PreviewUnavailable;
    let (mut w, mut h) = (0, 0);
    unsafe { source.GetSize(&mut w, &mut h) }.map_err(unavailable)?;
    if w == 0 || h == 0 { return Err(Error::InvalidRecord); }
    if w.max(h) > 16_384 || u64::from(w) * u64::from(h) > 128_000_000 {
        return Err(Error::PreviewTooLarge);
    }
    let scale = (f64::from(edge) / f64::from(w.max(h))).min(1.);
    let width = (f64::from(w) * scale).round().max(1.) as u32;
    let height = (f64::from(h) * scale).round().max(1.) as u32;
    let mut rgba = vec![0; width as usize * height as usize * 4];
    unsafe {
        let scaled = if (w, h) == (width, height) { source.clone() } else {
            let scaler = factory.CreateBitmapScaler().map_err(unavailable)?;
            scaler.Initialize(source, width, height, WICBitmapInterpolationModeFant).map_err(unavailable)?;
            scaler.cast().map_err(unavailable)?
        };
        let converted = WICConvertBitmapSource(&GUID_WICPixelFormat32bppRGBA, &scaled).map_err(unavailable)?;
        converted.CopyPixels(std::ptr::null(), width * 4, &mut rgba).map_err(unavailable)?;
    }
    if cancel.load(Relaxed) { return Err(Error::Cancelled); }
    tracing::debug!(width, height, "scaled image preview");
    encode_rgba(&rgba, width, height)
}

fn embedded_images(data: &[u8]) -> Vec<&[u8]> {
    let little = match data.get(..4) {
        Some(b"II\x2a\x00") => true,
        Some(b"MM\x00\x2a") => false,
        _ => return Vec::new(),
    };
    let read16 = |at: usize| -> Option<usize> {
        let b = data.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(usize::from(if little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) }))
    };
    let read32 = |at: usize| -> Option<usize> {
        let b = data.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some((if little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) }) as usize)
    };
    let mut stack = vec![read32(4).unwrap_or(0)];
    let mut seen = Vec::new();
    let mut images = Vec::new();
    while let Some(offset) = stack.pop() {
        if seen.len() >= 16 { break; }
        if offset < 8 || offset >= data.len() || seen.contains(&offset) { continue; }
        seen.push(offset);
        let Some(n) = read16(offset).filter(|&v| v <= 512) else { continue; };
        let end = offset + 2 + n * 12;
        if end > data.len() { continue; }
        let mut jpeg = [0; 2];
        let mut strip = [0; 2];
        for i in 0..n {
            let at = offset + 2 + i * 12;
            let tag = read16(at).unwrap_or(0);
            let kind = read16(at + 2).unwrap_or(0);
            let count = read32(at + 4).unwrap_or(0);
            let value = read32(at + 8).unwrap_or(0);
            if tag == 0x14a && kind == 4 && count > 1 && count <= 16 && value < data.len() {
                for index in 0..count {
                    if let Some(next) = read32(value + index * 4) { stack.push(next); }
                }
            }
            if count != 1 || !matches!(kind, 3 | 4) { continue; }
            let value = if kind == 3 { read16(at + 8).unwrap_or(0) } else { value };
            match tag {
                0x14a => stack.push(value),
                0x201 => jpeg[0] = value,
                0x202 => jpeg[1] = value,
                0x111 => strip[0] = value,
                0x117 => strip[1] = value,
                _ => {}
            }
        }
        for [pos, len] in [jpeg, strip] {
            if len <= 12 * 1024 * 1024
                && let Some(blob) = data.get(pos..pos.saturating_add(len))
                && blob.starts_with(b"\xff\xd8\xff") && blob.ends_with(b"\xff\xd9")
            {
                images.push(blob);
            }
        }
        if let Some(next) = read32(end) { stack.push(next); }
    }
    images.sort_by_key(|img| std::cmp::Reverse(img.len()));
    images.truncate(3);
    images
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageEncoder;

    #[test]
    fn tiff_decodes_requested_frame_only() {
        // 两个单像素灰度页，各有独立的 IFD 和条带。
        let mut data = vec![73, 73, 42, 0, 8, 0, 0, 0];
        for i in 0..2u32 {
            data.extend(9u16.to_le_bytes());
            for (tag, kind, value) in [(256u16,4u16,1u32),(257,4,1),(258,3,8),(259,3,1),
                (262,3,1),(273,4,236+i),(277,3,1),(278,4,1),(279,4,1)] {
                data.extend(tag.to_le_bytes());
                data.extend(kind.to_le_bytes());
                data.extend(1u32.to_le_bytes());
                data.extend(value.to_le_bytes());
            }
            data.extend((if i == 0 {122u32} else {0}).to_le_bytes());
        }
        data.extend([0, 255]);
        let cancel = AtomicBool::new(false);
        for page in [1, 0] {
            let Preview::Png { bytes, pdf_page_count: Some(2), .. } =
                tiff_page(&data, 128, page, &cancel).unwrap() else { panic!() };
            let frame = image::load_from_memory(&bytes).unwrap().into_rgba8();
            assert_eq!(frame.get_pixel(0, 0)[0], page as u8 * 255);
        }
        assert!(matches!(tiff_page(&data,128,2,&cancel),Err(Error::InvalidInput)));
        cancel.store(true, Relaxed);
        assert!(matches!(tiff_page(&data,128,0,&cancel),Err(Error::Cancelled)));
    }

    #[test]
    fn preview_wic_decodes_png_and_scales_without_upscaling() {
        let mut png = Vec::new();
        let rgba = [38u8, 170, 52, 255].repeat(32);
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&rgba, 8, 4, image::ExtendedColorType::Rgba8).unwrap();
        for (edge, dims) in [(4, (4, 2)), (24, (8, 4))] {
            let result = wic(&png, edge, &AtomicBool::new(false)).unwrap();
            let Preview::Png { width, height, bytes, .. } = result else { panic!() };
            assert_eq!((width, height), dims);
            let decoded = image::load_from_memory(&bytes).unwrap().into_rgba8();
            assert!(decoded.get_pixel(0, 0)[1] > 150);
        }
    }

    #[test]
    fn preview_raw_tiff_jpeg_bounds_cycles_and_cancel() {
        let mut jpg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpg)
            .write_image(&[30u8, 50, 110].repeat(8 * 4), 8, 4, image::ExtendedColorType::Rgb8).unwrap();
        let mut raw = b"II\x2a\x00\x08\x00\x00\x00\x02\x00".to_vec();
        for (tag, value) in [(0x201u16, 38u32), (0x202, jpg.len() as u32)] {
            raw.extend_from_slice(&tag.to_le_bytes());
            raw.extend_from_slice(&[4, 0, 1, 0, 0, 0]);
            raw.extend_from_slice(&value.to_le_bytes());
        }
        raw.extend_from_slice(&8u32.to_le_bytes());
        raw.extend_from_slice(&jpg);
        assert_eq!(embedded_images(&raw), [jpg.as_slice()]);
        assert!(matches!(preview(&raw, "nef", 16, &AtomicBool::new(false)),
            Ok(Preview::Png { width: 8, height: 4, .. })));
        assert!(matches!(preview(&raw, "cr2", 16, &AtomicBool::new(true)), Err(Error::Cancelled)));
        raw[18..22].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(embedded_images(&raw).is_empty());
        for n in 0..38 { assert!(embedded_images(&raw[..n]).is_empty()); }
    }

    #[test]
    fn preview_unavailable_distinguishes_camera_heif_and_pdf() {
        use crate::preview::preview_unavailable_hint as hint;
        assert!(hint(".HEIC").contains("HEIF"));
        assert!(hint("NEF").contains("RAW"));
        assert!(hint(".pdf").contains("pdfium"));
        assert!(hint("xls").contains("Office"));
        assert!(matches!(preview(b"invalid", "heif", 128, &AtomicBool::new(false)), Err(Error::PreviewUnavailable)));
    }
}
