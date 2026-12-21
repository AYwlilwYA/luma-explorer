use super::*;
use std::process::{Child, ChildStdin, ExitStatus};

pub(super) const PROTOCOL: u8 = 1;
pub(super) const MAX_LAYOUT: usize = 128 * 1024;
pub(super) const SWITCH: u8 = 18;
pub(super) const PREPARE: u8 = 19;
const READY: u8 = 20;
pub(super) const ACTIVATE: u8 = 21;
pub(super) const RETIRE: u8 = 22;
pub(super) const FAILED: u8 = 23;
const ONLINE: u8 = 24;
const TIMEOUT: Duration = Duration::from_secs(8);

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Prepare {
    pub protocol: u8,
    pub sessions: Vec<(u64, u8, Style)>,
    pub layout: Vec<u8>,
}

pub fn handoff_state() -> Option<Vec<u8>> {
    LINK.get()?.handoff.clone()
}
pub fn restore_ids() -> Vec<u64> {
    link().restore.lock().unwrap().iter().map(|r| r.0).collect()
}
pub fn switching() -> bool {
    LINK.get()
        .is_some_and(|l| l.switching.load(Ordering::Acquire))
}
pub fn switch_failed() -> bool {
    LINK.get()
        .is_some_and(|l| l.failed.swap(false, Ordering::AcqRel))
}
pub fn reopen(state: Vec<u8>) {
    let _ = request_switch(None, state);
}
pub fn request_switch(version: Option<String>, state: Vec<u8>) -> bool {
    if state.is_empty() || state.len() > MAX_LAYOUT {
        return false;
    }
    let Ok(data) = serde_json::to_vec(&(version, state)) else {
        return false;
    };
    let l = link();
    if !l.accepted.load(Ordering::Acquire) || l.switching.swap(true, Ordering::AcqRel) {
        return false;
    }
    if l.send.send(frame(SWITCH, 0, data)).is_err() {
        l.switching.store(false, Ordering::Release);
        return false;
    }
    true
}
pub fn view_ready() {
    let l = link();
    if l.handoff.is_none() {
        return;
    }
    if !l.restore.lock().unwrap().is_empty()
        || l.send.send(frame(READY, 0, vec![PROTOCOL])).is_err()
    {
        std::process::exit(2)
    }
    let start = Instant::now();
    while !l.accepted.load(Ordering::Acquire) {
        if start.elapsed() > TIMEOUT {
            std::process::exit(2)
        }
        thread::sleep(Duration::from_millis(2));
    }
    if l.send.send(frame(ONLINE, 0, vec![PROTOCOL])).is_err() {
        std::process::exit(2)
    }
}

pub(super) struct Paths {
    original: PathBuf,
    pub current: PathBuf,
    previous: Option<PathBuf>,
}
impl Paths {
    pub fn new() -> io::Result<Self> {
        let current = std::env::current_exe()?.canonicalize()?;
        Ok(Self {
            original: current.clone(),
            current,
            previous: None,
        })
    }
    fn target(&self, name: Option<&str>) -> io::Result<PathBuf> {
        let Some(name) = name else {
            return Ok(self.current.clone());
        };
        if name.is_empty() {
            return self.previous.clone().ok_or_else(invalid);
        }
        if !crate::commands::valid_version(name) {
            return Err(invalid());
        }
        let home = self.original.parent().ok_or_else(invalid)?;
        let file = home.join("versions").join(name).join("luma-terminal.exe");
        if !file.is_file() || file.canonicalize()? != file {
            return Err(invalid());
        }
        Ok(file)
    }
    pub fn fallback(&mut self) -> bool {
        if self.current == self.original {
            return false;
        }
        self.current.clone_from(&self.original);
        self.previous = None;
        true
    }
}

pub(super) struct View {
    child: Child,
    pub pipe: ChildStdin,
    pub rx: Receiver<Frame>,
}
impl View {
    pub fn launch(path: &Path, hello: Frame) -> io::Result<Self> {
        Self::launch_at(path, hello, None, 0)
    }

    pub fn launch_at(
        path: &Path,
        hello: Frame,
        pos: Option<(i32, i32)>,
        view_id: usize,
    ) -> io::Result<Self> {
        let mut command = Command::new(path);
        command.arg("--luma-view");
        if let Some((x, y)) = pos {
            command.args(["--pos", &format!("{x},{y}")]);
        }
        if view_id > 0 {
            let base = (view_id as u64).saturating_mul(100_000).saturating_add(1);
            command.env("LUMA_VIEW_ID_BASE", base.to_string());
        }
        crate::delegation::view_command(&mut command);
        let mut child = command
            .env("LUMA_WINDOW_ID", std::process::id().to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let result = (|| {
            let mut pipe = child.stdin.take().ok_or_else(invalid)?;
            let mut input = child.stdout.take().ok_or_else(invalid)?;
            let (tx, rx) = mpsc::sync_channel(512);
            thread::Builder::new()
                .name("luma-host-read".into())
                .spawn(move || {
                    while let Ok(f) = Frame::read(&mut input) {
                        if tx.send(f).is_err() {
                            break;
                        }
                        wake();
                    }
                    drop(tx);
                    wake();
                })?;
            if hello.kind == PREPARE {
                let (sent, done) = mpsc::sync_channel(1);
                thread::Builder::new()
                    .name("luma-view-init".into())
                    .spawn(move || {
                        let result = hello.write(&mut pipe).map(|_| pipe);
                        let _ = sent.send(result);
                    })?;
                pipe = done
                    .recv_timeout(TIMEOUT)
                    .map_err(|_| io::ErrorKind::TimedOut)??;
            } else {
                hello.write(&mut pipe)?;
            }
            Ok::<_, io::Error>((pipe, rx))
        })();
        match result {
            Ok((pipe, rx)) => {
                tracing::debug!(pid = child.id(), "终端前端启动");
                Ok(Self { child, pipe, rx })
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(error)
            }
        }
    }
    pub fn wait(self) -> io::Result<ExitStatus> {
        let Self {
            mut child,
            pipe,
            rx,
        } = self;
        drop(pipe);
        drop(rx);
        child.wait()
    }
    fn receive(&self, start: Instant) -> io::Result<Frame> {
        self.rx
            .recv_timeout(TIMEOUT.saturating_sub(start.elapsed()))
            .map_err(|_| io::ErrorKind::TimedOut.into())
    }
    // 提交前只核对新界面请求的会话，不准新开或关闭窗格。
    fn prepare(&mut self, all: &All) -> io::Result<BTreeMap<u64, Size>> {
        let start = Instant::now();
        let mut sizes = BTreeMap::new();
        loop {
            let f = self.receive(start)?;
            match f.kind {
                ATTACH if f.data.len() >= 5 => {
                    let s = all.get(&f.id).ok_or_else(invalid)?;
                    if shell_code(s.shell) != f.data[4]
                        || sizes.insert(f.id, grid(&f.data[..4])?).is_some()
                    {
                        return Err(invalid());
                    }
                }
                SIZE if sizes.contains_key(&f.id) => {
                    sizes.insert(f.id, grid(&f.data)?);
                }
                STYLE if sizes.contains_key(&f.id) => {}
                READY if f.id == 0 && f.data == [PROTOCOL] && sizes.len() == all.len() => break,
                _ => return Err(invalid()),
            }
        }
        // 候选界面在读回放时卡住也须退回原界面。
        let child = &mut self.child;
        let pipe = &mut self.pipe;
        thread::scope(|scope| -> io::Result<()> {
            let (tx, rx) = mpsc::sync_channel(1);
            thread::Builder::new()
                .name("luma-handoff-timeout".into())
                .spawn_scoped(scope, move || {
                    if matches!(
                        rx.recv_timeout(TIMEOUT.saturating_sub(start.elapsed())),
                        Err(mpsc::RecvTimeoutError::Timeout)
                    ) {
                        let _ = child.kill();
                    }
                })?;
            // 每路回放最多十六帧，留在新界面输入队列中等待接管。
            for (&id, s) in all {
                let pid = s.pid.ok_or_else(invalid)?;
                frame(START, id, pid.to_le_bytes().into()).write(pipe)?;
                frame(OVERWRITE, id, vec![u8::from(s.overwrite)]).write(pipe)?;
                frame(REPLAY, id, vec![]).write(pipe)?;
                let bytes: Vec<_> = s.history.chunks.iter().flatten().copied().collect();
                for part in bytes.chunks(32768) {
                    frame(REPLAY, id, part.to_vec()).write(pipe)?;
                }
            }
            frame(ACTIVATE, 0, vec![]).write(pipe)?;
            let _ = tx.send(());
            Ok(())
        })?;
        let reply = self.receive(start)?;
        if reply.kind != ONLINE
            || reply.id != 0
            || reply.data != [PROTOCOL]
            || self.child.try_wait()?.is_some()
        {
            return Err(invalid());
        }
        Ok(sizes)
    }
}

pub(super) fn exchange(
    all: &mut All,
    _cwd: &Path,
    view: &mut View,
    paths: &mut Paths,
    data: Vec<u8>,
) -> io::Result<()> {
    let (version, layout): (Option<String>, Vec<u8>) =
        serde_json::from_slice(&data).map_err(|_| invalid())?;
    if layout.is_empty()
        || layout.len() > MAX_LAYOUT
        || all.is_empty()
        || all.values().any(|s| !s.attached || s.pid.is_none())
    {
        return Err(invalid());
    }
    let path = paths.target(version.as_deref())?;
    let packet = Prepare {
        protocol: PROTOCOL,
        layout,
        sessions: all
            .iter()
            .map(|(&id, s)| (id, shell_code(s.shell), s.style.clone()))
            .collect(),
    };
    let hello = frame(
        PREPARE,
        0,
        serde_json::to_vec(&packet).map_err(|_| invalid())?,
    );
    let mut next = View::launch(&path, hello)?;
    let sizes = match next.prepare(all) {
        Ok(sizes) => sizes,
        Err(err) => {
            let _ = next.child.kill();
            let _ = next.wait();
            return Err(err);
        }
    };
    for (id, size) in sizes {
        if let Some(s) = all.get_mut(&id) {
            s.credit = WINDOW;
            s.pty.resize(size);
        }
    }
    if paths.current != path {
        paths.previous = Some(std::mem::replace(&mut paths.current, path));
    }
    let mut old = std::mem::replace(view, next);
    tracing::debug!(
        pid = view.child.id(),
        sessions = all.len(),
        "view_switch_committed"
    );
    let _ = frame(RETIRE, 0, vec![]).write(&mut old.pipe);
    let _ = thread::Builder::new()
        .name("luma-view-retire".into())
        .spawn(move || {
            let _ = old.wait();
        });
    Ok(())
}
