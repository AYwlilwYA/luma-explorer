use super::Page;
use crate::sys_backend::InstalledAppEntry;
use luma_ui::LumaCanvas;
use std::{
    collections::HashMap,
    os::windows::ffi::OsStrExt,
    os::windows::fs::MetadataExt,
    path::{Component, Path, PathBuf, Prefix},
    sync::{
        Arc, OnceLock,
        mpsc::{self, Receiver, Sender},
    },
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        Graphics::{
            Direct2D::{
                Common::{D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT},
                D2D1_BITMAP_PROPERTIES, ID2D1Bitmap, ID2D1RenderTarget,
            },
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::{
                BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection,
                DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, SelectObject,
            },
        },
        Storage::FileSystem::{
            FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
            FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW,
        },
        System::WindowsProgramming::DRIVE_FIXED,
        UI::{
            Shell::{ExtractIconExW, ShellExecuteW},
            WindowsAndMessaging::{
                DI_NORMAL, DestroyIcon, DrawIconEx, HICON, PostMessageW, SW_SHOWNORMAL, WM_APP,
            },
        },
    },
    core::{PCWSTR, w},
};

pub(super) const READY: u32 = WM_APP + 2;
const SIDE: u32 = 32;
const CAP: usize = 128;
const BATCH: usize = 3;

#[derive(Clone)]
struct Source {
    name: String,
    version: String,
    icon: String,
    location: String,
    uninstaller: String,
}

struct Loaded {
    pixels: Option<Vec<u8>>,
    folder: Option<PathBuf>,
}

struct Entry {
    resource: Loaded,
    bitmap: Option<ID2D1Bitmap>,
    used: u64,
}

struct Worker {
    tx: Sender<Vec<(u64, Source)>>,
    rx: Receiver<Vec<(u64, Loaded)>>,
    pending: Vec<u64>,
}

impl Worker {
    fn spawn(hwnd: HWND, links: Arc<OnceLock<Shortcuts>>) -> Option<Self> {
        let (tx, work) = mpsc::channel::<Vec<(u64, Source)>>();
        let (response, rx) = mpsc::channel();
        let raw = hwnd.0 as isize;
        std::thread::Builder::new()
            .name("luma-app-icons".into())
            .spawn(move || {
                while let Ok(batch) = work.recv() {
                    let result = batch
                        .into_iter()
                        .map(|(key, src)| (key, src.load(&links)))
                        .collect();
                    if response.send(result).is_err() {
                        break;
                    }
                    let _ = unsafe {
                        PostMessageW(Some(HWND(raw as *mut _)), READY, WPARAM(0), LPARAM(0))
                    };
                }
            })
            .map_err(|_| eprintln!("luma-settings: 无法启动应用图标读取线程"))
            .ok()?;
        Some(Self {
            tx,
            rx,
            pending: Vec::new(),
        })
    }
}

#[derive(Default)]
pub(super) struct AppIcons {
    sources: HashMap<u64, Source>,
    cache: HashMap<u64, Entry>,
    target: Option<ID2D1RenderTarget>,
    workers: Vec<Worker>,
    frame: u64,
}

impl AppIcons {
    pub(super) fn reset(&mut self, apps: &[InstalledAppEntry]) {
        self.workers.clear();
        self.cache.clear();
        self.sources.clear();
        for app in apps {
            let Page::App(key, _) = Page::app(app) else {
                continue;
            };
            self.sources.insert(
                key,
                Source {
                    name: app.name.clone(),
                    version: app.version.clone(),
                    icon: app.display_icon.clone(),
                    location: app.install_location.clone(),
                    uninstaller: command_program(&app.uninstall_cmd).to_owned(),
                },
            );
        }
    }
    pub(super) fn prepare(&mut self, canvas: &LumaCanvas, hwnd: HWND, visible: &[u64]) {
        if visible.is_empty() {
            return;
        }
        if self.target.as_ref() != Some(&canvas.target) {
            for slot in self.cache.values_mut() {
                slot.bitmap = None;
            }
            self.target = Some(canvas.target.clone());
        }
        self.frame = self.frame.wrapping_add(1);
        for worker in &mut self.workers {
            if let Ok(batch) = worker.rx.try_recv() {
                worker.pending.clear();
                for (key, resource) in batch {
                    self.cache.insert(
                        key,
                        Entry {
                            resource,
                            bitmap: None,
                            used: self.frame,
                        },
                    );
                }
            }
        }
        let mut missing = Vec::new();
        for &key in visible.iter().take(CAP) {
            if let Some(slot) = self.cache.get_mut(&key) {
                slot.used = self.frame;
                if slot.bitmap.is_none()
                    && let Some(bytes) = &slot.resource.pixels
                {
                    slot.bitmap = upload(canvas, bytes);
                }
            } else if self.sources.contains_key(&key)
                && !missing.contains(&key)
                && !self.workers.iter().any(|w| w.pending.contains(&key))
            {
                missing.push(key);
            }
        }
        while self.cache.len() > CAP {
            if let Some(&key) = self
                .cache
                .iter()
                .min_by_key(|(_, e)| e.used)
                .map(|(k, _)| k)
            {
                self.cache.remove(&key);
            }
        }
        if missing.is_empty() {
            return;
        }
        if self.workers.is_empty() {
            let links = Arc::new(OnceLock::new());
            self.workers = (0..2)
                .filter_map(|_| Worker::spawn(hwnd, Arc::clone(&links)))
                .collect();
        }
        // 只向空闲线程提交当前可见的缺失图标。
        for (worker, chunk) in self
            .workers
            .iter_mut()
            .filter(|w| w.pending.is_empty())
            .zip(missing.chunks(BATCH))
        {
            let batch = chunk
                .iter()
                .map(|k| (*k, self.sources[k].clone()))
                .collect();
            if worker.tx.send(batch).is_ok() {
                worker.pending.extend_from_slice(chunk);
            }
        }
    }
    pub(super) fn bitmap(&self, key: u64) -> Option<ID2D1Bitmap> {
        self.cache.get(&key)?.bitmap.clone()
    }
    pub(super) fn directory(&self, key: u64) -> Option<&Path> {
        self.cache.get(&key)?.resource.folder.as_deref()
    }
    pub(super) fn open_folder(&self, key: u64) -> Result<(), String> {
        let dir = self
            .directory(key)
            .filter(|p| local(p, true))
            .ok_or("找不到本地安装目录")?;
        let path = wide(dir);
        let result = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                PCWSTR(path.as_ptr()),
                None,
                None,
                SW_SHOWNORMAL,
            )
        };
        if result.0 as isize <= 32 {
            Err("无法打开安装目录".into())
        } else {
            Ok(())
        }
    }
}

fn upload(canvas: &LumaCanvas, pixels: &[u8]) -> Option<ID2D1Bitmap> {
    if pixels.len() != (SIDE * SIDE * 4) as usize {
        return None;
    }
    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.,
        dpiY: 96.,
    };
    unsafe {
        canvas
            .target
            .CreateBitmap(
                D2D_SIZE_U {
                    width: SIDE,
                    height: SIDE,
                },
                Some(pixels.as_ptr().cast()),
                SIDE * 4,
                &props,
            )
            .ok()
    }
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

fn command_program(value: &str) -> &str {
    let s = value.trim();
    if let Some(tail) = s.strip_prefix('"') {
        return tail.split_once('"').map_or("", |(path, _)| path);
    }
    let lower = s.to_ascii_lowercase();
    for (i, _) in lower.match_indices(".exe") {
        if lower[i + 4..]
            .chars()
            .next()
            .is_none_or(char::is_whitespace)
        {
            return &s[..i + 4];
        }
    }
    ""
}

fn icon_spec(value: &str) -> (&str, i32) {
    let spec = value.trim().trim_start_matches('@').trim();
    let (path, index) = spec
        .rsplit_once(',')
        .and_then(|(p, i)| i.trim().parse::<i32>().ok().map(|n| (p.trim(), n)))
        .unwrap_or((spec, 0));
    (path.trim_matches('"'), index)
}

fn local_path(value: &str) -> Option<PathBuf> {
    let value = value.trim().trim_matches('"');
    let path = if let Some(tail) = value.strip_prefix('%') {
        let (name, rest) = tail.split_once('%')?;
        if !matches!(
            name.to_ascii_lowercase().as_str(),
            "programfiles"
                | "programfiles(x86)"
                | "programw6432"
                | "commonprogramfiles"
                | "commonprogramfiles(x86)"
                | "commonprogramw6432"
                | "windir"
                | "systemroot"
                | "programdata"
                | "userprofile"
                | "appdata"
                | "localappdata"
        ) {
            return None;
        }
        PathBuf::from(std::env::var_os(name)?).join(rest.trim_start_matches(['\\', '/']))
    } else {
        PathBuf::from(value)
    };
    let mut parts = path.components();
    if !matches!(parts.next(),Some(Component::Prefix(prefix)) if matches!(prefix.kind(),Prefix::Disk(_)))
        || !matches!(parts.next(), Some(Component::RootDir))
        || parts.clone().next().is_none()
    {
        return None;
    }
    for c in parts {
        let Component::Normal(segment) = c else {
            return None;
        };
        let text = segment.to_str()?;
        if text.contains([':', '"', '*', '?', '\0', '<', '>', '|']) || text.ends_with([' ', '.']) {
            return None;
        }
    }
    Some(path)
}

fn local(path: &Path, dir: bool) -> bool {
    let Some(root) = path.ancestors().last() else {
        return false;
    };
    let root_name = wide(root);
    if unsafe { GetDriveTypeW(PCWSTR(root_name.as_ptr())) } != DRIVE_FIXED {
        return false;
    }
    let mut current = root.to_owned();
    for part in path.components().skip(2) {
        if !matches!(part, Component::Normal(_)) {
            return false;
        }
        current.push(part);
        let Ok(meta) = current.symlink_metadata() else {
            return false;
        };
        if meta.file_attributes()
            & (FILE_ATTRIBUTE_REPARSE_POINT.0
                | FILE_ATTRIBUTE_OFFLINE.0
                | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0
                | FILE_ATTRIBUTE_RECALL_ON_OPEN.0)
            != 0
        {
            return false;
        }
        if current == path {
            return if dir { meta.is_dir() } else { meta.is_file() };
        }
    }
    false
}

fn generic(path: &Path) -> bool {
    let stem = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    stem.starts_with("unins")
        || stem.contains("uninstall")
        || stem.starts_with("uninst")
        || matches!(
            stem.as_str(),
            "msiexec"
                | "rundll32"
                | "regsvr32"
                | "setup"
                | "installer"
                | "cmd"
                | "update"
                | "updater"
                | "remove"
                | "maintenance"
                | "repair"
        )
}

fn dedicated_folder(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let lower = path
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase();
    !matches!(
        name.to_ascii_lowercase().as_str(),
        "windows"
            | "system32"
            | "syswow64"
            | "installer"
            | "program files"
            | "program files (x86)"
            | "programdata"
            | "appdata"
            | "temp"
            | "desktop"
            | "downloads"
            | "users"
            | "package cache"
    ) && !lower.contains("\\package cache\\")
        && !lower.contains("\\windows\\installer\\")
}

fn normalized(s: &str) -> String {
    s.chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn candidate(folder: &Path, name: &str) -> Option<PathBuf> {
    let app = normalized(name);
    let mut only = None;
    let mut count = 0;
    let mut best = None;
    let mut score = 0;
    for entry in std::fs::read_dir(folder).ok()?.take(128).flatten() {
        let path = entry.path();
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
            || generic(&path)
        {
            continue;
        }
        let stem = normalized(path.file_stem()?.to_str()?);
        if stem.contains("helper")
            || stem.contains("crashreport")
            || stem.contains("updater")
            || stem.contains("redist")
        {
            continue;
        }
        let n = if stem == app {
            usize::MAX
        } else if stem.len() >= 3 && app.contains(&stem) {
            stem.len()
        } else {
            0
        };
        if n > score {
            score = n;
            best = Some(path.clone());
        }
        only = Some(path);
        count += 1;
    }
    best.or(if count == 1 { only } else { None })
}

type Shortcuts = HashMap<String, Option<PathBuf>>;

fn record_link(index: &mut Shortcuts, path: PathBuf) {
    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
        index
            .entry(stem.trim().to_lowercase())
            .and_modify(|v| *v = None)
            .or_insert(Some(path));
    }
}

fn start_links() -> Shortcuts {
    let mut index = Shortcuts::new();
    let mut left = 2048;
    let mut dirs = Vec::new();
    for root in [
        r"%ProgramData%\Microsoft\Windows\Start Menu\Programs",
        r"%AppData%\Microsoft\Windows\Start Menu\Programs",
    ] {
        if let Some(path) = local_path(root)
            && local(&path, true)
        {
            dirs.push((path, 0));
        }
    }
    // 只索引本地开始菜单，超出上限时放弃有歧义的匹配。
    while let Some((dir, depth)) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries {
            if left == 0 {
                return Shortcuts::new();
            }
            left -= 1;
            let Ok(entry) = entry else { continue };
            let path = entry.path();
            if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
            {
                record_link(&mut index, path);
            } else if depth < 3 && entry.file_type().is_ok_and(|f| f.is_dir()) && local(&path, true)
            {
                dirs.push((path, depth + 1));
            }
        }
    }
    index
}

fn registered_icon(path: &Path) -> bool {
    !generic(path)
        || path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("ico"))
}

fn shortcut_resource(link_path: &Path, folder: Option<&Path>) -> Option<(PathBuf, Vec<u8>)> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize, IPersistFile, STGM_READ,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, SLGP_RAWPATH, ShellLink};
    use windows::core::Interface;
    if !local(link_path, false) {
        return None;
    }
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
        let result = (|| {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            let file: IPersistFile = link.cast().ok()?;
            file.Load(PCWSTR(wide(link_path).as_ptr()), STGM_READ)
                .ok()?;
            let mut buf = [0u16; 2048];
            let convert = |b: &[u16]| {
                local_path(&String::from_utf16_lossy(
                    &b[..b.iter().position(|&v| v == 0)?],
                ))
            };
            // 仅读快捷方式的原始路径，不解析或启动目标。
            link.GetPath(&mut buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)
                .ok()?;
            let target = convert(&buf).filter(|p| !generic(p) && local(p, false))?;
            if !target
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
            {
                return None;
            }
            if let Some(install) = folder
                && !target
                    .ancestors()
                    .skip(1)
                    .any(|d| d.as_os_str().eq_ignore_ascii_case(install.as_os_str()))
            {
                return None;
            }
            let parent = target.parent().filter(|p| dedicated_folder(p))?;
            let mut index = 0;
            buf.fill(0);
            let pixels = if link.GetIconLocation(&mut buf, &mut index).is_ok()
                && let Some(path) = convert(&buf).filter(|p| registered_icon(p) && local(p, false))
            {
                extract(&path, index)
            } else {
                None
            };
            let pixels = pixels.or_else(|| extract(&target, 0))?;
            Some((parent.to_owned(), pixels))
        })();
        CoUninitialize();
        result
    }
}

impl Source {
    fn shortcut<'a>(&self, index: &'a Shortcuts, folder: Option<&Path>) -> Option<&'a Path> {
        let name = self.name.trim().to_lowercase();
        if let Some(exact) = index.get(&name) {
            return exact.as_deref();
        }
        let install = folder?;
        if !self.version.is_empty()
            && let Some(base) =
                name.strip_suffix(&format!(" {}", self.version.trim().to_lowercase()))
            && let Some(link) = index.get(base.trim_end())
        {
            return link.as_deref();
        }
        let dir = install.file_name()?.to_str()?.to_lowercase();
        if dir.chars().count() >= 4 && name.starts_with(&format!("{dir} ")) {
            return index.get(&dir)?.as_deref();
        }
        None
    }
    fn load(&self, links: &OnceLock<Shortcuts>) -> Loaded {
        let (spec, index) = icon_spec(&self.icon);
        let explicit = local_path(spec).filter(|p| registered_icon(p) && local(p, false));
        let executable = local_path(&self.uninstaller);
        let folder = local_path(&self.location)
            .into_iter()
            .chain(
                explicit
                    .as_deref()
                    .and_then(Path::parent)
                    .map(Path::to_owned),
            )
            .chain(
                executable
                    .as_deref()
                    .and_then(Path::parent)
                    .map(Path::to_owned),
            )
            .find(|p| dedicated_folder(p) && local(p, true));
        let pixels = explicit
            .as_deref()
            .and_then(|p| extract(p, index))
            .or_else(|| {
                folder
                    .as_deref()
                    .and_then(|p| candidate(p, &self.name))
                    .filter(|p| local(p, false))
                    .and_then(|p| extract(&p, 0))
            });
        if pixels.is_none()
            && let Some(shortcut) = self.shortcut(links.get_or_init(start_links), folder.as_deref())
            && let Some((dir, pixels)) = shortcut_resource(shortcut, folder.as_deref())
        {
            return Loaded {
                pixels: Some(pixels),
                folder: folder.or(Some(dir)),
            };
        }
        Loaded { pixels, folder }
    }
}

fn extract(path: &Path, index: i32) -> Option<Vec<u8>> {
    use std::io::Read;
    use windows::Win32::UI::WindowsAndMessaging::{IMAGE_ICON, LR_LOADFROMFILE, LoadImageW};
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_str()?
        .to_ascii_lowercase();
    let file = wide(path);
    if !matches!(ext.as_str(), "exe" | "dll" | "cpl" | "icl") {
        // 安装器缓存的图标文件有时没有扩展名。
        let mut magic = [0; 4];
        std::fs::File::open(path)
            .ok()?
            .read_exact(&mut magic)
            .ok()?;
        if magic != [0, 0, 1, 0] {
            return None;
        }
        unsafe {
            if let Ok(raw) = LoadImageW(
                None,
                PCWSTR(file.as_ptr()),
                IMAGE_ICON,
                SIDE as i32,
                SIDE as i32,
                LR_LOADFROMFILE,
            ) {
                let icon = HICON(raw.0);
                let pixels = draw_pixels(icon);
                let _ = DestroyIcon(icon);
                if pixels.is_some() {
                    return pixels;
                }
            }
        }
    }
    let mut icon = HICON::default();
    unsafe {
        let n = ExtractIconExW(PCWSTR(file.as_ptr()), index, Some(&mut icon), None, 1);
        if icon.is_invalid() {
            return None;
        }
        let data = if n == 1 { draw_pixels(icon) } else { None };
        let _ = DestroyIcon(icon);
        data
    }
}

fn draw_pixels(icon: HICON) -> Option<Vec<u8>> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: SIDE as i32,
            biHeight: -(SIDE as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return None;
        }
        let mut bits = std::ptr::null_mut();
        let Ok(dib) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(dc);
            return None;
        };
        let previous = SelectObject(dc, dib.into());
        let pixels = (|| {
            if bits.is_null() || previous.is_invalid() {
                return None;
            }
            let len = (SIDE * SIDE * 4) as usize;
            let draw = |fill: u8| {
                std::ptr::write_bytes(bits.cast::<u8>(), fill, len);
                DrawIconEx(dc, 0, 0, icon, SIDE as i32, SIDE as i32, 0, None, DI_NORMAL).ok()?;
                let _ = GdiFlush();
                Some(std::slice::from_raw_parts(bits.cast::<u8>(), len).to_vec())
            };
            let mut pixels = draw(0)?;
            // 为旧式掩码图标重建透明通道。
            if !pixels.chunks_exact(4).any(|p| p[3] != 0) {
                let white = draw(255)?;
                for (p, bg) in pixels.chunks_exact_mut(4).zip(white.chunks_exact(4)) {
                    p[3] = 255 - bg[0].saturating_sub(p[0]);
                }
            }
            pixels.chunks_exact(4).any(|p| p[3] > 0).then_some(pixels)
        })();
        if !previous.is_invalid() {
            let _ = SelectObject(dc, previous);
        }
        let _ = DeleteObject(dib.into());
        let _ = DeleteDC(dc);
        pixels
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_shortcuts_are_not_used() {
        let mut links = Shortcuts::new();
        record_link(&mut links, PathBuf::from(r"C:\User\Demo.lnk"));
        assert!(links["demo"].is_some());
        let src = Source {
            name: "Demo 1.2".into(),
            version: "1.2".into(),
            location: String::new(),
            uninstaller: String::new(),
            icon: String::new(),
        };
        assert!(src.shortcut(&links, None).is_none());
        assert!(
            src.shortcut(&links, Some(Path::new(r"C:\Apps\Demo")))
                .is_some()
        );
        record_link(&mut links, PathBuf::from(r"C:\All\DEMO.lnk"));
        assert!(links["demo"].is_none());
        assert!(
            src.shortcut(&links, Some(Path::new(r"C:\Apps\Demo")))
                .is_none()
        );
        assert!(registered_icon(Path::new(r"C:\app\setup.ico")));
        assert!(!registered_icon(Path::new(r"C:\app\setup.exe")));
    }
    #[test]
    fn quoted_resources_keep_the_index_and_internal_commas() {
        assert_eq!(
            icon_spec(r#" "C:\Program Files\Demo, Two\Thing.exe", -42 "#),
            (r"C:\Program Files\Demo, Two\Thing.exe", -42)
        );
        assert_eq!(icon_spec(r"C:\Demo\One.ico"), (r"C:\Demo\One.ico", 0));
        assert_eq!(
            icon_spec(r"@%SystemRoot%\System32\shell32.dll,2"),
            (r"%SystemRoot%\System32\shell32.dll", 2)
        );
    }
    #[test]
    fn only_absolute_local_paths_with_safe_components() {
        for s in [
            r"\\server\apps\demo.exe",
            r"\\?\C:\data\x.exe",
            r"shell:apps",
            r"C:\",
            r"X:dir\app.exe",
            r"C:\dir\..\app.exe",
            r"C:\app.exe:data",
            r"%UNKNOWN%\demo.exe",
            r"app.exe /s",
        ] {
            assert!(local_path(s).is_none(), "{s}");
        }
        assert!(local_path(r#" "F:\Apps\Sample\app.exe" "#).is_some());
    }
    #[test]
    fn remove_program_never_becomes_the_icon() {
        let p = command_program(r#""C:\Demo X\unins000.exe" /unattended"#);
        assert_eq!(p, r"C:\Demo X\unins000.exe");
        assert!(generic(Path::new(p)));
        assert!(generic(Path::new(r"C:\app\product-uninstall.exe")));
        assert!(!generic(Path::new(r"C:\app\product.exe")));
        assert_eq!(
            command_program(r"C:\Demo 2\uninst.exe --remove"),
            r"C:\Demo 2\uninst.exe"
        );
        assert!(!dedicated_folder(Path::new(r"C:\Windows\System32")));
    }
    #[test]
    fn local_system_icon_has_visible_pixels_and_no_install_directory() {
        let s = Source {
            name: "Test".into(),
            version: String::new(),
            icon: r"%SystemRoot%\System32\shell32.dll,0".into(),
            location: String::new(),
            uninstaller: String::new(),
        };
        let item = s.load(&OnceLock::new());
        assert!(item.folder.is_none());
        assert_eq!(
            item.pixels.as_deref().map(<[u8]>::len),
            Some((SIDE * SIDE * 4) as usize)
        );
    }
}
