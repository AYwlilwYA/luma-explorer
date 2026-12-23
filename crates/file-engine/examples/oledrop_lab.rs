use std::collections::HashMap;
use std::ffi::c_void;
use std::io::Write as _;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::{BOOL, HRESULT, PCWSTR, Ref, w};
use windows::Win32::Foundation::{
    DV_E_FORMATETC, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, E_FAIL,
    E_NOTIMPL, GlobalFree, HWND, LPARAM, LRESULT, POINTL, S_OK, WPARAM,
};
use windows::Win32::System::Com::{
    DATADIR_GET, DVASPECT_CONTENT,
    FORMATETC, IAdviseSink, IBindCtx, IDataObject, IDataObject_Impl, IEnumFORMATETC,
    IEnumSTATDATA, ISequentialStream_Impl, IStream, IStream_Impl, STGC, STGMEDIUM, STGMEDIUM_0,
    STREAM_SEEK, STATFLAG, STATSTG, TYMED_HGLOBAL, TYMED_ISTREAM,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE,
    DoDragDrop, IDropSource, IDropSource_Impl, IDropTarget, IDropTarget_Impl,
    OleGetClipboard, OleInitialize, OleSetClipboard, OleUninitialize, RegisterDragDrop,
    ReleaseStgMedium, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::{
    BHID_DataObject, DROPFILES, IShellItemArray, SHCreateShellItemArrayFromIDLists,
    SHCreateStdEnumFmtEtc, SHParseDisplayName,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, PeekMessageW, RegisterClassW,
    SetForegroundWindow, ShowWindow, TranslateMessage, PM_REMOVE, SHOW_WINDOW_CMD, WM_LBUTTONDOWN,
    WM_QUIT, WNDCLASSW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};

#[link(name = "user32")]
unsafe extern "system" {
    fn keybd_event(vk: u8, scan: u8, flags: u32, extra: usize);
    fn SetCursorPos(x: i32, y: i32) -> i32;
    fn mouse_event(flags: u32, dx: u32, dy: u32, data: u32, extra: usize);
}

const VK_SHIFT: u8 = 0x10;
const VK_CONTROL: u8 = 0x11;
const VK_MENU: u8 = 0x12;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn log_line(path: &str, text: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{text}");
        let _ = f.flush();
    }
}

fn hglobal_medium(bytes: &[u8]) -> windows::core::Result<STGMEDIUM> {
    let mem = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes.len().max(1)) }?;
    let ptr = unsafe { GlobalLock(mem) } as *mut u8;
    if ptr.is_null() {
        let _ = unsafe { GlobalFree(Some(mem)) };
        return Err(E_FAIL.into());
    }
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
        let _ = GlobalUnlock(mem);
    }
    let mut medium = STGMEDIUM {
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    };
    medium.u.hGlobal = mem;
    Ok(medium)
}

fn read_hglobal(medium: &mut STGMEDIUM) -> Vec<u8> {
    let size = unsafe { GlobalSize(medium.u.hGlobal) };
    let ptr = unsafe { GlobalLock(medium.u.hGlobal) } as *const u8;
    if ptr.is_null() {
        return Vec::new();
    }
    let out = unsafe { std::slice::from_raw_parts(ptr, size) }.to_vec();
    let _ = unsafe { GlobalUnlock(medium.u.hGlobal) };
    out
}

fn reg_format(name: &str) -> u16 {
    let w = wide(name);
    unsafe { RegisterClipboardFormatW(PCWSTR(w.as_ptr())) as u16 }
}

fn fmt(cf: u16, lindex: i32, tymed: u32) -> FORMATETC {
    FORMATETC {
        cfFormat: cf,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex,
        tymed,
    }
}

fn medium_matches(f: &FORMATETC, cf: u16, lindex: i32, tymed: u32) -> bool {
    f.cfFormat == cf && f.lindex == lindex && (f.tymed & tymed) != 0 && f.dwAspect == DVASPECT_CONTENT.0
}

fn hdrop_bytes(paths: &[PathBuf]) -> Vec<u8> {
    let header = std::mem::size_of::<DROPFILES>();
    let mut units: Vec<u16> = Vec::new();
    for p in paths {
        units.extend(p.as_os_str().encode_wide());
        units.push(0);
    }
    units.push(0);
    let mut bytes = vec![0u8; header + units.len() * 2];
    unsafe {
        let df = bytes.as_mut_ptr() as *mut DROPFILES;
        (*df).pFiles = header as u32;
        (*df).fWide = BOOL(1);
    }
    for (i, u) in units.iter().enumerate() {
        let off = header + i * 2;
        bytes[off..off + 2].copy_from_slice(&u.to_le_bytes());
    }
    bytes
}

fn parse_hdrop_bytes(bytes: &[u8]) -> Vec<String> {
    if bytes.len() < std::mem::size_of::<DROPFILES>() {
        return Vec::new();
    }
    let header = std::mem::size_of::<DROPFILES>();
    let wide_flag = unsafe { (*(bytes.as_ptr() as *const DROPFILES)).fWide.as_bool() };
    let mut out = Vec::new();
    if wide_flag {
        let units: Vec<u16> = bytes[header..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let mut start = 0usize;
        let mut i = 0usize;
        while i < units.len() {
            if units[i] == 0 {
                if i == start {
                    break;
                }
                out.push(String::from_utf16_lossy(&units[start..i]));
                start = i + 1;
            }
            i += 1;
        }
    } else {
        let text = String::from_utf8_lossy(&bytes[header..]);
        for part in text.split('\0') {
            if part.is_empty() {
                break;
            }
            out.push(part.to_string());
        }
    }
    out
}

struct HdropData {
    paths: Vec<PathBuf>,
    preferred: Option<u32>,
}

impl HdropData {
    fn formats(&self) -> Vec<FORMATETC> {
        let mut list = vec![fmt(CF_HDROP.0, -1, TYMED_HGLOBAL.0 as u32)];
        if self.preferred.is_some() {
            list.push(fmt(reg_format("Preferred DropEffect"), -1, TYMED_HGLOBAL.0 as u32));
        }
        list
    }
}

#[windows::core::implement(IDataObject)]
struct HdropDataImpl(HdropData);

impl IDataObject_Impl for HdropDataImpl_Impl {
    fn GetData(&self, format: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
        self.QueryGetData(format).ok()?;
        let f = unsafe { &*format };
        if f.cfFormat == CF_HDROP.0 {
            hglobal_medium(&hdrop_bytes(&self.0.paths))
        } else {
            let value = self.0.preferred.unwrap_or(5);
            hglobal_medium(&value.to_le_bytes())
        }
    }
    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> windows::core::Result<()> {
        E_NOTIMPL.ok()
    }
    fn QueryGetData(&self, format: *const FORMATETC) -> HRESULT {
        let Some(f) = (unsafe { format.as_ref() }) else {
            return DV_E_FORMATETC;
        };
        for item in self.0.formats() {
            if medium_matches(f, item.cfFormat, item.lindex, item.tymed) {
                return S_OK;
            }
        }
        DV_E_FORMATETC
    }
    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, _: *mut FORMATETC) -> HRESULT {
        E_NOTIMPL
    }
    fn SetData(&self, _: *const FORMATETC, _: *const STGMEDIUM, _: BOOL) -> windows::core::Result<()> {
        E_NOTIMPL.ok()
    }
    fn EnumFormatEtc(&self, direction: u32) -> windows::core::Result<IEnumFORMATETC> {
        if direction != DATADIR_GET.0 as u32 {
            return Err(E_NOTIMPL.into());
        }
        let list = self.0.formats();
        unsafe { SHCreateStdEnumFmtEtc(&list) }
    }
    fn DAdvise(&self, _: *const FORMATETC, _: u32, _: Ref<IAdviseSink>) -> windows::core::Result<u32> {
        Err(E_NOTIMPL.into())
    }
    fn DUnadvise(&self, _: u32) -> windows::core::Result<()> {
        E_NOTIMPL.ok()
    }
    fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
        Err(E_NOTIMPL.into())
    }
}

struct UrlData {
    url: String,
}

impl UrlData {
    fn formats(&self) -> Vec<FORMATETC> {
        vec![
            fmt(reg_format("text/uri-list"), -1, TYMED_HGLOBAL.0 as u32),
            fmt(reg_format("UniformResourceLocatorW"), -1, TYMED_HGLOBAL.0 as u32),
        ]
    }
    fn payload(&self, cf: u16) -> Vec<u8> {
        if cf == reg_format("UniformResourceLocatorW") {
            let units: Vec<u16> = self.url.encode_utf16().chain(std::iter::once(0)).collect();
            let mut bytes = Vec::with_capacity(units.len() * 2);
            for u in units {
                bytes.extend_from_slice(&u.to_le_bytes());
            }
            bytes
        } else {
            let mut bytes = self.url.as_bytes().to_vec();
            bytes.extend_from_slice(b"\r\n\0");
            bytes
        }
    }
}

#[windows::core::implement(IDataObject)]
struct UrlDataImpl(UrlData);

impl IDataObject_Impl for UrlDataImpl_Impl {
    fn GetData(&self, format: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
        self.QueryGetData(format).ok()?;
        let f = unsafe { &*format };
        hglobal_medium(&self.0.payload(f.cfFormat))
    }
    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> windows::core::Result<()> {
        E_NOTIMPL.ok()
    }
    fn QueryGetData(&self, format: *const FORMATETC) -> HRESULT {
        let Some(f) = (unsafe { format.as_ref() }) else {
            return DV_E_FORMATETC;
        };
        for item in self.0.formats() {
            if medium_matches(f, item.cfFormat, item.lindex, item.tymed) {
                return S_OK;
            }
        }
        DV_E_FORMATETC
    }
    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, _: *mut FORMATETC) -> HRESULT {
        E_NOTIMPL
    }
    fn SetData(&self, _: *const FORMATETC, _: *const STGMEDIUM, _: BOOL) -> windows::core::Result<()> {
        E_NOTIMPL.ok()
    }
    fn EnumFormatEtc(&self, direction: u32) -> windows::core::Result<IEnumFORMATETC> {
        if direction != DATADIR_GET.0 as u32 {
            return Err(E_NOTIMPL.into());
        }
        let list = self.0.formats();
        unsafe { SHCreateStdEnumFmtEtc(&list) }
    }
    fn DAdvise(&self, _: *const FORMATETC, _: u32, _: Ref<IAdviseSink>) -> windows::core::Result<u32> {
        Err(E_NOTIMPL.into())
    }
    fn DUnadvise(&self, _: u32) -> windows::core::Result<()> {
        E_NOTIMPL.ok()
    }
    fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
        Err(E_NOTIMPL.into())
    }
}

#[windows::core::implement(IStream)]
struct StreamImpl {
    data: Arc<Vec<u8>>,
    pos: AtomicUsize,
    fail_after: Option<usize>,
    delay_ms: u64,
}

impl ISequentialStream_Impl for StreamImpl_Impl {
    fn Read(&self, pv: *mut c_void, cb: u32, pcbread: *mut u32) -> HRESULT {
        let pos = self.pos.load(Ordering::Relaxed);
        if let Some(limit) = self.fail_after
            && pos >= limit
        {
            if !pcbread.is_null() {
                unsafe { *pcbread = 0 };
            }
            return E_FAIL;
        }
        if self.delay_ms > 0 {
            std::thread::sleep(Duration::from_millis(self.delay_ms));
        }
        let mut end = (pos + cb as usize).min(self.data.len());
        if let Some(limit) = self.fail_after
            && end > limit
        {
            if !pcbread.is_null() {
                unsafe { *pcbread = 0 };
            }
            return E_FAIL;
        }
        if end < pos {
            end = pos;
        }
        let count = end - pos;
        if count > 0 {
            unsafe {
                std::ptr::copy_nonoverlapping(self.data.as_ptr().add(pos), pv as *mut u8, count);
            }
            self.pos.store(end, Ordering::Relaxed);
        }
        if !pcbread.is_null() {
            unsafe { *pcbread = count as u32 };
        }
        S_OK
    }
    fn Write(&self, _: *const c_void, _: u32, pcbwritten: *mut u32) -> HRESULT {
        if !pcbwritten.is_null() {
            unsafe { *pcbwritten = 0 };
        }
        E_FAIL
    }
}

impl IStream_Impl for StreamImpl_Impl {
    fn Seek(&self, dlibmove: i64, origin: STREAM_SEEK, newpos: *mut u64) -> windows::core::Result<()> {
        let base = match origin.0 {
            0 => 0i64,
            1 => self.pos.load(Ordering::Relaxed) as i64,
            2 => self.data.len() as i64,
            _ => return Err(E_FAIL.into()),
        };
        let target = (base + dlibmove).max(0) as usize;
        self.pos.store(target.min(self.data.len()), Ordering::Relaxed);
        if !newpos.is_null() {
            unsafe { *newpos = self.pos.load(Ordering::Relaxed) as u64 };
        }
        Ok(())
    }
    fn SetSize(&self, _: u64) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn CopyTo(&self, _: Ref<IStream>, _: u64, _: *mut u64, _: *mut u64) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Commit(&self, _: &STGC) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Revert(&self) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn LockRegion(&self, _: u64, _: u64, _: &windows::Win32::System::Com::LOCKTYPE) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Stat(&self, _: *mut STATSTG, _: &STATFLAG) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Clone(&self) -> windows::core::Result<IStream> {
        Err(E_NOTIMPL.into())
    }
}

#[derive(Clone)]
struct VSpec {
    name: String,
    data: Arc<Vec<u8>>,
    fail_after: Option<usize>,
    delay_ms: u64,
}

struct VirtualData {
    files: Vec<VSpec>,
    descriptor: Vec<u8>,
    log: String,
}

const FD_SIZE: usize = 592;

fn build_descriptor(files: &[VSpec]) -> Vec<u8> {
    let mut bytes = vec![0u8; 4 + files.len() * FD_SIZE];
    bytes[0..4].copy_from_slice(&(files.len() as u32).to_le_bytes());
    for (i, f) in files.iter().enumerate() {
        let base = 4 + i * FD_SIZE;
        let flags: u32 = 0x1 | 0x4 | 0x40;
        bytes[base..base + 4].copy_from_slice(&flags.to_le_bytes());
        bytes[base + 36..base + 40].copy_from_slice(&0x80u32.to_le_bytes());
        bytes[base + 64..base + 72].copy_from_slice(&(f.data.len() as u64).to_le_bytes());
        let units: Vec<u16> = f.name.encode_utf16().take(259).collect();
        for (j, u) in units.iter().enumerate() {
            let off = base + 72 + j * 2;
            bytes[off..off + 2].copy_from_slice(&u.to_le_bytes());
        }
    }
    bytes
}

impl VirtualData {
    fn new(files: Vec<VSpec>, log: String) -> Self {
        Self {
            descriptor: build_descriptor(&files),
            files,
            log,
        }
    }
    fn formats(&self) -> Vec<FORMATETC> {
        let mut list = vec![fmt(reg_format("FileGroupDescriptorW"), -1, TYMED_HGLOBAL.0 as u32)];
        for i in 0..self.files.len() {
            list.push(fmt(reg_format("FileContents"), i as i32, TYMED_ISTREAM.0 as u32));
        }
        list
    }
}

#[windows::core::implement(IDataObject)]
struct VirtualDataImpl(VirtualData);

impl IDataObject_Impl for VirtualDataImpl_Impl {
    fn GetData(&self, format: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
        self.QueryGetData(format).ok()?;
        let f = unsafe { &*format };
        if f.lindex < 0 {
            hglobal_medium(&self.0.descriptor)
        } else {
            let spec = &self.0.files[f.lindex as usize];
            let stream: IStream = StreamImpl {
                data: spec.data.clone(),
                pos: AtomicUsize::new(0),
                fail_after: spec.fail_after,
                delay_ms: spec.delay_ms,
            }
            .into();
            Ok(STGMEDIUM {
                tymed: TYMED_ISTREAM.0 as u32,
                u: STGMEDIUM_0 {
                    pstm: std::mem::ManuallyDrop::new(Some(stream)),
                },
                pUnkForRelease: std::mem::ManuallyDrop::new(None),
            })
        }
    }
    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> windows::core::Result<()> {
        E_NOTIMPL.ok()
    }
    fn QueryGetData(&self, format: *const FORMATETC) -> HRESULT {
        let Some(f) = (unsafe { format.as_ref() }) else {
            return DV_E_FORMATETC;
        };
        let mut matched = false;
        for item in self.0.formats() {
            if medium_matches(f, item.cfFormat, item.lindex, item.tymed) {
                matched = true;
                break;
            }
        }
        if f.cfFormat == reg_format("FileContents") || f.cfFormat == reg_format("FileGroupDescriptorW") {
            log_line(&self.0.log, &format!("vquery cf={} lindex={} tymed={:x} aspect={} ok={}", f.cfFormat, f.lindex, f.tymed, f.dwAspect, matched));
        }
        if matched {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }
    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, _: *mut FORMATETC) -> HRESULT {
        E_NOTIMPL
    }
    fn SetData(&self, _: *const FORMATETC, _: *const STGMEDIUM, _: BOOL) -> windows::core::Result<()> {
        E_NOTIMPL.ok()
    }
    fn EnumFormatEtc(&self, direction: u32) -> windows::core::Result<IEnumFORMATETC> {
        if direction != DATADIR_GET.0 as u32 {
            return Err(E_NOTIMPL.into());
        }
        let list = self.0.formats();
        unsafe { SHCreateStdEnumFmtEtc(&list) }
    }
    fn DAdvise(&self, _: *const FORMATETC, _: u32, _: Ref<IAdviseSink>) -> windows::core::Result<u32> {
        Err(E_NOTIMPL.into())
    }
    fn DUnadvise(&self, _: u32) -> windows::core::Result<()> {
        E_NOTIMPL.ok()
    }
    fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
        Err(E_NOTIMPL.into())
    }
}

#[windows::core::implement(IDropSource)]
struct LabSource {
    cancel: Arc<AtomicBool>,
}

impl IDropSource_Impl for LabSource_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool() || self.cancel.load(Ordering::SeqCst) {
            return DRAGDROP_S_CANCEL;
        }
        if (keys.0 & MK_LBUTTON.0) == 0 {
            return DRAGDROP_S_DROP;
        }
        S_OK
    }
    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

static SOURCE_DOWN: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn source_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_LBUTTONDOWN {
        SOURCE_DOWN.store(true, Ordering::SeqCst);
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn parse_pair(s: &str) -> (i32, i32) {
    let mut it = s.split(',');
    let x = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let y = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    (x, y)
}

fn effect_name(effect: DROPEFFECT) -> &'static str {
    if effect.0 & DROPEFFECT_LINK.0 != 0 {
        "link"
    } else if effect.0 & DROPEFFECT_MOVE.0 != 0 {
        "move"
    } else if effect.0 & DROPEFFECT_COPY.0 != 0 {
        "copy"
    } else {
        "none"
    }
}

fn effect_mask(label: &str) -> DROPEFFECT {
    match label {
        "copy" => DROPEFFECT_COPY,
        "move" => DROPEFFECT_MOVE,
        "link" => DROPEFFECT_LINK,
        _ => DROPEFFECT(DROPEFFECT_COPY.0 | DROPEFFECT_MOVE.0 | DROPEFFECT_LINK.0),
    }
}

fn make_shell_data(paths: &[PathBuf]) -> windows::core::Result<IDataObject> {
    let mut pidls = Vec::new();
    for p in paths {
        let w = wide(&p.to_string_lossy());
        let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
        unsafe { SHParseDisplayName(PCWSTR(w.as_ptr()), None::<&IBindCtx>, &mut pidl, 0, None) }?;
        pidls.push(pidl as *const ITEMIDLIST);
    }
    let array: IShellItemArray = unsafe { SHCreateShellItemArrayFromIDLists(&pidls) }?;
    unsafe { array.BindToHandler(None::<&IBindCtx>, &BHID_DataObject) }
}

fn run_drag(
    data: &IDataObject,
    opts: &HashMap<String, Vec<String>>,
    log: &str,
    cancel: bool,
    mods: &str,
) {
    let from = parse_pair(opts.get("from").and_then(|v| v.first()).map(|s| s.as_str()).unwrap_or("20,20"));
    let to = parse_pair(opts.get("to").and_then(|v| v.first()).map(|s| s.as_str()).unwrap_or("400,300"));
    let move_ms: u64 = opts.get("move-ms").and_then(|v| v.first()).and_then(|s| s.parse().ok()).unwrap_or(400);
    let hold_ms: u64 = opts.get("hold-ms").and_then(|v| v.first()).and_then(|s| s.parse().ok()).unwrap_or(900);
    let allowed = effect_mask(opts.get("allowed").and_then(|v| v.first()).map(|s| s.as_str()).unwrap_or("all"));
    let keys: Vec<u8> = match mods {
        "ctrl" => vec![VK_CONTROL],
        "shift" => vec![VK_SHIFT],
        "alt" => vec![VK_MENU],
        "ctrlshift" => vec![VK_CONTROL, VK_SHIFT],
        _ => Vec::new(),
    };
    let source_hwnd = unsafe {
        let cls = w!("OleLabSource");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(source_proc),
            lpszClassName: cls,
            ..Default::default()
        };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST,
            cls,
            w!("OleLabSource"),
            WS_POPUP | WS_VISIBLE,
            from.0 - 30,
            from.1 - 20,
            60,
            40,
            None,
            None,
            None,
            None,
        )
        .expect("source window");
        let _ = ShowWindow(hwnd, SHOW_WINDOW_CMD(5));
        let _ = SetForegroundWindow(hwnd);
        hwnd
    };
    unsafe { SetCursorPos(from.0, from.1) };
    std::thread::sleep(Duration::from_millis(120));
    for k in &keys {
        unsafe { keybd_event(*k, 0, 0, 0) };
    }
    std::thread::sleep(Duration::from_millis(40));
    SOURCE_DOWN.store(false, Ordering::SeqCst);
    unsafe { mouse_event(2, 0, 0, 0, 0) };
    let press_deadline = Instant::now() + Duration::from_millis(2500);
    let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
    while !SOURCE_DOWN.load(Ordering::SeqCst) && Instant::now() < press_deadline {
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    if !SOURCE_DOWN.load(Ordering::SeqCst) {
        log_line(log, "drag_press_failed");
        unsafe { mouse_event(4, 0, 0, 0, 0) };
        for k in &keys {
            unsafe { keybd_event(*k, 0, 2, 0) };
        }
        let _ = unsafe { DestroyWindow(source_hwnd) };
        return;
    }
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let source_iface: IDropSource = LabSource {
        cancel: cancel_flag.clone(),
    }
    .into();
    let mover = std::thread::spawn({
        let cancel_flag = cancel_flag.clone();
        move || {
            std::thread::sleep(Duration::from_millis(140));
            let steps = 24u32;
            let step_ms = (move_ms / steps as u64).max(8);
            for i in 1..=steps {
                let t = i as f32 / steps as f32;
                let x = from.0 + ((to.0 - from.0) as f32 * t) as i32;
                let y = from.1 + ((to.1 - from.1) as f32 * t) as i32;
                unsafe { SetCursorPos(x, y) };
                std::thread::sleep(Duration::from_millis(step_ms));
            }
            std::thread::sleep(Duration::from_millis(hold_ms));
            if cancel {
                cancel_flag.store(true, Ordering::SeqCst);
                unsafe { SetCursorPos(to.0 + 1, to.1) };
                std::thread::sleep(Duration::from_millis(350));
            }
            unsafe { mouse_event(4, 0, 0, 0, 0) };
        }
    });
    let started = Instant::now();
    let mut effect = DROPEFFECT_NONE;
    let result = unsafe { DoDragDrop(data, &source_iface, allowed, &mut effect) };
    let elapsed = started.elapsed().as_millis() as u64;
    unsafe { mouse_event(4, 0, 0, 0, 0) };
    for k in &keys {
        unsafe { keybd_event(*k, 0, 2, 0) };
    }
    let _ = mover.join();
    let after_ms: u64 = opts.get("after-ms").and_then(|v| v.first()).and_then(|s| s.parse().ok()).unwrap_or(300);
    std::thread::sleep(Duration::from_millis(after_ms));
    log_line(
        log,
        &format!(
            "drag_result hr={:08x} effect={} elapsed_ms={elapsed}",
            result.0,
            effect_name(effect)
        ),
    );
    let _ = unsafe { DestroyWindow(source_hwnd) };
}

struct TargetState {
    log: String,
    accept: DROPEFFECT,
    dropped: AtomicBool,
    enter_formats: Mutex<String>,
    delay_ms: u64,
    hold_open_ms: u64,
    delayed: Mutex<Vec<std::thread::JoinHandle<()>>>,
}

fn detect_formats(data: &IDataObject) -> String {
    let checks = [
        ("cf_hdrop", CF_HDROP.0, -1, TYMED_HGLOBAL.0 as u32),
        ("shell_idlist", reg_format("Shell IDList Array"), -1, TYMED_HGLOBAL.0 as u32),
        ("preferred", reg_format("Preferred DropEffect"), -1, TYMED_HGLOBAL.0 as u32),
        ("fgd", reg_format("FileGroupDescriptorW"), -1, TYMED_HGLOBAL.0 as u32),
        ("contents", reg_format("FileContents"), 0, TYMED_ISTREAM.0 as u32),
    ];
    let mut found = Vec::new();
    for (name, cf, li, ty) in checks {
        let f = fmt(cf, li, ty);
        if unsafe { data.QueryGetData(&f) } == S_OK {
            found.push(name);
        }
    }
    if found.is_empty() {
        "none".to_string()
    } else {
        found.join(",")
    }
}

fn probe_virtual(data: &IDataObject) -> String {
    let fgd = reg_format("FileGroupDescriptorW");
    let f = fmt(fgd, -1, TYMED_HGLOBAL.0 as u32);
    if unsafe { data.QueryGetData(&f) } != S_OK {
        return "vdesc=0".to_string();
    }
    let mut desc = 0usize;
    let mut names: Vec<String> = Vec::new();
    if let Ok(mut medium) = unsafe { data.GetData(&f) } {
        let bytes = read_hglobal(&mut medium);
        unsafe { ReleaseStgMedium(&mut medium) };
        if bytes.len() >= 4 {
            desc = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
            for i in 0..desc.min(16) {
                let base = 4 + i * FD_SIZE + 72;
                let mut units = Vec::new();
                for j in 0..260 {
                    let off = base + j * 2;
                    if off + 2 > bytes.len() {
                        break;
                    }
                    let u = u16::from_le_bytes([bytes[off], bytes[off + 1]]);
                    if u == 0 {
                        break;
                    }
                    units.push(u);
                }
                names.push(String::from_utf16_lossy(&units));
            }
        }
    }
    let contents = reg_format("FileContents");
    let mut items = Vec::new();
    for i in 0..desc.min(16) {
        let cf = fmt(contents, i as i32, TYMED_ISTREAM.0 as u32);
        let mut size = 0u64;
        let mut hash = 0xcbf29ce484222325u64;
        let mut read_ok = false;
        if unsafe { data.QueryGetData(&cf) } == S_OK
            && let Ok(mut medium) = unsafe { data.GetData(&cf) }
        {
            if medium.tymed & TYMED_ISTREAM.0 as u32 != 0
                && let Some(stream) = unsafe { (&*medium.u.pstm).clone() }
            {
                let mut buf = vec![0u8; 65536];
                loop {
                    let mut read = 0u32;
                    let r = unsafe {
                        stream.Read(buf.as_mut_ptr() as *mut c_void, buf.len() as u32, Some(&mut read))
                    };
                    if r.is_err() || read == 0 {
                        break;
                    }
                    read_ok = true;
                    for b in &buf[..read as usize] {
                        hash ^= *b as u64;
                        hash = hash.wrapping_mul(0x100000001b3);
                    }
                    size += read as u64;
                }
            }
            unsafe { ReleaseStgMedium(&mut medium) };
        }
        let name = names.get(i).cloned().unwrap_or_default();
        items.push(format!(
            "{}:{}:{}:{hash:016x}",
            name,
            if read_ok { "ok" } else { "noread" },
            size
        ));
    }
    format!("vdesc={} vitems={}", desc, items.join(";"))
}

fn read_drop_info(data: &IDataObject) -> String {
    let mut out = String::new();
    let f = fmt(CF_HDROP.0, -1, TYMED_HGLOBAL.0 as u32);
    if unsafe { data.QueryGetData(&f) } == S_OK
        && let Ok(mut medium) = unsafe { data.GetData(&f) }
    {
        let bytes = read_hglobal(&mut medium);
        unsafe { ReleaseStgMedium(&mut medium) };
        let paths = parse_hdrop_bytes(&bytes);
        let summary: Vec<String> = paths
            .iter()
            .map(|p| {
                let meta = std::fs::metadata(p);
                let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
                let exists = meta.is_ok();
                format!("{p} exists={exists} size={size}")
            })
            .collect();
        out.push_str(&format!("paths={} [{}]", paths.len(), summary.join(" ; ")));
    }
    let pf = fmt(reg_format("Preferred DropEffect"), -1, TYMED_HGLOBAL.0 as u32);
    if unsafe { data.QueryGetData(&pf) } == S_OK
        && let Ok(mut medium) = unsafe { data.GetData(&pf) }
    {
        let bytes = read_hglobal(&mut medium);
        unsafe { ReleaseStgMedium(&mut medium) };
        let v = bytes
            .get(0..4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .unwrap_or(0);
        out.push_str(&format!(" preferred={v}"));
    }
    out
}

#[windows::core::implement(IDropTarget)]
struct LabTarget(Arc<TargetState>);

impl IDropTarget_Impl for LabTarget_Impl {
    fn DragEnter(
        &self,
        pdataobj: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let Some(data) = pdataobj.as_ref() else {
            return Ok(());
        };
        let formats = detect_formats(data);
        *self.0.enter_formats.lock().unwrap() = formats.clone();
        log_line(&self.0.log, &format!("target_enter formats={formats} keys={}", keys.0));
        if !pdweffect.is_null() {
            unsafe { *pdweffect = self.0.accept };
        }
        Ok(())
    }
    fn DragOver(
        &self,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        if !pdweffect.is_null() {
            unsafe { *pdweffect = self.0.accept };
        }
        Ok(())
    }
    fn DragLeave(&self) -> windows::core::Result<()> {
        log_line(&self.0.log, "target_leave");
        Ok(())
    }
    fn Drop(
        &self,
        pdataobj: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let Some(data) = pdataobj.as_ref() else {
            return Ok(());
        };
        let formats = detect_formats(data);
        let info = read_drop_info(data);
        let virtual_info = probe_virtual(data);
        log_line(
            &self.0.log,
            &format!(
                "target_drop formats={formats} keys={} effect={} {info} {virtual_info}",
                keys.0,
                effect_name(self.0.accept)
            ),
        );
        if self.0.delay_ms > 0 {
            let f = fmt(CF_HDROP.0, -1, TYMED_HGLOBAL.0 as u32);
            let mut paths: Vec<PathBuf> = Vec::new();
            if unsafe { data.QueryGetData(&f) } == S_OK
                && let Ok(mut medium) = unsafe { data.GetData(&f) }
            {
                let bytes = read_hglobal(&mut medium);
                unsafe { ReleaseStgMedium(&mut medium) };
                paths = parse_hdrop_bytes(&bytes).into_iter().map(PathBuf::from).collect();
            }
            let delay_ms = self.0.delay_ms;
            let log = self.0.log.clone();
            let handle = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(delay_ms));
                for p in &paths {
                    match std::fs::read(p) {
                        Ok(bytes) => {
                            let mut hash: u64 = 0xcbf29ce484222325;
                            for b in &bytes {
                                hash ^= *b as u64;
                                hash = hash.wrapping_mul(0x100000001b3);
                            }
                            let content = String::from_utf8_lossy(&bytes)
                                .replace(['\r', '\n'], " ")
                                .trim()
                                .to_string();
                            log_line(
                                &log,
                                &format!(
                                    "target_delayed_read delay_ms={delay_ms} path={} ok=true size={} hash={hash:016x} content={content}",
                                    p.display(),
                                    bytes.len()
                                ),
                            );
                        }
                        Err(e) => log_line(
                            &log,
                            &format!(
                                "target_delayed_read delay_ms={delay_ms} path={} ok=false err={e}",
                                p.display()
                            ),
                        ),
                    }
                }
            });
            self.0.delayed.lock().unwrap().push(handle);
        }
        if self.0.hold_open_ms > 0 {
            let f = fmt(CF_HDROP.0, -1, TYMED_HGLOBAL.0 as u32);
            let mut paths: Vec<PathBuf> = Vec::new();
            if unsafe { data.QueryGetData(&f) } == S_OK
                && let Ok(mut medium) = unsafe { data.GetData(&f) }
            {
                let bytes = read_hglobal(&mut medium);
                unsafe { ReleaseStgMedium(&mut medium) };
                paths = parse_hdrop_bytes(&bytes).into_iter().map(PathBuf::from).collect();
            }
            let hold_ms = self.0.hold_open_ms;
            let log = self.0.log.clone();
            let handle = std::thread::spawn(move || {
                let mut held: Vec<(PathBuf, std::fs::File)> = Vec::new();
                for p in paths {
                    match std::fs::File::open(&p) {
                        Ok(file) => {
                            log_line(
                                &log,
                                &format!(
                                    "target_hold_open hold_ms={hold_ms} path={} ok=true",
                                    p.display()
                                ),
                            );
                            held.push((p, file));
                        }
                        Err(e) => log_line(
                            &log,
                            &format!(
                                "target_hold_open hold_ms={hold_ms} path={} ok=false err={e}",
                                p.display()
                            ),
                        ),
                    }
                }
                std::thread::sleep(Duration::from_millis(hold_ms));
                for (p, mut file) in held {
                    let mut bytes = Vec::new();
                    let res = std::io::Seek::seek(&mut file, std::io::SeekFrom::Start(0))
                        .and_then(|_| std::io::Read::read_to_end(&mut file, &mut bytes));
                    match res {
                        Ok(_) => {
                            let mut hash: u64 = 0xcbf29ce484222325;
                            for b in &bytes {
                                hash ^= *b as u64;
                                hash = hash.wrapping_mul(0x100000001b3);
                            }
                            let content = String::from_utf8_lossy(&bytes)
                                .replace(['\r', '\n'], " ")
                                .trim()
                                .to_string();
                            log_line(
                                &log,
                                &format!(
                                    "target_hold_read hold_ms={hold_ms} path={} ok=true size={} hash={hash:016x} content={content}",
                                    p.display(),
                                    bytes.len()
                                ),
                            );
                        }
                        Err(e) => log_line(
                            &log,
                            &format!(
                                "target_hold_read hold_ms={hold_ms} path={} ok=false err={e}",
                                p.display()
                            ),
                        ),
                    }
                    drop(file);
                    log_line(
                        &log,
                        &format!("target_hold_closed hold_ms={hold_ms} path={}", p.display()),
                    );
                }
            });
            self.0.delayed.lock().unwrap().push(handle);
        }
        if !pdweffect.is_null() {
            unsafe { *pdweffect = self.0.accept };
        }
        self.0.dropped.store(true, Ordering::SeqCst);
        Ok(())
    }
}

unsafe extern "system" fn target_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn run_target(opts: &HashMap<String, Vec<String>>, log: &str) {
    let x = opts.get("x").and_then(|v| v.first()).and_then(|s| s.parse().ok()).unwrap_or(40);
    let y = opts.get("y").and_then(|v| v.first()).and_then(|s| s.parse().ok()).unwrap_or(40);
    let w = opts.get("w").and_then(|v| v.first()).and_then(|s| s.parse().ok()).unwrap_or(220);
    let h = opts.get("h").and_then(|v| v.first()).and_then(|s| s.parse().ok()).unwrap_or(160);
    let timeout: u64 = opts.get("timeout-ms").and_then(|v| v.first()).and_then(|s| s.parse().ok()).unwrap_or(15000);
    let accept_label = opts.get("accept").and_then(|v| v.first()).map(|s| s.as_str()).unwrap_or("copy");
    let accept = if accept_label == "none" { DROPEFFECT_NONE } else { effect_mask(accept_label) };
    let delay_ms: u64 = opts
        .get("drop-delay-ms")
        .and_then(|v| v.first())
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let hold_open_ms: u64 = opts
        .get("hold-open-ms")
        .and_then(|v| v.first())
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let state = Arc::new(TargetState {
        log: log.to_string(),
        accept,
        dropped: AtomicBool::new(false),
        enter_formats: Mutex::new(String::new()),
        delay_ms,
        hold_open_ms,
        delayed: Mutex::new(Vec::new()),
    });
    unsafe {
        let cls = w!("OleLabDropTarget");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(target_proc),
            lpszClassName: cls,
            ..Default::default()
        };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST,
            cls,
            w!("OleLabTarget"),
            WS_POPUP | WS_VISIBLE,
            x,
            y,
            w,
            h,
            None,
            None,
            None,
            None,
        )
        .expect("target window");
        let _ = ShowWindow(hwnd, SHOW_WINDOW_CMD(5));
        let target: IDropTarget = LabTarget(state.clone()).into();
        let reg = RegisterDragDrop(hwnd, &target).is_ok();
        log_line(log, &format!("target_ready hwnd={:?} registered={reg}", hwnd.0 as isize));
        let started = Instant::now();
        let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
        while (started.elapsed().as_millis() as u64) < timeout {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    break;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if state.dropped.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(250));
                let pending = state
                    .delayed
                    .lock()
                    .map(|h| h.iter().any(|h| !h.is_finished()))
                    .unwrap_or(false);
                if !pending {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let handles: Vec<std::thread::JoinHandle<()>> =
            state.delayed.lock().unwrap().drain(..).collect();
        for handle in handles {
            let _ = handle.join();
        }
        let _ = RevokeDragDrop(hwnd);
        let _ = DestroyWindow(hwnd);
        log_line(log, "target_exit");
    }
}

fn run_clipdump(log: &str) {
    unsafe {
        let data = match OleGetClipboard() {
            Ok(d) => d,
            Err(e) => {
                log_line(log, &format!("clip_error={:x}", e.code().0));
                return;
            }
        };
        let formats = detect_formats(&data);
        let info = read_drop_info(&data);
        let fgd = reg_format("FileGroupDescriptorW");
        let f = fmt(fgd, -1, TYMED_HGLOBAL.0 as u32);
        let mut vdesc = 0usize;
        let mut vnames = Vec::new();
        if data.QueryGetData(&f) == S_OK
            && let Ok(mut medium) = data.GetData(&f)
        {
            let bytes = read_hglobal(&mut medium);
            ReleaseStgMedium(&mut medium);
            if bytes.len() >= 4 {
                vdesc = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
                for i in 0..vdesc.min(8) {
                    let base = 4 + i * FD_SIZE + 72;
                    let mut units = Vec::new();
                    for j in 0..260 {
                        let off = base + j * 2;
                        if off + 2 > bytes.len() {
                            break;
                        }
                        let u = u16::from_le_bytes([bytes[off], bytes[off + 1]]);
                        if u == 0 {
                            break;
                        }
                        units.push(u);
                    }
                    vnames.push(String::from_utf16_lossy(&units));
                }
            }
        }
        let contents = reg_format("FileContents");
        let cf = fmt(contents, 0, TYMED_ISTREAM.0 as u32);
        let mut vbytes = 0u64;
        let mut vhash = 0u64;
        if data.QueryGetData(&cf) == S_OK
            && let Ok(mut medium) = data.GetData(&cf)
        {
            if medium.tymed & TYMED_ISTREAM.0 as u32 != 0
                && let Some(stream) = (&*medium.u.pstm).clone()
            {
                let mut buf = vec![0u8; 65536];
                loop {
                    let mut read = 0u32;
                    let r = stream.Read(buf.as_mut_ptr() as *mut c_void, buf.len() as u32, Some(&mut read));
                    if r.is_err() || read == 0 {
                        break;
                    }
                    for b in &buf[..read as usize] {
                        vhash ^= *b as u64;
                        vhash = vhash.wrapping_mul(0x100000001b3);
                    }
                    vbytes += read as u64;
                }
            }
            ReleaseStgMedium(&mut medium);
        }
        log_line(
            log,
            &format!(
                "clip formats={formats} {info} vdesc={vdesc} vnames={} vbytes={vbytes} vhash={vhash:016x}",
                vnames.join(",")
            ),
        );
    }
}

fn build_vfiles(opts: &HashMap<String, Vec<String>>) -> Vec<VSpec> {
    let expect_dir = opts.get("expect-dir").and_then(|v| v.first()).cloned();
    let mut files = Vec::new();
    for spec in opts.get("vfile").cloned().unwrap_or_default() {
        let mut parts = spec.split('|');
        let name = parts.next().unwrap_or("file.bin").to_string();
        let size: usize = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let fail_after: i64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(-1);
        let delay_ms: u64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let mut data = vec![0u8; size];
        for (pos, b) in data.iter_mut().enumerate() {
            *b = ((pos * 7 + 11) % 251) as u8;
        }
        let arc = Arc::new(data);
        if let Some(dir) = &expect_dir
            && !name.contains('/')
            && !name.contains('\\')
            && !name.contains(':')
        {
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(Path::new(dir).join(&name), arc.as_slice());
        }
        files.push(VSpec {
            name,
            data: arc,
            fail_after: if fail_after >= 0 { Some(fail_after as usize) } else { None },
            delay_ms,
        });
    }
    files
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else {
        eprintln!("usage: oledrop_lab <drag-real|drag-virtual|drag-url|target|clipdump> [--key value]");
        return;
    };
    let mut opts: HashMap<String, Vec<String>> = HashMap::new();
    let mut i = 1usize;
    while i < args.len() {
        let key = args[i].trim_start_matches("--").to_string();
        if key == "cancel" {
            opts.entry(key).or_default().push("1".to_string());
            i += 1;
            continue;
        }
        let value = args.get(i + 1).cloned().unwrap_or_default();
        opts.entry(key).or_default().push(value);
        i += 2;
    }
    let log = opts
        .get("log")
        .and_then(|v| v.first())
        .cloned()
        .unwrap_or_else(|| "olelab.log".to_string());
    let _ = unsafe { OleInitialize(None) };
    match cmd.as_str() {
        "drag-real" => {
            let mode = opts.get("mode").and_then(|v| v.first()).map(|s| s.as_str()).unwrap_or("hdrop");
            let paths: Vec<PathBuf> = opts
                .get("path")
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(PathBuf::from)
                .collect();
            let data: IDataObject = if mode == "idlist" {
                match make_shell_data(&paths) {
                    Ok(d) => d,
                    Err(e) => {
                        log_line(&log, &format!("make_shell_data_fail={:?}", e.code().0));
                        unsafe { OleUninitialize() };
                        return;
                    }
                }
            } else {
                let preferred = opts
                    .get("preferred")
                    .and_then(|v| v.first())
                    .and_then(|s| s.parse().ok());
                HdropDataImpl(HdropData { paths, preferred }).into()
            };
            let cancel = opts.contains_key("cancel");
            let mods = opts.get("mods").and_then(|v| v.first()).map(|s| s.as_str()).unwrap_or("none");
            run_drag(&data, &opts, &log, cancel, mods);
        }
        "drag-virtual" => {
            let files = build_vfiles(&opts);
            let data: IDataObject = VirtualDataImpl(VirtualData::new(files, log.clone())).into();
            let cancel = opts.contains_key("cancel");
            let mods = opts.get("mods").and_then(|v| v.first()).map(|s| s.as_str()).unwrap_or("none");
            run_drag(&data, &opts, &log, cancel, mods);
        }
        "setclip-virtual" => {
            let files = build_vfiles(&opts);
            let data: IDataObject = VirtualDataImpl(VirtualData::new(files, log.clone())).into();
            let set = unsafe { OleSetClipboard(&data) };
            log_line(
                &log,
                &format!(
                    "setclip set={:?}",
                    set.as_ref().map(|_| 0).map_err(|e| e.code().0)
                ),
            );
            let hold: u64 = opts
                .get("hold-ms")
                .and_then(|v| v.first())
                .and_then(|s| s.parse().ok())
                .unwrap_or(6000);
            let started = Instant::now();
            let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
            while (started.elapsed().as_millis() as u64) < hold {
                unsafe {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            log_line(&log, "setclip_hold_done");
        }
        "setclip-hdrop" => {
            let paths: Vec<PathBuf> = opts
                .get("path")
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(PathBuf::from)
                .collect();
            let data: IDataObject = HdropDataImpl(HdropData { paths, preferred: Some(5) }).into();
            let set = unsafe { OleSetClipboard(&data) };
            log_line(
                &log,
                &format!(
                    "setclip set={:?}",
                    set.as_ref().map(|_| 0).map_err(|e| e.code().0)
                ),
            );
            let hold: u64 = opts
                .get("hold-ms")
                .and_then(|v| v.first())
                .and_then(|s| s.parse().ok())
                .unwrap_or(6000);
            let started = Instant::now();
            let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
            while (started.elapsed().as_millis() as u64) < hold {
                unsafe {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            log_line(&log, "setclip_hold_done");
        }
        "drag-url" => {
            let url = opts
                .get("url")
                .and_then(|v| v.first())
                .cloned()
                .unwrap_or_else(|| "https://example.com/a".to_string());
            let data: IDataObject = UrlDataImpl(UrlData { url }).into();
            let cancel = opts.contains_key("cancel");
            run_drag(&data, &opts, &log, cancel, "none");
        }
        "target" => run_target(&opts, &log),
        "clipdump" => run_clipdump(&log),
        _ => eprintln!("unknown command {cmd}"),
    }
    unsafe { OleUninitialize() };
}
