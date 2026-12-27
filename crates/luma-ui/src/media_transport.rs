//! 预览媒体传输控件。按下后捕获，松手时只提交一次定位。
use crate::{RectF, SpringValue};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Idle,
    Opening,
    Playing,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Toggle,
    Stop,
    Seek(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Toggle,
    Stop,
    Track,
}

#[derive(Debug, Clone, Copy)]
pub struct Layout {
    pub toggle: RectF,
    pub stop: Option<RectF>,
    pub track: Option<RectF>,
    pub time: Option<RectF>,
    pub top: f32,
}

impl Layout {
    /// 在扣除传输控件的像素区域内等比例居中，留白不盖住进度条。
    pub fn video_fit(
        bounds: (i32, i32, i32, i32),
        source: Option<(u32, u32)>,
    ) -> (i32, i32, i32, i32) {
        let (x, y, w, h) = bounds;
        let Some((sw, sh)) = source.filter(|&(a, b)| a > 0 && b > 0 && w > 0 && h > 0) else {
            return bounds;
        };
        let scale = (w as f64 / sw as f64).min(h as f64 / sh as f64);
        let width = ((sw as f64 * scale).round() as i32).clamp(1, w);
        let height = ((sh as f64 * scale).round() as i32).clamp(1, h);
        (x + (w - width) / 2, y + (h - height) / 2, width, height)
    }

    pub fn opened_top(&self, top: f32) -> f32 {
        let area = RectF::new(
            self.toggle.x,
            top,
            self.toggle.w,
            self.toggle.bottom() - top,
        );
        Self::fit(area, Mode::Opening).map_or(self.top, |layout| layout.top)
    }

    pub fn fit(area: RectF, mode: Mode) -> Option<Self> {
        if area.w < 90. || area.h < 40. {
            return None;
        }
        let b = area.bottom();
        let row = RectF::new(area.x, b - 30., area.w, 30.);
        if mode == Mode::Idle {
            return Some(Self {
                toggle: row,
                stop: None,
                track: None,
                time: None,
                top: row.y - 6.,
            });
        }
        let wide = area.w >= 220.;
        let stacked = !wide && area.h >= 98.;
        let w = if wide { 52. } else { (area.w - 6.) / 2. };
        let toggle = RectF::new(row.x, row.y, w, row.h);
        let stop = RectF::new(toggle.right() + 6., row.y, w, row.h);
        let time = if wide {
            Some(RectF::new(
                stop.right() + 8.,
                row.y,
                area.right() - stop.right() - 8.,
                row.h,
            ))
        } else if stacked {
            Some(RectF::new(row.x, row.y - 23., row.w, 21.))
        } else {
            None
        };
        let track = (area.h >= 70.).then(|| {
            RectF::new(
                row.x + 9.,
                row.y - if stacked { 52. } else { 29. },
                row.w - 18.,
                26.,
            )
        });
        let top = track.unwrap_or(row).y - 6.;
        Some(Self {
            toggle,
            stop: Some(stop),
            track,
            time,
            top,
        })
    }
    fn hit(self, x: f32, y: f32, mode: Mode, duration: u32) -> Option<Part> {
        if self.toggle.contains(x, y) && mode != Mode::Opening {
            Some(Part::Toggle)
        } else if self.stop.is_some_and(|r| r.contains(x, y)) {
            Some(Part::Stop)
        } else if duration > 0
            && self
                .track
                .is_some_and(|r| RectF::new(r.x - 8., r.y, r.w + 16., r.h).contains(x, y))
        {
            Some(Part::Track)
        } else {
            None
        }
    }
    pub fn position(self, x: f32, duration: u32) -> Option<u32> {
        let t = self.track?;
        (duration > 0)
            .then(|| (((x - t.x) / t.w).clamp(0., 1.) as f64 * duration as f64).round() as u32)
    }
}

#[derive(Debug, Clone)]
pub struct Transport {
    pub mode: Mode,
    pub position: u32,
    pub duration: u32,
    pub focused: bool,
    pressed: Option<Part>,
    scrub: Option<u32>,
    feedback: [SpringValue; 5],
}
impl Default for Transport {
    fn default() -> Self {
        Self {
            mode: Mode::Idle,
            position: 0,
            duration: 0,
            focused: false,
            pressed: None,
            scrub: None,
            feedback: [SpringValue::snappy(0.); 5],
        }
    }
}
impl Transport {
    pub fn progress(&mut self, paused: bool, position: u32, duration: u32) {
        self.mode = if paused { Mode::Paused } else { Mode::Playing };
        self.duration = duration;
        self.position = position.min(duration);
    }
    pub fn current(&self) -> u32 {
        self.scrub.unwrap_or(self.position)
    }
    pub fn captured(&self) -> bool {
        self.pressed.is_some()
    }
    pub fn cancel(&mut self) {
        self.pressed = None;
        self.scrub = None;
        self.focused = false;
        for f in &mut self.feedback {
            f.set_target(0.);
        }
    }
    pub fn hover(&mut self, layout: Option<Layout>, x: f32, y: f32) {
        let hit = layout.and_then(|l| l.hit(x, y, self.mode, self.duration));
        for (i, p) in [Part::Toggle, Part::Stop, Part::Track]
            .into_iter()
            .enumerate()
        {
            self.feedback[i].set_target((hit == Some(p)) as u8 as f32);
            if i < 2 {
                self.feedback[i + 3]
                    .set_target((self.pressed == Some(p) && hit == Some(p)) as u8 as f32);
            }
        }
        if self.pressed == Some(Part::Track)
            && let Some(l) = layout
        {
            self.scrub = l.position(x, self.duration);
        }
        if crate::effective_motion_level() == 0 {
            for f in &mut self.feedback {
                f.snap(f.target);
            }
        }
    }
    pub fn press(&mut self, layout: Layout, x: f32, y: f32) -> bool {
        self.pressed = layout.hit(x, y, self.mode, self.duration);
        self.focused = self.captured();
        self.hover(Some(layout), x, y);
        self.captured()
    }
    pub fn release(&mut self, layout: Layout, x: f32, y: f32) -> Option<Action> {
        let part = self.pressed.take()?;
        self.scrub = None;
        self.hover(Some(layout), x, y);
        if part == Part::Track {
            return layout.position(x, self.duration).map(Action::Seek);
        }
        if Some(part) != layout.hit(x, y, self.mode, self.duration) {
            return None;
        }
        Some(if part == Part::Toggle {
            Action::Toggle
        } else {
            Action::Stop
        })
    }
    pub fn key(&self, vk: u16) -> Option<Action> {
        if !self.focused || self.captured() {
            return None;
        }
        match vk {
            13 | 32 if self.mode != Mode::Opening => Some(Action::Toggle),
            27 if self.mode != Mode::Idle => Some(Action::Stop),
            37 if self.duration > 0 => Some(Action::Seek(self.position.saturating_sub(5000))),
            39 if self.duration > 0 => Some(Action::Seek(
                self.position.saturating_add(5000).min(self.duration),
            )),
            36 if self.duration > 0 => Some(Action::Seek(0)),
            35 if self.duration > 0 => Some(Action::Seek(self.duration)),
            _ => None,
        }
    }
    pub fn tick(&mut self, dt: f32) -> bool {
        for f in &mut self.feedback {
            f.step(dt);
        }
        self.animating()
    }
    pub fn animating(&self) -> bool {
        self.feedback.iter().any(|f| !f.is_settled())
    }
    #[cfg(windows)]
    pub fn draw(&self, c: &crate::LumaCanvas, l: Layout, p: &crate::LumaPalette, a: f32) {
        use crate::{ButtonTone, TextStyle};
        let t = match self.mode {
            Mode::Idle => "播放预览",
            Mode::Opening => "载入",
            Mode::Playing => "暂停",
            Mode::Paused => "继续",
        };
        let f = self.feedback.map(|s| s.value.clamp(0., 1.));
        c.draw_button(
            l.toggle,
            t,
            ButtonTone::Tinted,
            p,
            f[0],
            f[3],
            if self.mode == Mode::Opening {
                a * 0.65
            } else {
                a
            },
        );
        if self.focused {
            c.stroke_rounded(l.toggle, 7., 1., p.accent.mul_alpha(a * 0.8));
        }
        if let Some(stop) = l.stop {
            c.draw_button(stop, "停止", ButtonTone::Ghost, p, f[1], f[4], a);
        }
        if let Some(track) = l.track {
            if self.duration == 0 {
                c.draw_progress(
                    RectF::new(track.x, track.y + 11., track.w, 4.),
                    0.,
                    p,
                    a * 0.6,
                );
            } else {
                c.draw_slider(
                    track,
                    self.current() as f32 / self.duration as f32,
                    p,
                    f[2],
                    self.scrub.is_some(),
                    a,
                );
            }
        }
        if let Some(r) = l.time {
            let text = if self.duration == 0 {
                "--:--".to_owned()
            } else if r.w < if self.duration >= 3600000 { 126. } else { 87. } {
                clock(self.current())
            } else {
                format!("{} / {}", clock(self.current()), clock(self.duration))
            };
            c.draw_text(&text, r, TextStyle::Caption, p.text_secondary.mul_alpha(a));
        }
    }
}
fn clock(ms: u32) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seek_releases_once_and_keeps_drag_target_during_ticks() {
        let mut m = Transport::default();
        m.progress(true, 1000, 60000);
        let l = Layout::fit(RectF::new(0., 0., 180., 200.), m.mode).unwrap();
        let t = l.track.unwrap();
        assert!(m.press(l, t.x + t.w * 0.5, t.y + 2.));
        m.progress(true, 2000, 60000);
        assert_eq!(m.current(), 30000);
        assert_eq!(m.release(l, 500., 0.), Some(Action::Seek(60000)));
        assert_eq!(m.release(l, 0., 0.), None);
        assert_eq!(m.key(37), Some(Action::Seek(0)));
        assert_eq!(m.key(39), Some(Action::Seek(7000)));
    }
    #[test]
    fn cancellation_and_disabled_track() {
        let mut m = Transport::default();
        m.mode = Mode::Opening;
        let l = Layout::fit(RectF::new(0., 0., 280., 200.), m.mode).unwrap();
        assert!(!m.press(l, l.toggle.x + 1., l.toggle.y + 1.));
        assert!(!m.press(l, 90., l.track.unwrap().y + 3.));
        m.progress(false, 5000, 7000);
        assert!(m.press(l, 90., l.track.unwrap().y + 3.));
        m.cancel();
        assert_eq!(m.current(), 5000);
        assert_eq!(m.key(32), None);
        assert_eq!(m.release(l, 0., 0.), None);
        assert_eq!(clock(3723000), "1:02:03");
    }
    #[test]
    fn activation_does_not_cancel_or_commit_drag_on_tick() {
        let mut m = Transport::default();
        let area = RectF::new(20., 30., 180., 150.);
        let idle = Layout::fit(area, Mode::Idle).unwrap();
        let playing = Layout::fit(area, Mode::Playing).unwrap();
        assert_eq!(idle.opened_top(area.y), playing.top);
        assert!(m.press(idle, idle.toggle.x + 10., idle.toggle.y + 5.));
        assert_eq!(
            m.release(idle, idle.toggle.x + 10., idle.toggle.y + 5.),
            Some(Action::Toggle)
        );
        m.progress(false, 100, 10000);
        assert!(m.press(playing, playing.toggle.x + 5., playing.toggle.y + 5.));
        for _ in 0..240 {
            m.tick(1. / 120.);
        }
        assert!(!m.animating());
        assert_eq!(
            m.release(playing, area.right() - 10., playing.toggle.y + 5.),
            None
        );
        m.cancel();
        for _ in 0..240 {
            m.tick(1. / 120.);
        }
        assert!(!m.animating());
        assert!(m.feedback.iter().all(|f| f.value.abs() < 0.01));
    }
    #[test]
    fn video_centered_on_both_axes() {
        let r = (732, 170, 224, 206);
        assert_eq!(Layout::video_fit(r, Some((128, 80))), (732, 203, 224, 140));
        assert_eq!(Layout::video_fit(r, Some((80, 128))), (779, 170, 129, 206));
        assert_eq!(Layout::video_fit(r, Some((0, 80))), r);
        assert_eq!(Layout::video_fit(r, None), r);
    }
    #[test]
    fn compact_layout_stays_inside() {
        for w in [90., 150., 219., 220., 320.] {
            for h in [40., 70., 98., 160.] {
                let l = Layout::fit(RectF::new(0., 0., w, h), Mode::Paused).unwrap();
                assert!(
                    l.top >= 0.
                        && l.stop.unwrap().right() <= w
                        && l.toggle.right() < l.stop.unwrap().x
                );
                if let Some(track) = l.track {
                    assert!(track.bottom() <= l.toggle.y);
                }
            }
        }
    }
}
