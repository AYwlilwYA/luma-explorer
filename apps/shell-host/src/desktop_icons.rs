//! 桌面扫描结果分批送回 UI，系统图标提取只在后台执行。
use gpu_raw::SharedGpuEngine;
use platform_win32::{
    DesktopFileItem, ExtractedIcon, extract_shell_file_icon_bgra, scan_desktop_files,
};
use std::sync::Mutex;
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
    UI::WindowsAndMessaging::PostMessageW,
};

type Icons = Vec<(String, ExtractedIcon)>;

#[derive(Default)]
struct Batch {
    generation: u64,
    files: Option<Vec<DesktopFileItem>>,
    icons: Icons,
}

#[derive(Default)]
pub(crate) struct Pending(Mutex<Batch>);

impl Pending {
    fn begin(&self) -> u64 {
        let mut batch = self.0.lock().unwrap_or_else(|e| e.into_inner());
        batch.generation = batch.generation.wrapping_add(1);
        batch.files = None;
        batch.icons.clear();
        batch.generation
    }

    fn publish(&self, generation: u64, files: Vec<DesktopFileItem>) -> bool {
        let mut batch = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if batch.generation != generation {
            return false;
        }
        batch.files = Some(files);
        true
    }

    fn push(&self, generation: u64, id: String, icon: ExtractedIcon) -> Option<bool> {
        let mut batch = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if batch.generation != generation {
            return None;
        }
        let wake = batch.icons.is_empty();
        batch.icons.push((id, icon));
        Some(wake)
    }

    pub(crate) fn take(&self) -> (Option<Vec<DesktopFileItem>>, Icons) {
        let mut batch = self.0.lock().unwrap_or_else(|e| e.into_inner());
        (batch.files.take(), std::mem::take(&mut batch.icons))
    }

    pub(crate) fn refresh(&self, msg: isize) {
        let generation = self.begin();
        let files = scan_desktop_files();
        if !self.publish(generation, files.clone()) {
            return;
        }
        let wake = || unsafe {
            if let Err(error) = PostMessageW(
                Some(HWND(msg as *mut _)),
                platform_win32::win32_impl::WM_SHELL_WAKE_IMMEDIATE,
                WPARAM(0),
                LPARAM(0),
            ) {
                tracing::warn!(generation, %error, "[desktop-icons] wake failed");
            }
        };
        wake();
        let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
        let mut extracted = 0usize;
        for item in &files {
            if let Some(icon) = extract_shell_file_icon_bgra(&item.path) {
                match self.push(generation, item.id.clone(), icon) {
                    None => break,
                    Some(true) => wake(),
                    Some(false) => {}
                }
                extracted += 1;
            }
        }
        if initialized {
            unsafe { CoUninitialize() };
        }
        wake();
        tracing::info!(
            generation,
            total = files.len(),
            extracted,
            "[desktop-icons] scan finished"
        );
    }
}

pub(crate) fn upload(gpu: &SharedGpuEngine, icon: &ExtractedIcon) -> Result<bool, u32> {
    gpu.upload_pinned_icon_bgra_detailed(icon.key, icon.width, icon.height, &icon.bgra_premul)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon(key: u64) -> ExtractedIcon {
        ExtractedIcon {
            key,
            width: 1,
            height: 1,
            bgra_premul: vec![key as u8, 40, 60, 255],
        }
    }

    #[test]
    fn incremental_delivery_and_stale_scan() {
        let pending = Pending::default();
        let first = pending.begin();
        assert!(pending.publish(first, vec![]));
        assert_eq!(pending.push(first, "pc".into(), icon(1)), Some(true));
        assert_eq!(pending.push(first, "child".into(), icon(2)), Some(false));
        let (files, icons) = pending.take();
        assert!(files.is_some());
        assert_eq!(icons.len(), 2);
        assert_eq!(pending.push(first, "next".into(), icon(3)), Some(true));
        let second = pending.begin();
        assert!(!pending.publish(first, vec![]));
        assert!(pending.publish(second, vec![]));
        assert_eq!(pending.push(first, "late".into(), icon(4)), None);
        assert_eq!(pending.push(second, "fresh".into(), icon(5)), Some(true));
        let (_, icons) = pending.take();
        assert_eq!(icons.len(), 1);
        assert_eq!(icons[0].0, "fresh");
    }

    #[test]
    #[ignore = "需要隔离的 Windows 图形会话"]
    fn desktop_survives_fifo_pressure_and_device_rebuild() {
        let mut gpu = SharedGpuEngine::new().unwrap();
        let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
        let mut system = Vec::new();
        for path in [
            "shell:MyComputerFolder",
            "shell:RecycleBinFolder",
            r"C:\Windows\System32\notepad.exe",
        ] {
            let ico = extract_shell_file_icon_bgra(path).expect("system icon");
            upload(&gpu, &ico).unwrap();
            system.push(ico.key);
        }
        if initialized {
            unsafe { CoUninitialize() };
        }
        let live = [1, 2, 3];
        for key in live {
            upload(&gpu, &icon(key)).unwrap();
        }
        let flood = |gpu: &SharedGpuEngine, start: u64| {
            for i in 0..=gpu_raw::MAX_GPU_ICON_CACHE as u64 {
                let entry = icon(start + i);
                assert!(gpu.upload_icon_bgra(entry.key, 1, 1, &entry.bgra_premul));
            }
            assert!(!gpu.has_icon_key(start));
        };
        flood(&gpu, 10);
        for key in live {
            assert!(gpu.has_icon_key(key));
        }
        gpu.recreate_device().unwrap();
        for key in live {
            assert!(gpu.has_icon_key(key));
        }
        assert!(system.iter().all(|k| gpu.has_icon_key(*k)));
        gpu.retain_pinned_icons(|key| key != 2);
        flood(&gpu, 10000);
        assert!(!gpu.has_icon_key(2));
        assert!(gpu.has_icon_key(1) && gpu.has_icon_key(3));
    }
}
