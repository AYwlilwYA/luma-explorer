//! 以隔离进程获取系统预览处理程序的一帧静态画面。
use crate::state::PreviewContentUi;
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::{
    ffi::{OsStrExt, OsStringExt},
    fs::{MetadataExt, OpenOptionsExt},
    io::AsRawHandle, process::CommandExt,
};
use std::path::{Component, Path, PathBuf, Prefix};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, HANDLE, HWND, RECT},
    Graphics::Gdi::*,
    Storage::FileSystem::*,
    System::{Com::*, Ole::IObjectWithSite, Pipes::PeekNamedPipe, Registry::*, Threading::CREATE_NO_WINDOW},
    UI::{
        Shell::{ASSOCF_INIT_IGNOREUNKNOWN, ASSOCSTR_SHELLEXTENSION, AssocQueryStringW,
            IPreviewHandler, IPreviewHandlerFrame, IPreviewHandlerFrame_Impl, PREVIEWHANDLERFRAMEINFO,
            PropertiesSystem::IInitializeWithStream, SHCreateMemStream},
        WindowsAndMessaging::*,
    },
};
use windows::core::{BOOL, GUID, HSTRING, Interface, PCWSTR, PWSTR, w};

const FLAG: &str = "--registered-preview-frame";
const WIDTH: u32 = 960;
const HEIGHT: u32 = 1240;
const MAX_PNG: usize = (WIDTH * HEIGHT * 4) as usize + 64 * 1024;
const MAX_PATH_BYTES: usize = 2048;
const LIMIT: Duration = Duration::from_millis(4500);

#[derive(Default)]
struct Slot {
    token: u64,
    current: Option<(u64, PathBuf)>,
}

pub struct Controller {
    slot: Arc<Mutex<Slot>>,
    wake: mpsc::SyncSender<()>,
}

impl Controller {
    pub fn new(emit: impl Fn(u64, PreviewContentUi) + Send + 'static) -> Self {
        let slot = Arc::new(Mutex::new(Slot::default()));
        let jobs = slot.clone();
        let (wake, rx) = mpsc::sync_channel(1);
        let _ = thread::Builder::new().name("files-preview-frame".into()).spawn(move || {
            while rx.recv().is_ok() {
                let (token, job) = {
                    let Ok(job) = jobs.lock() else { return; };
                    (job.token, job.current.clone())
                };
                let Some((generation, path)) = job else { continue; };
                let current = || jobs.lock().is_ok_and(|s| s.token == token);
                thread::sleep(Duration::from_millis(180));
                if !current() { continue; }
                let start = Instant::now();
                let result = request_frame(&path, current);
                tracing::debug!(status = result.as_ref().err().copied().unwrap_or("frame"),
                    elapsed_ms = start.elapsed().as_millis() as u64, "registered preview");
                if let Ok(png_bytes) = result && current() {
                    emit(generation, PreviewContentUi::Image {
                        width: WIDTH, height: HEIGHT, png_bytes, embedded_thumbnail: false, pdf_page: 0, pdf_page_count: None,
                    });
                }
            }
        });
        Self { slot, wake }
    }

    pub fn request(&self, generation: u64, path: &Path) {
        if !candidate(path) { return; }
        if let Ok(mut slot) = self.slot.lock() {
            if slot.current.as_ref().is_some_and(|(g, p)| *g == generation && p == path) {
                return;
            }
            slot.token = slot.token.wrapping_add(1);
            slot.current = Some((generation, path.to_owned()));
            let _ = self.wake.try_send(());
        }
    }

    pub fn cancel(&self) {
        if let Ok(mut slot) = self.slot.lock() {
            slot.token = slot.token.wrapping_add(1);
            slot.current = None;
        }
    }
}

impl Drop for Controller {
    fn drop(&mut self) { self.cancel(); }
}

fn candidate(path: &Path) -> bool {
    let mut components = path.components();
    if !matches!(components.next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
        || !matches!(components.next(), Some(Component::RootDir))
        || components.any(|c| !matches!(c, Component::Normal(name) if !name.to_string_lossy().contains(':')))
    {
        return false;
    }
    path.extension().and_then(|e| e.to_str())
        .is_some_and(|e| file_engine::preview::registered_document_format(&e.to_ascii_lowercase()))
}

fn valid_png(bytes: &[u8]) -> bool {
    (32..=MAX_PNG).contains(&bytes.len())
        && bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
        && bytes[16..20] == WIDTH.to_be_bytes() && bytes[20..24] == HEIGHT.to_be_bytes()
        && bytes.ends_with(b"IEND\xaeB\x60\x82")
}

fn request_frame(path: &Path, current: impl Fn() -> bool) -> Result<Vec<u8>, &'static str> {
    let request: Vec<u8> = path.as_os_str().encode_wide().flat_map(u16::to_le_bytes).collect();
    if request.len() > MAX_PATH_BYTES { return Err("path-limit"); }
    let mut child = Command::new(std::env::current_exe().map_err(|_| "executable")?)
        .arg(FLAG).creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|_| "spawn")?;
    let start = Instant::now();
    let result = (|| {
        child.stdin.take().ok_or("input")?.write_all(&request).map_err(|_| "input")?;
        let mut pipe = child.stdout.take().ok_or("output")?;
        let mut output = Vec::new();
        loop {
            if !current() { return Err("cancel"); }
            if start.elapsed() >= LIMIT { return Err("timeout"); }
            let mut ready = 0;
            let _ = unsafe { PeekNamedPipe(HANDLE(pipe.as_raw_handle()), None, 0, None, Some(&mut ready), None) };
            if ready > 0 {
                let old = output.len();
                if ready as usize > MAX_PNG - old { return Err("limit"); }
                output.resize(old + ready as usize, 0);
                pipe.read_exact(&mut output[old..]).map_err(|_| "read")?;
                continue;
            }
            if let Some(status) = child.try_wait().map_err(|_| "wait")? {
                match status.code() {
                    Some(0) => {
                        let mut pending = 0;
                        let _ = unsafe { PeekNamedPipe(HANDLE(pipe.as_raw_handle()), None, 0, None, Some(&mut pending), None) };
                        if pending > 0 { continue; }
                        return if valid_png(&output) { Ok(output) } else { Err("invalid-frame") };
                    }
                    Some(2) => return Err("source"),
                    Some(3) => return Err("registration"),
                    Some(4) => return Err("stream"),
                    Some(5) => return Err("blank"),
                    _ => return Err("failed"),
                }
            }
            thread::sleep(Duration::from_millis(12));
        }
    })();
    if result.is_err() { let _ = child.kill(); }
    let _ = child.wait();
    result
}

pub fn helper_exit() -> Option<i32> {
    if std::env::args_os().nth(1)? != FLAG { return None; }
    let watchdog = thread::Builder::new().spawn(|| {
        thread::sleep(Duration::from_secs(6));
        std::process::exit(6);
    });
    if watchdog.is_err() { return Some(6); }
    Some(render_input().err().unwrap_or(0))
}

fn render_input() -> Result<(), i32> {
    let mut request = Vec::new();
    std::io::stdin().take(MAX_PATH_BYTES as u64 + 1).read_to_end(&mut request).map_err(|_| 2)?;
    if request.len() > MAX_PATH_BYTES || !request.len().is_multiple_of(2) { return Err(2); }
    let wide: Vec<_> = request.chunks_exact(2).map(|v| u16::from_le_bytes([v[0], v[1]])).collect();
    if wide.contains(&0) { return Err(2); }
    let path = PathBuf::from(OsString::from_wide(&wide));
    if !candidate(&path) { return Err(2); }
    let ext = path.extension().and_then(|e| e.to_str()).ok_or(2)?.to_ascii_lowercase();
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().map_err(|_| 4)?; }
    let result = (|| {
        let clsid = handler_class(&ext).ok_or(3)?;
        let bytes = local_document(&path).ok_or(2)?;
        if !file_engine::preview::registered_document_safe(&bytes, &ext) { return Err(2); }
        let pixels = render(&clsid, &bytes)?;
        let png = file_engine::preview::registered_preview_png(&pixels, WIDTH, HEIGHT).ok_or(5)?;
        std::io::stdout().lock().write_all(&png).map_err(|_| 5)
    })();
    unsafe { CoUninitialize(); }
    result
}

fn local_document(path: &Path) -> Option<Vec<u8>> {
    const DRIVE_FIXED: u32 = 3;
    let denied = (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN).0;
    let mut prefix = PathBuf::new();
    for part in path.components() {
        prefix.push(part.as_os_str());
        if matches!(part, Component::Prefix(_)) { continue; }
        if matches!(part, Component::RootDir) && unsafe { GetDriveTypeW(&HSTRING::from(prefix.as_os_str())) } != DRIVE_FIXED {
            return None;
        }
        if std::fs::symlink_metadata(&prefix).ok()?.file_attributes() & denied != 0 { return None; }
    }
    let file = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0).open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.file_attributes() & denied != 0 || !(1..=32 << 20).contains(&meta.len()) {
        return None;
    }
    let mut resolved = [0u16; 2048];
    let count = unsafe { GetFinalPathNameByHandleW(HANDLE(file.as_raw_handle()), &mut resolved, FILE_NAME_NORMALIZED) } as usize;
    let final_name = String::from_utf16(resolved.get(..count)?).ok()?;
    if !final_name.strip_prefix(r"\\?\")?.eq_ignore_ascii_case(path.to_str()?) { return None; }
    let mut zone = path.as_os_str().to_owned();
    zone.push(":Zone.Identifier");
    if !matches!(File::open(zone), Err(e) if e.kind() == std::io::ErrorKind::NotFound) { return None; }
    let mut bytes = Vec::new();
    file.take(meta.len() + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 == meta.len()).then_some(bytes)
}

fn machine_value(key: &str, name: &str) -> Option<String> {
    let mut value = [0u16; 512];
    let mut bytes = std::mem::size_of_val(&value) as u32;
    unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, &HSTRING::from(key), &HSTRING::from(name),
            RRF_RT_REG_SZ, None, Some(value.as_mut_ptr().cast()), Some(&mut bytes)).ok().ok()?;
    }
    String::from_utf16(value.get(..(bytes as usize / 2).checked_sub(1)?)?).ok()
}

fn absent(root: HKEY, key: &str) -> bool {
    let mut handle = HKEY::default();
    let status = unsafe { RegOpenKeyExW(root, &HSTRING::from(key), None, KEY_READ, &mut handle) };
    if status.is_ok() { unsafe { let _ = RegCloseKey(handle); } }
    status == ERROR_FILE_NOT_FOUND
}

fn handler_class(ext: &str) -> Option<GUID> {
    let mut buf = [0u16; 64];
    let mut size = buf.len() as u32;
    unsafe {
        let status = AssocQueryStringW(ASSOCF_INIT_IGNOREUNKNOWN, ASSOCSTR_SHELLEXTENSION,
            &HSTRING::from(format!(".{ext}")), w!("{8895b1c6-b41f-4c1c-a562-0d564250836f}"),
            Some(PWSTR(buf.as_mut_ptr())), &mut size);
        if status.0 != 0 || size != 39 { return None; }
        let name = String::from_utf16(&buf[..38]).ok()?;
        let clsid = CLSIDFromString(PCWSTR(buf.as_ptr())).ok()?;
        machine_value(r"SOFTWARE\Microsoft\Windows\CurrentVersion\PreviewHandlers", &name)?;
        let class = format!(r"Software\Classes\CLSID\{name}");
        let app = machine_value(&class, "AppID")?.to_ascii_lowercase();
        if !matches!(app.as_str(), "{6d2b5079-2f0b-48dd-ab7f-97cec514d30b}" | "{534a1e02-d58f-44f0-b58b-36cbed287c7c}")
            || !absent(HKEY_CURRENT_USER, &class)
            || !absent(HKEY_CURRENT_USER, &format!(r"Software\Classes\AppID\{app}"))
            || !absent(HKEY_LOCAL_MACHINE, &format!(r"{class}\LocalServer32"))
            || !absent(HKEY_LOCAL_MACHINE, &format!(r"{class}\TreatAs"))
        {
            return None;
        }
        Some(clsid)
    }
}

#[windows::core::implement(IPreviewHandlerFrame)]
struct StaticFrame;

impl IPreviewHandlerFrame_Impl for StaticFrame_Impl {
    fn GetWindowContext(&self) -> windows::core::Result<PREVIEWHANDLERFRAMEINFO> {
        Ok(PREVIEWHANDLERFRAMEINFO::default())
    }

    fn TranslateAccelerator(&self, _: *const MSG) -> windows::core::Result<()> {
        Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

fn render(clsid: &GUID, bytes: &[u8]) -> Result<Vec<u8>, i32> {
    unsafe {
        let host = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("STATIC"), w!(""), WS_POPUP, -30000, -30000, WIDTH as i32, HEIGHT as i32,
            None, None, None, None).map_err(|_| 4)?;
        let result = (|| {
            let mode = CLSCTX_LOCAL_SERVER | CLSCTX_DISABLE_AAA | CLSCTX_NO_CODE_DOWNLOAD;
            let handler: IPreviewHandler = CoCreateInstance(clsid, None, mode).map_err(|_| 4)?;
            let init: IInitializeWithStream = handler.cast().map_err(|_| 4)?;
            let stream = SHCreateMemStream(Some(bytes)).ok_or(4)?;
            let bounds = RECT { left: 0, top: 0, right: WIDTH as i32, bottom: HEIGHT as i32 };
            let frame_site: IPreviewHandlerFrame = StaticFrame.into();
            let site = handler.cast::<IObjectWithSite>().ok();
            if let Some(site) = &site { let _ = site.SetSite(&frame_site); }
            let frame = (|| {
                init.Initialize(&stream, STGM_READ.0).map_err(|_| 4)?;
                handler.SetWindow(host, &bounds).map_err(|_| 4)?;
                handler.DoPreview().map_err(|_| 4)?;
                let _ = handler.SetRect(&bounds);
                wait_for_frame(host).ok_or(5)
            })();
            let _ = handler.Unload();
            if let Some(site) = &site { let _ = site.SetSite(None::<&windows::core::IUnknown>); }
            frame
        })();
        let _ = DestroyWindow(host);
        result
    }
}

fn wait_for_frame(host: HWND) -> Option<Vec<u8>> {
    let start = Instant::now();
    let mut next = Duration::from_millis(240);
    let mut previous = None;
    while start.elapsed() < Duration::from_millis(2400) {
        let mut msg = MSG::default();
        unsafe {
            for _ in 0..64 {
                if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() { break; }
                if msg.message == WM_QUIT { return None; }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if start.elapsed() >= next {
            next = start.elapsed() + Duration::from_millis(140);
            let frame = unsafe { GetWindow(host, GW_CHILD) }.ok().and_then(capture);
            if frame.is_some() && previous == frame { return frame; }
            previous = frame;
        }
        thread::sleep(Duration::from_millis(12));
    }
    None
}

#[link(name = "user32")]
unsafe extern "system" {
    fn PrintWindow(hwnd: HWND, hdc: HDC, flags: u32) -> BOOL;
}

// 只复制处理程序创建的子窗内容，不读取桌面。
fn capture(child: HWND) -> Option<Vec<u8>> {
    unsafe {
        let mut rect = RECT::default();
        GetClientRect(child, &mut rect).ok()?;
        if rect.right < WIDTH as i32 / 2 || rect.bottom < HEIGHT as i32 / 2 { return None; }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: WIDTH as i32, biHeight: -(HEIGHT as i32),
                biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() || bits.is_null() {
            let _ = DeleteObject(bitmap.into());
            if !dc.is_invalid() { let _ = DeleteDC(dc); }
            return None;
        }
        let old = SelectObject(dc, bitmap.into());
        let len = (WIDTH * HEIGHT * 4) as usize;
        let mut result = None;
        if !old.is_invalid() {
            std::ptr::write_bytes(bits.cast::<u8>(), 0xff, len);
            let ok = PrintWindow(child, dc, 0).as_bool();
            let _ = GdiFlush();
            if ok {
                let pixels = std::slice::from_raw_parts(bits.cast::<u8>(), len);
                if has_detail(pixels, WIDTH as usize, HEIGHT as usize) {
                    let mut rgba = pixels.to_owned();
                    for p in rgba.chunks_exact_mut(4) {
                        p.swap(0, 2);
                        p[3] = 255;
                    }
                    result = Some(rgba);
                }
            }
            SelectObject(dc, old);
        }
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bitmap.into());
        result
    }
}

// 忽略窗口边缘，统计有多次明暗交替的行，保留黑白文字。
fn has_detail(pixels: &[u8], w: usize, h: usize) -> bool {
    if w < 32 || h < 32 || pixels.len() != w * h * 4 { return false; }
    let mut lines = 0;
    for row in pixels.chunks_exact(w * 4).skip(h / 20).take(h * 9 / 10) {
        let mut changes = 0;
        let mut last: Option<i32> = None;
        for p in row.chunks_exact(4).skip(w / 16).take(w * 7 / 8) {
            let y = (i32::from(p[0]) + 2 * i32::from(p[1]) + i32::from(p[2])) / 4;
            if last.is_some_and(|v| (y - v).abs() >= 36) {
                changes += 1;
                if changes >= 8 { lines += 1; break; }
            }
            last = Some(y);
        }
        if lines >= 6 { return true; }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registered_preview_only_local_document_paths() {
        assert!(candidate(Path::new(r"C:\docs\报告.DOCX")));
        assert!(candidate(Path::new(r"D:\docs\drawing.vsdx")));
        for path in [r"\\server\share\a.docx", r"\\?\C:\a.docx", r"C:local.docx",
            r"C:\..\a.docx", r"C:\a:b.docx", r"C:\a.docm", r"C:\a.doc", r"C:\a.pdf", r"C:\a.ps1"] {
            assert!(!candidate(Path::new(path)));
        }
    }

    #[test]
    fn registered_preview_keeps_black_text_rejects_blank_chrome() {
        let mut pixels = vec![255; 100 * 100 * 4];
        assert!(!has_detail(&pixels, 100, 100));
        for y in 0..100 {
            for x in [8, 88] {
                let start = (y * 100 + x) * 4;
                pixels[start..start + 3].fill(0);
            }
        }
        assert!(!has_detail(&pixels, 100, 100));
        for y in 20..31 {
            for x in (22..70).step_by(4) {
                let start = (y * 100 + x) * 4;
                pixels[start..start + 3].fill(0);
            }
        }
        assert!(has_detail(&pixels, 100, 100));
        assert!(!has_detail(&pixels[4..], 100, 100));
    }

    #[test]
    fn registered_preview_rejects_partial_or_mismatched_frame() {
        let mut png = file_engine::preview::registered_preview_png(
            &vec![255; (WIDTH * HEIGHT * 4) as usize], WIDTH, HEIGHT).unwrap();
        assert!(valid_png(&png));
        assert!(!valid_png(&png[..png.len() - 1]));
        png[16] ^= 1;
        assert!(!valid_png(&png));
    }
}
