use super::RectF;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BannerHit {
    Body,
    Close,
    Action(usize),
}

pub struct BannerLayout {
    pub card: RectF,
    pub close: RectF,
    pub actions: [RectF; 2],
}

const ACTION_HEIGHT: f32 = 44.;
const IMAGE_HEIGHT: f32 = 112.;

pub fn height_dip(action_count: usize, has_thumbnail: bool) -> f32 {
    92. + extra_height(action_count, has_thumbnail)
}

pub(super) fn extra_height(count: usize, image: bool) -> f32 {
    (if count == 0 { 0. } else { ACTION_HEIGHT }) + if image { IMAGE_HEIGHT } else { 0. }
}

pub(super) fn action_rects(card: RectF, count: usize) -> [RectF; 2] {
    let mut buttons = [RectF::default(); 2];
    let count = count.min(2);
    if count > 0 && card.h >= ACTION_HEIGHT + 64. && card.w > 40. {
        let w = (card.w - 24. - if count == 2 { 8. } else { 0. }) / count as f32;
        for (i, rect) in buttons.iter_mut().take(count).enumerate() {
            *rect = RectF::new(card.x + 12. + i as f32 * (w + 8.), card.bottom() - 42., w, 30.);
        }
    }
    buttons
}

#[cfg(any(windows, test))]
fn thumbnail_rect(card: RectF, count: usize) -> RectF {
    RectF::new(card.x + 12., card.bottom() - extra_height(count, true), card.w - 24., IMAGE_HEIGHT - 10.)
}

#[cfg(any(windows, test))]
fn fit_thumbnail(r: RectF, width: u32, height: u32) -> Option<RectF> {
    if width == 0 || height == 0 || r.w <= 0. || r.h <= 0. { return None; }
    let s = (r.w / width as f32).min(r.h / height as f32);
    let (w, h) = (width as f32 * s, height as f32 * s);
    Some(RectF::new(r.x + (r.w - w) * 0.5, r.y + (r.h - h) * 0.5, w, h))
}

impl BannerLayout {
    pub fn new(w: f32, h: f32, progress: f32, closing: bool) -> Self {
        let (dx, dy) = if closing {
            (0., (1. - progress.clamp(0., 1.)) * 14.)
        } else {
            ((1. - progress) * 28., 0.)
        };
        let card = RectF::new(8. + dx, 6. + dy, (w - 16.).max(120.), (h - 12.).max(64.));
        let close = RectF::new(card.right() - 28., card.y + 7., 21., 21.);
        Self { card, close, actions: [RectF::default(); 2] }
    }

    pub fn with_actions(mut self, count: usize) -> Self {
        self.actions = action_rects(self.card, count);
        self
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<BannerHit> {
        if !self.card.contains(x, y) {
            return None;
        }
        if self.close.contains(x, y) {
            return Some(BannerHit::Close);
        }
        if let Some(index) = self.actions.iter().position(|r| r.w > 0. && r.contains(x, y)) {
            return Some(BannerHit::Action(index));
        }
        let dx = (x - self.card.x - 14.).min(self.card.right() - x - 14.).min(0.);
        let dy = (y - self.card.y - 14.).min(self.card.bottom() - y - 14.).min(0.);
        (dx * dx + dy * dy <= 196.).then_some(BannerHit::Body)
    }
}

#[derive(Default)]
pub struct BannerTimer {
    remaining: Duration,
    running_since: Option<Instant>,
}

impl BannerTimer {
    const TIMEOUT: Duration = Duration::from_secs(5);

    pub fn start(&mut self, now: Instant) {
        self.remaining = Self::TIMEOUT;
        self.running_since = Some(now);
    }

    fn remaining_at(&self, now: Instant) -> Duration {
        self.remaining.saturating_sub(
            self.running_since.map_or(Duration::ZERO, |t| now.saturating_duration_since(t)),
        )
    }

    pub fn pause(&mut self, now: Instant, paused: bool) {
        if paused {
            self.remaining = self.remaining_at(now);
            self.running_since = None;
        } else if self.running_since.is_none() {
            self.running_since = Some(now);
        }
    }

    pub fn ratio(&self, now: Instant) -> f32 {
        self.remaining_at(now).as_secs_f32() / Self::TIMEOUT.as_secs_f32()
    }

    pub fn running(&self) -> bool {
        self.running_since.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banner_action_geometry_tracks_entry_exit_and_thumbnail() {
        assert_eq!(height_dip(0, false), 92.);
        assert_eq!(height_dip(1, false), 136.);
        assert_eq!(height_dip(0, true), 204.);
        assert_eq!(height_dip(2, true), 248.);
        for (progress, closing) in [(0.2, false), (1.05, false), (1., false), (0.35, true)] {
            let b = BannerLayout::new(368., height_dip(2, true), progress, closing).with_actions(3);
            let image = thumbnail_rect(b.card, 2);
            assert!(image.bottom() < b.actions[0].y);
            assert_eq!(b.hit(image.x + 20., image.y + 40.), Some(BannerHit::Body));
            for (i, rect) in b.actions.iter().enumerate() {
                assert_eq!(b.hit(rect.x + 20., rect.y + 15.), Some(BannerHit::Action(i)));
            }
            assert_eq!(b.hit(b.actions[0].right() + 4., b.actions[0].y + 15.), Some(BannerHit::Body));
            assert_eq!(b.hit(b.close.x + 5., b.close.y + 5.), Some(BannerHit::Close));
            let single = b.with_actions(1);
            assert_eq!(single.actions[1].w, 0.);
            assert_eq!(single.actions[0].w, single.card.w - 24.);
        }
    }

    #[test]
    fn notification_thumbnail_respects_source_aspect_and_rejects_zero_size() {
        let r = RectF::new(20., 10., 300., 100.);
        let wide = fit_thumbnail(r, 800, 200).unwrap();
        assert_eq!((wide.x, wide.y, wide.w, wide.h), (20., 22.5, 300., 75.));
        let tall = fit_thumbnail(r, 200, 400).unwrap();
        assert_eq!((tall.x, tall.y, tall.w, tall.h), (145., 10., 50., 100.));
        assert!(fit_thumbnail(r, 0, 1).is_none());
        assert!(fit_thumbnail(r, 1, 0).is_none());
    }

    #[test]
    fn banner_hover_preserves_elapsed_across_multiple_pauses() {
        let mut timer = BannerTimer::default();
        let now = Instant::now();
        let at = |s| now + Duration::from_secs(s);
        timer.start(now);
        timer.pause(at(2), true);
        timer.pause(at(20), true);
        assert_eq!(timer.ratio(at(22)), 0.6);
        timer.pause(at(23), false);
        timer.pause(at(24), false);
        assert_eq!(timer.ratio(at(24)), 0.4);
        timer.pause(at(24), true);
        timer.pause(at(80), false);
        assert_eq!(timer.ratio(at(81)), 0.2);
        assert_eq!(timer.ratio(at(82)), 0.);
        timer.start(at(83));
        assert_eq!(timer.ratio(at(83)), 1.);
    }

    #[test]
    fn banner_close_follows_card_during_entry_and_ignores_shadow() {
        for progress in [0.15, 0.5, 1., 1.05] {
            let b = BannerLayout::new(390., 116., progress, false);
            assert_eq!(b.hit(1., 1.), None);
            assert_eq!(b.hit(140., 70.), Some(BannerHit::Body));
            assert_eq!(b.hit(b.close.x + 10., b.close.y + 10.), Some(BannerHit::Close));
            assert_eq!(b.hit(b.close.x - 1., b.close.y + 10.), Some(BannerHit::Body));
        }
    }
}

#[cfg(windows)]
use {
    super::{LumaPalette, NotifTone, Rgba, TextStyle},
    crate::{LumaCanvas, control_center::view::smooth_hover},
    std::collections::HashMap,
    windows::{Win32::Graphics::Direct2D::{ID2D1Bitmap, ID2D1Bitmap1}, core::Interface},
};

#[cfg(windows)]
pub(super) fn draw_thumbnail(
    canvas: &LumaCanvas,
    card: RectF,
    count: usize,
    bitmap: Option<&ID2D1Bitmap1>,
    palette: &LumaPalette,
    alpha: f32,
) {
    let r = thumbnail_rect(card, count);
    canvas.fill_rounded(r, 7., palette.card_bg.mul_alpha(alpha));
    if let Some(bmp) = bitmap.and_then(|b| b.cast::<ID2D1Bitmap>().ok()) {
        let size = unsafe { bmp.GetPixelSize() };
        if let Some(dst) = fit_thumbnail(r.inset(4., 4.), size.width, size.height) {
            canvas.draw_bitmap(&bmp, dst, alpha);
            return;
        }
    }
    canvas.draw_text_centered("预览不可用", r, TextStyle::Caption, palette.text_muted.mul_alpha(alpha));
}

#[cfg(windows)]
pub(super) fn draw_actions(
    canvas: &LumaCanvas,
    buttons: [RectF; 2],
    actions: &[String],
    palette: &LumaPalette,
    alpha: f32,
    state: impl Fn(usize) -> (f32, f32),
) {
    for (index, (rect, label)) in buttons.into_iter().zip(actions).enumerate() {
        if rect.w <= 0. { continue; }
        let tone = if index == 0 { crate::ButtonTone::Primary } else { crate::ButtonTone::Secondary };
        let (hover, press) = state(index);
        canvas.draw_button_rounded(rect, 7., label, tone, palette, hover, press, alpha);
    }
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub fn render_luma_toast_banner(
    canvas: &LumaCanvas,
    icon_cache: &HashMap<u64, ID2D1Bitmap1>,
    palette: &LumaPalette,
    w: f32,
    h: f32,
    app_name: &str,
    app_icon_key: Option<u64>,
    title: &str,
    body: &str,
    time_label: &str,
    tone: NotifTone,
    open_progress: f32,
    closing: bool,
    remain_ratio: f32,
    hovered: bool,
    close_hovered: bool,
    cursor_dip: Option<(f32, f32)>,
    actions: &[String],
    thumbnail_key: Option<u64>,
    pressed: Option<BannerHit>,
) {
    let p_raw = open_progress;
    let alpha = p_raw.clamp(0.0, 1.0);
    if alpha <= 0.01 {
        return;
    }
    let layout = BannerLayout::new(w, h, p_raw, closing).with_actions(actions.len());
    let (card, close_r) = (layout.card, layout.close);
    let content_h = card.h - extra_height(actions.len(), thumbnail_key.is_some());
    let rad = 14.0;

    let card_hov = smooth_hover(9, 1, hovered);
    let close_hov = smooth_hover(9, 2, close_hovered);

    canvas.draw_flyout_glass_shell(card, rad, palette, alpha);


    let tone_col = match tone {
        NotifTone::Info => palette.text_muted.with_alpha(0.62),
        other => other.accent(palette.accent),
    };

    if card_hov > 0.01 {
        canvas.stroke_rounded(
            card,
            rad,
            1.0,
            tone_col.with_alpha(0.45 * card_hov * alpha),
        );
    }
    canvas.draw_proximity_reveal(card, rad, palette, alpha, false);

    let bar_h = (card.h - 24.0).max(16.0);
    let bar_r = RectF::new(card.x + 5.0, card.y + (card.h - bar_h) * 0.5, 2.5, bar_h);
    canvas.fill_rounded(
        bar_r,
        1.25,
        tone_col.mul_alpha(alpha * (0.68 + 0.32 * card_hov)),
    );

    let icon_box = RectF::new(card.x + 15.0, card.y + (content_h - 32.0) * 0.5 - 1.0, 32.0, 32.0);
    let icon_tile_bg = if palette.is_dark {
        Rgba::new(1.0, 1.0, 1.0, 0.06 * alpha)
    } else {
        Rgba::new(0.0, 0.0, 0.0, 0.04 * alpha)
    };
    canvas.fill_rounded(icon_box, 8.0, icon_tile_bg);
    canvas.stroke_rounded(icon_box, 8.0, 0.75, palette.card_border.mul_alpha(0.55 * alpha));

    let mut drew_icon = false;
    if let Some(k) = app_icon_key
        && let Some(bmp1) = icon_cache.get(&k)
        && let Ok(bmp) = bmp1.cast::<ID2D1Bitmap>()
    {
        let dst = RectF::new(icon_box.x + 4.0, icon_box.y + 4.0, 24.0, 24.0);
        canvas.draw_bitmap(&bmp, dst, alpha);
        drew_icon = true;
    }
    if !drew_icon && app_name.trim()=="Luma 截图" {
        crate::icons::d2d::draw_icon(&canvas.target,&canvas.brush,crate::icons::LumaIcon::Cut,icon_box.x+icon_box.w*0.5,icon_box.y+icon_box.h*0.5,21.,palette.text_primary.mul_alpha(alpha));
        drew_icon=true;
    }
    if !drew_icon {
        let badge_col = match tone {
            NotifTone::Info => palette.accent,
            other => other.accent(palette.accent),
        };
        canvas.fill_rounded(icon_box, 8.0, badge_col.with_alpha(0.16 * alpha));
        canvas.stroke_rounded(icon_box, 8.0, 0.85, badge_col.with_alpha(0.38 * alpha));
        let initial = app_name
            .trim()
            .chars()
            .next()
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_else(|| "通".to_string());
        canvas.draw_text_centered(&initial, icon_box, TextStyle::BodyBold, badge_col.mul_alpha(alpha));
    }

    let tx = icon_box.right() + 10.0;
    let top_w = (close_r.x - tx - 4.0).max(0.0);

    let app_label = if app_name.trim().is_empty() { "系统通知" } else { app_name.trim() };
    let time_str = if time_label.trim().is_empty() { "刚刚" } else { time_label.trim() };

    let time_w = canvas.measure_text_width(time_str, TextStyle::Caption).ceil().min(top_w * 0.45);
    canvas.notification_label(
        app_label,
        RectF::new(tx, card.y + 8.0, (top_w - time_w - 4.0).max(0.0), 16.0),
        TextStyle::Caption,
        palette.text_muted.mul_alpha(alpha * 0.92),
    );
    canvas.notification_label(
        time_str,
        RectF::new(close_r.x - time_w - 4.0, card.y + 8.0, time_w, 16.0),
        TextStyle::Caption,
        palette.text_muted.mul_alpha(alpha * 0.70),
    );

    let title = super::distinct_title(app_label, title);
    if let Some(text) = title {
        canvas.notification_label(text, RectF::new(tx, card.y + 24., top_w, 19.),
            TextStyle::BodyBold, palette.text_primary.mul_alpha(alpha));
    }

    if !body.is_empty() {
        let body_w = (card.right() - tx - 12.0).max(0.0);
        let body_top = if title.is_some() { 44. } else { 25. };
        canvas.draw_notification_body(
            body,
            RectF::new(tx, card.y + body_top, body_w, content_h - body_top - 7.),
            palette.text_secondary.mul_alpha(alpha * 0.92),
        );
    }

    if let Some(key) = thumbnail_key && (!closing || icon_cache.contains_key(&key)) {
        draw_thumbnail(canvas, card, actions.len(), icon_cache.get(&key), palette, alpha);
    }
    let hit = cursor_dip.and_then(|(x, y)| layout.hit(x, y));
    draw_actions(canvas, layout.actions, actions, palette, alpha, |index| {
        let over = hit == Some(BannerHit::Action(index));
        (smooth_hover(9, 3 + index as u32, over), smooth_hover(9, 5 + index as u32, over && hit == pressed))
    });

    if close_hov > 0.01 {
        canvas.fill_rounded(
            close_r,
            6.0,
            palette.danger.with_alpha(0.22 * close_hov * alpha),
        );
    }
    let close_col = palette
        .text_muted
        .lerp(palette.danger, close_hov)
        .mul_alpha(alpha * (0.72 + 0.28 * close_hov));
    canvas.draw_close_icon(
        close_r.x + close_r.w * 0.5,
        close_r.y + close_r.h * 0.5,
        3.8,
        close_col,
    );

    let rem = remain_ratio.clamp(0.0, 1.0);
    if rem > 0.01 {
        let track_x = card.x + 12.0;
        let track_w = (card.w - 24.0).max(16.0);
        let track_y = card.bottom() - 4.0;
        canvas.fill_rounded(
            RectF::new(track_x, track_y, track_w, 2.0),
            1.0,
            palette.card_border.mul_alpha(0.25 * alpha),
        );
        let prog_col = match tone {
            NotifTone::Info => palette.accent.with_alpha(0.62),
            other => other.accent(palette.accent).with_alpha(0.78),
        };
        canvas.fill_rounded(
            RectF::new(track_x, track_y, (track_w * rem).max(2.0), 2.0),
            1.0,
            prog_col.mul_alpha(alpha),
        );
    }
}

