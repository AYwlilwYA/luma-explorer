use crate::{FlyoutContainer, FlyoutDirection, RectF};

#[derive(Default)]
pub struct SuggestionFlyout {
    motion: FlyoutContainer,
    labels: Vec<String>,
    history: bool,
    search: bool,
    first: usize,
    total: usize,
    highlight: Option<usize>,
}

impl SuggestionFlyout {
    pub fn is_animating(&self) -> bool {
        self.motion.is_animating()
    }
    pub fn tick(&mut self, dt: f32) -> bool {
        self.motion.tick(dt)
    }

    fn frame(&mut self, anchor: RectF, show: bool, h: f32, reduce: bool) -> Option<(RectF, f32)> {
        if show {
            self.motion
                .open_at(anchor, anchor.w, h, FlyoutDirection::Down);
        } else if self.motion.open {
            self.motion.close();
        }
        if reduce || shell_core::anim::effective_motion_level() == 0 {
            self.motion.open_spring.snap(if show { 1. } else { 0. });
            self.motion.height_spring.snap(h);
            self.motion.width_spring.snap(anchor.w);
        }
        let t = self.motion.open_spring.value.clamp(0., 1.);
        if t <= 0.01 {
            if !show {
                self.labels.clear();
            }
            return None;
        }
        let a = self.motion.anchor;
        Some((
            RectF::new(
                a.x,
                a.y,
                a.w,
                self.motion.height_spring.value * (0.28 + 0.72 * t),
            ),
            t,
        ))
    }

    #[cfg(windows)]
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        canvas: &crate::LumaCanvas,
        pal: &crate::LumaPalette,
        anchor: RectF,
        paths: &[String],
        first: usize,
        highlight: Option<usize>,
        history: bool,
        search: bool,
        pointer: (f32, f32),
        pressed: bool,
        reduce: bool,
        rows: &[std::cell::RefCell<crate::SideNavRow>],
        bar: &std::cell::RefCell<crate::ScrollBar>,
        metrics: &std::cell::Cell<Option<crate::ScrollMetrics>>,
        mut hit: impl FnMut(usize, RectF),
    ) {
        metrics.set(None);
        let interactive = !paths.is_empty();
        if interactive {
            if self.search != search {
                self.motion = Default::default();
            }
            self.search = search;
            self.history = history;
            self.first = first.min(paths.len());
            self.total = paths.len();
            self.highlight = highlight;
            let visible = &paths[self.first..paths.len().min(self.first + rows.len())];
            if self.labels != visible {
                self.labels = visible.to_vec();
            }
        }
        let n = self.labels.len();
        let Some((panel, alpha)) = self.frame(anchor, interactive, 12. + n as f32 * 32., reduce)
        else {
            return;
        };
        // 先遮住底下的文字，再显现建议，避免两层字同时可读。
        let shell_alpha = 1. - (1. - alpha).powi(5);
        canvas.draw_flyout_glass_shell(panel, 10., pal, shell_alpha);
        if interactive {
            hit(usize::MAX, panel);
        }
        canvas.push_clip(panel);
        for (j, path) in self.labels.iter().take(n).enumerate() {
            let i = j + self.first;
            let r = crate::RectF::new(
                panel.x + 6.,
                panel.y + 6. + j as f32 * 32.,
                panel.w - if self.total > n { 23. } else { 12. },
                32.,
            );
            let mut row = rows[j].borrow_mut();
            let hot = interactive
                && panel.contains(pointer.0, pointer.1)
                && r.contains(pointer.0, pointer.1);
            row.set_hover(hot);
            row.set_pressed(hot && pressed);
            let mut label = std::borrow::Cow::Borrowed(path.as_str());
            let max = ((r.w - 50.) / 9.).max(8.) as usize;
            if let Some((cut, _)) = path.char_indices().rev().nth(max - 1) {
                label = std::borrow::Cow::Owned(format!("…{}", &path[cut..]));
            }
            let spec = crate::SideNavRowSpec {
                label: &label,
                icon: if self.search {
                    crate::LumaIcon::Search
                } else if self.history || path.ends_with(['/', '\\']) || path.starts_with("shell:")
                {
                    crate::LumaIcon::Folder
                } else {
                    crate::LumaIcon::File
                },
                selected: self.highlight == Some(i),
            };
            if let Some(b) = canvas.draw_side_nav_row(r, panel, &spec, &row, pal, alpha)
                && interactive
            {
                hit(i, b);
            }
        }
        if self.total > n && alpha > 0.8 && panel.h > 60. {
            let m = crate::ScrollMetrics::vertical(
                panel.inset(3., 6.),
                (self.total - n) as f32 * 32.,
                self.first as f32 * 32.,
            );
            if interactive {
                metrics.set(Some(m));
            }
            let mut scroll = bar.borrow_mut();
            scroll.set_hover_from_cursor(m, interactive.then_some(pointer));
            scroll.draw(canvas, m, pal.text_secondary.mul_alpha(alpha));
        }

        canvas.pop_clip();
    }
}

#[test]
fn flyout_snap_and_close_keeps_anchor() {
    let mut f = SuggestionFlyout::default();
    let a = RectF::new(32., 76., 320., 0.);
    assert_eq!(f.frame(a, true, 108., true).unwrap().0.h, 108.);
    assert!(f.frame(a, false, 108., true).is_none());
    assert!(!f.is_animating());
}
#[test]
fn flyout_reverses_in_place() {
    let mut f = SuggestionFlyout::default();
    let a = RectF::new(32., 76., 320., 0.);
    f.frame(a, true, 108., false);
    f.tick(0.032);
    let Some((r, t)) = f.frame(a, false, 108., false) else {
        return;
    };
    assert_eq!(r.x, a.x);
    assert_eq!(f.frame(a, true, 108., false).unwrap().1, t);
}
