use super::*;
use luma_ui::scrollbar::{ScrollBar, ScrollMetrics};

// 在终端的反向历史行号与控件的正向滚动距离之间换算。
struct History {
    metrics: ScrollMetrics,
    row: f32,
    max: usize,
}

impl History {
    fn new(view: RectF, rows: u16, max: usize, offset: usize) -> Self {
        let row = view.h / rows.max(1) as f32;
        let position = max.saturating_sub(offset) as f32 * row;
        Self {
            metrics: ScrollMetrics::new(view, max as f32 * row, position).with_vertical_padding(5.),
            row,
            max,
        }
    }
    fn scrollback(&self, position: f32) -> usize {
        (self.max as f32 - position / self.row).round() as usize
    }
}

#[derive(Default)]
pub(super) struct Scrollbar {
    bars: [ScrollBar; 2],
    capture: Option<(usize, u64)>,
}

impl Scrollbar {
    pub(super) fn dragging(&self) -> bool {
        self.capture.is_some()
    }
}

impl App {
    fn history_view(&self, id: u64, pane: RectF) -> Option<History> {
        let term = self.terms.get(&id)?;
        let screen = term.parser.screen();
        if screen.alternate_screen() || term.offset_max == 0 || pane.w <= 0. {
            return None;
        }
        let rows = screen.size().0;
        let top = pane.y + TOP - HEAD;
        let height = (rows as f32 * self.dy()).min(pane.bottom() - top - 5.);
        Some(History::new(
            RectF::new(pane.x, top, pane.w, height),
            rows,
            term.offset_max,
            screen.scrollback(),
        ))
    }
    pub(super) fn draw_scrollbar(&self, c: &LumaCanvas, id: u64, pane: RectF, ink: Rgba) {
        if let Some(history) = self.history_view(id, pane) {
            self.scrollbar.bars[usize::from(id != self.tab_id())].draw(c, history.metrics, ink);
        }
    }
    pub(super) fn tick_scrollbar(&mut self, dt: f32) -> bool {
        let pointer = if self.gesturing() || self.menu || self.pending.is_some() || self.overlay() {
            None
        } else {
            self.hovered
        };
        let mut dirty = false;
        for (index, (id, pane)) in self.panes().into_iter().enumerate() {
            let target =
                pointer.and_then(|pos| self.history_view(id, pane).map(|view| (pos, view.metrics)));
            let bar = &mut self.scrollbar.bars[index];
            if !bar.dragging() {
                if let Some(((x, y), metrics)) = target {
                    bar.move_to(metrics, x, y);
                } else {
                    bar.leave();
                }
            }
            dirty |= bar.tick(dt);
        }
        dirty
    }
    fn apply_scrollback(&mut self, offset: usize) {
        let current = self.active().parser.screen().scrollback();
        if current != offset {
            self.active_mut().scroll(offset as i32 - current as i32);
        }
    }
    pub(super) fn start_scroll(&mut self, x: f32, y: f32) -> bool {
        let id = self.id();
        let index = usize::from(id != self.tab_id());
        let Some(history) = self.history_view(id, self.active_rect()) else {
            return false;
        };
        let Some(position) = self.scrollbar.bars[index].press(history.metrics, x, y) else {
            return false;
        };
        self.hovered = Some((x, y));
        self.scrollbar.capture = Some((index, id));
        unsafe {
            let _ = SetCapture(self.hwnd);
        }
        let offset = self.active().parser.screen().scrollback();
        tracing::debug!(id, offset, max = history.max, "scroll_begin");
        self.apply_scrollback(history.scrollback(position));
        true
    }
    pub(super) fn drag_scroll(&mut self, y: f32) {
        let Some((index, id)) = self.scrollbar.capture else {
            return;
        };
        if self.id() != id {
            return;
        }
        let x = self.hovered.map_or(0., |(x, _)| x);
        if let Some(history) = self.history_view(id, self.active_rect())
            && let Some(position) = self.scrollbar.bars[index].move_to(history.metrics, x, y)
        {
            self.apply_scrollback(history.scrollback(position));
        }
    }
    pub(super) fn end_scroll(&mut self) {
        if let Some((index, id)) = self.scrollbar.capture.take() {
            self.scrollbar.bars[index].release();
            if let Some(term) = self.terms.get(&id) {
                let offset = term.parser.screen().scrollback();
                tracing::debug!(id, offset, max = term.offset_max, "scroll_end");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn midpoint_rounds_toward_older_history_for_odd_row_count() {
        let h = History::new(RectF::new(0., 56., 1100., 594.), 27, 257, 0);
        assert_eq!(h.scrollback(257. * 11.), 129);
    }

    #[test]
    fn terminal_history_drag_roundtrips_rows_in_both_panes() {
        for view in [
            RectF::new(0., 56., 1100., 594.),
            RectF::new(550., 56., 550., 264.),
            RectF::new(0., 370., 1100., 264.),
        ] {
            let mut bar = ScrollBar::default();
            let max = 6000;
            let history = History::new(view, (view.h / 22.) as u16, max, 0);
            let x = view.right() - 11.;
            let middle = view.y + view.h / 2.;
            let pos = bar.press(history.metrics, x, middle).unwrap();
            assert_eq!(history.scrollback(pos), max / 2);
            for (y, want) in [(view.y, max), (view.bottom(), 0), (middle, max / 2)] {
                let pos = bar.move_to(history.metrics, x, y).unwrap();
                assert_eq!(history.scrollback(pos), want);
            }
            bar.release();
            assert!(!bar.dragging());
        }
    }
}
