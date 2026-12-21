// 将菜单下方的长命令列表限制在当前显示器内。
#[derive(Clone, Debug)]
pub struct MenuViewport<T> {
    rows: Vec<T>,
    start: usize,
    capacity: usize,
    remainder: i32,
    bar: crate::ScrollBar,
    track_top: f32,
    stride: f32,
}

impl<T> From<Vec<T>> for MenuViewport<T> {
    fn from(rows: Vec<T>) -> Self {
        Self { capacity: rows.len(), rows, start: 0, remainder: 0, bar: Default::default(), track_top: 0., stride: 1. }
    }
}

impl<T> std::ops::Deref for MenuViewport<T> {
    type Target = [T];
    fn deref(&self) -> &[T] { &self.rows[self.start..self.start + self.capacity] }
}

impl<T> MenuViewport<T> {
    pub fn fit(&mut self, space: f32, fixed: usize, height: impl Fn(usize) -> f32) {
        self.start = 0;
        self.stride = (height(fixed + 1) - height(fixed)).max(1.);
        self.track_top = self.stride * fixed as f32 + 6.;
        self.capacity = (1..=self.rows.len()).take_while(|n| height(fixed + n) <= space)
            .last().unwrap_or(1).min(self.rows.len());
    }

    fn last(&self) -> usize { self.rows.len() - self.capacity }

    fn shift(&mut self, delta: isize) -> bool {
        let next = self.start.saturating_add_signed(delta).min(self.last());
        let changed = next != self.start;
        self.start = next;
        changed
    }

    pub fn track(&self, width: f32) -> Option<(&crate::ScrollBar, crate::ScrollMetrics)> {
        if self.last() == 0 { return None; }
        let rect = crate::RectF::new(0., self.track_top, width, self.capacity as f32 * self.stride);
        Some((&self.bar, crate::ScrollMetrics::vertical(rect, self.last() as f32 * self.stride,
            self.start as f32 * self.stride)))
    }

    pub fn pointer(&mut self, width: f32, x: f32, y: f32, down: bool) -> bool {
        let Some((_, metrics)) = self.track(width) else { return false; };
        let value = if down { self.bar.press(metrics, x, y) } else { self.bar.move_to(metrics, x, y) };
        if let Some(offset) = value {
            self.start = ((offset / self.stride).round() as usize).min(self.last());
        }
        self.bar.tick(0.05);
        value.is_some()
    }

    pub fn release(&mut self) -> bool {
        let was = self.bar.dragging();
        self.bar.release();
        was
    }

    pub fn wheel(&mut self, delta: i16) -> bool {
        self.remainder += i32::from(delta);
        let steps = self.remainder / 120;
        self.remainder %= 120;
        self.shift(-steps as isize * self.capacity.min(3) as isize)
    }

    pub fn navigate(&mut self, key: usize, index: Option<usize>, fixed: usize) -> Option<usize> {
        let last = fixed + self.capacity - 1;
        match key {
            0x24 => { self.start = 0; Some(0) }
            0x23 => { self.start = self.last(); Some(last) }
            0x28 if index == Some(last) && self.shift(1) => Some(last),
            0x26 if index == Some(fixed) && self.shift(-1) => Some(fixed),
            0x26 if index == Some(0) || index.is_none() => { self.start = self.last(); Some(last) }
            0x28 if index == Some(last) => { self.start = 0; Some(0) }
            _ => None,
        }
    }

    pub fn annotate(&self, labels: &mut [String]) {
        if self.last() == 0 || labels.len() < self.capacity { return; }
        let first = labels.len() - self.capacity;
        if self.start > 0 {
            let prefix = if labels[first].starts_with('\x1f') { 1 } else { 0 };
            labels[first].insert_str(prefix, "↑  ");
        }
        if self.start < self.last() && let Some(tail) = labels.last_mut() {
            tail.push_str("  ↓");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extensions_scroll_beyond_ten_and_follow_keyboard_focus() {
        let mut list = MenuViewport::from((0..36).collect::<Vec<_>>());
        list.fit(700., 8, |n| 12. + 38. * n as f32);
        assert_eq!(list.len(), 10);
        let r = list.track(248.).unwrap().1.hit_rect();
        assert!(!list.pointer(248., r.x + 1., r.y + 2., false));
        assert!(!list.wheel(-60));
        assert!(list.wheel(-60));
        assert_eq!(list[0], 3);
        assert_eq!(list.navigate(0x23, None, 8), Some(17));
        assert_eq!(list[9], 35);
        assert_eq!(list.navigate(0x26, Some(8), 8), Some(8));
        assert_eq!(list[0], 25);
        assert_eq!(list.navigate(0x24, None, 8), Some(0));
        assert_eq!(list[0], 0);
    }
}
