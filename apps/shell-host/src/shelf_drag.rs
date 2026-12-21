use shell_protocol::{Rect, WindowId};
use platform_win32::WindowFlyOverlay;

pub(crate) struct Press {
    pub id: WindowId,
    pub origin: (i32, i32),
    pub threshold: i32,
    pub detached: bool,
    pub preview: Option<WindowFlyOverlay>,
    pub last: Option<Rect>,
    pub lost_since: Option<std::time::Instant>,
}

impl Press {
    pub fn new(id: WindowId, origin: (i32, i32), dpi: f32) -> Self {
        Self {
            id,
            origin,
            threshold: (6. * dpi.max(96.) / 96.).round() as i32,
            detached: false,
            preview: None,
            last: None,
            lost_since: None,
        }
    }

    pub fn moved(&self, at: (i32, i32)) -> bool {
        self.detached || self.origin.0.abs_diff(at.0).max(self.origin.1.abs_diff(at.1)) >= self.threshold as u32
    }
}

pub fn preview(at: (i32, i32), size: (i32, i32), dpi: f32) -> Rect {
    let scale = dpi.max(96.) / 96.;
    let ratio = (234. * scale / size.0.max(1) as f32).min(160. * scale / size.1.max(1) as f32);
    let w = (size.0 as f32 * ratio).round().max(24.) as i32;
    let h = (size.1 as f32 * ratio).round().max(24.) as i32;
    let left = at.0 - w / 2;
    let top = at.1 - h / 2;
    Rect { left, top, right: left + w, bottom: top + h }
}

// 落点取释放屏的工作区，整窗可容纳时保证标题栏与四边可见。
pub fn destination(at: (i32, i32), size: (i32, i32), area: Rect) -> Rect {
    let w = size.0.clamp(1, area.width().max(1));
    let h = size.1.clamp(1, area.height().max(1));
    let left = (at.0 - w / 2).clamp(area.left, (area.right - w).max(area.left));
    let top = (at.1 - h / 2).clamp(area.top, (area.bottom - h).max(area.top));
    Rect { left, top, right: left + w, bottom: top + h }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alt_release_detaches_even_before_motion() {
        let mut press = Press::new(WindowId::new(11, 7), (40, 110), 144.);
        assert!(!press.moved((46, 109)));
        assert!(press.moved((49, 110)));
        press.detached = true;
        assert!(press.moved(press.origin));
    }

    #[test]
    fn drop_uses_destination_not_source_monitor() {
        let area = Rect { left: -1280, top: -800, right: 0, bottom: -40 };
        let pos = destination((-1, -2), (540, 360), area);
        assert_eq!((pos.left, pos.top, pos.right, pos.bottom), (-540, -400, 0, -40));
        let large = destination((-100, -900), (2560, 1400), area);
        assert_eq!((large.left, large.top, large.width(), large.height()), (-1280, -800, 1280, 760));
        let small = preview((-880, -460), (800, 600), 96.);
        let big = preview((-880, -460), (800, 600), 144.);
        assert!(big.width() > small.width());
        assert_eq!((big.left + big.width()/2, big.top + big.height()/2), (-880, -460));
    }
}
