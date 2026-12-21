//! 纯桌面的系统壁纸读取、解码与显示器投影。
use gpu_raw::{DesktopBackground, DesktopTexture, SharedGpuEngine};
use shell_protocol::Rect;
use std::{
    cell::RefCell,
    os::windows::fs::MetadataExt,
    path::PathBuf,
    sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    time::Duration,
};
use windows::{
    core::{w, HSTRING, PCWSTR},
    Win32::{
        Foundation::GENERIC_READ,
        Graphics::{Gdi::{GetSysColor, COLOR_DESKTOP}, Imaging::*},
        Storage::FileSystem::{GetDriveTypeW, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN},
        System::{
            Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED},
            Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ},
            WindowsProgramming::DRIVE_FIXED,
        },
        UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS},
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style { Fill, Fit, Center, Stretch, Span, Tile }

fn style(value: Option<u32>, tile: Option<u32>) -> Style {
    match (value, tile) {
        (_, Some(1)) => Style::Tile,
        (Some(0), _) => Style::Center,
        (Some(2), _) => Style::Stretch,
        (Some(6), _) => Style::Fit,
        (Some(22), _) => Style::Span,
        _ => Style::Fill,
    }
}

// 用物理像素在虚拟桌面上定位，混合 DPI 由各自交换链转换。
fn project(mode: Style, source: (u32, u32), screen: Rect, virtual_screen: Rect) -> [f32; 4] {
    let (w, h) = (source.0.max(1) as f32, source.1.max(1) as f32);
    if mode == Style::Tile {
        return [-(screen.left as f32).rem_euclid(w), -(screen.top as f32).rem_euclid(h), w, h];
    }
    let bounds = if mode == Style::Span { virtual_screen } else { screen };
    let (bw, bh) = (bounds.width() as f32, bounds.height() as f32);
    if mode == Style::Stretch { return [0., 0., bw, bh]; }
    let scale = match mode {
        Style::Center => 1.,
        Style::Fit => (bw / w).min(bh / h),
        _ => (bw / w).max(bh / h),
    };
    let (dw, dh) = (w * scale, h * scale);
    [(bounds.left as f32 - screen.left as f32 + (bw - dw) / 2.).round(),
     (bounds.top as f32 - screen.top as f32 + (bh - dh) / 2.).round(), dw, dh]
}

fn setting(name: PCWSTR) -> Option<u32> {
    let mut buf = [0u16; 16];
    let mut size = std::mem::size_of_val(&buf) as u32;
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, w!("Control Panel\\Desktop"), name, RRF_RT_REG_SZ, None,
            Some(buf.as_mut_ptr().cast()), Some(&mut size)).ok().ok()?;
    }
    String::from_utf16_lossy(&buf).trim_end_matches('\0').trim().parse().ok()
}

#[derive(PartialEq, Eq)]
struct Source { path: PathBuf, length: u64, modified: u64 }

fn source() -> Option<Source> {
    let mut path = vec![0u16; 32768];
    unsafe {
        let configured = SystemParametersInfoW(SPI_GETDESKWALLPAPER, path.len() as u32,
            Some(path.as_mut_ptr().cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        if configured.is_err() || path[0] == 0 {
            let mut size = (path.len() * 2) as u32;
            RegGetValueW(HKEY_CURRENT_USER, w!("Control Panel\\Desktop"), w!("WallPaper"), RRF_RT_REG_SZ,
                None, Some(path.as_mut_ptr().cast()), Some(&mut size)).ok().ok()?;
        }
    }
    path.truncate(path.iter().position(|&v| v == 0)?);
    // 不访问网络盘或主动唤醒云占位文件。
    if path.len() < 4 || path[1] != b':' as u16 || path[2] != b'\\' as u16 { return None; }
    let root = [path[0], path[1], path[2], 0];
    if unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) } != DRIVE_FIXED { return None; }
    use std::os::windows::ffi::OsStringExt;
    let path = PathBuf::from(std::ffi::OsString::from_wide(&path));
    let metadata = std::fs::metadata(&path).ok()?;
    let unavailable = FILE_ATTRIBUTE_OFFLINE.0 | FILE_ATTRIBUTE_RECALL_ON_OPEN.0
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0;
    if !metadata.is_file() || metadata.file_attributes() & unavailable != 0
        || metadata.len() > 128 * 1024 * 1024 { return None; }
    Some(Source { path, length: metadata.len(), modified: metadata.last_write_time() })
}

fn decode_size(w: u32, h: u32) -> Option<(u32, u32)> {
    let count = u64::from(w) * u64::from(h);
    if count == 0 || count > 128_000_000 || w.max(h) > 65535 { return None; }
    let ratio = (10_000_000. / count as f64).sqrt().min(8192. / w.max(h) as f64).min(1.);
    Some(((w as f64 * ratio).max(1.) as u32, (h as f64 * ratio).max(1.) as u32))
}

struct Image { original: (u32, u32), width: u32, height: u32, pixels: Vec<u8> }

fn decode(source: &Source) -> Option<Image> {
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let file = HSTRING::from(source.path.as_os_str());
        let decoder = factory.CreateDecoderFromFilename(&file, None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).ok()?;
        let (width, height) = decode_size(w, h)?;
        let src = if (width, height) == (w, h) {
            WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &frame).ok()?
        } else {
            let scaler = factory.CreateBitmapScaler().ok()?;
            scaler.Initialize(&frame, width, height, WICBitmapInterpolationModeFant).ok()?;
            WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &scaler).ok()?
        };
        let stride = width.checked_mul(4)?;
        let bytes = stride.checked_mul(height)? as usize;
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(bytes).ok()?;
        pixels.resize(bytes, 0);
        src.CopyPixels(std::ptr::null(), stride, &mut pixels).ok()?;
        Some(Image { original: (w, h), width, height, pixels })
    }
}

struct Update { color: u32, mode: Style, image: Option<Image> }

fn watch(tx: SyncSender<Update>, request: Receiver<()>) {
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let mut previous = None;
    let mut retry = false;
    loop {
        let color = unsafe { GetSysColor(COLOR_DESKTOP) };
        let mode = style(setting(w!("WallpaperStyle")), setting(w!("TileWallpaper")));
        let key = (color, mode, source());
        if previous.as_ref() != Some(&key) {
            let image = if com { key.2.as_ref().and_then(decode) } else { None };
            let failed = key.2.is_some() && image.is_none();
            tracing::debug!(?mode, has_image = image.is_some(), failed, "pure desktop background");
            if tx.send(Update { color, mode, image }).is_err() { break; }
            // 文件替换时可能暂时被占用，下次巡检补试一次。
            if failed && !retry {
                retry = true;
                previous = None;
            } else {
                previous = Some(key);
                retry = false;
            }
        }
        match request.recv_timeout(Duration::from_secs(10)) {
            Ok(()) => previous = None,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    if com { unsafe { CoUninitialize(); } }
}

struct Session {
    request: SyncSender<()>,
    updates: Receiver<Update>,
    generation: u64,
    layout: Vec<(usize, Rect)>,
    dirty: bool,
    frame: Frame,
}

#[derive(Clone)]
pub struct Frame {
    pub refresh: bool,
    color: u32,
    mode: Style,
    original: (u32, u32),
    texture: Option<DesktopTexture>,
    virtual_screen: Rect,
}

impl Frame {
    pub fn for_monitor(&self, screen: Rect) -> DesktopBackground {
        DesktopBackground {
            color_ref: self.color,
            texture: self.texture.clone(),
            rect_px: project(self.mode, self.original, screen, self.virtual_screen),
            tile: self.mode == Style::Tile,
        }
    }
}

thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
}

pub fn start(pure: bool, gpu: &SharedGpuEngine) {
    if !pure {
        SESSION.with_borrow_mut(|session| *session = None);
        return;
    }
    let (tx, updates) = mpsc::sync_channel(1);
    let (request, rx) = mpsc::sync_channel(1);
    let frame = Frame { refresh: true, color: unsafe { GetSysColor(COLOR_DESKTOP) },
        mode: Style::Fill, original: (1, 1), texture: None, virtual_screen: Rect::default() };
    SESSION.with_borrow_mut(|data| *data = Some(Session {
        request, updates, generation: gpu.device_generation(), layout: Vec::new(), dirty: true, frame,
    }));
    if std::thread::Builder::new().name("luma-wallpaper".into()).spawn(move || watch(tx, rx)).is_err() {
        tracing::warn!("pure desktop background worker unavailable");
    }
}

impl Session {
    fn check_device(&mut self, gpu: &SharedGpuEngine) {
        if self.generation != gpu.device_generation() {
            self.generation = gpu.device_generation();
            self.frame.texture = None;
            self.dirty = true;
            let _ = self.request.try_send(());
        }
    }
}

pub fn poll(gpu: &SharedGpuEngine) -> bool {
    SESSION.with_borrow_mut(|data| {
        let Some(session) = data else { return false; };
        session.check_device(gpu);
        if let Ok(update) = session.updates.try_recv() {
            let frame = &mut session.frame;
            frame.color = update.color;
            frame.mode = update.mode;
            frame.texture = update.image.and_then(|image| {
                frame.original = image.original;
                let texture = gpu.desktop_texture(image.width, image.height, &image.pixels);
                tracing::debug!(width=image.width, height=image.height, uploaded=texture.is_some(), "pure desktop texture");
                texture
            });
            session.dirty = true;
        }
        session.dirty
    })
}

pub fn frame(gpu: &SharedGpuEngine, screens: impl Iterator<Item = (usize, Rect)> + Clone) -> Option<Frame> {
    SESSION.with_borrow_mut(|data| {
        let session = data.as_mut()?;
        session.check_device(gpu);
        if !screens.clone().eq(session.layout.iter().copied()) {
            session.layout = screens.collect();
            session.frame.virtual_screen = session.layout.iter().map(|v| v.1).reduce(|a, b| Rect {
                left: a.left.min(b.left), top: a.top.min(b.top),
                right: a.right.max(b.right), bottom: a.bottom.max(b.bottom),
            }).unwrap_or_default();
            session.dirty = true;
        }
        session.frame.refresh = std::mem::take(&mut session.dirty);
        Some(session.frame.clone())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect { left: 0, top: 0, right: 1920, bottom: 1080 };

    #[test]
    fn desktop_wallpaper_styles_match_their_geometry() {
        let size = (960, 720);
        let position = |n| project(style(Some(n), Some(0)), size, SCREEN, SCREEN);
        assert_eq!(position(0), [480., 180., 960., 720.]);
        assert_eq!(position(2), [0., 0., 1920., 1080.]);
        assert_eq!(position(6), [240., 0., 1440., 1080.]);
        assert_eq!(position(10), [0., -180., 1920., 1440.]);
        assert_eq!(style(Some(0), Some(1)), Style::Tile);
        assert_eq!(style(None, None), Style::Fill);
    }

    #[test]
    fn desktop_wallpaper_span_and_tile_share_an_origin_across_negative_monitors() {
        let left = Rect { left: -1920, top: 0, right: 0, bottom: 1080 };
        let full = Rect { left: -1920, ..SCREEN };
        let mode = style(Some(22), Some(0));
        assert_eq!(mode, Style::Span);
        assert_eq!(project(mode, (3840, 1080), left, full), [0., 0., 3840., 1080.]);
        assert_eq!(project(mode, (3840, 1080), SCREEN, full), [-1920., 0., 3840., 1080.]);
        assert_eq!(project(Style::Tile, (256, 128), left, full), [-128., 0., 256., 128.]);
    }

    #[test]
    fn desktop_wallpaper_bounded_decode_keeps_native_and_caps_large_photos() {
        assert_eq!(decode_size(3840, 2160), Some((3840, 2160)));
        for (w, h) in [(7680, 4320), (24000, 3100), (1, 50000)] {
            let (x, y) = decode_size(w, h).unwrap();
            assert!(x > 0 && y > 0 && x <= 8192 && y <= 8192 && x * y <= 10_000_000);
            assert!(x <= w && y <= h);
        }
        assert_eq!(decode_size(0, 300), None);
        assert_eq!(decode_size(1, u32::MAX), None);
        assert_eq!(decode_size(64000, 64000), None);
    }

    #[test]
    fn desktop_wallpaper_solid_color_does_not_require_a_texture() {
        let frame = Frame { refresh: true, color: 0x782310, mode: Style::Fit,
            original: (1, 1), texture: None, virtual_screen: SCREEN };
        let bg = frame.for_monitor(SCREEN);
        assert_eq!(bg.color_ref, 0x782310);
        assert!(bg.texture.is_none());
        assert!(!bg.tile);
        assert!(SESSION.with_borrow(|session| session.is_none()));
    }
}
