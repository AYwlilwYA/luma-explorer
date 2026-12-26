use file_engine::shell::{NativeVerb, ShellLocation, invoke_native};
use std::{
    os::windows::{fs::MetadataExt, process::CommandExt},
    path::Path,
    process::Command,
};
use windows::Win32::Foundation::HWND;

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHFormatDrive(owner: HWND, drive: u32, format: u32, options: u32) -> u32;
}

pub(super) fn availability(attrs: u32) -> Option<&'static str> {
    if attrs & 0x400 == 0 {
        return None;
    }
    if attrs & (0x400000 | 0x1000 | 0x40000) != 0 {
        Some(" · 联机占位")
    } else if attrs & 0x80000 != 0 {
        Some(" · 保留在设备")
    } else if attrs & 0x100000 != 0 {
        Some(" · 按需下载")
    } else {
        None
    }
}

fn system_tool(exe: &str) -> Result<Command, &'static str> {
    let mut root = [0u16; 512];
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemDirectoryW(path: *mut u16, size: u32) -> u32;
    }
    let n = unsafe { GetSystemDirectoryW(root.as_mut_ptr(), root.len() as u32) } as usize;
    if n == 0 || n >= root.len() {
        return Err("无法定位系统目录");
    }
    let mut cmd = Command::new(Path::new(&String::from_utf16_lossy(&root[..n])).join(exe));
    cmd.creation_flags(0x08000000);
    Ok(cmd)
}

pub(super) fn perform(act: &str, path: &Path, owner: isize) -> Result<&'static str, &'static str> {
    let owner = HWND(owner as _);
    let text = path.to_str().ok_or("路径不可用")?;
    if !path.is_absolute() {
        return Err("仅支持实际磁盘路径");
    }
    match act {
        "drive_format" | "drive_eject" => {
            if !crate::shell_ext::is_drive_root(text) || !text.as_bytes()[0].is_ascii_alphabetic() {
                return Err("请选择驱动器");
            }
            let kind = unsafe {
                windows::Win32::Storage::FileSystem::GetDriveTypeW(&windows::core::HSTRING::from(
                    text,
                ))
            };
            if kind != 2 && !(kind == 5 && act == "drive_eject") {
                return Err("设备已变化，请刷新后重试");
            }
            if act == "drive_eject" {
                invoke_native(
                    &ShellLocation::Path(path.into()),
                    NativeVerb::Eject,
                    Some(owner),
                )
                .map_err(|_| "无法弹出，请关闭占用该设备的文件，或使用系统安全删除硬件")?;
                return Ok("已提交弹出请求，请等待系统提示");
            }
            let drive = text.as_bytes()[0].to_ascii_uppercase() - b'A';
            match unsafe { SHFormatDrive(owner, drive.into(), 0xffff, 0) } {
                0xfffffffe => Ok(""),
                0xffffffff | 0xfffffffd => Err("设备不支持格式化或正在使用"),
                _ => Ok("格式化已完成"),
            }
        }
        "cloud_keep" | "cloud_release" => {
            let m = path.symlink_metadata().map_err(|_| "项目已移动或不可用")?;
            if availability(m.file_attributes()).is_none() || m.is_dir() {
                return Err("此文件不支持云端保留设置");
            }
            let mut cmd = system_tool("attrib.exe")?;
            let args = if act == "cloud_keep" {
                ["+P", "-U"]
            } else {
                ["-P", "+U"]
            };
            if cmd
                .args(args)
                .arg(path)
                .output()
                .is_ok_and(|o| o.status.success() && o.stderr.is_empty() && o.stdout.is_empty())
            {
                Ok("已提交，实际下载或释放由同步应用处理")
            } else {
                Err("同步应用未接受请求，请检查同步状态和权限")
            }
        }
        "image_mount" | "image_unmount" => {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !matches!(ext.as_str(), "iso" | "vhd" | "vhdx") || !path.is_file() {
                return Err("请选择有效的磁盘映像");
            }
            let mut cmd = system_tool(r"WindowsPowerShell\v1.0\powershell.exe")?;
            let script = if act == "image_mount" {
                "$ErrorActionPreference='Stop'; $p=$env:LUMA_DISK_IMAGE; if((Get-DiskImage -ImagePath $p).Attached){exit 2}; Mount-DiskImage -ImagePath $p -Access ReadOnly | Out-Null; if(!(Get-DiskImage -ImagePath $p).Attached){exit 3}"
            } else {
                "$ErrorActionPreference='Stop'; $p=$env:LUMA_DISK_IMAGE; if(!(Get-DiskImage -ImagePath $p).Attached){exit 2}; Dismount-DiskImage -ImagePath $p | Out-Null; if((Get-DiskImage -ImagePath $p).Attached){exit 3}"
            };
            let output = cmd
                .env("LUMA_DISK_IMAGE", path)
                .args(["-NoProfile", "-NonInteractive", "-Command", script])
                .output()
                .map_err(|_| "无法启动系统磁盘工具")?;
            match (output.status.code(), act == "image_mount") {
                (Some(0), true) => Ok("已只读挂载，请在此电脑中查看"),
                (Some(0), false) => Ok("映像已卸载"),
                (Some(2), true) => Ok("映像已挂载"),
                (Some(2), false) => Ok("映像未挂载"),
                _ => Err("无法更改挂载状态，请检查权限、映像格式或文件占用"),
            }
        }
        _ => Err("不支持的设备操作"),
    }
}

#[test]
fn availability_keeps_junctions_and_ordinary_files_unmarked() {
    assert_eq!(availability(0x400), None);
    assert_eq!(availability(0x1000), None);
    assert_eq!(availability(0x80400), Some(" · 保留在设备"));
    assert_eq!(availability(0x400400), Some(" · 联机占位"));
}
