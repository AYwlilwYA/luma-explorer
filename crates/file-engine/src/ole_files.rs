use crate::browse::{browse_error, extended_path, valid_location};
use crate::shell::{describe, item_at, ShellLocation};
use crate::Error;
use std::ffi::OsString;
use std::io::Write;
use std::os::windows::fs::MetadataExt;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL,
};
use windows::Win32::System::Com::Marshal::CoMarshalInterThreadInterfaceInStream;
use windows::Win32::System::Com::StructuredStorage::CoGetInterfaceAndReleaseStream;
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize, DVASPECT_CONTENT, FORMATETC, IDataObject,
    IStream, STGMEDIUM, STGMEDIUM_0, STGM_READ, TYMED_HGLOBAL, TYMED_ISTREAM,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_HDROP, ReleaseStgMedium};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::UI::Shell::{
    DragQueryFileW, HDROP, SHCreateStreamOnFileEx,
    FD_ATTRIBUTES, FD_FILESIZE, FD_WRITESTIME,
};
use windows::core::{PCWSTR, Interface, w};

const FD_W_SIZE: usize = 592;
const FD_W_NAME_OFF: usize = 72;

fn insert_u32(bytes: &mut [u8], off: usize, value: u32) {
    bytes[off..off + 4].copy_from_slice(&value.to_le_bytes());
}

fn insert_u64(bytes: &mut [u8], off: usize, value: u64) {
    bytes[off..off + 8].copy_from_slice(&value.to_le_bytes());
}

fn read_u32(bytes: &[u8], off: usize) -> Option<u32> {
    bytes.get(off..off + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}


pub(crate) fn register_format(name: windows::core::PCWSTR) -> u16 {
    unsafe { RegisterClipboardFormatW(name) as u16 }
}

fn format_for(cf: u16, lindex: i32, tymed: windows::Win32::System::Com::TYMED) -> FORMATETC {
    FORMATETC {
        cfFormat: cf,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex,
        tymed: tymed.0 as u32,
    }
}

fn hdrop_format() -> FORMATETC {
    format_for(CF_HDROP.0, -1, TYMED_HGLOBAL)
}

fn virtual_format(name: PCWSTR, lindex: i32, tymed: windows::Win32::System::Com::TYMED) -> FORMATETC {
    format_for(register_format(name), lindex, tymed)
}

fn query(data: &IDataObject, format: &FORMATETC) -> bool {
    unsafe { data.QueryGetData(format) }.is_ok()
}

fn hglobal_medium(bytes: &[u8]) -> Result<STGMEDIUM, Error> {
    let memory = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) }
        .map_err(|e| Error::Windows(e.code().0 as u32))?;
    let target = unsafe { GlobalLock(memory) } as *mut u8;
    if target.is_null() {
        unsafe { let _ = windows::Win32::Foundation::GlobalFree(Some(memory)); }
        return Err(Error::Windows(8));
    }
    if !bytes.is_empty() {
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len()); }
    }
    let _ = unsafe { GlobalUnlock(memory) };
    Ok(STGMEDIUM {
        tymed: TYMED_HGLOBAL.0 as u32,
        u: STGMEDIUM_0 { hGlobal: memory },
        pUnkForRelease: ManuallyDrop::new(None),
    })
}

fn read_hglobal_medium(medium: &mut STGMEDIUM) -> Result<Vec<u8>, Error> {
    if medium.tymed & TYMED_HGLOBAL.0 as u32 == 0 {
        return Err(Error::Unsupported);
    }
    let memory = unsafe { medium.u.hGlobal };
    let size = unsafe { GlobalSize(memory) };
    if size == 0 || size > 64 * 1024 * 1024 {
        return Err(Error::InvalidRecord);
    }
    let pointer = unsafe { GlobalLock(memory) } as *const u8;
    if pointer.is_null() {
        return Err(Error::InvalidRecord);
    }
    let out = unsafe { std::slice::from_raw_parts(pointer, size) }.to_vec();
    let _ = unsafe { GlobalUnlock(memory) };
    Ok(out)
}

fn hdrop_paths(data: &IDataObject) -> Result<Vec<PathBuf>, Error> {
    let format = hdrop_format();
    if !query(data, &format) {
        return Ok(Vec::new());
    }
    let mut medium = unsafe { data.GetData(&format) }.map_err(browse_error)?;
    if medium.tymed & TYMED_HGLOBAL.0 as u32 == 0 {
        unsafe { ReleaseStgMedium(&mut medium) };
        return Ok(Vec::new());
    }
    let hdrop = HDROP(unsafe { medium.u.hGlobal }.0);
    let count = unsafe { DragQueryFileW(hdrop, 0xFFFF_FFFF, None) };
    if count > 10_000 {
        unsafe { ReleaseStgMedium(&mut medium) };
        return Err(Error::InvalidInput);
    }
    let mut paths = Vec::with_capacity(count as usize);
    for index in 0..count {
        let len = unsafe { DragQueryFileW(hdrop, index, None) };
        if len == 0 {
            continue;
        }
        let mut units = vec![0_u16; len as usize + 1];
        let got = unsafe { DragQueryFileW(hdrop, index, Some(&mut units)) };
        if got > 0 {
            paths.push(PathBuf::from(OsString::from_wide(&units[..got as usize])));
        }
    }
    unsafe { ReleaseStgMedium(&mut medium) };
    Ok(paths)
}

#[derive(Clone, Debug, Default)]
pub struct DropInspection {
    pub real_paths: Vec<PathBuf>,
    pub has_virtual: bool,
    pub has_url: bool,
    pub unbacked_shell: bool,
}

pub fn inspect_drop_data(data: &IDataObject) -> DropInspection {
    let mut out = DropInspection::default();
    let mut seen = std::collections::HashSet::new();
    let mut push = |path: PathBuf| {
        if path.as_os_str().is_empty() {
            return;
        }
        let key = path.to_string_lossy().to_lowercase();
        if seen.insert(key) {
            out.real_paths.push(path);
        }
    };
    if let Ok(paths) = hdrop_paths(data) {
        for path in paths {
            push(path);
        }
    }
    if let Ok(entries) = crate::interop::transfer_items(data) {
        for entry in entries {
            if let Some(path) = entry.file_system_path {
                push(path);
            } else {
                out.unbacked_shell = true;
            }
        }
    }
    let descriptor = virtual_format(w!("FileGroupDescriptorW"), -1, TYMED_HGLOBAL);
    let contents = virtual_format(w!("FileContents"), 0, TYMED_ISTREAM);
    if query(data, &descriptor) {
        out.has_virtual = true;
        if !query(data, &contents) {
            out.unbacked_shell = true;
        }
    }
    for name in [
        w!("UniformResourceLocatorW"),
        w!("text/uri-list"),
        w!("DownloadURL"),
    ] {
        let format = virtual_format(name, -1, TYMED_HGLOBAL);
        if query(data, &format) {
            out.has_url = true;
            break;
        }
    }
    out
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VirtualFileInfo {
    pub name_offset: usize,
    pub size: u64,
    pub attributes: u32,
}

pub(crate) fn parse_file_group_descriptor_w(bytes: &[u8]) -> Result<Vec<VirtualFileInfo>, Error> {
    if bytes.len() < 4 {
        return Err(Error::InvalidRecord);
    }
    let count = read_u32(bytes, 0).unwrap_or(0) as usize;
    if count == 0 || count > 4096 {
        return Err(Error::InvalidInput);
    }
    let needed = 4usize
        .checked_add(count.checked_mul(FD_W_SIZE).ok_or(Error::InvalidInput)?)
        .ok_or(Error::InvalidInput)?;
    if bytes.len() < needed {
        return Err(Error::InvalidRecord);
    }
    let mut items = Vec::with_capacity(count);
    for index in 0..count {
        let base = 4 + index * FD_W_SIZE;
        let attributes = read_u32(bytes, base + 36).ok_or(Error::InvalidRecord)?;
        let low = read_u32(bytes, base + 64).ok_or(Error::InvalidRecord)?;
        let high = read_u32(bytes, base + 68).ok_or(Error::InvalidRecord)?;
        items.push(VirtualFileInfo {
            name_offset: base + FD_W_NAME_OFF,
            size: (u64::from(high) << 32) | u64::from(low),
            attributes,
        });
    }
    Ok(items)
}

fn descriptor_name(bytes: &[u8], item: &VirtualFileInfo) -> String {
    let mut units = Vec::new();
    for index in 0..260 {
        let off = item.name_offset + index * 2;
        let Some(unit) = bytes.get(off..off + 2) else { break };
        let unit = u16::from_le_bytes([unit[0], unit[1]]);
        if unit == 0 {
            break;
        }
        units.push(unit);
    }
    String::from_utf16_lossy(&units)
}

pub(crate) fn safe_virtual_file_name(raw: &str) -> Option<String> {
    if raw.is_empty()
        || raw == "."
        || raw == ".."
        || raw.ends_with(' ')
        || raw.ends_with('.')
        || raw.encode_utf16().count() > 240
    {
        return None;
    }
    if raw.chars().any(|c| {
        c < ' ' || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
    }) {
        return None;
    }
    let stem = raw.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'));
    if reserved {
        return None;
    }
    Some(raw.to_string())
}

fn numbered_name(name: &str, number: u64) -> String {
    if number <= 1 {
        return name.to_string();
    }
    match name.rfind('.') {
        Some(pos) if pos > 0 => format!("{} ({number}){}", &name[..pos], &name[pos..]),
        _ => format!("{name} ({number})"),
    }
}

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempFile {
    path: PathBuf,
    armed: bool,
}

impl TempFile {
    fn create(dest_dir: &Path) -> Result<(Self, std::fs::File), std::io::Error> {
        for _ in 0..256 {
            let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = dest_dir.join(format!(".luma-ole-{}-{seq}.part", std::process::id()));
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(file) => return Ok((Self { path, armed: true }, file)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists))
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn copy_stream(stream: &IStream, file: &mut std::fs::File) -> Result<u64, i32> {
    let mut buffer = vec![0_u8; 128 * 1024];
    let mut total = 0_u64;
    loop {
        let mut read = 0_u32;
        let result = unsafe {
            stream.Read(
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                Some(&mut read),
            )
        };
        if result.is_err() {
            return Err(result.0 & 0xFFFF);
        }
        if read == 0 {
            return Ok(total);
        }
        let chunk = &buffer[..read as usize];
        file.write_all(chunk).map_err(|e| e.raw_os_error().unwrap_or(-1))?;
        total = total.saturating_add(read as u64);
    }
}

fn open_content_stream(data: &IDataObject, index: usize) -> Result<IStream, Error> {
    let format = virtual_format(w!("FileContents"), index as i32, TYMED_ISTREAM);
    if !query(data, &format) {
        return Err(Error::Unsupported);
    }
    let mut medium = unsafe { data.GetData(&format) }.map_err(browse_error)?;
    if medium.tymed & TYMED_ISTREAM.0 as u32 == 0 {
        unsafe { ReleaseStgMedium(&mut medium) };
        return Err(Error::Unsupported);
    }
    let stream = unsafe { (&*medium.u.pstm).clone() };
    unsafe { ReleaseStgMedium(&mut medium) };
    stream.ok_or(Error::Unsupported)
}

fn commit_temp(
    temp: &mut TempFile,
    dest_dir: &Path,
    name: &str,
) -> Result<(PathBuf, bool), i32> {
    let mut number = 1_u64;
    loop {
        let candidate = numbered_name(name, number);
        let target = dest_dir.join(&candidate);
        if target.exists() {
            number += 1;
            if number > 9999 {
                return Err(183);
            }
            continue;
        }
        match std::fs::rename(&temp.path, &target) {
            Ok(()) => {
                temp.disarm();
                return Ok((target, number > 1));
            }
            Err(error) => {
                let code = error.raw_os_error().unwrap_or(-1);
                if error.kind() == std::io::ErrorKind::AlreadyExists || code == 183 || code == 80 {
                    number += 1;
                    if number > 9999 {
                        return Err(code);
                    }
                    continue;
                }
                return Err(code);
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct VirtualImportFailure {
    pub index: usize,
    pub stage: &'static str,
    pub code: i32,
}

#[derive(Clone, Debug, Default)]
pub struct VirtualImportReport {
    pub requested: usize,
    pub created: usize,
    pub failed: usize,
    pub renamed: usize,
    pub bytes: u64,
    pub elapsed_ms: u64,
    pub failures: Vec<VirtualImportFailure>,
}

struct PreparedVirtualItem {
    raw_name: String,
    attributes: u32,
    stream_raw: Option<usize>,
    stream_error: i32,
}

pub struct DropDataHandle {
    items: Vec<PreparedVirtualItem>,
}

unsafe impl Send for DropDataHandle {}

fn marshal_stream_for_thread(stream: &IStream) -> Result<usize, Error> {
    let unknown: windows::core::IUnknown = stream.cast().map_err(browse_error)?;
    let holder =
        unsafe { CoMarshalInterThreadInterfaceInStream(&IStream::IID, &unknown) }
            .map_err(browse_error)?;
    Ok(holder.into_raw() as usize)
}

pub fn marshal_drop_data(data: &IDataObject) -> Result<DropDataHandle, Error> {
    let format = virtual_format(w!("FileGroupDescriptorW"), -1, TYMED_HGLOBAL);
    if !query(data, &format) {
        return Err(Error::Unsupported);
    }
    let bytes = unsafe { data.GetData(&format) }
        .map_err(browse_error)
        .and_then(|mut medium| {
            let result = read_hglobal_medium(&mut medium);
            unsafe { ReleaseStgMedium(&mut medium) };
            result
        })?;
    let infos = parse_file_group_descriptor_w(&bytes)?;
    let mut items = Vec::with_capacity(infos.len());
    for (index, info) in infos.iter().enumerate() {
        let raw_name = descriptor_name(&bytes, info);
        let mut stream_raw = None;
        let mut stream_error = 0i32;
        if info.attributes & FILE_ATTRIBUTE_DIRECTORY.0 == 0 {
            match open_content_stream(data, index) {
                Ok(stream) => match marshal_stream_for_thread(&stream) {
                    Ok(raw) => stream_raw = Some(raw),
                    Err(_) => stream_error = -2,
                },
                Err(error) => {
                    stream_error = match error {
                        Error::Windows(code) => code as i32,
                        _ => -1,
                    };
                }
            }
        }
        items.push(PreparedVirtualItem {
            raw_name,
            attributes: info.attributes,
            stream_raw,
            stream_error,
        });
    }
    Ok(DropDataHandle { items })
}

impl DropDataHandle {
    pub fn import_virtual_files(self, dest_dir: PathBuf, request: u64) -> VirtualImportReport {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let com_owned = hr.is_ok();
        let report = self.import(dest_dir, request, std::time::Instant::now());
        if com_owned {
            unsafe { CoUninitialize() };
        }
        report
    }

    fn import(
        self,
        dest_dir: PathBuf,
        request: u64,
        started: std::time::Instant,
    ) -> VirtualImportReport {
        let mut report = VirtualImportReport::default();
        let fail = |report: &mut VirtualImportReport, index: usize, stage: &'static str, code: i32| {
            report.failed += 1;
            report.failures.push(VirtualImportFailure { index, stage, code });
        };
        if !dest_dir.is_absolute() || !dest_dir.is_dir() || !valid_location(&dest_dir) {
            tracing::info!(
                "virtual_import request={request} category=attachment descriptors=0 created=0 failed=1 renamed=0 bytes=0 elapsed_ms=0"
            );
            tracing::info!(
                "virtual_import_fail request={request} index=0 stage=dest code=3"
            );
            fail(&mut report, 0, "dest", 3);
            return report;
        }
        if self.items.is_empty() {
            tracing::info!(
                "virtual_import request={request} category=attachment descriptors=0 created=0 failed=1 renamed=0 bytes=0 elapsed_ms=0"
            );
            tracing::info!(
                "virtual_import_fail request={request} index=0 stage=descriptor code=-1"
            );
            fail(&mut report, 0, "descriptor", -1);
            return report;
        }
        report.requested = self.items.len();
        for (index, item) in self.items.iter().enumerate() {
            let Some(name) = safe_virtual_file_name(&item.raw_name) else {
                fail(&mut report, index, "name", -1);
                continue;
            };
            if item.attributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0 {
                fail(&mut report, index, "directory", -1);
                continue;
            }
            if item.stream_error != 0 {
                fail(&mut report, index, "stream", item.stream_error);
                continue;
            }
            let Some(raw) = item.stream_raw else {
                fail(&mut report, index, "stream", -1);
                continue;
            };
            let helper = std::mem::ManuallyDrop::new(unsafe { IStream::from_raw(raw as *mut std::ffi::c_void) });
            let stream: IStream = match unsafe { CoGetInterfaceAndReleaseStream(&*helper) } {
                Ok(stream) => stream,
                Err(error) => {
                    fail(&mut report, index, "stream", error.code().0 & 0xFFFF);
                    continue;
                }
            };
            let (mut temp, mut file) = match TempFile::create(&dest_dir) {
                Ok(pair) => pair,
                Err(error) => {
                    fail(&mut report, index, "temp", error.raw_os_error().unwrap_or(-1));
                    continue;
                }
            };
            let copied = match copy_stream(&stream, &mut file) {
                Ok(copied) => copied,
                Err(code) => {
                    fail(&mut report, index, "stream", code);
                    continue;
                }
            };
            drop(file);
            match commit_temp(&mut temp, &dest_dir, &name) {
                Ok((_target, renamed)) => {
                    report.created += 1;
                    if renamed {
                        report.renamed += 1;
                    }
                    report.bytes = report.bytes.saturating_add(copied);
                }
                Err(code) => {
                    fail(&mut report, index, "rename", code);
                }
            }
        }
        report.elapsed_ms = started.elapsed().as_millis() as u64;
        tracing::info!(
            "virtual_import request={request} category=attachment descriptors={} created={} failed={} renamed={} bytes={} elapsed_ms={}",
            report.requested,
            report.created,
            report.failed,
            report.renamed,
            report.bytes,
            report.elapsed_ms
        );
        for failure in &report.failures {
            tracing::info!(
                "virtual_import_fail request={request} index={} stage={} code={}",
                failure.index,
                failure.stage,
                failure.code
            );
        }
        report
    }
}

pub(crate) fn add_preferred_drop_effect(data: &IDataObject, is_move: bool) -> Result<(), Error> {
    let format = virtual_format(w!("Preferred DropEffect"), -1, TYMED_HGLOBAL);
    let mut medium = hglobal_medium(&if is_move { 2_u32 } else { 5_u32 }.to_le_bytes())?;
    if let Err(error) = unsafe { data.SetData(&format, &medium, true) } {
        unsafe { ReleaseStgMedium(&mut medium) };
        return Err(browse_error(error));
    }
    Ok(())
}

fn shell_selection_paths(selection: &[ShellLocation]) -> Result<Vec<Option<PathBuf>>, Error> {
    selection
        .iter()
        .map(|location| match location {
            ShellLocation::Path(path) if valid_location(path) => Ok(Some(path.clone())),
            _ => {
                let entry = describe(&item_at(location)?)?;
                if entry.file_system_path.is_some() {
                    Ok(entry.file_system_path)
                } else {
                    Ok(None)
                }
            }
        })
        .collect()
}

fn file_time(metadata: &std::fs::Metadata) -> u64 {
    metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs().saturating_mul(10_000_000).saturating_add(u64::from(d.subsec_nanos()) / 100).saturating_add(116_444_736_000_000_000))
        .unwrap_or(0)
}

pub(crate) fn add_clipboard_virtual_formats(
    data: &IDataObject,
    selection: &[ShellLocation],
) -> Result<(), Error> {
    let paths = shell_selection_paths(selection)?;
    let present: Vec<(usize, PathBuf)> = paths
        .into_iter()
        .enumerate()
        .filter_map(|(index, path)| path.map(|p| (index, p)))
        .collect();
    if present.is_empty() || present.len() > 4096 {
        return Err(Error::InvalidInput);
    }
    let mut bytes = vec![0_u8; 4 + present.len() * FD_W_SIZE];
    insert_u32(&mut bytes, 0, present.len() as u32);
    let mut file_indices = Vec::new();
    for (slot, (_index, path)) in present.iter().enumerate() {
        let metadata = std::fs::metadata(path).map_err(|e| Error::Io(e))?;
        let base = 4 + slot * FD_W_SIZE;
        let flags = (FD_ATTRIBUTES.0 | FD_FILESIZE.0 | FD_WRITESTIME.0) as u32;
        insert_u32(&mut bytes, base, flags);
        insert_u32(&mut bytes, base + 36, metadata.file_attributes());
        let time = file_time(&metadata);
        insert_u64(&mut bytes, base + 56, time);
        insert_u64(&mut bytes, base + 64, metadata.len());
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if name.is_empty() {
            return Err(Error::InvalidInput);
        }
        let units: Vec<u16> = name.encode_utf16().take(259).collect();
        for (i, unit) in units.iter().enumerate() {
            let off = base + FD_W_NAME_OFF + i * 2;
            bytes[off..off + 2].copy_from_slice(&unit.to_le_bytes());
        }
        if metadata.is_file() {
            file_indices.push((slot, path.clone()));
        }
    }
    let descriptor = virtual_format(w!("FileGroupDescriptorW"), -1, TYMED_HGLOBAL);
    let mut medium = hglobal_medium(&bytes)?;
    if let Err(error) = unsafe { data.SetData(&descriptor, &medium, true) } {
        unsafe { ReleaseStgMedium(&mut medium) };
        return Err(browse_error(error));
    }
    for (slot, path) in file_indices {
        let wide: Vec<u16> = extended_path(&path)
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let stream = unsafe {
            SHCreateStreamOnFileEx(
                PCWSTR(wide.as_ptr()),
                STGM_READ.0 as u32,
                FILE_ATTRIBUTE_NORMAL.0,
                false,
                None::<&IStream>,
            )
        }
        .map_err(browse_error)?;
        let mut medium = STGMEDIUM {
            tymed: TYMED_ISTREAM.0 as u32,
            u: STGMEDIUM_0 {
                pstm: ManuallyDrop::new(Some(stream)),
            },
            pUnkForRelease: ManuallyDrop::new(None),
        };
        let format = virtual_format(w!("FileContents"), slot as i32, TYMED_ISTREAM);
        if let Err(error) = unsafe { data.SetData(&format, &medium, true) } {
            unsafe { ReleaseStgMedium(&mut medium) };
            return Err(browse_error(error));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_file_names_reject_traversal_reserved_and_invalid_characters() {
        assert_eq!(safe_virtual_file_name("report.txt").as_deref(), Some("report.txt"));
        assert_eq!(safe_virtual_file_name("报销单.xlsx").as_deref(), Some("报销单.xlsx"));
        assert!(safe_virtual_file_name("..\\evil.txt").is_none());
        assert!(safe_virtual_file_name("a/b.txt").is_none());
        assert!(safe_virtual_file_name("a:b.txt").is_none());
        assert!(safe_virtual_file_name("CON.txt").is_none());
        assert!(safe_virtual_file_name("com1.log").is_none());
        assert!(safe_virtual_file_name("trailing. ").is_none());
        assert!(safe_virtual_file_name("").is_none());
        assert!(safe_virtual_file_name("..").is_none());
    }

    #[test]
    fn numbered_names_keep_extension() {
        assert_eq!(numbered_name("a.txt", 1), "a.txt");
        assert_eq!(numbered_name("a.txt", 2), "a (2).txt");
        assert_eq!(numbered_name("README", 3), "README (3)");
    }

    #[test]
    fn descriptor_parser_reads_count_names_sizes_and_attributes() {
        let mut bytes = vec![0_u8; 4 + 2 * FD_W_SIZE];
        insert_u32(&mut bytes, 0, 2);
        insert_u32(&mut bytes, 4 + 36, 0x20);
        insert_u64(&mut bytes, 4 + 64, 0x1_0000_0005);
        let name: Vec<u16> = "附件.txt".encode_utf16().collect();
        for (i, unit) in name.iter().enumerate() {
            bytes[4 + FD_W_NAME_OFF + i * 2..4 + FD_W_NAME_OFF + i * 2 + 2]
                .copy_from_slice(&unit.to_le_bytes());
        }
        insert_u32(&mut bytes, 4 + FD_W_SIZE + 36, FILE_ATTRIBUTE_DIRECTORY.0);
        let items = parse_file_group_descriptor_w(&bytes).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].size, 0x1_0000_0005);
        assert_eq!(descriptor_name(&bytes, &items[0]), "附件.txt");
        assert_eq!(items[1].attributes & FILE_ATTRIBUTE_DIRECTORY.0, FILE_ATTRIBUTE_DIRECTORY.0);
        assert!(parse_file_group_descriptor_w(&bytes[..bytes.len() - 1]).is_err());
        assert!(parse_file_group_descriptor_w(&bytes[..3]).is_err());
    }
}
