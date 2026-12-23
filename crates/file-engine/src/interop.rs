use crate::browse::{browse_error, extended_path, valid_location};
pub use crate::drag::DragMode;
use crate::ntfs::OwnedHandle;
use crate::shell::{ShellEntry, ShellLocation, Sta, describe, item_at, reference, wide};
use crate::{Browser, Error, Request};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::*;
use windows::Win32::Security::{
    DACL_SECURITY_INFORMATION, GROUP_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR,
};
use windows::Win32::Storage::CloudFilters::CfGetPlaceholderStateFromAttributeTag;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IBindCtx, IDataObject, IPersistFile, STGM_READ,
};
use windows::Win32::System::Ole::{
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DoDragDrop, IDropSource,
    OleFlushClipboard, OleGetClipboard, OleSetClipboard,
};
use windows::Win32::UI::Shell::*;
use windows::core::{Interface, PCWSTR, PWSTR};

fn data_object(selection: &[ShellLocation]) -> Result<IDataObject, Error> {
    if !(1..=4096).contains(&selection.len()) {
        return Err(Error::InvalidInput);
    }
    let ids = selection
        .iter()
        .map(|locator| reference(&item_at(locator)?))
        .collect::<Result<Vec<_>, Error>>()?;
    let pointers = ids
        .iter()
        .map(|id| id.0.as_ptr().cast())
        .collect::<Vec<_>>();
    let array = unsafe { SHCreateShellItemArrayFromIDLists(&pointers) }.map_err(browse_error)?;
    unsafe { array.BindToHandler(None::<&IBindCtx>, &BHID_DataObject) }.map_err(browse_error)
}

pub use crate::ole_files::{
    DropDataHandle, DropInspection, VirtualImportFailure, VirtualImportReport, inspect_drop_data,
    marshal_drop_data,
};

pub fn inspect_clipboard() -> Result<DropInspection, Error> {
    let _sta = Sta::enter()?;
    let data = unsafe { OleGetClipboard() }.map_err(browse_error)?;
    Ok(inspect_drop_data(&data))
}

pub fn marshal_clipboard_data() -> Result<DropDataHandle, Error> {
    let _sta = Sta::enter()?;
    let data = unsafe { OleGetClipboard() }.map_err(browse_error)?;
    marshal_drop_data(&data)
}

pub fn copy_to_clipboard(selection: &[ShellLocation]) -> Result<(), Error> {
    set_clipboard_files(selection, false)
}

pub fn set_clipboard_files(selection: &[ShellLocation], is_move: bool) -> Result<(), Error> {
    let _sta = Sta::enter()?;
    let data = data_object(selection)?;
    crate::ole_files::add_preferred_drop_effect(&data, is_move)?;
    crate::ole_files::add_clipboard_virtual_formats(&data, selection)?;
    unsafe { OleSetClipboard(&data) }.map_err(browse_error)
}

pub fn flush_clipboard() -> Result<(), Error> {
    let _sta = Sta::enter()?;
    unsafe { OleFlushClipboard() }.map_err(browse_error)
}

pub fn with_transfer_data<T>(
    selection: &[ShellLocation],
    host: impl FnOnce(&IDataObject) -> Result<T, Error>,
) -> Result<T, Error> {
    let _sta = Sta::enter()?;
    host(&data_object(selection)?)
}

pub fn clipboard_items() -> Result<Vec<ShellEntry>, Error> {
    let _sta = Sta::enter()?;
    let data = unsafe { OleGetClipboard() }.map_err(browse_error)?;
    transfer_items(&data)
}

pub fn transfer_items(data: &IDataObject) -> Result<Vec<ShellEntry>, Error> {
    let _sta = Sta::enter()?;
    let array: IShellItemArray =
        unsafe { SHCreateShellItemArrayFromDataObject(data) }.map_err(browse_error)?;
    let count = unsafe { array.GetCount() }.map_err(browse_error)?;
    if count > 10_000 {
        return Err(Error::InvalidInput);
    }
    (0..count)
        .map(|index| describe(&unsafe { array.GetItemAt(index) }.map_err(browse_error)?))
        .collect()
}

pub fn start_drag(
    selection: &[ShellLocation],
    input: &IDropSource,
    allow_move: bool,
    allow_link: bool,
) -> Result<DROPEFFECT, Error> {
    start_drag_with_mode(selection, input, DragMode::Files, allow_move, allow_link)
}

fn prepare_drag(selection: &[ShellLocation], mode: DragMode) -> Result<IDataObject, Error> {
    use crate::drag::{add_text, paths_text, text_data};
    match mode {
        DragMode::Files => data_object(selection),
        DragMode::Paths => Ok(text_data(paths_text(selection)?)),
        DragMode::FilesAndPaths => {
            let data = data_object(selection)?;
            add_text(&data, &paths_text(selection)?)?;
            Ok(data)
        }
    }
}

pub fn with_drag_data<T>(
    selection: &[ShellLocation],
    mode: DragMode,
    host: impl FnOnce(&IDataObject) -> Result<T, Error>,
) -> Result<T, Error> {
    let _sta = Sta::enter()?;
    host(&prepare_drag(selection, mode)?)
}

pub fn start_drag_with_mode(
    selection: &[ShellLocation],
    input: &IDropSource,
    mode: DragMode,
    allow_move: bool,
    allow_link: bool,
) -> Result<DROPEFFECT, Error> {
    let _sta = Sta::enter()?;
    let data = prepare_drag(selection, mode)?;
    let allow_move = allow_move && mode == DragMode::Files;
    let allow_link = allow_link && mode == DragMode::Files;
    let allowed = DROPEFFECT(
        DROPEFFECT_COPY.0
            | (if allow_move { DROPEFFECT_MOVE.0 } else { 0 })
            | (if allow_link { DROPEFFECT_LINK.0 } else { 0 }),
    );
    let mut actual = DROPEFFECT(0);
    unsafe { DoDragDrop(&data, input, allowed, &mut actual) }
        .ok()
        .map_err(browse_error)?;
    Ok(actual)
}

pub fn with_native_context<T>(
    location: &ShellLocation,
    host: impl FnOnce(&IContextMenu) -> Result<T, Error>,
) -> Result<T, Error> {
    let _sta = Sta::enter()?;
    let item = item_at(location)?;
    let menu: IContextMenu =
        unsafe { item.BindToHandler(None::<&IBindCtx>, &BHID_SFUIObject) }.map_err(browse_error)?;
    host(&menu)
}

impl Browser {
    pub fn hard_link_names(&self, path: PathBuf) -> Result<Request<Vec<PathBuf>>, Error> {
        use std::path::{Component, Prefix};
        let drive = match path.components().next() {
            Some(Component::Prefix(p)) => match p.kind() {
                Prefix::Disk(d) | Prefix::VerbatimDisk(d) => d,
                _ => return Err(Error::Unsupported),
            },
            _ => return Err(Error::InvalidInput),
        };
        if !valid_location(&path) {
            return Err(Error::InvalidInput);
        }
        self.submit("hard_link_names", move |cancel| {
            use std::sync::atomic::Ordering::Relaxed;
            let source = OwnedHandle::open(
                &extended_path(&path),
                FILE_READ_ATTRIBUTES.0,
                FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_OPEN_NO_RECALL,
            )
            .map_err(browse_error)?;
            let info = source.file_info().map_err(browse_error)?;
            if info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT.0 | FILE_ATTRIBUTE_DIRECTORY.0)
                != 0
            {
                return Err(Error::Unsupported);
            }
            let native = wide(&extended_path(&path));
            let mut buffer = vec![0_u16; 32_768];
            let mut count = buffer.len() as u32;
            let find = FindNames(
                unsafe {
                    FindFirstFileNameW(
                        PCWSTR(native.as_ptr()),
                        0,
                        &mut count,
                        PWSTR(buffer.as_mut_ptr()),
                    )
                }
                .map_err(browse_error)?,
            );
            let mut paths = Vec::new();
            loop {
                if cancel.load(Relaxed) {
                    return Err(Error::Cancelled);
                }
                let end = buffer
                    .iter()
                    .position(|part| *part == 0)
                    .ok_or(Error::InvalidRecord)?;
                if end == 0 || buffer[0] != u16::from(b'\\') {
                    return Err(Error::InvalidRecord);
                }
                let mut candidate = OsString::from(format!("{}:", char::from(drive)));
                candidate.push(OsString::from_wide(&buffer[..end]));
                let candidate = PathBuf::from(candidate);
                if valid_location(&candidate)
                    && candidate
                        .ancestors()
                        .skip(1)
                        .filter(|path| path.is_absolute())
                        .all(|folder| {
                            OwnedHandle::open(
                                &extended_path(folder),
                                FILE_LIST_DIRECTORY.0,
                                FILE_FLAG_BACKUP_SEMANTICS,
                            )
                            .is_ok()
                        })
                    && OwnedHandle::open(
                        &extended_path(&candidate),
                        FILE_READ_ATTRIBUTES.0,
                        FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_OPEN_NO_RECALL,
                    )
                    .and_then(|handle| handle.file_info())
                    .is_ok_and(|observed| {
                        observed.dwVolumeSerialNumber == info.dwVolumeSerialNumber
                            && observed.nFileIndexHigh == info.nFileIndexHigh
                            && observed.nFileIndexLow == info.nFileIndexLow
                    })
                {
                    paths.push(candidate);
                }
                count = buffer.len() as u32;
                buffer.fill(0);
                match unsafe { FindNextFileNameW(find.0, &mut count, PWSTR(buffer.as_mut_ptr())) } {
                    Ok(()) => {}
                    Err(error)
                        if error.code()
                            == windows::Win32::Foundation::ERROR_HANDLE_EOF.to_hresult() =>
                    {
                        break;
                    }
                    Err(error) => return Err(browse_error(error)),
                }
            }
            Ok(paths)
        })
    }
    pub fn create_shortcut(&self, link: PathBuf, target: PathBuf) -> Result<Request<()>, Error> {
        if !valid_location(&link)
            || !valid_location(&target)
            || !link
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))
        {
            return Err(Error::InvalidInput);
        }
        self.submit_operation("create_shortcut", move |cancel| {
            use std::sync::atomic::Ordering::Relaxed;
            if cancel.load(Relaxed) {
                return Err(Error::Cancelled);
            }
            let _sta = Sta::enter()?;
            let shell_link: IShellLinkW =
                unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }
                    .map_err(browse_error)?;
            unsafe { shell_link.SetPath(PCWSTR(wide(target.as_os_str()).as_ptr())) }
                .map_err(browse_error)?;
            let save: IPersistFile = shell_link.cast().map_err(browse_error)?;
            let link = extended_path(&link);
            std::fs::File::create_new(&link)?;
            if unsafe { save.Save(PCWSTR(wide(&link).as_ptr()), true) }.is_err() {
                let _ = std::fs::remove_file(&link);
                return Err(Error::OutcomeUnknown);
            }
            Ok(())
        })
    }

    pub fn read_shortcut(&self, link: PathBuf) -> Result<Request<PathBuf>, Error> {
        if !valid_location(&link) {
            return Err(Error::InvalidInput);
        }
        self.submit("read_shortcut", move |_| {
            let _sta = Sta::enter()?;
            let shell_link: IShellLinkW =
                unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }
                    .map_err(browse_error)?;
            let store: IPersistFile = shell_link.cast().map_err(browse_error)?;
            unsafe { store.Load(PCWSTR(wide(&extended_path(&link)).as_ptr()), STGM_READ) }
                .map_err(browse_error)?;
            let mut units = vec![0_u16; 32_768];
            unsafe { shell_link.GetPath(&mut units, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32) }
                .map_err(browse_error)?;
            let end = units
                .iter()
                .position(|unit| *unit == 0)
                .ok_or(Error::InvalidRecord)?;
            if end == 0 {
                return Err(Error::Unsupported);
            }
            Ok(OsString::from_wide(&units[..end]).into())
        })
    }

    pub fn security_descriptor(&self, path: PathBuf) -> Result<Request<String>, Error> {
        if !valid_location(&path) {
            return Err(Error::InvalidInput);
        }
        self.submit("security_descriptor", move |_| {
            let path = wide(&extended_path(&path));
            let mut descriptor = PSECURITY_DESCRIPTOR::default();
            let mask =
                OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
            unsafe {
                GetNamedSecurityInfoW(
                    PCWSTR(path.as_ptr()),
                    SE_FILE_OBJECT,
                    mask,
                    None,
                    None,
                    None,
                    None,
                    &mut descriptor,
                )
            }
            .ok()
            .map_err(browse_error)?;
            let _descriptor = LocalBuffer(HLOCAL(descriptor.0));
            let mut text = PWSTR::null();
            unsafe {
                ConvertSecurityDescriptorToStringSecurityDescriptorW(
                    descriptor, 1, mask, &mut text, None,
                )
            }
            .map_err(browse_error)?;
            let _text = LocalBuffer(HLOCAL(text.0.cast()));
            unsafe { text.to_string() }.map_err(|_| Error::InvalidRecord)
        })
    }

    pub fn cloud_state(&self, path: PathBuf) -> Result<Request<u32>, Error> {
        if !valid_location(&path) {
            return Err(Error::InvalidInput);
        }
        self.submit("cloud_state", move |_| {
            let handle = OwnedHandle::open(
                &extended_path(&path),
                FILE_READ_ATTRIBUTES.0,
                FILE_FLAG_BACKUP_SEMANTICS
                    | FILE_FLAG_OPEN_REPARSE_POINT
                    | FILE_FLAG_OPEN_NO_RECALL,
            )
            .map_err(browse_error)?;
            let mut info = FILE_ATTRIBUTE_TAG_INFO::default();
            unsafe {
                GetFileInformationByHandleEx(
                    handle.0,
                    FileAttributeTagInfo,
                    std::ptr::from_mut(&mut info).cast(),
                    std::mem::size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
                )
            }
            .map_err(browse_error)?;
            let state = unsafe {
                CfGetPlaceholderStateFromAttributeTag(info.FileAttributes, info.ReparseTag)
            }
            .0 as u32;
            if state == u32::MAX {
                return Err(Error::Unsupported);
            }
            Ok(state)
        })
    }
}

struct LocalBuffer(HLOCAL);
impl Drop for LocalBuffer {
    fn drop(&mut self) {
        let _ = unsafe { LocalFree(Some(self.0)) };
    }
}
struct FindNames(windows::Win32::Foundation::HANDLE);
impl Drop for FindNames {
    fn drop(&mut self) {
        let _ = unsafe { FindClose(self.0) };
    }
}
