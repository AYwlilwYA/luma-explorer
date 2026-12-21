use crate::Error;
use crate::browse::browse_error;
use crate::shell::{ShellLocation, describe, item_at};
use std::os::windows::ffi::OsStrExt;
use windows::Win32::Foundation::{DV_E_FORMATETC, E_NOTIMPL, E_OUTOFMEMORY, GlobalFree, S_OK};
use windows::Win32::System::Com::{
    DATADIR_GET, DVASPECT_CONTENT, FORMATETC, IAdviseSink, IDataObject, IDataObject_Impl,
    IEnumFORMATETC, IEnumSTATDATA, STGMEDIUM, TYMED_HGLOBAL,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{CF_UNICODETEXT, ReleaseStgMedium};
use windows::Win32::UI::Shell::SHCreateStdEnumFmtEtc;
use windows::core::{BOOL, HRESULT, Ref, implement};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DragMode {
    #[default]
    Files,
    Paths,
    FilesAndPaths,
}

pub(crate) fn paths_text(selection: &[ShellLocation]) -> Result<Vec<u16>, Error> {
    if !(1..=4096).contains(&selection.len()) {
        return Err(Error::InvalidInput);
    }
    let mut units = Vec::new();
    for location in selection {
        let path = match location {
            ShellLocation::Path(path) if crate::browse::valid_location(path) => path.clone(),
            _ => describe(&item_at(location)?)?
                .file_system_path
                .ok_or(Error::Unsupported)?,
        };
        if !units.is_empty() {
            units.extend([13, 10]);
        }
        units.extend(path.as_os_str().encode_wide());
        if units.len() > 1_048_576 {
            return Err(Error::InvalidInput);
        }
    }
    units.push(0);
    Ok(units)
}

fn text_format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_UNICODETEXT.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

fn text_medium(units: &[u16]) -> windows::core::Result<STGMEDIUM> {
    let memory = unsafe { GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of_val(units)) }?;
    let target = unsafe { GlobalLock(memory) }.cast::<u16>();
    if target.is_null() {
        let _ = unsafe { GlobalFree(Some(memory)) };
        return Err(E_OUTOFMEMORY.into());
    }
    unsafe {
        std::ptr::copy_nonoverlapping(units.as_ptr(), target, units.len());
        let _ = GlobalUnlock(memory);
    }
    let mut medium = STGMEDIUM {
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    };
    medium.u.hGlobal = memory;
    Ok(medium)
}

pub(crate) fn add_text(object: &IDataObject, units: &[u16]) -> Result<(), Error> {
    let mut medium = text_medium(units).map_err(browse_error)?;
    if let Err(error) = unsafe { object.SetData(&text_format(), &medium, true) } {
        unsafe { ReleaseStgMedium(&mut medium) };
        return Err(browse_error(error));
    }
    Ok(())
}

pub(crate) fn text_data(units: Vec<u16>) -> IDataObject {
    TextData(units).into()
}

#[implement(IDataObject)]
struct TextData(Vec<u16>);

impl IDataObject_Impl for TextData_Impl {
    fn GetData(&self, format: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
        self.QueryGetData(format).ok()?;
        text_medium(&self.0)
    }
    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> windows::core::Result<()> {
        E_NOTIMPL.ok()
    }
    fn QueryGetData(&self, format: *const FORMATETC) -> HRESULT {
        let Some(format) = (unsafe { format.as_ref() }) else {
            return DV_E_FORMATETC;
        };
        let expected = text_format();
        if format.cfFormat == expected.cfFormat
            && format.dwAspect == expected.dwAspect
            && format.lindex == expected.lindex
            && format.tymed & expected.tymed != 0
        {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }
    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, _: *mut FORMATETC) -> HRESULT {
        E_NOTIMPL
    }
    fn SetData(
        &self,
        _: *const FORMATETC,
        _: *const STGMEDIUM,
        _: BOOL,
    ) -> windows::core::Result<()> {
        E_NOTIMPL.ok()
    }
    fn EnumFormatEtc(&self, direction: u32) -> windows::core::Result<IEnumFORMATETC> {
        if direction != DATADIR_GET.0 as u32 {
            return Err(E_NOTIMPL.into());
        }
        unsafe { SHCreateStdEnumFmtEtc(&[text_format()]) }
    }
    fn DAdvise(
        &self,
        _: *const FORMATETC,
        _: u32,
        _: Ref<IAdviseSink>,
    ) -> windows::core::Result<u32> {
        Err(E_NOTIMPL.into())
    }
    fn DUnadvise(&self, _: u32) -> windows::core::Result<()> {
        E_NOTIMPL.ok()
    }
    fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
        Err(E_NOTIMPL.into())
    }
}
