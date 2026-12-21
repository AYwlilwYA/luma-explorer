//! 当前用户自定义桌面策略的精确登记、回读与撤回。
use super::{Key, Registry, UserKey, Value, string_value, wide};
use crate::takeover::DesktopMode;
use std::fs::{self, File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use windows::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND},
    Storage::FileSystem::GetDriveTypeW,
    System::Registry::*,
};
use windows::core::HSTRING;

const PARENT: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies";
const POLICY: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\System";
const WINLOGON: &str = r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon";
const VALUE: &str = "Shell";
const EXTERNAL: &str = "已有其他桌面策略，已保留原设置";
const DENIED: &str = "当前账户无权更改桌面策略，请联系管理员";
const BUSY: &str = "桌面策略正在变更，请稍后刷新";
type Result<T> = std::result::Result<T, String>;

fn command(base: &Path, mode: DesktopMode) -> Result<String> {
    let flag = match mode {
        DesktopMode::Full => "--desktop-full",
        DesktopMode::Once => "--desktop-once",
        _ => return Err("不支持的独立桌面模式".into()),
    };
    let exe = base.join("shell-watchdog.exe");
    let s = exe.to_str().ok_or("安装路径无法编码")?;
    if !s.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        || s.get(1..3) != Some(":\\")
        || s.contains(['"', '%', ','])
        || s.chars().any(char::is_control)
        || s[3..]
            .split('\\')
            .any(|p| p.is_empty() || p == "." || p == ".." || p.contains(':'))
    {
        return Err("请使用本地固定磁盘上的标准安装路径".into());
    }
    Ok(format!(r#""{s}" {flag}"#))
}

fn identify(base: &Path, value: &Option<Value>) -> Result<Option<DesktopMode>> {
    if value.is_none() {
        return Ok(None);
    }
    for mode in [DesktopMode::Full, DesktopMode::Once] {
        if *value == string_value(&command(base, mode)?) {
            return Ok(Some(mode));
        }
    }
    Err(EXTERNAL.into())
}

pub fn read(base: &Path) -> Result<Option<DesktopMode>> {
    identify(base, &UserKey(wide).get(POLICY, VALUE)?)
}

fn machine_text(path: &str, name: &str) -> Result<Option<String>> {
    let mut buf = [0u16; 1024];
    let mut bytes = std::mem::size_of_val(&buf) as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(path),
            &HSTRING::from(name),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if rc == ERROR_FILE_NOT_FOUND || rc == ERROR_PATH_NOT_FOUND {
        return Ok(None);
    }
    if !rc.is_ok() || bytes < 2 || bytes as usize > buf.len() * 2 || bytes % 2 != 0 {
        return Err("无法核对 Windows 桌面设置".into());
    }
    String::from_utf16(&buf[..bytes as usize / 2 - 1])
        .map(Some)
        .map_err(|_| EXTERNAL.into())
}

fn can_write() -> Result<()> {
    for (name, rights) in [(POLICY, KEY_SET_VALUE), (PARENT, KEY_CREATE_SUB_KEY)] {
        let mut raw = HKEY::default();
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                &HSTRING::from(name),
                Some(0),
                rights,
                &mut raw,
            )
        };
        if status.is_ok() {
            drop(Key(raw));
            return Ok(());
        }
        if status != ERROR_FILE_NOT_FOUND && status != ERROR_PATH_NOT_FOUND {
            return Err(DENIED.into());
        }
    }
    Err(DENIED.into())
}

fn supported(edition: &str) -> bool {
    ["Professional", "Enterprise", "IoTEnterprise", "Education"]
        .iter()
        .any(|prefix| edition.starts_with(prefix))
}

pub fn availability(base: &Path) -> Result<()> {
    let line = command(base, DesktopMode::Full)?;
    if line.encode_utf16().count() >= 260 {
        return Err("安装路径过长，请缩短后重试".into());
    }
    if unsafe { GetDriveTypeW(&HSTRING::from(&line[1..4])) } != 3
        || std::env::temp_dir().is_absolute() && base.starts_with(std::env::temp_dir())
    {
        return Err("请先将 Luma 安装到本地固定磁盘的非临时目录".into());
    }
    for file in [
        "shell-watchdog.exe",
        "shell-host.exe",
        "tray-bridge.exe",
        "luma-settings.exe",
    ] {
        if !base.join(file).is_file() {
            return Err(format!("缺少 {file}，请修复安装"));
        }
    }
    let edition = machine_text(r"Software\Microsoft\Windows NT\CurrentVersion", "EditionID")?;
    if !edition.as_deref().is_some_and(supported) {
        return Err("此 Windows 版本不支持自定义用户界面策略".into());
    }
    if !machine_text(WINLOGON, VALUE)?.is_some_and(|s| s.eq_ignore_ascii_case("explorer.exe"))
        || machine_text(POLICY, VALUE)?.is_some()
        || UserKey(wide).get(WINLOGON, VALUE)?.is_some()
        || crate::shell_launcher::active()
    {
        return Err(EXTERNAL.into());
    }
    read(base)?;
    can_write()
}

fn lease(name: &str) -> Result<File> {
    let path = crate::RecoveryStore::default_path().with_file_name(name);
    fs::create_dir_all(path.parent().ok_or(BUSY)?).map_err(|_| BUSY)?;
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(path)
        .map_err(|_| BUSY.into())
}

fn rearm() -> Result<()> {
    let path = crate::RecoveryStore::default_path().with_file_name("desktop-session-v1.state");
    let reset_needed = || match fs::read(&path) {
        Ok(bytes) => !matches!(bytes.as_slice(), [b'L', b'S', 1, 0..=2]),
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    };
    if !reset_needed() {
        return Ok(());
    }
    let _guard = lease("desktop-session-v1.lock")?;
    if !reset_needed() {
        return Ok(());
    }
    let tmp = path.with_extension(format!("{}.pending", std::process::id()));
    use std::io::Write;
    let write = || -> std::io::Result<()> {
        let mut out = File::create_new(&tmp)?;
        out.write_all(&[b'L', b'S', 1, 0])?;
        out.sync_all()?;
        drop(out);
        fs::rename(tmp, &path)
    };
    write().map_err(|_| "启动保护无法重置，请检查恢复目录".into())
}

#[derive(Clone, Copy)]
enum Change {
    Set(Option<DesktopMode>),
    Clear(DesktopMode),
    Consume,
}

fn change(db: &mut impl Registry, base: &Path, request: Change) -> Result<()> {
    let old = db.get(POLICY, VALUE)?;
    let mode = match identify(base, &old) {
        Err(_) if matches!(request, Change::Set(None)) => return Ok(()),
        other => other?,
    };
    let next = match request {
        Change::Set(m) => m,
        Change::Consume if mode == Some(DesktopMode::Once) => None,
        Change::Clear(m) if mode.is_none() || mode == Some(m) => None,
        _ => return Err("桌面选择已变更，请刷新".into()),
    };
    if mode == next {
        return Ok(());
    }
    let value = match next {
        Some(m) => string_value(&command(base, m)?),
        None => None,
    };
    if db.get(POLICY, VALUE)? != old {
        return Err(EXTERNAL.into());
    }
    db.set(POLICY, VALUE, value.as_ref()).map_err(|_| DENIED)?;
    match db.get(POLICY, VALUE) {
        Ok(after) if after == value => Ok(()),
        Ok(_) => Err("登录策略未生效，请刷新后检查".into()),
        Err(_) => Err("登录策略回读失败，请核对后再注销".into()),
    }
}

fn apply(base: &Path, request: Change) -> Result<()> {
    let _lock = lease("desktop-policy-v1.lock")?;
    if matches!(request, Change::Set(Some(_))) {
        availability(base)?;
        if read(base)?.is_none() {
            rearm()?;
        }
    }
    let outcome = change(&mut UserKey(wide), base, request);
    crate::log_input_event("desktop_policy", &format!("verified={}", outcome.is_ok()));
    outcome
}

pub fn set(base: &Path, mode: Option<DesktopMode>) -> Result<()> {
    apply(base, Change::Set(mode))
}
pub fn clear_if(base: &Path, expected: DesktopMode) -> Result<()> {
    apply(base, Change::Clear(expected))
}
pub fn consume_once(base: &Path) -> Result<()> {
    apply(base, Change::Consume)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Fake {
        value: Option<Value>,
        no_op: bool,
    }
    impl Registry for Fake {
        fn get(&self, key: &str, name: &str) -> Result<Option<Value>> {
            assert_eq!((key, name), (POLICY, VALUE));
            Ok(self.value.clone())
        }
        fn set(&mut self, _: &str, _: &str, v: Option<&Value>) -> Result<()> {
            if !self.no_op {
                self.value = v.cloned();
            }
            Ok(())
        }
    }
    #[test]
    fn once_is_consumed_exactly_once() {
        let base = Path::new(r"C:\Program Files\Luma");
        let mut db = Fake::default();
        change(&mut db, base, Change::Set(Some(DesktopMode::Once))).unwrap();
        assert_eq!(identify(base, &db.value), Ok(Some(DesktopMode::Once)));
        change(&mut db, base, Change::Consume).unwrap();
        assert!(db.value.is_none());
        assert!(change(&mut db, base, Change::Consume).is_err());
    }
    #[test]
    fn foreign_values_and_changed_modes_survive_cleanup() {
        let base = Path::new(r"C:\Luma");
        let mut db = Fake::default();
        change(&mut db, base, Change::Set(Some(DesktopMode::Full))).unwrap();
        assert!(change(&mut db, base, Change::Clear(DesktopMode::Once)).is_err());
        assert!(change(&mut db, base, Change::Consume).is_err());
        let other = Path::new(r"C:\Other");
        assert!(change(&mut db, other, Change::Set(Some(DesktopMode::Once))).is_err());
        change(&mut db, other, Change::Set(None)).unwrap();
        assert_eq!(identify(base, &db.value), Ok(Some(DesktopMode::Full)));
        change(&mut db, base, Change::Clear(DesktopMode::Full)).unwrap();
        assert!(db.value.is_none());
    }
    #[test]
    fn pro_and_fixed_local_commands_only() {
        assert!(supported("Professional") && supported("EnterpriseS") && !supported("Core"));
        for p in [r"\\host\share", r"C:\foo\..\bad", "C:\\a,b", "C:\\a\"b"] {
            assert!(command(Path::new(p), DesktopMode::Full).is_err());
        }
        let mut db = Fake {
            no_op: true,
            ..Default::default()
        };
        assert!(
            change(
                &mut db,
                Path::new(r"D:\Luma"),
                Change::Set(Some(DesktopMode::Full))
            )
            .is_err()
        );
    }
}
