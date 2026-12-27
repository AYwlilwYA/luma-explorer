use crate::Error;
use crate::record::{REPARSE_POINT, Record, read_le, visit_records};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_HANDLE_EOF, ERROR_INVALID_DRIVE,
    ERROR_JOURNAL_DELETE_IN_PROGRESS, ERROR_JOURNAL_ENTRY_DELETED, ERROR_JOURNAL_NOT_ACTIVE,
    ERROR_NOT_READY, ERROR_PATH_NOT_FOUND, GENERIC_READ, HANDLE,
};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_NO_RECALL,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_FLAGS_AND_ATTRIBUTES, FILE_LIST_DIRECTORY,
    FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    GetFileInformationByHandle, GetVolumeInformationW, GetVolumeNameForVolumeMountPointW,
    OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    FSCTL_ENUM_USN_DATA, FSCTL_QUERY_USN_JOURNAL, FSCTL_READ_USN_JOURNAL, MFT_ENUM_DATA_V0,
    READ_USN_JOURNAL_DATA_V1,
};
use windows::core::PCWSTR;

pub(crate) const BUFFER_SIZE: usize = 1 << 20;

#[path = "ntfs_links.rs"]
mod links;

#[derive(Clone)]
pub(crate) struct Location {
    pub guid: String,
    serial: u32,
}

impl Location {
    pub(crate) fn resolve(drive: char) -> Result<Self, Error> {
        let root = wide(OsStr::new(&format!("{drive}:\\")));
        let mut guid = [0; 64];
        unsafe { GetVolumeNameForVolumeMountPointW(PCWSTR(root.as_ptr()), &mut guid) }
            .map_err(native)?;
        let guid = String::from_utf16_lossy(
            &guid[..guid
                .iter()
                .position(|unit| *unit == 0)
                .ok_or(Error::InvalidRecord)?],
        );
        let mut fs = [0; 32];
        let mut serial = 0;
        let guid_wide = wide(OsStr::new(&guid));
        unsafe {
            GetVolumeInformationW(
                PCWSTR(guid_wide.as_ptr()),
                None,
                Some(&mut serial),
                None,
                None,
                Some(&mut fs),
            )
        }
        .map_err(native)?;
        if !fs.starts_with(&[78, 84, 70, 83, 0]) {
            return Err(Error::Unsupported);
        }
        Ok(Self { guid, serial })
    }

    pub(crate) fn identity(&self) -> String {
        volume_identity(&self.guid, self.serial)
    }

    pub(crate) fn visibility(&self) -> Visibility<'_> {
        Visibility {
            location: self,
            checked: HashMap::new(),
        }
    }
}

pub(crate) fn volume_identity(guid: &str, serial: u32) -> String {
    format!("{}:{serial:08x}", guid.to_ascii_lowercase())
}

pub(crate) struct OwnedHandle(pub(crate) HANDLE);

impl OwnedHandle {
    pub(crate) fn open(
        path: &OsStr,
        access: u32,
        flags: FILE_FLAGS_AND_ATTRIBUTES,
    ) -> Result<Self, windows::core::Error> {
        let path = wide(path);
        let handle = unsafe {
            CreateFileW(
                PCWSTR(path.as_ptr()),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                flags,
                None,
            )?
        };
        Ok(Self(handle))
    }

    pub(crate) fn file_info(&self) -> Result<BY_HANDLE_FILE_INFORMATION, windows::core::Error> {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        unsafe { GetFileInformationByHandle(self.0, &mut info)? };
        Ok(info)
    }

    fn ioctl<T>(
        &self,
        code: u32,
        input: Option<&T>,
        output: &mut [u8],
    ) -> Result<usize, windows::core::Error> {
        let mut returned = 0_u32;
        unsafe {
            DeviceIoControl(
                self.0,
                code,
                input.map(|arg| std::ptr::from_ref(arg).cast()),
                input.map_or(0, |_| std::mem::size_of::<T>() as u32),
                Some(output.as_mut_ptr().cast()),
                output.len() as u32,
                Some(&mut returned),
                None,
            )?
        };
        Ok(returned as usize)
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub(crate) struct Visibility<'a> {
    location: &'a Location,
    checked: HashMap<PathBuf, u64>,
}

impl Visibility<'_> {
    // 沿卷内相对路径打开，交给文件系统处理大小写和短文件名。
    pub(crate) fn search_scope(&self, path: &Path) -> Result<Option<(usize, u64)>, Error> {
        let mut current = PathBuf::from(&self.location.guid);
        let mut scope = None;
        for (depth, component) in path.components().enumerate() {
            let std::path::Component::Normal(name) = component else {
                return Err(Error::InvalidInput);
            };
            if name.encode_wide().any(|unit| unit == 0 || unit == 58) {
                return Err(Error::InvalidInput);
            }
            current.push(name);
            let (id, attributes) = self.check(&current, FILE_LIST_DIRECTORY.0)
                .ok_or(Error::AccessDenied)?;
            if attributes & (crate::record::DIRECTORY | REPARSE_POINT) != crate::record::DIRECTORY {
                return Err(Error::Unsupported);
            }
            scope = Some((depth, id));
        }
        Ok(scope)
    }

    pub(crate) fn allows(&mut self, path: &Path, identities: &[(u64, u32)]) -> bool {
        let mut current = PathBuf::from(&self.location.guid);
        if !self.checked.contains_key(&current) {
            if self.check(&current, FILE_LIST_DIRECTORY.0).is_none() {
                return false;
            }
            self.checked.insert(current.clone(), 5);
        }
        let mut parts = path.components();
        for (position, &(expected_id, _)) in identities.iter().enumerate() {
            let Some(part) = parts.next() else {
                return false;
            };
            current.push(part.as_os_str());
            let last = position + 1 == identities.len();
            if !last && self.checked.get(&current) == Some(&expected_id) {
                continue;
            }
            let access = if last {
                FILE_READ_ATTRIBUTES.0
            } else {
                FILE_LIST_DIRECTORY.0
            };
            let Some((id, attributes)) = self.check(&current, access) else {
                return false;
            };
            if id != expected_id || (!last && attributes & REPARSE_POINT != 0) {
                return false;
            }
            if !last {
                if self.checked.len() >= 4_096 {
                    self.checked.clear();
                }
                self.checked.insert(current.clone(), expected_id);
            }
        }
        parts.next().is_none()
    }

    fn check(&self, path: &Path, access: u32) -> Option<(u64, u32)> {
        let handle = OwnedHandle::open(
            path.as_os_str(),
            access,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_OPEN_NO_RECALL,
        )
        .ok()?;
        let info = handle.file_info().ok()?;
        if info.dwVolumeSerialNumber != self.location.serial {
            return None;
        }
        let id = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
        Some((id, info.dwFileAttributes))
    }
}

pub(crate) struct Journal {
    pub id: u64,
    pub first: i64,
    pub next: i64,
}

pub(crate) struct Volume {
    handle: OwnedHandle,
}

impl Volume {
    pub(crate) fn open(location: &Location) -> Result<Self, Error> {
        let device = location.guid.trim_end_matches('\\');
        let handle = OwnedHandle::open(
            OsStr::new(device),
            GENERIC_READ.0,
            FILE_FLAGS_AND_ATTRIBUTES(0),
        )
        .map_err(native)?;
        Ok(Self { handle })
    }

    pub(crate) fn journal(&self) -> Result<Journal, Error> {
        let mut buffer = [0_u8; 128];
        let size = self
            .handle
            .ioctl::<()>(FSCTL_QUERY_USN_JOURNAL, None, &mut buffer)
            .map_err(native)?;
        let returned = buffer.get(..size).ok_or(Error::InvalidRecord)?;
        let id = u64::from_le_bytes(read_le(returned, 0)?);
        let first = i64::from_le_bytes(read_le(returned, 8)?);
        let next = i64::from_le_bytes(read_le(returned, 16)?);
        let lowest_valid = i64::from_le_bytes(read_le(returned, 24)?);
        Ok(Journal {
            id,
            first: first.max(lowest_valid),
            next,
        })
    }

    pub(crate) fn enumerate(
        &self,
        buffer: &mut [u8],
        stop: &AtomicBool,
        mut visit: impl FnMut(&Record) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut input = MFT_ENUM_DATA_V0 {
            StartFileReferenceNumber: 0,
            LowUsn: 0,
            HighUsn: i64::MAX,
        };
        while !stop.load(Relaxed) {
            let returned = match self.handle.ioctl(FSCTL_ENUM_USN_DATA, Some(&input), buffer) {
                Ok(size) => buffer.get(..size).ok_or(Error::InvalidRecord)?,
                Err(error) if error.code() == ERROR_HANDLE_EOF.to_hresult() => return Ok(()),
                Err(error) => return Err(native(error)),
            };
            let next = u64::from_le_bytes(read_le(returned, 0)?);
            if next <= input.StartFileReferenceNumber {
                return Err(Error::InvalidRecord);
            }
            visit_records(&returned[8..], &mut visit)?;
            input.StartFileReferenceNumber = next;
        }
        Err(Error::Closed)
    }

    pub(crate) fn read(
        &self,
        journal: u64,
        start: i64,
        buffer: &mut [u8],
        mut visit: impl FnMut(&Record) -> Result<(), Error>,
    ) -> Result<i64, Error> {
        let input = READ_USN_JOURNAL_DATA_V1 {
            StartUsn: start,
            ReasonMask: u32::MAX,
            ReturnOnlyOnClose: 0,
            Timeout: 0,
            BytesToWaitFor: 0,
            UsnJournalID: journal,
            MinMajorVersion: 2,
            MaxMajorVersion: 2,
        };
        let size = self
            .handle
            .ioctl(FSCTL_READ_USN_JOURNAL, Some(&input), buffer)
            .map_err(native)?;
        let returned = buffer.get(..size).ok_or(Error::InvalidRecord)?;
        let next = i64::from_le_bytes(read_le(returned, 0)?);
        if next < start {
            return Err(Error::JournalGap);
        }
        visit_records(&returned[8..], &mut visit)?;
        Ok(next)
    }
}

fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain([0]).collect()
}

fn native(error: windows::core::Error) -> Error {
    let code = error.code();
    if code == ERROR_ACCESS_DENIED.to_hresult() {
        return Error::AccessDenied;
    }
    if [
        ERROR_INVALID_DRIVE,
        ERROR_NOT_READY,
        ERROR_FILE_NOT_FOUND,
        ERROR_PATH_NOT_FOUND,
    ]
    .iter()
    .any(|candidate| candidate.to_hresult() == code)
    {
        return Error::Offline;
    }
    if code == ERROR_JOURNAL_NOT_ACTIVE.to_hresult() {
        return Error::JournalUnavailable;
    }
    if [
        ERROR_JOURNAL_DELETE_IN_PROGRESS,
        ERROR_JOURNAL_ENTRY_DELETED,
    ]
    .iter()
    .any(|candidate| candidate.to_hresult() == code)
    {
        return Error::JournalGap;
    }
    Error::Windows(code.0 as u32)
}
