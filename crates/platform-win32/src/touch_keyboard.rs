use std::{
    ffi::{OsString, c_void},
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{E_ACCESSDENIED, HWND, RECT},
        System::Com::{
            CLSCTX_INPROC_HANDLER, CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER,
            COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
            CoUninitialize,
        },
        UI::{
            Shell::{
                FOLDERID_ProgramFilesCommon, FOLDERID_ProgramFilesCommonX64, FrameworkInputPane,
                IFrameworkInputPane, KF_FLAG_DEFAULT, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
                SHELLEXECUTEINFOW, SHGetKnownFolderPath, ShellExecuteExW,
            },
            WindowsAndMessaging::{GetDesktopWindow, SW_SHOWNORMAL},
        },
    },
    core::{GUID, HRESULT, HSTRING, IUnknown_Vtbl, Interface, PCWSTR, w},
};

const UI_HOST_NO_LAUNCH: GUID = GUID::from_u128(0x4ce576fa_83dc_4f88_951c_9d0782b4e376);
windows_core::imp::define_interface!(
    ITipInvocation,
    TipVtable,
    0x37c994e7_432b_4834_a2f7_dce1f13b834b
);

#[repr(C)]
pub struct TipVtable {
    base: IUnknown_Vtbl,
    toggle: unsafe extern "system" fn(*mut c_void, HWND) -> HRESULT,
}

struct Apartment;

impl Apartment {
    fn enter() -> Result<Self, HRESULT> {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr.is_ok() { Ok(Self) } else { Err(hr) }
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

fn connect() -> Result<ITipInvocation, HRESULT> {
    unsafe {
        CoCreateInstance(
            &UI_HOST_NO_LAUNCH,
            None,
            CLSCTX_INPROC_HANDLER | CLSCTX_LOCAL_SERVER,
        )
    }
    .map_err(|e| e.code())
}

fn visible_rect(r: RECT) -> bool {
    r.right > r.left && r.bottom > r.top
}

fn visible() -> Result<bool, HRESULT> {
    let pane: IFrameworkInputPane =
        unsafe { CoCreateInstance(&FrameworkInputPane, None, CLSCTX_INPROC_SERVER) }
            .map_err(|e| e.code())?;
    unsafe { pane.Location() }
        .map(visible_rect)
        .map_err(|e| e.code())
}

fn tabtip_path() -> Result<PathBuf, HRESULT> {
    for id in [FOLDERID_ProgramFilesCommonX64, FOLDERID_ProgramFilesCommon] {
        let Ok(raw) = (unsafe { SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None) }) else {
            continue;
        };
        if raw.is_null() {
            continue;
        }
        let base = unsafe { OsString::from_wide(raw.as_wide()) };
        unsafe { CoTaskMemFree(Some(raw.0.cast())) };
        let exe = PathBuf::from(base).join(r"microsoft shared\ink\TabTip.exe");
        if exe.is_absolute() && exe.is_file() {
            return Ok(exe);
        }
    }
    Err(HRESULT::from_win32(2))
}

fn start_host() -> Result<(), HRESULT> {
    let path = HSTRING::from(tabtip_path()?.as_os_str());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        lpVerb: w!("open"),
        lpFile: PCWSTR(path.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }.map_err(|e| e.code())
}

#[derive(Debug)]
struct Failure(&'static str, HRESULT);

fn wait_visible(expected: bool, ms: u64) -> bool {
    let start = Instant::now();
    loop {
        if visible() == Ok(expected) {
            return true;
        }
        if start.elapsed() >= Duration::from_millis(ms) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

// 仅重试连接，避免重复切换刚出现的键盘。
fn ready_after_launch() -> Result<Option<ITipInvocation>, Failure> {
    start_host().map_err(|hr| Failure("launch", hr))?;
    let start = Instant::now();
    loop {
        if visible() == Ok(true) {
            return Ok(None);
        }
        match connect() {
            Ok(tip) => {
                if wait_visible(true, 250) {
                    return Ok(None);
                }
                return Ok(Some(tip));
            }
            Err(hr) if start.elapsed() >= Duration::from_secs(3) => {
                return Err(Failure("connect", hr));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(75)),
        }
    }
}

fn toggle() -> Result<bool, Failure> {
    let before = visible();
    let tip = match connect() {
        Ok(tip) => tip,
        Err(hr) if hr == E_ACCESSDENIED || before == Ok(true) => {
            return Err(Failure("connect", hr));
        }
        Err(hr) => {
            tracing::debug!(?hr, "触摸键盘等待系统宿主");
            let Some(tip) = ready_after_launch()? else {
                return Ok(true);
            };
            tip
        }
    };
    let expected = !before.unwrap_or(false);
    let hr = unsafe { (tip.vtable().toggle)(tip.as_raw(), GetDesktopWindow()) };
    if hr.is_err() {
        return Err(Failure("toggle", hr));
    }
    if wait_visible(expected, 2500) {
        return Ok(expected);
    }
    Err(Failure(
        "visibility",
        visible().err().unwrap_or(HRESULT::from_win32(1460)),
    ))
}

static PENDING: AtomicBool = AtomicBool::new(false);
struct Request;
impl Drop for Request {
    fn drop(&mut self) {
        PENDING.store(false, Ordering::Release);
    }
}

pub(super) fn request() {
    if PENDING.swap(true, Ordering::AcqRel) {
        return;
    }
    let request = Request;
    let spawned = std::thread::Builder::new()
        .name("luma-touch-keyboard".into())
        .spawn(move || {
            let _guard = request;
            let start = Instant::now();
            let result = Apartment::enter()
                .map_err(|hr| Failure("initialize", hr))
                .and_then(|_apartment| toggle());
            let elapsed_ms = start.elapsed().as_millis() as u64;
            match result {
                Ok(shown) => tracing::debug!(shown, elapsed_ms, "触摸键盘可见性已确认"),
                Err(Failure(stage, hr)) => {
                    tracing::warn!(stage, ?hr, elapsed_ms, "触摸键盘切换未确认")
                }
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(
            code = error.raw_os_error().unwrap_or_default(),
            "触摸键盘工作线程启动失败"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_keyboard_visibility_accepts_negative_monitor_positions() {
        assert!(!visible_rect(RECT::default()));
        assert!(visible_rect(RECT {
            left: -1700,
            top: -340,
            right: -400,
            bottom: 60
        }));
        assert!(!visible_rect(RECT {
            left: 10,
            top: 10,
            right: 10,
            bottom: 250
        }));
    }

    #[test]
    #[ignore = "仅在交互式 Windows 客机验证触摸键盘显示与收起"]
    fn modern_touch_keyboard_guest_roundtrip() {
        let _apartment = Apartment::enter().expect("STA");
        assert_eq!(visible(), Ok(false), "开始前输入面板须不可见");
        let shown = toggle().expect("现代触摸键盘启动失败");
        assert!(shown);
        std::thread::sleep(Duration::from_millis(400));
        let observed = visible();
        println!("modern_touch_keyboard visible={observed:?}");
        if observed == Ok(true) {
            assert!(!toggle().expect("触摸键盘收起失败"));
        }
        assert_eq!(observed, Ok(true));
        assert_eq!(visible(), Ok(false));
    }
}
