//! Three-signal fullscreen detector state machine:
//! 1. Foreground window change event
//! 2. Visible window bounds vs target monitor bounds
//! 3. Auxiliary `UserNotificationState` (never polled per-frame)

use shell_protocol::{MonitorId, Rect, UserNotificationState, WindowId};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForegroundSnapshot {
    pub window: Option<WindowId>,
    pub monitor: MonitorId,
    pub window_visible_bounds: Rect,
    pub monitor_bounds: Rect,
    pub is_desktop_or_shell_window: bool,
    pub quns: UserNotificationState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FullscreenDecision {
    pub monitor: MonitorId,
    pub is_fullscreen: bool,
    pub changed: bool,
}

/// Per-monitor fullscreen detector with 1-step hysteresis against transient focus switches.
#[derive(Debug, Default)]
pub struct FullscreenDetector {
    per_monitor: HashMap<MonitorId, bool>,
}

impl FullscreenDetector {
    pub fn new() -> Self {
        Self::default()
    }

    /// Evaluates the 3 signals for the target monitor and returns whether fullscreen state changed.
    pub fn evaluate(&mut self, snap: ForegroundSnapshot) -> FullscreenDecision {
        self.evaluate_window(snap, false)
    }

    pub fn evaluate_window(&mut self, snap: ForegroundSnapshot, windowed_maximize: bool) -> FullscreenDecision {
        let covers_monitor = snap.window.is_some()
            && !snap.is_desktop_or_shell_window
            && !snap.window_visible_bounds.is_empty()
            && !snap.monitor_bounds.is_empty()
            && snap.window_visible_bounds.covers(&snap.monitor_bounds, 2);

        let exclusive = matches!(snap.quns, UserNotificationState::RunningD3dFullScreen);

        // 悬浮任务栏不占工作区，最大化窗口也可能覆盖整个显示器。
        let is_fullscreen = !windowed_maximize && (covers_monitor
            || (exclusive && snap.window.is_some() && !snap.is_desktop_or_shell_window));

        let prev = self.per_monitor.get(&snap.monitor).copied().unwrap_or(false);
        let changed = prev != is_fullscreen;
        self.per_monitor.insert(snap.monitor, is_fullscreen);

        FullscreenDecision {
            monitor: snap.monitor,
            is_fullscreen,
            changed,
        }
    }

    pub fn is_any_fullscreen(&self) -> bool {
        self.per_monitor.values().any(|&v| v)
    }

    pub fn is_monitor_fullscreen(&self, monitor: MonitorId) -> bool {
        self.per_monitor.get(&monitor).copied().unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maximized_work_area_is_not_fullscreen_even_when_it_matches_monitor() {
        let bounds=Rect {left:0,top:0,right:1920,bottom:1080};
        let mut detector=FullscreenDetector::new();
        let mut snap=ForegroundSnapshot {
            window:Some(WindowId::new(15,1)),monitor:MonitorId(1),
            window_visible_bounds:bounds,monitor_bounds:bounds,
            is_desktop_or_shell_window:false,quns:UserNotificationState::AcceptsNotifications
        };
        assert!(!detector.evaluate_window(snap,true).is_fullscreen);
        assert!(detector.evaluate_window(snap,false).is_fullscreen);
        let restore=detector.evaluate_window(snap,true);
        assert!(restore.changed && !restore.is_fullscreen);
        snap.quns=UserNotificationState::PresentationMode;
        snap.window_visible_bounds.bottom=860;
        assert!(!detector.evaluate_window(snap,false).is_fullscreen);
        snap.quns=UserNotificationState::RunningD3dFullScreen;
        assert!(detector.evaluate_window(snap,false).is_fullscreen);
        assert!(!detector.evaluate_window(snap,true).is_fullscreen);
    }

    #[test]
    fn detects_borderless_and_multi_monitor_independently() {
        let mut detector = FullscreenDetector::new();
        let mon1 = MonitorId(1);
        let mon2 = MonitorId(2);
        let bounds1 = Rect {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1440,
        };
        let bounds2 = Rect {
            left: 2560,
            top: 0,
            right: 4480,
            bottom: 1080,
        };

        // Borderless game on monitor 1 (QUNS still AcceptsNotifications!)
        let d1 = detector.evaluate(ForegroundSnapshot {
            window: Some(WindowId::new(10, 1)),
            monitor: mon1,
            window_visible_bounds: bounds1,
            monitor_bounds: bounds1,
            is_desktop_or_shell_window: false,
            quns: UserNotificationState::AcceptsNotifications,
        });
        assert!(d1.is_fullscreen && d1.changed);
        assert!(detector.is_monitor_fullscreen(mon1));
        assert!(!detector.is_monitor_fullscreen(mon2));

        // Desktop window covering monitor 2 must NOT trigger fullscreen.
        let d2 = detector.evaluate(ForegroundSnapshot {
            window: Some(WindowId::new(20, 1)),
            monitor: mon2,
            window_visible_bounds: bounds2,
            monitor_bounds: bounds2,
            is_desktop_or_shell_window: true,
            quns: UserNotificationState::AcceptsNotifications,
        });
        assert!(!d2.is_fullscreen && !d2.changed);
    }
}
