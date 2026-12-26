use crate::engine_worker::win::{EventHandle, WorkerEvent};
use std::{
    path::PathBuf,
    sync::mpsc::{Receiver, Sender, channel},
    time::Duration,
};
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW};
#[link(name = "winmm")]
unsafe extern "system" {
    fn mciSendStringW(cmd: *const u16, output: *mut u16, len: u32, callback: isize) -> u32;
}

fn command(text: &str) -> Result<String, u32> {
    let mut out = [0u16; 96];
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let err = unsafe { mciSendStringW(wide.as_ptr(), out.as_mut_ptr(), 96, 0) };
    if err != 0 {
        return Err(err);
    }
    Ok(String::from_utf16_lossy(
        &out[..out.iter().position(|x| *x == 0).unwrap_or(out.len())],
    ))
}

pub struct Player {
    pub id: u64,
    pub generation: u64,
    pub rect: (f32, f32, f32, f32),
    pub path: PathBuf,
    _stop: Sender<()>,
}

fn play(
    path: &std::path::Path,
    video: bool,
    owner: isize,
    area: (f32, f32, f32, f32),
    id: u64,
    stop: Receiver<()>,
) -> Result<(), u32> {
    let Some(p) = path
        .to_str()
        .filter(|p| path.is_absolute() && !p.contains(['\0', '"', '\n', '\r']))
    else {
        return Err(1);
    };
    let alias = format!("luma{id}");
    let options = if video {
        format!("type mpegvideo alias {alias} parent {owner} style child")
    } else {
        format!("alias {alias}")
    };
    command(&format!("open \"{p}\" {options}"))?;
    let result = (|| {
        let (l, t, r, b) = area;
        if video {
            let (w, h) = ((r - l) as i32, (b - t - 38.) as i32);
            if w < 64 || h < 40 {
                return Err(2);
            }
            command(&format!(
                "put {alias} window at {} {} {w} {h}",
                l as i32, t as i32
            ))?;
        }
        if stop
            .try_recv()
            .is_err_and(|e| matches!(e, std::sync::mpsc::TryRecvError::Disconnected))
        {
            return Ok(());
        }
        command(&format!("play {alias}"))?;
        tracing::debug!(target:"luma_files::media",video,id,"播放开始");
        let mut frames = 0;
        while matches!(
            stop.recv_timeout(Duration::from_millis(15)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        ) {
            let mut msg = MSG::default();
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
            }
            frames += 1;
            if frames % 12 == 0
                && command(&format!("status {alias} mode"))?.eq_ignore_ascii_case("stopped")
            {
                break;
            }
        }
        Ok(())
    })();
    let _ = command(&format!("close {alias}"));
    result
}
impl Player {
    pub fn start(
        path: PathBuf,
        video: bool,
        owner: isize,
        rect: (f32, f32, f32, f32),
        generation: u64,
        events: EventHandle,
    ) -> Option<Self> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (tx, rx) = channel();
        let source = path.clone();
        std::thread::Builder::new()
            .name("luma-playback".into())
            .spawn(move || {
                let result = play(&source, video, owner, rect, id, rx);
                tracing::debug!(target:"luma_files::media",id,error=?result.err(),"播放结束");
                events.send(WorkerEvent::PlaybackEnd {
                    id,
                    failed: result.is_err(),
                });
            })
            .ok()?;
        Some(Self {
            id,
            generation,
            rect,
            path,
            _stop: tx,
        })
    }
}
