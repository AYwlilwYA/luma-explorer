use platform_win32::WindowsNotificationItem;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use shell_protocol::Rect;

pub fn trial_config() -> shell_protocol::ShellConfig {
    shell_protocol::ShellConfig {
        onboarding_completed: true,
        takeover_taskbar: true,
        takeover_desktop: false,
        takeover_file_manager: false,
        takeover_win_i: false,
        topbar_bottom: true,
        ..Default::default()
    }
}

#[test]
fn trial_does_not_persist_takeover() {
    let mut cfg = trial_config();
    assert!(cfg.takeover_taskbar && !cfg.takeover_desktop && !cfg.takeover_file_manager && !cfg.takeover_win_i);
    assert!(confirm_setup(&mut cfg,false, |_| panic!(), |_| panic!()).unwrap());
}

pub fn confirm_setup(
    config: &mut shell_protocol::ShellConfig,
    force: bool,
    wizard: impl FnOnce(&mut shell_protocol::ShellConfig) -> bool,
    persist: impl FnOnce(&shell_protocol::ShellConfig) -> std::io::Result<()>,
) -> std::io::Result<bool> {
    if config.onboarding_completed && !force {
        return Ok(true);
    }
    if !wizard(config) {
        return Ok(false);
    }
    persist(config)?;
    Ok(true)
}

pub fn next_slot<T>(slot: &mut Arc<Mutex<Option<T>>>) -> Arc<Mutex<Option<T>>> {
    *slot = Arc::new(Mutex::new(None));
    Arc::clone(slot)
}

#[derive(Default)]
pub struct Dismissals {
    versions: HashMap<u64, (i64, u64)>,
    ids: HashSet<u64>,
}

impl Dismissals {
    pub fn sync(&mut self, latest: &[WindowsNotificationItem]) -> bool {
        let versions = latest
            .iter()
            .map(|n| (n.id, (n.arrival_time, n.content_hash)))
            .collect();
        if self.versions == versions {
            return false;
        }
        self.ids
            .retain(|id| self.versions.get(id) == versions.get(id));
        self.versions = versions;
        true
    }

    pub fn insert(&mut self, id: u64) {
        if self.versions.contains_key(&id) {
            self.ids.insert(id);
        }
    }

    pub fn contains(&self, id: &u64) -> bool {
        self.ids.contains(id)
    }

    pub fn ids(&self) -> &HashSet<u64> {
        &self.ids
    }
}

// 将真实图标映射到以 Dock 底边中心为锚的屏幕像素，排除滑出屏幕的目标。
pub fn minimize_target(canvas: Rect, display: Rect, icon: (f32, f32, f32), scale: f32) -> Option<Rect> {
    let (x, y, edge) = icon;
    map_minimize_target(canvas, display, (x, y, edge, edge), scale)
}

fn map_minimize_target(canvas: Rect, display: Rect, bounds: (f32, f32, f32, f32), scale: f32) -> Option<Rect> {
    let (x, y, width, height) = bounds;
    if canvas.is_empty() || display.is_empty() || width <= 0. || height <= 0. || scale <= 0.
        || ![x, y, width, height, scale].into_iter().all(f32::is_finite)
    {
        return None;
    }
    let cx = canvas.width() as f32 * 0.5;
    let bottom = canvas.height() as f32;
    let left = canvas.left.checked_add((cx + (x - cx) * scale).round() as i32)?;
    let top = canvas.top.checked_add((bottom + (y - bottom) * scale).round() as i32)?;
    let side = |length: f32| (length * scale).round().max(1.) as i32;
    let clipped = Rect {
        left: left.max(display.left).max(canvas.left),
        top: top.max(display.top).max(canvas.top),
        right: left.checked_add(side(width))?.min(display.right).min(canvas.right),
        bottom: top.checked_add(side(height))?.min(display.bottom).min(canvas.bottom),
    };
    (!clipped.is_empty()).then_some(clipped)
}

pub fn dock_rank(index: usize, preferred: Option<usize>, local: bool, proxy: bool) -> (bool, bool, bool) {
    (preferred != Some(index), !local, proxy)
}

// 槽位尚未达到可见阈值时，用其当前中心估算图标落点，避免首点回落到系统默认位置。
pub fn transient_slot_target(canvas: Rect, display: Rect, slot: gpu_raw::DockVisualSlot,
    dpi: f32, progress: f32) -> Option<Rect> {
    if !dpi.is_finite() || dpi <= 0. || !progress.is_finite() { return None; }
    let px = dpi.max(96.) / 96.;
    let size = if slot.icon_sz > 0. {
        (slot.icon_sz * px).round().max(12.)
    } else {
        (24.0 * px).round().max(16.)
    };
    let cx = slot.cx * px;
    let cy = if slot.icon_sz > 0. {
        (slot.icon_y + slot.icon_sz * 0.5) * px
    } else {
        ((slot.card_top + slot.card_bottom) * 0.5) * px
    };
    let scale = if progress > 0.002 { luma_ui::edge_shelf::compact_scale(progress) } else { 1. };
    minimize_target(canvas, display, (cx - size * 0.5, cy - size * 0.5, size), scale)
}

// 布局尚未生成时，按窗口所在 Dock 数量均分静止区域，给出该屏实际图标的近似落点。
pub fn fallback_slot_target(canvas: Rect, display: Rect, count: usize, index: usize, dpi: f32) -> Option<Rect> {
    if canvas.is_empty() || display.is_empty() || count == 0 || index >= count
        || !dpi.is_finite() || dpi <= 0. {
        return None;
    }
    let slot_w = (canvas.width() / count as i32).max(40);
    let offset = index.min(count - 1) as i32;
    let left = canvas.left.checked_add(offset.checked_mul(slot_w)?)?;
    let cx = left.checked_add(slot_w / 2)?;
    let cy = canvas.top.checked_add(canvas.height() / 2)?;
    let size = ((24.0 * dpi.max(96.) / 96.).round() as i32).max(16);
    let x = cx.checked_sub(size / 2)?.checked_sub(canvas.left)?;
    let y = cy.checked_sub(size / 2)?.checked_sub(canvas.top)?;
    minimize_target(canvas, display, (x as f32, y as f32, size as f32), 1.0)
}

// 详细模式的窄按钮没有图标，直接返回可见按钮范围。
pub fn native_dock_rect(canvas: Rect, display: Rect, slot: gpu_raw::DockVisualSlot,
    dpi: f32, progress: f32, moving: bool) -> Option<Rect> {
    if !slot.visible || !dpi.is_finite() || !progress.is_finite() { return None; }
    let px = dpi.max(96.) / 96.;
    let floating = progress > 0.002;
    let scale = if floating { luma_ui::edge_shelf::compact_scale(progress) } else { 1. };
    if slot.icon_sz == 0. {
        return map_minimize_target(canvas, display, (
            slot.left * px, slot.card_top * px, (slot.right - slot.left) * px,
            (slot.card_bottom - slot.card_top) * px,
        ), scale);
    }
    let (x, y, size) = gpu_raw::dock_icon_rect(
        slot.icon_x, slot.icon_y, slot.icon_sz, dpi, floating || moving || slot.presence < 0.999,
    );
    minimize_target(canvas, display, (x * px, y * px, size * px), scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_aborts_without_confirmation_or_when_save_fails() {
        for force in [true, false] {
            let mut config = shell_protocol::ShellConfig::default();
            assert!(!confirm_setup(&mut config, force, |_| false, |_| panic!()).unwrap());
            assert!(
                confirm_setup(
                    &mut config,
                    force,
                    |_| true,
                    |_| Err(std::io::Error::other("保存失败"))
                )
                .is_err()
            );
            for taskbar in [true, false] {
                for desktop in [true, false] {
                    assert!(
                        confirm_setup(
                            &mut config,
                            force,
                            |cfg| {
                                cfg.takeover_taskbar = taskbar;
                                cfg.takeover_desktop = desktop;
                                true
                            },
                            |cfg| {
                                assert_eq!(
                                    (cfg.takeover_taskbar, cfg.takeover_desktop),
                                    (taskbar, desktop)
                                );
                                Ok(())
                            }
                        )
                        .unwrap()
                    );
                }
            }
        }
    }

    #[test]
    fn earlier_capture_or_scan_cannot_replace_newer_reply() {
        let mut slot = Arc::new(Mutex::new(None));
        let first = next_slot(&mut slot);
        let second = next_slot(&mut slot);
        *second.lock().unwrap() = Some(2);
        *first.lock().unwrap() = Some(1);
        assert_eq!(slot.lock().unwrap().take(), Some(2));
        assert_eq!(slot.lock().unwrap().take(), None);
    }

    #[test]
    fn dismissal_uses_notification_version() {
        let mut dismissed = Dismissals::default();
        let mut n = WindowsNotificationItem {
            id: 1,
            arrival_time: 1,
            content_hash: 7,
            app_name: String::new(),
            title: String::new(),
            body: String::new(),
            launch_uri: None,
            source_id: String::new(),
        };
        dismissed.sync(std::slice::from_ref(&n));
        dismissed.insert(1);
        dismissed.sync(std::slice::from_ref(&n));
        assert!(dismissed.contains(&1));
        n.arrival_time = 2;
        dismissed.sync(std::slice::from_ref(&n));
        assert!(!dismissed.contains(&1));
        dismissed.insert(1);
        dismissed.sync(&[]);
        dismissed.sync(std::slice::from_ref(&n));
        assert!(!dismissed.contains(&1));
    }

    #[test]
    fn native_dock_target_prefers_clicked_proxy_then_local_screen() {
        assert!(dock_rank(2, Some(2), false, true) < dock_rank(1, Some(2), true, false));
        for preferred in [None, Some(99)] {
            assert!(dock_rank(1, preferred, true, false) < dock_rank(2, preferred, false, true));
            assert!(dock_rank(1, preferred, true, false) < dock_rank(2, preferred, true, true));
        }
    }

    #[test]
    fn native_dock_target_matches_detailed_icon_and_narrow_button() {
        let screen = Rect { left: -1920, top: -1080, right: 0, bottom: 0 };
        let canvas = Rect { left: -600, top: -110, right: -252, bottom: -35 };
        let both = [(1., 0.), (1., 0.)];
        let icon = gpu_raw::detailed_dock_slots_dip(both.into_iter(), 232., 232., 50.).nth(1).unwrap();
        assert_eq!(icon.left, 120.);
        assert_eq!(native_dock_rect(canvas, screen, icon, 144., 0., false),
            Some(Rect { left: -406, top: -86, right: -379, bottom: -59 }));
        let narrow = Rect { left: -100, top: -50, right: 0, bottom: 0 };
        let button = gpu_raw::detailed_dock_slots_dip(both.into_iter(), 100., 100., 50.).next().unwrap();
        assert_eq!(button.icon_sz, 0.);
        assert_eq!(native_dock_rect(narrow, screen, button, 96., 0., false),
            Some(Rect { left: -88, top: -44, right: -54, bottom: -6 }));
        let animated = [(0.5, 0.), (1., 1.)];
        let lifted = gpu_raw::detailed_dock_slots_dip(animated.into_iter(), 232., 182., 50.).nth(1).unwrap();
        assert_eq!(lifted.left, 95.);
        assert!((lifted.icon_y - 10.4).abs() < 0.001);
    }

    #[test]
    fn native_dock_target_follows_compact_motion_and_rejects_invisible_slots() {
        let canvas = Rect { left: -200, top: -88, right: 0, bottom: 0 };
        let layout = |p, lift, offset| gpu_raw::compute_dock_visual_slots_dip(
            &[p], &[lift], &[offset], 200., 160., 88., true)[0];
        let rest = native_dock_rect(canvas, canvas, layout(1., 0., 0.), 96., 0., false).unwrap();
        let moving = native_dock_rect(canvas, canvas, layout(1., 0.5, 10.), 96., 0., true).unwrap();
        assert!(moving.top < rest.top && moving.width() > rest.width());
        assert!((moving.left + moving.right + 180).abs() <= 2);
        assert!(native_dock_rect(canvas, canvas, layout(0., 0., 0.), 96., 0., false).is_none());
        assert!(native_dock_rect(canvas, canvas, layout(1., 0., 400.), 96., 0., false).is_none());
    }

    #[test]
    fn fallback_slot_target_places_new_window_inside_its_dock_slot() {
        let canvas = Rect { left: 100, top: 900, right: 500, bottom: 988 };
        let screen = Rect { left: 0, top: 0, right: 1920, bottom: 1080 };
        let first = fallback_slot_target(canvas, screen, 2, 0, 96.).unwrap();
        let second = fallback_slot_target(canvas, screen, 2, 1, 96.).unwrap();
        assert_eq!(first, Rect { left: 188, top: 932, right: 212, bottom: 956 });
        assert_eq!(second, Rect { left: 388, top: 932, right: 412, bottom: 956 });
        assert!(fallback_slot_target(canvas, screen, 0, 0, 96.).is_none());
        assert!(fallback_slot_target(canvas, screen, 2, 2, 96.).is_none());
        assert!(fallback_slot_target(canvas, screen, 2, 0, 0.).is_none());
        assert!(fallback_slot_target(canvas, screen, 2, 0, f32::NAN).is_none());
    }

    #[test]
    fn transient_slot_target_covers_slot_before_presence_becomes_visible() {
        let canvas = Rect { left: 100, top: 900, right: 500, bottom: 988 };
        let hidden = gpu_raw::compute_dock_visual_slots_dip(
            &[0.02], &[0.], &[0.], 400., 400., 88., true)[0];
        assert!(!hidden.visible);
        assert!(native_dock_rect(canvas, canvas, hidden, 96., 0., false).is_none());
        let target = transient_slot_target(canvas, canvas, hidden, 96., 0.).unwrap();
        assert_eq!(target, Rect { left: 288, top: 932, right: 312, bottom: 956 });
        let grown = gpu_raw::compute_dock_visual_slots_dip(
            &[0.5], &[0.], &[0.], 400., 400., 88., true)[0];
        let scaled = transient_slot_target(canvas, canvas, grown, 96., 1.).is_some();
        assert!(scaled);
    }

    #[test]
    fn native_dock_target_tracks_secondary_screen_compaction_and_clipping() {
        let monitor = Rect { left: -1920, top: -1080, right: 0, bottom: 0 };
        let canvas = Rect { left: -1100, top: -100, right: -700, bottom: -20 };
        assert_eq!(minimize_target(canvas, monitor, (40., 20., 40.), 1.),
            Some(Rect { left: -1060, top: -80, right: -1020, bottom: -40 }));
        assert_eq!(minimize_target(canvas, monitor, (40., 20., 40.), 0.8),
            Some(Rect { left: -1028, top: -68, right: -996, bottom: -36 }));
        assert_eq!(minimize_target(canvas, monitor, (397., 10., 30.), 1.).unwrap().right, -700);
        assert!(minimize_target(canvas, monitor, (500., 10., 30.), 1.).is_none());
        assert!(minimize_target(canvas, monitor, (f32::NAN, 10., 30.), 1.).is_none());
    }
}
