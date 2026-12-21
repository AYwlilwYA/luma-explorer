use super::*;
use serde::{Deserialize, Serialize};
use std::os::windows::io::AsRawHandle;
use windows::{
    Win32::{
        Foundation::{ERROR_CANCELLED, HANDLE, HWND},
        Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetBinaryTypeW, GetFileInformationByHandle},
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ},
        UI::Shell::Common::COMDLG_FILTERSPEC,
    },
    core::{Interface, w},
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Destination {
    Handler(String),
    Desktop(PathBuf, [u32; 7]),
    Package(String),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Program {
    pub label: String,
    pub destination: Destination,
}

const PREFIX: &str = "v2:";
const KEEP: usize = 8;

fn safe_name(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    !name.is_empty() && name.len() <= 512 && !name.chars().any(char::is_control)
        && !["unins", "uninstall", "卸载", "解除安装", "アンインストール", "setup", "installer", "安装程序", "unwise"]
            .iter().any(|s| name.contains(s))
}

fn safe_program(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let Some(file) = lower.rsplit(['\\', '/']).next().and_then(|s| s.strip_suffix(".exe")) else { return false; };
    safe_name(file) && !matches!(file, "cmd" | "powershell" | "powershell_ise" | "pwsh" | "wt" | "windowsterminal"
        | "conhost" | "rundll32" | "regsvr32" | "regedit" | "reg" | "mshta" | "wscript" | "cscript" | "msiexec"
        | "bash" | "wsl" | "sh" | "zsh" | "node" | "nodejs" | "deno" | "py" | "pyw" | "java" | "javaw"
        | "ruby" | "perl" | "dotnet" | "control" | "explorer" | "update" | "updater" | "repair" | "install"
        | "remove" | "unwise" | "uninst" | "shutdown" | "taskkill" | "format" | "msbuild" | "mmc" | "schtasks"
        | "openwith" | "openwithdialog" | "msiexec32" | "systemsettings" | "luma-files" | "shell-host")
        && !file.starts_with("python") && !file.starts_with("php")
}

fn valid_package(id: &str) -> bool {
    id.len() <= 128 && id.split_once('!').is_some_and(|(package, app)| {
        package.split_once('_').is_some_and(|(name, publisher)| !name.is_empty() && !publisher.is_empty())
            && !app.is_empty() && [package, app].iter().all(|part| part.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)))
    })
}

fn fingerprint(path: &Path) -> Option<[u32; 7]> {
    let name = path.to_str()?;
    if !safe_program(name) || !verified(path) { return None; }
    let mut kind = 0;
    let file = std::fs::File::open(path).ok()?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe {
        GetBinaryTypeW(&HSTRING::from(name), &mut kind).ok()?;
        if !matches!(kind, 0 | 6) { return None; }
        GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info).ok()?;
    }
    Some([info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow,
        info.nFileSizeHigh, info.nFileSizeLow, info.ftLastWriteTime.dwHighDateTime, info.ftLastWriteTime.dwLowDateTime])
}

impl Program {
    pub fn handler(name: &str, label: &str) -> Option<Self> {
        let lower = name.to_lowercase();
        if !safe_name(label) || !safe_name(name) || name.contains('"') { return None; }
        if lower.ends_with(".exe") {
            if !safe_program(name) { return None; }
            if Path::new(name).is_absolute() && !verified(Path::new(name)) { return None; }
        } else if name.contains(['\\', '/', ':']) {
            return None;
        }
        Some(Self { label: label.to_owned(), destination: Destination::Handler(name.to_owned()) })
    }

    fn desktop(path: PathBuf, label: String) -> Option<Self> {
        if !safe_name(&label) { return None; }
        let stamp = fingerprint(&path)?;
        Some(Self { label, destination: Destination::Desktop(path, stamp) })
    }

    pub fn key(&self) -> String {
        match &self.destination {
            Destination::Handler(id) | Destination::Package(id) => id.to_lowercase(),
            Destination::Desktop(path, _) => path.to_string_lossy().to_lowercase(),
        }
    }

    pub fn search_alias(&self) -> String {
        let key = self.key();
        let name = key.rsplit(['\\', '/']).next().unwrap_or_default();
        let known = match self.label.as_str() {
            "记事本" | "Windows 记事本" => "notepad.exe",
            "画图" | "Microsoft 画图" => "mspaint.exe",
            "写字板" => "wordpad.exe",
            "照片" | "Microsoft 照片" => "photos",
            _ => "",
        };
        if known.is_empty() || name.eq_ignore_ascii_case(known) { name.to_owned() }
        else { format!("{name} {known}") }
    }

    pub fn icon(&self) -> Option<(u32, u32, Vec<u8>)> {
        let key = self.key();
        let path = if valid_package(&key) {
            match &self.destination {
                Destination::Package(id) | Destination::Handler(id) => format!(r"shell:AppsFolder\{id}"),
                _ => return None,
            }
        } else if Path::new(&key).is_absolute() && safe_program(&key) {
            key
        } else { return None; };
        let icon = crate::icon_extract::extract_shell_file_icon_bgra(&path)?;
        Some((icon.width, icon.height, icon.bgra_premul))
    }

    pub fn validate(&self) -> bool {
        safe_name(&self.label) && match &self.destination {
            Destination::Handler(name) => Self::handler(name, &self.label).is_some(),
            Destination::Desktop(path, stamp) => fingerprint(path) == Some(*stamp),
            Destination::Package(id) => {
                if !valid_package(id) { return false; }
                let Ok(_com) = Apartment::init() else { return false; };
                unsafe {
                    SHCreateItemFromParsingName::<_, _, IShellItem>(
                        &HSTRING::from(format!(r"shell:AppsFolder\{id}")), None
                    ).is_ok()
                }
            }
        }
    }
}

fn resolve_shortcut(link: &Path) -> Option<PathBuf> {
    if !verified(link) { return None; }
    let shortcut: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let file: IPersistFile = shortcut.cast().ok()?;
    unsafe { file.Load(&HSTRING::from(link.as_os_str()), STGM_READ) }.ok()?;
    let mut buf = vec![0u16; 32_768];
    unsafe { shortcut.GetArguments(&mut buf) }.ok()?;
    if buf[0] != 0 { return None; }
    unsafe { shortcut.GetPath(&mut buf, std::ptr::null_mut(), 0) }.ok()?;
    let end = buf.iter().position(|c| *c == 0)?;
    Some(PathBuf::from(String::from_utf16(&buf[..end]).ok()?))
}

fn registry_application(value: &str, registered_as: &str) -> Option<shell_core::AppEntry> {
    let value = value.trim();
    let path = value.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(value);
    if path.contains(['"', '\0']) || !safe_program(path) || !Path::new(path).is_absolute() { return None; }
    let file = Path::new(path).file_name()?.to_str()?;
    if !file.eq_ignore_ascii_case(registered_as) { return None; }
    let label = Path::new(file).file_stem()?.to_str()?;
    Some(shell_core::AppEntry::new(label, path))
}

fn app_paths(entries: &mut Vec<shell_core::AppEntry>) {
    let mut value = vec![0u16; 32_768];
    let mut seen = std::collections::HashSet::new();
    for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
            let mut handle = HKEY::default();
            let location = w!("Software\\Microsoft\\Windows\\CurrentVersion\\App Paths");
            if unsafe { RegOpenKeyExW(hive, location, None, KEY_READ | view, &mut handle) }.is_err() {
                continue;
            }
            let key = Key(handle);
            for index in 0..8192 {
                let mut buffer = [0u16; 256];
                let mut count = buffer.len() as u32;
                let result = unsafe { RegEnumKeyExW(key.0, index, Some(PWSTR(buffer.as_mut_ptr())), &mut count, None, None, None, None) };
                if result.is_err() { break; }
                let Ok(name) = String::from_utf16(&buffer[..count as usize]) else { continue; };
                if !safe_program(&name) { continue; }
                let mut size = std::mem::size_of_val(value.as_slice()) as u32;
                let result = unsafe { RegGetValueW(
                    key.0, &HSTRING::from(&name), PCWSTR::null(), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
                    None, Some(value.as_mut_ptr().cast()), Some(&mut size),
                ) };
                if result.is_err() || size < 2 || size % 2 != 0 || size as usize > value.len() * 2 { continue; }
                if let Ok(raw) = String::from_utf16(&value[..size as usize / 2 - 1])
                    && let Some(app) = registry_application(&raw, &name)
                    && seen.insert(app.path.to_lowercase())
                {
                    entries.push(app);
                }
            }
        }
    }
}

// 目录只提供程序身份，快捷方式的参数、工作目录和动词均不参与启动。
pub fn installed(mut emit: impl FnMut(Program) -> bool) -> Result<()> {
    let _com = Apartment::init()?;
    let mut entries = crate::scan_start_menu_apps();
    entries.sort_by_cached_key(|app| app.name.to_lowercase());
    app_paths(&mut entries);
    let mut seen = std::collections::HashSet::new();
    for entry in entries {
        if !safe_name(&entry.name) { continue; }
        let item = if let Some(id) = entry.path.strip_prefix(r"shell:AppsFolder\") {
            if !valid_package(id) || !safe_name(id) || id.to_ascii_lowercase().starts_with("windows.immersivecontrolpanel_") { continue; }
            Some(Program { label: entry.name, destination: Destination::Package(id.to_owned()) })
        } else {
            let mut path = PathBuf::from(entry.path);
            if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
                let Some(target) = resolve_shortcut(&path) else { continue; };
                path = target;
            }
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else { continue; };
            let display = match name.to_ascii_lowercase().as_str() {
                "iediagcmd.exe" | "tabtip.exe" | "wabmig.exe" | "mip.exe" | "osk.exe"
                | "magnify.exe" | "narrator.exe" | "charmap.exe" | "isoburn.exe" | "mstsc.exe"
                | "recoverydrive.exe" | "odbcad32.exe" | "systeminfo.exe" | "dfrgui.exe"
                | "cleanmgr.exe" | "msconfig.exe" | "mdsched.exe" | "taskmgr.exe"
                | "luma-settings.exe" | "luma-taskmgr.exe" | "luma-terminal.exe" => continue,
                "mspaint.exe" => "画图".into(),
                "notepad.exe" => "记事本".into(),
                "wordpad.exe" => "写字板".into(),
                "msedge.exe" => "Microsoft Edge".into(),
                "wmplayer.exe" => "Windows Media Player".into(),
                "iexplore.exe" => "Internet Explorer".into(),
                _ => entry.name,
            };
            Program::desktop(path, display)
        };
        if let Some(program) = item && seen.insert(program.key()) && !emit(program) { break; }
    }
    Ok(())
}

pub fn pick(owner: isize) -> Result<Option<Program>> {
    let _com = Apartment::init()?;
    let dialog: IFileOpenDialog = unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }
        .map_err(|e| e.to_string())?;
    let owner = (owner != 0).then_some(HWND(owner as *mut _));
    let result = unsafe {
        dialog.SetTitle(w!("选择此电脑上的应用")).map_err(|e| e.to_string())?;
        dialog.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("应用程序 (*.exe)"), pszSpec: w!("*.exe") }]).map_err(|e| e.to_string())?;
        dialog.SetOptions(FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR
            | FOS_DONTADDTORECENT | FOS_NODEREFERENCELINKS | FOS_STRICTFILETYPES).map_err(|e| e.to_string())?;
        match dialog.Show(owner) {
            Ok(()) => dialog.GetResult().and_then(|item| item.GetDisplayName(SIGDN_FILESYSPATH)),
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
            Err(e) => return Err(e.to_string()),
        }
    };
    let path = PathBuf::from(result.ok().and_then(string_and_free).ok_or(STALE)?);
    let label = path.file_name().ok_or(STALE)?.to_string_lossy().into_owned();
    Program::desktop(path, label).map(Some).ok_or_else(|| "请选择本机有效的应用程序，不能选择命令解释器、安装或卸载程序".into())
}

pub fn remember_allowed(path: &Path) -> bool {
    path.extension().and_then(|v| v.to_str()).and_then(|v| normalized(v).ok()).is_some_and(|v| document(&v))
        && verified(path)
}

fn valid_handler(ext: &str, expected: &str) -> bool {
    let Ok(handlers) = (unsafe { SHAssocEnumHandlers(&HSTRING::from(ext), ASSOC_FILTER_NONE) }) else { return false; };
    for _ in 0..4096 {
        let mut fetched = 0;
        let mut slot = [None];
        if unsafe { handlers.Next(&mut slot, Some(&mut fetched)) }.is_err() || fetched == 0 { break; }
        let [Some(handler)] = slot else { break; };
        if unsafe { handler.GetName() }.ok().and_then(string_and_free)
            .is_some_and(|name| name.eq_ignore_ascii_case(expected)) { return true; }
    }
    false
}

pub(super) fn resolve(ext: &str, id: &str) -> Result<Program> {
    if !document(ext) { return Err(INVALID.into()); }
    let _com = Apartment::init()?;
    if let Some(json) = id.strip_prefix(PREFIX) {
        let program: Program = serde_json::from_str(json).map_err(|_| STALE)?;
        if !program.validate() { return Err(STALE.into()); }
        if let Destination::Handler(name) = &program.destination && !valid_handler(ext, name) {
            return Err(STALE.into());
        }
        Ok(program)
    } else {
        let app = lookup(ext, id)?;
        Program::desktop(app.path, app.label).ok_or_else(|| STALE.into())
    }
}

pub fn preferred(file: &Path) -> Result<Option<Program>> {
    let Some(ext) = file.extension().and_then(|v| v.to_str()).and_then(|v| normalized(v).ok())
        .filter(|v| document(v)) else { return Ok(None); };
    let Some(id) = saved(&ext)? else { return Ok(None); };
    if !verified(file) { return Err(INVALID.into()); }
    resolve(&ext, &id).map(Some)
}

fn recent_records(ext: &str) -> Vec<Program> {
    saved(&format!("recent:{ext}")).ok().flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default()
}

pub fn recent(ext: &str) -> Vec<Program> {
    let Ok(ext) = normalized(ext) else { return Vec::new(); };
    let Ok(_com) = Apartment::init() else { return Vec::new(); };
    recent_records(&ext).into_iter().take(KEEP).filter(Program::validate).collect()
}

fn update_recent(mut records: Vec<Program>, used: &Program) -> Vec<Program> {
    let key = used.key();
    records.retain(|entry| entry.key() != key);
    records.insert(0, used.clone());
    records.truncate(KEEP);
    records
}

pub fn record_success(path: &Path, used: &Program, remember: bool) -> Result<()> {
    let Some(ext) = path.extension().and_then(|v| v.to_str()).and_then(|v| normalized(v).ok())
        else { return if remember { Err(INVALID.into()) } else { Ok(()) }; };
    let _com = Apartment::init()?;
    if !used.validate() { return Err(STALE.into()); }
    let rows = update_recent(recent_records(&ext), used);
    let history = serde_json::to_string(&rows).map_err(|e| e.to_string())?;
    if write_record(&format!("recent:{ext}"), &history).is_err() {
        tracing::debug!(action = "history_write_failed", "luma document handler");
        if !remember { return Err("没有保存应用使用记录".into()); }
    }
    if remember {
        if !remember_allowed(path) { return Err(INVALID.into()); }
        let payload = format!("{PREFIX}{}", serde_json::to_string(used).map_err(|e| e.to_string())?);
        if resolve(&ext, &payload)? != *used { return Err(STALE.into()); }
        write_record(&ext, &payload)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_is_per_program_deduplicated_and_has_no_document_field() {
        let a = Program::handler("Editor.App", "Editor").unwrap();
        let b = Program::handler("Image.App", "Image").unwrap();
        let mut entries = update_recent(vec![], &a);
        entries = update_recent(entries, &b);
        entries = update_recent(entries, &a);
        assert_eq!(entries, vec![a.clone(), b]);
        let encoded = serde_json::to_value(&a).unwrap();
        assert_eq!(encoded.as_object().unwrap().len(), 2);
        assert!(encoded.get("destination").is_some() && encoded.get("label").is_some());
        for n in 0..30 {
            entries = update_recent(entries, &Program::handler(&format!("App.{n}"), "Editor").unwrap());
        }
        assert_eq!(entries.len(), KEEP);
    }

    #[test]
    fn app_paths_only_accept_executables_without_arguments_and_expose_search_aliases() {
        let app = registry_application(r#""C:\Program Files\Viewer\view.exe""#, "View.exe").unwrap();
        assert_eq!(app.path, r"C:\Program Files\Viewer\view.exe");
        for value in [r#""C:\Tools\view.exe" /flag"#, r"C:\Tools\cmd.exe", r"view.exe", r"C:\Tools\other.exe"] {
            assert!(registry_application(value, "view.exe").is_none());
        }
        let app = Program::handler("AppXNotepad", "记事本").unwrap();
        assert!(app.search_alias().contains("notepad.exe"));
        let app = Program::handler("Applications\\View.exe", "阅读器").unwrap();
        assert_eq!(app.search_alias(), "view.exe");
    }

    #[test]
    fn manual_catalog_excludes_installers_commands_and_bad_package_ids() {
        for name in ["cmd.exe", "python3.exe", "pwsh.exe", "Unins000.exe", "AppSetup.exe",
            "editor.exe /debug", "helper.cmd", "app.lnk", "Installer.exe", "powershell.exe", "卸载程序.exe"] {
            assert!(!safe_program(name), "{name}");
        }
        assert!(safe_program(r"C:\Program Files\Editor\Viewer.exe"));
        assert!(valid_package("Microsoft.Windows.Photos_8wekyb3d8bbwe!App"));
        for app in ["script", "abc!Demo", "a_b!App --start", "a_b!App!cmd", "a_b!"] {
            assert!(!valid_package(app));
        }
    }
}

