use std::{
    fs::File,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
};
use windows::Win32::{
    Foundation::HANDLE,
    Storage::{CloudFilters::*, FileSystem::*},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    remote: bool,
    pinned: bool,
    synced: bool,
}

pub fn classify(attrs: u32, tag: u32) -> Option<Status> {
    if attrs & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0 || tag == 0 {
        return None;
    }
    let flags = unsafe { CfGetPlaceholderStateFromAttributeTag(attrs, tag) };
    if flags == CF_PLACEHOLDER_STATE_INVALID
        || !flags.contains(CF_PLACEHOLDER_STATE_PLACEHOLDER)
        || flags.contains(CF_PLACEHOLDER_STATE_SYNC_ROOT)
    {
        return None;
    }
    Some(Status {
        remote: attrs
            & (FILE_ATTRIBUTE_OFFLINE.0
                | FILE_ATTRIBUTE_RECALL_ON_OPEN.0
                | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0)
            != 0
            || flags.contains(CF_PLACEHOLDER_STATE_PARTIAL),
        pinned: attrs & FILE_ATTRIBUTE_PINNED.0 != 0,
        synced: flags.contains(CF_PLACEHOLDER_STATE_IN_SYNC),
    })
}
impl Status {
    pub fn label(self) -> &'static str {
        match (self.synced, self.pinned, self.remote) {
            (false, _, _) => "尚未同步",
            (true, true, true) => "等待下载",
            (true, true, false) => "始终保留在本机",
            (true, false, true) => "联机可用",
            (true, false, false) => "本机可用",
        }
    }
    pub fn remote(self) -> bool {
        self.remote
    }
    fn allowed(self, keep: bool) -> bool {
        if keep {
            !self.pinned
        } else {
            self.synced && (self.pinned || !self.remote)
        }
    }
}

pub fn options(rows: &[crate::state::FileRow], selected: &[String]) -> (bool, bool) {
    let mut targets: std::collections::HashSet<_> =
        selected.iter().map(std::ffi::OsStr::new).collect();
    if targets.is_empty() {
        return (false, false);
    }
    let (mut keep, mut release) = (true, true);
    for row in rows {
        if !targets.remove(row.full_path.as_os_str()) {
            continue;
        }
        let Some(s) = row
            .cloud
            .filter(|_| !row.is_dir && row.full_path.is_absolute())
        else {
            return (false, false);
        };
        keep &= s.allowed(true);
        release &= s.allowed(false);
        if targets.is_empty() {
            return (keep, release);
        }
    }
    (false, false)
}

fn failure(stage: &str, e: windows::core::Error) -> &'static str {
    let code = e.code().0 as u32;
    tracing::debug!(target:"luma_files::cloud",stage,code,"云文件请求失败");
    match code {
        0x80070002 | 0x80070003 => "文件已移动，请刷新",
        0x80070005 => "没有修改云文件的权限",
        0x80070020 => "文件正在使用，请关闭后重试",
        0x8007016a => "请先启动云盘同步应用",
        0x80070179 => "文件尚未同步，请稍后重试",
        0x80070184 => "云盘网络不可用",
        0x800701aa => "云盘响应超时，请检查同步应用",
        _ => "请检查同步应用和文件权限",
    }
}
fn read_status(handle: HANDLE) -> Result<(Status, CF_PIN_STATE), &'static str> {
    let mut info = FILE_ATTRIBUTE_TAG_INFO::default();
    unsafe {
        GetFileInformationByHandleEx(
            handle,
            FileAttributeTagInfo,
            std::ptr::from_mut(&mut info).cast(),
            size_of_val(&info) as u32,
        )
    }
    .map_err(|e| failure("attributes", e))?;
    if info.FileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0 {
        return Err("不支持批量更改目录内容");
    }
    let mut status = classify(info.FileAttributes, info.ReparseTag).ok_or("目标不是云文件")?;
    // 预留文件标识尾部空间，按 8 字节对齐。
    let mut buf = [0u64; 520];
    unsafe {
        CfGetPlaceholderInfo(
            handle,
            CF_PLACEHOLDER_INFO_BASIC,
            buf.as_mut_ptr().cast(),
            size_of_val(&buf) as u32,
            None,
        )
    }
    .map_err(|e| failure("info", e))?;
    let basic = unsafe { &*buf.as_ptr().cast::<CF_PLACEHOLDER_BASIC_INFO>() };
    if basic.PinState == CF_PIN_STATE_EXCLUDED {
        return Err("同步应用已排除此文件");
    }
    status.synced = basic.InSyncState == CF_IN_SYNC_STATE_IN_SYNC;
    status.pinned = basic.PinState == CF_PIN_STATE_PINNED;
    Ok((status, basic.PinState))
}
fn apply(path: &Path, keep: bool) -> Result<bool, &'static str> {
    if !path.is_absolute() {
        return Err("请选择实际云文件");
    }
    let _metadata = file_engine::PlaceholderMetadata::expose();
    let f = File::options()
        .access_mode(FILE_READ_ATTRIBUTES.0)
        .custom_flags((FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_OPEN_NO_RECALL).0)
        .open(path)
        .map_err(|e| {
            failure(
                "open",
                windows::core::Error::from_hresult(windows::core::HRESULT::from_win32(
                    e.raw_os_error().unwrap_or(1) as u32,
                )),
            )
        })?;
    let handle = HANDLE(f.as_raw_handle());
    let (before, _) = read_status(handle)?;
    if !before.allowed(keep) {
        return Err(if !keep && !before.synced {
            "尚未同步，不能释放空间"
        } else {
            "文件状态已改变，请刷新"
        });
    }
    let intent = if keep {
        CF_PIN_STATE_PINNED
    } else {
        CF_PIN_STATE_UNPINNED
    };
    unsafe { CfSetPinState(handle, intent, CF_SET_PIN_FLAG_NONE, None) }
        .map_err(|e| failure("set", e))?;
    let (after, pin) = read_status(handle).map_err(|_| "已提交，但无法确认状态，请刷新")?;
    if pin != intent {
        return Err("同步应用未确认设置，请刷新");
    }
    Ok(keep && !after.remote && after.synced)
}

pub fn perform(paths: &[PathBuf], keep: bool) -> String {
    let (mut done, mut pending, mut failed) = (0, 0, 0);
    let mut first = None;
    for path in paths {
        match apply(path, keep) {
            Ok(true) => done += 1,
            Ok(false) => pending += 1,
            Err(msg) => {
                failed += 1;
                first.get_or_insert(msg);
            }
        }
    }
    tracing::debug!(target:"luma_files::cloud",keep,done,pending,failed,"云文件回读");
    let mut parts = Vec::new();
    if done > 0 {
        parts.push(format!("{done} 项已保留在本机"));
    }
    if pending > 0 {
        parts.push(format!(
            "{pending} 项已设置，等待同步应用{}",
            if keep { "下载" } else { "释放空间" }
        ));
    }
    if let Some(msg) = first {
        parts.push(format!("{failed} 项未确认，{msg}"));
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_non_cloud() {
        for tag in [0, 0xa0000003, 0xa000000c] {
            assert_eq!(classify(0x80400, tag), None);
        }
        assert_eq!(classify(0x1000, 0x9000001a), None);
        let exe = std::env::current_exe().unwrap();
        assert_eq!(apply(&exe, true), Err("目标不是云文件"));
        assert_eq!(apply(&exe, false), Err("目标不是云文件"));
    }
    #[test]
    fn states() {
        let local = Status {
            remote: false,
            pinned: false,
            synced: true,
        };
        assert!(local.allowed(true) && local.allowed(false));
        assert!(
            !Status {
                synced: false,
                ..local
            }
            .allowed(false)
        );
        assert!(
            !Status {
                remote: true,
                ..local
            }
            .allowed(false)
        );
        let downloading = Status {
            remote: true,
            pinned: true,
            ..local
        };
        assert_eq!(downloading.label(), "等待下载");
        assert!(!downloading.allowed(true) && downloading.allowed(false));
        let online = classify(0x400400, 0x9000001a).unwrap();
        assert!(online.remote() && online.allowed(true));
    }
}
#[test]
#[ignore = "仅隔离客机临时 NTFS 同步目录"]
fn cloud_guest_roundtrip() {
    use windows::core::{HSTRING, w};
    let dir = PathBuf::from(std::env::var_os("LUMA_OPS_LAB").unwrap());
    let pid = std::env::var("LUMA_CLOUD_VM")
        .unwrap()
        .parse::<u32>()
        .unwrap();
    assert_eq!(dir, PathBuf::from(format!(r"C:\cloud-{pid}")));
    let dir = dir.join("cf-lab");
    std::fs::create_dir(&dir).unwrap();
    struct Root(HSTRING);
    impl Drop for Root {
        fn drop(&mut self) {
            unsafe { CfUnregisterSyncRoot(&self.0) }.unwrap();
        }
    }
    let name = HSTRING::from(dir.as_os_str());
    let reg = CF_SYNC_REGISTRATION {
        StructSize: size_of::<CF_SYNC_REGISTRATION>() as u32,
        ProviderName: w!("Luma isolated lab"),
        ProviderVersion: w!("1.0"),
        ..Default::default()
    };
    let mut policy = CF_SYNC_POLICIES {
        StructSize: size_of::<CF_SYNC_POLICIES>() as u32,
        ..Default::default()
    };
    policy.Population.Primary = CF_POPULATION_POLICY_ALWAYS_FULL;
    policy.Hydration.Primary = CF_HYDRATION_POLICY_PARTIAL;
    unsafe { CfRegisterSyncRoot(&name, &reg, &policy, CF_REGISTER_FLAG_NONE) }.unwrap();
    let root = Root(name);
    let identity = [1u8, 2, 3, 4];
    let mut sample = CF_PLACEHOLDER_CREATE_INFO {
        RelativeFileName: w!("online.txt"),
        FileIdentity: identity.as_ptr().cast(),
        FileIdentityLength: 4,
        Flags: CF_PLACEHOLDER_CREATE_FLAG_MARK_IN_SYNC,
        ..Default::default()
    };
    sample.FsMetadata.BasicInfo.FileAttributes = FILE_ATTRIBUTE_NORMAL.0;
    sample.FsMetadata.FileSize = 8192;
    unsafe {
        CfCreatePlaceholders(
            &root.0,
            std::slice::from_mut(&mut sample),
            CF_CREATE_FLAG_NONE,
            None,
        )
    }
    .unwrap();
    sample.Result.ok().unwrap();
    let path = dir.join("online.txt");
    let browser = file_engine::Browser::start().unwrap();
    let observe = || {
        let timeout = std::time::Duration::from_secs(5);
        let location = browser
            .resolve_location(file_engine::Locator::Path(dir.clone()))
            .unwrap()
            .wait(timeout)
            .unwrap()
            .unwrap();
        let page = browser
            .list_entries(1, location, Default::default(), None, 10)
            .unwrap()
            .wait(timeout)
            .unwrap()
            .unwrap();
        let row = page
            .entries
            .iter()
            .find(|r| r.display_name == "online.txt")
            .unwrap();
        println!(
            "browser attrs={:x} tag={:x}",
            row.attributes, row.reparse_tag
        );
        let from_page = classify(row.attributes, row.reparse_tag);
        let _metadata = file_engine::PlaceholderMetadata::expose();
        let mut data = WIN32_FIND_DATAW::default();
        let find =
            unsafe { FindFirstFileW(&HSTRING::from(dir.join("*.txt").as_os_str()), &mut data) }
                .unwrap();
        unsafe { FindClose(find) }.unwrap();
        let state = classify(data.dwFileAttributes, data.dwReserved0);
        println!(
            "attrs={:x} tag={:x} state={state:?}",
            data.dwFileAttributes, data.dwReserved0
        );
        assert_eq!(state, from_page);
        state.unwrap()
    };
    assert!(observe().allowed(true));
    assert_eq!(apply(&path, true), Ok(false));
    assert!(observe().allowed(false));
    assert_eq!(apply(&path, false), Ok(false));
    assert!(observe().allowed(true));
}
