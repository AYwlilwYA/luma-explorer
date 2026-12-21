use super::*;
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub(super) const TIMER: usize = 7;
type Reply = (Vec<Row>, Option<Result<String, String>>);

#[derive(Default)]
pub(super) struct State {
    pub(super) rows: Vec<Row>,
    pending: Option<Receiver<Reply>>,
}

impl AppState {
    pub(super) fn request_fonts(&mut self, selection: Option<String>) {
        if self.fonts.pending.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let spawn = std::thread::Builder::new()
            .name("settings-fonts".into())
            .spawn(move || {
                let result = selection.map(|name| terminal::save(&name));
                let mut rows = terminal::rows();
                for (i, row) in rows.iter_mut().enumerate() {
                    row.id = 240_000_000 + i as u32 * 8;
                    row.page = Page::Terminal;
                }
                let _ = tx.send((rows, result));
            });
        if spawn.is_err() {
            self.report(Err("无法启动字体读取任务".into()));
            return;
        }
        self.fonts.pending = Some(rx);
        unsafe {
            let _ = SetTimer(Some(self.hwnd), TIMER, 80, None);
        }
    }
    pub(super) fn poll_fonts(&mut self) {
        let Some(rx) = self.fonts.pending.as_ref() else {
            return;
        };
        let (rows, result) = match rx.try_recv() {
            Ok(reply) => reply,
            Err(TryRecvError::Empty) => return,
            Err(_) => (Vec::new(), Some(Err("字体列表读取失败".into()))),
        };
        self.fonts.pending = None;
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER);
        }
        self.fonts.rows = rows;
        if let Some(result) = result {
            self.report(result);
        }
        if self.page == Page::Terminal {
            self.filter_rows();
            self.scroll.set_max_scroll(self.max_scroll());
            self.render();
        }
    }
}
