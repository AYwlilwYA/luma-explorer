use crate::session::{Event, Session, Shell};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

pub type Point = (u16, u16);
pub type Selection = (Point, Point);

pub(crate) const MAX_TITLE: usize = 64;

pub(crate) fn title_char(c: char) -> bool {
    !c.is_control()
        && !matches!(c, '\u{061c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

#[derive(Default)]
pub struct Responses {
    title: String,
    pub cwd: Option<String>,
    pub bytes: Vec<u8>,
    pub focus_events: bool,
    sync: Option<std::time::Instant>,
}

impl Responses {
    // 按字符截断标题，复用每个解析器自己的缓冲区。
    fn update_title(&mut self, parts: &[&[u8]]) {
        self.title.clear();
        let mut left = MAX_TITLE;
        'title: for (i, bytes) in parts.iter().enumerate() {
            if i > 0 {
                self.title.push(';');
                left -= 1;
                if left == 0 {
                    break;
                }
            }
            for chunk in bytes.utf8_chunks() {
                let invalid = (!chunk.invalid().is_empty()).then_some(char::REPLACEMENT_CHARACTER);
                for c in chunk.valid().chars().chain(invalid) {
                    if !title_char(c) || (self.title.is_empty() && c.is_whitespace()) {
                        continue;
                    }
                    self.title.push(c);
                    left -= 1;
                    if left == 0 {
                        break 'title;
                    }
                }
            }
        }
        self.title.truncate(self.title.trim_end().len());
    }

    fn answer(&mut self, text: &[u8]) {
        if self.bytes.len() + text.len() <= 2048 {
            self.bytes.extend_from_slice(text);
        }
    }

    fn sync_pending(&mut self) -> bool {
        if self
            .sync
            .is_some_and(|t| t.elapsed() >= std::time::Duration::from_millis(120))
        {
            self.sync = None;
        }
        self.sync.is_some()
    }
}

impl vt100::Callbacks for Responses {
    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        self.update_title(&[title]);
    }

    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        i1: Option<u8>,
        i2: Option<u8>,
        p: &[&[u16]],
        cmd: char,
    ) {
        let arg = p.first().and_then(|v| v.first()).copied().unwrap_or(0);
        match (i1, i2, cmd, arg) {
            (None | Some(b'?'), None, 'n', 6) => {
                let (y, x) = screen.cursor_position();
                let prefix = if i1.is_some() { "?" } else { "" };
                self.answer(
                    format!("\x1b[{prefix}{};{}R", y + 1, x.min(screen.size().1 - 1) + 1)
                        .as_bytes(),
                );
            }
            (None, None, 'n', 5) => self.answer(b"\x1b[0n"),
            (None, None, 'c', 0) => self.answer(b"\x1b[?1;2c"),
            (Some(b'>'), None, 'c', 0) => self.answer(b"\x1b[>0;1;0c"),
            (Some(b'>'), None, 'q', 0) => {
                self.answer(concat!("\x1bP>|Luma ", env!("CARGO_PKG_VERSION"), "\x1b\\").as_bytes())
            }
            (None, None, 't', 18) => {
                let (rows, cols) = screen.size();
                self.answer(format!("\x1b[8;{rows};{cols}t").as_bytes());
            }
            (Some(b'?'), None, 'h' | 'l', _) => {
                for param in p {
                    match *param {
                        [1004] => self.focus_events = cmd == 'h',
                        [2026] => self.sync = (cmd == 'h').then(std::time::Instant::now),
                        _ => {}
                    }
                }
            }
            (Some(b'?'), Some(b'$'), 'p', mode) => {
                let state = match mode {
                    25 => Some(!screen.hide_cursor()),
                    1004 => Some(self.focus_events),
                    1049 => Some(screen.alternate_screen()),
                    2004 => Some(screen.bracketed_paste()),
                    2026 => Some(self.sync_pending()),
                    _ => None,
                };
                let reply = match state {
                    Some(true) => 1,
                    Some(false) => 2,
                    None => 0,
                };
                self.answer(format!("\x1b[?{mode};{reply}$y").as_bytes());
            }
            _ => {}
        }
    }

    fn unhandled_osc(&mut self, _: &mut vt100::Screen, params: &[&[u8]]) {
        if let [b"9", b"9", parts @ ..] = params {
            let bytes=parts.join(&b';');
            if let Ok(path)=std::str::from_utf8(&bytes){
                let path=path.trim_matches('"');
                if !path.is_empty() && path.len()<=4096 && path.chars().all(|c|!c.is_control()){
                    self.cwd=Some(path.to_owned());
                }
            }
            return;
        }
        // 还原标题正文中被解析器拆开的分号。
        if let [b"0" | b"2", parts @ ..] = params {
            self.update_title(parts);
            return;
        }
        let style = crate::palette::active();
        let scheme = style.scheme;
        let mut reply = |query: &str, rgb: luma_ui::Rgba| {
            let ch = |v: f32| (v * 255.).round() as u16 * 257;
            self.answer(
                format!(
                    "\x1b]{query};rgb:{:04x}/{:04x}/{:04x}\x1b\\",
                    ch(rgb.r),
                    ch(rgb.g),
                    ch(rgb.b)
                )
                .as_bytes(),
            );
        };
        match params {
            [b"10", b"?"] => reply("10", scheme.ink),
            [b"11", b"?"] => reply("11", scheme.back),
            [b"12", b"?"] => reply("12", scheme.cursor),
            [b"17", b"?"] => reply("17", scheme.selection),
            [b"19", b"?"] => reply("19", style.selection_ink),
            [b"4", pairs @ ..] if pairs.len().is_multiple_of(2) => {
                for pair in pairs.chunks_exact(2) {
                    if pair[1] == b"?"
                        && let Some(i) = std::str::from_utf8(pair[0])
                            .ok()
                            .and_then(|n| n.parse::<u8>().ok())
                    {
                        reply(
                            &format!("4;{i}"),
                            scheme.color(vt100::Color::Idx(i), scheme.ink),
                        );
                    }
                }
            }
            _ => {}
        }
    }
}

#[derive(Clone, Copy)]
pub enum Pointer {
    Down,
    Up,
    Drag,
    Move,
    Wheel(bool),
}

pub fn local_selection(screen:&vt100::Screen,shift:bool)->bool {
    shift || screen.scrollback()!=0 ||
        (!screen.alternate_screen() && screen.mouse_protocol_mode()==vt100::MouseProtocolMode::None)
}

// 编码应用显式启用的鼠标协议。
pub fn mouse_bytes(
    screen: &vt100::Screen,
    event: Pointer,
    (row, col): Point,
    modifiers: u8,
) -> Option<Vec<u8>> {
    use vt100::{MouseProtocolEncoding as Enc, MouseProtocolMode as Mode};
    let mode = screen.mouse_protocol_mode();
    if mode == Mode::None || screen.scrollback() != 0 {
        return None;
    }
    let code: u8 = match event {
        Pointer::Down => 0,
        Pointer::Up if mode != Mode::Press => 0,
        Pointer::Drag if matches!(mode, Mode::ButtonMotion | Mode::AnyMotion) => 32,
        Pointer::Move if mode == Mode::AnyMotion => 35,
        Pointer::Wheel(up) if mode != Mode::Press => {
            if up {
                64
            } else {
                65
            }
        }
        _ => return None,
    };
    let release = matches!(event, Pointer::Up);
    let code = code | modifiers;
    let (x, y) = (col + 1, row + 1);
    Some(match screen.mouse_protocol_encoding() {
        Enc::Sgr => {
            let suffix = if release { 'm' } else { 'M' };
            format!("\x1b[<{code};{x};{y}{suffix}").into_bytes()
        }
        encoding => {
            let mut bytes = b"\x1b[M".to_vec();
            bytes.push(32 + if release { 3 | modifiers } else { code });
            for pos in [x, y] {
                if encoding == Enc::Utf8 {
                    let mut buf = [0; 4];
                    bytes.extend_from_slice(
                        char::from_u32(32 + u32::from(pos))?
                            .encode_utf8(&mut buf)
                            .as_bytes(),
                    );
                } else {
                    bytes.push(u8::try_from(32 + pos).ok()?);
                }
            }
            bytes
        }
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum WheelTarget {
    #[default]
    History,
    Mouse,
    Cursor,
}

#[derive(Default)]
struct Wheel {
    target: WheelTarget,
    remainder: i32,
}

#[derive(Debug, PartialEq, Eq)]
enum WheelAction {
    Ignore,
    Scroll(i32),
    Send(Vec<u8>),
}

impl Wheel {
    fn route(
        &mut self,
        screen: &vt100::Screen,
        delta: i32,
        at: Point,
        local_only: bool,
        modifiers: u8,
    ) -> WheelAction {
        use vt100::MouseProtocolMode as Mode;
        let target = if !local_only
            && screen.scrollback() == 0
            && !matches!(screen.mouse_protocol_mode(), Mode::None | Mode::Press)
        {
            WheelTarget::Mouse
        } else if screen.alternate_screen() {
            if local_only {
                self.remainder = 0;
                return WheelAction::Ignore;
            }
            WheelTarget::Cursor
        } else {
            WheelTarget::History
        };
        if self.target != target {
            self.target = target;
            self.remainder = 0;
        }
        // 一格滚轮为 120，鼠标协议每格上报一次，历史与方向键每格三行。
        let unit = if target == WheelTarget::Mouse { 120 } else { 40 };
        let total = self.remainder + delta;
        let steps = total / unit;
        self.remainder = total % unit;
        let steps = if target == WheelTarget::Cursor { steps.clamp(-24, 24) } else { steps };
        tracing::debug!(?target, delta, steps, "terminal_wheel");
        if steps == 0 {
            return WheelAction::Ignore;
        }
        let bytes = match target {
            WheelTarget::History => return WheelAction::Scroll(steps),
            WheelTarget::Mouse => mouse_bytes(screen, Pointer::Wheel(steps > 0), at, modifiers),
            WheelTarget::Cursor => key_bytes(
                if steps > 0 { 0x26 } else { 0x28 },
                screen.application_cursor(), false, false, false,
            ),
        };
        let Some(bytes) = bytes else { return WheelAction::Ignore };
        WheelAction::Send(bytes.repeat(steps.unsigned_abs() as usize))
    }
}

static LIVE_GRIDS: AtomicUsize = AtomicUsize::new(0);
struct HistoryLease;

// 保留窄窗放大后的列宽余量，避免按最窄分屏分配过多历史行。
fn history_rows(columns: u16, live: usize, requested: Option<usize>) -> usize {
    if let Some(rows @ 128..=6000) = requested {
        return rows;
    }
    let bytes = match live {
        0..=3 => 8 << 20,
        4..=7 => 4 << 20,
        _ => 2 << 20,
    };
    let estimated_row = usize::from(columns.max(128)) * size_of::<vt100::Cell>() + 64;
    (bytes / estimated_row).clamp(128, 6000)
}

impl HistoryLease {
    fn acquire(columns: u16) -> (Self, usize) {
        let live = LIVE_GRIDS.fetch_add(1, Ordering::Relaxed);
        let requested = std::env::var("LUMA_TERMINAL_HISTORY")
            .ok()
            .and_then(|v| v.parse().ok())
            .filter(|v| (128..=6000).contains(v))
            .or_else(crate::prefs::history);
        let rows = history_rows(columns, live, requested);
        tracing::debug!(columns, live, rows, "终端历史行预算");
        (Self, rows)
    }
}

impl Drop for HistoryLease {
    fn drop(&mut self) {
        LIVE_GRIDS.fetch_sub(1, Ordering::Relaxed);
    }
}

struct Pending {
    data: Vec<u8>,
    offset: usize,
    replay: bool,
}

#[derive(Default)]
struct Stream {
    pending: Option<Pending>,
    cursor_ready: bool,
}

#[derive(Default)]
struct Batch {
    overwrite: Option<bool>,
    consumed: u8,
    started: Option<u32>,
    activity: bool,
    ended: Option<Result<u32, &'static str>>,
}

impl Stream {
    // 先排空上次未读完的包，再接收新数据和退出事件。
    fn drain(
        &mut self,
        parser: &mut vt100::Parser<Responses>,
        events: &Receiver<Event>,
        budget: Duration,
        mut write: impl FnMut(Vec<u8>),
    ) -> Batch {
        let start = Instant::now();
        let mut batch = Batch::default();
        let columns = usize::from(parser.screen().size().1);
        let chunk = (128 * 1024 / columns.max(128)).max(128);
        for step in 0..128 {
            if step > 0 && start.elapsed() >= budget {
                break;
            }
            if self.pending.is_none() {
                let event = match events.try_recv() {
                    Ok(event) => event,
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => Event::Error("会话连接已关闭"),
                };
                let (data, replay) = match event {
                    Event::Overwrite(enabled) => {
                        batch.overwrite = Some(enabled);
                        continue;
                    }
                    Event::Started(pid) => {
                        batch.started = Some(pid);
                        continue;
                    }
                    Event::Resized(..) | Event::Flushed(_) => continue,
                    Event::Exit(code) => {
                        batch.ended = Some(Ok(code));
                        break;
                    }
                    Event::Error(message) => {
                        batch.ended = Some(Err(message));
                        break;
                    }
                    Event::Output(bytes) => {
                        batch.consumed += 1;
                        (bytes, false)
                    }
                    Event::Replay(bytes) => (bytes, true),
                };
                self.pending = Some(Pending {
                    data,
                    offset: 0,
                    replay,
                });
            }
            let pending = self.pending.as_mut().unwrap();
            let end = (pending.offset + chunk).min(pending.data.len());
            parser.process(&pending.data[pending.offset..end]);
            pending.offset = end;
            batch.activity = true;
            if pending.replay {
                // 恢复屏幕只重建状态，禁止把历史查询的应答发送到现有命令行。
                self.cursor_ready = true;
                parser.callbacks_mut().bytes.clear();
                parser.screen_mut().set_scrollback(0);
            } else if !parser.callbacks().bytes.is_empty() {
                let mut reply = std::mem::take(&mut parser.callbacks_mut().bytes);
                if !self.cursor_ready && reply.starts_with(b"\x1b[1;1R") {
                    reply.drain(..6);
                    self.cursor_ready = true;
                }
                if !reply.is_empty() {
                    write(reply);
                }
            }
            if end == pending.data.len() {
                self.pending = None;
            }
        }
        if batch.activity && start.elapsed() > Duration::from_millis(5) {
            tracing::debug!(
                elapsed_us = start.elapsed().as_micros() as u64,
                columns,
                "终端解析耗时"
            );
        }
        batch
    }
}

pub struct Terminal {
    wheel: Wheel,
    pub overwrite: bool,
    pub shell: Shell,
    pub status: String,
    pub session: Option<Session>,
    pub parser: vt100::Parser<Responses>,
    pub selection: Option<Selection>,
    pub offset_max: usize,
    pub started: bool,
    pub activity: bool,
    pub problem: bool,
    stream: Stream,
    _history: HistoryLease,
    deferred: bool,
}

impl Terminal {
    pub fn wheel(&mut self, delta: i32, at: Point, local_only: bool, mods: u8) -> Option<Vec<u8>> {
        match self.wheel.route(self.parser.screen(), delta, at, local_only, mods) {
            WheelAction::Ignore => None,
            WheelAction::Scroll(lines) => {
                self.scroll(lines);
                None
            }
            WheelAction::Send(bytes) => Some(bytes),
        }
    }

    pub fn display_title(&self) -> &str {
        let title = &self.parser.callbacks().title;
        if title.is_empty() {
            self.shell.title()
        } else {
            title
        }
    }

    pub fn attach_bridge(id: u64, shell: Shell, cwd: &Path, grid: Point) -> Option<Self> {
        let session = Session::attach_bridge(id, shell, cwd.to_owned(), grid).ok()?;
        let (history, rows) = HistoryLease::acquire(grid.1);
        Some(Self {
            wheel: Wheel::default(),
            shell,
            session: Some(session),
            overwrite: false,
            status: "正在恢复会话".into(),
            parser: vt100::Parser::new_with_callbacks(grid.0, grid.1, rows, Responses::default()),
            selection: None,
            offset_max: 0,
            started: false,
            activity: false,
            problem: false,
            stream: Stream::default(),
            _history: history,
            deferred: false,
        })
    }

    pub fn open(shell: Shell, cwd: &Path, grid: Point) -> Self {
        let session = Session::spawn(shell, cwd.to_owned(), grid, false).ok();
        let ok = session.is_some();
        let (history, rows) = HistoryLease::acquire(grid.1);
        Self {
            wheel: Wheel::default(),
            shell,
            session,
            overwrite: false,
            status: if ok {
                "正在启动"
            } else {
                "无法启动会话"
            }
            .into(),
            parser: vt100::Parser::new_with_callbacks(grid.0, grid.1, rows, Responses::default()),
            selection: None,
            offset_max: 0,
            started: false,
            activity: false,
            problem: !ok,
            stream: Stream::default(),
            _history: history,
            deferred: false,
        }
    }

    pub fn poll_for(&mut self, budget: Duration) -> bool {
        let Some(pty) = self.session.as_ref() else {
            return false;
        };
        let was_local=local_selection(self.parser.screen(),false);
        let batch = self
            .stream
            .drain(&mut self.parser, &pty.events, budget, |reply| {
                if !pty.write(reply) {
                    tracing::debug!("终端查询应答未入队");
                }
            });
        if was_local != local_selection(self.parser.screen(),false) {
            self.selection=None;
        }
        if batch.consumed > 0 {
            pty.consumed(batch.consumed);
        }
        if let Some(enabled) = batch.overwrite {
            self.overwrite = enabled;
            tracing::debug!(enabled, "overwrite_mode");
        }
        let dirty = batch.overwrite.is_some()
            || batch.activity
            || batch.started.is_some()
            || batch.ended.is_some();
        if let Some(pid) = batch.started {
            self.status = format!("PID {pid}");
            self.started = true;
        }
        if let Some(ended) = batch.ended {
            self.session = None;
            self.problem = ended != Ok(0);
            self.status = match ended {
                Ok(code) => format!("退出码 {code}  ·  按 Enter 重新启动"),
                Err(message) => format!("{message}  ·  按 Enter 重试"),
            };
        }
        if batch.activity {
            self.activity = true;
            self.refresh_history();
        }
        // 同步更新块结束后统一显示，超时自动恢复刷新。
        if self.session.is_some() && self.parser.callbacks_mut().sync_pending() {
            self.deferred |= dirty;
            return false;
        }
        dirty | std::mem::take(&mut self.deferred)
    }

    pub fn focus(&self, focused: bool) {
        if self.parser.callbacks().focus_events
            && let Some(s) = &self.session
        {
            let _ = s.write(if focused { b"\x1b[I" } else { b"\x1b[O" }.to_vec());
        }
    }

    fn refresh_history(&mut self) {
        let screen = self.parser.screen_mut();
        let offset = screen.scrollback();
        screen.set_scrollback(usize::MAX);
        self.offset_max = screen.scrollback();
        screen.set_scrollback(offset);
    }
    pub fn resize(&mut self, grid: Point) {
        if grid != self.parser.screen().size() {
            self.selection = None;
            self.parser.screen_mut().set_size(grid.0, grid.1);
            self.refresh_history();
            if let Some(s) = &self.session {
                s.resize(grid);
            }
        }
    }

    pub fn scroll(&mut self, delta: i32) {
        let s = self.parser.screen_mut();
        let next = s.scrollback().saturating_add_signed(delta as isize);
        s.set_scrollback(next);
        self.selection = None;
    }

    pub fn local_editing(&self) -> bool {
        let s = self.parser.screen();
        !s.alternate_screen()
            && !s.application_cursor()
            && s.mouse_protocol_mode() == vt100::MouseProtocolMode::None
    }
    pub fn input(&mut self, kind: crate::session::Input, data: &[u8]) -> bool {
        self.selection = None;
        self.parser.screen_mut().set_scrollback(0);
        self.session
            .as_ref()
            .is_some_and(|s| s.input(kind, data.to_vec()))
    }

    pub fn selected(&self) -> String {
        let Some((a, b)) = self.selection else {
            return String::new();
        };
        let s = self.parser.screen();
        let ((r1, mut c1), (r2, mut c2)) = (a.min(b), a.max(b));
        if s.cell(r1, c1)
            .is_some_and(vt100::Cell::is_wide_continuation)
        {
            c1 = c1.saturating_sub(1);
        }
        if s.cell(r2, c2).is_some_and(vt100::Cell::is_wide) {
            c2 += 1;
        }
        s.contents_between(r1, c1, r2, (c2 + 1).min(s.size().1))
    }
}

pub fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let clean: String = text
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect();
    if bracketed {
        format!("\x1b[200~{clean}\x1b[201~").into_bytes()
    } else {
        clean.replace('\n', "\r").into_bytes()
    }
}

pub fn key_bytes(vk: u32, app: bool, shift: bool, ctrl: bool, alt: bool) -> Option<Vec<u8>> {
    let modifier = 1 + shift as u8 + 2 * alt as u8 + 4 * ctrl as u8;
    let result = match vk {
        0x25..=0x28 | 0x23 | 0x24 | 0x70..=0x73 => {
            let suffix = match vk {
                0x25 => 'D',
                0x26 => 'A',
                0x27 => 'C',
                0x28 => 'B',
                0x23 => 'F',
                0x24 => 'H',
                _ => char::from(b'P' + (vk - 0x70) as u8),
            };
            if modifier != 1 {
                format!("\x1b[1;{modifier}{suffix}")
            } else if app || vk >= 0x70 {
                format!("\x1bO{suffix}")
            } else {
                format!("\x1b[{suffix}")
            }
        }
        0x21 | 0x22 | 0x2d | 0x2e | 0x74..=0x7b => {
            let code = match vk {
                0x21 => 5,
                0x22 => 6,
                0x2d => 2,
                0x2e => 3,
                _ => [15, 17, 18, 19, 20, 21, 23, 24][(vk - 0x74) as usize],
            };
            if modifier == 1 {
                format!("\x1b[{code}~")
            } else {
                format!("\x1b[{code};{modifier}~")
            }
        }
        0x08 => match (alt, ctrl, shift) {
            (true, true, _) => "\x1b\x08".to_string(),
            (true, false, _) => "\x1b\x7f".to_string(),
            (false, true, _) | (false, false, true) => "\x08".to_string(),
            (false, false, false) => "\x7f".to_string(),
        },
        13 if shift || alt => "\x1b\r".to_string(),
        0x20 if ctrl && !alt => "\x00".to_string(),
        9 if shift && !alt => "\x1b[Z".to_string(),
        _ => return None,
    };
    Some(result.into_bytes())
}

/// Encodes a translated character into PTY bytes, prefixing ESC (0x1B) when Alt/Meta is active.
pub fn char_input_bytes(text: &str, alt: bool) -> Vec<u8> {
    if alt {
        let mut out = Vec::with_capacity(1 + text.len());
        out.push(0x1b);
        out.extend_from_slice(text.as_bytes());
        out
    } else {
        text.as_bytes().to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_mouse_accumulates_remote_deltas_and_preserves_coalesced_ticks() {
        let mut p = vt100::Parser::new(18, 80, 4);
        p.process(b"\x1b[?1049h\x1b[?1002h\x1b[?1006h");
        let mut wheel = Wheel::default();
        let mut apply = |delta| wheel.route(p.screen(), delta, (4, 11), false, 0);
        for _ in 0..3 {
            assert_eq!(apply(30), WheelAction::Ignore);
        }
        assert_eq!(apply(30), WheelAction::Send(b"\x1b[<64;12;5M".to_vec()));
        assert_eq!(apply(-360), WheelAction::Send(b"\x1b[<65;12;5M".repeat(3)));
        assert_eq!(apply(-60), WheelAction::Ignore);
        assert_eq!(apply(60), WheelAction::Ignore);
        assert_eq!(apply(0), WheelAction::Ignore);
    }

    #[test]
    fn wheel_keeps_history_mouse_and_alternate_keys_separate() {
        let mut p = vt100::Parser::new(18, 80, 4);
        let mut wheel = Wheel::default();
        let at = (0, 0);
        assert_eq!(wheel.route(p.screen(), 20, at, false, 0), WheelAction::Ignore);
        assert_eq!(wheel.route(p.screen(), 20, at, false, 0), WheelAction::Scroll(1));
        assert_eq!(wheel.route(p.screen(), -240, at, false, 0), WheelAction::Scroll(-6));
        p.process(b"\x1b[?1000h\x1b[?1006h");
        assert_eq!(wheel.route(p.screen(), 90, at, false, 0), WheelAction::Ignore);
        assert_eq!(wheel.route(p.screen(), 120, at, true, 0), WheelAction::Scroll(3));
        assert_eq!(wheel.route(p.screen(), 30, at, false, 0), WheelAction::Ignore);
        p.process(b"\x1b[?1000l\x1b[?1049h\x1b[?1h");
        assert_eq!(wheel.route(p.screen(), 20, at, false, 0), WheelAction::Ignore);
        assert_eq!(wheel.route(p.screen(), -120, at, true, 0), WheelAction::Ignore);
        assert_eq!(wheel.route(p.screen(), -120, at, false, 0), WheelAction::Send(b"\x1bOB".repeat(3)));
        p.process(b"\x1b[?1l");
        assert_eq!(wheel.route(p.screen(), 240, at, false, 0), WheelAction::Send(b"\x1b[A".repeat(6)));
    }

    #[test]
    fn osc_titles_keep_utf8_and_semicolons_across_all_splits() {
        for cmd in ["0", "2"] {
            for end in ["\x07", "\x1b\\"] {
                for title in ["构建 🦀", "项目;测试;;已完成;"] {
                    let osc = format!("\x1b]{cmd};{title}{end}");
                    for cut in 0..=osc.len() {
                        let mut p =
                            vt100::Parser::new_with_callbacks(3, 40, 0, Responses::default());
                        let (a, b) = osc.as_bytes().split_at(cut);
                        p.process(a);
                        p.process(b);
                        assert_eq!(p.callbacks().title, title);
                        assert!(p.callbacks().bytes.is_empty());
                        assert!(p.screen().contents().trim().is_empty());
                    }
                }
            }
        }
    }

    #[test]
    fn osc_titles_are_bounded_and_local_to_each_parser() {
        let mut one = vt100::Parser::new_with_callbacks(3, 40, 0, Responses::default());
        let mut two = vt100::Parser::new_with_callbacks(3, 40, 0, Responses::default());
        for &c in "\x1b]2;  A\u{202e}中\u{2069}文\u{0085}  \x07".as_bytes() {
            one.process(&[c]);
        }
        assert_eq!(one.callbacks().title, "A中文");
        two.process(format!("\x1b]0;{}\x1b\\", "🦀".repeat(MAX_TITLE + 1)).as_bytes());
        assert_eq!(two.callbacks().title, "🦀".repeat(MAX_TITLE));
        one.process(b"\x1b]1;icon\x07\x1b]2;partial");
        assert_eq!(one.callbacks().title, "A中文");
        one.process(b"\x07");
        assert_eq!(one.callbacks().title, "partial");
        one.process(b"\x1b]2;\x1b\\");
        assert!(one.callbacks().title.is_empty());
        two.process(b"\x1b]0;   \x07");
        assert!(two.callbacks().title.is_empty());
        two.process(b"\x1b]2;A\xffB\x07");
        assert_eq!(two.callbacks().title, "A\u{fffd}B");
    }

    #[test]
    fn partial_batches_preserve_utf8_ansi_and_exit_order() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut stream = Stream::default();
        let mut parser = vt100::Parser::new_with_callbacks(7, 128, 12, Responses::default());
        let mut output = vec![b'x'; 1023];
        output.extend_from_slice("中\x1b[38;2;1;2;3m好".as_bytes());
        output.resize(2046, b'x');
        output.extend_from_slice(b"\x1b[0m\r\n\x1b[6n");
        let mut reference = vt100::Parser::new_with_callbacks(7, 128, 12, Responses::default());
        reference.process(&output);
        tx.send(Event::Output(output)).unwrap();
        tx.send(Event::Exit(13)).unwrap();
        let mut replies = Vec::new();
        for step in 0..3 {
            let batch = stream.drain(&mut parser, &rx, Duration::ZERO, |v| replies.extend(v));
            assert!(batch.activity);
            assert_eq!(batch.consumed, u8::from(step == 0));
            assert!(batch.ended.is_none());
        }
        assert_eq!(
            reference.screen().state_formatted(),
            parser.screen().state_formatted()
        );
        assert_eq!(replies, reference.callbacks().bytes);
        assert_eq!(
            stream
                .drain(&mut parser, &rx, Duration::ZERO, |_| unreachable!())
                .ended,
            Some(Ok(13))
        );
    }

    #[test]
    fn replay_rebuilds_screen_without_replying_to_historical_queries() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut stream = Stream::default();
        let mut parser = vt100::Parser::new_with_callbacks(3, 80, 8, Responses::default());
        parser.process(b"one\r\ntwo\r\nthree\r\nfour");
        parser.screen_mut().set_scrollback(1);
        tx.send(Event::Replay(
            b"\x1b[2J\x1b[H\x1b[?1004h\x1b[6n\x1b]10;?".to_vec(),
        ))
        .unwrap();
        tx.send(Event::Replay(b"\x07\x1b[5n\x1b[?2004h".to_vec()))
            .unwrap();
        for _ in 0..2 {
            stream.drain(&mut parser, &rx, Duration::ZERO, |_| {
                panic!("回复了回放查询")
            });
        }
        assert!(parser.callbacks().bytes.is_empty());
        assert!(parser.callbacks().focus_events);
        assert!(parser.screen().bracketed_paste());
        assert_eq!(parser.screen().scrollback(), 0);
        tx.send(Event::Output(b"\x1b[6n".to_vec())).unwrap();
        let mut reply = Vec::new();
        stream.drain(&mut parser, &rx, Duration::ZERO, |v| reply.extend(v));
        assert_eq!(reply, b"\x1b[1;1R");
    }

    #[test]
    fn empty_replay_and_new_session_handle_cursor_handshake_differently() {
        for restored in [true, false] {
            let (tx, rx) = std::sync::mpsc::channel();
            let mut stream = Stream::default();
            let mut parser = vt100::Parser::new_with_callbacks(4, 80, 0, Responses::default());
            if restored {
                tx.send(Event::Replay(Vec::new())).unwrap();
            }
            tx.send(Event::Output(b"\x1b[6n\x1b[6n".to_vec())).unwrap();
            let mut reply = Vec::new();
            stream.drain(&mut parser, &rx, Duration::MAX, |v| reply.extend(v));
            assert_eq!(reply, b"\x1b[1;1R".repeat(if restored { 2 } else { 1 }));
        }
    }

    #[test]
    fn output_credit_ignores_replay_and_control_packets() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut stream = Stream::default();
        let mut parser = vt100::Parser::new_with_callbacks(4, 80, 0, Responses::default());
        for event in [
            Event::Started(42),
            Event::Replay(b"old ".to_vec()),
            Event::Output(b"new".to_vec()),
            Event::Resized(4, 80),
            Event::Flushed(10),
            Event::Replay(Vec::new()),
        ] {
            tx.send(event).unwrap();
        }
        let batch = stream.drain(&mut parser, &rx, Duration::MAX, |_| unreachable!());
        assert_eq!(batch.consumed, 1);
        assert_eq!(batch.started, Some(42));
        assert_eq!(parser.screen().contents(), "old new");
    }

    #[test]
    fn maximum_steps_yields_even_when_clock_budget_is_unlimited() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut stream = Stream::default();
        let mut parser = vt100::Parser::new_with_callbacks(4, 80, 0, Responses::default());
        for _ in 0..129 {
            tx.send(Event::Output(vec![b'a'])).unwrap();
        }
        drop(tx);
        let mut next = || stream.drain(&mut parser, &rx, Duration::MAX, |_| unreachable!());
        let first = next();
        assert_eq!(first.ended, None);
        assert_eq!(first.consumed, 128);
        let second = next();
        assert!(matches!(second.ended, Some(Err(_))));
        assert_eq!(second.consumed, 1);
        assert_eq!(parser.screen().contents(), "a".repeat(129));
    }

    #[test]
    fn burst_matches_uninterrupted_screen_history_and_responses() {
        use std::fmt::Write;
        let mut burst = String::new();
        for row in 0..5000 {
            write!(
                &mut burst,
                "\x1b[38;2;88;120;201m第 {row} 行\x1b[0m mixed text\r\n"
            )
            .unwrap();
            if row % 91 == 0 {
                burst.push_str("\x1b[6n");
            }
        }
        let new_parser = || {
            vt100::Parser::new_with_callbacks(
                36,
                120,
                history_rows(120, 0, None),
                Responses::default(),
            )
        };
        let mut reference = new_parser();
        reference.process(burst.as_bytes());
        let mut parser = new_parser();
        let (tx, rx) = std::sync::mpsc::channel();
        for bytes in burst.as_bytes().chunks(8192) {
            tx.send(Event::Output(bytes.to_vec())).unwrap();
        }
        tx.send(Event::Exit(0)).unwrap();
        let mut stream = Stream::default();
        let mut responses = vec![];
        let mut count = 0;
        let mut polls = 0;
        let mut longest = Duration::ZERO;
        loop {
            let start = Instant::now();
            let batch = stream.drain(&mut parser, &rx, Duration::from_micros(1100), |v| {
                responses.extend(v)
            });
            longest = longest.max(start.elapsed());
            count += usize::from(batch.consumed);
            polls += 1;
            if batch.ended.is_some() {
                assert_eq!(batch.ended, Some(Ok(0)));
                break;
            }
            assert!(batch.activity);
        }
        eprintln!(
            "burst={} packets={count} polls={polls} max_poll_us={}",
            burst.len(),
            longest.as_micros()
        );
        assert_eq!(count, burst.len().div_ceil(8192));
        assert_eq!(responses, reference.callbacks().bytes);
        for offset in [0, 1, 1024, usize::MAX] {
            parser.screen_mut().set_scrollback(offset);
            reference.screen_mut().set_scrollback(offset);
            assert_eq!(
                parser.screen().scrollback(),
                reference.screen().scrollback()
            );
            assert_eq!(
                parser.screen().state_formatted(),
                reference.screen().state_formatted()
            );
        }
    }

    #[test]
    fn scrollback_tracks_grid_pressure_and_respects_explicit_limit() {
        let base = history_rows(120, 0, None);
        assert_eq!(base, 2016);
        assert_eq!(base, history_rows(50, 1, None));
        assert!(base > history_rows(200, 0, None));
        assert_eq!(base / 2, history_rows(120, 4, None));
        assert_eq!(base / 4, history_rows(120, 8, None));
        assert_eq!(history_rows(120, 10, Some(6000)), 6000);
        assert_eq!(history_rows(120, 0, Some(6001)), base);
        assert_eq!(history_rows(120, 0, Some(0)), base);
        let mut parser = vt100::Parser::new(4, 120, base / 4);
        parser.process(&b"row\r\n".repeat(750));
        parser.screen_mut().set_scrollback(usize::MAX);
        assert_eq!(parser.screen().scrollback(), base / 4);
    }

    #[test]
    fn split_utf8_ansi_and_cursor_query() {
        let mut p = vt100::Parser::new_with_callbacks(4, 48, 4, Responses::default());
        for b in "\x1b[38;2;80;160;240m中文A\x1b[6n".as_bytes() {
            p.process(&[*b]);
        }
        let s = p.screen();
        assert!(s.cell(0, 0).unwrap().is_wide());
        assert!(s.cell(0, 1).unwrap().is_wide_continuation());
        assert_eq!(
            s.cell(0, 4).unwrap().fgcolor(),
            vt100::Color::Rgb(80, 160, 240)
        );
        assert_eq!(p.callbacks().bytes, b"\x1b[1;6R");
    }

    #[test]
    fn scroll_resize_and_paste() {
        let mut p = vt100::Parser::new(3, 20, 10);
        p.process(b"one\r\ntwo\r\nthree\r\nfour");
        p.screen_mut().set_scrollback(1);
        assert!(p.screen().contents().contains("one"));
        p.screen_mut().set_scrollback(0);
        p.screen_mut().set_size(6, 40);
        assert_eq!(p.screen().size(), (6, 40));
        assert_eq!(paste_bytes("A\r\nB", true), b"\x1b[200~A\nB\x1b[201~");
        assert_eq!(paste_bytes("A\x1b\nB", false), b"A\rB");
        assert_eq!(
            key_bytes(0x25, false, false, true, false).unwrap(),
            b"\x1b[1;5D"
        );
    }

    #[test]
    fn color_queries_are_bounded_and_follow_the_active_theme() {
        crate::palette::apply(crate::palette::SCHEMES.len() - 1, false);
        let mut p = vt100::Parser::new_with_callbacks(4, 48, 4, Responses::default());
        for b in b"\x1b]10;?\x07\x1b]11;?\x1b\\\x1b]4;196;?\x07\x1b]12;?\x07" {
            p.process(&[*b]);
        }
        assert_eq!(p.callbacks().bytes,b"\x1b]10;rgb:dfdf/e6e6/f3f3\x1b\\\x1b]11;rgb:0f0f/1313/1b1b\x1b\\\x1b]4;196;rgb:ffff/0000/0000\x1b\\\x1b]12;rgb:6969/e0e0/c2c2\x1b\\");
        p.callbacks_mut().bytes.clear();
        p.process(b"\x1b]4;260;?\x07\x1b]52;c;?\x07");
        assert!(p.callbacks().bytes.is_empty());
        p.process(&b"\x1b]11;?\x07".repeat(256));
        assert!(p.callbacks().bytes.len() <= 2048);
        crate::palette::apply(0, true);
    }

    #[test]
    fn queries_switch_without_resetting_the_screen() {
        let mut p = vt100::Parser::new_with_callbacks(4, 48, 4, Responses::default());
        crate::palette::apply(0, true);
        p.process(b"hello\x1b]4;1;?\x07\x1b]11;?\x07");
        assert_eq!(
            p.callbacks().bytes,
            b"\x1b]4;1;rgb:c5c5/0f0f/1f1f\x1b\\\x1b]11;rgb:0c0c/0c0c/0c0c\x1b\\"
        );
        p.callbacks_mut().bytes.clear();
        crate::palette::apply(2, true);
        p.process(b"\x1b]10;?\x07\x1b]11;?\x07\x1b]12;?\x07\x1b]4;1;?\x07");
        assert_eq!(p.callbacks().bytes,b"\x1b]10;rgb:3838/3a3a/4242\x1b\\\x1b]11;rgb:fafa/fafa/fafa\x1b\\\x1b]12;rgb:4f4f/5252/5d5d\x1b\\\x1b]4;1;rgb:e4e4/5656/4949\x1b\\");
        assert_eq!(p.screen().contents(), "hello");
        p.callbacks_mut().bytes.clear();
        p.process(b"\x1b]4;1;?;300;?;196;?\x07\x1b]17;?\x07\x1b]19;?\x07");
        assert_eq!(p.callbacks().bytes,b"\x1b]4;1;rgb:e4e4/5656/4949\x1b\\\x1b]4;196;rgb:ffff/0000/0000\x1b\\\x1b]17;rgb:3838/3a3a/4242\x1b\\\x1b]19;rgb:ffff/ffff/ffff\x1b\\");
        crate::palette::apply(0, true);
    }

    #[test]
    fn query_modes_and_synchronize_tui() {
        let mut p = vt100::Parser::new_with_callbacks(40, 120, 12, Responses::default());
        p.process(b"\x1b[?1004h\x1b[?2026h\x1b[?2026$p\x1b[18t\x1b[?6n");
        assert!(p.callbacks().focus_events);
        assert!(p.callbacks_mut().sync_pending());
        assert_eq!(
            p.callbacks().bytes,
            b"\x1b[?2026;1$y\x1b[8;40;120t\x1b[?1;1R"
        );
        p.process(b"\x1b[?1004l\x1b[?2026l");
        assert!(!p.callbacks().focus_events);
        assert!(!p.callbacks_mut().sync_pending());
        p.callbacks_mut().sync =
            Some(std::time::Instant::now() - std::time::Duration::from_millis(200));
        assert!(!p.callbacks_mut().sync_pending());
        p.process(b"\x1b[?1049h\x1b[?2004h");
        assert!(p.screen().alternate_screen() && p.screen().bracketed_paste());
        p.process(b"\x1b[?1049l\x1b[?2004l");
        assert!(!p.screen().alternate_screen() && !p.screen().bracketed_paste());
    }

    #[test]
    fn fullscreen_without_reporting_needs_shift_to_select(){
        let mut p=vt100::Parser::new(16,80,20);
        assert!(local_selection(p.screen(),false));
        p.process(b"\x1b[?1049h");
        assert!(!local_selection(p.screen(),false));
        assert!(local_selection(p.screen(),true));
        assert!(mouse_bytes(p.screen(),Pointer::Down,(2,4),0).is_none());
        p.process(b"\x1b[?1002;1006h");
        assert!(!local_selection(p.screen(),false));
        assert!(mouse_bytes(p.screen(),Pointer::Down,(2,4),0).is_some());
        p.process(b"\x1b[?1049l");
        assert!(!local_selection(p.screen(),false));
        p.process(b"\x1b[?1002;1006l");
        assert!(local_selection(p.screen(),false));
    }
    #[test]
    fn tui_mouse_protocol_and_shortcuts() {
        let mut p = vt100::Parser::new(18, 80, 4);
        let at = (4, 11);
        assert!(mouse_bytes(p.screen(), Pointer::Down, at, 0).is_none());
        p.process(b"\x1b[?1002h\x1b[?1006h");
        for (action, expected) in [
            (Pointer::Down, "\x1b[<0;12;5M"),
            (Pointer::Drag, "\x1b[<32;12;5M"),
            (Pointer::Up, "\x1b[<0;12;5m"),
            (Pointer::Wheel(false), "\x1b[<65;12;5M"),
        ] {
            assert_eq!(
                mouse_bytes(p.screen(), action, at, 0).unwrap(),
                expected.as_bytes()
            );
        }
        assert!(mouse_bytes(p.screen(), Pointer::Move, at, 0).is_none());
        p.process(b"\x1b[?1002l\x1b[?1006l");
        assert!(mouse_bytes(p.screen(), Pointer::Down, at, 0).is_none());
        assert_eq!(key_bytes(13, false, true, false, false).unwrap(), b"\x1b\r");
        assert_eq!(key_bytes(9, false, true, false, false).unwrap(), b"\x1b[Z");
        assert_eq!(
            key_bytes(0x26, true, false, false, false).unwrap(),
            b"\x1bOA"
        );
    }

    #[test]
    fn r266_standard_xterm_key_and_alt_char_translations() {
        // Backspace family (xterm / Windows Terminal)
        assert_eq!(key_bytes(0x08, false, false, false, false), Some(vec![0x7f]));
        assert_eq!(key_bytes(0x08, false, false, true, false), Some(vec![0x08]));
        assert_eq!(key_bytes(0x08, false, true, false, false), Some(vec![0x08]));
        assert_eq!(key_bytes(0x08, false, false, false, true), Some(vec![0x1b, 0x7f]));
        assert_eq!(key_bytes(0x08, false, false, true, true), Some(vec![0x1b, 0x08]));

        // Enter / Space / Tab / Delete / Alt+Arrow
        assert_eq!(key_bytes(0x0d, false, false, false, true), Some(vec![0x1b, 0x0d]));
        assert_eq!(key_bytes(0x0d, false, true, false, false), Some(vec![0x1b, 0x0d]));
        assert_eq!(key_bytes(0x20, false, false, true, false), Some(vec![0x00]));
        assert_eq!(key_bytes(0x09, false, true, false, false), Some(vec![0x1b, 0x5b, 0x5a]));
        assert_eq!(key_bytes(0x2e, false, false, false, false), Some(b"\x1b[3~".to_vec()));
        assert_eq!(key_bytes(0x27, false, false, false, true), Some(b"\x1b[1;3C".to_vec()));

        // Alt+printable (Meta prefix: Alt+v -> 1B 76, Alt+Shift+V -> 1B 56)
        assert_eq!(char_input_bytes("v", true), vec![0x1b, 0x76]);
        assert_eq!(char_input_bytes("V", true), vec![0x1b, 0x56]);
        assert_eq!(char_input_bytes("\x01", false), vec![0x01]);
    }
}

#[test]
fn osc_directory_tracks_fragmented_updates(){
    let mut p=vt100::Parser::new_with_callbacks(3,40,0,Responses::default());
    p.process(b"\x1b]9;9;F:\\One;");
    p.process("文档\x07".as_bytes());
    assert_eq!(p.callbacks().cwd.as_deref(),Some("F:\\One;文档"));
    p.process(b"\x1b]9;9;D:\\Two\x1b\\");
    assert_eq!(p.callbacks().cwd.as_deref(),Some("D:\\Two"));
}
