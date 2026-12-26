use crate::browse::{browse_error, valid_location};
use crate::{Browser, Error, Request};
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use windows::Win32::Foundation::{HWND, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx};
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::SystemServices::{SFGAO_FILESYSTEM, SFGAO_FOLDER};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{Interface, PCWSTR, PWSTR};

pub(crate) struct Sta;

impl Sta {
    pub(crate) fn enter() -> Result<Self, Error> {
        unsafe { OleInitialize(None) }.map_err(browse_error)?;
        Ok(Self)
    }
}

impl Drop for Sta {
    fn drop(&mut self) {
        unsafe { OleUninitialize() };
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShellRoot {
    ThisPc,
    Network,
    RecycleBin,
    Libraries,
    OneDrive,
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct ShellRef(pub(crate) Vec<u8>);

#[derive(Clone, Debug)]
pub enum ShellLocation {
    Root(ShellRoot),
    Path(PathBuf),
    Item(ShellRef),
}

#[derive(Clone, Debug)]
pub struct ShellEntry {
    pub item: ShellRef,
    pub display_name: String,
    pub file_system_path: Option<PathBuf>,
    pub is_directory: bool,
}

pub struct ShellSnapshot {
    entries: Vec<ShellEntry>,
}

impl ShellSnapshot {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn page(&self, offset: usize, limit: usize) -> Result<&[ShellEntry], Error> {
        if !(1..=1_000).contains(&limit) || offset > self.entries.len() {
            return Err(Error::InvalidInput);
        }
        Ok(&self.entries[offset..offset.saturating_add(limit).min(self.entries.len())])
    }
}

pub struct ShellWatch {
    registration: u32,
    _root: Pidl,
}

impl ShellWatch {
    pub fn register(location: &ShellLocation, owner: HWND, message: u32) -> Result<Self, Error> {
        use windows::Win32::System::Threading::GetCurrentProcessId;
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, WM_APP};
        let mut process = 0;
        if !(WM_APP..=0xbfff).contains(&message)
            || unsafe { GetWindowThreadProcessId(owner, Some(&mut process)) } == 0
            || process != unsafe { GetCurrentProcessId() }
        {
            return Err(Error::InvalidInput);
        }
        let _sta = Sta::enter()?;
        let item = item_at(location)?;
        let pidl = Pidl(unsafe { SHGetIDListFromObject(&item) }.map_err(browse_error)?);
        if pidl.0.is_null() {
            return Err(Error::InvalidRecord);
        }
        let root = SHChangeNotifyEntry {
            pidl: pidl.0,
            fRecursive: false.into(),
        };
        let sources =
            SHCNRF_SOURCE(SHCNRF_ShellLevel.0 | SHCNRF_InterruptLevel.0 | SHCNRF_NewDelivery.0);
        let registration = unsafe {
            SHChangeNotifyRegister(owner, sources, SHCNE_ALLEVENTS.0 as i32, message, 1, &root)
        };
        if registration == 0 {
            return Err(Error::Unsupported);
        }
        Ok(Self {
            registration,
            _root: pidl,
        })
    }
}

impl Drop for ShellWatch {
    fn drop(&mut self) {
        let _ = unsafe { SHChangeNotifyDeregister(self.registration) };
    }
}

pub(crate) fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain([0]).collect()
}

pub(crate) fn item_at(location: &ShellLocation) -> Result<IShellItem, Error> {
    unsafe {
        match location {
            ShellLocation::Root(root) => {
                let id = match root {
                    ShellRoot::ThisPc => FOLDERID_ComputerFolder,
                    ShellRoot::Network => FOLDERID_NetworkFolder,
                    ShellRoot::RecycleBin => FOLDERID_RecycleBinFolder,
                    ShellRoot::Libraries => FOLDERID_Libraries,
                    ShellRoot::OneDrive => FOLDERID_SkyDrive,
                };
                SHGetKnownFolderItem(&id, KF_FLAG_DEFAULT, None)
            }
            ShellLocation::Path(path) => {
                if !valid_location(path) {
                    return Err(Error::InvalidInput);
                }
                SHCreateItemFromParsingName(
                    PCWSTR(wide(path.as_os_str()).as_ptr()),
                    None::<&IBindCtx>,
                )
            }
            ShellLocation::Item(item) => SHCreateItemFromIDList(item.0.as_ptr().cast()),
        }
    }
    .map_err(browse_error)
}

struct Pidl(*mut Common::ITEMIDLIST);
impl Drop for Pidl {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0.cast())) };
    }
}

pub(crate) fn reference(item: &IShellItem) -> Result<ShellRef, Error> {
    let pidl = Pidl(unsafe { SHGetIDListFromObject(item) }.map_err(browse_error)?);
    if pidl.0.is_null() {
        return Err(Error::InvalidRecord);
    }
    let size = unsafe { ILGetSize(Some(pidl.0)) } as usize;
    if !(2..=1_048_576).contains(&size) {
        return Err(Error::InvalidRecord);
    }
    Ok(ShellRef(
        unsafe { std::slice::from_raw_parts(pidl.0.cast(), size) }.to_vec(),
    ))
}

pub(crate) fn owned_name(pointer: PWSTR) -> Result<OsString, Error> {
    if pointer.is_null() {
        return Err(Error::NotFound);
    }
    let value = unsafe { OsString::from_wide(pointer.as_wide()) };
    unsafe { CoTaskMemFree(Some(pointer.0.cast())) };
    Ok(value)
}

pub(crate) fn describe(item: &IShellItem) -> Result<ShellEntry, Error> {
    let attrs =
        unsafe { item.GetAttributes(SFGAO_FOLDER | SFGAO_FILESYSTEM) }.map_err(browse_error)?;
    let name =
        owned_name(unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }.map_err(browse_error)?)?;
    let path = if attrs.0 & SFGAO_FILESYSTEM.0 != 0 {
        unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }
            .ok()
            .and_then(|value| owned_name(value).ok())
            .map(PathBuf::from)
    } else {
        None
    };
    Ok(ShellEntry {
        item: reference(item)?,
        display_name: name.to_string_lossy().into_owned(),
        file_system_path: path,
        is_directory: attrs.0 & SFGAO_FOLDER.0 != 0,
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImageKind {
    Icon,
    Thumbnail,
}

pub struct ShellImage {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

pub type ShellProperties = Vec<(String, Option<String>)>;

impl Browser {
    pub fn shell_snapshot(&self, location: ShellLocation) -> Result<Request<ShellSnapshot>, Error> {
        self.submit("shell_snapshot", move |cancel| {
            let _sta = Sta::enter()?;
            let mut entries = children(&item_at(&location)?, cancel)?;
            entries
                .sort_by_cached_key(|item| (!item.is_directory, item.display_name.to_lowercase()));
            Ok(ShellSnapshot { entries })
        })
    }
    pub fn shell_entry(&self, location: ShellLocation) -> Result<Request<ShellEntry>, Error> {
        self.submit("shell_entry", move |_| {
            let _sta = Sta::enter()?;
            describe(&item_at(&location)?)
        })
    }

    pub fn shell_children(
        &self,
        location: ShellLocation,
    ) -> Result<Request<Vec<ShellEntry>>, Error> {
        self.submit("shell_children", move |cancel| {
            let _sta = Sta::enter()?;
            children(&item_at(&location)?, cancel)
        })
    }

    pub fn shell_image(
        &self,
        location: ShellLocation,
        edge: u32,
        kind: ImageKind,
        cache_only: bool,
    ) -> Result<Request<ShellImage>, Error> {
        if !(1..=1024).contains(&edge) {
            return Err(Error::InvalidInput);
        }
        self.submit("shell_image", move |_| {
            let _sta = Sta::enter()?;
            let resource: IShellItemImageFactory =
                item_at(&location)?.cast().map_err(browse_error)?;
            let mode = match kind {
                ImageKind::Icon => SIIGBF_ICONONLY,
                ImageKind::Thumbnail => SIIGBF_THUMBNAILONLY,
            };
            let flags = SIIGBF(mode.0 | if cache_only { SIIGBF_INCACHEONLY.0 } else { 0 });
            let bitmap = Bitmap(
                unsafe {
                    resource.GetImage(
                        SIZE {
                            cx: edge as i32,
                            cy: edge as i32,
                        },
                        flags,
                    )
                }
                .map_err(browse_error)?,
            );
            bitmap.pixels()
        })
    }

    pub fn shell_properties(
        &self,
        location: ShellLocation,
        keys: Vec<String>,
    ) -> Result<Request<ShellProperties>, Error> {
        use windows::Win32::System::Com::StructuredStorage::{
            PropVariantClear, PropVariantToStringAlloc,
        };
        use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
        if keys.len() > 128 || keys.iter().any(|key| key.contains('\0')) {
            return Err(Error::InvalidInput);
        }
        self.submit("shell_properties", move |cancel| {
            let _sta = Sta::enter()?;
            let item: IShellItem2 = item_at(&location)?.cast().map_err(browse_error)?;
            let mut result = Vec::new();
            for key in keys {
                if cancel.load(Relaxed) {
                    return Err(Error::Cancelled);
                }
                let mut property = Default::default();
                let value = if unsafe {
                    PSGetPropertyKeyFromName(PCWSTR(wide(OsStr::new(&key)).as_ptr()), &mut property)
                }
                .is_ok()
                {
                    match unsafe { item.GetProperty(&property) } {
                        Ok(mut variant) => {
                            let text = unsafe { PropVariantToStringAlloc(&variant) }
                                .ok()
                                .and_then(|p| owned_name(p).ok());
                            let _ = unsafe { PropVariantClear(&mut variant) };
                            text.map(|v| v.to_string_lossy().into_owned())
                        }
                        Err(_) => None,
                    }
                } else {
                    None
                };
                result.push((key, value));
            }
            Ok(result)
        })
    }
}

fn children(
    item: &IShellItem,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Vec<ShellEntry>, Error> {
    let enumerator: IEnumShellItems =
        unsafe { item.BindToHandler(None::<&IBindCtx>, &BHID_EnumItems) }.map_err(browse_error)?;
    let mut entries = Vec::new();
    loop {
        if cancel.load(Relaxed) {
            return Err(Error::Cancelled);
        }
        let mut row = [None];
        let mut fetched = 0;
        unsafe { enumerator.Next(&mut row, Some(&mut fetched)) }.map_err(browse_error)?;
        if fetched == 0 {
            return Ok(entries);
        }
        if let Some(item) = &row[0] {
            if entries.len() >= 250_000 {
                return Err(Error::Busy);
            }
            entries.push(describe(item)?);
        }
    }
}

pub(crate) struct Bitmap(pub(crate) HBITMAP);
impl Drop for Bitmap {
    fn drop(&mut self) {
        let _ = unsafe { DeleteObject(HGDIOBJ(self.0.0)) };
    }
}
struct Dc(HDC);
impl Drop for Dc {
    fn drop(&mut self) {
        let _ = unsafe { DeleteDC(self.0) };
    }
}

impl Bitmap {
    pub(crate) fn pixels(&self) -> Result<ShellImage, Error> {
        let mut bm = BITMAP::default();
        let count = unsafe {
            GetObjectW(
                HGDIOBJ(self.0.0),
                std::mem::size_of::<BITMAP>() as i32,
                Some(std::ptr::from_mut(&mut bm).cast()),
            )
        };
        if count <= 0 || !(1..=4096).contains(&bm.bmWidth) || !(1..=4096).contains(&bm.bmHeight) {
            return Err(Error::InvalidRecord);
        }
        let (width, height) = (bm.bmWidth as u32, bm.bmHeight as u32);
        let mut bytes = vec![0; width as usize * height as usize * 4];
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: bm.bmWidth,
                biHeight: -bm.bmHeight,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let dc = Dc(unsafe { CreateCompatibleDC(None) });
        if dc.0.is_invalid() {
            return Err(Error::Unsupported);
        }
        let lines = unsafe {
            GetDIBits(
                dc.0,
                self.0,
                0,
                height,
                Some(bytes.as_mut_ptr().cast()),
                &mut info,
                DIB_RGB_COLORS,
            )
        };
        if lines != height as i32 {
            return Err(Error::InvalidRecord);
        }
        if bytes.chunks_exact(4).all(|pixel| pixel[3] == 0) {
            for pixel in bytes.chunks_exact_mut(4) {
                pixel[3] = 255;
            }
        }
        Ok(ShellImage {
            width,
            height,
            bgra: bytes,
        })
    }
}

#[derive(Clone, Copy)]
pub enum NativeVerb {
    Eject,
    Open,
    Properties,
}

pub fn invoke_native(
    location: &ShellLocation,
    verb: NativeVerb,
    owner: Option<HWND>,
) -> Result<(), Error> {
    let _sta = Sta::enter()?;
    let item = item_at(location)?;
    let pidl = Pidl(unsafe { SHGetIDListFromObject(&item) }.map_err(browse_error)?);
    if pidl.0.is_null() {
        return Err(Error::NotFound);
    }
    let verb = match verb {
        NativeVerb::Eject => windows::core::w!("eject"),
        NativeVerb::Open => windows::core::w!("open"),
        NativeVerb::Properties => windows::core::w!("properties"),
    };
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_INVOKEIDLIST | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hwnd: owner.unwrap_or_default(),
        lpVerb: verb,
        nShow: SW_SHOWNORMAL.0,
        lpIDList: pidl.0.cast(),
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }.map_err(browse_error)
}

fn find_recycled(expected: &IShellItem) -> Result<Option<IShellItem>, Error> {
    let path = |item: &IShellItem| {
        unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }
            .ok()
            .and_then(|value| owned_name(value).ok())
    };
    let expected_path = path(expected);
    let expected_ref = reference(expected)?;
    let root = item_at(&ShellLocation::Root(ShellRoot::RecycleBin))?;
    let enumerator: IEnumShellItems =
        unsafe { root.BindToHandler(None::<&IBindCtx>, &BHID_EnumItems) }.map_err(browse_error)?;
    loop {
        let mut entry = [None];
        let mut fetched = 0;
        unsafe { enumerator.Next(&mut entry, Some(&mut fetched)) }.map_err(browse_error)?;
        if fetched == 0 {
            return Ok(None);
        }
        if let Some(entry) = &entry[0]
            && (reference(entry)? == expected_ref
                || expected_path
                    .as_ref()
                    .is_some_and(|name| path(entry).as_ref() == Some(name))
                || unsafe { entry.Compare(expected, SICHINT_CANONICAL.0 as u32) }
                    .is_ok_and(|order| order == 0))
        {
            return Ok(Some(entry.clone()));
        }
    }
}

pub(crate) fn recycle_reference(item: &IShellItem) -> Result<ShellRef, Error> {
    reference(&find_recycled(item)?.ok_or(Error::OutcomeUnknown)?)
}

/// 只识别“此电脑”中由便携设备提供程序发布的非文件系统项目。
pub fn portable_root(entry: &ShellEntry) -> bool {
    if !entry.is_directory || entry.file_system_path.is_some(){return false;}
    let Ok(_sta)=Sta::enter() else{return false;};
    let Ok(item)=item_at(&ShellLocation::Item(entry.item.clone())) else{return false;};
    let Ok(ptr)=(unsafe{item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING)}) else{return false;};
    owned_name(ptr).is_ok_and(|name|{
        let id=name.to_string_lossy().to_ascii_lowercase();
        id.contains(r"\\?\usb#") || id.contains("wpdbusenum") || id.contains(r"\\?\swd#wpd")
    })
}

/// 只接收已枚举的设备项。设备删除不走磁盘回收站，调用者必须先确认。
pub fn portable_operation(items:&[ShellLocation],dest:Option<&ShellLocation>,owner:HWND)->Result<(),Error>{
    use windows::Win32::System::Com::{CoCreateInstance,CLSCTX_INPROC_SERVER};
    if items.is_empty()||items.iter().any(|src| !matches!(src,ShellLocation::Item(_)) && !matches!(dest,Some(ShellLocation::Item(_)))) {
        return Err(Error::InvalidInput);
    }
    let _sta=Sta::enter()?;
    let folder=dest.map(item_at).transpose()?;
    let op:IFileOperation=unsafe{CoCreateInstance(&FileOperation,None,CLSCTX_INPROC_SERVER)}.map_err(browse_error)?;
    unsafe {
        op.SetOwnerWindow(owner).map_err(browse_error)?;
        op.SetOperationFlags(FOFX_EARLYFAILURE).map_err(browse_error)?;
        for src in items{
            let item=item_at(src)?;
            if matches!(src,ShellLocation::Item(_))&&describe(&item)?.file_system_path.is_some(){return Err(Error::InvalidInput);}
            if let Some(to)=&folder{
                op.CopyItem(&item,to,PCWSTR::null(),None::<&IFileOperationProgressSink>).map_err(browse_error)?;
            }else{
                op.DeleteItem(&item,None::<&IFileOperationProgressSink>).map_err(browse_error)?;
            }
        }
        op.PerformOperations().map_err(browse_error)?;
        if op.GetAnyOperationsAborted().map_err(browse_error)?.as_bool(){return Err(Error::Cancelled);}
    }
    Ok(())
}
