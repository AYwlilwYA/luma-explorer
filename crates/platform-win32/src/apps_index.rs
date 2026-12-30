//! Background Start Menu application scanner (`.lnk` / `.exe`) and launcher execution.

use shell_core::AppEntry;
use std::fs;
use std::path::{Path, PathBuf};

/// Maps a display name to its native Windows A–Z bucket using CP936 (GB2312) Pinyin order on Windows.
#[cfg(windows)]
fn native_windows_alpha_bucket(name: &str) -> &'static str {
    let trimmed = name.trim();
    let Some(ch) = trimmed.chars().next() else {
        return "#";
    };
    if ch.is_ascii_alphabetic() {
        let idx = (ch.to_ascii_uppercase() as u8 - b'A') as usize;
        if idx < 26 {
            return shell_core::ALPHA_JUMP_SLOTS[3 + idx];
        }
    }
    if ch.is_ascii_digit() {
        return "#";
    }
    if ch.is_ascii_punctuation() || ch.is_ascii_graphic() {
        return "&";
    }
    // Use Win32 WideCharToMultiByte(936 = GBK/GB2312) to classify all 3,755 Level-1 Chinese
    // characters into their exact native Windows A–Z Pinyin initial bucket!
    use std::ffi::c_void;
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::core::{PCSTR, PCWSTR};
    type WctmbFn = unsafe extern "system" fn(
        u32, u32, *const u16, i32, *mut u8, i32, *const u8, *mut i32,
    ) -> i32;
    let mut u16_buf = [0u16; 2];
    let slice = ch.encode_utf16(&mut u16_buf);
    let mut gbk = [0u8; 4];
    let n = unsafe {
        let k32_w: Vec<u16> = "kernel32.dll\0".encode_utf16().collect();
        if let Ok(k32) = GetModuleHandleW(PCWSTR(k32_w.as_ptr()))
            && let Some(p_fn) = GetProcAddress(k32, PCSTR(b"WideCharToMultiByte\0".as_ptr()))
        {
            let f: WctmbFn = std::mem::transmute(p_fn as *const c_void);
            f(936, 0, slice.as_ptr(), slice.len() as i32, gbk.as_mut_ptr(), gbk.len() as i32, std::ptr::null(), std::ptr::null_mut())
        } else {
            0
        }
    };
    if n == 2 && gbk[0] >= 0xB0 && gbk[0] <= 0xD7 {
        let code = ((gbk[0] as u16) << 8) | (gbk[1] as u16);
        const BOUNDS: &[(u16, &str)] = &[
            (0xB0A1, "A"), (0xB0C5, "B"), (0xB2C1, "C"), (0xB4EE, "D"),
            (0xB6EA, "E"), (0xB7A2, "F"), (0xB8C1, "G"), (0xB9FE, "H"),
            (0xBBF7, "J"), (0xBFA6, "K"), (0xC0AC, "L"), (0xC2E8, "M"),
            (0xC4C3, "N"), (0xC5B6, "O"), (0xC5BE, "P"), (0xC6DA, "Q"),
            (0xC8BB, "R"), (0xC8F6, "S"), (0xCBFA, "T"), (0xCDDA, "W"),
            (0xCEF4, "X"), (0xD1B9, "Y"), (0xD4D1, "Z"),
        ];
        if code >= 0xB0A1 && code <= 0xD7F9 {
            let mut res = "A";
            for &(b, letter) in BOUNDS {
                if code >= b {
                    res = letter;
                } else {
                    break;
                }
            }
            return res;
        }
    }
    shell_core::app_alpha_bucket(trimmed)
}

#[cfg(not(windows))]
fn native_windows_alpha_bucket(name: &str) -> &'static str {
    shell_core::app_alpha_bucket(name)
}

fn auxiliary_entry(lower:&str)->bool {
    lower.split(|c:char| !c.is_alphanumeric()).any(|word|matches!(word,"help"|"about"|"readme"|"uninstall"|"uninstaller"))
        || lower.contains("卸载") || lower.ends_with("帮助") || lower.starts_with("关于 ") || lower.starts_with("自述文件")
}

#[test]
fn filters_auxiliary_shortcuts_only(){
    for s in ["uninstall demo","example - help","about app","readme.txt","卸载软件"] {assert!(auxiliary_entry(s));}
    for s in ["helper","helpdesk","readmeeditor","abouttime"] {assert!(!auxiliary_entry(s));}
}

/// Recursively scans a directory for `.lnk` / `.exe` entries, preserving top-level subfolder grouping.
pub fn scan_directory_for_apps(dir: &Path, out: &mut Vec<AppEntry>, depth: usize) {
    scan_directory_with_folder(dir, out, depth, None);
}

fn scan_directory_with_folder(
    dir: &Path,
    out: &mut Vec<AppEntry>,
    depth: usize,
    top_folder: Option<&str>,
) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let next_folder = if depth == 0 {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .map(|s| s.to_string())
            } else {
                top_folder.map(|s| s.to_string())
            };
            scan_directory_with_folder(&path, out, depth + 1, next_folder.as_deref());
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str())
            && (ext.eq_ignore_ascii_case("lnk") || ext.eq_ignore_ascii_case("exe"))
            && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
        {
            let lower = stem.to_lowercase();
            // Skip uninstallers and help links from cluttering the launcher.
            if auxiliary_entry(&lower){continue;}
            let bucket_src = top_folder.unwrap_or(stem);
            let bucket = Some(native_windows_alpha_bucket(bucket_src));
            out.push(AppEntry::with_folder_and_bucket(
                stem,
                path.to_string_lossy().to_string(),
                top_folder.map(|s| s.to_string()),
                bucket,
            ));
        }
    }
}

// 只读本地快捷方式的显式图标与程序路径，不解析参数或启动目标。
#[cfg(windows)]
fn shortcut_icon(path: &str) -> Option<crate::ExtractedIcon> {
    use windows::{
        core::{HSTRING, Interface},
        Win32::{
            System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ},
            UI::{Shell::{ExtractIconExW, IShellLinkW, ShellLink}, WindowsAndMessaging::{DestroyIcon, HICON}},
        },
    };
    let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let file: IPersistFile = link.cast().ok()?;
    unsafe { file.Load(&HSTRING::from(path), STGM_READ) }.ok()?;
    let mut buf = vec![0u16; 32768];
    let mut index = 0;
    if unsafe { link.GetIconLocation(&mut buf, &mut index) }.is_ok()
        && let Some(resource) = local_icon_path(&buf)
    {
        let mut icon = HICON::default();
        let count = unsafe { ExtractIconExW(&HSTRING::from(resource), index, Some(&mut icon), None, 1) };
        if !icon.0.is_null() {
            let result = if count == 1 { crate::extract_hicon_bgra(icon.0 as usize as u32) } else { None };
            unsafe { let _ = DestroyIcon(icon); }
            if result.is_some() { return result; }
        }
    }
    buf.fill(0);
    unsafe { link.GetPath(&mut buf, std::ptr::null_mut(), 0) }.ok()?;
    let target = local_icon_path(&buf)?;
    if !target.to_ascii_lowercase().ends_with(".exe") { return None; }
    crate::extract_exe_icon_bgra(&target)
}

#[cfg(any(windows, test))]
fn local_icon_path(wide: &[u16]) -> Option<String> {
    let end = wide.iter().position(|&u| u == 0)?;
    let value = String::from_utf16(&wide[..end]).ok()?;
    let b = value.as_bytes();
    (b.len() > 3 && b[0].is_ascii_alphabetic() && b[1..3] == *b":\\"
        && !value[3..].contains([':', '"', '\r', '\n'])).then_some(value)
}

// 只在开始菜单后台线程读取图标，保留原索引路径作为缓存键。
#[cfg(windows)]
pub fn start_menu_icon(path: &str) -> Option<crate::ExtractedIcon> {
    use windows::{
        core::HSTRING,
        Win32::{System::Com::CoTaskMemFree, UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH}},
    };
    let visible = |icon: &crate::ExtractedIcon| icon.bgra_premul.chunks_exact(4).any(|p| p[3] > 0);
    let local = |source: &str| {
        let lower = source.to_ascii_lowercase();
        if lower.ends_with(".lnk") { shortcut_icon(source) }
        else if lower.ends_with(".exe") { crate::extract_exe_icon_bgra(source) }
        else { None }
    };
    const APPS: &str = r"shell:AppsFolder\";
    if path.get(..APPS.len()).is_some_and(|p| p.eq_ignore_ascii_case(APPS)) {
        if let Some(icon) = crate::extract_shell_file_icon_bgra(path).filter(visible) { return Some(icon); }
        let item: IShellItem = unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }.ok()?;
        let value = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.ok()?;
        let source = unsafe { local_icon_path(&value.as_wide().iter().copied().chain([0]).collect::<Vec<_>>()) };
        unsafe { CoTaskMemFree(Some(value.0.cast())); }
        let source = source?;
        return local(&source).filter(visible).or_else(|| crate::extract_shell_file_icon_bgra(&source).filter(visible));
    }
    local(path).filter(visible).or_else(|| crate::extract_shell_file_icon_bgra(path).filter(visible))
}

#[test]
fn start_icon_path_requires_local_absolute_path_without_arguments() {
    let decode = |s: &str| local_icon_path(&s.encode_utf16().chain([0]).collect::<Vec<_>>());
    assert_eq!(decode(r"C:\Windows\System32\win32calc.exe").as_deref(), Some(r"C:\Windows\System32\win32calc.exe"));
    assert_eq!(decode(r"D:\工作 应用\计算器.lnk").as_deref(), Some(r"D:\工作 应用\计算器.lnk"));
    for path in ["", "calc.exe", "C:calc.exe", r"\\network\app.exe", r"C:\x:stream.exe", r#"C:\Apps\a.exe" --x"#] {
        assert!(decode(path).is_none());
    }
}

/// Enumerates Windows 10/11 modern UWP/MSIX applications (Paint, Snipping Tool, Calculator,
/// Photos, Terminal, etc.) from virtual `FOLDERID_AppsFolder` (`shell:AppsFolder`).
#[cfg(windows)]
fn scan_uwp_apps_folder(out: &mut Vec<AppEntry>) {
    use std::collections::HashSet;
    use windows::core::Interface;
    use windows::Win32::System::Com::{
        CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellItem2, SHGetKnownFolderItem,
        KF_FLAG_DEFAULT, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
    };

    let mut seen_names: HashSet<String> = out
        .iter()
        .map(|e| e.name.trim().to_lowercase())
        .collect();

    unsafe {
        let co_hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let need_uninit = co_hr.is_ok();

        if let Ok(folder) = SHGetKnownFolderItem::<IShellItem>(
            &FOLDERID_AppsFolder,
            KF_FLAG_DEFAULT,
            None,
        ) && let Ok(enumerator) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems)
        {
            loop {
                let mut item_opt: [Option<IShellItem>; 1] = [None];
                let mut fetched = 0u32;
                let hr = enumerator.Next(&mut item_opt, Some(&mut fetched));
                if hr.is_err() || fetched == 0 {
                    break;
                }
                let Some(item) = item_opt[0].take() else {
                    break;
                };
                let Ok(disp_ptr) = item.GetDisplayName(SIGDN_NORMALDISPLAY) else {
                    continue;
                };
                let display_name = disp_ptr.to_string().unwrap_or_default();
                CoTaskMemFree(Some(disp_ptr.0 as *const _));

                let trimmed = display_name.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let lower = trimmed.to_lowercase();
                if auxiliary_entry(&lower){continue;}
                if seen_names.contains(&lower) {
                    continue;
                }
                let take = |p: windows::core::PWSTR| {
                    if p.is_null() { return String::new(); }
                    let text = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0.cast()));
                    text
                };
                let parsing = item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).map(take).unwrap_or_default();
                let Some(launch_uri) = app_item_target(&parsing, || {
                    let item2 = item.cast::<IShellItem2>().ok()?;
                    item2.GetString(&APP_ID).ok().map(take)
                }) else { continue };
                seen_names.insert(lower);
                let bucket = Some(native_windows_alpha_bucket(trimmed));
                out.push(AppEntry::with_folder_and_bucket(
                    trimmed,
                    launch_uri,
                    None,
                    bucket,
                ));
            }
        }

        if need_uninit {
            CoUninitialize();
        }
    }
}

#[cfg(not(windows))]
fn scan_uwp_apps_folder(_out: &mut Vec<AppEntry>) {}

/// Scans standard Windows Start Menu locations plus `FOLDERID_AppsFolder` UWP/MSIX apps
/// (safe to run on a low-priority background thread).
pub fn scan_start_menu_apps() -> Vec<AppEntry> {
    let mut roots = Vec::new();
    if let Some(pd) = std::env::var_os("PROGRAMDATA") {
        roots.push(
            PathBuf::from(pd)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        );
    }
    if let Some(ad) = std::env::var_os("APPDATA") {
        roots.push(
            PathBuf::from(ad)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        );
    }

    let mut out = Vec::new();
    for root in roots {
        scan_directory_for_apps(&root, &mut out, 0);
    }
    scan_uwp_apps_folder(&mut out);
    use shell_core::suite_apps::SuiteApp;
    for (tool, name) in [
        (SuiteApp::Settings, "Luma 设置"),
        (SuiteApp::TaskManager, "Luma 任务管理器"),
        (SuiteApp::Terminal, "Luma 终端"),
    ] {
        if let Some(path) = tool.installed_path() {
            let path = path.to_string_lossy();
            if !out.iter().any(|app| app.path.eq_ignore_ascii_case(&path)) {
                out.push(AppEntry::new(name, path.into_owned()));
            }
        }
    }
    out
}

#[cfg(windows)]
pub(crate) const APP_ID: windows::Win32::Foundation::PROPERTYKEY = windows::Win32::Foundation::PROPERTYKEY {
    fmtid: windows::core::GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
    pid: 5,
};

#[cfg(any(windows, test))]
fn app_item_target(parsing: &str, property: impl FnOnce() -> Option<String>) -> Option<String> {
    let raw = parsing.trim();
    let path = if raw.get(..6).is_some_and(|s| s.eq_ignore_ascii_case("shell:")) {
        raw.to_owned()
    } else {
        format!(r"shell:AppsFolder\{raw}")
    };
    if packaged_id(&path).is_none() && let Some(value) = property() {
        let candidate = format!(r"shell:AppsFolder\{}", value.trim());
        if packaged_id(&candidate).is_some() { return Some(candidate); }
    }
    (!raw.is_empty()).then_some(path)
}

// 只把包族名和清单应用 ID 交给 Windows 的打包应用激活接口。
pub fn packaged_id(path: &str) -> Option<&str> {
    const PREFIX: &str = r"shell:AppsFolder\";
    if !path.get(..PREFIX.len())?.eq_ignore_ascii_case(PREFIX) {
        return None;
    }
    let id = &path[PREFIX.len()..];
    let (family, app) = id.split_once('!')?;
    let (name, publisher) = family.rsplit_once('_')?;
    let valid = |s: &str| !s.is_empty()
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    (id.len() <= 128 && valid(name) && valid(publisher) && valid(app)).then_some(id)
}

// 只接管直接指向“应用”虚拟目录成员的无参数快捷方式。
// 普通桌面程序也能设置 AppUserModelID，不能仅凭该属性改变启动语义。
#[cfg(windows)]
pub fn packaged_shortcut(path: &str) -> Option<String> {
    use windows::{
        core::{HSTRING, Interface},
        Win32::{
            System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistFile, STGM_READ},
            UI::{Shell::{FOLDERID_AppsFolder, ILIsParent, IShellLinkDataList, IShellLinkW,
                SHGetKnownFolderIDList, SHGetNameFromIDList, SIGDN_PARENTRELATIVEPARSING,
                SLDF_RUNAS_USER, ShellLink}, WindowsAndMessaging::SW_SHOWNORMAL},
        },
    };
    if !local_shortcut(path) {return None;}
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = link.cast().ok()?;
        file.Load(&HSTRING::from(path), STGM_READ).ok()?;
        let flags = link.cast::<IShellLinkDataList>().ok()?.GetFlags().ok()?;
        if flags & SLDF_RUNAS_USER.0 as u32 != 0 || link.GetShowCmd().ok()? != SW_SHOWNORMAL {
            return None;
        }
        let mut arguments = [0u16; 2];
        link.GetArguments(&mut arguments).ok()?;
        if arguments[0] != 0 {return None;}
        let pidl = link.GetIDList().ok()?;
        if pidl.is_null() {return None;}
        let target = (|| {
            let parent = SHGetKnownFolderIDList(&FOLDERID_AppsFolder, 0, None).ok()?;
            if parent.is_null() {return None;}
            let direct = ILIsParent(parent, pidl, true).as_bool();
            CoTaskMemFree(Some(parent.cast()));
            if !direct {return None;}
            let text = SHGetNameFromIDList(pidl, SIGDN_PARENTRELATIVEPARSING).ok()?;
            if text.is_null() {return None;}
            let id = text.to_string().ok();
            CoTaskMemFree(Some(text.0.cast()));
            let path = app_item_target(&id?, || None)?;
            packaged_id(&path)?;
            Some(path)
        })();
        CoTaskMemFree(Some(pidl.cast()));
        target
    }
}

pub fn local_shortcut(path: &str) -> bool {
    path.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && path.get(1..3) == Some(":\\") && !path[3..].contains([':', '"', '\0'])
        && path.get(path.len().saturating_sub(4)..).is_some_and(|s|s.eq_ignore_ascii_case(".lnk"))
}

#[cfg(test)]
#[test]
fn only_direct_local_shortcuts_are_candidates() {
    assert!(local_shortcut(r"D:\应用\计算器.LNK"));
    for path in [r"\\server\share\app.lnk",r"app.lnk",r"C:\app.lnk:other.lnk",
        r"C:\app.exe",r"shell:AppsFolder\Any_A!App",r"C:\foo.lnk /a"] {
        assert!(!local_shortcut(path));
    }
}

#[cfg(all(test,windows))]
#[test]
#[ignore = "仅隔离客机创建应用快捷方式样本"]
fn packaged_shortcut_guest() {
    use windows::{core::{HSTRING,w},Win32::{
        System::Com::{CLSCTX_INPROC_SERVER,CoCreateInstance,CoInitializeEx,CoTaskMemFree,
            CoUninitialize,COINIT_APARTMENTTHREADED,IPersistFile},
        UI::Shell::{IShellLinkW,ShellLink,SHParseDisplayName},
    }};
    use windows::core::Interface;
    let dir=std::env::var_os("LUMA_LINK_LAB").map(std::path::PathBuf::from).unwrap();
    assert_eq!(dir,std::path::PathBuf::from(r"C:\uwp54"));
    let path=dir.join("settings.lnk");
    let target=r"shell:AppsFolder\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";
    unsafe {
        CoInitializeEx(None,COINIT_APARTMENTTHREADED).ok().unwrap();
        {
            let link:IShellLinkW=CoCreateInstance(&ShellLink,None,CLSCTX_INPROC_SERVER).unwrap();
            let mut pidl=std::ptr::null_mut();
            SHParseDisplayName(&HSTRING::from(target),None,&mut pidl,0,None).unwrap();
            link.SetIDList(pidl).unwrap();
            CoTaskMemFree(Some(pidl.cast()));
            let file:IPersistFile=link.cast().unwrap();
            let save=|| file.Save(&HSTRING::from(path.as_os_str()),true).unwrap();
            save();
            assert!(packaged_shortcut(path.to_str().unwrap()).is_some_and(|p|p.eq_ignore_ascii_case(target)));
            link.SetArguments(w!("--keep-original")).unwrap();
            save();
            assert!(packaged_shortcut(path.to_str().unwrap()).is_none());
            link.SetArguments(w!("")).unwrap();
            save();
        }
        CoUninitialize();
    }
}

#[cfg(windows)]
fn elevated_host() -> Option<bool> {
    use windows::Win32::{
        Foundation::{CloseHandle, HANDLE},
        Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    let mut token = HANDLE::default();
    let mut info = TOKEN_ELEVATION::default();
    let mut size = 0;
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let result = GetTokenInformation(token, TokenElevation,
            Some(std::ptr::addr_of_mut!(info).cast()), std::mem::size_of_val(&info) as u32, &mut size);
        let _ = CloseHandle(token);
        result.ok()?;
    }
    Some(info.TokenIsElevated != 0)
}

#[cfg(windows)]
fn launch_registered_entry(id: &str, check: impl Fn() -> windows::core::Result<()>) -> windows::core::Result<()> {
    use windows::{
        Management::Deployment::PackageManager,
        Win32::{
            Foundation::{ERROR_NOT_FOUND, E_FAIL, E_INVALIDARG},
            System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        },
        core::{Error, HSTRING},
    };
    let (family, _) = id.split_once('!').ok_or_else(|| Error::from_hresult(E_INVALIDARG))?;
    unsafe { RoInitialize(RO_INIT_MULTITHREADED)?; }
    let result = (|| {
        check()?;
        let packages = PackageManager::new()?.FindPackagesByUserSecurityIdPackageFamilyName(
            &HSTRING::new(), &HSTRING::from(family))?;
        for package in packages {
            check()?;
            let Ok(entries) = package.GetAppListEntriesAsync().and_then(|op| op.join()) else { continue };
            for entry in entries {
                if !entry.AppUserModelId().is_ok_and(|value| value.to_string_lossy().eq_ignore_ascii_case(id)) {
                    continue;
                }
                check()?;
                return if entry.LaunchAsync()?.join()? { Ok(()) } else { Err(Error::from_hresult(E_FAIL)) };
            }
        }
        Err(Error::from_hresult(ERROR_NOT_FOUND.to_hresult()))
    })();
    unsafe { RoUninitialize(); }
    result
}

#[cfg(windows)]
fn unavailable_manager(hr: windows::core::HRESULT) -> bool {
    use windows::Win32::Foundation::{
        REGDB_E_CLASSNOTREG, CLASS_E_CLASSNOTAVAILABLE, CO_E_SERVER_EXEC_FAILURE, E_NOINTERFACE,
    };
    [REGDB_E_CLASSNOTREG, CLASS_E_CLASSNOTAVAILABLE, CO_E_SERVER_EXEC_FAILURE, E_NOINTERFACE].contains(&hr)
}

#[cfg(windows)]
fn activate_with_manager(id: &str, check: impl Fn() -> windows::core::Result<()>) -> windows::core::Result<u32> {
    use windows::{
        core::{HSTRING, PCWSTR, Error},
        Win32::{
            Foundation::E_UNEXPECTED,
            System::Com::{CoAllowSetForegroundWindow, CoCreateInstance, CLSCTX_LOCAL_SERVER, CLSCTX_INPROC_SERVER},
            UI::Shell::{IApplicationActivationManager, ApplicationActivationManager, AO_NOERRORUI},
        },
    };
    let report = |stage: &str, err: Error| {
        crate::log_input_event("app_activate", &format!("stage={stage} hr=0x{:08X}", err.code().0));
        err
    };
    // 调用方在工作线程初始化 COM，激活时不附带用户参数。
    let create = |context| unsafe {
        CoCreateInstance::<_, IApplicationActivationManager>(&ApplicationActivationManager, None, context)
    };
    let manager = match create(CLSCTX_LOCAL_SERVER) {
        Ok(manager) => {
            if let Err(e) = unsafe { CoAllowSetForegroundWindow(&manager, None) } {
                let _ = report("foreground", e);
            }
            manager
        }
        Err(err) if unavailable_manager(err.code()) => {
            let _ = report("create", err);
            create(CLSCTX_INPROC_SERVER).map_err(|e| report("create_local", e))?
        }
        Err(err) => return Err(report("create", err)),
    };
    // 创建管理器本身也可能跨过超时或桌面宿主切换。
    check()?;
    let pid = unsafe { manager.ActivateApplication(&HSTRING::from(id), PCWSTR::null(), AO_NOERRORUI) }
        .map_err(|e| report("activate", e))?;
    if pid == 0 {
        return Err(report("process", Error::from_hresult(E_UNEXPECTED)));
    }
    crate::log_input_event("app_activate", &format!("stage=opened pid={pid}"));
    Ok(pid)
}

#[cfg(windows)]
pub fn calculator_registered() -> windows::core::Result<bool> {
    use windows::{core::w, Win32::{Foundation::ERROR_INSUFFICIENT_BUFFER,
        Storage::Packaging::Appx::GetPackagesByPackageFamily}};
    let (mut count, mut len) = (0, 0);
    let status = unsafe { GetPackagesByPackageFamily(
        w!("Microsoft.WindowsCalculator_8wekyb3d8bbwe"), &mut count, None, &mut len, None
    ) };
    if status != ERROR_INSUFFICIENT_BUFFER { status.ok()?; }
    Ok(count != 0)
}

#[cfg(windows)]
fn retry_entry(hr: windows::core::HRESULT) -> bool {
    use windows::Win32::Foundation::{E_APPLICATION_MANAGER_NOT_RUNNING, E_APPLICATION_NOT_REGISTERED};
    unavailable_manager(hr) || hr.0 as u32 == 0x87B20C15
        || [E_APPLICATION_MANAGER_NOT_RUNNING, E_APPLICATION_NOT_REGISTERED].contains(&hr)
}

// WinRT 只返回启动结果，无进程标识时跳过窗口跟踪。
#[cfg(windows)]
pub fn activate_packaged_app(path: &str) -> windows::core::Result<Option<u32>> {
    activate_packaged_until(path, None)
}

#[cfg(windows)]
fn check_launch_time(deadline: Option<std::time::Instant>) -> windows::core::Result<()> {
    if deadline.is_some_and(|t| std::time::Instant::now() >= t) {
        return Err(windows::core::Error::from_hresult(windows::core::HRESULT::from_win32(1460)));
    }
    Ok(())
}

#[cfg(windows)]
pub fn activate_packaged_until(path: &str, deadline: Option<std::time::Instant>) -> windows::core::Result<Option<u32>> {
    activate_packaged_guarded(path, deadline, || true)
}

#[cfg(windows)]
pub fn activate_packaged_guarded(
    path: &str,
    deadline: Option<std::time::Instant>,
    current: impl Fn() -> bool + Send + 'static,
) -> windows::core::Result<Option<u32>> {
    let check = move || {
        check_launch_time(deadline)?;
        if !current() {
            return Err(windows::core::Error::from_hresult(windows::core::HRESULT::from_win32(1223)));
        }
        Ok(())
    };
    check()?;
    use windows::{Win32::Foundation::{E_INVALIDARG, E_UNEXPECTED}, core::Error};
    let id = packaged_id(path).ok_or_else(|| Error::from_hresult(E_INVALIDARG))?;
    if crate::input_log::is_input_log_enabled() {
        let shell = !unsafe { windows::Win32::UI::WindowsAndMessaging::GetShellWindow() }.0.is_null();
        crate::log_input_event("app_activate", &format!(
            "stage=request shell={shell} managed={} elevated={:?}", crate::shell_launcher::active(), elevated_host()));
    }
    match activate_with_manager(id, &check) {
        Ok(pid) => Ok(Some(pid)),
        Err(err) if retry_entry(err.code()) => {
            check()?;
            let id = id.to_owned();
            let result = std::thread::Builder::new().name("luma-app-entry".into())
                .spawn(move || launch_registered_entry(&id, check))
                .ok().and_then(|t| t.join().ok())
                .unwrap_or_else(|| Err(Error::from_hresult(E_UNEXPECTED)));
            match result {
                Ok(()) => {
                    crate::log_input_event("app_activate", "stage=entry_opened");
                    Ok(None)
                }
                Err(e) => {
                    crate::log_input_event("app_activate", &format!("stage=entry hr=0x{:08X}", e.code().0));
                    // 注册入口查询失败时保留原始桌面激活错误，便于判断宿主兼容性。
                    if matches!(err.code().0 as u32, 0x87B20C15 | 0x80270257 | 0x80270254) { Err(err) } else { Err(e) }
                }
            }
        }
        Err(err) => Err(err),
    }
}

#[cfg(windows)]
pub fn launch_app_path(path: &str) {
    let owned = path.to_string();
    let _ = std::thread::Builder::new()
        .name("luma-launch-app".to_string())
        .spawn(move || {
            use windows::core::{w, HSTRING};
            use windows::Win32::{
                System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
                UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
            };
            unsafe {
                let co = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let shortcut=co.is_ok().then(||packaged_shortcut(&owned)).flatten();
                let target=shortcut.as_deref().unwrap_or(&owned);
                if packaged_id(target).is_some() {
                    if co.is_ok() {
                        let _ = activate_packaged_app(target);
                    } else {
                        crate::log_input_event("app_activate", &format!("stage=com hr=0x{:08X}", co.0));
                    }
                } else {
                    let file = HSTRING::from(owned.as_str());
                    let res = ShellExecuteW(None, w!("open"), &file, None, None, SW_SHOWNORMAL);
                    if (res.0 as isize) <= 32 {
                        crate::log_input_event("app_activate", &format!("stage=shell code={}", res.0 as isize));
                    }
                }
                if co.is_ok() { CoUninitialize(); }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packaged_apps_prefer_exact_identifier_over_shell_alias() {
        let id = "Microsoft.WindowsStore_8wekyb3d8bbwe!App";
        let store = format!(r"shell:AppsFolder\{id}");
        for alias in ["", "Store", r"::{sample}\Store", r"shell:AppsFolder\Store"] {
            assert_eq!(app_item_target(alias, || Some(id.into())).as_ref(), Some(&store));
        }
        assert_eq!(app_item_target(id, || panic!()), Some(store.clone()));
        assert_eq!(app_item_target(&store, || panic!()), Some(store));
    }

    #[test]
    fn shell_desktop_items_keep_their_route_and_reject_invalid_property_values() {
        let invalid = || Some("Acme_xyz!App --args".into());
        assert_eq!(app_item_target("", invalid), None);
        assert_eq!(app_item_target("Desktop.Item", invalid).as_deref(), Some(r"shell:AppsFolder\Desktop.Item"));
        assert_eq!(app_item_target("shell:ControlPanelFolder", || None).as_deref(), Some("shell:ControlPanelFolder"));
    }

    #[cfg(windows)]
    #[test]
    fn stale_host_and_elapsed_deadline_reject_before_dispatch() {
        let cancelled = activate_packaged_guarded("", None, || false).unwrap_err();
        assert_eq!(cancelled.code(), windows::core::HRESULT::from_win32(1223));
        let expired = activate_packaged_guarded("", Some(std::time::Instant::now()), || true).unwrap_err();
        assert_eq!(expired.code(), windows::core::HRESULT::from_win32(1460));
    }

    #[cfg(windows)]
    #[test]
    fn entry_retry_excludes_denied_ambiguous_and_successful_activations() {
        use windows::Win32::Foundation::{CO_E_SERVER_EXEC_FAILURE, E_ACCESSDENIED, E_FAIL, E_UNEXPECTED, S_OK};
        assert!(retry_entry(windows::core::HRESULT(0x87B20C15u32 as i32)));
        assert!(retry_entry(CO_E_SERVER_EXEC_FAILURE));
        use windows::Win32::Foundation::{E_APPLICATION_MANAGER_NOT_RUNNING, E_APPLICATION_NOT_REGISTERED, E_APPLICATION_ACTIVATION_TIMED_OUT};
        assert!(retry_entry(E_APPLICATION_MANAGER_NOT_RUNNING));
        assert!(retry_entry(E_APPLICATION_NOT_REGISTERED));
        for hr in [E_ACCESSDENIED, E_FAIL, E_UNEXPECTED, S_OK, E_APPLICATION_ACTIVATION_TIMED_OUT] {
            assert!(!retry_entry(hr));
        }
    }

    #[test]
    fn packaged_app_paths_only_accept_one_aumid() {
        assert_eq!(packaged_id(r"SHELL:appsfolder\Acme.News_xyz123!App"), Some("Acme.News_xyz123!App"));
        for path in [
            r"shell:AppsFolder\Ordinary.Desktop", r"shell:AppsFolder\Bad!Name",
            r"shell:AppsFolder\Acme_123!App!X", r"shell:AppsFolder\Acme_123!App --foo",
            r"shell:AppsFolder\Acme_123!App\foo", r"Acme_123!App", "桌面路径",
        ] {
            assert!(packaged_id(path).is_none(), "{path}");
        }
    }

    #[test]
    fn scans_lnk_and_skips_uninstallers() {
        let dir = std::env::temp_dir().join(format!("my_shell_apps_test_{}", std::process::id()));
        let sub = dir.join("Tools");
        fs::create_dir_all(&sub).unwrap();
        fs::write(dir.join("Notepad.lnk"), b"").unwrap();
        fs::write(sub.join("Visual Studio Code.lnk"), b"").unwrap();
        fs::write(sub.join("Uninstall Tool.lnk"), b"").unwrap();
        fs::write(sub.join("readme.txt"), b"").unwrap();

        let mut found = Vec::new();
        scan_directory_for_apps(&dir, &mut found, 0);
        let names: Vec<&str> = found.iter().map(|e| e.name.as_str()).collect();
        assert!(names.contains(&"Notepad"));
        assert!(names.contains(&"Visual Studio Code"));
        assert!(!names.contains(&"Uninstall Tool"));
        assert_eq!(found.len(), 2);

        let _ = fs::remove_dir_all(&dir);
    }
}
