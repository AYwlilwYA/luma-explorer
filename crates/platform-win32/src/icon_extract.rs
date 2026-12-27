//! 采集应用和窗口的预乘 BGRA 图标，按实际宽高传递。

#[derive(Debug, Clone)]
pub struct ExtractedIcon {
    pub key: u64,
    pub width: u32,
    pub height: u32,
    pub bgra_premul: Vec<u8>,
}

/// Deterministic 64-bit FNV-1a hash for content-addressed icon deduplication.
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Premultiplies straight BGRA pixels in place (required by Direct2D `D2D1_ALPHA_MODE_PREMULTIPLIED`).
pub fn premultiply_bgra_in_place(bgra: &mut [u8]) {
    for px in bgra.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a < 255 {
            px[0] = ((px[0] as u32 * a + 127) / 255) as u8;
            px[1] = ((px[1] as u32 * a + 127) / 255) as u8;
            px[2] = ((px[2] as u32 * a + 127) / 255) as u8;
        }
    }
}

// DIB 黑底已经是预乘颜色，白底差值给出每个像素的透过率。
#[cfg(any(windows, test))]
fn restore_icon_alpha(black: &mut [u8], white: &[u8]) {
    for (b, w) in black.chunks_exact_mut(4).zip(white.chunks_exact(4)) {
        let pass = (0..3).map(|i| w[i].saturating_sub(b[i])).max().unwrap_or(0);
        b[3] = (255 - pass).max(b[0]).max(b[1]).max(b[2]);
    }
}

// 限定桥接帧尺寸、连续行距、预乘像素和内容键。
pub fn valid_tray_icon(key: u64, width: u32, height: u32, bgra: &[u8]) -> bool {
    (1..=256).contains(&width) && (1..=256).contains(&height)
        && bgra.len() == (width * height * 4) as usize
        && bgra.chunks_exact(4).all(|px| px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3])
        && fnv1a_64(bgra) == key
}

#[cfg(windows)]
mod win_icons {
    use super::{fnv1a_64, premultiply_bgra_in_place, ExtractedIcon};
    use shell_protocol::WindowId;
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::sync::mpsc::{self, Sender};
    use std::sync::{Arc, Mutex};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
        SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Shell::ExtractIconExW;
    use windows::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, DrawIconEx, GetClassLongPtrW, PostMessageW, SendMessageTimeoutW, DI_NORMAL,
        GCLP_HICON, GCLP_HICONSM, HICON, ICON_BIG, ICON_SMALL, ICON_SMALL2, SMTO_ABORTIFHUNG,
        WM_GETICON,
    };

    const ICON_PX: i32 = 32;

    /// Queries the full executable path (e.g. `"C:\\Program Files\\...\\app.exe"`) for a PID.
    pub fn process_exe_path_for_pid(pid: u32) -> Option<String> {
        if pid == 0 {
            return None;
        }
        unsafe {
            let Ok(proc_h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return None;
            };
            let mut buf = vec![0u16; 512];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                proc_h,
                PROCESS_NAME_FORMAT(0),
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(proc_h);
            if !ok || len == 0 {
                return None;
            }
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        }
    }

    /// Queries the executable stem (e.g. `"WindowsTerminal"`, `"msedge"`) for a PID.
    pub fn process_exe_name_for_pid(pid: u32) -> Option<String> {
        if pid == 0 {
            return None;
        }
        unsafe {
            let Ok(proc_h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return None;
            };
            let mut buf = vec![0u16; 512];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                proc_h,
                PROCESS_NAME_FORMAT(0),
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(proc_h);
            if !ok || len == 0 {
                return None;
            }
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            std::path::Path::new(&full)
                .file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.to_string())
        }
    }

    fn query_process_exe_wide(pid: u32) -> Option<Vec<u16>> {
        if pid == 0 {
            return None;
        }
        unsafe {
            let Ok(proc_h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return None;
            };
            let mut buf = vec![0u16; 512];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                proc_h,
                PROCESS_NAME_FORMAT(0),
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(proc_h);
            if !ok || len == 0 {
                return None;
            }
            buf.truncate(len as usize);
            buf.push(0);
            Some(buf)
        }
    }

    fn rasterize_hicon(hicon: HICON) -> Option<ExtractedIcon> {
        rasterize_at(hicon, ICON_PX)
    }

    const DOCK_PX: i32 = 128;

    // 读取原生位图边长和资源组，释放 GetIconInfoExW 创建的两张位图。
    fn dock_source(hicon: HICON, exe: &[u16]) -> (i32, Option<u16>) {
        use std::mem::size_of;
        use windows::Win32::Graphics::Gdi::{BITMAP, GetObjectW};
        use windows::Win32::UI::WindowsAndMessaging::{GetIconInfoExW, ICONINFOEXW};
        let mut info = ICONINFOEXW { cbSize: size_of::<ICONINFOEXW>() as u32, ..Default::default() };
        unsafe {
            if !GetIconInfoExW(hicon, &mut info).as_bool() { return (ICON_PX, None); }
            let mut bitmap = BITMAP::default();
            let color = !info.hbmColor.0.is_null();
            let h = if color { info.hbmColor } else { info.hbmMask };
            let n = GetObjectW(h.into(), size_of::<BITMAP>() as i32, Some((&mut bitmap as *mut BITMAP).cast()));
            for bmp in [info.hbmColor, info.hbmMask] {
                if !bmp.0.is_null() { let _ = DeleteObject(bmp.into()); }
            }
            let side = if n > 0 && bitmap.bmWidth > 0 { bitmap.bmWidth.min(DOCK_PX) } else { ICON_PX };
            let len = info.szModName.iter().position(|&c| c == 0).unwrap_or(info.szModName.len());
            let group = (info.wResID != 0 && len > 0 && exe.strip_suffix(&[0]) == Some(&info.szModName[..len]))
                .then_some(info.wResID);
            (side, group)
        }
    }

    // 向系统请求指定尺寸的图标资源，不把窗口借用的句柄交给 DestroyIcon。
    fn dock_resource(exe: &[u16], group: i32, pixels: i32) -> Option<ExtractedIcon> {
        use windows::Win32::UI::Shell::SHDefExtractIconW;
        if exe.is_empty() || exe.starts_with(&[92, 92]) { return None; }
        let mut handle = HICON::default();
        unsafe {
            let result = SHDefExtractIconW(PCWSTR(exe.as_ptr()), group, 0, Some(&mut handle), None, pixels as u32);
            if handle.0.is_null() { return None; }
            let icon = if result.is_ok() { rasterize_at(handle, pixels) } else { None };
            let _ = DestroyIcon(handle);
            icon
        }
    }

    // 只提升同一资源的分辨率，保留窗口动态徽标和独立的文档图标。
    fn dock_window_icon(hicon: HICON, exe: &[u16]) -> Option<ExtractedIcon> {
        let (native, resource) = dock_source(hicon, exe);
        let live = rasterize_at(hicon, native)?;
        if native >= DOCK_PX || exe.is_empty() { return Some(live); }
        let high = resource.and_then(|id| dock_resource(exe, -i32::from(id), DOCK_PX))
            .or_else(|| {
                let original = dock_resource(exe, 0, native)?;
                if original.bgra_premul != live.bgra_premul { return None; }
                dock_resource(exe, 0, DOCK_PX)
            });
        if let Some(high) = high {
            crate::input_log::log_input_event("icon", &format!("dock_resource source={native} target={DOCK_PX}"));
            return Some(high);
        }
        Some(live)
    }

    #[test]
    #[ignore = "需要在客机指定构建完成的 luma-files.exe"]
    fn dock_uses_high_resolution_luma_when_available() {
        use std::os::windows::ffi::OsStrExt;
        let path = std::env::var_os("LUMA_TEST_DOCK_FILES_EXE").expect("未指定文件管理器路径");
        let exe: Vec<u16> = path.encode_wide().chain([0]).collect();
        let mut handle = HICON::default();
        unsafe {
            windows::Win32::UI::Shell::SHDefExtractIconW(PCWSTR(exe.as_ptr()), -1, 0,
                Some(&mut handle), None, 32).ok().unwrap();
            assert!(!handle.0.is_null());
            let pinned = extract_exe_icon_bgra(&path.to_string_lossy()).unwrap();
            assert_eq!((pinned.width, pinned.height), (128,128));
            let live = dock_window_icon(handle, &exe);
            let _ = DestroyIcon(handle);
            let high = live.expect("窗口图标提取失败");
            assert_eq!((high.width, high.height), (128, 128));
            assert_eq!(high.bgra_premul, dock_resource(&exe, -1, 128).unwrap().bgra_premul);
            assert_ne!(high.key, dock_resource(&exe, -1, 32).unwrap().key);
        }
    }

    fn rasterize_at(hicon: HICON, pixels: i32) -> Option<ExtractedIcon> {
        rasterize_frame(hicon, pixels, false)
    }

    fn rasterize_frame(hicon: HICON, pixels: i32, allow_blank: bool) -> Option<ExtractedIcon> {
        use windows::Win32::Graphics::Gdi::GdiFlush;
        if hicon.0.is_null() || !(1..=512).contains(&pixels) {
            return None;
        }
        unsafe {
            let screen_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: pixels,
                    biHeight: -pixels, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            else {
                let _ = DeleteDC(mem_dc);
                let _ = ReleaseDC(None, screen_dc);
                return None;
            };
            let old = SelectObject(mem_dc, bmp.into());
            let byte_len = (pixels * pixels * 4) as usize;
            let draw = |fill: u8| -> Option<Vec<u8>> {
                if bits.is_null() || old.0.is_null() || old.0 as isize == -1 { return None; }
                std::ptr::write_bytes(bits.cast::<u8>(), fill, byte_len);
                DrawIconEx(mem_dc, 0, 0, hicon, pixels, pixels, 0, None, DI_NORMAL).ok()?;
                if !GdiFlush().as_bool() { return None; }
                Some(std::slice::from_raw_parts(bits.cast::<u8>(), byte_len).to_vec())
            };
            let result = draw(0).and_then(|mut black| {
                let white = draw(255)?;
                super::restore_icon_alpha(&mut black, &white);
                Some(black)
            });
            let _ = SelectObject(mem_dc, old);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);

            let out = result?;
            if !allow_blank && out.chunks_exact(4).all(|px| px[3] == 0) { return None; }
            let key = fnv1a_64(&out);
            Some(ExtractedIcon {
                key,
                width: pixels as u32,
                height: pixels as u32,
                bgra_premul: out,
            })
        }
    }

    const SETTINGS_ITEM: &str = r"shell:AppsFolder\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";

    // 仅把已验证的包标识传给 AppsFolder。
    fn packaged_item(buf: &[u16]) -> Option<String> {
        let end = buf.iter().position(|&c| c == 0)?;
        let path = format!(r"shell:AppsFolder\{}", String::from_utf16(&buf[..end]).ok()?);
        crate::apps_index::packaged_id(&path)?;
        Some(path)
    }

    fn process_item(pid: u32) -> Option<String> {
        use windows::Win32::Storage::Packaging::Appx::{APPLICATION_USER_MODEL_ID_MAX_LENGTH, GetApplicationUserModelId};
        let mut buf = [0u16; APPLICATION_USER_MODEL_ID_MAX_LENGTH as usize + 1];
        let mut len = buf.len() as u32;
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let result = GetApplicationUserModelId(handle, &mut len, Some(windows::core::PWSTR(buf.as_mut_ptr())));
            let _ = CloseHandle(handle);
            result.ok().ok()?;
        }
        packaged_item(&buf)
    }

    // 内容窗口暂未附着时读取框架窗口自己的应用标识。
    fn frame_property(hwnd: HWND) -> Option<String> {
        use windows::Win32::{
            System::Com::StructuredStorage::{PropVariantClear, PropVariantToString},
            UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow},
        };
        use crate::apps_index::APP_ID;
        let _com = ShellCom::enter();
        let mut buf = [0u16; 132];
        unsafe {
            let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
            let mut prop = store.GetValue(&APP_ID).ok()?;
            let result = PropVariantToString(&prop, &mut buf);
            let _ = PropVariantClear(&mut prop);
            result.ok()?;
        }
        packaged_item(&buf)
    }

    fn window_class_is(hwnd: HWND, class: &str) -> bool {
        let mut name = [0u16; 64];
        let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClassNameW(hwnd, &mut name) };
        n > 0 && name[..n as usize].iter().copied().eq(class.encode_utf16())
    }

    fn owner_pid(hwnd: HWND) -> u32 {
        let mut pid = 0;
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hwnd, Some(&mut pid)); }
        pid
    }

    const CORE_WINDOW: &str = "Windows.UI.Core.CoreWindow";

    // 只从本框架的内容子窗取包身份，不按标题或宿主 PID 猜测。
    fn frame_item(hwnd: HWND, frame_pid: u32) -> Option<String> {
        frame_content(hwnd, frame_pid).or_else(|| frame_property(hwnd))
    }

    fn frame_content(hwnd: HWND, frame_pid: u32) -> Option<String> {
        use windows::Win32::UI::WindowsAndMessaging::EnumChildWindows;
        unsafe extern "system" fn collect(child: HWND, data: LPARAM) -> windows::core::BOOL {
            let ids = unsafe { &mut *(data.0 as *mut Vec<u32>) };
            if window_class_is(child, CORE_WINDOW) {
                let pid = owner_pid(child);
                if pid != 0 && !ids.contains(&pid) { ids.push(pid); }
            }
            (ids.len() < 8).into()
        }
        let mut ids = Vec::<u32>::new();
        unsafe { let _ = EnumChildWindows(Some(hwnd), Some(collect), LPARAM((&mut ids as *mut Vec<u32>) as isize)); }
        content_pid(&ids, frame_pid).and_then(process_item)
    }

    fn content_pid(ids: &[u32], frame_pid: u32) -> Option<u32> {
        let mut children = ids.iter().copied().filter(|&pid| pid != 0 && pid != frame_pid);
        let pid = children.next()?;
        children.all(|child| child == pid).then_some(pid)
    }

    #[test]
    fn dock_frame_identity_is_per_window_and_rejects_ambiguous_children() {
        assert_eq!(content_pid(&[3016, 1268, 1268], 3016), Some(1268));
        assert_eq!(content_pid(&[4140], 3016), Some(4140));
        assert_eq!(content_pid(&[0, 3016], 3016), None);
        assert_eq!(content_pid(&[1268, 4140], 3016), None);
        let item = |s: &str| packaged_item(&s.encode_utf16().chain([0]).collect::<Vec<_>>());
        assert_eq!(item("Test_abc!Lab").as_deref(), Some(r"shell:AppsFolder\Test_abc!Lab"));
        assert!(item("Test_abc!Lab/other").is_none());
        assert!(item("ApplicationFrameHost.exe").is_none());
        assert!(packaged_item(&[0xd800, 0]).is_none());
        assert!(crate::apps_index::packaged_id(SETTINGS_ITEM).is_some());
    }

    #[test]
    #[ignore = "仅供同时运行设置与离线 UWP 样本的客机"]
    fn dock_package_icons_from_guest_windows() {
        use windows::Win32::UI::WindowsAndMessaging::EnumWindows;
        unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> windows::core::BOOL {
            if window_class_is(hwnd, "ApplicationFrameWindow") {
                unsafe { &mut *(data.0 as *mut Vec<HWND>) }.push(hwnd);
            }
            true.into()
        }
        let mut frames = Vec::<HWND>::new();
        unsafe { EnumWindows(Some(collect), LPARAM((&mut frames as *mut Vec<HWND>) as isize)).unwrap(); }
        let (mut settings, mut lab) = (None, None);
        for hwnd in frames {
            let pid = owner_pid(hwnd);
            let (path, icon) = dock_icon(hwnd, pid);
            eprintln!("frame pid={pid} identified={} icon={}", path.as_deref().is_some_and(|p|
                crate::apps_index::packaged_id(p).is_some()), icon.is_some());
            let (Some(path), Some(icon)) = (path, icon) else { continue };
            let lower = path.to_ascii_lowercase();
            let is_lab = lower.starts_with(r"shell:appsfolder\lumalab.offlinecheck63_") && lower.ends_with("!lab");
            if !is_lab && !path.eq_ignore_ascii_case(SETTINGS_ITEM) { continue; }
            assert!(super::valid_tray_icon(icon.key, icon.width, icon.height, &icon.bgra_premul));
            eprintln!("dock lab={is_lab} frame_pid={pid} width={} key={:x}", icon.width, icon.key);
            if is_lab {
                let mut blue = 0;
                let mut white = 0;
                for p in icon.bgra_premul.chunks_exact(4).filter(|p| p[3] > 200) {
                    blue += usize::from(p[0] > 180 && p[1] < 150 && p[2] < 120);
                    white += usize::from(p[..3].iter().all(|&v| v > 225));
                }
                let area = (icon.width * icon.height) as usize;
                assert!(blue > area / 10 && white > area / 30);
                lab = Some(icon.key);
            } else {
                settings = Some(icon.key);
            }
        }
        assert_ne!(settings.expect("Settings"), lab.expect("LumaLab"));
    }

    // 框架未就绪时保留重试机会，不把通用宿主图标当成应用图标。
    // 激活只认真实包进程，不用窗口标题、图标或框架缓存属性推断。
    pub fn matches_package_window(hwnd: HWND, pid: u32, path: &str) -> bool {
        if pid == 0 || owner_pid(hwnd) != pid { return false; }
        let app = if window_class_is(hwnd, "ApplicationFrameWindow") {
            frame_content(hwnd, pid)
        } else {
            process_item(pid)
        };
        app.is_some_and(|s| s.eq_ignore_ascii_case(path)) && owner_pid(hwnd) == pid
    }

    fn dock_icon(hwnd: HWND, pid: u32) -> (Option<String>, Option<ExtractedIcon>) {
        if pid == 0 || owner_pid(hwnd) != pid { return (None, None); }
        let exe = process_exe_name_for_pid(pid);
        let frame = exe.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("ApplicationFrameHost"))
            || window_class_is(hwnd, "ApplicationFrameWindow");
        let item = if frame {
            frame_item(hwnd, pid)
        } else if window_class_is(hwnd, CORE_WINDOW) {
            process_item(pid).or_else(|| frame_property(hwnd))
        } else {
            None
        };
        if frame || item.is_some() {
            let icon = item.as_deref().and_then(extract_shell_item_image_bgra);
            if owner_pid(hwnd) != pid { return (None, None); }
            crate::input_log::log_input_event(
                "icon",
                &format!("worker_package hwnd=0x{:X} pid={pid} identified={} pixels={}",
                    hwnd.0 as usize, item.is_some(), icon.as_ref().map_or(0, |i| i.width)),
            );
            return (item.or_else(|| Some("ApplicationFrameHost".into())), icon);
        }
        (exe, classic_window_icon(hwnd, pid))
    }

    // 从后台解析窗口的真实图标。
    pub fn extract_window_icon_bgra(hwnd: HWND, pid: u32) -> Option<ExtractedIcon> {
        dock_icon(hwnd, pid).1
    }

    fn classic_window_icon(hwnd: HWND, pid: u32) -> Option<ExtractedIcon> {
        let exe_w_opt = query_process_exe_wide(pid);
        let exe_s = exe_w_opt
            .as_ref()
            .map(|w| String::from_utf16_lossy(&w[..w.len().saturating_sub(1)]))
            .unwrap_or_default();
        let exe_lower = exe_s.to_ascii_lowercase();
        let exe = exe_w_opt.as_deref().unwrap_or_default();
        let exe_exists = !exe_s.is_empty() && std::path::Path::new(&exe_s).exists();
        let mut wm_timeouts: u8 = 0;
        let mut wm_hits: u8 = 0;
        let mut gclp_hits: u8 = 0;
        let mut extract_ex_count: u32 = 0;

        unsafe {
            for icon_kind in [ICON_BIG as usize, ICON_SMALL2 as usize, ICON_SMALL as usize] {
                let mut res: usize = 0;
                let ok = SendMessageTimeoutW(
                    hwnd,
                    WM_GETICON,
                    WPARAM(icon_kind),
                    LPARAM(0),
                    SMTO_ABORTIFHUNG,
                    40,
                    Some(&mut res),
                );
                if ok.0 == 0 {
                    wm_timeouts += 1;
                } else if res != 0 {
                    wm_hits += 1;
                    if let Some(ic) = dock_window_icon(HICON(res as *mut c_void), exe) {
                        let non_empty = ic.bgra_premul.iter().any(|&b| b != 0);
                        crate::input_log::log_input_event(
                            "icon",
                            &format!(
                                "worker_ok hwnd=0x{:X} pid={pid} method=WM_GETICON({icon_kind}) size={}x{} non_empty={non_empty} wm_to={wm_timeouts} exe={exe_s}",
                                hwnd.0 as usize, ic.width, ic.height
                            ),
                        );
                        return Some(ic);
                    }
                }
            }

            for idx in [GCLP_HICON, GCLP_HICONSM] {
                let raw = GetClassLongPtrW(hwnd, idx);
                if raw != 0 {
                    gclp_hits += 1;
                    if let Some(ic) = dock_window_icon(HICON(raw as *mut c_void), exe) {
                        let non_empty = ic.bgra_premul.iter().any(|&b| b != 0);
                        crate::input_log::log_input_event(
                            "icon",
                            &format!(
                                "worker_ok hwnd=0x{:X} pid={pid} method=GCLP_HICON size={}x{} non_empty={non_empty} wm_to={wm_timeouts} exe={exe_s}",
                                hwnd.0 as usize, ic.width, ic.height
                            ),
                        );
                        return Some(ic);
                    }
                }
            }

            if let Some(exe_w) = exe_w_opt.as_ref() {
                if let Some(ic) = dock_resource(exe_w, 0, DOCK_PX) {
                    return Some(ic);
                }
                let mut large = HICON::default();
                let count = ExtractIconExW(PCWSTR(exe_w.as_ptr()), 0, Some(&mut large), None, 1);
                extract_ex_count = count;
                if count > 0 && !large.0.is_null() {
                    let res = rasterize_hicon(large);
                    let _ = DestroyIcon(large);
                    if let Some(ic) = res {
                        let non_empty = ic.bgra_premul.iter().any(|&b| b != 0);
                        crate::input_log::log_input_event(
                            "icon",
                            &format!(
                                "worker_ok hwnd=0x{:X} pid={pid} method=ExtractIconExW count={count} size={}x{} non_empty={non_empty} wm_to={wm_timeouts} exe={exe_s}",
                                hwnd.0 as usize, ic.width, ic.height
                            ),
                        );
                        return Some(ic);
                    }
                }
            }

            // Fallback 1: LumaFiles / Explorer windows without embedded .rc icon use native yellow Explorer folder icon.
            if exe_lower.ends_with("luma-files.exe") || exe_lower.ends_with("explorer.exe") {
                let folder: Vec<u16> = r"C:\Windows\System32\imageres.dll".encode_utf16().chain([0]).collect();
                if let Some(ic) = dock_resource(&folder, 3, DOCK_PX)
                    .or_else(|| extract_dll_resource_icon_bgra(r"C:\Windows\System32\imageres.dll", 3))
                    .or_else(|| extract_dll_resource_icon_bgra(r"C:\Windows\System32\shell32.dll", 3))
                {
                    crate::input_log::log_input_event(
                        "icon",
                        &format!(
                            "worker_ok hwnd=0x{:X} pid={pid} method=ExplorerFolderFallback size={}x{} wm_to={wm_timeouts} ex_cnt={extract_ex_count} exe={exe_s}",
                            hwnd.0 as usize, ic.width, ic.height
                        ),
                    );
                    return Some(ic);
                }
            }

            // Fallback 2: SHGetFileInfoW on the executable path (handles Rust/CLI/custom Win32 apps without .rc icon).
            if exe_exists {
                if let Some(ic) = extract_shell_file_icon_bgra(&exe_s) {
                    let non_empty = ic.bgra_premul.iter().any(|&b| b != 0);
                    crate::input_log::log_input_event(
                        "icon",
                        &format!(
                            "worker_ok hwnd=0x{:X} pid={pid} method=SHGetFileInfoW size={}x{} non_empty={non_empty} wm_to={wm_timeouts} ex_cnt={extract_ex_count} exe={exe_s}",
                            hwnd.0 as usize, ic.width, ic.height
                        ),
                    );
                    return Some(ic);
                }
            }
        }
        crate::input_log::log_input_event(
            "icon",
            &format!(
                "worker_fail hwnd=0x{:X} pid={pid} wm_to={wm_timeouts} wm_hit={wm_hits} gclp={gclp_hits} ex_cnt={extract_ex_count} exists={exe_exists} exe={exe_s}",
                hwnd.0 as usize
            ),
        );
        None
    }


    /// Rasterizes a live 32-bit `HICON` handle (e.g. from `Shell_NotifyIconW` `WM_COPYDATA`)
    /// into a 32x32 premultiplied BGRA icon without destroying the caller-owned handle.
    pub fn extract_hicon_bgra(raw_hicon: u32) -> Option<ExtractedIcon> {
        if raw_hicon == 0 {
            return None;
        }
        rasterize_frame(HICON(raw_hicon as isize as *mut c_void), ICON_PX, true)
    }

    // 从固定应用读取高清图标，缺少资源时沿用系统默认尺寸。
    pub fn extract_exe_icon_bgra(exe_path: &str) -> Option<ExtractedIcon> {
        if exe_path.is_empty() {
            return None;
        }
        let wide: Vec<u16> = exe_path.encode_utf16().chain(std::iter::once(0)).collect();
        if let Some(icon) = dock_resource(&wide, 0, DOCK_PX) { return Some(icon); }
        unsafe {
            let mut large = HICON::default();
            let mut small = HICON::default();
            let count = ExtractIconExW(
                PCWSTR(wide.as_ptr()),
                0,
                Some(&mut large),
                Some(&mut small),
                1,
            );
            let res = if count > 0 && !large.0.is_null() {
                rasterize_hicon(large)
            } else if count > 0 && !small.0.is_null() {
                rasterize_hicon(small)
            } else {
                None
            };
            if !large.0.is_null() {
                let _ = DestroyIcon(large);
            }
            if !small.0.is_null() {
                let _ = DestroyIcon(small);
            }
            res
        }
    }

    // 打包应用从 Shell 获取原图，普通文件继续使用系统文件图标。
    pub fn extract_shell_file_icon_bgra(path: &str) -> Option<ExtractedIcon> {
        use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        use windows::core::{s, w};

        #[repr(C)]
        struct ShFileInfoW {
            h_icon: HICON,
            i_icon: i32,
            dw_attributes: u32,
            sz_display_name: [u16; 260],
            sz_type_name: [u16; 80],
        }
        const SHGFI_ICON: u32 = 0x000000100;
        const SHGFI_LARGEICON: u32 = 0x000000000;

        let trimmed = path.trim();
        if trimmed.is_empty() {
            return None;
        }
        if trimmed.eq_ignore_ascii_case("ms-settings:") {
            return extract_shell_item_image_bgra(SETTINGS_ITEM);
        }
        if crate::apps_index::packaged_id(trimmed).is_some() {
            return extract_shell_item_image_bgra(trimmed);
        }
        if trimmed.eq_ignore_ascii_case("taskmgr") {
            return extract_exe_icon_bgra(r"C:\Windows\System32\Taskmgr.exe");
        }
        if trimmed.eq_ignore_ascii_case("control.exe") || trimmed.eq_ignore_ascii_case("control") {
            return extract_exe_icon_bgra(r"C:\Windows\System32\control.exe");
        }
        if trimmed.get(..6).is_some_and(|s| s.eq_ignore_ascii_case("shell:")) {
            if let Some(img) = extract_special_shell_icon_bgra(trimmed) {
                return Some(img);
            }
        }
        let wide: Vec<u16> = trimmed.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            if let Ok(hmod) = GetModuleHandleW(w!("shell32.dll"))
                && let Some(proc) = GetProcAddress(hmod, s!("SHGetFileInfoW"))
            {
                let func: unsafe extern "system" fn(PCWSTR, u32, *mut ShFileInfoW, u32, u32) -> usize =
                    std::mem::transmute(proc);
                let mut sfi = ShFileInfoW {
                    h_icon: HICON::default(),
                    i_icon: 0,
                    dw_attributes: 0,
                    sz_display_name: [0u16; 260],
                    sz_type_name: [0u16; 80],
                };
                let ok = func(
                    PCWSTR(wide.as_ptr()),
                    0,
                    &mut sfi,
                    std::mem::size_of::<ShFileInfoW>() as u32,
                    SHGFI_ICON | SHGFI_LARGEICON,
                );
                if ok != 0 && !sfi.h_icon.0.is_null() {
                    let res = rasterize_hicon(sfi.h_icon);
                    let _ = DestroyIcon(sfi.h_icon);
                    if res.is_some() {
                        return res;
                    }
                }
            }
        }
        if let Some(img) = extract_shell_item_image_bgra(trimmed) {
            return Some(img);
        }
        extract_exe_icon_bgra(trimmed)
    }

    fn extract_dll_resource_icon_bgra(dll_path: &str, icon_index: i32) -> Option<ExtractedIcon> {
        let wide: Vec<u16> = dll_path.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let mut large = HICON::default();
            let cnt = ExtractIconExW(PCWSTR(wide.as_ptr()), icon_index, Some(&mut large), None, 1);
            let res = if cnt > 0 && !large.0.is_null() {
                rasterize_hicon(large)
            } else {
                None
            };
            if !large.0.is_null() {
                let _ = DestroyIcon(large);
            }
            res
        }
    }

    fn is_recycle_bin_non_empty() -> bool {
        use windows::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
        unsafe {
            let mut info = SHQUERYRBINFO {
                cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
                ..Default::default()
            };
            SHQueryRecycleBinW(PCWSTR::null(), &mut info).is_ok() && info.i64NumItems > 0
        }
    }

    fn extract_special_shell_icon_bgra(shell_path: &str) -> Option<ExtractedIcon> {
        let lower = shell_path.to_ascii_lowercase();
        let is_this_pc = lower == "shell:mycomputerfolder" || lower == "shell:thispc";
        let is_recycle = lower == "shell:recyclebinfolder" || lower == "shell:recyclebin";

        if is_this_pc {
            if let Some(img) = extract_shell_item_image_bgra("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}") {
                return Some(img);
            }
            if let Some(img) = extract_shell_item_image_bgra(shell_path) {
                return Some(img);
            }
            return extract_dll_resource_icon_bgra(r"C:\Windows\System32\imageres.dll", -109)
                .or_else(|| extract_dll_resource_icon_bgra(r"C:\Windows\System32\shell32.dll", 15));
        }
        if is_recycle {
            if let Some(img) = extract_shell_item_image_bgra("::{645FF040-5081-101B-9F08-00AA002F954E}") {
                return Some(img);
            }
            if let Some(img) = extract_shell_item_image_bgra(shell_path) {
                return Some(img);
            }
            let res_id = if is_recycle_bin_non_empty() { -54 } else { -55 };
            return extract_dll_resource_icon_bgra(r"C:\Windows\System32\imageres.dll", res_id)
                .or_else(|| extract_dll_resource_icon_bgra(r"C:\Windows\System32\shell32.dll", 31));
        }
        extract_shell_item_image_bgra(shell_path)
    }

    struct ShellCom(bool);
    impl ShellCom {
        fn enter() -> Self {
            use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
            Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
        }
    }
    impl Drop for ShellCom {
        fn drop(&mut self) {
            if self.0 { unsafe { windows::Win32::System::Com::CoUninitialize(); } }
        }
    }

    // 清单和图像只从本机包目录读取，拒绝绝对路径、重解析点和备用数据流。
    fn asset_name(name: &str) -> bool {
        !name.contains([':', '\0']) && name.split(['/', '\\']).all(|part|
            !part.is_empty() && !part.ends_with(['.', ' ']))
    }

    fn plain_local(path: &std::path::Path) -> bool {
        use std::os::windows::fs::MetadataExt;
        use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_REPARSE_POINT};
        std::fs::symlink_metadata(path).is_ok_and(|m|
            m.file_attributes() & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_OFFLINE).0 == 0)
    }

    fn package_bytes(path: &std::path::Path) -> Option<Vec<u8>> {
        use std::io::Read;
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::{Foundation::HANDLE, Storage::FileSystem::{GetFinalPathNameByHandleW, FILE_NAME_NORMALIZED}};
        if !plain_local(path) { return None; }
        let file = std::fs::File::open(path).ok()?;
        let mut resolved = vec![0u16; 32768];
        let n = unsafe { GetFinalPathNameByHandleW(HANDLE(file.as_raw_handle()), &mut resolved, FILE_NAME_NORMALIZED) };
        let actual = String::from_utf16(resolved.get(..n as usize)?).ok()?;
        if !actual.strip_prefix(r"\\?\")?.eq_ignore_ascii_case(path.to_str()?) { return None; }
        let mut data = Vec::new();
        const LIMIT: usize = 4 * 1024 * 1024;
        file.take((LIMIT + 1) as u64).read_to_end(&mut data).ok()?;
        (data.len() <= LIMIT).then_some(data)
    }

    // 同一个包可注册多个应用，只取当前标识的方形图标。
    fn manifest_logos(root: &std::path::Path, id: &str) -> Option<Vec<(String, u32)>> {
        use windows::Win32::{
            Storage::Packaging::Appx::{AppxFactory, IAppxFactory},
            System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER, CoTaskMemFree},
            UI::Shell::SHCreateMemStream,
        };
        use windows::core::{PWSTR, w};
        fn take(p: PWSTR) -> Option<String> {
            if p.is_null() { return None; }
            let value = unsafe { p.to_string() }.ok();
            unsafe { CoTaskMemFree(Some(p.0.cast())) };
            value
        }
        let data = package_bytes(&root.join("AppxManifest.xml"))?;
        unsafe {
            let factory: IAppxFactory = CoCreateInstance(&AppxFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            let stream = SHCreateMemStream(Some(&data))?;
            let reader = factory.CreateManifestReader(&stream).ok()?;
            let apps = reader.GetApplications().ok()?;
            while apps.GetHasCurrent().ok()?.as_bool() {
                let app = apps.GetCurrent().ok()?;
                if app.GetAppUserModelId().ok().and_then(take).is_some_and(|s| s.eq_ignore_ascii_case(id)) {
                    let mut logos = Vec::new();
                    for (key, side) in [(w!("Square44x44Logo"), 44), (w!("Square150x150Logo"), 150),
                                        (w!("SmallLogo"), 30), (w!("Logo"), 150)] {
                        if let Some(s) = app.GetStringValue(key).ok().and_then(take)
                            && asset_name(&s) && s.to_ascii_lowercase().ends_with(".png")
                            && !logos.iter().any(|(n, _)| n == &s) {
                            logos.push((s, side));
                        }
                    }
                    return Some(logos);
                }
                if !apps.MoveNext().ok()?.as_bool() { break; }
            }
        }
        None
    }

    // 只接受同名图标的尺寸变体，优先无底板且足够清晰的资源。
    fn logo_rank(base: &str, name: &str, side: u32) -> Option<(u8, u32)> {
        let suffix = name.strip_prefix(base)?.strip_suffix(".png")?;
        let mut pixels = side;
        let mut unplated = false;
        let mut target = false;
        if !suffix.is_empty() {
            for part in suffix.strip_prefix('.')?.split('_') {
                if let Some(s) = part.strip_prefix("targetsize-") {
                    pixels = s.parse().ok()?;
                    target = true;
                } else if let Some(s) = part.strip_prefix("scale-") {
                    pixels = side.checked_mul(s.parse().ok()?)? / 100;
                } else if part == "altform-unplated" {
                    unplated = true;
                } else {
                    return None;
                }
            }
        }
        if !(1..=1024).contains(&pixels) { return None; }
        let tier = if pixels < 40 { 3 } else if unplated { 0 } else if target { 1 } else { 2 };
        let distance = if pixels >= 128 { pixels - 128 } else { 128 - pixels + 128 };
        Some((tier, distance))
    }

    fn png_icon(data: &[u8]) -> Option<ExtractedIcon> {
        use windows::core::Interface;
        use windows::Win32::{Graphics::Imaging::*, System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER}, UI::Shell::SHCreateMemStream};
        if !data.starts_with(b"\x89PNG\r\n\x1a\n") { return None; }
        unsafe {
            let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            let stream = SHCreateMemStream(Some(data))?;
            let decoder = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?;
            let frame = decoder.GetFrame(0).ok()?;
            let (mut w, mut h) = (0, 0);
            frame.GetSize(&mut w, &mut h).ok()?;
            if w != h || !(1..=1024).contains(&w) { return None; }
            let source = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &frame).ok()?;
            let side = w.min(DOCK_PX as u32);
            let bitmap: IWICBitmapSource = if side == w { source } else {
                let scaler = factory.CreateBitmapScaler().ok()?;
                scaler.Initialize(&source, side, side, WICBitmapInterpolationModeFant).ok()?;
                scaler.cast().ok()?
            };
            let mut bgra_premul = vec![0; (side * side * 4) as usize];
            bitmap.CopyPixels(std::ptr::null(), side * 4, &mut bgra_premul).ok()?;
            if !bgra_premul.chunks_exact(4).any(|p| p[3] > 0) { return None; }
            Some(ExtractedIcon { key: fnv1a_64(&bgra_premul), width: side, height: side, bgra_premul })
        }
    }

    fn package_logo(root: &str, id: &str) -> Option<ExtractedIcon> {
        use windows::Win32::Storage::FileSystem::GetDriveTypeW;
        use std::path::Path;
        if !root.as_bytes().first()?.is_ascii_alphabetic() || root.get(1..3)? != ":\\"
            || !asset_name(&root[3..]) || unsafe { GetDriveTypeW(&windows::core::HSTRING::from(&root[..3])) } != 3 {
            return None;
        }
        let root = Path::new(root);
        if !root.ancestors().all(plain_local) { return None; }
        let logos = manifest_logos(root, id)?;
        let mut files = Vec::new();
        for (name, side) in logos {
            let path = root.join(name);
            let parent = path.parent()?;
            if !parent.starts_with(root) || !parent.ancestors().take_while(|&p| p != root).all(plain_local) { continue; }
            let stem = path.file_stem()?.to_str()?.to_ascii_lowercase();
            if let Some(rank) = logo_rank(&stem, &format!("{stem}.png"), side) {
                files.push((rank, path.clone()));
            }
            let Ok(entries) = std::fs::read_dir(parent) else { continue };
            for file in entries.take(4096).flatten() {
                let file_name = file.file_name().to_string_lossy().to_ascii_lowercase();
                if let Some(rank) = logo_rank(&stem, &file_name, side) {
                    files.push((rank, file.path()));
                }
            }
        }
        files.sort_unstable();
        files.dedup();
        files.into_iter().take(12).find_map(|(_, path)| png_icon(&package_bytes(&path)?))
    }

    // 只枚举当前用户已注册的指定包族。
    fn registered_logo(id: &str) -> Option<ExtractedIcon> {
        use windows::Win32::{
            Foundation::ERROR_INSUFFICIENT_BUFFER,
            Storage::Packaging::Appx::{GetPackagesByPackageFamily, GetPackagePathByFullName},
        };
        use windows::core::{HSTRING, PWSTR};
        let family = HSTRING::from(id.split_once('!')?.0);
        let (mut count, mut len) = (0, 0);
        unsafe {
            if GetPackagesByPackageFamily(&family, &mut count, None, &mut len, None) != ERROR_INSUFFICIENT_BUFFER
                || !(1..=128).contains(&count) || !(1..=65536).contains(&len) { return None; }
            let mut names = vec![PWSTR::null(); count as usize];
            let mut buffer = vec![0u16; len as usize];
            if !GetPackagesByPackageFamily(&family, &mut count, Some(names.as_mut_ptr()),
                &mut len, Some(PWSTR(buffer.as_mut_ptr()))).is_ok() { return None; }
            let mut path = vec![0u16; 32768];
            for name in names.into_iter().take(count as usize) {
                let mut size = path.len() as u32;
                if !name.is_null() && GetPackagePathByFullName(PCWSTR(name.0), &mut size, Some(PWSTR(path.as_mut_ptr()))).is_ok()
                    && size > 1 && size as usize <= path.len()
                    && let Ok(root) = String::from_utf16(&path[..size as usize - 1])
                    && let Some(icon) = package_logo(&root, id) { return Some(icon); }
            }
        }
        None
    }

    #[test]
    fn dock_logo_variants_match_only_the_declared_package_asset() {
        let rank = |name| logo_rank("logo", name, 44).unwrap();
        assert!(rank("logo.targetsize-128_altform-unplated.png") < rank("logo.targetsize-128.png"));
        assert!(rank("logo.targetsize-128.png") < rank("logo.scale-100.png"));
        assert!(logo_rank("logo150", "logo150.png", 150).unwrap() < rank("logo.png"));
        assert!(logo_rank("logo", "logo2.png", 44).is_none());
        assert!(logo_rank("logo", "logo.contrast-black.png", 44).is_none());
        assert!(asset_name(r"Assets\Logo.png"));
        for bad in [r"..\logo.png", r"C:\logo.png", r"\\server\logo.png", r"assets\..\x.png", "logo.png:1"] {
            assert!(!asset_name(bad));
        }
    }

    // Shell 可能返回小于请求值的位图，按实际宽高读取并保留预乘边缘。
    fn extract_shell_item_image_bgra(path: &str) -> Option<ExtractedIcon> {
        use windows::Win32::Foundation::SIZE;
        use windows::Win32::Graphics::Gdi::{GetDIBits, GetObjectW, BITMAP};
        use windows::Win32::UI::Shell::{
            IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY,
            SIIGBF_RESIZETOFIT,
        };

        let _com_guard = ShellCom::enter();
        if let Some(id) = crate::apps_index::packaged_id(path) {
            let logo = registered_logo(id);
            crate::input_log::log_input_event("icon", if logo.is_some() { "source=package_png" } else { "source=shell_fallback" });
            if logo.is_some() { return logo; }
        }
        let requested = ICON_PX;

        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let factory: IShellItemImageFactory =
                SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
            let hbmp = factory
                .GetImage(
                    SIZE { cx: requested, cy: requested },
                    SIIGBF_ICONONLY | SIIGBF_RESIZETOFIT,
                )
                .ok()?;
            if hbmp.0.is_null() {
                return None;
            }
            let mut bmp = BITMAP::default();
            let n = GetObjectW(hbmp.into(), size_of::<BITMAP>() as i32, Some((&mut bmp as *mut BITMAP).cast()));
            let (width, height) = (bmp.bmWidth, bmp.bmHeight.saturating_abs());
            if n <= 0 || !(1..=256).contains(&width) || !(1..=256).contains(&height) {
                let _ = DeleteObject(hbmp.into());
                return None;
            }
            let screen_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut pixels = vec![0u8; (width * height * 4) as usize];
            let got = GetDIBits(
                mem_dc,
                hbmp,
                0,
                height as u32,
                Some(pixels.as_mut_ptr() as *mut c_void),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
            let _ = DeleteObject(hbmp.into());
            if got != height || !pixels.chunks_exact(4).any(|px| px[3] != 0) {
                return None;
            }
            if pixels.chunks_exact(4).any(|px| px[..3].iter().any(|&v| v > px[3])) {
                premultiply_bgra_in_place(&mut pixels);
            }
            let key = fnv1a_64(&pixels);
            Some(ExtractedIcon {
                key,
                width: width as u32,
                height: height as u32,
                bgra_premul: pixels,
            })
        }
    }

    pub type ReadyIconItem = (WindowId, Option<String>, ExtractedIcon);

    pub enum IconWorkOutcome {
        Ready {
            wid: WindowId,
            pid: u32,
            exe_name: Option<String>,
            icon: ExtractedIcon,
        },
        Failed {
            wid: WindowId,
            pid: u32,
            exe_name: Option<String>,
        },
    }

    /// Off-UI-thread worker extracting real window icons & exe names on demand.
    /// Never permanently black-holes failed windows: only marks `succeeded` after
    /// the UI thread confirms GPU upload succeeded.
    pub struct IconExtractorWorker {
        tx: Option<Sender<(WindowId, isize, u32)>>,
        outcomes: Arc<Mutex<Vec<IconWorkOutcome>>>,
        succeeded: HashSet<WindowId>,
        in_flight: HashSet<WindowId>,
        join: Option<std::thread::JoinHandle<()>>,
    }

    impl IconExtractorWorker {
        pub fn spawn(msg_hwnd: HWND, ready_msg: u32) -> Self {
            let (tx, rx) = mpsc::channel::<(WindowId, isize, u32)>();
            let outcomes: Arc<Mutex<Vec<IconWorkOutcome>>> = Arc::new(Mutex::new(Vec::new()));
            let outcomes_c = Arc::clone(&outcomes);
            let hwnd_raw = msg_hwnd.0 as isize;
            let join = std::thread::Builder::new()
                .name("lumashell-icon-worker".to_string())
                .spawn(move || {
                    while let Ok((wid, raw_hwnd, pid)) = rx.recv() {
                        let (exe_name, icon) = dock_icon(HWND(raw_hwnd as *mut c_void), pid);
                        let outcome = match icon {
                            Some(icon) => IconWorkOutcome::Ready { wid, pid, exe_name, icon },
                            None => IconWorkOutcome::Failed { wid, pid, exe_name },
                        };
                        if let Ok(mut g) = outcomes_c.lock() {
                            g.push(outcome);
                        }
                        unsafe {
                            let _ = PostMessageW(
                                Some(HWND(hwnd_raw as *mut c_void)),
                                ready_msg,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                })
                .ok();
            Self {
                tx: Some(tx),
                outcomes,
                succeeded: HashSet::new(),
                in_flight: HashSet::new(),
                join,
            }
        }

        pub fn request(&mut self, id: WindowId, pid: u32) {
            if self.succeeded.contains(&id) {
                return;
            }
            if !self.in_flight.insert(id) {
                crate::input_log::log_input_event(
                    "icon",
                    &format!("request_dedup wid=0x{:X} pid={pid} state=in_flight", id.hwnd),
                );
                return;
            }
            crate::input_log::log_input_event(
                "icon",
                &format!("request wid=0x{:X} pid={pid} mode=normal", id.hwnd),
            );
            if let Some(tx) = &self.tx {
                let _ = tx.send((id, id.hwnd, pid));
            }
        }

        /// Forces a fresh extraction even if `id` previously succeeded (used for retry / DPI / GPU self-heal).
        pub fn force_request(&mut self, id: WindowId, pid: u32) {
            self.succeeded.remove(&id);
            if !self.in_flight.insert(id) {
                crate::input_log::log_input_event(
                    "icon",
                    &format!("request_dedup wid=0x{:X} pid={pid} state=force_in_flight", id.hwnd),
                );
                return;
            }
            crate::input_log::log_input_event(
                "icon",
                &format!("request wid=0x{:X} pid={pid} mode=force", id.hwnd),
            );
            if let Some(tx) = &self.tx {
                let _ = tx.send((id, id.hwnd, pid));
            }
        }

        /// Marks `id` as permanently succeeded (deduped) only after GPU upload succeeds.
        pub fn mark_succeeded(&mut self, id: WindowId) {
            self.in_flight.remove(&id);
            self.succeeded.insert(id);
        }

        pub fn forget(&mut self, id: WindowId) {
            self.succeeded.remove(&id);
            self.in_flight.remove(&id);
        }

        pub fn drain_outcomes(&mut self) -> Vec<IconWorkOutcome> {
            let drained = self
                .outcomes
                .lock()
                .ok()
                .map(|mut g| std::mem::take(&mut *g))
                .unwrap_or_default();
            for item in &drained {
                let wid = match item {
                    IconWorkOutcome::Ready { wid, .. } | IconWorkOutcome::Failed { wid, .. } => *wid,
                };
                self.in_flight.remove(&wid);
            }
            drained
        }

        pub fn stop(&mut self) {
            self.tx.take();
            if let Some(j) = self.join.take() {
                let _ = j.join();
            }
        }
    }
}

#[cfg(windows)]
pub use win_icons::{
    matches_package_window,
    extract_exe_icon_bgra, extract_hicon_bgra, extract_shell_file_icon_bgra, extract_window_icon_bgra, process_exe_name_for_pid, process_exe_path_for_pid, IconExtractorWorker, IconWorkOutcome, ReadyIconItem,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_frames_reject_short_pitch_and_invalid_pixels() {
        let data = vec![255; 128 * 128 * 4];
        let hash = fnv1a_64(&data);
        assert!(valid_tray_icon(hash, 128, 128, &data));
        assert!(!valid_tray_icon(hash, 32, 32, &data));
        assert!(!valid_tray_icon(hash, 128, 128, &data[4..]));
        assert!(!valid_tray_icon(hash, u32::MAX, 4, &data));
        assert!(!valid_tray_icon(hash + 1, 128, 128, &data));
        let invalid = [0, 220, 0, 5];
        assert!(!valid_tray_icon(fnv1a_64(&invalid), 1, 1, &invalid));
    }

    #[test]
    fn icon_alpha_keeps_black_legacy_mask_transparency_and_antialias() {
        let mut black = [0,0,0,0, 0,0,0,255, 10,60,90,0];
        restore_icon_alpha(&mut black, &[0,0,0,0, 255,255,255,0, 137,187,217,255]);
        assert_eq!(black, [0,0,0,255, 0,0,0,0, 10,60,90,128]);
        assert!(valid_tray_icon(fnv1a_64(&black), 3, 1, &black));
    }

    #[test]
    fn premultiply_and_hash_icon_pixels() {
        let mut px = vec![200u8, 100, 50, 128, 255, 255, 255, 0];
        premultiply_bgra_in_place(&mut px);
        assert_eq!(px[0], 100);
        assert_eq!(px[1], 50);
        assert_eq!(px[2], 25);
        assert_eq!(px[3], 128);
        assert_eq!(&px[4..8], &[0, 0, 0, 0]);
        assert_ne!(fnv1a_64(&px), 0);
    }
}
