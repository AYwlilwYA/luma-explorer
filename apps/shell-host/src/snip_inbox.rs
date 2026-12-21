use crate::snip_wire::*;
use platform_win32::WindowsNotificationItem;
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    System::DataExchange::COPYDATASTRUCT,
    UI::WindowsAndMessaging::*,
};

pub struct Entry {
    pub item: WindowsNotificationItem,
    pub key: u64,
    pub created: Instant,
    recipient: isize,
    pid: u32,
    cookie: u32,
}

impl Entry {
    pub fn live(&self) -> bool {
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(HWND(self.recipient as *mut _), Some(&mut pid));
        }
        pid == self.pid && self.created.elapsed() < Duration::from_secs(180)
    }
    pub fn respond(&self, action: usize) -> bool {
        let hwnd = HWND(self.recipient as *mut _);
        if peer(hwnd, "luma-snip.exe") != Some(self.pid) {
            return false;
        }
        unsafe {
            // 仅将本次用户点击的前台激活权交给对应截图进程。
            if action < 2 {
                let granted = AllowSetForegroundWindow(self.pid).is_ok();
                if std::env::var("LUMA_SNIP_TRACE").as_deref() == Ok("1") {
                    eprintln!("snip foreground granted={granted}");
                }
            }
            PostMessageW(
                Some(hwnd),
                RESULT,
                WPARAM(action),
                LPARAM(self.cookie as isize),
            )
            .is_ok()
        }
    }
}

pub struct Incoming {
    pub entry: Entry,
    pub width: u32,
    pub height: u32,
    pub preview: Vec<u8>,
}

fn decode(data: &[u8]) -> Option<(u32, u32, u32, u32, u32, bool)> {
    let header = data.get(..16)?;
    let read = |i| u32::from_le_bytes(header[i..i + 4].try_into().unwrap());
    let (w, h, copied, cookie) = (read(0), read(4), read(8), read(12));
    let (pw, ph) = preview_size(w, h)?;
    if copied > 1 || cookie == 0 || data.len() != 16 + (pw * ph * 4) as usize {
        return None;
    }
    Some((w, h, pw, ph, cookie, copied == 1))
}

// 在 WM_COPYDATA 返回前仅复制有界预览，原始像素留在截图进程。
pub unsafe fn receive(sender: WPARAM, payload: LPARAM) -> Option<Incoming> {
    let msg = unsafe { (payload.0 as *const COPYDATASTRUCT).as_ref() }?;
    if msg.dwData != TAG || msg.cbData as usize > LIMIT || msg.lpData.is_null() {
        return None;
    }
    let recipient = sender.0 as isize;
    let pid = peer(HWND(recipient as *mut _), "luma-snip.exe")?;
    let data = unsafe { std::slice::from_raw_parts(msg.lpData.cast::<u8>(), msg.cbData as usize) };
    let (w, h, width, height, cookie, copied) = decode(data)?;
    let id = ((pid as u64) << 32) | cookie as u64;
    let item = WindowsNotificationItem {
        id,
        content_hash: id,
        arrival_time: 0,
        app_name: "Luma 截图".into(),
        title: if copied {
            "已复制到剪贴板"
        } else {
            "剪贴板忙，请编辑或另存为"
        }
        .into(),
        body: format!("{w} × {h} 像素"),
        launch_uri: None,
        source_id: String::new(),
    };
    let entry = Entry {
        item,
        key: id ^ 0x5350_4e49_5000_0000,
        created: Instant::now(),
        recipient,
        pid,
        cookie,
    };
    Some(Incoming {
        entry,
        width,
        height,
        preview: data[16..].to_vec(),
    })
}
#[test]
fn exact_preview_payload() {
    let mut d = vec![0; 32];
    d[0] = 2;
    d[4] = 2;
    d[12] = 1;
    assert!(decode(&d).is_some());
    assert!(decode(&d[..31]).is_none());
    d[8] = 2;
    assert!(decode(&d).is_none());
}
