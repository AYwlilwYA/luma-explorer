use std::{
    ffi::{OsString, c_void},
    fs::File,
    io,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, IntoRawHandle, OwnedHandle},
    },
    process::Command,
    sync::{Mutex, OnceLock},
};
use windows::{
    Win32::{
        Foundation::{HANDLE, HMODULE, WAIT_OBJECT_0},
        System::{
            LibraryLoader::{
                GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
                LoadLibraryExW,
            },
            Threading::{
                GetExitCodeProcess, GetProcessId, PROCESS_NAME_WIN32, QueryFullProcessImageNameW,
                SetEvent, WaitForSingleObject,
            },
        },
    },
    core::{HRESULT, PCSTR, PCWSTR, PWSTR},
};

type Init = unsafe extern "system" fn() -> HRESULT;
type Finish = unsafe extern "system" fn();
type Receive = unsafe extern "system" fn(*mut Raw) -> HRESULT;
type Pack = unsafe extern "system" fn(HANDLE, HANDLE, HANDLE, *mut isize) -> HRESULT;
type Resize = unsafe extern "system" fn(isize, u32) -> HRESULT;
type Release = unsafe extern "system" fn(isize) -> HRESULT;
type Close = unsafe extern "system" fn(isize);
#[repr(C)]
#[derive(Default)]
struct Raw {
    handles: [*mut c_void; 7],
    show: u16,
}

struct Console {
    handle: isize,
    resize: Resize,
    release: Release,
    close: Close,
}
impl Drop for Console {
    fn drop(&mut self) {
        unsafe { (self.close)(self.handle) }
    }
}

pub struct Incoming {
    pub reader: File,
    pub writer: File,
    pub control: Control,
}
pub struct Control {
    console: Console,
    client: OwnedHandle,
    accepted: OwnedHandle,
}

impl Control {
    pub fn resize(&self, (rows, cols): (u16, u16)) -> bool {
        let coord = (u32::from(rows) << 16) | u32::from(cols);
        unsafe { (self.console.resize)(self.console.handle, coord).is_ok() }
    }
    pub fn ready(&self) -> Result<u32, &'static str> {
        unsafe {
            let pid = GetProcessId(HANDLE(self.client.as_raw_handle()));
            if pid == 0 {
                return Err("控制台程序无效");
            }
            (self.console.release)(self.console.handle)
                .ok()
                .map_err(|_| "无法释放控制台引用")?;
            SetEvent(HANDLE(self.accepted.as_raw_handle())).map_err(|_| "无法确认控制台接入")?;
            Ok(pid)
        }
    }
    pub fn code(&self) -> Result<u32, &'static str> {
        let client = HANDLE(self.client.as_raw_handle());
        let mut code = 0;
        unsafe {
            if WaitForSingleObject(client, 1000) != WAIT_OBJECT_0 {
                return Err("控制台连接中断");
            }
            GetExitCodeProcess(client, &mut code).map_err(|_| "无法读取程序退出码")?;
        }
        Ok(code)
    }
}

static INBOUND: Mutex<Option<Incoming>> = Mutex::new(None);
static START: OnceLock<(bool, u16)> = OnceLock::new();

pub fn take() -> Option<Incoming> {
    INBOUND.lock().ok()?.take()
}

pub fn view_command(cmd: &mut Command) {
    if let Some(&(is_cmd, show)) = START.get() {
        cmd.arg(if is_cmd { "--cmd" } else { "--powershell" });
        cmd.env("LUMA_DELEGATED", format!("{}:{show}", std::process::id()));
    } else {
        cmd.args(std::env::args_os().skip(1))
            .env_remove("LUMA_DELEGATED");
    }
}
pub fn show_mode() -> Option<u16> {
    static MODE: OnceLock<Option<u16>> = OnceLock::new();
    *MODE.get_or_init(|| {
        let marker = std::env::var("LUMA_DELEGATED").ok()?;
        let (host, show) = marker.split_once(':')?;
        (std::env::var("LUMA_WINDOW_ID").ok()? == host).then(|| show.parse().ok())?
    })
}

struct Proxy(Finish);
impl Drop for Proxy {
    fn drop(&mut self) {
        unsafe { (self.0)() }
    }
}

// 会话线程持有这些动态库中的函数指针，模块随宿主进程退出。
fn load(name: &str) -> io::Result<HMODULE> {
    let mut path = std::env::current_exe()?;
    path.set_file_name(name);
    let name: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        Ok(LoadLibraryExW(
            PCWSTR(name.as_ptr()),
            None,
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )?)
    }
}

fn receive() -> io::Result<Proxy> {
    let module = load("luma-handoff.dll")?;
    let pty = load("conpty.dll")?;
    macro_rules! entry {
        ($lib:ident,$name:literal,$ty:ty) => {{
            let address = GetProcAddress($lib, PCSTR(concat!($name, "\0").as_ptr()))
                .ok_or_else(io::Error::last_os_error)?;
            std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(address)
        }};
    }
    unsafe {
        let init = entry!(module, "LumaInitProxy", Init);
        let finish = entry!(module, "LumaFinishProxy", Finish);
        let receive = entry!(module, "LumaReceive", Receive);
        let pack = entry!(pty, "ConptyPackPseudoConsole", Pack);
        let resize = entry!(pty, "ConptyResizePseudoConsole", Resize);
        let release = entry!(pty, "ConptyReleasePseudoConsole", Release);
        let close = entry!(pty, "ConptyClosePseudoConsole", Close);
        init().ok()?;
        let proxy = Proxy(finish);
        let mut raw = Raw::default();
        receive(&mut raw).ok()?;
        let [reader, writer, signal, reference, server, client, accepted] =
            raw.handles.map(|h| OwnedHandle::from_raw_handle(h));
        let mut handle = 0;
        pack(
            HANDLE(server.as_raw_handle()),
            HANDLE(reference.as_raw_handle()),
            HANDLE(signal.as_raw_handle()),
            &mut handle,
        )
        .ok()?;
        for h in [server, reference, signal] {
            let _ = h.into_raw_handle();
        }
        let console = Console {
            handle,
            resize,
            release,
            close,
        };
        let mut path = vec![0u16; 32768];
        let mut n = path.len() as u32;
        let is_cmd = QueryFullProcessImageNameW(
            HANDLE(client.as_raw_handle()),
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut n,
        )
        .is_ok()
            && String::from_utf16_lossy(&path[..n as usize])
                .to_ascii_lowercase()
                .ends_with("\\cmd.exe");
        START
            .set((is_cmd, raw.show))
            .map_err(|_| io::ErrorKind::AlreadyExists)?;
        *INBOUND.lock().map_err(|_| io::ErrorKind::InvalidData)? = Some(Incoming {
            reader: reader.into(),
            writer: writer.into(),
            control: Control {
                console,
                client,
                accepted,
            },
        });
        Ok(proxy)
    }
}

pub fn serve(args: impl Iterator<Item = OsString>) -> io::Result<()> {
    for arg in args {
        if !arg.eq_ignore_ascii_case("-Embedding") && !arg.eq_ignore_ascii_case("/Embedding") {
            return Err(io::ErrorKind::InvalidInput.into());
        }
    }
    let _proxy = receive()?;
    tracing::debug!("terminal_handoff_received");
    let cwd = std::env::var_os("USERPROFILE")
        .map(Into::into)
        .filter(|p: &std::path::PathBuf| p.is_dir())
        .unwrap_or(std::env::current_dir()?);
    crate::bridge::serve(cwd)
}
