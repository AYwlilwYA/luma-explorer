//! 将冻结帧裁剪后的 BGRA 像素复制或另存为 PNG。
use std::{mem::size_of, ptr};
use windows::{
    Win32::{
        Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND},
        Graphics::Gdi::*,
        System::{
            DataExchange::{
                CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW,
                GetClipboardData, SetClipboardData,
            },
            Memory::{GHND, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
            Ole::{CF_DIB, CF_UNICODETEXT},
        },
        UI::WindowsAndMessaging::*,
    },
    core::w,
};

const MAX_PIXELS: usize = 7680 * 4320;

struct Block(HGLOBAL);
impl Block {
    fn new(bytes: usize) -> Option<Self> {
        unsafe { GlobalAlloc(GHND, bytes) }.ok().map(Self)
    }
    fn publish(self, format: u32) -> bool {
        if unsafe { SetClipboardData(format, Some(HANDLE(self.0.0))) }.is_err() {
            return false;
        }
        std::mem::forget(self);
        true
    }
}
impl Drop for Block {
    fn drop(&mut self) {
        unsafe {
            let _ = GlobalFree(Some(self.0));
        }
    }
}

fn valid(w: i32, h: i32, pixels: &[u8]) -> bool {
    w >= 2
        && h >= 2
        && (w as usize)
            .checked_mul(h as usize)
            .is_some_and(|count| count <= MAX_PIXELS && count * 4 == pixels.len())
}

fn bottom_up(stride: usize, pixels: &[u8], dst: &mut [u8]) {
    for (input, output) in pixels
        .chunks_exact(stride)
        .rev()
        .zip(dst.chunks_exact_mut(stride))
    {
        output.copy_from_slice(input);
    }
}

fn dib(w: i32, h: i32, pixels: &[u8]) -> Option<Block> {
    if !valid(w, h, pixels) {
        return None;
    }
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w,
        biHeight: h,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        biSizeImage: pixels.len() as u32,
        ..Default::default()
    };
    unsafe {
        let block = Block::new(size_of::<BITMAPINFOHEADER>() + pixels.len())?;
        let data = GlobalLock(block.0).cast::<BITMAPINFOHEADER>();
        if data.is_null() {
            return None;
        }
        data.write(header);
        let dst = std::slice::from_raw_parts_mut(data.add(1).cast::<u8>(), pixels.len());
        bottom_up(w as usize * 4, pixels, dst);
        let _ = GlobalUnlock(block.0);
        Some(block)
    }
}

struct Owner(HWND);
impl Drop for Owner {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}
struct Open;
impl Drop for Open {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

fn publish(image: Block) -> Option<()> {
    unsafe {
        // 禁止本次剪贴板数据进入 Windows 历史和云同步。
        let local = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
        if local == 0 {
            return None;
        }
        let marker = Block::new(4)?;
        let owner = Owner(
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                None,
                WINDOW_STYLE::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
            .ok()?,
        );
        for attempt in 0..6 {
            if OpenClipboard(Some(owner.0)).is_ok() {
                let _open = Open;
                EmptyClipboard().ok()?;
                if !marker.publish(local) {
                    return None;
                }
                return image.publish(CF_DIB.0 as u32).then_some(());
            }
            if attempt < 5 {
                std::thread::sleep(std::time::Duration::from_millis(12));
            }
        }
        None
    }
}

fn trace() -> bool {
    std::env::var("LUMA_SNIP_TRACE").as_deref() == Ok("1")
}

pub fn copy_bitmap(w: i32, h: i32, pixels: &[u8]) -> bool {
    let copied = dib(w, h, pixels).and_then(publish).is_some();
    if trace() {
        eprintln!("snip copied={copied}");
    }
    copied
}

use std::{
    ffi::OsString,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::{ERROR_CANCELLED, SYSTEMTIME},
        Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
            IWICImagingFactory, WICBitmapEncoderNoCache,
        },
        Storage::FileSystem::{
            MOVEFILE_WRITE_THROUGH, MoveFileExW, REPLACE_FILE_FLAGS, ReplaceFileW,
        },
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree, CoUninitialize, IStream, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
                StructuredStorage::CreateStreamOnHGlobal,
            },
            SystemInformation::GetLocalTime,
        },
        UI::Shell::{
            Common::COMDLG_FILTERSPEC, FOS_DONTADDTORECENT, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR,
            FOS_NODEREFERENCELINKS, FOS_NOTESTFILECREATE, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST,
            FOS_STRICTFILETYPES, FileSaveDialog, IFileSaveDialog, SIGDN_FILESYSPATH,
            FOLDERID_Pictures, IShellItem, KF_FLAG_DEFAULT, SHCreateItemFromParsingName, SHGetKnownFolderPath,
        },
    },
    core::{HRESULT, HSTRING},
};

fn suggested_name(time: SYSTEMTIME) -> String {
    format!(
        "Luma 截图 {:04}-{:02}-{:02} {:02}-{:02}-{:02}.png",
        time.wYear, time.wMonth, time.wDay, time.wHour, time.wMinute, time.wSecond
    )
}

fn clipboard_text(owner: HWND) -> Option<String> {
    unsafe {
        OpenClipboard(Some(owner)).ok()?;
        let _open = Open;
        let block = HGLOBAL(GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?.0);
        let len = (GlobalSize(block) / 2).min(32768);
        if len == 0 { return None; }
        let text = GlobalLock(block).cast::<u16>();
        if text.is_null() { return None; }
        let words = std::slice::from_raw_parts(text, len);
        let result = words.iter().position(|&v| v == 0)
            .and_then(|end| String::from_utf16(&words[..end]).ok());
        let _ = GlobalUnlock(block);
        result
    }
}

fn pictures() -> Option<PathBuf> {
    unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None).ok()?;
        if raw.is_null() { return None; }
        let folder = PathBuf::from(OsString::from_wide(raw.as_wide()));
        CoTaskMemFree(Some(raw.0.cast()));
        Some(folder)
    }
}

fn choose_png(owner: Option<HWND>, initial: &Path) -> windows::core::Result<Option<PathBuf>> {
    unsafe {
        let dialog: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetTitle(w!("另存为 PNG"))?;
        dialog.SetOptions(
            dialog.GetOptions()?
                | FOS_DONTADDTORECENT
                | FOS_FORCEFILESYSTEM
                | FOS_NOCHANGEDIR
                | FOS_NODEREFERENCELINKS
                | FOS_NOTESTFILECREATE
                | FOS_OVERWRITEPROMPT
                | FOS_PATHMUSTEXIST
                | FOS_STRICTFILETYPES,
        )?;
        dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
            pszName: w!("PNG 图像 (*.png)"),
            pszSpec: w!("*.png"),
        }])?;
        dialog.SetDefaultExtension(w!("png"))?;
        if let Some(folder) = initial.parent().filter(|p| p.is_absolute()) {
            let item: windows::core::Result<IShellItem> =
                SHCreateItemFromParsingName(&HSTRING::from(folder.as_os_str()), None);
            if let Ok(item) = item { let _ = dialog.SetFolder(&item); }
        }
        dialog.SetFileName(&HSTRING::from(initial.file_name().unwrap_or_default()))?;
        match dialog.Show(owner) {
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
            other => other?,
        }
        let raw = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        if raw.is_null() {
            return Err(HRESULT(0x80004005u32 as i32).into());
        }
        let path = PathBuf::from(OsString::from_wide(raw.as_wide()));
        CoTaskMemFree(Some(raw.0.cast()));
        Ok(Some(path))
    }
}

fn browse(owner: HWND, initial: &Path) -> Result<Option<PathBuf>, &'static str> {
    choose_png(Some(owner), initial).map_err(|_| "无法打开系统文件选择器")
}

fn select_png(w: i32, h: i32) -> Result<Option<(PathBuf, bool)>, &'static str> {
    let name = suggested_name(unsafe { GetLocalTime() });
    let initial = pictures().unwrap_or_default().join(name);
    if initial.is_absolute() && initial.to_str().is_some()
        && let Ok(result) = luma_ui::snip_save::choose(&initial, w, h, browse, clipboard_text)
    {
        return Ok(result);
    }
    if trace() { eprintln!("snip save system fallback"); }
    let active = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow() };
    let owner = (!active.0.is_null()).then_some(active);
    let Some(path) = choose_png(owner, &initial).map_err(|_| "无法选择保存路径")? else {
        return Ok(None);
    };
    let replace = path.try_exists().map_err(|_| "无法检查目标文件")?;
    Ok(Some((path, replace)))
}

fn encode_png(w: i32, h: i32, pixels: &[u8]) -> windows::core::Result<IStream> {
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        let mut options = None;
        encoder.CreateNewFrame(&mut frame, &mut options)?;
        let frame = frame.ok_or(HRESULT(0x80004005u32 as i32))?;
        frame.Initialize(options.as_ref())?;
        frame.SetSize(w as u32, h as u32)?;
        let mut fmt = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&mut fmt)?;
        if fmt != GUID_WICPixelFormat32bppBGRA {
            return Err(HRESULT(0x80004005u32 as i32).into());
        }
        frame.WritePixels(h as u32, w as u32 * 4, pixels)?;
        frame.Commit()?;
        encoder.Commit()?;
        drop(frame);
        drop(encoder);
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        Ok(stream)
    }
}

// 先完整写入同目录暂存文件，避免编码或磁盘写入失败时截断已有图片。
fn commit_png(stream: &IStream, path: &Path, replace: bool) -> Result<(), &'static str> {
    use std::io::Write;
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let temp = path.with_file_name(format!(".luma-snip-{}-{seq}.tmp", std::process::id()));
    let mut stat = STATSTG::default();
    unsafe { stream.Stat(&mut stat, STATFLAG_NONAME) }.map_err(|_| "无法读取 PNG 数据")?;
    if stat.cbSize == 0 {
        return Err("PNG 编码结果为空");
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .map_err(|_| "无法创建文件，请检查目录权限")?;
    let result = (|| {
        let mut left = stat.cbSize;
        let mut buffer = [0u8; 65536];
        while left > 0 {
            let chunk = left.min(buffer.len() as u64) as u32;
            let mut read = 0;
            let status = unsafe { stream.Read(buffer.as_mut_ptr().cast(), chunk, Some(&mut read)) };
            if status.is_err() || read != chunk {
                return Err("无法读取 PNG 数据");
            }
            file.write_all(&buffer[..chunk as usize])
                .map_err(|_| "PNG 写入失败，请检查磁盘空间")?;
            left -= chunk as u64;
        }
        file.sync_all().map_err(|_| "图片未能完整写入")?;
        drop(file);
        let from = HSTRING::from(temp.as_os_str());
        let to = HSTRING::from(path.as_os_str());
        unsafe {
            if replace {
                ReplaceFileW(&to, &from, None, REPLACE_FILE_FLAGS(0), None, None)
            } else {
                MoveFileExW(&from, &to, MOVEFILE_WRITE_THROUGH)
            }
        }
        .map_err(|_| "无法保存到该位置，请确认目标没有被占用或更改")
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(temp);
    }
    result
}

fn save_impl(w: i32, h: i32, pixels: &[u8]) -> Result<bool, &'static str> {
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe {
                CoUninitialize();
            }
        }
    }
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
        .ok()
        .map_err(|_| "无法初始化另存为窗口")?;
    let _com = Apartment;
    let Some((path, replace)) = select_png(w, h)? else {
        return Ok(false);
    };
    if !path.is_absolute()
        || !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        || path
            .file_name()
            .is_none_or(|v| v.encode_wide().any(|u| u == b':' as u16))
    {
        return Err("请选择有效的 PNG 文件名");
    }
    let stream = encode_png(w, h, pixels).map_err(|_| "PNG 图像编码失败")?;
    commit_png(&stream, &path, replace)?;
    Ok(true)
}

pub fn save_as_result(w: i32, h: i32, pixels: &[u8]) -> Result<bool, &'static str> {
    if !valid(w, h, pixels) {
        return Err("图像尺寸或数据无效");
    }
    // 编辑器与保存面板在同一 STA 线程内切换焦点。
    let result = save_impl(w, h, pixels);
    if trace() {
        eprintln!(
            "snip save={}",
            match result {
                Ok(true) => "done",
                Ok(false) => "cancel",
                Err(_) => "error",
            }
        );
    }
    result
}

#[allow(dead_code)]
pub fn save_as(w: i32, h: i32, pixels: &[u8]) -> bool {
    save_as_result(w, h, pixels).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_down_editor_pixels_become_bottom_up_clipboard_rows() {
        let pixels = [1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255];
        assert!(valid(2, 2, &pixels));
        let mut dib = [0; 16];
        bottom_up(8, &pixels, &mut dib);
        assert_eq!(dib[..8], pixels[8..]);
        assert_eq!(dib[8..], pixels[..8]);
        assert!(!valid(2, 2, &pixels[..15]));
        assert!(!valid(i32::MAX, i32::MAX, &pixels));
        assert_eq!(save_as_result(0, 0, &[]), Err("图像尺寸或数据无效"));
    }

    #[test]
    fn wic_png_uses_expected_dimensions_in_memory_only() {
        std::thread::spawn(|| unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            let pixels = [0, 0, 255, 255].repeat(6);
            let stream = encode_png(3, 2, &pixels).unwrap();
            let mut header = [0u8; 24];
            let mut count = 0;
            stream
                .Read(header.as_mut_ptr().cast(), 24, Some(&mut count))
                .ok()
                .unwrap();
            drop(stream);
            CoUninitialize();
            assert_eq!(count, 24);
            assert_eq!(&header[..8], b"\x89PNG\r\n\x1a\n");
            assert_eq!(&header[12..16], b"IHDR");
            assert_eq!(&header[16..20], &3u32.to_be_bytes());
            assert_eq!(&header[20..24], &2u32.to_be_bytes());
        })
        .join()
        .unwrap();
    }

    #[test]
    fn save_name_uses_local_date_and_filesystem_safe_time() {
        let time = SYSTEMTIME {
            wYear: 2026,
            wMonth: 1,
            wDay: 3,
            wHour: 4,
            wMinute: 5,
            wSecond: 6,
            ..Default::default()
        };
        assert_eq!(suggested_name(time), "Luma 截图 2026-01-03 04-05-06.png");
    }

}
