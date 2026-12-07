//! Global lock-free-on-UI-thread ShellState and strict diffing idempotent reducer.

use indexmap::IndexMap;
use shell_protocol::{
    DirtyFlags, MonitorId, MonitorInfo, RenderState, ResyncFlags, SystemEvent, ThemeConfig,
    TrayItem, WindowEntry, WindowId,
};
use std::collections::HashSet;
use std::sync::Arc;

const AUDIO_EPSILON: f32 = 0.005;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AudioState {
    pub volume: f32,
    pub muted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NetState {
    pub down_bps: u64,
    pub up_bps: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ClockState {
    pub hour: u8,
    pub minute: u8,
}

#[derive(Debug, Clone)]
pub struct ShellState {
    pub revision: u64,
    pub windows: IndexMap<WindowId, WindowEntry>,
    pub active_focus: Option<WindowId>,
    pub monitors: Vec<MonitorInfo>,
    pub fullscreen_monitors: HashSet<MonitorId>,
    pub clock: ClockState,
    pub audio: AudioState,
    pub net: NetState,
    pub tray_items: Arc<[TrayItem]>,
    pub theme: Arc<ThemeConfig>,
    pub render_state: RenderState,
    pub pending_resync: ResyncFlags,
}

impl Default for ShellState {
    fn default() -> Self {
        Self {
            revision: 0,
            windows: IndexMap::new(),
            active_focus: None,
            monitors: Vec::new(),
            fullscreen_monitors: HashSet::new(),
            clock: ClockState::default(),
            audio: AudioState::default(),
            net: NetState::default(),
            tray_items: Arc::from([]),
            theme: Arc::new(ThemeConfig::default()),
            render_state: RenderState::Idle,
            pending_resync: ResyncFlags::NONE,
        }
    }
}

impl ShellState {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    fn bump(&mut self, flags: DirtyFlags) -> DirtyFlags {
        if !flags.is_empty() {
            self.revision = self.revision.wrapping_add(1);
        }
        flags
    }

    /// Startup synchronization: merges an initial `EnumWindows` snapshot with any
    /// events already buffered after `SetWinEventHook` was installed.
    pub fn apply_window_snapshot(&mut self, snapshot: Vec<WindowEntry>) -> DirtyFlags {
        let mut changed = false;
        let mut seen = HashSet::with_capacity(snapshot.len());
        for entry in snapshot {
            seen.insert(entry.id);
            match self.windows.get(&entry.id) {
                Some(existing) if existing == &entry => {}
                _ => {
                    self.windows.insert(entry.id, entry);
                    changed = true;
                }
            }
        }
        let before = self.windows.len();
        self.windows.retain(|id, _| seen.contains(id));
        if self.windows.len() != before {
            changed = true;
        }
        if let Some(focus) = self.active_focus
            && !self.windows.contains_key(&focus)
        {
            self.active_focus = None;
            changed = true;
        }
        if changed {
            self.bump(DirtyFlags::DOCK_WINDOWS | DirtyFlags::TOPBAR_FOCUS)
        } else {
            DirtyFlags::NONE
        }
    }

    /// Pure, idempotent reducer. Returns `DirtyFlags::NONE` if state did not materially change.
    pub fn apply_event(&mut self, event: SystemEvent) -> DirtyFlags {
        let dirty = match event {
            SystemEvent::WindowCreated {
                id,
                pid,
                tid,
                monitor,
                title,
                app_id,
                rect,
                visible,
                cloaked,
            } => {
                let entry = WindowEntry {
                    id,
                    pid,
                    tid,
                    monitor,
                    title,
                    app_id,
                    rect,
                    icon: None,
                    visible,
                    cloaked,
                    minimized: false,
                    flashing: false,
                };
                let is_displayable = entry.visible && !entry.cloaked;
                match self.windows.get(&id) {
                    Some(existing) if existing == &entry => DirtyFlags::NONE,
                    _ => {
                        self.windows.insert(id, entry);
                        if is_displayable {
                            DirtyFlags::DOCK_WINDOWS
                        } else {
                            DirtyFlags::NONE
                        }
                    }
                }
            }
            SystemEvent::WindowDestroyed(id) => {
                let removed = self.windows.shift_remove(&id);
                let mut flags = DirtyFlags::NONE;
                if let Some(entry) = removed
                    && entry.visible
                    && !entry.cloaked
                {
                    flags |= DirtyFlags::DOCK_WINDOWS;
                }
                if self.active_focus == Some(id) {
                    self.active_focus = None;
                    flags |= DirtyFlags::TOPBAR_FOCUS;
                }
                flags
            }
            SystemEvent::WindowShown(id) => {
                let Some(entry) = self.windows.get_mut(&id) else {
                    return DirtyFlags::NONE;
                };
                if entry.visible {
                    DirtyFlags::NONE
                } else {
                    entry.visible = true;
                    if !entry.cloaked {
                        DirtyFlags::DOCK_WINDOWS
                    } else {
                        DirtyFlags::NONE
                    }
                }
            }
            SystemEvent::WindowHidden(id) => {
                let Some(entry) = self.windows.get_mut(&id) else {
                    return DirtyFlags::NONE;
                };
                if !entry.visible {
                    DirtyFlags::NONE
                } else {
                    entry.visible = false;
                    if !entry.cloaked {
                        DirtyFlags::DOCK_WINDOWS
                    } else {
                        DirtyFlags::NONE
                    }
                }
            }
            SystemEvent::WindowCloakChanged { id, cloaked } => {
                let Some(entry) = self.windows.get_mut(&id) else {
                    return DirtyFlags::NONE;
                };
                if entry.cloaked == cloaked {
                    DirtyFlags::NONE
                } else {
                    entry.cloaked = cloaked;
                    if entry.visible {
                        DirtyFlags::DOCK_WINDOWS
                    } else {
                        DirtyFlags::NONE
                    }
                }
            }
            SystemEvent::WindowMinimized { id, minimized } => {
                let Some(entry) = self.windows.get_mut(&id) else {
                    return DirtyFlags::NONE;
                };
                if entry.minimized == minimized {
                    DirtyFlags::NONE
                } else {
                    entry.minimized = minimized;
                    if entry.visible && !entry.cloaked {
                        DirtyFlags::DOCK_WINDOWS
                    } else {
                        DirtyFlags::NONE
                    }
                }
            }
            SystemEvent::WindowFlashed { id, flashing } => {
                let Some(entry) = self.windows.get_mut(&id) else {
                    return DirtyFlags::NONE;
                };
                if entry.flashing == flashing {
                    DirtyFlags::NONE
                } else {
                    entry.flashing = flashing;
                    if entry.visible && !entry.cloaked {
                        DirtyFlags::DOCK_WINDOWS
                    } else {
                        DirtyFlags::NONE
                    }
                }
            }
            SystemEvent::FocusChanged(next_focus) => {
                if self.active_focus == next_focus {
                    DirtyFlags::NONE
                } else {
                    self.active_focus = next_focus;
                    DirtyFlags::TOPBAR_FOCUS | DirtyFlags::DOCK_WINDOWS
                }
            }
            SystemEvent::FullscreenChanged {
                monitor,
                is_fullscreen,
            } => {
                let changed = if is_fullscreen {
                    self.fullscreen_monitors.insert(monitor)
                } else {
                    self.fullscreen_monitors.remove(&monitor)
                };
                if !changed {
                    DirtyFlags::NONE
                } else {
                    if !self.fullscreen_monitors.is_empty() {
                        self.render_state = RenderState::FullscreenSuspended;
                    } else if self.render_state == RenderState::FullscreenSuspended {
                        self.render_state = RenderState::Idle;
                    }
                    DirtyFlags::MONITORS | DirtyFlags::POWER_MODE
                }
            }
            SystemEvent::MonitorTopologyChanged(monitors) => {
                if self.monitors == monitors {
                    DirtyFlags::NONE
                } else {
                    self.monitors = monitors;
                    let mut dirty = DirtyFlags::MONITORS | DirtyFlags::FULL_REPAINT;
                    let primary_id = self
                        .monitors
                        .iter()
                        .find(|m| m.is_primary)
                        .or_else(|| self.monitors.first())
                        .map(|m| m.id);

                    // Prune fullscreen flags for unplugged monitors so the shell
                    // never stays stuck in FullscreenSuspended after hot-unplug.
                    let prev_fs_len = self.fullscreen_monitors.len();
                    self.fullscreen_monitors
                        .retain(|mid| self.monitors.iter().any(|m| m.id == *mid));
                    if self.fullscreen_monitors.len() != prev_fs_len {
                        if self.fullscreen_monitors.is_empty()
                            && self.render_state == RenderState::FullscreenSuspended
                        {
                            self.render_state = RenderState::Idle;
                        }
                        dirty |= DirtyFlags::POWER_MODE;
                    }

                    // Remap windows whose monitor was unplugged onto the surviving primary monitor.
                    if let Some(pid) = primary_id {
                        let mut remapped = false;
                        for win in self.windows.values_mut() {
                            if !self.monitors.iter().any(|m| m.id == win.monitor) {
                                win.monitor = pid;
                                remapped = true;
                            }
                        }
                        if remapped {
                            dirty |= DirtyFlags::DOCK_WINDOWS;
                        }
                    }
                    dirty
                }
            }
            SystemEvent::DpiChanged { monitor, dpi } => {
                if let Some(m) = self.monitors.iter_mut().find(|m| m.id == monitor) {
                    if m.dpi == dpi {
                        DirtyFlags::NONE
                    } else {
                        m.dpi = dpi;
                        DirtyFlags::MONITORS | DirtyFlags::FULL_REPAINT
                    }
                } else {
                    DirtyFlags::NONE
                }
            }
            SystemEvent::ClockMinuteTick { hour, minute } => {
                let next = ClockState { hour, minute };
                if self.clock == next {
                    DirtyFlags::NONE
                } else {
                    self.clock = next;
                    DirtyFlags::TOPBAR_CLOCK
                }
            }
            SystemEvent::ThemeReloaded(theme) => {
                if *self.theme == *theme {
                    DirtyFlags::NONE
                } else {
                    self.theme = theme;
                    DirtyFlags::THEME | DirtyFlags::FULL_REPAINT
                }
            }
            SystemEvent::TaskbarRecreated => {
                self.pending_resync |= ResyncFlags::SHELL;
                DirtyFlags::MONITORS
            }
            SystemEvent::GraphicsDeviceLost => {
                self.pending_resync |= ResyncFlags::GRAPHICS;
                DirtyFlags::FULL_REPAINT
            }
            SystemEvent::ColorSpaceOrHdrChanged { .. } => DirtyFlags::FULL_REPAINT,
            SystemEvent::WindowTitleChanged { id, title } => {
                // Reject stale generation automatically via exact WindowId lookup.
                let Some(entry) = self.windows.get_mut(&id) else {
                    return DirtyFlags::NONE;
                };
                if entry.title == title {
                    DirtyFlags::NONE
                } else {
                    entry.title = title;
                    let mut flags = DirtyFlags::NONE;
                    if entry.visible && !entry.cloaked {
                        flags |= DirtyFlags::DOCK_WINDOWS;
                    }
                    if self.active_focus == Some(id) {
                        flags |= DirtyFlags::TOPBAR_FOCUS;
                    }
                    flags
                }
            }
            SystemEvent::WindowRectChanged { id, monitor, rect } => {
                let Some(entry) = self.windows.get_mut(&id) else {
                    return DirtyFlags::NONE;
                };
                if entry.monitor == monitor && entry.rect == rect {
                    DirtyFlags::NONE
                } else {
                    entry.monitor = monitor;
                    entry.rect = rect;
                    if entry.visible && !entry.cloaked {
                        DirtyFlags::DOCK_WINDOWS
                    } else {
                        DirtyFlags::NONE
                    }
                }
            }
            SystemEvent::WindowIconReady { id, icon } => {
                // Generation check ensures an async icon from a destroyed HWND never pollutes a reused HWND.
                let Some(entry) = self.windows.get_mut(&id) else {
                    return DirtyFlags::NONE;
                };
                if entry.icon == Some(icon) {
                    DirtyFlags::NONE
                } else {
                    entry.icon = Some(icon);
                    if entry.visible && !entry.cloaked {
                        DirtyFlags::DOCK_WINDOWS
                    } else {
                        DirtyFlags::NONE
                    }
                }
            }
            SystemEvent::AudioChanged { volume, muted } => {
                let clamped = volume.clamp(0.0, 1.0);
                if self.audio.muted == muted && (self.audio.volume - clamped).abs() < AUDIO_EPSILON
                {
                    DirtyFlags::NONE
                } else {
                    self.audio = AudioState {
                        volume: clamped,
                        muted,
                    };
                    DirtyFlags::TOPBAR_AUDIO
                }
            }
            SystemEvent::NetSpeedUpdated { down_bps, up_bps } => {
                let next = NetState { down_bps, up_bps };
                if self.net == next {
                    DirtyFlags::NONE
                } else {
                    self.net = next;
                    DirtyFlags::TOPBAR_NET
                }
            }
            SystemEvent::TraySnapshotUpdated(items) => {
                if self.tray_items.as_ref() == items.as_ref() {
                    DirtyFlags::NONE
                } else {
                    self.tray_items = items;
                    DirtyFlags::TRAY_ITEMS
                }
            }
        };
        self.bump(dirty)
    }

    /// Returns visible, uncloaked windows in stable Dock order.
    pub fn dock_windows(&self) -> impl Iterator<Item = &WindowEntry> {
        self.windows.values().filter(|w| w.visible && !w.cloaked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_protocol::{IconKey, Rect};

    fn make_win_created(id: WindowId, title: &str, cloaked: bool) -> SystemEvent {
        SystemEvent::WindowCreated {
            id,
            pid: 100,
            tid: 200,
            monitor: MonitorId(1),
            title: Arc::from(title),
            app_id: Arc::from("app.test"),
            rect: Rect {
                left: 0,
                top: 0,
                right: 800,
                bottom: 600,
            },
            visible: true,
            cloaked,
        }
    }

    #[test]
    fn reducer_ignores_stale_generation_after_hwnd_reuse() {
        let mut state = ShellState::new();
        let old_id = WindowId::new(0x1234, 1);
        let new_id = WindowId::new(0x1234, 2);

        assert_eq!(
            state.apply_event(make_win_created(old_id, "Old App", false)),
            DirtyFlags::DOCK_WINDOWS
        );
        assert_eq!(
            state.apply_event(SystemEvent::WindowDestroyed(old_id)),
            DirtyFlags::DOCK_WINDOWS
        );
        assert_eq!(
            state.apply_event(make_win_created(new_id, "New App", false)),
            DirtyFlags::DOCK_WINDOWS
        );

        let rev_before = state.revision;
        // Stale async icon from destroyed old_id must be dropped!
        let dirty = state.apply_event(SystemEvent::WindowIconReady {
            id: old_id,
            icon: IconKey(999),
        });
        assert_eq!(dirty, DirtyFlags::NONE);
        assert_eq!(state.revision, rev_before);
        assert_eq!(state.windows.get(&new_id).unwrap().icon, None);
    }

    #[test]
    fn reducer_diffs_audio_epsilon_and_cloaked_noop() {
        let mut state = ShellState::new();
        assert_eq!(
            state.apply_event(SystemEvent::AudioChanged {
                volume: 0.50,
                muted: false
            }),
            DirtyFlags::TOPBAR_AUDIO
        );
        let rev = state.revision;
        // Delta 0.002 < 0.005 epsilon => NONE
        assert_eq!(
            state.apply_event(SystemEvent::AudioChanged {
                volume: 0.502,
                muted: false
            }),
            DirtyFlags::NONE
        );
        assert_eq!(state.revision, rev);

        // Cloaked window creation does not trigger dock repaint.
        let cloaked_id = WindowId::new(0x5555, 1);
        assert_eq!(
            state.apply_event(make_win_created(cloaked_id, "Ghost UWP", true)),
            DirtyFlags::NONE
        );
        assert_eq!(state.dock_windows().count(), 0);
        // Uncloaking makes it appear.
        assert_eq!(
            state.apply_event(SystemEvent::WindowCloakChanged {
                id: cloaked_id,
                cloaked: false
            }),
            DirtyFlags::DOCK_WINDOWS
        );
        assert_eq!(state.dock_windows().count(), 1);
    }

    #[test]
    fn monitor_unplug_remaps_orphaned_windows_and_clears_fullscreen_suspend() {
        use shell_protocol::{MonitorInfo, RenderState};
        let mut state = ShellState::new();
        let m1 = MonitorInfo {
            id: MonitorId(1),
            device_name: r"\\.\DISPLAY1".to_string(),
            is_primary: true,
            dpi: 96,
            bounds: Rect { left: 0, top: 0, right: 2560, bottom: 1440 },
            work_area: Rect { left: 0, top: 44, right: 2560, bottom: 1440 },
        };
        let m2 = MonitorInfo {
            id: MonitorId(2),
            device_name: r"\\.\DISPLAY2".to_string(),
            is_primary: false,
            dpi: 144,
            bounds: Rect { left: 2560, top: 0, right: 4480, bottom: 1080 },
            work_area: Rect { left: 2560, top: 60, right: 4480, bottom: 1080 },
        };
        let d_init = state.apply_event(SystemEvent::MonitorTopologyChanged(vec![m1.clone(), m2.clone()]));
        assert!(d_init.contains(DirtyFlags::MONITORS));

        // Window on secondary monitor M2 + fullscreen on M2
        let w2 = WindowId::new(0x7777, 1);
        let mut ev = make_win_created(w2, "Secondary App", false);
        if let SystemEvent::WindowCreated { ref mut monitor, .. } = ev {
            *monitor = MonitorId(2);
        }
        state.apply_event(ev);
        state.apply_event(SystemEvent::FullscreenChanged {
            monitor: MonitorId(2),
            is_fullscreen: true,
        });
        assert_eq!(state.render_state, RenderState::FullscreenSuspended);

        // Unplug M2: W2 must remap to M1, fullscreen suspend must clear.
        let d_unplug = state.apply_event(SystemEvent::MonitorTopologyChanged(vec![m1.clone()]));
        assert!(d_unplug.contains(DirtyFlags::MONITORS));
        assert!(d_unplug.contains(DirtyFlags::DOCK_WINDOWS));
        assert!(d_unplug.contains(DirtyFlags::POWER_MODE));
        assert_eq!(state.windows.get(&w2).unwrap().monitor, MonitorId(1));
        assert_eq!(state.render_state, RenderState::Idle);
        assert!(state.fullscreen_monitors.is_empty());

        // DPI change on M1 updates monitor DPI and deduplicates repeat events.
        let d_dpi = state.apply_event(SystemEvent::DpiChanged {
            monitor: MonitorId(1),
            dpi: 144,
        });
        assert!(d_dpi.contains(DirtyFlags::MONITORS));
        assert_eq!(state.monitors[0].dpi, 144);
        let d_dpi_dup = state.apply_event(SystemEvent::DpiChanged {
            monitor: MonitorId(1),
            dpi: 144,
        });
        assert_eq!(d_dpi_dup, DirtyFlags::NONE);
    }
}
