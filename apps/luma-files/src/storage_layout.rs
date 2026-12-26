use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::windows::{fs::MetadataExt, io::AsRawHandle};
use windows::Win32::{
    Foundation::{ERROR_MORE_DATA, HANDLE},
    Storage::FileSystem::*,
    System::{IO::DeviceIoControl, Ioctl::*},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layout {
    Ordinary,
    Compressed,
    Sparse,
}

pub(super) fn choose(source: u32, target: u32) -> Result<Layout, String> {
    let flags = source | target;
    match (
        flags & FILE_ATTRIBUTE_COMPRESSED.0 != 0,
        flags & FILE_ATTRIBUTE_SPARSE_FILE.0 != 0,
    ) {
        (true, true) => Err("压缩与稀疏存储方式不兼容，原件未改动。可选择保留两者。".into()),
        (true, false) => Ok(Layout::Compressed),
        (false, true) => Ok(Layout::Sparse),
        _ => Ok(Layout::Ordinary),
    }
}

fn attributes(file: &File) -> Result<u32, String> {
    file.metadata()
        .map(|m| m.file_attributes())
        .map_err(|e| format!("无法检查暂存文件属性：{e}"))
}

pub(super) fn verify(file: &File, layout: Layout) -> Result<(), String> {
    if layout != Layout::Ordinary && choose(attributes(file)?, 0)? != layout {
        return Err("无法保留压缩或稀疏属性，已停止提交".into());
    }
    Ok(())
}

pub(super) fn apply(file: &File, layout: Layout) -> Result<(), String> {
    if layout == Layout::Ordinary {
        return Ok(());
    }
    let inherited = choose(attributes(file)?, 0)?;
    if inherited == layout {
        return Ok(());
    }
    let handle = HANDLE(file.as_raw_handle());
    let mut returned = 0;
    let compress = |format: u16| {
        let mut size = 0;
        unsafe {
            DeviceIoControl(
                handle,
                FSCTL_SET_COMPRESSION,
                Some((&raw const format).cast()),
                size_of::<u16>() as u32,
                None,
                0,
                Some(&mut size),
                None,
            )
        }
        .map_err(|e| format!("无法保留 NTFS 压缩设置，已停止复制：{e}"))
    };
    if layout == Layout::Sparse {
        if inherited == Layout::Compressed {
            compress(COMPRESSION_FORMAT_NONE.0)?;
        }
        unsafe {
            DeviceIoControl(
                handle,
                FSCTL_SET_SPARSE,
                None,
                0,
                None,
                0,
                Some(&mut returned),
                None,
            )
        }
        .map_err(|e| format!("目标不支持稀疏文件或空间受限，已停止复制：{e}"))?;
    } else {
        compress(COMPRESSION_FORMAT_DEFAULT.0)?;
    }
    verify(file, layout)
}

// 只读取实际分配的范围。空洞和尾部长度由新建文件扩展产生，不对已有文件使用。
pub(super) fn copy_sparse(
    mut source: &File,
    mut dest: &File,
    len: u64,
    buf: &mut [u8],
    mut progress: impl FnMut(u64) -> Result<(), String>,
) -> Result<(), super::CopyFailure> {
    let mut cursor = 0;
    let mut ranges = [FILE_ALLOCATED_RANGE_BUFFER::default(); 64];
    let err = |e: std::io::Error| format!("复制稀疏文件失败：{e}");
    while cursor < len {
        progress(cursor)?;
        let query = FILE_ALLOCATED_RANGE_BUFFER {
            FileOffset: cursor as i64,
            Length: (len - cursor) as i64,
        };
        let mut used = 0;
        let result = unsafe {
            DeviceIoControl(
                HANDLE(source.as_raw_handle()),
                FSCTL_QUERY_ALLOCATED_RANGES,
                Some((&raw const query).cast()),
                size_of_val(&query) as u32,
                Some(ranges.as_mut_ptr().cast()),
                size_of_val(&ranges) as u32,
                Some(&mut used),
                None,
            )
        };
        let more = match result {
            Ok(()) => false,
            Err(e) if e.code() == ERROR_MORE_DATA.to_hresult() => true,
            Err(e) => return Err(format!("无法读取稀疏文件分配范围：{e}").into()),
        };
        let unit = size_of::<FILE_ALLOCATED_RANGE_BUFFER>();
        if used as usize > size_of_val(&ranges) || used as usize % unit != 0 || (more && used == 0)
        {
            return Err("稀疏文件范围无效，已停止提交".into());
        }
        for range in &ranges[..used as usize / unit] {
            let start = range.FileOffset as u64;
            if range.Length <= 0 || start < cursor || start >= len {
                return Err("稀疏文件范围已变化".into());
            }
            let end = start.saturating_add(range.Length as u64).min(len);
            source.seek(SeekFrom::Start(start)).map_err(err)?;
            dest.seek(SeekFrom::Start(start)).map_err(err)?;
            cursor = start;
            while cursor < end {
                progress(cursor)?;
                let n = (end - cursor).min(buf.len() as u64) as usize;
                source.read_exact(&mut buf[..n]).map_err(err)?;
                dest.write_all(&buf[..n]).map_err(|e| super::CopyFailure::write("写入稀疏文件失败", e))?;
                cursor += n as u64;
            }
        }
        if !more {
            break;
        }
    }
    dest.set_len(len).map_err(|e| super::CopyFailure::write("写入稀疏文件失败", e))?;
    dest.sync_all().map_err(|e| super::CopyFailure::write("写入稀疏文件失败", e))?;
    if dest.metadata().map_err(err)?.len() != len {
        return Err("稀疏文件长度校验失败".into());
    }
    progress(len).map_err(Into::into)
}
