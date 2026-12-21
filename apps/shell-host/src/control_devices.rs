use platform_win32::{
    AppAudioSession, AudioOutputDevice, AudioVolumeMonitor, Win32WakerBackend, log_input_event,
};
use shell_core::EventInbox;
use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use windows::{
    Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager as MediaManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        UI::WindowsAndMessaging::{PostMessageW, WM_APP},
    },
};

pub const READY: u32 = WM_APP + 35;

#[derive(PartialEq, Debug)]
enum Command {
    Refresh,
    Mic,
    Mute,
    ToggleMic,
    Volume(f32),
    Adjust(f32),
    Session(u32, f32),
    ToggleSession(u32),
    Output(String),
    OutputAcknowledged,
}

pub enum Update {
    Mixer(Vec<AudioOutputDevice>, Vec<AppAudioSession>),
    Volume(f32, bool),
    OutputFailed,
    Mic(bool),
    Media(u64, String, bool, [bool; 3]),
    NoOutput,
}

pub struct Devices {
    tx: mpsc::Sender<Command>,
    media: mpsc::Sender<Option<u64>>,
    pub rx: mpsc::Receiver<Update>,
    pub generation: u64,
}

fn media_snapshot(manager: &MediaManager) -> Option<(String, bool, [bool; 3])> {
    let session = manager.GetCurrentSession().ok()?;
    let info = session.GetPlaybackInfo().ok()?;
    let status = info.PlaybackStatus().ok()?;
    if !matches!(status, Status::Playing | Status::Paused) {
        return None;
    }
    let props = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let title = props.Title().ok()?.to_string();
    let artist = props.Artist().map(|s| s.to_string()).unwrap_or_default();
    if title.trim().is_empty() {
        return None;
    }
    let label = if artist.trim().is_empty() {
        title
    } else {
        format!("{title} · {artist}")
    };
    let playing = status == Status::Playing;
    let disabled = info
        .Controls()
        .map(|c| {
            let play_pause = c.IsPlayPauseToggleEnabled().unwrap_or(false)
                || if playing {
                    c.IsPauseEnabled()
                } else {
                    c.IsPlayEnabled()
                }
                .unwrap_or(false);
            [
                !c.IsPreviousEnabled().unwrap_or(false),
                !play_pause,
                !c.IsNextEnabled().unwrap_or(false),
            ]
        })
        .unwrap_or([true; 3]);
    Some((label, playing, disabled))
}

fn publish(tx: &mpsc::Sender<Update>, hwnd: isize, update: Update) {
    if tx.send(update).is_ok() {
        unsafe {
            let _ = PostMessageW(Some(HWND(hwnd as _)), READY, WPARAM(0), LPARAM(0));
        }
    }
}

fn media_loop(rx: mpsc::Receiver<Option<u64>>, out: mpsc::Sender<Update>, hwnd: isize) {
    let mut visible = None;
    let mut manager = None;
    let mut previous = None;
    loop {
        if visible.is_none() {
            manager = None;
            previous = None;
            let Ok(next) = rx.recv() else { break };
            visible = next;
        }
        let Some(epoch) = visible else { continue };
        let started = Instant::now();
        if manager.is_none() {
            manager = MediaManager::RequestAsync().and_then(|op| op.join()).ok();
        }
        let (title, playing, disabled) = manager
            .as_ref()
            .and_then(media_snapshot)
            .unwrap_or_default();
        let now = (epoch, title, playing, disabled);
        if previous.as_ref() != Some(&now) {
            log_input_event(
                "perf",
                &format!(
                    "cc_media available={} elapsed_ms={}",
                    manager.is_some(),
                    started.elapsed().as_millis()
                ),
            );
            publish(
                &out,
                hwnd,
                Update::Media(epoch, now.1.clone(), playing, disabled),
            );
            previous = Some(now);
        }
        let wait = if manager.is_some() { 1 } else { 6 };
        match rx.recv_timeout(Duration::from_secs(wait)) {
            Ok(next) => visible = next,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

fn coalesces(a: &Command, b: &Command) -> bool {
    match (a, b) {
        (Command::Volume(_), Command::Volume(_)) | (Command::Refresh, Command::Refresh) => true,
        (Command::Session(p, _), Command::Session(q, _)) => p == q,
        _ => false,
    }
}

fn audio_loop(
    rx: mpsc::Receiver<Command>,
    out: mpsc::Sender<Update>,
    hwnd: isize,
    inbox: Arc<EventInbox<Win32WakerBackend>>,
) {
    let mut audio = None;
    let mut endpoint_state = None;
    let mut output_failed = false;
    let mut pending = Some(Command::Mic);
    while let Some(mut cmd) = pending.take().or_else(|| rx.recv().ok()) {
        while let Ok(next) = rx.try_recv() {
            if !coalesces(&cmd, &next) {
                pending = Some(next);
                break;
            }
            cmd = next;
        }
        if cmd == Command::Mic {
            audio = None;
        }
        if audio.is_none() {
            let started = Instant::now();
            let initial = AudioVolumeMonitor::start(inbox.clone());
            if endpoint_state != Some(initial.is_some()) {
                endpoint_state = Some(initial.is_some());
                log_input_event(
                    "perf",
                    &format!(
                        "cc_endpoint available={} elapsed_ms={}",
                        initial.is_some(),
                        started.elapsed().as_millis()
                    ),
                );
            }
            if let Some((mon, volume, muted)) = initial {
                publish(&out, hwnd, Update::Volume(volume, muted));
                audio = Some(mon);
            } else {
                publish(&out, hwnd, Update::NoOutput);
            }
        }
        let Some(mon) = audio.as_mut() else { continue };
        if output_failed
            && !matches!(
                cmd,
                Command::OutputAcknowledged | Command::Refresh | Command::Mic | Command::ToggleMic
            )
        {
            continue;
        }
        match cmd {
            Command::OutputAcknowledged => output_failed = false,
            Command::Volume(v) => mon.set_volume(v),
            Command::Adjust(v) => mon.adjust_volume(v),
            Command::Session(pid, v) => mon.set_app_session_volume(pid, v),
            Command::Mic | Command::ToggleMic => {
                let muted = if cmd == Command::Mic {
                    mon.is_mic_muted()
                } else {
                    mon.toggle_mic_mute()
                };
                if let Some(m) = muted {
                    publish(&out, hwnd, Update::Mic(m));
                }
            }
            Command::Mute => {
                let _ = mon.toggle_mute();
            }
            other => {
                if let Command::Output(id) = other {
                    if let Some((v, m)) = mon.set_default_output_device(&id) {
                        publish(&out, hwnd, Update::Volume(v, m));
                    } else {
                        output_failed = true;
                        publish(&out, hwnd, Update::OutputFailed);
                    }
                } else if let Command::ToggleSession(pid) = other {
                    let _ = mon.toggle_app_session_mute(pid);
                }
                publish(
                    &out,
                    hwnd,
                    Update::Mixer(mon.list_output_devices(), mon.list_app_sessions()),
                );
            }
        }
    }
}

impl Devices {
    pub fn start(inbox: Arc<EventInbox<Win32WakerBackend>>, hwnd: isize) -> Option<Self> {
        let (out, rx) = mpsc::channel();
        let (media, mrx) = mpsc::channel();
        let (tx, arx) = mpsc::channel();
        let media_out = out.clone();
        let _ = std::thread::Builder::new()
            .name("luma-media".into())
            .spawn(move || {
                if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok() {
                    media_loop(mrx, media_out, hwnd);
                    unsafe {
                        RoUninitialize();
                    }
                }
            });
        std::thread::Builder::new()
            .name("luma-audio".into())
            .spawn(move || {
                if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok() {
                    audio_loop(arx, out, hwnd, inbox);
                    unsafe {
                        RoUninitialize();
                    }
                } else {
                    log_input_event("perf", "cc_endpoint winrt_unavailable");
                    publish(&out, hwnd, Update::NoOutput);
                }
            })
            .ok()?;
        Some(Self {
            tx,
            media,
            rx,
            generation: 0,
        })
    }
    pub fn visible(&mut self, visible: bool) {
        self.generation = self.generation.wrapping_add(1);
        let _ = self.media.send(visible.then_some(self.generation));
        if visible {
            let _ = self.tx.send(Command::Mic);
        }
    }
    pub fn acknowledge_output(&self) {
        let _ = self.tx.send(Command::OutputAcknowledged);
    }
    pub fn refresh(&self) {
        let _ = self.tx.send(Command::Refresh);
    }
    pub fn toggle_mic_mute(&self) {
        let _ = self.tx.send(Command::ToggleMic);
    }
    pub fn toggle_mute(&self) {
        let _ = self.tx.send(Command::Mute);
    }
    pub fn set_volume(&self, v: f32) {
        let _ = self.tx.send(Command::Volume(v));
    }
    pub fn adjust_volume(&self, v: f32) {
        let _ = self.tx.send(Command::Adjust(v));
    }
    pub fn set_app_session_volume(&self, pid: u32, v: f32) {
        let _ = self.tx.send(Command::Session(pid, v));
    }
    pub fn toggle_app_session_mute(&self, pid: u32) {
        let _ = self.tx.send(Command::ToggleSession(pid));
    }
    pub fn set_default_output_device(&self, id: &str) {
        let _ = self.tx.send(Command::Output(id.into()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn volume_drag_never_swallows_mute_or_another_session() {
        assert!(coalesces(&Command::Volume(0.2), &Command::Volume(0.7)));
        assert!(!coalesces(&Command::Volume(0.2), &Command::Mute));
        assert!(!coalesces(
            &Command::Session(1, 0.2),
            &Command::Session(2, 0.4)
        ));
        assert!(!coalesces(&Command::ToggleMic, &Command::ToggleMic));
    }
}
