use crate::session::{Event, Input, Session, Shell};
use std::{
    collections::{BTreeMap, VecDeque},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

mod switch;
use switch::{ACTIVATE, FAILED, PREPARE, RETIRE, SWITCH, View};
pub use switch::{
    handoff_state, reopen, request_switch, restore_ids, switch_failed, switching, view_ready,
};
type Size = (u16, u16);
const HELLO: u8 = 1;
const ATTACH: u8 = 2;
const WRITE: u8 = 3;
const SIZE: u8 = 4;
const CLOSE: u8 = 5;
const START: u8 = 6;
const OUTPUT: u8 = 7;
const EXIT: u8 = 8;
const ERROR: u8 = 9;
const REPLAY: u8 = 10;
const STOP: u8 = 11;
const STYLE: u8 = 14;
const TYPED: u8 = 15;
const INSERT: u8 = 16;
const OVERWRITE: u8 = 17;
const DETACH: u8 = 25;
const RELEASE: u8 = 26;
const CLAIM: u8 = 27;
pub type Style = (Option<String>, Option<usize>);
const ACK: u8 = 12;
const CONSUMED: u8 = 13;
const WINDOW: u8 = 24;
const RESTART: i32 = 73;
const MAX_FRAME: usize = 2 * 1024 * 1024;
const INPUT_LIMIT: usize = 4 * 1024 * 1024;
const HISTORY: usize = 512 * 1024;
const MAX_SESSIONS: usize = 128;

#[derive(Debug, PartialEq)]
struct Frame {
    kind: u8,
    id: u64,
    data: Vec<u8>,
}
fn frame(kind: u8, id: u64, data: Vec<u8>) -> Frame {
    Frame { kind, id, data }
}
fn invalid() -> io::Error {
    io::Error::from(io::ErrorKind::InvalidData)
}
fn split_size((rows, cols): Size) -> Vec<u8> {
    [rows.to_le_bytes(), cols.to_le_bytes()].concat()
}
fn grid(data: &[u8]) -> io::Result<Size> {
    let [a, b, c, d] = *data else {
        return Err(invalid());
    };
    let (r, c) = (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]));
    if !(2..=512).contains(&r) || !(10..=1024).contains(&c) {
        return Err(invalid());
    }
    Ok((r, c))
}
fn shell_code(shell: Shell) -> u8 {
    u8::from(shell == Shell::Cmd)
}
fn shell_kind(n: u8) -> io::Result<Shell> {
    match n {
        0 => Ok(Shell::PowerShell),
        1 => Ok(Shell::Cmd),
        _ => Err(invalid()),
    }
}
impl Frame {
    fn read(r: &mut impl Read) -> io::Result<Self> {
        let mut header = [0; 13];
        r.read_exact(&mut header)?;
        let len = u32::from_le_bytes(header[9..].try_into().unwrap()) as usize;
        if len > MAX_FRAME {
            return Err(invalid());
        }
        let mut data = vec![0; len];
        r.read_exact(&mut data)?;
        Ok(frame(
            header[0],
            u64::from_le_bytes(header[1..9].try_into().unwrap()),
            data,
        ))
    }
    fn write(&self, w: &mut impl Write) -> io::Result<()> {
        if self.data.len() > MAX_FRAME {
            return Err(invalid());
        }
        let mut buf = Vec::with_capacity(13 + self.data.len());
        buf.push(self.kind);
        buf.extend(self.id.to_le_bytes());
        buf.extend((self.data.len() as u32).to_le_bytes());
        buf.extend(&self.data);
        w.write_all(&buf)?;
        w.flush()
    }
    fn event(self) -> io::Result<Event> {
        let num = |data: &[u8]| -> io::Result<u32> {
            Ok(u32::from_le_bytes(data.try_into().map_err(|_| invalid())?))
        };
        Ok(match self.kind {
            OVERWRITE if matches!(self.data.as_slice(), [0 | 1]) => {
                Event::Overwrite(self.data[0] != 0)
            }
            START => Event::Started(num(&self.data)?),
            OUTPUT => Event::Output(self.data),
            REPLAY => Event::Replay(self.data),
            SIZE => {
                let (r, c) = grid(&self.data)?;
                Event::Resized(r, c)
            }
            EXIT => Event::Exit(num(&self.data)?),
            ERROR => Event::Error("会话异常，请检查目录或重新启动"),
            _ => return Err(invalid()),
        })
    }
}

// 每个窗口独占父进程创建的两条匿名管道。
#[derive(Default)]
struct Quota {
    pending: AtomicUsize,
    bytes: AtomicUsize,
}
impl Quota {
    fn reserve(&self, n: usize) -> bool {
        if n > MAX_FRAME
            || self
                .pending
                .try_update(Ordering::AcqRel, Ordering::Acquire, |v| {
                    (v < 240).then_some(v + 1)
                })
                .is_err()
        {
            return false;
        }
        if self
            .bytes
            .try_update(Ordering::AcqRel, Ordering::Acquire, |v| {
                (v + n <= INPUT_LIMIT).then_some(v + n)
            })
            .is_err()
        {
            self.pending.fetch_sub(1, Ordering::Release);
            return false;
        }
        true
    }
    fn release(&self, n: usize) {
        let _ = self
            .bytes
            .try_update(Ordering::AcqRel, Ordering::Acquire, |v| v.checked_sub(n));
        let _ = self
            .pending
            .try_update(Ordering::AcqRel, Ordering::Acquire, |v| v.checked_sub(1));
    }
}
type Route = (SyncSender<Event>, Arc<Quota>);
struct Link {
    send: Sender<Frame>,
    routes: Mutex<BTreeMap<u64, Route>>,
    restore: Mutex<VecDeque<(u64, Shell, Style)>>,
    next: std::sync::atomic::AtomicU64,
    closing: AtomicBool,
    handoff: Option<Vec<u8>>,
    accepted: AtomicBool,
    switching: AtomicBool,
    failed: AtomicBool,
}
static LINK: OnceLock<Link> = OnceLock::new();
#[cfg(test)]
pub fn menu_fixture(){
    let (send,rx)=mpsc::channel::<Frame>();
    assert!(LINK.set(Link {
        send,restore:Mutex::new(VecDeque::new()),routes:Mutex::new(BTreeMap::new()),
        next:1.into(),closing:false.into(),accepted:true.into(),
        switching:false.into(),failed:false.into(),handoff:None,
    }).is_ok());
    thread::spawn(move||{
        for event in rx{
            if event.kind==ATTACH && let Some((tx,_))=link().routes.lock().unwrap().get(&event.id){
                let _=tx.send(Event::Exit(0));
            }
        }
    });
}

pub fn is_view() -> bool {
    LINK.get().is_some()
}
fn link() -> &'static Link {
    LINK.get().expect("会话管道未初始化")
}
pub fn closing() {
    if let Some(l) = LINK.get()
        && l.accepted.load(Ordering::Acquire)
        && !l.closing.swap(true, Ordering::AcqRel)
    {
        let _ = l.send.send(frame(STOP, 0, vec![]));
    }
}
pub fn restart() -> ! {
    std::process::exit(RESTART)
}
pub fn restore_shells() -> Vec<(Shell, Style)> {
    LINK.get()
        .map(|l| {
            l.restore
                .lock()
                .unwrap()
                .iter()
                .map(|(_, shell, style)| (*shell, style.clone()))
                .collect()
        })
        .unwrap_or_default()
}
pub struct Port(u64, Arc<Quota>, AtomicBool);
impl Drop for Port {
    fn drop(&mut self) {
        let l = link();
        l.routes.lock().unwrap().remove(&self.0);
        if !self.2.load(Ordering::Acquire)
            && l.accepted.load(Ordering::Acquire)
            && !l.closing.load(Ordering::Acquire)
        {
            let _ = l.send.send(frame(CLOSE, self.0, vec![]));
        }
    }
}
impl Port {
    pub fn id(&self) -> u64 {
        self.0
    }
    /// Detaches this UI port from its session without closing the underlying PTY in the host.
    pub fn detach(&self) {
        self.2.store(true, Ordering::Release);
        link().routes.lock().unwrap().remove(&self.0);
    }
    pub fn write(&self, kind: Input, data: Vec<u8>) -> bool {
        let ty = match kind {
            Input::Raw => WRITE,
            Input::Typed => TYPED,
            Input::Insert => INSERT,
        };
        let l = link();
        let len = data.len();
        if !self.1.reserve(len) {
            return false;
        }
        if l.send.send(frame(ty, self.0, data)).is_err() {
            self.1.release(len);
            return false;
        }
        true
    }
    pub fn style(&self, style: &Style) {
        if let Ok(data) = serde_json::to_vec(style) {
            let _ = link().send.send(frame(STYLE, self.0, data));
        }
    }
    pub fn consumed(&self, n: u8) {
        let _ = link().send.send(frame(CONSUMED, self.0, vec![n]));
    }
    pub fn resize(&self, size: Size) {
        let _ = link().send.send(frame(SIZE, self.0, split_size(size)));
    }
}
pub fn open(shell: Shell, size: Size, cwd: &Path) -> io::Result<(Port, Receiver<Event>)> {
    let l = link();
    let (id, expected, _) = l.restore.lock().unwrap().pop_front().unwrap_or_else(|| {
        (
            l.next.fetch_add(1, Ordering::Relaxed),
            shell,
            Style::default(),
        )
    });
    if shell != expected {
        return Err(invalid());
    }
    let (tx, rx) = mpsc::sync_channel(48);
    let mut routes = l.routes.lock().unwrap();
    if routes.len() >= MAX_SESSIONS {
        return Err(io::Error::other("会话数已达上限"));
    }
    let q = Arc::new(Quota::default());
    routes.insert(id, (tx, q.clone()));
    drop(routes);
    let port = Port(id, q, AtomicBool::new(false));
    let mut data = split_size(size);
    data.push(shell_code(shell));
    data.extend(cwd.to_string_lossy().as_bytes());
    l.send
        .send(frame(ATTACH, id, data))
        .map_err(|_| invalid())?;
    Ok((port, rx))
}
pub fn detach_sessions(ids: &[u64], pos: Option<(i32, i32)>) -> bool {
    let Some(l) = LINK.get() else {
        return false;
    };
    if ids.is_empty() || !l.accepted.load(Ordering::Acquire) {
        return false;
    }
    let Ok(data) = serde_json::to_vec(&(ids, pos)) else {
        return false;
    };
    l.send.send(frame(DETACH, 0, data)).is_ok()
}
/// Releases ownership of sessions in the host without closing their PTYs,
/// so another view under the same host can claim them during a tab merge.
pub fn release_sessions(ids: &[u64]) -> bool {
    let Some(l) = LINK.get() else {
        return false;
    };
    if ids.is_empty() || !l.accepted.load(Ordering::Acquire) {
        return false;
    }
    let Ok(data) = serde_json::to_vec(ids) else {
        return false;
    };
    l.send.send(frame(RELEASE, 0, data)).is_ok()
}
/// Claims an existing live session `id` from the shared host into the current view.
pub fn claim(
    id: u64,
    shell: Shell,
    size: Size,
    cwd: &Path,
) -> io::Result<(Port, Receiver<Event>)> {
    let l = link();
    l.next.fetch_max(id.saturating_add(1), Ordering::Relaxed);
    let (tx, rx) = mpsc::sync_channel(48);
    let mut routes = l.routes.lock().unwrap();
    if routes.len() >= MAX_SESSIONS || routes.contains_key(&id) {
        return Err(io::Error::other("会话数已达上限或标识冲突"));
    }
    let q = Arc::new(Quota::default());
    routes.insert(id, (tx, q.clone()));
    drop(routes);
    let port = Port(id, q, AtomicBool::new(false));
    let mut data = split_size(size);
    data.push(shell_code(shell));
    data.extend(cwd.to_string_lossy().as_bytes());
    l.send
        .send(frame(CLAIM, id, data))
        .map_err(|_| invalid())?;
    Ok((port, rx))
}
pub fn connect() -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{
        HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation,
    };
    // 阻止新窗口继承当前界面与宿主的通信管道。
    for pipe in [io::stdin().as_raw_handle(), io::stdout().as_raw_handle()] {
        unsafe {
            SetHandleInformation(HANDLE(pipe), HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0))
                .map_err(io::Error::other)?;
        }
    }
    let hello = Frame::read(&mut io::stdin().lock())?;
    let (items, handoff) = match hello.kind {
        HELLO => (
            serde_json::from_slice(&hello.data).map_err(|_| invalid())?,
            None,
        ),
        PREPARE => {
            let packet: switch::Prepare =
                serde_json::from_slice(&hello.data).map_err(|_| invalid())?;
            if packet.protocol != switch::PROTOCOL || packet.layout.len() > switch::MAX_LAYOUT {
                return Err(invalid());
            }
            (packet.sessions, Some(packet.layout))
        }
        _ => return Err(invalid()),
    };
    if items.len() > MAX_SESSIONS {
        return Err(invalid());
    }
    let mut restore = VecDeque::new();
    let mut next = 1;
    for (id, code, style) in items {
        if id < next || id == u64::MAX {
            return Err(invalid());
        }
        restore.push_back((id, shell_kind(code)?, style));
        next = id + 1;
    }
    if let Some(base) = std::env::var("LUMA_VIEW_ID_BASE")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
    {
        next = next.max(base);
    }
    let (send, rx) = mpsc::channel::<Frame>();
    LINK.set(Link {
        send,
        restore: Mutex::new(restore),
        routes: Mutex::new(BTreeMap::new()),
        next: next.into(),
        closing: false.into(),
        accepted: handoff.is_none().into(),
        switching: false.into(),
        failed: false.into(),
        handoff,
    })
    .map_err(|_| invalid())?;
    thread::Builder::new()
        .name("luma-view-write".into())
        .spawn(move || {
            let mut out = io::stdout().lock();
            for f in rx {
                if f.write(&mut out).is_err() {
                    break;
                }
            }
        })?;
    thread::Builder::new()
        .name("luma-view-read".into())
        .spawn(|| {
            let mut input = io::stdin().lock();
            while let Ok(f) = Frame::read(&mut input) {
                if f.id == 0 {
                    match f.kind {
                        ACTIVATE => link().accepted.store(true, Ordering::Release),
                        FAILED => {
                            link().switching.store(false, Ordering::Release);
                            link().failed.store(true, Ordering::Release);
                        }
                        RETIRE if switching() => std::process::exit(RESTART),
                        _ => break,
                    }
                    continue;
                }
                let tx = link().routes.lock().unwrap().get(&f.id).cloned();
                if let Some((tx, q)) = tx {
                    if f.kind == ACK {
                        if let Ok(len) = <[u8; 4]>::try_from(f.data.as_slice()) {
                            q.release(u32::from_le_bytes(len) as usize)
                        }
                        continue;
                    }
                    let Ok(ev) = f.event() else { break };
                    let _ = tx.send(ev);
                }
            }
            if !link().closing.load(Ordering::Acquire) {
                tracing::error!("会话宿主连接中断");
                std::process::exit(2);
            }
        })?;
    Ok(())
}

// 历史仅保存命令行程序的输出，恢复时不向程序回送历史应答。
#[derive(Default)]
struct History {
    chunks: VecDeque<Vec<u8>>,
    len: usize,
}
impl History {
    fn push(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if self
            .chunks
            .back()
            .is_none_or(|last| last.len() + bytes.len() > 8192)
        {
            self.chunks
                .push_back(Vec::with_capacity(bytes.len().max(256)));
        }
        self.chunks.back_mut().unwrap().extend_from_slice(bytes);
        self.len += bytes.len();
        while self.len > HISTORY {
            self.len -= self.chunks.pop_front().unwrap().len();
        }
    }
}
struct Running {
    pty: Session,
    overwrite: bool,
    shell: Shell,
    history: History,
    pid: Option<u32>,
    attached: bool,
    credit: u8,
    style: Style,
    owner: usize,
}
type All = BTreeMap<u64, Running>;
fn attach(
    all: &mut All,
    f: &Frame,
    cwd: &Path,
    pipe: &mut impl Write,
    owner: usize,
    allow_steal: bool,
) -> io::Result<()> {
    if f.data.len() < 5 {
        return Err(invalid());
    }
    let size = grid(&f.data[..4])?;
    let shell = shell_kind(f.data[4])?;
    let dir = std::str::from_utf8(&f.data[5..]).map_err(|_| invalid())?;
    let cwd = if dir.is_empty() { cwd } else { Path::new(dir) };
    if let Some(s) = all.get_mut(&f.id) {
        if shell != s.shell || (!allow_steal && s.attached) {
            return Err(invalid());
        }
        if let Some(pid) = s.pid {
            frame(START, f.id, pid.to_le_bytes().into()).write(pipe)?;
            frame(OVERWRITE, f.id, vec![u8::from(s.overwrite)]).write(pipe)?;
            frame(REPLAY, f.id, vec![]).write(pipe)?;
            let bytes: Vec<u8> = s.history.chunks.iter().flatten().copied().collect();
            for chunk in bytes.chunks(32768) {
                frame(REPLAY, f.id, chunk.to_vec()).write(pipe)?;
            }
        }
        s.owner = owner;
        s.attached = true;
        s.credit = WINDOW;
        s.pty.resize(size);
    } else {
        if all.len() >= MAX_SESSIONS {
            return frame(ERROR, f.id, vec![]).write(pipe);
        }
        let Ok(pty) = Session::spawn(shell, cwd.to_owned(), size, false) else {
            return frame(ERROR, f.id, vec![]).write(pipe);
        };
        all.insert(
            f.id,
            Running {
                pty,
                shell,
                overwrite: false,
                history: History::default(),
                pid: None,
                attached: true,
                credit: WINDOW,
                style: Style::default(),
                owner,
            },
        );
    }
    Ok(())
}
fn pump_multi(
    all: &mut All,
    cwd: &Path,
    views: &mut Vec<(usize, View)>,
    paths: &mut switch::Paths,
) -> io::Result<Option<std::process::ExitStatus>> {
    let mut next_view_id: usize = 1;
    let mut last_status: Option<std::process::ExitStatus> = None;
    loop {
        if views.is_empty() {
            return Ok(last_status);
        }
        let mut busy = false;
        let mut to_remove: Vec<(usize, bool)> = Vec::new();
        let mut spawned: Vec<(usize, View)> = Vec::new();

        let is_single_view = views.len() == 1;
        for idx in 0..views.len() {
            let (vid, view) = &mut views[idx];
            let vid = *vid;
            let mut closed_graceful = false;
            let mut disconnected = false;
            for _ in 0..64 {
                let f = match view.rx.try_recv() {
                    Ok(f) => f,
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                };
                busy = true;
                if f.kind == SWITCH && f.id == 0 {
                    if is_single_view {
                        if let Err(error) = switch::exchange(all, cwd, view, paths, f.data) {
                            tracing::warn!(kind=?error.kind(), "view_switch_rejected");
                            let _ = frame(FAILED, 0, vec![]).write(&mut view.pipe);
                        }
                    } else {
                        let _ = frame(FAILED, 0, vec![]).write(&mut view.pipe);
                    }
                    continue;
                }
                if f.kind == DETACH && f.id == 0 {
                    if let Ok((mut ids, pos)) =
                        serde_json::from_slice::<(Vec<u64>, Option<(i32, i32)>)>(&f.data)
                    {
                        ids.sort_unstable();
                        ids.dedup();
                        let valid_ids: Vec<u64> = ids
                            .into_iter()
                            .filter(|id| all.get(id).is_some_and(|s| s.owner == vid))
                            .collect();
                        if !valid_ids.is_empty() {
                            let new_vid = next_view_id;
                            next_view_id += 1;
                            let mut hello_items = Vec::with_capacity(valid_ids.len());
                            for &sid in &valid_ids {
                                if let Some(s) = all.get_mut(&sid) {
                                    s.attached = false;
                                    s.owner = new_vid;
                                    hello_items.push((sid, shell_code(s.shell), s.style.clone()));
                                }
                            }
                            if let Ok(hello_data) = serde_json::to_vec(&hello_items) {
                                match View::launch_at(
                                    &paths.current,
                                    frame(HELLO, 0, hello_data),
                                    pos,
                                    new_vid,
                                ) {
                                    Ok(new_view) => spawned.push((new_vid, new_view)),
                                    Err(err) => {
                                        tracing::warn!(%err, "detached_view_launch_failed");
                                        for &sid in &valid_ids {
                                            if let Some(s) = all.get_mut(&sid) {
                                                s.owner = vid;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    continue;
                }
                if f.kind == RELEASE && f.id == 0 {
                    if let Ok(ids) = serde_json::from_slice::<Vec<u64>>(&f.data) {
                        for sid in ids {
                            if let Some(s) = all.get_mut(&sid)
                                && s.owner == vid
                            {
                                s.attached = false;
                                s.owner = usize::MAX;
                            }
                        }
                    }
                    continue;
                }
                if f.kind == STOP {
                    closed_graceful = true;
                    break;
                }
                if f.kind == ATTACH || f.kind == CLAIM {
                    if attach(all, &f, cwd, &mut view.pipe, vid, f.kind == CLAIM).is_err() {
                        disconnected = true;
                        break;
                    }
                    continue;
                }
                let Some(s) = all.get_mut(&f.id) else {
                    continue;
                };
                if s.owner != vid {
                    continue;
                }
                match f.kind {
                    STYLE => {
                        if let Ok(style) = serde_json::from_slice(&f.data) {
                            s.style = style;
                        }
                    }
                    WRITE | TYPED | INSERT => {
                        let kind = match f.kind {
                            TYPED => Input::Typed,
                            INSERT => Input::Insert,
                            _ => Input::Raw,
                        };
                        let size = f.data.len();
                        if !s.pty.input(kind, f.data) {
                            let _ = frame(ACK, f.id, (size as u32).to_le_bytes().into())
                                .write(&mut view.pipe);
                            tracing::warn!(id = f.id, "会话输入已关闭")
                        }
                    }
                    CONSUMED => {
                        if let [n] = f.data[..] {
                            s.credit = s.credit.saturating_add(n).min(WINDOW);
                        }
                    }
                    SIZE => {
                        if let Ok(sz) = grid(&f.data) {
                            s.pty.resize(sz);
                        }
                    }
                    CLOSE => {
                        all.remove(&f.id);
                    }
                    _ => {
                        disconnected = true;
                        break;
                    }
                }
            }
            if closed_graceful || disconnected {
                to_remove.push((vid, closed_graceful));
            }
        }

        if !spawned.is_empty() {
            views.extend(spawned);
        }

        for (vid, graceful) in to_remove {
            if let Some(pos_idx) = views.iter().position(|(id, _)| *id == vid) {
                let (_, v) = views.remove(pos_idx);
                if let Ok(st) = v.wait() {
                    last_status = Some(st);
                }
            }
            if graceful || !views.is_empty() {
                all.retain(|_, s| s.owner != vid);
            }
        }
        if views.is_empty() {
            return Ok(last_status);
        }

        let mut broken_views: Vec<usize> = Vec::new();
        for (&id, s) in all.iter_mut().filter(|(_, s)| s.attached) {
            let Some((_, view)) = views.iter_mut().find(|(vid, _)| *vid == s.owner) else {
                s.attached = false;
                continue;
            };
            for _ in 0..8 {
                if s.credit == 0 {
                    break;
                }
                let event = match s.pty.events.try_recv() {
                    Ok(e) => e,
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => Event::Error("会话已断开"),
                };
                busy = true;
                let out = match event {
                    Event::Overwrite(enabled) => {
                        s.overwrite = enabled;
                        frame(OVERWRITE, id, vec![u8::from(enabled)])
                    }
                    Event::Started(pid) => {
                        s.pid = Some(pid);
                        frame(START, id, pid.to_le_bytes().into())
                    }
                    Event::Output(bytes) => {
                        s.credit -= 1;
                        s.history.push(&bytes);
                        frame(OUTPUT, id, bytes)
                    }
                    Event::Resized(..) => continue,
                    Event::Exit(code) => {
                        s.attached = false;
                        frame(EXIT, id, code.to_le_bytes().into())
                    }
                    Event::Error(_) => {
                        s.attached = false;
                        frame(ERROR, id, vec![])
                    }
                    Event::Flushed(len) => frame(ACK, id, (len as u32).to_le_bytes().into()),
                    Event::Replay(_) => return Err(invalid()),
                };
                if out.write(&mut view.pipe).is_err() {
                    broken_views.push(s.owner);
                    s.attached = false;
                    break;
                }
                if !s.attached {
                    break;
                }
            }
        }
        for vid in broken_views {
            if let Some(pos_idx) = views.iter().position(|(id, _)| *id == vid) {
                let (_, v) = views.remove(pos_idx);
                if let Ok(st) = v.wait() {
                    last_status = Some(st);
                }
                if !views.is_empty() {
                    all.retain(|_, s| s.owner != vid);
                }
            }
        }
        if !busy {
            thread::park_timeout(Duration::from_millis(80));
        }
    }
}
static HOST: OnceLock<thread::Thread> = OnceLock::new();
pub fn is_host() -> bool {
    HOST.get().is_some()
}
pub fn wake() {
    if let Some(host) = HOST.get() {
        host.unpark()
    }
}
fn serve_view(
    all: &mut All,
    cwd: &Path,
    paths: &mut switch::Paths,
) -> io::Result<std::process::ExitStatus> {
    let mut hello = vec![];
    for (&id, s) in all.iter_mut() {
        s.attached = false;
        s.owner = 0;
        hello.push((id, shell_code(s.shell), s.style.clone()));
    }
    let hello = serde_json::to_vec(&hello).map_err(|_| invalid())?;
    let view = View::launch(&paths.current, frame(HELLO, 0, hello))?;
    let mut views = vec![(0usize, view)];
    match pump_multi(all, cwd, &mut views, paths) {
        Ok(Some(status)) => Ok(status),
        Ok(None) => {
            if let Some((_, v)) = views.pop() {
                v.wait()
            } else {
                Err(invalid())
            }
        }
        Err(error) => {
            tracing::warn!(%error, "终端前端连接已关闭");
            if let Some((_, v)) = views.pop() {
                v.wait()
            } else {
                Err(error)
            }
        }
    }
}
pub fn serve(cwd: PathBuf) -> io::Result<()> {
    let _ = HOST.set(thread::current());
    let mut all = All::new();
    let mut recent = VecDeque::new();
    let mut paths = switch::Paths::new()?;
    loop {
        let status = match serve_view(&mut all, &cwd, &mut paths) {
            Ok(status) => status,
            Err(_) if paths.fallback() => continue,
            Err(e) => return Err(e),
        };
        if status.success() {
            return Ok(());
        }
        if all.is_empty() {
            return Err(io::Error::other("窗口未能启动"));
        }
        if status.code() != Some(RESTART) {
            let now = Instant::now();
            recent.retain(|&t| now.duration_since(t) < Duration::from_secs(30));
            if recent.len() >= 2 {
                return Err(io::Error::other("前端连续异常退出"));
            }
            recent.push_back(now);
            if recent.len() >= 2 {
                paths.fallback();
            }
        }
        tracing::warn!(code = status.code(), sessions = all.len(), "恢复终端前端");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn framing_supports_binary_and_short_reads() {
        let expected = frame(OUTPUT, 9, vec![0, 0x1b, 10, 13, 255]);
        let mut v = vec![];
        expected.write(&mut v).unwrap();
        assert_eq!(expected, Frame::read(&mut &v[..]).unwrap());
        assert!(Frame::read(&mut &v[..15]).is_err());
        v[9..13].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Frame::read(&mut &v[..]).is_err());
    }
    #[test]
    fn grid_limits_and_order() {
        assert_eq!(grid(&split_size((28, 110))).unwrap(), (28, 110));
        assert!(grid(&split_size((1, 1024))).is_err());
        assert!(grid(&[0, 0, 0]).is_err());
    }
    #[test]
    fn input_backpressure_resets_after_ack() {
        let q = Quota::default();
        for _ in 0..240 {
            assert!(q.reserve(1))
        }
        assert!(!q.reserve(1));
        q.release(1);
        assert!(q.reserve(3));
        let q = Quota::default();
        assert!(q.reserve(MAX_FRAME));
        assert!(q.reserve(MAX_FRAME));
        assert!(!q.reserve(1));
        q.release(MAX_FRAME);
        assert!(q.reserve(1));
    }
    #[test]
    fn bounded_replay_keeps_latest() {
        let mut h = History::default();
        for n in 0..200 {
            h.push(&[n; 8192]);
        }
        assert_eq!(h.len, HISTORY);
        assert_eq!(h.chunks.back().unwrap()[0], 199);
        assert_eq!(h.chunks.len(), 64);
    }
}
