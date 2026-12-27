use crate::engine_worker::win::{EventHandle, WorkerEvent};
use std::{
    path::PathBuf,
    sync::mpsc::{Receiver, Sender, channel},
    time::Duration,
};
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW};
use windows::Win32::{
    Foundation::HWND,
    Media::Multimedia::{
        MCI_DGV_STATUS_HWND, MCI_DGV_STATUS_PARMSW, MCI_STATUS, MCI_STATUS_ITEM, MCI_WAIT,
        mciGetDeviceIDW, mciSendCommandW, mciSendStringW,
    },
    UI::WindowsAndMessaging::{GetParent, GetWindowThreadProcessId, SW_HIDE, SW_SHOWNA, ShowWindow},
};
use windows::core::PCWSTR;

// 仅操作当前解码器返回且直接属于本窗口的子窗，不枚举或猜测视频窗口。
fn video_child(alias: &str, owner: isize) -> Option<HWND> {
    let wide: Vec<_> = alias.encode_utf16().chain([0]).collect();
    let device = unsafe { mciGetDeviceIDW(PCWSTR(wide.as_ptr())) };
    if device == 0 || owner == 0 { return None; }
    let mut status = MCI_DGV_STATUS_PARMSW {
        dwItem: MCI_DGV_STATUS_HWND as u32,
        ..Default::default()
    };
    unsafe {
        let code = mciSendCommandW(device, MCI_STATUS, Some((MCI_STATUS_ITEM | MCI_WAIT) as usize),
            Some(std::ptr::addr_of_mut!(status) as usize));
        if code != 0 || status.dwReturn == 0 { return None; }
        let child = HWND(status.dwReturn as _);
        let mut pid = 0;
        GetWindowThreadProcessId(child, Some(&mut pid));
        (pid == std::process::id() && GetParent(child).ok()?.0 as isize == owner).then_some(child)
    }
}

fn command(text: &str) -> Result<String, u32> {
    let mut out = [0u16; 96];
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let err = unsafe { mciSendStringW(PCWSTR(wide.as_ptr()), Some(&mut out), None) };
    if err != 0 {
        return Err(err);
    }
    Ok(String::from_utf16_lossy(
        &out[..out.iter().position(|x| *x == 0).unwrap_or(out.len())],
    ))
}

use crate::state::PaneId;
use luma_ui::media_transport::Action;
type Area = (f32, f32, f32, f32);

pub struct Player {
    pub id: u64,
    pub tab: u64,
    pub pane: PaneId,
    pub path: PathBuf,
    command: Sender<Action>,
    // 只保留最近一次布局，缩放时不让解码线程追赶历史坐标。
    frame: std::sync::Arc<std::sync::Mutex<Option<Area>>>,
}

fn video_bounds(rect: Option<Area>) -> Option<(i32, i32, i32, i32)> {
    let (l, t, r, b) = rect?;
    let (w, h) = ((r - l) as i32, (b - t) as i32);
    (w >= 64 && h >= 40).then_some((l as i32, t as i32, w, h))
}

fn source_dimensions(response: &str) -> Option<(u32, u32)> {
    let mut values = response.split_whitespace();
    let _x = values.next()?.parse::<i32>().ok()?;
    let _y = values.next()?.parse::<i32>().ok()?;
    let width = values.next()?.parse::<u32>().ok()?;
    let height = values.next()?.parse::<u32>().ok()?;
    (width > 0 && height > 0 && values.next().is_none()).then_some((width, height))
}

struct Session {
    id: u64,
    video: bool,
    owner: isize,
    commands: Receiver<Action>,
    frame: std::sync::Arc<std::sync::Mutex<Option<Area>>>,
    events: EventHandle,
}
impl Session {
    fn play(&self, path: &std::path::Path) -> Result<(), u32> {
        let Self {
            id, video, owner, ..
        } = *self;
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
            let timed = command(&format!("set {alias} time format milliseconds")).is_ok();
            let duration = if timed {
                command(&format!("status {alias} length"))
                    .ok()
                    .and_then(|v| v.trim().parse::<u32>().ok())
                    .unwrap_or(0)
            } else {
                0
            };
            let probe = std::env::var_os("LUMA_MEDIA_PROBE").is_some();
            let source = if video {
                command(&format!("where {alias} source"))
                    .ok()
                    .and_then(|r| source_dimensions(&r))
                    .or_else(|| {
                        command(&format!("where {alias} source max"))
                            .ok()
                            .and_then(|r| source_dimensions(&r))
                    })
            } else {
                None
            };
            let mut paused = false;
            let mut last_frame = None;
            let mut placed = None;
            let mut hidden_child = None;
            let mut last_time = None;
            let mut started = false;
            let mut poll = std::time::Instant::now();
            loop {
                let mut msg = MSG::default();
                unsafe {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&msg);
                    }
                }
                if video {
                    let next = video_bounds(*self.frame.lock().unwrap_or_else(|e| e.into_inner()))
                        .map(|area| luma_ui::media_transport::Layout::video_fit(area, source));
                    if last_frame != Some(next) {
                        if probe {
                            tracing::debug!(target:"luma_files::media",id,visible=next.is_some(),frame=?next,source=?source,"media_frame");
                        }
                        if let Some((x, y, w, h)) = next {
                            // 暂停期间向隐藏的窗口重复发送定位命令会清空已解码帧。
                            if last_frame == Some(None) {
                                if let Some(child) = hidden_child.take()
                                    && video_child(&alias, owner) == Some(child)
                                {
                                    unsafe { let _ = ShowWindow(child, SW_SHOWNA); }
                                } else {
                                    command(&format!("window {alias} state show"))?;
                                }
                            }
                            if placed != next {
                                command(&format!("put {alias} window at {x} {y} {w} {h}"))?;
                                placed = next;
                            }
                        } else {
                            hidden_child = video_child(&alias, owner);
                            if let Some(child) = hidden_child {
                                unsafe { let _ = ShowWindow(child, SW_HIDE); }
                            } else {
                                command(&format!("window {alias} state hide"))?;
                            }
                            if probe {
                                tracing::debug!(target:"luma_files::media",id,paused,direct=hidden_child.is_some(),"media_cover");
                            }
                        }
                        last_frame = Some(next);
                        tracing::debug!(target:"luma_files::media",id,visible=next.is_some(),"视频布局更新");
                    }
                }
                if !started {
                    if matches!(
                        self.commands.try_recv(),
                        Err(std::sync::mpsc::TryRecvError::Disconnected) | Ok(Action::Stop)
                    ) {
                        break;
                    }
                    command(&format!("play {alias}"))?;
                    started = true;
                    tracing::debug!(target:"luma_files::media",video,id,seekable=duration>0,"播放开始");
                }
                if std::time::Instant::now() >= poll {
                    if !paused
                        && command(&format!("status {alias} mode"))?.eq_ignore_ascii_case("stopped")
                    {
                        break;
                    }
                    let position = if duration == 0 {
                        0
                    } else {
                        command(&format!("status {alias} position"))?
                            .trim()
                            .parse::<u32>()
                            .unwrap_or(0)
                    };
                    if last_time != Some((paused, position)) {
                        if probe {
                            tracing::debug!(target:"luma_files::media",id,paused,position,duration,"media_tick");
                        }
                        self.events.send(WorkerEvent::PlaybackProgress {
                            id,
                            paused,
                            position,
                            duration,
                        });
                        last_time = Some((paused, position));
                    }
                    poll = std::time::Instant::now() + Duration::from_millis(120);
                }
                match self.commands.recv_timeout(Duration::from_millis(16)) {
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) | Ok(Action::Stop) => {
                        break;
                    }
                    Ok(Action::Toggle) => {
                        if paused {
                            command(&format!("play {alias}"))?;
                        } else {
                            command(&format!("pause {alias}"))?;
                        }
                        paused = !paused;
                        tracing::debug!(target:"luma_files::media",id,paused,"切换播放");
                    }
                    Ok(Action::Seek(ms)) => {
                        if duration == 0 {
                            continue;
                        }
                        let ms = ms.min(duration.saturating_sub(1));
                        command(&format!("seek {alias} to {ms} wait"))?;
                        if !paused {
                            command(&format!("play {alias}"))?;
                        }
                        tracing::debug!(target:"luma_files::media",id,paused,"定位完成");
                    }
                }
                poll = std::time::Instant::now();
            }
            Ok(())
        })();
        let _ = command(&format!("close {alias}"));
        result
    }
}

impl Player {
    pub fn layout(&self, frame: Option<Area>) {
        *self.frame.lock().unwrap_or_else(|e| e.into_inner()) = frame;
    }
    pub fn dispatch(&self, action: Action) {
        let _ = self.command.send(action);
    }
    pub fn start(
        path: PathBuf,
        video: bool,
        owner: isize,
        rect: Area,
        tab: u64,
        pane: PaneId,
        events: EventHandle,
    ) -> Option<Self> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (command, commands) = channel();
        let frame = std::sync::Arc::new(std::sync::Mutex::new(Some(rect)));
        let session = Session {
            id,
            video,
            owner,
            commands,
            frame: frame.clone(),
            events,
        };
        let source = path.clone();
        std::thread::Builder::new()
            .name("luma-playback".into())
            .spawn(move || {
                let result = session.play(&source);
                tracing::debug!(target:"luma_files::media",id,error=?result.err(),"播放结束");
                session.events.send(WorkerEvent::PlaybackEnd {
                    id,
                    failed: result.is_err(),
                });
            })
            .ok()?;
        Some(Self {
            id,
            tab,
            pane,
            path,
            command,
            frame,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_rect_is_not_screen_size() {
        assert_eq!(source_dimensions("0 0 128 80"), Some((128, 80)));
        assert_eq!(source_dimensions("-2 8 80 128 "), Some((80, 128)));
        for bad in ["", "0 0 0 1", "0 0 1 -1", "0 1 2", "0 0 2 3 4"] {
            assert_eq!(source_dimensions(bad), None);
        }
    }
    #[test]
    fn resize_and_occlusion_preserve_frame_coordinates() {
        assert_eq!(video_bounds(None), None);
        assert_eq!(video_bounds(Some((30., 40., 31., 60.))), None);
        assert_eq!(
            video_bounds(Some((30., 40., 330., 280.))),
            Some((30, 40, 300, 240))
        );
    }
}
