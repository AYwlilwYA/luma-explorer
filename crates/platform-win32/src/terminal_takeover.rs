//! 当前用户的终端选择和旧系统文件夹背景入口。
use serde::{Deserialize, Serialize};
use std::{path::{Path, PathBuf}, ptr::null_mut};
use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_INSUFFICIENT_BUFFER, ERROR_PATH_NOT_FOUND, HANDLE, WIN32_ERROR},
        Storage::{
            FileSystem::{CommitTransaction, CreateTransaction, RollbackTransaction},
            Packaging::Appx::{GetPackagePathByFullName, GetPackagesByPackageFamily},
        },
        System::Registry::*,
        UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify},
    },
    core::{HSTRING, PCWSTR, PWSTR, w},
};

type Result<T> = std::result::Result<T, String>;
const TERMINAL: &str = "{C7E1EE99-930D-4310-9746-46F1B132B6A2}";
const CONSOLE: &str = "{2EACA947-7F5F-4CFA-BA87-8F7FBEEFBE69}";
const HANDOFF: &str = "6F23DA90-15C5-4203-9DB0-64E73F1B1B00";
const STARTUP: &str = r"Console\%%Startup";
const CLASS: &str = r"Software\Classes\CLSID\{C7E1EE99-930D-4310-9746-46F1B132B6A2}";
const SERVER: &str = r"Software\Classes\CLSID\{C7E1EE99-930D-4310-9746-46F1B132B6A2}\LocalServer32";
const MENU: &str = r"Software\Classes\Directory\Background\shell\LumaTerminal";
const COMMAND: &str = r"Software\Classes\Directory\Background\shell\LumaTerminal\command";
const STORE: &str = r"Software\LumaShell\TerminalTakeover";
const RECORD: &str = "RestoreV1";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
enum Mode { Default, Folder }

fn mode_for(build: u32, revision: u32) -> Mode {
    if build >= 22621 || (build == 19045 && revision >= 3031) {
        Mode::Default
    } else {
        Mode::Folder
    }
}

fn mode() -> Mode {
    static MODE: std::sync::OnceLock<Mode> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| {
        let version = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        let value = |name| query(HKEY_LOCAL_MACHINE, version, name, None).ok().flatten();
        let build = value("CurrentBuildNumber").and_then(|v| v.text()?.parse().ok()).unwrap_or(0);
        let revision = value("UBR").and_then(|v| {
            (v.0 == REG_DWORD.0).then_some(u32::from_le_bytes(v.1.try_into().ok()?))
        }).unwrap_or(0);
        mode_for(build, revision)
    })
}

pub fn description() -> String {
    match mode() {
        Mode::Default => "当前用户默认终端，需 Windows Terminal 1.17 或更高版本。",
        Mode::Folder => "兼容模式，仅添加文件夹右键入口，不更改系统默认终端。",
    }.into()
}

fn executable(root: &Path) -> Result<String> {
    if !root.is_absolute() { return Err("终端安装路径必须为绝对路径".into()); }
    let path = std::path::absolute(root.join("luma-terminal.exe")).map_err(|e| e.to_string())?;
    let path = path.to_str().ok_or("终端安装路径无法表示")?;
    let path = path.strip_prefix(r"\\?\").unwrap_or(path);
    let bytes = path.as_bytes();
    if !bytes.first().is_some_and(u8::is_ascii_alphabetic) || bytes.get(1..3) != Some(b":\\")
        || path.contains(['"', '\0', '%']) {
        return Err("请将终端安装在本地且不含百分号的路径中".into());
    }
    Ok(path.into())
}

fn compatible_package(full_name: &str) -> bool {
    let mut parts = full_name.split('_');
    if parts.next() != Some("Microsoft.WindowsTerminal") { return false; }
    let Some(version) = parts.next() else { return false; };
    let mut numbers = version.split('.').map(|v| v.parse::<u16>().ok());
    matches!((numbers.next(), numbers.next()), (Some(Some(major)), Some(Some(minor))) if (major, minor) >= (1, 17))
        && parts.next() == Some("x64") && parts.next() == Some("")
        && parts.next() == Some("8wekyb3d8bbwe") && parts.next().is_none()
}

fn packaged_console(path: &Path) -> bool {
    if !path.join("OpenConsole.exe").is_file() || !path.join("OpenConsoleProxy.dll").is_file() {
        return false;
    }
    std::fs::read_to_string(path.join("AppxManifest.xml")).is_ok_and(|s| {
        let text = s.to_ascii_uppercase();
        text.contains(CONSOLE.trim_matches(['{', '}'])) && text.contains(HANDOFF)
    })
}

// 只查询当前用户注册的稳定版终端及其控制台代理。
fn has_console_package() -> bool {
    unsafe {
        let family = w!("Microsoft.WindowsTerminal_8wekyb3d8bbwe");
        let (mut count, mut len) = (0, 0);
        if GetPackagesByPackageFamily(family, &mut count, None, &mut len, None) != ERROR_INSUFFICIENT_BUFFER
            || !(1..=128).contains(&count) || !(1..=65536).contains(&len) {
            return false;
        }
        let mut names = vec![PWSTR::null(); count as usize];
        let mut buffer = vec![0u16; len as usize];
        if !GetPackagesByPackageFamily(family, &mut count, Some(names.as_mut_ptr()),
            &mut len, Some(PWSTR(buffer.as_mut_ptr()))).is_ok() { return false; }
        for name in names.into_iter().take(count as usize) {
            if name.is_null() || !name.to_string().is_ok_and(|s| compatible_package(&s)) { continue; }
            let mut path = vec![0u16; 32768];
            let mut size = path.len() as u32;
            if GetPackagePathByFullName(PCWSTR(name.0), &mut size, Some(PWSTR(path.as_mut_ptr()))).is_ok()
                && size > 1 && size as usize <= path.len()
                && let Ok(path) = String::from_utf16(&path[..size as usize - 1])
                && packaged_console(Path::new(&path))
            {
                return true;
            }
        }
    }
    false
}

// 静态检查 x64 组件和交接符号，不加载 DLL 或启动终端。
fn check_component(path: PathBuf, symbols: &[&str]) -> Result<()> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let missing = || format!("缺少或不兼容的 {name}，请重新安装 Luma");
    let file = std::fs::File::open(&path).map_err(|_| missing())?;
    let mut data = Vec::new();
    use std::io::Read;
    file.take(32 * 1024 * 1024 + 1).read_to_end(&mut data).map_err(|_| missing())?;
    let header = data.get(60..64).and_then(|s| s.try_into().ok()).map(u32::from_le_bytes)
        .ok_or_else(missing)? as usize;
    if data.len() > 32 * 1024 * 1024 || !data.starts_with(b"MZ")
        || !data.get(header..).is_some_and(|s| s.starts_with(b"PE\0\0\x64\x86"))
        || !symbols.iter().all(|s| data.windows(s.len()).any(|bytes| bytes == s.as_bytes())) {
        return Err(missing());
    }
    Ok(())
}

fn dependencies(root: &Path, mode: Mode) -> Result<()> {
    check_component(root.join("luma-terminal.exe"), if mode == Mode::Default { &["--terminal-handoff"] } else { &["--cwd"] })?;
    check_component(root.join("OpenConsole.exe"), &[])?;
    if mode == Mode::Default {
        check_component(root.join("luma-handoff.dll"), &["LumaInitProxy\0", "LumaFinishProxy\0", "LumaReceive\0"])?;
        check_component(root.join("conpty.dll"), &["ConptyPackPseudoConsole\0", "ConptyResizePseudoConsole\0",
            "ConptyReleasePseudoConsole\0", "ConptyClosePseudoConsole\0"])?;
        if !has_console_package() {
            return Err("需要当前用户安装带控制台交接接口的 x64 Windows Terminal 稳定版 1.17 或更高版本".into());
        }
    } else {
        check_component(root.join("conpty.dll"), &[])?;
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Value(u32, Vec<u8>);

impl Value {
    fn string(text: &str) -> Self {
        Self(REG_SZ.0, text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect())
    }

    fn text(&self) -> Option<String> {
        if self.0 != REG_SZ.0 || self.1.len() % 2 != 0 { return None; }
        let units: Vec<_> = self.1.chunks_exact(2).map(|v| u16::from_le_bytes([v[0], v[1]])).collect();
        String::from_utf16(units.strip_suffix(&[0]).unwrap_or(&units)).ok()
    }
}

struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) { unsafe { let _ = RegCloseKey(self.0); } }
}

fn reg(status: WIN32_ERROR) -> Result<()> {
    status.ok().map_err(|e| format!("终端配置访问失败，{e}"))
}

fn open(root: HKEY, path: &str, tx: Option<HANDLE>) -> Result<Option<Key>> {
    let mut key = HKEY::default();
    let path = HSTRING::from(path);
    let status = unsafe {
        match tx {
            None => RegOpenKeyExW(root, &path, None, KEY_READ, &mut key),
            Some(handle) => RegOpenKeyTransactedW(root, &path, None, KEY_READ, &mut key, handle, None),
        }
    };
    if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND { return Ok(None); }
    reg(status)?;
    Ok(Some(Key(key)))
}

fn query(root: HKEY, path: &str, name: &str, tx: Option<HANDLE>) -> Result<Option<Value>> {
    let Some(key) = open(root, path, tx)? else { return Ok(None); };
    let name = HSTRING::from(name);
    let mut ty = REG_VALUE_TYPE::default();
    let mut len = 0;
    unsafe {
        let status = RegQueryValueExW(key.0, &name, None, Some(&mut ty), None, Some(&mut len));
        if status == ERROR_FILE_NOT_FOUND { return Ok(None); }
        reg(status)?;
        let limit = if path == STORE { 128 * 1024 } else { 4096 };
        if len > limit { return Err("终端配置过大，已保留现状".into()); }
        let mut bytes = vec![0u8; len as usize];
        reg(RegQueryValueExW(key.0, &name, None, Some(&mut ty), Some(bytes.as_mut_ptr()), Some(&mut len)))?;
        bytes.truncate(len as usize);
        Ok(Some(Value(ty.0, bytes)))
    }
}

struct Transaction(HANDLE);
impl Drop for Transaction {
    fn drop(&mut self) { unsafe { let _ = CloseHandle(self.0); } }
}

impl Transaction {
    fn begin() -> Result<Self> {
        unsafe { CreateTransaction(null_mut(), null_mut(), 0, 0, 0, 15000, PCWSTR::null()) }
            .map(Self).map_err(|e| format!("无法启动终端设置事务，{e}"))
    }

    fn finish(self, result: Result<()>) -> Result<()> {
        let result = result.and_then(|_| unsafe { CommitTransaction(self.0) }
            .map_err(|e| format!("终端配置提交失败，{e}")));
        if result.is_err() {
            let _ = unsafe { RollbackTransaction(self.0) };
        }
        result
    }

    fn write(&self, path: &str, name: &str, value: Option<&Value>) -> Result<()> {
        let mut key = HKEY::default();
        let path = HSTRING::from(path);
        let name = HSTRING::from(name);
        unsafe {
            reg(RegCreateKeyTransactedW(HKEY_CURRENT_USER, &path, None, PCWSTR::null(),
                REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut key, None, self.0, None))?;
            let key = Key(key);
            match value {
                Some(Value(ty, bytes)) => reg(RegSetValueExW(key.0, &name, None, REG_VALUE_TYPE(*ty), Some(bytes))),
                None => reg(RegDeleteValueW(key.0, &name)),
            }
        }
    }

    fn remove_if_empty(&self, path: &str) -> Result<()> {
        let Some(key) = open(HKEY_CURRENT_USER, path, Some(self.0))? else { return Ok(()); };
        let (mut keys, mut values) = (0, 0);
        unsafe {
            reg(RegQueryInfoKeyW(key.0, None, None, None, Some(&mut keys), None,
                None, Some(&mut values), None, None, None, None))?;
            drop(key);
            if keys == 0 && values == 0 {
                reg(RegDeleteKeyTransactedW(HKEY_CURRENT_USER, &HSTRING::from(path), 0, None, self.0, None))?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct Backup {
    executable: String,
    mode: Mode,
    defaults: [Option<Value>; 2],
    startup_existed: bool,
}

impl Backup {
    fn owned_by(&self, path: &str) -> bool {
        self.executable.eq_ignore_ascii_case(path)
    }

    fn encode(&self) -> Result<Value> {
        serde_json::to_vec(self).map(|data| Value(REG_BINARY.0, data)).map_err(|e| e.to_string())
    }

    fn decode(value: Value) -> Result<Self> {
        if value.0 != REG_BINARY.0 { return Err("终端恢复记录类型无效".into()); }
        serde_json::from_slice(&value.1).map_err(|_| "终端恢复记录已损坏，保留当前配置".into())
    }
}

fn backup(tx: Option<HANDLE>) -> Result<Option<Backup>> {
    query(HKEY_CURRENT_USER, STORE, RECORD, tx)?.map(Backup::decode).transpose()
}

#[derive(Clone)]
struct Entry(&'static str, &'static str, Value);

fn entries(mode: Mode, exe: &str) -> Vec<Entry> {
    let item = |path, name, text: &str| Entry(path, name, Value::string(text));
    match mode {
        Mode::Default => vec![
            item(SERVER, "", &format!(r#""{exe}" --terminal-handoff"#)),
            item(SERVER, "ServerExecutable", exe),
            item(STARTUP, "DelegationConsole", CONSOLE),
            item(STARTUP, "DelegationTerminal", TERMINAL),
        ],
        Mode::Folder => vec![
            item(COMMAND, "", &format!(r#""{exe}" --cwd "%V\.""#)),
            item(MENU, "", "在 Luma 终端中打开"),
            item(MENU, "Icon", &format!(r#""{exe}",0"#)),
        ],
    }
}

fn observe(entries: &[Entry], tx: Option<HANDLE>) -> Result<Vec<Option<Value>>> {
    entries.iter().map(|e| query(HKEY_CURRENT_USER, e.0, e.1, tx)).collect()
}

fn matches_all(entries: &[Entry], current: &[Option<Value>]) -> bool {
    entries.len() == current.len() && entries.iter().zip(current).all(|(entry, value)| value.as_ref() == Some(&entry.2))
}

// 其他安装更换服务器时保留整组；外部选择新的终端时保留其配对控制台。
fn restored(saved: &Backup, current: &[Option<Value>]) -> Vec<Option<Value>> {
    let entries = entries(saved.mode, &saved.executable);
    let mut after = current.to_vec();
    let endpoint_count = if saved.mode == Mode::Default { 2 } else { 1 };
    if current.iter().zip(&entries).take(endpoint_count)
        .any(|(v, e)| v.as_ref().is_some_and(|v| v != &e.2)) {
        return after;
    }
    for (i, entry) in entries.iter().enumerate() {
        if current[i].as_ref() != Some(&entry.2) { continue; }
        if entry.0 == STARTUP {
            if current[3].as_ref() == Some(&entries[3].2) {
                after[i] = saved.defaults[i - 2].clone();
            }
        } else {
            after[i] = None;
        }
    }
    after
}

fn legacy(root: &Path, path: &str, tx: Option<HANDLE>) -> Result<Option<Backup>> {
    let file = root.join("luma-terminal-restore.json");
    if !file.is_file() || mode() != Mode::Default { return Ok(None); }
    let list = entries(Mode::Default, path);
    if !matches_all(&list,&observe(&list,tx)?) { return Ok(None); }
    let data = std::fs::read(&file).map_err(|e|e.to_string())?;
    let saved: serde_json::Value = serde_json::from_slice(&data).map_err(|e|e.to_string())?;
    let auto = "{00000000-0000-0000-0000-000000000000}";
    if saved["DelegationConsole"] != auto || saved["DelegationTerminal"] != auto {
        return Err("原终端配置不匹配，已保留当前设置".into());
    }
    Ok(Some(Backup { executable: path.to_string(),mode: Mode::Default,
         defaults:[Some(Value::string(auto)),Some(Value::string(auto))],startup_existed:true }))
}

fn apply(tx: &Transaction, path: &str, kind: Mode, enabled: bool) -> Result<()> {
    let mut existing = backup(Some(tx.0))?;
    if existing.is_none() && let Some(root)=Path::new(path).parent() {
        existing=legacy(root,path,Some(tx.0))?;
    }
    if existing.as_ref().is_some_and(|saved| !saved.owned_by(path)) {
        return if enabled { Err("另一个 Luma 安装已管理终端，请先从原安装关闭".into()) } else { Ok(()) };
    }
    let actual = existing.as_ref().map_or(kind, |saved| saved.mode);
    let exe = existing.as_ref().map_or(path, |b| b.executable.as_str());
    let entries = entries(actual, exe);
    let before = observe(&entries, Some(tx.0))?;
    let after = if enabled {
        if let Some(saved) = &existing {
            if saved.mode == kind && matches_all(&entries, &before) { return Ok(()); }
            if kind != Mode::Default || saved.mode != kind || !matches_all(&entries[..2], &before[..2]) {
                return Err("终端入口已由其他安装或程序修改，已保留当前配置".into());
            }
            // 用户重新选择 Luma 时将外部新选择作为下一次还原目标。
            let targets = restored(saved, &before);
            let rebased = Backup {
                executable: saved.executable.clone(), mode: kind,
                defaults: [targets[2].clone(), targets[3].clone()],
                startup_existed: saved.startup_existed,
            };
            tx.write(STORE, RECORD, Some(&rebased.encode()?))?;
        } else {
            let key = if kind == Mode::Default { CLASS } else { MENU };
            if open(HKEY_CURRENT_USER, key, Some(tx.0))?.is_some()
                || open(HKEY_LOCAL_MACHINE, key, None)?.is_some() {
                return Err("已有其他安装注册了该终端入口，已保留原配置".into());
            }
            let mut saved = Backup {
                executable: path.into(), mode: kind, defaults: [None, None], startup_existed: false,
            };
            if kind == Mode::Default {
                saved.defaults = [before[2].clone(), before[3].clone()];
                saved.startup_existed = open(HKEY_CURRENT_USER, STARTUP, Some(tx.0))?.is_some();
            }
            tx.write(STORE, RECORD, Some(&saved.encode()?))?;
        }
        entries.iter().map(|entry| Some(entry.2.clone())).collect()
    } else if let Some(saved) = &existing {
        restored(saved, &before)
    } else {
        return Ok(());
    };
    for (i, entry) in entries.iter().enumerate() {
        if before[i] != after[i] {
            if query(HKEY_CURRENT_USER, entry.0, entry.1, Some(tx.0))? != before[i] {
                return Err("终端配置已变更，请刷新后重试".into());
            }
            tx.write(entry.0, entry.1, after[i].as_ref())?;
        }
    }
    if observe(&entries, Some(tx.0))? != after {
        return Err("终端配置复核失败，已取消更改".into());
    }
    if !enabled {
        let keys = if actual == Mode::Default { [SERVER, CLASS] } else { [COMMAND, MENU] };
        for key in keys { tx.remove_if_empty(key)?; }
        if existing.as_ref().is_some_and(|s| s.mode == Mode::Default && !s.startup_existed) {
            tx.remove_if_empty(STARTUP)?;
        }
        tx.write(STORE, RECORD, None)?;
        tx.remove_if_empty(STORE)?;
    }
    Ok(())
}

pub fn read(root: &Path) -> Result<bool> {
    let Some(saved) = backup(None)? else {
        return Ok(legacy(root,&executable(root)?,None)?.is_some());
    };
    if !saved.owned_by(&executable(root)?) || saved.mode != mode() { return Ok(false); }
    let entries = entries(saved.mode, &saved.executable);
    Ok(matches_all(&entries, &observe(&entries, None)?))
}

pub fn set(root: &Path, enabled: bool) -> Result<()> {
    let saved = backup(None)?;
    let path = executable(root)?;
    if !enabled && saved.is_none() && legacy(root,&path,None)?.is_none() { return Ok(()); }
    if saved.as_ref().is_some_and(|b| !b.owned_by(&path)) {
        return if enabled { Err("此终端入口已由其他安装管理".into()) } else { Ok(()) };
    }
    let kind = mode();
    if enabled { dependencies(root, kind)?; }
    let tx = Transaction::begin()?;
    let result = apply(&tx, &path, kind, enabled);
    let result = tx.finish(result);
    tracing::debug!(?kind, enabled, committed = result.is_ok(), "terminal takeover");
    result?;
    if saved.as_ref().map_or(kind, |b| b.mode) == Mode::Folder {
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None); }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\Program Files\Luma\luma-terminal.exe";

    fn setup(mode: Mode) -> (Backup, Vec<Option<Value>>) {
        let saved = Backup {
            executable: EXE.into(),
            mode,
            defaults: [Some(Value(REG_BINARY.0, vec![0, 9, 0, 2])), None],
            startup_existed: true,
        };
        let current = entries(mode, EXE).into_iter().map(|entry| Some(entry.2)).collect();
        (saved, current)
    }

    #[test]
    fn terminal_takeover_versions_and_package_dependencies() {
        assert_eq!(mode_for(17763, 9999), Mode::Folder);
        assert_eq!(mode_for(19045, 3030), Mode::Folder);
        assert_eq!(mode_for(19045, 3031), Mode::Default);
        assert_eq!(mode_for(22000, 5000), Mode::Folder);
        assert_eq!(mode_for(22621, 0), Mode::Default);
        assert_eq!(mode_for(26100, 0), Mode::Default);
        let package = "Microsoft.WindowsTerminal_1.17.0.0_x64__8wekyb3d8bbwe";
        assert!(compatible_package(package));
        assert!(!compatible_package(&package.replace("1.17", "1.16")));
        assert!(!compatible_package(&package.replace("x64", "x86")));
        assert!(!compatible_package(&package.replace("Terminal_", "TerminalPreview_")));
    }

    #[test]
    fn terminal_takeover_folder_command_does_not_set_defaults() {
        let fields = entries(Mode::Folder, EXE);
        assert!(fields.iter().all(|e| e.0 == MENU || e.0 == COMMAND));
        assert_eq!(fields[0].2.text().unwrap(), format!(r#""{EXE}" --cwd "%V\.""#));
        let (saved, before) = setup(Mode::Folder);
        assert!(restored(&saved, &before).iter().all(Option::is_none));
        let mut other = before;
        other[0] = Some(Value::string("external"));
        assert_eq!(restored(&saved, &other), other);
    }

    #[test]
    fn terminal_takeover_owns_only_the_installation_it_recorded() {
        let (saved, _) = setup(Mode::Default);
        let record = Backup::decode(saved.encode().unwrap()).unwrap();
        assert!(record.owned_by(EXE));
        assert!(!record.owned_by(r"D:\Other\luma-terminal.exe"));
        assert!(Backup::decode(Value::string("invalid")).is_err());
        assert!(Backup::decode(Value(REG_BINARY.0, vec![1, 2])).is_err());
        let fields = entries(Mode::Default, EXE);
        assert_eq!(fields[0].2.text().unwrap(), format!(r#""{EXE}" --terminal-handoff"#));
        assert_eq!(fields[1].2.text().as_deref(), Some(EXE));
        assert!(CLASS.ends_with(TERMINAL));
        assert!(SERVER.starts_with(CLASS));
    }

    #[test]
    fn terminal_takeover_restores_raw_types_and_absent_values() {
        let (saved, current) = setup(Mode::Default);
        let saved = Backup::decode(saved.encode().unwrap()).unwrap();
        let after = restored(&saved, &current);
        assert_eq!(after, vec![None, None, Some(Value(REG_BINARY.0, vec![0, 9, 0, 2])), None]);
        assert!(matches_all(&entries(Mode::Default, EXE), &current));
        assert!(!matches_all(&entries(Mode::Default, EXE), &after));
    }

    #[test]
    fn terminal_takeover_preserves_foreign_overrides_and_endpoint() {
        let (saved, mut current) = setup(Mode::Default);
        current[2] = Some(Value::string("external-console"));
        let after = restored(&saved, &current);
        assert_eq!(after[2], current[2]);
        assert_eq!(after[3], None);
        current[3] = Some(Value::string("external-terminal"));
        let after = restored(&saved, &current);
        assert_eq!(&after[2..], &current[2..]);
        assert!(after[..2].iter().all(Option::is_none));
        current[0] = Some(Value::string("different-installation"));
        assert_eq!(restored(&saved, &current), current);
    }
}
