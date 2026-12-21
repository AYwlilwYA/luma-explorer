//! 读取 Windows 文件关联并管理 Luma 内的打开方式。
#[path = "open_with_catalog.rs"]
mod catalog;
pub use catalog::{Program, Destination, installed, pick, recent, record_success, preferred, remember_allowed};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, RPC_E_CHANGED_MODE, S_OK},
        Storage::FileSystem::{FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW},
        System::{Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED}, Registry::*},
        UI::Shell::*,
    },
    core::{GUID, HSTRING, PCWSTR, PWSTR},
};

type Result<T> = std::result::Result<T, String>;
const STORE: &str = r"Software\LumaShell\DocumentHandlers";
const INVALID: &str = "仅支持普通文档、图片和媒体文件";
const STALE: &str = "所选程序已不可用，请重新选择";

pub fn normalized(ext: &str) -> Result<String> {
    let ext = ext.trim();
    let ext = ext.strip_prefix('.').unwrap_or(ext);
    if !(1..=32).contains(&ext.len()) || !ext.bytes().all(|v| v.is_ascii_alphanumeric()) {
        return Err("请输入单个扩展名，例如 .txt".into());
    }
    let ext = ext.to_ascii_lowercase();
    if matches!(ext.as_str(), "exe" | "com" | "bat" | "cmd" | "msi" | "msp" | "scr" | "dll"
        | "vbs" | "vbe" | "ps1" | "psm1" | "psd1" | "ps1xml" | "js" | "jse" | "mjs"
        | "cjs" | "sh" | "py" | "pyw" | "pl" | "rb" | "jar" | "hta" | "wsf" | "wsh" | "reg"
        | "lnk" | "url" | "website" | "pif" | "cpl" | "msc" | "scf" | "appref") {
        return Err(INVALID.into());
    }
    Ok(format!(".{ext}"))
}

fn document(ext: &str) -> bool {
    matches!(ext, ".txt" | ".log" | ".md" | ".ini" | ".csv" | ".tsv" | ".json" | ".yaml" | ".yml"
        | ".toml" | ".xml" | ".rtf" | ".pdf" | ".docx" | ".dotx" | ".xlsx" | ".xltx"
        | ".pptx" | ".ppsx" | ".odt" | ".ods" | ".odp" | ".bmp" | ".jpg" | ".jpeg" | ".png"
        | ".gif" | ".tif" | ".tiff" | ".webp" | ".avif" | ".heic" | ".ico" | ".wav" | ".mp3"
        | ".mp4" | ".avi" | ".mov" | ".mkv" | ".flac" | ".m4a" | ".wmv" | ".webm")
}

struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) { unsafe { let _ = RegCloseKey(self.0); } }
}

fn key(write: bool) -> Result<Option<Key>> {
    let mut key = HKEY::default();
    let access = if write { KEY_SET_VALUE } else { KEY_QUERY_VALUE };
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(STORE), None, access, &mut key) };
    if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND { return Ok(None); }
    status.ok().map_err(|e| e.to_string())?;
    Ok(Some(Key(key)))
}

fn saved(ext: &str) -> Result<Option<String>> {
    let Some(key) = key(false)? else { return Ok(None); };
    let mut value = vec![0u16; 65_536];
    let mut bytes = std::mem::size_of_val(value.as_slice()) as u32;
    let status = unsafe {
        RegGetValueW(key.0, PCWSTR::null(), &HSTRING::from(ext), RRF_RT_REG_SZ, None,
            Some(value.as_mut_ptr().cast()), Some(&mut bytes))
    };
    if status == ERROR_FILE_NOT_FOUND { return Ok(None); }
    if !status.is_ok() || bytes < 2 || bytes > 131_072 || bytes % 2 != 0 { return Err("打开方式记录无效，请清除后重试".into()); }
    String::from_utf16(&value[..bytes as usize / 2 - 1]).map(Some).map_err(|_| STALE.into())
}

pub fn clear(ext: &str) -> Result<()> {
    let ext = normalized(ext)?;
    if let Some(key) = key(true)? {
        let status = unsafe { RegDeleteValueW(key.0, &HSTRING::from(ext.as_str())) };
        if status != ERROR_FILE_NOT_FOUND { status.ok().map_err(|e| e.to_string())?; }
    }
    if saved(&ext)?.is_some() { return Err("打开方式清除失败，请重试".into()); }
    tracing::debug!(action = "clear", "luma document handler");
    Ok(())
}

struct Apartment(bool);
impl Apartment {
    fn init() -> Result<Self> {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr == RPC_E_CHANGED_MODE { return Ok(Self(false)); }
        hr.ok().map_err(|e| e.to_string())?;
        Ok(Self(true))
    }
}
impl Drop for Apartment {
    fn drop(&mut self) { if self.0 { unsafe { CoUninitialize(); } } }
}

fn string_and_free(ptr: PWSTR) -> Option<String> {
    if ptr.is_null() { return None; }
    unsafe {
        let text = ptr.to_string().ok();
        CoTaskMemFree(Some(ptr.0.cast()));
        text
    }
}

fn known(id: &GUID) -> Option<PathBuf> {
    let name = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT_PATH, None) }.ok()?;
    string_and_free(name).map(PathBuf::from)
}

struct App {
    id: String,
    label: String,
    path: PathBuf,
}

// 仅匹配系统目录和程序目录中的固定文档程序，不解析注册命令。
fn approved(path: &Path, roots: &[(&str, PathBuf)]) -> Option<App> {
    let name = path.to_str()?;
    let (base, relative) = roots.iter().find_map(|(base, root)| {
        let root = root.to_str()?;
        if !name.get(..root.len())?.eq_ignore_ascii_case(root) { return None; }
        let relative = name.get(root.len()..)?.strip_prefix('\\')?;
        Some((*base, relative.to_ascii_lowercase()))
    })?;
    let (id, title) = match (base, relative.as_str()) {
        ("system" | "windows", "notepad.exe") => ("notepad", "记事本"),
        ("system", "mspaint.exe") => ("paint", "画图"),
        ("program" | "program32", r"windows nt\accessories\wordpad.exe") => ("wordpad", "写字板"),
        ("program" | "program32", r"notepad++\notepad++.exe") => ("notepad-plus", "Notepad++"),
        ("program" | "program32", r"microsoft office\root\office16\winword.exe") => ("word", "Microsoft Word"),
        ("program" | "program32", r"microsoft office\root\office16\excel.exe") => ("excel", "Microsoft Excel"),
        ("program" | "program32", r"microsoft office\root\office16\powerpnt.exe") => ("ppt", "Microsoft PowerPoint"),
        ("program" | "program32", r"adobe\acrobat dc\acrobat\acrobat.exe") => ("acrobat", "Adobe Acrobat"),
        ("program" | "program32", r"adobe\acrobat reader dc\reader\acrord32.exe") => ("reader", "Adobe Acrobat Reader"),
        ("program" | "program32", r"sumatrapdf\sumatrapdf.exe") => ("sumatra", "SumatraPDF"),
        ("program" | "program32", r"windows media player\wmplayer.exe") => ("wmplayer", "Windows Media Player"),
        ("program" | "program32", r"videolan\vlc\vlc.exe") => ("vlc", "VLC"),
        ("program" | "program32", r"libreoffice\program\swriter.exe") => ("writer", "LibreOffice Writer"),
        ("program" | "program32", r"libreoffice\program\scalc.exe") => ("calc", "LibreOffice Calc"),
        ("program" | "program32", r"libreoffice\program\simpress.exe") => ("impress", "LibreOffice Impress"),
        _ => return None,
    };
    Some(App {
        id: format!("{base}.{id}"),
        label: if base == "program32" { format!("{title} (32 位)") } else { title.into() },
        path: path.to_owned(),
    })
}

fn verified(path: &Path) -> bool {
    let Some(name) = path.to_str() else { return false; };
    if !name.as_bytes().get(1..3).is_some_and(|s| s == b":\\") || name[2..].contains(':') {
        return false;
    }
    if unsafe { GetDriveTypeW(&HSTRING::from(&name[..3])) } != 3 { return false; }
    let Ok(metadata) = std::fs::symlink_metadata(path) else { return false; };
    if !metadata.is_file() || metadata.file_attributes() & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_OFFLINE).0 != 0 {
        return false;
    }
    std::fs::canonicalize(path).ok().and_then(|p| p.to_str().map(|s| s.strip_prefix(r"\\?\").unwrap_or(s).eq_ignore_ascii_case(name))).unwrap_or(false)
}

fn applications(ext: &str) -> Result<Vec<App>> {
    if !document(ext) { return Err(INVALID.into()); }
    let _apartment = Apartment::init()?;
    let folders = [("system", FOLDERID_System), ("windows", FOLDERID_Windows),
        ("program", FOLDERID_ProgramFiles), ("program32", FOLDERID_ProgramFilesX86)];
    let roots = folders.iter().filter_map(|(name, id)| known(id).map(|p| (*name, p))).collect::<Vec<_>>();
    let handlers = unsafe { SHAssocEnumHandlers(&HSTRING::from(ext), ASSOC_FILTER_RECOMMENDED) }
        .map_err(|_| "无法获取 Windows 推荐程序".to_string())?;
    let mut apps = Vec::<App>::new();
    for _ in 0..256 {
        let mut fetched = 0;
        let mut slot = [None];
        unsafe { handlers.Next(&mut slot, Some(&mut fetched)) }.map_err(|e| e.to_string())?;
        let [Some(handler)] = slot else { break; };
        if fetched != 1 { break; }
        let Some(name) = unsafe { handler.GetName() }.ok().and_then(string_and_free) else { continue; };
        let Some(app) = approved(Path::new(&name), &roots) else { continue; };
        if !apps.iter().any(|entry| entry.id == app.id) && verified(&app.path) { apps.push(app); }
    }
    apps.sort_by(|a, b| a.label.cmp(&b.label).then(a.id.cmp(&b.id)));
    Ok(apps)
}

pub fn choices(ext: &str) -> Result<Vec<(String, String)>> {
    applications(&normalized(ext)?).map(|apps| apps.into_iter().map(|a| (a.id, a.label)).collect())
}

fn lookup(ext: &str, id: &str) -> Result<App> {
    applications(ext)?.into_iter().find(|app| app.id == id).ok_or_else(|| STALE.into())
}

pub fn select(ext: &str, id: &str) -> Result<()> {
    let ext = normalized(ext)?;
    let app = lookup(&ext, id)?;
    write_record(&ext, &app.id)
}

fn write_record(ext: &str, id: &str) -> Result<()> {
    let payload: Vec<u8> = id.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    if payload.len() > 131_072 || id.contains('\0') { return Err("记录过长或含无效字符".into()); }
    unsafe {
        let mut raw = HKEY::default();
        RegCreateKeyExW(HKEY_CURRENT_USER, &HSTRING::from(STORE), None, PCWSTR::null(),
            REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut raw, None).ok().map_err(|e| e.to_string())?;
        let key = Key(raw);
        RegSetValueExW(key.0, &HSTRING::from(ext), None, REG_SZ, Some(&payload)).ok().map_err(|e| e.to_string())?;
    }
    if saved(ext)?.as_deref() != Some(id) { return Err("打开方式保存失败，请重试".into()); }
    tracing::debug!(action = "select", "luma document handler");
    Ok(())
}

pub fn status(ext: &str) -> Result<(String, Option<String>)> {
    let ext = normalized(ext)?;
    let _apartment = Apartment::init()?;
    let mut buffer = [0u16; 1024];
    let mut size = buffer.len() as u32;
    let hr = unsafe { AssocQueryStringW(ASSOCF_INIT_IGNOREUNKNOWN, ASSOCSTR_FRIENDLYAPPNAME,
        &HSTRING::from(&ext), PCWSTR::null(), Some(PWSTR(buffer.as_mut_ptr())), &mut size) };
    let system = if hr == S_OK && size > 1 && size <= buffer.len() as u32 {
        String::from_utf16_lossy(&buffer[..size as usize - 1])
    } else { "未关联或不可用".into() };
    let local = match saved(&ext) {
        Ok(Some(id)) => Some(catalog::resolve(&ext, &id).map(|app| app.label).unwrap_or_else(|_| "所选程序已不可用".into())),
        Ok(None) => None,
        Err(_) => Some("偏好记录不可用".into()),
    };
    Ok((system, local))
}

// 每次只返回本次重枚举验证过的程序路径，文件引擎再核验文件和程序令牌。
pub fn for_document(file: &Path, selected: Option<&str>) -> Result<Option<PathBuf>> {
    let Some(ext) = file.extension().and_then(|s| s.to_str()).and_then(|s| normalized(s).ok()).filter(|e| document(e))
        else { return if selected.is_some() { Err(INVALID.into()) } else { Ok(None) }; };
    let id = match selected {
        Some(id) => id.to_owned(),
        None => match saved(&ext)? { Some(id) => id, None => return Ok(None) },
    };
    if !verified(file) { return Err("仅对本机普通文件使用 Luma 打开方式".into()); }
    lookup(&ext, &id).map(|app| Some(app.path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_with_extension_is_not_a_command_or_path() {
        assert_eq!(normalized(" .TeXT ").unwrap(), ".text");
        assert_eq!(normalized("XYZ").unwrap(), ".xyz");
        assert!(document(".pdf"));
        assert!(document(".txt"));
        for ext in ["exe", ".CMD", ".Lnk", ".URL", "py", "js", "ps1", "a.b", "C:\\x", "..txt", "txt %1", "."] {
            assert!(normalized(ext).is_err());
        }
        for ext in [".docm", ".exe", ".html", ".cmd", ".ps1", ".bat", ".scf", ".xyz"] {
            assert!(!document(ext));
        }
    }

    #[test]
    fn open_with_rejects_interpreters_templates_and_lookalike_paths() {
        let roots = [("system", PathBuf::from(r"C:\Windows\System32")), ("program", PathBuf::from(r"C:\Program Files"))];
        let app = approved(Path::new(r"C:\WINDOWS\system32\Notepad.exe"), &roots).unwrap();
        assert_eq!(app.id, "system.notepad");
        for path in [r"C:\Windows\System32\cmd.exe", r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
            r"C:\Program Files\Python\python.exe", r"C:\Program FilesOther\SumatraPDF\SumatraPDF.exe",
            r"C:\Windows\System32\notepad.exe --flag", r"C:\Downloads\notepad.exe",
            r"C:\Windows\System32\..\System32\notepad.exe", r"\\server\share\notepad.exe"] {
            assert!(approved(Path::new(path), &roots).is_none());
        }
    }
}
