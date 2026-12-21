use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{
    EVENT_MODIFY_STATE, OpenEventW, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, SetEvent,
    WaitForSingleObject,
};
use windows::core::{HSTRING, PWSTR};

const EXE: &str = "luma-taskmgr.exe";
const DAMAGED: &str = "任务管理器入口记录无效，已保留原文件";

struct OwnedHandle(HANDLE);
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe { let _ = CloseHandle(self.0); }
    }
}

#[derive(Debug, PartialEq)]
struct Owner {
    exe: PathBuf,
    pid: u32,
}

fn marker() -> Result<PathBuf, String> {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
        .filter(|path| path.is_absolute()).ok_or("无法确定本地应用数据目录")?;
    Ok(base.join("LumaShell").join("task-manager-v1.txt"))
}

fn executable(root: &Path) -> Result<PathBuf, String> {
    if !root.is_absolute() || !root.is_dir() { return Err("安装目录无效".into()); }
    Ok(root.canonicalize().map_err(|_| "无法核对安装目录")?.join(EXE))
}

fn local_executable() -> Option<PathBuf> {
    let here = std::env::current_exe().ok()?;
    executable(here.parent()?).ok()
}

fn regular(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_file() && m.file_attributes() & 0x400 == 0)
}

impl Owner {
    fn parse(text: &str) -> Result<Self, String> {
        let (pid, path) = text.split_once('\n').ok_or(DAMAGED)?;
        let pid = pid.parse::<u32>().ok().filter(|id| *id > 0).ok_or(DAMAGED)?;
        let exe = PathBuf::from(path);
        if path.chars().any(char::is_control) || !exe.is_absolute() || exe.file_name() != Some(EXE.as_ref()) {
            return Err(DAMAGED.into());
        }
        Ok(Self { exe, pid })
    }

    fn load(file: &Path) -> Result<Option<Self>, String> {
        match file.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Ok(meta) if meta.len() <= 131072 && regular(file) => {}
            _ => return Err(DAMAGED.into()),
        }
        let text = fs::read_to_string(file).map_err(|_| DAMAGED)?;
        Self::parse(&text).map(Some)
    }

    fn save(&self, file: &Path) -> Result<(), String> {
        let name = self.exe.to_str().ok_or("安装路径编码不受支持")?;
        let text = format!("{}\n{name}", self.pid);
        Self::parse(&text)?;
        let temp = file.with_extension(format!("{}.tmp", self.pid));
        let mut out = OpenOptions::new().create_new(true).write(true).share_mode(0)
            .open(&temp).map_err(|_| "无法创建任务管理器入口记录")?;
        let result = out.write_all(text.as_bytes()).and_then(|_| out.sync_all());
        drop(out);
        if result.and_then(|_| fs::rename(&temp, file)).is_err() {
            let _ = fs::remove_file(&temp);
            return Err("保存任务管理器入口失败".into());
        }
        Ok(())
    }

    // 仅在当前会话的注册事件和对应进程路径同时匹配时识别快捷键后端。
    fn helper(&self) -> Option<(OwnedHandle, OwnedHandle)> {
        use std::os::windows::ffi::OsStringExt;
        let name = HSTRING::from(format!(r"Local\Luma.TaskManager.Shortcut.v1.{}", self.pid));
        let stop = OwnedHandle(unsafe { OpenEventW(EVENT_MODIFY_STATE, false, &name) }.ok()?);
        let proc = OwnedHandle(unsafe {
            OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, self.pid)
        }.ok()?);
        let mut buf = vec![0u16; 32768];
        let mut len = buf.len() as u32;
        unsafe { QueryFullProcessImageNameW(proc.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) }.ok()?;
        let path = PathBuf::from(std::ffi::OsString::from_wide(&buf[..len as usize]));
        if path.canonicalize().ok()? != self.exe.canonicalize().ok()? ||
            unsafe { WaitForSingleObject(proc.0, 0) } != WAIT_TIMEOUT { return None; }
        Some((stop, proc))
    }
}

pub fn shortcut_pid(root: &Path) -> Option<u32> {
    let owner = Owner::load(&marker().ok()?).ok()??;
    if owner.exe != executable(root).ok()? { return None; }
    owner.helper().map(|_| owner.pid)
}

fn enabled(file: &Path, exe: &Path) -> Result<bool, String> {
    let selected = Owner::load(file)?.is_some_and(|record| record.exe == exe);
    if selected && !regular(exe) { return Err("任务管理器组件缺失或已重定向，请修复或关闭入口".into()); }
    Ok(selected)
}

pub fn read(root: &Path) -> Result<bool, String> {
    let Some(owner) = Owner::load(&marker()?)? else { return Ok(false) };
    Ok(owner.exe == executable(root)?)
}

pub(crate) fn usable() -> bool {
    let (Some(exe), Ok(file)) = (local_executable(), marker()) else { return false };
    enabled(&file, &exe).unwrap_or(false)
}

pub(crate) fn system_executable() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemDirectoryW(path: *mut u16, size: u32) -> u32;
    }
    let mut buffer = vec![0u16; 32768];
    let size = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if size == 0 || size >= buffer.len() { return None; }
    Some(PathBuf::from(std::ffi::OsString::from_wide(&buffer[..size])).join("taskmgr.exe"))
}

// 读取实际入口的名称和图标来源，启动仍交给系统处理。
pub fn presentation() -> (String, Option<PathBuf>) {
    if usable() {
        return ("Luma 任务管理器".into(), std::env::current_exe().ok().map(|p| p.with_file_name(EXE)));
    }
    if let Some((exe, _)) = crate::detect_registry_task_manager() {
        let path = PathBuf::from(exe);
        if matches!(path.components().next(), Some(std::path::Component::Prefix(p))
            if matches!(p.kind(), std::path::Prefix::Disk(_)))
            && path.is_absolute() && path.is_file()
            && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        {
            let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            return (name, Some(path));
        }
    }
    ("系统任务管理器".into(), system_executable())
}

pub fn description() -> String {
    let Some(exe) = local_executable() else { return "无法核对任务管理器安装目录".into() };
    let owner = match marker().and_then(|p| Owner::load(&p)) {
        Ok(Some(owner)) => owner,
        Ok(None) => return "使用系统任务管理器".into(),
        Err(e) => return e,
    };
    if owner.exe != exe { return "其他安装目录已启用任务管理器，请先从原副本关闭".into(); }
    if !regular(&exe) { return "任务管理器组件不可用，请修复或关闭入口".into(); }
    if owner.helper().is_some() {
        "Luma 入口已启用，本次登录已注册 Ctrl+Shift+Esc".into()
    } else {
        "Luma 入口已启用。Ctrl+Shift+Esc 被占用或未注册，可重新启用后重试".into()
    }
}

pub fn launch_if_enabled() -> bool {
    let (Some(exe), Ok(file)) = (local_executable(), marker()) else { return false };
    if !enabled(&file, &exe).unwrap_or(false) { return false; }
    Command::new(&exe).current_dir(exe.parent().unwrap()).spawn().is_ok()
}

pub fn set(root: &Path, enabled: bool) -> Result<(), String> {
    configure(&marker()?, root, enabled)
}

fn configure(file: &Path, root: &Path, turn_on: bool) -> Result<(), String> {
    if !turn_on {
        let Some(owner) = Owner::load(file)? else { return Ok(()) };
        if owner.exe != executable(root)? { return Ok(()); }
    }
    let exe = executable(root)?;
    if turn_on && !regular(&exe) { return Err("找不到本目录的任务管理器组件".into()); }
    if turn_on {
        fs::create_dir_all(file.parent().ok_or(DAMAGED)?).map_err(|_| "无法创建本地偏好目录")?;
    }
    let _guard = OpenOptions::new().create(true).write(true).truncate(false).share_mode(0)
        .open(file.with_extension("lock")).map_err(|_| "其他窗口正在更新任务管理器入口或目录不可写")?;
    let current = Owner::load(file)?;
    if let Some(owner) = &current {
        if owner.exe != exe {
            return if turn_on { Err("请先在已启用的安装目录关闭任务管理器入口".into()) } else { Ok(()) };
        }
        if let Some((stop, proc)) = owner.helper() {
            if turn_on { return Ok(()); }
            unsafe { SetEvent(stop.0) }.map_err(|_| "无法通知快捷键后端退出")?;
            if unsafe { WaitForSingleObject(proc.0, 3000) } != WAIT_OBJECT_0 {
                return Err("快捷键后端尚未退出，请稍后重试".into());
            }
            tracing::debug!("task shortcut stopped");
        }
    }
    if !turn_on {
        if Owner::load(file)? != current { return Err("入口记录在操作期间发生变化，请重试".into()); }
        if current.is_some() {
            fs::remove_file(file).map_err(|_| "无法移除任务管理器入口记录")?;
        }
        return Ok(());
    }
    let mut child = Command::new(&exe).current_dir(exe.parent().unwrap()).arg("--shortcut")
        .spawn().map_err(|_| "无法启动任务管理器组件，请检查安装文件和权限")?;
    let owner = Owner { exe, pid: child.id() };
    owner.save(file)?;
    let start = Instant::now();
    loop {
        if owner.helper().is_some() {
            tracing::debug!("task shortcut registered");
            return Ok(());
        }
        if let Ok(Some(status)) = child.try_wait() {
            if status.code() == Some(25) {
                tracing::debug!("task shortcut unavailable, suite entry enabled");
                return Ok(());
            }
            break;
        }
        if start.elapsed() >= Duration::from_secs(4) { break; }
        std::thread::sleep(Duration::from_millis(30));
    }
    if Owner::load(file)?.as_ref() == Some(&owner) {
        if let Some(old) = current { old.save(file)?; }
        else { fs::remove_file(file).map_err(|_| "后端未启动，且入口回退失败")?; }
    }
    Err("任务管理器后端未正常启动，请检查程序及依赖".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_takeover_rejects_unknown_records() {
        for value in ["", "0\nC:\\luma-taskmgr.exe", "23\nluma-taskmgr.exe",
            "8\nC:\\other.exe", "9\nC:\\luma-taskmgr.exe\n--argument"] {
            assert!(Owner::parse(value).is_err());
        }
    }

    #[test]
    fn task_takeover_only_releases_its_own_directory() {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("luma-task-{}-{stamp}", std::process::id()));
        let first = dir.join("first");
        let second = dir.join("second");
        let marker = dir.join("owner.txt");
        configure(&marker, &first, false).unwrap();
        assert!(!dir.exists());
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&second).unwrap();
        assert!(configure(&marker, &first, true).is_err());
        let exe = executable(&first).unwrap();
        fs::write(&exe, b"fixture").unwrap();
        Owner { exe: exe.clone(), pid: 4294967294 }.save(&marker).unwrap();
        assert!(enabled(&marker, &exe).unwrap());
        let other = executable(&second).unwrap();
        fs::write(&other, b"fixture").unwrap();
        assert!(!enabled(&marker, &other).unwrap());
        assert!(configure(&marker, &second, true).is_err());
        configure(&marker, &second, false).unwrap();
        assert!(enabled(&marker, &exe).unwrap());
        fs::remove_file(&exe).unwrap();
        assert!(enabled(&marker, &exe).is_err());
        configure(&marker, &first, false).unwrap();
        assert!(!marker.exists());
        fs::remove_file(other).unwrap();
        fs::remove_file(marker.with_extension("lock")).unwrap();
        for path in [first, second, dir] { fs::remove_dir(path).unwrap(); }
    }
}
