use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupAppEntry {
    pub name: String,
    pub command: String,
    pub is_hkcu: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InstalledAppEntry {
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub uninstall_cmd: String,
    pub display_icon: String,
    pub install_location: String,
    pub system_component: bool,
    pub install_date: Option<u32>,
    pub estimated_kib: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProxyState {
    pub enabled: bool,
    pub server: String,
}
pub fn luma_config_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("LumaShell");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn shell_config_path() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("LumaShell")
        .join("config.json")
}

pub fn files_config_path() -> PathBuf {
    luma_config_dir().join("luma-files-config.json")
}

pub fn read_json_object(path: &PathBuf) -> serde_json::Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .filter(|v| v.is_object())
        .unwrap_or_else(|| serde_json::json!({}))
}

pub(crate) fn write_json_atomic(path: &std::path::Path, val: &serde_json::Value) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("settings.{}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec_pretty(val)?)?;
    std::fs::rename(tmp, path)?;
    if serde_json::from_slice::<serde_json::Value>(&std::fs::read(path)?)? != *val {
        return Err(std::io::Error::other("配置回读与写入不一致，请刷新"));
    }
    Ok(())
}

fn config_for_update(path: &std::path::Path, shell: bool) -> std::io::Result<serde_json::Value> {
    let stored = match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(&bytes)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::Map::new(),
        Err(e) => return Err(e),
    };
    let mut value = if shell {
        serde_json::to_value(shell_protocol::ShellConfig::default())?
    } else {
        serde_json::json!({})
    };
    value.as_object_mut().unwrap().extend(stored);
    Ok(value)
}

pub fn save_rgb(rgb: u32) -> std::io::Result<()> {
    if rgb > 0xffffff { return Err(std::io::ErrorKind::InvalidInput.into()); }
    let path = luma_config_dir().join("luma-ui-tokens.json");
    let mut data = config_for_update(&path, false)?;
    if let Some(map)=data.as_object_mut(){map.remove("accent_idx");}
    data["accent_rgb"] = serde_json::json!(rgb);
    commit_colors(&path, &data)
}

pub fn save_surface(index: Option<usize>) -> std::io::Result<()> {
    let path = luma_config_dir().join("luma-ui-tokens.json");
    let mut data = config_for_update(&path, false)?;
    apply_surface(&mut data, index)?;
    commit_colors(&path, &data)
}

fn apply_surface(data: &mut serde_json::Value, index: Option<usize>) -> std::io::Result<()> {
    if index.is_some_and(|i| i >= luma_ui::theme::SURFACES.len()) {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "底色不存在"));
    }
    data["surface_idx"] = serde_json::json!(index.unwrap_or(0));
    if index.is_none() && let Some(map) = data.as_object_mut() {
        map.remove("accent_idx");
        map.remove("accent_rgb");
    }
    Ok(())
}

#[test]
fn surface_preserves_accent_until_explicit_reset() {
    let mut tokens = serde_json::json!({"accent_idx":14,"ripple_strength":0.25,"other":true});
    apply_surface(&mut tokens, Some(0)).unwrap();
    assert_eq!(tokens["accent_idx"], 14);
    apply_surface(&mut tokens, Some(4)).unwrap();
    assert_eq!(tokens["accent_idx"], 14);
    assert!(apply_surface(&mut tokens, Some(usize::MAX)).is_err());
    assert_eq!(tokens["surface_idx"], 4);
    apply_surface(&mut tokens, None).unwrap();
    assert_eq!(tokens, serde_json::json!({"surface_idx":0,"ripple_strength":0.25,"other":true}));
}

fn commit_colors(path: &std::path::Path, data: &serde_json::Value) -> std::io::Result<()> {
    write_json_atomic(path, data)?;
    luma_ui::theme::reload_colors();
    broadcast_reload_message("LumaShell.ReloadColors");
    Ok(())
}

pub fn mutate_shell_config(
    mutate: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>),
) -> std::io::Result<()> {
    let path = shell_config_path();
    let mut val = config_for_update(&path, true)?;
    mutate(val.as_object_mut().unwrap());
    serde_json::from_value::<shell_protocol::ShellConfig>(val.clone())?;
    write_json_atomic(&path, &val)?;
    broadcast_reload_message("LumaShell.ReloadShellConfig");
    Ok(())
}

pub fn mutate_files_config(
    mutate: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>),
) -> std::io::Result<()> {
    try_mutate_files_config(|obj| {
        mutate(obj);
        Ok(())
    })
}

fn with_config_lock(path: &std::path::Path, update: impl FnOnce() -> std::io::Result<()>) -> std::io::Result<()> {
    let lock = path.with_extension("lock");
    let start = std::time::Instant::now();
    let guard = loop {
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&lock) {
            Ok(file) => break file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists
                && start.elapsed() < std::time::Duration::from_millis(500) => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            Err(e) => return Err(e),
        }
    };
    let result = update();
    drop(guard);
    std::fs::remove_file(lock)?;
    result
}

pub fn try_mutate_files_config(
    mutate: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let path = files_config_path();
    if let Some(dir) = path.parent() { std::fs::create_dir_all(dir)?; }
    let mirror = path.with_file_name("context-menu-config.json");
    update_files_at(&path, &mirror, mutate)?;
    broadcast_reload_message("LumaShell.ReloadFilesConfig");
    Ok(())
}

fn update_files_at(
    path: &std::path::Path,
    mirror: &std::path::Path,
    mutate: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>) -> std::io::Result<()>,
) -> std::io::Result<()> {
    // 先锁主配置再锁菜单镜像，在锁内重读后只替换本次编辑的字段。
    with_config_lock(path, || {
        let mut val = config_for_update(path, false)?;
        let old = val.get("context_menu").cloned();
        let obj = val.as_object_mut().unwrap();
        if obj.get("context_menu").is_some_and(|cm| !cm.is_object()) {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        mutate(obj)?;
        if let Some(cm) = val.get("context_menu") && old.as_ref() != Some(cm) {
            return with_config_lock(mirror, || {
                write_json_atomic(mirror, cm)?;
                if let Err(e) = write_json_atomic(path, &val) {
                    let primary = config_for_update(path, false)?;
                    let fallback = serde_json::json!({});
                    write_json_atomic(mirror, primary.get("context_menu").unwrap_or(&fallback))?;
                    return Err(e);
                }
                Ok(())
            });
        }
        write_json_atomic(path, &val)
    })
}

#[test]
fn first_config_includes_required_shell_fields() {
    let path = std::env::temp_dir().join(format!("luma-nonexistent-{}-config", std::process::id()));
    let mut cfg = config_for_update(&path, true).unwrap();
    cfg["topbar_bottom"] = serde_json::json!(true);
    assert!(
        serde_json::from_value::<shell_protocol::ShellConfig>(cfg)
            .unwrap()
            .topbar_bottom
    );
}

#[cfg(windows)]
fn broadcast_reload_message(name: &str) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, PostMessageW, RegisterWindowMessageW,
    };
    use windows::core::PCWSTR;
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let msg = RegisterWindowMessageW(PCWSTR(wide.as_ptr()));
        if msg != 0 {
            let _ = PostMessageW(Some(HWND_BROADCAST), msg, WPARAM(0), LPARAM(0));
        }
    }
}

#[cfg(not(windows))]
fn broadcast_reload_message(_name: &str) {}

#[cfg(windows)]
pub fn launch_uninstall(cmdline: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::UI::Shell::CommandLineToArgvW;
    use windows::core::PCWSTR;
    if cmdline.trim().is_empty() {
        return Err("程序未提供卸载命令".into());
    }
    let wide: Vec<u16> = cmdline.trim().encode_utf16().chain([0]).collect();
    let mut n = 0;
    let args = unsafe {
        let ptr = CommandLineToArgvW(PCWSTR(wide.as_ptr()), &mut n);
        if ptr.is_null() {
            return Err("卸载命令无法识别".into());
        }
        let items = std::slice::from_raw_parts(ptr, n as usize)
            .iter()
            .map(|p| p.to_string())
            .collect::<Result<Vec<_>, _>>();
        let _ = LocalFree(Some(HLOCAL(ptr.cast())));
        items.map_err(|e| e.to_string())?
    };
    let (program, params) = args.split_first().ok_or("卸载命令为空")?;
    std::process::Command::new(program)
        .args(params)
        .creation_flags(0x08000000)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(windows)]
pub fn read_system_proxy() -> Result<ProxyState, String> {
    use windows::Win32::System::Registry::*;
    use windows::core::w;
    let path = w!(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings");
    let mut value = 0u32;
    let mut size = 4;
    let mut buf = [0u16; 2048];
    let mut len = 4096;
    unsafe {
        let result = RegGetValueW(
            HKEY_CURRENT_USER,
            path,
            w!("ProxyEnable"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        );
        if result.is_err() && result != windows::Win32::Foundation::ERROR_FILE_NOT_FOUND {
            return Err("无法读取当前用户代理状态".into());
        }
        let result = RegGetValueW(
            HKEY_CURRENT_USER,
            path,
            w!("ProxyServer"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut len),
        );
        if result.is_err() && result != windows::Win32::Foundation::ERROR_FILE_NOT_FOUND {
            return Err("无法读取代理地址".into());
        }
    }
    let server = String::from_utf16_lossy(buf.split(|&ch| ch == 0).next().unwrap_or_default());
    Ok(ProxyState {
        enabled: value != 0,
        server,
    })
}
#[cfg(windows)]
pub fn set_system_proxy_enabled(enabled: bool) -> Result<(), String> {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, RegCloseKey, RegOpenKeyExW,
        RegSetValueExW,
    };
    use windows::core::w;
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings"),
            Some(0),
            KEY_SET_VALUE,
            &mut hkey,
        )
        .is_ok()
        {
            let v: u32 = if enabled { 1 } else { 0 };
            let bytes = v.to_le_bytes();
            let ok =
                RegSetValueExW(hkey, w!("ProxyEnable"), Some(0), REG_DWORD, Some(&bytes)).is_ok();
            let _ = RegCloseKey(hkey);

            if !ok {
                return Err("当前用户无法修改代理设置".into());
            }
            use windows::Win32::Networking::WinInet::*;
            for option in [INTERNET_OPTION_SETTINGS_CHANGED, INTERNET_OPTION_REFRESH] {
                InternetSetOptionW(None, option, None, 0)
                    .map_err(|e| format!("配置已写入，通知应用失败 · {e}"))?;
            }
            if read_system_proxy()?.enabled != enabled {
                return Err("代理开关回读不一致".into());
            }
            return Ok(());
        }
    }
    Err("无法打开代理设置".into())
}
#[cfg(windows)]
pub fn list_startup_apps() -> Vec<StartupAppEntry> {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_EXPAND_SZ, REG_SZ, RegCloseKey,
        RegEnumValueW, RegOpenKeyExW,
    };
    use windows::core::PCWSTR;
    let mut out = Vec::new();
    let sub: Vec<u16> = r"Software\Microsoft\Windows\CurrentVersion\Run"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    for (root, is_hkcu) in [(HKEY_CURRENT_USER, true), (HKEY_LOCAL_MACHINE, false)] {
        unsafe {
            let mut hkey = HKEY::default();
            if RegOpenKeyExW(root, PCWSTR(sub.as_ptr()), Some(0), KEY_READ, &mut hkey).is_err() {
                continue;
            }
            let mut idx = 0u32;
            loop {
                let mut name_buf = [0u16; 256];
                let mut name_len = name_buf.len() as u32;
                let mut data_buf = [0u16; 1024];
                let mut data_bytes = (data_buf.len() * 2) as u32;
                let mut kind = 0u32;
                let res = RegEnumValueW(
                    hkey,
                    idx,
                    Some(windows::core::PWSTR(name_buf.as_mut_ptr())),
                    &mut name_len,
                    None,
                    Some(&mut kind),
                    Some(data_buf.as_mut_ptr() as *mut u8),
                    Some(&mut data_bytes),
                );
                if res == windows::Win32::Foundation::ERROR_MORE_DATA {
                    idx += 1;
                    continue;
                }
                if res.is_err() {
                    break;
                }
                idx += 1;
                if kind == REG_SZ.0 || kind == REG_EXPAND_SZ.0 {
                    let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
                    let words = (data_bytes as usize / 2).min(data_buf.len());
                    let end = data_buf[..words]
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(words);
                    let cmd = String::from_utf16_lossy(&data_buf[..end])
                        .trim()
                        .to_string();
                    if !name.is_empty() {
                        out.push(StartupAppEntry {
                            name,
                            command: cmd,
                            is_hkcu,
                        });
                    }
                }
            }
            let _ = RegCloseKey(hkey);
        }
    }
    out.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
    });
    out
}

#[cfg(not(windows))]
pub fn list_startup_apps() -> Vec<StartupAppEntry> {
    Vec::new()
}

#[cfg(windows)]
pub fn remove_hkcu_startup_app(name: &str) -> bool {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, RegCloseKey, RegDeleteValueW, RegOpenKeyExW,
    };
    use windows::core::{PCWSTR, w};
    let wname: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Run"),
            Some(0),
            KEY_SET_VALUE,
            &mut hkey,
        )
        .is_ok()
        {
            let ok = RegDeleteValueW(hkey, PCWSTR(wname.as_ptr())).is_ok();
            let _ = RegCloseKey(hkey);
            return ok;
        }
    }
    false
}

#[cfg(not(windows))]
pub fn remove_hkcu_startup_app(_name: &str) -> bool {
    false
}

#[cfg(any(windows, test))]
fn installer_key(guid: &str) -> Option<String> {
    let mut out = String::with_capacity(32);
    let mut fields = guid.strip_prefix('{')?.strip_suffix('}')?.split('-');
    for (i, size) in [8, 4, 4, 4, 12].into_iter().enumerate() {
        let field = fields.next()?;
        if field.len() != size || !field.bytes().all(|x| x.is_ascii_hexdigit()) {
            return None;
        }
        if i < 3 {
            out.extend(field.chars().rev());
        } else {
            for pair in field.as_bytes().chunks_exact(2) {
                out.push(pair[1] as char);
                out.push(pair[0] as char);
            }
        }
    }
    if fields.next().is_some() {
        return None;
    }
    out.make_ascii_uppercase();
    Some(out)
}

#[test]
fn installer_product_code_maps_only_canonical_guids() {
    assert_eq!(
        installer_key("{12345678-abcd-1357-2468-0123456789ab}").as_deref(),
        Some("87654321DCBA753142861032547698BA")
    );
    assert!(installer_key("{12345678-abcd-1357-2468-0123456789ab-}").is_none());
    assert!(installer_key(r"Software\Products").is_none());
}

#[cfg(any(windows, test))]
fn install_date(value: &str) -> Option<u32> {
    let text = value.trim();
    let raw = text.as_bytes();
    let date = match raw.len() {
        8 => text.to_owned(),
        10 if matches!(raw[4], b'-' | b'/') && raw[4] == raw[7] => text.replace(['-', '/'], ""),
        _ => return None,
    };
    if date.len() != 8 || !date.bytes().all(|c| c.is_ascii_digit()) { return None; }
    let value = date.parse::<u32>().ok()?;
    let (year, month, day) = (value / 10000, value / 100 % 100, value % 100);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let last = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    (year >= 1601 && (1..=last).contains(&day)).then_some(value)
}

#[test]
fn installed_date_validates_calendar_without_guessing_locale() {
    for date in ["20240229", "2024-02-29", "2024/02/29"] {
        assert_eq!(install_date(date), Some(20240229));
    }
    for date in ["", "00000000", "20230229", "19000229", "20261301", "20260431", "11/01/2025", "2024-02/29"] {
        assert_eq!(install_date(date), None);
    }
}

#[cfg(windows)]
pub fn list_installed_apps() -> Vec<InstalledAppEntry> {
    use std::collections::HashSet;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_EXPAND_SZ, REG_SZ, RegCloseKey,
        RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW,
    };
    use windows::core::{PCWSTR, w};
    fn query_str(hkey: HKEY, name: PCWSTR) -> String {
        let mut buf = [0u16; 512];
        let mut bsz = (buf.len() * 2) as u32;
        let mut kind = REG_SZ;
        unsafe {
            if RegQueryValueExW(
                hkey,
                name,
                None,
                Some(&mut kind),
                Some(buf.as_mut_ptr() as *mut u8),
                Some(&mut bsz),
            )
            .is_ok()
                && matches!(kind, REG_SZ | REG_EXPAND_SZ)
                && bsz.is_multiple_of(2)
            {
                let words = (bsz as usize / 2).min(buf.len());
                let end = buf[..words].iter().position(|&c| c == 0).unwrap_or(words);
                return String::from_utf16_lossy(&buf[..end]).trim().to_string();
            }
        }
        String::new()
    }
    fn installer_icon(product: &str) -> String {
        let Some(id) = installer_key(product) else {
            return String::new();
        };
        let key = format!(r"Software\Classes\Installer\Products\{id}");
        let wide: Vec<u16> = key.encode_utf16().chain(Some(0)).collect();
        for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            let mut handle = HKEY::default();
            unsafe {
                if RegOpenKeyExW(root, PCWSTR(wide.as_ptr()), Some(0), KEY_READ, &mut handle)
                    .is_ok()
                {
                    let value = query_str(handle, w!("ProductIcon"));
                    let _ = RegCloseKey(handle);
                    if !value.is_empty() {
                        return value;
                    }
                }
            }
        }
        String::new()
    }
    fn dword(key: HKEY, name: PCWSTR) -> Option<u32> {
        use windows::Win32::System::Registry::{RRF_RT_REG_DWORD, RegGetValueW};
        let mut value = 0u32;
        let mut len = 4;
        let ok = unsafe {
            RegGetValueW(
                key,
                None,
                name,
                RRF_RT_REG_DWORD,
                None,
                Some(std::ptr::from_mut(&mut value).cast()),
                Some(&mut len),
            )
        }
        .is_ok();
        (ok && len == 4).then_some(value)
    }
    fn is_component(key: HKEY) -> bool {
        dword(key, w!("SystemComponent"))
            .map_or_else(|| query_str(key, w!("SystemComponent")) == "1", |value| value == 1)
    }
    let roots: [(HKEY, &str); 3] = [
        (
            HKEY_LOCAL_MACHINE,
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
    ];
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (root, sub_str) in roots {
        let sub_w: Vec<u16> = sub_str.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let mut hroot = HKEY::default();
            if RegOpenKeyExW(root, PCWSTR(sub_w.as_ptr()), Some(0), KEY_READ, &mut hroot).is_err() {
                continue;
            }
            let mut idx = 0u32;
            loop {
                let mut kbuf = [0u16; 256];
                let mut klen = kbuf.len() as u32;
                if RegEnumKeyExW(
                    hroot,
                    idx,
                    Some(windows::core::PWSTR(kbuf.as_mut_ptr())),
                    &mut klen,
                    None,
                    None,
                    None,
                    None,
                )
                .is_err()
                {
                    break;
                }
                idx += 1;
                let mut hsub = HKEY::default();
                if RegOpenKeyExW(hroot, PCWSTR(kbuf.as_ptr()), Some(0), KEY_READ, &mut hsub)
                    .is_err()
                {
                    continue;
                }
                let name = query_str(hsub, w!("DisplayName"));
                let uninstall_cmd = query_str(hsub, w!("UninstallString"));
                let publisher = query_str(hsub, w!("Publisher"));
                let version = query_str(hsub, w!("DisplayVersion"));
                let mut display_icon = query_str(hsub, w!("DisplayIcon"));
                let system_component = is_component(hsub);
                let install_date = install_date(&query_str(hsub, w!("InstallDate")));
                let estimated_kib = dword(hsub, w!("EstimatedSize"))
                    .or_else(|| query_str(hsub, w!("EstimatedSize")).parse::<u32>().ok())
                    .filter(|&size| size != 0 && size != u32::MAX);
                if display_icon.is_empty()
                    && klen == 38
                    && !name.is_empty()
                    && !uninstall_cmd.is_empty()
                {
                    display_icon =
                        installer_icon(&String::from_utf16_lossy(&kbuf[..klen as usize]));
                }
                let install_location = query_str(hsub, w!("InstallLocation"));
                let _ = RegCloseKey(hsub);
                if !name.is_empty()
                    && !uninstall_cmd.is_empty()
                    && seen.insert((name.to_lowercase(), version.clone(), uninstall_cmd.clone()))
                {
                    out.push(InstalledAppEntry {
                        name,
                        publisher,
                        version,
                        uninstall_cmd,
                        display_icon,
                        install_location,
                        system_component,
                        install_date,
                        estimated_kib,
                    });
                }
            }
            let _ = RegCloseKey(hroot);
        }
    }
    out.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
    });
    out
}

#[cfg(not(windows))]
pub fn list_installed_apps() -> Vec<InstalledAppEntry> {
    Vec::new()
}

#[cfg(windows)]
pub fn paste() -> Option<String> {
    use windows::Win32::{
        Foundation::HGLOBAL,
        System::{DataExchange::*, Memory::*},
    };
    unsafe {
        OpenClipboard(None).ok()?;
        let text = (|| {
            let mem = HGLOBAL(GetClipboardData(13).ok()?.0);
            let len = (GlobalSize(mem) / 2).min(256);
            let ptr = GlobalLock(mem).cast::<u16>();
            if ptr.is_null() {
                return None;
            }
            let buf = std::slice::from_raw_parts(ptr, len);
            let text =
                String::from_utf16_lossy(buf.split(|&ch| ch == 0).next().unwrap_or_default());
            let _ = GlobalUnlock(mem);
            Some(text)
        })();
        let _ = CloseClipboard();
        text
    }
}

#[cfg(windows)]
pub fn copy(text: &str) -> bool {
    use windows::Win32::{
        Foundation::{GlobalFree, HANDLE},
        System::{DataExchange::*, Memory::*},
    };
    if text.is_empty() {
        return false;
    }
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = wide.len() * 2;
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let ok = (|| {
            EmptyClipboard().ok()?;
            let mem = GlobalAlloc(GMEM_MOVEABLE, bytes).ok()?;
            let ptr = GlobalLock(mem).cast::<u16>();
            if ptr.is_null() {
                let _ = GlobalFree(Some(mem));
                return None;
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            let _ = GlobalUnlock(mem);
            if SetClipboardData(13, Some(HANDLE(mem.0))).is_err() {
                let _ = GlobalFree(Some(mem));
                return None;
            }
            Some(())
        })()
        .is_some();
        let _ = CloseClipboard();
        ok
    }
}

#[test]
fn preserves_existing_takeover_and_unknown_fields() {
    let dir = std::env::temp_dir().join(format!(
        "settings-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let path = dir.join("fixture.json");
    write_json_atomic(
        &path,
        &serde_json::json!({"takeover_desktop":false,"takeover_win_i":true,"other":["x"]}),
    )
    .unwrap();
    let mut cfg = config_for_update(&path, true).unwrap();
    cfg["topbar_bottom"] = serde_json::json!(true);
    write_json_atomic(&path, &cfg).unwrap();
    let read = read_json_object(&path);
    assert_eq!(read["other"][0], "x");
    assert_eq!(read["topbar_bottom"], true);
    assert_eq!(read["takeover_desktop"], false);
    assert_eq!(read["takeover_win_i"], true);
    std::fs::write(&path, "{").unwrap();
    assert!(config_for_update(&path, true).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"{");
}
