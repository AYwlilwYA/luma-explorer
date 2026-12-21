use luma_ui::{
    LumaCanvas,
    setup::{Choice, HEIGHT, Interaction, Page, WIDTH},
};
use std::{
    cell::RefCell,
    fs, io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::mpsc,
    time::Instant,
};
use windows::core::BOOL;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::InvalidateRect,
        System::{Com::*, LibraryLoader::GetModuleHandleW},
        UI::{
            HiDpi::*,
            Shell::{IShellLinkW, ShellLink},
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, Interface, w},
};

const FILES: &[&str] = &[
    "Luma-Setup.exe",
    "luma.exe",
    "shell-host.exe",
    "shell-watchdog.exe",
    "tray-bridge.exe",
    "luma-terminal.exe",
    "luma-files.exe",
    "luma-taskmgr.exe",
    "luma-settings.exe",
    "luma-ui-studio.exe",
    "OpenConsole.exe",
    "conpty.dll",
    "luma-handoff.dll",
    "LICENSE-ConPTY.txt",
    "LICENSE-JetBrainsMono.txt",
    "LICENSE-Windows-Terminal.txt",
    "LICENSE-vt100.txt",
];
fn base(key: &str) -> io::Result<PathBuf> {
    let path = std::env::var_os(key)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute());
    path.ok_or_else(|| io::Error::other("未找到用户目录"))
}
fn destination() -> io::Result<PathBuf> {
    Ok(base("LOCALAPPDATA")?.join("Programs/Luma-r266"))
}
fn source() -> io::Result<PathBuf> {
    std::env::current_exe()?
        .parent()
        .map(Path::to_owned)
        .ok_or_else(|| io::Error::other("未找到安装包"))
}
fn link_path() -> io::Result<PathBuf> {
    Ok(base("APPDATA")?.join("Microsoft/Windows/Start Menu/Programs/Luma 桌面.lnk"))
}
fn files(src: &Path) -> io::Result<Vec<PathBuf>> {
    let mut list: Vec<_> = FILES.iter().map(PathBuf::from).collect();
    for sub in ["preview-runtime", "preview-runtime/licenses"] {
        let dir = src.join(sub);
        if !dir.is_dir() {
            continue;
        }
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                let path = Path::new(sub).join(entry.file_name());
                if matches!(
                    path.extension().and_then(|e| e.to_str()),
                    Some("txt" | "md" | "gn" | "ijg")
                ) || matches!(
                    path.file_name().and_then(|e| e.to_str()),
                    Some("LICENSE" | "VERSION" | "pdfium.dll")
                ) {
                    list.push(path);
                }
            }
        }
    }
    if !list.contains(&PathBuf::from("preview-runtime/pdfium.dll"))
        || list.iter().any(|p| !src.join(p).is_file())
    {
        return Err(io::Error::other("缺少运行组件，请先完整解压安装包"));
    }
    Ok(list)
}
fn shortcut(path: &Path, target: &Path) -> windows::core::Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let result = (|| {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&HSTRING::from(target.as_os_str()))?;
            link.SetWorkingDirectory(&HSTRING::from(target.parent().unwrap().as_os_str()))?;
            let file: IPersistFile = link.cast()?;
            file.Save(&HSTRING::from(path.as_os_str()), true)
        })();
        CoUninitialize();
        result
    }
}
fn install() -> io::Result<()> {
    let src = source()?;
    let list = files(&src)?;
    let dest = destination()?;
    let link = link_path()?;
    if dest.try_exists()? || link.try_exists()? {
        return Err(io::Error::other(
            "安装目录或快捷方式已存在，请从已有安装位置启动。",
        ));
    }
    let staged = dest.with_file_name(format!("Luma-r266-{}.staging", std::process::id()));
    fs::create_dir_all(dest.parent().unwrap())?;
    fs::create_dir(&staged)?;
    for rel in list {
        let to = staged.join(&rel);
        fs::create_dir_all(to.parent().unwrap())?;
        fs::copy(src.join(&rel), &to)?;
        if fs::read(src.join(&rel))? != fs::read(&to)? {
            return Err(io::Error::other("复制校验失败，未启用接管。"));
        }
    }
    fs::rename(staged, &dest)?;
    fs::create_dir_all(link.parent().unwrap())?;
    shortcut(&link, &dest.join(FILES[0]))
        .map_err(|_| io::Error::other("已安装，请从安装目录启动。快捷方式创建失败。"))
}

struct App {
    canvas: LumaCanvas,
    scale: f32,
    page: Page,
    interaction: Interaction,
    info: String,
    root: PathBuf,
    installed: bool,
    trial: Option<(Child, Instant)>,
    installing: Option<mpsc::Receiver<io::Result<()>>>,
}
impl App {
    fn home(&mut self) {
        self.page = if self.installed {
            Page::Installed
        } else {
            Page::Welcome
        };
        self.interaction = Interaction::default();
    }
    fn launch(&self, arg: &str) -> io::Result<Child> {
        let mut cmd = Command::new(self.root.join("shell-host.exe"));
        if arg == "--trial" {
            cmd.env("LUMA_TRIAL_SESSION", "1");
        }
        cmd.arg(arg)
            .current_dir(&self.root)
            .creation_flags(0x08000000)
            .spawn()
    }
    fn action(&mut self, choice: Choice) -> io::Result<()> {
        self.interaction = Interaction::default();
        self.info.clear();
        match choice {
            Choice::Trial => {
                files(&self.root)?;
                let child = self.launch("--trial")?;
                self.trial = Some((child, Instant::now()));
                self.page = Page::Running;
            }
            Choice::Install if self.page == Page::Confirm => {
                let (tx, rx) = mpsc::channel();
                std::thread::Builder::new()
                    .name("luma-install".into())
                    .spawn(move || {
                        let _ = tx.send(install());
                    })?;
                self.installing = Some(rx);
                self.page = Page::Working;
            }
            Choice::Install => self.page = Page::Confirm,
            Choice::Back => self.home(),
            Choice::Stop => self.stop(),
            Choice::Configure => {
                platform_win32::takeover::open_settings().map_err(io::Error::other)?;
                self.info = "可在系统接管页独立开启或关闭四项功能。".into();
            }
            Choice::Locate => {
                Command::new(base("SystemRoot")?.join("explorer.exe"))
                    .arg(&self.root)
                    .spawn()?;
            }
            Choice::Proceed => unsafe { PostQuitMessage(41) },
            Choice::Cancel => unsafe { PostQuitMessage(0) },
        }
        Ok(())
    }
    fn stop(&mut self) {
        if let Some((child, _)) = &mut self.trial
            && matches!(child.try_wait(), Ok(None))
        {
            unsafe extern "system" fn request(hwnd: HWND, lp: LPARAM) -> BOOL {
                unsafe {
                    let mut id = 0;
                    let tid = GetWindowThreadProcessId(hwnd, Some(&mut id));
                    if id == lp.0 as u32 {
                        let mut name = [0u16; 64];
                        let n = GetClassNameW(hwnd, &mut name);
                        if String::from_utf16_lossy(&name[..n.max(0) as usize])
                            == "MyShellZeroBarWindow"
                        {
                            let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
                            return BOOL(0);
                        }
                    }
                    BOOL(1)
                }
            }
            unsafe {
                let _ = EnumWindows(Some(request), LPARAM(child.id() as isize));
            }
            self.page = Page::Working;
            self.info = "正在退出体验并恢复 Windows 任务栏…".into();
        }
    }
    fn tick(&mut self) {
        if let Some(rx) = &self.installing {
            let result = match rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => Err(io::Error::other("安装中断，未启动桌面。")),
            };
            self.installing = None;
            match result {
                Ok(()) => {
                    self.root = destination().unwrap();
                    self.installed = true;
                    self.info = "安装完成。尚未接管 Windows。".into();
                }
                Err(e) => self.info = e.to_string(),
            }
            self.home();
        }
        if let Some((child, start)) = &mut self.trial {
            let t = start.elapsed().as_secs();
            match child.try_wait() {
                Ok(Some(_)) => {
                    self.info = if t < 3 {
                        "体验进程已退出。请检查是否已有 Luma 实例。"
                    } else {
                        "体验已结束。请确认 Windows 任务栏已恢复。"
                    }
                    .into();
                    self.trial = None;
                    self.home();
                }
                Ok(None) if self.page == Page::Working => self.stop(),
                Ok(None) => {
                    let left = 900u64.saturating_sub(t);
                    self.info = format!(
                        "剩余时间  {:02} : {:02}    ·    Ctrl + Alt + Q 退出",
                        left / 60,
                        left % 60
                    );
                    if left == 0 {
                        self.stop()
                    }
                }
                Err(e) => self.info = e.to_string(),
            }
        }
    }
}
thread_local! {static APP:RefCell<Option<App>>=const{RefCell::new(None)};}
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_DESTROY {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        let handled = APP.with(|cell| {
            let Ok(mut slot) = cell.try_borrow_mut() else {
                return false;
            };
            let Some(a) = slot.as_mut() else { return false };
            let mut act = None;
            match msg {
                WM_PAINT => {
                    a.page.draw(&a.canvas, &a.interaction, &a.info);
                    return false;
                }
                WM_TIMER if a.trial.is_some() || a.installing.is_some() => a.tick(),
                WM_CLOSE if a.trial.is_some() => a.stop(),
                WM_CLOSE if a.installing.is_some() => return true,
                WM_KEYDOWN => match w.0 {
                    9 => a.interaction.focus = a.page.cycle(a.interaction.focus),
                    13 | 32 if l.0 & (1 << 30) == 0 => act = a.interaction.focus,
                    27 if a.trial.is_some() => a.stop(),
                    27 if a.page == Page::Confirm => a.home(),
                    27 => {
                        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                    _ => return false,
                },
                WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP => {
                    let hit = a.page.hit(
                        l.0 as i16 as f32 / a.scale,
                        (l.0 >> 16) as i16 as f32 / a.scale,
                    );
                    a.interaction.hot = hit;
                    if msg == WM_LBUTTONDOWN {
                        a.interaction.down = hit;
                        a.interaction.focus = hit;
                        windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(hwnd);
                    }
                    if msg == WM_LBUTTONUP {
                        if a.interaction.down.take() == hit {
                            act = hit
                        }
                        let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
                    }
                }
                WM_CAPTURECHANGED | WM_CANCELMODE => a.interaction.down = None,
                _ => return false,
            }
            if let Some(c) = act
                && let Err(e) = a.action(c)
            {
                a.info = e.to_string()
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            true
        });
        if handled {
            LRESULT(0)
        } else {
            DefWindowProcW(hwnd, msg, w, l)
        }
    }
}
pub fn run() -> windows::core::Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
        let inst: HINSTANCE = GetModuleHandleW(None)?.into();
        let name = w!("LumaSetupWindow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: inst,
            lpszClassName: name,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        let dpi = GetDpiForSystem() as f32;
        let scale = dpi / 96.;
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut r = RECT {
            right: (WIDTH * scale).round() as i32,
            bottom: (HEIGHT * scale).round() as i32,
            ..Default::default()
        };
        AdjustWindowRectExForDpi(&mut r, style, false, WINDOW_EX_STYLE::default(), dpi as u32)?;
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            name,
            w!("Luma 桌面"),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            r.right - r.left,
            r.bottom - r.top,
            None,
            None,
            Some(inst),
            None,
        )?;
        luma_ui::set_window_icons(hwnd);
        let canvas = LumaCanvas::new(
            hwnd,
            (WIDTH * scale).round() as u32,
            (HEIGHT * scale).round() as u32,
            dpi,
        )?;
        let root = source().map_err(|_| windows::core::Error::from_thread())?;
        let prompt = std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--install-prompt"));
        let installed = destination().is_ok_and(|d| d == root);
        APP.with(|cell| {
            *cell.borrow_mut() = Some(App {
                canvas,
                scale,
                page: if prompt { Page::Installer } else if installed {
                    Page::Installed
                } else {
                    Page::Welcome
                },
                interaction: Interaction::default(),
                info: if prompt { "仅当前用户  ·  Windows x64  ·  可在系统设置中卸载".into() } else { "Luma  ·  r266    /    Windows x64".into() },
                root,
                installed,
                trial: None,
                installing: None,
            })
        });
        if SetTimer(Some(hwnd), 1, 500, None) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        if installed && std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--after-install")) {
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut()
                    && let Err(err) = app.action(Choice::Trial)
                {
                    app.info = err.to_string();
                }
            });
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if prompt && msg.wParam.0 == 41 {
            std::process::exit(41);
        }
        Ok(())
    }
}
