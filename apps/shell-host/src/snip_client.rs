use crate::snip_wire::*;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        System::DataExchange::COPYDATASTRUCT,
        UI::WindowsAndMessaging::*,
    },
    core::w,
};

#[derive(Debug, PartialEq)]
pub enum Choice {
    Edit,
    Save,
    Dismiss,
}

struct Inbox(HWND);
impl Drop for Inbox {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

pub fn notify(w: i32, h: i32, pixels: &[u8], copied: bool) -> Option<Choice> {
    let (pw, ph) = preview_size(w as u32, h as u32)?;
    let (w, h) = (w as usize, h as usize);
    if pixels.len() != w * h * 4 {
        return None;
    }
    let cookie = std::collections::hash_map::RandomState::new();
    let cookie = (std::hash::BuildHasher::hash_one(&cookie, std::process::id()) as u32).max(1);
    let mut buf = Vec::with_capacity(LIMIT);
    for word in [w as u32, h as u32, copied as u32, cookie] {
        buf.extend(word.to_le_bytes());
    }
    for y in 0..ph as usize {
        for x in 0..pw as usize {
            let i = ((y * h / ph as usize) * w + x * w / pw as usize) * 4;
            buf.extend_from_slice(&pixels[i..i + 4]);
        }
    }
    let msg = COPYDATASTRUCT {
        dwData: TAG,
        cbData: buf.len() as u32,
        lpData: buf.as_mut_ptr().cast(),
    };
    unsafe {
        let host = FindWindowExW(
            Some(HWND_MESSAGE),
            None,
            w!("MyShellUiMessageWindow"),
            w!("MyShellUiMessage"),
        )
        .ok()?;
        peer(host, "shell-host.exe")?;
        let inbox = Inbox(
            CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                w!("LumaSnipReply"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
            .ok()?,
        );
        let mut ack = 0;
        if SendMessageTimeoutW(
            host,
            WM_COPYDATA,
            WPARAM(inbox.0.0 as usize),
            LPARAM((&msg as *const COPYDATASTRUCT) as isize),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            1500,
            Some(&mut ack),
        )
        .0 == 0
            || ack != 1
        {
            return None;
        }
        let tid = SetTimer(Some(inbox.0), 1, 1000, None);
        if tid == 0 {
            return None;
        }
        let start = std::time::Instant::now();
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            if m.hwnd == inbox.0 && m.message == RESULT && m.lParam.0 == cookie as isize {
                return Some(match m.wParam.0 {
                    0 => Choice::Edit,
                    1 => Choice::Save,
                    _ => Choice::Dismiss,
                });
            }
            if start.elapsed().as_secs() > 185 || !IsWindow(Some(host)).as_bool() {
                break;
            }
            DispatchMessageW(&m);
        }
        Some(Choice::Dismiss)
    }
}
