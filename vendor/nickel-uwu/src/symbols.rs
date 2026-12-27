//! 仅支持已对照的系统文件，符号表编入程序，不读取用户缓存。
use std::{fs, io::Read, os::windows::fs::OpenOptionsExt, path::PathBuf, sync::OnceLock};
use windows::Win32::{
    Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash},
    System::{LibraryLoader::GetModuleFileNameW, SystemInformation::GetSystemDirectoryW},
};
struct Image {
    name: &'static str,
    digest: &'static str,
    table: &'static str,
    loaded: OnceLock<(libloading::Library, usize)>,
}
static IMAGES: [Image; 2] = [
    Image {
        name: "twinui.pcshell.dll",
        digest: "8BA440EDED430A2417692A98B34695A12AD0EE000333DFED07E0C2723E17111C",
        table: include_str!("desktop.tsv"),
        loaded: OnceLock::new(),
    },
    Image {
        name: "Windows.ImmersiveShell.ServiceProvider.dll",
        digest: "E9ED7D57704BD99C63879382A994C211F39B3D97961125EBE395C5265D44ED49",
        table: include_str!("service.tsv"),
        loaded: OnceLock::new(),
    },
];

pub fn system_dir() -> Result<PathBuf, String> {
    let mut buf = [0u16; 1024];
    let len = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    if len == 0 || len >= buf.len() {
        return Err("system_dir".into());
    }
    Ok(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
}

pub fn prepare() -> Result<(), String> {
    if !cfg!(target_arch = "x86_64") {
        return Err("architecture".into());
    }
    let dir = system_dir()?;
    for image in &IMAGES {
        let path = dir.join(image.name);
        let mut file = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .map_err(|_| "image_open")?;
        let mut bytes = Vec::new();
        file.by_ref()
            .take(64 * 1024 * 1024)
            .read_to_end(&mut bytes)
            .map_err(|_| "image_read")?;
        if bytes.len() >= 64 * 1024 * 1024 {
            return Err("image_size".into());
        }
        let mut digest = [0; 32];
        unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, &bytes, &mut digest) }
            .ok()
            .map_err(|_| "image_hash")?;
        if digest
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<String>()
            != image.digest
        {
            return Err("unsupported_image".into());
        }
        // 文件在加载期间禁止替换。持有模块直至子进程退出。
        let lib =
            unsafe { libloading::os::windows::Library::new(&path) }.map_err(|_| "image_load")?;
        let base = lib.into_raw();
        let lib = unsafe { libloading::os::windows::Library::from_raw(base) };
        let mut buf = [0u16; 1024];
        let n = unsafe {
            GetModuleFileNameW(
                Some(windows::Win32::Foundation::HMODULE(base as _)),
                &mut buf,
            )
        } as usize;
        if n == 0
            || n >= buf.len()
            || !String::from_utf16_lossy(&buf[..n]).eq_ignore_ascii_case(&path.to_string_lossy())
        {
            return Err("image_path".into());
        }
        image
            .loaded
            .set((lib.into(), base as usize))
            .map_err(|_| "already_loaded")?;
    }
    Ok(())
}
fn image(name: &str) -> Result<&'static Image, String> {
    IMAGES
        .iter()
        .find(|im| im.name == name)
        .ok_or_else(|| "module".into())
}
pub fn rva(name: &str, symbol: &str) -> Result<usize, String> {
    image(name)?
        .table
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .find(|(s, _)| *s == symbol)
        .and_then(|(_, v)| usize::from_str_radix(v, 16).ok())
        .ok_or_else(|| "unknown_symbol".into())
}
pub fn address(name: &str, symbol: &str) -> Result<usize, String> {
    image(name)?
        .loaded
        .get()
        .ok_or("not_loaded")?
        .1
        .checked_add(rva(name, symbol)?)
        .ok_or_else(|| "overflow".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn embedded_tables_are_closed_and_complete() {
        for (img, expected) in IMAGES.iter().zip([11, 1]) {
            assert_eq!(img.table.lines().count(), expected);
            let mut names = std::collections::HashSet::new();
            for row in img.table.lines() {
                let (name, _) = row.split_once('\t').unwrap();
                assert!(names.insert(name));
                assert!(rva(img.name, name).unwrap() > 0);
            }
            assert!(rva(img.name, "unknown").is_err());
        }
        assert!(rva("other.dll", "unknown").is_err());
    }
}
