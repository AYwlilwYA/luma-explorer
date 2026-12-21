use portable_pty::{Child, CommandBuilder, PtySize, native_pty_system};
use std::io::{Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::JobObjects::*;
use windows::core::PCWSTR;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Colors {
    #[default]
    Auto,
    Always,
    Never,
}

pub static COLORS: std::sync::OnceLock<Colors> = std::sync::OnceLock::new();

impl Colors {
    // 只配置新会话的子进程环境，避免继承启动器的单色输出标志。
    fn configure(self, cmd: &mut CommandBuilder) {
        cmd.env("TERM", "xterm-256color");
        cmd.env("TERM_PROGRAM", "Luma");
        cmd.env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
        for key in [
            "NO_COLOR",
            "NODE_DISABLE_COLORS",
            "FORCE_COLOR",
            "CLICOLOR_FORCE",
            "CLICOLOR",
            "COLORTERM",
        ] {
            cmd.env_remove(key);
        }
        match self {
            Self::Never => {
                cmd.env("NO_COLOR", "1");
                cmd.env("CLICOLOR", "0");
            }
            Self::Always | Self::Auto => {
                cmd.env("COLORTERM", "truecolor");
                cmd.env("CLICOLOR", "1");
                if self == Self::Always {
                    cmd.env("FORCE_COLOR", "3");
                    cmd.env("CLICOLOR_FORCE", "1");
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shell {
    PowerShell,
    Cmd,
}

impl Shell {
    pub fn title(self) -> &'static str {
        match self {
            Self::PowerShell => "PowerShell",
            Self::Cmd => "命令提示符",
        }
    }

    fn command(self, cwd: &Path, probe: bool) -> CommandBuilder {
        let system =
            PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
                .join("System32");
        let mut cmd = match self {
            Self::Cmd => {
                let mut c = CommandBuilder::new(system.join("cmd.exe"));
                c.arg("/D");
                if probe {
                    c.arg("/Q");
                }
                c.args(["/K", "chcp 65001>nul"]);
                c
            }
            Self::PowerShell => {
                let pwsh = PathBuf::from(
                    std::env::var_os("ProgramFiles").unwrap_or_else(|| "C:\\Program Files".into()),
                )
                .join("PowerShell/7/pwsh.exe");
                let exe = if pwsh.is_file() {
                    pwsh
                } else {
                    system.join("WindowsPowerShell/v1.0/powershell.exe")
                };
                let mut c = CommandBuilder::new(exe);
                c.args(["-NoProfile", "-NoLogo"]);
                if probe {
                    c.args(["-NonInteractive", "-Command", "$n=[Console]::ReadLine(); [Console]::WriteLine('LUMA_' + ([int]$n + 31)); exit 0"]);
                }
                c
            }
        };
        if !probe {
            cmd.env("LUMA_WINDOW_ID", std::process::id().to_string());
            if let Ok(exe) = std::env::current_exe()
                && let Some(dir) = exe.parent()
                && dir.join("luma.exe").is_file()
            {
                let old = std::env::var_os("PATH").unwrap_or_default();
                if let Ok(value) = std::env::join_paths(
                    std::iter::once(dir.to_owned()).chain(std::env::split_paths(&old)),
                ) {
                    cmd.env("PATH", value);
                }
            }
        }
        cmd.cwd(cwd);
        COLORS
            .get()
            .copied()
            .unwrap_or_default()
            .configure(&mut cmd);
        cmd
    }
}

struct SessionJob(OwnedHandle);

impl SessionJob {
    fn attach(child: &dyn Child) -> windows::core::Result<Self> {
        unsafe {
            let handle = CreateJobObjectW(None, PCWSTR::null())?;
            let job = Self(OwnedHandle::from_raw_handle(handle.0));
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags =
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&info).cast(),
                std::mem::size_of_val(&info) as u32,
            )?;
            AssignProcessToJobObject(
                handle,
                HANDLE(
                    child
                        .as_raw_handle()
                        .ok_or_else(windows::core::Error::from_thread)?,
                ),
            )?;
            Ok(job)
        }
    }
}

impl SessionJob {
    fn shell_only(&self) -> bool {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        unsafe {
            QueryInformationJobObject(
                Some(HANDLE(self.0.as_raw_handle())),
                JobObjectBasicAccountingInformation,
                std::ptr::from_mut(&mut info).cast(),
                std::mem::size_of_val(&info) as u32,
                None,
            )
            .is_ok()
                && info.ActiveProcesses == 1
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Input {
    Raw,
    Typed,
    Insert,
}

#[derive(Default)]
struct LineEdit {
    overwrite: bool,
}
impl LineEdit {
    fn encode(&mut self, kind: Input, bytes: &mut Vec<u8>, shell_only: impl Fn() -> bool) -> bool {
        match kind {
            Input::Insert if shell_only() => {
                self.overwrite = !self.overwrite;
                bytes.clear();
                true
            }
            Input::Typed if self.overwrite && shell_only() => {
                bytes.splice(..0, [27, b'[', b'3', b'~']);
                false
            }
            _ => false,
        }
    }
}

pub enum Event {
    Overwrite(bool),
    Started(u32),
    Output(Vec<u8>),
    Replay(Vec<u8>),
    Flushed(usize),
    Resized(u16, u16),
    Exit(u32),
    Error(&'static str),
}

type Size = (u16, u16);

fn size((rows, cols): Size) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

pub struct Session {
    pub events: Receiver<Event>,
    port: Port,
}

enum Port {
    Local(SyncSender<(Input, Vec<u8>)>, mpsc::Sender<Size>),
    View(crate::bridge::Port),
}

impl Session {
    pub fn bridge_id(&self) -> Option<u64> {
        match &self.port {
            Port::Local(..) => None,
            Port::View(p) => Some(p.id()),
        }
    }

    pub fn detach(&self) {
        if let Port::View(p) = &self.port {
            p.detach();
        }
    }

    pub fn attach_bridge(
        id: u64,
        shell: Shell,
        cwd: PathBuf,
        grid: Size,
    ) -> std::io::Result<Self> {
        if crate::bridge::is_view() {
            let (port, events) = crate::bridge::claim(id, shell, grid, &cwd)?;
            return Ok(Self {
                port: Port::View(port),
                events,
            });
        }
        Err(std::io::Error::other("未连接到会话宿主"))
    }
    pub fn spawn(shell: Shell, cwd: PathBuf, grid: Size, probe: bool) -> std::io::Result<Self> {
        if !probe && crate::bridge::is_view() {
            let (port, events) = crate::bridge::open(shell, grid, &cwd)?;
            return Ok(Self {
                port: Port::View(port),
                events,
            });
        }
        let incoming = if probe {
            None
        } else {
            crate::delegation::take()
        };
        let (input, writes) = mpsc::sync_channel(256);
        let (control, requests) = mpsc::channel();
        let (tx, events) = mpsc::sync_channel(48);
        thread::Builder::new()
            .name("luma-pty".into())
            .spawn(move || {
                let outcome = if let Some(incoming) = incoming {
                    run_delegated(incoming, grid, &tx, writes, requests)
                } else {
                    run(shell, &cwd, grid, probe, &tx, writes, requests)
                };
                let event = match outcome {
                    Ok(code) => Event::Exit(code),
                    Err(message) => {
                        tracing::warn!(reason = message, "终端会话中止");
                        Event::Error(message)
                    }
                };
                let _ = tx.send(event);
                crate::bridge::wake();
            })?;
        Ok(Self {
            events,
            port: Port::Local(input, control),
        })
    }

    pub fn style(&self, style: &crate::bridge::Style) {
        if let Port::View(p) = &self.port {
            p.style(style)
        }
    }
    pub fn consumed(&self, n: u8) {
        if n > 0
            && let Port::View(port) = &self.port
        {
            port.consumed(n);
        }
    }
    pub fn write(&self, data: Vec<u8>) -> bool {
        self.input(Input::Raw, data)
    }
    pub fn input(&self, kind: Input, data: Vec<u8>) -> bool {
        match &self.port {
            Port::Local(input, _) => input.try_send((kind, data)).is_ok(),
            Port::View(port) => port.write(kind, data),
        }
    }

    pub fn resize(&self, grid: Size) {
        match &self.port {
            Port::Local(_, control) => {
                let _ = control.send(grid);
            }
            Port::View(port) => port.resize(grid),
        }
    }
}

fn pumps(
    mut reader: impl Read + Send + 'static,
    mut writer: impl Write + Send + 'static,
    tx: &SyncSender<Event>,
    writes: Receiver<(Input, Vec<u8>)>,
    process_group: std::sync::Weak<SessionJob>,
    report: bool,
) -> Result<thread::JoinHandle<()>, &'static str> {
    let output = tx.clone();
    let read = thread::Builder::new()
        .name("luma-pty-output".into())
        .spawn(move || {
            let mut buf = [0u8; 8192];
            let mut attached = true;
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        // 标签关闭后继续排空管道，直到 ConPTY 结束输出。
                        if attached {
                            attached = output.send(Event::Output(buf[..n].to_vec())).is_ok();
                            crate::bridge::wake();
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        })
        .map_err(|_| "无法创建读取线程")?;
    let feedback = tx.clone();
    thread::Builder::new()
        .name("luma-pty-input".into())
        .spawn(move || {
            let mut edit = LineEdit::default();
            while let Ok((kind, mut bytes)) = writes.recv() {
                let count = bytes.len();
                if edit.encode(kind, &mut bytes, || {
                    process_group.upgrade().is_some_and(|job| job.shell_only())
                }) {
                    let _ = feedback.send(Event::Overwrite(edit.overwrite));
                    crate::bridge::wake();
                }
                if !bytes.is_empty()
                    && writer
                        .write_all(&bytes)
                        .and_then(|_| writer.flush())
                        .is_err()
                {
                    break;
                }
                if report {
                    let _ = feedback.send(Event::Flushed(count));
                    crate::bridge::wake();
                }
            }
        })
        .map_err(|_| "无法创建输入线程")?;
    Ok(read)
}

fn run_delegated(
    incoming: crate::delegation::Incoming,
    grid: Size,
    tx: &SyncSender<Event>,
    writes: Receiver<(Input, Vec<u8>)>,
    requests: Receiver<Size>,
) -> Result<u32, &'static str> {
    let control = incoming.control;
    let read = pumps(
        incoming.reader,
        incoming.writer,
        tx,
        writes,
        std::sync::Weak::new(),
        true,
    )?;
    if !control.resize(grid) {
        return Err("无法设置控制台初始尺寸");
    }
    let pid = control.ready()?;
    tracing::debug!("terminal_handoff_ready");
    let _ = tx.send(Event::Started(pid));
    crate::bridge::wake();
    while !read.is_finished() {
        match requests.recv_timeout(Duration::from_millis(70)) {
            Ok(mut grid) => {
                while let Ok(new) = requests.try_recv() {
                    grid = new;
                }
                if control.resize(grid) {
                    let _ = tx.send(Event::Resized(grid.0, grid.1));
                    crate::bridge::wake();
                }
            }
            Err(RecvTimeoutError::Disconnected) => return Ok(0),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
    read.join().map_err(|_| "控制台输出中断")?;
    control.code()
}

fn run(
    shell: Shell,
    cwd: &Path,
    initial: Size,
    probe: bool,
    tx: &SyncSender<Event>,
    writes: Receiver<(Input, Vec<u8>)>,
    requests: Receiver<Size>,
) -> Result<u32, &'static str> {
    let pty = native_pty_system()
        .openpty(size(initial))
        .map_err(|_| "无法创建 ConPTY")?;
    let reader = pty.master.try_clone_reader().map_err(|_| "无法读取终端")?;
    let mut writer = pty.master.take_writer().map_err(|_| "无法写入终端")?;
    // 在用户输入排队之前应答 ConPTY 的初始光标位置查询。
    writer
        .write_all(b"\x1b[1;1R")
        .map_err(|_| "无法初始化终端光标")?;
    let mut child = pty
        .slave
        .spawn_command(shell.command(cwd, probe))
        .map_err(|_| "无法启动命令行程序，请检查工作目录")?;
    drop(pty.slave);
    let job = match SessionJob::attach(child.as_ref()) {
        Ok(job) => job,
        Err(_) => {
            let _ = child.kill();
            return Err("无法隔离会话进程");
        }
    };
    let job = Arc::new(job);
    let read = pumps(
        reader,
        writer,
        tx,
        writes,
        Arc::downgrade(&job),
        !probe && crate::bridge::is_host(),
    )?;
    let _ = tx.send(Event::Started(child.process_id().unwrap_or_default()));
    crate::bridge::wake();
    let code = loop {
        if let Some(status) = child.try_wait().map_err(|_| "无法读取退出状态")? {
            break status.exit_code();
        }
        match requests.recv_timeout(Duration::from_millis(70)) {
            Ok(mut grid) => {
                while let Ok(new) = requests.try_recv() {
                    grid = new;
                }
                if pty.master.resize(size(grid)).is_ok() {
                    let _ = tx.send(Event::Resized(grid.0, grid.1));
                    crate::bridge::wake();
                } else {
                    tracing::warn!("调整终端尺寸失败");
                }
            }
            Err(RecvTimeoutError::Disconnected) => break 0,
            Err(RecvTimeoutError::Timeout) => {}
        }
    };
    drop(job);
    drop(pty.master);
    let _ = read.join();
    Ok(code)
}

pub fn probe(shell: Shell, cwd: PathBuf) -> Result<(), &'static str> {
    let pty = Session::spawn(shell, cwd, (20, 96), true).map_err(|_| "启动失败")?;
    let expiry = Instant::now() + Duration::from_secs(15);
    let mut screen = vt100::Parser::new(20, 96, 128);
    let mut resized = false;
    loop {
        let ev = pty
            .events
            .recv_timeout(expiry.saturating_duration_since(Instant::now()))
            .map_err(|_| "PTY 自测超时")?;
        match ev {
            Event::Flushed(_) | Event::Overwrite(_) => {}
            Event::Started(pid) if pid != 0 => pty.resize((25, 100)),
            Event::Started(_) => return Err("子进程标识无效"),
            Event::Resized(25, 100) => {
                resized = true;
                screen.screen_mut().set_size(25, 100);
                let line = match shell {
                    Shell::Cmd => "set LUMA_CHECK=731\recho LUMA_%LUMA_CHECK%\rexit 0\r",
                    Shell::PowerShell => "700\r",
                };
                if !pty.write(line.as_bytes().to_vec()) {
                    return Err("PTY 写入失败");
                }
            }
            Event::Resized(_, _) => return Err("终端尺寸不匹配"),
            Event::Output(bytes) | Event::Replay(bytes) => screen.process(&bytes),
            Event::Exit(0) if resized && screen.screen().contents().contains("LUMA_731") => {
                return Ok(());
            }
            Event::Exit(_) => return Err("缺少子进程回显或退出码异常"),
            Event::Error(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overwrite_is_scoped_to_shell_typing() {
        let mut mode = LineEdit::default();
        let mut insert = b"\x1b[2~".to_vec();
        assert!(mode.encode(Input::Insert, &mut insert, || true));
        assert!(insert.is_empty());
        for (kind, only, value, expected) in [
            (Input::Typed, true, "中", "\x1b[3~中"),
            (Input::Raw, true, "paste", "paste"),
            (Input::Typed, false, "x", "x"),
            (Input::Insert, false, "\x1b[2~", "\x1b[2~"),
        ] {
            let mut bytes = value.as_bytes().to_vec();
            assert!(!mode.encode(kind, &mut bytes, || only));
            assert_eq!(bytes, expected.as_bytes());
        }
        assert!(mode.encode(Input::Insert, &mut insert, || true));
        assert!(!mode.overwrite);
    }

    #[test]
    #[ignore = "仅在隔离环境启动临时子进程"]
    fn conpty_propagates_color_capability() {
        let pty = Session::spawn(Shell::Cmd, std::env::temp_dir(), (20, 100), true).unwrap();
        let mut screen = vt100::Parser::new(20, 100, 10);
        let expires = Instant::now() + Duration::from_secs(16);
        loop {
            let event = pty
                .events
                .recv_timeout(expires.saturating_duration_since(Instant::now()))
                .unwrap();
            match event {
                Event::Started(_) => {
                    assert!(pty.write(b"if not defined NO_COLOR if \"%COLORTERM%\"==\"truecolor\" if \"%TERM%\"==\"xterm-256color\" echo COLOR_READY\rexit 0\r".to_vec()));
                }
                Event::Output(bytes) | Event::Replay(bytes) => screen.process(&bytes),
                Event::Exit(0) => break,
                Event::Resized(_, _) | Event::Flushed(_) => {}
                _ => panic!("颜色环境探测失败"),
            }
        }
        assert!(
            screen
                .screen()
                .contents()
                .lines()
                .any(|l| l.trim() == "COLOR_READY")
        );
    }

    #[test]
    #[ignore = "仅在隔离环境启动临时子进程"]
    fn pty_round_trip() {
        for shell in [Shell::Cmd, Shell::PowerShell] {
            assert_eq!(probe(shell, std::env::temp_dir()), Ok(()), "{shell:?}");
        }
    }

    #[test]
    #[ignore = "仅在隔离环境启动临时子进程"]
    fn tab_close_reaps_own_child() {
        use windows::Win32::Foundation::WAIT_OBJECT_0;
        use windows::Win32::System::Threading::{
            OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
        };
        let pty = Session::spawn(Shell::Cmd, std::env::temp_dir(), (20, 96), true).unwrap();
        let pid = loop {
            match pty.events.recv_timeout(Duration::from_secs(10)).unwrap() {
                Event::Started(pid) => break pid,
                Event::Output(_) => {}
                _ => panic!("测试进程未启动"),
            }
        };
        let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid).unwrap() };
        assert!(pty.write(b"for /L %i in (1,1,50000) do @echo LUMA_CHECK_%i\r".to_vec()));
        std::thread::sleep(Duration::from_millis(100));
        drop(pty);
        let result = unsafe { WaitForSingleObject(handle, 5000) };
        unsafe {
            windows::Win32::Foundation::CloseHandle(handle).unwrap();
        }
        assert_eq!(result, WAIT_OBJECT_0);
    }

    #[test]
    fn color_modes_only_affect_child() {
        let mut cmd = CommandBuilder::new("cmd.exe");
        cmd.env("NO_COLOR", "1");
        cmd.env("NODE_DISABLE_COLORS", "1");
        cmd.env("FORCE_COLOR", "0");
        let var = |cmd: &CommandBuilder, k: &str| {
            cmd.get_env(k).map(|v| v.to_string_lossy().into_owned())
        };
        Colors::Auto.configure(&mut cmd);
        assert!(var(&cmd, "NO_COLOR").is_none());
        assert!(var(&cmd, "NODE_DISABLE_COLORS").is_none());
        assert!(var(&cmd, "FORCE_COLOR").is_none());
        assert_eq!(var(&cmd, "COLORTERM").as_deref(), Some("truecolor"));
        Colors::Always.configure(&mut cmd);
        assert_eq!(var(&cmd, "FORCE_COLOR").as_deref(), Some("3"));
        Colors::Never.configure(&mut cmd);
        assert!(var(&cmd, "FORCE_COLOR").is_none());
        assert_eq!(var(&cmd, "NO_COLOR").as_deref(), Some("1"));
    }
}
